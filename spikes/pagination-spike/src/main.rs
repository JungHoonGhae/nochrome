mod color;
mod page_rules;
mod paginate;
mod render_pdf;
mod svg_sizing;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use blitz_dom::{BaseDocument, CopyStyleGetters, DocumentConfig, local_name};
use blitz_html::HtmlDocument;
use blitz_traits::shell::Viewport;
use style::media_queries::MediaType;

use crate::color::absolute_to_srgb;
use crate::page_rules::{
    PT_PER_PX, extract_via_cssparser, probe_stylo_page_rules, resolve_node_break_hints,
};
use crate::paginate::build_pagination_plan;
use crate::render_pdf::{RenderOptions, render_plan_to_pdf};
use crate::svg_sizing::{prepare_svg_sizing, record_svg_resolved_sizes};

fn collect_style_blocks(doc: &BaseDocument) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut stack = vec![doc.root_node().id];
    while let Some(nid) = stack.pop() {
        let Some(node) = doc.get_node(nid) else {
            continue;
        };
        if let Some(el) = node.element_data()
            && el.name.local == local_name!("style")
        {
            blocks.push(node.text_content());
        }
        stack.extend(node.children.iter().copied());
    }
    blocks.reverse();
    blocks
}

fn dump_color_probe(doc: &BaseDocument, label: &str, selector: &str) {
    if let Ok(Some(nid)) = doc.query_selector(selector)
        && let Some(node) = doc.get_node(nid)
        && let Some(styles) = node.primary_styles()
    {
        let cur = styles.clone_color();
        let bg = absolute_to_srgb(
            styles
                .get_background()
                .background_color
                .resolve_to_absolute(&cur),
        );
        let fg = absolute_to_srgb(cur);
        let border_top = absolute_to_srgb(
            styles
                .get_border()
                .border_top_color
                .resolve_to_absolute(&cur),
        );
        let display = styles.clone_display();
        println!(
            "  color-probe[{label}] ({selector}): display={display:?} bg=rgb({},{},{},a={:.2}) fg=rgb({},{},{}) border_top=rgb({},{},{})",
            bg.r, bg.g, bg.b, bg.a, fg.r, fg.g, fg.b, border_top.r, border_top.g, border_top.b
        );
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        eprintln!(
            "Usage: {} <input.html> <output.pdf> [--no-svg-sizing] [--no-margin-boxes]",
            args.first().map(String::as_str).unwrap_or("pagination-spike")
        );
        std::process::exit(1);
    }

    let html_path = PathBuf::from(&args[1]);
    let pdf_path = PathBuf::from(&args[2]);
    let no_svg_sizing = args.iter().any(|a| a == "--no-svg-sizing");
    let no_margin_boxes = args.iter().any(|a| a == "--no-margin-boxes");
    let print_only = args.iter().any(|a| a == "--print-only");

    let html = fs::read_to_string(&html_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", html_path.display()));

    let t_total0 = Instant::now();

    // 1. Parse HTML into HtmlDocument
    let t_parse0 = Instant::now();
    let cfg = if print_only {
        DocumentConfig {
            media_type: Some(MediaType::print()),
            ..Default::default()
        }
    } else {
        DocumentConfig::default()
    };
    let mut doc: BaseDocument = HtmlDocument::from_html(&html, cfg).into();
    let parse_ms = t_parse0.elapsed().as_secs_f64() * 1000.0;

    // 2. Compare Stylo @page probe vs cssparser extraction
    let stylo_probe = probe_stylo_page_rules(&doc);
    let style_blocks = collect_style_blocks(&doc);
    let paged_css = extract_via_cssparser(&style_blocks);

    let first_page = paged_css.spec_for_page(0);
    let content_w_px = first_page.content_width_px().round() as u32;
    let content_h_px = first_page.content_height_px().round() as u32;

    doc.set_viewport(Viewport::new(content_w_px, content_h_px, 1.0, Default::default()));

    // 3. Optional @media screen -> print probe
    let (screen_probe_ms, screen_hidden_disp, screen_print_only_disp) = if !print_only {
        let t_screen0 = Instant::now();
        doc.resolve(0.0);
        let ms = t_screen0.elapsed().as_secs_f64() * 1000.0;
        let hidden = doc
            .query_selector(".print\\:hidden")
            .ok()
            .flatten()
            .and_then(|nid| doc.get_node(nid))
            .map(|n| format!("{:?}", n.taffy_display()));
        let pflex = doc
            .query_selector(".print\\:flex")
            .ok()
            .flatten()
            .and_then(|nid| doc.get_node(nid))
            .map(|n| format!("{:?}", n.taffy_display()));
        doc.set_media_type(MediaType::print());
        (Some(ms), hidden, pflex)
    } else {
        (None, None, None)
    };

    // 4. Prepare SVG sizing shim (when blitz-svg is OFF) & resolve print layout
    let apply_svg_shim = cfg!(not(feature = "blitz-svg")) && !no_svg_sizing;
    let mut svg_records = prepare_svg_sizing(&mut doc, apply_svg_shim);

    let t_resolve0 = Instant::now();
    doc.resolve(0.0);
    let resolve_ms = t_resolve0.elapsed().as_secs_f64() * 1000.0;

    record_svg_resolved_sizes(&doc, &mut svg_records);

    let print_hidden_disp = doc
        .query_selector(".print\\:hidden")
        .ok()
        .flatten()
        .and_then(|nid| doc.get_node(nid))
        .map(|n| format!("{:?}", n.taffy_display()));
    let print_only_disp = doc
        .query_selector(".print\\:flex")
        .ok()
        .flatten()
        .and_then(|nid| doc.get_node(nid))
        .map(|n| format!("{:?}", n.taffy_display()));

    // 5. Resolve CSS fragmentation rules & run 2-stage pagination planner
    let t_page0 = Instant::now();
    let break_hints = resolve_node_break_hints(&doc, &paged_css);
    let plan = build_pagination_plan(&doc, &paged_css, &break_hints);
    let paginate_ms = t_page0.elapsed().as_secs_f64() * 1000.0;

    // 6. Emit multi-page PDF via krilla 0.8.2 + krilla-svg 0.8.1 directly
    let t_emit0 = Instant::now();
    let pdf_bytes = render_plan_to_pdf(
        &doc,
        &paged_css,
        &plan,
        &RenderOptions {
            draw_margin_boxes: !no_margin_boxes,
        },
    )
    .expect("PDF rendering failed");
    let emit_ms = t_emit0.elapsed().as_secs_f64() * 1000.0;

    fs::write(&pdf_path, &pdf_bytes)
        .unwrap_or_else(|e| panic!("failed to write {}: {e}", pdf_path.display()));
    let total_ms = t_total0.elapsed().as_secs_f64() * 1000.0;

    println!("=== nochrome pagination-spike diagnostics ===");
    println!("blitz-dom svg feature: {}", cfg!(feature = "blitz-svg"));
    println!("svg sizing shim applied: {apply_svg_shim}");
    println!(
        "timings_ms: parse={parse_ms:.2}, screen_probe={:?}, resolve={resolve_ms:.2}, paginate={paginate_ms:.2}, emit={emit_ms:.2}, total={total_ms:.2}",
        screen_probe_ms.map(|v| format!("{v:.2}"))
    );
    println!("output: {} ({} bytes)", pdf_path.display(), pdf_bytes.len());
    println!(
        "media_switch: screen(.print:hidden={screen_hidden_disp:?}, .print:flex={screen_print_only_disp:?}) -> print(.print:hidden={print_hidden_disp:?}, .print:flex={print_only_disp:?})"
    );
    println!(
        "@page probe (Method A stylo): stylesheets={}, page_rules={}, margin_rules={}",
        stylo_probe.stylesheets_inspected,
        stylo_probe.page_rules_found,
        stylo_probe.margin_rules_found
    );
    println!(
        "@page probe (Method B cssparser): page_rules={}, default=({:.2}x{:.2}pt, margins=[{:.1},{:.1},{:.1},{:.1}]px), :first={}, margin_boxes={}, break_rules={}",
        paged_css.page_rule_count,
        paged_css.default_page.width_px * PT_PER_PX,
        paged_css.default_page.height_px * PT_PER_PX,
        paged_css.default_page.margin_top_px,
        paged_css.default_page.margin_right_px,
        paged_css.default_page.margin_bottom_px,
        paged_css.default_page.margin_left_px,
        paged_css.first_page.is_some(),
        paged_css.margin_boxes.len(),
        paged_css.break_rules.len(),
    );
    for rec in &svg_records {
        println!(
            "svg[id={:?}, node={}]: attr_wh=({}, {}), viewBox={:?}, shim={:?}, resolved_px={:?}",
            rec.id_attr,
            rec.node_id.as_u64(),
            rec.had_width_attr,
            rec.had_height_attr,
            rec.view_box,
            rec.injected_style,
            rec.resolved_size
        );
    }
    println!(
        "pagination: pages={}, fragments={}, avoid_pushes={:?}, orphan_header_pushes={:?}, repeated_thead_pages={:?}, split_inline={:?}, co_aligned_grid_flex_rows={}",
        plan.pages.len(),
        plan.fragments.len(),
        plan.diagnostics.pushed_avoid_nodes,
        plan.diagnostics.orphan_header_pushes,
        plan.diagnostics.repeated_thead_pages,
        plan.diagnostics.split_inline_nodes,
        plan.diagnostics.grid_flex_rows_co_aligned,
    );
    dump_color_probe(&doc, "hero-banner", ".hero-banner");
    dump_color_probe(&doc, "badge-emerald", ".badge-emerald");
    dump_color_probe(&doc, "callout-avoid", ".callout-avoid");
    dump_color_probe(&doc, "thead-th", "thead th");
}

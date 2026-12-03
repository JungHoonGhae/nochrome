use std::collections::HashMap;

use blitz_dom::{BaseDocument, CopyStyleGetters, NodeId};
use krilla::Data as KrillaData;
use krilla::Document;
use krilla::geom::{Path, PathBuilder, Point, Size, Transform};
use krilla::page::PageSettings;
use krilla::paint::{Fill, FillRule, Paint};
use krilla::surface::Surface;
use krilla::text::{Font as KrillaFont, GlyphId, KrillaGlyph, TextDirection};
use krilla_svg::{SurfaceExt as _, SvgSettings};
use parley::PositionedLayoutItem;

use crate::color::{SrgbColor, absolute_to_srgb};
use crate::page_rules::{ExtractedPagedCss, MarginContentPart, PT_PER_PX};
use crate::paginate::{BorderEdges, CornerRadii, FragmentKind, PaginationPlan, RectPx};
use crate::svg_sizing::serialize_svg_xml;

#[derive(Hash, PartialEq, Eq)]
struct FontCacheKey {
    data_id: u64,
    index: u32,
}

#[derive(Default)]
struct FontCache {
    fonts: HashMap<FontCacheKey, Option<KrillaFont>>,
    first_sans: Option<KrillaFont>,
    margin_font_ctx: Option<parley::FontContext>,
    margin_layout_ctx: parley::LayoutContext<()>,
}

impl FontCache {
    fn get_or_insert(&mut self, font: &parley::FontData) -> Option<KrillaFont> {
        let key = FontCacheKey {
            data_id: font.data.id(),
            index: font.index,
        };
        if let Some(cached) = self.fonts.get(&key) {
            return cached.clone();
        }
        let bytes: Vec<u8> = font.data.as_ref().to_vec();
        let data = KrillaData::from(bytes);
        let parsed = KrillaFont::new(data, font.index);
        if self.first_sans.is_none()
            && let Some(ref f) = parsed
        {
            self.first_sans = Some(f.clone());
            let collection = parley::fontique::Collection::new(parley::fontique::CollectionOptions {
                shared: false,
                system_fonts: false,
            });
            let mut fctx = parley::FontContext {
                collection,
                source_cache: Default::default(),
            };
            let families = fctx.collection.register_fonts(font.data.clone(), None);
            fctx.collection.set_generic_families(
                parley::fontique::GenericFamily::SansSerif,
                families.into_iter().map(|(fid, _)| fid),
            );
            self.margin_font_ctx = Some(fctx);
        }
        self.fonts.insert(key, parsed.clone());
        parsed
    }

    fn measure_margin_text_pt(&mut self, text: &str, font_size_pt: f32) -> f32 {
        if let Some(ref mut fctx) = self.margin_font_ctx {
            let mut builder = self.margin_layout_ctx.ranged_builder(fctx, text, 1.0, false);
            builder.push_default(parley::StyleProperty::FontSize(font_size_pt));
            let mut layout = builder.build(text);
            layout.break_all_lines(None);
            return layout.width();
        }
        text.chars().count() as f32 * font_size_pt * 0.45
    }
}

pub struct RenderOptions {
    pub draw_margin_boxes: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            draw_margin_boxes: true,
        }
    }
}

pub fn render_plan_to_pdf(
    doc: &BaseDocument,
    paged_css: &ExtractedPagedCss,
    plan: &PaginationPlan,
    options: &RenderOptions,
) -> Result<Vec<u8>, String> {
    let mut pdf_doc = Document::new();
    let mut font_cache = FontCache::default();
    let total_pages = plan.pages.len();

    for page_spec in &plan.pages {
        let page_w_pt = page_spec.width_px * PT_PER_PX;
        let page_h_pt = page_spec.height_px * PT_PER_PX;
        let settings = PageSettings::from_wh(page_w_pt, page_h_pt)
            .ok_or_else(|| format!("invalid page dimensions: {page_w_pt}x{page_h_pt}"))?;

        let mut page = pdf_doc.start_page_with(settings);
        let mut surface = page.surface();

        surface.push_transform(&Transform::from_translate(
            page_spec.margin_left_px * PT_PER_PX,
            page_spec.margin_top_px * PT_PER_PX,
        ));
        surface.push_transform(&Transform::from_scale(PT_PER_PX, PT_PER_PX));

        if let Some(clip) = build_rect_path(RectPx {
            x: -2.0,
            y: -2.0,
            w: page_spec.content_width_px + 4.0,
            h: page_spec.content_height_px + 4.0,
        }) {
            surface.push_clip_path(&clip, &FillRule::NonZero);
        } else {
            let fallback = build_rect_path(RectPx {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            })
            .unwrap();
            surface.push_clip_path(&fallback, &FillRule::NonZero);
        }

        for frag in plan
            .fragments
            .iter()
            .filter(|f| f.page_index == page_spec.page_index)
        {
            match &frag.kind {
                FragmentKind::BoxSlice {
                    bg_color,
                    borders,
                    radii,
                    draw_top,
                    draw_bottom,
                } => {
                    draw_box_slice(
                        &mut surface,
                        frag.rect,
                        *bg_color,
                        borders,
                        *radii,
                        *draw_top,
                        *draw_bottom,
                    );
                }
                FragmentKind::InlineLines {
                    line_range,
                    text_origin_x,
                    text_origin_y,
                } => {
                    draw_inline_lines(
                        &mut surface,
                        doc,
                        frag.node_id,
                        line_range.clone(),
                        *text_origin_x,
                        *text_origin_y,
                        &mut font_cache,
                    );
                }
                FragmentKind::Svg => {
                    draw_inline_svg(&mut surface, doc, frag.node_id, frag.rect);
                }
                FragmentKind::CollapsedTableBorders(grid) => {
                    draw_collapsed_table_grid(&mut surface, grid);
                }
            }
        }

        surface.pop(); // clip
        surface.pop(); // scale
        surface.pop(); // margin translate

        if options.draw_margin_boxes && !paged_css.margin_boxes.is_empty() {
            draw_page_margin_boxes(
                &mut surface,
                page_spec,
                total_pages,
                &paged_css.margin_boxes,
                &mut font_cache,
            );
        }

        surface.finish();
        page.finish();
    }

    pdf_doc
        .finish()
        .map_err(|e| format!("krilla serialization error: {e:?}"))
}

fn draw_box_slice(
    surface: &mut Surface,
    rect: RectPx,
    bg_color: SrgbColor,
    borders: &BorderEdges,
    radii: CornerRadii,
    draw_top: bool,
    draw_bottom: bool,
) {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }

    if bg_color.is_visible()
        && let Some(path) = build_rounded_rect_path(rect, radii)
    {
        surface.set_stroke(None);
        surface.set_fill(Some(Fill {
            paint: Paint::from(bg_color.to_krilla()),
            opacity: bg_color.krilla_opacity(),
            rule: FillRule::NonZero,
        }));
        surface.draw_path(&path);
    }

    let has_radii = radii.tl.0 > 0.0
        || radii.tr.0 > 0.0
        || radii.br.0 > 0.0
        || radii.bl.0 > 0.0;

    if has_radii
        && draw_top
        && draw_bottom
        && borders.top_w > 0.0
        && borders.top_color.is_visible()
    {
        let inner = RectPx {
            x: rect.x + borders.left_w,
            y: rect.y + borders.top_w,
            w: (rect.w - borders.left_w - borders.right_w).max(0.0),
            h: (rect.h - borders.top_w - borders.bottom_w).max(0.0),
        };
        let inner_radii = CornerRadii {
            tl: (
                (radii.tl.0 - borders.left_w).max(0.0),
                (radii.tl.1 - borders.top_w).max(0.0),
            ),
            tr: (
                (radii.tr.0 - borders.right_w).max(0.0),
                (radii.tr.1 - borders.top_w).max(0.0),
            ),
            br: (
                (radii.br.0 - borders.right_w).max(0.0),
                (radii.br.1 - borders.bottom_w).max(0.0),
            ),
            bl: (
                (radii.bl.0 - borders.left_w).max(0.0),
                (radii.bl.1 - borders.bottom_w).max(0.0),
            ),
        };
        if let Some(ring) = build_rounded_ring_path(rect, radii, inner, inner_radii) {
            surface.set_stroke(None);
            surface.set_fill(Some(Fill {
                paint: Paint::from(borders.top_color.to_krilla()),
                opacity: borders.top_color.krilla_opacity(),
                rule: FillRule::EvenOdd,
            }));
            surface.draw_path(&ring);
        }
        if borders.left_color != borders.top_color
            && borders.left_w > 0.0
            && borders.left_color.is_visible()
        {
            fill_rect(
                surface,
                RectPx {
                    x: rect.x,
                    y: rect.y,
                    w: borders.left_w,
                    h: rect.h,
                },
                borders.left_color,
            );
        }
        return;
    }

    if draw_top && borders.top_w > 0.0 && borders.top_color.is_visible() {
        fill_rect(
            surface,
            RectPx {
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: borders.top_w,
            },
            borders.top_color,
        );
    }
    if draw_bottom && borders.bottom_w > 0.0 && borders.bottom_color.is_visible() {
        fill_rect(
            surface,
            RectPx {
                x: rect.x,
                y: rect.y + rect.h - borders.bottom_w,
                w: rect.w,
                h: borders.bottom_w,
            },
            borders.bottom_color,
        );
    }
    if borders.left_w > 0.0 && borders.left_color.is_visible() {
        fill_rect(
            surface,
            RectPx {
                x: rect.x,
                y: rect.y,
                w: borders.left_w,
                h: rect.h,
            },
            borders.left_color,
        );
    }
    if borders.right_w > 0.0 && borders.right_color.is_visible() {
        fill_rect(
            surface,
            RectPx {
                x: rect.x + rect.w - borders.right_w,
                y: rect.y,
                w: borders.right_w,
                h: rect.h,
            },
            borders.right_color,
        );
    }
}

fn draw_collapsed_table_grid(surface: &mut Surface, grid: &crate::paginate::CollapsedTableGrid) {
    for &(y, x0, x1) in &grid.h_lines {
        fill_rect(
            surface,
            RectPx {
                x: x0,
                y,
                w: (x1 - x0).max(0.0),
                h: grid.border_y,
            },
            grid.color,
        );
    }
    for &(x, y0, y1) in &grid.v_lines {
        fill_rect(
            surface,
            RectPx {
                x,
                y: y0,
                w: grid.border_x,
                h: (y1 - y0).max(0.0),
            },
            grid.color,
        );
    }
}

fn draw_inline_lines(
    surface: &mut Surface,
    doc: &BaseDocument,
    node_id: NodeId,
    line_range: std::ops::Range<usize>,
    origin_x: f32,
    origin_y: f32,
    font_cache: &mut FontCache,
) {
    let Some(node) = doc.get_node(node_id) else {
        return;
    };
    let Some(el) = node.element_data() else {
        return;
    };
    let Some(text_layout) = el.inline_layout_data.as_deref() else {
        return;
    };
    let full_text = &text_layout.text;

    for (line_idx, line) in text_layout.layout.lines().enumerate() {
        if !line_range.contains(&line_idx) {
            continue;
        }

        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                continue;
            };
            let span_id = glyph_run.style().brush.id;
            if span_id == node_id {
                continue;
            }
            if let Some(span_styles) = doc.get_node(span_id).and_then(|n| n.primary_styles()) {
                let current = span_styles.clone_color();
                let bg = absolute_to_srgb(
                    span_styles
                        .get_background()
                        .background_color
                        .resolve_to_absolute(&current),
                );
                if bg.is_visible() {
                    let metrics = glyph_run.run().font_metrics();
                    let rx = origin_x + glyph_run.offset();
                    let rw = glyph_run.advance();
                    let baseline = origin_y + glyph_run.baseline();
                    fill_rect(
                        surface,
                        RectPx {
                            x: rx,
                            y: baseline - metrics.ascent,
                            w: rw,
                            h: metrics.ascent + metrics.descent,
                        },
                        bg,
                    );
                }
            }
        }

        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                continue;
            };
            let run = glyph_run.run();
            let font_size = run.font_size();
            if !font_size.is_finite() || font_size <= 0.0 {
                continue;
            }

            let Some(krilla_font) = font_cache.get_or_insert(run.font()) else {
                continue;
            };

            let span_id = glyph_run.style().brush.id;
            let text_color = doc
                .get_node(span_id)
                .and_then(|n| n.primary_styles())
                .map(|s| absolute_to_srgb(s.clone_color()))
                .unwrap_or(SrgbColor {
                    r: 0,
                    g: 0,
                    b: 0,
                    a: 1.0,
                });
            if !text_color.is_visible() {
                continue;
            }

            let run_range = run.text_range();
            let safe_start = run_range.start.min(full_text.len());
            let safe_end = run_range.end.min(full_text.len()).max(safe_start);
            let run_text = &full_text[safe_start..safe_end];

            let mut krilla_glyphs = Vec::new();
            for cluster in run.visual_clusters() {
                let cr = cluster.text_range();
                let rel_start = cr
                    .start
                    .saturating_sub(safe_start)
                    .min(run_text.len());
                let rel_end = cr
                    .end
                    .saturating_sub(safe_start)
                    .min(run_text.len())
                    .max(rel_start);

                for g in cluster.glyphs() {
                    krilla_glyphs.push(KrillaGlyph::new(
                        GlyphId::new(g.id),
                        g.advance / font_size,
                        g.x / font_size,
                        g.y / font_size,
                        0.0,
                        rel_start..rel_end,
                        None,
                    ));
                }
            }

            if krilla_glyphs.is_empty() {
                continue;
            }

            surface.set_stroke(None);
            surface.set_fill(Some(Fill {
                paint: Paint::from(text_color.to_krilla()),
                opacity: text_color.krilla_opacity(),
                rule: FillRule::NonZero,
            }));

            let start_pt = Point::from_xy(
                origin_x + glyph_run.offset(),
                origin_y + glyph_run.baseline(),
            );
            surface.draw_glyphs(
                start_pt,
                &krilla_glyphs,
                krilla_font,
                run_text,
                font_size,
                false,
            );
        }
    }
}

fn draw_inline_svg(surface: &mut Surface, doc: &BaseDocument, node_id: NodeId, rect: RectPx) {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let Some(svg_xml) = serialize_svg_xml(doc, node_id) else {
        return;
    };
    let opts = usvg::Options::default();
    let Ok(tree) = usvg::Tree::from_str(&svg_xml, &opts) else {
        return;
    };
    let Some(size) = Size::from_wh(rect.w, rect.h) else {
        return;
    };
    surface.push_transform(&Transform::from_translate(rect.x, rect.y));
    surface.draw_svg(&tree, size, SvgSettings::default());
    surface.pop();
}

fn draw_page_margin_boxes(
    surface: &mut Surface,
    page: &crate::paginate::PageSpec,
    total_pages: usize,
    rules: &[crate::page_rules::MarginBoxRule],
    font_cache: &mut FontCache,
) {
    let Some(font) = font_cache.first_sans.clone() else {
        return;
    };
    let page_num = page.page_index + 1;

    for rule in rules {
        let mut text = String::new();
        for part in &rule.content_parts {
            match part {
                MarginContentPart::Literal(s) => text.push_str(s),
                MarginContentPart::CounterPage => text.push_str(&page_num.to_string()),
                MarginContentPart::CounterPages => text.push_str(&total_pages.to_string()),
            }
        }
        if text.is_empty() {
            continue;
        }

        let font_size_pt = rule.font_size_px * PT_PER_PX;
        let color = SrgbColor {
            r: 100,
            g: 116,
            b: 139,
            a: 1.0,
        };
        surface.set_stroke(None);
        surface.set_fill(Some(Fill {
            paint: Paint::from(color.to_krilla()),
            opacity: color.krilla_opacity(),
            rule: FillRule::NonZero,
        }));

        let left_pt = page.margin_left_px * PT_PER_PX;
        let right_pt = (page.width_px - page.margin_right_px) * PT_PER_PX;
        let top_baseline_pt = (page.margin_top_px * 0.48) * PT_PER_PX;
        let bottom_baseline_pt =
            (page.height_px - page.margin_bottom_px * 0.38) * PT_PER_PX;

        let text_w_pt = font_cache.measure_margin_text_pt(&text, font_size_pt);
        let (x_pt, y_pt) = match rule.area.as_str() {
            "top-left" => (left_pt, top_baseline_pt),
            "top-center" => ((left_pt + right_pt - text_w_pt) * 0.5, top_baseline_pt),
            "top-right" => (right_pt - text_w_pt, top_baseline_pt),
            "bottom-left" => (left_pt, bottom_baseline_pt),
            "bottom-center" => ((left_pt + right_pt - text_w_pt) * 0.5, bottom_baseline_pt),
            "bottom-right" => (right_pt - text_w_pt, bottom_baseline_pt),
            _ => continue,
        };

        surface.draw_text(
            Point::from_xy(x_pt, y_pt),
            font.clone(),
            font_size_pt,
            &text,
            false,
            TextDirection::Auto,
        );
    }
}

fn fill_rect(surface: &mut Surface, rect: RectPx, color: SrgbColor) {
    if rect.w <= 0.0 || rect.h <= 0.0 || !color.is_visible() {
        return;
    }
    if let Some(path) = build_rect_path(rect) {
        surface.set_stroke(None);
        surface.set_fill(Some(Fill {
            paint: Paint::from(color.to_krilla()),
            opacity: color.krilla_opacity(),
            rule: FillRule::NonZero,
        }));
        surface.draw_path(&path);
    }
}

fn build_rect_path(r: RectPx) -> Option<Path> {
    if r.w <= 0.0 || r.h <= 0.0 {
        return None;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(r.x, r.y);
    pb.line_to(r.x + r.w, r.y);
    pb.line_to(r.x + r.w, r.y + r.h);
    pb.line_to(r.x, r.y + r.h);
    pb.close();
    pb.finish()
}

fn push_rounded_rect_subpath(pb: &mut PathBuilder, r: RectPx, radii: CornerRadii) {
    const K: f32 = 0.5522848;
    let x0 = r.x;
    let y0 = r.y;
    let x1 = r.x + r.w;
    let y1 = r.y + r.h;

    let (tlx, tly) = (radii.tl.0.min(r.w * 0.5), radii.tl.1.min(r.h * 0.5));
    let (trx, try_) = (radii.tr.0.min(r.w * 0.5), radii.tr.1.min(r.h * 0.5));
    let (brx, bry) = (radii.br.0.min(r.w * 0.5), radii.br.1.min(r.h * 0.5));
    let (blx, bly) = (radii.bl.0.min(r.w * 0.5), radii.bl.1.min(r.h * 0.5));

    pb.move_to(x0 + tlx, y0);
    pb.line_to(x1 - trx, y0);
    if trx > 0.0 || try_ > 0.0 {
        pb.cubic_to(
            x1 - trx * (1.0 - K),
            y0,
            x1,
            y0 + try_ * (1.0 - K),
            x1,
            y0 + try_,
        );
    }
    pb.line_to(x1, y1 - bry);
    if brx > 0.0 || bry > 0.0 {
        pb.cubic_to(
            x1,
            y1 - bry * (1.0 - K),
            x1 - brx * (1.0 - K),
            y1,
            x1 - brx,
            y1,
        );
    }
    pb.line_to(x0 + blx, y1);
    if blx > 0.0 || bly > 0.0 {
        pb.cubic_to(
            x0 + blx * (1.0 - K),
            y1,
            x0,
            y1 - bly * (1.0 - K),
            x0,
            y1 - bly,
        );
    }
    pb.line_to(x0, y0 + tly);
    if tlx > 0.0 || tly > 0.0 {
        pb.cubic_to(
            x0,
            y0 + tly * (1.0 - K),
            x0 + tlx * (1.0 - K),
            y0,
            x0 + tlx,
            y0,
        );
    }
    pb.close();
}

fn build_rounded_rect_path(r: RectPx, radii: CornerRadii) -> Option<Path> {
    if r.w <= 0.0 || r.h <= 0.0 {
        return None;
    }
    if radii.tl == (0.0, 0.0)
        && radii.tr == (0.0, 0.0)
        && radii.br == (0.0, 0.0)
        && radii.bl == (0.0, 0.0)
    {
        return build_rect_path(r);
    }
    let mut pb = PathBuilder::new();
    push_rounded_rect_subpath(&mut pb, r, radii);
    pb.finish()
}

fn build_rounded_ring_path(
    outer: RectPx,
    outer_r: CornerRadii,
    inner: RectPx,
    inner_r: CornerRadii,
) -> Option<Path> {
    if outer.w <= 0.0 || outer.h <= 0.0 {
        return None;
    }
    let mut pb = PathBuilder::new();
    push_rounded_rect_subpath(&mut pb, outer, outer_r);
    if inner.w > 0.0 && inner.h > 0.0 {
        push_rounded_rect_subpath(&mut pb, inner, inner_r);
    }
    pb.finish()
}

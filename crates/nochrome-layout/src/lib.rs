//! Blitz DOM / Stylo / Taffy / Parley adapter seam.
//!
//! This is the only runtime crate in the workspace that depends on `blitz-dom`,
//! `blitz-html`, `stylo`, `parley`, or `taffy`. All outputs are converted into
//! engine-agnostic `nochrome-ir` types before leaving this crate.

mod color;
mod extract;
mod fonts;
mod net;
mod page_rules;
mod paint_extract;
mod svg_sizing;
mod table_layout;

use std::sync::Arc;
use std::time::Instant;

use blitz_dom::{BaseDocument, DocumentConfig, StyleThreading, local_name};
use blitz_html::HtmlDocument;
use blitz_traits::shell::Viewport;
use nochrome_ir::{InternalWarning, LayoutDocument};
use style::media_queries::MediaType;
use thiserror::Error;

pub use fonts::{FontRegistry, FontRegistryConfig, FontRegistrySource};
use net::NochromeNetProvider;
pub use net::{
    LayoutResourceError, LayoutResourceFetcher, LayoutResourceKind, LayoutResourceRequest,
    LayoutResourceResponse,
};
use page_rules::{PageCssInput, extract_via_cssparser, resolve_node_break_hints};
use svg_sizing::prepare_svg_sizing;

const MAX_NET_DRAIN_PASSES: usize = 32;

/// CSS `@media` mode evaluated during layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutMediaType {
    Print,
    Screen,
}

/// Parameters controlling a single HTML+CSS layout pass.
pub struct LayoutRequest<'a> {
    pub html: &'a str,
    pub base_url: Option<String>,
    pub media: LayoutMediaType,
    pub default_page_width_px: f32,
    pub default_page_height_px: f32,
    pub default_margins_px: [f32; 4],
    pub prefer_css_page_size: bool,
    pub explicit_margins: bool,
    pub scale: f32,
    pub resource_fetcher: Arc<dyn LayoutResourceFetcher>,
}

/// Statistics and IR output returned by [`layout_html`].
pub struct LayoutOutput {
    pub document: LayoutDocument,
    pub warnings: Vec<InternalWarning>,
    pub parse_ms: f64,
    pub layout_ms: f64,
    pub assets_loaded: u32,
    pub assets_blocked: u32,
    pub assets_failed: u32,
}

/// Errors returned by [`FontRegistry::new`] or [`layout_html`].
#[derive(Debug, Error)]
pub enum LayoutError {
    #[error("font initialization or loading failed: {reason}")]
    FontLoad { reason: String },
    #[error("HTML/CSS layout failed: {reason}")]
    LayoutFailed { reason: String },
}

/// Parses HTML+CSS, resolves external resources and `@page`/fragmentation hints,
/// computes Taffy + Parley layout, and produces a [`LayoutDocument`].
pub fn layout_html(
    fonts: &FontRegistry,
    req: LayoutRequest<'_>,
) -> Result<LayoutOutput, LayoutError> {
    let media = match req.media {
        LayoutMediaType::Print => MediaType::print(),
        LayoutMediaType::Screen => MediaType::screen(),
    };
    let net_provider = Arc::new(NochromeNetProvider::new(req.resource_fetcher));

    let t_parse0 = Instant::now();
    let cfg = DocumentConfig {
        font_ctx: Some(fonts.clone_font_context()),
        media_type: Some(media.clone()),
        style_threading: StyleThreading::Sequential,
        net_provider: Some(net_provider.clone()),
        base_url: req.base_url,
        ..Default::default()
    };
    let mut doc: BaseDocument = HtmlDocument::from_html(req.html, cfg).into();
    doc.set_media_type(media);

    // Drain synchronous/cascading stylesheet -> @import -> @font-face events.
    for _ in 0..MAX_NET_DRAIN_PASSES {
        let active = net_provider.take_activity();
        doc.handle_messages();
        if !active && !doc.has_pending_critical_resources() {
            break;
        }
    }
    let parse_ms = t_parse0.elapsed().as_secs_f64() * 1000.0;

    let mut css_blocks = collect_style_blocks(&doc);
    css_blocks.extend(net_provider.take_stylesheets());

    let page_input = PageCssInput {
        default_width_px: req.default_page_width_px,
        default_height_px: req.default_page_height_px,
        default_margins_px: req.default_margins_px,
        prefer_css_page_size: req.prefer_css_page_size,
        explicit_margins: req.explicit_margins,
        media_is_print: req.media == LayoutMediaType::Print,
    };
    let paged_css = extract_via_cssparser(&css_blocks, &page_input);

    let first_page = paged_css.page_rules.spec_for_page(0);
    let inv_scale = if req.scale.is_finite() && req.scale > 0.0 {
        1.0 / req.scale
    } else {
        1.0
    };
    let content_w_px = (first_page.content_width_px() * inv_scale).round().max(1.0) as u32;
    let content_h_px = (first_page.content_height_px() * inv_scale)
        .round()
        .max(1.0) as u32;

    doc.set_viewport(Viewport::new(
        content_w_px,
        content_h_px,
        1.0,
        Default::default(),
    ));
    prepare_svg_sizing(&mut doc);

    let t_layout0 = Instant::now();
    doc.resolve(0.0);
    table_layout::calibrate_tables(&mut doc);
    let break_hints = resolve_node_break_hints(&doc, &paged_css);
    let layout_ir =
        extract::extract_layout_document(&doc, paged_css.page_rules, &break_hints, fonts);
    let layout_ms = t_layout0.elapsed().as_secs_f64() * 1000.0;

    let net_stats = net_provider.stats();
    Ok(LayoutOutput {
        document: layout_ir,
        warnings: net_provider.take_warnings(),
        parse_ms,
        layout_ms,
        assets_loaded: net_stats.assets_loaded,
        assets_blocked: net_stats.assets_blocked,
        assets_failed: net_stats.assets_failed,
    })
}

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

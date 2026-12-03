use crate::PX_PER_MM;
use crate::geometry::{BorderEdges, ColorRgba};
use crate::layout::FontBlobRef;

/// CSS fragmentation break mode (`break-inside`, `break-before`, `break-after`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakMode {
    Auto,
    Avoid,
    Page,
}

/// Per-node CSS fragmentation hints resolved before pagination.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NodeBreakHints {
    pub break_inside: Option<BreakMode>,
    pub break_before: Option<BreakMode>,
    pub break_after: Option<BreakMode>,
}

/// CSS counter formatting style for `counter(page, <style>)` / `counter(pages, <style>)`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CounterStyle {
    #[default]
    Decimal,
    LowerRoman,
    UpperRoman,
    LowerAlpha,
    UpperAlpha,
}

/// Horizontal text alignment inside an `@page` margin box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarginTextAlign {
    Left,
    Center,
    Right,
}

/// Vertical alignment inside an `@page` margin box band.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MarginVerticalAlign {
    Top,
    #[default]
    Middle,
    Bottom,
}

/// Edge insets (padding) in CSS pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EdgeInsetsPx {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

/// Token inside a CSS `@page` margin-box `content` declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarginContentPart {
    Literal(String),
    CounterPage,
    CounterPages,
    CounterPageFormatted(CounterStyle),
    CounterPagesFormatted(CounterStyle),
}

/// Parsed `@top-*` / `@bottom-*` margin box rule inside `@page` or `@page :first`.
#[derive(Debug, Clone, PartialEq)]
pub struct MarginBoxRule {
    pub area: String,
    pub suppress: bool,
    pub content_parts: Vec<MarginContentPart>,
    pub font_families: Vec<String>,
    pub font_size_px: f32,
    pub font_weight: u16,
    pub italic: bool,
    pub color: ColorRgba,
    pub text_align: Option<MarginTextAlign>,
    pub vertical_align: MarginVerticalAlign,
    pub padding: EdgeInsetsPx,
    pub borders: BorderEdges,
    pub bg_color: ColorRgba,
    pub font_chain: Vec<FontBlobRef>,
}

impl Default for MarginBoxRule {
    fn default() -> Self {
        Self {
            area: String::new(),
            suppress: false,
            content_parts: Vec::new(),
            font_families: Vec::new(),
            font_size_px: 11.0,
            font_weight: 400,
            italic: false,
            color: ColorRgba::BLACK,
            text_align: None,
            vertical_align: MarginVerticalAlign::Middle,
            padding: EdgeInsetsPx::default(),
            borders: BorderEdges::ZERO,
            bg_color: ColorRgba::TRANSPARENT,
            font_chain: Vec::new(),
        }
    }
}

/// Resolves effective margin boxes for 0-based `page_index` by merging default `@page`
/// rules with `@page :first` overrides on Page 1.
pub fn resolve_margin_boxes_for_page(
    default_boxes: &[MarginBoxRule],
    first_page_boxes: &[MarginBoxRule],
    page_index: usize,
) -> Vec<MarginBoxRule> {
    let mut resolved: Vec<MarginBoxRule> = default_boxes
        .iter()
        .filter(|r| !r.suppress)
        .cloned()
        .collect();

    if page_index == 0 && !first_page_boxes.is_empty() {
        for ovr in first_page_boxes {
            resolved.retain(|r| r.area != ovr.area);
            if !ovr.suppress {
                resolved.push(ovr.clone());
            }
        }
    }

    resolved
}

/// Resolved physical dimensions and margins for a page box in CSS pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct PageBoxSpec {
    pub width_px: f32,
    pub height_px: f32,
    pub margin_top_px: f32,
    pub margin_right_px: f32,
    pub margin_bottom_px: f32,
    pub margin_left_px: f32,
}

impl Default for PageBoxSpec {
    fn default() -> Self {
        Self {
            width_px: 210.0 * PX_PER_MM,
            height_px: 297.0 * PX_PER_MM,
            margin_top_px: 0.0,
            margin_right_px: 0.0,
            margin_bottom_px: 0.0,
            margin_left_px: 0.0,
        }
    }
}

impl PageBoxSpec {
    /// Content-area width after subtracting left and right page margins (clamped to `>= 1.0`).
    #[inline]
    pub fn content_width_px(&self) -> f32 {
        (self.width_px - self.margin_left_px - self.margin_right_px).max(1.0)
    }

    /// Content-area height after subtracting top and bottom page margins (clamped to `>= 1.0`).
    #[inline]
    pub fn content_height_px(&self) -> f32 {
        (self.height_px - self.margin_top_px - self.margin_bottom_px).max(1.0)
    }

    /// Snaps the page box to match Blink/Chromium `@page` integer CSS-pixel geometry:
    /// `margin_left_px` / `margin_top_px` round to integer CSS pixels while preserving
    /// `(width_px - raw_ml - raw_mr).round()` and `(height_px - raw_mt - raw_mb).round()`.
    #[inline]
    pub fn snap_margins(&mut self) {
        let content_w = (self.width_px - self.margin_left_px - self.margin_right_px)
            .round()
            .max(1.0);
        let content_h = (self.height_px - self.margin_top_px - self.margin_bottom_px)
            .round()
            .max(1.0);
        self.margin_top_px = self.margin_top_px.round();
        self.margin_left_px = self.margin_left_px.round();
        self.margin_right_px = (self.width_px - self.margin_left_px - content_w).max(0.0);
        self.margin_bottom_px = (self.height_px - self.margin_top_px - content_h).max(0.0);
    }
}

/// Resolved `@page` rule set covering default pages, `@page :first`, and margin boxes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageRuleSet {
    pub default_page: PageBoxSpec,
    pub first_page: Option<PageBoxSpec>,
    pub margin_boxes: Vec<MarginBoxRule>,
    pub first_page_margin_boxes: Vec<MarginBoxRule>,
    pub page_rule_count: usize,
}

impl PageRuleSet {
    /// Returns the page specification applicable to 0-based `page_index`.
    #[inline]
    pub fn spec_for_page(&self, page_index: usize) -> &PageBoxSpec {
        if page_index == 0 {
            self.first_page.as_ref().unwrap_or(&self.default_page)
        } else {
            &self.default_page
        }
    }

    /// Returns active margin boxes for 0-based `page_index` with `@page :first` overrides applied.
    pub fn margin_boxes_for_page(&self, page_index: usize) -> Vec<MarginBoxRule> {
        resolve_margin_boxes_for_page(
            &self.margin_boxes,
            &self.first_page_margin_boxes,
            page_index,
        )
    }
}

use crate::PX_PER_MM;
use crate::geometry::ColorRgba;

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

/// Token inside a CSS `@page` margin-box `content` declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarginContentPart {
    Literal(String),
    CounterPage,
    CounterPages,
}

/// Parsed `@top-*` / `@bottom-*` margin box rule inside `@page`.
#[derive(Debug, Clone, PartialEq)]
pub struct MarginBoxRule {
    pub area: String,
    pub content_parts: Vec<MarginContentPart>,
    pub font_size_px: f32,
    pub color: ColorRgba,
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
}

/// Resolved `@page` rule set covering default pages, `@page :first`, and margin boxes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageRuleSet {
    pub default_page: PageBoxSpec,
    pub first_page: Option<PageBoxSpec>,
    pub margin_boxes: Vec<MarginBoxRule>,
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
}

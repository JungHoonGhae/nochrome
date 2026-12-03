use std::ops::Range;

use crate::geometry::{
    Affine2D, BackgroundGradientIr, BorderEdges, BoxShadowIr, ColorRgba, CornerRadii, RectPx,
};
use crate::layout::{DocumentMetadataIr, FontBlobRef, InlineLayoutIr, IrNodeId};
use crate::page::{MarginBoxRule, resolve_margin_boxes_for_page};

/// Collapsed table border grid lines in page-content coordinates.
#[derive(Debug, Clone)]
pub struct CollapsedTableGrid {
    pub h_lines: Vec<(f32, f32, f32)>,
    pub v_lines: Vec<(f32, f32, f32)>,
    pub border_x: f32,
    pub border_y: f32,
    pub color: ColorRgba,
}

/// Paint primitive assigned to a specific page.
#[derive(Debug, Clone)]
pub enum FragmentKind {
    BoxSlice {
        bg_color: ColorRgba,
        borders: BorderEdges,
        radii: CornerRadii,
        gradients: Vec<BackgroundGradientIr>,
        box_shadows: Vec<BoxShadowIr>,
        draw_top: bool,
        draw_bottom: bool,
    },
    InlineLines {
        inline_id: usize,
        line_range: Range<usize>,
        text_origin_x: f32,
        text_origin_y: f32,
    },
    Svg {
        svg_id: usize,
    },
    CollapsedTableBorders(CollapsedTableGrid),
    PushOpacity {
        opacity: f32,
    },
    PushTransform {
        matrix: Affine2D,
    },
    PushClip {
        radii: CornerRadii,
    },
    PopLayer,
}

/// Fragment emitted onto a single page during pagination.
#[derive(Debug, Clone)]
pub struct PageFragment {
    pub page_index: usize,
    pub rect: RectPx,
    pub node_id: IrNodeId,
    pub kind: FragmentKind,
}

/// Physical dimensions and margins for an emitted PDF page in CSS pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct PageSpec {
    pub page_index: usize,
    pub width_px: f32,
    pub height_px: f32,
    pub margin_top_px: f32,
    pub margin_right_px: f32,
    pub margin_bottom_px: f32,
    pub margin_left_px: f32,
    pub content_width_px: f32,
    pub content_height_px: f32,
}

/// Internal counters recorded during pagination for testing and diagnostics.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PaginationDiagnostics {
    pub pushed_avoid_nodes: Vec<(IrNodeId, usize, usize)>,
    pub orphan_header_pushes: Vec<(IrNodeId, usize, usize)>,
    pub repeated_thead_pages: Vec<usize>,
    pub split_inline_nodes: Vec<(IrNodeId, usize, Vec<usize>)>,
    pub grid_flex_rows_co_aligned: usize,
}

/// Complete paginated plan passed from `nochrome-paginate` to `nochrome-pdf`.
#[derive(Debug, Clone, Default)]
pub struct PaginatedDocument {
    pub pages: Vec<PageSpec>,
    pub fragments: Vec<PageFragment>,
    pub margin_boxes: Vec<MarginBoxRule>,
    pub first_page_margin_boxes: Vec<MarginBoxRule>,
    pub inline_layouts: Vec<InlineLayoutIr>,
    pub svg_sources: Vec<String>,
    pub metadata: DocumentMetadataIr,
    pub margin_font_fallback: Option<FontBlobRef>,
    pub diagnostics: PaginationDiagnostics,
}

impl PaginatedDocument {
    /// Returns active margin boxes for 0-based `page_index`, applying `@page :first` overrides.
    pub fn margin_boxes_for_page(&self, page_index: usize) -> Vec<MarginBoxRule> {
        resolve_margin_boxes_for_page(
            &self.margin_boxes,
            &self.first_page_margin_boxes,
            page_index,
        )
    }
}

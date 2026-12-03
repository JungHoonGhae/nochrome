use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use crate::geometry::{BorderEdges, ColorRgba, CornerRadii, NodeVisualEffects};
use crate::page::{EdgeInsetsPx, NodeBreakHints, PageRuleSet};

/// Stable index of a node inside [`LayoutDocument::nodes`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IrNodeId(pub usize);

/// Shared byte backing for font resources, passed zero-copy from layout to PDF.
#[derive(Clone)]
pub struct SharedFontBytes(pub Arc<dyn AsRef<[u8]> + Send + Sync>);

impl SharedFontBytes {
    /// Returns the underlying font bytes as a slice.
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_ref().as_ref()
    }

    /// Clones the inner `Arc` for zero-copy sharing with the PDF backend.
    #[inline]
    pub fn clone_arc(&self) -> Arc<dyn AsRef<[u8]> + Send + Sync> {
        Arc::clone(&self.0)
    }
}

impl fmt::Debug for SharedFontBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedFontBytes")
            .field("len", &self.as_bytes().len())
            .finish()
    }
}

/// Reference to a font face and variation instance used by a shaped text run.
#[derive(Debug, Clone)]
pub struct FontBlobRef {
    pub blob_id: u64,
    pub bytes: SharedFontBytes,
    pub face_index: u32,
    pub normalized_coords: Vec<i16>,
    pub synthesis_coords: Vec<([u8; 4], f32)>,
    pub skew_deg: Option<f32>,
    pub embolden: bool,
}

impl PartialEq for FontBlobRef {
    fn eq(&self, other: &Self) -> bool {
        self.blob_id == other.blob_id
            && self.face_index == other.face_index
            && self.normalized_coords == other.normalized_coords
            && self.synthesis_coords == other.synthesis_coords
            && self.skew_deg == other.skew_deg
            && self.embolden == other.embolden
    }
}

/// Positioned glyph with em-normalized metrics and UTF-8 byte offsets into the run text.
#[derive(Debug, Clone)]
pub struct ShapedGlyphIr {
    pub id: u32,
    pub x_advance_em: f32,
    pub x_offset_em: f32,
    pub y_offset_em: f32,
    pub text_range: Range<usize>,
    pub is_missing: bool,
    pub sample_char: Option<char>,
}

/// Single shaped glyph run within an inline line.
#[derive(Debug, Clone)]
pub struct InlineRunIr {
    pub font: FontBlobRef,
    pub font_size: f32,
    pub color: ColorRgba,
    pub offset_x: f32,
    pub baseline_y: f32,
    pub advance: f32,
    pub text: String,
    pub glyphs: Vec<ShapedGlyphIr>,
}

/// Background rectangle behind an inline `<span>` run, relative to the inline text origin.
#[derive(Debug, Clone, Copy)]
pub struct InlineSpanBgIr {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: ColorRgba,
}

/// Single visual line of shaped text inside an inline formatting context.
#[derive(Debug, Clone)]
pub struct InlineLineIr {
    pub block_min_coord: f32,
    pub block_max_coord: f32,
    pub span_backgrounds: Vec<InlineSpanBgIr>,
    pub runs: Vec<InlineRunIr>,
    pub inline_boxes: Vec<IrNodeId>,
}

/// Extracted inline text layout with per-line block bounds.
#[derive(Debug, Clone)]
pub struct InlineLayoutIr {
    pub lines: Vec<InlineLineIr>,
    pub text_offset_x: f32,
    pub text_offset_y: f32,
    pub padding_bottom: f32,
}

/// Semantic table row group classification (`<thead>`, `<tbody>`, `<tfoot>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableRowGroupKind {
    Header,
    Body,
    Footer,
}

/// Cell payload inside a laid-out table cell.
#[derive(Debug, Clone)]
pub enum TableCellContent {
    Inline(usize),
    Blocks(Vec<IrNodeId>),
}

/// Extracted cell geometry and styling inside a table.
#[derive(Debug, Clone)]
pub struct TableCellIr {
    pub node_id: IrNodeId,
    pub row_index: u16,
    pub col_start: u16,
    pub col_span: u16,
    pub row_span: u16,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub bg_color: ColorRgba,
    pub borders: BorderEdges,
    pub radii: CornerRadii,
    pub effects: NodeVisualEffects,
    pub content: TableCellContent,
    pub content_offset_x: f32,
    pub content_offset_y: f32,
}

/// Extracted table row metadata.
#[derive(Debug, Clone, Copy)]
pub struct TableRowIr {
    pub node_id: IrNodeId,
    pub group: TableRowGroupKind,
    pub row_bg: ColorRgba,
    pub borders: BorderEdges,
}

/// Complete extracted table layout geometry.
#[derive(Debug, Clone)]
pub struct TableLayoutIr {
    pub row_tracks: Vec<(f32, f32)>,
    pub col_tracks: Vec<(f32, f32)>,
    pub collapsed: bool,
    pub border_x: f32,
    pub border_y: f32,
    pub unrounded_y_delta: f32,
    pub collapse_border_color: ColorRgba,
    pub outer_hidden_top: bool,
    pub outer_hidden_bottom: bool,
    pub outer_hidden_left: bool,
    pub outer_hidden_right: bool,
    pub rows: Vec<TableRowIr>,
    pub cells: Vec<TableCellIr>,
}

/// Decoded RGBA8 raster bitmap extracted for PDF image XObject embedding.
#[derive(Debug, Clone)]
pub struct RasterImageIr {
    pub width: u32,
    pub height: u32,
    pub rgba8: Arc<Vec<u8>>,
}

/// Shape of a synthesized bullet marker (`list-style-type: disc | circle | square`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulletShape {
    Disc,
    Circle,
    Square,
}

/// Payload for an outside CSS `::marker` on a `display: list-item` element.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ListMarkerKindIr {
    Bullet(BulletShape),
    Text { inline_id: usize, width: f32 },
}

/// Extracted outside `::marker` geometry attached to a `LayoutNode`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ListMarkerIr {
    pub kind: ListMarkerKindIr,
    pub color: ColorRgba,
    pub font_size_px: f32,
    pub baseline_y: f32,
}

/// Kind-specific payload of a laid-out DOM node.
#[derive(Debug, Clone)]
pub enum LayoutNodeKind {
    Block {
        children: Vec<IrNodeId>,
        paints_own_box: bool,
    },
    FlexOrGrid {
        children: Vec<IrNodeId>,
        paints_own_box: bool,
    },
    InlineRoot {
        inline_id: usize,
    },
    Table(TableLayoutIr),
    Svg {
        svg_id: usize,
    },
    RasterImage {
        image_id: usize,
        content_inset: EdgeInsetsPx,
    },
}

/// Single node in the laid-out IR tree.
#[derive(Debug, Clone)]
pub struct LayoutNode {
    pub id: IrNodeId,
    pub location_x: f32,
    pub location_y: f32,
    pub width: f32,
    pub height: f32,
    pub bg_color: ColorRgba,
    pub borders: BorderEdges,
    pub radii: CornerRadii,
    pub effects: NodeVisualEffects,
    pub break_hints: NodeBreakHints,
    /// Collapsed positive top margin preserved when a forced `break-before: page` starts a fresh page.
    pub forced_break_top_margin: f32,
    pub list_marker: Option<ListMarkerIr>,
    pub kind: LayoutNodeKind,
}

/// Metadata scraped from HTML `<title>` and `<html lang>`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentMetadataIr {
    pub title: Option<String>,
    pub language: Option<String>,
}

/// Full engine-agnostic layout output ready for pagination.
#[derive(Debug, Clone, Default)]
pub struct LayoutDocument {
    pub root: Option<IrNodeId>,
    pub nodes: Vec<LayoutNode>,
    pub inline_layouts: Vec<InlineLayoutIr>,
    pub svg_sources: Vec<String>,
    pub raster_images: Vec<RasterImageIr>,
    pub page_rules: PageRuleSet,
    pub metadata: DocumentMetadataIr,
    pub margin_font_fallback: Option<FontBlobRef>,
}

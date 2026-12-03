//! Engine-agnostic intermediate representation (IR) shared across layout,
//! pagination, PDF emission, and the core orchestration facade.

pub mod diagnostics;
pub mod geometry;
pub mod layout;
pub mod page;
pub mod paginated;

pub const PX_PER_INCH: f32 = 96.0;
pub const PT_PER_INCH: f32 = 72.0;
pub const MM_PER_INCH: f32 = 25.4;
pub const PX_PER_PT: f32 = PX_PER_INCH / PT_PER_INCH;
pub const PT_PER_PX: f32 = PT_PER_INCH / PX_PER_INCH;
pub const PX_PER_MM: f32 = PX_PER_INCH / MM_PER_INCH;

pub use diagnostics::{InternalWarning, InternalWarningCode};
pub use geometry::{
    Affine2D, BackgroundGradientIr, BorderEdges, BorderStyleKind, BoxShadowIr, ColorRgba,
    CornerRadii, GradientStopIr, NodeVisualEffects, RectPx, TransformIr,
};
pub use layout::{
    BulletShape, DocumentMetadataIr, FontBlobRef, InlineLayoutIr, InlineLineIr, InlineRunIr,
    InlineSpanBgIr, IrNodeId, LayoutDocument, LayoutNode, LayoutNodeKind, ListMarkerIr,
    ListMarkerKindIr, RasterImageIr, ShapedGlyphIr, SharedFontBytes, TableCellContent, TableCellIr,
    TableLayoutIr, TableRowGroupKind, TableRowIr,
};
pub use page::{
    BreakMode, CounterStyle, EdgeInsetsPx, MarginBoxRule, MarginContentPart, MarginTextAlign,
    MarginVerticalAlign, NodeBreakHints, PageBoxSpec, PageRuleSet, resolve_margin_boxes_for_page,
};
pub use paginated::{
    CollapsedBorderSegment, CollapsedTableGrid, FragmentKind, PageFragment, PageSpec,
    PaginatedDocument, PaginationDiagnostics,
};

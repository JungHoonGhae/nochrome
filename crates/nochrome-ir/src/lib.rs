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
pub use geometry::{BorderEdges, ColorRgba, CornerRadii, RectPx};
pub use layout::{
    DocumentMetadataIr, FontBlobRef, InlineLayoutIr, InlineLineIr, InlineRunIr, InlineSpanBgIr,
    IrNodeId, LayoutDocument, LayoutNode, LayoutNodeKind, ShapedGlyphIr, SharedFontBytes,
    TableCellContent, TableCellIr, TableLayoutIr, TableRowGroupKind, TableRowIr,
};
pub use page::{
    BreakMode, MarginBoxRule, MarginContentPart, NodeBreakHints, PageBoxSpec, PageRuleSet,
};
pub use paginated::{
    CollapsedTableGrid, FragmentKind, PageFragment, PageSpec, PaginatedDocument,
    PaginationDiagnostics,
};

//! Public Rust facade for the `nochrome` HTML+CSS to PDF engine.
//!
//! This crate intentionally exposes a small, deep interface (`Renderer`, `RenderOptions`,
//! `ResourcePolicy`, `ResourceLoader`, `RenderOutput`, `RenderError`) and keeps all
//! upstream DOM, CSS, layout, pagination, and PDF types completely internal.

mod error;
mod options;
mod renderer;
mod report;
mod resource;

pub use error::{ErrorCode, RenderError};
pub use options::{
    CreationDate, FontConfig, FontSource, Margins, MediaType, Orientation, PageSize, PdfDateTime,
    PdfMetadata, PdfOptions, RenderOptions, RendererConfig, parse_length_pt,
};
pub use renderer::{Renderer, render_file, render_html};
pub use report::{PageInfo, RenderOutput, RenderReport, RenderStats, RenderWarning, WarningCode};
pub use resource::{
    RemoteAccess, ResourceError, ResourceKind, ResourceLoader, ResourcePolicy, ResourceRequest,
    ResourceResponse,
};

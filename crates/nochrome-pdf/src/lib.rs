//! Krilla / krilla-svg PDF emission adapter over [`nochrome_ir::PaginatedDocument`].
//!
//! This is the only crate in the workspace that depends on `krilla` or `krilla-svg`.
//! It isolates `skrifa 0.42` / `usvg 0.47` behind pure `nochrome-ir` byte slices.

mod font;
mod render;

use nochrome_ir::{InternalWarning, PaginatedDocument};
use thiserror::Error;

pub use font::{
    FontCache, PdfFontKey, build_font_key, invert_avar_segment_map, resolve_variation_coords,
};

/// PDF creation timestamp components in UTC/offset format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PdfDateTimeIr {
    pub year: u16,
    pub month: Option<u8>,
    pub day: Option<u8>,
    pub hour: Option<u8>,
    pub minute: Option<u8>,
    pub second: Option<u8>,
    pub utc_offset_hour: Option<i8>,
    pub utc_offset_minute: u8,
}

/// PDF document metadata passed into `krilla::Metadata`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PdfMetadataIr {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Vec<String>,
    pub creator: Option<String>,
    pub producer: Option<String>,
    pub language: Option<String>,
    pub creation_date: Option<PdfDateTimeIr>,
    pub document_id: Option<String>,
}

/// PDF serialization and painting options for [`emit_pdf`].
#[derive(Debug, Clone)]
pub struct PdfEmitOptions {
    pub compress: bool,
    pub xmp_metadata: bool,
    pub pretty: bool,
    pub print_background: bool,
    pub draw_margin_boxes: bool,
    pub scale: f32,
    pub metadata: PdfMetadataIr,
}

impl Default for PdfEmitOptions {
    fn default() -> Self {
        Self {
            compress: true,
            xmp_metadata: false,
            pretty: false,
            print_background: true,
            draw_margin_boxes: true,
            scale: 1.0,
            metadata: PdfMetadataIr::default(),
        }
    }
}

/// Output bytes and diagnostics returned by [`emit_pdf`].
#[derive(Debug, Clone)]
pub struct PdfEmitOutput {
    pub pdf: Vec<u8>,
    pub fonts_used: Vec<String>,
    pub warnings: Vec<InternalWarning>,
}

/// Errors returned by [`emit_pdf`].
#[derive(Debug, Error)]
pub enum PdfEmitError {
    #[error("PDF encoding failed: {reason}")]
    Encode { reason: String },
}

/// Emits a paginated IR document to PDF bytes using `krilla` and `krilla-svg`.
pub fn emit_pdf(
    doc: &PaginatedDocument,
    options: &PdfEmitOptions,
) -> Result<PdfEmitOutput, PdfEmitError> {
    render::render_paginated_to_pdf(doc, options)
}

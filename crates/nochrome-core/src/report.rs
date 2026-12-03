use nochrome_ir::{InternalWarning, InternalWarningCode};

/// Output returned by [`crate::Renderer::render_html`] and [`crate::Renderer::render_file`].
#[non_exhaustive]
#[derive(Clone, Debug)]
pub struct RenderOutput {
    /// Generated PDF bytes (starting with `%PDF-`).
    pub pdf: Vec<u8>,
    /// Page geometry, warnings, and timing/resource statistics.
    pub report: RenderReport,
}

/// Diagnostic report describing a completed PDF render.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RenderReport {
    pub page_count: u32,
    pub pdf_bytes: usize,
    pub pages: Vec<PageInfo>,
    pub warnings: Vec<RenderWarning>,
    pub stats: RenderStats,
}

/// Physical dimensions (in PDF points) of a single rendered page.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PageInfo {
    /// 1-based page number.
    pub index: u32,
    pub width_pt: f32,
    pub height_pt: f32,
}

/// Non-fatal diagnostic warning recorded during rendering.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RenderWarning {
    pub code: WarningCode,
    pub message: String,
    pub resource: Option<String>,
}

/// Categories of non-fatal warnings emitted in [`RenderReport::warnings`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum WarningCode {
    ResourceBlocked,
    ResourceLimitExceeded,
    ResourceTimeout,
    AssetLoadFailed,
    FontFallback,
    FontDecodeFailed,
    MissingGlyphs,
    UnsupportedCssRule,
    InvalidPageRule,
    MissingTitle,
}

/// Timing and resource usage breakdown for a render.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RenderStats {
    pub total_ms: f64,
    pub parse_ms: f64,
    pub layout_ms: f64,
    pub paginate_ms: f64,
    pub pdf_emit_ms: f64,
    /// Font names subsetted/embedded into the output PDF.
    pub fonts_used: Vec<String>,
    pub assets_loaded: u32,
    pub assets_blocked: u32,
    pub assets_failed: u32,
}

pub(crate) fn map_internal_warning(w: InternalWarning) -> RenderWarning {
    let code = match w.code {
        InternalWarningCode::ResourceBlocked => WarningCode::ResourceBlocked,
        InternalWarningCode::ResourceLimitExceeded => WarningCode::ResourceLimitExceeded,
        InternalWarningCode::ResourceTimeout => WarningCode::ResourceTimeout,
        InternalWarningCode::AssetLoadFailed => WarningCode::AssetLoadFailed,
        InternalWarningCode::FontFallback => WarningCode::FontFallback,
        InternalWarningCode::FontDecodeFailed => WarningCode::FontDecodeFailed,
        InternalWarningCode::MissingGlyphs => WarningCode::MissingGlyphs,
        InternalWarningCode::UnsupportedCssRule => WarningCode::UnsupportedCssRule,
        InternalWarningCode::InvalidPageRule => WarningCode::InvalidPageRule,
        InternalWarningCode::MissingTitle => WarningCode::MissingTitle,
    };
    RenderWarning {
        code,
        message: w.message,
        resource: w.resource,
    }
}

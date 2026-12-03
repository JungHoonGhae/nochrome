use crate::report::{RenderWarning, WarningCode};

/// Stable machine-readable error code for JSON diagnostics and automation gates.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ErrorCode {
    InvalidOption,
    IoError,
    ResourceBlocked,
    ResourceLimitExceeded,
    ResourceTimeout,
    AssetLoadFailed,
    FontLoadFailed,
    LayoutFailed,
    PaginationFailed,
    PdfEncodeFailed,
    StrictModeFailed,
}

/// Typed error returned by [`crate::Renderer`] operations.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("invalid render option `{field}`: {reason}")]
    InvalidOption { field: &'static str, reason: String },

    #[error("I/O error ({context}): {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    #[error("resource blocked by policy: {url} ({reason})")]
    ResourceBlocked { url: String, reason: String },

    #[error("resource limit exceeded for {url}: {actual_bytes} bytes > {limit_bytes} bytes")]
    ResourceLimitExceeded {
        url: String,
        actual_bytes: usize,
        limit_bytes: usize,
    },

    #[error("resource request timed out after {timeout_ms} ms: {url}")]
    ResourceTimeout { url: String, timeout_ms: u64 },

    #[error("failed to load asset `{url}`: {reason}")]
    AssetLoad { url: String, reason: String },

    #[error("font initialization or loading failed: {reason}")]
    FontLoad { reason: String },

    #[error("HTML/CSS layout failed: {reason}")]
    Layout { reason: String },

    #[error("pagination failed: {reason}")]
    Pagination { reason: String },

    #[error("PDF encoding failed: {reason}")]
    PdfEncode { reason: String },

    #[error("strict mode failed with {count} warning(s): first = [{first_code:?}] {first_message}")]
    StrictModeFailed {
        count: usize,
        first_code: WarningCode,
        first_message: String,
        warnings: Vec<RenderWarning>,
    },
}

impl RenderError {
    /// Returns the machine-readable [`ErrorCode`] for this error.
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::InvalidOption { .. } => ErrorCode::InvalidOption,
            Self::Io { .. } => ErrorCode::IoError,
            Self::ResourceBlocked { .. } => ErrorCode::ResourceBlocked,
            Self::ResourceLimitExceeded { .. } => ErrorCode::ResourceLimitExceeded,
            Self::ResourceTimeout { .. } => ErrorCode::ResourceTimeout,
            Self::AssetLoad { .. } => ErrorCode::AssetLoadFailed,
            Self::FontLoad { .. } => ErrorCode::FontLoadFailed,
            Self::Layout { .. } => ErrorCode::LayoutFailed,
            Self::Pagination { .. } => ErrorCode::PaginationFailed,
            Self::PdfEncode { .. } => ErrorCode::PdfEncodeFailed,
            Self::StrictModeFailed { .. } => ErrorCode::StrictModeFailed,
        }
    }

    /// Returns the primary resource URL associated with this error, if any.
    pub fn resource(&self) -> Option<&str> {
        match self {
            Self::ResourceBlocked { url, .. }
            | Self::ResourceLimitExceeded { url, .. }
            | Self::ResourceTimeout { url, .. }
            | Self::AssetLoad { url, .. } => Some(url.as_str()),
            Self::StrictModeFailed { warnings, .. } => {
                warnings.first().and_then(|w| w.resource.as_deref())
            }
            _ => None,
        }
    }

    /// Deterministic process exit code mapping for the CLI and CI gates:
    /// - `2`: CLI/option/filesystem I/O errors (`InvalidOption`, `Io`)
    /// - `3`: security/resource policy blocks (including `StrictModeFailed` with policy blocks)
    /// - `1`: parsing, layout, font, pagination, PDF encoding, or general strict-mode failures
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::InvalidOption { .. } | Self::Io { .. } => 2,
            Self::ResourceBlocked { .. } | Self::ResourceLimitExceeded { .. } => 3,
            Self::StrictModeFailed { warnings, .. }
                if warnings.iter().any(|w| {
                    matches!(
                        w.code,
                        WarningCode::ResourceBlocked | WarningCode::ResourceLimitExceeded
                    )
                }) =>
            {
                3
            }
            _ => 1,
        }
    }
}

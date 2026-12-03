/// Internal warning categories produced by layout, pagination, and PDF stages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InternalWarningCode {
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

/// Structured diagnostic warning emitted across internal crates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InternalWarning {
    pub code: InternalWarningCode,
    pub message: String,
    pub resource: Option<String>,
}

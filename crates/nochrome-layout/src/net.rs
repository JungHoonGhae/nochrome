use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use nochrome_ir::{InternalWarning, InternalWarningCode};

/// Resource category inferred from the DOM/CSS fetch context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutResourceKind {
    Stylesheet,
    Font,
    Image,
    Svg,
    Other,
}

/// Resource fetch request passed from `nochrome-layout` up to `nochrome-core`.
#[derive(Debug, Clone)]
pub struct LayoutResourceRequest {
    pub url: String,
    pub kind: LayoutResourceKind,
}

/// Resource fetch payload returned to `nochrome-layout`.
#[derive(Debug, Clone)]
pub struct LayoutResourceResponse {
    pub bytes: Arc<[u8]>,
    pub content_type: Option<String>,
    pub final_url: Option<String>,
}

/// Typed resource fetch error produced by [`LayoutResourceFetcher`].
#[derive(Debug, Clone)]
pub enum LayoutResourceError {
    Blocked {
        reason: String,
    },
    LimitExceeded {
        actual_bytes: usize,
        limit_bytes: usize,
    },
    Timeout {
        timeout_ms: u64,
    },
    LoadFailed {
        reason: String,
    },
}

/// Seam implemented by `nochrome-core` to enforce security policies and fetch assets.
pub trait LayoutResourceFetcher: Send + Sync + 'static {
    fn fetch(
        &self,
        req: &LayoutResourceRequest,
    ) -> Result<LayoutResourceResponse, LayoutResourceError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct NetFetchStats {
    pub assets_loaded: u32,
    pub assets_blocked: u32,
    pub assets_failed: u32,
}

pub(crate) struct NochromeNetProvider {
    fetcher: Arc<dyn LayoutResourceFetcher>,
    warnings: Mutex<Vec<InternalWarning>>,
    stylesheets: Mutex<Vec<String>>,
    stats: Mutex<NetFetchStats>,
    had_activity: AtomicBool,
}

impl NochromeNetProvider {
    pub(crate) fn new(fetcher: Arc<dyn LayoutResourceFetcher>) -> Self {
        Self {
            fetcher,
            warnings: Mutex::new(Vec::new()),
            stylesheets: Mutex::new(Vec::new()),
            stats: Mutex::new(NetFetchStats::default()),
            had_activity: AtomicBool::new(false),
        }
    }

    pub(crate) fn take_activity(&self) -> bool {
        self.had_activity.swap(false, Ordering::AcqRel)
    }

    pub(crate) fn take_stylesheets(&self) -> Vec<String> {
        let mut guard = self.stylesheets.lock().unwrap();
        std::mem::take(&mut *guard)
    }

    pub(crate) fn take_warnings(&self) -> Vec<InternalWarning> {
        let mut guard = self.warnings.lock().unwrap();
        std::mem::take(&mut *guard)
    }

    pub(crate) fn stats(&self) -> NetFetchStats {
        *self.stats.lock().unwrap()
    }

    fn push_warning(&self, code: InternalWarningCode, message: String, resource: String) {
        self.warnings.lock().unwrap().push(InternalWarning {
            code,
            message,
            resource: Some(resource),
        });
    }
}

impl NetProvider for NochromeNetProvider {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        self.had_activity.store(true, Ordering::Release);
        let url_str = request.url.to_string();
        let kind = classify_url(&url_str);
        let req = LayoutResourceRequest {
            url: url_str.clone(),
            kind,
        };

        match self.fetcher.fetch(&req) {
            Ok(resp) => {
                let raw = resp.bytes.as_ref();
                let is_css = kind == LayoutResourceKind::Stylesheet
                    || resp
                        .content_type
                        .as_deref()
                        .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/css"));

                if is_css {
                    let css_text = String::from_utf8_lossy(raw).into_owned();
                    self.stylesheets.lock().unwrap().push(css_text);
                }

                // Pre-decompress WOFF/WOFF2 before passing to blitz-dom so corrupt fonts
                // never slip silently past FontFaceHandler::parse().
                let payload_bytes: Bytes = if !is_css && raw.starts_with(b"wOFF") {
                    match wuff::decompress_woff1(raw) {
                        Ok(sfnt) => Bytes::from(sfnt),
                        Err(e) => {
                            self.stats.lock().unwrap().assets_failed += 1;
                            let reason = format!("invalid WOFF1 font payload: {e}");
                            self.push_warning(
                                InternalWarningCode::FontDecodeFailed,
                                reason.clone(),
                                url_str.clone(),
                            );
                            handler.error(url_str, reason);
                            return;
                        }
                    }
                } else if !is_css && raw.starts_with(b"wOF2") {
                    match wuff::decompress_woff2(raw) {
                        Ok(sfnt) => Bytes::from(sfnt),
                        Err(e) => {
                            self.stats.lock().unwrap().assets_failed += 1;
                            let reason = format!("invalid WOFF2 font payload: {e}");
                            self.push_warning(
                                InternalWarningCode::FontDecodeFailed,
                                reason.clone(),
                                url_str.clone(),
                            );
                            handler.error(url_str, reason);
                            return;
                        }
                    }
                } else {
                    Bytes::copy_from_slice(raw)
                };

                self.stats.lock().unwrap().assets_loaded += 1;
                let final_url = resp.final_url.unwrap_or(url_str);
                handler.bytes(final_url, payload_bytes);
            }
            Err(err) => {
                let (code, reason, is_blocked) = match err {
                    LayoutResourceError::Blocked { reason } => {
                        (InternalWarningCode::ResourceBlocked, reason, true)
                    }
                    LayoutResourceError::LimitExceeded {
                        actual_bytes,
                        limit_bytes,
                    } => (
                        InternalWarningCode::ResourceLimitExceeded,
                        format!("resource size {actual_bytes} exceeds limit {limit_bytes}"),
                        true,
                    ),
                    LayoutResourceError::Timeout { timeout_ms } => (
                        InternalWarningCode::ResourceTimeout,
                        format!("timed out after {timeout_ms} ms"),
                        false,
                    ),
                    LayoutResourceError::LoadFailed { reason } => {
                        (InternalWarningCode::AssetLoadFailed, reason, false)
                    }
                };
                {
                    let mut stats = self.stats.lock().unwrap();
                    if is_blocked {
                        stats.assets_blocked += 1;
                    } else {
                        stats.assets_failed += 1;
                    }
                }
                self.push_warning(code, reason.clone(), url_str.clone());
                handler.error(url_str, reason);
            }
        }
    }
}

fn classify_url(url_str: &str) -> LayoutResourceKind {
    if let Some(rest) = url_str.strip_prefix("data:") {
        let mime = rest
            .split([';', ','])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if mime == "text/css" {
            return LayoutResourceKind::Stylesheet;
        }
        if mime.starts_with("font/") || mime.contains("font-") || mime == "application/font-woff" {
            return LayoutResourceKind::Font;
        }
        if mime == "image/svg+xml" {
            return LayoutResourceKind::Svg;
        }
        if mime.starts_with("image/") {
            return LayoutResourceKind::Image;
        }
        return LayoutResourceKind::Other;
    }

    let path_part = url_str.split(['?', '#']).next().unwrap_or(url_str);
    let lower = path_part.to_ascii_lowercase();
    if lower.ends_with(".css") {
        LayoutResourceKind::Stylesheet
    } else if lower.ends_with(".woff2")
        || lower.ends_with(".woff")
        || lower.ends_with(".ttf")
        || lower.ends_with(".otf")
        || lower.ends_with(".ttc")
        || lower.ends_with(".otc")
    {
        LayoutResourceKind::Font
    } else if lower.ends_with(".svg") {
        LayoutResourceKind::Svg
    } else if lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".gif")
        || lower.ends_with(".webp")
        || lower.ends_with(".avif")
    {
        LayoutResourceKind::Image
    } else {
        LayoutResourceKind::Other
    }
}

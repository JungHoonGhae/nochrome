use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use nochrome_layout::{
    LayoutResourceError, LayoutResourceFetcher, LayoutResourceKind, LayoutResourceRequest,
    LayoutResourceResponse,
};
use url::Url;

/// Remote HTTP/HTTPS access mode.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum RemoteAccess {
    /// Deny all `http://` and `https://` requests (secure default).
    #[default]
    Deny,
    /// Allow only matching hostnames (lowercased; `"*.example.com"` wildcard supported).
    AllowHosts(Vec<String>),
    /// Allow public IP HTTP/HTTPS requests (`allow_private_ips` still applies).
    AllowAllPublic,
}

/// Security, timeout, and size limits for sub-resource loading.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct ResourcePolicy {
    pub remote: RemoteAccess,
    pub allow_private_ips: bool,
    pub allow_local_files: bool,
    pub allow_data_uris: bool,
    pub timeout: Duration,
    pub total_fetch_timeout: Duration,
    pub max_asset_bytes: usize,
    pub max_total_asset_bytes: usize,
    pub max_redirects: u8,
}

impl Default for ResourcePolicy {
    fn default() -> Self {
        Self {
            remote: RemoteAccess::Deny,
            allow_private_ips: false,
            allow_local_files: true,
            allow_data_uris: true,
            timeout: Duration::from_secs(5),
            total_fetch_timeout: Duration::from_secs(15),
            max_asset_bytes: 16 * 1024 * 1024,
            max_total_asset_bytes: 64 * 1024 * 1024,
            max_redirects: 5,
        }
    }
}

/// Sub-resource category.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ResourceKind {
    Stylesheet,
    Font,
    Image,
    Svg,
    Other,
}

/// Sub-resource fetch request passed to [`ResourceLoader`].
#[non_exhaustive]
#[derive(Clone, Debug)]
pub struct ResourceRequest {
    pub url: String,
    pub kind: ResourceKind,
}

/// Sub-resource payload returned by [`ResourceLoader`].
#[non_exhaustive]
#[derive(Clone, Debug)]
pub struct ResourceResponse {
    pub bytes: Arc<[u8]>,
    pub content_type: Option<String>,
    pub final_url: Option<String>,
}

impl ResourceResponse {
    pub fn new(bytes: Arc<[u8]>) -> Self {
        Self {
            bytes,
            content_type: None,
            final_url: None,
        }
    }

    pub fn with_content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }

    pub fn with_final_url(mut self, final_url: impl Into<String>) -> Self {
        self.final_url = Some(final_url.into());
        self
    }
}

/// Pluggable seam for resolving sub-resources (S3, VFS, mock fixtures, offline sandbox).
pub trait ResourceLoader: Send + Sync + 'static {
    fn load(&self, req: &ResourceRequest) -> Result<ResourceResponse, ResourceError>;
}

/// Errors returned by [`ResourceLoader::load`].
#[non_exhaustive]
#[derive(Debug, Clone, thiserror::Error)]
pub enum ResourceError {
    #[error("blocked by policy: {reason}")]
    Blocked { reason: String },
    #[error("resource size {actual_bytes} exceeds limit {limit_bytes}")]
    LimitExceeded {
        actual_bytes: usize,
        limit_bytes: usize,
    },
    #[error("timed out after {timeout_ms} ms")]
    Timeout { timeout_ms: u64 },
    #[error("failed to load resource: {reason}")]
    LoadFailed { reason: String },
}

/// Default Slice 1 offline/sandboxed resource loader.
pub(crate) struct DefaultResourceLoader {
    policy: ResourcePolicy,
    canon_base_dir: Option<PathBuf>,
    base_dir_error: Option<String>,
}

impl DefaultResourceLoader {
    pub(crate) fn new(policy: ResourcePolicy, base_dir: Option<&PathBuf>) -> Self {
        let (canon_base_dir, base_dir_error) = match base_dir {
            Some(dir) => match fs::canonicalize(dir) {
                Ok(c) if c.is_dir() => (Some(c), None),
                Ok(_) => (
                    None,
                    Some(format!("base_dir is not a directory: {}", dir.display())),
                ),
                Err(e) => (
                    None,
                    Some(format!(
                        "failed to canonicalize base_dir {}: {e}",
                        dir.display()
                    )),
                ),
            },
            None => (None, None),
        };
        Self {
            policy,
            canon_base_dir,
            base_dir_error,
        }
    }
}

impl ResourceLoader for DefaultResourceLoader {
    fn load(&self, req: &ResourceRequest) -> Result<ResourceResponse, ResourceError> {
        let parsed = Url::parse(&req.url).map_err(|e| ResourceError::LoadFailed {
            reason: format!("invalid URL `{}`: {e}", req.url),
        })?;

        match parsed.scheme() {
            "data" => self.load_data_uri(&req.url),
            "file" => self.load_local_file(&parsed),
            "http" | "https" => self.check_remote_policy(&parsed),
            other => Err(ResourceError::Blocked {
                reason: format!("unsupported URL scheme `{other}` blocked by policy"),
            }),
        }
    }
}

impl DefaultResourceLoader {
    fn load_data_uri(&self, raw_url: &str) -> Result<ResourceResponse, ResourceError> {
        if !self.policy.allow_data_uris {
            return Err(ResourceError::Blocked {
                reason: "data: URIs disabled by resource policy".to_string(),
            });
        }
        let body = raw_url
            .strip_prefix("data:")
            .ok_or_else(|| ResourceError::LoadFailed {
                reason: "malformed data: URI".to_string(),
            })?;
        let (meta, payload) = body
            .split_once(',')
            .ok_or_else(|| ResourceError::LoadFailed {
                reason: "malformed data: URI missing comma separator".to_string(),
            })?;

        // Conservative pre-decode check
        if payload.len() > self.policy.max_asset_bytes.saturating_mul(2) {
            return Err(ResourceError::LimitExceeded {
                actual_bytes: payload.len(),
                limit_bytes: self.policy.max_asset_bytes,
            });
        }

        let meta_parts: Vec<&str> = meta.split(';').collect();
        let is_base64 = meta_parts.iter().any(|p| p.eq_ignore_ascii_case("base64"));
        let content_type = meta_parts
            .first()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("base64"))
            .map(ToString::to_string);

        let decoded: Vec<u8> = if is_base64 {
            let cleaned: String = payload
                .chars()
                .filter(|c| !c.is_ascii_whitespace())
                .collect();
            STANDARD
                .decode(cleaned)
                .map_err(|e| ResourceError::LoadFailed {
                    reason: format!("invalid base64 data URI: {e}"),
                })?
        } else {
            percent_decode_bytes(payload.as_bytes())
        };

        if decoded.len() > self.policy.max_asset_bytes {
            return Err(ResourceError::LimitExceeded {
                actual_bytes: decoded.len(),
                limit_bytes: self.policy.max_asset_bytes,
            });
        }

        Ok(ResourceResponse {
            bytes: decoded.into(),
            content_type,
            final_url: None,
        })
    }

    fn load_local_file(&self, url: &Url) -> Result<ResourceResponse, ResourceError> {
        if !self.policy.allow_local_files {
            return Err(ResourceError::Blocked {
                reason: "local file access disabled by resource policy".to_string(),
            });
        }
        if let Some(ref err) = self.base_dir_error {
            return Err(ResourceError::Blocked {
                reason: err.clone(),
            });
        }
        let Some(ref canon_root) = self.canon_base_dir else {
            return Err(ResourceError::Blocked {
                reason: "local file access denied when base_dir is not set (pass --base-dir)"
                    .to_string(),
            });
        };

        let path = url.to_file_path().map_err(|_| ResourceError::Blocked {
            reason: format!("invalid file URL path `{url}`"),
        })?;
        let canon_target = resolve_sandboxed_file(canon_root, &path)?;

        let meta = fs::symlink_metadata(&canon_target).map_err(|e| ResourceError::LoadFailed {
            reason: format!("failed to stat {}: {e}", canon_target.display()),
        })?;
        if !meta.file_type().is_file() {
            return Err(ResourceError::Blocked {
                reason: format!("target is not a regular file: {}", canon_target.display()),
            });
        }
        let size = meta.len() as usize;
        if size > self.policy.max_asset_bytes {
            return Err(ResourceError::LimitExceeded {
                actual_bytes: size,
                limit_bytes: self.policy.max_asset_bytes,
            });
        }

        let bytes = fs::read(&canon_target).map_err(|e| ResourceError::LoadFailed {
            reason: format!("failed to read {}: {e}", canon_target.display()),
        })?;
        if bytes.len() > self.policy.max_asset_bytes {
            return Err(ResourceError::LimitExceeded {
                actual_bytes: bytes.len(),
                limit_bytes: self.policy.max_asset_bytes,
            });
        }

        Ok(ResourceResponse {
            bytes: bytes.into(),
            content_type: guess_content_type(&canon_target),
            final_url: Some(url.to_string()),
        })
    }

    fn check_remote_policy(&self, url: &Url) -> Result<ResourceResponse, ResourceError> {
        match &self.policy.remote {
            RemoteAccess::Deny => Err(ResourceError::Blocked {
                reason: "remote fetch denied by default offline policy; pass --allow-remote or --allow-host".to_string(),
            }),
            RemoteAccess::AllowHosts(hosts) => {
                let host = url.host_str().unwrap_or("").to_ascii_lowercase();
                if !host_matches_allowlist(&host, hosts) {
                    return Err(ResourceError::Blocked {
                        reason: format!("remote host `{host}` not in allowlist"),
                    });
                }
                Err(ResourceError::LoadFailed {
                    reason: "HTTP/HTTPS remote transport is reserved for Slice 4 (#16); inject a custom ResourceLoader for remote URLs in Slice 1".to_string(),
                })
            }
            RemoteAccess::AllowAllPublic => Err(ResourceError::LoadFailed {
                reason: "HTTP/HTTPS remote transport is reserved for Slice 4 (#16); inject a custom ResourceLoader for remote URLs in Slice 1".to_string(),
            }),
        }
    }
}

fn resolve_sandboxed_file(
    canon_root: &std::path::Path,
    path: &std::path::Path,
) -> Result<PathBuf, ResourceError> {
    match fs::canonicalize(path) {
        Ok(canon_target) => {
            if !canon_target.starts_with(canon_root) {
                return Err(ResourceError::Blocked {
                    reason: format!(
                        "path `{}` escapes sandbox base_dir `{}`",
                        canon_target.display(),
                        canon_root.display()
                    ),
                });
            }
            Ok(canon_target)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // Walk up to the deepest existing ancestor so non-existent paths outside
            // `base_dir` (or behind symlinks pointing outside) still report `Blocked`
            // without leaking filesystem existence.
            let mut cur = path.to_path_buf();
            let mut tail: Vec<std::ffi::OsString> = Vec::new();
            while !cur.exists() {
                let Some(name) = cur.file_name() else {
                    break;
                };
                tail.push(name.to_os_string());
                let Some(parent) = cur.parent() else {
                    break;
                };
                cur = parent.to_path_buf();
            }
            if let Ok(mut resolved) = fs::canonicalize(&cur) {
                for comp in tail.into_iter().rev() {
                    resolved.push(comp);
                }
                if !resolved.starts_with(canon_root) {
                    return Err(ResourceError::Blocked {
                        reason: format!(
                            "path `{}` escapes sandbox base_dir `{}`",
                            resolved.display(),
                            canon_root.display()
                        ),
                    });
                }
            }
            Err(ResourceError::LoadFailed {
                reason: format!("local file not found: {}", path.display()),
            })
        }
        Err(e) => Err(ResourceError::LoadFailed {
            reason: format!("failed to resolve local file {}: {e}", path.display()),
        }),
    }
}

fn host_matches_allowlist(host: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|raw| {
        let pat = raw.trim().to_ascii_lowercase();
        if let Some(suffix) = pat.strip_prefix("*.") {
            host == suffix || host.ends_with(&format!(".{suffix}"))
        } else {
            host == pat
        }
    })
}

fn guess_content_type(path: &std::path::Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let ct = match ext.as_str() {
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        _ => return None,
    };
    Some(ct.to_string())
}

fn percent_decode_bytes(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'%'
            && i + 2 < input.len()
            && let (Some(hi), Some(lo)) = (hex_val(input[i + 1]), hex_val(input[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(input[i]);
        i += 1;
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub(crate) struct CoreResourceFetcher {
    loader: Arc<dyn ResourceLoader>,
    max_asset_bytes: usize,
    max_total_asset_bytes: usize,
    total_loaded_bytes: AtomicUsize,
}

impl CoreResourceFetcher {
    pub(crate) fn new(loader: Arc<dyn ResourceLoader>, policy: &ResourcePolicy) -> Self {
        Self {
            loader,
            max_asset_bytes: policy.max_asset_bytes,
            max_total_asset_bytes: policy.max_total_asset_bytes,
            total_loaded_bytes: AtomicUsize::new(0),
        }
    }
}

impl LayoutResourceFetcher for CoreResourceFetcher {
    fn fetch(
        &self,
        req: &LayoutResourceRequest,
    ) -> Result<LayoutResourceResponse, LayoutResourceError> {
        let kind = match req.kind {
            LayoutResourceKind::Stylesheet => ResourceKind::Stylesheet,
            LayoutResourceKind::Font => ResourceKind::Font,
            LayoutResourceKind::Image => ResourceKind::Image,
            LayoutResourceKind::Svg => ResourceKind::Svg,
            LayoutResourceKind::Other => ResourceKind::Other,
        };
        let core_req = ResourceRequest {
            url: req.url.clone(),
            kind,
        };

        let resp = self.loader.load(&core_req).map_err(|err| match err {
            ResourceError::Blocked { reason } => LayoutResourceError::Blocked { reason },
            ResourceError::LimitExceeded {
                actual_bytes,
                limit_bytes,
            } => LayoutResourceError::LimitExceeded {
                actual_bytes,
                limit_bytes,
            },
            ResourceError::Timeout { timeout_ms } => LayoutResourceError::Timeout { timeout_ms },
            ResourceError::LoadFailed { reason } => LayoutResourceError::LoadFailed { reason },
        })?;

        let len = resp.bytes.len();
        if len > self.max_asset_bytes {
            return Err(LayoutResourceError::LimitExceeded {
                actual_bytes: len,
                limit_bytes: self.max_asset_bytes,
            });
        }
        let new_total = self.total_loaded_bytes.fetch_add(len, Ordering::AcqRel) + len;
        if new_total > self.max_total_asset_bytes {
            return Err(LayoutResourceError::LimitExceeded {
                actual_bytes: new_total,
                limit_bytes: self.max_total_asset_bytes,
            });
        }

        Ok(LayoutResourceResponse {
            bytes: resp.bytes,
            content_type: resp.content_type,
            final_url: resp.final_url,
        })
    }
}

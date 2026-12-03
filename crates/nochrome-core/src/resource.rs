use std::fs;
#[cfg(feature = "remote-fetch")]
use std::io::{self, Read as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
#[cfg(feature = "remote-fetch")]
use std::time::Instant;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use nochrome_layout::{
    LayoutResourceError, LayoutResourceFetcher, LayoutResourceKind, LayoutResourceRequest,
    LayoutResourceResponse,
};
use url::{Host, Url};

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

impl ResourcePolicy {
    /// Creates the default offline policy (`RemoteAccess::Deny`, sandboxed local files, `data:` URIs).
    pub fn offline() -> Self {
        Self::default()
    }

    /// Creates a policy permitting public HTTP/HTTPS requests with SSRF protection enabled.
    pub fn allow_remote() -> Self {
        Self {
            remote: RemoteAccess::AllowAllPublic,
            ..Self::default()
        }
    }

    /// Creates a policy permitting HTTP/HTTPS requests only to the specified hostnames.
    pub fn allow_hosts(hosts: Vec<String>) -> Self {
        Self {
            remote: RemoteAccess::AllowHosts(hosts),
            ..Self::default()
        }
    }

    /// Returns `true` when all `http://` and `https://` requests are blocked.
    pub fn is_offline(&self) -> bool {
        matches!(self.remote, RemoteAccess::Deny)
    }

    pub fn with_allow_private_ips(mut self, allow: bool) -> Self {
        self.allow_private_ips = allow;
        self
    }

    pub fn with_allow_local_files(mut self, allow: bool) -> Self {
        self.allow_local_files = allow;
        self
    }

    pub fn with_allow_data_uris(mut self, allow: bool) -> Self {
        self.allow_data_uris = allow;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_total_fetch_timeout(mut self, timeout: Duration) -> Self {
        self.total_fetch_timeout = timeout;
        self
    }

    pub fn with_max_asset_bytes(mut self, max_bytes: usize) -> Self {
        self.max_asset_bytes = max_bytes;
        self
    }

    pub fn with_max_total_asset_bytes(mut self, max_bytes: usize) -> Self {
        self.max_total_asset_bytes = max_bytes;
        self
    }

    pub fn with_max_redirects(mut self, max_redirects: u8) -> Self {
        self.max_redirects = max_redirects;
        self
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

/// Default offline/sandboxed + SSRF-protected remote resource loader.
pub(crate) struct DefaultResourceLoader {
    policy: ResourcePolicy,
    canon_base_dir: Option<PathBuf>,
    base_dir_error: Option<String>,
    #[cfg(feature = "remote-fetch")]
    started_at: Instant,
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
            #[cfg(feature = "remote-fetch")]
            started_at: Instant::now(),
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
            "http" | "https" => self.fetch_remote(&parsed),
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

    #[cfg(feature = "remote-fetch")]
    fn fetch_remote(&self, initial_url: &Url) -> Result<ResourceResponse, ResourceError> {
        use ureq::Agent;
        use ureq::unversioned::transport::DefaultConnector;

        let mut current_url = initial_url.clone();

        for hop in 0..=self.policy.max_redirects {
            validate_remote_hop(&current_url, &self.policy)?;

            let elapsed = self.started_at.elapsed();
            if elapsed >= self.policy.total_fetch_timeout {
                return Err(ResourceError::Timeout {
                    timeout_ms: self.policy.total_fetch_timeout.as_millis() as u64,
                });
            }
            let remaining = self.policy.total_fetch_timeout - elapsed;
            let call_timeout = remaining.min(self.policy.timeout);

            let cfg = Agent::config_builder()
                .proxy(None)
                .max_redirects(0)
                .max_redirects_will_error(false)
                .http_status_as_error(false)
                .timeout_global(Some(call_timeout))
                .timeout_per_call(Some(call_timeout))
                .build();

            let resolver = SsrfGuardedResolver {
                allow_private_ips: self.policy.allow_private_ips,
            };
            let agent = Agent::with_parts(cfg, DefaultConnector::default(), resolver);

            let mut resp = agent
                .get(current_url.as_str())
                .call()
                .map_err(|err| map_ureq_error(err, call_timeout))?;

            let status = resp.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                if hop == self.policy.max_redirects {
                    return Err(ResourceError::LoadFailed {
                        reason: format!(
                            "exceeded max redirects ({}) fetching `{}`",
                            self.policy.max_redirects, current_url
                        ),
                    });
                }
                let loc = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| ResourceError::LoadFailed {
                        reason: format!(
                            "HTTP {status} redirect missing valid Location header from `{}`",
                            current_url
                        ),
                    })?;
                current_url = current_url.join(loc).map_err(|e| ResourceError::Blocked {
                    reason: format!("invalid redirect Location `{loc}`: {e}"),
                })?;
                continue;
            }

            if !(200..300).contains(&status) {
                return Err(ResourceError::LoadFailed {
                    reason: format!("HTTP {status} fetching `{}`", current_url),
                });
            }

            if let Some(cl_val) = resp
                .headers()
                .get("content-length")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<usize>().ok())
                && cl_val > self.policy.max_asset_bytes
            {
                return Err(ResourceError::LimitExceeded {
                    actual_bytes: cl_val,
                    limit_bytes: self.policy.max_asset_bytes,
                });
            }

            let content_type = resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .map(ToString::to_string);

            let limit = self.policy.max_asset_bytes;
            let mut buf = Vec::new();
            resp.body_mut()
                .as_reader()
                .take((limit.saturating_add(1)) as u64)
                .read_to_end(&mut buf)
                .map_err(|err| map_io_read_error(err, call_timeout))?;

            if buf.len() > limit {
                return Err(ResourceError::LimitExceeded {
                    actual_bytes: buf.len(),
                    limit_bytes: limit,
                });
            }

            return Ok(ResourceResponse {
                bytes: buf.into(),
                content_type,
                final_url: Some(current_url.to_string()),
            });
        }

        Err(ResourceError::LoadFailed {
            reason: format!(
                "exceeded max redirects ({}) fetching `{}`",
                self.policy.max_redirects, initial_url
            ),
        })
    }

    #[cfg(not(feature = "remote-fetch"))]
    fn fetch_remote(&self, url: &Url) -> Result<ResourceResponse, ResourceError> {
        validate_remote_hop(url, &self.policy)?;
        Err(ResourceError::LoadFailed {
            reason: "remote HTTP/HTTPS fetch disabled at compile time (`remote-fetch` feature off)"
                .to_string(),
        })
    }
}

fn validate_remote_hop(url: &Url, policy: &ResourcePolicy) -> Result<(), ResourceError> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ResourceError::Blocked {
            reason: format!(
                "URL scheme `{}` blocked on remote fetch (only http/https allowed)",
                url.scheme()
            ),
        });
    }

    match &policy.remote {
        RemoteAccess::Deny => {
            return Err(ResourceError::Blocked {
                reason: "remote fetch denied by default offline policy; pass --allow-remote or --allow-host".to_string(),
            });
        }
        RemoteAccess::AllowHosts(hosts) => {
            let host = url.host_str().unwrap_or("").to_ascii_lowercase();
            if !host_matches_allowlist(&host, hosts) {
                return Err(ResourceError::Blocked {
                    reason: format!("remote host `{host}` not in allowlist"),
                });
            }
        }
        RemoteAccess::AllowAllPublic => {}
    }

    let Some(host) = url.host() else {
        return Err(ResourceError::Blocked {
            reason: format!("remote URL missing host: `{url}`"),
        });
    };

    if !policy.allow_private_ips {
        match host {
            Host::Ipv4(v4) if is_forbidden_ssrf_ip(IpAddr::V4(v4)) => {
                return Err(ResourceError::Blocked {
                    reason: format!("SSRF protection blocked private/reserved IPv4 `{v4}`"),
                });
            }
            Host::Ipv6(v6) if is_forbidden_ssrf_ip(IpAddr::V6(v6)) => {
                return Err(ResourceError::Blocked {
                    reason: format!("SSRF protection blocked private/reserved IPv6 `{v6}`"),
                });
            }
            Host::Domain(domain) => {
                let lower = domain.trim_end_matches('.').to_ascii_lowercase();
                if lower == "localhost"
                    || lower.ends_with(".localhost")
                    || lower == "metadata.google.internal"
                {
                    return Err(ResourceError::Blocked {
                        reason: format!("SSRF protection blocked local hostname `{domain}`"),
                    });
                }
            }
            _ => {}
        }
    }

    Ok(())
}

/// Returns `true` if `ip` belongs to loopback, private RFC1918/ULA, link-local,
/// CGNAT, unspecified, multicast, documentation, or IPv4-mapped reserved ranges.
fn is_forbidden_ssrf_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_ipv4(v4),
        IpAddr::V6(v6) => is_forbidden_ipv6(v6),
    }
}

fn is_forbidden_ipv4(v4: Ipv4Addr) -> bool {
    let oct = v4.octets();
    let is_cgnat = oct[0] == 100 && (oct[1] & 0b1100_0000) == 64; // 100.64.0.0/10
    let is_ietf_protocol = oct[0] == 192 && oct[1] == 0 && oct[2] == 0; // 192.0.0.0/24
    let is_benchmark = oct[0] == 198 && (oct[1] == 18 || oct[1] == 19); // 198.18.0.0/15
    let is_reserved = oct[0] >= 240; // 240.0.0.0/4 & 255.255.255.255

    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        || v4.is_documentation()
        || oct[0] == 0
        || is_cgnat
        || is_ietf_protocol
        || is_benchmark
        || is_reserved
}

fn is_forbidden_ipv6(v6: Ipv6Addr) -> bool {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return is_forbidden_ipv4(mapped);
    }
    if let Some(compat) = v6.to_ipv4() {
        // Check legacy IPv4-compatible `::w.x.y.z` (excluding `::` and `::1`, handled below)
        let segs = v6.segments();
        if segs[0..6] == [0, 0, 0, 0, 0, 0] && (segs[6] != 0 || segs[7] > 1) {
            return is_forbidden_ipv4(compat);
        }
    }

    let segs = v6.segments();
    let is_ula = (segs[0] & 0xfe00) == 0xfc00; // fc00::/7
    let is_link_local = (segs[0] & 0xffc0) == 0xfe80; // fe80::/10
    let is_site_local = (segs[0] & 0xffc0) == 0xfec0; // fec0::/10
    let is_6to4 = segs[0] == 0x2002; // 2002::/16
    let is_doc = segs[0] == 0x2001 && segs[1] == 0x0db8; // 2001:db8::/32
    let is_discard = segs[0] == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0; // 100::/64

    v6.is_loopback()
        || v6.is_unspecified()
        || v6.is_multicast()
        || is_ula
        || is_link_local
        || is_site_local
        || is_6to4
        || is_doc
        || is_discard
}

#[cfg(feature = "remote-fetch")]
#[derive(Debug)]
struct SsrfGuardedResolver {
    allow_private_ips: bool,
}

#[cfg(feature = "remote-fetch")]
impl ureq::unversioned::resolver::Resolver for SsrfGuardedResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let addrs = ureq::unversioned::resolver::DefaultResolver::default()
            .resolve(uri, config, timeout)?;
        if !self.allow_private_ips {
            for sock in &addrs {
                if is_forbidden_ssrf_ip(sock.ip()) {
                    return Err(ureq::Error::Io(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("SSRF_BLOCKED: resolved IP `{}` is forbidden", sock.ip()),
                    )));
                }
            }
        }
        Ok(addrs)
    }
}

#[cfg(feature = "remote-fetch")]
fn map_ureq_error(err: ureq::Error, timeout: Duration) -> ResourceError {
    match err {
        ureq::Error::Timeout(_) => ResourceError::Timeout {
            timeout_ms: timeout.as_millis() as u64,
        },
        ureq::Error::Io(io_err) => {
            if let Some(msg) = io_err.to_string().strip_prefix("SSRF_BLOCKED: ") {
                return ResourceError::Blocked {
                    reason: msg.to_string(),
                };
            }
            if io_err.to_string().contains("SSRF_BLOCKED:") {
                return ResourceError::Blocked {
                    reason: io_err.to_string(),
                };
            }
            if io_err.kind() == io::ErrorKind::TimedOut {
                return ResourceError::Timeout {
                    timeout_ms: timeout.as_millis() as u64,
                };
            }
            ResourceError::LoadFailed {
                reason: io_err.to_string(),
            }
        }
        other => ResourceError::LoadFailed {
            reason: other.to_string(),
        },
    }
}

#[cfg(feature = "remote-fetch")]
fn map_io_read_error(err: io::Error, timeout: Duration) -> ResourceError {
    if err.kind() == io::ErrorKind::TimedOut
        || err
            .get_ref()
            .and_then(|e| e.downcast_ref::<ureq::Error>())
            .is_some_and(|u| matches!(u, ureq::Error::Timeout(_)))
    {
        return ResourceError::Timeout {
            timeout_ms: timeout.as_millis() as u64,
        };
    }
    ResourceError::LoadFailed {
        reason: format!("failed reading remote response body: {err}"),
    }
}

fn resolve_sandboxed_file(canon_root: &Path, path: &Path) -> Result<PathBuf, ResourceError> {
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
            // Walk up to the deepest existing ancestor (including dangling symlinks!)
            // so non-existent paths outside `base_dir` or dangling symlinks pointing
            // outside `base_dir` always report `Blocked`.
            let mut cur = path.to_path_buf();
            for _ in 0..16 {
                let mut tail: Vec<std::ffi::OsString> = Vec::new();
                loop {
                    match fs::symlink_metadata(&cur) {
                        Ok(meta) => {
                            if meta.file_type().is_symlink() {
                                let target =
                                    fs::read_link(&cur).map_err(|_| ResourceError::Blocked {
                                        reason: format!(
                                            "unreadable symlink `{}` blocked by sandbox",
                                            cur.display()
                                        ),
                                    })?;
                                let base = if target.is_absolute() {
                                    target
                                } else {
                                    cur.parent().unwrap_or(canon_root).join(target)
                                };
                                let mut next = normalize_lexical_path(&base);
                                for comp in tail.into_iter().rev() {
                                    push_normalized_component(&mut next, comp.as_ref());
                                }
                                cur = next;
                                break;
                            }

                            if let Ok(mut resolved) = fs::canonicalize(&cur) {
                                for comp in tail.into_iter().rev() {
                                    push_normalized_component(&mut resolved, comp.as_ref());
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
                                return Err(ResourceError::LoadFailed {
                                    reason: format!("local file not found: {}", path.display()),
                                });
                            }
                            return Err(ResourceError::Blocked {
                                reason: format!(
                                    "failed to verify sandbox containment for `{}`",
                                    path.display()
                                ),
                            });
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                            let Some(name) = cur.file_name() else {
                                let normalized = normalize_lexical_path(&cur);
                                if !normalized.starts_with(canon_root) {
                                    return Err(ResourceError::Blocked {
                                        reason: format!(
                                            "path `{}` escapes sandbox base_dir `{}`",
                                            normalized.display(),
                                            canon_root.display()
                                        ),
                                    });
                                }
                                return Err(ResourceError::LoadFailed {
                                    reason: format!("local file not found: {}", path.display()),
                                });
                            };
                            tail.push(name.to_os_string());
                            let Some(parent) = cur.parent() else {
                                break;
                            };
                            cur = parent.to_path_buf();
                        }
                        Err(_) => {
                            return Err(ResourceError::Blocked {
                                reason: format!(
                                    "path `{}` denied by filesystem sandbox",
                                    path.display()
                                ),
                            });
                        }
                    }
                }
            }
            Err(ResourceError::Blocked {
                reason: format!("symlink depth exceeded for `{}`", path.display()),
            })
        }
        Err(e) => Err(ResourceError::LoadFailed {
            reason: format!("failed to resolve local file {}: {e}", path.display()),
        }),
    }
}

fn normalize_lexical_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(Component::RootDir.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(seg) => out.push(seg),
        }
    }
    out
}

fn push_normalized_component(base: &mut PathBuf, seg: &std::ffi::OsStr) {
    if seg == "." {
        return;
    }
    if seg == ".." {
        base.pop();
        return;
    }
    base.push(seg);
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

fn guess_content_type(path: &Path) -> Option<String> {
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

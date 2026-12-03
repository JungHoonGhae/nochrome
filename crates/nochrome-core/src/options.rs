use std::path::PathBuf;
use std::sync::Arc;

use nochrome_ir::{MM_PER_INCH, PT_PER_INCH, PX_PER_PT};

use crate::error::RenderError;
use crate::resource::{ResourceLoader, ResourcePolicy};

const PT_PER_MM: f32 = PT_PER_INCH / MM_PER_INCH;

/// Engine-level configuration passed to [`crate::Renderer::with_config`].
#[non_exhaustive]
#[derive(Clone, Default)]
pub struct RendererConfig {
    pub fonts: FontConfig,
    pub default_resource_policy: ResourcePolicy,
    pub resource_loader: Option<Arc<dyn ResourceLoader>>,
}

impl RendererConfig {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_fonts(mut self, fonts: FontConfig) -> Self {
        self.fonts = fonts;
        self
    }

    pub fn with_resource_policy(mut self, policy: ResourcePolicy) -> Self {
        self.default_resource_policy = policy;
        self
    }

    pub fn with_resource_loader(mut self, loader: Arc<dyn ResourceLoader>) -> Self {
        self.resource_loader = Some(loader);
        self
    }
}

/// Font discovery and registration configuration.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontConfig {
    /// Whether to discover OS system fonts. Default: `true`.
    pub use_system_fonts: bool,
    /// Local directories scanned recursively (max depth 4) for `.ttf`, `.otf`, `.ttc`, `.otc`, `.woff`, `.woff2`.
    pub font_dirs: Vec<PathBuf>,
    /// Additional in-memory or file-based fonts.
    pub extra_fonts: Vec<FontSource>,
    /// Whether to explicitly register Blitz's built-in `moz-bullet-font.otf` (`SIL OFL 1.1`). Default: `true`.
    pub include_bullet_font: bool,
}

impl FontConfig {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_system_fonts(mut self, enabled: bool) -> Self {
        self.use_system_fonts = enabled;
        self
    }

    pub fn with_font_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.font_dirs.push(dir.into());
        self
    }

    pub fn with_extra_font(mut self, source: FontSource) -> Self {
        self.extra_fonts.push(source);
        self
    }

    pub fn with_bullet_font(mut self, include: bool) -> Self {
        self.include_bullet_font = include;
        self
    }
}

impl Default for FontConfig {
    fn default() -> Self {
        Self {
            use_system_fonts: true,
            font_dirs: Vec::new(),
            extra_fonts: Vec::new(),
            include_bullet_font: true,
        }
    }
}

/// Explicit font input registered on a [`crate::Renderer`].
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontSource {
    /// In-memory font bytes with an optional family-name override.
    Bytes {
        data: Arc<[u8]>,
        family_override: Option<String>,
    },
    /// Path to a local font file.
    Path(PathBuf),
}

/// Per-document rendering options.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct RenderOptions {
    /// Default paper size. Default: [`PageSize::A4`].
    pub page_size: PageSize,
    /// Paper orientation. Default: [`Orientation::Portrait`].
    pub orientation: Orientation,
    /// Default page margins when `@page` margin is omitted or overridden. Default: [`Margins::ZERO`].
    pub margins: Margins,
    /// CSS `@media` type evaluated during layout. Default: [`MediaType::Print`].
    pub media: MediaType,
    /// Content zoom factor in `0.1 ..= 2.0`. Default: `1.0`.
    pub scale: f32,
    /// Whether to paint CSS background colors and inline span backgrounds. Default: `true`.
    pub print_background: bool,
    /// Whether CSS `@page { size; margin; }` overrides [`Self::page_size`] and [`Self::margins`]. Default: `true`.
    pub prefer_css_page_size: bool,
    /// Sandbox root directory allowed for `file://` and relative local assets.
    pub base_dir: Option<PathBuf>,
    /// Base URL for resolving relative links inside HTML/CSS.
    pub base_url: Option<String>,
    /// Optional per-render security/resource policy override.
    pub resource_policy: Option<ResourcePolicy>,
    /// PDF document metadata and deterministic timestamp settings.
    pub metadata: PdfMetadata,
    /// PDF stream serialization options.
    pub pdf: PdfOptions,
    /// Fail with [`RenderError::StrictModeFailed`] if any warning is recorded. Default: `false`.
    pub strict: bool,
    /// Pagination upper bound preventing infinite loops. Default: `10_000`.
    pub max_pages: u32,
    #[doc(hidden)]
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) explicit_margins: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            page_size: PageSize::A4,
            orientation: Orientation::Portrait,
            margins: Margins::ZERO,
            media: MediaType::Print,
            scale: 1.0,
            print_background: true,
            prefer_css_page_size: true,
            base_dir: None,
            base_url: None,
            resource_policy: None,
            metadata: PdfMetadata::default(),
            pdf: PdfOptions::default(),
            strict: false,
            max_pages: 10_000,
            explicit_margins: false,
        }
    }
}

impl RenderOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_page_size(mut self, page_size: PageSize) -> Self {
        self.page_size = page_size;
        self
    }

    pub fn with_orientation(mut self, orientation: Orientation) -> Self {
        self.orientation = orientation;
        self
    }

    pub fn with_margins(mut self, margins: Margins) -> Self {
        self.margins = margins;
        self.explicit_margins = true;
        self
    }

    pub fn with_media(mut self, media: MediaType) -> Self {
        self.media = media;
        self
    }

    pub fn with_scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    pub fn with_print_background(mut self, print_background: bool) -> Self {
        self.print_background = print_background;
        self
    }

    pub fn with_prefer_css_page_size(mut self, prefer_css_page_size: bool) -> Self {
        self.prefer_css_page_size = prefer_css_page_size;
        self
    }

    pub fn with_base_dir(mut self, base_dir: impl Into<PathBuf>) -> Self {
        self.base_dir = Some(base_dir.into());
        self
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = Some(base_url.into());
        self
    }

    pub fn with_resource_policy(mut self, policy: ResourcePolicy) -> Self {
        self.resource_policy = Some(policy);
        self
    }

    pub fn with_metadata(mut self, metadata: PdfMetadata) -> Self {
        self.metadata = metadata;
        self
    }

    pub fn with_pdf_options(mut self, pdf: PdfOptions) -> Self {
        self.pdf = pdf;
        self
    }

    pub fn with_strict(mut self, strict: bool) -> Self {
        self.strict = strict;
        self
    }

    pub fn with_max_pages(mut self, max_pages: u32) -> Self {
        self.max_pages = max_pages;
        self
    }

    pub(crate) fn validate(&self) -> Result<(), RenderError> {
        if !self.scale.is_finite() || !(0.1..=2.0).contains(&self.scale) {
            return Err(RenderError::InvalidOption {
                field: "scale",
                reason: format!("expected finite value in 0.1..=2.0, got {}", self.scale),
            });
        }
        if self.max_pages == 0 {
            return Err(RenderError::InvalidOption {
                field: "max_pages",
                reason: "must be >= 1".to_string(),
            });
        }
        let (w, h) = self.page_size.dimensions_pt(self.orientation);
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return Err(RenderError::InvalidOption {
                field: "page_size",
                reason: format!("dimensions must be finite and positive, got {w}x{h} pt"),
            });
        }
        if !self.margins.top_pt.is_finite()
            || !self.margins.right_pt.is_finite()
            || !self.margins.bottom_pt.is_finite()
            || !self.margins.left_pt.is_finite()
            || self.margins.top_pt < 0.0
            || self.margins.right_pt < 0.0
            || self.margins.bottom_pt < 0.0
            || self.margins.left_pt < 0.0
        {
            return Err(RenderError::InvalidOption {
                field: "margins",
                reason: "margins must be finite and non-negative".to_string(),
            });
        }
        if let Some(ref base_url) = self.base_url {
            url::Url::parse(base_url).map_err(|e| RenderError::InvalidOption {
                field: "base_url",
                reason: format!("invalid URL `{base_url}`: {e}"),
            })?;
        }
        Ok(())
    }
}

/// Standard or custom paper dimensions.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PageSize {
    A3,
    A4,
    A5,
    B4,
    B5,
    Letter,
    Legal,
    Tabloid,
    Ledger,
    Custom { width_pt: f32, height_pt: f32 },
}

impl PageSize {
    pub const fn from_pt(width_pt: f32, height_pt: f32) -> Self {
        Self::Custom {
            width_pt,
            height_pt,
        }
    }

    pub const fn from_mm(width_mm: f32, height_mm: f32) -> Self {
        Self::Custom {
            width_pt: width_mm * PT_PER_MM,
            height_pt: height_mm * PT_PER_MM,
        }
    }

    pub const fn from_in(width_in: f32, height_in: f32) -> Self {
        Self::Custom {
            width_pt: width_in * PT_PER_INCH,
            height_pt: height_in * PT_PER_INCH,
        }
    }

    pub const fn from_px(width_px: f32, height_px: f32) -> Self {
        Self::Custom {
            width_pt: width_px / PX_PER_PT,
            height_pt: height_px / PX_PER_PT,
        }
    }

    /// Returns `(width_pt, height_pt)` adjusted for `orientation`.
    pub fn dimensions_pt(self, orientation: Orientation) -> (f32, f32) {
        let (w, h) = match self {
            Self::A3 => (297.0 * PT_PER_MM, 420.0 * PT_PER_MM),
            Self::A4 => (210.0 * PT_PER_MM, 297.0 * PT_PER_MM),
            Self::A5 => (148.0 * PT_PER_MM, 210.0 * PT_PER_MM),
            Self::B4 => (250.0 * PT_PER_MM, 353.0 * PT_PER_MM),
            Self::B5 => (176.0 * PT_PER_MM, 250.0 * PT_PER_MM),
            Self::Letter => (8.5 * PT_PER_INCH, 11.0 * PT_PER_INCH),
            Self::Legal => (8.5 * PT_PER_INCH, 14.0 * PT_PER_INCH),
            Self::Tabloid => (11.0 * PT_PER_INCH, 17.0 * PT_PER_INCH),
            Self::Ledger => (17.0 * PT_PER_INCH, 11.0 * PT_PER_INCH),
            Self::Custom {
                width_pt,
                height_pt,
            } => (width_pt, height_pt),
        };
        match orientation {
            Orientation::Portrait => (w, h),
            Orientation::Landscape => {
                if w < h {
                    (h, w)
                } else {
                    (w, h)
                }
            }
        }
    }

    /// Parses named sizes (`a4`, `letter`, ...) or `WxH` dimensions (`210mmx297mm`, `8.5inx11in`).
    pub fn parse_spec(spec: &str) -> Result<Self, RenderError> {
        let lower = spec.trim().to_ascii_lowercase();
        match lower.as_str() {
            "a3" => return Ok(Self::A3),
            "a4" => return Ok(Self::A4),
            "a5" => return Ok(Self::A5),
            "b4" => return Ok(Self::B4),
            "b5" => return Ok(Self::B5),
            "letter" => return Ok(Self::Letter),
            "legal" => return Ok(Self::Legal),
            "tabloid" => return Ok(Self::Tabloid),
            "ledger" => return Ok(Self::Ledger),
            _ => {}
        }

        if let Some((w_str, h_str)) = lower.split_once('x') {
            let width_pt =
                parse_length_pt(w_str.trim()).map_err(|reason| RenderError::InvalidOption {
                    field: "page_size",
                    reason,
                })?;
            let height_pt =
                parse_length_pt(h_str.trim()).map_err(|reason| RenderError::InvalidOption {
                    field: "page_size",
                    reason,
                })?;
            if width_pt <= 0.0 || height_pt <= 0.0 {
                return Err(RenderError::InvalidOption {
                    field: "page_size",
                    reason: format!("page dimensions must be positive: `{spec}`"),
                });
            }
            return Ok(Self::from_pt(width_pt, height_pt));
        }

        Err(RenderError::InvalidOption {
            field: "page_size",
            reason: format!(
                "unsupported page size `{spec}` (expected a3, a4, a5, b4, b5, letter, legal, tabloid, ledger, or WxH)"
            ),
        })
    }
}

/// Page orientation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum Orientation {
    #[default]
    Portrait,
    Landscape,
}

/// Page margins in PDF points (`pt`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Margins {
    pub top_pt: f32,
    pub right_pt: f32,
    pub bottom_pt: f32,
    pub left_pt: f32,
}

impl Margins {
    pub const ZERO: Self = Self {
        top_pt: 0.0,
        right_pt: 0.0,
        bottom_pt: 0.0,
        left_pt: 0.0,
    };

    pub const fn uniform_pt(pt: f32) -> Self {
        Self {
            top_pt: pt,
            right_pt: pt,
            bottom_pt: pt,
            left_pt: pt,
        }
    }

    pub const fn uniform_mm(mm: f32) -> Self {
        Self::uniform_pt(mm * PT_PER_MM)
    }

    pub const fn symmetric_mm(vertical_mm: f32, horizontal_mm: f32) -> Self {
        let v = vertical_mm * PT_PER_MM;
        let h = horizontal_mm * PT_PER_MM;
        Self {
            top_pt: v,
            right_pt: h,
            bottom_pt: v,
            left_pt: h,
        }
    }

    /// Parses CSS 1–4 value shorthand (`"15mm"`, `"10mm 20mm"`, `"12mm 16mm 12mm 16mm"`, `"0.5in"`).
    pub fn from_css_shorthand(spec: &str) -> Result<Self, RenderError> {
        let mut vals = Vec::new();
        for token in spec.split_whitespace() {
            let pt = parse_length_pt(token).map_err(|reason| RenderError::InvalidOption {
                field: "margin",
                reason,
            })?;
            if !pt.is_finite() || pt < 0.0 {
                return Err(RenderError::InvalidOption {
                    field: "margin",
                    reason: format!("margin must be non-negative: `{token}`"),
                });
            }
            vals.push(pt);
        }

        match vals.as_slice() {
            [a] => Ok(Self::uniform_pt(*a)),
            [v, h] => Ok(Self {
                top_pt: *v,
                right_pt: *h,
                bottom_pt: *v,
                left_pt: *h,
            }),
            [t, h, b] => Ok(Self {
                top_pt: *t,
                right_pt: *h,
                bottom_pt: *b,
                left_pt: *h,
            }),
            [t, r, b, l] => Ok(Self {
                top_pt: *t,
                right_pt: *r,
                bottom_pt: *b,
                left_pt: *l,
            }),
            _ => Err(RenderError::InvalidOption {
                field: "margin",
                reason: format!("expected 1 to 4 margin lengths, got `{spec}`"),
            }),
        }
    }
}

/// Parses a CSS length (`0`, `mm`, `cm`, `in`, `pt`, `px`; unitless numbers default to `px`? Wait: for explicit options require unit or `0`).
pub fn parse_length_pt(raw: &str) -> Result<f32, String> {
    let s = raw.trim().to_ascii_lowercase();
    if s == "0" {
        return Ok(0.0);
    }
    if let Some(v) = s.strip_suffix("mm") {
        return v
            .trim()
            .parse::<f32>()
            .map(|n| n * PT_PER_MM)
            .map_err(|_| format!("invalid mm length `{raw}`"));
    }
    if let Some(v) = s.strip_suffix("cm") {
        return v
            .trim()
            .parse::<f32>()
            .map(|n| n * 10.0 * PT_PER_MM)
            .map_err(|_| format!("invalid cm length `{raw}`"));
    }
    if let Some(v) = s.strip_suffix("in") {
        return v
            .trim()
            .parse::<f32>()
            .map(|n| n * PT_PER_INCH)
            .map_err(|_| format!("invalid in length `{raw}`"));
    }
    if let Some(v) = s.strip_suffix("pt") {
        return v
            .trim()
            .parse::<f32>()
            .map_err(|_| format!("invalid pt length `{raw}`"));
    }
    if let Some(v) = s.strip_suffix("px") {
        return v
            .trim()
            .parse::<f32>()
            .map(|n| n / PX_PER_PT)
            .map_err(|_| format!("invalid px length `{raw}`"));
    }
    Err(format!(
        "unsupported length `{raw}` (use mm, cm, in, pt, px, or 0)"
    ))
}

/// CSS `@media` type evaluated during styling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum MediaType {
    #[default]
    Print,
    Screen,
}

/// PDF document metadata embedded into the PDF info dictionary.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct PdfMetadata {
    /// Overrides HTML `<title>` when set.
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Vec<String>,
    /// Defaults to `"nochrome <CARGO_PKG_VERSION>"` when `None`.
    pub creator: Option<String>,
    /// Defaults to `"nochrome <CARGO_PKG_VERSION> (krilla)"` when `None`.
    pub producer: Option<String>,
    /// BCP-47 / RFC 3066 tag; falls back to `<html lang="...">` when `None`.
    pub language: Option<String>,
    /// Default [`CreationDate::Omit`] ensures byte-deterministic PDFs.
    pub creation_date: CreationDate,
    pub document_id: Option<String>,
}

/// Strategy for setting PDF `CreationDate`.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CreationDate {
    #[default]
    Omit,
    Now,
    Fixed(PdfDateTime),
}

/// Explicit UTC/offset PDF timestamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PdfDateTime {
    pub year: u16,
    pub month: Option<u8>,
    pub day: Option<u8>,
    pub hour: Option<u8>,
    pub minute: Option<u8>,
    pub second: Option<u8>,
    pub utc_offset_hour: Option<i8>,
    pub utc_offset_minute: u8,
}

impl PdfDateTime {
    /// Converts Unix epoch seconds (`i64`) into a UTC [`PdfDateTime`].
    pub fn from_unix_timestamp(epoch_secs: i64) -> Self {
        let days = epoch_secs.div_euclid(86_400);
        let secs_of_day = epoch_secs.rem_euclid(86_400) as u32;
        let hour = (secs_of_day / 3600) as u8;
        let minute = ((secs_of_day % 3600) / 60) as u8;
        let second = (secs_of_day % 60) as u8;

        // Howard Hinnant civil_from_days algorithm (valid across proleptic Gregorian calendar).
        let z = days + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = (z - era * 146_097) as u32;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = (yoe as i64) + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = (y + if m <= 2 { 1 } else { 0 }).clamp(0, 9999) as u16;

        Self {
            year,
            month: Some(m as u8),
            day: Some(d as u8),
            hour: Some(hour),
            minute: Some(minute),
            second: Some(second),
            utc_offset_hour: Some(0),
            utc_offset_minute: 0,
        }
    }

    /// Parses an ISO-8601 / RFC-3339 date/time string (`YYYY-MM-DD`, `YYYY-MM-DDTHH:MM:SSZ`, etc.).
    pub fn parse_rfc3339_or_iso(spec: &str) -> Result<Self, RenderError> {
        let s = spec.trim();
        let (date_part, time_part) = match s.split_once(['T', 't', ' ']) {
            Some((d, t)) => (d, Some(t)),
            None => (s, None),
        };
        let mut date_nums = date_part.split('-');
        let year = date_nums
            .next()
            .and_then(|v| v.parse::<u16>().ok())
            .ok_or_else(|| RenderError::InvalidOption {
                field: "creation_date",
                reason: format!("invalid ISO date `{spec}`"),
            })?;
        let month = date_nums
            .next()
            .map(|v| v.parse::<u8>())
            .transpose()
            .map_err(|_| RenderError::InvalidOption {
                field: "creation_date",
                reason: format!("invalid month in `{spec}`"),
            })?;
        let day = date_nums
            .next()
            .map(|v| v.parse::<u8>())
            .transpose()
            .map_err(|_| RenderError::InvalidOption {
                field: "creation_date",
                reason: format!("invalid day in `{spec}`"),
            })?;

        let (mut hour, mut minute, mut second) = (None, None, None);
        let (mut utc_offset_hour, mut utc_offset_minute) = (None, 0u8);

        if let Some(tp) = time_part {
            let (hms, tz) = if let Some(stripped) = tp.strip_suffix(['Z', 'z']) {
                utc_offset_hour = Some(0);
                (stripped, None)
            } else if let Some(pos) = tp.rfind(['+', '-']) {
                (&tp[..pos], Some(&tp[pos..]))
            } else {
                (tp, None)
            };

            let mut tnums = hms.split(':');
            if let Some(h) = tnums.next()
                && !h.is_empty()
            {
                hour = Some(h.parse::<u8>().map_err(|_| RenderError::InvalidOption {
                    field: "creation_date",
                    reason: format!("invalid hour in `{spec}`"),
                })?);
            }
            if let Some(m) = tnums.next() {
                minute = Some(m.parse::<u8>().map_err(|_| RenderError::InvalidOption {
                    field: "creation_date",
                    reason: format!("invalid minute in `{spec}`"),
                })?);
            }
            if let Some(sec_raw) = tnums.next() {
                let sec_int = sec_raw.split('.').next().unwrap_or(sec_raw);
                second = Some(
                    sec_int
                        .parse::<u8>()
                        .map_err(|_| RenderError::InvalidOption {
                            field: "creation_date",
                            reason: format!("invalid second in `{spec}`"),
                        })?,
                );
            }

            if let Some(tz_str) = tz {
                let sign: i8 = if tz_str.starts_with('-') { -1 } else { 1 };
                let rest = &tz_str[1..];
                let (oh_s, om_s) = rest.split_once(':').unwrap_or((rest, "0"));
                let oh = oh_s.parse::<i8>().map_err(|_| RenderError::InvalidOption {
                    field: "creation_date",
                    reason: format!("invalid timezone offset in `{spec}`"),
                })?;
                let om = om_s.parse::<u8>().map_err(|_| RenderError::InvalidOption {
                    field: "creation_date",
                    reason: format!("invalid timezone minute in `{spec}`"),
                })?;
                utc_offset_hour = Some(sign * oh);
                utc_offset_minute = om;
            }
        }

        Ok(Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            utc_offset_hour,
            utc_offset_minute,
        })
    }
}

/// Low-level PDF serialization flags.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct PdfOptions {
    pub compress: bool,
    pub xmp_metadata: bool,
    pub pretty: bool,
}

impl Default for PdfOptions {
    fn default() -> Self {
        Self {
            compress: true,
            xmp_metadata: false,
            pretty: false,
        }
    }
}

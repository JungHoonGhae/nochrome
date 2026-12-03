use std::path::PathBuf;

use clap::{ArgAction, Parser, ValueEnum};
use nochrome_core::{
    CreationDate, FontConfig, Margins, MediaType, Orientation, PageSize, PdfDateTime, PdfMetadata,
    PdfOptions, RemoteAccess, RenderError, RenderOptions, RendererConfig, ResourcePolicy,
    parse_length_pt,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum MediaArg {
    Print,
    Screen,
}

/// Zero-Chrome HTML + modern CSS to PDF CLI.
#[derive(Parser, Debug)]
#[command(
    name = "nochrome",
    version,
    about = "Zero-Chrome, pure-Rust HTML + modern CSS to PDF engine",
    disable_help_subcommand = true
)]
pub(crate) struct CliArgs {
    /// Input HTML file path, or `-` to read HTML from standard input.
    #[arg(value_name = "INPUT", required_unless_present_any = ["notices", "list_fonts"])]
    pub input: Option<String>,

    /// Output PDF file path, or `-` to write PDF bytes to standard output.
    #[arg(value_name = "OUTPUT", conflicts_with = "output")]
    pub output_pos: Option<String>,

    /// Output PDF file path, or `-` to write PDF bytes to standard output.
    #[arg(short = 'o', long = "output", value_name = "OUTPUT")]
    pub output: Option<String>,

    /// Paper size (`a3`, `a4`, `a5`, `b4`, `b5`, `letter`, `legal`, `tabloid`, `ledger`, or `WxH` such as `210mmx297mm`).
    #[arg(
        short = 'p',
        long = "page-size",
        alias = "format",
        default_value = "a4",
        value_name = "SIZE"
    )]
    pub page_size: String,

    /// Default page margins using CSS shorthand (`15mm`, `10mm 20mm`, `12mm 16mm 12mm 16mm`).
    #[arg(short = 'm', long = "margin", value_name = "SPEC")]
    pub margin: Option<String>,

    /// Override default top margin (`mm`, `cm`, `in`, `pt`, `px`, `0`).
    #[arg(long = "margin-top", value_name = "LEN")]
    pub margin_top: Option<String>,

    /// Override default right margin (`mm`, `cm`, `in`, `pt`, `px`, `0`).
    #[arg(long = "margin-right", value_name = "LEN")]
    pub margin_right: Option<String>,

    /// Override default bottom margin (`mm`, `cm`, `in`, `pt`, `px`, `0`).
    #[arg(long = "margin-bottom", value_name = "LEN")]
    pub margin_bottom: Option<String>,

    /// Override default left margin (`mm`, `cm`, `in`, `pt`, `px`, `0`).
    #[arg(long = "margin-left", value_name = "LEN")]
    pub margin_left: Option<String>,

    /// Use landscape page orientation.
    #[arg(long = "landscape")]
    pub landscape: bool,

    /// Content scale factor in `0.1 ..= 2.0`.
    #[arg(long = "scale", default_value_t = 1.0, value_name = "FLOAT")]
    pub scale: f32,

    /// Print CSS background colors and gradients (enabled by default).
    #[arg(long = "print-background", action = ArgAction::SetTrue, overrides_with = "no_print_background")]
    pub print_background: bool,

    /// Disable printing CSS background colors and gradients.
    #[arg(long = "no-print-background", action = ArgAction::SetTrue, overrides_with = "print_background")]
    pub no_print_background: bool,

    /// Prefer CSS `@page` size and margin rules over CLI options (enabled by default).
    #[arg(long = "prefer-css-page-size", action = ArgAction::SetTrue, overrides_with = "no_prefer_css_page_size")]
    pub prefer_css_page_size: bool,

    /// Ignore CSS `@page` size overrides and enforce CLI `--page-size`.
    #[arg(long = "no-prefer-css-page-size", action = ArgAction::SetTrue, overrides_with = "prefer_css_page_size")]
    pub no_prefer_css_page_size: bool,

    /// CSS `@media` type to evaluate.
    #[arg(long = "media", value_enum, default_value_t = MediaArg::Print)]
    pub media: MediaArg,

    /// Sandbox root directory for local `file://` and relative assets.
    #[arg(long = "base-dir", value_name = "DIR")]
    pub base_dir: Option<PathBuf>,

    /// Base URL used to resolve relative URLs inside HTML/CSS.
    #[arg(long = "base-url", value_name = "URL")]
    pub base_url: Option<String>,

    /// Allow remote public HTTP/HTTPS resource fetching.
    #[arg(long = "allow-remote")]
    pub allow_remote: bool,

    /// Allow fetching remote resources only from the specified hostnames (repeatable or comma-separated).
    #[arg(long = "allow-host", value_name = "HOST", value_delimiter = ',')]
    pub allow_host: Vec<String>,

    /// Allow private/loopback/link-local IPs when remote fetching is enabled.
    #[arg(long = "allow-private-ips")]
    pub allow_private_ips: bool,

    /// Single asset fetch timeout in milliseconds.
    #[arg(long = "timeout-ms", default_value_t = 5000, value_name = "MS")]
    pub timeout_ms: u64,

    /// Maximum size of a single sub-resource in MiB (total document limit is 4x).
    #[arg(long = "max-asset-mb", default_value_t = 16, value_name = "MIB")]
    pub max_asset_mb: usize,

    /// Local directory containing fonts to scan recursively (repeatable; also reads `NOCHROME_FONT_DIR`).
    #[arg(
        short = 'f',
        long = "font-dir",
        value_name = "DIR",
        env = "NOCHROME_FONT_DIR",
        value_delimiter = ':'
    )]
    pub font_dir: Vec<PathBuf>,

    /// Disable OS system font discovery for deterministic/container builds.
    #[arg(long = "no-system-fonts")]
    pub no_system_fonts: bool,

    /// List available font family names and exit.
    #[arg(long = "list-fonts")]
    pub list_fonts: bool,

    /// Override PDF document title.
    #[arg(long = "title", value_name = "STR")]
    pub title: Option<String>,

    /// Set PDF document author.
    #[arg(long = "author", value_name = "STR")]
    pub author: Option<String>,

    /// Set PDF document subject/description.
    #[arg(long = "subject", value_name = "STR")]
    pub subject: Option<String>,

    /// Set comma-separated PDF keywords.
    #[arg(long = "keywords", value_name = "CSV", value_delimiter = ',')]
    pub keywords: Vec<String>,

    /// Override PDF document BCP-47 language tag.
    #[arg(long = "lang", value_name = "TAG")]
    pub lang: Option<String>,

    /// PDF CreationDate (`omit`, `now`, or RFC3339/ISO8601; also reads `SOURCE_DATE_EPOCH`).
    #[arg(long = "creation-date", value_name = "SPEC")]
    pub creation_date: Option<String>,

    /// Disable Flate compression on PDF content streams.
    #[arg(long = "no-compress")]
    pub no_compress: bool,

    /// Emit machine-readable JSON diagnostics (`schema_version: "1.0"`).
    #[arg(long = "json")]
    pub json: bool,

    /// Fail with non-zero exit code if any warning is emitted.
    #[arg(long = "strict")]
    pub strict: bool,

    /// Suppress non-fatal warnings on stderr.
    #[arg(short = 'q', long = "quiet")]
    pub quiet: bool,

    /// Print embedded third-party license notices and exit.
    #[arg(long = "notices")]
    pub notices: bool,
}

impl CliArgs {
    pub(crate) fn raw_output_arg(&self) -> Option<&str> {
        self.output.as_deref().or(self.output_pos.as_deref())
    }

    pub(crate) fn build_renderer_config(&self) -> RendererConfig {
        let mut fonts = FontConfig::new().with_system_fonts(!self.no_system_fonts);
        for dir in &self.font_dir {
            if !dir.as_os_str().is_empty() {
                fonts = fonts.with_font_dir(dir);
            }
        }
        RendererConfig::new()
            .with_fonts(fonts)
            .with_resource_policy(self.build_resource_policy())
    }

    pub(crate) fn build_resource_policy(&self) -> ResourcePolicy {
        let mut policy = ResourcePolicy::default();
        policy.remote = if self.allow_remote {
            RemoteAccess::AllowAllPublic
        } else if !self.allow_host.is_empty() {
            RemoteAccess::AllowHosts(self.allow_host.clone())
        } else {
            RemoteAccess::Deny
        };
        policy.allow_private_ips = self.allow_private_ips;
        policy.timeout = std::time::Duration::from_millis(self.timeout_ms);
        policy.total_fetch_timeout =
            std::time::Duration::from_millis(self.timeout_ms.saturating_mul(3));
        policy.max_asset_bytes = self.max_asset_mb.saturating_mul(1024 * 1024);
        policy.max_total_asset_bytes = policy.max_asset_bytes.saturating_mul(4);
        policy
    }

    pub(crate) fn build_render_options(&self) -> Result<RenderOptions, RenderError> {
        let page_size = PageSize::parse_spec(&self.page_size)?;
        let orientation = if self.landscape {
            Orientation::Landscape
        } else {
            Orientation::Portrait
        };

        let mut margins = if let Some(ref spec) = self.margin {
            Margins::from_css_shorthand(spec)?
        } else {
            Margins::ZERO
        };
        let mut any_explicit_margin = self.margin.is_some();

        if let Some(ref v) = self.margin_top {
            margins.top_pt = parse_margin_side("margin-top", v)?;
            any_explicit_margin = true;
        }
        if let Some(ref v) = self.margin_right {
            margins.right_pt = parse_margin_side("margin-right", v)?;
            any_explicit_margin = true;
        }
        if let Some(ref v) = self.margin_bottom {
            margins.bottom_pt = parse_margin_side("margin-bottom", v)?;
            any_explicit_margin = true;
        }
        if let Some(ref v) = self.margin_left {
            margins.left_pt = parse_margin_side("margin-left", v)?;
            any_explicit_margin = true;
        }

        let media = match self.media {
            MediaArg::Print => MediaType::Print,
            MediaArg::Screen => MediaType::Screen,
        };

        let print_background = !self.no_print_background;
        let prefer_css_page_size = !self.no_prefer_css_page_size;

        let mut metadata = PdfMetadata::default();
        metadata.title = self.title.clone();
        metadata.author = self.author.clone();
        metadata.subject = self.subject.clone();
        metadata.keywords = self.keywords.clone();
        metadata.language = self.lang.clone();
        metadata.creation_date = parse_creation_date(self.creation_date.as_deref())?;

        let mut pdf = PdfOptions::default();
        pdf.compress = !self.no_compress;

        let mut opts = RenderOptions::new()
            .with_page_size(page_size)
            .with_orientation(orientation)
            .with_media(media)
            .with_scale(self.scale)
            .with_print_background(print_background)
            .with_prefer_css_page_size(prefer_css_page_size)
            .with_metadata(metadata)
            .with_pdf_options(pdf)
            .with_strict(self.strict);

        if any_explicit_margin {
            opts = opts.with_margins(margins);
        }
        if let Some(ref dir) = self.base_dir {
            opts = opts.with_base_dir(dir);
        }
        if let Some(ref url) = self.base_url {
            opts = opts.with_base_url(url);
        }

        Ok(opts)
    }
}

fn parse_margin_side(field: &'static str, raw: &str) -> Result<f32, RenderError> {
    let pt = parse_length_pt(raw).map_err(|reason| RenderError::InvalidOption { field, reason })?;
    if !pt.is_finite() || pt < 0.0 {
        return Err(RenderError::InvalidOption {
            field,
            reason: format!("margin must be non-negative: `{raw}`"),
        });
    }
    Ok(pt)
}

fn parse_creation_date(explicit: Option<&str>) -> Result<CreationDate, RenderError> {
    if let Some(spec) = explicit {
        let lower = spec.trim().to_ascii_lowercase();
        if lower == "omit" {
            return Ok(CreationDate::Omit);
        }
        if lower == "now" {
            return Ok(CreationDate::Now);
        }
        return Ok(CreationDate::Fixed(PdfDateTime::parse_rfc3339_or_iso(
            spec,
        )?));
    }

    if let Ok(raw_epoch) = std::env::var("SOURCE_DATE_EPOCH") {
        let trimmed = raw_epoch.trim();
        if !trimmed.is_empty() {
            let epoch = trimmed
                .parse::<i64>()
                .map_err(|_| RenderError::InvalidOption {
                    field: "creation_date",
                    reason: format!("invalid SOURCE_DATE_EPOCH value `{trimmed}`"),
                })?;
            return Ok(CreationDate::Fixed(PdfDateTime::from_unix_timestamp(epoch)));
        }
    }

    Ok(CreationDate::Omit)
}

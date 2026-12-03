use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use nochrome_ir::{InternalWarning, InternalWarningCode, LayoutDocument, PX_PER_PT};
use nochrome_layout::{
    FontRegistry, FontRegistryConfig, FontRegistrySource, LayoutError, LayoutMediaType,
    LayoutRequest, layout_html,
};
use nochrome_paginate::{PaginationError, PaginationOptions, paginate};
use nochrome_pdf::{PdfDateTimeIr, PdfEmitError, PdfEmitOptions, PdfMetadataIr, emit_pdf};
use url::Url;

use crate::error::RenderError;
use crate::options::{
    CreationDate, FontSource, MediaType, PdfDateTime, RenderOptions, RendererConfig,
};
use crate::report::{PageInfo, RenderOutput, RenderReport, RenderStats, map_internal_warning};
use crate::resource::{CoreResourceFetcher, DefaultResourceLoader, ResourceLoader};

/// Reusable, thread-safe (`Send + Sync`) HTML+CSS to PDF rendering engine.
///
/// Internally caches the discovered font collection (`FontContext` with shared `SourceCache`
/// and isolated per-document `@font-face` scope). Each render executes lock-free on the
/// caller's thread with `StyleThreading::Sequential` and zero `stdout` leaks.
#[derive(Clone)]
pub struct Renderer {
    font_registry: FontRegistry,
    config: RendererConfig,
}

impl Renderer {
    /// Initializes a [`Renderer`] with default settings (system fonts enabled, offline policy).
    pub fn new() -> Result<Self, RenderError> {
        Self::with_config(RendererConfig::default())
    }

    /// Initializes a [`Renderer`] with explicit font and resource settings.
    pub fn with_config(config: RendererConfig) -> Result<Self, RenderError> {
        let extra_fonts = config
            .fonts
            .extra_fonts
            .iter()
            .map(|src| match src {
                FontSource::Bytes {
                    data,
                    family_override,
                } => FontRegistrySource::Bytes {
                    data: Arc::clone(data),
                    family_override: family_override.clone(),
                },
                FontSource::Path(p) => FontRegistrySource::Path(p.clone()),
            })
            .collect();

        let font_cfg = FontRegistryConfig {
            use_system_fonts: config.fonts.use_system_fonts,
            font_dirs: config.fonts.font_dirs.clone(),
            extra_fonts,
            include_bullet_font: config.fonts.include_bullet_font,
        };
        let font_registry = FontRegistry::new(&font_cfg).map_err(|e| match e {
            LayoutError::FontLoad { reason } => RenderError::FontLoad { reason },
            LayoutError::LayoutFailed { reason } => RenderError::Layout { reason },
        })?;

        Ok(Self {
            font_registry,
            config,
        })
    }

    /// Renders an in-memory HTML string to PDF bytes and a diagnostic report.
    ///
    /// When `options.base_dir` is `None`, all local `file://` and relative file accesses are
    /// denied. Use [`RenderOptions::with_base_dir`] or [`Self::render_file`] when local assets
    /// are needed.
    pub fn render_html(
        &self,
        html: &str,
        options: &RenderOptions,
    ) -> Result<RenderOutput, RenderError> {
        options.validate()?;
        let t_total0 = Instant::now();

        let policy = options
            .resource_policy
            .as_ref()
            .unwrap_or(&self.config.default_resource_policy);
        let loader: Arc<dyn ResourceLoader> = match &self.config.resource_loader {
            Some(custom) => Arc::clone(custom),
            None => Arc::new(DefaultResourceLoader::new(
                policy.clone(),
                options.base_dir.as_ref(),
            )),
        };
        let fetcher = Arc::new(CoreResourceFetcher::new(loader, policy));

        let base_url = resolve_base_url(options);
        let (page_w_pt, page_h_pt) = options.page_size.dimensions_pt(options.orientation);
        let default_margins_px = [
            options.margins.top_pt * PX_PER_PT,
            options.margins.right_pt * PX_PER_PT,
            options.margins.bottom_pt * PX_PER_PT,
            options.margins.left_pt * PX_PER_PT,
        ];
        let media = match options.media {
            MediaType::Print => LayoutMediaType::Print,
            MediaType::Screen => LayoutMediaType::Screen,
        };
        let explicit_margins =
            options.explicit_margins || options.margins != crate::options::Margins::ZERO;

        let layout_out = layout_html(
            &self.font_registry,
            LayoutRequest {
                html,
                base_url,
                media,
                default_page_width_px: page_w_pt * PX_PER_PT,
                default_page_height_px: page_h_pt * PX_PER_PT,
                default_margins_px,
                prefer_css_page_size: options.prefer_css_page_size,
                explicit_margins,
                scale: options.scale,
                resource_fetcher: fetcher,
            },
        )
        .map_err(|e| match e {
            LayoutError::FontLoad { reason } => RenderError::FontLoad { reason },
            LayoutError::LayoutFailed { reason } => RenderError::Layout { reason },
        })?;

        let enriched_missing_glyphs = collect_missing_glyph_warning(&layout_out.document);

        let t_paginate0 = Instant::now();
        let paginated = paginate(
            layout_out.document,
            &PaginationOptions {
                max_pages: options.max_pages,
                scale: options.scale,
            },
        )
        .map_err(|e| match e {
            PaginationError::MaxPagesExceeded { max_pages } => RenderError::Pagination {
                reason: format!("exceeded max_pages limit ({max_pages})"),
            },
            PaginationError::InvalidLayout { reason } => RenderError::Pagination { reason },
        })?;
        let paginate_ms = t_paginate0.elapsed().as_secs_f64() * 1000.0;

        let t_emit0 = Instant::now();
        let pdf_out =
            emit_pdf(&paginated, &build_pdf_emit_options(options)).map_err(|e| match e {
                PdfEmitError::Encode { reason } => RenderError::PdfEncode { reason },
            })?;
        let pdf_emit_ms = t_emit0.elapsed().as_secs_f64() * 1000.0;

        let has_enriched_missing = enriched_missing_glyphs.is_some();
        let mut warnings: Vec<_> = layout_out
            .warnings
            .into_iter()
            .chain(pdf_out.warnings.into_iter().filter(|w| {
                !(has_enriched_missing && w.code == InternalWarningCode::MissingGlyphs)
            }))
            .chain(enriched_missing_glyphs)
            .map(map_internal_warning)
            .collect();

        if options.strict && !warnings.is_empty() {
            let first_code = warnings[0].code;
            let first_message = warnings[0].message.clone();
            return Err(RenderError::StrictModeFailed {
                count: warnings.len(),
                first_code,
                first_message,
                warnings,
            });
        }

        let pages: Vec<PageInfo> = paginated
            .pages
            .iter()
            .map(|p| PageInfo {
                index: (p.page_index + 1) as u32,
                width_pt: p.width_px / PX_PER_PT,
                height_pt: p.height_px / PX_PER_PT,
            })
            .collect();

        let total_ms = t_total0.elapsed().as_secs_f64() * 1000.0;
        let report = RenderReport {
            page_count: pages.len() as u32,
            pdf_bytes: pdf_out.pdf.len(),
            pages,
            warnings: std::mem::take(&mut warnings),
            stats: RenderStats {
                total_ms,
                parse_ms: layout_out.parse_ms,
                layout_ms: layout_out.layout_ms,
                paginate_ms,
                pdf_emit_ms,
                fonts_used: pdf_out.fonts_used,
                assets_loaded: layout_out.assets_loaded,
                assets_blocked: layout_out.assets_blocked,
                assets_failed: layout_out.assets_failed,
            },
        };

        Ok(RenderOutput {
            pdf: pdf_out.pdf,
            report,
        })
    }

    /// Reads an HTML file from disk and renders it to PDF.
    ///
    /// When `options.base_dir` is `None`, the input file's canonical parent directory is used.
    /// When `options.base_url` is `None`, the canonical input file URL is used.
    pub fn render_file(
        &self,
        path: impl AsRef<Path>,
        options: &RenderOptions,
    ) -> Result<RenderOutput, RenderError> {
        let path_ref = path.as_ref();
        let html = fs::read_to_string(path_ref).map_err(|source| RenderError::Io {
            context: format!("reading HTML input `{}`", path_ref.display()),
            source,
        })?;

        let mut derived = options.clone();
        if derived.base_dir.is_none() || derived.base_url.is_none() {
            let abs_path = fs::canonicalize(path_ref).unwrap_or_else(|_| path_ref.to_path_buf());
            if derived.base_dir.is_none()
                && let Some(parent) = abs_path.parent()
            {
                derived.base_dir = Some(parent.to_path_buf());
            }
            if derived.base_url.is_none()
                && let Ok(file_url) = Url::from_file_path(&abs_path)
            {
                derived.base_url = Some(file_url.to_string());
            }
        }

        self.render_html(&html, &derived)
    }

    /// Renders HTML and writes the resulting PDF bytes directly to `writer`, returning the report.
    pub fn render_html_to_writer(
        &self,
        html: &str,
        options: &RenderOptions,
        writer: &mut impl Write,
    ) -> Result<RenderReport, RenderError> {
        let output = self.render_html(html, options)?;
        writer
            .write_all(&output.pdf)
            .and_then(|()| writer.flush())
            .map_err(|source| RenderError::Io {
                context: "writing PDF output".to_string(),
                source,
            })?;
        Ok(output.report)
    }

    /// Returns sorted, deduplicated font family names registered on this [`Renderer`].
    pub fn font_families(&self) -> Vec<String> {
        self.font_registry.font_families()
    }
}

/// Convenience one-shot HTML-to-PDF render function.
///
/// Reusing a [`Renderer`] instance is recommended when rendering multiple documents.
pub fn render_html(html: &str, options: &RenderOptions) -> Result<RenderOutput, RenderError> {
    Renderer::new()?.render_html(html, options)
}

/// Convenience one-shot HTML file-to-PDF render function.
pub fn render_file(
    path: impl AsRef<Path>,
    options: &RenderOptions,
) -> Result<RenderOutput, RenderError> {
    Renderer::new()?.render_file(path, options)
}

fn resolve_base_url(options: &RenderOptions) -> Option<String> {
    if let Some(ref url) = options.base_url {
        return Some(url.clone());
    }
    if let Some(ref dir) = options.base_dir {
        let canon = fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
        if let Ok(url) = Url::from_directory_path(&canon) {
            return Some(url.to_string());
        }
    }
    None
}

fn build_pdf_emit_options(options: &RenderOptions) -> PdfEmitOptions {
    let version = env!("CARGO_PKG_VERSION");
    let creation_date = match options.metadata.creation_date {
        CreationDate::Omit => None,
        CreationDate::Now => {
            let secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            Some(to_pdf_datetime_ir(PdfDateTime::from_unix_timestamp(secs)))
        }
        CreationDate::Fixed(dt) => Some(to_pdf_datetime_ir(dt)),
    };

    PdfEmitOptions {
        compress: options.pdf.compress,
        xmp_metadata: options.pdf.xmp_metadata,
        pretty: options.pdf.pretty,
        print_background: options.print_background,
        draw_margin_boxes: true,
        scale: options.scale,
        metadata: PdfMetadataIr {
            title: options.metadata.title.clone(),
            author: options.metadata.author.clone(),
            subject: options.metadata.subject.clone(),
            keywords: options.metadata.keywords.clone(),
            creator: Some(
                options
                    .metadata
                    .creator
                    .clone()
                    .unwrap_or_else(|| format!("nochrome {version}")),
            ),
            producer: Some(
                options
                    .metadata
                    .producer
                    .clone()
                    .unwrap_or_else(|| format!("nochrome {version} (krilla)")),
            ),
            language: options.metadata.language.clone(),
            creation_date,
            document_id: options.metadata.document_id.clone(),
        },
    }
}

fn to_pdf_datetime_ir(dt: PdfDateTime) -> PdfDateTimeIr {
    PdfDateTimeIr {
        year: dt.year,
        month: dt.month,
        day: dt.day,
        hour: dt.hour,
        minute: dt.minute,
        second: dt.second,
        utc_offset_hour: dt.utc_offset_hour,
        utc_offset_minute: dt.utc_offset_minute,
    }
}

fn collect_missing_glyph_warning(doc: &LayoutDocument) -> Option<InternalWarning> {
    let mut missing_count: usize = 0;
    let mut samples: BTreeSet<char> = BTreeSet::new();
    let mut font_names: BTreeSet<String> = BTreeSet::new();

    for inline in &doc.inline_layouts {
        for line in &inline.lines {
            for run in &line.runs {
                let mut run_has_missing = false;
                for glyph in &run.glyphs {
                    if glyph.is_missing {
                        missing_count += 1;
                        run_has_missing = true;
                        if let Some(ch) = glyph.sample_char
                            && samples.len() < 12
                        {
                            samples.insert(ch);
                        }
                    }
                }
                if run_has_missing
                    && let Some(name) = FontRegistry::resolve_font_name(
                        run.font.bytes.as_bytes(),
                        run.font.face_index,
                    )
                {
                    font_names.insert(name);
                }
            }
        }
    }

    if missing_count == 0 {
        return None;
    }

    let sample_list: String = samples
        .iter()
        .map(|ch| format!("'{ch}' (U+{:04X})", *ch as u32))
        .collect::<Vec<_>>()
        .join(", ");
    let fonts_list: String = font_names.iter().cloned().collect::<Vec<_>>().join(", ");
    let primary_font = font_names.into_iter().next();

    let message = match (fonts_list.is_empty(), sample_list.is_empty()) {
        (false, false) => format!(
            "{missing_count} glyph(s) fell back to .notdef (GID 0) in font [{fonts_list}] for [{sample_list}]; mount matching fonts with --font-dir or use nochrome:kr"
        ),
        (true, false) => format!(
            "{missing_count} glyph(s) fell back to .notdef (GID 0) for [{sample_list}]; mount matching fonts with --font-dir or use nochrome:kr"
        ),
        (false, true) => format!(
            "{missing_count} glyph(s) fell back to .notdef (GID 0) in font [{fonts_list}]; mount matching fonts with --font-dir or use nochrome:kr"
        ),
        (true, true) => format!(
            "{missing_count} glyph(s) fell back to .notdef (GID 0); mount matching fonts with --font-dir or use nochrome:kr"
        ),
    };

    Some(InternalWarning {
        code: InternalWarningCode::MissingGlyphs,
        message,
        resource: primary_font,
    })
}

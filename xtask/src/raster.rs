use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use image::RgbImage;

/// Single rasterized PDF page with its MediaBox/render dimensions in points.
#[derive(Debug, Clone)]
pub struct RasterizedPage {
    pub page_index: usize,
    pub width_pt: f32,
    pub height_pt: f32,
    pub image: RgbImage,
}

/// Complete rasterized PDF document across all pages.
#[derive(Debug, Clone)]
pub struct RasterizedDocument {
    pub pages: Vec<RasterizedPage>,
}

/// Parsed page count and page dimensions from `pdfinfo`.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfInfoSummary {
    pub pages: usize,
    pub page_sizes_pt: Vec<(f32, f32)>,
}

/// Rasterizes all pages of `pdf_bytes` onto opaque white sRGB canvases via `hayro 0.9.0`.
pub fn rasterize_pdf_hayro(pdf_bytes: &[u8], dpi: f32) -> Result<RasterizedDocument> {
    if !dpi.is_finite() || dpi <= 0.0 {
        bail!("invalid DPI `{dpi}`");
    }
    let pdf = Pdf::new(Arc::new(pdf_bytes.to_vec()))
        .map_err(|err| anyhow!("hayro failed to parse PDF: {err:?}"))?;

    let cache = RenderCache::new();
    let interpreter_settings = InterpreterSettings::default();
    let render_settings = RenderSettings::default();
    let scale = dpi / 72.0;
    let pixmap_settings = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };

    let mut pages = Vec::new();
    for (page_index, page) in pdf.pages().iter().enumerate() {
        let (width_pt, height_pt) = page.render_dimensions();
        let pixmap = render(
            page,
            &cache,
            &interpreter_settings,
            &render_settings,
            &pixmap_settings,
        );
        let w = u32::from(pixmap.width());
        let h = u32::from(pixmap.height());
        let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
        for px in pixmap.data() {
            if px.a == 255 {
                rgb.extend_from_slice(&[px.r, px.g, px.b]);
            } else {
                let inv_a = 255u8.saturating_sub(px.a);
                rgb.push(px.r.saturating_add(inv_a));
                rgb.push(px.g.saturating_add(inv_a));
                rgb.push(px.b.saturating_add(inv_a));
            }
        }
        let image = RgbImage::from_raw(w, h, rgb)
            .context("hayro pixmap dimensions mismatch constructing RgbImage")?;
        pages.push(RasterizedPage {
            page_index,
            width_pt,
            height_pt,
            image,
        });
    }

    Ok(RasterizedDocument { pages })
}

/// Parses `pdfinfo` output (either global `Page size:` or `-f 1 -l N` per-page `Page K size:`).
pub fn parse_pdfinfo_output(stdout: &str) -> Result<PdfInfoSummary> {
    let mut pages: Option<usize> = None;
    let mut global_size: Option<(f32, f32)> = None;
    let mut per_page: Vec<(usize, (f32, f32))> = Vec::new();

    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Pages:") {
            if let Ok(n) = rest.trim().parse::<usize>() {
                pages = Some(n);
            }
        } else if let Some(rest) = trimmed.strip_prefix("Page size:") {
            global_size = parse_pts_pair(rest);
        } else if let Some(rest) = trimmed.strip_prefix("Page ")
            && let Some((num_part, after_size)) = rest.split_once("size:")
            && let Ok(page_num) = num_part.trim().parse::<usize>()
            && let Some(pair) = parse_pts_pair(after_size)
        {
            per_page.push((page_num, pair));
        }
    }

    per_page.sort_by_key(|(idx, _)| *idx);
    let page_count = pages.unwrap_or_else(|| {
        if !per_page.is_empty() {
            per_page.len()
        } else if global_size.is_some() {
            1
        } else {
            0
        }
    });

    let page_sizes_pt = if !per_page.is_empty() {
        per_page.into_iter().map(|(_, s)| s).collect()
    } else if let Some(sz) = global_size {
        vec![sz; page_count]
    } else {
        Vec::new()
    };

    Ok(PdfInfoSummary {
        pages: page_count,
        page_sizes_pt,
    })
}

fn parse_pts_pair(raw: &str) -> Option<(f32, f32)> {
    let before_pts = raw.split("pts").next()?.trim();
    let (w_str, h_str) = before_pts.split_once('x')?;
    let w = w_str.trim().parse::<f32>().ok()?;
    let h = h_str.trim().parse::<f32>().ok()?;
    Some((w, h))
}

/// Returns the installed Poppler (`pdftoppm`) version string, if available on `PATH`.
pub fn poppler_version() -> Option<String> {
    let out = Command::new("pdftoppm").arg("-v").output().ok()?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    for line in combined.lines() {
        if let Some(ver) = line.trim().strip_prefix("pdftoppm version ") {
            return Some(ver.trim().to_string());
        }
    }
    None
}

/// Inspects `pdf_path` via `pdfinfo -f 1 -l 9999`.
pub fn run_pdfinfo(pdf_path: &Path) -> Result<PdfInfoSummary> {
    let out = Command::new("pdfinfo")
        .arg("-f")
        .arg("1")
        .arg("-l")
        .arg("9999")
        .arg(pdf_path)
        .output()
        .with_context(|| format!("spawning pdfinfo for `{}`", pdf_path.display()))?;
    if !out.status.success() {
        bail!(
            "pdfinfo failed for `{}`: {}",
            pdf_path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    parse_pdfinfo_output(&String::from_utf8_lossy(&out.stdout))
}

/// Rasterizes all pages of `pdf_path` using Poppler `pdftoppm` into `work_dir`.
pub fn rasterize_pdf_poppler(
    pdf_path: &Path,
    dpi: u32,
    work_dir: &Path,
) -> Result<RasterizedDocument> {
    fs::create_dir_all(work_dir)
        .with_context(|| format!("creating poppler work dir `{}`", work_dir.display()))?;
    let info = run_pdfinfo(pdf_path)?;
    let prefix = work_dir.join("page");

    let out = Command::new("pdftoppm")
        .arg("-png")
        .arg("-r")
        .arg(dpi.to_string())
        .arg("-aa")
        .arg("yes")
        .arg("-aaVector")
        .arg("yes")
        .arg(pdf_path)
        .arg(&prefix)
        .output()
        .with_context(|| format!("spawning pdftoppm for `{}`", pdf_path.display()))?;
    if !out.status.success() {
        bail!(
            "pdftoppm failed for `{}`: {}",
            pdf_path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }

    let mut pngs: Vec<(usize, PathBuf)> = Vec::new();
    for entry in fs::read_dir(work_dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some(num_str) = stem.strip_prefix("page-")
            && let Ok(num) = num_str.parse::<usize>()
        {
            pngs.push((num, path));
        }
    }
    pngs.sort_by_key(|(num, _)| *num);

    if pngs.is_empty() {
        bail!("pdftoppm produced no PNG files in `{}`", work_dir.display());
    }

    let mut pages = Vec::with_capacity(pngs.len());
    for (idx, (_, png_path)) in pngs.into_iter().enumerate() {
        let dyn_img = image::open(&png_path)
            .with_context(|| format!("opening poppler PNG `{}`", png_path.display()))?;
        let (width_pt, height_pt) = info.page_sizes_pt.get(idx).copied().unwrap_or((0.0, 0.0));
        pages.push(RasterizedPage {
            page_index: idx,
            width_pt,
            height_pt,
            image: dyn_img.into_rgb8(),
        });
    }

    Ok(RasterizedDocument { pages })
}

#[cfg(test)]
mod tests {
    use nochrome_core::{FontConfig, RenderOptions, Renderer, RendererConfig};

    use super::*;

    #[test]
    fn hayro_rasterizes_nochrome_pdf_at_150_dpi_with_non_white_pixels() {
        let renderer = Renderer::with_config(
            RendererConfig::new().with_fonts(FontConfig::new().with_system_fonts(true)),
        )
        .unwrap();
        let html = r#"<!DOCTYPE html><html><head><style>
            @page { size: A4; margin: 15mm; }
            .banner { background: #0f172a; color: #ffffff; padding: 24px; font-size: 16pt; }
        </style></head><body><div class="banner">Raster Smoke Test</div></body></html>"#;

        let out = renderer.render_html(html, &RenderOptions::new()).unwrap();
        let doc = rasterize_pdf_hayro(&out.pdf, 150.0).unwrap();

        assert_eq!(doc.pages.len(), 1);
        let page = &doc.pages[0];
        assert!((page.width_pt - 595.28).abs() < 0.5, "w={}", page.width_pt);
        assert!(
            (page.height_pt - 841.89).abs() < 0.5,
            "h={}",
            page.height_pt
        );
        assert!((1238..=1242).contains(&page.image.width()));
        assert!((1752..=1756).contains(&page.image.height()));

        let has_non_white = page
            .image
            .pixels()
            .any(|p| p[0] < 240 || p[1] < 240 || p[2] < 240);
        assert!(
            has_non_white,
            "rasterized PDF page should not be blank white"
        );
    }

    #[test]
    fn parse_pdfinfo_output_handles_single_and_multipage_formats() {
        let single = "Producer:       Skia/PDF m145\nPages:          1\nPage size:      594.96 x 841.92 pts (A4)\n";
        let parsed1 = parse_pdfinfo_output(single).unwrap();
        assert_eq!(parsed1.pages, 1);
        assert_eq!(parsed1.page_sizes_pt, vec![(594.96, 841.92)]);

        let multi = "Pages:          3\nPage    1 size: 595.276 x 841.89 pts (A4)\nPage    2 size: 595.276 x 841.89 pts (A4)\nPage    3 size: 612 x 792 pts (letter)\n";
        let parsed3 = parse_pdfinfo_output(multi).unwrap();
        assert_eq!(parsed3.pages, 3);
        assert_eq!(
            parsed3.page_sizes_pt,
            vec![(595.276, 841.89), (595.276, 841.89), (612.0, 792.0)]
        );
    }
}

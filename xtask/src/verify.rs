use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use image::RgbImage;
use nochrome_core::{FontConfig, RenderOptions, Renderer, RendererConfig};
use rayon::prelude::*;

use crate::baselines::{
    BaselineEngineInfo, BaselineJob, BaselineRecord, BaselinesManifest, load_baselines_manifest,
    run_playwright_baselines, save_baselines_manifest,
};
use crate::diff::{compare_pages, render_diff_heatmap, render_side_by_side};
use crate::fixture::{FixtureMeta, audit_fixture_html, discover_fixtures};
use crate::fonts::{curl_download, ensure_fonts, load_manifest, sha256_file};
use crate::raster::{RasterizedPage, poppler_version, rasterize_pdf_hayro, rasterize_pdf_poppler};
use crate::report::{
    FixtureReport, PageArtifacts, PageCountReport, PageReport, PageSizeReport,
    PopplerCrossCheckReport, PopplerPageReport, RasterizerInfo, SummaryReport, VerifyReport,
    status_exit_code,
};
use crate::text::{
    TextCheckResult, evaluate_text_integrity, extract_text_poppler, extract_text_pure_rust,
};

/// CLI parameters for `cargo xtask verify`.
#[derive(Debug, Clone)]
pub struct VerifyArgs {
    pub fixture: Option<String>,
    pub cross_check_poppler: bool,
    pub update_baselines: bool,
    pub dpi: f32,
}

impl Default for VerifyArgs {
    fn default() -> Self {
        Self {
            fixture: None,
            cross_check_poppler: false,
            update_baselines: false,
            dpi: 150.0,
        }
    }
}

/// Options controlling a single [`verify_pdf_pair`] invocation.
#[derive(Debug, Clone)]
pub struct VerifyPairOptions {
    pub dpi: f32,
    pub cross_check_poppler: bool,
    pub artifact_dir: Option<PathBuf>,
    pub artifact_display_prefix: Option<String>,
    pub render_ms: f64,
}

impl Default for VerifyPairOptions {
    fn default() -> Self {
        Self {
            dpi: 150.0,
            cross_check_poppler: false,
            artifact_dir: None,
            artifact_display_prefix: None,
            render_ms: 0.0,
        }
    }
}

/// Executes the full end-to-end verification pipeline under `repo_root`.
pub fn run_verify(args: &VerifyArgs, repo_root: &Path) -> Result<(VerifyReport, u8)> {
    let fixtures_root = repo_root.join("tests/fixtures");
    let fonts_dir = fixtures_root.join("_fonts");
    let manifest_path = fonts_dir.join("manifest.json");
    let verify_root = repo_root.join("target/verify");
    let baselines_manifest_path = verify_root.join("baselines-manifest.json");
    let script_path = repo_root.join("xtask/scripts/generate-baselines.mjs");

    fs::create_dir_all(&verify_root)?;

    let manifest = load_manifest(&manifest_path)?;
    ensure_fonts(&fonts_dir, &manifest, false, curl_download)?;

    let specs = discover_fixtures(&fixtures_root, args.fixture.as_deref())?;
    for spec in &specs {
        let html = fs::read_to_string(&spec.html_path)
            .with_context(|| format!("reading `{}`", spec.html_path.display()))?;
        let violations = audit_fixture_html(&html);
        if !violations.is_empty() {
            anyhow::bail!(
                "fixture `{}` failed static hygiene audit:\n  - {}",
                spec.id,
                violations.join("\n  - ")
            );
        }
    }

    let mut baselines_manifest = load_baselines_manifest(&baselines_manifest_path);
    let mut pending_jobs = Vec::new();
    let mut html_hashes: BTreeMap<String, String> = BTreeMap::new();

    for spec in &specs {
        let html_sha = sha256_file(&spec.html_path)?;
        html_hashes.insert(spec.id.clone(), html_sha.clone());
        let golden_pdf = verify_root.join(&spec.id).join("golden.pdf");
        let cached_matches = !args.update_baselines
            && golden_pdf.is_file()
            && baselines_manifest.as_ref().is_some_and(|m| {
                m.fixtures
                    .get(&spec.id)
                    .is_some_and(|rec| rec.html_sha256 == html_sha)
            });
        if !cached_matches {
            pending_jobs.push(BaselineJob {
                fixture_id: spec.id.clone(),
                html_path: spec.html_path.clone(),
                pdf_path: golden_pdf,
            });
        }
    }

    let mut baseline_engine: Option<BaselineEngineInfo> =
        baselines_manifest.as_ref().map(|m| m.engine.clone());

    if !pending_jobs.is_empty() {
        let batch_out = run_playwright_baselines(&script_path, &pending_jobs)?;
        baseline_engine = Some(batch_out.engine.clone());

        let mut merged = baselines_manifest
            .take()
            .unwrap_or_else(|| BaselinesManifest {
                engine: batch_out.engine.clone(),
                fixtures: BTreeMap::new(),
            });
        merged.engine = batch_out.engine;
        for job in &pending_jobs {
            if let Some(sha) = html_hashes.get(&job.fixture_id) {
                merged.fixtures.insert(
                    job.fixture_id.clone(),
                    BaselineRecord {
                        html_sha256: sha.clone(),
                        pdf_path: format!("target/verify/{}/golden.pdf", job.fixture_id),
                    },
                );
            }
        }
        save_baselines_manifest(&baselines_manifest_path, &merged)?;
    }

    let renderer = Renderer::with_config(
        RendererConfig::new().with_fonts(
            FontConfig::new()
                .with_system_fonts(false)
                .with_font_dir(&fonts_dir)
                .with_bullet_font(true),
        ),
    )
    .context("initializing deterministic nochrome Renderer with static TTFs")?;

    let render_opts = RenderOptions::new().with_base_dir(&fixtures_root);
    let mut fixture_reports = Vec::with_capacity(specs.len());

    for spec in &specs {
        let fixture_out_dir = verify_root.join(&spec.id);
        fs::create_dir_all(&fixture_out_dir)?;

        let golden_path = fixture_out_dir.join("golden.pdf");
        let actual_path = fixture_out_dir.join("actual.pdf");

        let baseline_bytes = match fs::read(&golden_path) {
            Ok(b) => b,
            Err(err) => {
                fixture_reports.push(error_fixture_report(
                    &spec.meta,
                    format!(
                        "failed to read baseline PDF `{}`: {err}",
                        golden_path.display()
                    ),
                    0.0,
                ));
                continue;
            }
        };

        let rendered = match renderer.render_file(&spec.html_path, &render_opts) {
            Ok(out) => out,
            Err(err) => {
                fixture_reports.push(error_fixture_report(
                    &spec.meta,
                    format!("nochrome render failed: {err}"),
                    0.0,
                ));
                continue;
            }
        };

        if let Err(err) = fs::write(&actual_path, &rendered.pdf) {
            fixture_reports.push(error_fixture_report(
                &spec.meta,
                format!("failed to write `{}`: {err}", actual_path.display()),
                rendered.report.stats.total_ms,
            ));
            continue;
        }

        let pair_opts = VerifyPairOptions {
            dpi: args.dpi,
            cross_check_poppler: args.cross_check_poppler,
            artifact_dir: Some(fixture_out_dir),
            artifact_display_prefix: Some(format!("target/verify/{}", spec.id)),
            render_ms: round_ms(rendered.report.stats.total_ms),
        };

        let report = verify_pdf_pair(&baseline_bytes, &rendered.pdf, &spec.meta, &pair_opts);
        fixture_reports.push(report);
    }

    let cross_check_label = if args.cross_check_poppler {
        Some(format!(
            "poppler-{}",
            poppler_version().unwrap_or_else(|| "unknown".to_string())
        ))
    } else {
        None
    };

    let summary = summarize_fixtures(&fixture_reports);
    let exit_code = status_exit_code(&summary.status);
    let git_sha = current_git_sha(repo_root);
    let run_id = format!("{}-{git_sha}", current_utc_run_stamp());

    let full_report = VerifyReport {
        schema_version: "1.0".to_string(),
        run_id,
        git_sha,
        dpi: args.dpi,
        rasterizer: RasterizerInfo {
            primary: "hayro-0.9.0".to_string(),
            cross_check: cross_check_label,
        },
        baseline_engine,
        summary,
        fixtures: fixture_reports,
    };

    let json = serde_json::to_string_pretty(&full_report)?;
    fs::write(verify_root.join("report.json"), &json)?;
    let latest_dir = verify_root.join("latest");
    fs::create_dir_all(&latest_dir)?;
    fs::write(latest_dir.join("report.json"), &json)?;

    Ok((full_report, exit_code))
}

/// Core verification seam comparing two PDF byte buffers against `meta` expectations.
///
/// Executes Tier 1 `hayro` rasterization, MSSIM & AA-tolerant pixel diffing, spatial worst-diff
/// localization, PNG debug artifact emission, pure-Rust text-layer checks, and optional Tier 2
/// Poppler cross-verification.
pub fn verify_pdf_pair(
    baseline_pdf: &[u8],
    candidate_pdf: &[u8],
    meta: &FixtureMeta,
    opts: &VerifyPairOptions,
) -> FixtureReport {
    let base_doc = match rasterize_pdf_hayro(baseline_pdf, opts.dpi) {
        Ok(doc) => doc,
        Err(err) => {
            return error_fixture_report(
                meta,
                format!("baseline rasterization failed: {err}"),
                opts.render_ms,
            );
        }
    };
    let cand_doc = match rasterize_pdf_hayro(candidate_pdf, opts.dpi) {
        Ok(doc) => doc,
        Err(err) => {
            return error_fixture_report(
                meta,
                format!("candidate rasterization failed: {err}"),
                opts.render_ms,
            );
        }
    };

    let mut failure_reasons = Vec::new();
    let baseline_n = base_doc.pages.len();
    let candidate_n = cand_doc.pages.len();
    let expected_n = meta.expected_pages;
    let page_count_match =
        baseline_n == candidate_n && (expected_n == 0 || candidate_n == expected_n);

    if !page_count_match {
        failure_reasons.push(format!(
            "page count mismatch: expected {expected_n}, baseline {baseline_n}, candidate {candidate_n}"
        ));
    }

    let text_check = match extract_text_pure_rust(candidate_pdf) {
        Ok(extraction) => {
            let checked = evaluate_text_integrity(&extraction, &meta.required_tokens);
            collect_text_failures("hayro/pdf-extract", &checked, &mut failure_reasons);
            checked
        }
        Err(err) => {
            failure_reasons.push(format!("pure-Rust text extraction failed: {err}"));
            TextCheckResult {
                passed: false,
                extractor: "pdf-extract-0.12.1".to_string(),
                has_replacement_chars: false,
                replacement_char_count: 0,
                has_null_bytes: false,
                missing_global_tokens: meta.required_tokens.global.clone(),
                missing_page_tokens: Vec::new(),
            }
        }
    };

    if let Some(ref dir) = opts.artifact_dir
        && let Err(err) = fs::create_dir_all(dir)
    {
        failure_reasons.push(format!(
            "failed creating artifact dir `{}`: {err}",
            dir.display()
        ));
    }

    let pair_count = baseline_n.min(candidate_n);
    let page_results: Vec<(PageReport, Vec<String>)> = (0..pair_count)
        .into_par_iter()
        .map(|idx| verify_single_page(idx, &base_doc.pages[idx], &cand_doc.pages[idx], meta, opts))
        .collect();

    let mut pages = Vec::with_capacity(pair_count);
    for (page_rep, page_reasons) in page_results {
        failure_reasons.extend(page_reasons);
        pages.push(page_rep);
    }

    let cross_check = if opts.cross_check_poppler {
        match run_poppler_cross_check(baseline_pdf, candidate_pdf, meta, opts.dpi) {
            Ok(cc) => {
                if !cc.page_count_match {
                    failure_reasons.push("poppler cross-check: page count mismatch".to_string());
                }
                collect_text_failures("poppler/pdftotext", &cc.text_check, &mut failure_reasons);
                Some(cc)
            }
            Err(err) => {
                failure_reasons.push(format!("poppler cross-check failed: {err}"));
                None
            }
        }
    } else {
        None
    };

    let any_page_fail = pages.iter().any(|p| p.status == "fail");
    let any_page_warn = pages.iter().any(|p| p.status == "warn");

    let status = if !failure_reasons.is_empty() || any_page_fail {
        "fail".to_string()
    } else if any_page_warn {
        "warn".to_string()
    } else {
        "pass".to_string()
    };

    FixtureReport {
        id: meta.id.clone(),
        status,
        failure_reasons,
        render_ms: opts.render_ms,
        pdf_bytes: candidate_pdf.len(),
        page_count: PageCountReport {
            expected: expected_n,
            baseline: baseline_n,
            candidate: candidate_n,
            match_ok: page_count_match,
        },
        text_check,
        cross_check,
        pages,
    }
}

fn verify_single_page(
    idx: usize,
    base_page: &RasterizedPage,
    cand_page: &RasterizedPage,
    meta: &FixtureMeta,
    opts: &VerifyPairOptions,
) -> (PageReport, Vec<String>) {
    let page_num = idx + 1;
    let mut reasons = Vec::new();
    let tol = meta.page_size_tolerance_pt;
    let base_sz = [round_pt(base_page.width_pt), round_pt(base_page.height_pt)];
    let cand_sz = [round_pt(cand_page.width_pt), round_pt(cand_page.height_pt)];

    let mut size_match =
        (base_sz[0] - cand_sz[0]).abs() <= tol && (base_sz[1] - cand_sz[1]).abs() <= tol;
    if meta.page_size_pt[0] > 0.0
        && meta.page_size_pt[1] > 0.0
        && ((cand_sz[0] - meta.page_size_pt[0]).abs() > tol
            || (cand_sz[1] - meta.page_size_pt[1]).abs() > tol)
    {
        size_match = false;
    }

    if !size_match {
        reasons.push(format!(
            "page {page_num}: MediaBox mismatch (baseline {:.2}x{:.2}pt, candidate {:.2}x{:.2}pt, expected {:.2}x{:.2}pt ±{:.2}pt)",
            base_sz[0],
            base_sz[1],
            cand_sz[0],
            cand_sz[1],
            meta.page_size_pt[0],
            meta.page_size_pt[1],
            tol
        ));
    }

    let artifacts = match write_page_artifacts(
        page_num,
        &base_page.image,
        &cand_page.image,
        opts.artifact_dir.as_deref(),
        opts.artifact_display_prefix.as_deref(),
    ) {
        Ok(a) => a,
        Err(err) => {
            reasons.push(format!(
                "page {page_num}: writing PNG artifacts failed: {err}"
            ));
            PageArtifacts::default()
        }
    };

    match compare_pages(&base_page.image, &cand_page.image) {
        Ok(metrics) => {
            if metrics.ssim < meta.thresholds.min_mssim {
                reasons.push(format!(
                    "page {page_num}: ssim {:.4} < {:.4}",
                    metrics.ssim, meta.thresholds.min_mssim
                ));
            }
            if metrics.aa_diff_pct > meta.thresholds.max_diff_pct {
                reasons.push(format!(
                    "page {page_num}: aa_diff_pct {:.2}% > {:.2}%",
                    metrics.aa_diff_pct, meta.thresholds.max_diff_pct
                ));
            }

            let status = if !reasons.is_empty() {
                "fail".to_string()
            } else if metrics.ssim < meta.thresholds.warn_mssim
                || metrics.aa_diff_pct > meta.thresholds.warn_diff_pct
            {
                "warn".to_string()
            } else {
                "pass".to_string()
            };

            let report = PageReport {
                page: page_num,
                status,
                size_pt: PageSizeReport {
                    baseline: base_sz,
                    candidate: cand_sz,
                    match_ok: size_match,
                },
                dimensions_px: metrics.dimensions_px,
                ssim: metrics.ssim,
                aa_diff_pct: metrics.aa_diff_pct,
                raw_diff_pct: metrics.raw_diff_pct,
                bbox_of_max_diff: metrics.bbox_of_max_diff,
                hotspots: metrics.hotspots,
                artifacts,
            };
            (report, reasons)
        }
        Err(err) => {
            reasons.push(format!("page {page_num}: pixel comparison error: {err}"));
            let report = PageReport {
                page: page_num,
                status: "fail".to_string(),
                size_pt: PageSizeReport {
                    baseline: base_sz,
                    candidate: cand_sz,
                    match_ok: size_match,
                },
                dimensions_px: [cand_page.image.width(), cand_page.image.height()],
                ssim: 0.0,
                aa_diff_pct: 100.0,
                raw_diff_pct: 100.0,
                bbox_of_max_diff: None,
                hotspots: Vec::new(),
                artifacts,
            };
            (report, reasons)
        }
    }
}

fn write_page_artifacts(
    page_num: usize,
    golden: &RgbImage,
    actual: &RgbImage,
    artifact_dir: Option<&Path>,
    display_prefix: Option<&str>,
) -> Result<PageArtifacts> {
    let Some(dir) = artifact_dir else {
        return Ok(PageArtifacts::default());
    };
    let prefix = display_prefix
        .map(ToString::to_string)
        .unwrap_or_else(|| dir.display().to_string());

    let golden_name = format!("page-{page_num:02}-golden.png");
    let actual_name = format!("page-{page_num:02}-actual.png");
    let heatmap_name = format!("page-{page_num:02}-diff-heatmap.png");
    let sbs_name = format!("page-{page_num:02}-side-by-side.png");

    golden.save(dir.join(&golden_name))?;
    actual.save(dir.join(&actual_name))?;

    let mut heatmap_saved = false;
    let mut sbs_saved = false;
    if let Ok(heatmap) = render_diff_heatmap(golden, actual) {
        heatmap.save(dir.join(&heatmap_name))?;
        heatmap_saved = true;

        let sbs = render_side_by_side(golden, actual, &heatmap);
        sbs.save(dir.join(&sbs_name))?;
        sbs_saved = true;

        if page_num == 1 {
            heatmap.save(dir.join("diff-heatmap.png"))?;
            sbs.save(dir.join("side-by-side.png"))?;
        }
    }

    if page_num == 1 {
        golden.save(dir.join("golden.png"))?;
        actual.save(dir.join("actual.png"))?;
    }

    Ok(PageArtifacts {
        golden_png: Some(format!("{prefix}/{golden_name}")),
        actual_png: Some(format!("{prefix}/{actual_name}")),
        heatmap_png: heatmap_saved.then(|| format!("{prefix}/{heatmap_name}")),
        side_by_side_png: sbs_saved.then(|| format!("{prefix}/{sbs_name}")),
    })
}

fn run_poppler_cross_check(
    baseline_pdf: &[u8],
    candidate_pdf: &[u8],
    meta: &FixtureMeta,
    dpi: f32,
) -> Result<PopplerCrossCheckReport> {
    let tmp = tempfile::tempdir()?;
    let base_pdf = tmp.path().join("golden.pdf");
    let cand_pdf = tmp.path().join("actual.pdf");
    fs::write(&base_pdf, baseline_pdf)?;
    fs::write(&cand_pdf, candidate_pdf)?;

    let dpi_u32 = dpi.round().max(72.0) as u32;
    let base_doc = rasterize_pdf_poppler(&base_pdf, dpi_u32, &tmp.path().join("base-ppm"))?;
    let cand_doc = rasterize_pdf_poppler(&cand_pdf, dpi_u32, &tmp.path().join("cand-ppm"))?;

    let extraction = extract_text_poppler(&cand_pdf)?;
    let text_check = evaluate_text_integrity(&extraction, &meta.required_tokens);
    let page_count_match = base_doc.pages.len() == cand_doc.pages.len();
    let count = base_doc.pages.len().min(cand_doc.pages.len());

    let mut pages = Vec::with_capacity(count);
    for idx in 0..count {
        if let Ok(m) = compare_pages(&base_doc.pages[idx].image, &cand_doc.pages[idx].image) {
            pages.push(PopplerPageReport {
                page: idx + 1,
                ssim: m.ssim,
                aa_diff_pct: m.aa_diff_pct,
                raw_diff_pct: m.raw_diff_pct,
            });
        }
    }

    Ok(PopplerCrossCheckReport {
        poppler_version: poppler_version().unwrap_or_else(|| "unknown".to_string()),
        page_count_match,
        text_check,
        pages,
    })
}

fn collect_text_failures(label: &str, check: &TextCheckResult, reasons: &mut Vec<String>) {
    if check.has_replacement_chars {
        reasons.push(format!(
            "{label}: found {} U+FFFD replacement char(s) in extracted text",
            check.replacement_char_count
        ));
    }
    if check.has_null_bytes {
        reasons.push(format!("{label}: found null byte(s) in extracted text"));
    }
    for tok in &check.missing_global_tokens {
        reasons.push(format!("{label}: missing required global token '{tok}'"));
    }
    for mp in &check.missing_page_tokens {
        reasons.push(format!(
            "{label}: page {} missing required text token(s) {:?}",
            mp.page, mp.missing
        ));
    }
}

fn error_fixture_report(meta: &FixtureMeta, reason: String, render_ms: f64) -> FixtureReport {
    FixtureReport {
        id: meta.id.clone(),
        status: "error".to_string(),
        failure_reasons: vec![reason],
        render_ms,
        pdf_bytes: 0,
        page_count: PageCountReport {
            expected: meta.expected_pages,
            baseline: 0,
            candidate: 0,
            match_ok: false,
        },
        text_check: TextCheckResult {
            passed: false,
            extractor: "pdf-extract-0.12.1".to_string(),
            has_replacement_chars: false,
            replacement_char_count: 0,
            has_null_bytes: false,
            missing_global_tokens: Vec::new(),
            missing_page_tokens: Vec::new(),
        },
        cross_check: None,
        pages: Vec::new(),
    }
}

fn summarize_fixtures(fixtures: &[FixtureReport]) -> SummaryReport {
    let mut passed = 0usize;
    let mut warned = 0usize;
    let mut failed = 0usize;
    let mut errored = 0usize;
    let mut ssim_sum = 0.0_f64;
    let mut ssim_count = 0usize;
    let mut worst_ssim = f64::INFINITY;
    let mut worst_fixture = None;
    let mut worst_page = None;

    for fx in fixtures {
        match fx.status.as_str() {
            "pass" => passed += 1,
            "warn" => warned += 1,
            "fail" => failed += 1,
            _ => errored += 1,
        }
        for p in &fx.pages {
            ssim_sum += p.ssim;
            ssim_count += 1;
            if p.ssim < worst_ssim {
                worst_ssim = p.ssim;
                worst_fixture = Some(fx.id.clone());
                worst_page = Some(p.page);
            }
        }
    }

    let status = if errored > 0 {
        "error"
    } else if failed > 0 {
        "fail"
    } else if warned > 0 {
        "warn"
    } else {
        "pass"
    };

    let mean_ssim = if ssim_count > 0 {
        ((ssim_sum / (ssim_count as f64)) * 10_000.0).round() / 10_000.0
    } else {
        0.0
    };

    SummaryReport {
        status: status.to_string(),
        total_fixtures: fixtures.len(),
        passed,
        warned,
        failed,
        errored,
        mean_ssim,
        worst_fixture,
        worst_page,
    }
}

fn current_git_sha(repo_root: &Path) -> String {
    Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

fn current_utc_run_stamp() -> String {
    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = epoch.div_euclid(86_400);
    let secs_of_day = epoch.rem_euclid(86_400) as u32;
    let hour = secs_of_day / 3600;
    let min = (secs_of_day % 3600) / 60;
    let sec = secs_of_day % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{year:04}{m:02}{d:02}T{hour:02}{min:02}{sec:02}Z")
}

fn round_pt(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

fn round_ms(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

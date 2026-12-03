use anyhow::Result;

use serde::{Deserialize, Serialize};

use crate::baselines::BaselineEngineInfo;
use crate::diff::{DiffBBox, HotspotCell};
use crate::text::TextCheckResult;

/// Output format for `cargo xtask verify`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ReportFormat {
    Text,
    Json,
}

/// Complete verification report serialized to stdout (`--format json`) and `report.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VerifyReport {
    pub schema_version: String,
    pub run_id: String,
    pub git_sha: String,
    pub dpi: f32,
    pub rasterizer: RasterizerInfo,
    pub baseline_engine: Option<BaselineEngineInfo>,
    pub summary: SummaryReport,
    pub fixtures: Vec<FixtureReport>,
}

/// Rasterizer engine provenance.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RasterizerInfo {
    pub primary: String,
    pub cross_check: Option<String>,
}

/// Corpus-wide aggregate verification summary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SummaryReport {
    pub status: String,
    pub total_fixtures: usize,
    pub passed: usize,
    pub warned: usize,
    pub failed: usize,
    pub errored: usize,
    pub mean_ssim: f64,
    pub worst_fixture: Option<String>,
    pub worst_page: Option<usize>,
}

/// Verification result for a single fixture.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FixtureReport {
    pub id: String,
    pub status: String,
    pub failure_reasons: Vec<String>,
    pub render_ms: f64,
    pub pdf_bytes: usize,
    pub page_count: PageCountReport,
    pub text_check: TextCheckResult,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cross_check: Option<PopplerCrossCheckReport>,
    pub pages: Vec<PageReport>,
}

/// Page count parity across expected metadata, Playwright baseline, and `nochrome` candidate.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PageCountReport {
    pub expected: usize,
    pub baseline: usize,
    pub candidate: usize,
    #[serde(rename = "match")]
    pub match_ok: bool,
}

/// Per-page MediaBox dimensions in PDF points.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PageSizeReport {
    pub baseline: [f32; 2],
    pub candidate: [f32; 2],
    #[serde(rename = "match")]
    pub match_ok: bool,
}

/// Artifact paths written for a verified page under `target/verify/<fixture>/`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PageArtifacts {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub golden_png: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual_png: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heatmap_png: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side_by_side_png: Option<String>,
}

/// Per-page Tier 1 verification metrics and artifacts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PageReport {
    pub page: usize,
    pub status: String,
    pub size_pt: PageSizeReport,
    pub dimensions_px: [u32; 2],
    pub ssim: f64,
    pub aa_diff_pct: f64,
    pub raw_diff_pct: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bbox_of_max_diff: Option<DiffBBox>,
    pub hotspots: Vec<HotspotCell>,
    pub artifacts: PageArtifacts,
}

/// Optional Tier 2 Poppler (`pdftoppm` + `pdftotext`) cross-viewer sanity report.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PopplerCrossCheckReport {
    pub poppler_version: String,
    pub page_count_match: bool,
    pub text_check: TextCheckResult,
    pub pages: Vec<PopplerPageReport>,
}

/// Per-page Poppler raster comparison metrics.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PopplerPageReport {
    pub page: usize,
    pub ssim: f64,
    pub aa_diff_pct: f64,
    pub raw_diff_pct: f64,
}

/// Maps corpus summary status (`"pass" | "warn" | "fail" | "error"`) to process exit code.
pub fn status_exit_code(status: &str) -> u8 {
    match status {
        "pass" | "warn" => 0,
        "fail" => 1,
        _ => 2,
    }
}

/// Formats [`VerifyReport`] as pretty JSON.
pub fn format_json(report: &VerifyReport) -> Result<String> {
    Ok(serde_json::to_string_pretty(report)?)
}

/// Formats [`VerifyReport`] as a concise human-readable terminal table + diagnostics.
pub fn format_text(report: &VerifyReport) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    let _ = writeln!(
        out,
        "nochrome verify [{}] (run_id={}, dpi={}, rasterizer={}{})",
        report.summary.status.to_uppercase(),
        report.run_id,
        report.dpi,
        report.rasterizer.primary,
        report
            .rasterizer
            .cross_check
            .as_deref()
            .map(|cc| format!(" + {cc}"))
            .unwrap_or_default()
    );

    if let Some(ref engine) = report.baseline_engine {
        let _ = writeln!(
            out,
            "baseline: {} (Chromium {}, {})",
            engine.tool, engine.chromium_version, engine.host_os
        );
    }

    let _ = writeln!(
        out,
        "summary: {}/{} passed, {} warned, {} failed, {} errored (mean_ssim={:.4})",
        report.summary.passed,
        report.summary.total_fixtures,
        report.summary.warned,
        report.summary.failed,
        report.summary.errored,
        report.summary.mean_ssim
    );
    let _ = writeln!(out);

    for fx in &report.fixtures {
        let min_ssim = fx
            .pages
            .iter()
            .map(|p| p.ssim)
            .fold(f64::INFINITY, f64::min);
        let max_aa = fx
            .pages
            .iter()
            .map(|p| p.aa_diff_pct)
            .fold(0.0_f64, f64::max);
        let ssim_str = if fx.pages.is_empty() {
            "n/a".to_string()
        } else {
            format!("{min_ssim:.4}")
        };
        let _ = writeln!(
            out,
            "[{:<5}] {:<26} pages={}/{}/{} (exp/base/cand)  min_ssim={}  max_aa_diff={:.2}%  render={:.1}ms  text={}",
            fx.status.to_uppercase(),
            fx.id,
            fx.page_count.expected,
            fx.page_count.baseline,
            fx.page_count.candidate,
            ssim_str,
            max_aa,
            fx.render_ms,
            if fx.text_check.passed { "ok" } else { "FAIL" }
        );
        for reason in &fx.failure_reasons {
            let _ = writeln!(out, "        - {reason}");
        }
        for page in &fx.pages {
            if let Some(ref bbox) = page.bbox_of_max_diff
                && page.status != "pass"
            {
                let _ = writeln!(
                    out,
                    "        - page {} worst diff: {}x{} at ({},{}) [{}]",
                    page.page, bbox.w_px, bbox.h_px, bbox.x_px, bbox.y_px, bbox.region
                );
            }
        }
    }

    out
}

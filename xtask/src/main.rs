//! Workspace automation runner for `nochrome` (`cargo xtask ...`).

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use xtask::fonts::{curl_download, ensure_fonts, load_manifest};
use xtask::report::{ReportFormat, format_json, format_text};
use xtask::verify::{VerifyArgs, run_verify};

#[derive(Debug, Parser)]
#[command(
    name = "xtask",
    about = "nochrome workspace verification, font fetching, and automation tasks"
)]
struct XtaskCli {
    #[command(subcommand)]
    command: XtaskCommand,
}

#[derive(Debug, Subcommand)]
enum XtaskCommand {
    /// Render fixtures with nochrome, compare against Playwright golden PDFs, and emit report.
    Verify {
        /// Run verification only for a single fixture ID (e.g. `01-tailwind-invoice`).
        #[arg(long = "fixture", value_name = "NAME")]
        fixture: Option<String>,

        /// Output format (`text` or `json`).
        #[arg(long = "format", value_enum, default_value_t = ReportFormat::Text)]
        format: ReportFormat,

        /// Run Tier 2 Poppler (`pdftoppm` + `pdftotext`) cross-viewer verification.
        #[arg(long = "cross-check-poppler")]
        cross_check_poppler: bool,

        /// Regenerate Playwright (Chromium) golden baselines before comparing.
        #[arg(long = "update-baselines")]
        update_baselines: bool,

        /// Rasterization DPI for both Tier 1 (hayro) and Tier 2 (pdftoppm).
        #[arg(long = "dpi", default_value_t = 150.0, value_name = "FLOAT")]
        dpi: f32,
    },

    /// Download and SHA-256-verify pinned static TTF fonts into `tests/fixtures/_fonts/`.
    FetchFonts {
        /// Re-download all fonts even if matching SHA-256 files already exist locally.
        #[arg(long = "force")]
        force: bool,
    },

    /// Placeholder for third-party notice generation (implemented in Slice 4).
    Notices,

    /// Placeholder for public benchmark runner (implemented in Slice 4).
    Bench,
}

fn main() -> ExitCode {
    let cli = XtaskCli::parse();
    let repo_root = workspace_root();
    let mut out = io::stdout().lock();
    let mut err = io::stderr().lock();

    match cli.command {
        XtaskCommand::Verify {
            fixture,
            format,
            cross_check_poppler,
            update_baselines,
            dpi,
        } => {
            let args = VerifyArgs {
                fixture,
                cross_check_poppler,
                update_baselines,
                dpi,
            };
            match run_verify(&args, &repo_root) {
                Ok((report, code)) => {
                    let rendered = match format {
                        ReportFormat::Json => format_json(&report),
                        ReportFormat::Text => Ok(format_text(&report)),
                    };
                    match rendered {
                        Ok(text) => {
                            let _ = writeln!(out, "{text}");
                            let _ = out.flush();
                            ExitCode::from(code)
                        }
                        Err(e) => {
                            let _ = writeln!(err, "error formatting report: {e:#}");
                            ExitCode::from(2)
                        }
                    }
                }
                Err(e) => {
                    let _ = writeln!(err, "error running verify: {e:#}");
                    ExitCode::from(2)
                }
            }
        }
        XtaskCommand::FetchFonts { force } => {
            let fonts_dir = repo_root.join("tests/fixtures/_fonts");
            let manifest_path = fonts_dir.join("manifest.json");
            match load_manifest(&manifest_path)
                .and_then(|m| ensure_fonts(&fonts_dir, &m, force, curl_download))
            {
                Ok(rep) => {
                    let _ = writeln!(
                        out,
                        "verified {} static TTF font(s) ({} downloaded) in {}",
                        rep.verified,
                        rep.downloaded,
                        fonts_dir.display()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    let _ = writeln!(err, "fetch-fonts failed: {e:#}");
                    ExitCode::from(2)
                }
            }
        }
        XtaskCommand::Notices => {
            let _ = writeln!(
                out,
                "xtask `notices` is reserved for Slice 4 (#16); THIRD_PARTY_NOTICES.md is owned by Slice 4."
            );
            ExitCode::SUCCESS
        }
        XtaskCommand::Bench => {
            let _ = writeln!(
                out,
                "xtask `bench` is reserved for Slice 4 (#16); benchmarks/ is owned by Slice 4."
            );
            ExitCode::SUCCESS
        }
    }
}

fn workspace_root() -> PathBuf {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| manifest_dir.to_path_buf())
}

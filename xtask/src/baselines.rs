use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

/// Provenance for the Playwright/Chromium baseline engine.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BaselineEngineInfo {
    pub tool: String,
    pub chromium_version: String,
    pub host_os: String,
}

/// Single baseline render job passed to `generate-baselines.mjs`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BaselineJob {
    pub fixture_id: String,
    pub html_path: PathBuf,
    pub pdf_path: PathBuf,
}

/// Per-fixture metadata emitted by `generate-baselines.mjs`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BaselineResultEntry {
    pub fixture_id: String,
    pub html_path: String,
    pub pdf_path: String,
    pub pdf_bytes: u64,
    pub render_ms: f64,
}

/// JSON payload written to stdout by `generate-baselines.mjs`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BaselineBatchOutput {
    pub engine: BaselineEngineInfo,
    pub results: Vec<BaselineResultEntry>,
}

/// Persisted baseline manifest stored under `target/verify/baselines-manifest.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BaselinesManifest {
    pub engine: BaselineEngineInfo,
    pub fixtures: BTreeMap<String, BaselineRecord>,
}

/// Per-fixture checksum record inside [`BaselinesManifest`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BaselineRecord {
    pub html_sha256: String,
    pub pdf_path: String,
}

pub fn load_baselines_manifest(path: &Path) -> Option<BaselinesManifest> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_baselines_manifest(path: &Path, manifest: &BaselinesManifest) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(manifest)?;
    fs::write(path, json)
        .with_context(|| format!("writing baselines manifest `{}`", path.display()))?;
    Ok(())
}

/// Executes `node <script_path> --batch <jobs.json>` to generate Playwright golden PDFs.
pub fn run_playwright_baselines(
    script_path: &Path,
    jobs: &[BaselineJob],
) -> Result<BaselineBatchOutput> {
    if !script_path.is_file() {
        bail!(
            "Playwright baseline script not found at `{}`",
            script_path.display()
        );
    }
    let batch_file = tempfile::NamedTempFile::new().context("creating temporary batch JSON")?;
    let payload = serde_json::to_string_pretty(jobs)?;
    fs::write(batch_file.path(), payload)?;

    let out = Command::new("node")
        .arg(script_path)
        .arg("--batch")
        .arg(batch_file.path())
        .output()
        .with_context(|| format!("spawning node `{}`", script_path.display()))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        bail!(
            "generate-baselines.mjs failed ({}):\nstderr: {}\nstdout: {}",
            out.status,
            stderr.trim(),
            stdout.trim()
        );
    }

    let parsed: BaselineBatchOutput = serde_json::from_slice(&out.stdout).with_context(|| {
        format!(
            "parsing JSON output from `{}`:\n{}",
            script_path.display(),
            String::from_utf8_lossy(&out.stdout)
        )
    })?;
    Ok(parsed)
}

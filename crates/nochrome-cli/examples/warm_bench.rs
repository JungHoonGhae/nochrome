use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use nochrome_core::{FontConfig, RenderOptions, Renderer, RendererConfig};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            let mut err = io::stderr().lock();
            let _ = writeln!(err, "warm_bench error: {msg}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mut font_dirs: Vec<PathBuf> = Vec::new();
    let mut warmup: usize = 5;
    let mut runs: usize = 50;
    let mut out_pdf: Option<PathBuf> = None;
    let mut html_path: Option<PathBuf> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--font-dir" => {
                let val = args.next().ok_or("missing value for --font-dir")?;
                font_dirs.push(PathBuf::from(val));
            }
            "--warmup" => {
                let val = args.next().ok_or("missing value for --warmup")?;
                warmup = val.parse().map_err(|e| format!("invalid --warmup: {e}"))?;
            }
            "--runs" => {
                let val = args.next().ok_or("missing value for --runs")?;
                runs = val
                    .parse::<usize>()
                    .map_err(|e| format!("invalid --runs: {e}"))?;
                if runs == 0 {
                    return Err("--runs must be >= 1".to_string());
                }
            }
            "--out-pdf" => {
                let val = args.next().ok_or("missing value for --out-pdf")?;
                out_pdf = Some(PathBuf::from(val));
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown flag `{other}`"));
            }
            path => {
                if html_path.is_some() {
                    return Err("expected a single HTML input path".to_string());
                }
                html_path = Some(PathBuf::from(path));
            }
        }
    }

    let html_path = html_path.ok_or("missing HTML input path")?;
    let canon_html = fs::canonicalize(&html_path)
        .map_err(|e| format!("failed to canonicalize {}: {e}", html_path.display()))?;
    let html = fs::read_to_string(&canon_html)
        .map_err(|e| format!("failed to read {}: {e}", canon_html.display()))?;
    let base_dir = canon_html
        .parent()
        .map(Path::to_path_buf)
        .ok_or("HTML input has no parent directory")?;

    let mut font_cfg = FontConfig::new().with_system_fonts(false);
    for dir in font_dirs {
        font_cfg = font_cfg.with_font_dir(dir);
    }

    let t_init = Instant::now();
    let renderer = Renderer::with_config(RendererConfig::new().with_fonts(font_cfg))
        .map_err(|e| format!("failed to initialize renderer: {e}"))?;
    let init_ms = t_init.elapsed().as_secs_f64() * 1000.0;

    let options = RenderOptions::new().with_base_dir(base_dir);

    for _ in 0..warmup {
        renderer
            .render_html(&html, &options)
            .map_err(|e| format!("warmup render failed: {e}"))?;
    }

    let mut samples_ms = Vec::with_capacity(runs);
    let mut last_out = None;
    for _ in 0..runs {
        let t0 = Instant::now();
        let out = renderer
            .render_html(&html, &options)
            .map_err(|e| format!("timed render failed: {e}"))?;
        samples_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        last_out = Some(out);
    }

    let final_out = last_out.expect("runs >= 1");
    if let Some(ref pdf_path) = out_pdf {
        fs::write(pdf_path, &final_out.pdf)
            .map_err(|e| format!("failed writing {}: {e}", pdf_path.display()))?;
    }

    samples_ms.sort_by(f64::total_cmp);
    let p50_ms = percentile(&samples_ms, 50.0);
    let p95_ms = percentile(&samples_ms, 95.0);
    let min_ms = samples_ms[0];
    let max_ms = samples_ms[samples_ms.len() - 1];
    let mean_ms = samples_ms.iter().sum::<f64>() / (samples_ms.len() as f64);

    let payload = serde_json::json!({
        "init_ms": init_ms,
        "warmup": warmup,
        "runs": runs,
        "min_ms": min_ms,
        "p50_ms": p50_ms,
        "p95_ms": p95_ms,
        "max_ms": max_ms,
        "mean_ms": mean_ms,
        "page_count": final_out.report.page_count,
        "pdf_bytes": final_out.report.pdf_bytes,
    });

    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{payload}").map_err(|e| format!("stdout write failed: {e}"))?;
    stdout
        .flush()
        .map_err(|e| format!("stdout flush failed: {e}"))?;
    Ok(())
}

fn percentile(sorted: &[f64], pct: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let rank = ((pct / 100.0) * (sorted.len() as f64)).ceil() as usize;
    let idx = rank.saturating_sub(1).min(sorted.len() - 1);
    sorted[idx]
}

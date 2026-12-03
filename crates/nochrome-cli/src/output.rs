use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nochrome_core::{ErrorCode, PageInfo, RenderError, RenderReport, RenderStats, RenderWarning};
use serde::Serialize;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub(crate) enum OutputTarget {
    File(PathBuf),
    Stdout,
}

#[derive(Serialize)]
pub(crate) struct JsonSuccessReport<'a> {
    schema_version: &'static str,
    ok: bool,
    exit_code: u8,
    output: &'a str,
    page_count: u32,
    pdf_bytes: usize,
    pages: &'a [PageInfo],
    warnings: &'a [RenderWarning],
    stats: &'a RenderStats,
}

#[derive(Serialize)]
pub(crate) struct JsonErrorBody<'a> {
    code: ErrorCode,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    resource: Option<&'a str>,
}

#[derive(Serialize)]
pub(crate) struct JsonErrorReport<'a> {
    schema_version: &'static str,
    ok: bool,
    exit_code: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<&'a str>,
    error: JsonErrorBody<'a>,
    warnings: &'a [RenderWarning],
}

#[derive(Serialize)]
pub(crate) struct JsonFontListReport<'a> {
    schema_version: &'static str,
    ok: bool,
    exit_code: u8,
    fonts: &'a [String],
}

pub(crate) fn resolve_output_target(input: &str, explicit_output: Option<&str>) -> OutputTarget {
    if input == "-" {
        match explicit_output {
            None | Some("-") => OutputTarget::Stdout,
            Some(p) => OutputTarget::File(PathBuf::from(p)),
        }
    } else {
        match explicit_output {
            Some("-") => OutputTarget::Stdout,
            Some(p) => OutputTarget::File(PathBuf::from(p)),
            None => {
                let in_path = Path::new(input);
                OutputTarget::File(in_path.with_extension("pdf"))
            }
        }
    }
}

pub(crate) fn paths_refer_to_same_file(input: &Path, output: &Path) -> bool {
    let Ok(in_canon) = fs::canonicalize(input) else {
        return false;
    };
    if let Ok(out_canon) = fs::canonicalize(output) {
        return in_canon == out_canon;
    }
    false
}

/// Writes `bytes` to `target` atomically when `target` is a regular file path
/// (or non-existent), and directly when `target` is a special file (`/dev/null`, FIFO).
pub(crate) fn write_pdf_atomic(target: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Ok(meta) = fs::symlink_metadata(target)
        && !meta.file_type().is_file()
    {
        let mut f = OpenOptions::new().write(true).open(target)?;
        f.write_all(bytes)?;
        return f.flush();
    }

    let parent = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let pid = std::process::id();
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".nochrome-{pid}-{seq}.tmp"));

    struct TempCleanup(PathBuf, bool);
    impl Drop for TempCleanup {
        fn drop(&mut self) {
            if self.1 {
                let _ = fs::remove_file(&self.0);
            }
        }
    }

    let mut guard = TempCleanup(tmp_path.clone(), true);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp_path)?;
    file.write_all(bytes)?;
    file.flush()?;
    drop(file);

    fs::rename(&tmp_path, target)?;
    guard.1 = false;
    Ok(())
}

pub(crate) fn emit_success_json(
    out: &mut impl Write,
    output_label: &str,
    report: &RenderReport,
) -> io::Result<()> {
    let payload = JsonSuccessReport {
        schema_version: "1.0",
        ok: true,
        exit_code: 0,
        output: output_label,
        page_count: report.page_count,
        pdf_bytes: report.pdf_bytes,
        pages: &report.pages,
        warnings: &report.warnings,
        stats: &report.stats,
    };
    serde_json::to_writer(&mut *out, &payload).map_err(io::Error::other)?;
    writeln!(out)?;
    out.flush()
}

pub(crate) fn emit_error_json(
    out: &mut (impl Write + ?Sized),
    exit_code: u8,
    output_label: Option<&str>,
    code: ErrorCode,
    message: String,
    resource: Option<&str>,
    warnings: &[RenderWarning],
) -> io::Result<()> {
    let payload = JsonErrorReport {
        schema_version: "1.0",
        ok: false,
        exit_code,
        output: output_label,
        error: JsonErrorBody {
            code,
            message,
            resource,
        },
        warnings,
    };
    serde_json::to_writer(&mut *out, &payload).map_err(io::Error::other)?;
    writeln!(out)?;
    out.flush()
}

pub(crate) fn emit_font_list_json(out: &mut impl Write, fonts: &[String]) -> io::Result<()> {
    let payload = JsonFontListReport {
        schema_version: "1.0",
        ok: true,
        exit_code: 0,
        fonts,
    };
    serde_json::to_writer(&mut *out, &payload).map_err(io::Error::other)?;
    writeln!(out)?;
    out.flush()
}

pub(crate) fn render_error_warnings(err: &RenderError) -> &[RenderWarning] {
    match err {
        RenderError::StrictModeFailed { warnings, .. } => warnings.as_slice(),
        _ => &[],
    }
}

mod cli;
mod output;

use std::ffi::OsString;
use std::io::{self, IsTerminal, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use nochrome_core::{ErrorCode, RenderError, Renderer, WarningCode};

use crate::cli::CliArgs;
use crate::output::{
    OutputTarget, emit_error_json, emit_font_list_json, emit_success_json,
    paths_refer_to_same_file, render_error_warnings, resolve_output_target, write_pdf_atomic,
};

// Symlink to the workspace root file, so `cargo package` ships it inside the crate.
const NOTICES_TEXT: &str = include_str!("../THIRD_PARTY_NOTICES.md");

fn main() -> ExitCode {
    let mut stdin = io::stdin().lock();
    let stdout = io::stdout();
    let stdout_is_tty = stdout.is_terminal();
    let mut stdout_lock = stdout.lock();
    let mut stderr_lock = io::stderr().lock();

    let code = run_cli(
        std::env::args_os(),
        &mut stdin,
        &mut stdout_lock,
        &mut stderr_lock,
        stdout_is_tty,
    );
    ExitCode::from(code)
}

pub(crate) fn run_cli<I, T>(
    args: I,
    stdin: &mut impl Read,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
    stdout_is_tty: bool,
) -> u8
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let parsed = match CliArgs::try_parse_from(args) {
        Ok(cli) => cli,
        Err(err) => {
            use clap::error::ErrorKind;
            match err.kind() {
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
                    let _ = write!(stdout, "{err}");
                    let _ = stdout.flush();
                    return 0;
                }
                _ => {
                    let _ = write!(stderr, "{err}");
                    let _ = stderr.flush();
                    return 2;
                }
            }
        }
    };

    if parsed.notices {
        let _ = write!(stdout, "{NOTICES_TEXT}");
        let _ = stdout.flush();
        return 0;
    }

    let renderer = match Renderer::with_config(parsed.build_renderer_config()) {
        Ok(r) => r,
        Err(err) => {
            return report_render_error(&parsed, None, false, &err, stdout, stderr);
        }
    };

    if parsed.list_fonts {
        let families = renderer.font_families();
        if parsed.json {
            let _ = emit_font_list_json(stdout, &families);
        } else {
            for fam in &families {
                let _ = writeln!(stdout, "{fam}");
            }
            let _ = stdout.flush();
        }
        return 0;
    }

    let input = parsed
        .input
        .as_deref()
        .expect("clap ensures INPUT is present when neither --notices nor --list-fonts");
    let target = resolve_output_target(input, parsed.raw_output_arg());
    let streaming_stdout = matches!(target, OutputTarget::Stdout);
    let output_label = match &target {
        OutputTarget::Stdout => "-".to_string(),
        OutputTarget::File(p) => p.display().to_string(),
    };

    if streaming_stdout && stdout_is_tty {
        let msg = "refusing to write binary PDF to a terminal; pass -o <FILE> or redirect stdout"
            .to_string();
        let err = RenderError::InvalidOption {
            field: "output",
            reason: msg,
        };
        return report_render_error(&parsed, Some(&output_label), false, &err, stdout, stderr);
    }

    if let OutputTarget::File(ref out_path) = target
        && input != "-"
        && paths_refer_to_same_file(Path::new(input), out_path)
    {
        let err = RenderError::InvalidOption {
            field: "output",
            reason: format!(
                "output path `{}` resolves to the same file as input",
                out_path.display()
            ),
        };
        return report_render_error(&parsed, Some(&output_label), false, &err, stdout, stderr);
    }

    let options = match parsed.build_render_options() {
        Ok(opts) => opts,
        Err(err) => {
            return report_render_error(
                &parsed,
                Some(&output_label),
                streaming_stdout,
                &err,
                stdout,
                stderr,
            );
        }
    };

    let render_res = if input == "-" {
        let mut html = String::new();
        match stdin.read_to_string(&mut html) {
            Ok(_) => renderer.render_html(&html, &options),
            Err(source) => Err(RenderError::Io {
                context: "reading HTML from stdin".to_string(),
                source,
            }),
        }
    } else {
        renderer.render_file(input, &options)
    };

    let output = match render_res {
        Ok(out) => out,
        Err(err) => {
            return report_render_error(
                &parsed,
                Some(&output_label),
                streaming_stdout,
                &err,
                stdout,
                stderr,
            );
        }
    };

    match &target {
        OutputTarget::Stdout => {
            if let Err(source) = stdout.write_all(&output.pdf).and_then(|()| stdout.flush()) {
                let err = RenderError::Io {
                    context: "writing PDF to stdout".to_string(),
                    source,
                };
                return report_render_error(
                    &parsed,
                    Some(&output_label),
                    true,
                    &err,
                    stdout,
                    stderr,
                );
            }
        }
        OutputTarget::File(path) => {
            if let Err(source) = write_pdf_atomic(path, &output.pdf) {
                let err = RenderError::Io {
                    context: format!("writing PDF output `{}`", path.display()),
                    source,
                };
                return report_render_error(
                    &parsed,
                    Some(&output_label),
                    false,
                    &err,
                    stdout,
                    stderr,
                );
            }
        }
    }

    if parsed.json {
        if streaming_stdout {
            // Keep stdout strictly reserved for raw `%PDF-` bytes.
            let _ = emit_success_json(stderr, &output_label, &output.report);
        } else {
            let _ = emit_success_json(stdout, &output_label, &output.report);
        }
    } else if !parsed.quiet {
        for w in &output.report.warnings {
            match &w.resource {
                Some(res) => {
                    let _ = writeln!(stderr, "warning [{:?}] ({res}): {}", w.code, w.message);
                }
                None => {
                    let _ = writeln!(stderr, "warning [{:?}]: {}", w.code, w.message);
                }
            }
        }
        let _ = stderr.flush();
    }

    0
}

fn cli_exit_code(err: &RenderError) -> u8 {
    match err {
        RenderError::StrictModeFailed { warnings, .. }
            if warnings
                .iter()
                .any(|w| matches!(w.code, WarningCode::MissingGlyphs)) =>
        {
            3
        }
        _ => err.exit_code(),
    }
}

fn report_render_error(
    args: &CliArgs,
    output_label: Option<&str>,
    streaming_stdout: bool,
    err: &RenderError,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> u8 {
    let code = cli_exit_code(err);
    let err_code: ErrorCode = err.code();
    if args.json {
        let diag_stream: &mut dyn Write = if streaming_stdout { stderr } else { stdout };
        let _ = emit_error_json(
            diag_stream,
            code,
            output_label,
            err_code,
            err.to_string(),
            err.resource(),
            render_error_warnings(err),
        );
    } else {
        let _ = writeln!(stderr, "error: {err}");
        let _ = stderr.flush();
    }
    code
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::run_cli;

    #[test]
    fn refuses_writing_binary_pdf_to_tty_with_exit_code_2() {
        let mut stdin = Cursor::new(b"<h1>Hello</h1>".as_slice());
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();

        let code = run_cli(
            ["nochrome", "-"],
            &mut stdin,
            &mut stdout,
            &mut stderr,
            true,
        );

        assert_eq!(code, 2);
        assert!(stdout.is_empty(), "must not emit PDF bytes to TTY");
        let err_txt = String::from_utf8_lossy(&stderr);
        assert!(err_txt.contains("refusing to write binary PDF to a terminal"));
    }

    #[test]
    fn refuses_explicit_dash_output_to_tty_with_exit_code_2() {
        let dir = tempfile::tempdir().unwrap();
        let html_path = dir.path().join("in.html");
        std::fs::write(&html_path, "<p>TTY check</p>").unwrap();

        let mut stdin = Cursor::new(&[][..]);
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();

        let code = run_cli(
            ["nochrome", html_path.to_str().unwrap(), "-o", "-"],
            &mut stdin,
            &mut stdout,
            &mut stderr,
            true,
        );

        assert_eq!(code, 2);
        assert!(stdout.is_empty());
    }
}

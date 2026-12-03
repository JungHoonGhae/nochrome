use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn bin_path() -> &'static str {
    env!("CARGO_BIN_EXE_nochrome")
}

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spikes/pagination-spike/fixtures")
        .join(name)
}

#[test]
fn cli_renders_file_to_explicit_and_derived_pdf_paths() {
    let dir = tempfile::tempdir().unwrap();
    let html_path = dir.path().join("doc.html");
    std::fs::write(
        &html_path,
        "<!DOCTYPE html><html><body><h1>Hello CLI</h1></body></html>",
    )
    .unwrap();

    // 1. Auto-derived sibling .pdf
    let out1 = Command::new(bin_path()).arg(&html_path).output().unwrap();
    assert_eq!(out1.status.code(), Some(0));
    let derived_pdf = dir.path().join("doc.pdf");
    let bytes1 = std::fs::read(&derived_pdf).unwrap();
    assert!(bytes1.starts_with(b"%PDF-"));

    // 2. Explicit -o <output>
    let explicit_pdf = dir.path().join("explicit.pdf");
    let out2 = Command::new(bin_path())
        .arg(&html_path)
        .arg("-o")
        .arg(&explicit_pdf)
        .output()
        .unwrap();
    assert_eq!(out2.status.code(), Some(0));
    assert!(std::fs::read(&explicit_pdf).unwrap().starts_with(b"%PDF-"));
}

#[test]
fn cli_stdin_to_stdout_streams_clean_pdf_even_on_malformed_html() {
    let malformed = "<div><span>unclosed <b>tags <unknown-elem><p>한국어 stdin PDF</p>";
    let mut child = Command::new(bin_path())
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(malformed.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(
        output.stdout.starts_with(b"%PDF-"),
        "expected raw PDF on stdout, got {:?}",
        &output.stdout[..output.stdout.len().min(32)]
    );
}

#[test]
fn cli_json_separates_streams_between_file_and_stdout_modes() {
    let dir = tempfile::tempdir().unwrap();
    let html_path = dir.path().join("json.html");
    let pdf_path = dir.path().join("json.pdf");
    std::fs::write(
        &html_path,
        r#"<!DOCTYPE html><html><body><img src="https://blocked.example/x.png"><p>Hi</p></body></html>"#,
    )
    .unwrap();

    // File output + --json -> JSON on stdout, empty stderr
    let file_out = Command::new(bin_path())
        .arg(&html_path)
        .arg("-o")
        .arg(&pdf_path)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(file_out.status.code(), Some(0));
    assert!(file_out.stderr.is_empty());
    let parsed: serde_json::Value = serde_json::from_slice(&file_out.stdout).unwrap();
    assert_eq!(parsed["schema_version"], "1.0");
    assert_eq!(parsed["ok"], true);
    assert_eq!(parsed["exit_code"], 0);
    assert_eq!(parsed["page_count"], 1);
    assert_eq!(parsed["warnings"][0]["code"], "resource_blocked");

    // `-o -` + --json -> PDF on stdout, JSON on stderr
    let pipe_out = Command::new(bin_path())
        .arg(&html_path)
        .arg("-o")
        .arg("-")
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(pipe_out.status.code(), Some(0));
    assert!(pipe_out.stdout.starts_with(b"%PDF-"));
    let stderr_json: serde_json::Value = serde_json::from_slice(&pipe_out.stderr).unwrap();
    assert_eq!(stderr_json["schema_version"], "1.0");
    assert_eq!(stderr_json["ok"], true);
    assert_eq!(stderr_json["output"], "-");
}

#[test]
fn cli_page_size_margin_landscape_and_exit_codes() {
    let dir = tempfile::tempdir().unwrap();
    let html_path = dir.path().join("opts.html");
    let pdf_path = dir.path().join("opts.pdf");
    std::fs::write(&html_path, "<p>Page options test</p>").unwrap();

    let out = Command::new(bin_path())
        .arg(&html_path)
        .arg("-o")
        .arg(&pdf_path)
        .args([
            "--page-size",
            "letter",
            "--landscape",
            "--margin",
            "15mm",
            "--no-print-background",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let w_pt = json["pages"][0]["width_pt"].as_f64().unwrap();
    let h_pt = json["pages"][0]["height_pt"].as_f64().unwrap();
    assert!(
        (w_pt - 792.0).abs() < 0.5,
        "expected landscape letter width 792pt, got {w_pt}"
    );
    assert!(
        (h_pt - 612.0).abs() < 0.5,
        "expected landscape letter height 612pt, got {h_pt}"
    );

    // Exit code 2: invalid option (--scale 9.0) or missing input file
    let bad_scale = Command::new(bin_path())
        .arg(&html_path)
        .arg("-o")
        .arg(&pdf_path)
        .args(["--scale", "9.0"])
        .output()
        .unwrap();
    assert_eq!(bad_scale.status.code(), Some(2));

    let missing_file = Command::new(bin_path())
        .arg(dir.path().join("does-not-exist.html"))
        .output()
        .unwrap();
    assert_eq!(missing_file.status.code(), Some(2));

    // Exit code 3: --strict with blocked remote resource
    let blocked_html = dir.path().join("blocked.html");
    std::fs::write(
        &blocked_html,
        r#"<link rel="stylesheet" href="https://blocked.example/style.css"><p>Strict</p>"#,
    )
    .unwrap();
    let strict_blocked = Command::new(bin_path())
        .arg(&blocked_html)
        .arg("-o")
        .arg(dir.path().join("blocked.pdf"))
        .args(["--strict", "--json"])
        .output()
        .unwrap();
    assert_eq!(strict_blocked.status.code(), Some(3));
    let blocked_json: serde_json::Value = serde_json::from_slice(&strict_blocked.stdout).unwrap();
    assert_eq!(blocked_json["exit_code"], 3);
    assert_eq!(blocked_json["error"]["code"], "strict_mode_failed");

    // Exit code 1: --strict with non-policy warning (e.g. missing local stylesheet under base_dir)
    let missing_css_html = dir.path().join("missing_css.html");
    std::fs::write(
        &missing_css_html,
        r#"<link rel="stylesheet" href="missing.css"><p>Missing local asset</p>"#,
    )
    .unwrap();
    let strict_asset_err = Command::new(bin_path())
        .arg(&missing_css_html)
        .arg("-o")
        .arg(dir.path().join("missing_css.pdf"))
        .args(["--base-dir", dir.path().to_str().unwrap(), "--strict"])
        .output()
        .unwrap();
    assert_eq!(strict_asset_err.status.code(), Some(1));
}

#[test]
fn cli_supports_font_dir_no_system_fonts_version_notices_and_report_fixture() {
    let ver = Command::new(bin_path()).arg("--version").output().unwrap();
    assert_eq!(ver.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&ver.stdout).contains("nochrome"));

    let notices = Command::new(bin_path()).arg("--notices").output().unwrap();
    assert_eq!(notices.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&notices.stdout).contains("Third-Party Notices"));

    let font_dir = tempfile::tempdir().unwrap();
    let fonts_out = Command::new(bin_path())
        .args([
            "--no-system-fonts",
            "--font-dir",
            font_dir.path().to_str().unwrap(),
            "--list-fonts",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(fonts_out.status.code(), Some(0));
    let parsed: serde_json::Value = serde_json::from_slice(&fonts_out.stdout).unwrap();
    assert_eq!(parsed["ok"], true);
    assert!(parsed["fonts"].is_array());

    // End-to-end report.html via CLI
    let out_dir = tempfile::tempdir().unwrap();
    let report_pdf = out_dir.path().join("report.pdf");
    let report_out = Command::new(bin_path())
        .arg(fixture_path("report.html"))
        .arg("-o")
        .arg(&report_pdf)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(report_out.status.code(), Some(0));
    let json: serde_json::Value = serde_json::from_slice(&report_out.stdout).unwrap();
    assert_eq!(json["page_count"], 3);
    assert!(std::fs::read(&report_pdf).unwrap().starts_with(b"%PDF-"));
}

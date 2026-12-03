use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::thread;

use nochrome_core::{
    CreationDate, ErrorCode, FontConfig, Margins, Orientation, PageSize, PdfMetadata, RenderError,
    RenderOptions, Renderer, RendererConfig, ResourceError, ResourceLoader, ResourceRequest,
    ResourceResponse, WarningCode,
};

fn assert_send_sync<T: Send + Sync>() {}

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spikes/pagination-spike/fixtures")
        .join(name)
}

fn tool_available(cmd: &str) -> bool {
    Command::new("which")
        .arg(cmd)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn run_pdftotext(pdf: &[u8]) -> Option<String> {
    if !tool_available("pdftotext") {
        return None;
    }
    let dir = tempfile::tempdir().unwrap();
    let pdf_path = dir.path().join("check.pdf");
    std::fs::write(&pdf_path, pdf).unwrap();
    let out = Command::new("pdftotext")
        .arg(&pdf_path)
        .arg("-")
        .output()
        .unwrap();
    assert!(out.status.success(), "pdftotext failed");
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn run_pdfinfo(pdf: &[u8]) -> Option<String> {
    if !tool_available("pdfinfo") {
        return None;
    }
    let dir = tempfile::tempdir().unwrap();
    let pdf_path = dir.path().join("check.pdf");
    std::fs::write(&pdf_path, pdf).unwrap();
    let out = Command::new("pdfinfo").arg(&pdf_path).output().unwrap();
    assert!(out.status.success(), "pdfinfo failed");
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn run_pdffonts(pdf: &[u8]) -> Option<String> {
    if !tool_available("pdffonts") {
        return None;
    }
    let dir = tempfile::tempdir().unwrap();
    let pdf_path = dir.path().join("check.pdf");
    std::fs::write(&pdf_path, pdf).unwrap();
    let out = Command::new("pdffonts").arg(&pdf_path).output().unwrap();
    assert!(out.status.success(), "pdffonts failed");
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[test]
fn renderer_and_public_types_are_send_and_sync() {
    assert_send_sync::<Renderer>();
    assert_send_sync::<RendererConfig>();
    assert_send_sync::<RenderOptions>();
    assert_send_sync::<RenderError>();
}

#[test]
fn parallel_multi_thread_rendering_has_no_races_or_state_bleed() {
    let renderer = Arc::new(Renderer::new().expect("renderer init"));
    let mut handles = Vec::new();

    for tid in 0..8usize {
        let r = Arc::clone(&renderer);
        handles.push(thread::spawn(move || {
            for iter in 0..4usize {
                let marker = format!("THREAD-{tid}-ITER-{iter}");
                let html = format!(
                    r#"<!DOCTYPE html>
                    <html lang="ko">
                    <head><title>{marker}</title>
                    <style>
                        @page {{ size: A4; margin: 12mm; }}
                        .box {{ display: flex; justify-content: space-between; background: oklch(0.28 0.08 258); color: #fff; padding: 12px; }}
                    </style></head>
                    <body>
                        <div class="box"><span>한국어 병렬 렌더링 테스트</span><span>{marker}</span></div>
                    </body></html>"#
                );
                let out = r.render_html(&html, &RenderOptions::new()).unwrap();
                assert!(out.pdf.starts_with(b"%PDF-"));
                assert_eq!(out.report.page_count, 1);
            }
        }));
    }

    for h in handles {
        h.join().expect("worker thread panicked");
    }
}

#[test]
fn renders_report_and_orphan_header_fixtures_deterministically_with_korean_utf8() {
    let renderer = Renderer::new().unwrap();
    let opts = RenderOptions::new();

    let report_path = fixture_path("report.html");
    let out1 = renderer.render_file(&report_path, &opts).unwrap();
    let out2 = renderer.render_file(&report_path, &opts).unwrap();

    assert!(out1.pdf.starts_with(b"%PDF-"));
    assert_eq!(
        out1.pdf, out2.pdf,
        "default CreationDate::Omit must be byte-deterministic"
    );
    assert_eq!(out1.report.page_count, 3);
    assert!((out1.report.pages[0].width_pt - 595.28).abs() < 0.5);
    assert!((out1.report.pages[0].height_pt - 841.89).abs() < 0.5);

    if let Some(info) = run_pdfinfo(&out1.pdf) {
        let pages_line = info.lines().find(|l| l.starts_with("Pages:")).unwrap_or("");
        assert_eq!(
            pages_line.split_whitespace().nth(1),
            Some("3"),
            "unexpected pdfinfo:\n{info}"
        );
    }
    if let Some(text) = run_pdftotext(&out1.pdf) {
        assert!(
            !text.contains('\u{FFFD}'),
            "U+FFFD replacement char found in report.html pdftotext"
        );
        assert!(text.contains("NC-001"), "missing NC-001 in extracted text");
        assert!(text.contains("NC-028"), "missing NC-028 in extracted text");
    }

    let orphan_path = fixture_path("orphan-header.html");
    let orphan_out = renderer.render_file(&orphan_path, &opts).unwrap();
    assert!(
        (2..=3).contains(&orphan_out.report.page_count),
        "expected 2 or 3 pages for orphan-header.html, got {}",
        orphan_out.report.page_count
    );
    if let Some(text) = run_pdftotext(&orphan_out.pdf) {
        assert!(
            !text.contains('\u{FFFD}'),
            "U+FFFD found in orphan-header.html"
        );
        assert!(
            text.contains("ORPH-01"),
            "missing ORPH-01 in extracted text"
        );
        assert!(
            text.contains("고아 헤더"),
            "missing Korean text in extracted text"
        );
    }
}

#[test]
fn composite_key_handles_korean_ttc_weights_and_variable_fonts() {
    let ttc = Path::new("/System/Library/Fonts/AppleSDGothicNeo.ttc");
    if !ttc.exists() {
        return;
    }

    let renderer = Renderer::new().unwrap();
    let html = r#"<!DOCTYPE html>
    <html lang="ko">
    <head><style>
      body { font-family: "Apple SD Gothic Neo", sans-serif; font-size: 14pt; }
      .w400 { font-weight: 400; }
      .w700 { font-weight: 700; }
      .w900 { font-weight: 900; }
    </style></head>
    <body>
      <p class="w400">한글 TTC Regular ₩1,250,000</p>
      <p class="w700">한글 TTC Bold ₩1,250,000</p>
      <p class="w900">한글 TTC Heavy ₩1,250,000</p>
    </body></html>"#;

    let out = renderer.render_html(html, &RenderOptions::new()).unwrap();
    assert!(out.pdf.starts_with(b"%PDF-"));
    if let Some(fonts_table) = run_pdffonts(&out.pdf) {
        let embedded_lines = fonts_table
            .lines()
            .filter(|l| l.contains("AppleSDGothicNeo"))
            .count();
        assert!(
            embedded_lines >= 2,
            "expected multiple distinct TTC subsets embedded, got:\n{fonts_table}"
        );
    }
    if let Some(text) = run_pdftotext(&out.pdf) {
        assert!(!text.contains('\u{FFFD}'));
        assert!(text.contains("₩1,250,000"));
        assert!(text.contains("한글 TTC"));
    }

    // Variable font check if SFNS.ttf is present on macOS
    if Path::new("/System/Library/Fonts/SFNS.ttf").exists() {
        let var_html = r#"<!DOCTYPE html>
        <html><head><style>
          body { font-family: ".SF NS", system-ui, sans-serif; font-size: 14pt; }
          .light { font-weight: 300; }
          .bold { font-weight: 700; }
        </style></head>
        <body>
          <p class="light">Variable Light 300</p>
          <p class="bold">Variable Bold 700</p>
        </body></html>"#;
        let var_out = renderer
            .render_html(var_html, &RenderOptions::new())
            .unwrap();
        assert!(var_out.pdf.starts_with(b"%PDF-"));
        if let Some(text) = run_pdftotext(&var_out.pdf) {
            assert!(!text.contains('\u{FFFD}'));
            assert!(text.contains("Variable Light 300"));
            assert!(text.contains("Variable Bold 700"));
        }
    }
}

#[test]
fn offline_policy_and_sandbox_block_remote_and_path_traversal() {
    let renderer = Renderer::new().unwrap();

    // 1. Remote fetch blocked by default offline policy; strict returns exit_code 3
    let html_remote = r#"<link rel="stylesheet" href="https://example.com/app.css"><p>Hello</p>"#;
    let non_strict = renderer
        .render_html(html_remote, &RenderOptions::new())
        .unwrap();
    assert!(
        non_strict
            .report
            .warnings
            .iter()
            .any(|w| w.code == WarningCode::ResourceBlocked)
    );
    assert_eq!(non_strict.report.stats.assets_blocked, 1);

    let strict_err = renderer
        .render_html(html_remote, &RenderOptions::new().with_strict(true))
        .unwrap_err();
    assert_eq!(strict_err.code(), ErrorCode::StrictModeFailed);
    assert_eq!(strict_err.exit_code(), 3);

    // 2. file:// blocked without base_dir
    let html_file = r#"<link rel="stylesheet" href="file:///etc/hosts"><p>Test</p>"#;
    let file_err = renderer
        .render_html(html_file, &RenderOptions::new().with_strict(true))
        .unwrap_err();
    assert_eq!(file_err.exit_code(), 3);

    // 3. Traversal outside base_dir blocked (both existing sibling file and deep traversal)
    let parent_tmp = tempfile::tempdir().unwrap();
    let sandbox = parent_tmp.path().join("sandbox");
    std::fs::create_dir_all(&sandbox).unwrap();
    let outside_secret = parent_tmp.path().join("secret.css");
    std::fs::write(&outside_secret, "body { color: red; }").unwrap();

    let html_escape = r#"<link rel="stylesheet" href="../secret.css"><p>Escape</p>"#;
    let escape_out = renderer
        .render_html(html_escape, &RenderOptions::new().with_base_dir(&sandbox))
        .unwrap();
    assert!(
        escape_out
            .report
            .warnings
            .iter()
            .any(|w| w.code == WarningCode::ResourceBlocked)
    );

    // 4. Non-existent deep path traversal also returns ResourceBlocked (no existence oracle)
    let deep_escape = renderer
        .render_html(
            r#"<link rel="stylesheet" href="../../../../../../../../../../etc/nochrome-nonexistent.css"><p>Escape</p>"#,
            &RenderOptions::new().with_base_dir(&sandbox),
        )
        .unwrap();
    assert!(
        deep_escape
            .report
            .warnings
            .iter()
            .any(|w| w.code == WarningCode::ResourceBlocked)
    );

    // 5. Symlink inside base_dir pointing outside base_dir is blocked
    #[cfg(unix)]
    {
        let link_path = sandbox.join("escape-link.css");
        std::os::unix::fs::symlink(&outside_secret, &link_path).unwrap();
        let sym_out = renderer
            .render_html(
                r#"<link rel="stylesheet" href="escape-link.css"><p>Symlink Escape</p>"#,
                &RenderOptions::new().with_base_dir(&sandbox),
            )
            .unwrap();
        assert!(
            sym_out
                .report
                .warnings
                .iter()
                .any(|w| w.code == WarningCode::ResourceBlocked)
        );
    }
}

#[test]
fn invalid_options_and_custom_resource_loader_seam_work() {
    let renderer = Renderer::new().unwrap();

    let err = renderer
        .render_html("<p>Hi</p>", &RenderOptions::new().with_scale(5.0))
        .unwrap_err();
    assert_eq!(err.code(), ErrorCode::InvalidOption);
    assert_eq!(err.exit_code(), 2);

    struct MockCssLoader;
    impl ResourceLoader for MockCssLoader {
        fn load(&self, req: &ResourceRequest) -> Result<ResourceResponse, ResourceError> {
            if req.url == "https://assets.test/print.css" {
                return Ok(ResourceResponse::new(Arc::from(
                    b"@page { size: Letter; margin: 10mm; }".as_slice(),
                ))
                .with_content_type("text/css"));
            }
            Err(ResourceError::Blocked {
                reason: "unexpected mock URL".to_string(),
            })
        }
    }

    let custom_renderer = Renderer::with_config(
        RendererConfig::new()
            .with_fonts(FontConfig::new().with_system_fonts(true))
            .with_resource_loader(Arc::new(MockCssLoader)),
    )
    .unwrap();

    let out = custom_renderer
        .render_html(
            r#"<link rel="stylesheet" href="https://assets.test/print.css"><p>Mocked CSS</p>"#,
            &RenderOptions::new()
                .with_page_size(PageSize::A4)
                .with_orientation(Orientation::Portrait)
                .with_margins(Margins::ZERO)
                .with_metadata(PdfMetadata::default()),
        )
        .unwrap();

    // Linked stylesheet @page size: Letter (612 x 792 pt) should apply when prefer_css_page_size = true
    assert!((out.report.pages[0].width_pt - 612.0).abs() < 0.5);
    assert!((out.report.pages[0].height_pt - 792.0).abs() < 0.5);
    assert_eq!(out.report.stats.assets_loaded, 1);

    let mut meta = PdfMetadata::default();
    meta.creation_date = CreationDate::Now;
    let out_now = renderer
        .render_html(
            "<p>Timestamp</p>",
            &RenderOptions::new().with_metadata(meta),
        )
        .unwrap();
    assert!(out_now.pdf.starts_with(b"%PDF-"));
}

#[test]
fn no_system_fonts_with_font_dir_and_bullet_font_renders_cleanly() {
    let lato = Path::new("/Library/Fonts/Lato-Regular.ttf");
    if !lato.exists() {
        return;
    }
    let fdir = tempfile::tempdir().unwrap();
    std::fs::copy(lato, fdir.path().join("Lato-Regular.ttf")).unwrap();

    let renderer = Renderer::with_config(
        RendererConfig::new().with_fonts(
            FontConfig::new()
                .with_system_fonts(false)
                .with_font_dir(fdir.path())
                .with_bullet_font(true),
        ),
    )
    .unwrap();

    let families = renderer.font_families();
    assert!(families.iter().any(|f| f.contains("Lato")));

    let out = renderer
        .render_html(
            "<ul><li>First bullet item</li><li>Second bullet item</li></ul>",
            &RenderOptions::new(),
        )
        .unwrap();
    assert!(out.pdf.starts_with(b"%PDF-"));
    if let Some(text) = run_pdftotext(&out.pdf) {
        assert!(!text.contains('\u{FFFD}'));
        assert!(text.contains("First bullet item"));
        assert!(text.contains("Second bullet item"));
    }
}

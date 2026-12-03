use std::collections::BTreeMap;
use std::path::Path;

use nochrome_core::{FontConfig, RenderOptions, Renderer, RendererConfig};
use xtask::baselines::BaselineEngineInfo;
use xtask::fixture::{
    FixtureMeta, FixtureThresholds, RequiredTokens, audit_fixture_html, discover_fixtures,
};
use xtask::raster::poppler_version;
use xtask::report::{RasterizerInfo, SummaryReport, VerifyReport, format_json, status_exit_code};
use xtask::text::{TextExtraction, evaluate_text_integrity};
use xtask::verify::{VerifyPairOptions, verify_pdf_pair};

fn sample_renderer() -> Renderer {
    Renderer::with_config(
        RendererConfig::new().with_fonts(FontConfig::new().with_system_fonts(true)),
    )
    .expect("initialize renderer")
}

fn default_meta(id: &str, global_tokens: Vec<&str>) -> FixtureMeta {
    FixtureMeta {
        id: id.to_string(),
        title: format!("Test {id}"),
        expected_pages: 1,
        page_size_pt: [595.28, 841.89],
        page_size_tolerance_pt: 0.5,
        thresholds: FixtureThresholds::default(),
        required_tokens: RequiredTokens {
            global: global_tokens.into_iter().map(ToString::to_string).collect(),
            by_page: BTreeMap::new(),
        },
        fonts: Vec::new(),
    }
}

#[test]
fn identical_pdf_self_comparison_passes_with_perfect_ssim_and_zero_diff() {
    let renderer = sample_renderer();
    let html = r#"<!DOCTYPE html>
    <html><head><style>
      @page { size: A4; margin: 18mm; }
      .card { background: #0f172a; color: #ffffff; padding: 20px; border-radius: 8px; }
      .row { display: flex; justify-content: space-between; margin-top: 12px; }
    </style></head>
    <body>
      <div class="card"><h1>Self Comparison Check</h1><p>Token #INV-2026-0412</p></div>
      <div class="row"><span>Total</span><span>$4,850.00</span></div>
    </body></html>"#;

    let rendered = renderer.render_html(html, &RenderOptions::new()).unwrap();
    let artifact_dir = tempfile::tempdir().unwrap();
    let meta = default_meta("self-check", vec!["#INV-2026-0412", "$4,850.00"]);
    let opts = VerifyPairOptions {
        dpi: 150.0,
        cross_check_poppler: false,
        artifact_dir: Some(artifact_dir.path().to_path_buf()),
        artifact_display_prefix: Some("target/verify/self-check".to_string()),
        render_ms: rendered.report.stats.total_ms,
    };

    let rep = verify_pdf_pair(&rendered.pdf, &rendered.pdf, &meta, &opts);
    assert_eq!(rep.status, "pass", "reasons={:?}", rep.failure_reasons);
    assert_eq!(status_exit_code(&rep.status), 0);
    assert!(rep.page_count.match_ok);
    assert!(rep.text_check.passed, "{:?}", rep.text_check);
    assert!(!rep.text_check.has_replacement_chars);
    assert_eq!(rep.text_check.replacement_char_count, 0);
    assert_eq!(rep.pages.len(), 1);
    let page = &rep.pages[0];
    assert!((page.ssim - 1.0).abs() < 1e-12, "ssim={}", page.ssim);
    assert_eq!(page.aa_diff_pct, 0.0);
    assert_eq!(page.raw_diff_pct, 0.0);
    assert!(page.bbox_of_max_diff.is_none());

    for name in [
        "actual.png",
        "golden.png",
        "side-by-side.png",
        "diff-heatmap.png",
        "page-01-actual.png",
        "page-01-golden.png",
        "page-01-side-by-side.png",
        "page-01-diff-heatmap.png",
    ] {
        assert!(
            artifact_dir.path().join(name).is_file(),
            "missing artifact {name}"
        );
    }
}

#[test]
fn intentional_visual_perturbation_detects_bbox_and_fails_threshold() {
    let renderer = sample_renderer();
    let base_html = r#"<!DOCTYPE html>
    <html><head><style>
      @page { size: A4; margin: 15mm; }
      .header { background: #1e293b; color: #fff; padding: 16px; }
      .spacer { height: 520px; }
      .footer { background: #f8fafc; padding: 12px; border: 1px solid #cbd5e1; }
    </style></head>
    <body>
      <div class="header">Visual Perturbation Test</div>
      <div class="spacer"></div>
      <div class="footer">Stable Footer Region</div>
    </body></html>"#;

    let perturbed_html = r#"<!DOCTYPE html>
    <html><head><style>
      @page { size: A4; margin: 15mm; }
      .header { background: #1e293b; color: #fff; padding: 16px; }
      .spacer { height: 520px; }
      .footer { background: #dc2626; color: #ffffff; padding: 48px 12px; border: 4px solid #7f1d1d; }
    </style></head>
    <body>
      <div class="header">Visual Perturbation Test</div>
      <div class="spacer"></div>
      <div class="footer">PERTURBED FOOTER BANNER BLOCK</div>
    </body></html>"#;

    let base_pdf = renderer
        .render_html(base_html, &RenderOptions::new())
        .unwrap();
    let cand_pdf = renderer
        .render_html(perturbed_html, &RenderOptions::new())
        .unwrap();

    let meta = default_meta("perturbation", vec!["Visual Perturbation Test"]);
    let opts = VerifyPairOptions::default();
    let rep = verify_pdf_pair(&base_pdf.pdf, &cand_pdf.pdf, &meta, &opts);

    assert_eq!(rep.status, "fail");
    assert_eq!(status_exit_code(&rep.status), 1);
    let page = &rep.pages[0];
    assert!(page.ssim < 0.985, "ssim={}", page.ssim);
    assert!(page.aa_diff_pct > 1.50, "aa_diff_pct={}", page.aa_diff_pct);
    let bbox = page
        .bbox_of_max_diff
        .as_ref()
        .expect("expected worst-diff bbox on perturbed PDF");
    assert!(bbox.w_px > 50 && bbox.h_px > 30, "{bbox:?}");
    assert!(
        bbox.y_px > page.dimensions_px[1] / 3,
        "expected bbox in lower region, got {bbox:?}"
    );
}

#[test]
fn missing_or_corrupted_text_triggers_text_integrity_failure() {
    let renderer = sample_renderer();
    let html = r#"<!DOCTYPE html><html><head><style>@page { size: A4; margin: 15mm; }</style></head>
    <body><p>Present Content Only</p></body></html>"#;
    let rendered = renderer.render_html(html, &RenderOptions::new()).unwrap();

    let meta = default_meta(
        "missing-token",
        vec!["Present Content", "MISSING_INVOICE_ID"],
    );
    let rep = verify_pdf_pair(
        &rendered.pdf,
        &rendered.pdf,
        &meta,
        &VerifyPairOptions::default(),
    );
    assert_eq!(rep.status, "fail");
    assert_eq!(status_exit_code(&rep.status), 1);
    assert!(!rep.text_check.passed);
    assert_eq!(
        rep.text_check.missing_global_tokens,
        vec!["MISSING_INVOICE_ID".to_string()]
    );

    // Corrupted U+FFFD text layer triggers failure even when all tokens exist
    let corrupted_extraction = TextExtraction {
        extractor: "pdf-extract-0.12.1".to_string(),
        pages: vec!["Present Content \u{FFFD} Garbled".to_string()],
    };
    let corrupted_check = evaluate_text_integrity(&corrupted_extraction, &meta.required_tokens);
    assert!(!corrupted_check.passed);
    assert!(corrupted_check.has_replacement_chars);
    assert_eq!(corrupted_check.replacement_char_count, 1);
}

#[test]
fn json_report_schema_and_poppler_cross_check_work() {
    let renderer = sample_renderer();
    let html = r#"<!DOCTYPE html><html><head><style>
      @page { size: A4; margin: 15mm; }
      .box { background: #0284c7; color: #fff; padding: 14px; }
    </style></head><body><div class="box">Poppler Cross Check Token</div></body></html>"#;
    let rendered = renderer.render_html(html, &RenderOptions::new()).unwrap();

    let has_poppler = poppler_version().is_some();
    let meta = default_meta("poppler-check", vec!["Poppler Cross Check Token"]);
    let opts = VerifyPairOptions {
        dpi: 150.0,
        cross_check_poppler: has_poppler,
        artifact_dir: None,
        artifact_display_prefix: None,
        render_ms: 5.5,
    };

    let fx = verify_pdf_pair(&rendered.pdf, &rendered.pdf, &meta, &opts);
    assert_eq!(fx.status, "pass", "reasons={:?}", fx.failure_reasons);
    if has_poppler {
        let cc = fx
            .cross_check
            .as_ref()
            .expect("expected cross_check report");
        assert!(cc.page_count_match);
        assert!(cc.text_check.passed);
        assert_eq!(cc.pages.len(), 1);
        assert!(
            cc.pages[0].ssim >= 0.999,
            "poppler ssim={}",
            cc.pages[0].ssim
        );
        assert_eq!(cc.pages[0].aa_diff_pct, 0.0);
    }

    let report = VerifyReport {
        schema_version: "1.0".to_string(),
        run_id: "20261204T000000Z-test".to_string(),
        git_sha: "test".to_string(),
        dpi: 150.0,
        rasterizer: RasterizerInfo {
            primary: "hayro-0.9.0".to_string(),
            cross_check: has_poppler.then(|| "poppler-26.03.0".to_string()),
        },
        baseline_engine: Some(BaselineEngineInfo {
            tool: "playwright-1.58.2".to_string(),
            chromium_version: "145.0.7632.6".to_string(),
            host_os: "darwin-arm64".to_string(),
        }),
        summary: SummaryReport {
            status: "pass".to_string(),
            total_fixtures: 1,
            passed: 1,
            warned: 0,
            failed: 0,
            errored: 0,
            mean_ssim: 1.0,
            worst_fixture: Some("poppler-check".to_string()),
            worst_page: Some(1),
        },
        fixtures: vec![fx],
    };

    let json_text = format_json(&report).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&json_text).unwrap();
    assert_eq!(parsed["schema_version"], "1.0");
    assert_eq!(parsed["rasterizer"]["primary"], "hayro-0.9.0");
    assert_eq!(parsed["summary"]["status"], "pass");
    assert_eq!(parsed["fixtures"][0]["page_count"]["match"], true);
    assert_eq!(parsed["fixtures"][0]["text_check"]["passed"], true);
}

#[test]
fn all_seven_fixtures_pass_hygiene_and_metadata_validation() {
    let fixtures_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
    let specs = discover_fixtures(&fixtures_root, None).expect("discover 7 fixtures");
    let expected_ids = vec![
        "01-tailwind-invoice",
        "02-korean-business-report",
        "03-multipage-table",
        "04-two-column-cv",
        "05-paged-media",
        "06-visual-styling-stress",
        "07-edge-cases-stress",
    ];
    let actual_ids: Vec<&str> = specs.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(actual_ids, expected_ids);

    for spec in &specs {
        assert!(
            spec.meta.thresholds.min_mssim >= 0.985,
            "{}: min_mssim too weak: {}",
            spec.id,
            spec.meta.thresholds.min_mssim
        );
        assert!(
            spec.meta.thresholds.max_diff_pct <= 1.50,
            "{}: max_diff_pct too weak: {}",
            spec.id,
            spec.meta.thresholds.max_diff_pct
        );
        assert!(
            spec.meta.page_size_tolerance_pt <= 0.5,
            "{}: page_size_tolerance_pt too weak",
            spec.id
        );
        assert!(spec.meta.expected_pages >= 1);
        assert!(!spec.meta.required_tokens.global.is_empty());

        let html = std::fs::read_to_string(&spec.html_path).unwrap();
        let violations = audit_fixture_html(&html);
        assert!(
            violations.is_empty(),
            "fixture {} failed hygiene audit: {:?}",
            spec.id,
            violations
        );
    }
}

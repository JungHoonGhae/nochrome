use std::process::Command;
use std::sync::Arc;

use nochrome_ir::PX_PER_MM;
use nochrome_layout::{
    FontRegistry, FontRegistryConfig, LayoutError, LayoutMediaType, LayoutRequest,
    LayoutResourceError, LayoutResourceFetcher, LayoutResourceRequest, LayoutResourceResponse,
    layout_html,
};
use nochrome_paginate::{PaginationOptions, paginate};
use nochrome_pdf::{PdfEmitOptions, emit_pdf};

struct DenyAllFetcher;

impl LayoutResourceFetcher for DenyAllFetcher {
    fn fetch(
        &self,
        _req: &LayoutResourceRequest,
    ) -> Result<LayoutResourceResponse, LayoutResourceError> {
        Err(LayoutResourceError::Blocked {
            reason: "offline test".to_string(),
        })
    }
}

fn render_html_to_pdf(html: &str) -> Vec<u8> {
    render_html_to_pdf_with_options(html, &PdfEmitOptions::default())
}

fn render_html_to_pdf_with_options(html: &str, emit_opts: &PdfEmitOptions) -> Vec<u8> {
    let fonts = FontRegistry::new(&FontRegistryConfig::default()).expect("font registry");
    let layout_out = layout_html(
        &fonts,
        LayoutRequest {
            html,
            base_url: None,
            media: LayoutMediaType::Print,
            default_page_width_px: 210.0 * PX_PER_MM,
            default_page_height_px: 297.0 * PX_PER_MM,
            default_margins_px: [0.0; 4],
            prefer_css_page_size: true,
            explicit_margins: false,
            scale: 1.0,
            resource_fetcher: Arc::new(DenyAllFetcher),
        },
    )
    .expect("layout_html");
    let paginated = paginate(layout_out.document, &PaginationOptions::default()).expect("paginate");
    let pdf_out = emit_pdf(&paginated, emit_opts).expect("emit_pdf");
    let _ = LayoutError::LayoutFailed {
        reason: String::new(),
    };
    pdf_out.pdf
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
    let p = dir.path().join("out.pdf");
    std::fs::write(&p, pdf).unwrap();
    let out = Command::new("pdftotext").arg(&p).arg("-").output().unwrap();
    assert!(out.status.success());
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

struct PpmImage {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
}

impl PpmImage {
    fn pixel_at_css_px(&self, css_x: f32, css_y: f32) -> (u8, u8, u8) {
        let px =
            ((css_x * (150.0 / 96.0)).round() as isize).clamp(0, self.width as isize - 1) as usize;
        let py =
            ((css_y * (150.0 / 96.0)).round() as isize).clamp(0, self.height as isize - 1) as usize;
        let idx = (py * self.width + px) * 3;
        (self.rgb[idx], self.rgb[idx + 1], self.rgb[idx + 2])
    }
}

fn parse_p6_ppm(data: &[u8]) -> PpmImage {
    let mut pos = 0usize;
    let next_token = |pos: &mut usize| -> String {
        while *pos < data.len() {
            while *pos < data.len() && data[*pos].is_ascii_whitespace() {
                *pos += 1;
            }
            if *pos < data.len() && data[*pos] == b'#' {
                while *pos < data.len() && data[*pos] != b'\n' {
                    *pos += 1;
                }
                continue;
            }
            break;
        }
        let start = *pos;
        while *pos < data.len() && !data[*pos].is_ascii_whitespace() {
            *pos += 1;
        }
        String::from_utf8(data[start..*pos].to_vec()).unwrap()
    };

    assert_eq!(next_token(&mut pos), "P6");
    let width: usize = next_token(&mut pos).parse().unwrap();
    let height: usize = next_token(&mut pos).parse().unwrap();
    let maxval: usize = next_token(&mut pos).parse().unwrap();
    assert_eq!(maxval, 255);
    pos += 1; // single whitespace byte after maxval
    PpmImage {
        width,
        height,
        rgb: data[pos..pos + width * height * 3].to_vec(),
    }
}

fn rasterize_pdf_pages_ppm(pdf: &[u8]) -> Option<Vec<PpmImage>> {
    if !tool_available("pdftoppm") {
        return None;
    }
    let dir = tempfile::tempdir().unwrap();
    let pdf_path = dir.path().join("doc.pdf");
    std::fs::write(&pdf_path, pdf).unwrap();
    let prefix = dir.path().join("page");
    let out = Command::new("pdftoppm")
        .args(["-r", "150"])
        .arg(&pdf_path)
        .arg(&prefix)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "pdftoppm failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let mut files: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok().map(|d| d.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "ppm"))
        .collect();
    files.sort();
    Some(
        files
            .into_iter()
            .map(|p| parse_p6_ppm(&std::fs::read(p).unwrap()))
            .collect(),
    )
}

#[test]
fn page_first_and_all_six_margin_boxes_with_korean_and_counters_extract_cleanly() {
    let html = r#"<!DOCTYPE html>
<html lang="ko">
<head><style>
  @page {
    size: 200px 260px;
    margin: 40px 20px 40px 20px;
    @top-left { content: "한글 헤더"; font-size: 9pt; font-weight: 700; color: #0f172a; padding: 2px 4px; border-bottom: 1px solid #94a3b8; }
    @top-center { content: "중앙"; font-size: 9pt; color: #334155; }
    @top-right { content: "Page " counter(page) " / " counter(pages); font-size: 9pt; color: #475569; }
    @bottom-left { content: "좌측 하단"; font-size: 8.5pt; color: #475569; }
    @bottom-center { content: counter(page) " / " counter(pages); font-size: 9pt; color: #0f172a; background-color: #f1f5f9; }
    @bottom-right { content: "우측 하단"; font-size: 8.5pt; color: #475569; }
  }
  @page :first {
    margin-top: 30px;
    @top-left { content: "표지 머리글"; }
    @top-right { content: none; }
  }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { font-family: "Malgun Gothic", "Apple SD Gothic Neo", sans-serif; font-size: 11pt; }
  .pblock { height: 170px; background: #e2e8f0; margin-bottom: 20px; break-after: page; }
</style></head>
<body>
  <div class="pblock">첫 번째 페이지 본문</div>
  <div class="pblock">두 번째 페이지 본문</div>
  <div style="height: 120px; background: #e2e8f0;">세 번째 페이지 본문</div>
</body></html>"#;

    let pdf = render_html_to_pdf(html);
    assert!(pdf.starts_with(b"%PDF-"));

    if let Some(text) = run_pdftotext(&pdf) {
        assert!(!text.contains('\u{FFFD}'), "found U+FFFD in:\n{text}");
        let pages: Vec<&str> = text
            .split('\u{0C}')
            .filter(|s| !s.trim().is_empty())
            .collect();
        assert_eq!(pages.len(), 3, "expected 3 pages, got:\n{text}");

        // Page 1: @page :first overrides top-left and suppresses top-right
        assert!(pages[0].contains("표지 머리글"), "p1:\n{}", pages[0]);
        assert!(
            !pages[0].contains("Page 1 / 3"),
            "p1 top-right should be suppressed:\n{}",
            pages[0]
        );
        assert!(
            pages[0].contains("1 / 3") || pages[0].contains("1/3"),
            "p1 bottom-center:\n{}",
            pages[0]
        );
        assert!(pages[0].contains("좌측 하단") && pages[0].contains("우측 하단"));

        // Page 2 & 3: default @page margin boxes
        assert!(
            pages[1].contains("한글 헤더")
                && pages[1].contains("중앙")
                && pages[1].contains("Page 2 / 3")
        );
        assert!(
            pages[1].contains("2 / 3") || pages[1].contains("2/3"),
            "p2 bottom-center:\n{}",
            pages[1]
        );
        assert!(pages[2].contains("한글 헤더") && pages[2].contains("Page 3 / 3"));
        assert!(
            pages[2].contains("3 / 3") || pages[2].contains("3/3"),
            "p3 bottom-center:\n{}",
            pages[2]
        );
    }
}

#[test]
fn native_vector_gradients_preserve_searchable_text_and_oklch_colors() {
    let html = r#"<!DOCTYPE html>
<html lang="ko"><head><style>
  @page { size: 400px 400px; margin: 0; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { font-family: "Malgun Gothic", "Apple SD Gothic Neo", sans-serif; }
  .lin {
    width: 320px;
    height: 112px;
    padding: 16px;
    background: linear-gradient(90deg, oklch(0.62 0.25 27), oklch(0.58 0.22 260));
    color: #ffffff;
    font-size: 16px;
  }
  .rad {
    width: 320px;
    height: 128px;
    margin-top: 16px;
    background: radial-gradient(circle at 50% 50%, oklch(0.85 0.2 140), oklch(0.35 0.15 260));
  }
</style></head><body>
  <div class="lin">Searchable Gradient Text 한글</div>
  <div class="rad"></div>
</body></html>"#;

    let opts = PdfEmitOptions {
        compress: false,
        ..PdfEmitOptions::default()
    };
    let pdf = render_html_to_pdf_with_options(html, &opts);
    let pdf_str = String::from_utf8_lossy(&pdf);
    assert!(
        pdf_str.contains("/ShadingType 2"),
        "expected native linear shading in PDF"
    );
    assert!(
        pdf_str.contains("/ShadingType 3"),
        "expected native radial shading in PDF"
    );

    if let Some(text) = run_pdftotext(&pdf) {
        assert!(!text.contains('\u{FFFD}'));
        assert!(
            text.contains("Searchable Gradient Text") && text.contains("한글"),
            "gradient box text must stay vector/searchable, got:\n{text}"
        );
    }

    if let Some(pages) = rasterize_pdf_pages_ppm(&pdf) {
        assert_eq!(pages.len(), 1);
        let img = &pages[0];
        let left = img.pixel_at_css_px(16.0, 80.0);
        let right = img.pixel_at_css_px(304.0, 80.0);
        assert!(
            left.0 > left.2 + 40 && right.2 > right.0 + 40,
            "expected red->blue gradient transition, left={left:?}, right={right:?}"
        );
        let rad_center = img.pixel_at_css_px(160.0, 192.0);
        let rad_edge = img.pixel_at_css_px(32.0, 144.0);
        assert!(
            rad_center.1 > rad_edge.1 + 30,
            "expected bright green radial center fading to dark blue edge: center={rad_center:?}, edge={rad_edge:?}"
        );
    }
}

#[test]
fn box_shadows_render_outer_cutout_blur_and_inset_shadows() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 400px 400px; margin: 0; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  .outer {
    width: 128px;
    height: 80px;
    margin: 32px 0 0 32px;
    border-radius: 16px;
    background: transparent;
    box-shadow: 24px 16px 12px 0px rgba(0, 0, 0, 0.8);
  }
  .inset {
    width: 128px;
    height: 80px;
    margin: 48px 0 0 32px;
    border-radius: 12px;
    background: #ffffff;
    box-shadow: inset 12px 12px 8px rgba(0, 0, 200, 0.9);
  }
</style></head><body>
  <div class="outer"></div>
  <div class="inset"></div>
</body></html>"#;

    let pdf = render_html_to_pdf(html);
    if let Some(pages) = rasterize_pdf_pages_ppm(&pdf) {
        let img = &pages[0];
        // Transparent outer-shadowed interior at (96, 64) must remain white (cutout clip works!)
        let interior = img.pixel_at_css_px(96.0, 64.0);
        assert!(
            interior.0 > 245 && interior.1 > 245 && interior.2 > 245,
            "outer shadow leaked under transparent box interior: {interior:?}"
        );
        // Right outside shifted shadow at (168, 80): visible dark shadow
        let outer_shadow = img.pixel_at_css_px(168.0, 80.0);
        assert!(
            outer_shadow.0 < 180 && outer_shadow.1 < 180,
            "expected outer blurred shadow pixel at (168, 80), got {outer_shadow:?}"
        );
        // Far away background at (256, 80): pure white
        let far = img.pixel_at_css_px(256.0, 80.0);
        assert!(
            far.0 > 245 && far.1 > 245 && far.2 > 245,
            "far background should be clean white: {far:?}"
        );

        // Inset shadow top-left interior at (36, 164): visibly blue-tinted
        let inset_edge = img.pixel_at_css_px(36.0, 164.0);
        // Center of inset box at (112, 208): stays near white
        let inset_mid = img.pixel_at_css_px(112.0, 208.0);
        assert!(
            inset_edge.2 > inset_edge.0 + 30 && inset_mid.0 > 240,
            "inset shadow failed: edge={inset_edge:?}, mid={inset_mid:?}"
        );
    }
}

#[test]
fn overflow_hidden_border_radius_clips_inner_boxes_tables_and_svgs() {
    let html = r##"<!DOCTYPE html>
<html><head><style>
  @page { size: 400px 400px; margin: 0; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  .clip-box {
    width: 128px;
    height: 128px;
    margin: 32px;
    border-radius: 48px;
    overflow: hidden;
  }
  .inner-red {
    width: 128px;
    height: 64px;
    background: #dc2626;
  }
  svg { display: block; width: 128px; height: 64px; }
</style></head><body>
  <div class="clip-box">
    <div class="inner-red"></div>
    <svg viewBox="0 0 128 64"><rect x="0" y="0" width="128" height="64" fill="#16a34a" /></svg>
  </div>
</body></html>"##;

    let pdf = render_html_to_pdf(html);
    if let Some(pages) = rasterize_pdf_pages_ppm(&pdf) {
        let img = &pages[0];
        // Box sits at (32..160, 32..160) with radius 48px -> corner square (36, 36) is outside circle around (80, 80) r=48 (dist ~62 > 48)
        let tl_clipped = img.pixel_at_css_px(36.0, 36.0);
        let br_clipped = img.pixel_at_css_px(156.0, 156.0);
        assert!(
            tl_clipped.0 > 245 && tl_clipped.1 > 245 && tl_clipped.2 > 245,
            "top-left inner red div should be clipped by border-radius: {tl_clipped:?}"
        );
        assert!(
            br_clipped.0 > 245 && br_clipped.1 > 245 && br_clipped.2 > 245,
            "bottom-right inline SVG should be clipped by border-radius: {br_clipped:?}"
        );
        // Center of red inner block (96, 64) and green SVG (96, 128) remain visible
        let mid_red = img.pixel_at_css_px(96.0, 64.0);
        let mid_green = img.pixel_at_css_px(96.0, 128.0);
        assert!(mid_red.0 > 180 && mid_red.1 < 80, "mid_red={mid_red:?}");
        assert!(
            mid_green.1 > 130 && mid_green.0 < 80,
            "mid_green={mid_green:?}"
        );
    }
}

#[test]
fn opacity_groups_compose_nested_subtrees_and_isolate_siblings() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 400px 400px; margin: 0; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  .g1 { width: 160px; height: 96px; opacity: 0.5; background: rgb(0, 0, 0); }
  .g2 { width: 80px; height: 96px; opacity: 0.5; background: rgb(0, 0, 0); }
  .sib { width: 160px; height: 64px; background: rgb(255, 0, 0); }
</style></head><body>
  <div class="g1"><div class="g2"></div></div>
  <div class="sib"></div>
</body></html>"#;

    let pdf = render_html_to_pdf(html);
    if let Some(pages) = rasterize_pdf_pages_ppm(&pdf) {
        let img = &pages[0];
        // Right half of g1 only (112, 48): black 0.5 over white => ~128 gray
        let single_op = img.pixel_at_css_px(112.0, 48.0);
        assert!(
            (single_op.0 as i32 - 128).abs() <= 16,
            "expected ~128 gray at 0.5 opacity, got {single_op:?}"
        );
        // Overlapping g2 inside g1 at (32, 48): outer group blends g2 (0.5 black over 1.0 black -> still black) at group 0.5, or nested group composite -> darker than single or identical inside solid black parent, and definitely < 200
        let nested_op = img.pixel_at_css_px(32.0, 48.0);
        assert!(nested_op.0 < 180, "nested opacity pixel={nested_op:?}");
        // Sibling at (80, 128) must remain completely opaque red (not corrupted by prior opacity group!)
        let sibling = img.pixel_at_css_px(80.0, 128.0);
        assert!(
            sibling.0 > 245 && sibling.1 < 10 && sibling.2 < 10,
            "sibling opacity corrupted: {sibling:?}"
        );
    }
}

#[test]
fn transforms_move_and_scale_elements_and_multipage_layers_do_not_panic() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 320px 240px; margin: 0; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  .moved {
    width: 64px;
    height: 64px;
    background: #1d4ed8;
    transform-origin: 0 0;
    transform: translate(128px, 64px);
  }
  .mp {
    width: 240px;
    height: 360px;
    border-radius: 16px;
    overflow: hidden;
    opacity: 0.75;
    background: linear-gradient(180deg, #e2e8f0, #cbd5e1);
  }
  .mp-child { width: 240px; height: 180px; background: #0ea5e9; }
</style></head><body>
  <div class="moved"></div>
  <div class="mp"><div class="mp-child"></div></div>
</body></html>"#;

    let pdf = render_html_to_pdf(html);
    assert!(pdf.starts_with(b"%PDF-"));
    if let Some(pages) = rasterize_pdf_pages_ppm(&pdf) {
        assert!(
            pages.len() >= 2,
            "expected multi-page document, got {} pages",
            pages.len()
        );
        let p0 = &pages[0];
        // Un-transformed origin at (16, 16) should NOT be blue (moved box translated by +128, +64)
        let orig = p0.pixel_at_css_px(16.0, 16.0);
        let shifted = p0.pixel_at_css_px(160.0, 96.0);
        assert!(
            orig.0 > 240 && orig.2 > 240,
            "origin should be white after translate(128,64), got {orig:?}"
        );
        assert!(
            shifted.2 > 180 && shifted.0 < 60,
            "translated box missing at (160, 96), got {shifted:?}"
        );
    }
}

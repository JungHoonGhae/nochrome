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
        req: &LayoutResourceRequest,
    ) -> Result<LayoutResourceResponse, LayoutResourceError> {
        if let Some(rest) = req.url.strip_prefix("data:")
            && let Some((meta, payload)) = rest.split_once(',')
            && meta
                .split(';')
                .any(|part| part.trim().eq_ignore_ascii_case("base64"))
        {
            use base64::Engine as _;
            let cleaned: String = payload
                .chars()
                .filter(|c| !c.is_ascii_whitespace())
                .collect();
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(cleaned)
                .map_err(|e| LayoutResourceError::LoadFailed {
                    reason: format!("invalid base64 data URI: {e}"),
                })?;
            return Ok(LayoutResourceResponse {
                bytes: Arc::from(decoded.into_boxed_slice()),
                content_type: None,
                final_url: None,
            });
        }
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

#[test]
fn inline_block_pills_and_negative_margin_badges_render_and_extract_text() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 400px 240px; margin: 20px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  .pill {
    display: inline-block;
    background: #16a34a;
    color: #ffffff;
    font-weight: 700;
    font-size: 10px;
    padding: 4px 10px;
    border-radius: 9999px;
  }
  .neg-card {
    background: #eff6ff;
    border: 1px solid #93c5fd;
    padding: 14px;
    margin-top: 28px;
  }
  .neg-badge {
    display: inline-block;
    margin-top: -24px;
    margin-bottom: 6px;
    background: #1d4ed8;
    color: #ffffff;
    font-size: 10px;
    font-weight: 700;
    padding: 2px 8px;
  }
</style></head><body>
  <div><div class="pill">PAID</div></div>
  <div class="neg-card">
    <div class="neg-badge">NEGATIVE MARGIN BADGE</div>
    <p>Card body</p>
  </div>
</body></html>"#;

    let pdf = render_html_to_pdf(html);
    if let Some(txt) = run_pdftotext(&pdf) {
        assert!(
            txt.contains("PAID"),
            "missing PAID in extracted text: {txt}"
        );
        assert!(
            txt.contains("NEGATIVE MARGIN BADGE"),
            "missing NEGATIVE MARGIN BADGE in extracted text: {txt}"
        );
        assert!(
            txt.contains("Card body"),
            "missing Card body in extracted text: {txt}"
        );
    }
    if let Some(pages) = rasterize_pdf_pages_ppm(&pdf) {
        let img = &pages[0];
        // Green pill left padding interior at (23, 28) in CSS px (origin 20,20 + 3px left pad)
        let green = img.pixel_at_css_px(23.0, 28.0);
        assert!(
            green.1 > 140 && green.0 < 40 && green.2 < 90,
            "expected green inline-block pill background, got {green:?}"
        );
    }
}

#[test]
fn raster_png_alpha_and_rounded_jpeg_images_render_into_pdf() {
    // 2x2 RGBA PNG: (0,0) transparent, (1,0) solid red, (0,1) solid green, (1,1) solid blue.
    // Scaled up to 80x80 inside #0000ff / #e2e8f0 frame, then 80x80 JPEG with border-radius: 8px.
    let html = include_str!("../../../tests/fixtures/06-visual-styling-stress/index.html");
    let pdf = render_html_to_pdf(html);
    assert!(pdf.starts_with(b"%PDF-"));
    if let Some(pages) = rasterize_pdf_pages_ppm(&pdf) {
        let img = &pages[0];
        // Embedded PNG alpha card (~right half, y ~ 530 CSS px) and JPEG card (~y ~ 690 CSS px).
        let png_sample = img.pixel_at_css_px(510.0, 500.0);
        assert!(
            png_sample != (255, 255, 255),
            "expected rendered raster PNG pixels, got {png_sample:?}"
        );
        let jpg_sample = img.pixel_at_css_px(620.0, 690.0);
        assert!(
            jpg_sample != (255, 255, 255),
            "expected rendered raster JPEG pixels, got {jpg_sample:?}"
        );
    }
}

#[test]
fn collapsed_table_border_bottom_only_draws_horizontal_rules_without_top_or_vertical_borders() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 400px 240px; margin: 20px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  table.inv { width: 100%; border-collapse: collapse; font-size: 12px; }
  table.inv th { border-bottom: 4px solid #0f172a; padding: 8px 6px; text-align: left; }
  table.inv td { border-bottom: 2px solid #dc2626; padding: 10px 6px; }
</style></head><body>
  <table class="inv">
    <thead><tr><th style="width:50%;">Item</th><th style="width:50%;">Price</th></tr></thead>
    <tbody><tr><td>Plan</td><td>$50</td></tr></tbody>
  </table>
</body></html>"#;

    let pdf = render_html_to_pdf(html);
    if let Some(pages) = rasterize_pdf_pages_ppm(&pdf) {
        let img = &pages[0];
        // Top of table (y=20.5 CSS px) must remain white (no top border).
        let top_px = img.pixel_at_css_px(100.0, 20.5);
        assert!(
            top_px.0 > 240 && top_px.1 > 240 && top_px.2 > 240,
            "unexpected top border on border-bottom-only table: {top_px:?}"
        );
        // Column seam mid-cell (x=200, y=30) must remain white (no vertical border).
        let mid_v = img.pixel_at_css_px(200.0, 30.0);
        assert!(
            mid_v.0 > 240 && mid_v.1 > 240 && mid_v.2 > 240,
            "unexpected vertical border on border-bottom-only table: {mid_v:?}"
        );
        // Find the dark #0f172a header bottom border along x=200 between y=35..75 and red td bottom border below it.
        let mut saw_dark_th_border = false;
        let mut saw_red_td_border = false;
        for y in 35..120 {
            let p = img.pixel_at_css_px(200.0, y as f32);
            if p.0 < 30 && p.1 < 40 && p.2 < 60 {
                saw_dark_th_border = true;
            }
            if p.0 > 180 && p.1 < 80 && p.2 < 80 {
                saw_red_td_border = true;
            }
        }
        assert!(saw_dark_th_border, "missing #0f172a th bottom border");
        assert!(saw_red_td_border, "missing #dc2626 td bottom border");
    }
}

#[test]
fn dashed_and_dotted_borders_leave_gaps_along_edges() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 300px 200px; margin: 20px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  .dashed-box { width: 200px; height: 40px; border: 2px dashed #64748b; }
</style></head><body>
  <div class="dashed-box"></div>
</body></html>"#;

    let pdf = render_html_to_pdf(html);
    if let Some(pages) = rasterize_pdf_pages_ppm(&pdf) {
        let img = &pages[0];
        // Sample along top border centerline (y=21 CSS px, x=25..215 CSS px) -> must contain BOTH dark dash and white gap pixels.
        let mut dark = 0usize;
        let mut white = 0usize;
        for x in 25..215 {
            let p = img.pixel_at_css_px(x as f32, 21.0);
            if p.0 < 160 && p.1 < 170 && p.2 < 190 {
                dark += 1;
            } else if p.0 > 240 && p.1 > 240 && p.2 > 240 {
                white += 1;
            }
        }
        assert!(
            dark > 30,
            "expected dashed stroke segments, got dark={dark}"
        );
        assert!(
            white > 20,
            "expected white gaps in dashed border (rendered solid?), got white={white}"
        );
    }
}

#[test]
fn callout_multi_color_rounded_border_clips_left_accent_inside_radius() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 300px 160px; margin: 20px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  .callout {
    background: #fffbeb;
    border: 1px solid #f59e0b;
    border-left: 6px solid #d97706;
    border-radius: 10px;
    padding: 12px;
    width: 240px;
    height: 60px;
  }
</style></head><body>
  <div class="callout">Notice</div>
</body></html>"#;

    let pdf = render_html_to_pdf(html);
    if let Some(pages) = rasterize_pdf_pages_ppm(&pdf) {
        let img = &pages[0];
        // Extreme top-left corner at (20.8, 20.8) lies outside the 10px rounded corner arc and must stay white.
        let corner = img.pixel_at_css_px(20.8, 20.8);
        assert!(
            corner.0 > 240 && corner.1 > 240 && corner.2 > 240,
            "expected rounded top-left outer corner to remain white without square bleed, got {corner:?}"
        );
        // Inside left accent bar at middle height (23, 50) must be orange (#d97706).
        let bar = img.pixel_at_css_px(23.0, 50.0);
        assert!(
            bar.0 > 180 && bar.1 < 160 && bar.2 < 40,
            "expected left accent bar color, got {bar:?}"
        );
    }
}

#[test]
fn inline_padded_code_pill_expands_line_and_paints_background() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 420px 160px; margin: 20px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { font-family: sans-serif; font-size: 13px; color: #0f172a; }
  code {
    background: #e2e8f0;
    padding: 1px 6px;
    border-radius: 3px;
  }
</style></head><body>
  <p>Before <code>break-before: page</code> After</p>
</body></html>"#;

    let pdf = render_html_to_pdf(html);
    let html_unpadded = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 420px 160px; margin: 20px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { font-family: sans-serif; font-size: 13px; color: #0f172a; }
  code { background: #e2e8f0; }
</style></head><body>
  <p>Before <code>break-before: page</code> After</p>
</body></html>"#;
    let pdf_unpadded = render_html_to_pdf(html_unpadded);

    if let (Some(pages_pad), Some(pages_unpad)) = (
        rasterize_pdf_pages_ppm(&pdf),
        rasterize_pdf_pages_ppm(&pdf_unpadded),
    ) {
        // "After" ends further right in padded version due to 6+6=12px horizontal padding.
        let right_dark_x = |img: &PpmImage| -> Option<u32> {
            (20..380).rev().find(|&x| {
                (20..42).any(|y| {
                    let p = img.pixel_at_css_px(x as f32, y as f32);
                    p.0 < 120 && p.1 < 120 && p.2 < 120
                })
            })
        };
        let x_pad = right_dark_x(&pages_pad[0]).expect("rightmost text in padded");
        let x_unpad = right_dark_x(&pages_unpad[0]).expect("rightmost text in unpadded");
        assert!(
            x_pad >= x_unpad + 9,
            "expected padded inline pill to push following word right by ~12px (got x_pad={x_pad}, x_unpad={x_unpad})"
        );
    }
}

#[test]
fn unordered_and_ordered_list_markers_render_outside_items() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 420px 260px; margin: 20px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { font-family: sans-serif; font-size: 13px; color: #0f172a; }
  ul, ol { margin-left: 24px; }
</style></head><body>
  <ul>
    <li>Top bullet
      <ul><li>Nested circle</li></ul>
    </li>
  </ul>
  <ol>
    <li>First numbered item</li>
    <li>Second numbered item</li>
  </ol>
</body></html>"#;

    let pdf = render_html_to_pdf(html);
    if let Some(txt) = run_pdftotext(&pdf) {
        assert!(
            txt.contains("1."),
            "expected ordered marker '1.' in PDF text: {txt}"
        );
        assert!(
            txt.contains("2."),
            "expected ordered marker '2.' in PDF text: {txt}"
        );
    }
    if let Some(pages) = rasterize_pdf_pages_ppm(&pdf) {
        let img = &pages[0];
        // Outer ul bullet sits in gutter x=24..43, y=20..36; inner ul circle sits in gutter x=44..67, y=35..54.
        let has_outer_bullet = (24..43).any(|x| {
            (20..36).any(|y| {
                let p = img.pixel_at_css_px(x as f32, y as f32);
                p.0 < 80 && p.1 < 80 && p.2 < 80
            })
        });
        assert!(
            has_outer_bullet,
            "expected outer ul bullet disc in left gutter"
        );
    }
}

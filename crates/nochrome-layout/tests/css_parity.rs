use std::sync::Arc;

use nochrome_ir::{
    BackgroundGradientIr, CounterStyle, IrNodeId, LayoutDocument, LayoutNodeKind,
    MarginContentPart, MarginTextAlign, MarginVerticalAlign, PX_PER_INCH, PX_PER_MM,
    TableCellContent, TableLayoutIr,
};
use nochrome_layout::{
    FontRegistry, FontRegistryConfig, LayoutMediaType, LayoutRequest, LayoutResourceError,
    LayoutResourceFetcher, LayoutResourceRequest, LayoutResourceResponse, layout_html,
};

struct DenyAllFetcher;

impl LayoutResourceFetcher for DenyAllFetcher {
    fn fetch(
        &self,
        req: &LayoutResourceRequest,
    ) -> Result<LayoutResourceResponse, LayoutResourceError> {
        let _ = req;
        Err(LayoutResourceError::Blocked {
            reason: "offline test".to_string(),
        })
    }
}

fn layout_fixture(html: &str) -> LayoutDocument {
    let fonts = FontRegistry::new(&FontRegistryConfig::default()).expect("font registry");
    let out = layout_html(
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
    .expect("layout succeeds");
    out.document
}

fn find_first_table(doc: &LayoutDocument) -> (&nochrome_ir::LayoutNode, &TableLayoutIr) {
    for node in &doc.nodes {
        if let LayoutNodeKind::Table(table) = &node.kind {
            return (node, table);
        }
    }
    panic!("no table node found in LayoutDocument");
}

fn cell_line_count(doc: &LayoutDocument, table: &TableLayoutIr, row: u16, col_idx: usize) -> usize {
    let mut row_cells: Vec<_> = table.cells.iter().filter(|c| c.row_index == row).collect();
    row_cells.sort_by(|a, b| a.x.total_cmp(&b.x));
    let cell = row_cells.get(col_idx).expect("cell exists at row/col");
    match &cell.content {
        TableCellContent::Inline(inline_id) => doc.inline_layouts[*inline_id].lines.len(),
        TableCellContent::Blocks(children) => {
            for &cid in children {
                if let LayoutNodeKind::InlineRoot { inline_id } = &doc.nodes[cid.0].kind {
                    return doc.inline_layouts[*inline_id].lines.len();
                }
            }
            0
        }
    }
}

#[test]
fn auto_table_report_fixture_matches_chrome_column_widths_and_wrapping() {
    let report_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spikes/pagination-spike/fixtures/report.html"
    );
    let html = std::fs::read_to_string(report_path).expect("read report.html");
    let doc = layout_fixture(&html);
    let (table_node, table) = find_first_table(&doc);

    assert_eq!(table.col_tracks.len(), 4);
    let col_widths: Vec<f32> = table.col_tracks.iter().map(|(s, e)| e - s).collect();
    let total_col_w: f32 = col_widths.iter().sum();
    let expected_pcts = [0.14_f32, 0.44, 0.18, 0.24];
    for (i, (&actual, &pct)) in col_widths.iter().zip(&expected_pcts).enumerate() {
        let expected = total_col_w * pct;
        assert!(
            (actual - expected).abs() <= 2.5,
            "col {i} width mismatch: actual={actual:.2}, expected~{expected:.2} (table_w={:.2}, cols={col_widths:?})",
            table_node.width
        );
    }

    // Row 0 is thead; body rows NC-001..NC-028 correspond to rows 1..=28.
    let two_line_rows = [1u16, 2, 6, 14, 16, 22, 26, 27];
    let one_line_rows = [3u16, 4, 5];
    for r in two_line_rows {
        let lines = cell_line_count(&doc, table, r, 1);
        assert_eq!(
            lines, 2,
            "expected NC-{r:03} description cell to wrap to 2 lines (col1_w={:.2}), got {lines}",
            col_widths[1]
        );
    }
    for r in one_line_rows {
        let lines = cell_line_count(&doc, table, r, 1);
        assert_eq!(
            lines, 1,
            "expected NC-{r:03} description cell to stay 1 line (col1_w={:.2}), got {lines}",
            col_widths[1]
        );
    }

    let row1_h = table.row_tracks[1].1 - table.row_tracks[1].0;
    let row3_h = table.row_tracks[3].1 - table.row_tracks[3].0;
    assert!(
        (row1_h - 48.0).abs() <= 1.5,
        "2-line collapsed row height should be ~48px (49px pitch with 1px gap), got {row1_h:.2}"
    );
    assert!(
        (row3_h - 30.0).abs() <= 1.5,
        "1-line collapsed row height should be ~30px (31px pitch with 1px gap), got {row3_h:.2}"
    );
}

#[test]
fn auto_table_overflow_keeps_short_columns_compact_and_wraps_prose() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 700px 900px; margin: 6px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { font-family: "Malgun Gothic", "Apple SD Gothic Neo", sans-serif; font-size: 9pt; }
  table { width: 100%; border-collapse: collapse; }
  th, td { border: 1px solid #ccc; padding: 6px 8px; text-align: left; }
</style></head><body>
  <table>
    <tr><th>ID</th><th>한글 및 영문 상세 설명 (Long Description Column)</th><th>구분 / Category</th><th>비고 Notes</th></tr>
    <tr><td>NC-001</td><td>코어 PDF 렌더링 클러스터 컴퓨트 (Seoul ap-northeast-2) 운영 및 확장성 검증</td><td>인프라 / Cloud Infra</td><td>₩12,400,000 (분기 정산 완료)</td></tr>
    <tr><td>NC-002</td><td>한글 서브셋 폰트 파이프라인 검증 스토리지 (SSD Volume) 및 캐시 워커</td><td>플랫폼 / Storage</td><td>₩3,250,000</td></tr>
  </table>
</body></html>"#;

    let doc = layout_fixture(html);
    let (_node, table) = find_first_table(&doc);
    let col_widths: Vec<f32> = table.col_tracks.iter().map(|(s, e)| e - s).collect();
    assert_eq!(col_widths.len(), 4);
    assert!(
        col_widths[0] < 90.0,
        "ID column should stay compact, got {:?}",
        col_widths
    );
    assert!(
        col_widths[1] > 300.0 && col_widths[1] < 430.0,
        "prose column should be wide yet bounded, got {:?}",
        col_widths
    );
    assert!(
        col_widths[2] > 90.0 && col_widths[3] > 110.0,
        "category/notes columns should not be starved, got {:?}",
        col_widths
    );
}

#[test]
fn auto_table_underflow_distributes_excess_proportionally() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 700px 900px; margin: 6px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { font-family: sans-serif; font-size: 9pt; }
  table { width: 100%; border-collapse: collapse; }
  th, td { border: 1px solid #ccc; padding: 6px 8px; }
</style></head><body>
  <table>
    <tr><th>Code</th><th>Name</th><th>Price</th></tr>
    <tr><td>A1</td><td>항목</td><td>₩1,000</td></tr>
  </table>
</body></html>"#;

    let doc = layout_fixture(html);
    let (_node, table) = find_first_table(&doc);
    let col_widths: Vec<f32> = table.col_tracks.iter().map(|(s, e)| e - s).collect();
    assert_eq!(col_widths.len(), 3);
    let sum: f32 = col_widths.iter().sum();
    assert!(
        (sum - 684.0).abs() <= 5.0,
        "underflowing 100% table should expand columns to fill table width, got {col_widths:?} (sum={sum})"
    );
    assert!(col_widths[0] >= 150.0 && col_widths[1] >= 150.0 && col_widths[2] >= 150.0);
}

#[test]
fn auto_table_mixed_percent_auto_fixed_and_min_content_conflict() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 700px 900px; margin: 6px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { font-family: sans-serif; font-size: 9pt; }
  table { width: 100%; border-collapse: collapse; margin-bottom: 12px; }
  th, td { border: 1px solid #ccc; padding: 6px 8px; }
</style></head><body>
  <table>
    <tr><th style="width:20%">Code</th><th>Description (auto column with long text that wraps nicely across lines)</th><th style="width:120px">Fixed</th></tr>
    <tr><td>NC-001</td><td>코어 PDF 렌더링 클러스터 컴퓨트 (Seoul ap-northeast-2) 운영 및 확장성 검증</td><td>₩12,400,000</td></tr>
  </table>
  <table>
    <tr><th style="width:5%">SuperLongUnbreakableTokenIdentifier</th><th style="width:95%">Short</th></tr>
  </table>
</body></html>"#;

    let doc = layout_fixture(html);
    let tables: Vec<_> = doc
        .nodes
        .iter()
        .filter_map(|n| match &n.kind {
            LayoutNodeKind::Table(t) => Some((n, t)),
            _ => None,
        })
        .collect();
    assert_eq!(tables.len(), 2);

    let t0_cols: Vec<f32> = tables[0].1.col_tracks.iter().map(|(s, e)| e - s).collect();
    let t0_sum: f32 = t0_cols.iter().sum();
    assert!(
        (t0_cols[0] - t0_sum * 0.20).abs() <= 3.0,
        "20% col mismatch: {t0_cols:?}"
    );
    assert!(
        (t0_cols[2] - 120.0).abs() <= 3.0,
        "120px fixed col mismatch: {t0_cols:?}"
    );
    assert!(
        t0_cols[1] > 380.0,
        "auto middle col should take remaining width: {t0_cols:?}"
    );

    let t1_cols: Vec<f32> = tables[1].1.col_tracks.iter().map(|(s, e)| e - s).collect();
    assert!(
        t1_cols[0] >= 180.0,
        "5% column with unbreakable token must keep its min-content width: {t1_cols:?}"
    );
    assert!(
        t1_cols[1] >= 400.0,
        "95% short column should receive remaining width: {t1_cols:?}"
    );
}

#[test]
fn fixed_table_layout_and_colspan_excess_behave_per_spec() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 700px 900px; margin: 10px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { font-family: sans-serif; font-size: 9pt; }
  table { border-collapse: collapse; margin-bottom: 12px; }
  th, td { border: 1px solid #ccc; padding: 4px; }
</style></head><body>
  <table style="width: 400px; table-layout: fixed;">
    <tr><th style="width: 100px;">SuperLongUnbreakableFixedHeaderToken</th><th>Rest</th></tr>
    <tr><td>A</td><td>B</td></tr>
  </table>
  <table style="width: 600px;">
    <tr><td colspan="2">VeryLongSpannedHeaderThatExceedsBothIndividualColumnsCombinedForSure</td></tr>
    <tr><td>Short</td><td>AlsoShort</td></tr>
  </table>
</body></html>"#;

    let doc = layout_fixture(html);
    let tables: Vec<_> = doc
        .nodes
        .iter()
        .filter_map(|n| match &n.kind {
            LayoutNodeKind::Table(t) => Some((n, t)),
            _ => None,
        })
        .collect();
    assert_eq!(tables.len(), 2);

    // Fixed table must honor 100px even though content is wider
    let fixed_cols: Vec<f32> = tables[0].1.col_tracks.iter().map(|(s, e)| e - s).collect();
    assert!(
        (fixed_cols[0] - 100.0).abs() <= 2.0 && (fixed_cols[1] - 297.0).abs() <= 5.0,
        "table-layout: fixed must not be altered by auto calibration: {fixed_cols:?}"
    );

    // Colspan table columns should sum to assignable width cleanly without clipping
    let span_cols: Vec<f32> = tables[1].1.col_tracks.iter().map(|(s, e)| e - s).collect();
    let span_sum: f32 = span_cols.iter().sum();
    assert!(
        (span_sum - 597.0).abs() <= 5.0,
        "colspan table should fill ~600px cleanly, got {span_cols:?}"
    );
    let _ = (IrNodeId(0), PX_PER_INCH);
}

#[test]
fn page_rules_parse_first_overrides_all_six_margin_boxes_and_styles() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page {
    size: A4;
    margin: 20mm 15mm 20mm 15mm;
    @top-left {
      content: "문서 제목 ";
      font-family: "Malgun Gothic", sans-serif;
      font-size: 9pt;
      font-weight: 700;
      color: oklch(0.35 0.08 258);
      padding: 2px 4px;
      border-bottom: 1px solid #cbd5e1;
      background-color: #f8fafc;
      vertical-align: middle;
    }
    @top-center { content: "CENTER"; text-align: center; }
    @top-right { content: "Page " counter(page) " / " counter(pages); font-style: italic; }
    @bottom-left { content: "Sec " counter(page, upper-roman); }
    @bottom-center { content: "CONFIDENTIAL"; color: hsl(0 80% 45%); }
    @bottom-right { content: counter(page) " of " counter(pages); }
  }
  @page :first {
    margin-top: 10mm;
    @top-left { content: "표지 (First)"; color: #111827; }
    @top-right { content: none; }
  }
</style></head><body><p>Body</p></body></html>"#;

    let doc = layout_fixture(html);
    let pr = &doc.page_rules;
    assert_eq!(pr.page_rule_count, 2);
    assert_eq!(pr.margin_boxes.len(), 6);
    assert_eq!(pr.first_page_margin_boxes.len(), 2);

    let first_spec = pr.spec_for_page(0);
    assert!((first_spec.margin_top_px - 10.0 * PX_PER_MM).abs() < 0.1);
    let page2_spec = pr.spec_for_page(1);
    assert!((page2_spec.margin_top_px - 20.0 * PX_PER_MM).abs() < 0.1);

    let p1_boxes = pr.margin_boxes_for_page(0);
    assert!(
        !p1_boxes.iter().any(|b| b.area == "top-right"),
        "@page :first content: none must suppress inherited top-right"
    );
    let p1_tl = p1_boxes.iter().find(|b| b.area == "top-left").unwrap();
    assert_eq!(
        p1_tl.content_parts,
        vec![MarginContentPart::Literal("표지 (First)".to_string())]
    );

    let p2_boxes = pr.margin_boxes_for_page(1);
    assert_eq!(p2_boxes.len(), 6);
    let tl = p2_boxes.iter().find(|b| b.area == "top-left").unwrap();
    assert_eq!(tl.font_weight, 700);
    assert_eq!(tl.vertical_align, MarginVerticalAlign::Middle);
    assert!((tl.padding.top - 2.0).abs() < 0.01);
    assert!((tl.padding.left - 4.0).abs() < 0.01);
    assert!((tl.borders.bottom_w - 1.0).abs() < 0.01);
    assert!(tl.bg_color.is_visible());
    assert!(tl.color.is_visible());
    assert!(!tl.font_chain.is_empty(), "margin box font chain resolved");

    let tc = p2_boxes.iter().find(|b| b.area == "top-center").unwrap();
    assert_eq!(tc.text_align, Some(MarginTextAlign::Center));

    let tr = p2_boxes.iter().find(|b| b.area == "top-right").unwrap();
    assert!(tr.italic);
    assert_eq!(
        tr.content_parts,
        vec![
            MarginContentPart::Literal("Page ".to_string()),
            MarginContentPart::CounterPage,
            MarginContentPart::Literal(" / ".to_string()),
            MarginContentPart::CounterPages,
        ]
    );

    let bl = p2_boxes.iter().find(|b| b.area == "bottom-left").unwrap();
    assert_eq!(
        bl.content_parts,
        vec![
            MarginContentPart::Literal("Sec ".to_string()),
            MarginContentPart::CounterPageFormatted(CounterStyle::UpperRoman),
        ]
    );
}

#[test]
fn extracts_linear_radial_oklch_gradients_shadows_and_overflow_clip() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 600px 600px; margin: 0; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  #card1 {
    width: 200px;
    height: 100px;
    border-radius: 16px;
    overflow: hidden;
    background-image: linear-gradient(135deg, oklch(0.65 0.2 250), oklch(0.8 0.15 150));
    box-shadow: 0 4px 12px 2px rgba(0, 0, 0, 0.25), inset 1px 2px 4px rgba(15, 23, 42, 0.2);
  }
  #card2 {
    width: 200px;
    height: 100px;
    background-image:
      linear-gradient(to right, #ff0000 10%, #00ff00, #0000ff 90%),
      radial-gradient(circle at 30% 40%, oklch(0.7 0.2 30) 0%, transparent 80%);
  }
</style></head><body>
  <div id="card1"></div>
  <div id="card2"></div>
</body></html>"#;

    let doc = layout_fixture(html);
    let mut grad_nodes = doc.nodes.iter().filter(|n| !n.effects.gradients.is_empty());

    let n1 = grad_nodes.next().expect("card1 present");
    assert!(n1.effects.clips_overflow);
    assert_eq!(n1.radii.tl, (16.0, 16.0));
    assert_eq!(n1.effects.gradients.len(), 1);
    match &n1.effects.gradients[0] {
        BackgroundGradientIr::Linear {
            x1,
            y1,
            x2,
            y2,
            stops,
            repeating,
        } => {
            assert!(!repeating);
            assert!(*x2 > *x1 && *y2 > *y1, "135deg should point down-right");
            assert_eq!(stops.len(), 2);
            assert_ne!(stops[0].color, stops[1].color);
            assert!(stops[0].color.b > stops[0].color.r, "blueish oklch stop");
        }
        other => panic!("expected linear gradient on card1, got {other:?}"),
    }
    assert_eq!(n1.effects.box_shadows.len(), 2);
    assert!(!n1.effects.box_shadows[0].inset);
    assert!((n1.effects.box_shadows[0].blur_radius - 12.0).abs() < 0.01);
    assert!((n1.effects.box_shadows[0].spread_radius - 2.0).abs() < 0.01);
    assert!(n1.effects.box_shadows[1].inset);
    assert!((n1.effects.box_shadows[1].offset_y - 2.0).abs() < 0.01);

    let n2 = grad_nodes.next().expect("card2 present");
    assert_eq!(n2.effects.gradients.len(), 2);
    match &n2.effects.gradients[0] {
        BackgroundGradientIr::Linear {
            x1,
            y1,
            x2,
            y2,
            stops,
            ..
        } => {
            assert!((*x1 - 20.0).abs() < 0.5 && (*x2 - 180.0).abs() < 0.5);
            assert!((*y2 - *y1).abs() < 0.5);
            assert_eq!(stops.len(), 3);
            assert!((stops[1].offset - 0.5).abs() < 1e-3);
        }
        other => panic!("expected linear layer 0 on card2, got {other:?}"),
    }
    match &n2.effects.gradients[1] {
        BackgroundGradientIr::Radial {
            cx,
            cy,
            rx,
            ry,
            stops,
            ..
        } => {
            assert!((*cx - 60.0).abs() < 0.5);
            assert!((*cy - 40.0).abs() < 0.5);
            assert!((*rx - *ry).abs() < 0.5);
            assert_eq!(stops.len(), 2);
            assert!(stops[0].color.r > stops[0].color.b);
        }
        other => panic!("expected radial layer 1 on card2, got {other:?}"),
    }
}

#[test]
fn extracts_opacity_and_2d_transforms_including_origin_and_individual_props() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 600px 600px; margin: 0; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  #a {
    width: 100px;
    height: 60px;
    opacity: 0.4;
    transform-origin: 20px 10px;
    transform: translate(20px, 10px) rotate(90deg) scale(2);
  }
  #b {
    width: 100px;
    height: 60px;
    translate: 15px 25px;
    rotate: 180deg;
    scale: 1.5 0.5;
  }
  #c {
    width: 100px;
    height: 60px;
    transform: skew(45deg, 0deg) matrix(1, 0, 0, 1, 5, 6);
  }
</style></head><body>
  <div id="a"></div>
  <div id="b"></div>
  <div id="c"></div>
</body></html>"#;

    let doc = layout_fixture(html);
    let tr_nodes: Vec<_> = doc
        .nodes
        .iter()
        .filter(|n| n.effects.transform.is_some())
        .collect();
    assert_eq!(tr_nodes.len(), 3);

    // #a: T(20, 10) * R(90deg) * S(2, 2) => a=0, b=2, c=-2, d=0, e=20, f=10
    assert!((tr_nodes[0].effects.opacity - 0.4).abs() < 0.01);
    let ta = tr_nodes[0].effects.transform.unwrap();
    assert!((ta.origin_x - 20.0).abs() < 0.01);
    assert!((ta.origin_y - 10.0).abs() < 0.01);
    assert!(ta.matrix.a.abs() < 1e-4);
    assert!((ta.matrix.b - 2.0).abs() < 1e-4);
    assert!((ta.matrix.c + 2.0).abs() < 1e-4);
    assert!(ta.matrix.d.abs() < 1e-4);
    assert!((ta.matrix.e - 20.0).abs() < 1e-3);
    assert!((ta.matrix.f - 10.0).abs() < 1e-3);

    // #b: T(15, 25) * R(180deg) * S(1.5, 0.5) => a=-1.5, d=-0.5, e=15, f=25
    let tb = tr_nodes[1].effects.transform.unwrap();
    assert!((tb.matrix.a + 1.5).abs() < 1e-4);
    assert!((tb.matrix.d + 0.5).abs() < 1e-4);
    assert!((tb.matrix.e - 15.0).abs() < 1e-3);
    assert!((tb.matrix.f - 25.0).abs() < 1e-3);

    // #c: SkewX(45deg) * T(5, 6) => c=tan(45deg)=1, e=5+1*6=11, f=6
    let tc = tr_nodes[2].effects.transform.unwrap();
    assert!((tc.matrix.c - 1.0).abs() < 1e-3);
    assert!((tc.matrix.e - 11.0).abs() < 1e-3);
    assert!((tc.matrix.f - 6.0).abs() < 1e-3);
}

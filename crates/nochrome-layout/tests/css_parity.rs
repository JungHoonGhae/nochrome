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
    let two_line_rows = [1u16, 2];
    let borderline_wrap_rows = [6u16, 14, 16, 22, 26, 27];
    let one_line_rows = [3u16, 4, 5];
    for r in two_line_rows {
        let lines = cell_line_count(&doc, table, r, 1);
        assert_eq!(
            lines, 2,
            "expected NC-{r:03} description cell to wrap to 2 lines (col1_w={:.2}), got {lines}",
            col_widths[1]
        );
    }
    for r in borderline_wrap_rows {
        let lines = cell_line_count(&doc, table, r, 1);
        assert!(
            (1..=2).contains(&lines),
            "expected NC-{r:03} description cell to stay within 1..=2 lines across OS fonts (col1_w={:.2}), got {lines}",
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
    assert!((first_spec.margin_top_px - (10.0 * PX_PER_MM).round()).abs() < 1e-4);
    let page2_spec = pr.spec_for_page(1);
    assert!((page2_spec.margin_top_px - (20.0 * PX_PER_MM).round()).abs() < 1e-4);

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

#[test]
fn page_margins_snap_to_integer_css_px_while_preserving_sheet_size() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: A4; margin: 16mm 14mm 18mm 22mm; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 15px; width: 100px; }
</style></head><body>
  <div class="grid"><div>A</div><div>B</div></div>
</body></html>"#;

    let doc = layout_fixture(html);
    let spec = doc.page_rules.spec_for_page(0);
    assert!((spec.width_px - 210.0 * PX_PER_MM).abs() < 1e-4);
    assert!((spec.height_px - 297.0 * PX_PER_MM).abs() < 1e-4);
    assert_eq!(spec.margin_top_px, 60.0);
    assert_eq!(spec.margin_left_px, 83.0);
    assert!((spec.content_width_px() - 658.0).abs() < 1e-4);
    assert!((spec.content_height_px() - 994.0).abs() < 1e-4);
}

#[test]
fn collapsed_table_preserves_cell_insets_rounded_rows_and_per_cell_borders() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 794px 800px; margin: 53px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  table.ledger { width: 100%; border-collapse: collapse; font-size: 8.6pt; }
  table.ledger th, table.ledger td { border: 1px solid #cbd5e1; padding: 5px 7px; text-align: left; }
</style></head><body>
  <table class="ledger">
    <thead><tr><th>ID</th><th>Owner</th></tr></thead>
    <tbody><tr><td>LD-001</td><td>Alice</td></tr></tbody>
  </table>
</body></html>"#;

    let doc = layout_fixture(html);
    let (_table_node, table) = find_first_table(&doc);
    assert!(table.collapsed);
    assert_eq!(table.cells.len(), 4);
    let th0 = &table.cells[0];
    assert!(
        (th0.borders.top_w - 1.0).abs() < 0.05 && th0.borders.top_color.is_visible(),
        "expected visible 1px top border on collapsed cell, got {:?}",
        th0.borders
    );
    assert!(
        (th0.x + th0.content_offset_x - 8.0).abs() <= 0.6,
        "expected cell text inset at ~8.0px (1px border + 7px pad), got x={} + off={}",
        th0.x,
        th0.content_offset_x
    );
    for r in 0..table.row_tracks.len() {
        let track_h = table.row_tracks[r].1 - table.row_tracks[r].0;
        let cell_h = table
            .cells
            .iter()
            .find(|c| c.row_index as usize == r)
            .expect("row cell")
            .height;
        assert!(
            (track_h - cell_h).abs() < 0.05,
            "row {r} track height {track_h} drifted from cell.height {cell_h}"
        );
    }
}

#[test]
fn collapsed_table_border_bottom_only_retains_zero_top_and_distinct_bottom_widths() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 600px 400px; margin: 20px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  table.inv { width: 100%; border-collapse: collapse; }
  table.inv th { border-bottom: 2px solid #0f172a; padding: 8px 6px; text-align: left; }
  table.inv td { border-bottom: 1.5px solid #e2e8f0; padding: 10px 6px; }
</style></head><body>
  <table class="inv">
    <thead><tr><th>Description</th><th>Total</th></tr></thead>
    <tbody><tr><td>Cluster</td><td>$100</td></tr></tbody>
  </table>
</body></html>"#;

    let doc = layout_fixture(html);
    let (_table_node, table) = find_first_table(&doc);
    let th = table.cells.iter().find(|c| c.row_index == 0).unwrap();
    let td = table.cells.iter().find(|c| c.row_index == 1).unwrap();
    assert_eq!(th.borders.top_w, 0.0);
    assert_eq!(th.borders.left_w, 0.0);
    assert!((th.borders.bottom_w - 2.0).abs() < 0.05);
    assert!(th.borders.bottom_color.is_visible());
    assert_eq!(td.borders.top_w, 0.0);
    // Both Blink/Chromium and Stylo snap 1.5px borders to 1.0px at 1x DPR.
    assert!((td.borders.bottom_w - 1.0).abs() < 0.05);
    assert!(td.borders.bottom_color.is_visible());
}

#[test]
fn collapsed_table_four_column_percent_widths_do_not_overflow_outer_right_border() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 794px 600px; margin: 53px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  table.ledger { width: 100%; border-collapse: collapse; font-size: 8.6pt; }
  table.ledger th, table.ledger td { border: 1px solid #cbd5e1; padding: 5px 7px; text-align: left; }
</style></head><body>
  <table class="ledger">
    <thead>
      <tr>
        <th style="width: 14%;">Code</th>
        <th style="width: 34%;">Vendor</th>
        <th style="width: 30%;">Category</th>
        <th style="width: 22%;">Amount</th>
      </tr>
    </thead>
    <tbody>
      <tr><td>LD-001</td><td>Alpha</td><td>Cloud</td><td>100</td></tr>
    </tbody>
  </table>
</body></html>"#;

    let doc = layout_fixture(html);
    let (table_node, table) = find_first_table(&doc);
    assert!((table_node.width - 688.0).abs() < 0.1);
    assert_eq!(table.col_tracks.len(), 4);
    assert!(
        table.col_tracks[0].0 >= 0.5,
        "outer left border must fit inside table [0..688], got col0={:?}",
        table.col_tracks[0]
    );
    assert!(
        table.col_tracks[3].1 <= 687.2,
        "outer right border must fit inside table [0..688] without clipping, got col3={:?}",
        table.col_tracks[3]
    );
    assert!(
        (table.col_tracks[1].0 - 97.18).abs() < 0.15
            && (table.col_tracks[2].0 - 330.76).abs() < 0.15
            && (table.col_tracks[3].0 - 536.86).abs() < 0.15,
        "unexpected column starts: {:?}",
        table.col_tracks
    );
}

#[test]
fn odd_width_two_col_grid_preserves_half_pixel_text_offset_with_snapped_border_box() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 794px 600px; margin: 60.5px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  .grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 14px; }
  .panel { border: 1px solid #cbd5e1; padding: 14px; }
</style></head><body>
  <div class="grid">
    <div class="panel">Left</div>
    <div class="panel">Right</div>
  </div>
</body></html>"#;

    let doc = layout_fixture(html);
    let mut inline_positions = Vec::new();
    for (nid, node) in doc.nodes.iter().enumerate() {
        if let LayoutNodeKind::InlineRoot { inline_id } = &node.kind {
            // Walk up parents? Instead find parent .panel nodes via FlexOrGrid children.
            let _ = (nid, inline_id);
        }
    }
    let grid = doc
        .nodes
        .iter()
        .find(|n| matches!(n.kind, LayoutNodeKind::FlexOrGrid { .. }))
        .expect("grid node");
    let LayoutNodeKind::FlexOrGrid { children, .. } = &grid.kind else {
        unreachable!();
    };
    assert_eq!(children.len(), 2);
    let left_panel = &doc.nodes[children[0].0];
    let right_panel = &doc.nodes[children[1].0];
    assert_eq!(right_panel.location_x.fract(), 0.0);

    let find_inline = |root_id: IrNodeId| -> (f32, f32) {
        let mut stack = vec![(0.0_f32, root_id)];
        while let Some((acc_x, id)) = stack.pop() {
            let n = &doc.nodes[id.0];
            match &n.kind {
                LayoutNodeKind::InlineRoot { inline_id } => {
                    let il = &doc.inline_layouts[*inline_id];
                    return (acc_x, il.text_offset_x);
                }
                LayoutNodeKind::Block { children, .. }
                | LayoutNodeKind::FlexOrGrid { children, .. } => {
                    for &cid in children {
                        let cn = &doc.nodes[cid.0];
                        stack.push((acc_x + cn.location_x, cid));
                    }
                }
                _ => {}
            }
        }
        panic!("expected InlineRoot inside panel");
    };
    let (lx, l_off) = find_inline(left_panel.id);
    let (rx, r_off) = find_inline(right_panel.id);
    inline_positions.push(left_panel.location_x + lx + l_off);
    inline_positions.push(right_panel.location_x + rx + r_off);
    // 673px width with 14px gap => 329.5px columns; right card starts at 343.5px unrounded vs 344.0px rounded.
    assert!((inline_positions[0] - 15.0).abs() < 0.05);
    assert!(
        (inline_positions[1] - (343.5 + 15.0)).abs() < 0.05,
        "expected subpixel right column text X=358.5, got {}",
        inline_positions[1]
    );
}

#[test]
fn break_before_page_resets_vertical_unrounded_delta_and_avoids_line_quantization_drift() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 794px 1123px; margin: 22mm 18mm; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { font-size: 10pt; line-height: 1.55; }
  .p1-fract { font-size: 10.5pt; line-height: 1.43; }
  .p2 { break-before: page; page-break-before: always; }
  .p2 h3 { font-size: 11pt; margin-bottom: 6px; }
</style></head><body>
  <div class="p1-fract">Fractional height cover block<br>Second line on page 1</div>
  <section class="p2">
    <h3>Heading</h3>
    <p>First line of paragraph on page two wraps onto a second line cleanly.</p>
  </section>
</body></html>"#;

    let mut p2_para_doc = layout_fixture(html);
    let _ = &mut p2_para_doc;
    // Also force wrap with narrow width on p2 paragraph to inspect multi-line progression.
    let narrow_html = html.replace("size: 794px 1123px;", "size: 400px 1123px;");
    let doc = layout_fixture(&narrow_html);
    let p2_sec = doc
        .nodes
        .iter()
        .find(|n| n.break_hints.break_before == Some(nochrome_ir::BreakMode::Page))
        .expect("break-before page section");
    let LayoutNodeKind::Block { children, .. } = &p2_sec.kind else {
        panic!("expected block section");
    };
    let mut inline_ids = Vec::new();
    let mut stack = children.clone();
    while let Some(id) = stack.pop() {
        let n = &doc.nodes[id.0];
        match &n.kind {
            LayoutNodeKind::InlineRoot { inline_id } => inline_ids.push((n.location_y, *inline_id)),
            LayoutNodeKind::Block { children, .. }
            | LayoutNodeKind::FlexOrGrid { children, .. } => {
                stack.extend(children.iter().copied());
            }
            _ => {}
        }
    }
    let para_inline_id = inline_ids
        .into_iter()
        .find(|(_, id)| doc.inline_layouts[*id].lines.len() >= 2)
        .map(|(_, id)| id)
        .expect("multi-line paragraph on page 2");
    let para = &doc.inline_layouts[para_inline_id];
    let step = para.lines[1].runs[0].baseline_y - para.lines[0].runs[0].baseline_y;
    let expected_step_64 = ((20.666_666_f32 * 64.0).floor()) / 64.0;
    assert!(
        (step - expected_step_64).abs() < 0.05,
        "expected unquantized 1/64px line step ~{expected_step_64}, got {step}"
    );
    // Line 0 baseline inside section should be uncontaminated by page 1's fractional block (~0.0 delta vs page 1).
    let single_page =
        narrow_html.replace("Fractional height cover block<br>Second line on page 1", "");
    let ref_doc = layout_fixture(&single_page);
    let ref_sec = ref_doc
        .nodes
        .iter()
        .find(|n| n.break_hints.break_before == Some(nochrome_ir::BreakMode::Page))
        .expect("ref section");
    let LayoutNodeKind::Block { children: r_ch, .. } = &ref_sec.kind else {
        panic!("expected block section");
    };
    let mut ref_inline = None;
    let mut r_stack = r_ch.clone();
    while let Some(id) = r_stack.pop() {
        let n = &ref_doc.nodes[id.0];
        if let LayoutNodeKind::InlineRoot { inline_id } = &n.kind
            && ref_doc.inline_layouts[*inline_id].lines.len() >= 2
        {
            ref_inline = Some(&ref_doc.inline_layouts[*inline_id]);
        } else if let LayoutNodeKind::Block { children, .. } = &n.kind {
            r_stack.extend(children.iter().copied());
        }
    }
    let ref_para = ref_inline.expect("ref para");
    assert!(
        (para.text_offset_y - ref_para.text_offset_y).fract().abs() < 0.15
            || (para.text_offset_y - ref_para.text_offset_y).abs() < 0.15,
        "page 1 fractional height leaked into page 2 text_offset_y: {} vs ref {}",
        para.text_offset_y,
        ref_para.text_offset_y
    );
}

#[test]
fn collapsed_table_cells_align_exactly_with_layout_unit_row_tracks_across_forty_rows() {
    let mut rows_html = String::new();
    for i in 1..=40 {
        rows_html.push_str(&format!("<tr><td>R{i:03}</td><td>Item {i}</td></tr>"));
    }
    let html = format!(
        r#"<!DOCTYPE html>
<html><head><style>
  @page {{ size: 600px 800px; margin: 20px; }}
  * {{ box-sizing: border-box; margin: 0; padding: 0; }}
  table {{ width: 100%; border-collapse: collapse; font-size: 8.6pt; line-height: 1.4; }}
  th, td {{ border: 1px solid #cbd5e1; padding: 5px 7px; }}
</style></head><body>
  <table>
    <thead><tr><th>Code</th><th>Label</th></tr></thead>
    <tbody>{rows_html}</tbody>
  </table>
</body></html>"#
    );

    let doc = layout_fixture(&html);
    let (_table_node, table) = find_first_table(&doc);
    assert_eq!(table.row_tracks.len(), 41);
    for r in 0..table.row_tracks.len() {
        let (t0, t1) = table.row_tracks[r];
        // Track height is quantized to 1/64 px Blink LayoutUnit.
        let h64 = (t1 - t0) * 64.0;
        assert!(
            (h64 - h64.round()).abs() < 1e-3,
            "row {r} height {} is not 1/64px aligned",
            t1 - t0
        );
        for cell in table.cells.iter().filter(|c| c.row_index as usize == r) {
            assert!(
                (cell.y - t0).abs() < 0.01,
                "row {r} cell.y {} diverged from row_track.0 {t0}",
                cell.y
            );
        }
    }
}

#[test]
fn collapsed_table_four_column_percent_widths_with_tfoot_colspan_match_chrome_grid() {
    let html = r#"<!DOCTYPE html>
<html><head><style>
  @page { size: 700px 600px; margin: 6px; }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  table { width: 100%; border-collapse: collapse; font-size: 8.6pt; }
  th, td { border: 1px solid #cbd5e1; padding: 5px 7px; }
</style></head><body>
  <table>
    <thead>
      <tr>
        <th style="width: 14%;">A</th>
        <th style="width: 34%;">B</th>
        <th style="width: 30%;">C</th>
        <th style="width: 22%;">D</th>
      </tr>
    </thead>
    <tbody>
      <tr><td>R1</td><td>B1</td><td>C1</td><td>100</td></tr>
    </tbody>
    <tfoot>
      <tr><td colspan="3">Total</td><td>100</td></tr>
    </tfoot>
  </table>
</body></html>"#;

    let doc = layout_fixture(html);
    let (_table_node, table) = find_first_table(&doc);
    assert_eq!(table.col_tracks.len(), 4);
    let col0_end = table.col_tracks[0].1;
    let col1_end = table.col_tracks[1].1;
    assert!(
        (col0_end - 96.18).abs() < 0.2,
        "expected Chrome collapsed Col 0 right edge ~96.18 (not ~96.62), got {col0_end} ({:?})",
        table.col_tracks
    );
    assert!(
        (col1_end - 329.76).abs() < 0.25,
        "expected Chrome collapsed Col 1 right edge ~329.76, got {col1_end} ({:?})",
        table.col_tracks
    );
}

use nochrome_ir::{
    BorderEdges, BreakMode, ColorRgba, CornerRadii, DocumentMetadataIr, FragmentKind,
    InlineLayoutIr, InlineLineIr, IrNodeId, LayoutDocument, LayoutNode, LayoutNodeKind,
    NodeBreakHints, PageBoxSpec, PageRuleSet, TableCellContent, TableCellIr, TableLayoutIr,
    TableRowGroupKind, TableRowIr,
};
use nochrome_paginate::{PaginationError, PaginationOptions, paginate};

fn simple_page_rules(content_w: f32, content_h: f32) -> PageRuleSet {
    PageRuleSet {
        default_page: PageBoxSpec {
            width_px: content_w,
            height_px: content_h,
            margin_top_px: 0.0,
            margin_right_px: 0.0,
            margin_bottom_px: 0.0,
            margin_left_px: 0.0,
        },
        first_page: None,
        margin_boxes: Vec::new(),
        page_rule_count: 1,
    }
}

fn block_node(
    id: usize,
    y: f32,
    h: f32,
    children: Vec<IrNodeId>,
    break_inside: Option<BreakMode>,
) -> LayoutNode {
    LayoutNode {
        id: IrNodeId(id),
        location_x: 0.0,
        location_y: y,
        width: 500.0,
        height: h,
        bg_color: ColorRgba::TRANSPARENT,
        borders: BorderEdges::ZERO,
        radii: CornerRadii::default(),
        break_hints: NodeBreakHints {
            break_inside,
            break_before: None,
            break_after: None,
        },
        kind: LayoutNodeKind::Block {
            children,
            paints_own_box: true,
        },
    }
}

#[test]
fn splits_inline_lines_at_exact_line_boundaries_without_clipping() {
    let lines: Vec<InlineLineIr> = (0..6)
        .map(|i| InlineLineIr {
            block_min_coord: i as f32 * 20.0,
            block_max_coord: (i + 1) as f32 * 20.0,
            span_backgrounds: Vec::new(),
            runs: Vec::new(),
        })
        .collect();

    let doc = LayoutDocument {
        root: Some(IrNodeId(0)),
        nodes: vec![
            block_node(0, 0.0, 120.0, vec![IrNodeId(1)], None),
            LayoutNode {
                id: IrNodeId(1),
                location_x: 0.0,
                location_y: 0.0,
                width: 500.0,
                height: 120.0,
                bg_color: ColorRgba::TRANSPARENT,
                borders: BorderEdges::ZERO,
                radii: CornerRadii::default(),
                break_hints: NodeBreakHints::default(),
                kind: LayoutNodeKind::InlineRoot { inline_id: 0 },
            },
        ],
        inline_layouts: vec![InlineLayoutIr {
            lines,
            text_offset_x: 0.0,
            text_offset_y: 0.0,
            padding_bottom: 0.0,
        }],
        svg_sources: Vec::new(),
        page_rules: simple_page_rules(500.0, 100.0),
        metadata: DocumentMetadataIr::default(),
        margin_font_fallback: None,
    };

    let plan = paginate(doc, &PaginationOptions::default()).unwrap();
    assert_eq!(plan.pages.len(), 2);
    assert_eq!(
        plan.diagnostics.split_inline_nodes,
        vec![(IrNodeId(1), 6, vec![5, 1])]
    );

    let line_frags: Vec<_> = plan
        .fragments
        .iter()
        .filter_map(|f| match &f.kind {
            FragmentKind::InlineLines {
                line_range,
                text_origin_y,
                ..
            } => Some((f.page_index, line_range.clone(), *text_origin_y)),
            _ => None,
        })
        .collect();

    assert_eq!(line_frags, vec![(0, 0..5, 0.0), (1, 5..6, -100.0)]);
}

#[test]
fn break_inside_avoid_pushes_whole_block_without_trailing_blank_page() {
    let mut callout = block_node(2, 70.0, 60.0, Vec::new(), Some(BreakMode::Avoid));
    callout.bg_color = ColorRgba {
        r: 254,
        g: 240,
        b: 212,
        a: 1.0,
    };

    let doc = LayoutDocument {
        root: Some(IrNodeId(0)),
        nodes: vec![
            block_node(0, 0.0, 130.0, vec![IrNodeId(1), IrNodeId(2)], None),
            block_node(1, 0.0, 70.0, Vec::new(), None),
            callout,
        ],
        inline_layouts: Vec::new(),
        svg_sources: Vec::new(),
        page_rules: simple_page_rules(500.0, 100.0),
        metadata: DocumentMetadataIr::default(),
        margin_font_fallback: None,
    };

    let plan = paginate(doc, &PaginationOptions::default()).unwrap();
    assert_eq!(plan.pages.len(), 2);
    assert_eq!(
        plan.diagnostics.pushed_avoid_nodes,
        vec![(IrNodeId(2), 0, 1)]
    );

    let callout_frags: Vec<_> = plan
        .fragments
        .iter()
        .filter(|f| f.node_id == IrNodeId(2))
        .collect();
    assert_eq!(callout_frags.len(), 1);
    assert_eq!(callout_frags[0].page_index, 1);
    assert_eq!(callout_frags[0].rect.y, 0.0);
    assert_eq!(callout_frags[0].rect.h, 60.0);
}

#[test]
fn table_orphan_header_pushes_table_and_repeats_thead_with_colspan_borders() {
    let border_color = ColorRgba {
        r: 203,
        g: 213,
        b: 225,
        a: 1.0,
    };

    // Header (30px) + 4 body rows (30px each) + 1 colspan footer row (30px)
    // Page height = 100px, spacer = 60px -> remaining 40px fits thead (30px) but not thead+row0 (60px)
    // So entire table pushes to Page 1, then fits thead + 2 body rows on Page 1, and repeats thead on Page 2!
    let mut rows = vec![TableRowIr {
        node_id: IrNodeId(10),
        group: TableRowGroupKind::Header,
        row_bg: ColorRgba::TRANSPARENT,
    }];
    for r in 0..4 {
        rows.push(TableRowIr {
            node_id: IrNodeId(11 + r),
            group: TableRowGroupKind::Body,
            row_bg: ColorRgba::TRANSPARENT,
        });
    }
    rows.push(TableRowIr {
        node_id: IrNodeId(15),
        group: TableRowGroupKind::Footer,
        row_bg: ColorRgba::TRANSPARENT,
    });

    let mut row_tracks = Vec::new();
    let mut cells = Vec::new();
    for r_idx in 0..6u16 {
        let y0 = r_idx as f32 * 31.0 + 1.0;
        row_tracks.push((y0, y0 + 30.0));
        if r_idx == 5 {
            // Footer row has a single colspan=2 cell spanning full width
            cells.push(TableCellIr {
                node_id: IrNodeId(100 + r_idx as usize),
                row_index: r_idx,
                x: 1.0,
                y: y0,
                width: 498.0,
                height: 30.0,
                bg_color: ColorRgba::TRANSPARENT,
                borders: BorderEdges::ZERO,
                radii: CornerRadii::default(),
                content: TableCellContent::Blocks(Vec::new()),
                content_offset_x: 0.0,
                content_offset_y: 0.0,
            });
        } else {
            cells.push(TableCellIr {
                node_id: IrNodeId(100 + r_idx as usize * 2),
                row_index: r_idx,
                x: 1.0,
                y: y0,
                width: 198.0,
                height: 30.0,
                bg_color: ColorRgba::TRANSPARENT,
                borders: BorderEdges::ZERO,
                radii: CornerRadii::default(),
                content: TableCellContent::Blocks(Vec::new()),
                content_offset_x: 0.0,
                content_offset_y: 0.0,
            });
            cells.push(TableCellIr {
                node_id: IrNodeId(101 + r_idx as usize * 2),
                row_index: r_idx,
                x: 200.0,
                y: y0,
                width: 299.0,
                height: 30.0,
                bg_color: ColorRgba::TRANSPARENT,
                borders: BorderEdges::ZERO,
                radii: CornerRadii::default(),
                content: TableCellContent::Blocks(Vec::new()),
                content_offset_x: 0.0,
                content_offset_y: 0.0,
            });
        }
    }

    let table = LayoutNode {
        id: IrNodeId(2),
        location_x: 0.0,
        location_y: 60.0,
        width: 500.0,
        height: 187.0,
        bg_color: ColorRgba::TRANSPARENT,
        borders: BorderEdges::ZERO,
        radii: CornerRadii::default(),
        break_hints: NodeBreakHints::default(),
        kind: LayoutNodeKind::Table(TableLayoutIr {
            row_tracks,
            col_tracks: vec![(1.0, 199.0), (200.0, 499.0)],
            collapsed: true,
            border_x: 1.0,
            border_y: 1.0,
            collapse_border_color: border_color,
            outer_hidden_top: false,
            outer_hidden_bottom: false,
            outer_hidden_left: false,
            outer_hidden_right: false,
            rows,
            cells,
        }),
    };

    let doc = LayoutDocument {
        root: Some(IrNodeId(0)),
        nodes: vec![
            block_node(0, 0.0, 247.0, vec![IrNodeId(1), IrNodeId(2)], None),
            block_node(1, 0.0, 60.0, Vec::new(), None),
            table,
        ],
        inline_layouts: Vec::new(),
        svg_sources: Vec::new(),
        page_rules: simple_page_rules(500.0, 100.0),
        metadata: DocumentMetadataIr::default(),
        margin_font_fallback: None,
    };

    let plan = paginate(doc, &PaginationOptions::default()).unwrap();
    assert_eq!(
        plan.diagnostics.orphan_header_pushes,
        vec![(IrNodeId(2), 0, 1)]
    );
    assert_eq!(plan.diagnostics.repeated_thead_pages, vec![2, 3]);
    assert_eq!(plan.pages.len(), 4);

    // Ensure the footer row's colspan cell does not have an internal vertical grid line at x = 199.0
    let last_table_grid = plan
        .fragments
        .iter()
        .find_map(|f| match &f.kind {
            FragmentKind::CollapsedTableBorders(grid) if f.page_index == 3 => Some(grid),
            _ => None,
        })
        .expect("page 3 collapsed table borders present");
    let footer_y_mid = last_table_grid
        .h_lines
        .last()
        .expect("footer bottom border")
        .0
        - 15.0;
    let footer_internal_vlines = last_table_grid
        .v_lines
        .iter()
        .filter(|&&(vx, y0, y1)| {
            (vx - 199.0).abs() < 0.1 && footer_y_mid >= y0 && footer_y_mid <= y1
        })
        .count();
    assert_eq!(footer_internal_vlines, 0);
}

#[test]
fn flex_grid_row_co_aligns_parallel_columns() {
    let mut left_card = block_node(2, 0.0, 40.0, Vec::new(), None);
    left_card.location_x = 0.0;
    left_card.width = 240.0;
    left_card.bg_color = ColorRgba::BLACK;

    let mut right_card = block_node(3, 0.0, 40.0, Vec::new(), None);
    right_card.location_x = 260.0;
    right_card.width = 240.0;
    right_card.bg_color = ColorRgba::BLACK;

    let grid = LayoutNode {
        id: IrNodeId(1),
        location_x: 0.0,
        location_y: 80.0,
        width: 500.0,
        height: 40.0,
        bg_color: ColorRgba::TRANSPARENT,
        borders: BorderEdges::ZERO,
        radii: CornerRadii::default(),
        break_hints: NodeBreakHints::default(),
        kind: LayoutNodeKind::FlexOrGrid {
            children: vec![IrNodeId(2), IrNodeId(3)],
            paints_own_box: false,
        },
    };

    let doc = LayoutDocument {
        root: Some(IrNodeId(0)),
        nodes: vec![
            block_node(0, 0.0, 120.0, vec![IrNodeId(4), IrNodeId(1)], None),
            grid,
            left_card,
            right_card,
            block_node(4, 0.0, 80.0, Vec::new(), None),
        ],
        inline_layouts: Vec::new(),
        svg_sources: Vec::new(),
        page_rules: simple_page_rules(500.0, 100.0),
        metadata: DocumentMetadataIr::default(),
        margin_font_fallback: None,
    };

    let plan = paginate(doc, &PaginationOptions::default()).unwrap();
    assert_eq!(plan.diagnostics.grid_flex_rows_co_aligned, 1);

    let left = plan
        .fragments
        .iter()
        .find(|f| f.node_id == IrNodeId(2))
        .unwrap();
    let right = plan
        .fragments
        .iter()
        .find(|f| f.node_id == IrNodeId(3))
        .unwrap();
    assert_eq!(left.page_index, 1);
    assert_eq!(right.page_index, 1);
    assert_eq!(left.rect.y, 0.0);
    assert_eq!(right.rect.y, 0.0);
}

#[test]
fn enforces_max_pages_limit() {
    let doc = LayoutDocument {
        root: Some(IrNodeId(0)),
        nodes: vec![block_node(0, 0.0, 500.0, Vec::new(), None)],
        inline_layouts: Vec::new(),
        svg_sources: Vec::new(),
        page_rules: simple_page_rules(500.0, 100.0),
        metadata: DocumentMetadataIr::default(),
        margin_font_fallback: None,
    };

    let err = paginate(
        doc,
        &PaginationOptions {
            max_pages: 3,
            ..PaginationOptions::default()
        },
    )
    .unwrap_err();
    assert_eq!(err, PaginationError::MaxPagesExceeded { max_pages: 3 });
}

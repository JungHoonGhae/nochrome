use nochrome_ir::{
    Affine2D, BackgroundGradientIr, BorderEdges, BoxShadowIr, BreakMode, ColorRgba, CornerRadii,
    DocumentMetadataIr, FragmentKind, GradientStopIr, InlineLayoutIr, InlineLineIr, IrNodeId,
    LayoutDocument, LayoutNode, LayoutNodeKind, MarginBoxRule, MarginContentPart, NodeBreakHints,
    NodeVisualEffects, PageBoxSpec, PageRuleSet, TableCellContent, TableCellIr, TableLayoutIr,
    TableRowGroupKind, TableRowIr, TransformIr,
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
        first_page_margin_boxes: Vec::new(),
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
        effects: NodeVisualEffects::default(),
        break_hints: NodeBreakHints {
            break_inside,
            break_before: None,
            break_after: None,
        },
        forced_break_top_margin: 0.0,
        list_marker: None,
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
            inline_boxes: Vec::new(),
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
                effects: NodeVisualEffects::default(),
                break_hints: NodeBreakHints::default(),
                forced_break_top_margin: 0.0,
                list_marker: None,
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
        raster_images: Vec::new(),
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
        raster_images: Vec::new(),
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
        borders: BorderEdges::ZERO,
    }];
    for r in 0..4 {
        rows.push(TableRowIr {
            node_id: IrNodeId(11 + r),
            group: TableRowGroupKind::Body,
            row_bg: ColorRgba::TRANSPARENT,
            borders: BorderEdges::ZERO,
        });
    }
    rows.push(TableRowIr {
        node_id: IrNodeId(15),
        group: TableRowGroupKind::Footer,
        row_bg: ColorRgba::TRANSPARENT,
        borders: BorderEdges::ZERO,
    });

    let cell_borders = BorderEdges::solid_all(1.0, border_color);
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
                col_start: 0,
                col_span: 2,
                row_span: 1,
                x: 1.0,
                y: y0,
                width: 498.0,
                height: 30.0,
                bg_color: ColorRgba::TRANSPARENT,
                borders: cell_borders,
                radii: CornerRadii::default(),
                effects: NodeVisualEffects::default(),
                content: TableCellContent::Blocks(Vec::new()),
                content_offset_x: 0.0,
                content_offset_y: 0.0,
            });
        } else {
            cells.push(TableCellIr {
                node_id: IrNodeId(100 + r_idx as usize * 2),
                row_index: r_idx,
                col_start: 0,
                col_span: 1,
                row_span: 1,
                x: 1.0,
                y: y0,
                width: 198.0,
                height: 30.0,
                bg_color: ColorRgba::TRANSPARENT,
                borders: cell_borders,
                radii: CornerRadii::default(),
                effects: NodeVisualEffects::default(),
                content: TableCellContent::Blocks(Vec::new()),
                content_offset_x: 0.0,
                content_offset_y: 0.0,
            });
            cells.push(TableCellIr {
                node_id: IrNodeId(101 + r_idx as usize * 2),
                row_index: r_idx,
                col_start: 1,
                col_span: 1,
                row_span: 1,
                x: 200.0,
                y: y0,
                width: 299.0,
                height: 30.0,
                bg_color: ColorRgba::TRANSPARENT,
                borders: cell_borders,
                radii: CornerRadii::default(),
                effects: NodeVisualEffects::default(),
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
        effects: NodeVisualEffects::default(),
        break_hints: NodeBreakHints::default(),
        forced_break_top_margin: 0.0,
        list_marker: None,
        kind: LayoutNodeKind::Table(TableLayoutIr {
            row_tracks,
            col_tracks: vec![(1.0, 199.0), (200.0, 499.0)],
            collapsed: true,
            border_x: 1.0,
            border_y: 1.0,
            unrounded_y_delta: 0.0,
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
        raster_images: Vec::new(),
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
    let footer_bottom_y = last_table_grid
        .segments
        .iter()
        .map(|s| s.y + s.h)
        .fold(0.0_f32, f32::max);
    let footer_y_mid = footer_bottom_y - 15.0;
    let footer_internal_vlines = last_table_grid
        .segments
        .iter()
        .filter(|s| {
            s.w <= 2.0
                && s.h > 10.0
                && (s.x - 199.0).abs() < 0.1
                && footer_y_mid >= s.y
                && footer_y_mid <= s.y + s.h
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
        effects: NodeVisualEffects::default(),
        break_hints: NodeBreakHints::default(),
        forced_break_top_margin: 0.0,
        list_marker: None,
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
        raster_images: Vec::new(),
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
        raster_images: Vec::new(),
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

#[test]
fn preserves_first_page_specs_and_margin_box_overrides() {
    let default_page = PageBoxSpec {
        width_px: 500.0,
        height_px: 140.0,
        margin_top_px: 20.0,
        margin_right_px: 0.0,
        margin_bottom_px: 20.0,
        margin_left_px: 0.0,
    };
    let first_page = PageBoxSpec {
        width_px: 500.0,
        height_px: 100.0,
        margin_top_px: 10.0,
        margin_right_px: 0.0,
        margin_bottom_px: 10.0,
        margin_left_px: 0.0,
    };
    let doc = LayoutDocument {
        root: Some(IrNodeId(0)),
        nodes: vec![block_node(0, 0.0, 220.0, Vec::new(), None)],
        inline_layouts: Vec::new(),
        svg_sources: Vec::new(),
        raster_images: Vec::new(),
        page_rules: PageRuleSet {
            default_page,
            first_page: Some(first_page),
            margin_boxes: vec![MarginBoxRule {
                area: "top-right".to_string(),
                content_parts: vec![MarginContentPart::Literal("Header".to_string())],
                ..MarginBoxRule::default()
            }],
            first_page_margin_boxes: vec![MarginBoxRule {
                area: "top-right".to_string(),
                suppress: true,
                ..MarginBoxRule::default()
            }],
            page_rule_count: 2,
        },
        metadata: DocumentMetadataIr::default(),
        margin_font_fallback: None,
    };

    let plan = paginate(doc, &PaginationOptions::default()).unwrap();
    assert_eq!(plan.pages.len(), 3);
    assert_eq!(plan.pages[0].content_height_px, 80.0);
    assert_eq!(plan.pages[1].content_height_px, 100.0);
    assert!(plan.margin_boxes_for_page(0).is_empty());
    assert_eq!(plan.margin_boxes_for_page(1).len(), 1);
}

#[test]
fn emits_balanced_layer_nesting_with_gradients_and_shadows() {
    let mut parent = block_node(0, 0.0, 100.0, vec![IrNodeId(1)], None);
    parent.borders = BorderEdges {
        top_w: 2.0,
        right_w: 4.0,
        bottom_w: 2.0,
        left_w: 4.0,
        top_color: ColorRgba::BLACK,
        right_color: ColorRgba::BLACK,
        bottom_color: ColorRgba::BLACK,
        left_color: ColorRgba::BLACK,
        ..BorderEdges::ZERO
    };
    parent.radii = CornerRadii {
        tl: (12.0, 12.0),
        tr: (12.0, 12.0),
        br: (12.0, 12.0),
        bl: (12.0, 12.0),
    };
    parent.effects = NodeVisualEffects {
        opacity: 0.5,
        clips_overflow: true,
        transform: Some(TransformIr {
            matrix: Affine2D::translate(10.0, 5.0),
            origin_x: 0.0,
            origin_y: 0.0,
        }),
        gradients: vec![BackgroundGradientIr::Linear {
            x1: 0.0,
            y1: 0.0,
            x2: 500.0,
            y2: 0.0,
            stops: vec![
                GradientStopIr {
                    offset: 0.0,
                    color: ColorRgba {
                        r: 255,
                        g: 0,
                        b: 0,
                        a: 1.0,
                    },
                },
                GradientStopIr {
                    offset: 1.0,
                    color: ColorRgba {
                        r: 0,
                        g: 0,
                        b: 255,
                        a: 1.0,
                    },
                },
            ],
            repeating: false,
        }],
        box_shadows: vec![BoxShadowIr {
            offset_x: 0.0,
            offset_y: 4.0,
            blur_radius: 8.0,
            spread_radius: 0.0,
            color: ColorRgba {
                r: 0,
                g: 0,
                b: 0,
                a: 0.25,
            },
            inset: false,
        }],
    };

    let mut child = block_node(1, 0.0, 60.0, Vec::new(), None);
    child.bg_color = ColorRgba::BLACK;

    let doc = LayoutDocument {
        root: Some(IrNodeId(0)),
        nodes: vec![parent, child],
        inline_layouts: Vec::new(),
        svg_sources: Vec::new(),
        raster_images: Vec::new(),
        page_rules: simple_page_rules(500.0, 200.0),
        metadata: DocumentMetadataIr::default(),
        margin_font_fallback: None,
    };

    let plan = paginate(doc, &PaginationOptions::default()).unwrap();
    let kinds: Vec<&'static str> = plan
        .fragments
        .iter()
        .map(|f| match &f.kind {
            FragmentKind::PushOpacity { .. } => "PushOpacity",
            FragmentKind::PushTransform { .. } => "PushTransform",
            FragmentKind::PushClip { .. } => "PushClip",
            FragmentKind::PopLayer => "PopLayer",
            FragmentKind::BoxSlice {
                gradients,
                box_shadows,
                ..
            } if f.node_id == IrNodeId(0) => {
                assert_eq!(gradients.len(), 1);
                assert_eq!(box_shadows.len(), 1);
                "ParentBoxSlice"
            }
            FragmentKind::BoxSlice { .. } => "ChildBoxSlice",
            _ => "Other",
        })
        .collect();

    assert_eq!(
        kinds,
        vec![
            "PushOpacity",
            "PushTransform",
            "ParentBoxSlice",
            "PushClip",
            "ChildBoxSlice",
            "PopLayer",
            "PopLayer",
            "PopLayer",
        ]
    );
}

#[test]
fn balances_opacity_and_clip_layers_per_page_across_page_breaks() {
    let mut parent = block_node(0, 0.0, 180.0, vec![IrNodeId(1), IrNodeId(2)], None);
    parent.bg_color = ColorRgba::BLACK;
    parent.radii = CornerRadii {
        tl: (10.0, 10.0),
        tr: (10.0, 10.0),
        br: (10.0, 10.0),
        bl: (10.0, 10.0),
    };
    parent.effects.opacity = 0.8;
    parent.effects.clips_overflow = true;

    let mut c1 = block_node(1, 0.0, 90.0, Vec::new(), None);
    c1.bg_color = ColorRgba::BLACK;
    let mut c2 = block_node(2, 90.0, 90.0, Vec::new(), None);
    c2.bg_color = ColorRgba::BLACK;

    let doc = LayoutDocument {
        root: Some(IrNodeId(0)),
        nodes: vec![parent, c1, c2],
        inline_layouts: Vec::new(),
        svg_sources: Vec::new(),
        raster_images: Vec::new(),
        page_rules: simple_page_rules(500.0, 100.0),
        metadata: DocumentMetadataIr::default(),
        margin_font_fallback: None,
    };

    let plan = paginate(doc, &PaginationOptions::default()).unwrap();
    assert_eq!(plan.pages.len(), 2);

    for page_idx in 0..plan.pages.len() {
        let mut depth: isize = 0;
        let mut pushes = 0usize;
        for frag in plan.fragments.iter().filter(|f| f.page_index == page_idx) {
            match frag.kind {
                FragmentKind::PushOpacity { .. }
                | FragmentKind::PushTransform { .. }
                | FragmentKind::PushClip { .. } => {
                    depth += 1;
                    pushes += 1;
                }
                FragmentKind::PopLayer => {
                    depth -= 1;
                    assert!(depth >= 0, "pop underflow on page {page_idx}");
                }
                _ => {}
            }
        }
        assert!(
            pushes >= 2,
            "expected PushOpacity and PushClip on page {page_idx}, got {pushes}"
        );
        assert_eq!(depth, 0, "unbalanced layers on page {page_idx}");
    }
}

#[test]
fn flex_grid_row_preserves_cross_axis_y_offset_and_row_height() {
    let mut left_card = block_node(2, 0.0, 40.0, Vec::new(), None);
    left_card.location_x = 0.0;
    left_card.width = 240.0;
    left_card.bg_color = ColorRgba::BLACK;

    let mut right_card = block_node(3, 12.0, 16.0, Vec::new(), None);
    right_card.location_x = 260.0;
    right_card.width = 240.0;
    right_card.bg_color = ColorRgba::BLACK;

    let grid = LayoutNode {
        id: IrNodeId(1),
        location_x: 0.0,
        location_y: 20.0,
        width: 500.0,
        height: 40.0,
        bg_color: ColorRgba::TRANSPARENT,
        borders: BorderEdges::ZERO,
        radii: CornerRadii::default(),
        effects: NodeVisualEffects::default(),
        break_hints: NodeBreakHints::default(),
        forced_break_top_margin: 0.0,
        list_marker: None,
        kind: LayoutNodeKind::FlexOrGrid {
            children: vec![IrNodeId(2), IrNodeId(3)],
            paints_own_box: false,
        },
    };

    let doc = LayoutDocument {
        root: Some(IrNodeId(0)),
        nodes: vec![
            block_node(0, 0.0, 60.0, vec![IrNodeId(4), IrNodeId(1)], None),
            grid,
            left_card,
            right_card,
            block_node(4, 0.0, 20.0, Vec::new(), None),
        ],
        inline_layouts: Vec::new(),
        svg_sources: Vec::new(),
        raster_images: Vec::new(),
        page_rules: simple_page_rules(500.0, 200.0),
        metadata: DocumentMetadataIr::default(),
        margin_font_fallback: None,
    };

    let plan = paginate(doc, &PaginationOptions::default()).unwrap();
    let right_frag = plan
        .fragments
        .iter()
        .find(|f| f.node_id == IrNodeId(3))
        .expect("right card fragment");
    assert!(
        (right_frag.rect.y - 32.0).abs() < 0.01,
        "expected cross-axis aligned child at y=32.0 (20+12), got {}",
        right_frag.rect.y
    );
}

#[test]
fn block_children_preserve_negative_delta_without_drifting_following_siblings() {
    let mut neg_badge = block_node(2, -24.0, 20.0, Vec::new(), None);
    neg_badge.bg_color = ColorRgba::BLACK;
    let mut body = block_node(3, 14.0, 30.0, Vec::new(), None);
    body.bg_color = ColorRgba::BLACK;

    let card = block_node(1, 100.0, 44.0, vec![IrNodeId(2), IrNodeId(3)], None);

    let doc = LayoutDocument {
        root: Some(IrNodeId(0)),
        nodes: vec![
            block_node(0, 0.0, 144.0, vec![IrNodeId(4), IrNodeId(1)], None),
            card,
            neg_badge,
            body,
            block_node(4, 0.0, 100.0, Vec::new(), None),
        ],
        inline_layouts: Vec::new(),
        svg_sources: Vec::new(),
        raster_images: Vec::new(),
        page_rules: simple_page_rules(500.0, 300.0),
        metadata: DocumentMetadataIr::default(),
        margin_font_fallback: None,
    };

    let plan = paginate(doc, &PaginationOptions::default()).unwrap();
    let badge_frag = plan
        .fragments
        .iter()
        .find(|f| f.node_id == IrNodeId(2))
        .expect("neg_badge fragment");
    let body_frag = plan
        .fragments
        .iter()
        .find(|f| f.node_id == IrNodeId(3))
        .expect("body fragment");
    assert!(
        (badge_frag.rect.y - 76.0).abs() < 0.01,
        "expected negative margin child at y=76.0 (100-24), got {}",
        badge_frag.rect.y
    );
    assert!(
        (body_frag.rect.y - 114.0).abs() < 0.01,
        "expected following sibling at y=114.0 (100+14), got {}",
        body_frag.rect.y
    );
}

#[test]
fn forced_break_before_page_preserves_top_margin() {
    let mut section = block_node(2, 50.0, 30.0, Vec::new(), None);
    section.bg_color = ColorRgba::BLACK;
    section.break_hints.break_before = Some(BreakMode::Page);
    section.forced_break_top_margin = 14.0;

    let doc = LayoutDocument {
        root: Some(IrNodeId(0)),
        nodes: vec![
            block_node(0, 0.0, 80.0, vec![IrNodeId(1), IrNodeId(2)], None),
            block_node(1, 0.0, 36.0, Vec::new(), None),
            section,
        ],
        inline_layouts: Vec::new(),
        svg_sources: Vec::new(),
        raster_images: Vec::new(),
        page_rules: simple_page_rules(500.0, 200.0),
        metadata: DocumentMetadataIr::default(),
        margin_font_fallback: None,
    };

    let plan = paginate(doc, &PaginationOptions::default()).unwrap();
    assert_eq!(plan.pages.len(), 2);
    let sec_frag = plan
        .fragments
        .iter()
        .find(|f| f.node_id == IrNodeId(2))
        .expect("section fragment on page 2");
    assert_eq!(sec_frag.page_index, 1);
    assert!(
        (sec_frag.rect.y - 14.0).abs() < 0.01,
        "expected forced break section at y=14.0 on page 2, got {}",
        sec_frag.rect.y
    );
}

#[test]
fn collapsed_table_fractional_tracks_snap_grid_borders_and_preserve_unsplit_cursor() {
    let border_color = ColorRgba {
        r: 15,
        g: 23,
        b: 42,
        a: 1.0,
    };
    let cell_borders = BorderEdges::solid_all(1.0, border_color);
    let cell_bg = ColorRgba {
        r: 241,
        g: 245,
        b: 249,
        a: 1.0,
    };

    let rows = vec![
        TableRowIr {
            node_id: IrNodeId(10),
            group: TableRowGroupKind::Header,
            row_bg: ColorRgba::TRANSPARENT,
            borders: BorderEdges::ZERO,
        },
        TableRowIr {
            node_id: IrNodeId(11),
            group: TableRowGroupKind::Body,
            row_bg: ColorRgba::TRANSPARENT,
            borders: BorderEdges::ZERO,
        },
    ];
    let row_tracks = vec![(0.5, 28.703125), (29.703125, 57.890625)];
    let col_tracks = vec![(0.5, 95.671875), (96.671875, 249.5)];
    let cells = vec![
        TableCellIr {
            node_id: IrNodeId(100),
            row_index: 0,
            col_start: 0,
            col_span: 1,
            row_span: 1,
            x: 0.5,
            y: 0.5,
            width: 95.171875,
            height: 28.203125,
            bg_color: cell_bg,
            borders: cell_borders,
            radii: CornerRadii::default(),
            effects: NodeVisualEffects::default(),
            content: TableCellContent::Blocks(Vec::new()),
            content_offset_x: 0.0,
            content_offset_y: 0.0,
        },
        TableCellIr {
            node_id: IrNodeId(101),
            row_index: 0,
            col_start: 1,
            col_span: 1,
            row_span: 1,
            x: 96.671875,
            y: 0.5,
            width: 249.5 - 96.671875,
            height: 28.203125,
            bg_color: cell_bg,
            borders: cell_borders,
            radii: CornerRadii::default(),
            effects: NodeVisualEffects::default(),
            content: TableCellContent::Blocks(Vec::new()),
            content_offset_x: 0.0,
            content_offset_y: 0.0,
        },
        TableCellIr {
            node_id: IrNodeId(102),
            row_index: 1,
            col_start: 0,
            col_span: 1,
            row_span: 1,
            x: 0.5,
            y: 29.703125,
            width: 95.171875,
            height: 28.1875,
            bg_color: cell_bg,
            borders: cell_borders,
            radii: CornerRadii::default(),
            effects: NodeVisualEffects::default(),
            content: TableCellContent::Blocks(Vec::new()),
            content_offset_x: 0.0,
            content_offset_y: 0.0,
        },
        TableCellIr {
            node_id: IrNodeId(103),
            row_index: 1,
            col_start: 1,
            col_span: 1,
            row_span: 1,
            x: 96.671875,
            y: 29.703125,
            width: 249.5 - 96.671875,
            height: 28.1875,
            bg_color: cell_bg,
            borders: cell_borders,
            radii: CornerRadii::default(),
            effects: NodeVisualEffects::default(),
            content: TableCellContent::Blocks(Vec::new()),
            content_offset_x: 0.0,
            content_offset_y: 0.0,
        },
    ];

    let table = LayoutNode {
        id: IrNodeId(2),
        location_x: 0.0,
        location_y: 20.0,
        width: 250.0,
        height: 62.0,
        bg_color: ColorRgba::TRANSPARENT,
        borders: BorderEdges::ZERO,
        radii: CornerRadii::default(),
        effects: NodeVisualEffects::default(),
        break_hints: NodeBreakHints::default(),
        forced_break_top_margin: 0.0,
        list_marker: None,
        kind: LayoutNodeKind::Table(TableLayoutIr {
            row_tracks,
            col_tracks,
            collapsed: true,
            border_x: 1.0,
            border_y: 1.0,
            unrounded_y_delta: 0.6,
            collapse_border_color: border_color,
            outer_hidden_top: false,
            outer_hidden_bottom: false,
            outer_hidden_left: false,
            outer_hidden_right: false,
            rows,
            cells,
        }),
    };

    let mut after_table = block_node(3, 82.0, 24.0, Vec::new(), None);
    after_table.bg_color = ColorRgba::BLACK;

    let doc = LayoutDocument {
        root: Some(IrNodeId(0)),
        nodes: vec![
            block_node(
                0,
                0.0,
                106.0,
                vec![IrNodeId(1), IrNodeId(2), IrNodeId(3)],
                None,
            ),
            block_node(1, 0.0, 20.0, Vec::new(), None),
            table,
            after_table,
        ],
        inline_layouts: Vec::new(),
        svg_sources: Vec::new(),
        raster_images: Vec::new(),
        page_rules: simple_page_rules(500.0, 400.0),
        metadata: DocumentMetadataIr::default(),
        margin_font_fallback: None,
    };

    let plan = paginate(doc, &PaginationOptions::default()).unwrap();
    let grid = plan
        .fragments
        .iter()
        .find_map(|f| match &f.kind {
            FragmentKind::CollapsedTableBorders(grid) => Some(grid),
            _ => None,
        })
        .expect("collapsed table borders fragment");
    assert!(!grid.segments.is_empty());
    for seg in &grid.segments {
        assert!(
            (seg.x - seg.x.round()).abs() < 1e-4 && (seg.y - seg.y.round()).abs() < 1e-4,
            "segment origin must be pixel-snapped: {seg:?}"
        );
        assert!(
            ((seg.x + seg.w) - (seg.x + seg.w).round()).abs() < 1e-4
                && ((seg.y + seg.h) - (seg.y + seg.h).round()).abs() < 1e-4,
            "segment extent must be pixel-snapped: {seg:?}"
        );
    }

    for cell_id in [100, 101, 102, 103] {
        let cell_frag = plan
            .fragments
            .iter()
            .find(|f| f.node_id == IrNodeId(cell_id))
            .expect("cell box fragment");
        assert!(
            (cell_frag.rect.x - cell_frag.rect.x.round()).abs() < 1e-4
                && (cell_frag.rect.y - cell_frag.rect.y.round()).abs() < 1e-4
                && (cell_frag.rect.w - cell_frag.rect.w.round()).abs() < 1e-4
                && (cell_frag.rect.h - cell_frag.rect.h.round()).abs() < 1e-4,
            "cell rect must be pixel-snapped: {:?}",
            cell_frag.rect
        );
    }

    let sibling = plan
        .fragments
        .iter()
        .find(|f| f.node_id == IrNodeId(3))
        .expect("following sibling fragment");
    assert!(
        (sibling.rect.y - 80.0).abs() < 0.01,
        "collapsed table must accumulate unrounded_y_delta + row tracks into rounded cursor (20+0.6+59.390625 -> 80), got {}",
        sibling.rect.y
    );
}

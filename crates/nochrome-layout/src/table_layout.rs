use std::collections::{HashMap, HashSet};

use blitz_dom::node::SpecialElementData;
use blitz_dom::{Attribute, BaseDocument, CopyStyleGetters, NodeId, QualName, local_name, ns};
use style::computed_values::border_collapse::T as BorderCollapse;
use style::computed_values::box_sizing::T as BoxSizing;
use style::computed_values::table_layout::T as TableLayout;
use style::computed_values::text_wrap_mode::T as TextWrapMode;
use style::computed_values::white_space_collapse::T as WhiteSpaceCollapse;
use style::values::computed::length_percentage::Unpacked as UnpackedLengthPercentage;
use style::values::generics::length::GenericSize;
use style::values::specified::box_::DisplayInside;

/// Column sizing specification collected from `<col>` and single-column cell constraints.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct AutoColSpec {
    pub min_w: f32,
    pub max_w: f32,
    pub fixed_px: Option<f32>,
    pub pct: Option<f32>,
}

/// Colspan constraint spanning `[start_col .. start_col + span)`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ColSpanConstraint {
    pub start_col: usize,
    pub span: usize,
    pub min_w: f32,
    pub max_w: f32,
    pub pct: Option<f32>,
}

/// Solves CSS Tables Level 3 §4.2 / Blink `TableLayoutAlgorithmAuto` column widths
/// given per-column intrinsic bounds, explicit fixed/percent hints, colspan constraints,
/// and the assignable table width (table width minus outer borders/padding and inner gutters).
pub(crate) fn solve_auto_table_columns(
    cols: &[AutoColSpec],
    spans: &[ColSpanConstraint],
    assignable_w: f32,
    gutter_x: f32,
    table_width_auto: bool,
) -> Vec<f32> {
    let n = cols.len();
    if n == 0 {
        return Vec::new();
    }

    let mut eff_min: Vec<f32> = cols.iter().map(|c| c.min_w.max(0.0)).collect();
    let mut eff_max: Vec<f32> = cols.iter().map(|c| c.max_w.max(c.min_w).max(0.0)).collect();
    let mut eff_fixed: Vec<Option<f32>> = cols.iter().map(|c| c.fixed_px).collect();
    let mut eff_pct: Vec<Option<f32>> = cols.iter().map(|c| c.pct).collect();

    for idx in 0..n {
        if let Some(fixed) = eff_fixed[idx] {
            let clamped = fixed.max(eff_min[idx]);
            eff_max[idx] = clamped;
            eff_fixed[idx] = Some(clamped);
        }
    }

    // Apply colspan constraints in increasing span order.
    let mut sorted_spans: Vec<ColSpanConstraint> = spans
        .iter()
        .copied()
        .filter(|s| s.span > 1 && s.start_col < n)
        .collect();
    sorted_spans.sort_by_key(|s| s.span);

    for sp in sorted_spans {
        let end = (sp.start_col + sp.span).min(n);
        let slice_len = end - sp.start_col;
        if slice_len == 0 {
            continue;
        }
        let span_gutter = gutter_x * slice_len.saturating_sub(1) as f32;
        let needed_min = (sp.min_w - span_gutter).max(0.0);
        let needed_max = (sp.max_w - span_gutter).max(needed_min);

        let cur_min_sum: f32 = eff_min[sp.start_col..end].iter().sum();
        if needed_min > cur_min_sum {
            distribute_span_excess(
                &mut eff_min[sp.start_col..end],
                &eff_fixed[sp.start_col..end],
                &eff_pct[sp.start_col..end],
                needed_min - cur_min_sum,
            );
            for i in sp.start_col..end {
                eff_max[i] = eff_max[i].max(eff_min[i]);
            }
        }

        let cur_max_sum: f32 = eff_max[sp.start_col..end].iter().sum();
        if needed_max > cur_max_sum {
            distribute_span_excess(
                &mut eff_max[sp.start_col..end],
                &eff_fixed[sp.start_col..end],
                &eff_pct[sp.start_col..end],
                needed_max - cur_max_sum,
            );
        }

        if let Some(sp_pct) = sp.pct {
            let cur_pct_sum: f32 = eff_pct[sp.start_col..end].iter().flatten().sum();
            if sp_pct > cur_pct_sum {
                let extra_pct = sp_pct - cur_pct_sum;
                let auto_indices: Vec<usize> = (sp.start_col..end)
                    .filter(|&i| eff_pct[i].is_none())
                    .collect();
                if !auto_indices.is_empty() {
                    let share = extra_pct / auto_indices.len() as f32;
                    for i in auto_indices {
                        eff_pct[i] = Some(share);
                    }
                }
            }
        }
    }

    // Clamp cumulative percentage total to <= 1.0 in column order.
    let mut pct_accum = 0.0_f32;
    let mut has_any_pct = false;
    for pct_opt in &mut eff_pct {
        if let Some(p) = pct_opt {
            has_any_pct = true;
            let p_clamped = p.max(0.0).min((1.0 - pct_accum).max(0.0));
            pct_accum += p_clamped;
            *pct_opt = Some(p_clamped);
        }
    }

    let sum_min: f32 = eff_min.iter().sum();
    let sum_max: f32 = eff_max.iter().sum();

    let target_w = if !table_width_auto || has_any_pct {
        assignable_w.max(sum_min)
    } else {
        sum_max.clamp(sum_min, assignable_w.max(sum_min))
    };

    let mut widths = eff_min.clone();
    let mut remaining = (target_w - sum_min).max(0.0);
    if remaining <= 1e-4 {
        return widths;
    }

    // Phase 1: Percent-specified columns take priority up to desired percent of target_w.
    if has_any_pct {
        let mut desired_deltas = vec![0.0_f32; n];
        let mut pct_weights = vec![0.0_f32; n];
        let mut total_delta = 0.0_f32;
        for i in 0..n {
            if let Some(p) = eff_pct[i] {
                let desired = (p * target_w).max(eff_min[i]);
                let d = (desired - widths[i]).max(0.0);
                desired_deltas[i] = d;
                pct_weights[i] = p;
                total_delta += d;
            }
        }
        if total_delta > 0.0 {
            if total_delta <= remaining {
                for i in 0..n {
                    widths[i] += desired_deltas[i];
                }
                remaining -= total_delta;
            } else {
                distribute_weighted(&mut widths, &desired_deltas, remaining);
                return widths;
            }
        } else if pct_weights.iter().sum::<f32>() > 0.0 && remaining > 0.0 {
            // If all percent columns already hit min_w floor, check whether remaining
            // still exists and wait for auto/excess phases below.
        }
    }

    // Phase 2: Fixed pixel-width columns (without percentage) grow from min_w to fixed_px.
    if remaining > 1e-4 {
        let mut fixed_deltas = vec![0.0_f32; n];
        let mut total_fixed_delta = 0.0_f32;
        for i in 0..n {
            if eff_pct[i].is_none()
                && let Some(fixed) = eff_fixed[i]
            {
                let d = (fixed - widths[i]).max(0.0);
                fixed_deltas[i] = d;
                total_fixed_delta += d;
            }
        }
        if total_fixed_delta > 0.0 {
            if total_fixed_delta <= remaining {
                for i in 0..n {
                    widths[i] += fixed_deltas[i];
                }
                remaining -= total_fixed_delta;
            } else {
                distribute_weighted(&mut widths, &fixed_deltas, remaining);
                return widths;
            }
        }
    }

    // Phase 3: Auto columns (no pct and no fixed_px) grow from min_w toward max_w
    // proportionally to (max_w - min_w), matching Blink TableLayoutAlgorithmAuto.
    if remaining > 1e-4 {
        let mut auto_deltas = vec![0.0_f32; n];
        let mut total_auto_delta = 0.0_f32;
        for i in 0..n {
            if eff_pct[i].is_none() && eff_fixed[i].is_none() {
                let d = (eff_max[i] - widths[i]).max(0.0);
                auto_deltas[i] = d;
                total_auto_delta += d;
            }
        }
        if total_auto_delta > 0.0 {
            if total_auto_delta <= remaining {
                for i in 0..n {
                    widths[i] += auto_deltas[i];
                }
                remaining -= total_auto_delta;
            } else {
                distribute_weighted(&mut widths, &auto_deltas, remaining);
                return widths;
            }
        }
    }

    // Phase 4: Underflow excess distribution beyond max-content widths.
    if remaining > 1e-4 {
        let auto_mask: Vec<bool> = (0..n)
            .map(|i| eff_pct[i].is_none() && eff_fixed[i].is_none())
            .collect();
        if auto_mask.iter().any(|&is_auto| is_auto) {
            let weights: Vec<f32> = (0..n)
                .map(|i| {
                    if auto_mask[i] {
                        eff_max[i].max(0.0)
                    } else {
                        0.0
                    }
                })
                .collect();
            if weights.iter().sum::<f32>() > 0.0 {
                distribute_weighted(&mut widths, &weights, remaining);
            } else {
                let eq: Vec<f32> = auto_mask
                    .iter()
                    .map(|&b| if b { 1.0 } else { 0.0 })
                    .collect();
                distribute_weighted(&mut widths, &eq, remaining);
            }
            return widths;
        }

        let fixed_mask: Vec<bool> = (0..n)
            .map(|i| eff_pct[i].is_none() && eff_fixed[i].is_some())
            .collect();
        if fixed_mask.iter().any(|&b| b) {
            let weights: Vec<f32> = (0..n)
                .map(|i| {
                    if fixed_mask[i] {
                        eff_fixed[i].unwrap_or(0.0).max(1.0)
                    } else {
                        0.0
                    }
                })
                .collect();
            distribute_weighted(&mut widths, &weights, remaining);
            return widths;
        }

        let pct_weights: Vec<f32> = eff_pct.iter().map(|p| p.unwrap_or(0.0).max(0.0)).collect();
        if pct_weights.iter().sum::<f32>() > 0.0 {
            distribute_weighted(&mut widths, &pct_weights, remaining);
            return widths;
        }

        let eq = vec![1.0_f32; n];
        distribute_weighted(&mut widths, &eq, remaining);
    }

    widths
}

fn distribute_span_excess(
    slice: &mut [f32],
    fixed: &[Option<f32>],
    pct: &[Option<f32>],
    excess: f32,
) {
    if slice.is_empty() || excess <= 0.0 {
        return;
    }
    let auto_indices: Vec<usize> = (0..slice.len())
        .filter(|&i| fixed[i].is_none() && pct[i].is_none())
        .collect();
    let targets: Vec<usize> = if !auto_indices.is_empty() {
        auto_indices
    } else {
        (0..slice.len()).collect()
    };

    let weight_sum: f32 = targets.iter().map(|&i| slice[i].max(1.0)).sum();
    if weight_sum > 0.0 {
        for &i in &targets {
            let w = slice[i].max(1.0);
            slice[i] += excess * (w / weight_sum);
        }
    } else {
        let share = excess / targets.len() as f32;
        for &i in &targets {
            slice[i] += share;
        }
    }
}

fn distribute_weighted(widths: &mut [f32], weights: &[f32], amount: f32) {
    let total_w: f32 = weights.iter().copied().filter(|w| *w > 0.0).sum();
    if total_w <= 0.0 {
        return;
    }
    for (w, &weight) in widths.iter_mut().zip(weights.iter()) {
        if weight > 0.0 {
            *w += amount * (weight / total_w);
        }
    }
}

struct TableCalibrationPlan {
    table_id: NodeId,
    widths: Vec<f32>,
}

/// Compensates `blitz-dom` double-counting borders in collapsed table cell vertical padding
/// and calibrates `table-layout: auto` column widths so text wrapping and row heights match Chrome.
/// Returns a map from cell `NodeId` to subtracted padding `[top, right, bottom, left]`.
pub(crate) fn calibrate_tables(doc: &mut BaseDocument) -> HashMap<NodeId, [f32; 4]> {
    let mut compensated_cells: HashMap<NodeId, [f32; 4]> = HashMap::new();
    for _ in 0..2 {
        let pad_changed = compensate_collapsed_cell_padding(doc, &mut compensated_cells);
        let col_changed = calibrate_auto_tables(doc, &compensated_cells);
        if !pad_changed && !col_changed {
            break;
        }
        doc.set_incremental_layout(false);
        doc.resolve(0.0);
        doc.set_incremental_layout(true);
    }
    compensated_cells
}

fn compensate_collapsed_cell_padding(
    doc: &mut BaseDocument,
    compensated_cells: &mut HashMap<NodeId, [f32; 4]>,
) -> bool {
    let mut table_ids = Vec::new();
    let mut stack = vec![doc.root_node().id];
    while let Some(nid) = stack.pop() {
        let Some(node) = doc.get_node(nid) else {
            continue;
        };
        if let Some(el) = node.element_data()
            && matches!(el.special_data, SpecialElementData::TableRoot(_))
        {
            table_ids.push(nid);
        }
        stack.extend(node.children.iter().copied());
    }

    let mut edits: Vec<(NodeId, [Option<f32>; 4])> = Vec::new();
    for table_id in table_ids {
        let Some(table_node) = doc.get_node(table_id) else {
            continue;
        };
        let Some(el) = table_node.element_data() else {
            continue;
        };
        let SpecialElementData::TableRoot(table) = &el.special_data else {
            continue;
        };
        if table.border_collapse != BorderCollapse::Collapse {
            continue;
        }

        for cell in &table.cells {
            if compensated_cells.contains_key(&cell.node_id) {
                continue;
            }
            let Some(cell_node) = doc.get_node(cell.node_id) else {
                continue;
            };
            let Some(styles) = cell_node.primary_styles() else {
                continue;
            };
            let b_style = styles.get_border();
            let side_w = |w: &style::values::computed::BorderSideWidth,
                          st: style::values::computed::BorderStyle|
             -> f32 {
                if st.none_or_hidden() {
                    0.0
                } else {
                    w.0.to_f32_px()
                }
            };
            let bt = side_w(&b_style.border_top_width, b_style.border_top_style);
            let br = side_w(&b_style.border_right_width, b_style.border_right_style);
            let bb = side_w(&b_style.border_bottom_width, b_style.border_bottom_style);
            let bl = side_w(&b_style.border_left_width, b_style.border_left_style);

            let cl = cell_node.final_layout();
            let next_top =
                (bt > 0.0 && cl.padding.top > 0.0).then(|| (cl.padding.top - bt).max(0.0));
            let next_right =
                (br > 0.0 && cl.padding.right > 0.0).then(|| (cl.padding.right - br).max(0.0));
            let next_bottom =
                (bb > 0.0 && cl.padding.bottom > 0.0).then(|| (cl.padding.bottom - bb).max(0.0));
            let next_left =
                (bl > 0.0 && cl.padding.left > 0.0).then(|| (cl.padding.left - bl).max(0.0));

            if next_top.is_some()
                || next_right.is_some()
                || next_bottom.is_some()
                || next_left.is_some()
            {
                let dt = next_top.map_or(0.0, |v| (cl.padding.top - v).max(0.0));
                let dr = next_right.map_or(0.0, |v| (cl.padding.right - v).max(0.0));
                let db = next_bottom.map_or(0.0, |v| (cl.padding.bottom - v).max(0.0));
                let dl = next_left.map_or(0.0, |v| (cl.padding.left - v).max(0.0));
                compensated_cells.insert(cell.node_id, [dt, dr, db, dl]);
                edits.push((cell.node_id, [next_top, next_right, next_bottom, next_left]));
            }
        }
    }

    if edits.is_empty() {
        return false;
    }

    let props = [
        "padding-top",
        "padding-right",
        "padding-bottom",
        "padding-left",
    ];
    let mut mutator = doc.mutate();
    for (cid, sides) in edits {
        for (prop, val_opt) in props.iter().zip(sides.iter()) {
            if let Some(v) = val_opt {
                mutator.set_style_property(cid, prop, &format!("{v:.3}px"));
            }
        }
    }

    true
}

/// Inspects resolved `<table>` elements using `table-layout: auto` (or `fixed` with `width: auto`)
/// and calibrates `<colgroup>`/`<col>` pixel widths so column wrapping matches Chrome.
///
/// Returns `true` if any table's column widths were updated and need a re-resolve pass.
fn calibrate_auto_tables(
    doc: &mut BaseDocument,
    compensated_cells: &HashMap<NodeId, [f32; 4]>,
) -> bool {
    let mut table_ids = Vec::new();
    let mut stack = vec![doc.root_node().id];
    while let Some(nid) = stack.pop() {
        let Some(node) = doc.get_node(nid) else {
            continue;
        };
        if let Some(el) = node.element_data()
            && matches!(el.special_data, SpecialElementData::TableRoot(_))
        {
            table_ids.push(nid);
        }
        stack.extend(node.children.iter().copied());
    }
    table_ids.reverse();

    let mut plans = Vec::new();
    for table_id in table_ids {
        if let Some(plan) = compute_table_calibration(doc, table_id, compensated_cells) {
            plans.push(plan);
        }
    }

    if plans.is_empty() {
        return false;
    }

    let colgroup_name = QualName::new(None, ns!(html), local_name!("colgroup"));
    let col_name = QualName::new(None, ns!(html), local_name!("col"));
    let style_name = QualName::new(None, ns!(), local_name!("style"));

    for plan in plans {
        let existing_col_nodes: Vec<NodeId> = doc
            .get_node(plan.table_id)
            .map(|n| {
                n.children
                    .iter()
                    .copied()
                    .filter(|&cid| {
                        doc.get_node(cid)
                            .and_then(|cn| cn.primary_styles())
                            .is_some_and(|s| {
                                matches!(
                                    s.clone_display().inside(),
                                    DisplayInside::TableColumn | DisplayInside::TableColumnGroup
                                )
                            })
                    })
                    .collect()
            })
            .unwrap_or_default();

        {
            let mut mutator = doc.mutate();
            for old_col in existing_col_nodes {
                mutator.remove_and_drop_node(old_col);
            }
            let col_ids: Vec<NodeId> = plan
                .widths
                .iter()
                .map(|w| {
                    mutator.create_element(
                        col_name.clone(),
                        vec![Attribute {
                            name: style_name.clone(),
                            value: format!("width: {w:.3}px;"),
                        }],
                    )
                })
                .collect();
            let colgroup_id = mutator.create_element(colgroup_name.clone(), Vec::new());
            mutator.append_children(colgroup_id, &col_ids);
            mutator.prepend_nodes(plan.table_id, &[colgroup_id]);
        }
    }

    true
}

fn compute_table_calibration(
    doc: &BaseDocument,
    table_id: NodeId,
    compensated_cells: &HashMap<NodeId, [f32; 4]>,
) -> Option<TableCalibrationPlan> {
    let table_node = doc.get_node(table_id)?;
    let el = table_node.element_data()?;
    let SpecialElementData::TableRoot(table) = &el.special_data else {
        return None;
    };

    let styles = table_node.primary_styles()?;
    let table_width_auto = table.style.size.width.is_auto();
    let is_fixed = styles.clone_table_layout() == TableLayout::Fixed && !table_width_auto;
    if is_fixed {
        return None;
    }

    let grid_borrow = table.computed_grid_info.borrow();
    let grid = grid_borrow.as_ref()?;
    let num_cols = grid.columns.positions.len();
    if num_cols == 0 {
        return None;
    }

    let collapsed = table.border_collapse == BorderCollapse::Collapse;
    let gap_x = table.style.gap.width.into_raw().value();
    let table_layout = table_node.final_layout();
    let total_gap_x = gap_x * num_cols.saturating_sub(1) as f32;

    let mut current_widths: Vec<f32> = grid
        .columns
        .positions
        .iter()
        .map(|p| (p.end - p.start).max(0.0))
        .collect();

    let lp_px = |lp: taffy::LengthPercentage| -> f32 {
        if lp.into_raw().tag() == taffy::CompactLength::LENGTH_TAG {
            lp.into_raw().value()
        } else {
            0.0
        }
    };
    let (tbl_bl, tbl_br, table_non_track_w) = if collapsed {
        let tbl_bl = table_layout.border.left.max(lp_px(table.style.border.left));
        let tbl_br = table_layout
            .border
            .right
            .max(lp_px(table.style.border.right));
        (tbl_bl, tbl_br, tbl_bl + tbl_br + total_gap_x)
    } else {
        (
            0.0,
            0.0,
            table_layout.border.left
                + table_layout.border.right
                + table_layout.padding.left
                + table_layout.padding.right
                + total_gap_x,
        )
    };
    let current_assignable_w = (table_layout.size.width - table_non_track_w).max(0.0);

    let parent_inner_w = table_node
        .parent
        .and_then(|pid| doc.get_node(pid))
        .map(|p| {
            let pl = p.final_layout();
            (pl.size.width - pl.padding.left - pl.padding.right - pl.border.left - pl.border.right)
                .max(0.0)
        })
        .unwrap_or(current_assignable_w + table_non_track_w);

    let max_assignable_w = if table_width_auto {
        (parent_inner_w - table_non_track_w).max(0.0)
    } else {
        current_assignable_w
    };

    let mut cols = vec![AutoColSpec::default(); num_cols];
    let mut col_from_col_element = vec![false; num_cols];

    // Seed explicit <col> specs if any (skipping a colgroup already calibrated by us? No,
    // calibration is idempotent because we compare solved widths vs current_widths <= 0.5px,
    // and existing author <col> specs still carry their widths on the first pass!).
    let mut col_idx = 0usize;
    for col in &table.columns {
        if col_idx >= num_cols {
            break;
        }
        let span = doc
            .get_node(col.node_id)
            .and_then(|n| n.element_data())
            .and_then(|cel| cel.attr(local_name!("span")))
            .and_then(|v| v.parse::<usize>().ok())
            .map(|s| s.max(1))
            .unwrap_or(1);
        let (fixed_px, pct) = doc
            .get_node(col.node_id)
            .and_then(|n| n.primary_styles())
            .map(|cs| {
                let w = &cs.get_position().width;
                match w {
                    GenericSize::LengthPercentage(lp) => match lp.0.unpack() {
                        UnpackedLengthPercentage::Length(len) if len.px() > 0.0 => {
                            (Some(len.px()), None)
                        }
                        UnpackedLengthPercentage::Percentage(p) => (None, Some(p.0)),
                        _ => (None, None),
                    },
                    _ => (None, None),
                }
            })
            .unwrap_or((None, None));
        for _ in 0..span {
            if col_idx >= num_cols {
                break;
            }
            if fixed_px.is_some() || pct.is_some() {
                col_from_col_element[col_idx] = true;
            }
            if fixed_px.is_some() {
                cols[col_idx].fixed_px = fixed_px;
            }
            if pct.is_some() {
                cols[col_idx].pct = pct;
            }
            col_idx += 1;
        }
    }

    let mut spans = Vec::new();
    for cell in &table.cells {
        let Some(cell_node) = doc.get_node(cell.node_id) else {
            continue;
        };
        let colspan = cell_node
            .element_data()
            .and_then(|cel| cel.attr(local_name!("colspan")))
            .and_then(|v| v.parse::<usize>().ok())
            .map(|s| s.max(1))
            .unwrap_or(1);
        let c_idx = cell.column as usize;
        if c_idx >= num_cols {
            continue;
        }

        let (min_w, max_w, fixed_px, pct) =
            measure_cell_spec(doc, cell.node_id, collapsed, compensated_cells);
        if colspan == 1 {
            let spec = &mut cols[c_idx];
            spec.min_w = spec.min_w.max(min_w);
            spec.max_w = spec.max_w.max(max_w);
            if !col_from_col_element[c_idx] {
                if let Some(px) = fixed_px
                    && spec.pct.is_none()
                {
                    spec.fixed_px = Some(spec.fixed_px.map_or(px, |prev| prev.max(px)));
                }
                if let Some(p) = pct
                    && spec.pct.is_none()
                {
                    spec.pct = Some(p);
                    spec.fixed_px = None;
                }
            }
        } else {
            spans.push(ColSpanConstraint {
                start_col: c_idx,
                span: colspan,
                min_w,
                max_w,
                pct,
            });
        }
    }

    let collapsed_pct_candidate = if collapsed && cols.iter().all(|c| c.pct.is_some()) {
        let mut pct_acc = 0.0_f32;
        let mut norm_pcts = Vec::with_capacity(num_cols);
        for c in &cols {
            let p = c.pct.unwrap_or(0.0).max(0.0).min((1.0 - pct_acc).max(0.0));
            pct_acc += p;
            norm_pcts.push(p);
        }
        if pct_acc > 0.0 {
            let collapsed_grid_w = (table_layout.size.width - 0.5 * (tbl_bl + tbl_br)).max(0.0);
            let mut w = Vec::with_capacity(num_cols);
            let mut prefix = 0.0_f32;
            for i in 0..num_cols {
                let col_w = if i + 1 < num_cols {
                    (norm_pcts[i] * collapsed_grid_w - gap_x).max(cols[i].min_w)
                } else {
                    (max_assignable_w - prefix).max(cols[i].min_w)
                };
                prefix += col_w;
                w.push(col_w);
            }
            let spans_fit = spans.iter().all(|sp| {
                let end = (sp.start_col + sp.span).min(num_cols);
                if sp.start_col >= end {
                    return true;
                }
                let span_w: f32 = w[sp.start_col..end].iter().sum::<f32>()
                    + gap_x * (end - sp.start_col).saturating_sub(1) as f32;
                sp.min_w <= span_w + 0.5
            });
            ((prefix - max_assignable_w).abs() <= 0.5 && spans_fit).then_some(w)
        } else {
            None
        }
    } else {
        None
    };

    let solved = collapsed_pct_candidate.unwrap_or_else(|| {
        solve_auto_table_columns(&cols, &spans, max_assignable_w, gap_x, table_width_auto)
    });

    if solved.len() != current_widths.len() {
        return None;
    }

    // Also compute normalized current widths in case rounding differed.
    let diff = solved
        .iter()
        .zip(current_widths.iter_mut())
        .any(|(&s, &mut c)| (s - c).abs() > 0.1);

    if diff {
        Some(TableCalibrationPlan {
            table_id,
            widths: solved,
        })
    } else {
        None
    }
}

fn measure_cell_spec(
    doc: &BaseDocument,
    cell_id: NodeId,
    collapsed: bool,
    compensated_cells: &HashMap<NodeId, [f32; 4]>,
) -> (f32, f32, Option<f32>, Option<f32>) {
    let Some(cell_node) = doc.get_node(cell_id) else {
        return (0.0, 0.0, None, None);
    };
    let cl = cell_node.final_layout();
    let compensated_border_x = if collapsed {
        compensated_cells
            .get(&cell_id)
            .map(|c| c[1] + c[3])
            .unwrap_or(0.0)
    } else {
        0.0
    };
    let extra_x = if collapsed {
        cl.padding.left + cl.padding.right + compensated_border_x
    } else {
        cl.padding.left + cl.padding.right + cl.border.left + cl.border.right
    };

    let (mut min_content, mut max_content) = measure_node_intrinsic_widths(doc, cell_id);
    if !collapsed {
        // `measure_node_intrinsic_widths` returns content box widths for the cell itself
    }
    min_content += extra_x;
    max_content += extra_x;

    let Some(styles) = cell_node.primary_styles() else {
        return (min_content, max_content, None, None);
    };

    let mut fixed_px = None;
    let mut pct = None;
    let pos = styles.get_position();
    if let GenericSize::LengthPercentage(lp) = &pos.width {
        match lp.0.unpack() {
            UnpackedLengthPercentage::Length(len) if len.px() > 0.0 => {
                let raw = len.px();
                let resolved = match styles.clone_box_sizing() {
                    BoxSizing::ContentBox => raw + extra_x,
                    BoxSizing::BorderBox => {
                        if collapsed {
                            // In border-collapse: collapse, border gutters are outside the cell box.
                            let style_border = styles.get_border();
                            let bx = if style_border.border_left_style.none_or_hidden() {
                                0.0
                            } else {
                                style_border.border_left_width.0.to_f32_px()
                            } + if style_border.border_right_style.none_or_hidden() {
                                0.0
                            } else {
                                style_border.border_right_width.0.to_f32_px()
                            };
                            (raw - bx).max(0.0)
                        } else {
                            raw
                        }
                    }
                };
                fixed_px = Some(resolved);
            }
            UnpackedLengthPercentage::Percentage(p) if p.0 >= 0.0 => {
                pct = Some(p.0);
            }
            _ => {}
        }
    }

    (min_content, max_content.max(min_content), fixed_px, pct)
}

fn measure_node_intrinsic_widths(doc: &BaseDocument, node_id: NodeId) -> (f32, f32) {
    let mut visited = HashSet::new();
    measure_node_intrinsic_widths_inner(doc, node_id, &mut visited)
}

fn measure_node_intrinsic_widths_inner(
    doc: &BaseDocument,
    node_id: NodeId,
    visited: &mut HashSet<NodeId>,
) -> (f32, f32) {
    if !visited.insert(node_id) {
        return (0.0, 0.0);
    }
    let Some(node) = doc.get_node(node_id) else {
        return (0.0, 0.0);
    };

    if node.flags.is_inline_root()
        && let Some(el) = node.element_data()
        && let Some(text_layout) = el.inline_layout_data.as_deref()
    {
        let cw = text_layout
            .content_widths
            .unwrap_or_else(|| text_layout.layout.calculate_content_widths());
        let no_wrap = node.primary_styles().is_some_and(|s| {
            matches!(s.clone_text_wrap_mode(), TextWrapMode::Nowrap)
                || matches!(
                    s.clone_white_space_collapse(),
                    WhiteSpaceCollapse::Preserve | WhiteSpaceCollapse::BreakSpaces
                ) && matches!(s.clone_text_wrap_mode(), TextWrapMode::Nowrap)
        });
        let min_w = if no_wrap { cw.max } else { cw.min };
        return (min_w.max(0.0), cw.max.max(min_w).max(0.0));
    }

    let children: Vec<NodeId> = node
        .layout_children
        .borrow()
        .as_ref()
        .map(|c| c.iter().copied().collect())
        .unwrap_or_default();

    let mut max_child_min = 0.0_f32;
    let mut max_child_max = 0.0_f32;
    for cid in children {
        let Some(cnode) = doc.get_node(cid) else {
            continue;
        };
        let cl = cnode.final_layout();
        let (cmin, cmax) = measure_node_intrinsic_widths_inner(doc, cid, visited);
        let chrome_x = cl.padding.left + cl.padding.right + cl.border.left + cl.border.right;
        let margin_x = cl.margin.left.max(0.0) + cl.margin.right.max(0.0);
        max_child_min = max_child_min.max(cmin + chrome_x + margin_x);
        max_child_max = max_child_max.max(cmax + chrome_x + margin_x);
    }

    if max_child_max == 0.0 {
        let cl = node.final_layout();
        let fallback =
            (cl.size.width - cl.padding.left - cl.padding.right - cl.border.left - cl.border.right)
                .max(0.0);
        return (fallback, fallback);
    }

    (max_child_min, max_child_max.max(max_child_min))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solver_matches_chrome_overflow_underflow_mixed_and_conflict() {
        // 1. Report fixture percentages: [14%, 44%, 18%, 24%]
        let report_cols = [
            AutoColSpec {
                min_w: 45.0,
                max_w: 55.0,
                fixed_px: None,
                pct: Some(0.14),
            },
            AutoColSpec {
                min_w: 90.0,
                max_w: 380.0,
                fixed_px: None,
                pct: Some(0.44),
            },
            AutoColSpec {
                min_w: 60.0,
                max_w: 110.0,
                fixed_px: None,
                pct: Some(0.18),
            },
            AutoColSpec {
                min_w: 75.0,
                max_w: 100.0,
                fixed_px: None,
                pct: Some(0.24),
            },
        ];
        let solved = solve_auto_table_columns(&report_cols, &[], 683.0, 1.0, false);
        assert!((solved[0] - 683.0 * 0.14).abs() < 1e-3);
        assert!((solved[1] - 683.0 * 0.44).abs() < 1e-3);
        assert!((solved[2] - 683.0 * 0.18).abs() < 1e-3);
        assert!((solved[3] - 683.0 * 0.24).abs() < 1e-3);

        // 2. Pure auto overflow (sum(min) < 683 < sum(max))
        let overflow_cols = [
            AutoColSpec {
                min_w: 30.0,
                max_w: 60.0,
                fixed_px: None,
                pct: None,
            },
            AutoColSpec {
                min_w: 80.0,
                max_w: 520.0,
                fixed_px: None,
                pct: None,
            },
            AutoColSpec {
                min_w: 65.0,
                max_w: 130.0,
                fixed_px: None,
                pct: None,
            },
            AutoColSpec {
                min_w: 65.0,
                max_w: 190.0,
                fixed_px: None,
                pct: None,
            },
        ];
        let solved_ov = solve_auto_table_columns(&overflow_cols, &[], 683.0, 1.0, false);
        assert!((solved_ov.iter().sum::<f32>() - 683.0).abs() < 1e-3);
        assert!(solved_ov[0] < 65.0 && solved_ov[1] > 320.0 && solved_ov[1] < 400.0);

        // 3. Min-content vs percentage conflict: 5% with min_w=240, 95% with max_w=50
        let conflict = [
            AutoColSpec {
                min_w: 240.0,
                max_w: 240.0,
                fixed_px: None,
                pct: Some(0.05),
            },
            AutoColSpec {
                min_w: 50.0,
                max_w: 50.0,
                fixed_px: None,
                pct: Some(0.95),
            },
        ];
        let solved_cf = solve_auto_table_columns(&conflict, &[], 687.0, 1.0, false);
        assert!((solved_cf[0] - 240.0).abs() < 1e-3);
        assert!((solved_cf[1] - 447.0).abs() < 1e-3);
    }
}

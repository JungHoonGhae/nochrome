use std::collections::HashMap;
use std::ops::Range;

use blitz_dom::node::SpecialElementData;
use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeData, NodeId, local_name};
use style::computed_values::border_collapse::T as BorderCollapse;
use style::computed_values::visibility::T as Visibility;
use style::values::computed::BorderStyle;
use style::values::specified::box_::DisplayInside;
use taffy::Display;

use crate::color::{SrgbColor, absolute_to_srgb};
use crate::page_rules::{BreakMode, ExtractedPagedCss, NodeBreakHints};

#[derive(Debug, Clone, Copy)]
pub struct RectPx {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone)]
pub struct BorderEdges {
    pub top_w: f32,
    pub right_w: f32,
    pub bottom_w: f32,
    pub left_w: f32,
    pub top_color: SrgbColor,
    pub right_color: SrgbColor,
    pub bottom_color: SrgbColor,
    pub left_color: SrgbColor,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CornerRadii {
    pub tl: (f32, f32),
    pub tr: (f32, f32),
    pub br: (f32, f32),
    pub bl: (f32, f32),
}

#[derive(Debug, Clone)]
pub struct CollapsedTableGrid {
    pub h_lines: Vec<(f32, f32, f32)>,
    pub v_lines: Vec<(f32, f32, f32)>,
    pub border_x: f32,
    pub border_y: f32,
    pub color: SrgbColor,
}

#[derive(Debug, Clone)]
pub enum FragmentKind {
    BoxSlice {
        bg_color: SrgbColor,
        borders: BorderEdges,
        radii: CornerRadii,
        draw_top: bool,
        draw_bottom: bool,
    },
    InlineLines {
        line_range: Range<usize>,
        text_origin_x: f32,
        text_origin_y: f32,
    },
    Svg,
    CollapsedTableBorders(CollapsedTableGrid),
}

#[derive(Debug, Clone)]
pub struct PageFragment {
    pub page_index: usize,
    pub rect: RectPx,
    pub node_id: NodeId,
    pub kind: FragmentKind,
}

#[derive(Debug, Clone)]
pub struct PageSpec {
    pub page_index: usize,
    pub width_px: f32,
    pub height_px: f32,
    pub margin_top_px: f32,
    pub margin_right_px: f32,
    pub margin_bottom_px: f32,
    pub margin_left_px: f32,
    pub content_width_px: f32,
    pub content_height_px: f32,
}

#[derive(Debug, Default, Clone)]
pub struct PaginationDiagnostics {
    pub pushed_avoid_nodes: Vec<(NodeId, usize, usize)>,
    pub orphan_header_pushes: Vec<(NodeId, usize, usize)>,
    pub repeated_thead_pages: Vec<usize>,
    pub split_inline_nodes: Vec<(NodeId, usize, Vec<usize>)>,
    pub grid_flex_rows_co_aligned: usize,
}

#[derive(Debug, Clone)]
pub struct PaginationPlan {
    pub pages: Vec<PageSpec>,
    pub fragments: Vec<PageFragment>,
    pub diagnostics: PaginationDiagnostics,
}

#[derive(Debug, Clone, Copy)]
struct Cursor {
    page: usize,
    y: f32,
}

pub fn build_pagination_plan(
    doc: &BaseDocument,
    paged_css: &ExtractedPagedCss,
    break_hints: &HashMap<NodeId, NodeBreakHints>,
) -> PaginationPlan {
    let mut ctx = Paginator {
        doc,
        paged_css,
        break_hints,
        pages: Vec::new(),
        fragments: Vec::new(),
        diagnostics: PaginationDiagnostics::default(),
    };
    ctx.ensure_page(0);

    let root_id = doc.root_element().id;
    let _end = ctx.paginate_node(root_id, 0.0, Cursor { page: 0, y: 0.0 }, false);

    PaginationPlan {
        pages: ctx.pages,
        fragments: ctx.fragments,
        diagnostics: ctx.diagnostics,
    }
}

struct Paginator<'a> {
    doc: &'a BaseDocument,
    paged_css: &'a ExtractedPagedCss,
    break_hints: &'a HashMap<NodeId, NodeBreakHints>,
    pages: Vec<PageSpec>,
    fragments: Vec<PageFragment>,
    diagnostics: PaginationDiagnostics,
}

impl<'a> Paginator<'a> {
    fn node(&self, id: NodeId) -> &Node {
        self.doc
            .get_node(id)
            .expect("node_id must exist in BaseDocument")
    }

    fn ensure_page(&mut self, page_index: usize) {
        while self.pages.len() <= page_index {
            let idx = self.pages.len();
            let spec = self.paged_css.spec_for_page(idx);
            self.pages.push(PageSpec {
                page_index: idx,
                width_px: spec.width_px,
                height_px: spec.height_px,
                margin_top_px: spec.margin_top_px,
                margin_right_px: spec.margin_right_px,
                margin_bottom_px: spec.margin_bottom_px,
                margin_left_px: spec.margin_left_px,
                content_width_px: spec.content_width_px(),
                content_height_px: spec.content_height_px(),
            });
        }
    }

    fn page_height(&self, page_index: usize) -> f32 {
        self.paged_css
            .spec_for_page(page_index)
            .content_height_px()
    }

    fn is_hidden(&self, node: &Node) -> bool {
        if matches!(node.taffy_display(), Display::None) {
            return true;
        }
        let Some(el) = node.element_data() else {
            return false;
        };
        if el.name.local == local_name!("head")
            || el.name.local == local_name!("style")
            || el.name.local == local_name!("script")
            || el.name.local == local_name!("title")
        {
            return true;
        }
        let Some(styles) = node.primary_styles() else {
            return false;
        };
        if styles.get_inherited_box().visibility != Visibility::Visible {
            return true;
        }
        if styles.get_effects().opacity <= 0.0 {
            return true;
        }
        false
    }

    fn node_break_inside_avoid(&self, node_id: NodeId) -> bool {
        self.break_hints
            .get(&node_id)
            .and_then(|h| h.break_inside)
            == Some(BreakMode::Avoid)
    }

    fn node_break_before_page(&self, node_id: NodeId) -> bool {
        self.break_hints
            .get(&node_id)
            .and_then(|h| h.break_before)
            == Some(BreakMode::Page)
    }

    fn node_break_after_page(&self, node_id: NodeId) -> bool {
        self.break_hints
            .get(&node_id)
            .and_then(|h| h.break_after)
            == Some(BreakMode::Page)
    }

    fn extract_box_visuals(
        &self,
        node: &Node,
        skip_own_borders: bool,
    ) -> (SrgbColor, BorderEdges, CornerRadii) {
        let Some(styles) = node.primary_styles() else {
            return (
                SrgbColor::TRANSPARENT,
                BorderEdges {
                    top_w: 0.0,
                    right_w: 0.0,
                    bottom_w: 0.0,
                    left_w: 0.0,
                    top_color: SrgbColor::TRANSPARENT,
                    right_color: SrgbColor::TRANSPARENT,
                    bottom_color: SrgbColor::TRANSPARENT,
                    left_color: SrgbColor::TRANSPARENT,
                },
                CornerRadii::default(),
            );
        };

        let current_color = styles.clone_color();
        let bg = absolute_to_srgb(
            styles
                .get_background()
                .background_color
                .resolve_to_absolute(&current_color),
        );

        let layout = node.final_layout();
        let b_style = styles.get_border();
        let borders = if skip_own_borders {
            BorderEdges {
                top_w: 0.0,
                right_w: 0.0,
                bottom_w: 0.0,
                left_w: 0.0,
                top_color: SrgbColor::TRANSPARENT,
                right_color: SrgbColor::TRANSPARENT,
                bottom_color: SrgbColor::TRANSPARENT,
                left_color: SrgbColor::TRANSPARENT,
            }
        } else {
            let side_color = |c: &style::values::computed::Color, st: BorderStyle| {
                if st.none_or_hidden() {
                    SrgbColor::TRANSPARENT
                } else {
                    absolute_to_srgb(c.resolve_to_absolute(&current_color))
                }
            };
            BorderEdges {
                top_w: if b_style.border_top_style.none_or_hidden() {
                    0.0
                } else {
                    layout.border.top
                },
                right_w: if b_style.border_right_style.none_or_hidden() {
                    0.0
                } else {
                    layout.border.right
                },
                bottom_w: if b_style.border_bottom_style.none_or_hidden() {
                    0.0
                } else {
                    layout.border.bottom
                },
                left_w: if b_style.border_left_style.none_or_hidden() {
                    0.0
                } else {
                    layout.border.left
                },
                top_color: side_color(&b_style.border_top_color, b_style.border_top_style),
                right_color: side_color(&b_style.border_right_color, b_style.border_right_style),
                bottom_color: side_color(&b_style.border_bottom_color, b_style.border_bottom_style),
                left_color: side_color(&b_style.border_left_color, b_style.border_left_style),
            }
        };

        let w = style::values::computed::CSSPixelLength::new(layout.size.width.max(0.0));
        let h = style::values::computed::CSSPixelLength::new(layout.size.height.max(0.0));
        let resolve_r =
            |r: &style::values::computed::BorderCornerRadius| -> (f32, f32) {
                (r.0.width.0.resolve(w).px(), r.0.height.0.resolve(h).px())
            };
        let mut radii = CornerRadii {
            tl: resolve_r(&b_style.border_top_left_radius),
            tr: resolve_r(&b_style.border_top_right_radius),
            br: resolve_r(&b_style.border_bottom_right_radius),
            bl: resolve_r(&b_style.border_bottom_left_radius),
        };
        if layout.size.width > 0.0 && layout.size.height > 0.0 {
            let f_top = layout.size.width / (radii.tl.0 + radii.tr.0).max(1e-6);
            let f_bot = layout.size.width / (radii.bl.0 + radii.br.0).max(1e-6);
            let f_left = layout.size.height / (radii.tl.1 + radii.bl.1).max(1e-6);
            let f_right = layout.size.height / (radii.tr.1 + radii.br.1).max(1e-6);
            let scale = f_top.min(f_bot).min(f_left).min(f_right).min(1.0);
            if scale < 1.0 {
                radii.tl.0 *= scale;
                radii.tl.1 *= scale;
                radii.tr.0 *= scale;
                radii.tr.1 *= scale;
                radii.br.0 *= scale;
                radii.br.1 *= scale;
                radii.bl.0 *= scale;
                radii.bl.1 *= scale;
            }
        }

        (bg, borders, radii)
    }

    fn paginate_node(
        &mut self,
        node_id: NodeId,
        parent_abs_x: f32,
        mut cursor: Cursor,
        in_collapsed_table: bool,
    ) -> Cursor {
        let node = self.node(node_id);
        if !matches!(
            node.data,
            NodeData::Element(_) | NodeData::AnonymousBlock(_)
        ) {
            return cursor;
        }
        if self.is_hidden(node) {
            return cursor;
        }

        let layout = *node.final_layout();
        let abs_x = parent_abs_x + layout.location.x;
        let box_w = layout.size.width;
        let box_h = layout.size.height;

        if self.node_break_before_page(node_id) && cursor.y > 0.0 {
            cursor = Cursor {
                page: cursor.page + 1,
                y: 0.0,
            };
        }

        let is_svg = node
            .element_data()
            .is_some_and(|el| el.name.local == local_name!("svg"));

        if is_svg {
            let page_h = self.page_height(cursor.page);
            if cursor.y > 0.0 && cursor.y + box_h > page_h + 0.5 && box_h <= page_h {
                cursor = Cursor {
                    page: cursor.page + 1,
                    y: 0.0,
                };
            }
            self.ensure_page(cursor.page);
            let node = self.node(node_id);
            let (bg, borders, radii) = self.extract_box_visuals(node, false);
            if bg.is_visible() || borders.top_w > 0.0 || borders.left_w > 0.0 {
                self.fragments.push(PageFragment {
                    page_index: cursor.page,
                    rect: RectPx {
                        x: abs_x,
                        y: cursor.y,
                        w: box_w,
                        h: box_h,
                    },
                    node_id,
                    kind: FragmentKind::BoxSlice {
                        bg_color: bg,
                        borders,
                        radii,
                        draw_top: true,
                        draw_bottom: true,
                    },
                });
            }
            self.fragments.push(PageFragment {
                page_index: cursor.page,
                rect: RectPx {
                    x: abs_x,
                    y: cursor.y,
                    w: box_w,
                    h: box_h,
                },
                node_id,
                kind: FragmentKind::Svg,
            });
            return Cursor {
                page: cursor.page,
                y: cursor.y + box_h,
            };
        }

        // Check TableRoot inline without naming the private `TableContext` type
        if let Some(el) = node.element_data()
            && let SpecialElementData::TableRoot(table) = &el.special_data
        {
            let extracted = {
                let grid = table.computed_grid_info.borrow();
                grid.as_ref().map(|grid_ref| {
                    let collapsed = table.border_collapse == BorderCollapse::Collapse;
                    let gap = table.style.gap.map(|g| g.into_raw().value());
                    let border_top_info = table
                        .border_style
                        .as_deref()
                        .map(|bs| (bs.border_top_style.none_or_hidden(), bs.border_top_color.clone()));
                    ExtractedTable {
                        row_tracks: grid_ref.rows.positions.clone(),
                        col_tracks: grid_ref.columns.positions.clone(),
                        collapsed,
                        border_x: if collapsed { gap.width } else { 0.0 },
                        border_y: if collapsed { gap.height } else { 0.0 },
                        border_top_info,
                        rows: table.rows.iter().map(|r| (r.node_id, r.group)).collect(),
                        cells: table.cells.iter().map(|c| (c.row, c.node_id)).collect(),
                    }
                })
            };
            if let Some(data) = extracted {
                return self.paginate_table_inline(node_id, abs_x, cursor, data);
            }
            return cursor;
        }

        // Handle break-inside: avoid (atomic block push)
        let avoid_inside = self.node_break_inside_avoid(node_id);
        let page_h = self.page_height(cursor.page);
        let next_page_h = self.page_height(cursor.page + 1);
        if avoid_inside && cursor.y > 0.0 && cursor.y + box_h > page_h + 0.5 && box_h <= next_page_h
        {
            let from_page = cursor.page;
            cursor = Cursor {
                page: cursor.page + 1,
                y: 0.0,
            };
            self.diagnostics
                .pushed_avoid_nodes
                .push((node_id, from_page, cursor.page));
        }

        // Inline root?
        let inline_data = {
            let node = self.node(node_id);
            if node.flags.is_inline_root()
                && let Some(el) = node.element_data()
                && let Some(text_layout) = el.inline_layout_data.as_deref()
            {
                let lines: Vec<(f32, f32)> = text_layout
                    .layout
                    .lines()
                    .map(|l| {
                        let m = l.metrics();
                        (m.block_min_coord, m.block_max_coord)
                    })
                    .collect();
                let pt = layout.border.top + layout.padding.top;
                let pl = layout.border.left + layout.padding.left;
                let pb = layout.border.bottom + layout.padding.bottom;
                let text_x = abs_x + pl + text_layout.content_box_subpixel_offset.x;
                let base_text_y_rel =
                    pt + text_layout.content_box_subpixel_offset.y + text_layout.block_offset;
                Some((lines, text_x, base_text_y_rel, pb))
            } else {
                None
            }
        };
        if let Some((lines, text_x, base_text_y_rel, pb)) = inline_data {
            return self.paginate_inline_root(
                node_id,
                abs_x,
                cursor,
                &layout,
                &lines,
                text_x,
                base_text_y_rel,
                pb,
                in_collapsed_table,
            );
        }

        // Container (Block, Flex, or Grid)
        let node = self.node(node_id);
        let start_cursor = cursor;
        let paints_own_box = !node.is_inline_with_only_block_children();
        let (bg, borders, radii) = self.extract_box_visuals(node, in_collapsed_table);

        let children: Vec<NodeId> = node
            .layout_children
            .borrow()
            .as_ref()
            .map(|c| c.iter().copied().collect())
            .unwrap_or_default();

        let is_flex_or_grid = node.primary_styles().is_some_and(|s| {
            let d = s.clone_display().inside();
            matches!(d, DisplayInside::Flex | DisplayInside::Grid)
        });

        let box_frag_insert_idx = self.fragments.len();

        let end_cursor = if children.is_empty() {
            self.emit_empty_box_end(start_cursor, box_h)
        } else if is_flex_or_grid {
            self.paginate_flex_or_grid_children(abs_x, start_cursor, box_h, &children)
        } else {
            self.paginate_block_children(abs_x, start_cursor, box_h, &children, in_collapsed_table)
        };

        if paints_own_box
            && (bg.is_visible()
                || borders.top_w > 0.0
                || borders.right_w > 0.0
                || borders.bottom_w > 0.0
                || borders.left_w > 0.0)
        {
            let mut slice_frags = Vec::new();
            for p in start_cursor.page..=end_cursor.page {
                let ph = self.page_height(p);
                let y0 = if p == start_cursor.page {
                    start_cursor.y
                } else {
                    0.0
                };
                let y1 = if p == end_cursor.page {
                    end_cursor.y
                } else {
                    ph
                };
                let h = (y1 - y0).max(0.0);
                if h <= 0.0 && start_cursor.page != end_cursor.page {
                    continue;
                }
                let mut slice_radii = radii;
                if p != start_cursor.page {
                    slice_radii.tl = (0.0, 0.0);
                    slice_radii.tr = (0.0, 0.0);
                }
                if p != end_cursor.page {
                    slice_radii.bl = (0.0, 0.0);
                    slice_radii.br = (0.0, 0.0);
                }
                slice_frags.push(PageFragment {
                    page_index: p,
                    rect: RectPx {
                        x: abs_x,
                        y: y0,
                        w: box_w,
                        h,
                    },
                    node_id,
                    kind: FragmentKind::BoxSlice {
                        bg_color: bg,
                        borders: borders.clone(),
                        radii: slice_radii,
                        draw_top: p == start_cursor.page,
                        draw_bottom: p == end_cursor.page,
                    },
                });
            }
            self.fragments
                .splice(box_frag_insert_idx..box_frag_insert_idx, slice_frags);
        }

        if self.node_break_after_page(node_id) && end_cursor.y > 0.0 {
            Cursor {
                page: end_cursor.page + 1,
                y: 0.0,
            }
        } else {
            end_cursor
        }
    }

    fn emit_empty_box_end(&mut self, start: Cursor, box_h: f32) -> Cursor {
        let mut remaining = box_h;
        let mut cur = start;
        loop {
            let ph = self.page_height(cur.page);
            let avail = (ph - cur.y).max(0.0);
            if remaining <= avail + 0.5 || remaining <= 0.0 {
                return Cursor {
                    page: cur.page,
                    y: (cur.y + remaining).min(ph),
                };
            }
            remaining -= avail;
            cur = Cursor {
                page: cur.page + 1,
                y: 0.0,
            };
        }
    }

    fn paginate_block_children(
        &mut self,
        abs_x: f32,
        start_cursor: Cursor,
        parent_h: f32,
        children: &[NodeId],
        in_collapsed_table: bool,
    ) -> Cursor {
        let mut visible_children: Vec<(NodeId, f32, f32)> = Vec::new();
        for &cid in children {
            let cnode = self.node(cid);
            if !matches!(
                cnode.data,
                NodeData::Element(_) | NodeData::AnonymousBlock(_)
            ) || self.is_hidden(cnode)
            {
                continue;
            }
            let cl = cnode.final_layout();
            visible_children.push((cid, cl.location.y, cl.size.height));
        }
        visible_children.sort_by(|a, b| a.1.total_cmp(&b.1));

        if visible_children.is_empty() {
            return self.emit_empty_box_end(start_cursor, parent_h);
        }

        let mut cur = start_cursor;
        let mut prev_orig_bottom = 0.0_f32;

        for &(cid, orig_y, orig_h) in &visible_children {
            let delta = (orig_y - prev_orig_bottom).max(0.0);
            cur = self.advance_cursor_by_gap(cur, delta);
            cur = self.paginate_node(cid, abs_x, cur, in_collapsed_table);
            prev_orig_bottom = prev_orig_bottom.max(orig_y + orig_h);
        }

        let trailing = (parent_h - prev_orig_bottom).max(0.0);
        self.advance_cursor_by_gap(cur, trailing)
    }

    fn paginate_flex_or_grid_children(
        &mut self,
        abs_x: f32,
        start_cursor: Cursor,
        parent_h: f32,
        children: &[NodeId],
    ) -> Cursor {
        let mut items: Vec<(NodeId, f32, f32, f32)> = Vec::new();
        for &cid in children {
            let cnode = self.node(cid);
            if !matches!(
                cnode.data,
                NodeData::Element(_) | NodeData::AnonymousBlock(_)
            ) || self.is_hidden(cnode)
            {
                continue;
            }
            let cl = cnode.final_layout();
            items.push((cid, cl.location.x, cl.location.y, cl.size.height));
        }
        items.sort_by(|a, b| a.2.total_cmp(&b.2).then_with(|| a.1.total_cmp(&b.1)));

        if items.is_empty() {
            return self.emit_empty_box_end(start_cursor, parent_h);
        }

        let mut rows: Vec<(f32, f32, Vec<NodeId>)> = Vec::new();
        for (cid, _x, y, h) in items {
            if let Some(last_row) = rows.last_mut()
                && y < last_row.1 - 0.5
            {
                last_row.1 = last_row.1.max(y + h);
                last_row.2.push(cid);
                continue;
            }
            rows.push((y, y + h, vec![cid]));
        }

        let mut cur = start_cursor;
        let mut prev_row_bottom = 0.0_f32;

        for (row_top, row_bottom, row_items) in rows {
            let row_h = (row_bottom - row_top).max(0.0);
            let gap = (row_top - prev_row_bottom).max(0.0);
            cur = self.advance_cursor_by_gap(cur, gap);

            if row_items.len() > 1 {
                self.diagnostics.grid_flex_rows_co_aligned += 1;
            }

            let any_avoid = row_items.iter().any(|&id| self.node_break_inside_avoid(id));
            let page_h = self.page_height(cur.page);
            let next_page_h = self.page_height(cur.page + 1);
            if cur.y > 0.0
                && cur.y + row_h > page_h + 0.5
                && row_h <= next_page_h
                && (any_avoid || row_h <= 220.0)
            {
                cur = Cursor {
                    page: cur.page + 1,
                    y: 0.0,
                };
            }

            let row_start = cur;
            let mut max_end = row_start;
            for cid in row_items {
                let item_end = self.paginate_node(cid, abs_x, row_start, false);
                if item_end.page > max_end.page
                    || (item_end.page == max_end.page && item_end.y > max_end.y)
                {
                    max_end = item_end;
                }
            }
            cur = max_end;
            prev_row_bottom = row_bottom;
        }

        let trailing = (parent_h - prev_row_bottom).max(0.0);
        self.advance_cursor_by_gap(cur, trailing)
    }

    fn advance_cursor_by_gap(&mut self, cur: Cursor, gap: f32) -> Cursor {
        if gap <= 0.0 {
            return cur;
        }
        let ph = self.page_height(cur.page);
        if cur.y + gap <= ph {
            Cursor {
                page: cur.page,
                y: cur.y + gap,
            }
        } else {
            Cursor {
                page: cur.page + 1,
                y: 0.0,
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paginate_inline_root(
        &mut self,
        node_id: NodeId,
        abs_x: f32,
        mut cursor: Cursor,
        layout: &taffy::Layout,
        lines: &[(f32, f32)],
        text_x: f32,
        base_text_y_rel: f32,
        pb: f32,
        in_collapsed_table: bool,
    ) -> Cursor {
        let (bg, borders, radii) = {
            let node = self.node(node_id);
            self.extract_box_visuals(node, in_collapsed_table)
        };
        let box_w = layout.size.width;
        let box_h = layout.size.height;

        if lines.is_empty() {
            let end = self.emit_empty_box_end(cursor, box_h);
            if bg.is_visible() || borders.top_w > 0.0 || borders.left_w > 0.0 {
                self.fragments.push(PageFragment {
                    page_index: cursor.page,
                    rect: RectPx {
                        x: abs_x,
                        y: cursor.y,
                        w: box_w,
                        h: box_h,
                    },
                    node_id,
                    kind: FragmentKind::BoxSlice {
                        bg_color: bg,
                        borders,
                        radii,
                        draw_top: true,
                        draw_bottom: true,
                    },
                });
            }
            return end;
        }

        let ph = self.page_height(cursor.page);
        if cursor.y + box_h <= ph + 0.5 {
            self.ensure_page(cursor.page);
            if bg.is_visible() || borders.top_w > 0.0 || borders.left_w > 0.0 {
                self.fragments.push(PageFragment {
                    page_index: cursor.page,
                    rect: RectPx {
                        x: abs_x,
                        y: cursor.y,
                        w: box_w,
                        h: box_h,
                    },
                    node_id,
                    kind: FragmentKind::BoxSlice {
                        bg_color: bg,
                        borders,
                        radii,
                        draw_top: true,
                        draw_bottom: true,
                    },
                });
            }
            self.fragments.push(PageFragment {
                page_index: cursor.page,
                rect: RectPx {
                    x: abs_x,
                    y: cursor.y,
                    w: box_w,
                    h: box_h,
                },
                node_id,
                kind: FragmentKind::InlineLines {
                    line_range: 0..lines.len(),
                    text_origin_x: text_x,
                    text_origin_y: cursor.y + base_text_y_rel,
                },
            });
            return Cursor {
                page: cursor.page,
                y: cursor.y + box_h,
            };
        }

        let total_lines = lines.len();
        let mut line_idx = 0;
        let mut first_slice = true;
        let mut per_page_counts = Vec::new();
        let mut end_cursor = cursor;

        while line_idx < total_lines {
            let ph = self.page_height(cursor.page);
            let top_pad_offset = if first_slice { base_text_y_rel } else { 0.0 };
            let origin_min_coord = if first_slice { 0.0 } else { lines[line_idx].0 };

            let mut end_line = line_idx;
            while end_line < total_lines {
                let line_bottom_on_page =
                    cursor.y + top_pad_offset + (lines[end_line].1 - origin_min_coord);
                if line_bottom_on_page <= ph + 0.5 {
                    end_line += 1;
                } else {
                    break;
                }
            }

            if end_line == line_idx {
                if cursor.y > 0.0 {
                    cursor = Cursor {
                        page: cursor.page + 1,
                        y: 0.0,
                    };
                    continue;
                } else {
                    end_line = line_idx + 1;
                }
            }

            let is_last_slice = end_line == total_lines;
            let content_bottom_rel = top_pad_offset + (lines[end_line - 1].1 - origin_min_coord);
            let slice_h = if is_last_slice {
                (content_bottom_rel + pb).max(0.0)
            } else {
                content_bottom_rel.max(0.0)
            };

            let mut slice_radii = radii;
            if !first_slice {
                slice_radii.tl = (0.0, 0.0);
                slice_radii.tr = (0.0, 0.0);
            }
            if !is_last_slice {
                slice_radii.bl = (0.0, 0.0);
                slice_radii.br = (0.0, 0.0);
            }

            self.ensure_page(cursor.page);
            if bg.is_visible() || borders.top_w > 0.0 || borders.left_w > 0.0 {
                self.fragments.push(PageFragment {
                    page_index: cursor.page,
                    rect: RectPx {
                        x: abs_x,
                        y: cursor.y,
                        w: box_w,
                        h: slice_h,
                    },
                    node_id,
                    kind: FragmentKind::BoxSlice {
                        bg_color: bg,
                        borders: borders.clone(),
                        radii: slice_radii,
                        draw_top: first_slice,
                        draw_bottom: is_last_slice,
                    },
                });
            }

            self.fragments.push(PageFragment {
                page_index: cursor.page,
                rect: RectPx {
                    x: abs_x,
                    y: cursor.y,
                    w: box_w,
                    h: slice_h,
                },
                node_id,
                kind: FragmentKind::InlineLines {
                    line_range: line_idx..end_line,
                    text_origin_x: text_x,
                    text_origin_y: cursor.y + top_pad_offset - origin_min_coord,
                },
            });

            per_page_counts.push(end_line - line_idx);
            end_cursor = Cursor {
                page: cursor.page,
                y: cursor.y + slice_h,
            };
            line_idx = end_line;
            first_slice = false;
            if !is_last_slice {
                cursor = Cursor {
                    page: cursor.page + 1,
                    y: 0.0,
                };
            }
        }

        if per_page_counts.len() > 1 {
            self.diagnostics
                .split_inline_nodes
                .push((node_id, total_lines, per_page_counts));
        }

        end_cursor
    }
}

impl<'a> Paginator<'a> {
    fn paginate_table_inline(
        &mut self,
        table_id: NodeId,
        table_abs_x: f32,
        mut cursor: Cursor,
        data: ExtractedTable,
    ) -> Cursor {
        let row_tracks = &data.row_tracks;
        let col_tracks = &data.col_tracks;
        if row_tracks.is_empty() || col_tracks.is_empty() {
            return cursor;
        }

        let collapsed = data.collapsed;
        let border_x = data.border_x;
        let border_y = data.border_y;

        let (table_w, table_bg, table_borders, table_radii, collapse_border_color, outer_hidden_flags) = {
            let table_node = self.node(table_id);
            let table_w = table_node.final_layout().size.width;
            let (table_bg, table_borders, table_radii) = self.extract_box_visuals(table_node, false);
            let table_styles = table_node.primary_styles();
            let collapse_border_color = if collapsed {
                if let (Some((bs_hidden, bs_color)), Some(ts)) =
                    (&data.border_top_info, table_styles.as_ref())
                {
                    if *bs_hidden {
                        SrgbColor::TRANSPARENT
                    } else {
                        absolute_to_srgb(bs_color.resolve_to_absolute(&ts.clone_color()))
                    }
                } else {
                    SrgbColor::TRANSPARENT
                }
            } else {
                SrgbColor::TRANSPARENT
            };
            let outer_hidden_flags = table_styles.as_ref().map(|s| {
                let b = s.get_border();
                (
                    b.border_top_style == BorderStyle::Hidden,
                    b.border_bottom_style == BorderStyle::Hidden,
                    b.border_left_style == BorderStyle::Hidden,
                    b.border_right_style == BorderStyle::Hidden,
                )
            });
            (
                table_w,
                table_bg,
                table_borders,
                table_radii,
                collapse_border_color,
                outer_hidden_flags,
            )
        };

        let left_edge = table_abs_x + col_tracks[0].start - border_x;
        let right_edge = table_abs_x + col_tracks[col_tracks.len() - 1].end + border_x;

        let mut header_rows = Vec::new();
        let mut body_rows = Vec::new();
        let mut footer_rows = Vec::new();
        for (idx, (row_id, group_id)) in data.rows.iter().enumerate() {
            let _ = row_id;
            let group_display = group_id
                .and_then(|gid| self.doc.get_node(gid))
                .and_then(|n| n.primary_styles())
                .map(|s| s.clone_display().inside());
            match group_display {
                Some(DisplayInside::TableHeaderGroup) => header_rows.push(idx),
                Some(DisplayInside::TableFooterGroup) => footer_rows.push(idx),
                _ => body_rows.push(idx),
            }
        }
        let mut flow_rows = body_rows;
        flow_rows.extend(footer_rows);

        let mut cells_by_row: Vec<Vec<NodeId>> = vec![Vec::new(); data.rows.len()];
        for (row_idx, cell_id) in &data.cells {
            if let Some(list) = cells_by_row.get_mut(*row_idx as usize) {
                list.push(*cell_id);
            }
        }
        for row_cells in &mut cells_by_row {
            row_cells.sort_by(|&a, &b| {
                let ax = self.node(a).final_layout().location.x;
                let bx = self.node(b).final_layout().location.x;
                ax.total_cmp(&bx)
            });
        }

        let row_track_h = |r_idx: usize| -> f32 {
            let t = row_tracks[r_idx];
            (t.end - t.start).max(0.0)
        };

        let thead_h: f32 = if header_rows.is_empty() {
            0.0
        } else {
            header_rows.iter().map(|&r| row_track_h(r) + border_y).sum()
        };
        let first_body_h: f32 = flow_rows
            .first()
            .map(|&r| row_track_h(r) + border_y)
            .unwrap_or(0.0);

        let ph = self.page_height(cursor.page);
        let next_ph = self.page_height(cursor.page + 1);
        let min_start_h = border_y + thead_h + first_body_h;
        if cursor.y > 0.0 && cursor.y + min_start_h > ph + 0.5 && min_start_h <= next_ph {
            let from_page = cursor.page;
            cursor = Cursor {
                page: cursor.page + 1,
                y: 0.0,
            };
            self.diagnostics
                .orphan_header_pushes
                .push((table_id, from_page, cursor.page));
        }

        let bg_for_node = |nid: NodeId| -> Option<SrgbColor> {
            let n = self.doc.get_node(nid)?;
            let s = n.primary_styles()?;
            let c = absolute_to_srgb(
                s.get_background()
                    .background_color
                    .resolve_to_absolute(&s.clone_color()),
            );
            c.is_visible().then_some(c)
        };

        let row_bg = |r_idx: usize| -> Option<SrgbColor> {
            let (row_id, group_id) = data.rows[r_idx];
            bg_for_node(row_id).or_else(|| group_id.and_then(bg_for_node))
        };

        let mut slice_start_y = cursor.y;
        let mut slice_start_frag_idx = self.fragments.len();
        let mut slice_y_lines: Vec<f32> = Vec::new();
        let mut slice_v_lines: Vec<(f32, f32, f32)> = Vec::new();
        let mut first_table_page = true;

        let (ht, hb, hl, hr_hidden) = outer_hidden_flags.unwrap_or((false, false, false, false));

        if collapsed {
            slice_y_lines.push(cursor.y);
            cursor.y += border_y;
        }

        let emit_row = |this: &mut Self,
                        r_idx: usize,
                        cur: Cursor,
                        v_lines: &mut Vec<(f32, f32, f32)>|
         -> Cursor {
            let rh = row_track_h(r_idx);
            let track = row_tracks[r_idx];
            let r_bg = row_bg(r_idx);
            let before_y = if collapsed { (border_y / 2.0).ceil() } else { 0.0 };
            let after_y = if collapsed { border_y - before_y } else { 0.0 };
            let before_x = if collapsed { (border_x / 2.0).ceil() } else { 0.0 };
            let after_x = if collapsed { border_x - before_x } else { 0.0 };

            if collapsed && !cells_by_row[r_idx].is_empty() {
                if !hl {
                    v_lines.push((left_edge, cur.y, cur.y + rh));
                }
                let row_cells = &cells_by_row[r_idx];
                for (ci, &cell_id) in row_cells.iter().enumerate() {
                    let cl = this.node(cell_id).final_layout();
                    let is_last_cell = ci + 1 == row_cells.len();
                    if is_last_cell && hr_hidden {
                        continue;
                    }
                    let vx = table_abs_x + cl.location.x + cl.size.width;
                    v_lines.push((vx, cur.y, cur.y + rh));
                }
            }

            for &cell_id in &cells_by_row[r_idx] {
                let (
                    cl,
                    cell_abs_x,
                    cell_y,
                    fill_bg,
                    cell_borders,
                    cell_radii,
                    inline_info,
                    cell_children,
                ) = {
                    let cell_node = this.node(cell_id);
                    let cl = *cell_node.final_layout();
                    let cell_abs_x = table_abs_x + cl.location.x;
                    let cell_y_offset = cl.location.y - track.start;
                    let cell_y = cur.y + cell_y_offset;

                    let (cell_bg, cell_borders, cell_radii) =
                        this.extract_box_visuals(cell_node, collapsed);
                    let fill_bg = if cell_bg.is_visible() {
                        cell_bg
                    } else {
                        r_bg.unwrap_or(SrgbColor::TRANSPARENT)
                    };

                    let inline_info = if cell_node.flags.is_inline_root()
                        && let Some(el) = cell_node.element_data()
                        && let Some(text_layout) = el.inline_layout_data.as_deref()
                    {
                        let pt = cl.border.top + cl.padding.top;
                        let pl = cl.border.left + cl.padding.left;
                        let text_x = cell_abs_x + pl + text_layout.content_box_subpixel_offset.x;
                        let text_y = cell_y
                            + pt
                            + text_layout.content_box_subpixel_offset.y
                            + text_layout.block_offset;
                        Some((text_layout.layout.len(), text_x, text_y))
                    } else {
                        None
                    };
                    let cell_children: Vec<NodeId> = if inline_info.is_none() {
                        cell_node
                            .layout_children
                            .borrow()
                            .as_ref()
                            .map(|c| c.iter().copied().collect())
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    (
                        cl,
                        cell_abs_x,
                        cell_y,
                        fill_bg,
                        cell_borders,
                        cell_radii,
                        inline_info,
                        cell_children,
                    )
                };

                if fill_bg.is_visible()
                    || (!collapsed && (cell_borders.top_w > 0.0 || cell_borders.left_w > 0.0))
                {
                    let rect = if collapsed {
                        RectPx {
                            x: cell_abs_x - before_x,
                            y: cell_y - before_y,
                            w: cl.size.width + before_x + after_x,
                            h: cl.size.height + before_y + after_y,
                        }
                    } else {
                        RectPx {
                            x: cell_abs_x,
                            y: cell_y,
                            w: cl.size.width,
                            h: cl.size.height,
                        }
                    };
                    this.fragments.push(PageFragment {
                        page_index: cur.page,
                        rect,
                        node_id: cell_id,
                        kind: FragmentKind::BoxSlice {
                            bg_color: fill_bg,
                            borders: cell_borders,
                            radii: cell_radii,
                            draw_top: true,
                            draw_bottom: true,
                        },
                    });
                }

                if let Some((line_count, text_x, text_y)) = inline_info {
                    this.fragments.push(PageFragment {
                        page_index: cur.page,
                        rect: RectPx {
                            x: cell_abs_x,
                            y: cell_y,
                            w: cl.size.width,
                            h: cl.size.height,
                        },
                        node_id: cell_id,
                        kind: FragmentKind::InlineLines {
                            line_range: 0..line_count,
                            text_origin_x: text_x,
                            text_origin_y: text_y,
                        },
                    });
                } else {
                    this.paginate_block_children(
                        cell_abs_x,
                        Cursor {
                            page: cur.page,
                            y: cell_y,
                        },
                        cl.size.height,
                        &cell_children,
                        collapsed,
                    );
                }
            }

            Cursor {
                page: cur.page,
                y: cur.y + rh + border_y,
            }
        };

        let flush_table_slice = |this: &mut Self,
                                 page_idx: usize,
                                 frag_insert_idx: usize,
                                 y_start: f32,
                                 y_end: f32,
                                 y_lines: &[f32],
                                 v_lines: &[(f32, f32, f32)],
                                 is_first: bool,
                                 is_last: bool| {
            let h = (y_end - y_start).max(0.0);
            if h <= 0.0 {
                return;
            }
            this.ensure_page(page_idx);
            let rect = RectPx {
                x: table_abs_x,
                y: y_start,
                w: table_w,
                h,
            };
            if table_bg.is_visible() || (!collapsed && table_borders.top_w > 0.0) {
                this.fragments.insert(
                    frag_insert_idx,
                    PageFragment {
                        page_index: page_idx,
                        rect,
                        node_id: table_id,
                        kind: FragmentKind::BoxSlice {
                            bg_color: table_bg,
                            borders: table_borders.clone(),
                            radii: table_radii,
                            draw_top: is_first,
                            draw_bottom: is_last,
                        },
                    },
                );
            }
            if collapsed && collapse_border_color.is_visible() && y_lines.len() >= 2 {
                let mut h_lines = Vec::with_capacity(y_lines.len());
                for (idx, &y) in y_lines.iter().enumerate() {
                    if idx == 0 && ht {
                        continue;
                    }
                    if idx + 1 == y_lines.len() && hb {
                        continue;
                    }
                    h_lines.push((y, left_edge, right_edge));
                }
                this.fragments.push(PageFragment {
                    page_index: page_idx,
                    rect,
                    node_id: table_id,
                    kind: FragmentKind::CollapsedTableBorders(CollapsedTableGrid {
                        h_lines,
                        v_lines: v_lines.to_vec(),
                        border_x,
                        border_y,
                        color: collapse_border_color,
                    }),
                });
            }
        };

        for &hr in &header_rows {
            cursor = emit_row(self, hr, cursor, &mut slice_v_lines);
            if collapsed {
                slice_y_lines.push(cursor.y - border_y);
            }
        }

        let mut body_rows_on_page = 0usize;
        for &br in &flow_rows {
            let needed = row_track_h(br) + border_y;
            let cur_ph = self.page_height(cursor.page);
            if cursor.y + needed > cur_ph + 0.5 && body_rows_on_page > 0 {
                flush_table_slice(
                    self,
                    cursor.page,
                    slice_start_frag_idx,
                    slice_start_y,
                    cursor.y,
                    &slice_y_lines,
                    &slice_v_lines,
                    first_table_page,
                    false,
                );
                first_table_page = false;

                cursor = Cursor {
                    page: cursor.page + 1,
                    y: 0.0,
                };
                self.ensure_page(cursor.page);
                slice_start_y = 0.0;
                slice_start_frag_idx = self.fragments.len();
                slice_y_lines.clear();
                slice_v_lines.clear();
                if collapsed {
                    slice_y_lines.push(0.0);
                    cursor.y += border_y;
                }
                if !header_rows.is_empty() {
                    self.diagnostics.repeated_thead_pages.push(cursor.page);
                    for &hr in &header_rows {
                        cursor = emit_row(self, hr, cursor, &mut slice_v_lines);
                        if collapsed {
                            slice_y_lines.push(cursor.y - border_y);
                        }
                    }
                }
                body_rows_on_page = 0;
            }

            cursor = emit_row(self, br, cursor, &mut slice_v_lines);
            if collapsed {
                slice_y_lines.push(cursor.y - border_y);
            }
            body_rows_on_page += 1;
        }

        flush_table_slice(
            self,
            cursor.page,
            slice_start_frag_idx,
            slice_start_y,
            cursor.y,
            &slice_y_lines,
            &slice_v_lines,
            first_table_page,
            true,
        );

        cursor
    }
}

struct ExtractedTable {
    row_tracks: Vec<taffy::Line<f32>>,
    col_tracks: Vec<taffy::Line<f32>>,
    collapsed: bool,
    border_x: f32,
    border_y: f32,
    border_top_info: Option<(bool, style::values::computed::Color)>,
    rows: Vec<(NodeId, Option<NodeId>)>,
    cells: Vec<(u16, NodeId)>,
}

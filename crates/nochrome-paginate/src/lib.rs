//! Two-stage CSS Paged Media & fragmentation planner over [`nochrome_ir::LayoutDocument`].
//!
//! This crate has zero dependencies on `blitz-dom`, `stylo`, `taffy`, or `krilla`,
//! enabling fast unit and property-based pagination testing on pure IR values.

use std::cmp::Ordering;

use nochrome_ir::{
    BorderEdges, BreakMode, CollapsedTableGrid, ColorRgba, CornerRadii, FragmentKind, IrNodeId,
    LayoutDocument, LayoutNode, LayoutNodeKind, NodeVisualEffects, PageFragment, PageSpec,
    PaginatedDocument, PaginationDiagnostics, RectPx, TableCellContent, TableLayoutIr,
    TableRowGroupKind,
};
use thiserror::Error;

/// Options controlling pagination safety limits and viewport scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaginationOptions {
    /// Upper bound on generated pages to prevent runaway layouts. Default: `10_000`.
    pub max_pages: u32,
    /// Content scale factor matching the layout viewport inverse scale. Default: `1.0`.
    pub scale: f32,
}

impl Default for PaginationOptions {
    fn default() -> Self {
        Self {
            max_pages: 10_000,
            scale: 1.0,
        }
    }
}

/// Errors returned by [`paginate`].
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PaginationError {
    #[error("pagination exceeded max_pages limit ({max_pages})")]
    MaxPagesExceeded { max_pages: u32 },
    #[error("invalid layout IR: {reason}")]
    InvalidLayout { reason: String },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Cursor {
    page: usize,
    y: f32,
}

impl Cursor {
    fn max_of(self, other: Self) -> Self {
        match self.page.cmp(&other.page) {
            Ordering::Greater => self,
            Ordering::Less => other,
            Ordering::Equal => {
                if self.y >= other.y {
                    self
                } else {
                    other
                }
            }
        }
    }
}

/// Paginate a laid-out [`LayoutDocument`] into page-scoped fragments.
pub fn paginate(
    mut doc: LayoutDocument,
    options: &PaginationOptions,
) -> Result<PaginatedDocument, PaginationError> {
    if options.max_pages == 0 {
        return Err(PaginationError::MaxPagesExceeded {
            max_pages: options.max_pages,
        });
    }

    let nodes = std::mem::take(&mut doc.nodes);
    let inline_layouts = std::mem::take(&mut doc.inline_layouts);
    let svg_sources = std::mem::take(&mut doc.svg_sources);
    let page_rules = std::mem::take(&mut doc.page_rules);
    let metadata = std::mem::take(&mut doc.metadata);
    let margin_font_fallback = doc.margin_font_fallback.take();

    let scale = if options.scale.is_finite() && options.scale > 0.0 {
        options.scale
    } else {
        1.0
    };

    let mut ctx = Paginator {
        nodes: &nodes,
        inline_layouts: &inline_layouts,
        page_rules: &page_rules,
        max_pages: options.max_pages,
        scale,
        pages: Vec::new(),
        fragments: Vec::new(),
        diagnostics: PaginationDiagnostics::default(),
    };
    ctx.ensure_page(0)?;

    if let Some(root_id) = doc.root {
        let _end = ctx.paginate_node(root_id, 0.0, Cursor { page: 0, y: 0.0 }, false)?;
    }

    let Paginator {
        pages,
        fragments,
        diagnostics,
        ..
    } = ctx;

    Ok(PaginatedDocument {
        pages,
        fragments,
        margin_boxes: page_rules.margin_boxes,
        first_page_margin_boxes: page_rules.first_page_margin_boxes,
        inline_layouts,
        svg_sources,
        metadata,
        margin_font_fallback,
        diagnostics,
    })
}

struct Paginator<'a> {
    nodes: &'a [LayoutNode],
    inline_layouts: &'a [nochrome_ir::InlineLayoutIr],
    page_rules: &'a nochrome_ir::PageRuleSet,
    max_pages: u32,
    scale: f32,
    pages: Vec<PageSpec>,
    fragments: Vec<PageFragment>,
    diagnostics: PaginationDiagnostics,
}

impl<'a> Paginator<'a> {
    fn node(&self, id: IrNodeId) -> Result<&'a LayoutNode, PaginationError> {
        self.nodes
            .get(id.0)
            .ok_or_else(|| PaginationError::InvalidLayout {
                reason: format!("node id {} out of bounds ({})", id.0, self.nodes.len()),
            })
    }

    fn ensure_page(&mut self, page_index: usize) -> Result<(), PaginationError> {
        if page_index >= self.max_pages as usize {
            return Err(PaginationError::MaxPagesExceeded {
                max_pages: self.max_pages,
            });
        }
        while self.pages.len() <= page_index {
            let idx = self.pages.len();
            let spec = self.page_rules.spec_for_page(idx);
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
        Ok(())
    }

    /// Read-only page content height lookup; never eagerly allocates trailing pages.
    fn page_height(&self, page_index: usize) -> f32 {
        self.page_rules
            .spec_for_page(page_index)
            .content_height_px()
            / self.scale
    }

    fn paginate_node(
        &mut self,
        node_id: IrNodeId,
        parent_abs_x: f32,
        mut cursor: Cursor,
        in_collapsed_table: bool,
    ) -> Result<Cursor, PaginationError> {
        let node = self.node(node_id)?;
        if node.break_hints.break_before == Some(BreakMode::Page) && cursor.y > 0.0 {
            cursor = Cursor {
                page: cursor.page + 1,
                y: 0.0,
            };
        }

        let end_cursor =
            self.paginate_node_inner(node, parent_abs_x, cursor, in_collapsed_table)?;

        if node.break_hints.break_after == Some(BreakMode::Page) && end_cursor.y > 0.0 {
            Ok(Cursor {
                page: end_cursor.page + 1,
                y: 0.0,
            })
        } else {
            Ok(end_cursor)
        }
    }

    fn paginate_node_inner(
        &mut self,
        node: &'a LayoutNode,
        parent_abs_x: f32,
        mut cursor: Cursor,
        in_collapsed_table: bool,
    ) -> Result<Cursor, PaginationError> {
        let abs_x = parent_abs_x + node.location_x;
        let box_w = node.width;
        let box_h = node.height;

        match &node.kind {
            LayoutNodeKind::Svg { svg_id } => {
                let page_h = self.page_height(cursor.page);
                let next_page_h = self.page_height(cursor.page + 1);
                if cursor.y > 0.0 && cursor.y + box_h > page_h + 0.5 && box_h <= next_page_h {
                    cursor = Cursor {
                        page: cursor.page + 1,
                        y: 0.0,
                    };
                }
                self.ensure_page(cursor.page)?;
                let frag_start = self.fragments.len();
                let rect = RectPx {
                    x: abs_x,
                    y: cursor.y,
                    w: box_w,
                    h: box_h,
                };
                if node.bg_color.is_visible()
                    || node.borders.any_visible()
                    || node.effects.has_box_paint()
                {
                    self.fragments.push(PageFragment {
                        page_index: cursor.page,
                        rect,
                        node_id: node.id,
                        kind: FragmentKind::BoxSlice {
                            bg_color: node.bg_color,
                            borders: node.borders,
                            radii: node.radii,
                            gradients: node.effects.gradients.clone(),
                            box_shadows: node.effects.box_shadows.clone(),
                            draw_top: true,
                            draw_bottom: true,
                        },
                    });
                }
                self.fragments.push(PageFragment {
                    page_index: cursor.page,
                    rect,
                    node_id: node.id,
                    kind: FragmentKind::Svg { svg_id: *svg_id },
                });
                let end_cursor = Cursor {
                    page: cursor.page,
                    y: cursor.y + box_h,
                };
                self.wrap_node_page_layers(
                    node.id,
                    abs_x,
                    box_w,
                    node.borders,
                    node.radii,
                    &node.effects,
                    cursor,
                    end_cursor,
                    frag_start,
                );
                Ok(end_cursor)
            }
            LayoutNodeKind::Table(table) => {
                let frag_start = self.fragments.len();
                let (actual_start, end_cursor) = self.paginate_table(node, abs_x, cursor, table)?;
                let eff_borders = if table.collapsed {
                    BorderEdges::ZERO
                } else {
                    node.borders
                };
                self.wrap_node_page_layers(
                    node.id,
                    abs_x,
                    box_w,
                    eff_borders,
                    node.radii,
                    &node.effects,
                    actual_start,
                    end_cursor,
                    frag_start,
                );
                Ok(end_cursor)
            }
            LayoutNodeKind::InlineRoot { inline_id } => {
                cursor = self.maybe_push_avoid(node, cursor);
                let frag_start = self.fragments.len();
                let end_cursor =
                    self.paginate_inline_root(node, abs_x, cursor, *inline_id, in_collapsed_table)?;
                let eff_borders = if in_collapsed_table {
                    BorderEdges::ZERO
                } else {
                    node.borders
                };
                self.wrap_node_page_layers(
                    node.id,
                    abs_x,
                    box_w,
                    eff_borders,
                    node.radii,
                    &node.effects,
                    cursor,
                    end_cursor,
                    frag_start,
                );
                Ok(end_cursor)
            }
            LayoutNodeKind::Block {
                children,
                paints_own_box,
            } => {
                cursor = self.maybe_push_avoid(node, cursor);
                let start_cursor = cursor;
                let box_frag_insert_idx = self.fragments.len();
                let end_cursor = if children.is_empty() {
                    self.emit_empty_box_end(start_cursor, box_h)?
                } else {
                    self.paginate_block_children(
                        abs_x,
                        start_cursor,
                        box_h,
                        children,
                        in_collapsed_table,
                    )?
                };
                self.emit_container_box_slices(
                    node,
                    abs_x,
                    *paints_own_box,
                    in_collapsed_table,
                    start_cursor,
                    end_cursor,
                    box_frag_insert_idx,
                )?;
                let eff_borders = if in_collapsed_table {
                    BorderEdges::ZERO
                } else {
                    node.borders
                };
                self.wrap_node_page_layers(
                    node.id,
                    abs_x,
                    box_w,
                    eff_borders,
                    node.radii,
                    &node.effects,
                    start_cursor,
                    end_cursor,
                    box_frag_insert_idx,
                );
                Ok(end_cursor)
            }
            LayoutNodeKind::FlexOrGrid {
                children,
                paints_own_box,
            } => {
                cursor = self.maybe_push_avoid(node, cursor);
                let start_cursor = cursor;
                let box_frag_insert_idx = self.fragments.len();
                let end_cursor = if children.is_empty() {
                    self.emit_empty_box_end(start_cursor, box_h)?
                } else {
                    self.paginate_flex_or_grid_children(abs_x, start_cursor, box_h, children)?
                };
                self.emit_container_box_slices(
                    node,
                    abs_x,
                    *paints_own_box,
                    in_collapsed_table,
                    start_cursor,
                    end_cursor,
                    box_frag_insert_idx,
                )?;
                let eff_borders = if in_collapsed_table {
                    BorderEdges::ZERO
                } else {
                    node.borders
                };
                self.wrap_node_page_layers(
                    node.id,
                    abs_x,
                    box_w,
                    eff_borders,
                    node.radii,
                    &node.effects,
                    start_cursor,
                    end_cursor,
                    box_frag_insert_idx,
                );
                Ok(end_cursor)
            }
        }
    }

    fn maybe_push_avoid(&mut self, node: &LayoutNode, cursor: Cursor) -> Cursor {
        if node.break_hints.break_inside != Some(BreakMode::Avoid) || cursor.y <= 0.0 {
            return cursor;
        }
        let page_h = self.page_height(cursor.page);
        let next_page_h = self.page_height(cursor.page + 1);
        if cursor.y + node.height > page_h + 0.5 && node.height <= next_page_h {
            let next = Cursor {
                page: cursor.page + 1,
                y: 0.0,
            };
            self.diagnostics
                .pushed_avoid_nodes
                .push((node.id, cursor.page, next.page));
            next
        } else {
            cursor
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_container_box_slices(
        &mut self,
        node: &LayoutNode,
        abs_x: f32,
        paints_own_box: bool,
        in_collapsed_table: bool,
        start_cursor: Cursor,
        end_cursor: Cursor,
        insert_idx: usize,
    ) -> Result<(), PaginationError> {
        let borders = if in_collapsed_table {
            BorderEdges::ZERO
        } else {
            node.borders
        };
        if !paints_own_box
            || (!node.bg_color.is_visible()
                && !borders.any_visible()
                && !node.effects.has_box_paint())
        {
            return Ok(());
        }

        let mut slices = Vec::new();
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
            self.ensure_page(p)?;
            let mut slice_radii = node.radii;
            if p != start_cursor.page {
                slice_radii.tl = (0.0, 0.0);
                slice_radii.tr = (0.0, 0.0);
            }
            if p != end_cursor.page {
                slice_radii.bl = (0.0, 0.0);
                slice_radii.br = (0.0, 0.0);
            }
            slices.push(PageFragment {
                page_index: p,
                rect: RectPx {
                    x: abs_x,
                    y: y0,
                    w: node.width,
                    h,
                },
                node_id: node.id,
                kind: FragmentKind::BoxSlice {
                    bg_color: node.bg_color,
                    borders,
                    radii: slice_radii,
                    gradients: node.effects.gradients.clone(),
                    box_shadows: node.effects.box_shadows.clone(),
                    draw_top: p == start_cursor.page,
                    draw_bottom: p == end_cursor.page,
                },
            });
        }
        self.fragments.splice(insert_idx..insert_idx, slices);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn wrap_node_page_layers(
        &mut self,
        node_id: IrNodeId,
        abs_x: f32,
        box_w: f32,
        borders: BorderEdges,
        radii: CornerRadii,
        effects: &NodeVisualEffects,
        start_cursor: Cursor,
        end_cursor: Cursor,
        frag_start: usize,
    ) {
        let has_opacity = effects.opacity < 1.0 - 1e-4;
        let has_transform = effects.transform.is_some();
        let has_clip = effects.clips_overflow;
        if !has_opacity && !has_transform && !has_clip {
            return;
        }
        if frag_start >= self.fragments.len() {
            return;
        }

        for page in start_cursor.page..=end_cursor.page {
            let ph = self.page_height(page);
            let y0 = if page == start_cursor.page {
                start_cursor.y
            } else {
                0.0
            };
            let y1 = if page == end_cursor.page {
                end_cursor.y
            } else {
                ph
            };
            let slice_rect = RectPx {
                x: abs_x,
                y: y0,
                w: box_w,
                h: (y1 - y0).max(0.0),
            };
            let mut slice_radii = radii;
            if page != start_cursor.page {
                slice_radii.tl = (0.0, 0.0);
                slice_radii.tr = (0.0, 0.0);
            }
            if page != end_cursor.page {
                slice_radii.bl = (0.0, 0.0);
                slice_radii.br = (0.0, 0.0);
            }

            if has_clip {
                let first_interior_idx = self.fragments[frag_start..]
                    .iter()
                    .position(|f| {
                        f.page_index == page
                            && !(f.node_id == node_id
                                && matches!(f.kind, FragmentKind::BoxSlice { .. }))
                    })
                    .map(|rel| frag_start + rel);
                let last_page_idx = self.fragments[frag_start..]
                    .iter()
                    .rposition(|f| f.page_index == page)
                    .map(|rel| frag_start + rel);
                if let (Some(first_i), Some(last_i)) = (first_interior_idx, last_page_idx)
                    && first_i <= last_i
                {
                    let bt = if page == start_cursor.page {
                        borders.top_w
                    } else {
                        0.0
                    };
                    let bb = if page == end_cursor.page {
                        borders.bottom_w
                    } else {
                        0.0
                    };
                    let clip_rect = RectPx {
                        x: slice_rect.x + borders.left_w,
                        y: slice_rect.y + bt,
                        w: (slice_rect.w - borders.left_w - borders.right_w).max(0.0),
                        h: (slice_rect.h - bt - bb).max(0.0),
                    };
                    let inner_radii =
                        inset_corner_radii(slice_radii, borders.left_w, bt, borders.right_w, bb);
                    self.fragments.insert(
                        last_i + 1,
                        PageFragment {
                            page_index: page,
                            rect: clip_rect,
                            node_id,
                            kind: FragmentKind::PopLayer,
                        },
                    );
                    self.fragments.insert(
                        first_i,
                        PageFragment {
                            page_index: page,
                            rect: clip_rect,
                            node_id,
                            kind: FragmentKind::PushClip { radii: inner_radii },
                        },
                    );
                }
            }

            if let Some(tr) = effects.transform {
                let first_page_idx = self.fragments[frag_start..]
                    .iter()
                    .position(|f| f.page_index == page)
                    .map(|rel| frag_start + rel);
                let last_page_idx = self.fragments[frag_start..]
                    .iter()
                    .rposition(|f| f.page_index == page)
                    .map(|rel| frag_start + rel);
                if let (Some(first_i), Some(last_i)) = (first_page_idx, last_page_idx) {
                    let page_matrix = tr
                        .matrix
                        .around_origin(slice_rect.x + tr.origin_x, slice_rect.y + tr.origin_y);
                    self.fragments.insert(
                        last_i + 1,
                        PageFragment {
                            page_index: page,
                            rect: slice_rect,
                            node_id,
                            kind: FragmentKind::PopLayer,
                        },
                    );
                    self.fragments.insert(
                        first_i,
                        PageFragment {
                            page_index: page,
                            rect: slice_rect,
                            node_id,
                            kind: FragmentKind::PushTransform {
                                matrix: page_matrix,
                            },
                        },
                    );
                }
            }

            if has_opacity {
                let first_page_idx = self.fragments[frag_start..]
                    .iter()
                    .position(|f| f.page_index == page)
                    .map(|rel| frag_start + rel);
                let last_page_idx = self.fragments[frag_start..]
                    .iter()
                    .rposition(|f| f.page_index == page)
                    .map(|rel| frag_start + rel);
                if let (Some(first_i), Some(last_i)) = (first_page_idx, last_page_idx) {
                    self.fragments.insert(
                        last_i + 1,
                        PageFragment {
                            page_index: page,
                            rect: slice_rect,
                            node_id,
                            kind: FragmentKind::PopLayer,
                        },
                    );
                    self.fragments.insert(
                        first_i,
                        PageFragment {
                            page_index: page,
                            rect: slice_rect,
                            node_id,
                            kind: FragmentKind::PushOpacity {
                                opacity: effects.opacity,
                            },
                        },
                    );
                }
            }
        }
    }

    fn emit_empty_box_end(&mut self, start: Cursor, box_h: f32) -> Result<Cursor, PaginationError> {
        let mut remaining = box_h.max(0.0);
        let mut cur = start;
        loop {
            self.ensure_page(cur.page)?;
            let ph = self.page_height(cur.page);
            let avail = (ph - cur.y).max(0.0);
            if remaining <= avail + 0.5 || remaining <= 0.0 {
                return Ok(Cursor {
                    page: cur.page,
                    y: (cur.y + remaining).min(ph),
                });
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
        children: &[IrNodeId],
        in_collapsed_table: bool,
    ) -> Result<Cursor, PaginationError> {
        let mut ordered: Vec<(IrNodeId, f32, f32)> = Vec::with_capacity(children.len());
        for &cid in children {
            let cnode = self.node(cid)?;
            ordered.push((cid, cnode.location_y, cnode.height));
        }
        ordered.sort_by(|a, b| a.1.total_cmp(&b.1));

        if ordered.is_empty() {
            return self.emit_empty_box_end(start_cursor, parent_h);
        }

        let mut cur = start_cursor;
        let mut prev_orig_bottom = 0.0_f32;
        for (cid, orig_y, orig_h) in ordered {
            let delta = (orig_y - prev_orig_bottom).max(0.0);
            cur = self.advance_cursor_by_gap(cur, delta);
            cur = self.paginate_node(cid, abs_x, cur, in_collapsed_table)?;
            prev_orig_bottom = prev_orig_bottom.max(orig_y + orig_h);
        }

        let trailing = (parent_h - prev_orig_bottom).max(0.0);
        Ok(self.advance_cursor_by_gap(cur, trailing))
    }

    fn paginate_flex_or_grid_children(
        &mut self,
        abs_x: f32,
        start_cursor: Cursor,
        parent_h: f32,
        children: &[IrNodeId],
    ) -> Result<Cursor, PaginationError> {
        let mut items: Vec<(IrNodeId, f32, f32, f32)> = Vec::with_capacity(children.len());
        for &cid in children {
            let cnode = self.node(cid)?;
            items.push((cid, cnode.location_x, cnode.location_y, cnode.height));
        }
        items.sort_by(|a, b| a.2.total_cmp(&b.2).then_with(|| a.1.total_cmp(&b.1)));

        if items.is_empty() {
            return self.emit_empty_box_end(start_cursor, parent_h);
        }

        let mut rows: Vec<(f32, f32, Vec<IrNodeId>)> = Vec::new();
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

            let mut any_avoid = false;
            for &id in &row_items {
                if self.node(id)?.break_hints.break_inside == Some(BreakMode::Avoid) {
                    any_avoid = true;
                    break;
                }
            }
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
                let item_end = self.paginate_node(cid, abs_x, row_start, false)?;
                max_end = max_end.max_of(item_end);
            }
            cur = max_end;
            prev_row_bottom = row_bottom;
        }

        let trailing = (parent_h - prev_row_bottom).max(0.0);
        Ok(self.advance_cursor_by_gap(cur, trailing))
    }

    fn advance_cursor_by_gap(&self, cur: Cursor, gap: f32) -> Cursor {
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

    fn paginate_inline_root(
        &mut self,
        node: &LayoutNode,
        abs_x: f32,
        mut cursor: Cursor,
        inline_id: usize,
        in_collapsed_table: bool,
    ) -> Result<Cursor, PaginationError> {
        let inline =
            self.inline_layouts
                .get(inline_id)
                .ok_or_else(|| PaginationError::InvalidLayout {
                    reason: format!("inline_id {inline_id} out of bounds"),
                })?;

        let borders = if in_collapsed_table {
            BorderEdges::ZERO
        } else {
            node.borders
        };
        let box_w = node.width;
        let box_h = node.height;
        let lines = &inline.lines;
        let text_x = abs_x + inline.text_offset_x;
        let base_text_y_rel = inline.text_offset_y;
        let pb = inline.padding_bottom;

        if lines.is_empty() {
            let end = self.emit_empty_box_end(cursor, box_h)?;
            if node.bg_color.is_visible() || borders.any_visible() || node.effects.has_box_paint() {
                self.ensure_page(cursor.page)?;
                self.fragments.push(PageFragment {
                    page_index: cursor.page,
                    rect: RectPx {
                        x: abs_x,
                        y: cursor.y,
                        w: box_w,
                        h: box_h,
                    },
                    node_id: node.id,
                    kind: FragmentKind::BoxSlice {
                        bg_color: node.bg_color,
                        borders,
                        radii: node.radii,
                        gradients: node.effects.gradients.clone(),
                        box_shadows: node.effects.box_shadows.clone(),
                        draw_top: true,
                        draw_bottom: true,
                    },
                });
            }
            return Ok(end);
        }

        let ph = self.page_height(cursor.page);
        if cursor.y + box_h <= ph + 0.5 {
            self.ensure_page(cursor.page)?;
            if node.bg_color.is_visible() || borders.any_visible() || node.effects.has_box_paint() {
                self.fragments.push(PageFragment {
                    page_index: cursor.page,
                    rect: RectPx {
                        x: abs_x,
                        y: cursor.y,
                        w: box_w,
                        h: box_h,
                    },
                    node_id: node.id,
                    kind: FragmentKind::BoxSlice {
                        bg_color: node.bg_color,
                        borders,
                        radii: node.radii,
                        gradients: node.effects.gradients.clone(),
                        box_shadows: node.effects.box_shadows.clone(),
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
                node_id: node.id,
                kind: FragmentKind::InlineLines {
                    inline_id,
                    line_range: 0..lines.len(),
                    text_origin_x: text_x,
                    text_origin_y: cursor.y + base_text_y_rel,
                },
            });
            return Ok(Cursor {
                page: cursor.page,
                y: cursor.y + box_h,
            });
        }

        let total_lines = lines.len();
        let mut line_idx = 0;
        let mut first_slice = true;
        let mut per_page_counts = Vec::new();
        let mut end_cursor = cursor;

        while line_idx < total_lines {
            let ph = self.page_height(cursor.page);
            let top_pad_offset = if first_slice { base_text_y_rel } else { 0.0 };
            let origin_min_coord = if first_slice {
                0.0
            } else {
                lines[line_idx].block_min_coord
            };

            let mut end_line = line_idx;
            while end_line < total_lines {
                let line_bottom_on_page = cursor.y
                    + top_pad_offset
                    + (lines[end_line].block_max_coord - origin_min_coord);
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
            let content_bottom_rel =
                top_pad_offset + (lines[end_line - 1].block_max_coord - origin_min_coord);
            let slice_h = if is_last_slice {
                (content_bottom_rel + pb).max(0.0)
            } else {
                content_bottom_rel.max(0.0)
            };

            let mut slice_radii = node.radii;
            if !first_slice {
                slice_radii.tl = (0.0, 0.0);
                slice_radii.tr = (0.0, 0.0);
            }
            if !is_last_slice {
                slice_radii.bl = (0.0, 0.0);
                slice_radii.br = (0.0, 0.0);
            }

            self.ensure_page(cursor.page)?;
            if node.bg_color.is_visible() || borders.any_visible() || node.effects.has_box_paint() {
                self.fragments.push(PageFragment {
                    page_index: cursor.page,
                    rect: RectPx {
                        x: abs_x,
                        y: cursor.y,
                        w: box_w,
                        h: slice_h,
                    },
                    node_id: node.id,
                    kind: FragmentKind::BoxSlice {
                        bg_color: node.bg_color,
                        borders,
                        radii: slice_radii,
                        gradients: node.effects.gradients.clone(),
                        box_shadows: node.effects.box_shadows.clone(),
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
                node_id: node.id,
                kind: FragmentKind::InlineLines {
                    inline_id,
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
                .push((node.id, total_lines, per_page_counts));
        }

        Ok(end_cursor)
    }

    fn paginate_table(
        &mut self,
        table_node: &LayoutNode,
        table_abs_x: f32,
        mut cursor: Cursor,
        data: &TableLayoutIr,
    ) -> Result<(Cursor, Cursor), PaginationError> {
        let row_tracks = &data.row_tracks;
        let col_tracks = &data.col_tracks;
        if row_tracks.is_empty() || col_tracks.is_empty() {
            return Ok((cursor, cursor));
        }

        let collapsed = data.collapsed;
        let border_x = data.border_x;
        let border_y = data.border_y;
        let left_edge = table_abs_x + col_tracks[0].0 - border_x;
        let right_edge = table_abs_x + col_tracks[col_tracks.len() - 1].1 + border_x;

        let mut header_rows = Vec::new();
        let mut body_rows = Vec::new();
        let mut footer_rows = Vec::new();
        for (idx, row) in data.rows.iter().enumerate() {
            match row.group {
                TableRowGroupKind::Header => header_rows.push(idx),
                TableRowGroupKind::Body => body_rows.push(idx),
                TableRowGroupKind::Footer => footer_rows.push(idx),
            }
        }
        let mut flow_rows = body_rows;
        flow_rows.extend(footer_rows);

        let mut cells_by_row: Vec<Vec<usize>> = vec![Vec::new(); data.rows.len()];
        for (cell_idx, cell) in data.cells.iter().enumerate() {
            if let Some(list) = cells_by_row.get_mut(cell.row_index as usize) {
                list.push(cell_idx);
            }
        }
        for row_cells in &mut cells_by_row {
            row_cells.sort_by(|&a, &b| data.cells[a].x.total_cmp(&data.cells[b].x));
        }

        let row_track_h = |r_idx: usize| -> f32 {
            let (start, end) = row_tracks[r_idx];
            (end - start).max(0.0)
        };

        let thead_h: f32 = header_rows.iter().map(|&r| row_track_h(r) + border_y).sum();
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
                .push((table_node.id, from_page, cursor.page));
        }

        let actual_start_cursor = cursor;
        let mut slice_start_y = cursor.y;
        let mut slice_start_frag_idx = self.fragments.len();
        let mut slice_y_lines: Vec<f32> = Vec::new();
        let mut slice_v_lines: Vec<(f32, f32, f32)> = Vec::new();
        let mut first_table_page = true;

        if collapsed {
            slice_y_lines.push(cursor.y);
            cursor.y += border_y;
        }

        let table_geom = TableEmitGeometry {
            table_id: table_node.id,
            table_abs_x,
            table_width: table_node.width,
            table_bg: table_node.bg_color,
            table_borders: table_node.borders,
            table_radii: table_node.radii,
            table_effects: table_node.effects.clone(),
            left_edge,
            right_edge,
            collapsed,
            border_x,
            border_y,
            collapse_border_color: data.collapse_border_color,
            outer_hidden_top: data.outer_hidden_top,
            outer_hidden_bottom: data.outer_hidden_bottom,
            outer_hidden_left: data.outer_hidden_left,
            outer_hidden_right: data.outer_hidden_right,
        };

        for &hr in &header_rows {
            cursor = self.emit_table_row(
                data,
                &table_geom,
                &cells_by_row[hr],
                hr,
                cursor,
                &mut slice_v_lines,
            )?;
            if collapsed {
                slice_y_lines.push(cursor.y - border_y);
            }
        }

        let mut body_rows_on_page = 0usize;
        for &br in &flow_rows {
            let needed = row_track_h(br) + border_y;
            let cur_ph = self.page_height(cursor.page);
            if cursor.y + needed > cur_ph + 0.5 && body_rows_on_page > 0 {
                self.flush_table_slice(
                    &table_geom,
                    cursor.page,
                    slice_start_frag_idx,
                    slice_start_y,
                    cursor.y,
                    &slice_y_lines,
                    &slice_v_lines,
                    first_table_page,
                    false,
                )?;
                first_table_page = false;

                cursor = Cursor {
                    page: cursor.page + 1,
                    y: 0.0,
                };
                self.ensure_page(cursor.page)?;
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
                        cursor = self.emit_table_row(
                            data,
                            &table_geom,
                            &cells_by_row[hr],
                            hr,
                            cursor,
                            &mut slice_v_lines,
                        )?;
                        if collapsed {
                            slice_y_lines.push(cursor.y - border_y);
                        }
                    }
                }
                body_rows_on_page = 0;
            }

            cursor = self.emit_table_row(
                data,
                &table_geom,
                &cells_by_row[br],
                br,
                cursor,
                &mut slice_v_lines,
            )?;
            if collapsed {
                slice_y_lines.push(cursor.y - border_y);
            }
            body_rows_on_page += 1;
        }

        self.flush_table_slice(
            &table_geom,
            cursor.page,
            slice_start_frag_idx,
            slice_start_y,
            cursor.y,
            &slice_y_lines,
            &slice_v_lines,
            first_table_page,
            true,
        )?;

        Ok((actual_start_cursor, cursor))
    }

    fn emit_table_row(
        &mut self,
        data: &TableLayoutIr,
        geom: &TableEmitGeometry,
        row_cell_indices: &[usize],
        r_idx: usize,
        cur: Cursor,
        v_lines: &mut Vec<(f32, f32, f32)>,
    ) -> Result<Cursor, PaginationError> {
        let track = data.row_tracks[r_idx];
        let rh = (track.1 - track.0).max(0.0);
        let r_bg = data.rows[r_idx].row_bg;
        let collapsed = geom.collapsed;
        let border_x = geom.border_x;
        let border_y = geom.border_y;
        let before_y = if collapsed {
            (border_y / 2.0).ceil()
        } else {
            0.0
        };
        let after_y = if collapsed { border_y - before_y } else { 0.0 };
        let before_x = if collapsed {
            (border_x / 2.0).ceil()
        } else {
            0.0
        };
        let after_x = if collapsed { border_x - before_x } else { 0.0 };

        if collapsed && !row_cell_indices.is_empty() {
            if !geom.outer_hidden_left {
                v_lines.push((geom.left_edge, cur.y, cur.y + rh));
            }
            for (ci, &cell_idx) in row_cell_indices.iter().enumerate() {
                let cell = &data.cells[cell_idx];
                let is_last_cell = ci + 1 == row_cell_indices.len();
                if is_last_cell && geom.outer_hidden_right {
                    continue;
                }
                let vx = geom.table_abs_x + cell.x + cell.width;
                v_lines.push((vx, cur.y, cur.y + rh));
            }
        }

        self.ensure_page(cur.page)?;
        for &cell_idx in row_cell_indices {
            let cell = &data.cells[cell_idx];
            let cell_abs_x = geom.table_abs_x + cell.x;
            let cell_y = cur.y + (cell.y - track.0);
            let cell_frag_start = self.fragments.len();
            let fill_bg = if cell.bg_color.is_visible() {
                cell.bg_color
            } else {
                r_bg
            };

            if fill_bg.is_visible()
                || (!collapsed && cell.borders.any_visible())
                || cell.effects.has_box_paint()
            {
                let rect = if collapsed {
                    RectPx {
                        x: cell_abs_x - before_x,
                        y: cell_y - before_y,
                        w: cell.width + before_x + after_x,
                        h: cell.height + before_y + after_y,
                    }
                } else {
                    RectPx {
                        x: cell_abs_x,
                        y: cell_y,
                        w: cell.width,
                        h: cell.height,
                    }
                };
                self.fragments.push(PageFragment {
                    page_index: cur.page,
                    rect,
                    node_id: cell.node_id,
                    kind: FragmentKind::BoxSlice {
                        bg_color: fill_bg,
                        borders: cell.borders,
                        radii: cell.radii,
                        gradients: cell.effects.gradients.clone(),
                        box_shadows: cell.effects.box_shadows.clone(),
                        draw_top: true,
                        draw_bottom: true,
                    },
                });
            }

            match &cell.content {
                TableCellContent::Inline(inline_id) => {
                    let line_count = self
                        .inline_layouts
                        .get(*inline_id)
                        .ok_or_else(|| PaginationError::InvalidLayout {
                            reason: format!("table cell inline_id {inline_id} out of bounds"),
                        })?
                        .lines
                        .len();
                    self.fragments.push(PageFragment {
                        page_index: cur.page,
                        rect: RectPx {
                            x: cell_abs_x,
                            y: cell_y,
                            w: cell.width,
                            h: cell.height,
                        },
                        node_id: cell.node_id,
                        kind: FragmentKind::InlineLines {
                            inline_id: *inline_id,
                            line_range: 0..line_count,
                            text_origin_x: cell_abs_x + cell.content_offset_x,
                            text_origin_y: cell_y + cell.content_offset_y,
                        },
                    });
                }
                TableCellContent::Blocks(children) => {
                    if !children.is_empty() {
                        self.paginate_block_children(
                            cell_abs_x,
                            Cursor {
                                page: cur.page,
                                y: cell_y,
                            },
                            cell.height,
                            children,
                            collapsed,
                        )?;
                    }
                }
            }

            let eff_cell_borders = if collapsed {
                BorderEdges::ZERO
            } else {
                cell.borders
            };
            self.wrap_node_page_layers(
                cell.node_id,
                cell_abs_x,
                cell.width,
                eff_cell_borders,
                cell.radii,
                &cell.effects,
                Cursor {
                    page: cur.page,
                    y: cell_y,
                },
                Cursor {
                    page: cur.page,
                    y: cell_y + cell.height,
                },
                cell_frag_start,
            );
        }

        Ok(Cursor {
            page: cur.page,
            y: cur.y + rh + border_y,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn flush_table_slice(
        &mut self,
        geom: &TableEmitGeometry,
        page_idx: usize,
        frag_insert_idx: usize,
        y_start: f32,
        y_end: f32,
        y_lines: &[f32],
        v_lines: &[(f32, f32, f32)],
        is_first: bool,
        is_last: bool,
    ) -> Result<(), PaginationError> {
        let h = (y_end - y_start).max(0.0);
        if h <= 0.0 {
            return Ok(());
        }
        self.ensure_page(page_idx)?;
        let rect = RectPx {
            x: geom.table_abs_x,
            y: y_start,
            w: geom.table_width,
            h,
        };
        if geom.table_bg.is_visible()
            || (!geom.collapsed && geom.table_borders.any_visible())
            || geom.table_effects.has_box_paint()
        {
            self.fragments.insert(
                frag_insert_idx,
                PageFragment {
                    page_index: page_idx,
                    rect,
                    node_id: geom.table_id,
                    kind: FragmentKind::BoxSlice {
                        bg_color: geom.table_bg,
                        borders: geom.table_borders,
                        radii: geom.table_radii,
                        gradients: geom.table_effects.gradients.clone(),
                        box_shadows: geom.table_effects.box_shadows.clone(),
                        draw_top: is_first,
                        draw_bottom: is_last,
                    },
                },
            );
        }
        if geom.collapsed && geom.collapse_border_color.is_visible() && y_lines.len() >= 2 {
            let mut h_lines = Vec::with_capacity(y_lines.len());
            for (idx, &y) in y_lines.iter().enumerate() {
                if idx == 0 && geom.outer_hidden_top {
                    continue;
                }
                if idx + 1 == y_lines.len() && geom.outer_hidden_bottom {
                    continue;
                }
                h_lines.push((y, geom.left_edge, geom.right_edge));
            }
            self.fragments.push(PageFragment {
                page_index: page_idx,
                rect,
                node_id: geom.table_id,
                kind: FragmentKind::CollapsedTableBorders(CollapsedTableGrid {
                    h_lines,
                    v_lines: v_lines.to_vec(),
                    border_x: geom.border_x,
                    border_y: geom.border_y,
                    color: geom.collapse_border_color,
                }),
            });
        }
        Ok(())
    }
}

struct TableEmitGeometry {
    table_id: IrNodeId,
    table_abs_x: f32,
    table_width: f32,
    table_bg: ColorRgba,
    table_borders: BorderEdges,
    table_radii: CornerRadii,
    table_effects: NodeVisualEffects,
    left_edge: f32,
    right_edge: f32,
    collapsed: bool,
    border_x: f32,
    border_y: f32,
    collapse_border_color: ColorRgba,
    outer_hidden_top: bool,
    outer_hidden_bottom: bool,
    outer_hidden_left: bool,
    outer_hidden_right: bool,
}

fn inset_corner_radii(r: CornerRadii, l: f32, t: f32, ri: f32, b: f32) -> CornerRadii {
    CornerRadii {
        tl: ((r.tl.0 - l).max(0.0), (r.tl.1 - t).max(0.0)),
        tr: ((r.tr.0 - ri).max(0.0), (r.tr.1 - t).max(0.0)),
        br: ((r.br.0 - ri).max(0.0), (r.br.1 - b).max(0.0)),
        bl: ((r.bl.0 - l).max(0.0), (r.bl.1 - b).max(0.0)),
    }
}

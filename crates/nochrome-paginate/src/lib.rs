//! Two-stage CSS Paged Media & fragmentation planner over [`nochrome_ir::LayoutDocument`].
//!
//! This crate has zero dependencies on `blitz-dom`, `stylo`, `taffy`, or `krilla`,
//! enabling fast unit and property-based pagination testing on pure IR values.

use std::cmp::Ordering;

use nochrome_ir::{
    BorderEdges, BorderStyleKind, BreakMode, CollapsedBorderSegment, CollapsedTableGrid, ColorRgba,
    CornerRadii, FragmentKind, IrNodeId, LayoutDocument, LayoutNode, LayoutNodeKind,
    ListMarkerKindIr, NodeVisualEffects, PageFragment, PageSpec, PaginatedDocument,
    PaginationDiagnostics, RectPx, TableCellContent, TableLayoutIr, TableRowGroupKind,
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
    let raster_images = std::mem::take(&mut doc.raster_images);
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
        raster_images,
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
                y: node.forced_break_top_margin.max(0.0),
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

    fn paginate_atomic_leaf(
        &mut self,
        node: &'a LayoutNode,
        abs_x: f32,
        mut cursor: Cursor,
        in_collapsed_table: bool,
        content_inset: Option<nochrome_ir::EdgeInsetsPx>,
        leaf_kind: FragmentKind,
    ) -> Result<Cursor, PaginationError> {
        let box_w = node.width;
        let box_h = node.height;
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
        let borders = if in_collapsed_table {
            BorderEdges::ZERO
        } else {
            node.borders
        };
        if node.bg_color.is_visible() || borders.any_visible() || node.effects.has_box_paint() {
            self.fragments.push(PageFragment {
                page_index: cursor.page,
                rect,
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
        let leaf_rect = if let Some(inset) = content_inset {
            RectPx {
                x: rect.x + inset.left,
                y: rect.y + inset.top,
                w: (rect.w - inset.left - inset.right).max(0.0),
                h: (rect.h - inset.top - inset.bottom).max(0.0),
            }
        } else {
            rect
        };
        self.fragments.push(PageFragment {
            page_index: cursor.page,
            rect: leaf_rect,
            node_id: node.id,
            kind: leaf_kind,
        });
        let end_cursor = Cursor {
            page: cursor.page,
            y: cursor.y + box_h,
        };
        self.wrap_node_page_layers(
            node.id,
            abs_x,
            box_w,
            borders,
            node.radii,
            &node.effects,
            cursor,
            end_cursor,
            frag_start,
        );
        Ok(end_cursor)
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
            LayoutNodeKind::Svg { svg_id } => self.paginate_atomic_leaf(
                node,
                abs_x,
                cursor,
                in_collapsed_table,
                None,
                FragmentKind::Svg { svg_id: *svg_id },
            ),
            LayoutNodeKind::RasterImage {
                image_id,
                content_inset,
            } => {
                let inset = *content_inset;
                let inner_radii = CornerRadii {
                    tl: (
                        (node.radii.tl.0 - inset.left).max(0.0),
                        (node.radii.tl.1 - inset.top).max(0.0),
                    ),
                    tr: (
                        (node.radii.tr.0 - inset.right).max(0.0),
                        (node.radii.tr.1 - inset.top).max(0.0),
                    ),
                    br: (
                        (node.radii.br.0 - inset.right).max(0.0),
                        (node.radii.br.1 - inset.bottom).max(0.0),
                    ),
                    bl: (
                        (node.radii.bl.0 - inset.left).max(0.0),
                        (node.radii.bl.1 - inset.bottom).max(0.0),
                    ),
                };
                self.paginate_atomic_leaf(
                    node,
                    abs_x,
                    cursor,
                    in_collapsed_table,
                    Some(inset),
                    FragmentKind::RasterImage {
                        image_id: *image_id,
                        radii: inner_radii,
                    },
                )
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
                self.emit_list_marker_fragment(node, abs_x, cursor, frag_start)?;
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
                self.emit_list_marker_fragment(node, abs_x, start_cursor, box_frag_insert_idx)?;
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
                self.emit_list_marker_fragment(node, abs_x, start_cursor, box_frag_insert_idx)?;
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

    fn emit_list_marker_fragment(
        &mut self,
        node: &LayoutNode,
        abs_x: f32,
        start_cursor: Cursor,
        frag_start: usize,
    ) -> Result<(), PaginationError> {
        let Some(marker) = node.list_marker else {
            return Ok(());
        };
        let mut marker_page = start_cursor.page;
        let mut marker_baseline_y = start_cursor.y + marker.baseline_y;

        if let Some((inline_page, inline_baseline)) =
            self.fragments[frag_start..].iter().find_map(|f| {
                if let FragmentKind::InlineLines {
                    inline_id,
                    line_range,
                    text_origin_y,
                    ..
                } = &f.kind
                {
                    let run_baseline = self
                        .inline_layouts
                        .get(*inline_id)
                        .and_then(|il| il.lines.get(line_range.start))
                        .and_then(|l| l.runs.first())
                        .map(|r| text_origin_y + r.baseline_y)?;
                    Some((f.page_index, run_baseline))
                } else {
                    None
                }
            })
        {
            marker_page = inline_page;
            if inline_page > start_cursor.page || !self.fragments[frag_start..].is_empty() {
                marker_baseline_y = inline_baseline;
            }
        }

        self.ensure_page(marker_page)?;
        match marker.kind {
            ListMarkerKindIr::Bullet(shape) => {
                let r = (marker.font_size_px * 0.16).clamp(1.5, 2.5);
                let cx = abs_x - (marker.font_size_px * 0.72 + 3.5).round();
                let cy = marker_baseline_y - marker.font_size_px * 0.31;
                self.fragments.push(PageFragment {
                    page_index: marker_page,
                    rect: RectPx {
                        x: cx - r,
                        y: cy - r,
                        w: 2.0 * r,
                        h: 2.0 * r,
                    },
                    node_id: node.id,
                    kind: FragmentKind::ListBullet {
                        shape,
                        color: marker.color,
                    },
                });
            }
            ListMarkerKindIr::Text { inline_id, width } => {
                let Some(marker_layout) = self.inline_layouts.get(inline_id) else {
                    return Ok(());
                };
                let line_cnt = marker_layout.lines.len();
                if line_cnt == 0 {
                    return Ok(());
                }
                let marker_baseline = marker_layout.lines[0]
                    .runs
                    .first()
                    .map_or(0.0, |r| r.baseline_y);
                let line_h = (marker_layout.lines[0].block_max_coord
                    - marker_layout.lines[0].block_min_coord)
                    .max(marker.font_size_px);
                let origin_x = abs_x - width;
                let origin_y = marker_baseline_y - marker_baseline;
                self.fragments.push(PageFragment {
                    page_index: marker_page,
                    rect: RectPx {
                        x: origin_x,
                        y: origin_y,
                        w: width,
                        h: line_h,
                    },
                    node_id: node.id,
                    kind: FragmentKind::InlineLines {
                        inline_id,
                        line_range: 0..line_cnt,
                        text_origin_x: origin_x,
                        text_origin_y: origin_y,
                    },
                });
            }
        }
        Ok(())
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
            let delta = orig_y - prev_orig_bottom;
            if delta >= 0.0 {
                cur = self.advance_cursor_by_gap(cur, delta);
                cur = self.paginate_node(cid, abs_x, cur, in_collapsed_table)?;
            } else {
                let item_start = Cursor {
                    page: cur.page,
                    y: (cur.y + delta).max(0.0),
                };
                let item_end = self.paginate_node(cid, abs_x, item_start, in_collapsed_table)?;
                cur = cur.max_of(item_end);
            }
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

        type FlexGridRow = (f32, f32, Vec<(IrNodeId, f32)>);
        let mut rows: Vec<FlexGridRow> = Vec::new();
        for (cid, _x, y, h) in items {
            if let Some(last_row) = rows.last_mut()
                && y < last_row.1 - 0.5
            {
                last_row.0 = last_row.0.min(y);
                last_row.1 = last_row.1.max(y + h);
                last_row.2.push((cid, y));
                continue;
            }
            rows.push((y, y + h, vec![(cid, y)]));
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
            for &(id, _y) in &row_items {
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
            let mut max_end = self.advance_cursor_by_gap(row_start, row_h);
            for (cid, item_y) in row_items {
                let item_start = self.advance_cursor_by_gap(row_start, (item_y - row_top).max(0.0));
                let item_end = self.paginate_node(cid, abs_x, item_start, false)?;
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
            self.emit_inline_boxes_for_lines(
                inline_id,
                0..lines.len(),
                abs_x,
                cursor.page,
                cursor.y,
                base_text_y_rel,
                0.0,
                true,
                in_collapsed_table,
            )?;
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
            self.emit_inline_boxes_for_lines(
                inline_id,
                line_idx..end_line,
                abs_x,
                cursor.page,
                cursor.y,
                base_text_y_rel,
                origin_min_coord,
                first_slice,
                in_collapsed_table,
            )?;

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

    #[allow(clippy::too_many_arguments)]
    fn emit_inline_boxes_for_lines(
        &mut self,
        inline_id: usize,
        line_range: std::ops::Range<usize>,
        abs_x: f32,
        page_index: usize,
        cursor_y: f32,
        base_text_y_rel: f32,
        origin_min_coord: f32,
        first_slice: bool,
        in_collapsed_table: bool,
    ) -> Result<(), PaginationError> {
        let Some(inline) = self.inline_layouts.get(inline_id) else {
            return Ok(());
        };
        let mut box_ids: Vec<(IrNodeId, f32)> = Vec::new();
        for line in &inline.lines[line_range] {
            for &box_id in &line.inline_boxes {
                let box_y = self.node(box_id)?.location_y;
                box_ids.push((box_id, box_y));
            }
        }
        for (box_id, box_y) in box_ids {
            let rel_y = if first_slice {
                box_y
            } else {
                box_y - base_text_y_rel - origin_min_coord
            };
            self.paginate_node(
                box_id,
                abs_x,
                Cursor {
                    page: page_index,
                    y: (cursor_y + rel_y).max(0.0),
                },
                in_collapsed_table,
            )?;
        }
        Ok(())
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
        let border_y = data.border_y;
        let resolver = CollapsedTableResolver::new(data, table_node.borders, table_abs_x);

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

        let first_table_row = header_rows
            .first()
            .copied()
            .or_else(|| flow_rows.first().copied());
        let top_border_h = if collapsed {
            first_table_row.map_or(0.0, |r0| {
                CollapsedTableResolver::seam_thickness(&resolver.resolve_h_seam(None, Some(r0)))
            })
        } else {
            0.0
        };
        let thead_h: f32 = if collapsed {
            let mut h = 0.0_f32;
            for (i, &hr) in header_rows.iter().enumerate() {
                h += row_track_h(hr);
                let next_r = header_rows
                    .get(i + 1)
                    .copied()
                    .or_else(|| flow_rows.first().copied());
                h += CollapsedTableResolver::seam_thickness(
                    &resolver.resolve_h_seam(Some(hr), next_r),
                );
            }
            h
        } else {
            header_rows.iter().map(|&r| row_track_h(r) + border_y).sum()
        };
        let first_body_h: f32 = flow_rows
            .first()
            .map(|&r| {
                let bot = if collapsed {
                    CollapsedTableResolver::seam_thickness(&resolver.resolve_h_seam(Some(r), None))
                } else {
                    border_y
                };
                row_track_h(r) + bot
            })
            .unwrap_or(0.0);

        let ph = self.page_height(cursor.page);
        let next_ph = self.page_height(cursor.page + 1);
        let min_start_h = top_border_h + thead_h + first_body_h;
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
        let mut emitted_rows: Vec<(usize, f32, f32)> = Vec::new();
        let mut first_table_page = true;

        if collapsed {
            if cursor.y > 0.0 && data.unrounded_y_delta.is_finite() {
                cursor.y += data.unrounded_y_delta;
            }
            cursor.y += top_border_h;
        }

        let table_geom = TableEmitGeometry {
            table_id: table_node.id,
            table_abs_x,
            table_width: table_node.width,
            table_bg: table_node.bg_color,
            table_borders: table_node.borders,
            table_radii: table_node.radii,
            table_effects: table_node.effects.clone(),
            collapsed,
        };

        for (hi, &hr) in header_rows.iter().enumerate() {
            let top_seam_w = if collapsed {
                let prev = if hi == 0 {
                    None
                } else {
                    Some(header_rows[hi - 1])
                };
                CollapsedTableResolver::seam_thickness(&resolver.resolve_h_seam(prev, Some(hr)))
            } else {
                0.0
            };
            let next_r = header_rows
                .get(hi + 1)
                .copied()
                .or_else(|| flow_rows.first().copied());
            let bot_seam_w = if collapsed {
                CollapsedTableResolver::seam_thickness(&resolver.resolve_h_seam(Some(hr), next_r))
            } else {
                0.0
            };
            let row_y_top = cursor.y;
            cursor = self.emit_table_row(
                data,
                &table_geom,
                &resolver,
                &cells_by_row[hr],
                hr,
                cursor,
                top_seam_w,
                bot_seam_w,
            )?;
            let row_y_bot = cursor.y;
            emitted_rows.push((hr, row_y_top, row_y_bot));
            if collapsed {
                if hi + 1 < header_rows.len() {
                    cursor.y += bot_seam_w;
                }
            } else {
                cursor.y += border_y;
            }
        }

        let mut body_rows_on_page = 0usize;
        for &br in &flow_rows {
            let prev_row = emitted_rows.last().map(|&(r, _, _)| r);
            let inter_seam = if collapsed {
                prev_row.map_or(0.0, |pr| {
                    CollapsedTableResolver::seam_thickness(
                        &resolver.resolve_h_seam(Some(pr), Some(br)),
                    )
                })
            } else {
                0.0
            };
            let bot_seam = if collapsed {
                CollapsedTableResolver::seam_thickness(&resolver.resolve_h_seam(Some(br), None))
            } else {
                border_y
            };
            let needed = inter_seam + row_track_h(br) + bot_seam;
            let cur_ph = self.page_height(cursor.page);
            if cursor.y + needed > cur_ph + 0.5 && body_rows_on_page > 0 {
                if collapsed && let Some(&(last_r, _, _)) = emitted_rows.last() {
                    let slice_bot_seam = CollapsedTableResolver::seam_thickness(
                        &resolver.resolve_h_seam(Some(last_r), None),
                    );
                    cursor.y += slice_bot_seam;
                }
                self.flush_table_slice(
                    &table_geom,
                    &resolver,
                    cursor.page,
                    slice_start_frag_idx,
                    slice_start_y,
                    cursor.y,
                    &emitted_rows,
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
                emitted_rows.clear();
                let next_first_r = header_rows.first().copied().unwrap_or(br);
                if collapsed {
                    let next_top_seam = CollapsedTableResolver::seam_thickness(
                        &resolver.resolve_h_seam(None, Some(next_first_r)),
                    );
                    cursor.y += next_top_seam;
                }
                if !header_rows.is_empty() {
                    self.diagnostics.repeated_thead_pages.push(cursor.page);
                    for (hi, &hr) in header_rows.iter().enumerate() {
                        let top_seam_w = if collapsed {
                            let prev = if hi == 0 {
                                None
                            } else {
                                Some(header_rows[hi - 1])
                            };
                            CollapsedTableResolver::seam_thickness(
                                &resolver.resolve_h_seam(prev, Some(hr)),
                            )
                        } else {
                            0.0
                        };
                        let next_r = header_rows.get(hi + 1).copied().or(Some(br));
                        let bot_seam_w = if collapsed {
                            CollapsedTableResolver::seam_thickness(
                                &resolver.resolve_h_seam(Some(hr), next_r),
                            )
                        } else {
                            0.0
                        };
                        let row_y_top = cursor.y;
                        cursor = self.emit_table_row(
                            data,
                            &table_geom,
                            &resolver,
                            &cells_by_row[hr],
                            hr,
                            cursor,
                            top_seam_w,
                            bot_seam_w,
                        )?;
                        let row_y_bot = cursor.y;
                        emitted_rows.push((hr, row_y_top, row_y_bot));
                        if collapsed {
                            if hi + 1 < header_rows.len() {
                                cursor.y += bot_seam_w;
                            }
                        } else {
                            cursor.y += border_y;
                        }
                    }
                }
                body_rows_on_page = 0;
            }

            let cur_prev_row = emitted_rows.last().map(|&(r, _, _)| r);
            let cur_top_seam = if collapsed {
                let w = CollapsedTableResolver::seam_thickness(
                    &resolver.resolve_h_seam(cur_prev_row, Some(br)),
                );
                if cur_prev_row.is_some() {
                    cursor.y += w;
                }
                w
            } else {
                0.0
            };
            let row_y_top = cursor.y;
            cursor = self.emit_table_row(
                data,
                &table_geom,
                &resolver,
                &cells_by_row[br],
                br,
                cursor,
                cur_top_seam,
                bot_seam,
            )?;
            let row_y_bot = cursor.y;
            emitted_rows.push((br, row_y_top, row_y_bot));
            if !collapsed {
                cursor.y += border_y;
            }
            body_rows_on_page += 1;
        }

        if collapsed && let Some(&(last_r, _, _)) = emitted_rows.last() {
            let final_bot_seam = CollapsedTableResolver::seam_thickness(
                &resolver.resolve_h_seam(Some(last_r), None),
            );
            cursor.y += final_bot_seam;
        }
        self.flush_table_slice(
            &table_geom,
            &resolver,
            cursor.page,
            slice_start_frag_idx,
            slice_start_y,
            cursor.y,
            &emitted_rows,
            first_table_page,
            true,
        )?;

        if !collapsed && first_table_page && cursor.page == actual_start_cursor.page {
            cursor.y = actual_start_cursor.y + table_node.height;
        } else {
            cursor.y = cursor.y.round();
        }
        Ok((actual_start_cursor, cursor))
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_table_row(
        &mut self,
        data: &TableLayoutIr,
        geom: &TableEmitGeometry,
        resolver: &CollapsedTableResolver<'_>,
        row_cell_indices: &[usize],
        r_idx: usize,
        cur: Cursor,
        top_seam_w: f32,
        bot_seam_w: f32,
    ) -> Result<Cursor, PaginationError> {
        let track = data.row_tracks[r_idx];
        let rh = (track.1 - track.0).max(0.0);
        let r_bg = data.rows[r_idx].row_bg;
        let collapsed = geom.collapsed;
        let before_y = if collapsed && top_seam_w > 0.0 {
            (top_seam_w / 2.0).ceil()
        } else {
            0.0
        };
        let after_y = if collapsed && bot_seam_w > 0.0 {
            (bot_seam_w / 2.0).ceil()
        } else {
            0.0
        };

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
                    let lw = resolver.resolve_v_seam(r_idx, cell.col_start as usize).0;
                    let rw = resolver
                        .resolve_v_seam(r_idx, (cell.col_start + cell.col_span) as usize)
                        .0;
                    let before_x = if lw > 0.0 { (lw / 2.0).ceil() } else { 0.0 };
                    let after_x = if rw > 0.0 { (rw / 2.0).ceil() } else { 0.0 };
                    let rx0 = (cell_abs_x - before_x).round();
                    let ry0 = (cell_y - before_y).round();
                    let rx1 = (cell_abs_x + cell.width + after_x).round();
                    let ry1 = (cell_y + cell.height + after_y).round();
                    RectPx {
                        x: rx0,
                        y: ry0,
                        w: (rx1 - rx0).max(0.0),
                        h: (ry1 - ry0).max(0.0),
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
                        borders: if collapsed {
                            BorderEdges::ZERO
                        } else {
                            cell.borders
                        },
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
                    self.emit_inline_boxes_for_lines(
                        *inline_id,
                        0..line_count,
                        cell_abs_x,
                        cur.page,
                        cell_y,
                        0.0,
                        0.0,
                        true,
                        collapsed,
                    )?;
                }
                TableCellContent::Blocks(children) => {
                    if !children.is_empty() {
                        self.paginate_block_children(
                            cell_abs_x + cell.content_offset_x,
                            Cursor {
                                page: cur.page,
                                y: cell_y + cell.content_offset_y,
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
            y: cur.y + rh,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn flush_table_slice(
        &mut self,
        geom: &TableEmitGeometry,
        resolver: &CollapsedTableResolver<'_>,
        page_idx: usize,
        frag_insert_idx: usize,
        y_start: f32,
        y_end: f32,
        emitted_rows: &[(usize, f32, f32)],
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
                        borders: if geom.collapsed {
                            BorderEdges::ZERO
                        } else {
                            geom.table_borders
                        },
                        radii: geom.table_radii,
                        gradients: geom.table_effects.gradients.clone(),
                        box_shadows: geom.table_effects.box_shadows.clone(),
                        draw_top: is_first,
                        draw_bottom: is_last,
                    },
                },
            );
        }
        if geom.collapsed && !emitted_rows.is_empty() {
            let segments = resolver.build_grid_segments(emitted_rows);
            if !segments.is_empty() {
                self.fragments.push(PageFragment {
                    page_index: page_idx,
                    rect,
                    node_id: geom.table_id,
                    kind: FragmentKind::CollapsedTableBorders(CollapsedTableGrid { segments }),
                });
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct BorderCandidate {
    width: f32,
    style: BorderStyleKind,
    color: ColorRgba,
}

fn resolve_collapsed_border(candidates: &[BorderCandidate]) -> (f32, ColorRgba) {
    if candidates
        .iter()
        .any(|c| c.style == BorderStyleKind::Hidden)
    {
        return (0.0, ColorRgba::TRANSPARENT);
    }
    let mut best_w = 0.0_f32;
    let mut best_color = ColorRgba::TRANSPARENT;
    for c in candidates {
        if c.style != BorderStyleKind::None
            && c.width > 0.0
            && c.color.is_visible()
            && c.width > best_w + 1e-3
        {
            best_w = c.width;
            best_color = c.color;
        }
    }
    (best_w, best_color)
}

struct CollapsedTableResolver<'a> {
    data: &'a TableLayoutIr,
    table_borders: BorderEdges,
    table_abs_x: f32,
    num_cols: usize,
    cell_at: Vec<Vec<Option<usize>>>,
}

impl<'a> CollapsedTableResolver<'a> {
    fn new(data: &'a TableLayoutIr, table_borders: BorderEdges, table_abs_x: f32) -> Self {
        let num_rows = data.rows.len().max(data.row_tracks.len());
        let num_cols = data.col_tracks.len();
        let mut cell_at = vec![vec![None; num_cols]; num_rows];
        for (idx, c) in data.cells.iter().enumerate() {
            let r0 = c.row_index as usize;
            let c0 = c.col_start as usize;
            let rs = (c.row_span as usize).max(1);
            let cs = (c.col_span as usize).max(1);
            for row_cells in cell_at.iter_mut().take((r0 + rs).min(num_rows)).skip(r0) {
                for slot in row_cells.iter_mut().take((c0 + cs).min(num_cols)).skip(c0) {
                    if slot.is_none() {
                        *slot = Some(idx);
                    }
                }
            }
        }
        Self {
            data,
            table_borders,
            table_abs_x,
            num_cols,
            cell_at,
        }
    }

    fn seam_thickness(cols: &[(f32, ColorRgba)]) -> f32 {
        cols.iter().map(|&(w, _)| w).fold(0.0_f32, f32::max)
    }

    fn cell_cand(
        &self,
        r: usize,
        c: usize,
        side: impl Fn(&BorderEdges) -> (f32, BorderStyleKind, ColorRgba),
    ) -> Option<BorderCandidate> {
        let idx = *self.cell_at.get(r)?.get(c)?.as_ref()?;
        let (width, style, color) = side(&self.data.cells[idx].borders);
        Some(BorderCandidate {
            width,
            style,
            color,
        })
    }

    fn row_cand(
        &self,
        r: usize,
        side: impl Fn(&BorderEdges) -> (f32, BorderStyleKind, ColorRgba),
    ) -> Option<BorderCandidate> {
        let row = self.data.rows.get(r)?;
        let (width, style, color) = side(&row.borders);
        Some(BorderCandidate {
            width,
            style,
            color,
        })
    }

    fn resolve_h_seam(
        &self,
        row_above: Option<usize>,
        row_below: Option<usize>,
    ) -> Vec<(f32, ColorRgba)> {
        let top_side = |b: &BorderEdges| (b.top_w, b.top_style, b.top_color);
        let bot_side = |b: &BorderEdges| (b.bottom_w, b.bottom_style, b.bottom_color);
        let mut out = Vec::with_capacity(self.num_cols);
        for col in 0..self.num_cols {
            let mut cands = [BorderCandidate {
                width: 0.0,
                style: BorderStyleKind::None,
                color: ColorRgba::TRANSPARENT,
            }; 4];
            let mut n = 0usize;
            match (row_above, row_below) {
                (Some(ra), Some(rb)) => {
                    let ca = self.cell_at.get(ra).and_then(|r| r[col]);
                    let cb = self.cell_at.get(rb).and_then(|r| r[col]);
                    if ca.is_some() && ca == cb {
                        out.push((0.0, ColorRgba::TRANSPARENT));
                        continue;
                    }
                    if let Some(c) = self.cell_cand(ra, col, bot_side) {
                        cands[n] = c;
                        n += 1;
                    }
                    if let Some(c) = self.cell_cand(rb, col, top_side) {
                        cands[n] = c;
                        n += 1;
                    }
                    if let Some(c) = self.row_cand(ra, bot_side) {
                        cands[n] = c;
                        n += 1;
                    }
                    if let Some(c) = self.row_cand(rb, top_side) {
                        cands[n] = c;
                        n += 1;
                    }
                }
                (None, Some(rb)) => {
                    if self.data.outer_hidden_top {
                        out.push((0.0, ColorRgba::TRANSPARENT));
                        continue;
                    }
                    if let Some(c) = self.cell_cand(rb, col, top_side) {
                        cands[n] = c;
                        n += 1;
                    }
                    if let Some(c) = self.row_cand(rb, top_side) {
                        cands[n] = c;
                        n += 1;
                    }
                    let (width, style, color) = top_side(&self.table_borders);
                    cands[n] = BorderCandidate {
                        width,
                        style,
                        color,
                    };
                    n += 1;
                }
                (Some(ra), None) => {
                    if self.data.outer_hidden_bottom {
                        out.push((0.0, ColorRgba::TRANSPARENT));
                        continue;
                    }
                    if let Some(c) = self.cell_cand(ra, col, bot_side) {
                        cands[n] = c;
                        n += 1;
                    }
                    if let Some(c) = self.row_cand(ra, bot_side) {
                        cands[n] = c;
                        n += 1;
                    }
                    let (width, style, color) = bot_side(&self.table_borders);
                    cands[n] = BorderCandidate {
                        width,
                        style,
                        color,
                    };
                    n += 1;
                }
                (None, None) => {}
            }
            out.push(resolve_collapsed_border(&cands[..n]));
        }
        out
    }

    fn resolve_v_seam(&self, r_idx: usize, boundary: usize) -> (f32, ColorRgba) {
        let left_side = |b: &BorderEdges| (b.left_w, b.left_style, b.left_color);
        let right_side = |b: &BorderEdges| (b.right_w, b.right_style, b.right_color);
        let mut cands = [BorderCandidate {
            width: 0.0,
            style: BorderStyleKind::None,
            color: ColorRgba::TRANSPARENT,
        }; 3];
        let mut n = 0usize;
        if boundary == 0 {
            if self.data.outer_hidden_left {
                return (0.0, ColorRgba::TRANSPARENT);
            }
            if let Some(c) = self.cell_cand(r_idx, 0, left_side) {
                cands[n] = c;
                n += 1;
            }
            if let Some(c) = self.row_cand(r_idx, left_side) {
                cands[n] = c;
                n += 1;
            }
            let (width, style, color) = left_side(&self.table_borders);
            cands[n] = BorderCandidate {
                width,
                style,
                color,
            };
            n += 1;
        } else if boundary >= self.num_cols {
            if self.data.outer_hidden_right {
                return (0.0, ColorRgba::TRANSPARENT);
            }
            if let Some(c) = self.cell_cand(r_idx, self.num_cols - 1, right_side) {
                cands[n] = c;
                n += 1;
            }
            if let Some(c) = self.row_cand(r_idx, right_side) {
                cands[n] = c;
                n += 1;
            }
            let (width, style, color) = right_side(&self.table_borders);
            cands[n] = BorderCandidate {
                width,
                style,
                color,
            };
            n += 1;
        } else {
            let left_cell = self.cell_at.get(r_idx).and_then(|r| r[boundary - 1]);
            let right_cell = self.cell_at.get(r_idx).and_then(|r| r[boundary]);
            if left_cell.is_some() && left_cell == right_cell {
                return (0.0, ColorRgba::TRANSPARENT);
            }
            if let Some(c) = self.cell_cand(r_idx, boundary - 1, right_side) {
                cands[n] = c;
                n += 1;
            }
            if let Some(c) = self.cell_cand(r_idx, boundary, left_side) {
                cands[n] = c;
                n += 1;
            }
        }
        resolve_collapsed_border(&cands[..n])
    }

    fn build_grid_segments(
        &self,
        emitted_rows: &[(usize, f32, f32)],
    ) -> Vec<CollapsedBorderSegment> {
        let mut segments = Vec::new();
        if emitted_rows.is_empty() || self.num_cols == 0 {
            return segments;
        }
        let col_tracks = &self.data.col_tracks;
        let seam_count = emitted_rows.len() + 1;
        type HorizontalSeamEntry = (f32, f32, Vec<(f32, ColorRgba)>);
        let mut h_seams: Vec<HorizontalSeamEntry> = Vec::with_capacity(seam_count);

        for s in 0..seam_count {
            let ra = s.checked_sub(1).map(|i| emitted_rows[i].0);
            let rb = emitted_rows.get(s).map(|&(r, _, _)| r);
            let cols = self.resolve_h_seam(ra, rb);
            let seam_h = Self::seam_thickness(&cols);
            let y_top = if s == 0 {
                (emitted_rows[0].1 - seam_h).round()
            } else {
                emitted_rows[s - 1].2.round()
            };
            h_seams.push((y_top, seam_h, cols));
        }

        // Emit contiguous horizontal runs per seam.
        for (s, (y_top, _seam_h, cols)) in h_seams.iter().enumerate() {
            let adj_row = emitted_rows
                .get(s)
                .map(|&(r, _, _)| r)
                .unwrap_or_else(|| emitted_rows[s - 1].0);
            let outer_l_w = self.resolve_v_seam(adj_row, 0).0;
            let outer_r_w = self.resolve_v_seam(adj_row, self.num_cols).0;
            let mut c = 0usize;
            while c < self.num_cols {
                let (w, color) = cols[c];
                if w <= 0.0 || !color.is_visible() {
                    c += 1;
                    continue;
                }
                let start_c = c;
                while c + 1 < self.num_cols
                    && (cols[c + 1].0 - w).abs() < 1e-3
                    && cols[c + 1].1 == color
                {
                    c += 1;
                }
                let end_c = c + 1;
                let x0 = if start_c == 0 {
                    self.table_abs_x + col_tracks[0].0 - outer_l_w
                } else {
                    self.table_abs_x + col_tracks[start_c - 1].1
                }
                .round();
                let x1 = if end_c == self.num_cols {
                    self.table_abs_x + col_tracks[self.num_cols - 1].1 + outer_r_w
                } else {
                    self.table_abs_x + col_tracks[end_c].0
                }
                .round();
                segments.push(CollapsedBorderSegment {
                    x: x0,
                    y: *y_top,
                    w: (x1 - x0).max(0.0),
                    h: w,
                    color,
                });
                c += 1;
            }
        }

        // Emit per-row vertical segments across column boundaries.
        for (i, &(r_idx, y_top, y_bot)) in emitted_rows.iter().enumerate() {
            let (_, top_h, ref top_cols) = h_seams[i];
            let (_, bot_h, ref bot_cols) = h_seams[i + 1];
            for boundary in 0..=self.num_cols {
                let (w, color) = self.resolve_v_seam(r_idx, boundary);
                if w <= 0.0 || !color.is_visible() {
                    continue;
                }
                let vx = if boundary == 0 {
                    self.table_abs_x + col_tracks[0].0 - w
                } else {
                    self.table_abs_x + col_tracks[boundary - 1].1
                }
                .round();
                let sample_col = boundary.min(self.num_cols - 1);
                let top_h_vis = top_cols[sample_col].0 > 0.0 && top_cols[sample_col].1.is_visible();
                let bot_h_vis = bot_cols[sample_col].0 > 0.0 && bot_cols[sample_col].1.is_visible();
                let seg_y0 = (if top_h_vis { y_top } else { y_top - top_h }).round();
                let seg_y1 = (if bot_h_vis { y_bot } else { y_bot + bot_h }).round();
                segments.push(CollapsedBorderSegment {
                    x: vx,
                    y: seg_y0,
                    w,
                    h: (seg_y1 - seg_y0).max(0.0),
                    color,
                });
            }
        }

        segments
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
    collapsed: bool,
}

fn inset_corner_radii(r: CornerRadii, l: f32, t: f32, ri: f32, b: f32) -> CornerRadii {
    CornerRadii {
        tl: ((r.tl.0 - l).max(0.0), (r.tl.1 - t).max(0.0)),
        tr: ((r.tr.0 - ri).max(0.0), (r.tr.1 - t).max(0.0)),
        br: ((r.br.0 - ri).max(0.0), (r.br.1 - b).max(0.0)),
        bl: ((r.bl.0 - l).max(0.0), (r.bl.1 - b).max(0.0)),
    }
}

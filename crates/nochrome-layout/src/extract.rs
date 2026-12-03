use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use blitz_dom::node::{ListItemLayoutPosition, Marker, SpecialElementData, TextLayout};
use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeData, NodeId, local_name};
use nochrome_ir::{
    BorderEdges, BorderStyleKind, BreakMode, BulletShape, ColorRgba, CornerRadii,
    DocumentMetadataIr, EdgeInsetsPx, FontBlobRef, InlineLayoutIr, InlineLineIr, InlineRunIr,
    InlineSpanBgIr, IrNodeId, LayoutDocument, LayoutNode, LayoutNodeKind, ListMarkerIr,
    ListMarkerKindIr, NodeBreakHints, NodeVisualEffects, PageRuleSet, RasterImageIr, ShapedGlyphIr,
    SharedFontBytes, TableCellContent, TableCellIr, TableLayoutIr, TableRowGroupKind, TableRowIr,
};
use parley::PositionedLayoutItem;
use parley::fontique::{
    Attributes as FontAttributes, FallbackKey, FontStyle, FontWeight, FontWidth, GenericFamily,
    QueryFamily, QueryFont, QueryStatus, Script,
};
use style::computed_values::border_collapse::T as BorderCollapse;
use style::computed_values::visibility::T as Visibility;
use style::values::computed::BorderStyle;
use style::values::specified::box_::{DisplayInside, Overflow};
use taffy::Display;

use crate::color::absolute_to_srgb;
use crate::fonts::FontRegistry;
use crate::paint_extract::extract_visual_effects;
use crate::svg_sizing::serialize_svg_xml;

pub(crate) fn extract_layout_document(
    doc: &BaseDocument,
    mut page_rules: PageRuleSet,
    break_hints: &HashMap<NodeId, NodeBreakHints>,
    compensated_paddings: &HashMap<NodeId, [f32; 4]>,
    fonts: &FontRegistry,
) -> LayoutDocument {
    let mut extractor = Extractor {
        doc,
        break_hints,
        compensated_paddings,
        nodes: Vec::new(),
        inline_layouts: Vec::new(),
        svg_sources: Vec::new(),
        raster_images: Vec::new(),
        margin_font_fallback: fonts.fallback_sans_blob(),
        seen_nodes: HashSet::new(),
    };

    let metadata = extract_metadata(doc);
    let root_blitz_id = doc.root_element().id;
    let root = extractor.extract_node(root_blitz_id, false, (0.0, 0.0));

    resolve_margin_box_fonts(
        &mut page_rules,
        doc,
        fonts,
        extractor.margin_font_fallback.as_ref(),
    );

    LayoutDocument {
        root,
        nodes: extractor.nodes,
        inline_layouts: extractor.inline_layouts,
        svg_sources: extractor.svg_sources,
        raster_images: extractor.raster_images,
        page_rules,
        metadata,
        margin_font_fallback: extractor.margin_font_fallback,
    }
}

fn query_font_to_blob_ref(qfont: &QueryFont) -> FontBlobRef {
    let (bytes, blob_id) = qfont.blob.clone().into_raw_parts();
    FontBlobRef {
        blob_id,
        bytes: SharedFontBytes(bytes),
        face_index: qfont.index,
        normalized_coords: Vec::new(),
        synthesis_coords: qfont
            .synthesis
            .variation_settings()
            .iter()
            .map(|(t, v)| (t.into_bytes(), *v))
            .collect(),
        skew_deg: qfont.synthesis.skew(),
        embolden: qfont.synthesis.embolden(),
    }
}

fn collect_root_font_families(doc: &BaseDocument) -> Vec<String> {
    let Some(styles) = doc.root_element().primary_styles() else {
        return Vec::new();
    };
    use style::values::computed::font::SingleFontFamily;
    styles
        .get_font()
        .font_family
        .families
        .list
        .iter()
        .map(|f| match f {
            SingleFontFamily::FamilyName(name) => name.name.to_string(),
            SingleFontFamily::Generic(g) => format!("{g:?}").to_ascii_lowercase(),
        })
        .collect()
}

fn resolve_margin_box_fonts(
    page_rules: &mut PageRuleSet,
    doc: &BaseDocument,
    fonts: &FontRegistry,
    doc_fallback: Option<&FontBlobRef>,
) {
    if page_rules.margin_boxes.is_empty() && page_rules.first_page_margin_boxes.is_empty() {
        return;
    }
    let root_families = collect_root_font_families(doc);
    let mut font_ctx = fonts.clone_font_context();

    for rule in page_rules
        .margin_boxes
        .iter_mut()
        .chain(page_rules.first_page_margin_boxes.iter_mut())
    {
        if rule.suppress {
            continue;
        }
        let mut chain: Vec<FontBlobRef> = Vec::new();
        let mut seen: Vec<(u64, u32)> = Vec::new();
        let mut push_unique = |fref: FontBlobRef| {
            let key = (fref.blob_id, fref.face_index);
            if !seen.contains(&key) {
                seen.push(key);
                chain.push(fref);
            }
        };

        let weight = FontWeight::new(rule.font_weight as f32);
        let style = if rule.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        let attrs = FontAttributes::new(FontWidth::NORMAL, style, weight);

        let requested: &[String] = if !rule.font_families.is_empty() {
            &rule.font_families
        } else {
            &root_families
        };

        let mut q_families: Vec<QueryFamily<'_>> = requested
            .iter()
            .map(|name| match name.to_ascii_lowercase().as_str() {
                "sans-serif" | "sansserif" => QueryFamily::Generic(GenericFamily::SansSerif),
                "serif" => QueryFamily::Generic(GenericFamily::Serif),
                "monospace" => QueryFamily::Generic(GenericFamily::Monospace),
                "system-ui" | "systemui" => QueryFamily::Generic(GenericFamily::SystemUi),
                _ => QueryFamily::Named(name.as_str()),
            })
            .collect();
        if q_families.is_empty() {
            q_families.push(QueryFamily::Generic(GenericFamily::Serif));
        }

        {
            let mut query = font_ctx.collection.query(&mut font_ctx.source_cache);
            query.set_attributes(attrs);
            query.set_families(q_families);
            query.set_fallbacks(FallbackKey::new(Script::from_bytes(*b"Hang"), None));
            let mut count = 0usize;
            query.matches_with(|qf| {
                push_unique(query_font_to_blob_ref(qf));
                count += 1;
                if count >= 8 {
                    QueryStatus::Stop
                } else {
                    QueryStatus::Continue
                }
            });
        }

        if let Some(fb) = doc_fallback {
            push_unique(fb.clone());
        }
        rule.font_chain = chain;
    }
}

fn extract_metadata(doc: &BaseDocument) -> DocumentMetadataIr {
    let mut title = None;
    let mut language = None;

    let root = doc.root_element();
    if let Some(el) = root.element_data()
        && let Some(lang) = el.attr(local_name!("lang"))
    {
        let trimmed = lang.trim();
        if !trimmed.is_empty() {
            language = Some(trimmed.to_string());
        }
    }

    let mut stack = vec![doc.root_node().id];
    while let Some(nid) = stack.pop() {
        let Some(node) = doc.get_node(nid) else {
            continue;
        };
        if let Some(el) = node.element_data()
            && el.name.local == local_name!("title")
        {
            let text = node.text_content();
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                title = Some(trimmed.to_string());
                break;
            }
        }
        stack.extend(node.children.iter().copied());
    }

    DocumentMetadataIr { title, language }
}

struct Extractor<'a> {
    doc: &'a BaseDocument,
    break_hints: &'a HashMap<NodeId, NodeBreakHints>,
    compensated_paddings: &'a HashMap<NodeId, [f32; 4]>,
    nodes: Vec<LayoutNode>,
    inline_layouts: Vec<InlineLayoutIr>,
    svg_sources: Vec<String>,
    raster_images: Vec<RasterImageIr>,
    margin_font_fallback: Option<FontBlobRef>,
    seen_nodes: HashSet<NodeId>,
}

impl<'a> Extractor<'a> {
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

    fn alloc_node(&mut self, node: LayoutNode) -> IrNodeId {
        let idx = self.nodes.len();
        let mut node = node;
        node.id = IrNodeId(idx);
        self.nodes.push(node);
        IrNodeId(idx)
    }

    fn extract_node(
        &mut self,
        node_id: NodeId,
        in_collapsed_table: bool,
        unrounded_delta: (f32, f32),
    ) -> Option<IrNodeId> {
        let node = self.doc.get_node(node_id)?;
        if !matches!(
            node.data,
            NodeData::Element(_) | NodeData::AnonymousBlock(_)
        ) {
            return None;
        }
        if self.is_hidden(node) || !self.seen_nodes.insert(node_id) {
            return None;
        }

        let layout = *node.final_layout();
        let unrounded = *node.unrounded_layout();
        let mut child_delta = (
            unrounded_delta.0 + (unrounded.location.x - layout.location.x),
            unrounded_delta.1 + (unrounded.location.y - layout.location.y),
        );
        if self
            .break_hints
            .get(&node_id)
            .is_some_and(|h| h.break_before == Some(BreakMode::Page))
        {
            child_delta.1 = 0.0;
        }
        let (bg_color, borders, radii) = extract_box_visuals(node, in_collapsed_table, false);
        let effects = extract_visual_effects(node);
        let hints = self.break_hints.get(&node_id).copied().unwrap_or_default();
        let forced_break_top_margin = if hints.break_before == Some(BreakMode::Page) {
            resolve_forced_break_top_margin(self.doc, node_id)
        } else {
            0.0
        };

        // 1. Inline <svg>
        if node
            .element_data()
            .is_some_and(|el| el.name.local == local_name!("svg"))
        {
            let svg_xml = serialize_svg_xml(self.doc, node_id)?;
            let svg_id = self.svg_sources.len();
            self.svg_sources.push(svg_xml);
            return Some(self.alloc_node(LayoutNode {
                id: IrNodeId(0),
                location_x: layout.location.x,
                location_y: layout.location.y,
                width: layout.size.width,
                height: layout.size.height,
                bg_color,
                borders,
                radii,
                effects,
                break_hints: hints,
                forced_break_top_margin,
                list_marker: None,
                kind: LayoutNodeKind::Svg { svg_id },
            }));
        }

        // 1b. Raster <img>
        if let Some(el) = node.element_data()
            && let Some(raster) = el.raster_image_data()
            && raster.width > 0
            && raster.height > 0
        {
            let image_id = self.raster_images.len();
            self.raster_images.push(RasterImageIr {
                width: raster.width,
                height: raster.height,
                rgba8: Arc::new(raster.data.data().to_vec()),
            });
            let content_inset = EdgeInsetsPx {
                top: layout.border.top + layout.padding.top,
                right: layout.border.right + layout.padding.right,
                bottom: layout.border.bottom + layout.padding.bottom,
                left: layout.border.left + layout.padding.left,
            };
            return Some(self.alloc_node(LayoutNode {
                id: IrNodeId(0),
                location_x: layout.location.x,
                location_y: layout.location.y,
                width: layout.size.width,
                height: layout.size.height,
                bg_color,
                borders,
                radii,
                effects,
                break_hints: hints,
                forced_break_top_margin,
                list_marker: None,
                kind: LayoutNodeKind::RasterImage {
                    image_id,
                    content_inset,
                },
            }));
        }

        // 2. TableRoot (destructure inline without naming private `TableContext`)
        if let Some(el) = node.element_data()
            && let SpecialElementData::TableRoot(table) = &el.special_data
        {
            let extracted = {
                let grid_borrow = table.computed_grid_info.borrow();
                grid_borrow.as_ref().map(|grid| {
                    let collapsed = table.border_collapse == BorderCollapse::Collapse;
                    let gap = table.style.gap.map(|g| g.into_raw().value());
                    let table_styles = node.primary_styles();
                    let collapse_border_color = if collapsed {
                        if let (Some(bs), Some(ts)) =
                            (table.border_style.as_deref(), table_styles.as_ref())
                        {
                            if bs.border_top_style.none_or_hidden() {
                                ColorRgba::TRANSPARENT
                            } else {
                                absolute_to_srgb(
                                    bs.border_top_color.resolve_to_absolute(&ts.clone_color()),
                                )
                            }
                        } else {
                            ColorRgba::TRANSPARENT
                        }
                    } else {
                        ColorRgba::TRANSPARENT
                    };
                    let (
                        outer_hidden_top,
                        outer_hidden_bottom,
                        outer_hidden_left,
                        outer_hidden_right,
                    ) = table_styles
                        .as_ref()
                        .map(|s| {
                            let b = s.get_border();
                            (
                                b.border_top_style == BorderStyle::Hidden,
                                b.border_bottom_style == BorderStyle::Hidden,
                                b.border_left_style == BorderStyle::Hidden,
                                b.border_right_style == BorderStyle::Hidden,
                            )
                        })
                        .unwrap_or((false, false, false, false));

                    ExtractedRawTable {
                        row_tracks: grid
                            .rows
                            .positions
                            .iter()
                            .map(|l| {
                                let h = (l.end - l.start).max(0.0);
                                let h_64 = (h * 64.0).floor() / 64.0;
                                let eff_h = if h_64 > 0.0 { h_64 } else { h };
                                (l.start, l.start + eff_h)
                            })
                            .collect(),
                        col_tracks: grid
                            .columns
                            .positions
                            .iter()
                            .map(|l| (l.start, l.end))
                            .collect(),
                        collapsed,
                        border_x: if collapsed { gap.width } else { 0.0 },
                        border_y: if collapsed { gap.height } else { 0.0 },
                        unrounded_y_delta: child_delta.1,
                        collapse_border_color,
                        outer_hidden_top,
                        outer_hidden_bottom,
                        outer_hidden_left,
                        outer_hidden_right,
                        rows: table
                            .rows
                            .iter()
                            .map(|r| {
                                let group = r
                                    .group
                                    .and_then(|gid| self.doc.get_node(gid))
                                    .and_then(|n| n.primary_styles())
                                    .map(|s| s.clone_display().inside());
                                let group_kind = match group {
                                    Some(DisplayInside::TableHeaderGroup) => {
                                        TableRowGroupKind::Header
                                    }
                                    Some(DisplayInside::TableFooterGroup) => {
                                        TableRowGroupKind::Footer
                                    }
                                    _ => TableRowGroupKind::Body,
                                };
                                let row_bg = bg_for_node(self.doc, r.node_id)
                                    .or_else(|| r.group.and_then(|g| bg_for_node(self.doc, g)))
                                    .unwrap_or(ColorRgba::TRANSPARENT);
                                let row_borders = self
                                    .doc
                                    .get_node(r.node_id)
                                    .map(|rn| extract_box_visuals(rn, !collapsed, collapsed).1)
                                    .unwrap_or(BorderEdges::ZERO);
                                TableRowIr {
                                    node_id: IrNodeId(r.node_id.as_u64() as usize),
                                    group: group_kind,
                                    row_bg,
                                    borders: row_borders,
                                }
                            })
                            .collect(),
                        raw_cells: table
                            .cells
                            .iter()
                            .map(|c| (c.row, c.column, c.node_id))
                            .collect(),
                    }
                })
            };
            if let Some(raw_table) = extracted {
                let table_collapsed = raw_table.collapsed;
                let table_ir = self.extract_table(raw_table);
                let (table_bg, table_borders, table_radii) =
                    extract_box_visuals(node, false, table_collapsed);
                return Some(self.alloc_node(LayoutNode {
                    id: IrNodeId(0),
                    location_x: layout.location.x,
                    location_y: layout.location.y,
                    width: layout.size.width,
                    height: layout.size.height,
                    bg_color: table_bg,
                    borders: table_borders,
                    radii: table_radii,
                    effects,
                    break_hints: hints,
                    forced_break_top_margin,
                    list_marker: None,
                    kind: LayoutNodeKind::Table(table_ir),
                }));
            }
        }

        // 3. Inline root (`parley::Layout`)
        if node.flags.is_inline_root()
            && let Some(el) = node.element_data()
            && let Some(text_layout) = el.inline_layout_data.as_deref()
        {
            let inline_id = self.extract_inline_layout(
                node_id,
                &unrounded,
                text_layout,
                in_collapsed_table,
                child_delta,
            );
            let baseline_y = self
                .first_baseline_in_inline(inline_id)
                .unwrap_or(unrounded.border.top + unrounded.padding.top + child_delta.1);
            let list_marker = self.extract_list_marker(
                node_id,
                node,
                baseline_y,
                in_collapsed_table,
                child_delta.0,
            );
            return Some(self.alloc_node(LayoutNode {
                id: IrNodeId(0),
                location_x: layout.location.x,
                location_y: layout.location.y,
                width: layout.size.width,
                height: layout.size.height,
                bg_color,
                borders,
                radii,
                effects,
                break_hints: hints,
                forced_break_top_margin,
                list_marker,
                kind: LayoutNodeKind::InlineRoot { inline_id },
            }));
        }

        // 4. Container (`Block` vs `Flex`/`Grid`)
        let paints_own_box = !node.is_inline_with_only_block_children();
        let is_flex_or_grid = is_flex_or_grid_node(node);
        let raw_children: Vec<NodeId> = node
            .layout_children
            .borrow()
            .as_ref()
            .map(|c| c.iter().copied().collect())
            .unwrap_or_default();

        let mut children = Vec::with_capacity(raw_children.len());
        for cid in raw_children {
            if let Some(child_ir) = self.extract_node(cid, in_collapsed_table, child_delta) {
                children.push(child_ir);
            }
        }

        let baseline_y = children
            .iter()
            .find_map(|&cid| self.first_baseline_in_subtree(cid))
            .unwrap_or(unrounded.border.top + unrounded.padding.top + child_delta.1);
        let list_marker =
            self.extract_list_marker(node_id, node, baseline_y, in_collapsed_table, child_delta.0);

        let kind = if is_flex_or_grid {
            LayoutNodeKind::FlexOrGrid {
                children,
                paints_own_box,
            }
        } else {
            LayoutNodeKind::Block {
                children,
                paints_own_box,
            }
        };

        Some(self.alloc_node(LayoutNode {
            id: IrNodeId(0),
            location_x: layout.location.x,
            location_y: layout.location.y,
            width: layout.size.width,
            height: layout.size.height,
            bg_color,
            borders,
            radii,
            effects,
            break_hints: hints,
            forced_break_top_margin,
            list_marker,
            kind,
        }))
    }

    fn first_baseline_in_inline(&self, inline_id: usize) -> Option<f32> {
        let inline = self.inline_layouts.get(inline_id)?;
        let line = inline.lines.first()?;
        let run = line.runs.first()?;
        Some(inline.text_offset_y + run.baseline_y)
    }

    fn first_baseline_in_subtree(&self, node_ir_id: IrNodeId) -> Option<f32> {
        let node = self.nodes.get(node_ir_id.0)?;
        let rel_baseline = match &node.kind {
            LayoutNodeKind::InlineRoot { inline_id } => {
                self.first_baseline_in_inline(*inline_id)?
            }
            LayoutNodeKind::Block { children, .. }
            | LayoutNodeKind::FlexOrGrid { children, .. } => children
                .iter()
                .find_map(|&cid| self.first_baseline_in_subtree(cid))?,
            LayoutNodeKind::Svg { .. }
            | LayoutNodeKind::RasterImage { .. }
            | LayoutNodeKind::Table(_) => return None,
        };
        Some(node.location_y + rel_baseline)
    }

    fn extract_list_marker(
        &mut self,
        node_id: NodeId,
        node: &Node,
        baseline_y: f32,
        in_collapsed_table: bool,
        subpixel_offset_x: f32,
    ) -> Option<ListMarkerIr> {
        let el = node.element_data()?;
        let list_data = el.list_item_data.as_deref()?;
        if !matches!(list_data.position, ListItemLayoutPosition::Outside(_)) {
            return None;
        }
        let styles = node.primary_styles()?;
        let color = absolute_to_srgb(styles.clone_color());
        if !color.is_visible() {
            return None;
        }
        let font_size_px = styles.get_font().font_size.computed_size().px().max(1.0);

        let kind = match (&list_data.marker, &list_data.position) {
            (Marker::Char(ch), _) => {
                let shape = match ch {
                    '◦' => BulletShape::Circle,
                    '▪' | '□' => BulletShape::Square,
                    _ => BulletShape::Disc,
                };
                ListMarkerKindIr::Bullet(shape)
            }
            (Marker::String(text), ListItemLayoutPosition::Outside(parley_layout)) => {
                let inline_id = self.extract_parley_layout(
                    node_id,
                    parley_layout,
                    text.as_str(),
                    subpixel_offset_x,
                    0.0,
                    0.0,
                    in_collapsed_table,
                    (subpixel_offset_x, 0.0),
                );
                let width = parley_layout.full_width().max(parley_layout.width());
                ListMarkerKindIr::Text { inline_id, width }
            }
            (Marker::String(_), ListItemLayoutPosition::Inside) => return None,
        };

        Some(ListMarkerIr {
            kind,
            color,
            font_size_px,
            baseline_y,
        })
    }

    fn extract_inline_layout(
        &mut self,
        node_id: NodeId,
        layout: &taffy::Layout,
        text_layout: &TextLayout,
        in_collapsed_table: bool,
        unrounded_delta: (f32, f32),
    ) -> usize {
        let pt = layout.border.top + layout.padding.top;
        let pl = layout.border.left + layout.padding.left;
        let pb = layout.border.bottom + layout.padding.bottom;
        let text_offset_x = unrounded_delta.0 + pl + text_layout.content_box_subpixel_offset.x;
        let text_offset_y = unrounded_delta.1
            + pt
            + text_layout.content_box_subpixel_offset.y
            + text_layout.block_offset;

        self.extract_parley_layout(
            node_id,
            &text_layout.layout,
            &text_layout.text,
            text_offset_x,
            text_offset_y,
            pb,
            in_collapsed_table,
            unrounded_delta,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn extract_parley_layout(
        &mut self,
        node_id: NodeId,
        parley_layout: &parley::Layout<blitz_dom::node::TextBrush>,
        full_text: &str,
        text_offset_x: f32,
        text_offset_y: f32,
        padding_bottom: f32,
        in_collapsed_table: bool,
        unrounded_delta: (f32, f32),
    ) -> usize {
        let mut lines = Vec::new();
        let mut unquantized_line_y = 0.0_f32;

        for line in parley_layout.lines() {
            let m = line.metrics();
            // Recover subpixel line progression when Parley quantizes line tops locally,
            // while resyncing if a float clearance jump occurred (> 1.25px divergence).
            if (m.block_min_coord - unquantized_line_y).abs() > 1.25 {
                unquantized_line_y = m.block_min_coord;
            }
            let line_y_shift = unquantized_line_y - m.block_min_coord;
            let shifted_min_coord = unquantized_line_y;
            let shifted_max_coord = if m.line_height.is_finite() && m.line_height > 0.0 {
                unquantized_line_y + m.line_height
            } else {
                m.block_max_coord + line_y_shift
            };
            let mut span_backgrounds = Vec::new();
            let mut runs = Vec::new();
            let mut inline_boxes = Vec::new();

            for item in line.items() {
                let glyph_run = match item {
                    PositionedLayoutItem::InlineBox(ibox) => {
                        if let Some(child_ir) = self.extract_node(
                            NodeId::from_u64(ibox.id),
                            in_collapsed_table,
                            unrounded_delta,
                        ) {
                            inline_boxes.push(child_ir);
                        }
                        continue;
                    }
                    PositionedLayoutItem::GlyphRun(glyph_run) => glyph_run,
                };
                let span_id = glyph_run.style().brush.id;
                if span_id != node_id
                    && let Some(span_styles) =
                        self.doc.get_node(span_id).and_then(|n| n.primary_styles())
                {
                    let current = span_styles.clone_color();
                    let bg = absolute_to_srgb(
                        span_styles
                            .get_background()
                            .background_color
                            .resolve_to_absolute(&current),
                    );
                    if bg.is_visible() {
                        let fm = glyph_run.run().font_metrics();
                        span_backgrounds.push(InlineSpanBgIr {
                            x: glyph_run.offset(),
                            y: glyph_run.baseline() - fm.ascent + line_y_shift,
                            w: glyph_run.advance(),
                            h: fm.ascent + fm.descent,
                            color: bg,
                        });
                    }
                }

                let run = glyph_run.run();
                let font_size = run.font_size();
                if !font_size.is_finite() || font_size <= 0.0 {
                    continue;
                }

                let text_color = self
                    .doc
                    .get_node(span_id)
                    .and_then(|n| n.primary_styles())
                    .map(|s| absolute_to_srgb(s.clone_color()))
                    .unwrap_or(ColorRgba::BLACK);
                if !text_color.is_visible() {
                    continue;
                }

                let font = run.font();
                let (bytes_arc, blob_id) = font.data.clone().into_raw_parts();
                let normalized_coords: Vec<i16> = run
                    .normalized_coords()
                    .iter()
                    .map(|c| c.to_bits())
                    .collect();
                let synthesis = run.synthesis();
                let synthesis_coords: Vec<([u8; 4], f32)> = synthesis
                    .variation_settings()
                    .iter()
                    .map(|(t, v)| (t.into_bytes(), *v))
                    .collect();

                let font_ref = FontBlobRef {
                    blob_id,
                    bytes: SharedFontBytes(bytes_arc),
                    face_index: font.index,
                    normalized_coords,
                    synthesis_coords,
                    skew_deg: synthesis.skew(),
                    embolden: synthesis.embolden(),
                };

                if self.margin_font_fallback.is_none() {
                    self.margin_font_fallback = Some(FontBlobRef {
                        blob_id: font_ref.blob_id,
                        bytes: font_ref.bytes.clone(),
                        face_index: font_ref.face_index,
                        normalized_coords: Vec::new(),
                        synthesis_coords: Vec::new(),
                        skew_deg: None,
                        embolden: false,
                    });
                }

                let run_range = run.text_range();
                let safe_start = run_range.start.min(full_text.len());
                let safe_end = run_range.end.min(full_text.len()).max(safe_start);
                let run_text = &full_text[safe_start..safe_end];

                let mut glyphs = Vec::new();
                for cluster in run.visual_clusters() {
                    let cr = cluster.text_range();
                    let rel_start = cr.start.saturating_sub(safe_start).min(run_text.len());
                    let rel_end = cr
                        .end
                        .saturating_sub(safe_start)
                        .min(run_text.len())
                        .max(rel_start);
                    let is_ignorable_for_notdef =
                        cluster.is_space_or_nbsp() || cluster.is_hard_line_break();
                    let cluster_char = run_text
                        .get(rel_start..rel_end)
                        .and_then(|s| s.chars().next());

                    for g in cluster.glyphs() {
                        let is_missing = g.id == 0 && !is_ignorable_for_notdef;
                        glyphs.push(ShapedGlyphIr {
                            id: g.id,
                            x_advance_em: sanitize_finite(g.advance / font_size),
                            x_offset_em: sanitize_finite(g.x / font_size),
                            y_offset_em: sanitize_finite(g.y / font_size),
                            text_range: rel_start..rel_end,
                            is_missing,
                            sample_char: is_missing.then_some(cluster_char).flatten(),
                        });
                    }
                }

                if glyphs.is_empty() {
                    continue;
                }

                runs.push(InlineRunIr {
                    font: font_ref,
                    font_size,
                    color: text_color,
                    offset_x: glyph_run.offset(),
                    baseline_y: glyph_run.baseline() + line_y_shift,
                    advance: glyph_run.advance(),
                    text: run_text.to_string(),
                    glyphs,
                });
            }

            lines.push(InlineLineIr {
                block_min_coord: shifted_min_coord,
                block_max_coord: shifted_max_coord,
                span_backgrounds,
                runs,
                inline_boxes,
            });
            if m.line_height.is_finite() && m.line_height > 0.0 {
                let step_64 = (m.line_height * 64.0).floor() / 64.0;
                unquantized_line_y += if step_64 > 0.0 {
                    step_64
                } else {
                    m.line_height
                };
            }
        }

        let inline_id = self.inline_layouts.len();
        self.inline_layouts.push(InlineLayoutIr {
            lines,
            text_offset_x,
            text_offset_y,
            padding_bottom,
        });
        inline_id
    }

    fn extract_table(&mut self, raw: ExtractedRawTable) -> TableLayoutIr {
        let num_rows = raw.rows.len().max(raw.row_tracks.len());
        let num_cols = raw.col_tracks.len();
        let mut cells = Vec::with_capacity(raw.raw_cells.len());
        for (row_index, col_start, cell_id) in raw.raw_cells {
            let Some(cell_node) = self.doc.get_node(cell_id) else {
                continue;
            };
            let mut cl = *cell_node.final_layout();
            let u = cell_node.unrounded_layout();
            cl.location.y = u.location.y;
            let h_64 = (u.size.height * 64.0).floor() / 64.0;
            cl.size.height = if h_64 > 0.0 { h_64 } else { u.size.height };
            cl.padding = u.padding;
            cl.border = u.border;
            if raw.collapsed {
                cl.location.x = u.location.x;
                cl.size.width = u.size.width;
            }
            let (col_span, row_span) = cell_node
                .element_data()
                .map(|el| {
                    let cs = el
                        .attr(local_name!("colspan"))
                        .and_then(|v| v.parse::<u16>().ok())
                        .unwrap_or(1)
                        .max(1);
                    let rs = el
                        .attr(local_name!("rowspan"))
                        .and_then(|v| v.parse::<u16>().ok())
                        .unwrap_or(1)
                        .max(1);
                    (cs, rs)
                })
                .unwrap_or((1, 1));
            let col_span = col_span.min((num_cols as u16).saturating_sub(col_start).max(1));
            let row_span = row_span.min((num_rows as u16).saturating_sub(row_index).max(1));

            let (bg_color, borders, radii) = extract_box_visuals(cell_node, false, raw.collapsed);
            let cell_effects = extract_visual_effects(cell_node);
            let comp = self
                .compensated_paddings
                .get(&cell_id)
                .copied()
                .unwrap_or([0.0; 4]);

            let (content, content_offset_x, content_offset_y) = if cell_node.flags.is_inline_root()
                && let Some(el) = cell_node.element_data()
                && let Some(text_layout) = el.inline_layout_data.as_deref()
            {
                let pt = cl.border.top + cl.padding.top;
                let pl = cl.border.left + cl.padding.left;
                let offset_x = pl + comp[3] + text_layout.content_box_subpixel_offset.x;
                let offset_y = pt
                    + comp[0]
                    + text_layout.content_box_subpixel_offset.y
                    + text_layout.block_offset;
                let inline_id = self.extract_inline_layout(
                    cell_id,
                    &cl,
                    text_layout,
                    raw.collapsed,
                    (0.0, 0.0),
                );
                (TableCellContent::Inline(inline_id), offset_x, offset_y)
            } else {
                let raw_children: Vec<NodeId> = cell_node
                    .layout_children
                    .borrow()
                    .as_ref()
                    .map(|c| c.iter().copied().collect())
                    .unwrap_or_default();
                let mut children = Vec::with_capacity(raw_children.len());
                for cid in raw_children {
                    if let Some(child_ir) = self.extract_node(cid, raw.collapsed, (0.0, 0.0)) {
                        children.push(child_ir);
                    }
                }
                (TableCellContent::Blocks(children), comp[3], comp[0])
            };

            // Allocate placeholder LayoutNode entry so every cell has a valid IrNodeId
            let ir_cell_id = self.alloc_node(LayoutNode {
                id: IrNodeId(0),
                location_x: cl.location.x,
                location_y: cl.location.y,
                width: cl.size.width,
                height: cl.size.height,
                bg_color,
                borders,
                radii,
                effects: NodeVisualEffects::default(),
                break_hints: NodeBreakHints::default(),
                forced_break_top_margin: 0.0,
                list_marker: None,
                kind: LayoutNodeKind::Block {
                    children: Vec::new(),
                    paints_own_box: true,
                },
            });

            cells.push(TableCellIr {
                node_id: ir_cell_id,
                row_index,
                col_start,
                col_span,
                row_span,
                x: cl.location.x,
                y: cl.location.y,
                width: cl.size.width,
                height: cl.size.height,
                bg_color,
                borders,
                radii,
                effects: cell_effects,
                content,
                content_offset_x,
                content_offset_y,
            });
        }

        let mut row_tracks: Vec<(f32, f32)> = raw
            .row_tracks
            .iter()
            .map(|&(s, e)| {
                if raw.collapsed {
                    (s, e)
                } else {
                    (s.round(), e.round())
                }
            })
            .collect();
        let mut row_seen = vec![false; row_tracks.len()];
        for c in &cells {
            let r = c.row_index as usize;
            if r < row_tracks.len() && c.row_span == 1 {
                let y0 = c.y;
                let y1 = c.y + c.height;
                if !row_seen[r] {
                    row_tracks[r] = (y0, y1);
                    row_seen[r] = true;
                } else {
                    row_tracks[r].0 = row_tracks[r].0.min(y0);
                    row_tracks[r].1 = row_tracks[r].1.max(y1);
                }
            }
        }

        let mut col_tracks: Vec<(f32, f32)> = raw
            .col_tracks
            .iter()
            .map(|&(s, e)| {
                if raw.collapsed {
                    (s, e)
                } else {
                    (s.round(), e.round())
                }
            })
            .collect();
        let mut col_seen = vec![false; col_tracks.len()];
        for c in &cells {
            let cs = c.col_start as usize;
            if cs < col_tracks.len() && c.col_span == 1 {
                let x0 = c.x;
                let x1 = c.x + c.width;
                if !col_seen[cs] {
                    col_tracks[cs] = (x0, x1);
                    col_seen[cs] = true;
                } else {
                    col_tracks[cs].0 = col_tracks[cs].0.min(x0);
                    col_tracks[cs].1 = col_tracks[cs].1.max(x1);
                }
            }
        }

        TableLayoutIr {
            row_tracks,
            col_tracks,
            collapsed: raw.collapsed,
            border_x: raw.border_x,
            border_y: raw.border_y,
            unrounded_y_delta: raw.unrounded_y_delta,
            collapse_border_color: raw.collapse_border_color,
            outer_hidden_top: raw.outer_hidden_top,
            outer_hidden_bottom: raw.outer_hidden_bottom,
            outer_hidden_left: raw.outer_hidden_left,
            outer_hidden_right: raw.outer_hidden_right,
            rows: raw.rows,
            cells,
        }
    }
}

struct ExtractedRawTable {
    row_tracks: Vec<(f32, f32)>,
    col_tracks: Vec<(f32, f32)>,
    collapsed: bool,
    border_x: f32,
    border_y: f32,
    unrounded_y_delta: f32,
    collapse_border_color: ColorRgba,
    outer_hidden_top: bool,
    outer_hidden_bottom: bool,
    outer_hidden_left: bool,
    outer_hidden_right: bool,
    rows: Vec<TableRowIr>,
    raw_cells: Vec<(u16, u16, NodeId)>,
}

fn sanitize_finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

fn bg_for_node(doc: &BaseDocument, nid: NodeId) -> Option<ColorRgba> {
    let n = doc.get_node(nid)?;
    let s = n.primary_styles()?;
    let c = absolute_to_srgb(
        s.get_background()
            .background_color
            .resolve_to_absolute(&s.clone_color()),
    );
    c.is_visible().then_some(c)
}

fn extract_box_visuals(
    node: &Node,
    skip_own_borders: bool,
    use_stylo_border_widths: bool,
) -> (ColorRgba, BorderEdges, CornerRadii) {
    let Some(styles) = node.primary_styles() else {
        return (
            ColorRgba::TRANSPARENT,
            BorderEdges::ZERO,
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
        BorderEdges::ZERO
    } else {
        let map_style = |st: BorderStyle| -> BorderStyleKind {
            match st {
                BorderStyle::None => BorderStyleKind::None,
                BorderStyle::Hidden => BorderStyleKind::Hidden,
                BorderStyle::Dashed => BorderStyleKind::Dashed,
                BorderStyle::Dotted => BorderStyleKind::Dotted,
                _ => BorderStyleKind::Solid,
            }
        };
        let side_w =
            |st: BorderStyle, layout_w: f32, stylo_w: &style::values::computed::BorderSideWidth| {
                if st.none_or_hidden() {
                    0.0
                } else if use_stylo_border_widths {
                    stylo_w.0.to_f32_px()
                } else {
                    layout_w
                }
            };
        let side_color = |c: &style::values::computed::Color, st: BorderStyle| {
            if st.none_or_hidden() {
                ColorRgba::TRANSPARENT
            } else {
                absolute_to_srgb(c.resolve_to_absolute(&current_color))
            }
        };
        BorderEdges {
            top_w: side_w(
                b_style.border_top_style,
                layout.border.top,
                &b_style.border_top_width,
            ),
            right_w: side_w(
                b_style.border_right_style,
                layout.border.right,
                &b_style.border_right_width,
            ),
            bottom_w: side_w(
                b_style.border_bottom_style,
                layout.border.bottom,
                &b_style.border_bottom_width,
            ),
            left_w: side_w(
                b_style.border_left_style,
                layout.border.left,
                &b_style.border_left_width,
            ),
            top_style: map_style(b_style.border_top_style),
            right_style: map_style(b_style.border_right_style),
            bottom_style: map_style(b_style.border_bottom_style),
            left_style: map_style(b_style.border_left_style),
            top_color: side_color(&b_style.border_top_color, b_style.border_top_style),
            right_color: side_color(&b_style.border_right_color, b_style.border_right_style),
            bottom_color: side_color(&b_style.border_bottom_color, b_style.border_bottom_style),
            left_color: side_color(&b_style.border_left_color, b_style.border_left_style),
        }
    };

    let w = style::values::computed::CSSPixelLength::new(layout.size.width.max(0.0));
    let h = style::values::computed::CSSPixelLength::new(layout.size.height.max(0.0));
    let resolve_r = |r: &style::values::computed::BorderCornerRadius| -> (f32, f32) {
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

fn is_flex_or_grid_node(node: &blitz_dom::Node) -> bool {
    node.primary_styles().is_some_and(|s| {
        let d = s.clone_display().inside();
        matches!(d, DisplayInside::Flex | DisplayInside::Grid)
    })
}

fn resolve_forced_break_top_margin(doc: &BaseDocument, node_id: NodeId) -> f32 {
    let mut max_pos = 0.0_f32;
    let mut min_neg = 0.0_f32;
    let mut cur_id = Some(node_id);
    for _ in 0..16 {
        let Some(id) = cur_id else {
            break;
        };
        let Some(node) = doc.get_node(id) else {
            break;
        };
        let layout = node.final_layout();
        let m_top = layout.margin.top;
        if m_top > 0.0 {
            max_pos = max_pos.max(m_top);
        } else if m_top < 0.0 {
            min_neg = min_neg.min(m_top);
        }
        if layout.border.top > 0.0
            || layout.padding.top > 0.0
            || is_flex_or_grid_node(node)
            || node.flags.is_table_root()
            || node.flags.is_inline_root()
            || node.primary_styles().is_some_and(|s| {
                let b = s.get_box();
                !matches!(b.overflow_x, Overflow::Visible)
                    || !matches!(b.overflow_y, Overflow::Visible)
            })
        {
            break;
        }
        cur_id = node.layout_children.borrow().as_ref().and_then(|children| {
            children.iter().copied().find(|&cid| {
                doc.get_node(cid).is_some_and(|cn| {
                    matches!(cn.data, NodeData::Element(_) | NodeData::AnonymousBlock(_))
                })
            })
        });
    }
    (max_pos + min_neg).max(0.0)
}

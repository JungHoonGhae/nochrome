use std::collections::HashMap;

use blitz_dom::node::{SpecialElementData, TextLayout};
use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeData, NodeId, local_name};
use nochrome_ir::{
    BorderEdges, ColorRgba, CornerRadii, DocumentMetadataIr, FontBlobRef, InlineLayoutIr,
    InlineLineIr, InlineRunIr, InlineSpanBgIr, IrNodeId, LayoutDocument, LayoutNode,
    LayoutNodeKind, NodeBreakHints, NodeVisualEffects, PageRuleSet, ShapedGlyphIr, SharedFontBytes,
    TableCellContent, TableCellIr, TableLayoutIr, TableRowGroupKind, TableRowIr,
};
use parley::PositionedLayoutItem;
use parley::fontique::{
    Attributes as FontAttributes, FallbackKey, FontStyle, FontWeight, FontWidth, GenericFamily,
    QueryFamily, QueryFont, QueryStatus, Script,
};
use style::computed_values::border_collapse::T as BorderCollapse;
use style::computed_values::visibility::T as Visibility;
use style::values::computed::BorderStyle;
use style::values::specified::box_::DisplayInside;
use taffy::Display;

use crate::color::absolute_to_srgb;
use crate::fonts::FontRegistry;
use crate::paint_extract::extract_visual_effects;
use crate::svg_sizing::serialize_svg_xml;

pub(crate) fn extract_layout_document(
    doc: &BaseDocument,
    mut page_rules: PageRuleSet,
    break_hints: &HashMap<NodeId, NodeBreakHints>,
    fonts: &FontRegistry,
) -> LayoutDocument {
    let mut extractor = Extractor {
        doc,
        break_hints,
        nodes: Vec::new(),
        inline_layouts: Vec::new(),
        svg_sources: Vec::new(),
        margin_font_fallback: fonts.fallback_sans_blob(),
    };

    let metadata = extract_metadata(doc);
    let root_blitz_id = doc.root_element().id;
    let root = extractor.extract_node(root_blitz_id, false);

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

fn collect_body_font_families(doc: &BaseDocument) -> Vec<String> {
    let mut stack = vec![doc.root_element().id];
    while let Some(nid) = stack.pop() {
        let Some(node) = doc.get_node(nid) else {
            continue;
        };
        if let Some(el) = node.element_data()
            && el.name.local == local_name!("body")
            && let Some(styles) = node.primary_styles()
        {
            use style::values::computed::font::SingleFontFamily;
            return styles
                .get_font()
                .font_family
                .families
                .list
                .iter()
                .map(|f| match f {
                    SingleFontFamily::FamilyName(name) => name.name.to_string(),
                    SingleFontFamily::Generic(g) => format!("{g:?}").to_ascii_lowercase(),
                })
                .collect();
        }
        stack.extend(node.children.iter().copied());
    }
    Vec::new()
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
    let body_families = collect_body_font_families(doc);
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
            &body_families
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
        q_families.push(QueryFamily::Generic(GenericFamily::SansSerif));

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
    nodes: Vec<LayoutNode>,
    inline_layouts: Vec<InlineLayoutIr>,
    svg_sources: Vec<String>,
    margin_font_fallback: Option<FontBlobRef>,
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

    fn extract_node(&mut self, node_id: NodeId, in_collapsed_table: bool) -> Option<IrNodeId> {
        let node = self.doc.get_node(node_id)?;
        if !matches!(
            node.data,
            NodeData::Element(_) | NodeData::AnonymousBlock(_)
        ) {
            return None;
        }
        if self.is_hidden(node) {
            return None;
        }

        let layout = *node.final_layout();
        let (bg_color, borders, radii) = extract_box_visuals(node, in_collapsed_table);
        let effects = extract_visual_effects(node);
        let hints = self.break_hints.get(&node_id).copied().unwrap_or_default();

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
                kind: LayoutNodeKind::Svg { svg_id },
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
                            .map(|l| (l.start, l.end))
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
                                TableRowIr {
                                    node_id: IrNodeId(r.node_id.as_u64() as usize),
                                    group: group_kind,
                                    row_bg,
                                }
                            })
                            .collect(),
                        raw_cells: table.cells.iter().map(|c| (c.row, c.node_id)).collect(),
                    }
                })
            };
            if let Some(raw_table) = extracted {
                let table_ir = self.extract_table(raw_table);
                let (table_bg, table_borders, table_radii) = extract_box_visuals(node, false);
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
                    kind: LayoutNodeKind::Table(table_ir),
                }));
            }
        }

        // 3. Inline root (`parley::Layout`)
        if node.flags.is_inline_root()
            && let Some(el) = node.element_data()
            && let Some(text_layout) = el.inline_layout_data.as_deref()
        {
            let inline_id = self.extract_inline_layout(node_id, &layout, text_layout);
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
                kind: LayoutNodeKind::InlineRoot { inline_id },
            }));
        }

        // 4. Container (`Block` vs `Flex`/`Grid`)
        let paints_own_box = !node.is_inline_with_only_block_children();
        let is_flex_or_grid = node.primary_styles().is_some_and(|s| {
            let d = s.clone_display().inside();
            matches!(d, DisplayInside::Flex | DisplayInside::Grid)
        });
        let raw_children: Vec<NodeId> = node
            .layout_children
            .borrow()
            .as_ref()
            .map(|c| c.iter().copied().collect())
            .unwrap_or_default();

        let mut children = Vec::with_capacity(raw_children.len());
        for cid in raw_children {
            if let Some(child_ir) = self.extract_node(cid, in_collapsed_table) {
                children.push(child_ir);
            }
        }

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
            kind,
        }))
    }

    fn extract_inline_layout(
        &mut self,
        node_id: NodeId,
        layout: &taffy::Layout,
        text_layout: &TextLayout,
    ) -> usize {
        let pt = layout.border.top + layout.padding.top;
        let pl = layout.border.left + layout.padding.left;
        let pb = layout.border.bottom + layout.padding.bottom;
        let text_offset_x = pl + text_layout.content_box_subpixel_offset.x;
        let text_offset_y =
            pt + text_layout.content_box_subpixel_offset.y + text_layout.block_offset;

        let full_text = &text_layout.text;
        let mut lines = Vec::new();

        for line in text_layout.layout.lines() {
            let m = line.metrics();
            let mut span_backgrounds = Vec::new();
            let mut runs = Vec::new();

            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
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
                            y: glyph_run.baseline() - fm.ascent,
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
                    baseline_y: glyph_run.baseline(),
                    advance: glyph_run.advance(),
                    text: run_text.to_string(),
                    glyphs,
                });
            }

            lines.push(InlineLineIr {
                block_min_coord: m.block_min_coord,
                block_max_coord: m.block_max_coord,
                span_backgrounds,
                runs,
            });
        }

        let inline_id = self.inline_layouts.len();
        self.inline_layouts.push(InlineLayoutIr {
            lines,
            text_offset_x,
            text_offset_y,
            padding_bottom: pb,
        });
        inline_id
    }

    fn extract_table(&mut self, raw: ExtractedRawTable) -> TableLayoutIr {
        let mut cells = Vec::with_capacity(raw.raw_cells.len());
        for (row_index, cell_id) in raw.raw_cells {
            let Some(cell_node) = self.doc.get_node(cell_id) else {
                continue;
            };
            let cl = *cell_node.final_layout();
            let (bg_color, borders, radii) = extract_box_visuals(cell_node, raw.collapsed);
            let cell_effects = extract_visual_effects(cell_node);

            let (content, content_offset_x, content_offset_y) = if cell_node.flags.is_inline_root()
                && let Some(el) = cell_node.element_data()
                && let Some(text_layout) = el.inline_layout_data.as_deref()
            {
                let pt = cl.border.top + cl.padding.top;
                let pl = cl.border.left + cl.padding.left;
                let offset_x = pl + text_layout.content_box_subpixel_offset.x;
                let offset_y =
                    pt + text_layout.content_box_subpixel_offset.y + text_layout.block_offset;
                let inline_id = self.extract_inline_layout(cell_id, &cl, text_layout);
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
                    if let Some(child_ir) = self.extract_node(cid, raw.collapsed) {
                        children.push(child_ir);
                    }
                }
                (TableCellContent::Blocks(children), 0.0, 0.0)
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
                kind: LayoutNodeKind::Block {
                    children: Vec::new(),
                    paints_own_box: true,
                },
            });

            cells.push(TableCellIr {
                node_id: ir_cell_id,
                row_index,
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

        TableLayoutIr {
            row_tracks: raw.row_tracks,
            col_tracks: raw.col_tracks,
            collapsed: raw.collapsed,
            border_x: raw.border_x,
            border_y: raw.border_y,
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
    collapse_border_color: ColorRgba,
    outer_hidden_top: bool,
    outer_hidden_bottom: bool,
    outer_hidden_left: bool,
    outer_hidden_right: bool,
    rows: Vec<TableRowIr>,
    raw_cells: Vec<(u16, NodeId)>,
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
        let side_color = |c: &style::values::computed::Color, st: BorderStyle| {
            if st.none_or_hidden() {
                ColorRgba::TRANSPARENT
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

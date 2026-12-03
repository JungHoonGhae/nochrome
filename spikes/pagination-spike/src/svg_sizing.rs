#[cfg(not(feature = "blitz-svg"))]
use blitz_dom::{CopyStyleGetters, NodeData};
use blitz_dom::{BaseDocument, NodeId, QualName, local_name, ns};

#[derive(Debug, Clone)]
pub struct SvgInspectRecord {
    pub node_id: NodeId,
    pub id_attr: Option<String>,
    pub had_width_attr: bool,
    pub had_height_attr: bool,
    pub view_box: Option<(f32, f32, f32, f32)>,
    pub injected_style: Option<String>,
    pub resolved_size: Option<(f32, f32)>,
}

fn parse_view_box(raw: &str) -> Option<(f32, f32, f32, f32)> {
    let nums: Vec<f32> = raw
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f32>().ok())
        .collect();
    if nums.len() == 4 && nums[2] > 0.0 && nums[3] > 0.0 {
        Some((nums[0], nums[1], nums[2], nums[3]))
    } else {
        None
    }
}

/// Inspect `<svg>` nodes before `doc.resolve()` and, when `apply_shim` is true
/// (used when `blitz-dom`'s `svg` feature is disabled), inject intrinsic `aspect-ratio`
/// or `width`/`height` hints derived from `viewBox` so Taffy computes accurate replaced
/// dimensions without compiling `usvg 0.50` into `blitz-dom`.
pub fn prepare_svg_sizing(doc: &mut BaseDocument, apply_shim: bool) -> Vec<SvgInspectRecord> {
    let mut targets: Vec<(
        NodeId,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<(f32, f32, f32, f32)>,
        Option<String>,
    )> = Vec::new();
    let mut stack = vec![doc.root_node().id];
    while let Some(nid) = stack.pop() {
        let Some(node) = doc.get_node(nid) else {
            continue;
        };
        if let Some(el) = node.element_data()
            && el.name.local == local_name!("svg")
        {
            let id_attr = el.attr(local_name!("id")).map(ToString::to_string);
            let width_attr = el.attr(local_name!("width")).map(ToString::to_string);
            let height_attr = el.attr(local_name!("height")).map(ToString::to_string);
            let view_box = el.attr(local_name!("viewBox")).and_then(parse_view_box);
            let style_attr = el.attr(local_name!("style")).map(ToString::to_string);
            targets.push((nid, id_attr, width_attr, height_attr, view_box, style_attr));
        }
        stack.extend(node.children.iter().copied());
    }
    targets.reverse();

    let mut records = Vec::with_capacity(targets.len());
    let style_name = QualName::new(None, ns!(), local_name!("style"));

    for (nid, id_attr, width_attr, height_attr, view_box, style_attr) in targets {
        let mut injected_style = None;
        if apply_shim
            && let Some((_, _, vb_w, vb_h)) = view_box
            && (width_attr.is_none() || height_attr.is_none())
        {
            let style_lower = style_attr.as_deref().unwrap_or("").to_ascii_lowercase();
            let has_css_w = width_attr.is_some() || style_lower.contains("width:");
            let has_css_h = height_attr.is_some() || style_lower.contains("height:");

            let mut addition = String::new();
            if !style_lower.contains("aspect-ratio:") {
                addition.push_str(&format!("aspect-ratio: {vb_w} / {vb_h};"));
            }
            if !has_css_w && !has_css_h {
                addition.push_str(&format!("width: {vb_w}px; height: {vb_h}px;"));
            }

            if !addition.is_empty() {
                let next_style = match &style_attr {
                    Some(prev) if !prev.trim().is_empty() => {
                        let sep = if prev.trim_end().ends_with(';') {
                            " "
                        } else {
                            "; "
                        };
                        format!("{prev}{sep}{addition}")
                    }
                    _ => addition.clone(),
                };
                doc.mutate()
                    .set_attribute(nid, style_name.clone(), &next_style);
                injected_style = Some(addition);
            }
        }

        records.push(SvgInspectRecord {
            node_id: nid,
            id_attr,
            had_width_attr: width_attr.is_some(),
            had_height_attr: height_attr.is_some(),
            view_box,
            injected_style,
            resolved_size: None,
        });
    }

    records
}

/// Capture Taffy-resolved `(width, height)` for each inspected `<svg>` after `doc.resolve()`.
pub fn record_svg_resolved_sizes(doc: &BaseDocument, records: &mut [SvgInspectRecord]) {
    for rec in records {
        if let Some(node) = doc.get_node(rec.node_id) {
            let sz = node.final_layout().size;
            rec.resolved_size = Some((sz.width, sz.height));
        }
    }
}

/// Serialize an inline `<svg>` DOM subtree into standalone XML for `krilla-svg` / `usvg`.
///
/// NOTE: `blitz-dom 0.3.0-beta.6` gates `Node::svg_source()` behind `#[cfg(feature = "svg")]`.
/// Providing this minimal standalone XML serializer avoids pulling `usvg 0.50` into `blitz-dom`
/// when `svg` feature is turned off.
pub fn serialize_svg_xml(doc: &BaseDocument, node_id: NodeId) -> Option<String> {
    #[cfg(feature = "blitz-svg")]
    {
        return doc.get_node(node_id).map(|n| n.svg_source());
    }

    #[cfg(not(feature = "blitz-svg"))]
    {
        fn escape_attr(s: &str, out: &mut String) {
            for ch in s.chars() {
                match ch {
                    '&' => out.push_str("&amp;"),
                    '"' => out.push_str("&quot;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    _ => out.push(ch),
                }
            }
        }

        fn escape_text(s: &str, out: &mut String) {
            for ch in s.chars() {
                match ch {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    _ => out.push(ch),
                }
            }
        }

        fn write_node(doc: &BaseDocument, nid: NodeId, is_root: bool, out: &mut String) {
            let Some(node) = doc.get_node(nid) else {
                return;
            };
            match &node.data {
                NodeData::Element(el) => {
                    let tag = el.name.local.as_ref();
                    out.push('<');
                    out.push_str(tag);
                    let mut has_xmlns = false;
                    let current_color = node
                        .primary_styles()
                        .map(|s| {
                            let c = crate::color::absolute_to_srgb(s.clone_color());
                            format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
                        });
                    for attr in el.attrs() {
                        let name = attr.name.local.as_ref();
                        if name == "xmlns" {
                            has_xmlns = true;
                        }
                        if is_root && name == "style" {
                            continue;
                        }
                        out.push(' ');
                        out.push_str(name);
                        out.push_str("=\"");
                        if attr.value.eq_ignore_ascii_case("currentColor")
                            && let Some(ref hex) = current_color
                        {
                            out.push_str(hex);
                        } else {
                            escape_attr(&attr.value, out);
                        }
                        out.push('"');
                    }
                    if is_root && !has_xmlns {
                        out.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
                    }
                    if node.children.is_empty() {
                        out.push_str(" />");
                    } else {
                        out.push('>');
                        for &cid in &node.children {
                            write_node(doc, cid, false, out);
                        }
                        out.push_str("</");
                        out.push_str(tag);
                        out.push('>');
                    }
                }
                NodeData::Text(t) => escape_text(&t.content, out),
                _ => {}
            }
        }

        let mut out = String::new();
        write_node(doc, node_id, true, &mut out);
        if out.is_empty() { None } else { Some(out) }
    }
}

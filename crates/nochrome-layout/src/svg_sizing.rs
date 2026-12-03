use blitz_dom::{BaseDocument, CopyStyleGetters, NodeData, NodeId, QualName, local_name, ns};

use crate::color::absolute_to_srgb;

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

/// Extracted `<svg>` attributes used to compute intrinsic CSS sizing fallback rules.
struct SvgTarget {
    id: NodeId,
    width_attr: Option<String>,
    height_attr: Option<String>,
    view_box: Option<(f32, f32, f32, f32)>,
    style_attr: Option<String>,
}

/// Inspect `<svg>` elements in the parsed DOM and ensure CSS sizing reflects intrinsic
/// `viewBox` dimensions before `BaseDocument::resolve(0.0)` when `blitz-dom`'s `svg` feature is
/// disabled.
pub(crate) fn prepare_svg_sizing(doc: &mut BaseDocument) {
    let mut targets: Vec<SvgTarget> = Vec::new();
    let mut stack = vec![doc.root_node().id];
    while let Some(nid) = stack.pop() {
        let Some(node) = doc.get_node(nid) else {
            continue;
        };
        if let Some(el) = node.element_data()
            && el.name.local == local_name!("svg")
        {
            let width_attr = el.attr(local_name!("width")).map(ToString::to_string);
            let height_attr = el.attr(local_name!("height")).map(ToString::to_string);
            let view_box = el.attr(local_name!("viewBox")).and_then(parse_view_box);
            let style_attr = el.attr(local_name!("style")).map(ToString::to_string);
            targets.push(SvgTarget {
                id: nid,
                width_attr,
                height_attr,
                view_box,
                style_attr,
            });
        }
        stack.extend(node.children.iter().copied());
    }
    targets.reverse();

    let style_name = QualName::new(None, ns!(), local_name!("style"));
    for target in targets {
        let SvgTarget {
            id: nid,
            width_attr,
            height_attr,
            view_box,
            style_attr,
        } = target;
        let Some((_, _, vb_w, vb_h)) = view_box else {
            continue;
        };
        if width_attr.is_some() && height_attr.is_some() {
            continue;
        }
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
                _ => addition,
            };
            doc.mutate()
                .set_attribute(nid, style_name.clone(), &next_style);
        }
    }
}

/// Serializes an inline `<svg>` subtree to standalone XML for `krilla-svg` / `usvg`.
///
/// Resolves `currentColor` against computed `color` and ensures `xmlns="http://www.w3.org/2000/svg"`
/// is present without compiling `usvg 0.50` into `blitz-dom`.
pub(crate) fn serialize_svg_xml(doc: &BaseDocument, node_id: NodeId) -> Option<String> {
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
                let current_color = node.primary_styles().map(|s| {
                    let c = absolute_to_srgb(s.clone_color());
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
    (!out.is_empty()).then_some(out)
}

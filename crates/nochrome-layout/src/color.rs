use nochrome_ir::ColorRgba;
use style::color::{AbsoluteColor, ColorSpace};

/// Converts a Stylo [`AbsoluteColor`] (which may still be stored in OKLCH, Lab,
/// Display-P3, HSL, etc.) into legacy sRGB via `AbsoluteColor::into_srgb_legacy()`.
///
/// Reading `raw_components()` without converting first misinterprets non-sRGB
/// channels directly as RGB bytes.
pub(crate) fn absolute_to_srgb(color: AbsoluteColor) -> ColorRgba {
    let srgb = color.into_srgb_legacy();
    let [r, g, b, a] = *srgb.raw_components();
    let to_u8 = |v: f32| -> u8 { (v.clamp(0.0, 1.0) * 255.0).round() as u8 };
    ColorRgba {
        r: to_u8(r),
        g: to_u8(g),
        b: to_u8(b),
        a: a.clamp(0.0, 1.0),
    }
}

/// Parses CSS color literals (`#hex`, `rgb/rgba`, `hsl/hsla`, `oklch`, `oklab`, named colors)
/// used inside `@page` margin box declarations.
pub(crate) fn parse_css_color_simple(raw: &str) -> Option<ColorRgba> {
    let s = raw.trim().to_ascii_lowercase();
    let s = s.strip_suffix("!important").unwrap_or(&s).trim();

    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex_color(hex);
    }
    if let Some(inner) = s
        .strip_prefix("rgb(")
        .or_else(|| s.strip_prefix("rgba("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        return parse_rgb_fn(inner);
    }
    if let Some(inner) = s
        .strip_prefix("hsl(")
        .or_else(|| s.strip_prefix("hsla("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        return parse_hsl_fn(inner);
    }
    if let Some(inner) = s
        .strip_prefix("oklch(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        return parse_oklch_fn(inner);
    }
    if let Some(inner) = s
        .strip_prefix("oklab(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        return parse_oklab_fn(inner);
    }

    match s {
        "black" => Some(ColorRgba::BLACK),
        "white" => Some(rgb(255, 255, 255)),
        "transparent" => Some(ColorRgba::TRANSPARENT),
        "gray" | "grey" => Some(rgb(128, 128, 128)),
        "darkgray" | "darkgrey" => Some(rgb(169, 169, 169)),
        "lightgray" | "lightgrey" => Some(rgb(211, 211, 211)),
        "silver" => Some(rgb(192, 192, 192)),
        "dimgray" | "dimgrey" => Some(rgb(105, 105, 105)),
        "slategray" | "slategrey" => Some(rgb(112, 128, 144)),
        "red" => Some(rgb(255, 0, 0)),
        "green" => Some(rgb(0, 128, 0)),
        "lime" => Some(rgb(0, 255, 0)),
        "blue" => Some(rgb(0, 0, 255)),
        "navy" => Some(rgb(0, 0, 128)),
        "teal" => Some(rgb(0, 128, 128)),
        "cyan" | "aqua" => Some(rgb(0, 255, 255)),
        "yellow" => Some(rgb(255, 255, 0)),
        "orange" => Some(rgb(255, 165, 0)),
        "purple" => Some(rgb(128, 0, 128)),
        "magenta" | "fuchsia" => Some(rgb(255, 0, 255)),
        _ => None,
    }
}

#[inline]
const fn rgb(r: u8, g: u8, b: u8) -> ColorRgba {
    ColorRgba { r, g, b, a: 1.0 }
}

fn parse_alpha(alpha_str: &str) -> Option<f32> {
    let a = if let Some(pct) = alpha_str.strip_suffix('%') {
        pct.parse::<f32>().ok()? / 100.0
    } else {
        alpha_str.parse::<f32>().ok()?
    };
    Some(a.clamp(0.0, 1.0))
}

fn parse_angle_deg(raw: &str) -> Option<f32> {
    if let Some(v) = raw.strip_suffix("deg") {
        v.parse::<f32>().ok()
    } else if let Some(v) = raw.strip_suffix("turn") {
        v.parse::<f32>().ok().map(|t| t * 360.0)
    } else if let Some(v) = raw.strip_suffix("rad") {
        v.parse::<f32>().ok().map(f32::to_degrees)
    } else if let Some(v) = raw.strip_suffix("grad") {
        v.parse::<f32>().ok().map(|g| g * 0.9)
    } else {
        raw.parse::<f32>().ok()
    }
}

fn parse_unit_or_pct(raw: &str, pct_scale: f32) -> Option<f32> {
    if let Some(pct) = raw.strip_suffix('%') {
        pct.parse::<f32>().ok().map(|p| (p / 100.0) * pct_scale)
    } else {
        raw.parse::<f32>().ok()
    }
}

fn parse_hsl_fn(inner: &str) -> Option<ColorRgba> {
    let normalized = inner.replace(['/', ','], " ");
    let parts: Vec<&str> = normalized.split_whitespace().collect();
    if parts.len() < 3 || parts.len() > 4 {
        return None;
    }
    let h = parse_angle_deg(parts[0])?;
    let s = parse_unit_or_pct(parts[1], 100.0)?;
    let l = parse_unit_or_pct(parts[2], 100.0)?;
    let a = parts.get(3).and_then(|v| parse_alpha(v)).unwrap_or(1.0);
    Some(absolute_to_srgb(AbsoluteColor::new(
        ColorSpace::Hsl,
        h,
        s,
        l,
        a,
    )))
}

fn parse_oklch_fn(inner: &str) -> Option<ColorRgba> {
    let normalized = inner.replace('/', " ");
    let parts: Vec<&str> = normalized.split_whitespace().collect();
    if parts.len() < 3 || parts.len() > 4 {
        return None;
    }
    let l = parse_unit_or_pct(parts[0], 1.0)?;
    let c = parse_unit_or_pct(parts[1], 0.4)?;
    let h = parse_angle_deg(parts[2])?;
    let a = parts.get(3).and_then(|v| parse_alpha(v)).unwrap_or(1.0);
    Some(absolute_to_srgb(AbsoluteColor::new(
        ColorSpace::Oklch,
        l,
        c,
        h,
        a,
    )))
}

fn parse_oklab_fn(inner: &str) -> Option<ColorRgba> {
    let normalized = inner.replace('/', " ");
    let parts: Vec<&str> = normalized.split_whitespace().collect();
    if parts.len() < 3 || parts.len() > 4 {
        return None;
    }
    let l = parse_unit_or_pct(parts[0], 1.0)?;
    let a_comp = parse_unit_or_pct(parts[1], 0.4)?;
    let b_comp = parse_unit_or_pct(parts[2], 0.4)?;
    let alpha = parts.get(3).and_then(|v| parse_alpha(v)).unwrap_or(1.0);
    Some(absolute_to_srgb(AbsoluteColor::new(
        ColorSpace::Oklab,
        l,
        a_comp,
        b_comp,
        alpha,
    )))
}

fn parse_hex_color(hex: &str) -> Option<ColorRgba> {
    let b = hex.as_bytes();
    match b.len() {
        3 => Some(ColorRgba {
            r: hex_nibble(b[0])? * 17,
            g: hex_nibble(b[1])? * 17,
            b: hex_nibble(b[2])? * 17,
            a: 1.0,
        }),
        4 => Some(ColorRgba {
            r: hex_nibble(b[0])? * 17,
            g: hex_nibble(b[1])? * 17,
            b: hex_nibble(b[2])? * 17,
            a: (hex_nibble(b[3])? * 17) as f32 / 255.0,
        }),
        6 => Some(ColorRgba {
            r: hex_byte(b[0], b[1])?,
            g: hex_byte(b[2], b[3])?,
            b: hex_byte(b[4], b[5])?,
            a: 1.0,
        }),
        8 => Some(ColorRgba {
            r: hex_byte(b[0], b[1])?,
            g: hex_byte(b[2], b[3])?,
            b: hex_byte(b[4], b[5])?,
            a: hex_byte(b[6], b[7])? as f32 / 255.0,
        }),
        _ => None,
    }
}

fn hex_nibble(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn hex_byte(hi: u8, lo: u8) -> Option<u8> {
    Some((hex_nibble(hi)? << 4) | hex_nibble(lo)?)
}

fn parse_rgb_fn(inner: &str) -> Option<ColorRgba> {
    let normalized = inner.replace(['/', ','], " ");
    let parts: Vec<&str> = normalized.split_whitespace().collect();
    if parts.len() < 3 || parts.len() > 4 {
        return None;
    }
    let parse_channel = |s: &str| -> Option<u8> {
        let v = if let Some(pct) = s.strip_suffix('%') {
            (pct.parse::<f32>().ok()? / 100.0) * 255.0
        } else {
            s.parse::<f32>().ok()?
        };
        Some(v.clamp(0.0, 255.0).round() as u8)
    };
    let r = parse_channel(parts[0])?;
    let g = parse_channel(parts[1])?;
    let b = parse_channel(parts[2])?;
    let a = parts.get(3).and_then(|v| parse_alpha(v)).unwrap_or(1.0);
    Some(ColorRgba { r, g, b, a })
}

use nochrome_ir::ColorRgba;
use style::color::AbsoluteColor;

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

/// Parses simple CSS color tokens (`#hex`, `rgb(...)`, `rgba(...)`, basic named colors)
/// used inside `@page` margin box `color` declarations.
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

    match s {
        "black" => Some(ColorRgba::BLACK),
        "white" => Some(ColorRgba {
            r: 255,
            g: 255,
            b: 255,
            a: 1.0,
        }),
        "transparent" => Some(ColorRgba::TRANSPARENT),
        "gray" | "grey" => Some(ColorRgba {
            r: 128,
            g: 128,
            b: 128,
            a: 1.0,
        }),
        "red" => Some(ColorRgba {
            r: 255,
            g: 0,
            b: 0,
            a: 1.0,
        }),
        "green" => Some(ColorRgba {
            r: 0,
            g: 128,
            b: 0,
            a: 1.0,
        }),
        "blue" => Some(ColorRgba {
            r: 0,
            g: 0,
            b: 255,
            a: 1.0,
        }),
        _ => None,
    }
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
        let v = s.parse::<f32>().ok()?;
        Some(v.clamp(0.0, 255.0).round() as u8)
    };
    let r = parse_channel(parts[0])?;
    let g = parse_channel(parts[1])?;
    let b = parse_channel(parts[2])?;
    let a = if let Some(alpha_str) = parts.get(3) {
        if let Some(pct) = alpha_str.strip_suffix('%') {
            (pct.parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0)
        } else {
            alpha_str.parse::<f32>().ok()?.clamp(0.0, 1.0)
        }
    } else {
        1.0
    };
    Some(ColorRgba { r, g, b, a })
}

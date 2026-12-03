use krilla::color::rgb;
use krilla::num::NormalizedF32;
use style::color::AbsoluteColor;

/// Resolved sRGB color with byte channels (for PDF RGB and diagnostics) and alpha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SrgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl SrgbColor {
    pub const TRANSPARENT: Self = Self {
        r: 0,
        g: 0,
        b: 0,
        a: 0.0,
    };

    pub fn is_visible(&self) -> bool {
        self.a > 1e-4
    }

    pub fn to_krilla(self) -> rgb::Color {
        rgb::Color::new(self.r, self.g, self.b)
    }

    pub fn krilla_opacity(self) -> NormalizedF32 {
        NormalizedF32::new(self.a.clamp(0.0, 1.0)).unwrap_or(NormalizedF32::ONE)
    }
}

/// Convert a Stylo `AbsoluteColor` (which may remain in OKLCH, Lab, Display-P3, HSL, etc.)
/// into legacy sRGB via `AbsoluteColor::into_srgb_legacy()`.
///
/// NOTE: Reading `AbsoluteColor::raw_components()` without converting first will misinterpret
/// OKLCH `[L, C, H, alpha]` directly as RGB!
pub fn absolute_to_srgb(color: AbsoluteColor) -> SrgbColor {
    let srgb = color.into_srgb_legacy();
    let [r, g, b, a] = *srgb.raw_components();
    let to_u8 = |v: f32| -> u8 { (v.clamp(0.0, 1.0) * 255.0).round() as u8 };
    SrgbColor {
        r: to_u8(r),
        g: to_u8(g),
        b: to_u8(b),
        a: a.clamp(0.0, 1.0),
    }
}

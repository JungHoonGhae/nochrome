/// Axis-aligned rectangle in CSS pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RectPx {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// sRGB color with 8-bit RGB channels and normalized alpha `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorRgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl ColorRgba {
    pub const TRANSPARENT: Self = Self {
        r: 0,
        g: 0,
        b: 0,
        a: 0.0,
    };

    pub const BLACK: Self = Self {
        r: 0,
        g: 0,
        b: 0,
        a: 1.0,
    };

    /// Returns `true` when the color has non-negligible alpha.
    #[inline]
    pub fn is_visible(self) -> bool {
        self.a > 1e-4
    }
}

/// Per-side CSS border widths (px) and resolved sRGB colors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderEdges {
    pub top_w: f32,
    pub right_w: f32,
    pub bottom_w: f32,
    pub left_w: f32,
    pub top_color: ColorRgba,
    pub right_color: ColorRgba,
    pub bottom_color: ColorRgba,
    pub left_color: ColorRgba,
}

impl BorderEdges {
    pub const ZERO: Self = Self {
        top_w: 0.0,
        right_w: 0.0,
        bottom_w: 0.0,
        left_w: 0.0,
        top_color: ColorRgba::TRANSPARENT,
        right_color: ColorRgba::TRANSPARENT,
        bottom_color: ColorRgba::TRANSPARENT,
        left_color: ColorRgba::TRANSPARENT,
    };

    /// Returns `true` if any border edge has positive width and visible color.
    #[inline]
    pub fn any_visible(&self) -> bool {
        (self.top_w > 0.0 && self.top_color.is_visible())
            || (self.right_w > 0.0 && self.right_color.is_visible())
            || (self.bottom_w > 0.0 && self.bottom_color.is_visible())
            || (self.left_w > 0.0 && self.left_color.is_visible())
    }
}

impl Default for BorderEdges {
    fn default() -> Self {
        Self::ZERO
    }
}

/// Elliptical border-radius corner pairs `(rx, ry)` in CSS pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CornerRadii {
    pub tl: (f32, f32),
    pub tr: (f32, f32),
    pub br: (f32, f32),
    pub bl: (f32, f32),
}

impl CornerRadii {
    /// Returns `true` when all corner radii are zero.
    #[inline]
    pub fn is_zero(&self) -> bool {
        self.tl == (0.0, 0.0)
            && self.tr == (0.0, 0.0)
            && self.br == (0.0, 0.0)
            && self.bl == (0.0, 0.0)
    }
}

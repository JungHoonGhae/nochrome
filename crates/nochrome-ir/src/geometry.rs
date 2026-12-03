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

/// CSS border line style relevant to rendering and collapsed-border conflict resolution.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BorderStyleKind {
    #[default]
    None,
    Hidden,
    Solid,
    Dashed,
    Dotted,
}

/// Per-side CSS border widths (px), styles, and resolved sRGB colors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderEdges {
    pub top_w: f32,
    pub right_w: f32,
    pub bottom_w: f32,
    pub left_w: f32,
    pub top_style: BorderStyleKind,
    pub right_style: BorderStyleKind,
    pub bottom_style: BorderStyleKind,
    pub left_style: BorderStyleKind,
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
        top_style: BorderStyleKind::None,
        right_style: BorderStyleKind::None,
        bottom_style: BorderStyleKind::None,
        left_style: BorderStyleKind::None,
        top_color: ColorRgba::TRANSPARENT,
        right_color: ColorRgba::TRANSPARENT,
        bottom_color: ColorRgba::TRANSPARENT,
        left_color: ColorRgba::TRANSPARENT,
    };

    /// Uniform solid border across all four sides.
    pub const fn solid_all(width: f32, color: ColorRgba) -> Self {
        Self {
            top_w: width,
            right_w: width,
            bottom_w: width,
            left_w: width,
            top_style: BorderStyleKind::Solid,
            right_style: BorderStyleKind::Solid,
            bottom_style: BorderStyleKind::Solid,
            left_style: BorderStyleKind::Solid,
            top_color: color,
            right_color: color,
            bottom_color: color,
            left_color: color,
        }
    }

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

/// 2D affine matrix in CSS `matrix(a, b, c, d, e, f)` column-vector convention:
/// `x' = a * x + c * y + e`, `y' = b * x + d * y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine2D {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Default for Affine2D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Affine2D {
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    #[inline]
    pub fn is_identity(&self) -> bool {
        (self.a - 1.0).abs() < 1e-6
            && self.b.abs() < 1e-6
            && self.c.abs() < 1e-6
            && (self.d - 1.0).abs() < 1e-6
            && self.e.abs() < 1e-6
            && self.f.abs() < 1e-6
    }

    #[inline]
    pub fn translate(tx: f32, ty: f32) -> Self {
        Self {
            e: tx,
            f: ty,
            ..Self::IDENTITY
        }
    }

    #[inline]
    pub fn scale(sx: f32, sy: f32) -> Self {
        Self {
            a: sx,
            d: sy,
            ..Self::IDENTITY
        }
    }

    #[inline]
    pub fn rotate_rad(rad: f32) -> Self {
        let (sin, cos) = rad.sin_cos();
        Self {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            e: 0.0,
            f: 0.0,
        }
    }

    #[inline]
    pub fn skew_rad(ax: f32, ay: f32) -> Self {
        Self {
            a: 1.0,
            b: ay.tan(),
            c: ax.tan(),
            d: 1.0,
            e: 0.0,
            f: 0.0,
        }
    }

    /// Matrix product `self * rhs` (applies `rhs` first, then `self`).
    #[inline]
    pub fn concat(self, rhs: Self) -> Self {
        Self {
            a: self.a * rhs.a + self.c * rhs.b,
            b: self.b * rhs.a + self.d * rhs.b,
            c: self.a * rhs.c + self.c * rhs.d,
            d: self.b * rhs.c + self.d * rhs.d,
            e: self.a * rhs.e + self.c * rhs.f + self.e,
            f: self.b * rhs.e + self.d * rhs.f + self.f,
        }
    }

    /// Conjugates `self` around an explicit origin `(ox, oy)`: `T(ox, oy) * self * T(-ox, -oy)`.
    #[inline]
    pub fn around_origin(self, ox: f32, oy: f32) -> Self {
        Self::translate(ox, oy)
            .concat(self)
            .concat(Self::translate(-ox, -oy))
    }
}

impl std::ops::Mul for Affine2D {
    type Output = Self;

    #[inline]
    fn mul(self, rhs: Self) -> Self::Output {
        self.concat(rhs)
    }
}

/// Gradient color stop normalized into `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStopIr {
    pub offset: f32,
    pub color: ColorRgba,
}

/// Resolved CSS gradient paint relative to a box's top-left corner `(0, 0)`.
#[derive(Debug, Clone, PartialEq)]
pub enum BackgroundGradientIr {
    Linear {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        stops: Vec<GradientStopIr>,
        repeating: bool,
    },
    Radial {
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        stops: Vec<GradientStopIr>,
        repeating: bool,
    },
}

/// Resolved CSS `box-shadow` layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShadowIr {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur_radius: f32,
    pub spread_radius: f32,
    pub color: ColorRgba,
    pub inset: bool,
}

/// Resolved 2D CSS transform matrix with local `transform-origin` relative to box top-left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransformIr {
    pub matrix: Affine2D,
    pub origin_x: f32,
    pub origin_y: f32,
}

/// Per-node vector effects (opacity, overflow clipping, gradients, shadows, 2D transforms).
#[derive(Debug, Clone, PartialEq)]
pub struct NodeVisualEffects {
    pub opacity: f32,
    pub clips_overflow: bool,
    pub transform: Option<TransformIr>,
    pub gradients: Vec<BackgroundGradientIr>,
    pub box_shadows: Vec<BoxShadowIr>,
}

impl Default for NodeVisualEffects {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            clips_overflow: false,
            transform: None,
            gradients: Vec::new(),
            box_shadows: Vec::new(),
        }
    }
}

impl NodeVisualEffects {
    /// Returns `true` when the node draws any background gradients or box shadows.
    #[inline]
    pub fn has_box_paint(&self) -> bool {
        !self.gradients.is_empty() || !self.box_shadows.is_empty()
    }
}

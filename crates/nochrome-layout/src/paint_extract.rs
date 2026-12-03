use blitz_dom::{CopyStyleGetters, Node};
use nochrome_ir::{
    Affine2D, BackgroundGradientIr, BoxShadowIr, ColorRgba, GradientStopIr, NodeVisualEffects,
    TransformIr,
};
use style::values::computed::CSSPixelLength;
use style::values::computed::image::{Gradient, Image, LineDirection};
use style::values::computed::position::Position;
use style::values::computed::transform::{Rotate, Scale, Translate};
use style::values::generics::image::{
    Circle, Ellipse, EndingShape, GradientCompatMode, GradientFlags, GradientItem, ShapeExtent,
};
use style::values::generics::transform::GenericTransformOperation;
use style::values::specified::box_::Overflow;
use style::values::specified::position::{HorizontalPositionKeyword, VerticalPositionKeyword};

use crate::color::absolute_to_srgb;

/// Extracts opacity, overflow clipping, gradients, box-shadows, and 2D transforms
/// from a node's computed styles and resolved layout box.
pub(crate) fn extract_visual_effects(node: &Node) -> NodeVisualEffects {
    let Some(styles) = node.primary_styles() else {
        return NodeVisualEffects::default();
    };
    let layout = node.final_layout();
    let w = layout.size.width.max(0.0);
    let h = layout.size.height.max(0.0);
    let current_color = styles.clone_color();

    let opacity = styles.get_effects().opacity.clamp(0.0, 1.0);
    let box_style = styles.get_box();
    let clips_overflow = !matches!(box_style.overflow_x, Overflow::Visible)
        || !matches!(box_style.overflow_y, Overflow::Visible);

    let gradients = extract_gradients(styles.get_background(), w, h, &current_color);
    let box_shadows = extract_box_shadows(styles.get_effects(), &current_color);
    let transform = extract_2d_transform(box_style, w, h);

    NodeVisualEffects {
        opacity,
        clips_overflow,
        transform,
        gradients,
        box_shadows,
    }
}

fn extract_gradients(
    bg: &style::properties::style_structs::Background,
    w: f32,
    h: f32,
    current_color: &style::color::AbsoluteColor,
) -> Vec<BackgroundGradientIr> {
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for img in bg.background_image.0.iter() {
        let Image::Gradient(grad) = img else {
            continue;
        };
        match &**grad {
            Gradient::Linear {
                direction,
                items,
                flags,
                compat_mode,
                ..
            } => {
                if let Some(g) = extract_linear_gradient(
                    *direction,
                    items,
                    *flags,
                    *compat_mode,
                    w,
                    h,
                    current_color,
                ) {
                    out.push(g);
                }
            }
            Gradient::Radial {
                shape,
                position,
                items,
                flags,
                ..
            } => {
                if let Some(g) =
                    extract_radial_gradient(shape, position, items, *flags, w, h, current_color)
                {
                    out.push(g);
                }
            }
            Gradient::Conic { .. } => {}
        }
    }
    out
}

fn extract_linear_gradient(
    direction: LineDirection,
    items: &[GradientItem<
        style::values::computed::Color,
        style::values::computed::LengthPercentage,
    >],
    flags: GradientFlags,
    compat_mode: GradientCompatMode,
    w: f32,
    h: f32,
    current_color: &style::color::AbsoluteColor,
) -> Option<BackgroundGradientIr> {
    let flip = compat_mode != GradientCompatMode::Modern;
    let (dx, dy) = match direction {
        LineDirection::Angle(angle) => {
            let rad = angle.radians();
            (rad.sin(), -rad.cos())
        }
        LineDirection::Horizontal(hk) => {
            let sign = match hk {
                HorizontalPositionKeyword::Left => -1.0,
                HorizontalPositionKeyword::Right => 1.0,
            };
            (if flip { -sign } else { sign }, 0.0)
        }
        LineDirection::Vertical(vk) => {
            let sign = match vk {
                VerticalPositionKeyword::Top => -1.0,
                VerticalPositionKeyword::Bottom => 1.0,
            };
            (0.0, if flip { -sign } else { sign })
        }
        LineDirection::Corner(hk, vk) => {
            let sx = match hk {
                HorizontalPositionKeyword::Left => -1.0,
                HorizontalPositionKeyword::Right => 1.0,
            };
            let sy = match vk {
                VerticalPositionKeyword::Top => -1.0,
                VerticalPositionKeyword::Bottom => 1.0,
            };
            let sx = if flip { -sx } else { sx };
            let sy = if flip { -sy } else { sy };
            // CSS Images 3 §3.4.1 magic corner: perpendicular to diagonal connecting adjacent corners.
            let nx = sx * h;
            let ny = sy * w;
            let len = nx.hypot(ny).max(1e-6);
            (nx / len, ny / len)
        }
    };

    let line_len = (w * dx).abs() + (h * dy).abs();
    if !line_len.is_finite() || line_len <= 1e-4 {
        return None;
    }

    let repeating = flags.contains(GradientFlags::REPEATING);
    let raw_stops = resolve_gradient_stops(items, line_len, current_color);
    if raw_stops.is_empty() {
        return None;
    }

    let cx = w * 0.5;
    let cy = h * 0.5;
    let half = line_len * 0.5;
    let base_x1 = cx - dx * half;
    let base_y1 = cy - dy * half;
    let base_x2 = cx + dx * half;
    let base_y2 = cy + dy * half;

    let min_off = raw_stops.first().map(|s| s.offset).unwrap_or(0.0);
    let max_off = raw_stops.last().map(|s| s.offset).unwrap_or(1.0);
    let span = max_off - min_off;

    let (x1, y1, x2, y2, stops) =
        if span > 1e-6 && ((min_off - 0.0).abs() > 1e-4 || (max_off - 1.0).abs() > 1e-4) {
            let nx1 = base_x1 + (base_x2 - base_x1) * min_off;
            let ny1 = base_y1 + (base_y2 - base_y1) * min_off;
            let nx2 = base_x1 + (base_x2 - base_x1) * max_off;
            let ny2 = base_y1 + (base_y2 - base_y1) * max_off;
            let mapped = raw_stops
                .into_iter()
                .map(|s| GradientStopIr {
                    offset: ((s.offset - min_off) / span).clamp(0.0, 1.0),
                    color: s.color,
                })
                .collect();
            (nx1, ny1, nx2, ny2, mapped)
        } else {
            let mapped = raw_stops
                .into_iter()
                .map(|s| GradientStopIr {
                    offset: s.offset.clamp(0.0, 1.0),
                    color: s.color,
                })
                .collect();
            (base_x1, base_y1, base_x2, base_y2, mapped)
        };

    Some(BackgroundGradientIr::Linear {
        x1,
        y1,
        x2,
        y2,
        stops,
        repeating,
    })
}

fn extract_radial_gradient(
    shape: &EndingShape<
        style::values::generics::NonNegative<style::values::computed::Length>,
        style::values::generics::NonNegative<style::values::computed::LengthPercentage>,
    >,
    position: &Position,
    items: &[GradientItem<
        style::values::computed::Color,
        style::values::computed::LengthPercentage,
    >],
    flags: GradientFlags,
    w: f32,
    h: f32,
    current_color: &style::color::AbsoluteColor,
) -> Option<BackgroundGradientIr> {
    let cx = position.horizontal.resolve(CSSPixelLength::new(w)).px();
    let cy = position.vertical.resolve(CSSPixelLength::new(h)).px();

    let dl = cx.abs();
    let dr = (w - cx).abs();
    let dt = cy.abs();
    let db = (h - cy).abs();

    let (rx, ry) = match shape {
        EndingShape::Circle(circle) => match circle {
            Circle::Radius(len) => {
                let r = len.0.px().max(0.0);
                (r, r)
            }
            Circle::Extent(ext) => {
                let r = match ext {
                    ShapeExtent::ClosestSide | ShapeExtent::Contain => dl.min(dr).min(dt).min(db),
                    ShapeExtent::FarthestSide => dl.max(dr).max(dt).max(db),
                    ShapeExtent::ClosestCorner => {
                        let mx = dl.min(dr);
                        let my = dt.min(db);
                        mx.hypot(my)
                    }
                    ShapeExtent::FarthestCorner | ShapeExtent::Cover => {
                        let mx = dl.max(dr);
                        let my = dt.max(db);
                        mx.hypot(my)
                    }
                };
                (r, r)
            }
        },
        EndingShape::Ellipse(ellipse) => match ellipse {
            Ellipse::Radii(rx_lp, ry_lp) => (
                rx_lp.0.resolve(CSSPixelLength::new(w)).px().max(0.0),
                ry_lp.0.resolve(CSSPixelLength::new(h)).px().max(0.0),
            ),
            Ellipse::Extent(ext) => match ext {
                ShapeExtent::ClosestSide | ShapeExtent::Contain => (dl.min(dr), dt.min(db)),
                ShapeExtent::FarthestSide => (dl.max(dr), dt.max(db)),
                ShapeExtent::ClosestCorner => {
                    let sx = dl.min(dr);
                    let sy = dt.min(db);
                    let scale = std::f32::consts::SQRT_2;
                    (sx * scale, sy * scale)
                }
                ShapeExtent::FarthestCorner | ShapeExtent::Cover => {
                    let sx = dl.max(dr);
                    let sy = dt.max(db);
                    let scale = std::f32::consts::SQRT_2;
                    (sx * scale, sy * scale)
                }
            },
        },
    };

    let ref_len = rx.max(ry).max(1e-4);
    let repeating = flags.contains(GradientFlags::REPEATING);
    let mut stops = resolve_gradient_stops(items, ref_len, current_color);
    if stops.is_empty() {
        return None;
    }

    let min_off = stops.first().map(|s| s.offset).unwrap_or(0.0);
    let max_off = stops.last().map(|s| s.offset).unwrap_or(1.0);
    let (final_rx, final_ry) = if max_off > 1.0 && !repeating {
        for s in &mut stops {
            s.offset = (s.offset / max_off).clamp(0.0, 1.0);
        }
        (rx * max_off, ry * max_off)
    } else if repeating && (max_off - min_off) > 1e-4 {
        (rx, ry)
    } else {
        for s in &mut stops {
            s.offset = s.offset.clamp(0.0, 1.0);
        }
        (rx, ry)
    };

    Some(BackgroundGradientIr::Radial {
        cx,
        cy,
        rx: final_rx.max(1e-3),
        ry: final_ry.max(1e-3),
        stops,
        repeating,
    })
}

enum RawStopOrHint {
    Stop { color: ColorRgba, pos: Option<f32> },
    Hint(f32),
}

/// Implements CSS Images Level 3/4 color-stop fixup and interpolation hint midpoints.
fn resolve_gradient_stops(
    items: &[GradientItem<
        style::values::computed::Color,
        style::values::computed::LengthPercentage,
    >],
    line_len: f32,
    current_color: &style::color::AbsoluteColor,
) -> Vec<GradientStopIr> {
    let ref_len = CSSPixelLength::new(line_len.max(1e-4));
    let resolve_pos = |lp: &style::values::computed::LengthPercentage| -> f32 {
        lp.resolve(ref_len).px() / line_len.max(1e-4)
    };

    let mut entries: Vec<RawStopOrHint> = Vec::with_capacity(items.len());
    for item in items {
        match item {
            GradientItem::SimpleColorStop(c) => {
                entries.push(RawStopOrHint::Stop {
                    color: absolute_to_srgb(c.resolve_to_absolute(current_color)),
                    pos: None,
                });
            }
            GradientItem::ComplexColorStop { color, position } => {
                entries.push(RawStopOrHint::Stop {
                    color: absolute_to_srgb(color.resolve_to_absolute(current_color)),
                    pos: Some(resolve_pos(position)),
                });
            }
            GradientItem::InterpolationHint(pos) => {
                entries.push(RawStopOrHint::Hint(resolve_pos(pos)));
            }
        }
    }

    // Collect stop indices (excluding hints first) and apply CSS color stop fixup.
    let stop_indices: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| matches!(e, RawStopOrHint::Stop { .. }).then_some(i))
        .collect();
    if stop_indices.is_empty() {
        return Vec::new();
    }
    if stop_indices.len() == 1
        && let RawStopOrHint::Stop { color, .. } = entries[stop_indices[0]]
    {
        return vec![
            GradientStopIr { offset: 0.0, color },
            GradientStopIr { offset: 1.0, color },
        ];
    }

    let first_idx = stop_indices[0];
    if let RawStopOrHint::Stop { pos, .. } = &mut entries[first_idx]
        && pos.is_none()
    {
        *pos = Some(0.0);
    }
    let last_idx = *stop_indices.last().unwrap();
    if let RawStopOrHint::Stop { pos, .. } = &mut entries[last_idx]
        && pos.is_none()
    {
        *pos = Some(1.0);
    }

    // Enforce monotonic non-decreasing positions for already-positioned stops.
    let mut running_max = f32::NEG_INFINITY;
    for &idx in &stop_indices {
        if let RawStopOrHint::Stop { pos: Some(p), .. } = &mut entries[idx] {
            if *p < running_max {
                *p = running_max;
            } else {
                running_max = *p;
            }
        }
    }

    // Evenly space runs of stops lacking explicit positions.
    let mut k = 0usize;
    while k < stop_indices.len() {
        let idx_k = stop_indices[k];
        if matches!(entries[idx_k], RawStopOrHint::Stop { pos: None, .. }) {
            let start_pos = match entries[stop_indices[k - 1]] {
                RawStopOrHint::Stop { pos: Some(p), .. } => p,
                _ => 0.0,
            };
            let mut end_k = k;
            while end_k < stop_indices.len()
                && matches!(
                    entries[stop_indices[end_k]],
                    RawStopOrHint::Stop { pos: None, .. }
                )
            {
                end_k += 1;
            }
            let end_pos = match entries[stop_indices[end_k]] {
                RawStopOrHint::Stop { pos: Some(p), .. } => p,
                _ => 1.0,
            };
            let count = (end_k - k + 1) as f32;
            for step in 0..(end_k - k) {
                let p = start_pos + (end_pos - start_pos) * ((step + 1) as f32 / count);
                if let RawStopOrHint::Stop { pos, .. } = &mut entries[stop_indices[k + step]] {
                    *pos = Some(p);
                }
            }
            k = end_k;
        } else {
            k += 1;
        }
    }

    // Materialize stops, inserting midpoint color stops for any interpolation hints.
    let mut stops = Vec::with_capacity(entries.len());
    let mut i = 0usize;
    while i < entries.len() {
        match entries[i] {
            RawStopOrHint::Stop { color, pos } => {
                stops.push(GradientStopIr {
                    offset: pos.unwrap_or(0.0),
                    color,
                });
                i += 1;
            }
            RawStopOrHint::Hint(hint_pos) => {
                if let (Some(prev), Some(next_color_pos)) = (
                    stops.last().copied(),
                    entries[i + 1..].iter().find_map(|e| match *e {
                        RawStopOrHint::Stop { color, pos } => Some((color, pos.unwrap_or(1.0))),
                        RawStopOrHint::Hint(_) => None,
                    }),
                ) {
                    let (next_c, next_p) = next_color_pos;
                    if hint_pos > prev.offset + 1e-4 && hint_pos < next_p - 1e-4 {
                        stops.push(GradientStopIr {
                            offset: hint_pos,
                            color: lerp_rgba(prev.color, next_c, 0.5),
                        });
                    }
                }
                i += 1;
            }
        }
    }

    stops
}

fn lerp_rgba(a: ColorRgba, b: ColorRgba, t: f32) -> ColorRgba {
    let lerp_u8 = |x: u8, y: u8| -> u8 {
        ((x as f32) + (y as f32 - x as f32) * t)
            .clamp(0.0, 255.0)
            .round() as u8
    };
    ColorRgba {
        r: lerp_u8(a.r, b.r),
        g: lerp_u8(a.g, b.g),
        b: lerp_u8(a.b, b.b),
        a: (a.a + (b.a - a.a) * t).clamp(0.0, 1.0),
    }
}

fn extract_box_shadows(
    effects: &style::properties::style_structs::Effects,
    current_color: &style::color::AbsoluteColor,
) -> Vec<BoxShadowIr> {
    let mut shadows = Vec::new();
    for s in effects.box_shadow.0.iter() {
        let color = absolute_to_srgb(s.base.color.resolve_to_absolute(current_color));
        if !color.is_visible() {
            continue;
        }
        shadows.push(BoxShadowIr {
            offset_x: s.base.horizontal.px(),
            offset_y: s.base.vertical.px(),
            blur_radius: s.base.blur.0.px().max(0.0),
            spread_radius: s.spread.px(),
            color,
            inset: s.inset,
        });
    }
    shadows
}

fn extract_2d_transform(
    box_style: &style::properties::style_structs::Box,
    w: f32,
    h: f32,
) -> Option<TransformIr> {
    let ref_w = CSSPixelLength::new(w);
    let ref_h = CSSPixelLength::new(h);

    let mut m = Affine2D::IDENTITY;

    if let Translate::Translate(tx, ty, _) = &box_style.translate {
        m = m.concat(Affine2D::translate(
            tx.resolve(ref_w).px(),
            ty.resolve(ref_h).px(),
        ));
    }

    match &box_style.rotate {
        Rotate::None => {}
        Rotate::Rotate(angle) => {
            m = m.concat(Affine2D::rotate_rad(angle.radians()));
        }
        Rotate::Rotate3D(x, y, z, angle) => {
            if x.abs() < 1e-4 && y.abs() < 1e-4 && z.abs() > 1e-4 {
                let signed = if *z < 0.0 {
                    -angle.radians()
                } else {
                    angle.radians()
                };
                m = m.concat(Affine2D::rotate_rad(signed));
            }
        }
    }

    if let Scale::Scale(sx, sy, _) = &box_style.scale {
        m = m.concat(Affine2D::scale(*sx, *sy));
    }

    for op in box_style.transform.0.iter() {
        let op_m = match op {
            GenericTransformOperation::Matrix(mat) => Affine2D {
                a: mat.a,
                b: mat.b,
                c: mat.c,
                d: mat.d,
                e: mat.e,
                f: mat.f,
            },
            GenericTransformOperation::Matrix3D(mat3d) => Affine2D {
                a: mat3d.m11,
                b: mat3d.m12,
                c: mat3d.m21,
                d: mat3d.m22,
                e: mat3d.m41,
                f: mat3d.m42,
            },
            GenericTransformOperation::Translate(tx, ty) => {
                Affine2D::translate(tx.resolve(ref_w).px(), ty.resolve(ref_h).px())
            }
            GenericTransformOperation::TranslateX(tx) => {
                Affine2D::translate(tx.resolve(ref_w).px(), 0.0)
            }
            GenericTransformOperation::TranslateY(ty) => {
                Affine2D::translate(0.0, ty.resolve(ref_h).px())
            }
            GenericTransformOperation::Translate3D(tx, ty, _) => {
                Affine2D::translate(tx.resolve(ref_w).px(), ty.resolve(ref_h).px())
            }
            GenericTransformOperation::Scale(sx, sy) => Affine2D::scale(*sx, *sy),
            GenericTransformOperation::ScaleX(sx) => Affine2D::scale(*sx, 1.0),
            GenericTransformOperation::ScaleY(sy) => Affine2D::scale(1.0, *sy),
            GenericTransformOperation::Scale3D(sx, sy, _) => Affine2D::scale(*sx, *sy),
            GenericTransformOperation::Rotate(angle)
            | GenericTransformOperation::RotateZ(angle) => Affine2D::rotate_rad(angle.radians()),
            GenericTransformOperation::Rotate3D(x, y, z, angle)
                if x.abs() < 1e-4 && y.abs() < 1e-4 && z.abs() > 1e-4 =>
            {
                let signed = if *z < 0.0 {
                    -angle.radians()
                } else {
                    angle.radians()
                };
                Affine2D::rotate_rad(signed)
            }
            GenericTransformOperation::Skew(ax, ay) => {
                Affine2D::skew_rad(ax.radians(), ay.radians())
            }
            GenericTransformOperation::SkewX(ax) => Affine2D::skew_rad(ax.radians(), 0.0),
            GenericTransformOperation::SkewY(ay) => Affine2D::skew_rad(0.0, ay.radians()),
            _ => continue,
        };
        m = m.concat(op_m);
    }

    if m.is_identity() {
        return None;
    }

    let origin_x = box_style.transform_origin.horizontal.resolve(ref_w).px();
    let origin_y = box_style.transform_origin.vertical.resolve(ref_h).px();
    Some(TransformIr {
        matrix: m,
        origin_x,
        origin_y,
    })
}

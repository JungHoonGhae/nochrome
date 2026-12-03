use std::collections::BTreeSet;
use std::ops::Range;

use krilla::color::rgb;
use krilla::geom::{Path, PathBuilder, Point, Size, Transform};
use krilla::metadata::{DateTime, Metadata};
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{
    Fill, FillRule, LineCap, LineJoin, LinearGradient, Paint, RadialGradient, SpreadMethod, Stop,
    Stroke, StrokeDash,
};
use krilla::surface::Surface;
use krilla::text::{GlyphId, KrillaGlyph};
use krilla::{Document, SerializeSettings};
#[cfg(feature = "svg")]
use krilla_svg::{SurfaceExt as _, SvgSettings};
use nochrome_ir::{
    Affine2D, BackgroundGradientIr, BorderEdges, BorderStyleKind, BoxShadowIr, BulletShape,
    CollapsedTableGrid, ColorRgba, CornerRadii, CounterStyle, FontBlobRef, FragmentKind,
    GradientStopIr, InlineLayoutIr, InternalWarning, InternalWarningCode, MarginBoxRule,
    MarginContentPart, MarginTextAlign, MarginVerticalAlign, PT_PER_PX, PageSpec,
    PaginatedDocument, RasterImageIr, RectPx,
};

use crate::font::{FontCache, shape_margin_text_runs};
use crate::{PdfDateTimeIr, PdfEmitError, PdfEmitOptions, PdfEmitOutput};

pub(crate) fn render_paginated_to_pdf(
    doc: &PaginatedDocument,
    options: &PdfEmitOptions,
) -> Result<PdfEmitOutput, PdfEmitError> {
    let settings = SerializeSettings {
        compress_content_streams: options.compress,
        xmp_metadata: options.xmp_metadata,
        pretty: options.pretty,
        ..Default::default()
    };
    let mut pdf_doc = Document::new_with(settings);
    pdf_doc.set_metadata(build_krilla_metadata(doc, options));

    let mut font_cache = FontCache::default();
    let mut missing_glyphs = MissingGlyphTracker::default();
    let total_pages = doc.pages.len();
    let scale = if options.scale.is_finite() && options.scale > 0.0 {
        options.scale
    } else {
        1.0
    };

    for page_spec in &doc.pages {
        let page_w_pt = page_spec.width_px * PT_PER_PX;
        let page_h_pt = page_spec.height_px * PT_PER_PX;
        let page_settings =
            PageSettings::from_wh(page_w_pt, page_h_pt).ok_or_else(|| PdfEmitError::Encode {
                reason: format!("invalid page dimensions: {page_w_pt}x{page_h_pt} pt"),
            })?;

        let mut page = pdf_doc.start_page_with(page_settings);
        let mut surface = page.surface();

        surface.push_transform(&Transform::from_translate(
            page_spec.margin_left_px * PT_PER_PX,
            page_spec.margin_top_px * PT_PER_PX,
        ));
        surface.push_transform(&Transform::from_scale(PT_PER_PX * scale, PT_PER_PX * scale));

        let clip_rect = RectPx {
            x: 0.0,
            y: 0.0,
            w: page_spec.content_width_px / scale,
            h: page_spec.content_height_px / scale,
        };
        if let Some(clip) = build_rect_path(clip_rect) {
            surface.push_clip_path(&clip, &FillRule::NonZero);
        } else if let Some(fallback) = build_rect_path(RectPx {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        }) {
            surface.push_clip_path(&fallback, &FillRule::NonZero);
        }

        let mut layer_depth: usize = 0;
        for frag in doc
            .fragments
            .iter()
            .filter(|f| f.page_index == page_spec.page_index)
        {
            match &frag.kind {
                FragmentKind::BoxSlice {
                    bg_color,
                    borders,
                    radii,
                    gradients,
                    box_shadows,
                    draw_top,
                    draw_bottom,
                } => {
                    draw_box_slice(
                        &mut surface,
                        frag.rect,
                        *bg_color,
                        borders,
                        *radii,
                        gradients,
                        box_shadows,
                        *draw_top,
                        *draw_bottom,
                        options.print_background,
                    );
                }
                FragmentKind::InlineLines {
                    inline_id,
                    line_range,
                    text_origin_x,
                    text_origin_y,
                } => {
                    if let Some(inline) = doc.inline_layouts.get(*inline_id) {
                        draw_inline_lines(
                            &mut surface,
                            inline,
                            line_range.clone(),
                            *text_origin_x,
                            *text_origin_y,
                            options.print_background,
                            &mut font_cache,
                            &mut missing_glyphs,
                        );
                    }
                }
                FragmentKind::Svg { svg_id } => {
                    if let Some(svg_xml) = doc.svg_sources.get(*svg_id) {
                        draw_inline_svg(&mut surface, svg_xml, frag.rect);
                    }
                }
                FragmentKind::RasterImage { image_id, radii } => {
                    if let Some(raster) = doc.raster_images.get(*image_id) {
                        draw_raster_image(&mut surface, raster, frag.rect, *radii);
                    }
                }
                FragmentKind::ListBullet { shape, color } => {
                    draw_list_bullet(&mut surface, frag.rect, *shape, *color);
                }
                FragmentKind::CollapsedTableBorders(grid) => {
                    draw_collapsed_table_grid(&mut surface, grid);
                }
                FragmentKind::PushOpacity { opacity } => {
                    let alpha =
                        NormalizedF32::new(opacity.clamp(0.0, 1.0)).unwrap_or(NormalizedF32::ONE);
                    surface.push_opacity(alpha);
                    layer_depth += 1;
                }
                FragmentKind::PushTransform { matrix } => {
                    surface.push_transform(&affine_to_krilla(*matrix));
                    layer_depth += 1;
                }
                FragmentKind::PushClip { radii } => {
                    let clip_path = build_rounded_rect_path(frag.rect, *radii)
                        .or_else(|| {
                            build_rect_path(RectPx {
                                x: frag.rect.x,
                                y: frag.rect.y,
                                w: 0.001,
                                h: 0.001,
                            })
                        })
                        .or_else(|| {
                            build_rect_path(RectPx {
                                x: 0.0,
                                y: 0.0,
                                w: 0.001,
                                h: 0.001,
                            })
                        });
                    if let Some(clip) = clip_path {
                        surface.push_clip_path(&clip, &FillRule::NonZero);
                        layer_depth += 1;
                    }
                }
                FragmentKind::PopLayer => {
                    if layer_depth > 0 {
                        surface.pop();
                        layer_depth -= 1;
                    }
                }
            }
        }
        while layer_depth > 0 {
            surface.pop();
            layer_depth -= 1;
        }

        surface.pop(); // clip
        surface.pop(); // scale
        surface.pop(); // margin translate

        if options.draw_margin_boxes {
            let active_boxes = doc.margin_boxes_for_page(page_spec.page_index);
            if !active_boxes.is_empty() {
                draw_page_margin_boxes(
                    &mut surface,
                    page_spec,
                    total_pages,
                    &active_boxes,
                    doc.margin_font_fallback.as_ref(),
                    options.print_background,
                    &mut font_cache,
                );
            }
        }

        surface.finish();
        page.finish();
    }

    let pdf = pdf_doc.finish().map_err(|e| PdfEmitError::Encode {
        reason: format!("krilla serialization error: {e}"),
    })?;

    let mut warnings = Vec::new();
    if missing_glyphs.count > 0 {
        let sample: String = missing_glyphs.samples.iter().collect();
        warnings.push(InternalWarning {
            code: InternalWarningCode::MissingGlyphs,
            message: format!(
                "{} glyph(s) fell back to .notdef (sample: `{sample}`); configure --font-dir or ensure matching system/web fonts",
                missing_glyphs.count
            ),
            resource: None,
        });
    }

    Ok(PdfEmitOutput {
        pdf,
        fonts_used: font_cache.used_font_names(),
        warnings,
    })
}

fn build_krilla_metadata(doc: &PaginatedDocument, options: &PdfEmitOptions) -> Metadata {
    let mut meta = Metadata::new();
    if let Some(title) = options
        .metadata
        .title
        .as_deref()
        .or(doc.metadata.title.as_deref())
    {
        meta = meta.title(title.to_string());
    }
    if let Some(subject) = &options.metadata.subject {
        meta = meta.description(subject.clone());
    }
    if !options.metadata.keywords.is_empty() {
        meta = meta.keywords(options.metadata.keywords.clone());
    }
    if let Some(author) = &options.metadata.author {
        meta = meta.authors(vec![author.clone()]);
    }
    if let Some(creator) = &options.metadata.creator {
        meta = meta.creator(creator.clone());
    }
    if let Some(producer) = &options.metadata.producer {
        meta = meta.producer(producer.clone());
    }
    if let Some(lang) = options
        .metadata
        .language
        .as_deref()
        .or(doc.metadata.language.as_deref())
    {
        meta = meta.language(lang.to_string());
    }
    if let Some(dt) = options.metadata.creation_date {
        meta = meta.creation_date(to_krilla_datetime(dt));
    }
    if let Some(doc_id) = &options.metadata.document_id {
        meta = meta.document_id(doc_id.clone());
    }
    meta
}

fn to_krilla_datetime(dt: PdfDateTimeIr) -> DateTime {
    let mut out = DateTime::new(dt.year);
    if let Some(m) = dt.month {
        out = out.month(m);
    }
    if let Some(d) = dt.day {
        out = out.day(d);
    }
    if let Some(h) = dt.hour {
        out = out.hour(h);
    }
    if let Some(m) = dt.minute {
        out = out.minute(m);
    }
    if let Some(s) = dt.second {
        out = out.second(s);
    }
    if let Some(oh) = dt.utc_offset_hour {
        out = out.utc_offset_hour(oh);
    }
    out.utc_offset_minute(dt.utc_offset_minute)
}

#[derive(Default)]
struct MissingGlyphTracker {
    count: usize,
    samples: BTreeSet<char>,
}

impl MissingGlyphTracker {
    fn record(&mut self, sample: Option<char>) {
        self.count += 1;
        if let Some(ch) = sample
            && self.samples.len() < 12
        {
            self.samples.insert(ch);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_box_slice(
    surface: &mut Surface,
    rect: RectPx,
    bg_color: ColorRgba,
    borders: &BorderEdges,
    radii: CornerRadii,
    gradients: &[BackgroundGradientIr],
    box_shadows: &[BoxShadowIr],
    draw_top: bool,
    draw_bottom: bool,
    print_background: bool,
) {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }

    if print_background {
        let opaque_box = bg_color.a >= 0.999
            || gradients.iter().any(|g| {
                let stops = match g {
                    BackgroundGradientIr::Linear { stops, .. }
                    | BackgroundGradientIr::Radial { stops, .. } => stops,
                };
                !stops.is_empty() && stops.iter().all(|s| s.color.a >= 0.999)
            });
        for shadow in box_shadows.iter().rev().filter(|s| !s.inset) {
            draw_outer_box_shadow(surface, rect, radii, shadow, opaque_box);
        }

        if bg_color.is_visible()
            && let Some(path) = build_rounded_rect_path(rect, radii)
        {
            surface.set_stroke(None);
            surface.set_fill(Some(Fill {
                paint: Paint::from(to_krilla_rgb(bg_color)),
                opacity: to_krilla_opacity(bg_color),
                rule: FillRule::NonZero,
            }));
            surface.draw_path(&path);
        }

        if !gradients.is_empty()
            && let Some(path) = build_rounded_rect_path(rect, radii)
        {
            for grad in gradients.iter().rev() {
                draw_gradient_layer(surface, &path, rect, grad);
            }
        }

        for shadow in box_shadows.iter().rev().filter(|s| s.inset) {
            draw_inset_box_shadow(surface, rect, borders, radii, shadow);
        }
    }

    let has_radii = !radii.is_zero();
    if has_radii && draw_top && draw_bottom && borders.top_w > 0.0 && borders.top_color.is_visible()
    {
        if matches!(
            borders.top_style,
            BorderStyleKind::Dashed | BorderStyleKind::Dotted
        ) {
            let half_w = borders.top_w * 0.5;
            let center_rect = RectPx {
                x: rect.x + half_w,
                y: rect.y + half_w,
                w: (rect.w - borders.top_w).max(0.0),
                h: (rect.h - borders.top_w).max(0.0),
            };
            let center_radii = CornerRadii {
                tl: (
                    (radii.tl.0 - half_w).max(0.0),
                    (radii.tl.1 - half_w).max(0.0),
                ),
                tr: (
                    (radii.tr.0 - half_w).max(0.0),
                    (radii.tr.1 - half_w).max(0.0),
                ),
                br: (
                    (radii.br.0 - half_w).max(0.0),
                    (radii.br.1 - half_w).max(0.0),
                ),
                bl: (
                    (radii.bl.0 - half_w).max(0.0),
                    (radii.bl.1 - half_w).max(0.0),
                ),
            };
            if let Some(stroke_path) = build_rounded_rect_path(center_rect, center_radii) {
                stroke_path_styled(
                    surface,
                    &stroke_path,
                    borders.top_w,
                    borders.top_color,
                    borders.top_style,
                );
            }
            return;
        }
        let inner = RectPx {
            x: rect.x + borders.left_w,
            y: rect.y + borders.top_w,
            w: (rect.w - borders.left_w - borders.right_w).max(0.0),
            h: (rect.h - borders.top_w - borders.bottom_w).max(0.0),
        };
        let inner_radii = CornerRadii {
            tl: (
                (radii.tl.0 - borders.left_w).max(0.0),
                (radii.tl.1 - borders.top_w).max(0.0),
            ),
            tr: (
                (radii.tr.0 - borders.right_w).max(0.0),
                (radii.tr.1 - borders.top_w).max(0.0),
            ),
            br: (
                (radii.br.0 - borders.right_w).max(0.0),
                (radii.br.1 - borders.bottom_w).max(0.0),
            ),
            bl: (
                (radii.bl.0 - borders.left_w).max(0.0),
                (radii.bl.1 - borders.bottom_w).max(0.0),
            ),
        };
        if let Some(ring) = build_rounded_ring_path(rect, radii, inner, inner_radii) {
            surface.set_stroke(None);
            surface.set_fill(Some(Fill {
                paint: Paint::from(to_krilla_rgb(borders.top_color)),
                opacity: to_krilla_opacity(borders.top_color),
                rule: FillRule::EvenOdd,
            }));
            surface.draw_path(&ring);
            if borders.left_color != borders.top_color
                && borders.left_w > 0.0
                && borders.left_color.is_visible()
            {
                surface.push_clip_path(&ring, &FillRule::EvenOdd);
                fill_rect(
                    surface,
                    RectPx {
                        x: rect.x,
                        y: rect.y,
                        w: borders.left_w,
                        h: rect.h,
                    },
                    borders.left_color,
                );
                surface.pop();
            }
        }
        return;
    }

    if draw_top && borders.top_w > 0.0 && borders.top_color.is_visible() {
        draw_straight_border_edge(
            surface,
            RectPx {
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: borders.top_w,
            },
            true,
            borders.top_w,
            borders.top_color,
            borders.top_style,
        );
    }
    if draw_bottom && borders.bottom_w > 0.0 && borders.bottom_color.is_visible() {
        draw_straight_border_edge(
            surface,
            RectPx {
                x: rect.x,
                y: rect.y + rect.h - borders.bottom_w,
                w: rect.w,
                h: borders.bottom_w,
            },
            true,
            borders.bottom_w,
            borders.bottom_color,
            borders.bottom_style,
        );
    }
    if borders.left_w > 0.0 && borders.left_color.is_visible() {
        draw_straight_border_edge(
            surface,
            RectPx {
                x: rect.x,
                y: rect.y,
                w: borders.left_w,
                h: rect.h,
            },
            false,
            borders.left_w,
            borders.left_color,
            borders.left_style,
        );
    }
    if borders.right_w > 0.0 && borders.right_color.is_visible() {
        draw_straight_border_edge(
            surface,
            RectPx {
                x: rect.x + rect.w - borders.right_w,
                y: rect.y,
                w: borders.right_w,
                h: rect.h,
            },
            false,
            borders.right_w,
            borders.right_color,
            borders.right_style,
        );
    }
}

fn stroke_dash_for_style(style: BorderStyleKind, width: f32) -> Option<StrokeDash> {
    match style {
        BorderStyleKind::Dashed => Some(StrokeDash {
            array: vec![(3.0 * width).max(1.0), (2.0 * width).max(1.0)],
            offset: 0.0,
        }),
        BorderStyleKind::Dotted => Some(StrokeDash {
            array: vec![width.max(1.0), width.max(1.0)],
            offset: 0.0,
        }),
        BorderStyleKind::Solid | BorderStyleKind::None | BorderStyleKind::Hidden => None,
    }
}

fn stroke_path_styled(
    surface: &mut Surface,
    path: &Path,
    width: f32,
    color: ColorRgba,
    style: BorderStyleKind,
) {
    if matches!(style, BorderStyleKind::None | BorderStyleKind::Hidden)
        || width <= 0.0
        || !color.is_visible()
    {
        return;
    }
    surface.set_fill(None);
    surface.set_stroke(Some(Stroke {
        paint: Paint::from(to_krilla_rgb(color)),
        width,
        miter_limit: 4.0,
        line_cap: LineCap::Butt,
        line_join: LineJoin::Miter,
        opacity: to_krilla_opacity(color),
        dash: stroke_dash_for_style(style, width),
    }));
    surface.draw_path(path);
}

fn draw_straight_border_edge(
    surface: &mut Surface,
    edge_rect: RectPx,
    horizontal: bool,
    width: f32,
    color: ColorRgba,
    style: BorderStyleKind,
) {
    match style {
        BorderStyleKind::None | BorderStyleKind::Hidden => {}
        BorderStyleKind::Solid => fill_rect(surface, edge_rect, color),
        BorderStyleKind::Dashed | BorderStyleKind::Dotted => {
            let mut pb = PathBuilder::new();
            if horizontal {
                let y = edge_rect.y + width * 0.5;
                pb.move_to(edge_rect.x, y);
                pb.line_to(edge_rect.x + edge_rect.w, y);
            } else {
                let x = edge_rect.x + width * 0.5;
                pb.move_to(x, edge_rect.y);
                pb.line_to(x, edge_rect.y + edge_rect.h);
            }
            if let Some(path) = pb.finish() {
                stroke_path_styled(surface, &path, width, color, style);
            }
        }
    }
}

fn draw_list_bullet(surface: &mut Surface, rect: RectPx, shape: BulletShape, color: ColorRgba) {
    if rect.w <= 0.0 || rect.h <= 0.0 || !color.is_visible() {
        return;
    }
    match shape {
        BulletShape::Square => fill_rect(surface, rect, color),
        BulletShape::Disc => {
            let rx = rect.w * 0.5;
            let ry = rect.h * 0.5;
            let radii = CornerRadii {
                tl: (rx, ry),
                tr: (rx, ry),
                br: (rx, ry),
                bl: (rx, ry),
            };
            if let Some(path) = build_rounded_rect_path(rect, radii) {
                surface.set_stroke(None);
                surface.set_fill(Some(Fill {
                    paint: Paint::from(to_krilla_rgb(color)),
                    opacity: to_krilla_opacity(color),
                    rule: FillRule::NonZero,
                }));
                surface.draw_path(&path);
            }
        }
        BulletShape::Circle => {
            let sw = (rect.w * 0.2).clamp(0.7, 1.1);
            let half = sw * 0.5;
            let inset = RectPx {
                x: rect.x + half,
                y: rect.y + half,
                w: (rect.w - sw).max(0.1),
                h: (rect.h - sw).max(0.1),
            };
            let rx = inset.w * 0.5;
            let ry = inset.h * 0.5;
            let radii = CornerRadii {
                tl: (rx, ry),
                tr: (rx, ry),
                br: (rx, ry),
                bl: (rx, ry),
            };
            if let Some(path) = build_rounded_rect_path(inset, radii) {
                stroke_path_styled(surface, &path, sw, color, BorderStyleKind::Solid);
            }
        }
    }
}

fn draw_collapsed_table_grid(surface: &mut Surface, grid: &CollapsedTableGrid) {
    for seg in &grid.segments {
        fill_rect(
            surface,
            RectPx {
                x: seg.x,
                y: seg.y,
                w: seg.w,
                h: seg.h,
            },
            seg.color,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_inline_lines(
    surface: &mut Surface,
    inline: &InlineLayoutIr,
    line_range: Range<usize>,
    origin_x: f32,
    origin_y: f32,
    print_background: bool,
    font_cache: &mut FontCache,
    missing_glyphs: &mut MissingGlyphTracker,
) {
    for (line_idx, line) in inline.lines.iter().enumerate() {
        if !line_range.contains(&line_idx) {
            continue;
        }

        if print_background {
            for bg in &line.span_backgrounds {
                fill_rect(
                    surface,
                    RectPx {
                        x: origin_x + bg.x,
                        y: origin_y + bg.y,
                        w: bg.w,
                        h: bg.h,
                    },
                    bg.color,
                );
            }
        }

        for run in &line.runs {
            if !run.font_size.is_finite() || run.font_size <= 0.0 || !run.color.is_visible() {
                continue;
            }
            let Some(krilla_font) = font_cache.get_or_insert(&run.font) else {
                continue;
            };

            let mut krilla_glyphs = Vec::with_capacity(run.glyphs.len());
            for g in &run.glyphs {
                if g.is_missing {
                    missing_glyphs.record(g.sample_char);
                }
                krilla_glyphs.push(KrillaGlyph::new(
                    GlyphId::new(g.id),
                    g.x_advance_em,
                    g.x_offset_em,
                    g.y_offset_em,
                    0.0,
                    g.text_range.clone(),
                    None,
                ));
            }
            if krilla_glyphs.is_empty() {
                continue;
            }

            let fill = Fill {
                paint: Paint::from(to_krilla_rgb(run.color)),
                opacity: to_krilla_opacity(run.color),
                rule: FillRule::NonZero,
            };
            surface.set_fill(Some(fill));
            if run.font.embolden {
                surface.set_stroke(Some(Stroke {
                    paint: Paint::from(to_krilla_rgb(run.color)),
                    width: (run.font_size * 0.03).max(0.25),
                    opacity: to_krilla_opacity(run.color),
                    ..Default::default()
                }));
            } else {
                surface.set_stroke(None);
            }

            let start_x = origin_x + run.offset_x;
            let start_y = (origin_y + run.baseline_y).round();

            if let Some(deg) = run.font.skew_deg
                && deg.abs() > 1e-3
            {
                let kx = -deg.to_radians().tan();
                surface.push_transform(&Transform::from_translate(start_x, start_y));
                surface.push_transform(&Transform::from_skew(kx, 0.0));
                surface.draw_glyphs(
                    Point::from_xy(0.0, 0.0),
                    &krilla_glyphs,
                    krilla_font,
                    &run.text,
                    run.font_size,
                    false,
                );
                surface.pop();
                surface.pop();
            } else {
                surface.draw_glyphs(
                    Point::from_xy(start_x, start_y),
                    &krilla_glyphs,
                    krilla_font,
                    &run.text,
                    run.font_size,
                    false,
                );
            }
        }
    }
}

#[cfg(feature = "svg")]
fn draw_inline_svg(surface: &mut Surface, svg_xml: &str, rect: RectPx) {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let opts = usvg::Options::default();
    let Ok(tree) = usvg::Tree::from_str(svg_xml, &opts) else {
        return;
    };
    let Some(size) = Size::from_wh(rect.w, rect.h) else {
        return;
    };
    surface.push_transform(&Transform::from_translate(rect.x, rect.y));
    surface.draw_svg(&tree, size, SvgSettings::default());
    surface.pop();
}

#[cfg(not(feature = "svg"))]
fn draw_inline_svg(_surface: &mut Surface, _svg_xml: &str, _rect: RectPx) {}

fn draw_raster_image(
    surface: &mut Surface,
    raster: &RasterImageIr,
    rect: RectPx,
    radii: CornerRadii,
) {
    if rect.w <= 0.0 || rect.h <= 0.0 || raster.width == 0 || raster.height == 0 {
        return;
    }
    let expected_len = (raster.width as usize)
        .saturating_mul(raster.height as usize)
        .saturating_mul(4);
    if raster.rgba8.len() < expected_len {
        return;
    }
    let Some(size) = Size::from_wh(rect.w, rect.h) else {
        return;
    };
    let clipped = !radii.is_zero()
        && if let Some(path) = build_rounded_rect_path(rect, radii) {
            surface.push_clip_path(&path, &FillRule::NonZero);
            true
        } else {
            false
        };
    let image = krilla::image::Image::from_rgba8(
        raster.rgba8.as_ref().clone(),
        raster.width,
        raster.height,
    );
    surface.push_transform(&Transform::from_translate(rect.x, rect.y));
    surface.draw_image(image, size);
    surface.pop();
    if clipped {
        surface.pop();
    }
}

fn draw_page_margin_boxes(
    surface: &mut Surface,
    page: &PageSpec,
    total_pages: usize,
    rules: &[MarginBoxRule],
    fallback_font: Option<&FontBlobRef>,
    print_background: bool,
    font_cache: &mut FontCache,
) {
    let page_num = page.page_index + 1;
    let band_x_pt = page.margin_left_px * PT_PER_PX;
    let band_w_pt =
        ((page.width_px - page.margin_left_px - page.margin_right_px) * PT_PER_PX).max(0.0);
    let top_band_h_pt = page.margin_top_px * PT_PER_PX;
    let bottom_band_y_pt = (page.height_px - page.margin_bottom_px) * PT_PER_PX;
    let bottom_band_h_pt = page.margin_bottom_px * PT_PER_PX;

    let has_top_left = rules.iter().any(|r| r.area == "top-left");
    let has_top_center = rules.iter().any(|r| r.area == "top-center");
    let has_top_right = rules.iter().any(|r| r.area == "top-right");
    let has_bot_left = rules.iter().any(|r| r.area == "bottom-left");
    let has_bot_center = rules.iter().any(|r| r.area == "bottom-center");
    let has_bot_right = rules.iter().any(|r| r.area == "bottom-right");

    for rule in rules {
        let (is_top, slot_kind) = match rule.area.as_str() {
            "top-left" => (true, MarginTextAlign::Left),
            "top-center" => (true, MarginTextAlign::Center),
            "top-right" => (true, MarginTextAlign::Right),
            "bottom-left" => (false, MarginTextAlign::Left),
            "bottom-center" => (false, MarginTextAlign::Center),
            "bottom-right" => (false, MarginTextAlign::Right),
            _ => continue,
        };

        let band_y_pt = if is_top { 0.0 } else { bottom_band_y_pt };
        let band_h_pt = if is_top {
            top_band_h_pt
        } else {
            bottom_band_h_pt
        };
        if band_w_pt <= 0.0 || band_h_pt <= 0.0 {
            continue;
        }

        let (has_l, has_c, has_r) = if is_top {
            (has_top_left, has_top_center, has_top_right)
        } else {
            (has_bot_left, has_bot_center, has_bot_right)
        };
        let (slot_x_pt, slot_w_pt) =
            compute_margin_slot_span(band_x_pt, band_w_pt, slot_kind, has_l, has_c, has_r);

        let box_rect_pt = RectPx {
            x: slot_x_pt,
            y: band_y_pt,
            w: slot_w_pt,
            h: band_h_pt,
        };
        let scaled_borders = BorderEdges {
            top_w: rule.borders.top_w * PT_PER_PX,
            right_w: rule.borders.right_w * PT_PER_PX,
            bottom_w: rule.borders.bottom_w * PT_PER_PX,
            left_w: rule.borders.left_w * PT_PER_PX,
            ..rule.borders
        };
        draw_box_slice(
            surface,
            box_rect_pt,
            rule.bg_color,
            &scaled_borders,
            CornerRadii::default(),
            &[],
            &[],
            true,
            true,
            print_background,
        );

        let text = format_margin_content(&rule.content_parts, page_num, total_pages);
        if text.is_empty() {
            continue;
        }

        let mut candidates: Vec<&FontBlobRef> = rule.font_chain.iter().collect();
        if let Some(fb) = fallback_font
            && !candidates
                .iter()
                .any(|c| c.blob_id == fb.blob_id && c.face_index == fb.face_index)
        {
            candidates.push(fb);
        }
        if candidates.is_empty() {
            continue;
        }

        let font_size_pt = rule.font_size_px * PT_PER_PX;
        let (runs, text_w_pt, ascent_pt, descent_pt) =
            shape_margin_text_runs(&text, font_size_pt, &candidates);
        if runs.is_empty() {
            continue;
        }

        let inner_x_pt = box_rect_pt.x + scaled_borders.left_w + rule.padding.left * PT_PER_PX;
        let inner_y_pt = box_rect_pt.y + scaled_borders.top_w + rule.padding.top * PT_PER_PX;
        let inner_w_pt = (box_rect_pt.w
            - scaled_borders.left_w
            - scaled_borders.right_w
            - (rule.padding.left + rule.padding.right) * PT_PER_PX)
            .max(0.0);
        let inner_h_pt = (box_rect_pt.h
            - scaled_borders.top_w
            - scaled_borders.bottom_w
            - (rule.padding.top + rule.padding.bottom) * PT_PER_PX)
            .max(0.0);

        let align = rule.text_align.unwrap_or(slot_kind);
        let start_x_pt = match align {
            MarginTextAlign::Left => inner_x_pt,
            MarginTextAlign::Center => inner_x_pt + (inner_w_pt - text_w_pt) * 0.5,
            MarginTextAlign::Right => inner_x_pt + inner_w_pt - text_w_pt,
        };

        let baseline_y_pt = match rule.vertical_align {
            MarginVerticalAlign::Top => inner_y_pt + ascent_pt,
            MarginVerticalAlign::Middle => {
                inner_y_pt + (inner_h_pt - (ascent_pt + descent_pt)) * 0.5 + ascent_pt
            }
            MarginVerticalAlign::Bottom => inner_y_pt + inner_h_pt - descent_pt,
        };

        let color = if rule.color.is_visible() {
            rule.color
        } else {
            ColorRgba::BLACK
        };
        let fill = Fill {
            paint: Paint::from(to_krilla_rgb(color)),
            opacity: to_krilla_opacity(color),
            rule: FillRule::NonZero,
        };

        let mut cursor_x_pt = start_x_pt;
        for run in runs {
            let Some(krilla_font) = font_cache.get_or_insert(run.font) else {
                cursor_x_pt += run.advance_pt;
                continue;
            };
            surface.set_fill(Some(fill.clone()));
            if run.font.embolden {
                surface.set_stroke(Some(Stroke {
                    paint: Paint::from(to_krilla_rgb(color)),
                    width: (font_size_pt * 0.03).max(0.25),
                    opacity: to_krilla_opacity(color),
                    ..Default::default()
                }));
            } else {
                surface.set_stroke(None);
            }

            if let Some(deg) = run.font.skew_deg
                && deg.abs() > 1e-3
            {
                let kx = -deg.to_radians().tan();
                surface.push_transform(&Transform::from_translate(cursor_x_pt, baseline_y_pt));
                surface.push_transform(&Transform::from_skew(kx, 0.0));
                surface.draw_glyphs(
                    Point::from_xy(0.0, 0.0),
                    &run.glyphs,
                    krilla_font,
                    run.text,
                    font_size_pt,
                    false,
                );
                surface.pop();
                surface.pop();
            } else {
                surface.draw_glyphs(
                    Point::from_xy(cursor_x_pt, baseline_y_pt),
                    &run.glyphs,
                    krilla_font,
                    run.text,
                    font_size_pt,
                    false,
                );
            }
            cursor_x_pt += run.advance_pt;
        }
    }
}

fn compute_margin_slot_span(
    band_x_pt: f32,
    band_w_pt: f32,
    slot: MarginTextAlign,
    has_l: bool,
    has_c: bool,
    has_r: bool,
) -> (f32, f32) {
    let active_count = usize::from(has_l) + usize::from(has_c) + usize::from(has_r);
    if active_count <= 1 {
        return (band_x_pt, band_w_pt);
    }
    match (has_l, has_c, has_r) {
        (true, false, true) => {
            let half = band_w_pt * 0.5;
            match slot {
                MarginTextAlign::Left => (band_x_pt, half),
                MarginTextAlign::Right => (band_x_pt + half, half),
                MarginTextAlign::Center => (band_x_pt, band_w_pt),
            }
        }
        (true, true, false) => match slot {
            MarginTextAlign::Left => (band_x_pt, band_w_pt * 0.35),
            MarginTextAlign::Center => (band_x_pt, band_w_pt),
            MarginTextAlign::Right => (band_x_pt + band_w_pt * 0.65, band_w_pt * 0.35),
        },
        (false, true, true) => match slot {
            MarginTextAlign::Center => (band_x_pt, band_w_pt),
            MarginTextAlign::Right => (band_x_pt + band_w_pt * 0.65, band_w_pt * 0.35),
            MarginTextAlign::Left => (band_x_pt, band_w_pt * 0.35),
        },
        _ => {
            let third = band_w_pt / 3.0;
            match slot {
                MarginTextAlign::Left => (band_x_pt, third),
                MarginTextAlign::Center => (band_x_pt + third, third),
                MarginTextAlign::Right => (band_x_pt + third * 2.0, third),
            }
        }
    }
}

fn format_margin_content(
    parts: &[MarginContentPart],
    page_num: usize,
    total_pages: usize,
) -> String {
    let mut text = String::new();
    for part in parts {
        match part {
            MarginContentPart::Literal(s) => text.push_str(s),
            MarginContentPart::CounterPage => text.push_str(&page_num.to_string()),
            MarginContentPart::CounterPages => text.push_str(&total_pages.to_string()),
            MarginContentPart::CounterPageFormatted(style) => {
                text.push_str(&format_counter(page_num, *style));
            }
            MarginContentPart::CounterPagesFormatted(style) => {
                text.push_str(&format_counter(total_pages, *style));
            }
        }
    }
    text
}

fn format_counter(n: usize, style: CounterStyle) -> String {
    match style {
        CounterStyle::Decimal => n.to_string(),
        CounterStyle::LowerRoman => to_roman(n).to_ascii_lowercase(),
        CounterStyle::UpperRoman => to_roman(n),
        CounterStyle::LowerAlpha => to_alpha(n).to_ascii_lowercase(),
        CounterStyle::UpperAlpha => to_alpha(n),
    }
}

fn to_roman(mut n: usize) -> String {
    if n == 0 || n >= 4000 {
        return n.to_string();
    }
    const TABLE: [(usize, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for &(val, sym) in &TABLE {
        while n >= val {
            out.push_str(sym);
            n -= val;
        }
    }
    out
}

fn to_alpha(mut n: usize) -> String {
    if n == 0 {
        return "0".to_string();
    }
    let mut chars = Vec::new();
    while n > 0 {
        n -= 1;
        chars.push((b'A' + (n % 26) as u8) as char);
        n /= 26;
    }
    chars.into_iter().rev().collect()
}

#[inline]
fn to_krilla_rgb(c: ColorRgba) -> rgb::Color {
    rgb::Color::new(c.r, c.g, c.b)
}

#[inline]
fn to_krilla_opacity(c: ColorRgba) -> NormalizedF32 {
    NormalizedF32::new(c.a.clamp(0.0, 1.0)).unwrap_or(NormalizedF32::ONE)
}

fn fill_rect(surface: &mut Surface, rect: RectPx, color: ColorRgba) {
    if rect.w <= 0.0 || rect.h <= 0.0 || !color.is_visible() {
        return;
    }
    if let Some(path) = build_rect_path(rect) {
        surface.set_stroke(None);
        surface.set_fill(Some(Fill {
            paint: Paint::from(to_krilla_rgb(color)),
            opacity: to_krilla_opacity(color),
            rule: FillRule::NonZero,
        }));
        surface.draw_path(&path);
    }
}

fn build_rect_path(r: RectPx) -> Option<Path> {
    if r.w <= 0.0 || r.h <= 0.0 {
        return None;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(r.x, r.y);
    pb.line_to(r.x + r.w, r.y);
    pb.line_to(r.x + r.w, r.y + r.h);
    pb.line_to(r.x, r.y + r.h);
    pb.close();
    pb.finish()
}

fn push_rounded_rect_subpath(pb: &mut PathBuilder, r: RectPx, radii: CornerRadii) {
    const K: f32 = 0.5522848;
    let x0 = r.x;
    let y0 = r.y;
    let x1 = r.x + r.w;
    let y1 = r.y + r.h;

    let (tlx, tly) = (radii.tl.0.min(r.w * 0.5), radii.tl.1.min(r.h * 0.5));
    let (trx, try_) = (radii.tr.0.min(r.w * 0.5), radii.tr.1.min(r.h * 0.5));
    let (brx, bry) = (radii.br.0.min(r.w * 0.5), radii.br.1.min(r.h * 0.5));
    let (blx, bly) = (radii.bl.0.min(r.w * 0.5), radii.bl.1.min(r.h * 0.5));

    pb.move_to(x0 + tlx, y0);
    pb.line_to(x1 - trx, y0);
    if trx > 0.0 || try_ > 0.0 {
        pb.cubic_to(
            x1 - trx * (1.0 - K),
            y0,
            x1,
            y0 + try_ * (1.0 - K),
            x1,
            y0 + try_,
        );
    }
    pb.line_to(x1, y1 - bry);
    if brx > 0.0 || bry > 0.0 {
        pb.cubic_to(
            x1,
            y1 - bry * (1.0 - K),
            x1 - brx * (1.0 - K),
            y1,
            x1 - brx,
            y1,
        );
    }
    pb.line_to(x0 + blx, y1);
    if blx > 0.0 || bly > 0.0 {
        pb.cubic_to(
            x0 + blx * (1.0 - K),
            y1,
            x0,
            y1 - bly * (1.0 - K),
            x0,
            y1 - bly,
        );
    }
    pb.line_to(x0, y0 + tly);
    if tlx > 0.0 || tly > 0.0 {
        pb.cubic_to(
            x0,
            y0 + tly * (1.0 - K),
            x0 + tlx * (1.0 - K),
            y0,
            x0 + tlx,
            y0,
        );
    }
    pb.close();
}

fn build_rounded_rect_path(r: RectPx, radii: CornerRadii) -> Option<Path> {
    if r.w <= 0.0 || r.h <= 0.0 {
        return None;
    }
    if radii.is_zero() {
        return build_rect_path(r);
    }
    let mut pb = PathBuilder::new();
    push_rounded_rect_subpath(&mut pb, r, radii);
    pb.finish()
}

fn build_rounded_ring_path(
    outer: RectPx,
    outer_r: CornerRadii,
    inner: RectPx,
    inner_r: CornerRadii,
) -> Option<Path> {
    if outer.w <= 0.0 || outer.h <= 0.0 {
        return None;
    }
    let mut pb = PathBuilder::new();
    push_rounded_rect_subpath(&mut pb, outer, outer_r);
    if inner.w > 0.0 && inner.h > 0.0 {
        push_rounded_rect_subpath(&mut pb, inner, inner_r);
    }
    pb.finish()
}

#[inline]
fn affine_to_krilla(m: Affine2D) -> Transform {
    Transform::from_row(m.a, m.b, m.c, m.d, m.e, m.f)
}

fn fill_path_rgba(surface: &mut Surface, path: &Path, color: ColorRgba, rule: FillRule) {
    if !color.is_visible() {
        return;
    }
    surface.set_stroke(None);
    surface.set_fill(Some(Fill {
        paint: Paint::from(to_krilla_rgb(color)),
        opacity: to_krilla_opacity(color),
        rule,
    }));
    surface.draw_path(path);
}

fn draw_gradient_layer(
    surface: &mut Surface,
    path: &Path,
    rect: RectPx,
    grad: &BackgroundGradientIr,
) {
    match grad {
        BackgroundGradientIr::Linear {
            x1,
            y1,
            x2,
            y2,
            stops,
            repeating,
        } => {
            if stops.is_empty() {
                return;
            }
            if stops.len() == 1 || (x2 - x1).hypot(y2 - y1) < 1e-4 {
                fill_path_rgba(
                    surface,
                    path,
                    stops.last().unwrap().color,
                    FillRule::NonZero,
                );
                return;
            }
            let paint = LinearGradient {
                x1: rect.x + *x1,
                y1: rect.y + *y1,
                x2: rect.x + *x2,
                y2: rect.y + *y2,
                transform: Transform::identity(),
                spread_method: if *repeating {
                    SpreadMethod::Repeat
                } else {
                    SpreadMethod::Pad
                },
                stops: to_krilla_stops(stops),
                anti_alias: true,
            };
            surface.set_stroke(None);
            surface.set_fill(Some(Fill {
                paint: Paint::from(paint),
                opacity: NormalizedF32::ONE,
                rule: FillRule::NonZero,
            }));
            surface.draw_path(path);
        }
        BackgroundGradientIr::Radial {
            cx,
            cy,
            rx,
            ry,
            stops,
            repeating,
        } => {
            if stops.is_empty() {
                return;
            }
            if stops.len() == 1 {
                fill_path_rgba(
                    surface,
                    path,
                    stops.last().unwrap().color,
                    FillRule::NonZero,
                );
                return;
            }
            let rx_safe = rx.max(1e-3);
            let ry_safe = ry.max(1e-3);
            let (eff_rx, eff_ry, resolved_stops) = if *repeating {
                let corner_dist = [(0.0, 0.0), (rect.w, 0.0), (0.0, rect.h), (rect.w, rect.h)]
                    .into_iter()
                    .map(|(px, py)| ((px - *cx) / rx_safe).hypot((py - *cy) / ry_safe))
                    .fold(1.0_f32, f32::max);
                let expanded = expand_repeating_radial_stops(stops, corner_dist);
                (rx_safe * corner_dist, ry_safe * corner_dist, expanded)
            } else {
                (rx_safe, ry_safe, stops.clone())
            };
            let paint = RadialGradient {
                fx: 0.0,
                fy: 0.0,
                fr: 0.0,
                cx: 0.0,
                cy: 0.0,
                cr: 1.0,
                transform: Transform::from_row(
                    eff_rx,
                    0.0,
                    0.0,
                    eff_ry,
                    rect.x + *cx,
                    rect.y + *cy,
                ),
                spread_method: SpreadMethod::Pad,
                stops: to_krilla_stops(&resolved_stops),
                anti_alias: true,
            };
            surface.set_stroke(None);
            surface.set_fill(Some(Fill {
                paint: Paint::from(paint),
                opacity: NormalizedF32::ONE,
                rule: FillRule::NonZero,
            }));
            surface.draw_path(path);
        }
    }
}

fn to_krilla_stops(stops: &[GradientStopIr]) -> Vec<Stop> {
    stops
        .iter()
        .map(|s| Stop {
            offset: NormalizedF32::new(s.offset.clamp(0.0, 1.0)).unwrap_or(NormalizedF32::ZERO),
            color: to_krilla_rgb(s.color).into(),
            opacity: to_krilla_opacity(s.color),
        })
        .collect()
}

fn expand_repeating_radial_stops(stops: &[GradientStopIr], max_r: f32) -> Vec<GradientStopIr> {
    let first = stops.first().map(|s| s.offset).unwrap_or(0.0);
    let last = stops.last().map(|s| s.offset).unwrap_or(1.0);
    let period = last - first;
    if period <= 1e-4 {
        return stops
            .iter()
            .map(|s| GradientStopIr {
                offset: (s.offset / max_r).clamp(0.0, 1.0),
                color: s.color,
            })
            .collect();
    }

    let min_k = ((-first) / period).floor() as i32;
    let max_k = (((max_r - first) / period).ceil() as i32).min(min_k + 64);
    let mut out = Vec::new();
    for k in min_k..=max_k {
        let shift = (k as f32) * period - first;
        for s in stops {
            let pos = (first + (s.offset - first) + shift) / max_r;
            if (-1e-4..=1.0 + 1e-4).contains(&pos) {
                out.push(GradientStopIr {
                    offset: pos.clamp(0.0, 1.0),
                    color: s.color,
                });
            }
        }
    }
    if out.len() < 2 {
        return stops
            .iter()
            .map(|s| GradientStopIr {
                offset: (s.offset / max_r).clamp(0.0, 1.0),
                color: s.color,
            })
            .collect();
    }
    out
}

fn adjust_shadow_radii(r: CornerRadii, spread: f32) -> CornerRadii {
    let adj = |v: f32| if v > 0.0 { (v + spread).max(0.0) } else { 0.0 };
    CornerRadii {
        tl: (adj(r.tl.0), adj(r.tl.1)),
        tr: (adj(r.tr.0), adj(r.tr.1)),
        br: (adj(r.br.0), adj(r.br.1)),
        bl: (adj(r.bl.0), adj(r.bl.1)),
    }
}

fn blur_ring_radii(r: CornerRadii, outward_delta: f32) -> CornerRadii {
    let adj = |v: f32| {
        if v > 0.0 {
            (v + outward_delta).max(0.0)
        } else if outward_delta > 0.0 {
            outward_delta * 0.5
        } else {
            0.0
        }
    };
    CornerRadii {
        tl: (adj(r.tl.0), adj(r.tl.1)),
        tr: (adj(r.tr.0), adj(r.tr.1)),
        br: (adj(r.br.0), adj(r.br.1)),
        bl: (adj(r.bl.0), adj(r.bl.1)),
    }
}

/// Computes `(delta, per_layer_alpha)` pairs for concentric blur rings using a
/// Gaussian CDF target and Porter-Duff over-compositing compensation.
fn compute_blur_ring_schedule(blur: f32, target_alpha: f32) -> Vec<(f32, f32)> {
    let steps = (blur.ceil() as usize).clamp(8, 24);
    let sigma = (blur * 0.5).max(1e-4);
    let half_span = blur * 1.25;
    let mut schedule = Vec::with_capacity(steps);
    let mut cum_alpha = 0.0_f32;
    for i in 0..steps {
        let frac = (i as f32 + 0.5) / (steps as f32);
        let delta = half_span * (1.0 - 2.0 * frac);
        let z = -delta / sigma;
        let target_cum = (target_alpha * gaussian_cdf(z)).clamp(0.0, 0.999);
        let layer_alpha = if target_cum > cum_alpha && (1.0 - cum_alpha) > 1e-5 {
            ((target_cum - cum_alpha) / (1.0 - cum_alpha)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if layer_alpha > 1e-4 {
            cum_alpha = cum_alpha + layer_alpha * (1.0 - cum_alpha);
            schedule.push((delta, layer_alpha));
        }
    }
    schedule
}

fn gaussian_cdf(z: f32) -> f32 {
    let x = f64::from(z.abs()) * std::f64::consts::FRAC_1_SQRT_2;
    let t = 1.0 / (1.0 + 0.3275911 * x);
    let poly = ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t
        + 0.254829592)
        * t;
    let erf_abs = 1.0 - poly * (-x * x).exp();
    let erf = if z >= 0.0 { erf_abs } else { -erf_abs };
    (0.5 * (1.0 + erf)) as f32
}

fn draw_outer_box_shadow(
    surface: &mut Surface,
    rect: RectPx,
    radii: CornerRadii,
    shadow: &BoxShadowIr,
    opaque_box: bool,
) {
    if !shadow.color.is_visible() {
        return;
    }
    let margin = shadow.blur_radius * 1.35
        + shadow.spread_radius.abs()
        + shadow.offset_x.abs()
        + shadow.offset_y.abs()
        + 8.0;
    let outer_bounds = RectPx {
        x: rect.x - margin,
        y: rect.y - margin,
        w: rect.w + margin * 2.0,
        h: rect.h + margin * 2.0,
    };
    let (cutout_rect, cutout_radii) = if opaque_box && rect.w > 1.0 && rect.h > 1.0 {
        (
            RectPx {
                x: rect.x + 0.5,
                y: rect.y + 0.5,
                w: rect.w - 1.0,
                h: rect.h - 1.0,
            },
            adjust_shadow_radii(radii, -0.5),
        )
    } else {
        (rect, radii)
    };
    let Some(cutout_clip) = build_rounded_ring_path(
        outer_bounds,
        CornerRadii::default(),
        cutout_rect,
        cutout_radii,
    ) else {
        return;
    };

    let base_rect = RectPx {
        x: rect.x + shadow.offset_x - shadow.spread_radius,
        y: rect.y + shadow.offset_y - shadow.spread_radius,
        w: rect.w + shadow.spread_radius * 2.0,
        h: rect.h + shadow.spread_radius * 2.0,
    };
    let base_radii = adjust_shadow_radii(radii, shadow.spread_radius);

    surface.push_clip_path(&cutout_clip, &FillRule::EvenOdd);
    if shadow.blur_radius <= 0.25 {
        if let Some(path) = build_rounded_rect_path(base_rect, base_radii) {
            fill_path_rgba(surface, &path, shadow.color, FillRule::NonZero);
        }
    } else {
        surface.push_opacity(to_krilla_opacity(shadow.color));
        for (delta, layer_alpha) in compute_blur_ring_schedule(shadow.blur_radius, 1.0) {
            let ring_rect = RectPx {
                x: base_rect.x - delta,
                y: base_rect.y - delta,
                w: base_rect.w + 2.0 * delta,
                h: base_rect.h + 2.0 * delta,
            };
            if ring_rect.w <= 0.0 || ring_rect.h <= 0.0 {
                break;
            }
            let ring_radii = blur_ring_radii(base_radii, delta);
            if let Some(path) = build_rounded_rect_path(ring_rect, ring_radii) {
                let col = ColorRgba {
                    a: layer_alpha,
                    ..shadow.color
                };
                fill_path_rgba(surface, &path, col, FillRule::NonZero);
            }
        }
        surface.pop();
    }
    surface.pop();
}

fn draw_inset_box_shadow(
    surface: &mut Surface,
    rect: RectPx,
    borders: &BorderEdges,
    radii: CornerRadii,
    shadow: &BoxShadowIr,
) {
    if !shadow.color.is_visible() {
        return;
    }
    let pad_rect = RectPx {
        x: rect.x + borders.left_w,
        y: rect.y + borders.top_w,
        w: (rect.w - borders.left_w - borders.right_w).max(0.0),
        h: (rect.h - borders.top_w - borders.bottom_w).max(0.0),
    };
    let pad_radii = CornerRadii {
        tl: (
            (radii.tl.0 - borders.left_w).max(0.0),
            (radii.tl.1 - borders.top_w).max(0.0),
        ),
        tr: (
            (radii.tr.0 - borders.right_w).max(0.0),
            (radii.tr.1 - borders.top_w).max(0.0),
        ),
        br: (
            (radii.br.0 - borders.right_w).max(0.0),
            (radii.br.1 - borders.bottom_w).max(0.0),
        ),
        bl: (
            (radii.bl.0 - borders.left_w).max(0.0),
            (radii.bl.1 - borders.bottom_w).max(0.0),
        ),
    };
    let Some(pad_clip) = build_rounded_rect_path(pad_rect, pad_radii) else {
        return;
    };

    let cover_margin = shadow.offset_x.abs()
        + shadow.offset_y.abs()
        + shadow.blur_radius * 1.35
        + shadow.spread_radius.abs()
        + 8.0;
    let outer_cover = RectPx {
        x: pad_rect.x - cover_margin,
        y: pad_rect.y - cover_margin,
        w: pad_rect.w + cover_margin * 2.0,
        h: pad_rect.h + cover_margin * 2.0,
    };
    let nominal_cutout = RectPx {
        x: pad_rect.x + shadow.offset_x + shadow.spread_radius,
        y: pad_rect.y + shadow.offset_y + shadow.spread_radius,
        w: pad_rect.w - 2.0 * shadow.spread_radius,
        h: pad_rect.h - 2.0 * shadow.spread_radius,
    };
    let cutout_base_radii = adjust_shadow_radii(pad_radii, -shadow.spread_radius);

    surface.push_clip_path(&pad_clip, &FillRule::NonZero);
    if shadow.blur_radius <= 0.25 {
        if let Some(ring) = build_rounded_ring_path(
            outer_cover,
            CornerRadii::default(),
            nominal_cutout,
            cutout_base_radii,
        ) {
            fill_path_rgba(surface, &ring, shadow.color, FillRule::EvenOdd);
        }
    } else {
        surface.push_opacity(to_krilla_opacity(shadow.color));
        for (inward_delta, layer_alpha) in compute_blur_ring_schedule(shadow.blur_radius, 1.0) {
            let cutout = RectPx {
                x: nominal_cutout.x + inward_delta,
                y: nominal_cutout.y + inward_delta,
                w: nominal_cutout.w - 2.0 * inward_delta,
                h: nominal_cutout.h - 2.0 * inward_delta,
            };
            let cutout_radii = blur_ring_radii(cutout_base_radii, -inward_delta);
            if let Some(ring) =
                build_rounded_ring_path(outer_cover, CornerRadii::default(), cutout, cutout_radii)
            {
                let col = ColorRgba {
                    a: layer_alpha,
                    ..shadow.color
                };
                fill_path_rgba(surface, &ring, col, FillRule::EvenOdd);
            }
        }
        surface.pop();
    }
    surface.pop();
}

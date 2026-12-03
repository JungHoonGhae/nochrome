use std::collections::BTreeSet;
use std::ops::Range;

use krilla::color::rgb;
#[cfg(feature = "svg")]
use krilla::geom::Size;
use krilla::geom::{Path, PathBuilder, Point, Transform};
use krilla::metadata::{DateTime, Metadata};
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{Fill, FillRule, Paint, Stroke};
use krilla::surface::Surface;
use krilla::text::{GlyphId, KrillaGlyph, TextDirection};
use krilla::{Document, SerializeSettings};
#[cfg(feature = "svg")]
use krilla_svg::{SurfaceExt as _, SvgSettings};
use nochrome_ir::{
    BorderEdges, CollapsedTableGrid, ColorRgba, CornerRadii, FragmentKind, InlineLayoutIr,
    InternalWarning, InternalWarningCode, MarginBoxRule, MarginContentPart, PT_PER_PX, PageSpec,
    PaginatedDocument, RectPx,
};

use crate::font::{FontCache, measure_text_width_pt};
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
            x: -2.0,
            y: -2.0,
            w: (page_spec.content_width_px / scale) + 4.0,
            h: (page_spec.content_height_px / scale) + 4.0,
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
                    draw_top,
                    draw_bottom,
                } => {
                    draw_box_slice(
                        &mut surface,
                        frag.rect,
                        *bg_color,
                        borders,
                        *radii,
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
                FragmentKind::CollapsedTableBorders(grid) => {
                    draw_collapsed_table_grid(&mut surface, grid);
                }
            }
        }

        surface.pop(); // clip
        surface.pop(); // scale
        surface.pop(); // margin translate

        if options.draw_margin_boxes && !doc.margin_boxes.is_empty() {
            draw_page_margin_boxes(
                &mut surface,
                page_spec,
                total_pages,
                &doc.margin_boxes,
                doc.margin_font_fallback.as_ref(),
                &mut font_cache,
            );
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
    draw_top: bool,
    draw_bottom: bool,
    print_background: bool,
) {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }

    if print_background
        && bg_color.is_visible()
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

    let has_radii = !radii.is_zero();
    if has_radii && draw_top && draw_bottom && borders.top_w > 0.0 && borders.top_color.is_visible()
    {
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
        }
        if borders.left_color != borders.top_color
            && borders.left_w > 0.0
            && borders.left_color.is_visible()
        {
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
        }
        return;
    }

    if draw_top && borders.top_w > 0.0 && borders.top_color.is_visible() {
        fill_rect(
            surface,
            RectPx {
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: borders.top_w,
            },
            borders.top_color,
        );
    }
    if draw_bottom && borders.bottom_w > 0.0 && borders.bottom_color.is_visible() {
        fill_rect(
            surface,
            RectPx {
                x: rect.x,
                y: rect.y + rect.h - borders.bottom_w,
                w: rect.w,
                h: borders.bottom_w,
            },
            borders.bottom_color,
        );
    }
    if borders.left_w > 0.0 && borders.left_color.is_visible() {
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
    }
    if borders.right_w > 0.0 && borders.right_color.is_visible() {
        fill_rect(
            surface,
            RectPx {
                x: rect.x + rect.w - borders.right_w,
                y: rect.y,
                w: borders.right_w,
                h: rect.h,
            },
            borders.right_color,
        );
    }
}

fn draw_collapsed_table_grid(surface: &mut Surface, grid: &CollapsedTableGrid) {
    for &(y, x0, x1) in &grid.h_lines {
        fill_rect(
            surface,
            RectPx {
                x: x0,
                y,
                w: (x1 - x0).max(0.0),
                h: grid.border_y,
            },
            grid.color,
        );
    }
    for &(x, y0, y1) in &grid.v_lines {
        fill_rect(
            surface,
            RectPx {
                x,
                y: y0,
                w: grid.border_x,
                h: (y1 - y0).max(0.0),
            },
            grid.color,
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
            let start_y = origin_y + run.baseline_y;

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

fn draw_page_margin_boxes(
    surface: &mut Surface,
    page: &PageSpec,
    total_pages: usize,
    rules: &[MarginBoxRule],
    fallback_font: Option<&nochrome_ir::FontBlobRef>,
    font_cache: &mut FontCache,
) {
    let Some(font_ref) = fallback_font else {
        return;
    };
    let Some(krilla_font) = font_cache.get_or_insert(font_ref) else {
        return;
    };
    let page_num = page.page_index + 1;

    for rule in rules {
        let mut text = String::new();
        for part in &rule.content_parts {
            match part {
                MarginContentPart::Literal(s) => text.push_str(s),
                MarginContentPart::CounterPage => text.push_str(&page_num.to_string()),
                MarginContentPart::CounterPages => text.push_str(&total_pages.to_string()),
            }
        }
        if text.is_empty() {
            continue;
        }

        let font_size_pt = rule.font_size_px * PT_PER_PX;
        let color = if rule.color.is_visible() {
            rule.color
        } else {
            ColorRgba::BLACK
        };
        surface.set_stroke(None);
        surface.set_fill(Some(Fill {
            paint: Paint::from(to_krilla_rgb(color)),
            opacity: to_krilla_opacity(color),
            rule: FillRule::NonZero,
        }));

        let left_pt = page.margin_left_px * PT_PER_PX;
        let right_pt = (page.width_px - page.margin_right_px) * PT_PER_PX;
        let top_baseline_pt = (page.margin_top_px * 0.48) * PT_PER_PX;
        let bottom_baseline_pt = (page.height_px - page.margin_bottom_px * 0.38) * PT_PER_PX;

        let text_w_pt = measure_text_width_pt(font_ref, &text, font_size_pt);
        let (x_pt, y_pt) = match rule.area.as_str() {
            "top-left" => (left_pt, top_baseline_pt),
            "top-center" => ((left_pt + right_pt - text_w_pt) * 0.5, top_baseline_pt),
            "top-right" => (right_pt - text_w_pt, top_baseline_pt),
            "bottom-left" => (left_pt, bottom_baseline_pt),
            "bottom-center" => ((left_pt + right_pt - text_w_pt) * 0.5, bottom_baseline_pt),
            "bottom-right" => (right_pt - text_w_pt, bottom_baseline_pt),
            _ => continue,
        };

        surface.draw_text(
            Point::from_xy(x_pt, y_pt),
            krilla_font.clone(),
            font_size_pt,
            &text,
            false,
            TextDirection::Auto,
        );
    }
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

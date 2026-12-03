use std::borrow::Cow;
use std::collections::VecDeque;

use anyhow::{Result, bail};
use image::{Rgb, RgbImage};
use serde::{Deserialize, Serialize};

const MAX_ROUNDING_DIM_DELTA: u32 = 4;
const RAW_CHANNEL_THRESHOLD: i32 = 2;
const EUCLIDEAN_RGB_THRESHOLD_SQ: f64 = 12.0 * 12.0;
const HOTSPOT_ROWS: usize = 4;
const HOTSPOT_COLS: usize = 3;
const BBOX_BLOCK_SIZE: u32 = 4;

/// Tight bounding box enclosing the largest AA-diff pixel cluster on a page.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiffBBox {
    pub x_px: u32,
    pub y_px: u32,
    pub w_px: u32,
    pub h_px: u32,
    pub region: String,
}

/// Summary of one 3x4 spatial grid cell where AA-tolerant diff exceeded 0.05%.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HotspotCell {
    pub cell: String,
    pub region: String,
    pub aa_diff_pct: f64,
}

/// Per-page pixel and perceptual diff metrics.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PageDiffMetrics {
    pub dimensions_px: [u32; 2],
    pub ssim: f64,
    pub aa_diff_pct: f64,
    pub raw_diff_pct: f64,
    pub bbox_of_max_diff: Option<DiffBBox>,
    pub hotspots: Vec<HotspotCell>,
}

/// Compares `baseline` and `candidate` page rasters, returning MSSIM, AA-tolerant diff %,
/// raw diff %, 3x4 spatial hotspots, and the tightest bounding box of the worst diff cluster.
pub fn compare_pages(baseline: &RgbImage, candidate: &RgbImage) -> Result<PageDiffMetrics> {
    let (norm_base, norm_cand) = normalize_pair(baseline, candidate)?;
    let (w, h) = norm_base.dimensions();
    let total_px = (w as usize) * (h as usize);
    if total_px == 0 {
        bail!("cannot compare 0x0 empty page images");
    }

    let hybrid = image_compare::rgb_hybrid_compare(&norm_base, &norm_cand)
        .map_err(|e| anyhow::anyhow!("image_compare failed: {e}"))?;
    let ssim = hybrid.score.clamp(0.0, 1.0);

    let base_raw = norm_base.as_raw();
    let cand_raw = norm_cand.as_raw();

    let mut raw_diff_count = 0usize;
    let mut aa_diff_count = 0usize;
    let mut aa_mask = vec![false; total_px];
    let mut grid_aa = [[0usize; HOTSPOT_COLS]; HOTSPOT_ROWS];
    let mut grid_total = [[0usize; HOTSPOT_COLS]; HOTSPOT_ROWS];

    for y in 0..h {
        let grid_r = ((y as usize) * HOTSPOT_ROWS / (h as usize)).min(HOTSPOT_ROWS - 1);
        for x in 0..w {
            let grid_c = ((x as usize) * HOTSPOT_COLS / (w as usize)).min(HOTSPOT_COLS - 1);
            grid_total[grid_r][grid_c] += 1;

            let idx = (y as usize) * (w as usize) + (x as usize);
            let off = idx * 3;
            let dr = i32::from(base_raw[off]) - i32::from(cand_raw[off]);
            let dg = i32::from(base_raw[off + 1]) - i32::from(cand_raw[off + 1]);
            let db = i32::from(base_raw[off + 2]) - i32::from(cand_raw[off + 2]);

            if dr == 0 && dg == 0 && db == 0 {
                continue;
            }

            if dr.abs().max(dg.abs()).max(db.abs()) > RAW_CHANNEL_THRESHOLD {
                raw_diff_count += 1;
            }

            let dist_sq = f64::from(dr * dr + dg * dg + db * db);
            if dist_sq > EUCLIDEAN_RGB_THRESHOLD_SQ
                && !is_antialiased(base_raw, x, y, w, h, cand_raw)
                && !is_antialiased(cand_raw, x, y, w, h, base_raw)
            {
                aa_diff_count += 1;
                aa_mask[idx] = true;
                grid_aa[grid_r][grid_c] += 1;
            }
        }
    }

    let mut hotspots = Vec::new();
    for (r, row_counts) in grid_aa.iter().enumerate() {
        for (c, &diff_px) in row_counts.iter().enumerate() {
            let cell_total = grid_total[r][c];
            if cell_total == 0 {
                continue;
            }
            let pct = (diff_px as f64) * 100.0 / (cell_total as f64);
            if pct > 0.05 {
                hotspots.push(HotspotCell {
                    cell: format!("row{r}-col{c}"),
                    region: grid_cell_label(r, c).to_string(),
                    aa_diff_pct: round_pct(pct),
                });
            }
        }
    }
    hotspots.sort_by(|a, b| b.aa_diff_pct.total_cmp(&a.aa_diff_pct));

    let bbox_of_max_diff = compute_worst_diff_bbox(&aa_mask, w, h);

    Ok(PageDiffMetrics {
        dimensions_px: [w, h],
        ssim: round_ssim(ssim),
        aa_diff_pct: round_pct((aa_diff_count as f64) * 100.0 / (total_px as f64)),
        raw_diff_pct: round_pct((raw_diff_count as f64) * 100.0 / (total_px as f64)),
        bbox_of_max_diff,
        hotspots,
    })
}

/// Generates a visual diff heatmap over a 25%-opacity candidate background.
pub fn render_diff_heatmap(baseline: &RgbImage, candidate: &RgbImage) -> Result<RgbImage> {
    let (norm_base, norm_cand) = normalize_pair(baseline, candidate)?;
    let (w, h) = norm_base.dimensions();
    let base_raw = norm_base.as_raw();
    let cand_raw = norm_cand.as_raw();
    let mut out = RgbImage::new(w, h);
    let out_raw = out.as_mut();

    for y in 0..h {
        for x in 0..w {
            let idx = (y as usize) * (w as usize) + (x as usize);
            let off = idx * 3;
            let cr = cand_raw[off];
            let cg = cand_raw[off + 1];
            let cb = cand_raw[off + 2];

            let dr = i32::from(base_raw[off]) - i32::from(cr);
            let dg = i32::from(base_raw[off + 1]) - i32::from(cg);
            let db = i32::from(base_raw[off + 2]) - i32::from(cb);
            let dist_sq = f64::from(dr * dr + dg * dg + db * db);

            if dist_sq > EUCLIDEAN_RGB_THRESHOLD_SQ {
                let is_aa = is_antialiased(base_raw, x, y, w, h, cand_raw)
                    || is_antialiased(cand_raw, x, y, w, h, base_raw);
                if is_aa {
                    // Amber highlight for ignored anti-aliased edge deltas
                    out_raw[off] = 250;
                    out_raw[off + 1] = 204;
                    out_raw[off + 2] = 21;
                } else {
                    // Red-magenta intensity proportional to Euclidean RGB delta
                    let intensity = (dist_sq.sqrt() / 441.67).clamp(0.25, 1.0);
                    out_raw[off] = 255;
                    out_raw[off + 1] = (48.0 * (1.0 - intensity)) as u8;
                    out_raw[off + 2] = (128.0 * intensity) as u8;
                }
            } else {
                // 25% opacity candidate over pure white
                out_raw[off] = 255u8.saturating_sub((255u8.saturating_sub(cr)) / 4);
                out_raw[off + 1] = 255u8.saturating_sub((255u8.saturating_sub(cg)) / 4);
                out_raw[off + 2] = 255u8.saturating_sub((255u8.saturating_sub(cb)) / 4);
            }
        }
    }

    Ok(out)
}

/// Builds a 3-panel `[ golden | actual | diff heatmap ]` composite PNG image.
pub fn render_side_by_side(
    baseline: &RgbImage,
    candidate: &RgbImage,
    heatmap: &RgbImage,
) -> RgbImage {
    let divider_w = 2u32;
    let panel_w = baseline.width().max(candidate.width()).max(heatmap.width());
    let panel_h = baseline
        .height()
        .max(candidate.height())
        .max(heatmap.height());

    let total_w = panel_w * 3 + divider_w * 2;
    let mut composite = RgbImage::from_pixel(total_w, panel_h, Rgb([255, 255, 255]));

    blit_panel(&mut composite, baseline, 0);
    draw_vertical_divider(&mut composite, panel_w, divider_w, panel_h);
    blit_panel(&mut composite, candidate, panel_w + divider_w);
    draw_vertical_divider(&mut composite, panel_w * 2 + divider_w, divider_w, panel_h);
    blit_panel(&mut composite, heatmap, panel_w * 2 + divider_w * 2);

    composite
}

fn blit_panel(dst: &mut RgbImage, src: &RgbImage, x_offset: u32) {
    for (x, y, px) in src.enumerate_pixels() {
        if x_offset + x < dst.width() && y < dst.height() {
            dst.put_pixel(x_offset + x, y, *px);
        }
    }
}

fn draw_vertical_divider(dst: &mut RgbImage, x_start: u32, width: u32, height: u32) {
    let color = Rgb([203, 213, 225]);
    for y in 0..height {
        for dx in 0..width {
            if x_start + dx < dst.width() {
                dst.put_pixel(x_start + dx, y, color);
            }
        }
    }
}

fn normalize_pair<'a>(
    baseline: &'a RgbImage,
    candidate: &'a RgbImage,
) -> Result<(Cow<'a, RgbImage>, Cow<'a, RgbImage>)> {
    let (w1, h1) = baseline.dimensions();
    let (w2, h2) = candidate.dimensions();
    if w1 == w2 && h1 == h2 {
        return Ok((Cow::Borrowed(baseline), Cow::Borrowed(candidate)));
    }
    let dw = w1.abs_diff(w2);
    let dh = h1.abs_diff(h2);
    if dw > MAX_ROUNDING_DIM_DELTA || dh > MAX_ROUNDING_DIM_DELTA {
        bail!(
            "page image dimensions differ beyond tolerance: baseline {w1}x{h1} vs candidate {w2}x{h2}"
        );
    }
    let w = w1.max(w2);
    let h = h1.max(h2);
    Ok((
        Cow::Owned(pad_white(baseline, w, h)),
        Cow::Owned(pad_white(candidate, w, h)),
    ))
}

fn pad_white(img: &RgbImage, target_w: u32, target_h: u32) -> RgbImage {
    let mut out = RgbImage::from_pixel(target_w, target_h, Rgb([255, 255, 255]));
    for (x, y, px) in img.enumerate_pixels() {
        out.put_pixel(x, y, *px);
    }
    out
}

#[inline]
fn pixel_luma(raw: &[u8], x: u32, y: u32, w: u32) -> f64 {
    let off = ((y as usize) * (w as usize) + (x as usize)) * 3;
    0.298_895_31 * f64::from(raw[off])
        + 0.586_622_47 * f64::from(raw[off + 1])
        + 0.114_482_23 * f64::from(raw[off + 2])
}

#[inline]
fn pixels_identical(raw: &[u8], x1: u32, y1: u32, x2: u32, y2: u32, w: u32) -> bool {
    let a = ((y1 as usize) * (w as usize) + (x1 as usize)) * 3;
    let b = ((y2 as usize) * (w as usize) + (x2 as usize)) * 3;
    raw[a] == raw[b] && raw[a + 1] == raw[b + 1] && raw[a + 2] == raw[b + 2]
}

fn has_many_siblings(raw: &[u8], x: u32, y: u32, w: u32, h: u32) -> bool {
    let x0 = x.saturating_sub(1);
    let y0 = y.saturating_sub(1);
    let x1 = (x + 1).min(w - 1);
    let y1 = (y + 1).min(h - 1);
    let mut zeroes = usize::from(x == x0 || x == x1 || y == y0 || y == y1);

    for ny in y0..=y1 {
        for nx in x0..=x1 {
            if nx == x && ny == y {
                continue;
            }
            if pixels_identical(raw, x, y, nx, ny, w) {
                zeroes += 1;
                if zeroes > 2 {
                    return true;
                }
            }
        }
    }
    false
}

/// Mapbox pixelmatch 3x3 neighborhood anti-alias heuristic.
fn is_antialiased(img1: &[u8], x1: u32, y1: u32, w: u32, h: u32, img2: &[u8]) -> bool {
    let x0 = x1.saturating_sub(1);
    let y0 = y1.saturating_sub(1);
    let x2 = (x1 + 1).min(w - 1);
    let y2 = (y1 + 1).min(h - 1);

    let center_luma = pixel_luma(img1, x1, y1, w);
    let mut zeroes = usize::from(x1 == x0 || x1 == x2 || y1 == y0 || y1 == y2);
    let mut min_delta = 0.0_f64;
    let mut max_delta = 0.0_f64;
    let mut min_xy = (0u32, 0u32);
    let mut max_xy = (0u32, 0u32);

    for ny in y0..=y2 {
        for nx in x0..=x2 {
            if nx == x1 && ny == y1 {
                continue;
            }
            let delta = center_luma - pixel_luma(img1, nx, ny, w);
            if delta == 0.0 {
                zeroes += 1;
                if zeroes > 2 {
                    return false;
                }
            } else if delta < min_delta {
                min_delta = delta;
                min_xy = (nx, ny);
            } else if delta > max_delta {
                max_delta = delta;
                max_xy = (nx, ny);
            }
        }
    }

    if min_delta == 0.0 || max_delta == 0.0 {
        return false;
    }

    (has_many_siblings(img1, min_xy.0, min_xy.1, w, h)
        && has_many_siblings(img2, min_xy.0, min_xy.1, w, h))
        || (has_many_siblings(img1, max_xy.0, max_xy.1, w, h)
            && has_many_siblings(img2, max_xy.0, max_xy.1, w, h))
}

fn compute_worst_diff_bbox(aa_mask: &[bool], w: u32, h: u32) -> Option<DiffBBox> {
    let bw = w.div_ceil(BBOX_BLOCK_SIZE) as usize;
    let bh = h.div_ceil(BBOX_BLOCK_SIZE) as usize;
    let mut block_counts = vec![0usize; bw * bh];

    for y in 0..h {
        let by = (y / BBOX_BLOCK_SIZE) as usize;
        for x in 0..w {
            if aa_mask[(y as usize) * (w as usize) + (x as usize)] {
                let bx = (x / BBOX_BLOCK_SIZE) as usize;
                block_counts[by * bw + bx] += 1;
            }
        }
    }

    let mut visited = vec![false; bw * bh];
    let mut best_weight = 0usize;
    let mut best_blocks: Vec<(usize, usize)> = Vec::new();
    let mut queue = VecDeque::new();

    for start_y in 0..bh {
        for start_x in 0..bw {
            let s_idx = start_y * bw + start_x;
            if block_counts[s_idx] == 0 || visited[s_idx] {
                continue;
            }
            visited[s_idx] = true;
            queue.push_back((start_x, start_y));
            let mut comp_weight = 0usize;
            let mut comp_blocks = Vec::new();

            while let Some((bx, by)) = queue.pop_front() {
                comp_weight += block_counts[by * bw + bx];
                comp_blocks.push((bx, by));
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = bx as isize + dx;
                        let ny = by as isize + dy;
                        if nx < 0 || ny < 0 || nx >= bw as isize || ny >= bh as isize {
                            continue;
                        }
                        let (nxu, nyu) = (nx as usize, ny as usize);
                        let n_idx = nyu * bw + nxu;
                        if !visited[n_idx] && block_counts[n_idx] > 0 {
                            visited[n_idx] = true;
                            queue.push_back((nxu, nyu));
                        }
                    }
                }
            }

            if comp_weight > best_weight {
                best_weight = comp_weight;
                best_blocks = comp_blocks;
            }
        }
    }

    if best_blocks.is_empty() {
        return None;
    }

    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0u32;
    let mut max_y = 0u32;

    for (bx, by) in best_blocks {
        let x0 = (bx as u32) * BBOX_BLOCK_SIZE;
        let y0 = (by as u32) * BBOX_BLOCK_SIZE;
        let x1 = (x0 + BBOX_BLOCK_SIZE).min(w);
        let y1 = (y0 + BBOX_BLOCK_SIZE).min(h);
        for y in y0..y1 {
            for x in x0..x1 {
                if aa_mask[(y as usize) * (w as usize) + (x as usize)] {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
    }

    if min_x > max_x || min_y > max_y {
        return None;
    }

    let w_px = max_x - min_x + 1;
    let h_px = max_y - min_y + 1;
    let region = format_bbox_region(min_x, min_y, w_px, h_px, w, h);

    Some(DiffBBox {
        x_px: min_x,
        y_px: min_y,
        w_px,
        h_px,
        region,
    })
}

fn grid_cell_label(row: usize, col: usize) -> &'static str {
    match (row, col) {
        (0, 0) => "top-left",
        (0, 1) => "top-center",
        (0, 2) => "top-right",
        (1, 0) => "upper-mid-left",
        (1, 1) => "upper-mid-center",
        (1, 2) => "upper-mid-right",
        (2, 0) => "lower-mid-left",
        (2, 1) => "lower-mid-center",
        (2, 2) => "lower-mid-right",
        (3, 0) => "bottom-left",
        (3, 1) => "bottom-center",
        _ => "bottom-right",
    }
}

fn format_bbox_region(x: u32, y: u32, bw: u32, bh: u32, page_w: u32, page_h: u32) -> String {
    let cy = f64::from(y) + f64::from(bh) * 0.5;
    let cx = f64::from(x) + f64::from(bw) * 0.5;
    let v_frac = cy / f64::from(page_h.max(1));
    let h_frac = cx / f64::from(page_w.max(1));
    let span_frac = f64::from(bw) / f64::from(page_w.max(1));

    let row_name = if v_frac < 0.25 {
        "top"
    } else if v_frac < 0.50 {
        "upper-mid"
    } else if v_frac < 0.75 {
        "lower-mid"
    } else {
        "bottom"
    };

    let y0_pct = ((f64::from(y) * 100.0) / f64::from(page_h.max(1))).round() as u32;
    let y1_pct = ((f64::from(y + bh) * 100.0) / f64::from(page_h.max(1))).round() as u32;

    if span_frac >= 0.60 {
        format!("{row_name}-band (y: {y0_pct}%..{y1_pct}%)")
    } else {
        let col_name = if h_frac < 0.333 {
            "left"
        } else if h_frac < 0.667 {
            "center"
        } else {
            "right"
        };
        format!("{row_name}-{col_name} (y: {y0_pct}%..{y1_pct}%)")
    }
}

fn round_ssim(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

fn round_pct(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn white_canvas(w: u32, h: u32) -> RgbImage {
        RgbImage::from_pixel(w, h, Rgb([255, 255, 255]))
    }

    #[test]
    fn identical_images_report_perfect_ssim_and_zero_diffs() {
        let mut img = white_canvas(240, 320);
        for y in 20..80 {
            for x in 30..200 {
                img.put_pixel(x, y, Rgb([15, 23, 42]));
            }
        }
        let metrics = compare_pages(&img, &img).unwrap();
        assert_eq!(metrics.dimensions_px, [240, 320]);
        assert!((metrics.ssim - 1.0).abs() < 1e-12, "ssim={}", metrics.ssim);
        assert_eq!(metrics.aa_diff_pct, 0.0);
        assert_eq!(metrics.raw_diff_pct, 0.0);
        assert!(metrics.bbox_of_max_diff.is_none());
        assert!(metrics.hotspots.is_empty());
    }

    #[test]
    fn perturbation_rectangle_triggers_threshold_and_locates_exact_bbox() {
        let base = white_canvas(400, 500);
        let mut cand = base.clone();
        for y in 300..420 {
            for x in 120..280 {
                cand.put_pixel(x, y, Rgb([220, 38, 38]));
            }
        }

        let metrics = compare_pages(&base, &cand).unwrap();
        assert!(metrics.ssim < 0.985, "ssim={}", metrics.ssim);
        assert!(
            metrics.aa_diff_pct > 5.0,
            "aa_diff_pct={}",
            metrics.aa_diff_pct
        );
        assert!(metrics.raw_diff_pct >= metrics.aa_diff_pct);
        let bbox = metrics.bbox_of_max_diff.expect("expected worst-diff bbox");
        assert_eq!(
            (bbox.x_px, bbox.y_px, bbox.w_px, bbox.h_px),
            (120, 300, 160, 120)
        );
        assert!(!metrics.hotspots.is_empty());

        let heatmap = render_diff_heatmap(&base, &cand).unwrap();
        assert_eq!(heatmap.dimensions(), (400, 500));
        assert_ne!(heatmap.get_pixel(150, 350), &Rgb([255, 255, 255]));

        let sbs = render_side_by_side(&base, &cand, &heatmap);
        assert_eq!(sbs.dimensions(), (400 * 3 + 4, 500));
    }

    #[test]
    fn tolerates_small_rounding_dimension_difference_up_to_4px() {
        let base = white_canvas(1240, 1754);
        let cand = white_canvas(1241, 1753);
        let metrics = compare_pages(&base, &cand).unwrap();
        assert_eq!(metrics.dimensions_px, [1241, 1754]);
        assert!((metrics.ssim - 1.0).abs() < 1e-12);

        let mismatched = white_canvas(1250, 1754);
        assert!(compare_pages(&base, &mismatched).is_err());
    }
}

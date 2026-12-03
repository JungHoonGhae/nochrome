use std::collections::{BTreeSet, HashMap};

use krilla::Data as KrillaData;
use krilla::text::{Font as KrillaFont, Tag};
use nochrome_ir::FontBlobRef;
use read_fonts::{FontRef as ReadFontRef, TableProvider};
use skrifa::instance::{LocationRef, Size as SkrifaSize};
use skrifa::string::StringId;
use skrifa::{FontRef as SkrifaFontRef, MetadataProvider};
use smallvec::SmallVec;

/// Composite font cache key preventing TTC face collapse (`blob_id` + `face_index`)
/// and variable font axis collapse (`var_coords`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PdfFontKey {
    pub blob_id: u64,
    pub face_index: u32,
    pub var_coords: SmallVec<[([u8; 4], u32); 4]>,
}

/// Canonicalizes `-0.0` to `0.0` before bit-level hashing.
#[inline]
fn canonical_f32_bits(val: f32) -> u32 {
    if val == 0.0 {
        0.0_f32.to_bits()
    } else {
        val.to_bits()
    }
}

/// Inverts an OpenType `avar` v1.0 piecewise-linear segment map (`(from, to)` pairs)
/// to recover the pre-`avar` normalized coordinate in `[-1.0, 1.0]`.
pub fn invert_avar_segment_map(y: f32, maps: &[(f32, f32)]) -> f32 {
    let y = y.clamp(-1.0, 1.0);
    if maps.is_empty() {
        return y;
    }
    if maps.len() == 1 {
        return (y - maps[0].1 + maps[0].0).clamp(-1.0, 1.0);
    }

    let mut start = 0usize;
    let mut end = maps.len();
    if end - start >= 2
        && (maps[start].0 + 1.0).abs() < 1e-5
        && (maps[start].1 + 1.0).abs() < 1e-5
        && (maps[start + 1].0 + 1.0).abs() < 1e-5
    {
        start += 1;
    }
    if end - start >= 2
        && (maps[end - 1].0 - 1.0).abs() < 1e-5
        && (maps[end - 1].1 - 1.0).abs() < 1e-5
        && (maps[end - 2].0 - 1.0).abs() < 1e-5
    {
        end -= 1;
    }

    let slice = &maps[start..end];
    if slice.is_empty() {
        return y;
    }
    if slice.len() == 1 {
        return (y - slice[0].1 + slice[0].0).clamp(-1.0, 1.0);
    }

    if y <= slice[0].1 {
        return (y - slice[0].1 + slice[0].0).clamp(-1.0, 1.0);
    }
    if y >= slice[slice.len() - 1].1 {
        let last = slice[slice.len() - 1];
        return (y - last.1 + last.0).clamp(-1.0, 1.0);
    }

    for win in slice.windows(2) {
        let (fx0, ty0) = win[0];
        let (fx1, ty1) = win[1];
        if y >= ty0 && y <= ty1 {
            let span = ty1 - ty0;
            if span.abs() < 1e-6 {
                return fx0.clamp(-1.0, 1.0);
            }
            let t = (y - ty0) / span;
            return (fx0 + t * (fx1 - fx0)).clamp(-1.0, 1.0);
        }
    }

    y
}

/// Resolves user-space OpenType variation `(tag, value)` coordinates for `krilla::Font::new_variable`.
///
/// When `normalized_coords` has any non-zero F2Dot14 axis value, this inverts `avar` segment maps
/// and denormalizes `fvar` bounds into user space (avoiding Thin/default-weight collapse on
/// variable fonts such as `NotoSansKR[wght].ttf`).
pub fn resolve_variation_coords(
    bytes: &[u8],
    face_index: u32,
    normalized_coords: &[i16],
    synthesis_coords: &[([u8; 4], f32)],
) -> SmallVec<[([u8; 4], f32); 4]> {
    let has_non_zero_norm = normalized_coords.iter().any(|&c| c != 0);
    if !has_non_zero_norm {
        return synthesis_coords.iter().copied().collect();
    }

    let Ok(font) = ReadFontRef::from_index(bytes, face_index) else {
        return synthesis_coords.iter().copied().collect();
    };
    let Ok(fvar) = font.fvar() else {
        return synthesis_coords.iter().copied().collect();
    };
    let Ok(axes) = fvar.axes() else {
        return synthesis_coords.iter().copied().collect();
    };
    let avar = font.avar().ok();
    let avar_maps = avar.as_ref().map(|a| a.axis_segment_maps());

    let mut out = SmallVec::new();
    for (idx, (axis, &norm_bits)) in axes.iter().zip(normalized_coords.iter()).enumerate() {
        if norm_bits == 0 {
            continue;
        }
        let y = (norm_bits as f32) / 16384.0;
        let pre_avar = if let Some(seg) = avar_maps
            .as_ref()
            .and_then(|maps| maps.get(idx).transpose().ok().flatten())
        {
            let pairs: SmallVec<[(f32, f32); 16]> = seg
                .axis_value_maps()
                .iter()
                .map(|m| (m.from_coordinate().to_f32(), m.to_coordinate().to_f32()))
                .collect();
            invert_avar_segment_map(y, &pairs)
        } else {
            y.clamp(-1.0, 1.0)
        };

        let min_v = axis.min_value().to_f64() as f32;
        let def_v = axis.default_value().to_f64() as f32;
        let max_v = axis.max_value().to_f64() as f32;
        let user_val = if pre_avar < 0.0 {
            def_v + pre_avar * (def_v - min_v)
        } else if pre_avar > 0.0 {
            def_v + pre_avar * (max_v - def_v)
        } else {
            def_v
        }
        .clamp(min_v, max_v);

        out.push((axis.axis_tag().into_bytes(), user_val));
    }

    out
}

/// Builds a [`PdfFontKey`] from a [`FontBlobRef`] and resolved user-space variation coordinates.
pub fn build_font_key(font_ref: &FontBlobRef, resolved_vars: &[([u8; 4], f32)]) -> PdfFontKey {
    let var_coords = resolved_vars
        .iter()
        .map(|&(tag, val)| (tag, canonical_f32_bits(val)))
        .collect();
    PdfFontKey {
        blob_id: font_ref.blob_id,
        face_index: font_ref.face_index,
        var_coords,
    }
}

/// Per-document font cache sharing zero-copy `krilla::Data` across pages and runs.
#[derive(Default)]
pub struct FontCache {
    fonts: HashMap<PdfFontKey, Option<KrillaFont>>,
    used_names: BTreeSet<String>,
}

impl FontCache {
    /// Resolves or caches a `krilla::text::Font` for the given [`FontBlobRef`].
    pub fn get_or_insert(&mut self, font_ref: &FontBlobRef) -> Option<KrillaFont> {
        let bytes = font_ref.bytes.as_bytes();
        let resolved_vars = resolve_variation_coords(
            bytes,
            font_ref.face_index,
            &font_ref.normalized_coords,
            &font_ref.synthesis_coords,
        );
        let key = build_font_key(font_ref, &resolved_vars);
        if let Some(cached) = self.fonts.get(&key) {
            return cached.clone();
        }

        // Zero-copy conversion: clones only the Arc backing `SharedFontBytes`.
        let data = KrillaData::from(font_ref.bytes.clone_arc());
        let parsed = if resolved_vars.is_empty() {
            KrillaFont::new(data, font_ref.face_index)
        } else {
            let krilla_vars: SmallVec<[(Tag, f32); 4]> = resolved_vars
                .iter()
                .map(|(tag, val)| (Tag::new(tag), *val))
                .collect();
            KrillaFont::new_variable(data, font_ref.face_index, &krilla_vars)
        };

        if parsed.is_some()
            && let Some(name) = extract_font_display_name(bytes, font_ref.face_index)
        {
            self.used_names.insert(name);
        }

        self.fonts.insert(key, parsed.clone());
        parsed
    }

    /// Returns sorted, deduplicated font names actually used in the emitted PDF.
    pub fn used_font_names(&self) -> Vec<String> {
        self.used_names.iter().cloned().collect()
    }
}

/// Measures text width in PDF points for `@page` margin-box alignment using `skrifa`.
pub(crate) fn measure_text_width_pt(font_ref: &FontBlobRef, text: &str, font_size_pt: f32) -> f32 {
    let Ok(font) = SkrifaFontRef::from_index(font_ref.bytes.as_bytes(), font_ref.face_index) else {
        return text.chars().count() as f32 * font_size_pt * 0.45;
    };
    let charmap = font.charmap();
    let metrics = font.glyph_metrics(SkrifaSize::new(font_size_pt), LocationRef::default());
    let mut total = 0.0_f32;
    for ch in text.chars() {
        let gid = charmap.map(ch).unwrap_or_default();
        let adv = metrics.advance_width(gid).unwrap_or(font_size_pt * 0.45);
        if adv.is_finite() {
            total += adv;
        }
    }
    total
}

fn extract_font_display_name(bytes: &[u8], face_index: u32) -> Option<String> {
    let font = SkrifaFontRef::from_index(bytes, face_index).ok()?;
    for id in [
        StringId::POSTSCRIPT_NAME,
        StringId::FULL_NAME,
        StringId::FAMILY_NAME,
    ] {
        if let Some(s) = font.localized_strings(id).english_or_first() {
            let name: String = s.chars().collect();
            if !name.trim().is_empty() {
                return Some(name);
            }
        }
    }
    None
}

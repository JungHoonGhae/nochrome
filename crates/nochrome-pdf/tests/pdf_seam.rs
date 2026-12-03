use std::path::Path;
use std::sync::Arc;

use nochrome_ir::{
    BorderEdges, ColorRgba, CornerRadii, DocumentMetadataIr, FontBlobRef, FragmentKind,
    InlineLayoutIr, InlineLineIr, InlineRunIr, IrNodeId, PageFragment, PageSpec, PaginatedDocument,
    PaginationDiagnostics, RectPx, ShapedGlyphIr, SharedFontBytes,
};
use nochrome_pdf::{
    FontCache, PdfEmitOptions, PdfFontKey, build_font_key, emit_pdf, invert_avar_segment_map,
    resolve_variation_coords,
};
use read_fonts::TableProvider;
use skrifa::raw::FontRef as RawFontRef;
use skrifa::raw::types::F2Dot14;

#[test]
fn composite_font_key_distinguishes_ttc_faces_and_var_coords() {
    let dummy_arc: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(Vec::<u8>::new());
    let shared = SharedFontBytes(dummy_arc);

    let regular = FontBlobRef {
        blob_id: 42,
        bytes: shared.clone(),
        face_index: 0,
        normalized_coords: Vec::new(),
        synthesis_coords: Vec::new(),
        skew_deg: None,
        embolden: false,
    };
    let bold = FontBlobRef {
        blob_id: 42,
        bytes: shared.clone(),
        face_index: 6,
        normalized_coords: Vec::new(),
        synthesis_coords: Vec::new(),
        skew_deg: None,
        embolden: false,
    };
    let var_400 = FontBlobRef {
        blob_id: 42,
        bytes: shared.clone(),
        face_index: 0,
        normalized_coords: Vec::new(),
        synthesis_coords: vec![(*b"wght", 400.0)],
        skew_deg: None,
        embolden: false,
    };
    let var_700 = FontBlobRef {
        blob_id: 42,
        bytes: shared,
        face_index: 0,
        normalized_coords: Vec::new(),
        synthesis_coords: vec![(*b"wght", 700.0)],
        skew_deg: None,
        embolden: false,
    };

    let pos_zero = FontBlobRef {
        blob_id: 42,
        bytes: var_700.bytes.clone(),
        face_index: 0,
        normalized_coords: Vec::new(),
        synthesis_coords: vec![(*b"wght", 0.0)],
        skew_deg: None,
        embolden: false,
    };
    let neg_zero = FontBlobRef {
        blob_id: 42,
        bytes: var_700.bytes.clone(),
        face_index: 0,
        normalized_coords: Vec::new(),
        synthesis_coords: vec![(*b"wght", -0.0)],
        skew_deg: None,
        embolden: false,
    };

    let k_reg = build_font_key(&regular, &regular.synthesis_coords);
    let k_bold = build_font_key(&bold, &bold.synthesis_coords);
    let k_400 = build_font_key(&var_400, &var_400.synthesis_coords);
    let k_700 = build_font_key(&var_700, &var_700.synthesis_coords);

    assert_ne!(k_reg, k_bold);
    assert_ne!(k_reg, k_400);
    assert_ne!(k_400, k_700);
    assert_eq!(
        build_font_key(&pos_zero, &pos_zero.synthesis_coords),
        build_font_key(&neg_zero, &neg_zero.synthesis_coords),
    );
    assert_eq!(
        build_font_key(&neg_zero, &neg_zero.synthesis_coords),
        PdfFontKey {
            blob_id: 42,
            face_index: 0,
            var_coords: smallvec::smallvec![(*b"wght", 0.0_f32.to_bits())],
        }
    );
}

#[test]
fn avar_piecewise_inverse_recovers_pre_avar_coordinates() {
    let maps = [(-1.0_f32, -1.0_f32), (0.0, 0.0), (0.3, 0.5), (1.0, 1.0)];
    assert!((invert_avar_segment_map(0.0, &maps) - 0.0).abs() < 1e-5);
    assert!((invert_avar_segment_map(0.5, &maps) - 0.3).abs() < 1e-5);
    assert!((invert_avar_segment_map(0.25, &maps) - 0.15).abs() < 1e-5);
    assert!((invert_avar_segment_map(-0.5, &maps) - (-0.5)).abs() < 1e-5);
}

#[test]
fn zero_copy_arc_and_ttc_or_variable_fonts_when_present_on_macos() {
    let ttc_path = Path::new("/System/Library/Fonts/AppleSDGothicNeo.ttc");
    if ttc_path.exists() {
        let raw: Arc<[u8]> = std::fs::read(ttc_path).unwrap().into();
        let bytes_arc: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(raw);
        let before_count = Arc::strong_count(&bytes_arc);
        let shared = SharedFontBytes(bytes_arc);
        assert_eq!(Arc::strong_count(&shared.0), before_count);

        let mut cache = FontCache::default();
        let mut fonts = Vec::new();
        for face_idx in [0u32, 6, 16] {
            let fref = FontBlobRef {
                blob_id: 99,
                bytes: shared.clone(),
                face_index: face_idx,
                normalized_coords: Vec::new(),
                synthesis_coords: Vec::new(),
                skew_deg: None,
                embolden: false,
            };
            fonts.push(cache.get_or_insert(&fref).expect("valid TTC face"));
        }
        // Distinct Krilla Font instances for each TTC face index despite same blob_id
        assert_ne!(fonts[0], fonts[1]);
        assert_ne!(fonts[1], fonts[2]);
        assert!(cache.used_font_names().len() >= 2);
    }

    let var_path = Path::new("/System/Library/Fonts/SFNS.ttf");
    if var_path.exists() {
        let data = std::fs::read(var_path).unwrap();
        let raw_font = RawFontRef::from_index(&data, 0).unwrap();
        if let Ok(fvar) = raw_font.fvar() {
            let axes = fvar.axes().unwrap();
            let avar = raw_font.avar().ok();
            let wght_idx = axes
                .iter()
                .position(|a| a.axis_tag().into_bytes() == *b"wght");
            if let Some(idx) = wght_idx {
                let target_weight = 700.0_f32;
                let mut norm = vec![F2Dot14::ZERO; axes.len()];
                fvar.user_to_normalized(
                    avar.as_ref(),
                    [(
                        axes[idx].axis_tag(),
                        read_fonts::types::Fixed::from_f64(target_weight as f64),
                    )],
                    &mut norm,
                );
                let norm_bits: Vec<i16> = norm.iter().map(|n| n.to_bits()).collect();
                let resolved = resolve_variation_coords(&data, 0, &norm_bits, &[]);
                let wght = resolved
                    .iter()
                    .find(|(tag, _)| tag == b"wght")
                    .map(|(_, v)| *v)
                    .expect("wght recovered");
                assert!(
                    (wght - target_weight).abs() < 1.0,
                    "expected ~{target_weight}, got {wght}"
                );
            }
        }
    }
}

#[test]
fn missing_glyph_gid_zero_triggers_structured_warning_while_emitting_pdf() {
    let ttc_path = Path::new("/System/Library/Fonts/AppleSDGothicNeo.ttc");
    if !ttc_path.exists() {
        return;
    }
    let raw: Arc<[u8]> = std::fs::read(ttc_path).unwrap().into();
    let bytes_arc: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(raw);
    let doc = PaginatedDocument {
        pages: vec![PageSpec {
            page_index: 0,
            width_px: 500.0,
            height_px: 500.0,
            margin_top_px: 0.0,
            margin_right_px: 0.0,
            margin_bottom_px: 0.0,
            margin_left_px: 0.0,
            content_width_px: 500.0,
            content_height_px: 500.0,
        }],
        fragments: vec![PageFragment {
            page_index: 0,
            rect: RectPx {
                x: 0.0,
                y: 0.0,
                w: 200.0,
                h: 20.0,
            },
            node_id: IrNodeId(0),
            kind: FragmentKind::InlineLines {
                inline_id: 0,
                line_range: 0..1,
                text_origin_x: 10.0,
                text_origin_y: 10.0,
            },
        }],
        margin_boxes: Vec::new(),
        first_page_margin_boxes: Vec::new(),
        inline_layouts: vec![InlineLayoutIr {
            lines: vec![InlineLineIr {
                block_min_coord: 0.0,
                block_max_coord: 20.0,
                span_backgrounds: Vec::new(),
                inline_boxes: Vec::new(),
                runs: vec![InlineRunIr {
                    font: FontBlobRef {
                        blob_id: 1,
                        bytes: SharedFontBytes(bytes_arc),
                        face_index: 0,
                        normalized_coords: Vec::new(),
                        synthesis_coords: Vec::new(),
                        skew_deg: None,
                        embolden: false,
                    },
                    font_size: 14.0,
                    color: ColorRgba::BLACK,
                    offset_x: 0.0,
                    baseline_y: 14.0,
                    advance: 14.0,
                    text: "가".to_string(),
                    glyphs: vec![ShapedGlyphIr {
                        id: 0,
                        x_advance_em: 1.0,
                        x_offset_em: 0.0,
                        y_offset_em: 0.0,
                        text_range: 0.."가".len(),
                        is_missing: true,
                        sample_char: Some('가'),
                    }],
                }],
            }],
            text_offset_x: 0.0,
            text_offset_y: 0.0,
            padding_bottom: 0.0,
        }],
        svg_sources: Vec::new(),
        raster_images: Vec::new(),
        metadata: DocumentMetadataIr::default(),
        margin_font_fallback: None,
        diagnostics: PaginationDiagnostics::default(),
    };

    let out = emit_pdf(&doc, &PdfEmitOptions::default()).unwrap();
    assert!(out.pdf.starts_with(b"%PDF-"));
    assert_eq!(out.warnings.len(), 1);
    assert_eq!(
        out.warnings[0].code,
        nochrome_ir::InternalWarningCode::MissingGlyphs
    );
    let _ = (BorderEdges::ZERO, CornerRadii::default());
}

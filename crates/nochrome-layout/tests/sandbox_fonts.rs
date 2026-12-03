use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use nochrome_ir::{InternalWarningCode, LayoutNodeKind};
use nochrome_layout::{
    FontRegistry, FontRegistryConfig, LayoutError, LayoutMediaType, LayoutRequest,
    LayoutResourceError, LayoutResourceFetcher, LayoutResourceKind, LayoutResourceRequest,
    LayoutResourceResponse, layout_html,
};

struct OfflineRejectFetcher;

impl LayoutResourceFetcher for OfflineRejectFetcher {
    fn fetch(
        &self,
        req: &LayoutResourceRequest,
    ) -> Result<LayoutResourceResponse, LayoutResourceError> {
        if let Some(rest) = req.url.strip_prefix("data:") {
            let (meta, payload) =
                rest.split_once(',')
                    .ok_or_else(|| LayoutResourceError::LoadFailed {
                        reason: "malformed data URI".to_string(),
                    })?;
            let bytes = if meta.split(';').any(|p| p.eq_ignore_ascii_case("base64")) {
                STANDARD
                    .decode(payload.trim())
                    .map_err(|e| LayoutResourceError::LoadFailed {
                        reason: format!("invalid base64: {e}"),
                    })?
            } else {
                payload.as_bytes().to_vec()
            };
            return Ok(LayoutResourceResponse {
                bytes: bytes.into(),
                content_type: meta.split(';').next().map(ToString::to_string),
                final_url: Some(req.url.clone()),
            });
        }
        Err(LayoutResourceError::Blocked {
            reason: format!("blocked by test fetcher: {}", req.url),
        })
    }
}

struct MockCorruptFontFetcher {
    payload: Arc<[u8]>,
    content_type: &'static str,
}

impl LayoutResourceFetcher for MockCorruptFontFetcher {
    fn fetch(
        &self,
        req: &LayoutResourceRequest,
    ) -> Result<LayoutResourceResponse, LayoutResourceError> {
        if req.kind == LayoutResourceKind::Font
            || req.url.ends_with(".ttf")
            || req.url.ends_with(".woff2")
        {
            return Ok(LayoutResourceResponse {
                bytes: Arc::clone(&self.payload),
                content_type: Some(self.content_type.to_string()),
                final_url: Some(req.url.clone()),
            });
        }
        Err(LayoutResourceError::Blocked {
            reason: "unexpected request".to_string(),
        })
    }
}

fn default_layout_req<'a>(
    html: &'a str,
    fetcher: Arc<dyn LayoutResourceFetcher>,
) -> LayoutRequest<'a> {
    LayoutRequest {
        html,
        base_url: None,
        media: LayoutMediaType::Print,
        default_page_width_px: 793.7,
        default_page_height_px: 1122.5,
        default_margins_px: [0.0; 4],
        prefer_css_page_size: true,
        explicit_margins: false,
        scale: 1.0,
        resource_fetcher: fetcher,
    }
}

fn embedded_default_css_woff2() -> Vec<u8> {
    let start = blitz_dom::DEFAULT_CSS
        .find("data:font/woff2;base64,")
        .expect("default.css contains embedded woff2");
    let b64_start = start + "data:font/woff2;base64,".len();
    let rest = &blitz_dom::DEFAULT_CSS[b64_start..];
    let b64_end = rest.find('"').expect("closing quote");
    STANDARD
        .decode(&rest[..b64_end])
        .expect("valid embedded woff2 base64")
}

fn build_minimal_ascii_ttf(family_name: &str) -> Vec<u8> {
    fn pad4(buf: &mut Vec<u8>) {
        while !buf.len().is_multiple_of(4) {
            buf.push(0);
        }
    }
    fn calc_checksum(data: &[u8]) -> u32 {
        let mut sum: u32 = 0;
        for chunk in data.chunks(4) {
            let mut b = [0u8; 4];
            b[..chunk.len()].copy_from_slice(chunk);
            sum = sum.wrapping_add(u32::from_be_bytes(b));
        }
        sum
    }

    // Minimal valid TrueType font with 2 glyphs: GID 0 (.notdef) and GID 1 ('A', U+0041).
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes()); // version
    head[4..8].copy_from_slice(&0x0001_0000u32.to_be_bytes()); // fontRevision
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes()); // magicNumber
    head[16..18].copy_from_slice(&0x000Bu16.to_be_bytes()); // flags
    head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm
    head[36..38].copy_from_slice(&0i16.to_be_bytes()); // xMin
    head[38..40].copy_from_slice(&0i16.to_be_bytes()); // yMin
    head[40..42].copy_from_slice(&600i16.to_be_bytes()); // xMax
    head[42..44].copy_from_slice(&700i16.to_be_bytes()); // yMax
    head[50..52].copy_from_slice(&0i16.to_be_bytes()); // indexToLocFormat = 0 (short)

    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[4..6].copy_from_slice(&800i16.to_be_bytes()); // ascender
    hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes()); // descender
    hhea[10..12].copy_from_slice(&600u16.to_be_bytes()); // advanceWidthMax
    hhea[34..36].copy_from_slice(&2u16.to_be_bytes()); // numberOfHMetrics

    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes()); // version 1.0
    maxp[4..6].copy_from_slice(&2u16.to_be_bytes()); // numGlyphs = 2
    maxp[6..8].copy_from_slice(&4u16.to_be_bytes()); // maxPoints
    maxp[8..10].copy_from_slice(&1u16.to_be_bytes()); // maxContours

    // hmtx: 2 glyphs, (advance=600, lsb=50)
    let mut hmtx = Vec::new();
    for _ in 0..2 {
        hmtx.extend_from_slice(&600u16.to_be_bytes());
        hmtx.extend_from_slice(&50i16.to_be_bytes());
    }

    // Simple 1-contour rectangle glyph for both .notdef and 'A'
    fn simple_rect_glyph() -> Vec<u8> {
        let mut g = Vec::new();
        g.extend_from_slice(&1i16.to_be_bytes()); // numberOfContours = 1
        g.extend_from_slice(&50i16.to_be_bytes()); // xMin
        g.extend_from_slice(&0i16.to_be_bytes()); // yMin
        g.extend_from_slice(&550i16.to_be_bytes()); // xMax
        g.extend_from_slice(&700i16.to_be_bytes()); // yMax
        g.extend_from_slice(&3u16.to_be_bytes()); // endPtsOfContours[0] = 3
        g.extend_from_slice(&0u16.to_be_bytes()); // instructionLength = 0
        // 4 points, flags = 0x01 (on-curve, 2-byte x/y)
        g.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
        // x deltas: +50, +500, 0, -500
        g.extend_from_slice(&50i16.to_be_bytes());
        g.extend_from_slice(&500i16.to_be_bytes());
        g.extend_from_slice(&0i16.to_be_bytes());
        g.extend_from_slice(&(-500i16).to_be_bytes());
        // y deltas: 0, 0, +700, 0
        g.extend_from_slice(&0i16.to_be_bytes());
        g.extend_from_slice(&0i16.to_be_bytes());
        g.extend_from_slice(&700i16.to_be_bytes());
        g.extend_from_slice(&0i16.to_be_bytes());
        pad4(&mut g);
        g
    }
    let g0 = simple_rect_glyph();
    let g1 = simple_rect_glyph();
    let off0 = 0u16;
    let off1 = (g0.len() / 2) as u16;
    let off2 = ((g0.len() + g1.len()) / 2) as u16;
    let mut glyf = Vec::new();
    glyf.extend_from_slice(&g0);
    glyf.extend_from_slice(&g1);
    let mut loca = Vec::new();
    loca.extend_from_slice(&off0.to_be_bytes());
    loca.extend_from_slice(&off1.to_be_bytes());
    loca.extend_from_slice(&off2.to_be_bytes());

    // cmap format 4 mapping U+0041 ('A') -> GID 1
    let mut fmt4 = Vec::new();
    fmt4.extend_from_slice(&4u16.to_be_bytes()); // format
    fmt4.extend_from_slice(&32u16.to_be_bytes()); // length
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // language
    fmt4.extend_from_slice(&4u16.to_be_bytes()); // segCountX2 = 2 * 2
    fmt4.extend_from_slice(&4u16.to_be_bytes()); // searchRange
    fmt4.extend_from_slice(&1u16.to_be_bytes()); // entrySelector
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // rangeShift
    fmt4.extend_from_slice(&0x0041u16.to_be_bytes()); // endCount[0]
    fmt4.extend_from_slice(&0xFFFFu16.to_be_bytes()); // endCount[1]
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
    fmt4.extend_from_slice(&0x0041u16.to_be_bytes()); // startCount[0]
    fmt4.extend_from_slice(&0xFFFFu16.to_be_bytes()); // startCount[1]
    fmt4.extend_from_slice(&(-64i16).to_be_bytes()); // idDelta[0]: 0x41 - 64 = 1
    fmt4.extend_from_slice(&1i16.to_be_bytes()); // idDelta[1]: 0xFFFF + 1 = 0
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset[0]
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset[1]

    let mut cmap = Vec::new();
    cmap.extend_from_slice(&0u16.to_be_bytes()); // version
    cmap.extend_from_slice(&1u16.to_be_bytes()); // numTables
    cmap.extend_from_slice(&3u16.to_be_bytes()); // platformID = Windows
    cmap.extend_from_slice(&1u16.to_be_bytes()); // encodingID = Unicode BMP
    cmap.extend_from_slice(&12u32.to_be_bytes()); // subtable offset
    cmap.extend_from_slice(&fmt4);

    // name table (Windows UTF-16BE English US)
    let utf16_be: Vec<u8> = family_name
        .encode_utf16()
        .flat_map(|u| u.to_be_bytes())
        .collect();
    let name_ids = [1u16, 4u16, 6u16];
    let mut name = Vec::new();
    name.extend_from_slice(&0u16.to_be_bytes()); // format
    name.extend_from_slice(&(name_ids.len() as u16).to_be_bytes());
    let str_off = (6 + name_ids.len() * 12) as u16;
    name.extend_from_slice(&str_off.to_be_bytes());
    for nid in name_ids {
        name.extend_from_slice(&3u16.to_be_bytes()); // platformID
        name.extend_from_slice(&1u16.to_be_bytes()); // encodingID
        name.extend_from_slice(&0x0409u16.to_be_bytes()); // English US
        name.extend_from_slice(&nid.to_be_bytes());
        name.extend_from_slice(&(utf16_be.len() as u16).to_be_bytes());
        name.extend_from_slice(&0u16.to_be_bytes());
    }
    name.extend_from_slice(&utf16_be);

    // OS/2 v1 (78 bytes)
    let mut os2 = vec![0u8; 78];
    os2[0..2].copy_from_slice(&1u16.to_be_bytes()); // version
    os2[2..4].copy_from_slice(&600i16.to_be_bytes()); // xAvgCharWidth
    os2[4..6].copy_from_slice(&400u16.to_be_bytes()); // usWeightClass
    os2[6..8].copy_from_slice(&5u16.to_be_bytes()); // usWidthClass
    os2[62..64].copy_from_slice(&0x0040u16.to_be_bytes()); // fsSelection = REGULAR
    os2[64..66].copy_from_slice(&0x0041u16.to_be_bytes()); // usFirstCharIndex
    os2[66..68].copy_from_slice(&0x0041u16.to_be_bytes()); // usLastCharIndex
    os2[68..70].copy_from_slice(&800i16.to_be_bytes()); // sTypoAscender
    os2[70..72].copy_from_slice(&(-200i16).to_be_bytes()); // sTypoDescender
    os2[74..76].copy_from_slice(&800u16.to_be_bytes()); // usWinAscent
    os2[76..78].copy_from_slice(&200u16.to_be_bytes()); // usWinDescent

    // post v3.0 (32 bytes)
    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
    post[8..10].copy_from_slice(&(-100i16).to_be_bytes());
    post[10..12].copy_from_slice(&50i16.to_be_bytes());

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"OS/2", os2),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"name", name),
        (*b"post", post),
    ];
    tables.sort_by_key(|(tag, _)| *tag);

    let num_tables = tables.len() as u16;
    let header_len = 12 + tables.len() * 16;
    let mut out = vec![0u8; header_len];
    out[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    out[4..6].copy_from_slice(&num_tables.to_be_bytes());
    let entry_sel = (num_tables as f32).log2().floor() as u16;
    let search_range = (1u16 << entry_sel) * 16;
    let range_shift = num_tables * 16 - search_range;
    out[6..8].copy_from_slice(&search_range.to_be_bytes());
    out[8..10].copy_from_slice(&entry_sel.to_be_bytes());
    out[10..12].copy_from_slice(&range_shift.to_be_bytes());

    for (idx, (tag, data)) in tables.into_iter().enumerate() {
        let offset = out.len() as u32;
        let len = data.len() as u32;
        let csum = calc_checksum(&data);
        out.extend_from_slice(&data);
        pad4(&mut out);

        let rec = 12 + idx * 16;
        out[rec..rec + 4].copy_from_slice(&tag);
        out[rec + 4..rec + 8].copy_from_slice(&csum.to_be_bytes());
        out[rec + 8..rec + 12].copy_from_slice(&offset.to_be_bytes());
        out[rec + 12..rec + 16].copy_from_slice(&len.to_be_bytes());
    }
    out
}

#[test]
fn default_system_font_dirs_follow_platform_layout() {
    let dirs = FontRegistry::default_system_font_dirs();
    assert!(
        !dirs.is_empty(),
        "platform system font dirs must not be empty"
    );

    #[cfg(target_os = "linux")]
    {
        assert!(dirs.iter().any(|p| p == Path::new("/usr/share/fonts")));
        assert!(
            dirs.iter()
                .any(|p| p == Path::new("/usr/local/share/fonts"))
        );
        assert!(
            dirs.iter()
                .any(|p| p.ends_with(".local/share/fonts") || p.ends_with("fonts"))
        );
    }

    #[cfg(target_vendor = "apple")]
    {
        assert!(dirs.iter().any(|p| p == Path::new("/System/Library/Fonts")));
        assert!(dirs.iter().any(|p| p == Path::new("/Library/Fonts")));
    }
}

#[test]
fn no_system_fonts_isolates_registry_and_decodes_woff2_font_dir() {
    let fdir = tempfile::tempdir().unwrap();
    let woff2_bytes = embedded_default_css_woff2();
    std::fs::write(fdir.path().join("bullet.woff2"), &woff2_bytes).unwrap();

    // Also copy a regular TTF if available on macOS to verify regular file discovery too
    let lato = PathBuf::from("/Library/Fonts/Lato-Regular.ttf");
    let has_lato = lato.exists();
    if has_lato {
        std::fs::copy(&lato, fdir.path().join("Lato-Regular.ttf")).unwrap();
    }

    let reg = FontRegistry::new(&FontRegistryConfig {
        use_system_fonts: false,
        font_dirs: vec![fdir.path().to_path_buf()],
        extra_fonts: Vec::new(),
        include_bullet_font: true,
    })
    .expect("registry builds cleanly with no_system_fonts + font_dir");

    let families = reg.font_families();
    assert!(
        !families
            .iter()
            .any(|f| f == "Helvetica" || f == "Apple SD Gothic Neo"),
        "system fonts must be excluded when use_system_fonts=false: {families:?}"
    );
    if has_lato {
        assert!(families.iter().any(|f| f.contains("Lato")));
    }

    // Corrupt WOFF2 inside explicit --font-dir must return FontLoad error
    let bad_dir = tempfile::tempdir().unwrap();
    std::fs::write(
        bad_dir.path().join("broken.woff2"),
        b"wOF2not-valid-woff2-data",
    )
    .unwrap();
    let err = FontRegistry::new(&FontRegistryConfig {
        use_system_fonts: false,
        font_dirs: vec![bad_dir.path().to_path_buf()],
        extra_fonts: Vec::new(),
        include_bullet_font: true,
    })
    .err()
    .expect("corrupt woff2 in font_dir must fail");
    assert!(matches!(err, LayoutError::FontLoad { .. }));
}

#[test]
fn resolve_font_name_extracts_sfnt_name_and_marks_missing_korean_glyphs() {
    let bullet_name = FontRegistry::resolve_font_name(blitz_dom::BULLET_FONT, 0);
    assert!(
        bullet_name
            .as_deref()
            .is_some_and(|n| n.contains("Bullet") || n.contains("Mozilla")),
        "expected SFNT name from BULLET_FONT, got {bullet_name:?}"
    );

    // Build isolated registry with a minimal Latin-only TTF (deterministic across OSes)
    let fdir = tempfile::tempdir().unwrap();
    std::fs::write(
        fdir.path().join("LayoutAsciiOnly.ttf"),
        build_minimal_ascii_ttf("LayoutAsciiOnly"),
    )
    .unwrap();

    let reg = FontRegistry::new(&FontRegistryConfig {
        use_system_fonts: false,
        font_dirs: vec![fdir.path().to_path_buf()],
        extra_fonts: Vec::new(),
        include_bullet_font: true,
    })
    .unwrap();

    let html = r#"<!DOCTYPE html><html lang="ko"><body style="font-family: sans-serif, serif, monospace;"><p>한글누락테스트</p></body></html>"#;
    let out = layout_html(
        &reg,
        default_layout_req(html, Arc::new(OfflineRejectFetcher)),
    )
    .unwrap();

    let missing_samples: Vec<char> = out
        .document
        .inline_layouts
        .iter()
        .flat_map(|il| il.lines.iter())
        .flat_map(|line| line.runs.iter())
        .flat_map(|run| run.glyphs.iter())
        .filter(|g| g.is_missing)
        .filter_map(|g| g.sample_char)
        .collect();

    assert!(
        !missing_samples.is_empty(),
        "expected missing Korean glyphs (.notdef GID 0) to be flagged when only Latin/bullet fonts exist"
    );
    assert!(
        missing_samples.contains(&'한'),
        "expected '한' in missing glyph samples, got {missing_samples:?}"
    );

    // Ensure generic sans-serif still resolves in layout
    let has_runs = out
        .document
        .nodes
        .iter()
        .any(|n| matches!(n.kind, LayoutNodeKind::InlineRoot { .. }));
    assert!(has_runs);
}

#[test]
fn net_provider_rejects_corrupt_woff2_and_non_sfnt_font_payloads_with_warning() {
    let reg = FontRegistry::new(&FontRegistryConfig {
        use_system_fonts: false,
        font_dirs: Vec::new(),
        extra_fonts: Vec::new(),
        include_bullet_font: true,
    })
    .unwrap();

    // 1. Corrupt WOFF2 via data: URI
    let corrupt_b64 = STANDARD.encode(b"wOF2corrupt_payload_bytes");
    let html_woff2 = format!(
        r#"<style>@font-face {{ font-family: 'BadWoff2'; src: url('data:font/woff2;base64,{corrupt_b64}') format('woff2'); }} body {{ font-family: 'BadWoff2', sans-serif; }}</style><p>Test</p>"#
    );
    let out1 = layout_html(
        &reg,
        default_layout_req(&html_woff2, Arc::new(OfflineRejectFetcher)),
    )
    .unwrap();
    assert!(
        out1.warnings
            .iter()
            .any(|w| w.code == InternalWarningCode::FontDecodeFailed),
        "expected FontDecodeFailed warning for corrupt WOFF2, got {:?}",
        out1.warnings
    );

    // 2. Non-SFNT garbage bytes returned for .ttf URL
    let html_ttf = r#"<style>@font-face { font-family: 'BadTtf'; src: url('https://assets.test/bad.ttf') format('truetype'); } body { font-family: 'BadTtf', sans-serif; }</style><p>Test</p>"#;
    let fetcher = Arc::new(MockCorruptFontFetcher {
        payload: Arc::from(b"<html>not a font file</html>".as_slice()),
        content_type: "font/ttf",
    });
    let out2 = layout_html(&reg, default_layout_req(html_ttf, fetcher)).unwrap();
    assert!(
        out2.warnings
            .iter()
            .any(|w| w.code == InternalWarningCode::FontDecodeFailed),
        "expected FontDecodeFailed warning for non-SFNT .ttf payload, got {:?}",
        out2.warnings
    );
}

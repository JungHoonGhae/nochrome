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

    // Build isolated registry with only a Latin font (or BULLET_FONT if Lato absent)
    let fdir = tempfile::tempdir().unwrap();
    let lato = PathBuf::from("/Library/Fonts/Lato-Regular.ttf");
    if lato.exists() {
        std::fs::copy(&lato, fdir.path().join("Lato-Regular.ttf")).unwrap();
    } else {
        std::fs::write(fdir.path().join("bullet.otf"), blitz_dom::BULLET_FONT).unwrap();
    }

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

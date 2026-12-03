use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

/// Pass/warn parity thresholds for a fixture.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FixtureThresholds {
    pub min_mssim: f64,
    pub warn_mssim: f64,
    pub max_diff_pct: f64,
    pub warn_diff_pct: f64,
}

impl Default for FixtureThresholds {
    fn default() -> Self {
        Self {
            min_mssim: 0.985,
            warn_mssim: 0.970,
            max_diff_pct: 1.50,
            warn_diff_pct: 3.00,
        }
    }
}

/// Required UTF-8 text tokens checked globally and on specific 1-based pages.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct RequiredTokens {
    pub global: Vec<String>,
    pub by_page: BTreeMap<usize, Vec<String>>,
}

/// Declarative expectations loaded from a fixture's `meta.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FixtureMeta {
    pub id: String,
    pub title: String,
    pub expected_pages: usize,
    pub page_size_pt: [f32; 2],
    pub page_size_tolerance_pt: f32,
    pub thresholds: FixtureThresholds,
    pub required_tokens: RequiredTokens,
    pub fonts: Vec<String>,
}

impl Default for FixtureMeta {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            expected_pages: 1,
            page_size_pt: [595.28, 841.89],
            page_size_tolerance_pt: 0.5,
            thresholds: FixtureThresholds::default(),
            required_tokens: RequiredTokens::default(),
            fonts: Vec::new(),
        }
    }
}

/// Discovered verification fixture on disk.
#[derive(Debug, Clone)]
pub struct FixtureSpec {
    pub id: String,
    pub dir: PathBuf,
    pub html_path: PathBuf,
    pub meta_path: PathBuf,
    pub meta: FixtureMeta,
}

/// Discovers verification fixtures under `fixtures_root`, sorted deterministically by fixture ID.
///
/// Directories starting with `_` or `.` (such as `_fonts`) are ignored. When `filter` is `Some`,
/// only matching fixture IDs are returned, or an error is returned if none match.
pub fn discover_fixtures(fixtures_root: &Path, filter: Option<&str>) -> Result<Vec<FixtureSpec>> {
    if !fixtures_root.is_dir() {
        bail!(
            "fixtures directory `{}` does not exist",
            fixtures_root.display()
        );
    }

    let mut specs = Vec::new();
    for entry in fs::read_dir(fixtures_root)
        .with_context(|| format!("reading fixtures directory `{}`", fixtures_root.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('_') || name.starts_with('.') {
            continue;
        }
        if let Some(wanted) = filter
            && name != wanted
        {
            continue;
        }

        let html_path = path.join("index.html");
        let meta_path = path.join("meta.json");
        if !html_path.is_file() {
            bail!("fixture `{name}` is missing `{}`", html_path.display());
        }
        if !meta_path.is_file() {
            bail!("fixture `{name}` is missing `{}`", meta_path.display());
        }

        let meta_raw = fs::read_to_string(&meta_path)
            .with_context(|| format!("reading `{}`", meta_path.display()))?;
        let mut meta: FixtureMeta = serde_json::from_str(&meta_raw)
            .with_context(|| format!("parsing `{}`", meta_path.display()))?;
        if meta.id.is_empty() {
            meta.id = name.to_string();
        } else if meta.id != name {
            bail!(
                "fixture `{name}` meta.json id `{}` does not match directory name",
                meta.id
            );
        }

        specs.push(FixtureSpec {
            id: name.to_string(),
            dir: path,
            html_path,
            meta_path,
            meta,
        });
    }

    specs.sort_by(|a, b| a.id.cmp(&b.id));

    if let Some(wanted) = filter
        && specs.is_empty()
    {
        bail!(
            "no fixture matched `--fixture {wanted}` under `{}`",
            fixtures_root.display()
        );
    }

    Ok(specs)
}

const BANNED_SYSTEM_FONTS: &[&str] = &[
    "apple sd gothic neo",
    "helvetica",
    "arial",
    "-apple-system",
    "system-ui",
    "malgun gothic",
    "times new roman",
    "blinkmacsystemfont",
    "segoe ui",
    "roboto",
];

/// Audits fixture HTML/CSS for external network fetches (`http://` / `https://`) and banned host
/// system-font references. Returns a list of human-readable violation descriptions.
pub fn audit_fixture_html(html: &str) -> Vec<String> {
    let mut violations = Vec::new();
    let lower = html.to_ascii_lowercase();

    // 1. CSS url(...) checks
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find("url(") {
        let start = pos + rel + 4;
        if let Some(end_rel) = lower[start..].find(')') {
            let inner = lower[start..start + end_rel]
                .trim()
                .trim_matches(|c| c == '\'' || c == '"');
            if inner.starts_with("http://") || inner.starts_with("https://") {
                violations.push(format!("external CSS url(...) forbidden: {inner}"));
            }
            pos = start + end_rel + 1;
        } else {
            break;
        }
    }

    // 2. HTML href= / src= attribute checks inside <...> tags
    let bytes = lower.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != b'>' {
                j += 1;
            }
            let tag_slice = &lower[i..j];
            check_tag_attr_urls(tag_slice, "href", &mut violations);
            check_tag_attr_urls(tag_slice, "src", &mut violations);
            check_inline_style_fonts(tag_slice, &mut violations);
            i = j + 1;
        } else {
            i += 1;
        }
    }

    // 3. CSS @import remote checks and <style> block banned system font checks
    for style_body in extract_style_blocks(&lower) {
        for line in style_body.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("@import")
                && (trimmed.contains("http://") || trimmed.contains("https://"))
            {
                violations.push(format!("external @import forbidden: {trimmed}"));
            }
        }
        check_banned_fonts_in_css(style_body, "style block", &mut violations);
    }

    violations
}

fn check_tag_attr_urls(tag: &str, attr: &str, violations: &mut Vec<String>) {
    let mut pos = 0usize;
    while let Some(rel) = tag[pos..].find(attr) {
        let idx = pos + rel;
        let prev_ok = idx == 0 || tag.as_bytes()[idx - 1].is_ascii_whitespace();
        let after = idx + attr.len();
        if prev_ok {
            let rest = tag[after..].trim_start();
            if let Some(after_eq) = rest.strip_prefix('=') {
                let val_rest = after_eq.trim_start();
                let url = extract_attr_value(val_rest);
                if url.starts_with("http://") || url.starts_with("https://") {
                    violations.push(format!("external HTML {attr}= URL forbidden: {url}"));
                }
            }
        }
        pos = after;
    }
}

fn extract_attr_value(s: &str) -> &str {
    if let Some(rest) = s.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else if let Some(rest) = s.strip_prefix('\'') {
        rest.split('\'').next().unwrap_or("")
    } else {
        s.split_whitespace().next().unwrap_or("")
    }
}

fn check_inline_style_fonts(tag: &str, violations: &mut Vec<String>) {
    let mut pos = 0usize;
    while let Some(rel) = tag[pos..].find("style") {
        let idx = pos + rel;
        let prev_ok = idx == 0 || tag.as_bytes()[idx - 1].is_ascii_whitespace();
        let after = idx + 5;
        if prev_ok {
            let rest = tag[after..].trim_start();
            if let Some(after_eq) = rest.strip_prefix('=') {
                let val = extract_attr_value(after_eq.trim_start());
                check_banned_fonts_in_css(val, "inline style", violations);
            }
        }
        pos = after;
    }
}

fn extract_style_blocks(lower_html: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = lower_html[pos..].find("<style") {
        let tag_start = pos + rel;
        let Some(gt_rel) = lower_html[tag_start..].find('>') else {
            break;
        };
        let body_start = tag_start + gt_rel + 1;
        let Some(end_rel) = lower_html[body_start..].find("</style>") else {
            break;
        };
        blocks.push(&lower_html[body_start..body_start + end_rel]);
        pos = body_start + end_rel + 8;
    }
    blocks
}

fn check_banned_fonts_in_css(css_lower: &str, context_label: &str, violations: &mut Vec<String>) {
    for banned in BANNED_SYSTEM_FONTS {
        let mut pos = 0usize;
        while let Some(rel) = css_lower[pos..].find(banned) {
            let start = pos + rel;
            let end = start + banned.len();
            let left_ok = start == 0 || !is_ident_char(css_lower.as_bytes()[start - 1]);
            let right_ok = end == css_lower.len() || !is_ident_char(css_lower.as_bytes()[end]);
            if left_ok && right_ok {
                violations.push(format!(
                    "banned system font `{banned}` referenced in {context_label}"
                ));
                break;
            }
            pos = end;
        }
    }
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn write_fixture(root: &Path, id: &str, html: &str) {
        let dir = root.join(id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("index.html"), html).unwrap();
        let meta = FixtureMeta {
            id: id.to_string(),
            title: format!("Title {id}"),
            expected_pages: 1,
            ..Default::default()
        };
        fs::write(
            dir.join("meta.json"),
            serde_json::to_string_pretty(&meta).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn discovers_sorted_fixtures_skips_private_dirs_and_filters() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("_fonts")).unwrap();
        write_fixture(dir.path(), "02-beta", "<p>Beta</p>");
        write_fixture(dir.path(), "01-alpha", "<p>Alpha</p>");

        let all = discover_fixtures(dir.path(), None).unwrap();
        assert_eq!(
            all.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            vec!["01-alpha", "02-beta"]
        );

        let filtered = discover_fixtures(dir.path(), Some("02-beta")).unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, "02-beta");

        let missing = discover_fixtures(dir.path(), Some("99-nope"));
        assert!(missing.is_err());
    }

    #[test]
    fn audit_catches_external_fetches_and_system_fonts_but_allows_svg_xmlns_and_prose_urls() {
        let clean = r#"<!DOCTYPE html>
        <html><head><style>
          @font-face { font-family: "Inter"; src: url("../_fonts/Inter-Regular.ttf") format("truetype"); }
          body { font-family: "Inter", "Noto Sans KR", sans-serif; }
        </style></head>
        <body>
          <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10"/></svg>
          <p>Overflow URL text: https://example.invalid/docs/very-long-unbroken-token</p>
        </body></html>"#;
        assert!(
            audit_fixture_html(clean).is_empty(),
            "{:?}",
            audit_fixture_html(clean)
        );

        let bad_remote_css =
            r#"<style>body { background: url("https://cdn.example.invalid/bg.png"); }</style>"#;
        assert!(!audit_fixture_html(bad_remote_css).is_empty());

        let bad_remote_link =
            r#"<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Inter">"#;
        assert!(!audit_fixture_html(bad_remote_link).is_empty());

        let bad_font =
            r#"<style>body { font-family: "Inter", "Apple SD Gothic Neo", sans-serif; }</style>"#;
        assert!(!audit_fixture_html(bad_font).is_empty());
    }
}

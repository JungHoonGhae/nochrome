use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::fixture::RequiredTokens;

/// Extracted per-page plain text and extractor provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextExtraction {
    pub extractor: String,
    pub pages: Vec<String>,
}

/// Tokens missing on a specific 1-based page.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MissingPageTokens {
    pub page: usize,
    pub missing: Vec<String>,
}

/// Complete text-layer integrity gate result.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TextCheckResult {
    pub passed: bool,
    pub extractor: String,
    pub has_replacement_chars: bool,
    pub replacement_char_count: usize,
    pub has_null_bytes: bool,
    pub missing_global_tokens: Vec<String>,
    pub missing_page_tokens: Vec<MissingPageTokens>,
}

/// Extracts per-page UTF-8 text from raw PDF bytes using pure-Rust `pdf-extract 0.12.1`.
pub fn extract_text_pure_rust(pdf_bytes: &[u8]) -> Result<TextExtraction> {
    let pages = pdf_extract::extract_text_from_mem_by_pages(pdf_bytes)
        .map_err(|e| anyhow::anyhow!("pdf-extract failed: {e}"))?;
    Ok(TextExtraction {
        extractor: "pdf-extract-0.12.1".to_string(),
        pages,
    })
}

/// Splits Poppler `pdftotext` output on ASCII form feed (`0x0C`) page separators.
pub fn split_pdftotext_pages(raw: &str) -> Vec<String> {
    let mut pages: Vec<String> = raw.split('\x0c').map(ToString::to_string).collect();
    if pages.len() > 1 && pages.last().is_some_and(|s| s.trim().is_empty()) {
        pages.pop();
    }
    pages
}

/// Extracts per-page UTF-8 text from `pdf_path` via Poppler `pdftotext`.
pub fn extract_text_poppler(pdf_path: &Path) -> Result<TextExtraction> {
    let ver = pdftotext_version().unwrap_or_else(|| "unknown".to_string());
    let out = Command::new("pdftotext")
        .arg("-enc")
        .arg("UTF-8")
        .arg(pdf_path)
        .arg("-")
        .output()
        .with_context(|| format!("spawning pdftotext for `{}`", pdf_path.display()))?;
    if !out.status.success() {
        bail!(
            "pdftotext failed for `{}`: {}",
            pdf_path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    Ok(TextExtraction {
        extractor: format!("pdftotext-{ver}"),
        pages: split_pdftotext_pages(&raw),
    })
}

fn pdftotext_version() -> Option<String> {
    let out = Command::new("pdftotext").arg("-v").output().ok()?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    for line in combined.lines() {
        if let Some(ver) = line.trim().strip_prefix("pdftotext version ") {
            return Some(ver.trim().to_string());
        }
    }
    None
}

/// Evaluates UTF-8 integrity (`0` `U+FFFD`, `0` `\0`) and required global/per-page tokens.
pub fn evaluate_text_integrity(
    extraction: &TextExtraction,
    required: &RequiredTokens,
) -> TextCheckResult {
    let mut replacement_char_count = 0usize;
    let mut has_null_bytes = false;

    for page_text in &extraction.pages {
        for ch in page_text.chars() {
            if ch == '\u{FFFD}' {
                replacement_char_count += 1;
            } else if ch == '\0' {
                has_null_bytes = true;
            }
        }
    }

    let normalized_pages: Vec<String> = extraction.pages.iter().map(|p| normalize_ws(p)).collect();
    let normalized_global = normalized_pages.join(" ");
    let compact_pages: Vec<String> = extraction.pages.iter().map(|p| strip_ws(p)).collect();
    let compact_global = compact_pages.concat();

    let mut missing_global_tokens = Vec::new();
    for tok in &required.global {
        if !contains_token(&normalized_global, &compact_global, tok) {
            missing_global_tokens.push(tok.clone());
        }
    }

    let mut missing_page_tokens = Vec::new();
    for (&page_num, expected_tokens) in &required.by_page {
        let page_idx = page_num.checked_sub(1);
        let page_norm = page_idx
            .and_then(|idx| normalized_pages.get(idx))
            .map(String::as_str)
            .unwrap_or("");
        let page_compact = page_idx
            .and_then(|idx| compact_pages.get(idx))
            .map(String::as_str)
            .unwrap_or("");
        let mut missing = Vec::new();
        for tok in expected_tokens {
            if !contains_token(page_norm, page_compact, tok) {
                missing.push(tok.clone());
            }
        }
        if !missing.is_empty() {
            missing_page_tokens.push(MissingPageTokens {
                page: page_num,
                missing,
            });
        }
    }

    let has_replacement_chars = replacement_char_count > 0;
    let passed = !has_replacement_chars
        && !has_null_bytes
        && missing_global_tokens.is_empty()
        && missing_page_tokens.is_empty();

    TextCheckResult {
        passed,
        extractor: extraction.extractor.clone(),
        has_replacement_chars,
        replacement_char_count,
        has_null_bytes,
        missing_global_tokens,
        missing_page_tokens,
    }
}

fn normalize_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_ws(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn contains_token(haystack_norm: &str, haystack_compact: &str, token: &str) -> bool {
    let needle_norm = normalize_ws(token);
    if needle_norm.is_empty() {
        return true;
    }
    if haystack_norm.contains(&needle_norm) {
        return true;
    }
    let needle_compact = strip_ws(token);
    !needle_compact.is_empty() && haystack_compact.contains(&needle_compact)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use nochrome_core::{FontConfig, RenderOptions, Renderer, RendererConfig};

    use super::*;

    #[test]
    fn passes_when_all_global_and_per_page_tokens_match_without_replacement_chars() {
        let extraction = TextExtraction {
            extractor: "pdf-extract-0.12.1".to_string(),
            pages: vec![
                "Invoice #INV-2026-0412\n항목 코드   금액   ₩128,450,000".to_string(),
                "Page 2\n항목 코드   합계".to_string(),
            ],
        };
        let mut by_page = BTreeMap::new();
        by_page.insert(1, vec!["항목 코드".to_string(), "₩128,450,000".to_string()]);
        by_page.insert(2, vec!["항목 코드".to_string(), "합계".to_string()]);

        let req = RequiredTokens {
            global: vec!["#INV-2026-0412".to_string()],
            by_page,
        };
        let res = evaluate_text_integrity(&extraction, &req);
        assert!(res.passed, "{res:?}");
        assert!(!res.has_replacement_chars);
        assert_eq!(res.replacement_char_count, 0);
        assert!(!res.has_null_bytes);
        assert!(res.missing_global_tokens.is_empty());
        assert!(res.missing_page_tokens.is_empty());
    }

    #[test]
    fn detects_replacement_char_and_missing_per_page_tokens() {
        let extraction = TextExtraction {
            extractor: "pdf-extract-0.12.1".to_string(),
            pages: vec![
                "Page 1 header 항목 코드".to_string(),
                "Page 2 missing header \u{FFFD}".to_string(),
            ],
        };
        let mut by_page = BTreeMap::new();
        by_page.insert(2, vec!["항목 코드".to_string()]);
        let req = RequiredTokens {
            global: vec!["NONEXISTENT".to_string()],
            by_page,
        };

        let res = evaluate_text_integrity(&extraction, &req);
        assert!(!res.passed);
        assert!(res.has_replacement_chars);
        assert_eq!(res.replacement_char_count, 1);
        assert_eq!(res.missing_global_tokens, vec!["NONEXISTENT".to_string()]);
        assert_eq!(
            res.missing_page_tokens,
            vec![MissingPageTokens {
                page: 2,
                missing: vec!["항목 코드".to_string()],
            }]
        );
    }

    #[test]
    fn split_pdftotext_pages_splits_form_feeds_and_drops_trailing_empty() {
        assert_eq!(
            split_pdftotext_pages("Page 1 text\n\x0c"),
            vec!["Page 1 text\n".to_string()]
        );
        assert_eq!(
            split_pdftotext_pages("First\x0cSecond\x0cThird\x0c"),
            vec![
                "First".to_string(),
                "Second".to_string(),
                "Third".to_string()
            ]
        );
    }

    #[test]
    fn extracts_utf8_text_from_nochrome_pdf_without_replacement_chars() {
        let renderer = Renderer::with_config(
            RendererConfig::new().with_fonts(FontConfig::new().with_system_fonts(true)),
        )
        .unwrap();
        let out = renderer
            .render_html(
                "<p>Hello encore token #INV-2026-0412</p>",
                &RenderOptions::new(),
            )
            .unwrap();
        let extracted = extract_text_pure_rust(&out.pdf).unwrap();
        assert_eq!(extracted.pages.len(), 1);
        let req = RequiredTokens {
            global: vec!["#INV-2026-0412".to_string()],
            by_page: BTreeMap::new(),
        };
        let check = evaluate_text_integrity(&extracted, &req);
        assert!(check.passed, "{check:?}; text={:?}", extracted.pages);
    }

    #[test]
    fn matches_tokens_across_font_switch_spaces_and_wrapped_urls_but_rejects_corruption() {
        let extraction = TextExtraction {
            extractor: "pdf-extract-0.12.1".to_string(),
            pages: vec![
                "2026 년  4 분기   실적   보고서\nhttps://example.invalid/artifacts/\nverification/report.json"
                    .to_string(),
            ],
        };
        let mut by_page = BTreeMap::new();
        by_page.insert(
            1,
            vec![
                "2026년 4분기 실적 보고서".to_string(),
                "https://example.invalid/artifacts/verification/".to_string(),
            ],
        );
        let req = RequiredTokens {
            global: vec!["2026년 4분기 실적 보고서".to_string()],
            by_page,
        };
        let ok = evaluate_text_integrity(&extraction, &req);
        assert!(ok.passed, "{ok:?}");

        // Altered character must still fail
        let bad_req = RequiredTokens {
            global: vec!["2026년 3분기 실적 보고서".to_string()],
            by_page: BTreeMap::new(),
        };
        assert!(!evaluate_text_integrity(&extraction, &bad_req).passed);

        // Replacement character U+FFFD must still fail even if all tokens match
        let corrupted = TextExtraction {
            extractor: "pdf-extract-0.12.1".to_string(),
            pages: vec!["2026 년  4 분기   실적   보고서 \u{FFFD}".to_string()],
        };
        let mut by_page_only = BTreeMap::new();
        by_page_only.insert(1, vec!["2026년 4분기 실적 보고서".to_string()]);
        let res = evaluate_text_integrity(
            &corrupted,
            &RequiredTokens {
                global: Vec::new(),
                by_page: by_page_only,
            },
        );
        assert!(!res.passed);
        assert!(res.has_replacement_chars);
    }
}

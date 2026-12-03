use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Manifest pinning static OFL TTF fonts used by all verification fixtures.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FontManifest {
    pub schema_version: String,
    pub fonts: Vec<FontEntry>,
}

/// Single static font entry in [`FontManifest`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FontEntry {
    pub filename: String,
    pub family: String,
    pub weight: u16,
    pub style: String,
    pub license: String,
    pub license_file: String,
    pub bytes: u64,
    pub sha256: String,
    pub url: String,
}

/// Summary returned by [`ensure_fonts`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontFetchReport {
    pub verified: usize,
    pub downloaded: usize,
}

/// Loads and parses a font manifest JSON file.
pub fn load_manifest(path: &Path) -> Result<FontManifest> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read font manifest `{}`", path.display()))?;
    let manifest: FontManifest = serde_json::from_str(&raw)
        .with_context(|| format!("failed to parse font manifest `{}`", path.display()))?;
    Ok(manifest)
}

/// Computes the lowercase hexadecimal SHA-256 digest of a file on disk.
pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file =
        fs::File::open(path).with_context(|| format!("failed to open `{}`", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Ensures every font in `manifest` exists under `fonts_dir` with matching byte size and SHA-256.
///
/// Missing or mismatched files are fetched via `downloader` into `<filename>.part`, verified before
/// renaming into place, and cleaned up immediately on verification failure.
pub fn ensure_fonts<F>(
    fonts_dir: &Path,
    manifest: &FontManifest,
    force: bool,
    downloader: F,
) -> Result<FontFetchReport>
where
    F: Fn(&str, &Path) -> Result<()>,
{
    fs::create_dir_all(fonts_dir)
        .with_context(|| format!("failed to create font directory `{}`", fonts_dir.display()))?;

    let mut verified = 0usize;
    let mut downloaded = 0usize;

    for entry in &manifest.fonts {
        let target = fonts_dir.join(&entry.filename);
        if !force && target.is_file() && verify_font_file(&target, entry).is_ok() {
            verified += 1;
            continue;
        }

        let part = fonts_dir.join(format!("{}.part", entry.filename));
        if part.exists() {
            let _ = fs::remove_file(&part);
        }

        if let Err(err) = downloader(&entry.url, &part) {
            let _ = fs::remove_file(&part);
            return Err(err)
                .with_context(|| format!("downloading `{}` from `{}`", entry.filename, entry.url));
        }

        if let Err(err) = verify_font_file(&part, entry) {
            let _ = fs::remove_file(&part);
            return Err(err);
        }

        fs::rename(&part, &target).with_context(|| {
            format!(
                "failed to move verified font `{}` to `{}`",
                part.display(),
                target.display()
            )
        })?;
        downloaded += 1;
        verified += 1;
    }

    Ok(FontFetchReport {
        verified,
        downloaded,
    })
}

fn verify_font_file(path: &Path, entry: &FontEntry) -> Result<()> {
    let meta =
        fs::metadata(path).with_context(|| format!("failed to stat `{}`", path.display()))?;
    if meta.len() != entry.bytes {
        bail!(
            "font `{}` size mismatch: expected {} bytes, got {} bytes",
            entry.filename,
            entry.bytes,
            meta.len()
        );
    }
    let actual_sha = sha256_file(path)?;
    if !actual_sha.eq_ignore_ascii_case(&entry.sha256) {
        bail!(
            "font `{}` sha256 mismatch: expected {}, got {}",
            entry.filename,
            entry.sha256,
            actual_sha
        );
    }
    Ok(())
}

/// Downloads a font artifact from `url` to `dest` using `curl`.
pub fn curl_download(url: &str, dest: &Path) -> Result<()> {
    let status = Command::new("curl")
        .arg("-fsSL")
        .arg("--retry")
        .arg("3")
        .arg("-o")
        .arg(dest)
        .arg(url)
        .status()
        .with_context(|| format!("failed to spawn curl for `{url}`"))?;
    if !status.success() {
        bail!("curl failed for `{url}` with exit status {status}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;

    use sha2::{Digest, Sha256};

    use super::*;

    fn hex_sha256(bytes: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(bytes);
        format!("{:x}", h.finalize())
    }

    fn sample_manifest(filename: &str, data: &[u8]) -> FontManifest {
        FontManifest {
            schema_version: "1.0".to_string(),
            fonts: vec![FontEntry {
                filename: filename.to_string(),
                family: "Inter".to_string(),
                weight: 400,
                style: "normal".to_string(),
                license: "OFL-1.1".to_string(),
                license_file: "OFL-Inter.txt".to_string(),
                bytes: data.len() as u64,
                sha256: hex_sha256(data),
                url: "https://example.invalid/Inter-Regular.ttf".to_string(),
            }],
        }
    }

    #[test]
    fn downloads_verifies_and_is_idempotent_on_second_call() {
        let dir = tempfile::tempdir().unwrap();
        let payload = b"synthetic-ttf-bytes";
        let manifest = sample_manifest("Inter-Regular.ttf", payload);
        let calls = Cell::new(0usize);

        let report1 = ensure_fonts(dir.path(), &manifest, false, |_url, dest| {
            calls.set(calls.get() + 1);
            fs::write(dest, payload)?;
            Ok(())
        })
        .unwrap();

        assert_eq!(report1.downloaded, 1);
        assert_eq!(report1.verified, 1);
        assert_eq!(calls.get(), 1);
        assert_eq!(
            fs::read(dir.path().join("Inter-Regular.ttf")).unwrap(),
            payload
        );

        let report2 = ensure_fonts(dir.path(), &manifest, false, |_url, _dest| {
            calls.set(calls.get() + 1);
            Ok(())
        })
        .unwrap();

        assert_eq!(report2.downloaded, 0);
        assert_eq!(report2.verified, 1);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn rejects_corrupted_download_and_removes_part_file() {
        let dir = tempfile::tempdir().unwrap();
        let expected = b"valid-font-payload";
        let manifest = sample_manifest("Inter-Regular.ttf", expected);

        let err = ensure_fonts(dir.path(), &manifest, false, |_url, dest| {
            fs::write(dest, b"corrupted-bytes")?;
            Ok(())
        })
        .unwrap_err();

        let msg = format!("{err:#}");
        assert!(
            msg.contains("mismatch") || msg.contains("sha256") || msg.contains("size"),
            "unexpected error message: {msg}"
        );
        assert!(!dir.path().join("Inter-Regular.ttf").exists());
        assert!(!dir.path().join("Inter-Regular.ttf.part").exists());
    }

    #[test]
    fn load_manifest_parses_repo_font_manifest() {
        let manifest_path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/_fonts/manifest.json");
        let manifest = load_manifest(&manifest_path).unwrap();
        assert_eq!(manifest.fonts.len(), 8);
        assert!(
            manifest
                .fonts
                .iter()
                .any(|f| f.filename == "NotoSansKR-Regular.ttf")
        );
    }
}

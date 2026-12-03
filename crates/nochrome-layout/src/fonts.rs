use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nochrome_ir::{FontBlobRef, SharedFontBytes};
use parley::FontContext;
use parley::fontique::{
    Blob, Collection, CollectionOptions, FallbackKey, FamilyId, FontInfoOverride, GenericFamily,
    Language, QueryFamily, Script, SourceCache,
};

use crate::LayoutError;

const MAX_FONT_DIR_DEPTH: usize = 4;

/// Additional font input source provided when building a [`FontRegistry`].
#[derive(Clone, Debug)]
pub enum FontRegistrySource {
    Bytes {
        data: Arc<[u8]>,
        family_override: Option<String>,
    },
    Path(PathBuf),
}

/// Configuration for building a reusable [`FontRegistry`].
#[derive(Clone, Debug)]
pub struct FontRegistryConfig {
    pub use_system_fonts: bool,
    pub font_dirs: Vec<PathBuf>,
    pub extra_fonts: Vec<FontRegistrySource>,
    pub include_bullet_font: bool,
}

impl Default for FontRegistryConfig {
    fn default() -> Self {
        Self {
            use_system_fonts: true,
            font_dirs: Vec::new(),
            extra_fonts: Vec::new(),
            include_bullet_font: true,
        }
    }
}

/// Thread-safe (`Send + Sync + Clone`), cached font database shared across renders.
///
/// Each document render clones the underlying `FontContext` (`CollectionOptions { shared: false }`
/// with `SourceCache::new_shared()`), so disk font blobs are shared across threads while
/// per-document `@font-face` registrations remain strictly isolated.
#[derive(Clone)]
pub struct FontRegistry {
    base_ctx: FontContext,
    families: Arc<[String]>,
}

impl FontRegistry {
    /// Initializes the font collection, explicitly registers `BULLET_FONT` if enabled,
    /// scans configured directories, and wires generic/script fallbacks when needed.
    pub fn new(config: &FontRegistryConfig) -> Result<Self, LayoutError> {
        let mut collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: config.use_system_fonts && cfg!(feature = "system-fonts"),
        });

        let mut bullet_family_ids = BTreeSet::new();
        if config.include_bullet_font {
            let bullet_blob =
                Blob::new(Arc::new(blitz_dom::BULLET_FONT) as Arc<dyn AsRef<[u8]> + Send + Sync>);
            for (fid, _) in collection.register_fonts(bullet_blob, None) {
                bullet_family_ids.insert(fid);
            }
        }

        let mut user_family_ids: Vec<(FamilyId, String)> = Vec::new();

        for dir in &config.font_dirs {
            if !dir.is_dir() {
                return Err(LayoutError::FontLoad {
                    reason: format!("font directory does not exist: {}", dir.display()),
                });
            }
            let mut files = Vec::new();
            collect_font_files(dir, 0, &mut files)?;
            files.sort();
            for path in files {
                let bytes = read_and_decode_font_file(&path)?;
                let blob = Blob::new(Arc::new(bytes) as Arc<dyn AsRef<[u8]> + Send + Sync>);
                for (fid, _) in collection.register_fonts(blob, None) {
                    if !bullet_family_ids.contains(&fid)
                        && let Some(name) = collection.family_name(fid)
                    {
                        user_family_ids.push((fid, name.to_string()));
                    }
                }
            }
        }

        for source in &config.extra_fonts {
            match source {
                FontRegistrySource::Bytes {
                    data,
                    family_override,
                } => {
                    let decoded = decode_if_woff(data.as_ref(), None)?;
                    let arc_bytes: Arc<dyn AsRef<[u8]> + Send + Sync> = match decoded {
                        Some(vec) => Arc::new(vec),
                        None => Arc::new(Arc::clone(data)),
                    };
                    let info_override = family_override.as_deref().map(|name| FontInfoOverride {
                        family_name: Some(name),
                        ..Default::default()
                    });
                    for (fid, _) in collection.register_fonts(Blob::new(arc_bytes), info_override) {
                        if !bullet_family_ids.contains(&fid)
                            && let Some(name) = collection.family_name(fid)
                        {
                            user_family_ids.push((fid, name.to_string()));
                        }
                    }
                }
                FontRegistrySource::Path(path) => {
                    let bytes = read_and_decode_font_file(path)?;
                    let blob = Blob::new(Arc::new(bytes) as Arc<dyn AsRef<[u8]> + Send + Sync>);
                    for (fid, _) in collection.register_fonts(blob, None) {
                        if !bullet_family_ids.contains(&fid)
                            && let Some(name) = collection.family_name(fid)
                        {
                            user_family_ids.push((fid, name.to_string()));
                        }
                    }
                }
            }
        }

        wire_generic_and_script_fallbacks(&mut collection, &user_family_ids);

        let mut family_set = BTreeSet::new();
        for name in collection.family_names() {
            if name != "-moz-bullet-font" {
                family_set.insert(name.to_string());
            }
        }
        let families: Arc<[String]> = family_set.into_iter().collect::<Vec<_>>().into();

        let base_ctx = FontContext {
            collection,
            source_cache: SourceCache::new_shared(),
        };

        Ok(Self { base_ctx, families })
    }

    /// Clones the isolated per-document `FontContext` while keeping the shared source cache.
    pub(crate) fn clone_font_context(&self) -> FontContext {
        self.base_ctx.clone()
    }

    /// Returns sorted, deduplicated font family names visible to this registry.
    pub fn font_families(&self) -> Vec<String> {
        self.families.to_vec()
    }

    /// Queries the first available `sans-serif` font blob for margin-box rendering fallback.
    pub(crate) fn fallback_sans_blob(&self) -> Option<FontBlobRef> {
        let mut ctx = self.base_ctx.clone();
        let mut query = ctx.collection.query(&mut ctx.source_cache);
        query.set_families([QueryFamily::Generic(GenericFamily::SansSerif)]);
        let qfont = query.first_available_font()?;
        let (bytes, blob_id) = qfont.blob.into_raw_parts();
        Some(FontBlobRef {
            blob_id,
            bytes: SharedFontBytes(bytes),
            face_index: qfont.index,
            normalized_coords: Vec::new(),
            synthesis_coords: qfont
                .synthesis
                .variation_settings()
                .iter()
                .map(|(t, v)| (t.into_bytes(), *v))
                .collect(),
            skew_deg: qfont.synthesis.skew(),
            embolden: qfont.synthesis.embolden(),
        })
    }
}

fn wire_generic_and_script_fallbacks(
    collection: &mut Collection,
    user_families: &[(FamilyId, String)],
) {
    if user_families.is_empty() {
        return;
    }

    let mut all_ids = Vec::new();
    let mut seen = BTreeSet::new();
    let mut mono_ids = Vec::new();
    let mut serif_ids = Vec::new();
    let mut sans_ids = Vec::new();

    for (fid, name) in user_families {
        if !seen.insert(*fid) {
            continue;
        }
        all_ids.push(*fid);
        let lower = name.to_ascii_lowercase();
        if lower.contains("mono") || lower.contains("courier") || lower.contains("code") {
            mono_ids.push(*fid);
        } else if lower.contains("serif")
            || lower.contains("myungjo")
            || lower.contains("batang")
            || lower.contains("times")
            || lower.contains("georgia")
        {
            serif_ids.push(*fid);
        } else {
            sans_ids.push(*fid);
        }
    }

    let sans_fallback = if sans_ids.is_empty() {
        &all_ids
    } else {
        &sans_ids
    };
    let serif_fallback = if serif_ids.is_empty() {
        sans_fallback
    } else {
        &serif_ids
    };
    let mono_fallback = if mono_ids.is_empty() {
        &all_ids
    } else {
        &mono_ids
    };

    if collection
        .generic_families(GenericFamily::SansSerif)
        .next()
        .is_none()
    {
        collection.set_generic_families(GenericFamily::SansSerif, sans_fallback.iter().copied());
    } else {
        collection.append_generic_families(GenericFamily::SansSerif, sans_fallback.iter().copied());
    }
    if collection
        .generic_families(GenericFamily::SystemUi)
        .next()
        .is_none()
    {
        collection.set_generic_families(GenericFamily::SystemUi, sans_fallback.iter().copied());
    }
    if collection
        .generic_families(GenericFamily::Serif)
        .next()
        .is_none()
    {
        collection.set_generic_families(GenericFamily::Serif, serif_fallback.iter().copied());
    }
    if collection
        .generic_families(GenericFamily::Monospace)
        .next()
        .is_none()
    {
        collection.set_generic_families(GenericFamily::Monospace, mono_fallback.iter().copied());
    }

    collection.append_fallbacks(
        FallbackKey::new(Script::from_bytes(*b"Hang"), None),
        all_ids.iter().copied(),
    );
    if let Ok(ko) = Language::parse("ko") {
        collection.append_fallbacks(
            FallbackKey::new(Script::from_bytes(*b"Hani"), Some(&ko)),
            all_ids.iter().copied(),
        );
    }
    collection.append_fallbacks(
        FallbackKey::new(Script::from_bytes(*b"Hani"), None),
        all_ids.iter().copied(),
    );
}

fn collect_font_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) -> Result<(), LayoutError> {
    if depth > MAX_FONT_DIR_DEPTH {
        return Ok(());
    }
    let entries = fs::read_dir(dir).map_err(|e| LayoutError::FontLoad {
        reason: format!("failed to read font directory {}: {e}", dir.display()),
    })?;

    for entry in entries {
        let entry = entry.map_err(|e| LayoutError::FontLoad {
            reason: format!("failed reading entry in {}: {e}", dir.display()),
        })?;
        let path = entry.path();
        if path.is_dir() {
            collect_font_files(&path, depth + 1, out)?;
        } else if path.is_file() && is_supported_font_ext(&path) {
            out.push(path);
        }
    }
    Ok(())
}

fn is_supported_font_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "ttf" | "otf" | "ttc" | "otc" | "woff" | "woff2"
            )
        })
}

fn read_and_decode_font_file(path: &Path) -> Result<Vec<u8>, LayoutError> {
    let raw = fs::read(path).map_err(|e| LayoutError::FontLoad {
        reason: format!("failed to read font file {}: {e}", path.display()),
    })?;
    Ok(decode_if_woff(&raw, Some(path))?.unwrap_or(raw))
}

fn decode_if_woff(bytes: &[u8], path: Option<&Path>) -> Result<Option<Vec<u8>>, LayoutError> {
    let label = path
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "<in-memory>".to_string());
    if bytes.starts_with(b"wOFF") {
        let decompressed = wuff::decompress_woff1(bytes).map_err(|e| LayoutError::FontLoad {
            reason: format!("failed to decompress WOFF1 font {label}: {e}"),
        })?;
        return Ok(Some(decompressed));
    }
    if bytes.starts_with(b"wOF2") {
        let decompressed = wuff::decompress_woff2(bytes).map_err(|e| LayoutError::FontLoad {
            reason: format!("failed to decompress WOFF2 font {label}: {e}"),
        })?;
        return Ok(Some(decompressed));
    }
    Ok(None)
}

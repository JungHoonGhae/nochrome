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
const MAX_SYSTEM_FONT_DIR_DEPTH: usize = 6;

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
/// Uses pure-Rust filesystem scanning instead of `libfontconfig` / `yeslogic-fontconfig-sys`,
/// making static Linux `musl` / `FROM scratch` deployments self-contained without C shared
/// library dependencies. Each document render clones the underlying `FontContext`
/// (`CollectionOptions { shared: false }` with `SourceCache::new_shared()`), so disk font blobs
/// are shared across threads while per-document `@font-face` registrations remain isolated.
#[derive(Clone)]
pub struct FontRegistry {
    base_ctx: FontContext,
    families: Arc<[String]>,
}

impl FontRegistry {
    /// Returns the standard OS font directories scanned in pure Rust when
    /// `use_system_fonts` is enabled.
    pub fn default_system_font_dirs() -> Vec<PathBuf> {
        let mut dirs = Vec::new();

        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            dirs.push(PathBuf::from("/usr/share/fonts"));
            dirs.push(PathBuf::from("/usr/local/share/fonts"));
            if let Some(xdg_data) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
                dirs.push(PathBuf::from(xdg_data).join("fonts"));
            } else if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
                dirs.push(PathBuf::from(home).join(".local/share/fonts"));
            }
            if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
                dirs.push(PathBuf::from(home).join(".fonts"));
            }
        }

        #[cfg(target_vendor = "apple")]
        {
            if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
                dirs.push(PathBuf::from(home).join("Library/Fonts"));
            }
            dirs.push(PathBuf::from("/Library/Fonts"));
            dirs.push(PathBuf::from("/System/Library/Fonts"));
        }

        #[cfg(target_os = "windows")]
        {
            if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())
            {
                dirs.push(PathBuf::from(local_app_data).join("Microsoft/Windows/Fonts"));
            }
            let windir = std::env::var_os("WINDIR")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            dirs.push(windir.join("Fonts"));
        }

        dirs
    }

    /// Initializes the font collection, explicitly registers `BULLET_FONT` if enabled,
    /// scans configured directories (and standard OS font directories in pure Rust when
    /// `use_system_fonts` is enabled), and wires generic/script fallbacks.
    pub fn new(config: &FontRegistryConfig) -> Result<Self, LayoutError> {
        let mut collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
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
        let mut user_family_set: BTreeSet<FamilyId> = BTreeSet::new();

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
                        && user_family_set.insert(fid)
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
                            && user_family_set.insert(fid)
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
                            && user_family_set.insert(fid)
                            && let Some(name) = collection.family_name(fid)
                        {
                            user_family_ids.push((fid, name.to_string()));
                        }
                    }
                }
            }
        }

        let mut system_family_ids: Vec<(FamilyId, String)> = Vec::new();
        if config.use_system_fonts && cfg!(feature = "system-fonts") {
            let mut sfnt_files = Vec::new();
            let mut woff_files = Vec::new();
            for dir in Self::default_system_font_dirs() {
                if !dir.is_dir() {
                    continue;
                }
                collect_system_font_files(&dir, 0, &mut sfnt_files, &mut woff_files);
            }
            sfnt_files.sort();
            sfnt_files.dedup();
            woff_files.sort();
            woff_files.dedup();

            if !sfnt_files.is_empty() {
                collection.load_fonts_from_paths(&sfnt_files);
            }
            for path in woff_files {
                // Gracefully skip corrupt or unreadable system WOFF/WOFF2 files.
                if let Ok(bytes) = read_and_decode_font_file(&path) {
                    let blob = Blob::new(Arc::new(bytes) as Arc<dyn AsRef<[u8]> + Send + Sync>);
                    collection.register_fonts(blob, None);
                }
            }

            let all_fids: Vec<FamilyId> = collection.family_ids().collect();
            for fid in all_fids {
                if !bullet_family_ids.contains(&fid)
                    && !user_family_set.contains(&fid)
                    && let Some(name) = collection.family_name(fid)
                {
                    system_family_ids.push((fid, name.to_string()));
                }
            }
        }

        wire_generic_and_script_fallbacks(&mut collection, &user_family_ids, &system_family_ids);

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

    /// Extracts a human-readable font name from raw SFNT/TTC bytes for diagnostics.
    pub fn resolve_font_name(bytes: &[u8], face_index: u32) -> Option<String> {
        extract_sfnt_font_name(bytes, face_index)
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

fn is_specialty_non_text_family(lower_name: &str) -> bool {
    lower_name.contains("braille")
        || lower_name.contains("dingbat")
        || lower_name.contains("wingding")
        || lower_name.contains("webding")
        || lower_name == "symbol"
        || lower_name == "apple symbols"
        || lower_name == "lastresort"
        || lower_name == "-moz-bullet-font"
}

fn is_mono_family(lower_name: &str) -> bool {
    lower_name.contains("mono")
        || lower_name.contains("courier")
        || lower_name.contains("code")
        || lower_name.contains("menlo")
        || lower_name.contains("consolas")
        || lower_name.contains("monaco")
        || lower_name.contains("d2coding")
        || lower_name.contains("inconsolata")
        || lower_name.contains("fira code")
}

fn is_serif_family(lower_name: &str) -> bool {
    lower_name.contains("serif")
        || lower_name.contains("myungjo")
        || lower_name.contains("myeongjo")
        || lower_name.contains("batang")
        || lower_name.contains("times")
        || lower_name.contains("georgia")
        || lower_name.contains("garamond")
        || lower_name.contains("palatino")
        || lower_name.contains("mincho")
        || lower_name.contains("songti")
}

fn is_cjk_korean_family(lower_name: &str) -> bool {
    lower_name.contains("pretendard")
        || lower_name.contains("noto sans kr")
        || lower_name.contains("noto serif kr")
        || lower_name.contains("noto sans cjk")
        || lower_name.contains("noto serif cjk")
        || lower_name.contains("sd gothic")
        || lower_name.contains("sdgothic")
        || lower_name.contains("applegothic")
        || lower_name.contains("applemyungjo")
        || lower_name.contains("malgun")
        || lower_name.contains("nanum")
        || lower_name.contains("source han")
        || lower_name.contains("pingfang")
        || lower_name.contains("hiragino")
        || lower_name.contains("batang")
        || lower_name.contains("gulim")
        || lower_name.contains("dotum")
        || lower_name.contains("hangul")
        || lower_name.contains("cjk")
}

fn find_preferred_families(pool: &[(FamilyId, String)], preferred_names: &[&str]) -> Vec<FamilyId> {
    let mut out = Vec::new();
    for target in preferred_names {
        let target_lower = target.to_ascii_lowercase();
        for (fid, name) in pool {
            if name.to_ascii_lowercase() == target_lower && !out.contains(fid) {
                out.push(*fid);
            }
        }
    }
    out
}

fn push_unique(dst: &mut Vec<FamilyId>, src: &[FamilyId]) {
    for &id in src {
        if !dst.contains(&id) {
            dst.push(id);
        }
    }
}

fn wire_generic_and_script_fallbacks(
    collection: &mut Collection,
    user_families: &[(FamilyId, String)],
    system_families: &[(FamilyId, String)],
) {
    if user_families.is_empty() && system_families.is_empty() {
        return;
    }

    let mut user_all = Vec::new();
    let mut user_sans = Vec::new();
    let mut user_serif = Vec::new();
    let mut user_mono = Vec::new();
    let mut user_cjk = Vec::new();

    for (fid, name) in user_families {
        let lower = name.to_ascii_lowercase();
        if is_specialty_non_text_family(&lower) {
            continue;
        }
        if !user_all.contains(fid) {
            user_all.push(*fid);
        }
        if is_mono_family(&lower) {
            user_mono.push(*fid);
        } else if is_serif_family(&lower) {
            user_serif.push(*fid);
        } else {
            user_sans.push(*fid);
        }
        if is_cjk_korean_family(&lower) {
            user_cjk.push(*fid);
        }
    }

    let mut sys_filtered = Vec::new();
    let mut sys_cjk = Vec::new();
    let mut sys_sans_extra = Vec::new();
    let mut sys_serif_extra = Vec::new();
    let mut sys_mono_extra = Vec::new();

    for (fid, name) in system_families {
        let lower = name.to_ascii_lowercase();
        if is_specialty_non_text_family(&lower) {
            continue;
        }
        sys_filtered.push((*fid, name.clone()));
        if is_cjk_korean_family(&lower) {
            sys_cjk.push(*fid);
        }
        if is_mono_family(&lower) {
            sys_mono_extra.push(*fid);
        } else if is_serif_family(&lower) {
            sys_serif_extra.push(*fid);
        } else if !lower.starts_with('.') {
            sys_sans_extra.push(*fid);
        }
    }

    let preferred_sans = find_preferred_families(
        &sys_filtered,
        &[
            "Pretendard",
            "Pretendard Variable",
            "Inter",
            "Noto Sans KR",
            "Noto Sans CJK KR",
            "Noto Sans",
            "Apple SD Gothic Neo",
            "Helvetica Neue",
            "Helvetica",
            "Arial",
            "Segoe UI",
            "Malgun Gothic",
            "Liberation Sans",
            "DejaVu Sans",
            "Lato",
            "Roboto",
            "Ubuntu",
            ".SF NS",
        ],
    );
    let preferred_serif = find_preferred_families(
        &sys_filtered,
        &[
            "Noto Serif KR",
            "Noto Serif CJK KR",
            "Noto Serif",
            "NanumMyeongjo",
            "Nanum Myeongjo",
            "AppleMyungjo",
            "Batang",
            "Georgia",
            "Times New Roman",
            "Times",
            "Liberation Serif",
            "DejaVu Serif",
        ],
    );
    let preferred_mono = find_preferred_families(
        &sys_filtered,
        &[
            "JetBrains Mono",
            "SF Mono",
            "Menlo",
            "D2Coding",
            "Fira Code",
            "Cascadia Mono",
            "Consolas",
            "Monaco",
            "Liberation Mono",
            "DejaVu Sans Mono",
            "Courier New",
            "Courier",
        ],
    );
    let preferred_hang_hani = find_preferred_families(
        &sys_filtered,
        &[
            "Pretendard",
            "Pretendard Variable",
            "Noto Sans KR",
            "Noto Sans CJK KR",
            "Apple SD Gothic Neo",
            "AppleGothic",
            "Malgun Gothic",
            "NanumGothic",
            "Nanum Gothic",
            "NanumBarunGothic",
            "Noto Serif KR",
            "Source Han Sans K",
            "Source Han Sans KR",
            "PingFang KR",
            "PingFang SC",
            "Hiragino Sans",
            "Droid Sans Fallback",
        ],
    );

    // 1. SansSerif & SystemUi: explicit user sans fonts first, then preferred system sans + CJK
    let mut sans_list = Vec::new();
    push_unique(&mut sans_list, &user_sans);
    if user_sans.is_empty() {
        push_unique(&mut sans_list, &user_all);
    }
    push_unique(&mut sans_list, &preferred_sans);
    push_unique(&mut sans_list, &preferred_hang_hani);
    push_unique(&mut sans_list, &sys_sans_extra);

    // 2. Serif: explicit user serif first, then preferred system serif, falling back to sans
    let mut serif_list = Vec::new();
    push_unique(&mut serif_list, &user_serif);
    push_unique(&mut serif_list, &preferred_serif);
    push_unique(&mut serif_list, &sys_serif_extra);
    push_unique(&mut serif_list, &sans_list);

    // 3. Monospace: explicit user mono first, then preferred system mono, falling back to sans
    let mut mono_list = Vec::new();
    push_unique(&mut mono_list, &user_mono);
    push_unique(&mut mono_list, &preferred_mono);
    push_unique(&mut mono_list, &sys_mono_extra);
    push_unique(&mut mono_list, &sans_list);

    // 4. Hangul / Han script fallback: user CJK first, then preferred CJK, then remaining user/sys
    let mut hang_hani_list = Vec::new();
    push_unique(&mut hang_hani_list, &user_cjk);
    push_unique(&mut hang_hani_list, &preferred_hang_hani);
    push_unique(&mut hang_hani_list, &sys_cjk);
    push_unique(&mut hang_hani_list, &user_all);
    push_unique(&mut hang_hani_list, &sans_list);

    if !sans_list.is_empty() {
        collection.set_generic_families(GenericFamily::SansSerif, sans_list.iter().copied());
        collection.set_generic_families(GenericFamily::SystemUi, sans_list.iter().copied());
    }
    if !serif_list.is_empty() {
        collection.set_generic_families(GenericFamily::Serif, serif_list.iter().copied());
    }
    if !mono_list.is_empty() {
        collection.set_generic_families(GenericFamily::Monospace, mono_list.iter().copied());
    }

    if !hang_hani_list.is_empty() {
        collection.append_fallbacks(
            FallbackKey::new(Script::from_bytes(*b"Hang"), None),
            hang_hani_list.iter().copied(),
        );
        if let Ok(ko) = Language::parse("ko") {
            collection.append_fallbacks(
                FallbackKey::new(Script::from_bytes(*b"Hani"), Some(&ko)),
                hang_hani_list.iter().copied(),
            );
        }
        collection.append_fallbacks(
            FallbackKey::new(Script::from_bytes(*b"Hani"), None),
            hang_hani_list.iter().copied(),
        );
    }

    if !sans_list.is_empty() {
        collection.append_fallbacks(
            FallbackKey::new(Script::from_bytes(*b"Latn"), None),
            sans_list.iter().copied(),
        );
    }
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

fn collect_system_font_files(
    dir: &Path,
    depth: usize,
    sfnt_out: &mut Vec<PathBuf>,
    woff_out: &mut Vec<PathBuf>,
) {
    if depth > MAX_SYSTEM_FONT_DIR_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            collect_system_font_files(&path, depth + 1, sfnt_out, woff_out);
        } else if meta.is_file() {
            match font_ext_kind(&path) {
                Some(FontExtKind::Sfnt) => sfnt_out.push(path),
                Some(FontExtKind::Woff) => woff_out.push(path),
                None => {}
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FontExtKind {
    Sfnt,
    Woff,
}

fn font_ext_kind(path: &Path) -> Option<FontExtKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "ttf" | "otf" | "ttc" | "otc" => Some(FontExtKind::Sfnt),
        "woff" | "woff2" => Some(FontExtKind::Woff),
        _ => None,
    }
}

fn is_supported_font_ext(path: &Path) -> bool {
    font_ext_kind(path).is_some()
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

fn extract_sfnt_font_name(bytes: &[u8], face_index: u32) -> Option<String> {
    let face_offset = resolve_sfnt_face_offset(bytes, face_index)?;
    let num_tables = read_u16_be(bytes, face_offset.checked_add(4)?)? as usize;
    let records_start = face_offset.checked_add(12)?;

    let mut name_table: Option<(usize, usize)> = None;
    for i in 0..num_tables {
        let rec = records_start.checked_add(i.checked_mul(16)?)?;
        let tag = bytes.get(rec..rec.checked_add(4)?)?;
        if tag == b"name" {
            let off = read_u32_be(bytes, rec + 8)? as usize;
            let len = read_u32_be(bytes, rec + 12)? as usize;
            name_table = Some((off, len));
            break;
        }
    }

    let (table_off, table_len) = name_table?;
    let table_end = table_off.checked_add(table_len)?;
    let table = bytes.get(table_off..table_end)?;

    let count = read_u16_be(table, 2)? as usize;
    let string_offset = read_u16_be(table, 4)? as usize;
    let str_storage = table.get(string_offset..)?;

    let mut best_rank: i32 = -1;
    let mut best_name: Option<String> = None;

    for i in 0..count {
        let rec = 6usize.checked_add(i.checked_mul(12)?)?;
        if rec + 12 > table.len() {
            break;
        }
        let platform_id = read_u16_be(table, rec)?;
        let encoding_id = read_u16_be(table, rec + 2)?;
        let language_id = read_u16_be(table, rec + 4)?;
        let name_id = read_u16_be(table, rec + 6)?;
        let length = read_u16_be(table, rec + 8)? as usize;
        let offset = read_u16_be(table, rec + 10)? as usize;

        // Prefer Full Font Name (4), Typographic Family (16), then Family Name (1).
        let id_score = match name_id {
            4 => 300,
            16 => 200,
            1 => 100,
            _ => continue,
        };
        let lang_score = match (platform_id, language_id) {
            (3, 0x0409) | (0, _) => 40,
            (1, 0) => 30,
            (_, 0) => 20,
            _ => 10,
        };

        let Some(raw) = str_storage.get(offset..offset.saturating_add(length)) else {
            continue;
        };
        let decoded = match platform_id {
            0 | 3 => decode_utf16_be_lossy(raw),
            1 if encoding_id == 0 => Some(raw.iter().map(|&b| b as char).collect()),
            _ => None,
        };
        if let Some(s) = decoded {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                continue;
            }
            let score = id_score + lang_score;
            if score > best_rank {
                best_rank = score;
                best_name = Some(trimmed.to_string());
            }
        }
    }

    best_name
}

fn resolve_sfnt_face_offset(bytes: &[u8], face_index: u32) -> Option<usize> {
    let tag = bytes.get(0..4)?;
    if tag == b"ttcf" {
        let num_fonts = read_u32_be(bytes, 8)?;
        if face_index >= num_fonts {
            return None;
        }
        let entry_off = 12usize.checked_add((face_index as usize).checked_mul(4)?)?;
        return Some(read_u32_be(bytes, entry_off)? as usize);
    }
    if face_index == 0 && matches!(tag, b"\x00\x01\x00\x00" | b"OTTO" | b"true" | b"typ1") {
        return Some(0);
    }
    None
}

fn read_u16_be(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice: [u8; 2] = bytes.get(offset..offset.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_be_bytes(slice))
}

fn read_u32_be(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice: [u8; 4] = bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(slice))
}

fn decode_utf16_be_lossy(raw: &[u8]) -> Option<String> {
    if raw.len() < 2 || !raw.len().is_multiple_of(2) {
        return None;
    }
    let units = raw
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_be_bytes);
    Some(
        char::decode_utf16(units)
            .map(|r| r.unwrap_or('\u{FFFD}'))
            .collect(),
    )
}

# Third-Party Notices

`nochrome` itself is dual-licensed under **MIT OR Apache-2.0** (`LICENSE-MIT`, `LICENSE-APACHE`).
Compiled binaries link third-party Rust crates and embed static assets listed below.
Under MPL-2.0 Section 1.7 and 3.3, combining unmodified MPL-2.0 files with separately licensed files
forms a "Larger Work" while preserving `MIT OR Apache-2.0` licensing on `nochrome` source files.

---

## 1. Non-Cargo Embedded Assets

These assets are embedded via `include_str!` / `include_bytes!` inside upstream dependencies and are tracked outside `Cargo.lock`:

| Asset | Upstream Crate | License | Attribution & Source |
|---|---|---|---|
| `assets/default.css` | `blitz-dom 0.3.0-beta.6` | `MPL-2.0` | User-Agent stylesheet derived from Gecko/Firefox (`https://github.com/DioxusLabs/blitz`) |
| `assets/moz-bullet-font.otf` (`Mozilla_Bullet.bf`) | `blitz-dom 0.3.0-beta.6` | `SIL OFL 1.1` | Copyright Mozilla & Mats Palmgren — Firefox `layout/style/res/Mozilla_Bullet.bf` (`https://searchfox.org/firefox-main/source/layout/style/res/Mozilla_Bullet.bf`) |
| `icc/*.icc` (`sRGB-v2-magic.icc`, `sRGB-v4.icc`, `sGrey-v2-magic.icc`, `sGrey-v4.icc`) | `krilla 0.8.2` | `CC0-1.0` | Compact-ICC-Profiles (`https://github.com/saucecontrol/Compact-ICC-Profiles`) |

---

## 2. Scoped `MPL-2.0` Components (MPL-2.0 Section 3.2(a) Source Notice)

The following unmodified Mozilla Public License 2.0 (`MPL-2.0`, https://www.mozilla.org/en-US/MPL/2.0/) crates are statically linked for CSS parsing, selector matching, and cascade evaluation:

| Crate | Version | License | Source Location |
|---|---|---|---|
| `app_units` | `0.7.8` | `MPL-2.0` | https://github.com/servo/app_units (`https://crates.io/crates/app_units/0.7.8`) |
| `cssparser` | `0.38.0` | `MPL-2.0` | https://github.com/servo/rust-cssparser (`https://crates.io/crates/cssparser/0.38.0`) |
| `cssparser-macros` | `0.7.1` | `MPL-2.0` | https://github.com/servo/rust-cssparser (`https://crates.io/crates/cssparser-macros/0.7.1`) |
| `dtoa-short` | `0.3.5` | `MPL-2.0` | https://github.com/upsuper/dtoa-short (`https://crates.io/crates/dtoa-short/0.3.5`) |
| `selectors` | `0.43.0` | `MPL-2.0` | https://github.com/servo/stylo (`https://crates.io/crates/selectors/0.43.0`) |
| `stylo` | `0.24.0` | `MPL-2.0` | https://github.com/servo/stylo (`https://crates.io/crates/stylo/0.24.0`) |
| `stylo_atoms` | `0.24.0` | `MPL-2.0` | https://github.com/servo/stylo (`https://crates.io/crates/stylo_atoms/0.24.0`) |
| `stylo_derive` | `0.24.0` | `MPL-2.0` | https://github.com/servo/stylo (`https://crates.io/crates/stylo_derive/0.24.0`) |
| `stylo_dom` | `0.24.0` | `MPL-2.0` | https://github.com/servo/stylo (`https://crates.io/crates/stylo_dom/0.24.0`) |
| `stylo_static_prefs` | `0.24.0` | `MPL-2.0` | https://github.com/servo/stylo (`https://crates.io/crates/stylo_static_prefs/0.24.0`) |
| `stylo_traits` | `0.24.0` | `MPL-2.0` | https://github.com/servo/stylo (`https://crates.io/crates/stylo_traits/0.24.0`) |
| `to_shmem` | `0.8.0` | `MPL-2.0` | https://github.com/servo/stylo (`https://crates.io/crates/to_shmem/0.8.0`) |
| `to_shmem_derive` | `0.3.0` | `MPL-2.0` | https://github.com/servo/stylo (`https://crates.io/crates/to_shmem_derive/0.3.0`) |
| `uluru` | `3.1.0` | `MPL-2.0` | https://github.com/servo/uluru (`https://crates.io/crates/uluru/3.1.0`) |

---

## 3. Permissive Third-Party Crates (299 packages)

All remaining dependencies are permissively licensed (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `CC0-1.0`, `CDLA-Permissive-2.0`, `Unicode-3.0`, `Unlicense`, `Zlib`); **0** `GPL`, `AGPL`, or `LGPL`-only dependencies and **0** `yeslogic-fontconfig-sys` dependencies are present.

| Crate | Version | License |
|---|---|---|
| `adler2` | `2.0.1` | `0BSD OR MIT OR Apache-2.0` |
| `alloc-no-stdlib` | `3.0.0` | `BSD-3-Clause` |
| `allocator-api2` | `0.2.22` | `MIT OR Apache-2.0` |
| `anstream` | `1.0.1` | `MIT OR Apache-2.0` |
| `anstyle` | `1.0.15` | `MIT OR Apache-2.0` |
| `anstyle-parse` | `1.0.1` | `MIT OR Apache-2.0` |
| `anstyle-query` | `1.1.6` | `MIT OR Apache-2.0` |
| `anstyle-wincon` | `3.0.12` | `MIT OR Apache-2.0` |
| `arrayref` | `0.3.9` | `BSD-2-Clause` |
| `arrayvec` | `0.7.9` | `MIT OR Apache-2.0` |
| `atomic_refcell` | `0.1.14` | `Apache-2.0 OR MIT` |
| `autocfg` | `1.5.1` | `Apache-2.0 OR MIT` |
| `base64` | `0.22.1` | `MIT OR Apache-2.0` |
| `base64` | `0.23.1` | `MIT OR Apache-2.0` |
| `bitflags` | `2.13.2` | `MIT OR Apache-2.0` |
| `blitz-dom` | `0.3.0-beta.6` | `MIT OR Apache-2.0` |
| `blitz-html` | `0.3.0-beta.6` | `MIT OR Apache-2.0` |
| `blitz-traits` | `0.3.0-beta.6` | `MIT OR Apache-2.0` |
| `borsh` | `1.8.1` | `MIT OR Apache-2.0` |
| `brotli-decompressor` | `6.4.1` | `BSD-3-Clause/MIT` |
| `bumpalo` | `3.20.4` | `MIT OR Apache-2.0` |
| `bytemuck` | `1.25.2` | `Zlib OR Apache-2.0 OR MIT` |
| `bytemuck_derive` | `1.12.1` | `Zlib OR Apache-2.0 OR MIT` |
| `byteorder` | `1.5.1` | `Unlicense OR MIT` |
| `byteorder-lite` | `0.1.0` | `Unlicense OR MIT` |
| `bytes` | `1.12.2` | `MIT` |
| `cc` | `1.12.0` | `MIT OR Apache-2.0` |
| `cfg-if` | `1.0.5` | `MIT OR Apache-2.0` |
| `cfg_aliases` | `0.2.2` | `MIT` |
| `clap` | `4.6.10` | `MIT OR Apache-2.0` |
| `clap_builder` | `4.6.10` | `MIT OR Apache-2.0` |
| `clap_derive` | `4.6.9` | `MIT OR Apache-2.0` |
| `clap_lex` | `1.1.2` | `MIT OR Apache-2.0` |
| `color` | `0.3.3` | `Apache-2.0 OR MIT` |
| `color_quant` | `1.1.0` | `MIT` |
| `colorchoice` | `1.0.6` | `MIT OR Apache-2.0` |
| `core_detect` | `1.0.0` | `MIT/Apache-2.0` |
| `core_maths` | `0.1.1` | `MIT` |
| `crc32fast` | `1.5.6` | `MIT OR Apache-2.0` |
| `crossbeam-deque` | `0.8.8` | `MIT OR Apache-2.0` |
| `crossbeam-epoch` | `0.9.21` | `MIT OR Apache-2.0` |
| `crossbeam-utils` | `0.8.23` | `MIT OR Apache-2.0` |
| `cursor-icon` | `1.2.0` | `MIT OR Apache-2.0 OR Zlib` |
| `darling` | `0.20.11` | `MIT` |
| `darling_core` | `0.20.11` | `MIT` |
| `darling_macro` | `0.20.11` | `MIT` |
| `data-url` | `0.3.2` | `MIT OR Apache-2.0` |
| `debug_timer` | `0.1.3` | `MIT OR Apache-2.0` |
| `derive_more` | `2.1.1` | `MIT` |
| `derive_more-impl` | `2.1.1` | `MIT` |
| `displaydoc` | `0.2.7` | `MIT OR Apache-2.0` |
| `dtoa` | `1.0.11` | `MIT OR Apache-2.0` |
| `either` | `1.19.0` | `MIT OR Apache-2.0` |
| `encoding_rs` | `0.8.44` | `(Apache-2.0 OR MIT) AND BSD-3-Clause` |
| `equivalent` | `1.0.3` | `Apache-2.0 OR MIT` |
| `errno` | `0.3.15` | `MIT OR Apache-2.0` |
| `euclid` | `0.22.14` | `MIT OR Apache-2.0` |
| `fastrand` | `2.5.0` | `Apache-2.0 OR MIT` |
| `fdeflate` | `0.3.7` | `MIT OR Apache-2.0` |
| `find-msvc-tools` | `0.1.16` | `MIT OR Apache-2.0` |
| `flate2` | `1.1.11` | `MIT OR Apache-2.0` |
| `float-cmp` | `0.9.0` | `MIT` |
| `fnv` | `1.0.7` | `Apache-2.0 / MIT` |
| `foldhash` | `0.2.0` | `Zlib` |
| `font-types` | `0.11.3` | `MIT OR Apache-2.0` |
| `font-types` | `0.12.7` | `MIT OR Apache-2.0` |
| `fontconfig-parser` | `0.5.8` | `MIT` |
| `fontdb` | `0.23.0` | `MIT` |
| `fontique` | `0.13.0` | `Apache-2.0 OR MIT` |
| `form_urlencoded` | `1.2.3` | `MIT OR Apache-2.0` |
| `futures-core` | `0.3.34` | `MIT OR Apache-2.0` |
| `futures-task` | `0.3.34` | `MIT OR Apache-2.0` |
| `futures-util` | `0.3.34` | `MIT OR Apache-2.0` |
| `getrandom` | `0.2.17` | `MIT OR Apache-2.0` |
| `getrandom` | `0.4.3` | `MIT OR Apache-2.0` |
| `gif` | `0.14.2` | `MIT OR Apache-2.0` |
| `harfrust` | `0.15.0` | `MIT` |
| `hashbrown` | `0.17.2` | `MIT OR Apache-2.0` |
| `heck` | `0.5.0` | `MIT OR Apache-2.0` |
| `hermit-abi` | `0.5.3` | `MIT OR Apache-2.0` |
| `html-escape` | `0.2.15` | `MIT` |
| `html5ever` | `0.40.1` | `MIT OR Apache-2.0` |
| `http` | `1.6.0` | `MIT OR Apache-2.0` |
| `httparse` | `1.10.1` | `MIT OR Apache-2.0` |
| `icu_casemap` | `2.3.0` | `Unicode-3.0` |
| `icu_casemap_data` | `2.3.0` | `Unicode-3.0` |
| `icu_collections` | `2.3.0` | `Unicode-3.0` |
| `icu_locale_core` | `2.4.0` | `Unicode-3.0` |
| `icu_locale_fallback` | `2.3.0` | `Unicode-3.0` |
| `icu_locale_fallback_data` | `2.3.0` | `Unicode-3.0` |
| `icu_normalizer` | `2.3.0` | `Unicode-3.0` |
| `icu_normalizer_data` | `2.3.0` | `Unicode-3.0` |
| `icu_properties` | `2.3.0` | `Unicode-3.0` |
| `icu_properties_data` | `2.3.0` | `Unicode-3.0` |
| `icu_provider` | `2.4.0` | `Unicode-3.0` |
| `icu_segmenter` | `2.3.0` | `Unicode-3.0` |
| `icu_segmenter_data` | `2.3.0` | `Unicode-3.0` |
| `ident_case` | `1.0.1` | `MIT/Apache-2.0` |
| `idna` | `1.1.0` | `MIT OR Apache-2.0` |
| `idna_adapter` | `1.2.2` | `Apache-2.0 OR MIT` |
| `image` | `0.25.10` | `MIT OR Apache-2.0` |
| `image-webp` | `0.2.5` | `MIT OR Apache-2.0` |
| `imagesize` | `0.14.0` | `MIT` |
| `indexmap` | `2.14.2` | `Apache-2.0 OR MIT` |
| `is_terminal_polyfill` | `1.70.2` | `MIT OR Apache-2.0` |
| `itertools` | `0.14.0` | `MIT OR Apache-2.0` |
| `itoa` | `1.0.19` | `MIT OR Apache-2.0` |
| `js-sys` | `0.3.107` | `MIT OR Apache-2.0` |
| `keyboard-types` | `0.8.3` | `MIT OR Apache-2.0` |
| `krilla` | `0.8.2` | `MIT OR Apache-2.0` |
| `krilla-svg` | `0.8.1` | `MIT OR Apache-2.0` |
| `kurbo` | `0.13.1` | `Apache-2.0 OR MIT` |
| `libc` | `0.2.191` | `MIT OR Apache-2.0` |
| `libm` | `0.2.16` | `MIT` |
| `linebender_resource_handle` | `0.1.1` | `Apache-2.0 OR MIT` |
| `linux-raw-sys` | `0.12.1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` |
| `litemap` | `0.8.3` | `Unicode-3.0` |
| `lock_api` | `0.4.14` | `MIT OR Apache-2.0` |
| `log` | `0.4.35` | `MIT OR Apache-2.0` |
| `malloc_size_of_derive` | `0.1.3` | `MIT OR Apache-2.0` |
| `markup5ever` | `0.40.0` | `MIT OR Apache-2.0` |
| `memchr` | `2.8.3` | `Unlicense OR MIT` |
| `memmap2` | `0.9.12` | `MIT OR Apache-2.0` |
| `mime` | `0.3.18` | `MIT OR Apache-2.0` |
| `miniz_oxide` | `0.8.9` | `MIT OR Zlib OR Apache-2.0` |
| `miniz_oxide` | `0.9.1` | `MIT OR Zlib OR Apache-2.0` |
| `moxcms` | `0.8.1` | `BSD-3-Clause OR Apache-2.0` |
| `multiversion_no_op` | `1.0.0` | `Apache-2.0 OR MIT` |
| `new_debug_unreachable` | `1.0.6` | `MIT` |
| `num-derive` | `0.4.2` | `MIT OR Apache-2.0` |
| `num-integer` | `0.1.47` | `MIT OR Apache-2.0` |
| `num-traits` | `0.2.19` | `MIT OR Apache-2.0` |
| `num_cpus` | `1.17.0` | `MIT OR Apache-2.0` |
| `objc2` | `0.6.5` | `MIT` |
| `objc2-encode` | `4.1.0` | `MIT` |
| `once_cell` | `1.21.4` | `MIT OR Apache-2.0` |
| `once_cell_polyfill` | `1.70.2` | `MIT OR Apache-2.0` |
| `parking_lot` | `0.12.5` | `MIT OR Apache-2.0` |
| `parking_lot_core` | `0.9.12` | `MIT OR Apache-2.0` |
| `parlance` | `0.1.1` | `Apache-2.0 OR MIT` |
| `parley` | `0.13.0` | `Apache-2.0 OR MIT` |
| `parley_data` | `0.13.0` | `Apache-2.0 OR MIT` |
| `parley_emoji` | `0.13.0` | `MIT` |
| `parley_engine` | `0.13.0` | `Apache-2.0 OR MIT` |
| `pdf-writer` | `0.15.0` | `MIT OR Apache-2.0` |
| `percent-encoding` | `2.3.2` | `MIT OR Apache-2.0` |
| `phf` | `0.14.0` | `MIT` |
| `phf_codegen` | `0.14.0` | `MIT` |
| `phf_generator` | `0.14.0` | `MIT` |
| `phf_macros` | `0.14.0` | `MIT` |
| `phf_shared` | `0.14.0` | `MIT` |
| `pico-args` | `0.5.0` | `MIT` |
| `pin-project-lite` | `0.2.19` | `Apache-2.0 OR MIT` |
| `png` | `0.18.1` | `MIT OR Apache-2.0` |
| `polycool` | `0.4.0` | `MIT OR Apache-2.0` |
| `potential_utf` | `0.1.6` | `Unicode-3.0` |
| `precomputed-hash` | `0.1.1` | `MIT` |
| `proc-macro2` | `1.0.107` | `MIT OR Apache-2.0` |
| `pxfm` | `0.1.30` | `BSD-3-Clause OR Apache-2.0` |
| `quick-error` | `2.0.1` | `MIT/Apache-2.0` |
| `quote` | `1.0.47` | `MIT OR Apache-2.0` |
| `r-efi` | `6.0.0` | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` |
| `rand` | `0.8.8` | `MIT OR Apache-2.0` |
| `rand_core` | `0.6.4` | `MIT OR Apache-2.0` |
| `rayon` | `1.12.0` | `MIT OR Apache-2.0` |
| `rayon-core` | `1.13.0` | `MIT OR Apache-2.0` |
| `read-fonts` | `0.39.2` | `MIT OR Apache-2.0` |
| `read-fonts` | `0.46.0` | `MIT OR Apache-2.0` |
| `redox_syscall` | `0.5.18` | `MIT` |
| `resvg` | `0.47.0` | `Apache-2.0 OR MIT` |
| `rgb` | `0.8.53` | `MIT` |
| `ring` | `0.17.14` | `Apache-2.0 AND ISC` |
| `roxmltree` | `0.20.0` | `MIT OR Apache-2.0` |
| `roxmltree` | `0.21.2` | `MIT OR Apache-2.0` |
| `rustc-hash` | `2.1.3` | `Apache-2.0 OR MIT` |
| `rustc_version` | `0.4.1` | `MIT OR Apache-2.0` |
| `rustix` | `1.1.6` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` |
| `rustls` | `0.23.47` | `Apache-2.0 OR ISC OR MIT` |
| `rustls-pki-types` | `1.16.0` | `MIT OR Apache-2.0` |
| `rustls-webpki` | `0.103.17` | `ISC` |
| `rustversion` | `1.0.23` | `MIT OR Apache-2.0` |
| `rustybuzz` | `0.20.1` | `MIT` |
| `ryu` | `1.0.23` | `Apache-2.0 OR BSL-1.0` |
| `same-file` | `1.0.6` | `Unlicense/MIT` |
| `scopeguard` | `1.2.0` | `MIT OR Apache-2.0` |
| `semver` | `1.0.28` | `MIT OR Apache-2.0` |
| `serde` | `1.0.229` | `MIT OR Apache-2.0` |
| `serde_core` | `1.0.229` | `MIT OR Apache-2.0` |
| `serde_derive` | `1.0.229` | `MIT OR Apache-2.0` |
| `serde_json` | `1.0.154` | `MIT OR Apache-2.0` |
| `serde_spanned` | `1.1.3` | `MIT OR Apache-2.0` |
| `servo_arc` | `0.6.0` | `MIT OR Apache-2.0` |
| `shlex` | `2.0.1` | `MIT OR Apache-2.0` |
| `simd-adler32` | `0.3.10` | `MIT` |
| `simdutf8` | `0.1.5` | `MIT OR Apache-2.0` |
| `simplecss` | `0.2.2` | `Apache-2.0 OR MIT` |
| `siphasher` | `1.0.4` | `MIT OR Apache-2.0` |
| `skrifa` | `0.42.1` | `MIT OR Apache-2.0` |
| `skrifa` | `0.49.0` | `MIT OR Apache-2.0` |
| `slab` | `0.4.12` | `MIT` |
| `slotmap` | `1.1.1` | `Zlib` |
| `smallbitvec` | `2.6.1` | `MIT OR Apache-2.0` |
| `smallvec` | `1.16.6` | `MIT OR Apache-2.0` |
| `smol_str` | `0.3.7` | `MIT OR Apache-2.0` |
| `stable_deref_trait` | `1.2.1` | `MIT OR Apache-2.0` |
| `static_assertions` | `1.1.0` | `MIT OR Apache-2.0` |
| `strict-num` | `0.1.1` | `MIT` |
| `string_cache` | `0.11.0` | `MIT OR Apache-2.0` |
| `string_cache_codegen` | `0.11.2` | `MIT OR Apache-2.0` |
| `strsim` | `0.11.1` | `MIT` |
| `strum` | `0.28.0` | `MIT` |
| `strum_macros` | `0.28.0` | `MIT` |
| `stylo_malloc_size_of` | `0.24.0` | `MIT OR Apache-2.0` |
| `stylo_taffy` | `0.3.0-beta.6` | `MIT OR Apache-2.0 OR MPL-2.0` |
| `subsetter` | `0.2.6` | `MIT OR Apache-2.0` |
| `subtle` | `2.6.1` | `BSD-3-Clause` |
| `svgtypes` | `0.16.2` | `Apache-2.0 OR MIT` |
| `syn` | `2.0.119` | `MIT OR Apache-2.0` |
| `syn` | `3.0.10` | `MIT OR Apache-2.0` |
| `synstructure` | `0.13.2` | `MIT` |
| `synstructure` | `0.14.0` | `MIT` |
| `taffy` | `0.16.1` | `MIT` |
| `tempfile` | `3.27.0` | `MIT OR Apache-2.0` |
| `tendril` | `0.5.1` | `MIT OR Apache-2.0` |
| `thin-vec` | `0.2.21` | `MIT OR Apache-2.0` |
| `thiserror` | `2.0.21` | `MIT OR Apache-2.0` |
| `thiserror-impl` | `2.0.21` | `MIT OR Apache-2.0` |
| `thread_local` | `1.1.10` | `MIT OR Apache-2.0` |
| `tiny-skia` | `0.12.0` | `BSD-3-Clause` |
| `tiny-skia-path` | `0.12.0` | `BSD-3-Clause` |
| `tinystr` | `0.8.5` | `Unicode-3.0` |
| `tinyvec` | `1.13.3` | `Zlib OR Apache-2.0 OR MIT` |
| `toml` | `1.2.3+spec-1.1.0` | `MIT OR Apache-2.0` |
| `toml_datetime` | `1.1.3+spec-1.1.0` | `MIT OR Apache-2.0` |
| `toml_parser` | `1.1.7+spec-1.1.0` | `MIT OR Apache-2.0` |
| `toml_writer` | `1.2.0+spec-1.1.0` | `MIT OR Apache-2.0` |
| `ttf-parser` | `0.25.1` | `MIT OR Apache-2.0` |
| `unicode-bidi` | `0.3.18` | `MIT OR Apache-2.0` |
| `unicode-bidi-mirroring` | `0.4.0` | `MIT/Apache-2.0` |
| `unicode-ccc` | `0.4.0` | `MIT/Apache-2.0` |
| `unicode-ident` | `1.0.27` | `(MIT OR Apache-2.0) AND Unicode-3.0` |
| `unicode-properties` | `0.1.5` | `(MIT OR Apache-2.0) AND Unicode-3.0` |
| `unicode-script` | `0.5.9` | `MIT OR Apache-2.0` |
| `unicode-vo` | `0.1.0` | `MIT/Apache-2.0` |
| `untrusted` | `0.9.0` | `ISC` |
| `ureq` | `3.5.2` | `MIT OR Apache-2.0` |
| `ureq-proto` | `0.7.1` | `MIT OR Apache-2.0` |
| `url` | `2.5.9` | `MIT OR Apache-2.0` |
| `usvg` | `0.47.0` | `Apache-2.0 OR MIT` |
| `utf8-zero` | `0.8.1` | `MIT OR Apache-2.0` |
| `utf8_iter` | `1.1.0` | `Apache-2.0 OR MIT` |
| `utf8parse` | `0.2.2` | `Apache-2.0 OR MIT` |
| `utf_types` | `1.0.0` | `Apache-2.0 OR MIT` |
| `version_check` | `0.9.5` | `MIT/Apache-2.0` |
| `void` | `1.0.2` | `MIT` |
| `walkdir` | `2.5.1` | `Unlicense/MIT` |
| `wasi` | `0.11.1+wasi-snapshot-preview1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` |
| `wasm-bindgen` | `0.2.130` | `MIT OR Apache-2.0` |
| `wasm-bindgen-macro` | `0.2.130` | `MIT OR Apache-2.0` |
| `wasm-bindgen-macro-support` | `0.2.130` | `MIT OR Apache-2.0` |
| `wasm-bindgen-shared` | `0.2.130` | `MIT OR Apache-2.0` |
| `web-time` | `1.1.0` | `MIT OR Apache-2.0` |
| `web_atoms` | `0.3.0` | `MIT OR Apache-2.0` |
| `webpki-roots` | `1.0.12` | `CDLA-Permissive-2.0` |
| `weezl` | `0.1.12` | `MIT OR Apache-2.0` |
| `winapi-util` | `0.1.11` | `Unlicense OR MIT` |
| `windows-link` | `0.101.0` | `MIT OR Apache-2.0` |
| `windows-link` | `0.2.1` | `MIT OR Apache-2.0` |
| `windows-sys` | `0.101.0` | `MIT OR Apache-2.0` |
| `windows-sys` | `0.52.0` | `MIT OR Apache-2.0` |
| `windows-sys` | `0.61.2` | `MIT OR Apache-2.0` |
| `windows-targets` | `0.52.6` | `MIT OR Apache-2.0` |
| `windows_aarch64_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` |
| `windows_aarch64_msvc` | `0.52.6` | `MIT OR Apache-2.0` |
| `windows_i686_gnu` | `0.52.6` | `MIT OR Apache-2.0` |
| `windows_i686_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` |
| `windows_i686_msvc` | `0.52.6` | `MIT OR Apache-2.0` |
| `windows_x86_64_gnu` | `0.52.6` | `MIT OR Apache-2.0` |
| `windows_x86_64_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` |
| `windows_x86_64_msvc` | `0.52.6` | `MIT OR Apache-2.0` |
| `winnow` | `1.0.5` | `MIT` |
| `write-fonts` | `0.48.1` | `MIT OR Apache-2.0` |
| `writeable` | `0.6.4` | `Unicode-3.0` |
| `wuff` | `0.2.10` | `MIT` |
| `xml5ever` | `0.40.0` | `MIT OR Apache-2.0` |
| `xmlwriter` | `0.1.0` | `MIT` |
| `xmp-writer` | `0.3.3` | `MIT OR Apache-2.0` |
| `yoke` | `0.8.4` | `Unicode-3.0` |
| `yoke-derive` | `0.8.4` | `Unicode-3.0` |
| `zerofrom` | `0.1.8` | `Unicode-3.0` |
| `zerofrom-derive` | `0.1.8` | `Unicode-3.0` |
| `zeroize` | `1.9.2` | `Apache-2.0 OR MIT` |
| `zerotrie` | `0.2.5` | `Unicode-3.0` |
| `zerovec` | `0.11.9` | `Unicode-3.0` |
| `zerovec-derive` | `0.11.7` | `Unicode-3.0` |
| `zlib-rs` | `0.6.9` | `Zlib` |
| `zmij` | `1.0.23` | `MIT` |
| `zune-core` | `0.5.4` | `MIT OR Apache-2.0 OR Zlib` |
| `zune-jpeg` | `0.5.15` | `MIT OR Apache-2.0 OR Zlib` |

---

## 4. Docker Image Font Layer (`nochrome:kr`)

The `nochrome:kr` container image bundles unmodified upstream font releases under `/usr/share/fonts/nochrome/` alongside their verbatim `SIL OFL 1.1` license texts under `/licenses/fonts/`:

| Font Family | Release Version | License | Reserved Font Name (RFN) | Attribution & Source |
|---|---|---|---|---|
| `Pretendard` | `v1.3.9` | `SIL OFL 1.1` | `Pretendard` | Copyright (c) 2021, Kil Hyung-jin (`https://github.com/orioncactus/pretendard/releases/tag/v1.3.9`) |
| `JetBrains Mono` | `v2.304` | `SIL OFL 1.1` | None declared | Copyright 2020 The JetBrains Mono Project Authors (`https://github.com/JetBrains/JetBrainsMono/releases/tag/v2.304`) |

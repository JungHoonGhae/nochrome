# Verification Harness (Chrome/Playwright Pixel-Diff) & Public Benchmark Design

- **Ticket**: `JungHoonGhae/nochrome#3` (`wayfinder:research`)
- **Date**: 2026-12-03
- **Status**: Research Complete — Ready for Review & Implementation Slicing
- **License Policy**: All runtime and repository crates must remain compatible with `MIT OR Apache-2.0`; any copyleft (`GPL`, `AGPL`, `LGPL`) or weak-copyleft (`MPL-2.0`) tooling is explicitly flagged and isolated from runtime dependencies.

---

## Executive Summary

1. **Local Mac Studio Readiness**: This machine (Apple M4 Max, 16-core, 64 GiB RAM, macOS 26.5.2) already has **`rustc 1.94.1`**, **`node v22.22.1`**, **`playwright 1.58.2`** with cached **`chromium_headless_shell-1208`** (`Chromium 145.0.7632.6`, 187 MB), **Poppler `26.03.0`** (`pdftoppm`, `pdftotext`, `pdfinfo`), **`ImageMagick 7.1.2-30`**, and a running **Docker `29.9.3`** daemon (`linux/aarch64`). Headless Chrome `page.pdf()` works immediately with zero extra browser downloads.
2. **Recommended PDF → PNG Rasterizer (Two-Tier Strategy)**:
   - **Primary inner-loop & CI rasterizer**: **`hayro` `0.9.0`** (`Apache-2.0 OR MIT`, pure Rust, `vello_cpu` software rasterizer, 61 embedded PDF CMaps, 1,600+ PDF regression suite) embedded inside a workspace `xtask` crate (`cargo xtask verify`). Both the Playwright golden PDF and `nochrome`'s candidate PDF are rasterized through the same pure-Rust engine, eliminating macOS-vs-Linux FreeType drift and keeping zero C/GPL dependencies in `cargo test`.
   - **Secondary independent cross-viewer gate**: **`pdftoppm` (Poppler)** locally / in release CI (or **`pypdfium2` / PDFium** in Docker) to prevent *same-ecosystem blind spots* (especially important if `nochrome` adopts `krilla`, which shares the same author/ecosystem as `hayro`).
3. **Core Test Corpus**: 7 self-contained, zero-PII fixtures covering real-world production HTML→PDF pain points (Tailwind invoice, Korean/CJK business report, multi-page repeating-`<thead>` table, Grid+Flex CV, `@page` paged media, visual styling stress test, and layout edge cases) with a strict **static TTF font-pinning policy** (`Inter`, `Noto Sans KR`, `JetBrains Mono` — all SIL OFL 1.1) to eliminate false font-fallback diffs.
4. **AI Agent Convergence Interface**: Single-command `cargo xtask verify [--fixture <id>] [--format json]` emitting a machine-readable JSON report containing page count checks, per-page MSSIM + AA-tolerant pixel diff %, bounding box of the worst diff cluster, visual side-by-side & heatmap PNG paths, and UTF-8/CJK text-layer integrity assertions.
5. **Fair Public Benchmark Protocol**: Reproducible `benchmarks/` suite measuring Cold Start, Warm Latency (p50/p95 across 1/5/20-page workloads), cgroup v2 `memory.peak` (full process tree!), stripped binary size, and Docker image sizes (both official Playwright and a fair minimal Chromium-only Dockerfile) against Playwright/Chromium and WeasyPrint.

---

## 1. Local Verification Toolchain Audit (Mac Studio Measurements)

### 1.1 Host Environment

| Property | Observed Value |
| --- | --- |
| Machine / Arch | Apple M4 Max (`arm64`, 16 CPU cores, 64 GiB RAM) |
| OS / Kernel | macOS 26.5.2 (Build `25F84`), Darwin `25.5.0` |
| Rust Toolchain | `rustc 1.94.1` (`e408947bf`), `cargo 1.94.1` |

### 1.2 Installed vs. Missing Tools

| Tool / Runtime | Status | Version / Path | Notes for Harness & Benchmarks |
| --- | --- | --- | --- |
| `rustc` / `cargo` | **FOUND** | `1.94.1` (`~/.cargo/bin/`) | Meets `hayro` 0.9.0 MSRV (`1.92`). |
| `node` / `pnpm` / `bun` | **FOUND** | Node `v22.22.1`, pnpm `10.34.9`, bun `1.3.11` | Runs Playwright baseline generator cleanly. |
| `playwright` (`@playwright/test`) | **FOUND** | `1.58.2` (`~/.local/share/mise/.../node_modules/@playwright/test`) | Global mise-managed install. |
| Playwright Chromium Cache | **FOUND** | `chromium_headless_shell-1208` (`145.0.7632.6`, **187 MB**); `chromium-1255` (377 MB); `chromium_headless_shell-1255` (206 MB) | Playwright 1.58.2 maps `headless: true` to `chromium_headless_shell-1208`. Note `chromium-1208` (headed) is *not* present, so always pass `headless: true`! |
| System Google Chrome | **FOUND** | `158.0.8127.89` (`/Applications/Google Chrome.app`) | Do not use for pinned baselines (auto-updates). |
| `pdftoppm` / `pdftotext` / `pdfinfo` | **FOUND** | Poppler `26.03.0` (`/opt/homebrew/bin/`) | Ready for secondary rasterizer & text check. |
| `magick` / `compare` | **FOUND** | ImageMagick `7.1.2-30 Q16-HDRI` (`/opt/homebrew/bin/`) | Useful for ad-hoc visual inspection. |
| `docker` | **FOUND (Running)** | `29.9.3`, Server `linux/aarch64` | Ready for Linux-parity baselines, cgroup memory measurement, and Docker size benchmarks. |
| `python3` / `uv` | **FOUND** | Python `3.15.2` (Pillow `13.0.0`, `numpy`), `uv 0.11.18` | `pypdfium2`, `skimage`, `weasyprint`, `playwright-python` are **not** installed locally. |
| `mutool` (MuPDF) | **MISSING** | — | Not needed (AGPL-3.0). |
| `gs` (Ghostscript) | **MISSING** | — | Not needed (AGPL-3.0). |
| `weasyprint` | **MISSING** | — | Run inside pinned Docker container for fair cross-platform benchmarks. |
| `hyperfine` | **MISSING** | — | Optional (`brew install hyperfine`), or embed timing directly in `xtask bench` / benchmark runner. |
| System Korean Fonts | **FOUND** | `Apple SD Gothic Neo`, `Nanum Gothic`, `Nanum Myeongjo` | **Do not rely on host system fonts** in fixtures (macOS ≠ Linux); pin local static TTFs instead (§3.2). |

### 1.3 Non-Destructive Smoke Test Results (`/tmp`)

A sample A4 HTML document containing Korean text (`nochrome 검증 스모크 테스트`, `₩1,250,000`), CSS Grid, pill badge (`border-radius: 9999px`), `@page { size: A4; margin: 15mm; }`, and an inline `<svg>` was rendered via Playwright `1.58.2` (`Chromium 145.0.7632.6`) and verified with Poppler `26.03.0`:

| Check | Measurement / Observed Output | Key Engineering Takeaway |
| --- | --- | --- |
| Playwright cold launch (`headless: true`) | `301.41 ms` – `589.65 ms` | Launches `chromium_headless_shell-1208` out of the box with zero downloads. |
| Playwright warm render (`waitUntil: "networkidle"`) | `549.22 ms` (1 page) | **`networkidle` adds an artificial 500 ms idle timer!** Never use `networkidle` in speed benchmarks or it unfairly penalizes Chromium by +500 ms. |
| Playwright warm render (`waitUntil: "load"` + `document.fonts.ready`) | `[15.61, 6.17, 4.72, 4.56, 4.23] ms` (5 sequential warm renders) | Fair warm baseline for a trivial 1-page HTML doc. |
| `pdfinfo` page dimensions | `594.96 × 841.92 pts (A4)`, PDF `1.4`, Producer `Skia/PDF m145`, `43,929 bytes` | **Important**: ISO A4 is `595.28 × 841.89 pt`, but Chrome/Skia rounds through 96-DPI CSS pixels (`594.96 × 841.92 pt`, Δ ≈ 0.32 pt). The harness page-size assertion must allow `±0.5 pt` tolerance. |
| `pdftoppm -png -r 150` speed & determinism | Run 1: `55.37 ms`, Run 2: `50.89 ms`; `1240 × 1754 px` (8-bit sRGB PNG, `23,111 B`); identical SHA-256 `021c4089...14` | Byte-for-byte deterministic on the same host & Poppler version. |
| `pdftotext` UTF-8 extraction | Extracted `nochrome 검증 스모크 테스트`, `항목: Playwright PDF 기준선 확인`, `v0.1`, `금액: ₩1,250,000` cleanly | Confirms Korean Hangul + Won symbol (`₩`) ToUnicode round-trip. |
| macOS `/usr/bin/time -l` RSS pitfall | Reported `156.6 MB` max RSS (`156,581,888 B`) for `node` | On macOS, `/usr/bin/time -l` measures **only the immediate parent (`node`) process**, excluding child Chromium browser/renderer/GPU processes. Peak memory benchmarks MUST use Linux cgroup v2 `memory.peak` (via Docker) or full process-tree RSS summation. |

---

## 2. PDF → PNG Deterministic Rasterizer Comparison & Recommendation

### 2.1 Candidate Evaluation Matrix

Crate versions and licenses verified directly against crates.io API and upstream repositories on 2026-12-03:

| Candidate | Latest Version | License | Runtime / Runtime Deps | CJK & Subsetted Fonts | Cross-Platform Determinism (macOS arm64 ↔ Linux x86_64) | Speed & Concurrency | Integration Ergonomics |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **`hayro`** ([LaurenzV/hayro](https://github.com/LaurenzV/hayro)) | **`0.9.0`** (2026-11-02, MSRV 1.92) | **`Apache-2.0 OR MIT`** | Pure Rust (`vello_cpu`, `hayro-interpret`, `hayro-syntax`). Zero C/system deps. | Strong: dedicated `hayro-cmap` + `embed-cmaps` (61 predefined CMaps, ~250 KB brotli) + embedded Type0/CIDFont & UCS2 fallback. Validated on 1,600+ PDFs (pdf.js & PDFBox suites). | **Best**: Pure-Rust CPU software rasterizer; explicitly disables ARM `rdm` in `pic-scale` to minimize cross-arch rounding drift. Zero host FreeType/fontconfig dependency when PDFs embed fonts. | Fast pure-Rust CPU; natively thread-safe (`rayon` per-page parallelism in Rust). | **Best**: Direct `dev`/workspace `xtask` Rust dependency (`cargo xtask verify`); zero external binaries in CI or local dev. |
| **`pdftoppm`** (Poppler) | **`26.03.0`** (installed locally) | **`GPL-2.0 / GPL-3.0`** *(copyleft — CLI subprocess only, never link)* | External C++ CLI (`libpoppler`, `FreeType`, `fontconfig`, `Cairo`/`Splash`). | Mature and battle-tested on CJK/Type0/subsetted TTF & OTF. | **Same-host deterministic**, but **drifts across macOS vs Linux** if FreeType or Poppler versions differ (auto-hinter/stem-darkening shifts). Requires Docker pinning for strict cross-OS determinism. | Fast (~51 ms/A4 @ 150 DPI locally); parallelizable via process pool. | Easy locally (already installed), adds `apt-get install poppler-utils` in Linux CI. |
| **`pypdfium2` / `pdfium-render`** (Google PDFium) | `pdfium-render` **`0.9.6`** (`MIT OR Apache-2.0`); `libpdfium` (`BSD-3-Clause`) | **Permissive** (`Apache-2.0 / MIT / BSD-3-Clause`) | Dynamic C++ shared library (`libpdfium.dylib`/`.so`), typically via `pypdfium2` wheels or `bblanchon/pdfium-binaries`. | **Gold standard**: exact same PDF rendering engine shipped inside Google Chrome. | Deterministic for a pinned PDFium build when fonts are embedded; subtle changes across PDFium version bumps. | Very fast native C++; **not thread-safe** (requires multiprocessing for parallel pages). | Medium: requires downloading/managing platform-specific `libpdfium` binary or a Python `uv` venv. |
| **`mutool`** (MuPDF) | — (not installed) | **`AGPL-3.0`** *(strong network copyleft!)* | External C binary (`mupdf-tools`). | Strong CJK & subsetted font support. | High when version & fonts are pinned in Docker. | Very fast; supports `-T` multithreading & banding. | **Not recommended**: AGPL-3.0 adds unnecessary legal review friction when `hayro` (`Apache-2.0 OR MIT`) and Poppler/PDFium exist. |

### 2.2 Companion Image-Diff & Text-Extraction Crates Audit

All verification-harness crates stay in a dedicated workspace member `xtask/` (never linked into the `nochrome` library/CLI binary), yet we still enforce permissive licensing across the entire repo:

| Role | Recommended Crate / Tool | Version | License | Verdict |
| --- | --- | --- | --- | --- |
| PDF rasterizer (Tier 1) | `hayro` | `0.9.0` | `Apache-2.0 OR MIT` | **USE** in `xtask` |
| Image encoding/decoding | `image` | `0.25.10` | `MIT OR Apache-2.0` | **USE** in `xtask` |
| Structural similarity (MSSIM / RMS) | `image-compare` | `0.5.0` | `MIT` | **USE** in `xtask` |
| Perceptual metric (optional) | `ssimulacra2` | `0.5.1` | `BSD-2-Clause` | Optional secondary metric |
| Perceptual diff (`dssim`) | `dssim` | `3.5.1` | **`AGPL-3.0`** | **REJECT** (AGPL-3.0 copyleft) |
| Pure-Rust PDF text & CMap audit | `pdf-extract` / `lopdf` | `0.12.1` / `0.47.0` | `MIT` / `MIT` | **USE** in `xtask` |
| Independent cross-viewer check (Tier 2) | `pdftoppm` + `pdftotext` (Poppler) | `26.03.0` | `GPL-2.0/3.0` (external CLI) | **USE** as optional subprocess check (`--cross-check-poppler`) |

### 2.3 Recommended Two-Tier Rasterization Architecture

> **Critical Risk Mitigation — Avoiding Same-Ecosystem Blind Spots**:
> If `nochrome`'s PDF writer uses `krilla` (also authored by LaurenzV, sharing PDF generation conventions with `hayro`), testing `nochrome` *only* through `hayro` could theoretically mask a PDF syntax or font-encoding quirk that breaks in Adobe Acrobat, Chrome PDFium, or Poppler.

Therefore, the harness uses a **two-tier oracle**:

1. **Tier 1 — Fast Inner-Loop & CI Gate (`hayro 0.9.0` in `cargo xtask verify`)**:
   - Rasterizes **both** the Playwright golden PDF and the `nochrome` candidate PDF through the exact same pinned `hayro 0.9.0` library at 150 DPI.
   - Runs in pure Rust with zero external binaries, identical output on macOS arm64 and Linux x86_64 CI, and parallelizes across fixtures/pages with `rayon`.
   - Primary feedback loop for AI coding agents during iterative rendering convergence.
2. **Tier 2 — Independent Cross-Viewer Sanity Gate (`pdftoppm` locally / Linux CI pre-merge, or `pypdfium2` in Docker)**:
   - Triggered via `cargo xtask verify --cross-check-poppler` (and in release/PR CI).
   - Rasterizes both PDFs through Poppler (`pdftoppm -png -r 150 -aa yes -aaVector yes`) and extracts text via `pdftotext`, guaranteeing that `nochrome` PDFs render cleanly and select text accurately in an independent C++ viewer.

---

## 3. Core Test Corpus Design (7 Representative Fixtures)

### 3.1 Fixture Inventory

All fixtures live under `tests/fixtures/<id>/` with an `index.html` (100% self-contained: inline CSS + relative `./fonts/` or embedded data URIs, **zero external network calls**, **zero personal PII**) and a `meta.json` declaring expected page count, page dimensions, required text tokens, and threshold overrides.

| # | Fixture ID | Target Pages & Size | Real-World Document Archetype | CSS / Layout / PDF Features Exercised | Key Text-Layer Assertions |
| --- | --- | --- | --- | --- | --- |
| 1 | `01-tailwind-invoice` | 1 page, A4 (`210×297mm`) | Modern SaaS Invoice (Tailwind CSS v4 compiled static CSS) | Flexbox header, 2-col CSS Grid metadata, line-item table, `font-variant-numeric: tabular-nums`, right-aligned currency, pill status badge (`border-radius: 9999px`), subtle `border`, light `box-shadow`, summary totals block. | Invoice `#INV-2026-0412`, `$4,850.00`, `PAID`, line-item SKUs & subtotals. |
| 2 | `02-korean-business-report` | 2–3 pages, A4 | Korean + English Quarterly Report (혼합 한글/영문 보고서) | Mixed Hangul/Latin/number runs, Korean line-breaking (`word-break: keep-all` vs default), Noto Sans KR Regular (400) & Bold (700), nested `<ul>`/`<ol>` lists, left-bordered callout box, KPI metric cards, `₩` currency & `%` symbols. | Korean headings (`2026년 4분기 실적 보고서`), `₩128,450,000`, `전년 대비 +18.4%`, bullet items across pages 1–2. |
| 3 | `03-multipage-table` | 3–4 pages, A4 | Financial / Audit Ledger Table | Long `<table>` (~85 rows) spanning 3+ pages, **repeating `<thead>` on every page**, `tr { break-inside: avoid; }`, zebra striping (`nth-child(even)`), sticky-style column alignment, `<tfoot>` grand total on final page. | Header columns (`항목 코드`, `거래처`, `금액`) extracted on **every** page (pages 1, 2, 3); final row & grand total on last page. |
| 4 | `04-two-column-cv` | 1–2 pages, A4 | Modern Two-Column Resume / CV (synthetic persona: *Alex Kim*) | Asymmetric 2-column CSS Grid (`220px 1fr`), dark sidebar with light text, Flexbox skill-tag wrapping, inline `<svg>` icons (mail/globe/location), timeline borders, typographic hierarchy, dense spacing. | Synthetic name `Alex Kim`, section titles (`Experience`, `Skills`), date ranges (`2023–2026`) in logical reading order. |
| 5 | `05-paged-media` | 3 pages, Letter & A4 variants | CSS `@page` Paged Media Spec Suite | `@page { size: A4; margin: 22mm 18mm; }`, `@page :first` (zero/custom cover margin), explicit `break-before: page` / `page-break-before: always`, `break-after: avoid` on headings, `@page` margin boxes (`@top-right`, `@bottom-center` with `counter(page)` / `counter(pages)` where supported in v0.1). | Exact 3-page split (`Cover` on p1, `Section 1` on p2, `Section 2` on p3); footer page numbers (`Page 2 of 3`) when margin boxes are enabled. |
| 6 | `06-visual-styling-stress` | 1–2 pages, A4 | Visual Primitives & Media Showcase | `border-radius` (uniform & per-corner), `box-shadow` (single & layered), `linear-gradient` backgrounds, `opacity` compositing, inline `<svg>` chart/logo with paths + text, embedded `data:image/png;base64,...` (alpha transparency) and `data:image/jpeg;base64,...` photos, CSS custom properties (`var(--brand)`), `calc()`. | Caption strings under each visual block (`Linear Gradient`, `SVG Vector`, `PNG Alpha`, `JPEG Photo`). |
| 7 | `07-edge-cases-stress` | 2 pages, A4 | Adversarial Layout & Overflow Stress Test | Very long unbroken URL (`https://example.com/.../120-chars`) with `overflow-wrap: anywhere` & `overflow: hidden`, deeply nested Flex-inside-Grid-inside-Flex, `min-width: 0` shrink behavior, empty elements with borders/padding, zero-height containers, negative margins, `white-space: pre-wrap` code block. | Unbroken URL substrings without crashing/overlapping; code block indentation preserved; no clipped/missing paragraph text. |

*(For the 20-page public benchmark tier in §5, a generator script scales `03-multipage-table` deterministically to 600 rows → ~20 pages without duplicating fixture source files.)*

### 3.2 Strict Font-Pinning Policy (Zero False Diffs)

Font substitution is the **#1 source of false-positive pixel diffs** between Headless Chrome and a custom PDF engine (and between macOS and Linux). All corpus fixtures MUST obey these rules:

1. **Pinned Static TTF Font Set (All SIL OFL 1.1)**:
   - **Latin Sans**: `Inter` (static TTFs: `Inter-Regular.ttf` 400, `Inter-Medium.ttf` 500, `Inter-SemiBold.ttf` 600, `Inter-Bold.ttf` 700)
   - **Korean / CJK Sans**: `Noto Sans KR` (static TTFs: `NotoSansKR-Regular.ttf` 400, `NotoSansKR-Bold.ttf` 700)
   - **Monospace**: `JetBrains Mono` (static TTFs: `JetBrainsMono-Regular.ttf` 400, `JetBrainsMono-Bold.ttf` 700)
   - **Why Static TTFs (not Variable Fonts) for v0.1?** Early PDF font subsetters and glyph metric resolvers handle static TrueType outlines identically across Skia/Chrome and pure-Rust engines without `fvar`/`gvar` axis-instancing discrepancies. (A dedicated variable-font test can be added in v0.2.)
2. **Distribution Without Git Bloat**:
   - Store a `tests/fixtures/fonts/manifest.json` pinning exact download URLs, version tags, licenses (`OFL-1.1`), and **SHA-256 checksums**.
   - `cargo xtask fetch-fonts` downloads and verifies the static TTFs into `.cache/fonts/` (gitignored, cached in GitHub Actions by manifest hash).
   - Both Playwright and `nochrome` resolve the exact same local TTF files via explicit `@font-face { src: url("...") format("truetype"); }` declarations.
3. **Zero System-Font Fallback**:
   - Fixtures must never reference `Apple SD Gothic Neo`, `Helvetica`, `Arial`, `-apple-system`, or `system-ui`.
   - Every fixture declares an explicit fallback chain strictly within the pinned set (e.g., `font-family: "Inter", "Noto Sans KR", sans-serif;`).
4. **Deterministic Playwright Baseline Generation Flags**:
   - Launch Chromium (`chromium_headless_shell`) with:
     ```js
     chromium.launch({
       headless: true,
       args: [
         "--font-render-hinting=none",
         "--disable-gpu",
         "--disable-lcd-text",
         "--force-color-profile=srgb",
       ],
     });
     ```
   - Before `page.pdf()`:
     - `await page.emulateMedia({ media: "print" });`
     - `await page.goto("file://" + fixtureHtmlPath, { waitUntil: "load" });`
     - `await page.evaluate(() => document.fonts.ready);`
     - `await page.pdf({ path: outPdf, printBackground: true, preferCSSPageSize: true, scale: 1.0, margin: { top: "0", right: "0", bottom: "0", left: "0" } });`
   - **Golden Baseline Storage Strategy**:
     - Store **Playwright golden PDFs** (compact ~30–120 KB per fixture) + `baselines/manifest.json` (recording `playwright_version`, `chromium_version`, `host_os`, and `fixture_sha256`), rather than committing multi-megabyte golden PNGs.
     - Regenerating baselines (`cargo xtask verify --update-baselines`) is explicit and opt-in; for CI parity, baselines can also be regenerated inside a pinned Linux Playwright Docker image (`--docker-baseline`).

---

## 4. Pixel-Diff Oracle & AI Agent Convergence Interface

### 4.1 Verification Pipeline & Metrics

For each fixture, `cargo xtask verify` executes a 5-stage deterministic pipeline:

```mermaid
flowchart LR
  HTML["Fixture HTML + Pinned TTFs"] --> NC["nochrome CLI / crate"]
  HTML --> PW["Cached Playwright Golden PDF"]
  NC --> CPDF["candidate.pdf"]
  CPDF --> GATE1["1. Structural Gate\n(Page Count & MediaBox ±0.5pt)"]
  PW --> GATE1
  GATE1 --> RAST["2. Pure-Rust Rasterizer\n(hayro 0.9.0 @ 150 DPI)"]
  RAST --> DIFF["3. Pixel & Perceptual Diff\n(MSSIM + AA-tolerant RGB Δ + Hotspots)"]
  CPDF --> TEXT["4. Text-Layer Gate\n(pdf-extract / lopdf + optional pdftotext)"]
  DIFF --> OUT["5. JSON Report + Heatmap/Side-by-Side PNGs"]
  TEXT --> OUT
```

#### Stage 1: Structural & Page-Count Gate (Hard Fail)
- Page count MUST match exactly: `candidate.pages == baseline.pages`.
- Each page's MediaBox width & height MUST match baseline within `±0.5 pt` (accounting for Chrome's `594.96 × 841.92 pt` rounding on ISO A4 `595.28 × 841.89 pt`).

#### Stage 2: Deterministic Rasterization
- Default resolution: **150 DPI** (`1240 × 1754 px` for A4) — fast (~50 ms/page), sensitive to 0.5 pt typography/border shifts, and produces crisp diff images for visual inspection.
- Optional `--dpi 300` flag for fine-grained typography debugging.
- Rasterize both `baseline.pdf` and `candidate.pdf` with `hayro 0.9.0` onto an opaque white (`#FFFFFF`) sRGB 8-bit canvas.

#### Stage 3: Perceptual & Pixel Metrics (Per Page)
For every page pair `(baseline_img, candidate_img)`:
1. **MSSIM (`ssim`, `0.0..=1.0`)**: Mean Structural Similarity computed via `image-compare` (`MIT`, `rgb_hybrid_compare` or grayscale MSSIM). Captures layout geometry, stroke weight, and text placement robustly despite minor Skia-vs-`vello_cpu` glyph anti-aliasing differences.
2. **AA-Tolerant Normalized Pixel Diff (`aa_diff_pct`, `0.0..=100.0`)**: Percentage of pixels where Euclidean RGB distance `sqrt(ΔR² + ΔG² + ΔB²) > 12.0` (out of 441.67 max) AND not explainable as a 1-pixel anti-aliasing neighbor edge (classic `pixelmatch`-style 3×3 neighborhood anti-alias heuristic implemented in ~40 lines of Rust).
3. **Raw Pixel Diff (`raw_diff_pct`, `0.0..=100.0`)**: Percentage of pixels with any RGB channel difference `> 2`. Always reported alongside `aa_diff_pct` so subtle color/opacity bugs cannot hide behind AA tolerance.
4. **Spatial Hotspot Localization**: Partition each page into a `3 × 4` (horizontal × vertical) grid and compute the bounding box of the largest connected diff cluster (`bbox_of_max_diff: { x, y, w, h, region }`, e.g., `"top-right"`, `"mid-body"`, `"bottom-footer"`). This immediately tells an AI coding agent *which section of the page broke* without even opening an image.

#### Stage 4: Visual Debug Artifacts
Written under `target/verify/latest/<fixture_id>/` (only on failure by default, or always with `--save-images`):
- `page-01-baseline.png` / `page-01-candidate.png`
- `page-01-diff-heatmap.png`: 25%-opacity candidate background overlaid with bright red/magenta pixels scaled by RGB delta intensity.
- `page-01-side-by-side.png`: 3-column composite `[ Baseline (Chrome) | Candidate (nochrome) | Diff Heatmap ]` with labeled header bar showing `SSIM` and `aa_diff_pct`.

#### Stage 5: Text-Layer Extraction Integrity Gate
Visual rendering can look right even if glyphs are converted to vector outlines (breaking copy-paste & search) or if `/ToUnicode` CMaps are broken (producing garbled Korean text). Therefore:
- Extract text per page via pure-Rust `pdf-extract` / `lopdf` (and cross-verify with `pdftotext` when `--cross-check-poppler` is enabled).
- Assert:
  1. Every string in `meta.json`'s `required_text_global` appears in the extracted document text.
  2. Every per-page entry in `required_text_by_page` (e.g., repeating `<thead>` headers on pages 2 & 3, cover title on page 1) appears on the exact expected page.
  3. Zero `\u{FFFD}` (Unicode replacement character) or unexpected null bytes in extracted text.

### 4.2 Pass / Warn / Fail Thresholds

Thresholds are configurable per-fixture in `meta.json`, with these recommended v0.1 release defaults:

| Tier | Page Count & Size | Per-Page MSSIM | AA-Tolerant Diff % | Text-Layer Integrity | Exit Behavior |
| --- | --- | --- | --- | --- | --- |
| **`pass`** (v0.1 bar) | Exact match (`±0.5 pt`) | `>= 0.985` | `<= 1.50%` | 100% tokens on expected pages, zero `\u{FFFD}` | Exit `0` |
| **`warn`** | Exact match (`±0.5 pt`) | `0.970 .. 0.985` | `1.50% .. 3.00%` | 100% tokens on expected pages | Exit `0` locally / warning annotation in CI |
| **`fail`** | Page count or box mismatch | `< 0.970` | `> 3.00%` | Any missing token, wrong page, or garbled Unicode | Exit `1` |
| **`error`** | Render crash, invalid PDF, missing baseline | — | — | — | Exit `2` |

*(During early v0.1 bring-up milestones, a `--profile bringup` flag can temporarily relax thresholds to `ssim >= 0.92`, `aa_diff_pct <= 8.0%` while tracking monotonic score improvement commit-over-commit.)*

### 4.3 Single-Command CLI & Agent JSON Report Contract

#### CLI Invocation (`cargo xtask verify`)
```bash
# Run full corpus verification and emit concise summary + JSON report
cargo xtask verify --format json

# Fast inner loop for a single fixture while fixing a bug
cargo xtask verify --fixture 01-tailwind-invoice --format json --save-images

# Regenerate Chrome golden baselines after changing fixture HTML/fonts
cargo xtask verify --update-baselines [--fixture 01-tailwind-invoice]

# Release/PR independent Poppler cross-check
cargo xtask verify --cross-check-poppler --format json
```

#### Machine-Readable JSON Report Schema (`target/verify/latest/report.json`)

```json
{
  "schema_version": "1.0",
  "run_id": "20261203T224500Z-a1b2c3d",
  "git_sha": "a1b2c3d",
  "dpi": 150,
  "rasterizer": {
    "primary": "hayro-0.9.0",
    "cross_check": null
  },
  "baseline_engine": {
    "tool": "playwright-1.58.2",
    "chromium_version": "145.0.7632.6",
    "host_os": "darwin-arm64"
  },
  "summary": {
    "status": "fail",
    "total_fixtures": 7,
    "passed": 6,
    "warned": 0,
    "failed": 1,
    "errored": 0,
    "mean_ssim": 0.9862,
    "worst_fixture": "03-multipage-table",
    "worst_page": 2
  },
  "fixtures": [
    {
      "id": "03-multipage-table",
      "status": "fail",
      "failure_reasons": [
        "page 2: ssim 0.9512 < 0.9850",
        "page 2: missing required text token '항목 코드'"
      ],
      "render_ms": 14.8,
      "pdf_bytes": 38420,
      "page_count": { "baseline": 3, "candidate": 3, "match": true },
      "text_check": {
        "passed": false,
        "extractor": "pdf-extract-0.12.1",
        "has_replacement_chars": false,
        "missing_global_tokens": [],
        "missing_page_tokens": [
          { "page": 2, "missing": ["항목 코드", "거래처", "금액"] }
        ]
      },
      "pages": [
        {
          "page": 1,
          "status": "pass",
          "size_pt": { "baseline": [594.96, 841.92], "candidate": [595.28, 841.89] },
          "dimensions_px": [1240, 1754],
          "ssim": 0.9934,
          "aa_diff_pct": 0.42,
          "raw_diff_pct": 1.18,
          "hotspots": [],
          "artifacts": {}
        },
        {
          "page": 2,
          "status": "fail",
          "size_pt": { "baseline": [594.96, 841.92], "candidate": [595.28, 841.89] },
          "dimensions_px": [1240, 1754],
          "ssim": 0.9512,
          "aa_diff_pct": 4.87,
          "raw_diff_pct": 5.91,
          "bbox_of_max_diff": {
            "x_px": 88, "y_px": 88, "w_px": 1064, "h_px": 74,
            "region": "top-band (y: 5%..9%)"
          },
          "hotspots": [
            { "cell": "row0-col0..2", "region": "top-band", "aa_diff_pct": 4.61 }
          ],
          "artifacts": {
            "baseline_png": "target/verify/latest/03-multipage-table/page-02-baseline.png",
            "candidate_png": "target/verify/latest/03-multipage-table/page-02-candidate.png",
            "heatmap_png": "target/verify/latest/03-multipage-table/page-02-diff-heatmap.png",
            "side_by_side_png": "target/verify/latest/03-multipage-table/page-02-side-by-side.png"
          }
        }
      ]
    }
  ]
}
```

#### AI Agent Automated Convergence Loop
1. Run `cargo xtask verify --fixture <id> --format json --save-images`.
2. Parse `failure_reasons`, `text_check.missing_page_tokens`, and `pages[i].bbox_of_max_diff` (in the example above, an agent immediately deduces that repeating `<thead>` was omitted on page 2 top band!).
3. If needed, inspect `side_by_side_png` with a multimodal vision read tool to confirm the visual discrepancy.
4. Patch the Rust layout/pagination/paint engine and re-run `cargo xtask verify --fixture <id>` until `status == "pass"`.
5. Run the full suite `cargo xtask verify` (plus `--cross-check-poppler`) before opening a PR to guarantee zero regressions across the other 6 fixtures.

---

## 5. Public Launch Benchmark Protocol (Fair & Reproducible)

### 5.1 Competitors & Versions

All engines are version-pinned in `benchmarks/versions.lock` and executed against identical self-contained HTML + pinned local static TTFs:

| Engine | Invocation Modes Tested | Notes |
| --- | --- | --- |
| **`nochrome`** | (a) **CLI Cold** (`nochrome render in.html out.pdf`)<br>(b) **Warm In-Process / Batch** (reused font DB, sequential renders) | Release build (`lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`). |
| **Playwright + Chromium** | (a) **Cold Process** (Node spawn + `chromium.launch()` + render + `close()`)<br>(b) **Warm Browser Reuse** (pre-warmed `chromium_headless_shell`, fresh page per render with `waitUntil: "load"` + `document.fonts.ready`) | Uses `playwright-core` + `chromium-headless-shell` (same headless binary Chrome PDF SaaS stacks deploy). |
| **WeasyPrint** | (a) **CLI Cold** (`weasyprint in.html out.pdf`)<br>(b) **Warm Python Process** (imported module, sequential `HTML(...).write_pdf()`) | Pinned Python 3.12 + Cairo/Pango/HarfBuzz. |

### 5.2 Workload Tiers

| Tier | Source Fixture | Page Count | Represents |
| --- | --- | --- | --- |
| **1-Page (Small)** | `01-tailwind-invoice` | 1 page | Real-time transactional invoices, receipts, shipping labels |
| **5-Page (Medium)** | `02-korean-business-report` (5-page benchmark variant) | 5 pages | Executive / CJK mixed business reports with tables & callouts |
| **20-Page (Large)** | `03-multipage-table` scaled to 600 rows | ~20 pages | Bulk financial statements, audit exports, repeating-header ledgers |

### 5.3 Metrics & Strict Measurement Methodology

| Metric | Measurement Protocol | Fairness Guardrail |
| --- | --- | --- |
| **Cold Start Latency (ms)** | 2 warmup runs (warm OS file cache) + 10 timed runs via `hyperfine` (or Rust monotonic clock harness); report **p50 (median)** and **p95**. | Every run spawns a fresh OS process and flushes the output PDF to disk. |
| **Warm Render Latency (ms)** | Inside a single running process/browser, run 5 untimed warmup renders + **50 timed sequential renders**; report **p50** and **p95**. | **Mandatory Playwright rule**: use `waitUntil: "load"` + `await page.evaluate(() => document.fonts.ready)` — **never `networkidle`** (which we measured adds +500 ms artificial wait). |
| **Peak RSS Memory (MB)** | Run each benchmark inside an isolated Linux Docker container (cgroup v2) and read **`/sys/fs/cgroup/memory.peak`** right after exit. | Captures Chromium's **entire multi-process tree** (Node + browser + renderer + GPU/utility). Never publish macOS `/usr/bin/time -l` parent-only RSS for Chromium. |
| **Single Binary Size (MB)** | `stat` on stripped `nochrome` release binary (both raw and `.tar.gz`/`.tar.xz`). | Report alongside competitor runtime footprints (e.g., `chromium_headless_shell` ~187 MB + Node binary; WeasyPrint Python + Cairo/Pango libs). |
| **Docker Image Size (MB)** | Build all images for `linux/amd64` (and `linux/arm64`) and report **both** uncompressed image size (`docker image inspect --format '{{.Size}}'`) **and** compressed OCI/tar.gz transfer size. | Report **four** honest Docker baselines:<br>1. `nochrome` engine-only (`FROM scratch` or `distroless/cc`: target **~10–15 MB**)<br>2. `nochrome` + bundled Noto/Inter fonts (transparent font layer cost)<br>3. **Fair minimal Playwright/Chromium** (`node:22-slim` + `playwright-core` + `chromium-headless-shell` only: ~450–650 MB uncompressed) **alongside** official `mcr.microsoft.com/playwright` (~1.5–2.0 GB uncompressed / ~1.0 GB compressed)<br>4. WeasyPrint (`python:3.12-slim` + Pango/Cairo: ~180–250 MB uncompressed; note Alpine minimal ~50–70 MB) |

### 5.4 Reproducibility & Anti-Bias Rules

1. **Output Validity Gate**: Every benchmarked engine's generated PDF must pass a non-empty + expected page-count check (`pdfinfo` / `hayro`) after the benchmark run; any engine that errors or outputs 0/wrong pages is marked `INVALID` rather than timed.
2. **No Mixed-Hardware Charts**: Local Apple M4 Max numbers and Linux x86_64 CI/cloud numbers are published in separate, clearly labeled tables with full hardware/kernel/compiler metadata.
3. **Feature-Parity Disclosure**: Where WeasyPrint does not support modern CSS Grid or specific Tailwind utilities in a workload (e.g., `01-tailwind-invoice`), disclose the visual fidelity difference explicitly (and optionally report its `hayro` SSIM against Chrome) so readers see both **speed** and **fidelity** side by side.
4. **One-Command Reproduction**: Commit `benchmarks/run.sh`, `benchmarks/docker/*/Dockerfile`, and raw JSON/CSV results under `benchmarks/results/` so any reader can reproduce the published README tables with `./benchmarks/run.sh`.

---

## 6. Recommended Implementation Sequence (Next Tickets)

1. **Bootstrap `xtask/` Verification Crate**: Add `xtask` workspace member with `hayro 0.9.0`, `image 0.25.10`, `image-compare 0.5.0`, `pdf-extract 0.12.1`, and `serde_json`, implementing `cargo xtask fetch-fonts` and `cargo xtask verify`.
2. **Author the 7 Corpus Fixtures & Generate Initial Golden Baselines**: Add `tests/fixtures/01..07/`, `tests/fixtures/fonts/manifest.json`, and `scripts/generate-baselines.mjs` (Playwright `1.58.2` with pinned launch flags), then commit the golden PDFs.
3. **Wire CI & Poppler Cross-Check**: Add GitHub Actions job caching `.cache/fonts/` and running `cargo xtask verify --cross-check-poppler`.
4. **Build `benchmarks/` Suite**: Add the 3 Dockerfiles (`nochrome`, minimal Playwright/Chromium, WeasyPrint) + cgroup `memory.peak` runner once v0.1 CLI reaches end-to-end rendering on the 1/5/20-page workloads.

---

## Primary Sources & References

- **hayro** (`LaurenzV/hayro`, v0.9.0, `Apache-2.0 OR MIT`): [GitHub README](https://github.com/LaurenzV/hayro/blob/main/README.md), [`hayro/Cargo.toml`](https://github.com/LaurenzV/hayro/blob/main/hayro/Cargo.toml), [crates.io/crates/hayro](https://crates.io/crates/hayro)
- **crates.io Metadata** (queried 2026-12-03): `hayro 0.9.0`, `pdfium-render 0.9.6`, `image 0.25.10`, `image-compare 0.5.0`, `ssimulacra2 0.5.1`, `lopdf 0.47.0`, `pdf-extract 0.12.1`, `dssim 3.5.1` (AGPL-3.0)
- **Poppler (`pdftoppm` / `pdftotext`)**: Local `26.03.0` (`GPL-2.0/GPL-3.0`), [poppler.freedesktop.org](https://poppler.freedesktop.org/)
- **Playwright**: Local `1.58.2` (`browsers.json` mapping `chromium-headless-shell` revision `1208` → Chromium `145.0.7632.6`), [playwright.dev/docs/docker](https://playwright.dev/docs/docker)
- **MuPDF (`mutool`)**: `AGPL-3.0`, [mupdf.com](https://mupdf.com/)
- **pypdfium2 / PDFium**: `Apache-2.0 OR BSD-3-Clause` / `BSD-3-Clause`, [github.com/pypdfium2-team/pypdfium2](https://github.com/pypdfium2-team/pypdfium2)

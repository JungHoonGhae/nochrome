# Core Pipeline & Pagination Prototype Spike (`nochrome#4`)

- **Ticket**: [JungHoonGhae/nochrome#4](https://github.com/JungHoonGhae/nochrome/issues/4) (`wayfinder:prototype`)
- **Date**: 2026-12-03
- **Prototype Crate**: [`spikes/pagination-spike/`](../../spikes/pagination-spike/)
- **Target Stack**: `blitz-dom = "=0.3.0-beta.6"`, `blitz-html = "=0.3.0-beta.6"`, `krilla = "0.8.2"`, `krilla-svg = "0.8.1"` (`usvg 0.47`), `rustc 1.94.1` (Apple M4 Max, macOS 26.5.2)

---

## 1. Executive Verdict

**The recommended `blitz-dom 0.3.0-beta.6` + direct `krilla 0.8.2` / `krilla-svg 0.8.1` architecture (bypassing `blitz-paint` and `anyrender`) is validated for `nochrome` v0.1.**

1. **Binary Size & Build Speed**: With `blitz-dom` `default-features = false` (`["woff", "system-fonts", "text-transform-icu"]`, `svg` **OFF**) and size release settings (`opt-level = "s"`, `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`), the stripped release binary is **8,915,056 bytes (~8.50 MiB / 8.92 MB)** — well inside the ~15 MB target — and renders our 3-page report fixture end-to-end in **40.1–41.3 ms** (CLI process start to PDF on disk after warm OS cache; `76.97 ms` first run after build).
2. **Pagination Architecture**: A **2-stage `PaginationGeometryTable`** over a single `BaseDocument::resolve(0.0)` pass cleanly handles:
   - Exact line-boundary splitting on `parley::Layout::lines()` (`LineMetrics::{block_min_coord, block_max_coord}`) with zero glyph slicing;
   - `break-inside: avoid` atomic pushes;
   - Multi-page `<table>` splitting with repeating `<thead>`, orphan-header avoidance (`remaining < thead_h + first_row_h`), and `colspan`-aware collapsed borders;
   - Horizontal row co-alignment for Flexbox and 2-column CSS Grid rows.
3. **Critical Upstream Discovery (`stylo` Servo Mode)**: `blitz-dom` compiles `stylo 0.24` without `feature = "gecko"`. Upstream `stylo` gates `@page`, `@top-*`/`@bottom-*` margin rules, **and** `break-inside` / `break-before` / `break-after` behind Gecko mode (`cfg!(feature = "gecko")` / `engine = "gecko"`), dropping all of them silently during stylesheet parsing. A lightweight `cssparser 0.38` pre-pass is therefore required for **both** `@page` geometry/margin-boxes and CSS fragmentation properties.
4. **Korean UTF-8 & `oklch()` Parity**: Direct `Surface::draw_glyphs` emission with `parley` cluster UTF-8 `text_range`s preserves intact `/ToUnicode` CMap extraction across all pages (`0` `U+FFFD` in `pdftotext`), and `AbsoluteColor::into_srgb_legacy()` matches Headless Chrome's rendered `oklch()` sRGB values with **0 RGB channel delta**.

---

## 2. Build Timings, Stripped Binary Size & Dependency Audit

### 2.1 Measurements (`rustc 1.94.1`, `arm64-apple-darwin`)

| Configuration | Clean Release Build | Incremental Release Rebuild | Incremental Dev `cargo check` | Stripped Binary Size | Delta vs `svg` OFF |
|---|---|---|---|---|---|
| **`svg` OFF (Recommended Default)** (`features = ["woff", "system-fonts", "text-transform-icu"]`) | **85.46 s** (`1m 25s`) | **41.82 s** (LTO link) | **0.16 s** (`Finished in 0.14s`) | **8,915,056 B** (**8.50 MiB** / 8.92 MB) | baseline |
| **`svg` ON (`--features blitz-svg`)** | — (incremental feature add: **57.03 s**) | — | **27.69 s** (first feature check) | **9,263,872 B** (**8.83 MiB** / 9.26 MB) | **+348,816 B** (+340.6 KiB) |

### 2.2 Dependency Tree Audit (`cargo tree`)

- `cargo tree -i anyrender` → **0 matches** (`anyrender` excluded).
- `cargo tree -i blitz-paint` → **0 matches** (`blitz-paint` excluded).
- **`usvg` Deduplication (`cargo tree -d`)**:
  - With `svg` OFF: **only `usvg 0.47.0`** (via `krilla-svg 0.8.1`).
  - With `--features blitz-svg`: duplicates **`usvg v0.47.0` + `usvg v0.50.0`**, **`fontdb v0.23.0` + `fontdb v0.24.0`**, **`imagesize v0.14.0` + `imagesize v0.15.0`**, and **`base64 v0.22.1` + `base64 v0.23.1`**.
  - Expected unavoidable split: `skrifa 0.42.1` (`krilla 0.8.2` / `subsetter 0.2.6`) vs `skrifa 0.49.0` (`blitz-dom` / `parley 0.13.0`), plus transitive `read-fonts` (`0.39.2` vs `0.46.0`) and `font-types` (`0.11.3` vs `0.12.7`).

---

## 3. `@media print`, `@page` Extraction & Fragmentation CSS Boundary

### 3.1 `@media print` & Tailwind `print:*` Verification

Calling `doc.set_media_type(MediaType::print())` (or initializing `DocumentConfig { media_type: Some(MediaType::print()), .. }`) triggers a Stylo device rebuild and evaluates `@media print` and Tailwind-style `print:*` utility selectors natively:

| Selector | Before (`MediaType::screen()`) | After (`MediaType::print()`) | Chrome `emulateMedia("print")` |
|---|---|---|---|
| `.print\:hidden` (`.screen-banner`) | `taffy::Display::Block` | `taffy::Display::None` | `display: none` (`0 × 0`) |
| `.print\:flex` (`.print-strip`) | `taffy::Display::None` | `taffy::Display::Flex` | `display: flex` |

### 3.2 `@page` Extraction: Stylo `PageRule` vs `cssparser` Pre-Pass

| Criterion | Method A: `stylo` (`doc.author_stylesheets()`) | Method B: `cssparser 0.38` Pre-Pass |
|---|---|---|
| Observed rules on `fixtures/report.html` | **`page_rules=0, margin_rules=0`** (of 1 stylesheet) | **`page_rules=2` (`@page` + `@page :first`), `margin_boxes=2`, `break_rules=2`** |
| Root cause | Upstream `servo/stylo` `rule_parser.rs` gates `"page"` and `MarginRuleType` behind `cfg!(feature = "gecko")`. Blitz links `stylo` in Servo mode, so `@page` and `@top-*`/`@bottom-*` are discarded during CSS parsing. | Parses `@page`, `:first`/`:left`/`:right`, `@media print`, `@layer`, `size`, `margin`, `@top-*`/`@bottom-*` (`content: "..." counter(page) counter(pages)`), and `break-*` directly from CSS tokens. |
| Verdict | **Unusable without forking `stylo`** | **Chosen boundary** (`nochrome-paged-css` pre-pass before `doc.resolve()`) |

### 3.3 `break-inside: avoid` / `break-before` / `break-after` Discovery

1. Upstream `stylo/style/properties/longhands.toml` also marks `[break-inside]`, `[break-before]`, and `[break-after]` as **`engine = "gecko"`**, so `ComputedValues` in `blitz-dom` does not contain fragmentation properties.
2. **Tested `@property` caveat**: While rewriting `break-inside` to a custom property (`--nc-break-inside`) with `@property --nc-break-inside { inherits: false; }` is conceptually appealing, `blitz-dom/src/stylo/prefs.rs` does **not** enable `layout.css.properties-and-values.enabled` — meaning custom properties always inherit into descendants by default.
3. **Spike solution (and v0.1 recommendation)**: Extract `(selector, break_hints)` in the `cssparser` pre-pass (respecting `@media print`), apply via `doc.query_selector_all(&selector)`, and override from inline `style="..."` attributes (`RuleBodyParser` + `BreakDeclParser`). In production `nochrome`, parse selectors with `selectors::SelectorList` once and match elements during DOM traversal in stylesheet cascade order (or pair with `@layer`/specificity tracking).

---

## 4. Inline `<svg>` & `blitz-dom` `svg` Feature OFF vs ON

Testing `fixtures/report.html` with two inline `<svg>` elements:
- `#svg-brand`: explicit HTML `width="44" height="44" viewBox="0 0 44 44"`
- `#svg-wide`: viewBox-only `viewBox="0 0 180 32"` + CSS `style="width: 160px;"` (no `height` attribute)

| Mode | `#svg-brand` Resolved (px) | `#svg-wide` Resolved (px) | Binary Size | `resolve()` Time | Notes |
|---|---|---|---|---|---|
| **`svg` OFF (raw, `--no-svg-sizing`)** | `(44.0, 44.0)` | **`(160.0, 0.0)` (COLLAPSED!)** | 8,915,056 B | ~10–12 ms | `tag_intrinsic_sizes` returns `Size::ZERO` for `<svg>`; explicit attrs survive via Stylo presentational hints, but `viewBox`-only collapses to `0` height. |
| **`svg` OFF + Pre-resolve Sizing Shim** | `(44.0, 44.0)` | **`(160.0, 28.0)`** | **8,915,056 B** | **12.59 ms** | Injecting `aspect-ratio: 180 / 32` (and fallback `width`/`height` when absent) before `doc.resolve()` produces identical layout to `svg` ON. |
| **`svg` ON (`--features blitz-svg`)** | `(44.0, 44.0)` | `(160.0, 28.0)` | 9,263,872 B (+348 KiB) | 48.23 ms (+35 ms) | Pulls duplicate `usvg 0.50` + `fontdb 0.24` and adds ~35 ms resolve overhead. |

**Additional Upstream API Finding (`blitz-dom 0.3.0-beta.6`)**:
- `Node::svg_source(&self)` in `blitz-dom/src/node/serialize.rs:157` is gated behind `#[cfg(feature = "svg")]`, even though its implementation uses only `NodeData` and `html-escape` (zero `usvg` types). With `svg` OFF, `src/svg_sizing.rs` includes a ~65-line `serialize_svg_xml` helper (resolving `currentColor` and adding `xmlns="http://www.w3.org/2000/svg"`) to feed `usvg 0.47` + `krilla-svg 0.8.1`.
- **Recommendation**: Keep `blitz-dom`'s `svg` feature **OFF** in `nochrome`, inject pre-resolve `viewBox` `aspect-ratio`/intrinsic hints (also covering `<img src="*.svg">` via `usvg 0.47` once raster/external images are wired), and optionally upstream a tiny PR to un-gate `Node::svg_source` in `blitz-dom`.

---

## 5. Pagination / Fragmentation Architecture Recommendation

### 5.1 Chosen Model: 2-Stage `PaginationGeometryTable` (Single Resolve + Fragment Tree)

Because `taffy 0.16` block layout ignores finite `available_space.height` for multi-page breaking, `nochrome` should execute:
1. **Stage 1 (`BaseDocument::resolve(0.0)`)**: Set `MediaType::print()` and `Viewport` to `(page0.content_width_px, page0.content_height_px)`. Compute full CSS cascade (`stylo`), inline text shaping/line-breaking (`parley`), and box/flex/grid/table geometry (`taffy`).
2. **Stage 2 (`build_pagination_plan`)**: Walk `layout_children` in visual top-to-bottom order maintaining a `(page_index, local_y)` cursor, producing `PaginationPlan { pages: Vec<PageSpec>, fragments: Vec<PageFragment> }` that `krilla` emits page-by-page.

### 5.2 Verified Traversal & Fragmentation Rules

| Element / Construct | Strategy Verified in `src/paginate.rs` | Observed Spike Verification |
|---|---|---|
| **Inline Roots (`parley::Layout`)** | Split strictly on `line.metrics().block_min_coord .. block_max_coord`; reset `origin_min_coord` to `lines[start].block_min_coord` on continuation pages so lines never clip or slice mid-glyph. Account for `text_layout.block_offset` + `content_box_subpixel_offset`. | `orphan-header.html`: 6-line mixed KR/EN paragraph split cleanly `[5, 1]` across Pages 2 → 3. |
| **`break-inside: avoid` Blocks** | Check `cursor.y + box_h > page_height(cursor.page)` (pure read-only lookup!) when `cursor.y > 0` and `box_h <= page_height(cursor.page + 1)` → push entire subtree to `(page + 1, 0.0)`. | `report.html`: `.callout-avoid` (`NodeId(495v1)`) pushed intact from Page 2 → Page 3 with rounded 5px left border preserved. |
| **Multi-Page `<table>`** | Read `TableContext` rows/cells + `computed_grid_info.rows`/`columns` (`border_collapse: collapse` gutter `table.style.gap`). Classify rows via `row.group` `DisplayInside` (`TableHeaderGroup` / `TableRowGroup` / `TableFooterGroup`). | `report.html`: 28-row table split NC-001..009 on Page 1, repeated `<thead>` on Page 2 (`repeated_thead_pages=[1]`), NC-010..028 + `<tfoot>` on Page 2. |
| **Orphan-Header Avoidance** | Before emitting `<thead>`, verify `cursor.y + border_y + thead_h + first_body_h <= page_h`; if insufficient and `cursor.y > 0`, push the entire table to the next page. | `orphan-header.html`: `TableRoot(NodeId(47v1))` pushed intact from Page 1 (which only had ~49px remaining) → Page 2. |
| **Collapsed Borders + `colspan`** | Emit horizontal borders per row track and **vertical borders per row's actual sorted cells** rather than full-slice column lines. | Eliminated vertical border cutting through `<td colspan="3">` in `<tfoot>`. |
| **Flexbox & CSS Grid Rows** | Sort children by `(location.y, location.x)` and group overlapping Y bands into visual rows. Atomic/card rows push together; tall multi-column rows co-split from shared `row_start = cursor` and advance cursor to `max(end_cursors)`. | `report.html`: 7 Flex/Grid rows co-aligned across hero, 2×2 KPI grid, SVG strip, and closing summary grid. |

### 5.3 Discovered API Traps & Known v0.1 Scope Limits

1. **`TableContext` private-module trap in `blitz-dom 0.3.0-beta.6`**: `ElementData::special_data` exposes `SpecialElementData::TableRoot(Arc<TableContext>)`, yet `mod layout` is private in `blitz-dom/src/lib.rs`. External crates cannot write `TableContext` in function signatures (`E0603`), though its fields (`rows`, `cells`, `computed_grid_info`, `border_collapse`, `style`) are `pub`. Destructuring `SpecialElementData::TableRoot(table)` inline into a crate-local `ExtractedTable` struct avoids forking `blitz-dom`.
2. **Eager page allocation trap**: Calling `ensure_page(page + 1)` inside lookahead `page_height(cursor.page + 1)` checks creates an empty trailing page whenever the last block fits without pushing; page creation must stay lazy until a fragment is emitted.
3. **v0.1 Scope Boundaries Identified for Follow-up Slices**:
   - **Table `table-layout: auto` column track sizing**: On `report.html`, `blitz-dom` gave the wide description column slightly more horizontal room than Chrome, keeping `NC-001/002/006/014/016/022/026` on 1 line while Chrome wrapped them to 2 lines (see §6).
   - **`<tfoot>` repeat vs single footer**: HTML `<tfoot>` defaults to `display: table-footer-group`, which Chrome repeats on every table page unless styled `display: table-row-group`. Our spike placed `TableFooterGroup` rows once at table end; production should support repeating `TableFooterGroup` when configured.
   - **Rowspan / nested tables / `orphans` & `widows` integers**: Multi-row `rowspan` splits, table-in-table fragmentation, `break-after: avoid` heading lookahead, and `@page :left`/`:right` remain for implementation slices.
   - **Font variations & `text-decoration` / `box-shadow`**: Spike intentionally kept rendering minimal (solid backgrounds, rounded/per-side borders, collapsed table grids, inline span backgrounds, glyphs, SVGs); variable fonts (`fvar`/`gvar` coords), shadows, gradients, and raster `<img>` belong to dedicated rendering/font slices.

---

## 6. Chrome Baseline, `oklch()` Color Parity & Verification Metrics

### 6.1 Structural, Font, & Text-Layer Comparison

| Metric | Fixture `report.html` (Chrome 145) | Fixture `report.html` (`nochrome` spike) | Fixture `orphan-header.html` (Chrome 145) | Fixture `orphan-header.html` (`nochrome` spike) |
|---|---|---|---|---|
| **Page Count** | **3** | **3** (exact match) | **3** | **3** (exact match) |
| **MediaBox (`pdfinfo`)** | `594.96 × 841.92 pts` | `595.276 × 841.89 pts` (Δ `0.32 pt` ≤ `±0.5 pt`) | `594.96 × 841.92 pts` | `595.276 × 841.89 pts` (Δ `0.32 pt`) |
| **PDF Size** | `334,885 bytes` | **`145,521 bytes`** (`2.3×` smaller) | `109,043 bytes` | **`68,960 bytes`** |
| **Embedded Fonts (`pdffonts`)** | `MalgunGothic`, `MalgunGothicBold`, `Courier`, `Courier-Bold`, `AppleSDGothicNeo` (`emb=yes, sub=yes, uni=yes`) | **`MalgunGothic`, `MalgunGothicBold`, `Courier`, `Courier-Bold`** (`emb=yes, sub=yes, uni=yes`) | `MalgunGothic`, `MalgunGothicBold`, `Courier` (`emb=yes, sub=yes, uni=yes`) | **`MalgunGothic`, `MalgunGothicBold`, `Courier`** (`emb=yes, sub=yes, uni=yes`) |
| **`pdftotext` Korean UTF-8** | Clean, `0` `U+FFFD` | **`4,367` chars, `0` `U+FFFD`, `0` NULL** | Clean, `0` `U+FFFD` | **`999` chars, `0` `U+FFFD`, `0` NULL** |
| **Render Latency** | `77.55–83.49 ms` warm render (`337.7–665.4 ms` total incl. launch) | **`40.12–41.30 ms` warm CLI (`76.97 ms` 1st run)** | `30.84 ms` warm render (`285.67 ms` total) | **`35.33 ms` warm CLI** |

*(Breakdown of a `40.12 ms` `--print-only` run: `parse=22.51 ms`, `resolve=9.29 ms`, `paginate=0.05 ms`, `emit=8.08 ms`.)*

### 6.2 `oklch()` Color Conversion Accuracy (`AbsoluteColor::into_srgb_legacy()`)

Sampled from 150 DPI `pdftoppm` PNG rasters (and matching `color-probe` output from `stylo`):

| Element | CSS Color (`oklch`) | Chrome Rendered RGB | `nochrome` Rendered RGB | Delta |
|---|---|---|---|---|
| `.hero-banner` bg | `oklch(0.28 0.08 258)` | `(12, 40, 79)` | **`(12, 40, 79)`** | **0** |
| `.badge-emerald` bg | `oklch(0.55 0.16 155)` | `(0, 139, 69)` | **`(0, 139, 69)`** *(color probe; `(2, 121, 70)` at pill AA edge)* | **0** |
| `thead th` bg | `oklch(0.28 0.08 258)` | `(12, 40, 79)` | **`(12, 40, 79)`** | **0** |
| `.callout-avoid` bg | `oklch(0.96 0.04 85)` | `(254, 240, 212)` | **`(254, 240, 212)`** | **0** |
| `.callout-avoid` left border | `oklch(0.72 0.15 70)` | `(223, 145, 26)` | **`(223, 145, 26)`** | **0** |

### 6.3 Per-Page Raster Comparison (`pdftoppm` @ 150 DPI on `report.html`)

| Page | Chrome Raster | `nochrome` Raster | Windowed Luma SSIM | Raw Pixel Diff % | AA-Tolerant Diff % | Visual & Metric Diagnosis |
|---|---|---|---|---|---|---|
| **Page 1** | `1240 × 1754` | `1241 × 1754` | `0.6978` | `27.08%` | `11.10%` | Hero, 2×2 grid, SVG strip, and paragraphs align closely; `NC-001/002/006` stay 1-line in `blitz-dom` vs 2-line wrap in Chrome (`table-layout: auto` col width), shifting lower table rows by ~50px. Same split after `NC-009`. |
| **Page 2** | `1240 × 1754` | `1241 × 1754` | `0.5245` | `45.55%` | `16.91%` | Repeating `<thead>`, `NC-010..028`, `<tfoot>`, and Section 3 all appear in identical order, but 4 wrapped rows (`NC-014/016/022/026`) in Chrome create a cumulative ~75px vertical offset down the page. |
| **Page 3** | `1240 × 1754` | `1241 × 1754` | **`0.9096`** | **`4.62%`** | **`2.41%`** | `.callout-avoid` resets to `y = 0` on both engines (no cumulative drift); remaining `2.41%` comes from `parley`/`harfrust` vs Chrome CoreText glyph spacing and `border-radius`/`@top-right` baseline offset. |

---

## 7. Concrete Design Implications for Implementation Slices

1. **Crate Boundary (`nochrome-dom` / `nochrome-paged-css` / `nochrome-layout` / `nochrome-pdf`)**:
   - Isolate `blitz-dom` and `stylo` behind an adapter crate (`nochrome-dom`) so upstream `0.3.0-beta.*` churn and private-type workarounds (`TableContext` → `ExtractedTable`, `serialize_svg_xml`) never leak into pagination or `krilla` emission.
2. **Unified CSS Pre-Pass (`nochrome-paged-css`)**:
   - Run a single `cssparser`-based pass over `<style>` and linked CSS before `BaseDocument::resolve()` to extract `@page` rules, margin boxes (`@top-*`/`@bottom-*`), and Gecko-gated fragmentation properties (`break-inside`, `break-before`, `break-after`, `orphans`, `widows`) while keeping `stylo` unmodified.
3. **Keep `blitz-dom/svg` Disabled**:
   - Use `default-features = false` (`["woff", "system-fonts", "text-transform-icu"]`) + pre-resolve `viewBox` `aspect-ratio` sizing shim + `krilla-svg 0.8.1` (`usvg 0.47`) to save **~341 KiB**, ~35 ms resolve overhead, and avoid dual `usvg` compilation.
4. **Table Auto-Layout & `hayro` Pixel-Parity Follow-Ups**:
   - Investigate `blitz-dom`'s `table.rs` auto-column sizing (`minmax` / percentage track hints) against Chrome on `03-multipage-table` in the verification harness (`Ticket #3`), and ensure Page 1–2 pixel diffs converge once table column widths match Chrome.
   - Cache `BaseDocument` / `FontContext` / UA stylesheet across warm renders (and disable system-font scanning in container/deterministic mode) to bring warm latency well below ~20 ms while keeping cold CLI execution sub-50 ms.

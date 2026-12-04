<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/banner-dark.svg">
  <img src="assets/banner-light.svg" alt="nochrome: Zero-Chrome pure-Rust HTML and CSS to PDF engine" width="100%">
</picture>

**English** · [한국어](README.ko.md) · [简体中文](README.zh-CN.md)

# HTML + modern CSS to PDF<br>at 69x the speed of headless Chrome

`nochrome` renders static HTML5 and modern CSS (Flexbox, CSS Grid, Tailwind-style utilities, CSS variables, `@page` pagination, `@font-face` webfonts, SVG, and raster images) directly to vector PDFs without headless Chromium or Node.js. It compiles to a single `9.91 MiB` binary and a `FROM scratch` Docker image of `14.8 MB` (`linux/arm64`) or `17.4 MB` (`linux/amd64`). Embed it as a Rust library or run it as a standalone CLI.

[Benchmarks](#benchmarks) · [Install](#install) · [Quickstart](#quickstart) · [Chrome parity](#chrome-parity) · [Built with](#built-with) · [Contributing](#contributing) · [License](#license)

</div>

## Benchmarks

<p align="center">
  <img src="assets/speed-comparison.gif" alt="Side-by-side 1x real-time cold-start PDF speed comparison with rapid 30-page flipping: nochrome vs Playwright (Chromium) vs WeasyPrint rendering the same 30-page HTML report" width="100%">
</p>

<p align="center">
  <sub><i>1x real-time · Same 30-page English HTML report (<a href="benchmarks/demo-report.html"><code>benchmarks/demo-report.html</code></a>) · Cold start: <code>nochrome</code> 0.12s (123 ms, 333 KB PDF, 1x) vs Playwright (Chromium) 0.82s (822 ms, 6.7x slower, 1,369 KB PDF) vs WeasyPrint 2.77s (2,766 ms, 23x slower, 246 KB PDF) · Reproducible via <a href="benchmarks/record_speed_demo.mjs"><code>benchmarks/record_speed_demo.mjs</code></a></i></sub>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/benchmarks-dark.svg">
  <img src="assets/benchmarks-light.svg" alt="nochrome benchmarks: 69x faster cold start, 23x faster warm render vs Playwright, 614x faster 5-page report warm render, 18x less RAM, and 36x smaller container than WeasyPrint" width="100%">
</picture>

| Scenario | `nochrome` | vs Playwright (Chromium) | vs WeasyPrint |
|---|---:|---:|---:|
| Cold start (1-page invoice) | `7.30 ms` | **69x faster** (`501.44 ms`) | **77x faster** (`559.72 ms`) |
| Warm render (1-page invoice) | `2.24 ms` | **23x faster** (`50.54 ms`) | **177x faster** (`396.00 ms`) |
| 5-page report (warm) | `4.57 ms` | **13x faster** (`59.94 ms`) | **614x faster** (`2,808.31 ms`) |
| 5-page report peak RAM (cgroup v2) | `15.93 MiB` | - | **18x less RAM** (`284.64 MiB`) |
| Container footprint (`nochrome:slim`) | `14.8 MB` | - | **36x smaller** (`538 MB`) |

<details>
<summary><b>Full benchmark breakdown &amp; test environment</b></summary>

Measured with [`benchmarks/run.sh`](benchmarks/run.sh) on macOS `26.5.2` (`arm64`, 16 cores, `rustc 1.94.1`, Node `v22.22.1`, Docker `29.9.3`) comparing `nochrome` (`[profile.tiny]` host binary + Linux cgroup container `nochrome-bench-mem:local`), Playwright `1.58.2` (`Chromium 145.0.7632.6` headless shell, `waitUntil: "load"` + `document.fonts.ready`), and WeasyPrint `63.1` in Docker ([`benchmarks/docker/weasyprint/Dockerfile`](benchmarks/docker/weasyprint/Dockerfile)). Pinned workloads use static `Pretendard` v1.3.9 and `JetBrains Mono` v2.304 fonts; full protocol details live in [`benchmarks/README.md`](benchmarks/README.md).

| Workload | Pages | `nochrome` Cold p50 / p95 (ms) | `nochrome` Warm p50 / p95 (ms) | Playwright Cold p50 / p95 (ms) | Playwright Warm p50 / p95 (ms) | WeasyPrint Docker Cold / Warm p50 (ms) | `nochrome` RSS / cgroup peak (MiB) | WeasyPrint cgroup peak (MiB) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1-page invoice (`1p`) | 1 | 7.30 / 7.87 | 2.24 / 2.36 | 501.44 / 516.27 | 50.54 / 53.16 | 559.72 / 396.00 | 24.92 / 16.24 | 135.00 |
| 5-page report (`5p`) | 5 | 9.80 / 10.16 | 4.57 / 5.21 | 524.49 / 577.47 | 59.94 / 62.85 | 3,072.97 / 2,808.31 | 25.55 / 15.93 | 284.64 |
| 20-page ledger (`20p`) | 19 (`nochrome`) / 20 (Chromium, WeasyPrint) | 64.11 / 65.98 | 47.91 / 52.65 | 548.78 / 638.18 | 91.79 / 99.60 | 4,892.42 / 4,787.89 | 61.09 / 53.43 | 399.08 |

Note on 5-page report: WeasyPrint emits `WARNING: Ignored word-break: keep-all` (unsupported value).

| Artifact | Uncompressed Size | Compressed (`.tar.gz`) | Notes |
|---|---:|---:|---|
| Host `[profile.tiny]` binary (`target/tiny/nochrome`) | 9.91 MiB (`10,388,608 B`) | 4.91 MiB (`5,144,186 B`) | LTO + `opt-level = "s"` + stripped |
| Docker `nochrome:slim` | 14.8 MB (`14,836,876 B`) | 5.4 MB (`5,396,426 B`) | Static musl binary + license notices on `scratch` |
| Docker `nochrome:kr` | 21 MB (`21,024,361 B`) | 7.81 MB (`7,810,553 B`) | Optional bundled-font image (`Pretendard` Regular/Bold + `JetBrains Mono`) |
| Docker `weasyprint` (`benchmarks/docker/weasyprint/Dockerfile`) | 538 MB (`538,336,748 B`) | - | `python:3.12-slim` + Pango/Cairo + `fonts-noto-cjk` |

</details>

## Why nochrome

- **Zero-browser speed and footprint.** Cold-starts in `7.30 ms`, renders warm invoices in `2.24 ms`, and packs into a `9.91 MiB` binary or a `14.8 MB` (`linux/arm64`) to `17.4 MB` (`linux/amd64`) `FROM scratch` container with no Chromium or Node.js runtime.
- **Modern CSS and Chrome parity.** Supports Flexbox, CSS Grid, Tailwind-style utilities, CSS variables, `@page` margin boxes, repeating `<thead>`/`<tfoot>`, and `@font-face` UTF-8 font subsetting, verified at `0.9865` mean MSSIM against Chromium 145.
- **Offline SSRF sandbox by default.** Blocks remote network fetches unless explicitly enabled, confines local assets to `--base-dir`, and rejects private, loopback, link-local, and CGNAT IPs on opt-in remote requests.
- **Embeddable Rust library and CLI.** Link `nochrome-core` directly in Rust services or stream `stdin` to `stdout` through the standalone CLI with `--json` diagnostics, `--strict` warning gates, and zero `unsafe` workspace code.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/JungHoonGhae/nochrome/main/install.sh | sh
```

[`install.sh`](install.sh) downloads the release archive for your OS and CPU (macOS or Linux, arm64 or x86_64), checks its SHA-256 sum, and installs `nochrome` to `~/.local/bin` without sudo; you can read it before you run it.

Or use Homebrew or Docker:

```sh
# Homebrew: macOS (Apple Silicon, Intel) and Linux (x86_64, arm64)
brew install JungHoonGhae/nochrome/nochrome

# Docker: GHCR image for linux/amd64 and linux/arm64
docker pull ghcr.io/junghoonghae/nochrome
```

**Coming soon on crates.io:** the crates are not published yet, so this command fails for now.

```sh
# crates.io: builds the `nochrome` binary from source
cargo install nochrome --locked
```

**From source:** build the latest `main` with a Rust toolchain.

```sh
cargo install --git https://github.com/JungHoonGhae/nochrome nochrome
```

## Quickstart

### CLI

```sh
# Render a local HTML file to report.pdf
nochrome report.html

# Specify output path, custom local fonts, and disable OS system font discovery
nochrome invoice.html out/invoice.pdf --font-dir ./fonts --no-system-fonts

# Stream stdin -> stdout with strict warnings and JSON diagnostics on stderr
cat invoice.html | nochrome - -o - --strict --json > invoice.pdf
```

Exit codes: `0` success, `1` render or I/O failure, `2` CLI usage / invalid option / TTY binary output refused, `3` `--strict` warning gate triggered.

### Docker (`--network=none`)

```sh
docker build -f docker/Dockerfile.slim -t nochrome:slim .

cat invoice.html | docker run --rm -i --network=none nochrome:slim - -o - --strict > invoice.pdf
```

[`docker/Dockerfile.slim`](docker/Dockerfile.slim) (`14.8 MB` on `linux/arm64`, `17.4 MB` on `linux/amd64`) ships the static musl binary on `FROM scratch` for use with `@font-face` or `--font-dir`. An optional pre-bundled font image is also available under [`docker/Dockerfile.kr`](docker/Dockerfile.kr) (`21 MB`).

### Rust crate

```rust
use nochrome_core::{Margins, PageSize, RenderOptions, Renderer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let renderer = Renderer::new()?;
    let options = RenderOptions::new()
        .with_page_size(PageSize::A4)
        .with_margins(Margins::uniform_mm(12.0))
        .with_strict(true);

    let output = renderer.render_html("<h1>Hello</h1>", &options)?;
    std::fs::write("out.pdf", &output.pdf)?;
    println!(
        "Rendered {} page(s) in {:.2} ms",
        output.report.page_count, output.report.stats.total_ms
    );
    Ok(())
}
```

Use `Renderer::with_config(RendererConfig::new()...)` for custom font directories or `ResourcePolicy` settings, and `renderer.render_file(path, &options)` to confine relative assets to the HTML directory. See [`docs/research/cli-and-crate-api.md`](docs/research/cli-and-crate-api.md) for the full API contract.

## Chrome parity

Verified against Playwright `1.58.2` (`Chromium 145.0.7632.6`) at `150 DPI` via `cargo xtask verify --cross-check-poppler --format json` (`final_verify.json`): **mean MSSIM `0.9865`** across 7 fixtures (**4/7** pass the `>= 0.9850` full gate, **7/7** pass exact page count, `MediaBox ±0.5 pt`, AA-tolerant pixel diff `<= 1.50%` with max `1.13%`, and `0` `U+FFFD` UTF-8 text extraction errors).

<details>
<summary><b>Per-fixture parity report &amp; known upstream limits</b></summary>

Gate criteria per page: exact page count, `MediaBox ±0.5 pt`, `MSSIM >= 0.9850`, AA-tolerant diff `<= 1.50%`, and `0` `U+FFFD` replacement characters (`hayro-0.9.0` primary rasterizer, `poppler-26.03.0` cross-check, `pdf-extract-0.12.1` + `pdftotext-26.03.0` text verification).

| Fixture | Pages | Render (ms) | PDF (B) | Hayro MSSIM (per page) | Hayro AA Diff % | Poppler MSSIM (per page) | Poppler AA Diff % | UTF-8 `U+FFFD` | Status |
|---|---:|---:|---:|---|---|---|---|---:|---|
| `01-tailwind-invoice` | 1 | 11.32 | 32,478 | `0.9937` | `0.24%` | `0.9921` | `0.16%` | 0 | `pass` |
| `02-korean-business-report` | 2 | 8.78 | 62,345 | `0.9566, 0.9780` | `1.13%, 0.54%` | `0.9570, 0.9784` | `1.07%, 0.55%` | 0 | `fail` (`SSIM`) |
| `03-multipage-table` | 3 | 16.33 | 63,996 | `0.9949, 0.9943, 0.9975` | `0.18%, 0.21%, 0.06%` | `0.9800, 0.9749, 0.9911` | `0.64%, 0.72%, 0.27%` | 0 | `pass` |
| `04-two-column-cv` | 1 | 4.36 | 30,963 | `0.9730` | `0.77%` | `0.9794` | `0.50%` | 0 | `fail` (`SSIM`) |
| `05-paged-media` | 3 | 3.60 | 27,494 | `0.9939, 0.9890, 0.9934` | `0.13%, 0.34%, 0.24%` | `0.9954, 0.9911, 0.9958` | `0.07%, 0.27%, 0.15%` | 0 | `pass` |
| `06-visual-styling-stress` | 1 | 4.10 | 70,545 | `0.9769` | `0.53%` | `0.9777` | `0.42%` | 0 | `fail` (`SSIM`) |
| `07-edge-cases-stress` | 2 | 4.31 | 26,374 | `0.9878, 0.9950` | `0.27%, 0.19%` | `0.9884, 0.9936` | `0.25%, 0.21%` | 0 | `pass` |

Verified root causes on the 3 fixtures below `0.9850` MSSIM:

- **`hayro-0.9.0` asymmetric hinting (`02`, `04`, `06`)**: `hayro` enables TrueType hinting by default when `cmap` and `OS/2` tables exist in a font (Chrome `golden.pdf`), shifting stems by ~0.5 px at 150 DPI, whereas `krilla`/`subsetter 0.2.6` strips `cmap` and `OS/2` so `hayro` renders candidate text unhinted. Under Poppler (`pdftoppm`), glyph scans at identical coordinates on `04-two-column-cv` align pixel-for-pixel.
- **`blitz-dom 0.3.0-beta.6` quantized inline block height (`02`, `04`)**: Parley layout inside `blitz-dom` runs with `quantize = true`, causing occasional `1 px` block-height rounding deltas on `<li>` items (`04-two-column-cv` and `02-korean-business-report`).
- **Offline fixture font substitution & shadow rings (`06`)**: `xtask verify` runs with `--no-system-fonts` against `tests/fixtures/_fonts/`, so `<code>` resolves to `JetBrains Mono` rather than Chromium's system `Courier`, alongside minor multi-ring Gaussian blur approximation deltas on `box-shadow`.

</details>

## Built with

| Layer | Stack |
|---|---|
| DOM & CSS | `blitz-dom` / `blitz-html` `0.3.0-beta.6` + `stylo 0.24.0` |
| Layout | `taffy 0.16` (Flexbox, CSS Grid, block, calc) |
| Text & fonts | `parley 0.13` + `fontique 0.13` + `wuff 0.2.10` + `skrifa 0.42` |
| Pagination | `nochrome-paginate` (`@page`, margin boxes, `break-*`, repeating `<thead>`) |
| PDF & SVG | `krilla 0.8.2` + `krilla-svg 0.8.1` (`usvg 0.47`) + `image 0.25` |
| Verification | `hayro 0.9.0` + `pdf-extract 0.12.1` + Poppler `26.03.0` (`xtask`) |

<details>
<summary><b>Workspace architecture (7 crates)</b></summary>

| Crate | Visibility | Role |
|---|---|---|
| `crates/nochrome-ir` | Internal (published for `nochrome-core`) | Pure Rust layout and pagination IR (`LayoutDocument`, `PaginatedDocument`, `FontBlobRef`) with zero upstream engine dependencies |
| `crates/nochrome-layout` | Internal (published for `nochrome-core`) | Adapter boundary to `blitz-dom`/`blitz-html` `0.3.0-beta.6`, `stylo 0.24.0`, `taffy 0.16`, `parley 0.13`, `fontique 0.13`, and `wuff 0.2.10` |
| `crates/nochrome-paginate` | Internal (published for `nochrome-core`) | `@page` sizing/margins/margin boxes (`@top-*`, `@bottom-*`), `break-*`/`orphans`/`widows`, repeating `<thead>`, `<tfoot>`, and collapsed border resolution |
| `crates/nochrome-pdf` | Internal (published for `nochrome-core`) | Adapter boundary to `krilla 0.8.2` + `krilla-svg 0.8.1` (`usvg 0.47`), zero-copy `Arc` font sharing, and `fvar`/`avar` variable font instantiation |
| `crates/nochrome-core` | Public library | Deep facade exposing `Renderer`, `RendererConfig`, `RenderOptions`, `ResourcePolicy`, `ResourceLoader`, `RenderOutput`, and `RenderError` |
| `crates/nochrome-cli` | Public package and binary (`nochrome`) | CLI frontend with stdin/stdout `-` streaming, TTY guards, `--json` diagnostics, `--strict` mode, and exit codes `0..=3` |
| `xtask` | Dev tool (`publish = false`) | Chromium baseline verification (`hayro` + Poppler cross-check) and text integrity checks |

</details>

<details>
<summary><b>Offline SSRF sandbox rules</b></summary>

- **Offline by default (`ResourcePolicy::offline()`)**: Blocks all `http://` and `https://` fetches unless `--allow-remote` or `ResourcePolicy::allow_remote()` / `allow_hosts(...)` is enabled.
- **Canonical `--base-dir` confinement**: Local `file://` and relative assets are canonicalized and confined to `base_dir` (or the HTML file's canonical parent for `render_file`), blocking `..` traversal, sibling-prefix escapes, and dangling symlinks. Standard input (`-` / `render_html` without `base_dir`) denies all local file reads.
- **SSRF protection on opt-in remote fetches**: Rejects loopback, RFC-1918 private, link-local (`169.254.0.0/16`, `fe80::/10`), and CGNAT (`100.64.0.0/10`) IP addresses without connecting, validates redirects against the same rules unless `--allow-private-ips` is set, and enforces per-asset/total size caps and timeouts.
- **Safety lints & minimal runtime attack surface**: Workspace crates forbid `unsafe_code`, prevent `stdout` logging pollution, and drop `libfontconfig` dynamic C dependencies (`nochrome:slim` runs in an empty `scratch` container).

See [`docs/research/font-resolution-and-subsetting.md`](docs/research/font-resolution-and-subsetting.md) for resource-loading and font discovery details.

</details>

<details>
<summary><b>v0.1 scope &amp; honest limitations</b></summary>

- **Static HTML + CSS print scope only**: No JavaScript engine or client-side DOM execution; JS-rendered dashboards or client-side charting libraries must be pre-rendered to static HTML/SVG first.
- **Supported CSS surface**: Flexbox, CSS Grid, CSS variables, `calc()`, `@font-face` (`TTF`/`OTF`/`TTC`/`WOFF`/`WOFF2` + variable axes), `@page` (`size`, `margin`, `:first`, `@top-*`/`@bottom-*`, `counter(page)`/`counter(pages)`), `break-before`/`break-after`/`break-inside`, `orphans`/`widows`, `table` (`border-collapse`, repeating `<thead>`, `<tfoot>`), linear/radial/oklch gradients, `border-radius`, layered `box-shadow`, `opacity`, 2D `transform`, `overflow: hidden` clipping, inline SVG, and raster PNG/JPEG/GIF/WebP images.
- **Excluded in v0.1**: JavaScript runtime, CSS animations/transitions/filters (`filter`, `backdrop-filter`), multi-column layout (`column-count`), interactive PDF forms (`AcroForm`), tagged PDF/UA accessibility trees, and default dictionary segmentation for Thai/Khmer (available behind optional `--features complex-scripts`).
- **CFF (`OTF`) text extraction edge case**: In Poppler `pdftotext`, `OTF` CFF (`CID Type 0C`) subsets at inline style boundaries (observed with bundled `Pretendard` `.otf` around inline `<code>` elements) can repeat adjacent trailing characters during copy/extract, whereas TrueType (`TTF`) fonts (`Noto Sans KR`, `Inter`, `JetBrains Mono`) extract cleanly across all 7 verified fixtures with `0` `U+FFFD`.

</details>

## Contributing

Issues and pull requests are welcome: bug fixes, CSS features, benchmarks, or docs. Start with [CONTRIBUTING.md](CONTRIBUTING.md), join [Discussions](https://github.com/JungHoonGhae/nochrome/discussions), or pick up a [good first issue](https://github.com/JungHoonGhae/nochrome/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22); we follow a [Code of Conduct](CODE_OF_CONDUCT.md).

<a href="https://github.com/JungHoonGhae/nochrome/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=JungHoonGhae/nochrome&columns=20" alt="Contributors" />
</a>

## Security

Found a vulnerability? Report it privately through [GitHub Security Advisories](https://github.com/JungHoonGhae/nochrome/security/advisories/new), not a public issue, so we can fix it first. Details in [SECURITY.md](SECURITY.md).

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

`cargo metadata` and [`deny.toml`](deny.toml) audits verify **0** GPL, AGPL, or LGPL runtime dependencies, and compiled binaries statically link **14** unmodified `MPL-2.0` Servo/Stylo/CSS crates under MPL-2.0 Sections 1.7 and 3.3 (`stylo_taffy` is `MIT OR Apache-2.0 OR MPL-2.0`). Full dependency tables and asset attributions live in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) and `nochrome --notices`.

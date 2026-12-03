# `pagination-spike` (Ticket #4 Prototype)

Isolated throwaway prototype validating the core `nochrome` HTML+CSS→PDF pipeline (`blitz-dom 0.3.0-beta.6` + `blitz-html 0.3.0-beta.6` + `krilla 0.8.2` + `krilla-svg 0.8.1`) without `blitz-paint` or `anyrender`.

See [docs/prototypes/pagination-spike.md](../../docs/prototypes/pagination-spike.md) for the full architectural report and measurements.

## Quick Run

```bash
cd spikes/pagination-spike

# Default build (blitz-dom `svg` feature OFF, single `usvg 0.47` via krilla-svg)
cargo check
cargo build --release

# Render the 3-page Tailwind/OKLCH/Korean/SVG/Table report fixture
./target/release/pagination-spike fixtures/report.html /tmp/nochrome-spike.pdf --print-only

# Render with screen -> @media print transition probe enabled
./target/release/pagination-spike fixtures/report.html /tmp/nochrome-spike.pdf

# Render the orphan-header & paragraph line-split edge-case fixture
./target/release/pagination-spike fixtures/orphan-header.html /tmp/nochrome-orphan.pdf --print-only

# Compare against blitz-dom `svg` feature ON (pulls duplicate usvg 0.50)
cargo check --features blitz-svg
cargo build --release --features blitz-svg
```

## Chrome Baseline & Verification Tools

```bash
# Playwright Headless Chrome baseline (requires Playwright installed)
node scripts/chrome-baseline.mjs fixtures/report.html /tmp/chrome-spike.pdf
node scripts/chrome-baseline.mjs fixtures/orphan-header.html /tmp/chrome-orphan.pdf

# Inspect page size, fonts, UTF-8 /ToUnicode text, and 150 DPI rasters
pdfinfo /tmp/nochrome-spike.pdf
pdffonts /tmp/nochrome-spike.pdf
pdftotext /tmp/nochrome-spike.pdf -
pdftoppm -png -r 150 /tmp/nochrome-spike.pdf /tmp/nochrome-page
```

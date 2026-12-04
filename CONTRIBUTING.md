# Contributing to nochrome

Thanks for wanting to help. This document covers how to get the project running, what
the architecture seams and code conventions are, and how a change gets merged.

By participating you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).

## Before you start

- **Bug**: open an issue with the **Bug report** template, or comment on an existing one.
- **Feature**: open an issue with the **Feature request** template first. Agreeing on the
  behaviour before the code is written saves a rewrite.
- **HTML/CSS parity gap**: open an issue with the **HTML/CSS parity gap** template
  including a minimal HTML/CSS snippet and expected Chrome vs `nochrome` output.
- **Small fixes** (typos, broken links, obvious one-liners) can go straight to a pull
  request without an issue.
- **Questions and ideas**: use
  [GitHub Discussions](https://github.com/JungHoonGhae/nochrome/discussions) instead of
  opening an issue.
- Look for issues labelled `good first issue` if you want a place to start.

## Development setup

### Requirements

- **Rust `1.92+`** (Edition 2024). Install via `rustup` with `rustfmt` and `clippy`.
- **Optional parity-oracle tools** (only needed for `cargo xtask verify`):
  - Node.js and Playwright (`npm install playwright && npx playwright install chromium`,
    or set `PLAYWRIGHT_MODULE` to an existing Playwright installation) for generating
    Chromium golden baselines.
  - Poppler utilities (`pdftoppm`, `pdftotext`, `pdfinfo`, `pdffonts`) for
    `--cross-check-poppler` and text-extraction cross-checks (`brew install poppler` on
    macOS, `sudo apt-get install poppler-utils` on Debian/Ubuntu).

### Commands

Run these from the repository root:

```bash
# Download and SHA-256 verify pinned static TTF fixture fonts into tests/fixtures/_fonts/
cargo xtask fetch-fonts

# Format, lint, and run workspace tests
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Run Chromium pixel-diff parity verification (all fixtures or a single fixture)
cargo xtask verify
cargo xtask verify --fixture 01-tailwind-invoice --cross-check-poppler
```

If you have `cargo-deny` installed, you can also run the license and ban check locally:

```bash
cargo deny check licenses bans sources
```

## Project layout and architecture seams

```text
crates/nochrome-ir        Pure Rust layout and pagination IR (LayoutDocument, PaginatedDocument, FontBlobRef) with zero upstream engine dependencies
crates/nochrome-layout    Adapter boundary isolating blitz-dom, blitz-html, stylo, taffy, parley, fontique, and wuff
crates/nochrome-paginate  CSS Paged Media pagination (@page, margin boxes, break-*, orphans/widows, repeating thead/tfoot, collapsed borders)
crates/nochrome-pdf       Adapter boundary isolating krilla, krilla-svg, usvg, skrifa, and read-fonts
crates/nochrome-core      Public Rust library facade (Renderer, RendererConfig, RenderOptions, ResourcePolicy, ResourceLoader, RenderOutput, RenderError)
crates/nochrome-cli       Public CLI package and binary (nochrome) with stdin/stdout - streaming, TTY guards, --json diagnostics, --strict mode, and exit codes 0..=3
xtask                     Workspace dev tool isolating hayro, image-compare, and pdf-extract for Chrome pixel-diff verification
```

Pipeline dependency direction is:

```text
nochrome (CLI) -> nochrome-core -> {nochrome-layout, nochrome-paginate, nochrome-pdf} -> nochrome-ir
```

Respect these crate isolation boundaries:

- Never import `blitz_dom`, `stylo`, `taffy`, or `parley` outside `nochrome-layout`.
- Never import `krilla` or `usvg` outside `nochrome-pdf`.
- Keep `hayro` confined to `xtask`; never pull it into the `nochrome` CLI or runtime crates.
- Never introduce `anyrender`, `blitz-paint`, `accesskit`, `openssl`/`openssl-sys`, or
  `yeslogic-fontconfig-sys`. CI enforces these boundaries via `cargo tree` and
  [deny.toml](deny.toml).

## Code conventions

- **Workspace lints**: `unsafe_code = "forbid"` across all crates. Clippy denies
  `print_stdout`, `print_stderr`, and `dbg_macro` so binary PDF stdout streaming is never
  polluted.
- **Tests**: add unit or integration tests for every new slice, layout/pagination rule,
  or bug fix. Run `cargo xtask verify` when changing layout, pagination, or visual
  rendering.
- **Licensing and dependencies**: zero `GPL`, `AGPL`, or `LGPL` runtime crates. All new
  dependencies must pass [deny.toml](deny.toml) (`MIT OR Apache-2.0` compatible); update
  [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) whenever third-party notices change.
- **English throughout**: keep all code, comments, and user-facing strings in English.

## Pull requests

1. Branch off `main`: `git checkout -b feat/short-description`.
2. Keep the change focused: one concern per pull request.
3. Use a [Conventional Commits](https://www.conventionalcommits.org/) pull request title:
   `feat(layout): ...`, `fix(pdf): ...`, `improvement(cli): ...`, `docs: ...`,
   `refactor: ...`, `chore: ...`.
   Accepted types are `feat`, `improvement`, `fix`, `docs`, `refactor`, `perf`, `test`,
   `build`, `ci`, `chore`, and `revert`, with an optional scope and a lowercase subject
   (enforced by `.github/workflows/pr-title.yml`).
4. Before pushing, make sure these pass:

   ```bash
   cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
   ```

5. Fill in the pull request template, link related issues (`Closes #123`), and attach
   side-by-side diffs from `target/verify/` when changing visual parity or layout.
6. CI (`Verify`, `Licenses & bans`, and `Validate conventional title`) must be green
   before review.

## Licensing

`nochrome` is dual-licensed under the [MIT License](LICENSE-MIT) or the
[Apache License, Version 2.0](LICENSE-APACHE), at your option.

**No CLA is required.** Any contribution intentionally submitted for inclusion in this
repository by you is dual-licensed under `MIT OR Apache-2.0` (inbound equals outbound,
as defined in Section 5 of the Apache-2.0 license), without any additional terms or
conditions.

# nochrome — Agent Guide

## Mission

`nochrome` is a zero-Chrome, pure-Rust HTML + modern CSS (Flexbox, Grid, Tailwind) to PDF engine targeting sub-50ms rendering, a ~15MB single binary / Docker image, `@page` pagination, and CJK/Korean + webfont fidelity verified against Headless Chrome.

## Licensing

Dual-licensed under `MIT OR Apache-2.0`. All direct and transitive dependencies introduced into the runtime must be verified compatible with `MIT OR Apache-2.0` (flag any copyleft or weak-copyleft crates such as GPL/AGPL/LGPL/MPL-2.0 explicitly during research/design).

## Wayfinding Operations (Canonical Tracker: GitHub Issues)

- **Canonical tracker**: `JungHoonGhae/nochrome` GitHub Issues.
- **Map issue**: labelled `wayfinder:map` (open map issue).
- **Decision tickets**: GitHub sub-issues of the map, each labelled with one of:
  - `wayfinder:research`
  - `wayfinder:prototype`
  - `wayfinder:grilling`
  - `wayfinder:task`
- **Claiming a ticket**: assign the issue (`gh issue edit <n> --add-assignee @me`) before starting work.
- **Blocking dependencies**: managed via GitHub native issue dependencies (`blocked_by`).
- **Research & prototype artifacts**: commit durable markdown reports under `docs/research/` or `docs/prototypes/` and link them from the ticket resolution comment rather than pasting large dumps into the map.
- **Map hygiene**: keep the `wayfinder:map` issue as a low-resolution index (one-line gist + link per closed ticket under `## Decisions so far`).

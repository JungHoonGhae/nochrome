<!--
Title format: type(scope): summary, e.g. feat(layout): support grid auto-flow
Accepted types: feat, improvement, fix, docs, refactor, perf, test, build, ci, chore, revert.
Scope is optional; subject must start with a lowercase letter. See CONTRIBUTING.md.
-->

## What

<!-- What this change does, in one or two sentences. -->

## Why

<!-- The problem it solves. Link the issue: Closes #123 -->

## How to test

<!-- Steps a reviewer can follow to see it working. -->

## Checklist

- [ ] `cargo fmt --check` passes
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes
- [ ] `cargo test --workspace` passes
- [ ] Rendering or layout changed: `cargo xtask verify` ran and diffs were checked
- [ ] Crate isolation boundaries respected and `deny.toml` checks pass
- [ ] Docs updated if user-facing flags, behaviour, or architecture changed

## Visual Diff / Screenshots

<!-- For layout, pagination, or visual parity changes, attach side-by-side diffs from target/verify/. -->

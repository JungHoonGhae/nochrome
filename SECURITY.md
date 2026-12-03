# Security Policy

## Supported versions

`nochrome` is under active pre-1.0 development. Security fixes are applied to `main` and
shipped in the next release tag. There is no backporting to older tags yet.

## Reporting a vulnerability

**Do not open a public issue for a security problem.**

Report it privately through GitHub Security Advisories:

<https://github.com/JungHoonGhae/nochrome/security/advisories/new>

Include:

- what the problem is and what an attacker can do with it,
- a minimal HTML/CSS sample, CLI invocation, or proof of concept to reproduce it,
- the version, Docker image tag, or commit SHA you tested,
- how `nochrome` is deployed or invoked, if relevant.

You will receive an acknowledgement within 72 hours and an assessment within 7 days. Once
a fix is released, the advisory is published and you are credited unless you ask not to
be.

Please allow reasonable time for a fix before disclosing publicly.

## Scope

In scope:

- the `nochrome` CLI (`crates/nochrome-cli`),
- the `nochrome-core` library and internal workspace crates (`nochrome-ir`,
  `nochrome-layout`, `nochrome-paginate`, `nochrome-pdf`),
- `ResourcePolicy` offline defaults, `--base-dir` path-confinement checks, and SSRF
  protections on remote fetches,
- the container build definitions (`docker/Dockerfile.slim` and `docker/Dockerfile.kr`).

Out of scope:

- vulnerabilities in third-party dependencies that have no exploitable path in `nochrome`
  (report those upstream),
- findings that require an already compromised host,
- behaviours that occur only when `--allow-private-ips` is explicitly enabled,
- denial of service through raw request volume when callers omit size or timeout limits.

## Untrusted HTML hardening checklist

When rendering HTML or CSS from untrusted or multi-tenant sources:

- **Keep the offline default**: `ResourcePolicy::offline()` (`RemoteAccess::Deny`, the
  CLI default) blocks all `http://` and `https://` requests. If remote assets are
  required, prefer `--allow-host <HOST>` (or `ResourcePolicy::allow_hosts(...)`) over
  `--allow-remote`.
- **Confine local file access with `--base-dir`**: local `file://` and relative assets
  are canonicalized and confined to `base_dir` (or the HTML file's canonical parent for
  `render_file`), blocking `..` traversal, sibling-prefix escapes, and symlinks pointing
  outside the sandbox. Standard input (`-`) and `Renderer::render_html` without
  `base_dir` deny all local file reads.
- **Never pass `--allow-private-ips` on untrusted HTML**: keep SSRF protection active so
  loopback, RFC-1918 private, link-local (`169.254.0.0/16`, `fe80::/10`), and CGNAT
  (`100.64.0.0/10`) addresses remain blocked across initial requests and HTTP redirects.
- **Enable `--strict`**: fail closed with exit code `3` whenever any policy violation
  or missing glyph warning occurs.
- **Bound timeouts and asset sizes**: configure `--timeout-ms` and `--max-asset-mb`
  (or `ResourcePolicy` limits) conservatively for multi-tenant workloads.
- **Run containers with `--network=none`**: execute containerized jobs offline with a
  read-only filesystem and explicit resource limits:

  ```bash
  cat input.html | docker run --rm -i --network=none --read-only nochrome:kr - -o - --strict > output.pdf
  ```

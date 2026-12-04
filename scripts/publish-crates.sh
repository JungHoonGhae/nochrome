#!/usr/bin/env bash
# Publish the nochrome crates to crates.io in dependency order.
#
#   scripts/publish-crates.sh --dry-run   package and verify every crate, upload nothing
#   scripts/publish-crates.sh             publish (needs `cargo login` or CARGO_REGISTRY_TOKEN)
#
# Crates whose current version is already on crates.io are skipped, so the script
# can be re-run after a partial publish. crates.io lets an account publish 5 new
# crates in a burst and then 1 more every 10 minutes: on a first release, if the
# last crate is rejected with HTTP 429, wait 10 minutes and run the script again.
set -euo pipefail

# Dependency order: each crate depends only on crates listed before it.
CRATES=(
  nochrome-ir
  nochrome-layout
  nochrome-paginate
  nochrome-pdf
  nochrome-core
  nochrome-cli
)

dry_run=false
case "${1:-}" in
  --dry-run) dry_run=true ;;
  "") ;;
  *)
    echo "usage: $0 [--dry-run]" >&2
    exit 2
    ;;
esac

cd "$(dirname "$0")/.."

crate_version() {
  local id
  id="$(cargo pkgid -p "$1")"
  printf '%s\n' "${id##*[#@]}"
}

# Succeeds when the crates.io index already lists this version of the crate.
is_published() {
  local crate="$1" version="$2" response status
  response="$(curl -sS -w '\n%{http_code}' "https://index.crates.io/${crate:0:2}/${crate:2:2}/${crate}")" || {
    echo "error: could not reach the crates.io index" >&2
    exit 1
  }
  status="${response##*$'\n'}"
  case "${status}" in
    200) grep -qF "\"vers\":\"${version}\"" <<<"${response}" ;;
    404) return 1 ;;
    *)
      echo "error: the crates.io index returned HTTP ${status} for ${crate}" >&2
      exit 1
      ;;
  esac
}

args=()
for crate in "${CRATES[@]}"; do
  version="$(crate_version "${crate}")"
  if is_published "${crate}" "${version}"; then
    echo "skip: ${crate} ${version} is already on crates.io"
  else
    args+=(--package "${crate}")
  fi
done

if [ "${#args[@]}" -eq 0 ]; then
  echo "Nothing to publish."
  exit 0
fi

if "${dry_run}"; then
  args+=(--dry-run)
fi

# One invocation: Cargo packages and verifies every selected crate before uploading
# any, resolving the ones not on crates.io yet from a local overlay. It then uploads
# them in dependency order, waiting for each crate to reach the index before it
# uploads the crates that depend on it.
cargo publish "${args[@]}"

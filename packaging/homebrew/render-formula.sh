#!/usr/bin/env bash
# Fill nochrome.rb.tmpl from a release's SHA256SUMS.txt and print the formula.
#
#   packaging/homebrew/render-formula.sh <version> <SHA256SUMS.txt> > nochrome.rb
#
# The release workflow attaches the result to each GitHub release as nochrome.rb.
# To render it by hand for a published release:
#   gh release download v0.1.1 --repo JungHoonGhae/nochrome --pattern SHA256SUMS.txt
#   packaging/homebrew/render-formula.sh 0.1.1 SHA256SUMS.txt > Formula/nochrome.rb
set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "usage: $0 <version> <SHA256SUMS.txt>" >&2
  exit 2
fi

version="${1#v}"
sums="$2"
template="$(dirname "$0")/nochrome.rb.tmpl"

if ! [[ "${version}" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$ ]]; then
  echo "error: '$1' is not a release version such as 0.1.1" >&2
  exit 1
fi

# Prints the sha256 that the checksums file lists for nochrome-<target>.tar.gz.
sha_for() {
  local file="nochrome-$1.tar.gz" sha
  sha="$(awk -v f="${file}" '$2 == f || $2 == "*" f { print $1 }' "${sums}")"
  if ! [[ "${sha}" =~ ^[0-9a-f]{64}$ ]]; then
    echo "error: ${sums} has no sha256 for ${file}" >&2
    exit 1
  fi
  printf '%s\n' "${sha}"
}

mac_arm="$(sha_for aarch64-apple-darwin)"
mac_intel="$(sha_for x86_64-apple-darwin)"
linux_arm="$(sha_for aarch64-unknown-linux-musl)"
linux_intel="$(sha_for x86_64-unknown-linux-musl)"

formula="$(sed \
  -e "s/@VERSION@/${version}/g" \
  -e "s/@SHA256_AARCH64_APPLE_DARWIN@/${mac_arm}/g" \
  -e "s/@SHA256_X86_64_APPLE_DARWIN@/${mac_intel}/g" \
  -e "s/@SHA256_AARCH64_UNKNOWN_LINUX_MUSL@/${linux_arm}/g" \
  -e "s/@SHA256_X86_64_UNKNOWN_LINUX_MUSL@/${linux_intel}/g" \
  "${template}")"

if grep -q '@[A-Z0-9_]*@' <<<"${formula}"; then
  echo "error: ${template} has a placeholder this script does not fill" >&2
  exit 1
fi

printf '%s\n' "${formula}"

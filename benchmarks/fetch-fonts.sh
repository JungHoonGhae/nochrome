#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="${1:-${ROOT_DIR}/target/bench-fonts}"

PRETENDARD_URL="https://github.com/orioncactus/pretendard/releases/download/v1.3.9/Pretendard-1.3.9.zip"
PRETENDARD_SHA256="04be351a74d6bf7d60c480a3087e51d185485d35a52023142af1df19eb8c428a"
JETBRAINS_URL="https://github.com/JetBrains/JetBrainsMono/releases/download/v2.304/JetBrainsMono-2.304.zip"
JETBRAINS_SHA256="6f6376c6ed2960ea8a963cd7387ec9d76e3f629125bc33d1fdcd7eb7012f7bbf"

mkdir -p "${OUT_DIR}"

if [ -f "${OUT_DIR}/Pretendard-Regular.ttf" ] \
    && [ -f "${OUT_DIR}/Pretendard-Bold.ttf" ] \
    && [ -f "${OUT_DIR}/JetBrainsMono-Regular.ttf" ] \
    && [ -f "${OUT_DIR}/JetBrainsMono-Bold.ttf" ]; then
    exit 0
fi

sha256_check() {
    local expected="$1"
    local file="$2"
    if command -v sha256sum >/dev/null 2>&1; then
        echo "${expected}  ${file}" | sha256sum -c - >/dev/null
    else
        echo "${expected}  ${file}" | shasum -a 256 -c - >/dev/null
    fi
}

DL_DIR="${ROOT_DIR}/target/bench-dl"
mkdir -p "${DL_DIR}"

if [ ! -f "${DL_DIR}/Pretendard-1.3.9.zip" ] || ! sha256_check "${PRETENDARD_SHA256}" "${DL_DIR}/Pretendard-1.3.9.zip"; then
    curl -fsSL -o "${DL_DIR}/Pretendard-1.3.9.zip" "${PRETENDARD_URL}"
    sha256_check "${PRETENDARD_SHA256}" "${DL_DIR}/Pretendard-1.3.9.zip"
fi

if [ ! -f "${DL_DIR}/JetBrainsMono-2.304.zip" ] || ! sha256_check "${JETBRAINS_SHA256}" "${DL_DIR}/JetBrainsMono-2.304.zip"; then
    curl -fsSL -o "${DL_DIR}/JetBrainsMono-2.304.zip" "${JETBRAINS_URL}"
    sha256_check "${JETBRAINS_SHA256}" "${DL_DIR}/JetBrainsMono-2.304.zip"
fi

unzip -qo -j "${DL_DIR}/Pretendard-1.3.9.zip" \
    "public/static/alternative/Pretendard-Regular.ttf" \
    "public/static/alternative/Pretendard-Bold.ttf" \
    -d "${OUT_DIR}"
unzip -p "${DL_DIR}/Pretendard-1.3.9.zip" "LICENSE.txt" > "${OUT_DIR}/PRETENDARD-OFL.txt"

unzip -qo -j "${DL_DIR}/JetBrainsMono-2.304.zip" \
    "fonts/ttf/JetBrainsMono-Regular.ttf" \
    "fonts/ttf/JetBrainsMono-Bold.ttf" \
    -d "${OUT_DIR}"
unzip -p "${DL_DIR}/JetBrainsMono-2.304.zip" "OFL.txt" > "${OUT_DIR}/JETBRAINSMONO-OFL.txt"

#!/bin/sh
# Install the nochrome command-line tool from a GitHub release:
#
#   curl -fsSL https://raw.githubusercontent.com/JungHoonGhae/nochrome/main/install.sh | sh
#
# or, without curl:
#
#   wget -qO- https://raw.githubusercontent.com/JungHoonGhae/nochrome/main/install.sh | sh
#
# It picks the release archive for this OS and CPU (macOS or Linux, arm64 or
# x86_64), checks it against the release's SHA256SUMS.txt, and copies the
# nochrome binary into ~/.local/bin. It never runs sudo and does not edit
# shell startup files.
#
# Settings, given to sh rather than to curl:
#
#   NOCHROME_VERSION      release to install, such as 0.1.1 (default: latest)
#   NOCHROME_INSTALL_DIR  directory for the binary (default: ~/.local/bin)
#
#   curl -fsSL https://raw.githubusercontent.com/JungHoonGhae/nochrome/main/install.sh | NOCHROME_VERSION=0.1.1 sh
#
# Everything runs inside main, which the last line calls, so a download that
# stops partway runs nothing.

set -eu

REPO=JungHoonGhae/nochrome

main() {
    detect_target
    has curl || has wget || err "need curl or wget to download nochrome."
    has tar || err "need tar to unpack the release archive."
    has sha256sum || has shasum || has openssl ||
        err "need sha256sum, shasum or openssl to verify the download."

    version=${NOCHROME_VERSION:-latest}
    version=${version#v}
    case $version in
        latest) base=https://github.com/$REPO/releases/latest/download ;;
        '' | *[!0-9A-Za-z.-]*) err "NOCHROME_VERSION=$NOCHROME_VERSION is not a version such as 0.1.1." ;;
        *) base=https://github.com/$REPO/releases/download/v$version ;;
    esac

    install_dir=${NOCHROME_INSTALL_DIR:-}
    if [ -z "$install_dir" ]; then
        [ -n "${HOME:-}" ] || err "HOME is not set; set NOCHROME_INSTALL_DIR to the directory to install into."
        install_dir=$HOME/.local/bin
    fi
    mkdir -p "$install_dir" || err "could not create $install_dir."
    install_dir=$(CDPATH='' cd "$install_dir" && pwd)

    trap cleanup EXIT
    trap 'exit 129' HUP
    trap 'exit 130' INT
    trap 'exit 143' TERM
    staged=$(mktemp "$install_dir/.nochrome.XXXXXX") ||
        err "cannot write to $install_dir; set NOCHROME_INSTALL_DIR to a directory you own."
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/nochrome-install.XXXXXX") ||
        err "could not create a temporary directory."

    archive=nochrome-$target.tar.gz
    say "Downloading $base/$archive"
    download "$base/$archive" "$tmp/$archive" || download_failed "$base/$archive"
    download "$base/SHA256SUMS.txt" "$tmp/SHA256SUMS.txt" || download_failed "$base/SHA256SUMS.txt"

    expected=$(awk -v name="$archive" '$2 == name || $2 == "*" name { print $1; exit }' "$tmp/SHA256SUMS.txt")
    [ -n "$expected" ] || err "SHA256SUMS.txt lists no checksum for $archive; nothing was installed."
    actual=$(sha256_of "$tmp/$archive")
    [ -n "$actual" ] || err "could not compute the SHA-256 of $archive; nothing was installed."
    [ "$actual" = "$expected" ] ||
        err "SHA-256 mismatch for $archive (expected $expected, got $actual); nothing was installed."
    say "Verified the SHA-256 checksum against SHA256SUMS.txt"

    tar -xzf "$tmp/$archive" -C "$tmp"
    cp "$tmp/nochrome-$target/nochrome" "$staged"
    chmod 755 "$staged"
    mv -f "$staged" "$install_dir/nochrome"
    say "Installed $install_dir/nochrome"

    found=$(command -v nochrome || true)
    case ":${PATH:-}:" in
        *":$install_dir:"*)
            if [ "$found" != "$install_dir/nochrome" ]; then
                say ""
                say "$found comes first on your PATH, so \`nochrome\` runs that copy."
            fi
            ;;
        *) path_hint ;;
    esac

    say ""
    "$install_dir/nochrome" --version || err "installed $install_dir/nochrome, but it does not run here."
    if [ "$found" = "$install_dir/nochrome" ]; then
        cmd=nochrome
    else
        cmd=$install_dir/nochrome
    fi
    say "Next: echo '<h1>Hello</h1>' | $cmd - hello.pdf"
}

# Sets target to the Rust target triple of the release archive for this machine.
detect_target() {
    os=$(uname -s)
    cpu=$(uname -m)
    case $os in
        Darwin)
            # A shell under Rosetta reports x86_64 on Apple silicon; install the native build.
            if [ "$cpu" = x86_64 ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ]; then
                cpu=arm64
            fi
            os_part=apple-darwin
            ;;
        Linux) os_part=unknown-linux-musl ;;
        *) unsupported ;;
    esac
    case $cpu in
        arm64 | aarch64) target=aarch64-$os_part ;;
        x86_64 | amd64) target=x86_64-$os_part ;;
        *) unsupported ;;
    esac
}

unsupported() {
    {
        printf 'error: no prebuilt nochrome binary for %s %s.\n' "$os" "$cpu"
        printf 'Release binaries cover macOS and Linux on arm64 and x86_64. Other ways to run nochrome:\n'
        printf '  Docker, on an arm64 or x86_64 machine:\n'
        printf '    docker run --rm -i ghcr.io/junghoonghae/nochrome - - < page.html > page.pdf\n'
        printf '  From source, with a Rust toolchain:\n'
        printf '    cargo install --git https://github.com/%s nochrome\n' "$REPO"
        case $os in
            MINGW* | MSYS* | CYGWIN*) printf '  On Windows, you can also run this script inside WSL.\n' ;;
        esac
    } >&2
    exit 1
}

download() {
    if has curl; then
        curl --proto '=https' --fail --silent --show-error --location --retry 3 --output "$2" "$1"
    else
        wget -q -O "$2" "$1"
    fi
}

download_failed() {
    if [ "$version" = latest ]; then
        err "could not download $1."
    fi
    err "could not download $1. Check that v$version is listed at https://github.com/$REPO/releases (this script installs 0.1.1 and later)."
}

sha256_of() {
    if has sha256sum; then
        sha256sum "$1" | awk '{ print $1 }'
    elif has shasum; then
        shasum -a 256 "$1" | awk '{ print $1 }'
    else
        openssl dgst -sha256 "$1" | awk '{ print $NF }'
    fi
}

# Prints the line that puts the install directory on PATH for the user's login shell.
path_hint() {
    dir=$install_dir
    if [ -n "${HOME:-}" ]; then
        case $dir in "$HOME"/*) dir=\$HOME/${dir#"$HOME"/} ;; esac
    fi
    line="export PATH=\"$dir:\$PATH\""
    case ${SHELL:-} in
        */fish) rc=.config/fish/config.fish line="fish_add_path $dir" ;;
        */zsh) rc=.zshrc ;;
        */bash) if [ "$os" = Darwin ]; then rc=.bash_profile; else rc=.bashrc; fi ;;
        *) rc=.profile ;;
    esac
    say ""
    say "$install_dir is not on your PATH. Add this line to ~/$rc, then open a new terminal:"
    say ""
    say "    $line"
}

cleanup() {
    if [ -n "${staged:-}" ]; then rm -f "$staged"; fi
    if [ -n "${tmp:-}" ]; then rm -rf "$tmp"; fi
}

say() {
    printf '%s\n' "$*"
}

err() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

has() {
    command -v "$1" >/dev/null 2>&1
}

main "$@"

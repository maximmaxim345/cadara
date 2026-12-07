#!/usr/bin/env bash
# Prebuilt OpenCASCADE for CI and local builds, see ci/occt-fork/README.md.
#
#   ci/occt-prebuilt.sh tag                        prints the release tag in the fork
#   ci/occt-prebuilt.sh fetch [TARGET]             unpacks the archive ci/occt-prebuilt.sha256 pins
#                                                  and sets CADARA_OCCT_PREBUILT, else does nothing
#   ci/occt-prebuilt.sh setup                      unpacks the pinned archives of the host and wasm
#                                                  into the user cache, and has cargo use the host one
#   ci/occt-prebuilt.sh path [TARGET]              prints the archive setup unpacked, or nothing
#   ci/occt-prebuilt.sh pack TARGET BUILD_DIR OUT  packs a finished OpenCASCADE build into OUT
#
# TARGET defaults to the host of rustc. Archives are named by ci/occt-key.sh.
set -euo pipefail
cd "$(dirname "$0")/.."

REPOSITORY=maximmaxim345/cadara-occt
PINS=ci/occt-prebuilt.sha256
CONFIG=.cargo/config.toml
CONFIG_HEADER="# Written by \`cargo make setup\`, which replaces this file."

target=${2:-}
if [ -z "$target" ]; then
    target=$(rustc -vV | sed -n 's/^host: //p')
fi
commit=$(tr -d '[:space:]' < crates/occara/occt_commit_hash.lock)
stem=$(ci/occt-key.sh "$target")
tag="cadara-occt-$(echo "$stem" | cut -d- -f2,3)"

warn() {
    if [ -n "${GITHUB_ACTIONS:-}" ]; then echo "::warning::$*"; else echo "warning: $*" >&2; fi
}

sha256() {
    if command -v sha256sum > /dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}

native_path() {
    if command -v cygpath > /dev/null; then cygpath -m "$1"; else echo "$1"; fi
}

cache=$(native_path "${XDG_CACHE_HOME:-$HOME/.cache}/cadara-occt")

# Unpacks the pinned archive $2 into the folder $1 unless it is there, and fails when none is usable.
unpack() (
    local dir=$1 name=$2 expected=""
    if [ -f "$PINS" ]; then
        expected=$(awk -v file="$name.tar.gz" '$2 == file { print $1 }' "$PINS")
    fi
    if [ -z "$expected" ]; then
        echo "No prebuilt OpenCASCADE is pinned for $name, it builds from source."
        return 1
    fi
    if [ "$(cat "$dir/$name/.sha256" 2> /dev/null)" = "$expected" ]; then
        return 0
    fi
    mkdir -p "$dir"
    # Git Bash's tar reads a drive letter as a remote host, so it only gets relative paths.
    cd "$dir"
    local url
    url="https://github.com/$REPOSITORY/releases/download/cadara-occt-$(echo "$name" | cut -d- -f2,3)/$name.tar.gz"
    if ! curl -fsSL --retry 3 -o "$name.tar.gz" "$url"; then
        warn "Downloading $url failed, OpenCASCADE builds from source."
        return 1
    fi
    local actual
    actual=$(sha256 "$name.tar.gz")
    if [ "$actual" != "$expected" ]; then
        warn "$name.tar.gz has sha256 $actual, $PINS pins $expected, OpenCASCADE builds from source."
        return 1
    fi
    rm -rf "$name.partial"
    mkdir "$name.partial"
    if ! tar -xzf "$name.tar.gz" -C "$name.partial"; then
        warn "Unpacking $name.tar.gz failed, OpenCASCADE builds from source."
        return 1
    fi
    rm "$name.tar.gz"
    echo "$expected" > "$name.partial/.sha256"
    rm -rf "$name"
    mv "$name.partial" "$name"
)

fetch() {
    if [ -n "${GITHUB_OUTPUT:-}" ]; then echo "name=$stem" >> "$GITHUB_OUTPUT"; fi
    local dir
    dir=$(native_path "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/occt-prebuilt")
    unpack "$dir" "$stem" || return 0
    if [ -n "${GITHUB_ENV:-}" ]; then
        echo "CADARA_OCCT_PREBUILT=$dir/$stem" >> "$GITHUB_ENV"
    else
        echo "export CADARA_OCCT_PREBUILT=$dir/$stem"
    fi
    echo "Using the prebuilt OpenCASCADE $stem."
}

setup() {
    local value="" wasm
    if unpack "$cache" "$stem"; then
        value="$cache/$stem"
    fi
    wasm=$(ci/occt-key.sh wasm32-unknown-unknown)
    if unpack "$cache" "$wasm"; then
        echo "The web build uses the prebuilt OpenCASCADE in $cache/$wasm."
    fi
    if [ -f "$CONFIG" ] && [ "$(head -n 1 "$CONFIG")" != "$CONFIG_HEADER" ]; then
        if [ -n "$value" ]; then
            echo "$CONFIG is not written by setup, add CADARA_OCCT_PREBUILT = '$value' to its [env] table."
        fi
        return
    fi
    if [ -z "$value" ]; then
        rm -f "$CONFIG"
        return
    fi
    mkdir -p "$(dirname "$CONFIG")"
    printf "%s\n[env]\nCADARA_OCCT_PREBUILT = '%s'\n" "$CONFIG_HEADER" "$value" > "$CONFIG"
    echo "Cargo builds in this checkout use the prebuilt OpenCASCADE in $value."
}

pack() {
    local build=$1 out=$2
    [ -f "$build/.built" ] || { echo "$build holds no finished OpenCASCADE build" >&2; exit 1; }
    mkdir -p "$out/$stem"
    cp -R "$build/occt_lib" "$build/occt_include" "$out/$stem/"
    {
        printf 'commit=%s\ntarget=%s\nprofile=Release\n' "$commit" "$target"
        cat "$build/.built"
    } > "$out/$stem/cadara-occt.txt"
    cd "$out/$stem"
    tar -czf "../$stem.tar.gz" .
    cd ..
    rm -rf "$stem"
    echo "Packed $out/$stem.tar.gz"
}

case "${1:-}" in
    tag) echo "$tag" ;;
    fetch) fetch ;;
    setup) setup ;;
    path) if [ -f "$cache/$stem/cadara-occt.txt" ]; then echo "$cache/$stem"; fi ;;
    pack) pack "${3:?BUILD_DIR missing}" "${4:?OUT missing}" ;;
    *) echo "usage: $0 tag|fetch|setup|path [TARGET] or $0 pack TARGET BUILD_DIR OUT" >&2; exit 2 ;;
esac

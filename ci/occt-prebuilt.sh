#!/usr/bin/env bash
# Prebuilt OpenCASCADE for CI, see ci/occt-fork/README.md.
#
#   ci/occt-prebuilt.sh tag                        prints the release tag in the fork
#   ci/occt-prebuilt.sh fetch [TARGET]             unpacks the archive ci/occt-prebuilt.sha256 pins
#                                                  and sets CADARA_OCCT_PREBUILT, else does nothing
#   ci/occt-prebuilt.sh pack TARGET BUILD_DIR OUT  packs a finished OpenCASCADE build into OUT
#
# TARGET defaults to the host of rustc. Archives are named by ci/occt-key.sh.
set -euo pipefail
cd "$(dirname "$0")/.."

REPOSITORY=maximmaxim345/cadara-occt
PINS=ci/occt-prebuilt.sha256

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

fetch() {
    if [ -n "${GITHUB_OUTPUT:-}" ]; then echo "name=$stem" >> "$GITHUB_OUTPUT"; fi
    local expected=""
    if [ -f "$PINS" ]; then
        expected=$(awk -v file="$stem.tar.gz" '$2 == file { print $1 }' "$PINS")
    fi
    if [ -z "$expected" ]; then
        echo "No prebuilt OpenCASCADE is pinned for $stem, it builds from source."
        return
    fi
    local dir="${RUNNER_TEMP:-${TMPDIR:-/tmp}}/occt-prebuilt"
    if command -v cygpath > /dev/null; then dir=$(cygpath -m "$dir"); fi
    mkdir -p "$dir"
    cd "$dir"
    local url="https://github.com/$REPOSITORY/releases/download/$tag/$stem.tar.gz"
    if ! curl -fsSL --retry 3 -o "$stem.tar.gz" "$url"; then
        warn "Downloading $url failed, OpenCASCADE builds from source."
        return
    fi
    local actual
    actual=$(sha256 "$stem.tar.gz")
    if [ "$actual" != "$expected" ]; then
        warn "$stem.tar.gz has sha256 $actual, $PINS pins $expected, OpenCASCADE builds from source."
        return
    fi
    rm -rf "$stem"
    mkdir "$stem"
    if ! tar -xzf "$stem.tar.gz" -C "$stem"; then
        warn "Unpacking $stem.tar.gz failed, OpenCASCADE builds from source."
        return
    fi
    rm "$stem.tar.gz"
    if [ -n "${GITHUB_ENV:-}" ]; then
        echo "CADARA_OCCT_PREBUILT=$dir/$stem" >> "$GITHUB_ENV"
    else
        echo "export CADARA_OCCT_PREBUILT=$dir/$stem"
    fi
    echo "Using the prebuilt OpenCASCADE $stem."
}

pack() {
    local build=$1 out=$2
    [ -f "$build/.built" ] || { echo "$build holds no finished OpenCASCADE build" >&2; exit 1; }
    mkdir -p "$out/$stem"
    cp -R "$build/occt_lib" "$build/occt_include" "$out/$stem/"
    {
        printf 'commit=%s\ntarget=%s\n' "$commit" "$target"
        # The profile and the options.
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
    pack) pack "${3:?BUILD_DIR missing}" "${4:?OUT missing}" ;;
    *) echo "usage: $0 tag|fetch [TARGET] or $0 pack TARGET BUILD_DIR OUT" >&2; exit 2 ;;
esac

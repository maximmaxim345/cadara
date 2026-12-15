#!/usr/bin/env bash
# Writes the inputs of a CI job's cargo cache to $GITHUB_OUTPUT, or prints them:
#   paths  the cargo home caches and cargo's build directory, without the folders our own
#          scripts keep in it (OpenCASCADE, the wasm libc++ and binaryen, cargo-make, docs)
#   rustc  the commit of the rustc that RUSTUP_TOOLCHAIN or the default toolchain selects
# `cargo clean --workspace` before saving leaves only the artifacts of dependencies in it.
set -euo pipefail
cd "$(dirname "$0")/.."

metadata=$(cargo metadata --format-version 1 --no-deps)
root=$(jq -r .workspace_root <<< "$metadata" | tr -d '\r')
dir=$(jq -r .build_directory <<< "$metadata" | tr -d '\r')
rustc=$(rustc -vV | tr -d '\r' | sed -n 's/^commit-hash: //p' | cut -c1-12)
[ -n "$dir" ] && [ "$dir" != null ] || { echo "cargo metadata names no build directory" >&2; exit 1; }
[ -n "$rustc" ] || { echo "rustc -vV names no commit" >&2; exit 1; }
dir=${dir#"$root"[/\\]}

{
    echo "paths<<EOF"
    cat << 'HOME'
~/.cargo/registry/index/
~/.cargo/registry/cache/
~/.cargo/git/db/
HOME
    # `actions/cache` archives a matched folder whole, so the exclusions need the folders matched one by one.
    echo "$dir/*"
    for own in opencascade-sys wasm-libcxx binaryen _cargo_make_temp doc; do
        echo "!$dir/$own"
    done
    echo "EOF"
    echo "rustc=$rustc"
} >> "${GITHUB_OUTPUT:-/dev/stdout}"

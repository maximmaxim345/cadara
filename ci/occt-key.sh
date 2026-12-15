#!/usr/bin/env bash
# Prints the name of the OpenCASCADE build for a target, the rustc host by default: the locked
# OCCT commit, the git tree of Cargo.toml and src in crates/opencascade-sys, the target and for
# wasm the libc++ release. `cargo make setup` in Makefile.toml builds the same names.
set -euo pipefail
cd "$(dirname "$0")/.."

target=${1:-}
if [ -z "$target" ]; then
    target=$(rustc -vV | sed -n 's/^host: //p')
fi
commit=$(tr -d '[:space:]' < crates/occara/occt_commit_hash.lock)
sources=$(git ls-tree --full-tree HEAD:crates/opencascade-sys Cargo.toml src | git mktree | cut -c1-12)
name="occt-${commit:0:12}-$sources-$target"
if [ "$target" = wasm32-unknown-unknown ]; then
    libcxx=$(sed -n 's/^const RELEASE: &str = "\(.*\)";$/\1/p' Makefile.toml)
    [ -n "$libcxx" ] || { echo "No libc++ release found in Makefile.toml" >&2; exit 1; }
    name="$name-libcxx-$libcxx"
fi
echo "$name"

#!/usr/bin/env bash
# License notices that go with every release package.
#
#   ci/release-notices.sh native OUT VERSION   writes the notices of the native app into the new folder OUT
#   ci/release-notices.sh web OUT LIBCXX       adds the notices of the web app's libc++, whose license
#                                              folder LIBCXX the libc++ download holds
#
# Needs cargo-about. Set RELEASE_OFFLINE=1 to read only local crate sources, which misses the license
# files some crates leave out of their package.
set -euo pipefail
cd "$(dirname "$0")/.."

mode=${1:?usage: $0 native OUT VERSION | web OUT LIBCXX}
out=${2:?OUT missing}

native() {
    local version=$1
    local repository occt_repository occt_commit
    repository=$(sed -n '/^\[workspace.package\]/,/^\[/s/^repository = "\(.*\)"$/\1/p' Cargo.toml)
    occt_repository=$(sed -n 's/^const REPOSITORY: &str = "\(.*\)\.git";$/\1/p' crates/opencascade-sys/src/lib.rs)
    occt_commit=$(tr -d '[:space:]' < crates/occara/occt_commit_hash.lock)
    [ -n "$repository" ] && [ -n "$occt_repository" ] || { echo "Could not read the repository URLs." >&2; exit 1; }

    mkdir "$out" "$out/OpenCASCADE" "$out/fonts"
    cp LICENSE "$out/LICENSE"
    cp crates/opencascade-sys/LICENSE_LGPL_21.txt crates/opencascade-sys/OCCT_LGPL_EXCEPTION.txt "$out/OpenCASCADE/"
    cp crates/icara/fonts/*-LICENSE* "$out/fonts/"
    cp crates/sketch-text/fonts/*-LICENSE* "$out/fonts/"
    local about=(--locked)
    if [ "${RELEASE_OFFLINE:-}" = 1 ]; then about=(--frozen); fi
    cargo about generate --workspace --fail "${about[@]}" about.hbs -o "$out/THIRD-PARTY-LICENSES.html"
    grep -q '>rmcp ' "$out/THIRD-PARTY-LICENSES.html" || { echo "Missing the assistant SDK notice." >&2; exit 1; }
    cat > "$out/NOTICE.txt" << EOF
Hinagata $version

This program is free software under the GNU Affero General Public License version 3, see LICENSE.
Its source code is at $repository/tree/v$version.

It makes use of facilities provided by the Open CASCADE Technology software, built from
$occt_repository/tree/$occt_commit
under the GNU Lesser General Public License version 2.1 with the Open CASCADE exception
version 1.0, see the folder OpenCASCADE.

It contains the fonts Source Serif 4, Fira Sans, Allerta Stencil, Share Tech Mono and a subset
of DejaVu Sans, whose licenses are in the folder fonts.

Desktop packages include the hinagata-mcp assistant helper under the same license as Hinagata.
THIRD-PARTY-LICENSES.html lists the Rust crates of the app and the helper, including the
rmcp SDK, and their licenses.
EOF
}

web() {
    local libcxx=$1
    [ -d "$out" ] && [ -f "$out/NOTICE.txt" ] || { echo "$out holds no notices of the native app." >&2; exit 1; }
    mkdir "$out/libcxx"
    cp -R "$libcxx/." "$out/libcxx/"
    cat >> "$out/NOTICE.txt" << EOF

The web app contains LLVM's libc++, libc++abi, libunwind and compiler-rt under the Apache License
2.0 with LLVM exceptions, see the folder libcxx.
EOF
}

case "$mode" in
    native) native "${3:?VERSION missing}" ;;
    web) web "${3:?LIBCXX missing}" ;;
    *)
        echo "usage: $0 native OUT VERSION | web OUT LIBCXX" >&2
        exit 2
        ;;
esac

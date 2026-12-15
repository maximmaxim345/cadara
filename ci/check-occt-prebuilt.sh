#!/usr/bin/env bash
# Fails when ci/occt-prebuilt.sha256 pins no archive for a target CI builds, by the names
# ci/occt-key.sh gives the checked out code.
set -euo pipefail
cd "$(dirname "$0")/.."

missing=0
for target in x86_64-unknown-linux-gnu x86_64-pc-windows-msvc aarch64-apple-darwin wasm32-unknown-unknown; do
    name=$(ci/occt-key.sh "$target")
    if awk -v file="$name.tar.gz" '$2 == file { found = 1 } END { exit !found }' ci/occt-prebuilt.sha256; then
        echo "Pinned: $name"
    else
        echo "error: ci/occt-prebuilt.sha256 pins no $name.tar.gz"
        missing=1
    fi
done
if [ "$missing" = 1 ]; then
    echo
    echo "CI builds OpenCASCADE from source and a release fails without these archives. Publish"
    echo "them for this code and add their SHA256SUMS lines, as ci/occt-fork/README.md describes."
fi
exit "$missing"

#!/usr/bin/env bash
# Deletes the test and binary executables of the workspace from target/*/deps before the cargo
# cache saves it. Each links all of OpenCASCADE and is rebuilt on every checkout anyway.
# Dependencies never put an executable there, so their artifacts stay.
set -euo pipefail
cd "$(dirname "$0")/.."

for deps in target/*/deps target/*/*/deps; do
    [ -d "$deps" ] || continue
    find "$deps" -maxdepth 1 -type f \( -name '*.exe' -o -name '*.wasm' \) | while read -r file; do
        rm -f "$file" "${file%.*}.pdb"
    done
    find "$deps" -maxdepth 1 -type f ! -name '*.*' -delete
done

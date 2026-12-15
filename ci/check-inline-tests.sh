#!/usr/bin/env bash
# Fails when a crate's src/ holds a test, since tests live in the crate's tests/ directory.
set -euo pipefail
cd "$(dirname "$0")/.."

pattern='^[[:space:]]*#!?\[(([a-z_]+::)*(test|wasm_bindgen_test)[](]|cfg\((.*[(, ])?test[,) ])'
status=0
git grep --untracked -nE "$pattern" -- 'crates/*/src/*.rs' 'crates/*/src/**/*.rs' || status=$?
case $status in
    0)
        echo
        echo "error: the lines above put tests in src/. Tests live in the crate's tests/ directory,"
        echo "split by concern, with shared fixtures in tests/common/. Move them there and reach the"
        echo "code through the crate's public API."
        exit 1
        ;;
    1) echo "No tests in src/." ;;
    *) echo "error: git grep failed, so no file was checked." >&2; exit "$status" ;;
esac

#!/usr/bin/env bash
# Fails when a crate's src/ holds a test, since tests live in the crate's tests/ directory, or when
# a crate that joins its test files into suites leaves one out, so it would never run.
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

missing=0
for suites in crates/*/tests/suites; do
    tests=$(dirname "$suites")
    crate=$(dirname "$tests")
    for file in "$tests"/*.rs "$tests"/*/main.rs; do
        [ -e "$file" ] || continue
        name=${file#"$tests"/}
        grep -qF "\"../$name\"" "$suites"/*.rs || grep -qF "\"tests/$name\"" "$crate/Cargo.toml" || {
            echo "error: no suite runs $file"
            missing=1
        }
    done
done
if [ $missing = 1 ]; then
    echo
    echo "Add it as a module to one of the files in the crate's tests/suites/, which link into one"
    echo "program each, or as a [[test]] of its own in the Cargo.toml when it has to be a program."
    exit 1
fi
echo "Every test file runs."

#!/usr/bin/env bash
# Fails when code of the web build reads std's clock, which panics in the browser.
# Needs the environment of the web build, so run it with `cargo make check-web-clock`.
set -euo pipefail
cd "$(dirname "$0")/.."

log="$(mktemp)"
trap 'rm -f "$log"' EXIT

# `--force-warn` also reports calls in files that allow the lint for their math.
CLIPPY_CONF_DIR="$PWD/ci/web-clippy" CARGO_TERM_COLOR=never \
    rustup run nightly cargo clippy --target wasm32-unknown-unknown -p cadara --lib -- \
    -A warnings -A clippy::all --force-warn clippy::disallowed_methods 2>&1 | tee "$log"

if grep -q "use of a disallowed method" "$log"; then
    echo
    echo "error: the calls above panic in the browser. The notes name what to use instead."
    exit 1
fi
echo "The web build doesn't read std's clock."

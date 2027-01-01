#!/usr/bin/env bash
# Preview the website locally. The hosting repository adds the Impressum.
# Usage: site/assemble.sh <output folder>
set -euo pipefail

out=$1
root=$(cd "$(dirname "$0")/.." && pwd)

if [ -e "$out" ]; then
  echo "$out exists already" >&2
  exit 1
fi
mkdir -p "$out"
cp -R "$root"/site/{fonts,media,scenes} "$out/"
cp "$root"/site/*.{css,js,svg} "$out/"
cp "$root/crates/icara/marks/hinagata.svg" "$out/mark.svg"
cp "$root/crates/cadara/favicon.svg" "$out/favicon.svg"
sed 's|href="privacy/"|href="https://hinagata.app/privacy/"|; s|href="impressum/"|href="https://hinagata.app/impressum/"|' "$root/site/index.html" > "$out/index.html"

#!/usr/bin/env bash
# Writes the app icons of all systems from hinagata.svg, on a Mac with Inkscape and ImageMagick.
# Run it after a change to the SVG and commit what it writes, so a release needs neither.
set -euo pipefail
cd "$(dirname "$0")"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

png() { inkscape "$1" --export-type=png --export-width="$2" --export-filename="$3" > /dev/null 2>&1; }

# Apple's icon grid leaves 100 of 1024 pixels around the plate.
sed 's|viewBox="0 0 64 64"|viewBox="-7.77 -7.77 79.54 79.54"|' hinagata.svg > "$work/mac.svg"
mkdir "$work/hinagata.iconset"
for size in 16 32 128 256 512; do
    png "$work/mac.svg" "$size" "$work/hinagata.iconset/icon_${size}x${size}.png"
    png "$work/mac.svg" $((size * 2)) "$work/hinagata.iconset/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$work/hinagata.iconset" -o hinagata.icns

sizes=()
for size in 16 20 24 32 40 48 64 256; do
    png hinagata.svg "$size" "$work/$size.png"
    sizes+=("$work/$size.png")
done
magick "${sizes[@]}" hinagata.ico
png hinagata.svg 256 hinagata-256.png

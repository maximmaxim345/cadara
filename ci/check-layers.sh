#!/usr/bin/env bash
# Fails when a crate outside the UI crates depends on a UI crate, iced, wgpu or their windowing
# and shader crates, or a crate the scene description reads from depends on `scene`, counting
# dev, build and web only dependencies. docs/architecture.md section 4 "Layers" describes the
# layers.
set -euo pipefail
cd "$(dirname "$0")/.."

ui_crates=(cadara icara viewport workspace modeling-workspace)
ui_pattern="^((iced|wgpu)([-_][a-z_]+)?|naga|winit|$(IFS='|'; echo "${ui_crates[*]}")) v"
tree=(cargo tree --quiet --all-features --target all --edges normal,build,dev)

members=$("${tree[@]}" --workspace --depth 0 --prefix none --format '{p}' | awk 'NF { print $1 }' | sort -u)

checked=""
for crate in $members; do
    case " ${ui_crates[*]} " in
        *" $crate "*) ;;
        *) checked="$checked $crate" ;;
    esac
done

failed=0
for crate in $checked; do
    # The UI packages the crate itself brings in. Other checked crates answer for their own tree.
    entries=$("${tree[@]}" --package "$crate" --prefix depth --format '{p}' | awk -v re="$ui_pattern" -v checked=" $checked " '
        match($0, /^[0-9]+/) {
            depth = substr($0, 1, RLENGTH) + 0
            line = substr($0, RLENGTH + 1)
            split(line, f, " ")
            hit = line ~ re
            above = depth > 0 && stop[depth - 1]
            stop[depth] = above || hit || (depth > 0 && index(checked, " " f[1] " "))
            if (hit && !above) print f[1] "@" substr(f[2], 2)
        }' | sort -u)
    [ -n "$entries" ] || continue
    names=$(sed 's/@.*//' <<<"$entries" | sort -u | sed 's/.*/`&`/' | paste -sd, - | sed 's/,/, /g')
    echo "error: \`$crate\` is not a UI crate and must not depend on $names. Path:"
    invert=()
    for entry in $entries; do invert+=(--invert "$entry"); done
    "${tree[@]}" --package "$crate" "${invert[@]}"
    echo
    failed=1
done

# The crates `scene` is made from lie below it.
below=$(cargo tree --quiet --all-features --target all --edges normal,build --package scene --prefix none --format '{p}' |
    awk 'NF { print $1 }' | sort -u | grep -Fx -f <(printf '%s\n' $members) | grep -vx scene || true)
for crate in $below; do
    if "${tree[@]}" --package "$crate" --prefix none --format '{p}' | awk '{ print $1 }' | grep -qx scene; then
        echo "error: \`$crate\` is below the scene description and must not depend on \`scene\`. Path:"
        "${tree[@]}" --package "$crate" --invert scene
        echo
        failed=1
    fi
done

if [ "$failed" = 1 ]; then
    echo "Only the UI crates may use iced, wgpu or another UI crate, so every other crate builds"
    echo "without a window for tools and tests. Move the code that needs the UI into a UI crate, or"
    echo "the code a UI crate offers into a crate below it. A new front end or view crate joins the"
    echo "UI crates in ci/check-layers.sh: ${ui_crates[*]}."
    echo "The crates \`scene\` is made from (core and base) never read it back."
    echo "See docs/architecture.md section 4 \"Layers\"."
    exit 1
fi
echo "No crate outside the UI crates (${ui_crates[*]}) depends on iced, wgpu or a UI crate,"
echo "and no crate below the scene description depends on \`scene\`."

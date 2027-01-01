#!/usr/bin/env bash
# Fails when a crate outside the UI crates depends on a UI crate, iced, wgpu or their windowing
# and shader crates, or a crate the scene description reads from depends on `scene`, counting
# dev, build and web only dependencies, or the overlay layer of the modeling viewport and the
# surface renderer under it name each other, or the dependency diagram of docs/architecture.md
# section 1 is behind the manifests. Section 4 "Layers" there describes the layers, section 7.5 the
# overlay layer.
set -euo pipefail
cd "$(dirname "$0")/.."

ui_crates=(cadara icara viewport workspace workspace-kit part-workspace assembly-workspace drawing-workspace modeling-workspace web-check)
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

# The dependency diagram of docs/architecture.md section 1 draws what the manifests say, without
# the dependencies on `texts`, which nearly every crate has. Solid or dashed is not compared.
wanted=$(cargo tree --quiet --all-features --target all --edges normal,build --workspace --depth 1 --no-dedupe --prefix depth --format ' {p}' |
    awk -v members=" $(tr '\n' ' ' <<<"$members")" '
        $1 == 0 { crate = $2 }
        $1 == 1 && $2 != "texts" && index(members, " " $2 " ") { print crate, $2 }' | sort -u)
drawn=$(awk '/^```$/ { on = 0 } on && NF > 2 { print $1, $NF } /^flowchart TD$/ && !seen { on = seen = 1 }' docs/architecture.md | sort)
if ! difference=$(diff <(echo "$drawn") <(echo "$wanted")); then
    echo "error: the dependency diagram in docs/architecture.md section 1 is behind the manifests."
    echo "Remove the lines marked < from it and add those marked >, each as \`from --> to\`:"
    grep '^[<>]' <<<"$difference"
    echo
    failed=1
fi

# The overlay layer reads of the surface only the view, the clip planes and the depth, and the
# surface renderer knows nothing of the overlays. Rust privacy keeps the overlay layer from the
# renderer's items; this also covers comments, shaders, the code both share and the other way.
viewport=crates/modeling-workspace/src/viewport
overlay=("$viewport/overlays.rs" "$viewport/overlay_layer.rs" "$viewport/overlay_layer")
surface=("$viewport/rendering/surface.rs" "$viewport/rendering/normals.rs" "$viewport/rendering/normals.wgsl"
         "$viewport/rendering/rasterizer.rs" "$viewport/rendering/rasterizer"
         "$viewport/rendering/tracer.rs" "$viewport/rendering/tracer")
shared=("$viewport/rendering/gpu.rs" "$viewport/shader.wgsl")
surface_names='\b(surface::|rasterizer|Rasterizer|tracer|Tracer|Surface|MeshBuffers|FrontDepth|mesh_buffers|front_depth)\b'
overlay_names='\b(overlay_layer|overlays::|OverlayLayer|OverlayContent|OverlayInput|Highlights)'
if grep -rnE "$surface_names" "${overlay[@]}" "${shared[@]}"; then
    echo "error: the overlay layer or the code it shares above names the surface renderer."
    echo
    failed=1
fi
if grep -rnE "$overlay_names" "${surface[@]}" "${shared[@]}"; then
    echo "error: the surface renderer or the code it shares above names the overlay layer."
    echo
    failed=1
fi

if [ "$failed" = 1 ]; then
    echo "Only the UI crates may use iced, wgpu or another UI crate, so every other crate builds"
    echo "without a window for tools and tests. Move the code that needs the UI into a UI crate, or"
    echo "the code a UI crate offers into a crate below it. A new front end or view crate joins the"
    echo "UI crates in ci/check-layers.sh: ${ui_crates[*]}."
    echo "The crates \`scene\` is made from (core and base) never read it back."
    echo "The overlay layer of the modeling viewport takes the view and clip planes of the scene"
    echo "and the depth of the pass, never the surface renderer, so another one can replace it."
    echo "See docs/architecture.md section 4 \"Layers\" and section 7.5."
    exit 1
fi
echo "No crate outside the UI crates (${ui_crates[*]}) depends on iced, wgpu or a UI crate,"
echo "no crate below the scene description depends on \`scene\`, and the overlay layer and the"
echo "surface renderer of the modeling viewport do not name each other. The dependency diagram in"
echo "docs/architecture.md is up to date."

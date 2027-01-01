#!/usr/bin/env bash
# Smoke runs of a native release build in CI.
#
#   ci/release-smoke.sh driver BIN DIR   drives a build with the debug-driver feature: opens the
#                                        example desk lamp, checks its dump, screenshot and STL export
#   ci/release-smoke.sh start BIN DIR    starts a build without the driver, checks that it keeps running,
#                                        writes the example project and ignores a driver command file
#   ci/release-smoke.sh older BIN DIR    starts the Linux build as on a processor of 2008, without AVX2 and
#                                        FMA, until it drew the first thumbnails, then hinagata-mcp beside
#                                        it. Needs qemu-x86_64
#
# DIR must not exist yet and must hold no space. The app's output goes to DIR/app.log, the screenshot
# to DIR/shot.png. Set CADARA_BACKGROUND=1 to keep the driver run's window hidden on your own machine.
set -euo pipefail

mode=${1:?usage: $0 driver|start|older BIN DIR}
bin=${2:?BIN missing}
dir=${3:?DIR missing}
here=$(cd "$(dirname "$0")" && pwd)
case $dir in *' '*) echo "DIR must hold no space, since the driver's shot line ends at one." >&2 && exit 2 ;; esac

mkdir "$dir" "$dir/projects"
dir=$(cd "$dir" && pwd)
native=$dir
if command -v cygpath > /dev/null; then native=$(cygpath -m "$dir"); fi
log=$dir/app.log
pid=

stop() {
    if [ -r "/proc/$pid/winpid" ]; then taskkill //F //PID "$(cat "/proc/$pid/winpid")"; else kill "$pid"; fi
}

finish() {
    local status=$?
    if [ -n "$pid" ] && kill -0 "$pid" 2> /dev/null; then
        stop || true
        wait "$pid" 2> /dev/null || true
    fi
    echo "--- app log"
    cat "$log" 2> /dev/null || true
    exit "$status"
}
trap finish EXIT

fail() {
    echo "::error::$*"
    exit 1
}

# Waits up to $1 seconds for the condition in the remaining arguments, failing if the app exits first.
await() {
    local seconds=$1
    shift
    for _ in $(seq $((seconds * 5))); do
        if "$@"; then return 0; fi
        kill -0 "$pid" 2> /dev/null || fail "The app exited while waiting for: $*"
        sleep 0.2
    done
    fail "Timed out after ${seconds} s waiting for: $*"
}

missing() { [ ! -e "$1" ]; }
present() { [ -s "$1" ]; }
exited() { ! kill -0 "$pid" 2> /dev/null; }
thumbnails() { [ "$(find "$dir/projects/.library/thumbnails" -name '*.png' 2> /dev/null | wc -l)" -ge "$1" ]; }

send() {
    printf '%s\n' "$@" > "$dir/cmds.tmp"
    mv "$dir/cmds.tmp" "$dir/cmds"
    await 60 missing "$dir/cmds"
    sleep 0.5
}

launch() {
    "$@" > "$log" 2>&1 &
    pid=$!
}

case "$mode" in
    driver)
        export CADARA_DEBUG_DRIVER="$native/cmds" CADARA_PROJECTS_DIR="$native/projects"
        launch "$bin"
        await 60 present "$dir/projects/Examples/project.log"
        send 'msg openproject:0'
        send 'msg opendoc:5'
        send 'wait 300' 'dump' "shot $native/shot.raw" "msg export:stl:$native/lamp.stl"
        await 360 present "$dir/lamp.stl"
        await 60 present "$dir/shot.raw"
        # Quit once the thumbnails of the example's 33 documents are written: an exit while one renders can crash.
        await 300 thumbnails 33
        send 'msg quit'
        await 60 exited
        status=0
        wait "$pid" || status=$?
        [ "$status" = 0 ] || fail "The app exited with status $status after msg quit."
        pid=
        grep -q 'debug dump build: ' "$log" || fail "The dump logged no build id."
        grep -q 'debug dump data: .* kind Assembly tab Desk lamp' "$log" || fail "The dump does not show the Desk lamp tab."
        if grep -q 'still running' "$log"; then fail "A build still ran when the shot was taken."; fi
        instances=$(grep -c 'debug dump instance: .* errors=\[\] ' "$log" || true)
        [ "$instances" = 4 ] || fail "$instances of the desk lamp's 4 instances built without errors."
        triangles=$(od -An -t u4 -j 80 -N 4 "$dir/lamp.stl" | tr -d ' ')
        [ "$triangles" -ge 100000 ] || fail "The exported STL holds only $triangles triangles."
        [ $(($(wc -c < "$dir/lamp.stl"))) = $((84 + 50 * triangles)) ] || fail "The exported STL is cut short."
        echo "The exported desk lamp holds $triangles triangles."
        python=$(command -v python || command -v python3)
        "$python" -I "$here/release-shot.py" "$dir/shot.raw" "$dir/shot.png" || fail "The screenshot does not show the desk lamp."
        ;;
    start)
        printf 'msg quit\n' > "$dir/cmds"
        export CADARA_DEBUG_DRIVER="$native/cmds" CADARA_PROJECTS_DIR="$native/projects"
        launch "$bin"
        sleep 20
        [ -e "$dir/cmds" ] || fail "The shipped binary contains the debug driver: it read the command file."
        exited && fail "The app exited within 20 s of its start."
        present "$dir/projects/Examples/project.log" || fail "The app wrote no example project within 20 s."
        ;;
    older)
        # Mesa's Vulkan for a PC without a graphics card can't run iced's shaders on such a processor.
        export CADARA_PROJECTS_DIR="$native/projects" WGPU_BACKEND=gl
        launch qemu-x86_64 -cpu Nehalem "$bin"
        # A thumbnail needs OpenCASCADE, the bridge and the renderer.
        await 600 thumbnails 3
        # The assistant helper beside it, which says where to turn connections on.
        said=$(qemu-x86_64 -cpu Nehalem "$(dirname "$bin")/hinagata-mcp" < /dev/null 2>&1) || true
        grep -q "Assistants (MCP)" <<< "$said" || fail "The assistant helper does not start: $said"
        ;;
    *)
        echo "usage: $0 driver|start|older BIN DIR" >&2
        exit 2
        ;;
esac

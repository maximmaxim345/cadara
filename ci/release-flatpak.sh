#!/usr/bin/env bash
# The Flatpak, made of the Linux package a release built and tested.
#
#   ci/release-flatpak.sh pack VERSION DATE TARBALL OUT   writes the app as the unsigned OSTree
#                                                         repository OUT/unsigned
#   ci/release-flatpak.sh start REPOSITORY DIR            installs the app from an unsigned
#                                                         REPOSITORY and starts it in its sandbox
#
# DATE is the day of the version, as 2026-12-31. DIR must not exist yet. `start` installs into DIR,
# never into the user's Flatpaks, and takes the runtime from Flathub unless the system has it. It
# runs on a bus and in a home folder of its own, so the desktop's portals, the projects and the
# settings of an installed Hinagata stay as they are.
# Needs flatpak, and `pack` also appstreamcli with its compose command.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
id=app.hinagata.Hinagata
runtime=26.08
branch=stable
arch=x86_64

work=$(mktemp -d)
cleanup() {
    if [ -d "$work/run/doc" ]; then fusermount3 -u -z "$work/run/doc" 2> /dev/null || true; fi
    # A Mac has no such mounts and no such option.
    if [ "$(uname)" = Linux ]; then rm -rf --one-file-system "$work" || true; else rm -rf "$work"; fi
}
trap cleanup EXIT

fail() {
    echo "::error::$*" >&2
    exit 1
}

# What the app may reach outside of its sandbox. The file dialogs, links, the slicer and the
# Trash go through the desktop's portals and need nothing here.
permissions=(
    --socket=wayland --socket=fallback-x11 --share=ipc
    --device=dri
    --share=network
    "--filesystem=~/CADara:create"
)

pack() {
    local version=$1 date=$2 tarball=$3 out=$4
    local app=$work/app files=$work/app/files package
    mkdir -p "$files/bin" "$files/share/licenses" "$out"
    out=$(cd "$out" && pwd)
    [ ! -e "$out/unsigned" ] || fail "$out/unsigned exists already."
    tar -xzf "$tarball" -C "$work"
    package=$work/$(basename "$tarball" .tar.gz)
    install -m 755 "$package/hinagata" "$package/hinagata-mcp" "$files/bin/"
    cp -R "$package/licenses" "$files/share/licenses/$id"

    local linux=$root/packaging/linux icon=$root/packaging/icon
    install -D -m 644 "$linux/$id.desktop" "$files/share/applications/$id.desktop"
    install -D -m 644 "$icon/hinagata.svg" "$files/share/icons/hicolor/scalable/apps/$id.svg"
    install -D -m 644 "$icon/hinagata-256.png" "$files/share/icons/hicolor/256x256/apps/$id.png"
    mkdir "$files/share/metainfo"
    sed "s/@VERSION@/$version/g; s/@DATE@/$date/g" "$linux/$id.metainfo.xml" > "$files/share/metainfo/$id.metainfo.xml"
    # Software centers read this catalog, not the file of the app.
    appstreamcli compose --no-net --print-report=on-error --prefix=/ --origin="$id" \
        --result-root="$files" --data-dir="$files/share/app-info/xmls" \
        --icons-dir="$files/share/app-info/icons/flatpak" --components="$id" "$files"
    [ -s "$files/share/app-info/xmls/$id.xml.gz" ] || fail "appstreamcli wrote no catalog."

    # `flatpak build-init` writes the same, but wants the SDK, which nothing here compiles with.
    cat > "$app/metadata" << METADATA
[Application]
name=$id
runtime=org.freedesktop.Platform/$arch/$runtime
sdk=org.freedesktop.Sdk/$arch/$runtime
METADATA
    flatpak build-finish "$app" --command=hinagata "${permissions[@]}"
    flatpak build-export --arch="$arch" --subject="Hinagata $version" "$out/unsigned" "$app" "$branch"
}

# The bus starts the portals with its own environment, so it needs the new runtime folder too. With
# the one of a desktop session they take the mounts of its portals away.
start() {
    mkdir -m 700 "$work/run" "$work/home"
    env -u XDG_DATA_HOME -u XDG_CONFIG_HOME -u XDG_CACHE_HOME -u XDG_STATE_HOME \
        HOME="$work/home" XDG_RUNTIME_DIR="$work/run" dbus-run-session -- "$root/ci/release-flatpak.sh" start-here "$1" "$2"
}

# Installs from the repository, writes a program that starts the app and tests it.
start_here() {
    local repository=$1 dir=$2
    repository=$(cd "$repository" && pwd)
    mkdir "$dir"
    dir=$(cd "$dir" && pwd)
    export FLATPAK_USER_DIR=$dir/flatpak
    flatpak remote-add --user flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    flatpak remote-add --user --no-gpg-verify hinagata "$repository"
    if ! flatpak info "org.freedesktop.Platform/$arch/$runtime" > /dev/null 2>&1; then
        flatpak install --user --noninteractive flathub "org.freedesktop.Platform/$arch/$runtime"
    fi
    flatpak install --user --noninteractive hinagata "$id"
    cat > "$dir/hinagata" << APP
#!/bin/sh
exec flatpak run --user --die-with-parent --filesystem=$dir $id
APP
    chmod +x "$dir/hinagata"
    "$root/ci/release-smoke.sh" start "$dir/hinagata" "$dir/start"
    # Without an open window the helper says where to turn connections on.
    local said
    said=$(flatpak run --user --command=hinagata-mcp "$id" < /dev/null 2>&1) || true
    grep -q "Assistants (MCP)" <<< "$said" || fail "The assistant helper does not start: $said"
}

case "${1:-}:$#" in
    pack:5 | start:3) "$@" ;;
    start-here:3) start_here "$2" "$3" ;;
    *)
        sed -n '4,7p' "$0" | cut -c3- >&2
        exit 2
        ;;
esac

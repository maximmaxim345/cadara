#!/usr/bin/env bash
# The Flatpak, made of the Linux package a release built and tested.
#
#   ci/release-flatpak.sh pack VERSION DATE TARBALL OUT   writes the app as the unsigned OSTree
#                                                         repository OUT/unsigned
#   ci/release-flatpak.sh sign VERSION UNSIGNED PREVIOUS OUT
#                                                         signs the app of the repository UNSIGNED and
#                                                         adds it to the ones in PREVIOUS, the tar file
#                                                         of the release before or "none". Packs all as
#                                                         OUT/hinagata-VERSION-flatpak-repository.tar
#   ci/release-flatpak.sh start REPOSITORY DIR            installs the app from REPOSITORY, the folder of
#                                                         `pack` or the tar file of `sign`, and starts it
#                                                         in its sandbox
#   ci/release-flatpak.sh key                             checks the public key alone
#
# DATE is the day of the version, as 2026-12-31. DIR must not exist yet. `start` installs into DIR,
# never into the user's Flatpaks, and takes the runtime from Flathub unless the system has it. It
# runs on a bus and in a home folder of its own, so the desktop's portals, the projects and the
# settings of an installed Hinagata stay as they are.
# `sign` signs with the key in FLATPAK_SIGNING_KEY and, once it was changed, also with the one in
# FLATPAK_NEXT_SIGNING_KEY. They must belong to the public keys in packaging/flatpak, all from
# ci/flatpak-key.sh. It refuses an app that asks for other permissions than the ones below. The tar
# file holds the folder `flatpak` that https://cad.hinagata.app/ serves, with the last three versions.
# Needs flatpak, and `pack` also appstreamcli with its compose command.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
id=app.hinagata.Hinagata
runtime=26.08
branch=stable
arch=x86_64

public=${FLATPAK_PUBLIC_KEY:-$root/packaging/flatpak/hinagata.asc}
# From before the change of the key, once there was one.
before=${public%.asc}-before-change.asc
url=${FLATPAK_URL:-https://cad.hinagata.app/flatpak}

# The socket of gpg-agent lies in it, and its path must be short.
work=$(mktemp -d /tmp/hinagata-flatpak.XXXXXX)
cleanup() {
    if [ -d "$work/gpg" ]; then GNUPGHOME=$work/gpg gpgconf --kill all || true; fi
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
    "--filesystem=~/Hinagata:create"
)

# Writes into the folder $1 what the app is and may reach.
write_metadata() {
    # `flatpak build-init` writes the same, but wants the SDK, which nothing here compiles with.
    cat > "$1/metadata" << METADATA
[Application]
name=$id
runtime=org.freedesktop.Platform/$arch/$runtime
sdk=org.freedesktop.Sdk/$arch/$runtime
METADATA
    flatpak build-finish "$1" --command=hinagata "${permissions[@]}"
}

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

    write_metadata "$app"
    flatpak build-export --arch="$arch" --subject="Hinagata $version" "$out/unsigned" "$app" "$branch"
}

# Prints the fingerprints of the keys that can sign, of the ones gpg lists on stdin.
can_sign() { awk -F: '($1 == "pub" || $1 == "sec") && $2 !~ /[er]/ && $12 ~ /s/ { found = 1; next } found && $1 == "fpr" { print $10; found = 0 }'; }

# Sets `trusted` to the fingerprint of the public key and `first` to the one from before its change.
# Checked alone before the builds, so that a release does not fail after them.
key() {
    [ -s "$public" ] ||
        fail "There is no public key at packaging/flatpak/hinagata.asc. Commit the one ci/flatpak-key.sh create wrote."
    export GNUPGHOME=$work/gpg
    mkdir -m 700 "$GNUPGHOME"
    trusted=$(one_key "$public")
    first=$trusted
    if [ -e "$before" ]; then first=$(one_key "$before"); fi
}

# Prints the fingerprint of the public key in the file $1.
one_key() {
    local found
    found=$(gpg --batch --quiet --with-colons --show-keys "$1" 2> /dev/null | can_sign) || true
    [ "$(wc -w <<< "$found")" -eq 1 ] || fail "packaging/flatpak/$(basename "$1") is not one key that can sign. Commit the one ci/flatpak-key.sh wrote."
    echo "$found"
}

# Takes the signing keys into a keyring of their own and sets `signing` to their fingerprints. The
# first one must be the one installed apps know, or after a change the new one alone, which the owner
# stored in its place when the first was lost.
take_keys() {
    key
    [ -n "${FLATPAK_SIGNING_KEY:-}" ] ||
        fail "There is no signing key for the Flatpak. Run ci/flatpak-key.sh create, it stores FLATPAK_SIGNING_KEY in the environment release."
    # A secret can't be read back, so nothing here says to delete one that may be the only copy of a key.
    local stored delete="Delete it on GitHub under Settings, Environments, release"
    local first_again="$delete, then run ci/flatpak-key.sh create with the stick of the first key."
    local next_again="Then run ci/flatpak-key.sh change with the stick of the new key. Leave FLATPAK_SIGNING_KEY as it is."
    take_key "$FLATPAK_SIGNING_KEY" || fail "FLATPAK_SIGNING_KEY is no key that gpg can read. $first_again"
    # Before the next one, which would hide that this one is missing.
    stored=$signing
    [ -n "$stored" ] || fail "FLATPAK_SIGNING_KEY holds no secret key that can sign. $first_again"
    [ "$(wc -w <<< "$stored")" -eq 1 ] || fail "FLATPAK_SIGNING_KEY holds more than one key. Leave it as it is and ask for help."
    if [ "$stored" != "$first" ] && [ "$stored" != "$trusted" ]; then
        [ ! -e "$before" ] || fail "FLATPAK_SIGNING_KEY is not the first key of this repository, so installed apps would find no update. $first_again"
        fail "FLATPAK_SIGNING_KEY does not belong to packaging/flatpak/hinagata.asc. Leave it as it is, since it may be the only copy of an older key, and ask for help. After ci/flatpak-key.sh change, hinagata-before-change.asc must be committed too."
    fi
    if [ -n "${FLATPAK_NEXT_SIGNING_KEY:-}" ]; then
        take_key "$FLATPAK_NEXT_SIGNING_KEY" || fail "FLATPAK_NEXT_SIGNING_KEY is no key that gpg can read. $delete. $next_again"
    fi
    unset FLATPAK_SIGNING_KEY FLATPAK_NEXT_SIGNING_KEY
    grep -qx "$trusted" <<< "$signing" ||
        fail "FLATPAK_NEXT_SIGNING_KEY is missing or not the new key of this repository. If it is there, delete it on GitHub under Settings, Environments, release. $next_again"
}

# Imports the key $1 and sets `signing` to the fingerprints of all secret keys so far.
take_key() {
    gpg --batch --quiet --import <<< "$1" 2> /dev/null || return 1
    signing=$(gpg --batch --with-colons --list-secret-keys | can_sign) || true
}

# Fails when the app in the unsigned repository $1 may reach more or less than `permissions` says.
# It comes from a job that ran the code of every dependency.
check_permissions() {
    local wanted=$work/wanted
    mkdir -p "$wanted/files"
    write_metadata "$wanted" > /dev/null
    # Not through a link, which Flatpak would not follow.
    [[ $(ostree ls --repo="$1" "app/$id/$arch/$branch" /metadata) = -* ]] || fail "The metadata of the app is no plain file, so it is not signed."
    ostree cat --repo="$1" "app/$id/$arch/$branch" /metadata > "$work/asked"
    diff "$wanted/metadata" "$work/asked" >&2 ||
        fail "The app asks for other permissions than ci/release-flatpak.sh lists, so it is not signed."
}

sign() {
    local version=$1 unsigned=$2 previous=$3 out=$4
    local site=$work/site/flatpak name=hinagata-$version-flatpak-repository.tar trusted first signing one
    unsigned=$(cd "$unsigned" && pwd)
    check_permissions "$unsigned"
    take_keys
    mkdir -p "$out" "$work/site"
    out=$(cd "$out" && pwd)
    if [ "$previous" = none ]; then
        mkdir "$site"
        ostree init --repo="$site/repo" --mode=archive-z2
    else
        tar -xf "$previous" -C "$work/site"
        [ -s "$site/repo/config" ] || fail "$previous holds no Flatpak repository."
    fi
    local signed=(--gpg-homedir="$GNUPGHOME") keyring=$work/hinagata.gpg
    for one in $signing; do signed+=(--gpg-sign="$one"); done
    gpg --batch --export-options export-minimal --export "$trusted" > "$keyring"
    # Untrusted compares every file with its checksum, so the app is the one check_permissions saw.
    flatpak build-commit-from "${signed[@]}" --untrusted --no-update-summary --src-repo="$unsigned" "$site/repo" \
        "app/$id/$arch/$branch" || fail "The files of the app do not match their checksums, so it is not signed."
    # Installed apps take the key from here with an update, so they learn of a changed one.
    flatpak build-update-repo "${signed[@]}" --gpg-import="$keyring" --title=Hinagata \
        --comment="Free, open source 3D CAD" --homepage=https://hinagata.app/ --default-branch="$branch" \
        --generate-static-deltas --prune --prune-depth=2 "$site/repo"

    local key
    key=$(base64 < "$keyring" | tr -d '\n')
    cat > "$site/hinagata.flatpakrepo" << REPO
[Flatpak Repo]
Title=Hinagata
Url=$url/repo/
Homepage=https://hinagata.app/
Comment=Free, open source 3D CAD
DefaultBranch=$branch
GPGKey=$key
REPO
    cat > "$site/hinagata.flatpakref" << REF
[Flatpak Ref]
Title=Hinagata
Name=$id
Branch=$branch
Url=$url/repo/
SuggestRemoteName=hinagata
Homepage=https://hinagata.app/
RuntimeRepo=https://dl.flathub.org/repo/flathub.flatpakrepo
IsRuntime=false
GPGKey=$key
REF
    tar -cf "$out/$name" -C "$work/site" --exclude=flatpak/repo/tmp --exclude=flatpak/repo/.lock flatpak
    (cd "$out" && sha256sum "$name" > "$name.sha256")
    echo "Signed Hinagata $version with ${signing//$'\n'/ and }. The repository holds $(ostree log --repo="$site/repo" "app/$id/$arch/$branch" | grep -c '^commit ') versions in $(du -sh "$site" | cut -f1)."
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
    local repository=$1 dir=$2 trust=(--no-gpg-verify)
    mkdir "$dir"
    dir=$(cd "$dir" && pwd)
    export FLATPAK_USER_DIR=$dir/flatpak
    if [ -f "$repository" ]; then
        tar -xf "$repository" -C "$work"
        repository=$work/flatpak/repo
        trust=("--gpg-import=$public")
    fi
    repository=$(cd "$repository" && pwd)
    flatpak remote-add --user flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    flatpak remote-add --user "${trust[@]}" hinagata "$repository"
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
    grep -q "Press Share in Hinagata" <<< "$said" || fail "The assistant helper does not start: $said"
}

case "${1:-}:$#" in
    pack:5 | sign:5 | start:3 | key:1) "$@" ;;
    start-here:3) start_here "$2" "$3" ;;
    *)
        sed -n '4,14p' "$0" | cut -c3- >&2
        exit 2
        ;;
esac

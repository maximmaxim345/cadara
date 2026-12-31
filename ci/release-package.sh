#!/usr/bin/env bash
# Release packages, each written with a .sha256 file beside it.
#
#   ci/release-package.sh native VERSION BIN NOTICES OUT   packs BIN and hinagata-mcp beside it into OUT:
#                                                          a disk image with Hinagata.app on macOS, a zip on
#                                                          Windows, a tarball on Linux
#   ci/release-package.sh installer VERSION ZIP OUT        packs the Windows zip package ZIP into an installer
#                                                          in OUT with Inno Setup
#   ci/release-package.sh web VERSION SITE NOTICES OUT     packs the web app in SITE into a zip in OUT
#   ci/release-package.sh licenses VERSION NOTICES OUT     packs the notices alone into a zip in OUT
#   ci/release-package.sh unpack ARCHIVE DIR               unpacks a native package into the new folder DIR
#                                                          and prints the path of its app
#   ci/release-package.sh runtime EXE                      lists the DLLs a Windows EXE imports and fails on a
#                                                          DLL of the C or C++ runtime, which it links in
#
# The pack modes print the archive's path and write it as `archive` to GITHUB_OUTPUT when set.
set -euo pipefail

usage() {
    sed -n '4,16p' "$0" | cut -c3- >&2
    exit 2
}

root=$(cd "$(dirname "$0")/.." && pwd)
python=$(command -v python || command -v python3)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

sha256() {
    if command -v sha256sum > /dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}

system() {
    case $(rustc -vV | sed -n 's/^host: //p') in
        aarch64-apple-darwin) echo macos-arm64 ;;
        x86_64-pc-windows-msvc) echo windows-x64 ;;
        x86_64-unknown-linux-gnu) echo linux-x86_64 ;;
        *)
            echo "No release package is defined for this system." >&2
            exit 1
            ;;
    esac
}

zip_folder() {
    (cd "$(dirname "$1")" && "$python" -I -m zipfile -c "$2" "$(basename "$1")")
}

finish() {
    local archive=$1
    echo "$(sha256 "$archive")  $(basename "$archive")" > "$archive.sha256"
    if [ -n "${GITHUB_OUTPUT:-}" ]; then echo "archive=$archive" >> "$GITHUB_OUTPUT"; fi
    echo "$archive"
}

info_plist() {
    cat << EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key>
    <string>hinagata</string>
    <key>CFBundleIconFile</key>
    <string>hinagata</string>
    <key>CFBundleIdentifier</key>
    <string>app.hinagata.Hinagata</string>
    <key>CFBundleName</key>
    <string>Hinagata</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleShortVersionString</key>
    <string>$1</string>
    <key>CFBundleVersion</key>
    <string>$1</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.graphics-design</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSLocalNetworkUsageDescription</key>
    <string>Hinagata uses the local network to find and connect to people you share a project with.</string>
</dict>
</plist>
EOF
}

# Writes the folder $1 as a disk image to $2. On a busy machine hdiutil can find its own volume in use.
disk_image() {
    local try
    for try in 1 2 3; do
        if hdiutil create -quiet -volname Hinagata -srcfolder "$1" -fs HFS+ -format ULMO -ov "$2"; then return; fi
        echo "hdiutil failed (attempt $try)." >&2
        sleep 5
    done
    return 1
}

native() {
    local version=$1 bin=$2 notices=$3 out=$4
    local system name archive helper
    system=$(system)
    name=hinagata-$version-$system
    helper=$(dirname "$bin")/hinagata-mcp
    if [[ $system == windows-* ]]; then helper=$helper.exe; fi
    [ -s "$helper" ] || { echo "Missing desktop helper $helper." >&2; exit 1; }
    mkdir -p "$out"
    out=$(cd "$out" && pwd)
    case $system in
        macos-*)
            local app=$work/image/Hinagata.app
            local contents=$app/Contents
            mkdir -p "$contents/MacOS" "$contents/Resources"
            cp "$bin" "$contents/MacOS/hinagata"
            cp "$helper" "$contents/MacOS/hinagata-mcp"
            codesign --force --sign - "$contents/MacOS/hinagata-mcp"
            codesign --verify --strict "$contents/MacOS/hinagata-mcp"
            cp -R "$notices" "$contents/Resources/licenses"
            cp "$root/packaging/icon/hinagata.icns" "$contents/Resources/hinagata.icns"
            info_plist "$version" > "$contents/Info.plist"
            # Without a signature over the whole bundle a downloaded app counts as damaged, not as unsigned.
            codesign --force --sign - "$app"
            codesign --verify --strict "$app"
            ln -s /Applications "$work/image/Applications"
            archive=$out/$name.dmg
            disk_image "$work/image" "$archive"
            ;;
        windows-*)
            mkdir "$work/$name"
            cp "$bin" "$work/$name/hinagata.exe"
            cp "$helper" "$work/$name/hinagata-mcp.exe"
            cp -R "$notices" "$work/$name/licenses"
            archive=$out/$name.zip
            zip_folder "$work/$name" "$archive"
            ;;
        linux-*)
            mkdir "$work/$name"
            cp "$bin" "$work/$name/hinagata"
            cp "$helper" "$work/$name/hinagata-mcp"
            cp -R "$notices" "$work/$name/licenses"
            archive=$out/$name.tar.gz
            tar -czf "$archive" -C "$work" "$name"
            ;;
    esac
    finish "$archive"
}

installer() {
    local version=$1 zip=$2 out=$3
    local name iscc
    name=hinagata-$version-windows-x64
    iscc=${RELEASE_ISCC:-/c/Program Files (x86)/Inno Setup 6/ISCC.exe}
    [ -f "$iscc" ] || { echo "Inno Setup 6 was not found at $iscc." >&2; exit 1; }
    mkdir -p "$out"
    out=$(cd "$out" && pwd)
    "$python" -I -m zipfile -e "$zip" "$work"
    # MSYS would turn the switches of ISCC into paths.
    MSYS2_ARG_CONV_EXCL='*' "$iscc" /Qp "/DVersion=$version" "/DSource=$(cygpath -w "$work/$name")" \
        "/DOutput=$(cygpath -w "$out")" "/DName=$name-setup" "$(cygpath -w "$root/packaging/windows/hinagata.iss")" >&2
    finish "$out/$name-setup.exe"
}

web() {
    local version=$1 site=$2 notices=$3 out=$4
    local name=hinagata-$version-web
    mkdir -p "$out"
    out=$(cd "$out" && pwd)
    cp -R "$site" "$work/$name"
    cp -R "$notices" "$work/$name/licenses"
    zip_folder "$work/$name" "$out/$name.zip"
    finish "$out/$name.zip"
}

licenses() {
    local version=$1 notices=$2 out=$3
    local name=hinagata-$version-licenses
    mkdir -p "$out"
    out=$(cd "$out" && pwd)
    cp -R "$notices" "$work/$name"
    zip_folder "$work/$name" "$out/$name.zip"
    finish "$out/$name.zip"
}

unpack() {
    local archive=$1 dir=$2
    mkdir "$dir"
    case $archive in
        *-macos-*.dmg)
            hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/mount" "$archive"
            ditto "$work/mount/Hinagata.app" "$dir/Hinagata.app"
            hdiutil detach -quiet "$work/mount" || hdiutil detach -quiet -force "$work/mount"
            echo "$dir/Hinagata.app/Contents/MacOS/hinagata"
            ;;
        *-windows-*.zip)
            "$python" -I -m zipfile -e "$archive" "$dir"
            echo "$dir/$(basename "$archive" .zip)/hinagata.exe"
            ;;
        *-linux-*.tar.gz)
            tar -xzf "$archive" -C "$dir"
            echo "$dir/$(basename "$archive" .tar.gz)/hinagata"
            ;;
        *)
            echo "$archive is no native package." >&2
            exit 1
            ;;
    esac
}

runtime() {
    local exe=$1 dumpbin dlls linked
    dumpbin=${RELEASE_DUMPBIN:-}
    if [ -z "$dumpbin" ]; then
        dumpbin=$("/c/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe" -latest -find 'VC/Tools/MSVC/**/bin/Hostx64/x64/dumpbin.exe' | head -n 1)
        [ -n "$dumpbin" ] || { echo "dumpbin.exe was not found." >&2; exit 1; }
        dumpbin=$(cygpath -u "$dumpbin")
    fi
    dlls=$("$dumpbin" //nologo //dependents "$exe" | tr -d '\r' | sed -n 's/^ *\([A-Za-z0-9_.-]*\.[dD][lL][lL]\) *$/\1/p')
    echo "$exe imports: $(tr '\n' ' ' <<< "$dlls")"
    grep -q -i -x 'kernel32\.dll' <<< "$dlls" || { echo "::error::No imports were read from $exe." >&2 && exit 1; }
    linked=$(grep -i -E '^(vcruntime|msvcp|concrt|vcomp|vccorlib|ucrtbase|api-ms-win-crt-)' <<< "$dlls" || true)
    [ -z "$linked" ] || { echo "::error::The app imports $(tr '\n' ' ' <<< "$linked")but links the C and C++ runtime in (.cargo/config.toml)." >&2 && exit 1; }
}

case "${1:-}:$#" in
    native:5 | installer:4 | web:5 | licenses:4 | unpack:3 | runtime:2) "$@" ;;
    *) usage ;;
esac

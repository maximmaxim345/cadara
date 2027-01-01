#!/usr/bin/env bash
# Installs, starts, updates and removes Hinagata with its Windows installer, on a runner of CI.
#
#   ci/release-installer-test.sh SETUP DIR
#
# DIR must not exist yet and must hold no space. The logs of the installer and the app go there.
# It works on the account it runs under and writes a project folder into it, so it refuses to run
# elsewhere.
set -euo pipefail

setup=${1:?usage: $0 SETUP DIR}
dir=${2:?DIR missing}
ci=$(cd "$(dirname "$0")" && pwd)
[ -n "${GITHUB_ACTIONS:-}" ] || { echo "This installs into your account, so it only runs in CI." >&2; exit 2; }

fail() {
    echo "::error::$*"
    exit 1
}

mkdir "$dir"
dir=$(cd "$dir" && pwd)
app=$(cygpath -u "$LOCALAPPDATA")/Programs/Hinagata
menu="$(cygpath -u "$APPDATA")/Microsoft/Windows/Start Menu/Programs/Hinagata.lnk"
project=$(cygpath -u "$USERPROFILE")/Hinagata/Kept/project.log
silent=(/VERYSILENT /SUPPRESSMSGBOXES /NORESTART)
[ ! -e "$app" ] && [ ! -e "$project" ] || fail "Hinagata or its projects are on this runner already."
mkdir -p "$(dirname "$project")"
echo kept > "$project"

run_setup() { MSYS2_ARG_CONV_EXCL='*' "$setup" "${silent[@]}" "/LOG=$(cygpath -w "$dir/$1.log")"; }
install() {
    run_setup "$1" || fail "The installer failed, see $1.log."
    for file in hinagata.exe hinagata-mcp.exe licenses/NOTICE.txt unins000.exe; do
        [ -s "$app/$file" ] || fail "The installer wrote no $file."
    done
}

install install
[ -s "$menu" ] || fail "The Start menu has no Hinagata."
# shellcheck disable=SC2016 # PowerShell reads the variable.
target=$(MENU=$(cygpath -w "$menu") powershell -NoProfile -Command '(New-Object -ComObject WScript.Shell).CreateShortcut($env:MENU).TargetPath' | tr -d '\r')
[ "$(cygpath -u "$target")" = "$app/hinagata.exe" ] || fail "The Start menu opens $target."
"$ci/release-smoke.sh" start "$app/hinagata.exe" "$dir/start"

# A file of the user inside a folder of the app.
echo mine > "$app/licenses/receipt.txt"
# Some bytes at the end tell the old programs from the new ones and don't matter to Windows.
mkdir "$dir/new" "$dir/old" "$dir/projects"
cp "$app/hinagata.exe" "$app/hinagata-mcp.exe" "$dir/new/"
for file in hinagata.exe hinagata-mcp.exe; do echo old >> "$app/$file"; done
cp "$app/hinagata.exe" "$app/hinagata-mcp.exe" "$dir/old/"
all_are() {
    for file in hinagata.exe hinagata-mcp.exe; do
        cmp -s "$app/$file" "$dir/$1/$file" || fail "$file is not the $1 one $2."
    done
}

# While the app is open the installer changes nothing. A person gets a question, this run the answer no.
CADARA_PROJECTS_DIR=$(cygpath -m "$dir/projects") "$app/hinagata.exe" > "$dir/open.log" 2>&1 &
window=$!
sleep 20
kill -0 "$window" 2> /dev/null || fail "The app did not stay open for the update, see open.log."
if run_setup refused; then fail "The installer went on while the app was open."; fi
all_are old "after an update that was refused"
kill -0 "$window" 2> /dev/null || fail "The installer ended the open app."
# Asks the window to close, as its close button does.
taskkill //PID "$(cat "/proc/$window/winpid")"
status=0
wait "$window" || status=$?
[ "$status" = 0 ] || fail "The app ended with status $status when it was asked to close."

# The helper ends with the window, so another program without one stands in for a helper that hangs,
# and for the one of a copy from the zip package.
mkdir "$dir/portable"
cp "$(command -v sleep)" "$app/hinagata-mcp.exe"
cp "$(command -v sleep)" "$dir/portable/hinagata-mcp.exe"
"$app/hinagata-mcp.exe" 900 &
helper=$!
"$dir/portable/hinagata-mcp.exe" 900 &
portable=$!
sleep 2
kill -0 "$helper" "$portable" 2> /dev/null || fail "The stand-ins for the helper did not run."
if run_setup busy; then fail "The installer went on while the helper was in use."; fi
cmp -s "$app/hinagata.exe" "$dir/old/hinagata.exe" || fail "The installer changed the app while the helper was in use."
kill -0 "$helper" 2> /dev/null || fail "The installer ended the helper that was in use."
kill "$helper"
wait "$helper" || true
install update
all_are new "after the update"
kill -0 "$portable" 2> /dev/null || fail "The update ended the helper of another copy."
kill "$portable"
wait "$portable" || true
[ "$(cat "$app/licenses/receipt.txt")" = mine ] || fail "The update removed a file of the user."
"$ci/release-smoke.sh" start "$app/hinagata.exe" "$dir/updated"

MSYS2_ARG_CONV_EXCL='*' "$app/unins000.exe" "${silent[@]}"
# It goes on from a copy of itself, which also removes its own file.
for _ in $(seq 60); do
    [ -e "$app/unins000.exe" ] || break
    sleep 0.5
done
sleep 1
left=$(cd "$app" && find . -type f)
[ "$left" = ./licenses/receipt.txt ] || fail "Removing Hinagata should leave the file of the user alone, but left: $left"
rm -r "$app"
[ ! -e "$menu" ] || fail "Removing Hinagata left it in the Start menu."
[ "$(cat "$project")" = kept ] || fail "Removing Hinagata touched a project."
rm -r "$(dirname "$project")"
echo "Installed, started, updated and removed Hinagata, and refused an update while it was open. The project and a file of the user stayed."

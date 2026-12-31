#!/usr/bin/env bash
# Rehearses the Release workflow's scripts on this machine, without GitHub.
#
#   ci/release-rehearsal.sh
#
# ci/release-check.sh runs on a scratch repository with version bumps, merges, later commits and
# changed format and module versions. ci/release-github.sh runs against ci/release-fake-gh.py: the
# lookups, a first release, failed and broken off uploads with the attempts after them, a second
# run with new packages, a failed final check, dry runs, other drafts and the refusals. The import
# check of ci/release-package.sh runs against a stand-in for dumpbin.
set -euo pipefail

ci=$(cd "$(dirname "$0")" && pwd)
python=$(command -v python3 || command -v python)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
checks=0
failures=0

pass() {
    echo "ok: $*"
    checks=$((checks + 1))
}
miss() {
    echo "FAILED: $*"
    checks=$((checks + 1))
    failures=$((failures + 1))
}
expect() {
    local what=$1
    shift
    if "$@" > "$scratch/out" 2>&1; then pass "$what"; else
        miss "$what"
        sed 's/^/    /' "$scratch/out"
    fi
}
refuse() {
    local what=$1 message=$2
    shift 2
    if "$@" > "$scratch/out" 2>&1; then
        miss "$what (it succeeded)"
    elif grep -q "$message" "$scratch/out"; then pass "$what"; else
        miss "$what (other error)"
        sed 's/^/    /' "$scratch/out"
    fi
}
# Counts as a check of its own: the condition in the remaining arguments holds.
holds() {
    local what=$1
    shift
    if "$@"; then pass "$what"; else miss "$what"; fi
}

echo "== ci/release-check.sh"
repo=$scratch/repo
mkdir -p "$repo/ci" "$repo/crates/project/src" "$repo/crates/part/src" "$repo/.github/workflows"
cp "$ci/release-check.sh" "$repo/ci/"
git -C "$repo" init -q -b main
git -C "$repo" config user.name rehearsal
git -C "$repo" config user.email rehearsal@localhost
set_version() {
    printf '[workspace]\n\n[workspace.package]\nversion = "%s"\n\n[patch.crates-io]\n' "$1" > "$repo/Cargo.toml"
    printf '[[package]]\nname = "cadara"\nversion = "%s"\n' "${2:-$1}" > "$repo/Cargo.lock"
}
set_format() { printf 'pub const FORMAT_VERSION: u16 = %s;\n' "$1" > "$repo/crates/project/src/format.rs"; }
set_module() { printf 'impl module::Module for Part {\n    fn name() -> String {\n        "Part".to_string()\n    }\n\n    fn version() -> u32 {\n        %s\n    }\n}\n' "$1" > "$repo/crates/part/src/${2:-lib.rs}"; }
move_module() {
    git -C "$repo" mv crates/part/src/lib.rs crates/part/src/module.rs
    echo 'mod module;' > "$repo/crates/part/src/lib.rs"
}
constant_module() { printf 'impl Module for Part {\n    fn version() -> u32 {\n        VERSION\n    }\n}\n' > "$repo/crates/part/src/module.rs"; }
set_drafter() { printf 'jobs:\n  draft:\n    env:\n      FIRST_VERSION: %s\n      FIRST_FROM: %s\n' "$1" "$2" > "$repo/.github/workflows/release-drafter.yml"; }
commit() { git -C "$repo" add -A && git -C "$repo" commit -q --allow-empty -m "$1" && git -C "$repo" rev-parse HEAD; }
# Merges a branch with one commit into main, as a pull request does.
merge() {
    local message=$1
    shift
    git -C "$repo" checkout -q -b topic
    "$@"
    commit "$message" > /dev/null
    git -C "$repo" checkout -q main
    git -C "$repo" merge -q --no-ff topic -m "$message (#1)"
    git -C "$repo" branch -q -d topic
    git -C "$repo" rev-parse HEAD
}
check() { (cd "$repo" && ci/release-check.sh "$@"); }

set_version 0.1.0 && set_format 1 && set_module 1
start=$(commit "feat: start")
git -C "$repo" tag v0.1.0
merge "fix: a fix" set_module 1 > /dev/null
bump=$(merge "chore: release 0.1.1" set_version 0.1.1)
merge "feat: merged after the bump" set_format 1 > /dev/null
expect "finds the bump commit behind a later merge" check 0.1.1 v0.1.0
holds "names the merge commit of the bump" grep -q "commit=$bump" "$scratch/out"
merge "docs: merged while the release runs" set_format 1 > /dev/null
expect "a commit merged after the first check changes nothing" check 0.1.1 v0.1.0
holds "names the same commit again" grep -q "commit=$bump" "$scratch/out"
holds "gives no notes baseline after a release" grep -q '^from=$' "$scratch/out"
refuse "refuses a version without a bump commit" "No commit" check 0.1.2 v0.1.0
refuse "refuses a version that is not higher than the last release" "not higher" check 0.1.1 v0.1.1
refuse "refuses a malformed version" "no version of the form" check v0.1.2

bump=$(merge "chore: release 0.1.2" set_version 0.1.2 0.1.1)
refuse "refuses a Cargo.lock that disagrees" "Cargo.lock" check 0.1.2 v0.1.0
merge "fix: lock" set_version 0.1.2 > /dev/null
git -C "$repo" tag v0.1.2 "$bump"

merge "refactor: move the module" move_module > /dev/null
merge "chore: release 0.1.3" set_version 0.1.3 > /dev/null
expect "takes a patch release when a module only moved to another file" check 0.1.3 v0.1.2

merge "fix: raise the module version" set_module 2 module.rs > /dev/null
merge "chore: release 0.1.4" set_version 0.1.4 > /dev/null
refuse "refuses a patch release after a module version rose" "must raise the minor" check 0.1.4 v0.1.2
merge "chore: release 0.2.1" set_version 0.2.1 > /dev/null
refuse "refuses a minor release that does not start at patch 0" "must raise the minor" check 0.2.1 v0.1.2
merge "chore: release 0.2.0" set_version 0.2.0 > /dev/null
refuse "refuses a version that goes down" "no raise" check 0.2.0 v0.1.2
bump=$(merge "chore: release 0.3.0" set_version 0.3.0)
expect "takes a minor release after a module version rose" check 0.3.0 v0.1.2
git -C "$repo" tag v0.3.0 "$bump"

merge "fix: raise the format version" set_format 2 > /dev/null
merge "chore: release 0.3.1" set_version 0.3.1 > /dev/null
refuse "refuses a patch release after the format version rose" "must raise the minor" check 0.3.1 v0.3.0
merge "refactor: name the module version" constant_module > /dev/null
merge "chore: release 0.4.0" set_version 0.4.0 > /dev/null
refuse "refuses a module version it cannot read" "is no number" check 0.4.0 v0.3.0
merge "fix: read the version again" set_module 2 module.rs > /dev/null
rm "$repo/crates/project/src/format.rs"
merge "refactor: move the format version" true > /dev/null
merge "chore: release 0.5.0" set_version 0.5.0 > /dev/null
refuse "refuses a format version it cannot find" "No FORMAT_VERSION" check 0.5.0 v0.3.0

refuse "refuses a first release without release-drafter.yml" "FIRST_VERSION" check 0.5.0
set_drafter 0.4.0 "$start"
commit "ci: draft release notes" > /dev/null
refuse "refuses a first release other than FIRST_VERSION" "The first release is 0.4.0" check 0.5.0
set_drafter 0.5.0 "$start"
commit "ci: start at 0.5.0" > /dev/null
expect "takes the first release that release-drafter.yml names" check 0.5.0
holds "gives FIRST_FROM as the notes baseline" grep -q "^from=$start$" "$scratch/out"
drop_first() { set_version 0.5.1 && set_drafter 0.5.1 "$start"; }
merge "chore: release 0.5.1 instead of the dropped 0.5.0" drop_first > /dev/null
expect "takes a dropped first release's successor once FIRST_VERSION follows" check 0.5.1

echo "== ci/release-github.sh"
mkdir "$scratch/bin"
printf '#!/bin/sh\nexec "%s" -I "%s" "$@"\n' "$python" "$ci/release-fake-gh.py" > "$scratch/bin/gh"
chmod +x "$scratch/bin/gh"
export PATH="$scratch/bin:$PATH" GITHUB_REPOSITORY=owner/repo FAKE_GH_STATE=$scratch/state.json FAKE_GH_LOG=$scratch/log
unset GITHUB_OUTPUT GITHUB_STEP_SUMMARY RELEASE_DRY_RUN RELEASE_FAIL_AFTER FAKE_GH_FAIL FAKE_GH_FAIL_UPLOAD FAKE_GH_CORRUPT_UPLOAD FAKE_GH_STRAY_ASSET
built=1111111111111111111111111111111111111111
other=2222222222222222222222222222222222222222
github=$ci/release-github.sh

# Writes five packages with their .sha256 into the folder $1, their content marked by $2.
packages() {
    local name
    mkdir -p "$1"
    for name in hinagata-0.2.0-macos-arm64.dmg hinagata-0.2.0-windows-x64.zip hinagata-0.2.0-linux-x86_64.tar.gz hinagata-0.2.0-web.zip hinagata-0.2.0-licenses.zip; do
        printf '%s %s\n' "$name" "$2" > "$1/$name"
        (cd "$1" && if command -v sha256sum > /dev/null; then sha256sum "$name"; else shasum -a 256 "$name"; fi) > "$1/$name.sha256"
    done
}
packages "$scratch/dist1" "first build"
packages "$scratch/dist2" "second build"
echo "- Feature (#1)" > "$scratch/notes.md"

state() {
    "$python" -I -c "import json, sys; json.dump({'next_id': 100, 'refs': {}, 'releases': [], 'runs': []}, open(sys.argv[1], 'w'))" "$FAKE_GH_STATE"
    : > "$FAKE_GH_LOG"
}
query() { "$python" -I -c "import json, sys; state = json.load(open(sys.argv[1])); print(eval(sys.argv[2]))" "$FAKE_GH_STATE" "$1"; }
change() { "$python" -I -c "import json, sys; state = json.load(open(sys.argv[1])); exec(sys.argv[2]); json.dump(state, open(sys.argv[1], 'w'))" "$FAKE_GH_STATE" "$1"; }
ours() { query "sorted(a['name'] + ':' + a['state'] for r in state['releases'] if r['prerelease'] and r.get('author', {}).get('login') == 'github-actions[bot]' for a in r['assets'])"; }
# Adds a release: TAG, draft or published, pre or normal, and its author.
add_release() {
    change "state['next_id'] += 1
state['releases'].append({'id': state['next_id'], 'tag_name': '$1', 'draft': '$2' == 'draft', 'prerelease': '$3' == 'pre', 'target_commitish': 'main', 'name': '$1', 'body': 'kept', 'author': {'login': '$4'}, 'assets': []})"
}
# Adds a push run: workflow NAME, run number, attempt, conclusion and commit.
add_run() {
    change "state['runs'].append({'name': '$1', 'run_number': $2, 'run_attempt': $3, 'status': 'completed', 'conclusion': '$4', 'head_sha': '$5', 'event': 'push'})"
}
publish() { "$github" publish 0.2.0 "${2:-$built}" "$scratch/notes.md" "$scratch/$1"; }
all_six="['SHA256SUMS:uploaded', 'hinagata-0.2.0-licenses.zip:uploaded', 'hinagata-0.2.0-linux-x86_64.tar.gz:uploaded', 'hinagata-0.2.0-macos-arm64.dmg:uploaded', 'hinagata-0.2.0-web.zip:uploaded', 'hinagata-0.2.0-windows-x64.zip:uploaded']"
no_sums="['hinagata-0.2.0-licenses.zip:uploaded', 'hinagata-0.2.0-linux-x86_64.tar.gz:uploaded', 'hinagata-0.2.0-macos-arm64.dmg:uploaded', 'hinagata-0.2.0-web.zip:uploaded', 'hinagata-0.2.0-windows-x64.zip:uploaded']"

state
expect "last gives nothing when no release exists" "$github" last
holds "and prints no tag" test ! -s "$scratch/out"
add_release v0.1.0 published normal someone
add_release v0.1.1 published pre someone
add_release v0.3.0 draft normal 'github-actions[bot]'
expect "last finds the newest published release" "$github" last
holds "and it is v0.1.0" test "$(cat "$scratch/out")" = v0.1.0
refuse "last fails when the releases cannot be listed" "Could not list the releases" env FAKE_GH_FAIL="GET releases" "$github" last

export RELEASE_REQUIRED=$'Build and Test\nRelease Builds'
add_run "Build and Test" 1 1 failure "$built"
add_run "Build and Test" 2 1 success "$built"
refuse "checks refuses a workflow without a run" "Release Builds has no successful" "$github" checks "$built"
add_run "Release Builds" 3 1 cancelled "$built"
refuse "checks refuses a cancelled run" "Release Builds has no successful" "$github" checks "$built"
change "state['runs'][-1].update(run_attempt=2, conclusion='success')"
expect "checks takes a run that passed on its second attempt" "$github" checks "$built"
add_run "Build and Test" 4 1 failure "$built"
refuse "checks goes by the newest run of a workflow" "Build and Test has no successful" "$github" checks "$built"
refuse "checks fails when the runs cannot be listed" "502" env FAKE_GH_FAIL="GET actions" "$github" checks "$built"

state
add_release v0.2.0 draft normal 'github-actions[bot]'
add_release v0.2.0 draft normal someone
expect "a first run tags, drafts and uploads" publish dist1
holds "the tag points at the built commit" test "$(query "state['refs']")" = "{'refs/tags/v0.2.0': '$built'}"
holds "the new draft is a pre-release at the built commit" test "$(query "[(r['draft'], r['prerelease'], r['target_commitish']) for r in state['releases'] if r['body'] != 'kept']")" = "[(True, True, '$built')]"
holds "the draft holds the packages and SHA256SUMS" test "$(ours)" = "$all_six"
holds "release-drafter's and a person's draft stay untouched" test "$(query "[(r['author']['login'], r['body'], r['draft'], r['prerelease']) for r in state['releases'] if r['body'] == 'kept']")" = "[('github-actions[bot]', 'kept', True, False), ('someone', 'kept', True, False)]"
holds "the log names the draft to publish" grep -q "Publish only draft" "$scratch/out"

state
expect "a dry run passes" env RELEASE_DRY_RUN=1 "$github" publish 0.2.0 "$built" "$scratch/notes.md" "$scratch/dist1"
holds "a dry run writes nothing" test ! -s "$FAKE_GH_LOG"

state
add_release v0.2.0 draft pre someone
refuse "the rehearsed failed upload stops after one asset" "Rehearsal: stopping after 1 uploads" env RELEASE_FAIL_AFTER=1 "$github" publish 0.2.0 "$built" "$scratch/notes.md" "$scratch/dist1"
holds "the draft holds one asset and no SHA256SUMS" test "$(ours)" = "['hinagata-0.2.0-licenses.zip:uploaded']"
expect "a second attempt of the same run completes the draft" publish dist1
holds "the second attempt keeps the uploaded asset" grep -q "Kept hinagata-0.2.0-licenses.zip" "$scratch/out"
holds "the draft holds everything" test "$(ours)" = "$all_six"
holds "a person's pre-release draft stays untouched" test "$(query "[(r['body'], len(r['assets'])) for r in state['releases'] if r['author']['login'] == 'someone']")" = "[('kept', 0)]"
holds "there is still one draft of this workflow" test "$(query "len(state['releases'])")" = 2

state
refuse "an upload that breaks off fails the run" "broke off" env FAKE_GH_FAIL_UPLOAD=hinagata-0.2.0-web.zip "$github" publish 0.2.0 "$built" "$scratch/notes.md" "$scratch/dist1"
expect "the next attempt replaces the broken asset" publish dist1
holds "the broken asset was deleted" grep -q "delete asset hinagata-0.2.0-web.zip" "$FAKE_GH_LOG"
holds "the draft holds everything after the broken upload" test "$(ours)" = "$all_six"

dry_log=$(mktemp)
cp "$FAKE_GH_STATE" "$scratch/before.json"
expect "a dry run on a finished draft passes" env RELEASE_DRY_RUN=1 FAKE_GH_LOG="$dry_log" "$github" publish 0.2.0 "$built" "$scratch/notes.md" "$scratch/dist2"
holds "a dry run on a finished draft changes nothing" cmp -s "$FAKE_GH_STATE" "$scratch/before.json"
rm -f "$dry_log"

rm "$scratch/dist2/hinagata-0.2.0-licenses.zip" "$scratch/dist2/hinagata-0.2.0-licenses.zip.sha256"
: > "$FAKE_GH_LOG"
expect "a second run with new packages replaces them all" publish dist2
holds "SHA256SUMS goes before anything else changes" test "$(head -n 1 "$FAKE_GH_LOG")" = "delete asset SHA256SUMS"
holds "SHA256SUMS comes last" test "$(tail -n 1 "$FAKE_GH_LOG")" = "upload SHA256SUMS"
holds "the second run makes no other release" test "$(query "len(state['releases'])")" = 1
holds "the second run leaves the tag" test "$(query "state['refs']")" = "{'refs/tags/v0.2.0': '$built'}"
holds "the asset the second run did not build is deleted" grep -q "delete asset hinagata-0.2.0-licenses.zip" "$FAKE_GH_LOG"
holds "the second run uploads 4 packages and SHA256SUMS" test "$(grep -c '^upload ' "$FAKE_GH_LOG")" = 5

: > "$FAKE_GH_LOG"
expect "a run with the same packages passes" publish dist2
holds "it keeps every package and uploads only SHA256SUMS" test "$(grep '^upload ' "$FAKE_GH_LOG")" = "upload SHA256SUMS"

refuse "refuses to move a tag" "never moves a tag" publish dist2 "$other"
change "state['releases'][0].update(draft=False, prerelease=False)"
refuse "refuses a published release" "already published" publish dist2

state
refuse "a failed final check fails the run" "do not match SHA256SUMS" env FAKE_GH_CORRUPT_UPLOAD=hinagata-0.2.0-web.zip "$github" publish 0.2.0 "$built" "$scratch/notes.md" "$scratch/dist1"
holds "and leaves the draft without SHA256SUMS" test "$(ours)" = "$no_sums"
expect "the next attempt replaces the corrupted asset" publish dist1
holds "the draft holds everything after the corrupted upload" test "$(ours)" = "$all_six"

state
refuse "an asset SHA256SUMS does not list fails the run" "does not list" env FAKE_GH_STRAY_ASSET=stray.txt "$github" publish 0.2.0 "$built" "$scratch/notes.md" "$scratch/dist1"
holds "and leaves the draft without SHA256SUMS" test "$(query "sorted(a['name'] for r in state['releases'] for a in r['assets'] if a['name'] == 'SHA256SUMS')")" = "[]"

state
change "state['refs']['refs/tags/v0.2.0'] = 'tagobject'
state['annotated'] = {'refs/tags/v0.2.0': {'object': 'tagobject', 'commit': '$built'}}"
expect "takes an annotated tag at the built commit" publish dist1
refuse "refuses an annotated tag at another commit" "never moves a tag" publish dist1 "$other"

state
packages "$scratch/dist3" "third build"
echo tampered >> "$scratch/dist3/hinagata-0.2.0-web.zip"
refuse "refuses a package that does not match its .sha256" "does not match" publish dist3
holds "a refused package writes nothing" test ! -s "$FAKE_GH_LOG"

state
add_release v0.2.0 draft pre 'github-actions[bot]'
add_release v0.2.0 draft pre 'github-actions[bot]'
refuse "refuses two draft pre-releases of this workflow for one version" "Several draft pre-releases" publish dist1
holds "two drafts of this workflow write nothing" test ! -s "$FAKE_GH_LOG"

echo "== ci/release-package.sh native"
expect "native archives include the desktop helper and notices" "$ci/release-package-test.sh"

echo "== ci/release-package.sh runtime"
cat > "$scratch/dumpbin" << 'DUMPBIN'
#!/usr/bin/env bash
printf 'Dump of file %s\r\n\r\nFile Type: EXECUTABLE IMAGE\r\n\r\n  Image has the following dependencies:\r\n\r\n' "$3"
for dll in $FAKE_IMPORTS; do printf '    %s\r\n' "$dll"; done
printf '\r\n  Summary\r\n'
DUMPBIN
chmod +x "$scratch/dumpbin"
imports() { FAKE_IMPORTS=$1 RELEASE_DUMPBIN=$scratch/dumpbin "$ci/release-package.sh" runtime hinagata.exe; }
expect "passes an app that imports only system DLLs" imports "KERNEL32.dll USER32.dll ntdll.dll api-ms-win-core-synch-l1-2-0.dll"
refuse "refuses an app that imports VCRUNTIME140.dll" "imports VCRUNTIME140.dll" imports "KERNEL32.dll VCRUNTIME140.dll"
refuse "refuses an app that imports MSVCP140_2.dll" "imports MSVCP140_2.dll" imports "KERNEL32.dll MSVCP140_2.dll"
refuse "refuses an app that imports the UCRT" "imports api-ms-win-crt-runtime-l1-1-0.dll" imports "KERNEL32.dll api-ms-win-crt-runtime-l1-1-0.dll"
refuse "refuses output it reads no imports from" "No imports were read" imports ""

echo
if [ "$failures" = 0 ]; then echo "The rehearsal passed $checks checks."; else
    echo "$failures of $checks checks failed."
    exit 1
fi

#!/usr/bin/env bash
# Rehearses the Release workflow's scripts on this machine, without GitHub.
#
#   ci/release-rehearsal.sh
#
# ci/release-check.sh and ci/release-version.sh run on a scratch repository with merges, releases,
# changed format and module versions, tags that were never published and pre-releases. ci/release-github.sh runs
# against ci/release-fake-gh.py and a scratch remote: the lookups, a first release, failed and broken
# off uploads with the attempts after them, a tag without its release, a second run with new packages,
# a failed final check, dry runs, other drafts, the site and the refusals. The import check of
# ci/release-package.sh runs against a stand-in for dumpbin.
set -euo pipefail

ci=$(cd "$(dirname "$0")" && pwd)
python=$(command -v python3 || command -v python)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
# The same on every computer: git knows nobody's name and does not guess one.
printf '[user]\n\tuseConfigOnly = true\n' > "$scratch/gitconfig"
export GIT_CONFIG_GLOBAL=$scratch/gitconfig GIT_CONFIG_NOSYSTEM=1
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

echo "== ci/release-check.sh and ci/release-version.sh"
repo=$scratch/repo
mkdir -p "$repo/ci" "$repo/crates/project/src" "$repo/crates/part/src" "$repo/.github/workflows"
cp "$ci/release-check.sh" "$ci/release-version.sh" "$repo/ci/"
git -C "$repo" init -q -b main
sign_as() { git -C "$1" config user.name rehearsal && git -C "$1" config user.email rehearsal@localhost; }
sign_as "$repo"
set_version() {
    printf '[workspace]\n\n[workspace.package]\nversion = "%s"\n\n[patch.crates-io]\n' "$1" > "$repo/Cargo.toml"
    printf '[[package]]\nname = "cadara"\nversion = "%s"\ndependencies = [\n "other",\n]\n\n[[package]]\nname = "other"\nversion = "0.2.0"\nsource = "registry"\n\n[[package]]\nname = "storage"\nversion = "%s"\n' "$1" "${2:-$1}" > "$repo/Cargo.lock"
}
set_format() { mkdir -p "$repo/crates/project/src" && printf 'pub const FORMAT_VERSION: u16 = %s;\n' "$1" > "$repo/crates/project/src/format.rs"; }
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
# Runs the check on the tip of main, as a run of the workflow does, and goes back there.
check() {
    local status=0
    (cd "$repo" && ci/release-check.sh "$@") || status=$?
    git -C "$repo" checkout -q main
    return "$status"
}
gave() { sed -n "s/^$1=//p" "$scratch/out"; }
# Tags the commit of the last check as a release that got as far as its tag.
tag() { git -C "$repo" tag "$1" "$(gave commit)"; }

set_version 0.0.0-dev && set_format 1 && set_module 1
start=$(commit "feat: start")
refuse "refuses a first release without release-drafter.yml" "FIRST_VERSION" check "" ""
set_drafter 0.2.0 "$start"
tip=$(merge "ci: draft release notes" true)
expect "takes the first version when none is typed" check "" ""
holds "and it is FIRST_VERSION" test "$(gave version)" = 0.2.0
holds "made on the tip of main" test "$(gave parent)" = "$tip"
holds "with FIRST_FROM as the start of the notes" test "$(gave from)" = "$start"
first=$(gave commit)
expect "the version commit changes the two files" git -C "$repo" diff --stat "$tip" "$first" -- . ':!Cargo.toml' ':!Cargo.lock'
holds "and nothing else" test ! -s "$scratch/out"
holds "it gives every package of the workspace the version" test "$(git -C "$repo" show "$first:Cargo.lock" | grep -c '^version = "0.2.0"$')" = 3
holds "it keeps the rest of the files byte for byte" test "$(git -C "$repo" show "$first:Cargo.lock" | sed '3s/0.2.0/0.0.0-dev/; 15s/0.2.0/0.0.0-dev/')" = "$(cat "$repo/Cargo.lock")"
holds "main stays at the development version" test "$(git -C "$repo" show main:Cargo.toml | grep -c '0.0.0-dev')" = 1
refuse "refuses a first release other than FIRST_VERSION" "The first release is 0.2.0" check "" "" 0.3.0
refuse "refuses a malformed version" "no version of the form" check "" "" v0.2.0
expect "takes the first version typed" check "" "" 0.2.0
holds "and makes the same commit again" test "$(gave commit)" = "$first"

git clone -q --depth 1 "file://$repo" "$scratch/shallow"
other() { (cd "$scratch/shallow" && env TZ=Asia/Tokyo GIT_AUTHOR_NAME=x ci/release-version.sh "$@"); }
expect "another computer makes the same version commit" other 0.2.0 "$first"
holds "and has it checked out" test "$(git -C "$scratch/shallow" rev-parse HEAD)" = "$first"
holds "without a change left over" test -z "$(git -C "$scratch/shallow" status --porcelain)"
git -C "$scratch/shallow" checkout -q main
refuse "refuses another version commit than the one expected" "not $first" other 0.2.1 "$first"

expect "finds the first version once more" check "" ""
tag v0.2.0
expect "finishes a tag that was not published when nothing was merged since" check "" ""
holds "on the commit of that tag" test "$(gave commit)" = "$first"
expect "also when its version is typed" check "" "" 0.2.0
expect "takes the next number when it was published by hand as a pre-release" check "" "" "" "v0.1.0 v0.2.0"
holds "and it is 0.2.1" test "$(gave version)" = 0.2.1
later=$(merge "fix: merged after the tag" set_format 1)
expect "takes the next number when a fix was merged after the tag" check "" ""
holds "and it is 0.2.1 as well" test "$(gave version)" = 0.2.1
holds "made on the tip with the fix" test "$(gave parent)" = "$later"
holds "it says why" grep -q "v0.2.0 is the tag of .* so this release is 0.2.1" "$scratch/out"
holds "the notes still start at FIRST_FROM" test "$(gave from)" = "$start"
holds "and the tag stays" test "$(git -C "$repo" rev-parse v0.2.0)" = "$first"
refuse "refuses the number that is taken when it is typed" "The first release is 0.2.1, not 0.2.0" check "" "" 0.2.0
git -C "$repo" tag v0.2.1 "$(cd "$repo" && ci/release-version.sh 0.2.1)"
expect "finishes the second try as well" check "" ""
holds "and it is still 0.2.1" test "$(gave version)" = 0.2.1
git -C "$repo" tag -d v0.2.1 > /dev/null

expect "takes the version of the merged pull requests" check v0.2.0 0.2.1
holds "and it is 0.2.1" test "$(gave version)" = 0.2.1
holds "made on the tip" test "$(gave parent)" = "$later"
holds "with no start of the notes, release-drafter knows it" test -z "$(gave from)"
expect "takes a higher version when it is typed" check v0.2.0 0.2.1 0.3.0
holds "and it is 0.3.0" test "$(gave version)" = 0.3.0
refuse "refuses a typed version below the merged pull requests" "at least 0.3.0" check v0.2.0 0.3.0 0.2.1
git -C "$repo" tag v0.2.1 "$(cd "$repo" && ci/release-version.sh 0.2.1)"
expect "finishes a tag of the next version" check v0.2.0 0.2.1
holds "and it is 0.2.1 again" test "$(gave version)" = 0.2.1
expect "leaves it alone once the pull requests call for more" check v0.2.0 0.3.0
holds "and takes 0.3.0" test "$(gave version)" = 0.3.0
git -C "$repo" tag -d v0.2.1 > /dev/null
refuse "refuses a version that is not higher than the last release" "not higher" check v0.2.0 0.2.0 0.2.0
refuse "refuses to go on without a version from release-drafter" "gave no version" check v0.2.0 ""

merge "refactor: move the module" move_module > /dev/null
expect "takes a patch release when a module only moved to another file" check v0.2.0 0.2.1
holds "and it is 0.2.1 too" test "$(gave version)" = 0.2.1
merge "fix: raise the module version" set_module 2 module.rs > /dev/null
refuse "refuses a typed patch release after a module version rose" "at least 0.3.0" check v0.2.0 0.2.1 0.2.1
refuse "refuses a typed minor release that does not start at patch 0" "must raise the minor" check v0.2.0 0.2.1 0.3.1
expect "raises the minor by itself after a module version rose" check v0.2.0 0.2.1
holds "and it is 0.3.0 too" test "$(gave version)" = 0.3.0
git -C "$repo" tag v0.3.0 main
expect "goes on from there when a pre-release has that number" check v0.2.0 0.2.1
holds "and it is 0.3.1" test "$(gave version)" = 0.3.1
git -C "$repo" tag -d v0.3.0 > /dev/null
expect "finds 0.3.0 once more" check v0.2.0 0.2.1
tag v0.3.0
refuse "refuses a release with nothing new" "Nothing was merged" check v0.3.0 0.3.1

merge "fix: raise the format version" set_format 2 > /dev/null
expect "raises the minor by itself after the format version rose" check v0.3.0 0.3.1
holds "and it is 0.4.0" test "$(gave version)" = 0.4.0
merge "refactor: name the module version" constant_module > /dev/null
refuse "refuses a module version it cannot read" "is no number" check v0.3.0 0.4.0
merge "fix: read the version again" set_module 2 module.rs > /dev/null
rm "$repo/crates/project/src/format.rs"
merge "refactor: move the format version" true > /dev/null
refuse "refuses a format version it cannot find" "No FORMAT_VERSION" check v0.3.0 0.4.0
merge "fix: put the format version back" set_format 2 > /dev/null

merge "chore: a version on main" set_version 0.4.0 > /dev/null
refuse "refuses a main without the development version" "does not hold the version 0.0.0-dev" check v0.3.0 0.4.0
half() { set_version 0.0.0-dev 0.1.0; }
merge "chore: half a version" half > /dev/null
refuse "refuses a Cargo.lock that disagrees" "Not every package" check v0.3.0 0.4.0
merge "chore: the development version" set_version 0.0.0-dev > /dev/null

git -C "$repo" tag v0.6.0 main
expect "a pre-release above the next version stands in nobody's way" check v0.3.0 0.4.0
holds "and it is 0.4.0 again" test "$(gave version)" = 0.4.0
refuse "refuses its number when it is typed" "Leave the version empty, or type 0.6.1" check v0.3.0 0.4.0 0.6.0
expect "takes a higher version that is typed" check v0.3.0 0.4.0 0.5.0
tag v0.5.0
expect "finishes that one when no version is typed again" check v0.3.0 0.4.0
holds "and it is 0.5.0" test "$(gave version)" = 0.5.0
git -C "$repo" tag v0.4.0 v0.3.0
merge "fix: merged after two tags" true > /dev/null
expect "takes the next number after several tags without a release" check v0.3.0 0.4.0
holds "and it is 0.4.1" test "$(gave version)" = 0.4.1
git -C "$repo" tag v0.4.1-rc.1 main
expect "a pre-release with a suffix takes no number" check v0.3.0 0.4.0
holds "and it is 0.4.1 too" test "$(gave version)" = 0.4.1
git -C "$repo" tag -d v0.4.0 v0.5.0 v0.6.0 > /dev/null

echo "== ci/release-github.sh"
mkdir "$scratch/bin"
printf '#!/bin/sh\nexec "%s" -I "%s" "$@"\n' "$python" "$ci/release-fake-gh.py" > "$scratch/bin/gh"
chmod +x "$scratch/bin/gh"
export PATH="$scratch/bin:$PATH" GITHUB_REPOSITORY=owner/repo FAKE_GH_STATE=$scratch/state.json FAKE_GH_LOG=$scratch/log
unset GITHUB_OUTPUT GITHUB_STEP_SUMMARY RELEASE_DRY_RUN RELEASE_FAIL_AFTER FAKE_GH_FAIL FAKE_GH_FAIL_UPLOAD FAKE_GH_CORRUPT_UPLOAD FAKE_GH_STRAY_ASSET
# The checkout of the job that publishes, with a remote of its own.
remote=$scratch/remote.git
git clone -q --no-tags "file://$repo" "$scratch/checkout"
sign_as "$scratch/checkout"
cd "$scratch/checkout"
parent=$(git rev-parse HEAD)
built=$(git commit-tree "$parent^{tree}" -p "$parent" -m built)
other=$(git commit-tree "$parent^{tree}" -p "$parent" -m other)
github=$ci/release-github.sh
tags() { git -C "$remote" for-each-ref --format='%(refname) %(objectname)' refs/tags; }

# Writes the seven packages with their .sha256 into the folder $1, their content marked by $2.
packages() {
    local name
    mkdir -p "$1"
    for name in hinagata-0.2.0-macos-arm64.dmg hinagata-0.2.0-windows-x64.zip hinagata-0.2.0-windows-x64-setup.exe hinagata-0.2.0-linux-x86_64.tar.gz hinagata-0.2.0-web.zip hinagata-0.2.0-licenses.zip hinagata-0.2.0-flatpak-repository.tar; do
        printf '%s %s\n' "$name" "$2" > "$1/$name"
        case $name in *.tar) echo "$2" > "$scratch/repository/flatpak/build" && tar -cf "$1/$name" -C "$scratch/repository" flatpak ;; esac
        (cd "$1" && if command -v sha256sum > /dev/null; then sha256sum "$name"; else shasum -a 256 "$name"; fi) > "$1/$name.sha256"
    done
}
mkdir -p "$scratch/repository/flatpak/repo"
echo summary > "$scratch/repository/flatpak/repo/summary"
packages "$scratch/dist1" "first build"
packages "$scratch/dist2" "second build"
echo "- Feature (#1)" > "$scratch/notes.md"

state() {
    "$python" -I -c "import json, sys; json.dump({'next_id': 100, 'releases': [], 'runs': []}, open(sys.argv[1], 'w'))" "$FAKE_GH_STATE"
    : > "$FAKE_GH_LOG"
    rm -rf "$remote"
    git init -q --bare "$remote"
    git remote set-url origin "$remote"
}
query() { "$python" -I -c "import json, sys; state = json.load(open(sys.argv[1])); print(eval(sys.argv[2]))" "$FAKE_GH_STATE" "$1"; }
change() { "$python" -I -c "import json, sys; state = json.load(open(sys.argv[1])); exec(sys.argv[2]); json.dump(state, open(sys.argv[1], 'w'))" "$FAKE_GH_STATE" "$1"; }
ours() { query "sorted(a['name'] + ':' + a['state'] for r in state['releases'] if r['body'] != 'kept' for a in r['assets'])"; }
# Adds a release: TAG, draft or published, pre or normal, and its author.
add_release() {
    change "state['next_id'] += 1
state['releases'].append({'id': state['next_id'], 'tag_name': '$1', 'draft': '$2' == 'draft', 'prerelease': '$3' == 'pre', 'target_commitish': 'main', 'name': '$1', 'body': 'kept', 'author': {'login': '$4'}, 'assets': []})"
}
# Adds a push run: workflow NAME, run number, attempt, conclusion and commit.
add_run() {
    change "state['runs'].append({'name': '$1', 'run_number': $2, 'run_attempt': $3, 'status': 'completed', 'conclusion': '$4', 'head_sha': '$5', 'event': 'push'})"
}
# Publishes the packages in the folder $1 from the commit $2, by a run that saw the last release $3.
publish() { "$github" publish 0.2.0 "$parent" "${2:-$built}" "${3:-none}" "$scratch/notes.md" "$scratch/$1"; }
released() { query "[(r['draft'], r['prerelease'], r['target_commitish'], r.get('make_latest')) for r in state['releases'] if r['body'] != 'kept']"; }
public="[(False, False, '$parent', 'true')]"
hidden="[(True, True, '$parent', None)]"
everything="['SHA256SUMS:uploaded', 'hinagata-0.2.0-flatpak-repository.tar:uploaded', 'hinagata-0.2.0-licenses.zip:uploaded', 'hinagata-0.2.0-linux-x86_64.tar.gz:uploaded', 'hinagata-0.2.0-macos-arm64.dmg:uploaded', 'hinagata-0.2.0-web.zip:uploaded', 'hinagata-0.2.0-windows-x64-setup.exe:uploaded', 'hinagata-0.2.0-windows-x64.zip:uploaded']"
no_sums="['hinagata-0.2.0-flatpak-repository.tar:uploaded', 'hinagata-0.2.0-licenses.zip:uploaded', 'hinagata-0.2.0-linux-x86_64.tar.gz:uploaded', 'hinagata-0.2.0-macos-arm64.dmg:uploaded', 'hinagata-0.2.0-web.zip:uploaded', 'hinagata-0.2.0-windows-x64-setup.exe:uploaded', 'hinagata-0.2.0-windows-x64.zip:uploaded']"

state
expect "last gives nothing when no release exists" "$github" last
holds "and prints no tag" test ! -s "$scratch/out"
add_release v0.1.0 published normal someone
add_release v0.1.1 published pre someone
add_release v0.3.0 draft normal 'github-actions[bot]'
expect "last finds the newest published release" "$github" last
holds "and it is v0.1.0" test "$(cat "$scratch/out")" = v0.1.0
refuse "or the latest one cannot be looked up" "Could not look up the latest" env FAKE_GH_FAIL="GET releases/latest" "$github" last
holds "the published pre-releases are known apart" test "$("$github" prereleases)" = v0.1.1
refuse "last fails when the releases cannot be listed" "Could not list the releases" env FAKE_GH_FAIL="GET releases" "$github" last

# GitHub shows the release $1 late: hides it from $2 answers of the list and $3 of the latest one.
lag() { change "state['lag'] = {'tag': '$1', 'list': $2, 'latest': $3}"; }
lag v0.1.0 1 0
holds "last finds a release that the list does not show yet" test "$("$github" last)" = v0.1.0
lag v0.1.0 0 1
holds "or that is not the latest one yet" test "$("$github" last)" = v0.1.0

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
expect "a first run uploads, tags and publishes" publish dist1
holds "the tag points at the version commit" test "$(tags)" = "refs/tags/v0.2.0 $built"
holds "the release is public, the latest and no pre-release" test "$(released)" = "$public"
holds "it holds the packages and SHA256SUMS" test "$(ours)" = "$everything"
holds "it turns public after everything else" grep -q "^publish release" <(tail -n 1 "$FAKE_GH_LOG")
holds "release-drafter's and a person's draft stay untouched" test "$(query "[(r['author']['login'], r['body'], r['draft'], r['prerelease']) for r in state['releases'] if r['body'] == 'kept']")" = "[('github-actions[bot]', 'kept', True, False), ('someone', 'kept', True, False)]"
: > "$FAKE_GH_LOG"
expect "the same job once more has nothing to do" publish dist1
holds "and writes nothing" test ! -s "$FAKE_GH_LOG"
refuse "refuses other packages for a published release" "already published with other packages" publish dist2
holds "and writes nothing for them" test ! -s "$FAKE_GH_LOG"

change "[r.update(prerelease=True) for r in state['releases']]"
refuse "a release published by hand as a pre-release is left alone" "takes the next number" publish dist1
holds "and nothing is written to it" test ! -s "$FAKE_GH_LOG"

state
add_release v0.10.0 published normal someone
refuse "an old run repeated after a newer release publishes nothing" "v0.10.0 is out by now" publish dist1
holds "and writes nothing" test ! -s "$FAKE_GH_LOG"

state
add_release v0.1.0 published normal someone
refuse "a run with a typed version breaks off after its tag" "502" env FAKE_GH_FAIL_PUBLISH=1 "$github" publish 0.2.0 "$parent" "$built" v0.1.0 "$scratch/notes.md" "$scratch/dist1"
cp "$FAKE_GH_STATE" "$scratch/before.json"
add_release v0.1.1 published normal 'github-actions[bot]'
: > "$FAKE_GH_LOG"
refuse "it publishes nothing when repeated after a lower release with the fix" "v0.1.1 is out by now.* Leave it alone" publish dist1 "$built" v0.1.0
holds "and leaves its draft as it is" test "$(cat "$FAKE_GH_LOG")$(released)" = "$hidden"
cp "$scratch/before.json" "$FAKE_GH_STATE"
expect "repeated before any other release it publishes" publish dist1 "$built" v0.1.0
add_release v0.3.0 published normal 'github-actions[bot]'
: > "$FAKE_GH_LOG"
expect "once public it has nothing to do, also after a newer release" publish dist1 "$built" v0.1.0
holds "and writes nothing then" test ! -s "$FAKE_GH_LOG"

state
expect "a dry run passes" env RELEASE_DRY_RUN=1 "$github" publish 0.2.0 "$parent" "$built" none "$scratch/notes.md" "$scratch/dist1"
holds "a dry run writes nothing" test ! -s "$FAKE_GH_LOG"
holds "and tags nothing" test -z "$(tags)"

state
add_release v0.2.0 draft pre someone
refuse "the rehearsed failed upload stops after one asset" "Rehearsal: stopping after 1 uploads" env RELEASE_FAIL_AFTER=1 "$github" publish 0.2.0 "$parent" "$built" none "$scratch/notes.md" "$scratch/dist1"
holds "the draft holds one asset and no SHA256SUMS" test "$(ours)" = "['hinagata-0.2.0-flatpak-repository.tar:uploaded']"
holds "nothing is public or tagged" test "$(released)$(tags)" = "$hidden"
expect "a second attempt of the same run publishes" publish dist1
holds "the second attempt keeps the uploaded asset" grep -q "Kept hinagata-0.2.0-flatpak-repository.tar" "$scratch/out"
holds "the draft holds everything" test "$(ours)" = "$everything"
holds "a person's pre-release draft stays untouched" test "$(query "[(r['body'], len(r['assets'])) for r in state['releases'] if r['author']['login'] == 'someone']")" = "[('kept', 0)]"
holds "there is one release of this workflow" test "$(released)" = "$public"

state
refuse "an upload that breaks off fails the run" "broke off" env FAKE_GH_FAIL_UPLOAD=hinagata-0.2.0-web.zip "$github" publish 0.2.0 "$parent" "$built" none "$scratch/notes.md" "$scratch/dist1"
cp "$FAKE_GH_STATE" "$scratch/before.json"
expect "a dry run on a broken draft passes" env RELEASE_DRY_RUN=1 "$github" publish 0.2.0 "$parent" "$built" none "$scratch/notes.md" "$scratch/dist1"
holds "and changes nothing" cmp -s "$FAKE_GH_STATE" "$scratch/before.json"
expect "the next attempt replaces the broken asset" publish dist1
holds "the broken asset was deleted" grep -q "delete asset hinagata-0.2.0-web.zip" "$FAKE_GH_LOG"
holds "the release holds everything after the broken upload" test "$(ours)" = "$everything"

state
refuse "a run that breaks off before it publishes fails" "502" env FAKE_GH_FAIL_PUBLISH=1 "$github" publish 0.2.0 "$parent" "$built" none "$scratch/notes.md" "$scratch/dist1"
holds "it leaves the tag and a complete draft" test "$(released)$(tags)" = "${hidden}refs/tags/v0.2.0 $built"
change "state['releases'][0]['assets'].append({'id': 1, 'name': 'hinagata-0.2.0-old.zip', 'size': 0, 'state': 'uploaded', 'digest': 'sha256:0', 'data': ''})"
: > "$FAKE_GH_LOG"
refuse "refuses to move a tag" "never moves a tag" publish dist2 "$other"
holds "and writes nothing then" test ! -s "$FAKE_GH_LOG"
expect "a new run with new packages replaces them all" publish dist2
holds "SHA256SUMS goes before anything else changes" test "$(head -n 1 "$FAKE_GH_LOG")" = "delete asset SHA256SUMS"
holds "SHA256SUMS comes last" test "$(grep -v '^publish' "$FAKE_GH_LOG" | tail -n 1)" = "upload SHA256SUMS"
holds "the new run makes no other release" test "$(released)" = "$public"
holds "the new run leaves the tag" test "$(tags)" = "refs/tags/v0.2.0 $built"
holds "the asset the new run did not build is deleted" grep -q "delete asset hinagata-0.2.0-old.zip" "$FAKE_GH_LOG"
holds "the new run uploads the packages and SHA256SUMS" test "$(grep -c '^upload ' "$FAKE_GH_LOG")" = 8

state
git push -q "$remote" "$other:refs/tags/v0.2.0"
refuse "refuses a tag somebody else made" "never moves a tag" publish dist1
holds "and writes nothing beside it" test ! -s "$FAKE_GH_LOG"

state
refuse "a failed final check fails the run" "do not match SHA256SUMS" env FAKE_GH_CORRUPT_UPLOAD=hinagata-0.2.0-web.zip "$github" publish 0.2.0 "$parent" "$built" none "$scratch/notes.md" "$scratch/dist1"
holds "and leaves the draft without SHA256SUMS" test "$(ours)" = "$no_sums"
holds "not public and not tagged" test "$(released)$(tags)" = "$hidden"
expect "the next attempt replaces the corrupted asset" publish dist1
holds "the draft holds everything after the corrupted upload" test "$(ours)" = "$everything"

state
refuse "an asset SHA256SUMS does not list fails the run" "does not list" env FAKE_GH_STRAY_ASSET=stray.txt "$github" publish 0.2.0 "$parent" "$built" none "$scratch/notes.md" "$scratch/dist1"
holds "and leaves the draft without SHA256SUMS" test "$(query "sorted(a['name'] for r in state['releases'] for a in r['assets'] if a['name'] == 'SHA256SUMS')")" = "[]"

state
git tag -a -m annotated v0.2.0 "$built"
git push -q "$remote" refs/tags/v0.2.0
expect "takes an annotated tag at the version commit" publish dist1
refuse "refuses an annotated tag at another commit" "never moves a tag" publish dist1 "$other"
git tag -d v0.2.0 > /dev/null

state
packages "$scratch/dist3" "third build"
echo tampered >> "$scratch/dist3/hinagata-0.2.0-web.zip"
refuse "refuses a package that does not match its .sha256" "does not match" publish dist3
holds "a refused package writes nothing" test ! -s "$FAKE_GH_LOG"

state
refuse "a run leaves a draft behind" "502" env FAKE_GH_FAIL_PUBLISH=1 "$github" publish 0.2.0 "$parent" "$built" none "$scratch/notes.md" "$scratch/dist1"
: > "$FAKE_GH_LOG"
for name in "$scratch"/dist1/*.sha256; do
    name=$(basename "$name" .sha256)
    rm -rf "$scratch/fewer"
    cp -R "$scratch/dist1" "$scratch/fewer"
    rm "$scratch/fewer/$name" "$scratch/fewer/$name.sha256"
    refuse "refuses to publish without $name" "is missing: $name" publish fewer
done
rm -rf "$scratch/fewer"
cp -R "$scratch/dist1" "$scratch/fewer"
rm "$scratch/fewer/hinagata-0.2.0-windows-x64.zip.sha256"
refuse "refuses a package without its .sha256" "has no .sha256" publish fewer
echo more > "$scratch/fewer/hinagata-0.2.0-more.zip"
refuse "refuses a package nobody asked for" "not in the list of packages" publish fewer
holds "and none of them changes the draft" test ! -s "$FAKE_GH_LOG"

state
add_release v0.2.0 draft pre 'github-actions[bot]'
add_release v0.2.0 draft pre 'github-actions[bot]'
refuse "refuses two draft pre-releases of this workflow for one version" "Several draft pre-releases" publish dist1
holds "two drafts of this workflow write nothing" test ! -s "$FAKE_GH_LOG"

state
export RELEASE_WAIT=0
hosted=$scratch/hosted
fresh() { rm -rf "$hosted" && mkdir "$hosted" && echo app > "$hosted/index.html"; }
# Counts DU_MORE more than there is, so that no test has to write 1 GB.
cat > "$scratch/bin/du" << DU
#!/usr/bin/env bash
read -r size folder < <("$(command -v du)" "\$@")
printf '%s\t%s\n' "\$((size + \${DU_MORE:-0}))" "\$folder"
DU
chmod +x "$scratch/bin/du"
fresh
mkdir "$scratch/together"
cp "$hosted/index.html" "$scratch/together/"
tar -xf "$scratch/dist1/hinagata-0.2.0-flatpak-repository.tar" -C "$scratch/together"
together=$(du -sk "$scratch/together" | cut -f1)
expect "a site just below what Pages takes passes before the release" env DU_MORE=$((939999 - together)) "$github" fits "$hosted" "$scratch/dist1/hinagata-0.2.0-flatpak-repository.tar"
refuse "one with 1 KB more is refused before the release" "Nothing was published. .* 940 MB, and .* below 940 MB. .* Ask for help" env DU_MORE=$((940000 - together)) "$github" fits "$hosted" "$scratch/dist1/hinagata-0.2.0-flatpak-repository.tar"
refuse "a missing Flatpak repository asks for a new run there too" "is missing: gone.tar. Press Run workflow" "$github" fits "$hosted" "$scratch/gone.tar"
holds "the check adds nothing to the web app" test "$(ls "$hosted")" = index.html
fresh
export GITHUB_OUTPUT=$scratch/output
expect "the site before the first release is the web app alone" "$github" site "$hosted"
holds "with nothing added" test "$(ls "$hosted")" = index.html
holds "it says that it is of no release" test "$(cat "$GITHUB_OUTPUT")" = tag=none
expect "it may go out while there is no release" "$github" current none
refuse "a site that does not say its release may not" "does not say which release" "$github" current ""
holds "there are no versions before the first release" test "$("$github" previous "$scratch/previous")" = none
publish dist1 > /dev/null
expect "the site takes the Flatpak repository of the release" "$github" site "$hosted" 0.2.0
holds "as the folder flatpak" test "$(cat "$hosted/flatpak/repo/summary")" = summary
holds "release.json names the version and its page" test "$(jq -r '.version + " " + .date + " " + .page' "$hosted/release.json")" = "0.2.0 2026-12-31 https://github.com/owner/repo/releases/tag/v0.2.0"
holds "and every package with its size and checksum" test "$(jq -r '.files[] | select(.name | endswith(".dmg")) | "\(.size) \(.sha256) \(.url)"' "$hosted/release.json")" = "$(wc -c < "$scratch/dist1/hinagata-0.2.0-macos-arm64.dmg" | tr -d ' ') $(cut -d' ' -f1 "$scratch/dist1/hinagata-0.2.0-macos-arm64.dmg.sha256") https://github.com/owner/repo/releases/download/v0.2.0/hinagata-0.2.0-macos-arm64.dmg"
holds "but not SHA256SUMS" test "$(jq '.files | length' "$hosted/release.json")" = 7
holds "it says that it is of this release" test "$(tail -n 1 "$GITHUB_OUTPUT")" = tag=v0.2.0
unset GITHUB_OUTPUT
expect "it may go out while this is the last release" "$github" current v0.2.0
refuse "the site from before the first release may not go out any more" "v0.2.0 is out by now" "$github" current none
lag v0.2.0 1 0
refuse "nor while the list does not show the first release yet" "v0.2.0 is out by now" "$github" current none
lag v0.2.0 2 2
expect "a release that GitHub shows late is waited for" "$github" current v0.2.0
lag v0.2.0 2 2
fresh
expect "also by the site" "$github" site "$hosted" 0.2.0
lag v0.2.0 9 9
refuse "but not for ever" "Wait a minute, then click Re-run failed jobs" "$github" current v0.2.0
change "del state['lag']"
cp "$FAKE_GH_STATE" "$scratch/before.json"
add_release v0.3.0 published pre someone
expect "it still may after a pre-release" "$github" current v0.2.0
add_release v0.2.1 published normal 'github-actions[bot]'
refuse "a deploy repeated after a newer release is refused" "v0.2.1 is out by now.* Leave it alone" "$github" current v0.2.0
fresh
refuse "and so is a site put together again" "v0.2.1 is out by now" "$github" site "$hosted" 0.2.0
lag v0.2.1 1 0
refuse "also while the list does not show the newer one yet" "v0.2.1 is out by now" "$github" current v0.2.0
cp "$scratch/before.json" "$FAKE_GH_STATE"
refuse "also when the releases cannot be listed" "Could not list" env FAKE_GH_FAIL="GET releases" "$github" current v0.2.0
change "state['main'] = 'new'"
expect "a repeated emergency deploy of the tip of main goes out" "$github" current v0.2.0 new
refuse "one of an older commit does not" "main has moved on" "$github" current v0.2.0 old
fresh
expect "what passed before the release passes with the list of downloads too" env DU_MORE=$((939999 - together)) "$github" site "$hosted" 0.2.0
fresh
refuse "a site that is too large never goes out" "The site stays as it was. .* below 950 MB" env DU_MORE=950000 "$github" site "$hosted"
fresh
refuse "refuses a site for a version that is not released" "does not show the release v0.3.0" "$github" site "$hosted" 0.3.0
expect "the next release takes the repository of this one" "$github" previous "$scratch/previous"
holds "and it is the same file" cmp -s "$(cat "$scratch/out")" "$scratch/dist1/hinagata-0.2.0-flatpak-repository.tar"
refuse "a repository that cannot be downloaded stops the run" "Could not" env FAKE_GH_FAIL="GET releases/assets" "$github" previous "$scratch/previous"
refuse "files that cannot be listed stop the run" "Could not list" env FAKE_GH_FAIL="GET releases/1" "$github" previous "$scratch/previous"
change "[a.update(data='00') for r in state['releases'] for a in r['assets'] if a['name'].endswith('.tar')]"
refuse "a changed repository stops the run" "does not match SHA256SUMS" "$github" previous "$scratch/previous"
refuse "and the site" "no Flatpak repository" "$github" site "$hosted"
change "[r['assets'].remove(a) for r in state['releases'] for a in list(r['assets']) if a['name'].endswith('.tar')]"
expect "a release without a repository starts a new one" "$github" previous "$scratch/previous"
holds "with a warning" grep -q "::warning::v0.2.0 has no Flatpak repository" "$scratch/out"
refuse "but no site goes out without it" "no Flatpak repository" "$github" site "$hosted"
cd "$ci/.."

echo "== the workflows"
# Whether the last lines that hold the texts $2 and $3 stand in this order in the workflow $1.
before() { awk -v one="$2" -v two="$3" 'index($0, one) { first = NR } index($0, two) { second = NR } END { exit !(first && first < second) }' ".github/workflows/$1"; }
holds "the size of the site is checked before the release is public" before release.yml "release-github.sh fits" "release-github.sh publish"
holds "a release looks for a newer one right before the deploy" before release.yml "release-github.sh current" "actions/deploy-pages@"
holds "and so does the emergency deploy" before pages.yml "release-github.sh current" "actions/deploy-pages@"
holds "a pre-release does not count as the first release for the draft" grep -q -e "--exclude-pre-releases" .github/workflows/release-drafter.yml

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

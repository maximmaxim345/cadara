#!/usr/bin/env bash
# Makes the version commit of a release, with git alone.
#
#   ci/release-version.sh VERSION [COMMIT]
#
# main carries the version 0.0.0-dev in Cargo.toml and Cargo.lock. This makes a commit on top of
# HEAD that changes it to VERSION and nothing else, and prints it. The author, date and message
# follow from HEAD and VERSION, so every job of a release makes the same commit and none has to
# send it to the others. With COMMIT, the one another job made, it checks out the commit, or fails
# when it is not the same.
set -euo pipefail
cd "$(dirname "$0")/.."

development=0.0.0-dev
version=${1:?usage: $0 VERSION [COMMIT]}
expected=${2:-}

fail() {
    echo "::error::$*" >&2
    exit 1
}

[[ $version =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] || fail "$version is no version of the form MAJOR.MINOR.PATCH."
parent=$(git rev-parse HEAD)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export GIT_INDEX_FILE=$work/index
git read-tree HEAD

# From one blob to the next, since a checkout on Windows changes the line endings of the files.
for file in Cargo.toml Cargo.lock; do
    git show "HEAD:$file" > "$work/before"
    awk -v before="version = \"$development\"" -v after="version = \"$version\"" \
        '$0 == before { print after; found++; next } { print } END { exit !found }' "$work/before" > "$work/after" ||
        fail "$file at $parent does not hold the version $development."
    blob=$(git hash-object -w --no-filters "$work/after")
    git update-index --cacheinfo "100644,$blob,$file"
done
ours=$(awk -v RS= '/^\[\[package\]\]/ && !/\nsource = / { count++ } END { print count + 0 }' "$work/before")
if [ "$(grep -c "^version = \"$version\"$" "$work/after")" -lt "$ours" ] || grep -qF "$development" "$work/after"; then
    fail "Not every package of Cargo.lock at $parent has the version $development."
fi

date=$(git show -s --format=%ct HEAD)
commit=$(
    export GIT_AUTHOR_NAME='github-actions[bot]' GIT_AUTHOR_EMAIL='41898282+github-actions[bot]@users.noreply.github.com'
    export GIT_COMMITTER_NAME=$GIT_AUTHOR_NAME GIT_COMMITTER_EMAIL=$GIT_AUTHOR_EMAIL
    export GIT_AUTHOR_DATE="$date +0000" GIT_COMMITTER_DATE="$date +0000"
    git commit-tree "$(git write-tree)" -p "$parent" -m "chore: release $version"
)
unset GIT_INDEX_FILE
if [ -n "$expected" ]; then
    [ "$commit" = "$expected" ] || fail "The version commit on $parent is $commit here, not $expected."
    git -c advice.detachedHead=false checkout -q --detach "$commit"
fi
echo "$commit"

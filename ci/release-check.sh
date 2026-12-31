#!/usr/bin/env bash
# Decides the version and the commit of a release, with git alone.
#
#   ci/release-check.sh LAST_TAG LOWEST [VERSION]
#
# LAST_TAG is the last published release and LOWEST the version release-drafter works out from the
# pull requests merged since. Both are empty for the first release, whose version is FIRST_VERSION
# of .github/workflows/release-drafter.yml. The release takes HEAD, a commit of main, and LOWEST,
# with the minor raised when the saved format or a module version changed since LAST_TAG. A typed
# VERSION may be higher and has to follow the same rules.
#
# A tag above LAST_TAG belongs to a run that broke off while it published, after every check. Then
# the release takes the commit and version of that tag again.
#
# Prints version=, parent=, the commit on main, commit=, the version commit on top of it that
# ci/release-version.sh makes, date=, the day of both, and from=, FIRST_FROM of release-drafter.yml
# for the first release. Writes them to GITHUB_OUTPUT too when set.
set -euo pipefail
cd "$(dirname "$0")/.."

last=${1?usage: $0 LAST_TAG LOWEST [VERSION]}
lowest=${2?usage: $0 LAST_TAG LOWEST [VERSION]}
typed=${3:-}

fail() {
    echo "::error::$*" >&2
    exit 1
}

semver='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'
[ -z "$typed" ] || [[ $typed =~ $semver ]] || fail "$typed is no version of the form MAJOR.MINOR.PATCH."

# Exits 0 when version $1 is lower than version $2.
lower() {
    local a b i
    IFS=. read -r -a a <<< "$1"
    IFS=. read -r -a b <<< "$2"
    for i in 0 1 2; do
        if [ "${a[i]}" -lt "${b[i]}" ]; then return 0; fi
        if [ "${a[i]}" -gt "${b[i]}" ]; then return 1; fi
    done
    return 1
}

# Writes the saved format version and each module's version at revision $1 into the file $2.
format_versions() {
    local rev=$1 out=$2 format file found=0
    format=$(git show "$rev:crates/project/src/format.rs" | sed -n 's/^pub const FORMAT_VERSION: u16 = \([0-9][0-9]*\);$/\1/p' || true)
    [ -n "$format" ] || fail "No FORMAT_VERSION found in crates/project/src/format.rs at $rev."
    echo "format $format" > "$out"
    while read -r file; do
        found=1
        git show "$rev:$file" | awk -v file="$file" '
            /^impl (module::)?Module for [A-Za-z0-9_]+/ { match($0, /for [A-Za-z0-9_]+/); name = substr($0, RSTART + 4, RLENGTH - 4); inside = 1; version = "" }
            inside && /fn version\(\) -> u32/ { wanted = 1 }
            wanted && match($0, /(\{|^)[ ]*[0-9]+[ ]*(\}|$)/) { version = substr($0, RSTART, RLENGTH); gsub(/[^0-9]/, "", version); wanted = 0 }
            wanted && /^    }/ { wanted = 0 }
            inside && /^}/ { print name " " (version == "" ? "?" : version) " " file; inside = 0; wanted = 0 }
        ' >> "$out"
    done < <(git grep -l -E '^impl (module::)?Module for ' "$rev" -- 'crates/*/src/*.rs' | sed "s/^$rev://")
    [ "$found" = 1 ] || fail "No module found at $rev."
}

# Writes the versions of format_versions at revision $1 into the file $2, failing on one it can't read.
module_versions() {
    format_versions "$1" "$2.all"
    if grep -q ' ? ' "$2.all"; then
        fail "The version of a module at $1 is no number in its fn version(): $(grep ' ? ' "$2.all" | tr '\n' ' ')"
    fi
    cut -d' ' -f1,2 "$2.all" | sort > "$2"
}

# Reads NAME from the env of .github/workflows/release-drafter.yml at HEAD.
drafter_env() {
    { git show HEAD:.github/workflows/release-drafter.yml 2> /dev/null || true; } | sed -n "s/^ *$1: *\([^ #]*\).*$/\1/p"
}

# The commit on main that the version commit $1 is made on. Fails when $1 changes anything else.
parent_of() {
    local changed
    changed=$(git diff-tree -r --name-only --no-commit-id "$1^1" "$1" | tr '\n' ' ')
    [ "$changed" = "Cargo.lock Cargo.toml " ] || fail "$1 is no version commit, it changes ${changed:-nothing}."
    git rev-parse "$1^1"
}

parent=$(git rev-parse HEAD)
from=
last_version=
if [ -n "$last" ]; then
    last_version=${last#v}
    [[ $last_version =~ $semver ]] || fail "The last release $last has no version of the form MAJOR.MINOR.PATCH."
fi

unfinished=()
while read -r name; do
    [[ ${name#v} =~ $semver ]] || continue
    if [ -z "$last" ] || lower "$last_version" "${name#v}"; then unfinished+=("$name"); fi
done < <(git tag --list 'v*')
[ ${#unfinished[@]} -le 1 ] || fail "Several tags are not published: ${unfinished[*]}. Delete the ones that are no release."
resumed=${unfinished[0]:-}
if [ -n "$resumed" ]; then
    [ -z "$typed" ] || [ "v$typed" = "$resumed" ] ||
        fail "$resumed is tagged but not published. Leave the version empty to finish it, or delete the tag."
    parent=$(parent_of "$resumed^{commit}")
    git merge-base --is-ancestor "$parent" HEAD || fail "$resumed is made on $parent, which is not on main."
    typed=${resumed#v}
    lowest=$typed
    echo "$resumed is tagged but not published, so this run finishes it."
fi

if [ -z "$last" ]; then
    first=$(drafter_env FIRST_VERSION)
    from=$(drafter_env FIRST_FROM)
    [ -n "$first" ] && [ -n "$from" ] || fail "release-drafter.yml sets no FIRST_VERSION and FIRST_FROM for the first release."
    version=${typed:-$first}
    [ "$version" = "$first" ] || fail "The first release is $first, as release-drafter.yml says, not $version."
    git merge-base --is-ancestor "$from" "$parent" || fail "FIRST_FROM $from is no ancestor of $parent."
else
    [[ $lowest =~ $semver ]] || fail "release-drafter gave no version (\"$lowest\")."
    last_parent=$(parent_of "$last^{commit}")
    git merge-base --is-ancestor "$last_parent" "$parent" || fail "The last release $last is not on the way to $parent."
    [ "$last_parent" != "$parent" ] || fail "Nothing was merged since $last."
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    module_versions "$last_parent" "$work/before"
    module_versions "$parent" "$work/after"
    changed=
    cmp -s "$work/before" "$work/after" || changed=1
    IFS=. read -r -a l <<< "$last_version"
    if [ -n "$changed" ] && lower "$lowest" "${l[0]}.$((l[1] + 1)).0"; then
        lowest=${l[0]}.$((l[1] + 1)).0
        echo "The saved format or a module version changed since $last, so this is at least $lowest."
    fi
    version=${typed:-$lowest}
    lower "$last_version" "$version" || fail "$version is not higher than the last release $last."
    ! lower "$version" "$lowest" || fail "The changes since $last call for at least $lowest, not $version."
    if [ -n "$changed" ] && [ "${version##*.}" != 0 ]; then
        fail "The saved format or a module version changed since $last, so $version must raise the minor and start at patch 0."
    fi
fi

git -c advice.detachedHead=false checkout -q --detach "$parent"
commit=$(ci/release-version.sh "$version")
if [ -n "$resumed" ] && [ "$(git rev-parse "$resumed^{commit}")" != "$commit" ]; then
    fail "$resumed points at another commit than $commit, which a release of $parent makes."
fi
date=$(TZ=UTC git show -s --format=%cd --date=format-local:%Y-%m-%d "$commit")

echo "Version $version is $commit, made on $parent."
printf 'version=%s\nparent=%s\ncommit=%s\ndate=%s\nfrom=%s\n' "$version" "$parent" "$commit" "$date" "$from" | tee -a "${GITHUB_OUTPUT:-/dev/null}"

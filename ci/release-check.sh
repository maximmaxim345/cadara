#!/usr/bin/env bash
# Finds and checks the commit a release is built from, with git alone.
#
#   ci/release-check.sh VERSION [LAST_TAG]
#
# The commit is the one on the first-parent line of HEAD (main in CI) that raised the version of
# [workspace.package] in Cargo.toml to VERSION. Cargo.lock must agree. VERSION must be higher than
# the version before it and than LAST_TAG, the last published release, which must be an ancestor.
# When the saved format or a module version changed since LAST_TAG, VERSION must raise the minor.
# Without LAST_TAG, VERSION must be FIRST_VERSION of .github/workflows/release-drafter.yml.
# Prints commit=SHA, and from=FIRST_FROM of that file when there is no LAST_TAG, also to
# GITHUB_OUTPUT when set.
set -euo pipefail
cd "$(dirname "$0")/.."

version=${1:?usage: $0 VERSION [LAST_TAG]}
last=${2:-}

fail() {
    echo "::error::$*"
    exit 1
}

semver='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'
[[ $version =~ $semver ]] || fail "$version is no version of the form MAJOR.MINOR.PATCH."

workspace_version() {
    git show "$1:Cargo.toml" 2> /dev/null | sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p'
}

lock_version() {
    git show "$1:Cargo.lock" | awk '$0 == "name = \"cadara\"" { found = 1; next } found == 1 { sub(/^version = "/, ""); sub(/"$/, ""); print; found = 2 }'
}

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

commits=()
while read -r commit; do
    if [ "$(workspace_version "$commit")" = "$version" ] && [ "$(workspace_version "$commit^1")" != "$version" ]; then
        commits+=("$commit")
    fi
done < <(git log --first-parent --format=%H HEAD -- Cargo.toml)

case ${#commits[@]} in
    0) fail "No commit on the first-parent line of $(git rev-parse --short HEAD) raises the version in Cargo.toml to $version. Merge the version bump first." ;;
    1) commit=${commits[0]} ;;
    *) fail "Several commits raise the version in Cargo.toml to $version: ${commits[*]}" ;;
esac

previous=$(workspace_version "$commit^1")
locked=$(lock_version "$commit")
[ "$locked" = "$version" ] || fail "Cargo.lock at $commit gives cadara the version $locked, not $version."
if [ -n "$previous" ] && ! lower "$previous" "$version"; then
    fail "$commit changes the version from $previous to $version, which is no raise."
fi

from=
if [ -z "$last" ]; then
    first=$(drafter_env FIRST_VERSION)
    from=$(drafter_env FIRST_FROM)
    [ -n "$first" ] && [ -n "$from" ] || fail "release-drafter.yml sets no FIRST_VERSION and FIRST_FROM for the first release."
    [ "$version" = "$first" ] || fail "The first release is $first, as release-drafter.yml says, not $version."
    git merge-base --is-ancestor "$from" "$commit" || fail "FIRST_FROM $from is no ancestor of $commit."
else
    last_version=${last#v}
    [[ $last_version =~ $semver ]] || fail "The last release $last has no version of the form MAJOR.MINOR.PATCH."
    lower "$last_version" "$version" || fail "$version is not higher than the last release $last."
    git merge-base --is-ancestor "$last" "$commit" || fail "The last release $last is no ancestor of $commit."
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    module_versions "$last" "$work/before"
    module_versions "$commit" "$work/after"
    if ! cmp -s "$work/before" "$work/after"; then
        IFS=. read -r -a v <<< "$version"
        IFS=. read -r -a l <<< "$last_version"
        if [ "${v[0]}" = "${l[0]}" ] && { [ "${v[1]}" = "${l[1]}" ] || [ "${v[2]}" != 0 ]; }; then
            fail "The saved format or a module version changed since $last, so $version must raise the minor and start at patch 0."
        fi
    fi
fi

echo "$commit raises the version from ${previous:-nothing} to $version."
printf 'commit=%s\nfrom=%s\n' "$commit" "$from"
if [ -n "${GITHUB_OUTPUT:-}" ]; then printf 'commit=%s\nfrom=%s\n' "$commit" "$from" >> "$GITHUB_OUTPUT"; fi

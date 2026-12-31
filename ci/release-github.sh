#!/usr/bin/env bash
# The GitHub side of the Release workflow, through `gh api` on GITHUB_REPOSITORY.
#
#   ci/release-github.sh last                prints the tag of the last published release, if any
#   ci/release-github.sh prereleases         prints the tags of the published pre-releases
#   ci/release-github.sh checks COMMIT       fails unless the workflows in RELEASE_REQUIRED (one name per
#                                            line) have a successful push run on COMMIT
#   ci/release-github.sh previous DIR        downloads the Flatpak repository of the last release into DIR
#                                            and prints its path, or "none" when no release has one
#   ci/release-github.sh publish VERSION PARENT COMMIT LAST NOTES DIST
#                                            publishes the packages in DIST with the notes in the file NOTES
#                                            and tags COMMIT, made on PARENT of main, as vVERSION. Fails when
#                                            LAST, a tag or "none", is no longer the last release
#   ci/release-github.sh fits DIR ARCHIVE    fails when the web app in DIR and the Flatpak repository in
#                                            the tar file ARCHIVE are too much for Pages, before they are public
#   ci/release-github.sh site DIR [VERSION]  adds the Flatpak repository and release.json of the last
#                                            release, which must be VERSION, to the web app in DIR. Writes
#                                            tag=, that release or "none", to GITHUB_OUTPUT
#   ci/release-github.sh current TAG [COMMIT]
#                                            fails when the last release is no longer TAG, or main no longer at
#                                            COMMIT, so that a repeated deploy does not bring an old site back
#
# publish takes all seven packages of a version or nothing. It works on a draft of its own, marked as a pre-release so that release-drafter leaves it alone.
# Other drafts of the tag stay as they are. A run replaces the draft's whole set of assets with its
# own: an asset with the same name and sha256 stays, every other one is deleted or replaced. Then it
# downloads every asset and checks it against SHA256SUMS. Only after that it pushes the tag, and the
# release turns public last. It never moves a tag and never touches a published release: with the same
# packages it is done already, with others it fails.
#
# RELEASE_DRY_RUN=1 makes publish print its writes instead of sending them. RELEASE_FAIL_AFTER=N
# makes it fail after N uploads, to rehearse a failed upload.
set -euo pipefail

repo=${GITHUB_REPOSITORY:?GITHUB_REPOSITORY missing}
dry_run=${RELEASE_DRY_RUN:-}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fail() {
    echo "::error::$*" >&2
    exit 1
}

sha256() {
    if command -v sha256sum > /dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}

# Sends a request that changes something, or prints it in a dry run.
write() {
    if [ -n "$dry_run" ]; then
        echo "dry run: gh api $*" >&2
        return
    fi
    gh api "$@"
}

last() {
    local tags latest
    tags=$(gh api --paginate "repos/$repo/releases" --jq '.[] | select(.draft | not) | select(.prerelease | not) | .tag_name') ||
        fail "Could not list the releases, so the last release is unknown."
    # The list may lag behind a release that was published just now. There is no latest one before the first.
    if ! latest=$(gh api "repos/$repo/releases/latest" --jq .tag_name 2> "$work/latest"); then
        grep -q '(HTTP 404)' "$work/latest" || fail "Could not look up the latest release, so the last release is unknown."
        latest=
    fi
    { grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' <<< "$tags"$'\n'"$latest" || true; } | sort -V | tail -n 1
}

# Waits until the last release is $1, a tag or "none". GitHub may show a new one a moment late.
await_last() {
    local seen
    for _ in 1 2 3 4 5 6; do
        seen=$(last)
        seen=${seen:-none}
        [ "$seen" != "$1" ] || return 0
        # "none" sorts before every tag.
        [ "$(printf '%s\n' "$1" "$seen" | sort -V | tail -n 1)" = "$1" ] ||
            fail "$seen is out by now, so this older run stops here. Leave it alone, nothing is missing."
        sleep "${RELEASE_WAIT:-5}"
    done
    fail "GitHub does not show the release $1 yet. Wait a minute, then click Re-run failed jobs."
}

prereleases() {
    gh api --paginate "repos/$repo/releases" --jq '.[] | select(.draft | not) | select(.prerelease) | .tag_name'
}

checks() {
    local commit=$1 runs name conclusion missing=0
    runs=$(gh api --paginate "repos/$repo/actions/runs?head_sha=$commit&event=push&per_page=100" \
        --jq '.workflow_runs[] | [.name, .run_number, .run_attempt, .status, (.conclusion // "")] | @tsv')
    while IFS= read -r name; do
        [ -n "$name" ] || continue
        conclusion=$(awk -F'\t' -v name="$name" '$1 == name' <<< "$runs" | sort -t$'\t' -k2,2n -k3,3n | tail -n 1 | cut -f4,5)
        if [ "$conclusion" = $'completed\tsuccess' ]; then
            echo "$name passed on $commit."
        else
            echo "::error::$name has no successful push run on $commit (${conclusion:-no run}). Run it again before the release."
            missing=1
        fi
    done <<< "${RELEASE_REQUIRED:?RELEASE_REQUIRED missing}"
    [ "$missing" = 0 ]
}

# The commit the tag $1 points at on GitHub, if there is one.
tag_commit() {
    local refs
    refs=$(git ls-remote origin "refs/tags/$1" "refs/tags/$1^{}") || fail "Could not look up the tag $1."
    tail -n 1 <<< "$refs" | cut -f1
}

list_assets() {
    gh api --paginate "repos/$repo/releases/$1/assets" --jq '.[] | [.id, .name, .state, (.digest // "")] | @tsv'
}

# Deletes the draft's SHA256SUMS, which marks it as incomplete.
discard_sums() {
    local aid list
    list=$(list_assets "$1") || fail "Could not list the files of the release $1."
    list=$(awk -F'\t' '$2 == "SHA256SUMS" { print $1 }' <<< "$list")
    for aid in $list; do
        write -X DELETE "repos/$repo/releases/assets/$aid"
        echo "Deleted SHA256SUMS, the draft counts as incomplete until it is uploaded again."
    done
}

# Downloads every asset of the draft and checks it against its SHA256SUMS, which must list all of them.
verify() {
    local check aid name listed status=0
    check=$(mktemp -d)
    listed=$(gh api --paginate "repos/$repo/releases/$1/assets" --jq '.[] | [.id, .name] | @tsv') ||
        fail "Could not list the files of the release $1."
    while IFS=$'\t' read -r aid name; do
        gh api -H 'Accept: application/octet-stream' "repos/$repo/releases/assets/$aid" > "$check/$name" ||
            fail "Could not download $name to check it."
    done <<< "$listed"
    if ! (cd "$check" && if command -v sha256sum > /dev/null; then sha256sum -c SHA256SUMS; else shasum -a 256 -c SHA256SUMS; fi); then
        status=1
    elif [ "$(wc -l < "$check/SHA256SUMS")" -ne "$(($(wc -l <<< "$listed") - 1))" ]; then
        echo "::error::The draft holds assets that SHA256SUMS does not list."
        status=1
    fi
    rm -rf "$check"
    return "$status"
}

# The names of the packages of the version $1. A release has all of them and nothing else.
packages() {
    printf "hinagata-$1-%s\n" linux-x86_64.tar.gz macos-arm64.dmg windows-x64.zip windows-x64-setup.exe web.zip licenses.zip flatpak-repository.tar
}

fail_missing() { fail "This run published nothing, since a package is missing: $*. Press Run workflow, which builds all of them again."; }

publish() {
    local version=$1 parent=$2 commit=$3 last=$4 notes=$5 dist=$6
    local tag=v$version
    dist=$(cd "$dist" && pwd)

    local files=() file name missing=
    for name in $(packages "$version"); do [ -f "$dist/$name" ] || missing="$missing${missing:+ }$name"; done
    [ -z "$missing" ] || fail_missing "$missing"
    for file in "$dist"/*; do
        case $file in
            *.sha256 | */SHA256SUMS) ;;
            *)
                grep -qxF "$(basename "$file")" <<< "$(packages "$version")" || fail "$(basename "$file") is not in the list of packages in ci/release-github.sh."
                [ -f "$file.sha256" ] || fail "$(basename "$file") has no .sha256 beside it."
                [ "$(sha256 "$file")" = "$(cut -d' ' -f1 "$file.sha256")" ] || fail "$(basename "$file") does not match its .sha256."
                files+=("$file")
                ;;
        esac
    done
    for file in "${files[@]}"; do cat "$file.sha256"; done > "$dist/SHA256SUMS"

    local releases published ours
    releases=$(gh api --paginate "repos/$repo/releases" \
        --jq ".[] | select(.tag_name == \"$tag\") | [.id, .draft, .prerelease, .author.login] | @tsv")
    published=$(awk -F'\t' '$2 == "false" { print $1 }' <<< "$releases")
    ours=$(awk -F'\t' '$2 == "true" && $3 == "true" && $4 == "github-actions[bot]" { print $1 }' <<< "$releases")
    local tagged
    tagged=$(tag_commit "$tag")
    [ -z "$tagged" ] || [ "$tagged" = "$commit" ] || fail "$tag points at $tagged, not at $commit. A release never moves a tag. Press Run workflow, which takes the next number."
    if [ -n "$published" ]; then
        ! awk -F'\t' '$2 == "false" { print $3 }' <<< "$releases" | grep true > /dev/null ||
            fail "$tag is published as a pre-release, which a run never touches. Press Run workflow, which takes the next number."
        if [ -z "$tagged" ] || ! asset "$published" SHA256SUMS "$work/published" || ! cmp -s "$work/published" "$dist/SHA256SUMS"; then
            fail "$tag is already published with other packages. Start a new run for a new version."
        fi
        echo "$tag is already published with these packages."
        return
    fi
    # Also below $tag, when somebody typed it: the release after this run began may hold a fix that this one lacks.
    await_last "$last"
    [ "$(wc -w <<< "$ours")" -le 1 ] || fail "Several draft pre-releases of this workflow carry $tag: $(tr '\n' ' ' <<< "$ours")Delete all but one."

    local id assets=
    if [ -n "$ours" ]; then
        id=$ours
        assets=$(list_assets "$id")
        discard_sums "$id"
    fi

    local payload
    payload=$(jq -n --arg tag "$tag" --arg commit "$parent" --rawfile body "$notes" \
        '{tag_name: $tag, target_commitish: $commit, name: $tag, body: $body, draft: true, prerelease: true}')
    if [ -n "$ours" ]; then
        write -X PATCH "repos/$repo/releases/$id" --input - <<< "$payload" > /dev/null
        echo "Updated the draft release $id."
    elif [ -n "$dry_run" ]; then
        write "repos/$repo/releases" --input - <<< "$payload"
        echo "Dry run: would publish ${#files[@]} packages and SHA256SUMS as $tag at $commit."
        return
    else
        id=$(gh api "repos/$repo/releases" --input - --jq .id <<< "$payload")
        echo "Created the draft release $id."
    fi

    asset_ok() { awk -F'\t' -v name="$1" -v digest="sha256:$2" '$2 == name && $3 == "uploaded" && $4 == digest { found = 1 } END { exit !found }' <<< "$assets"; }

    local aid keep
    while IFS=$'\t' read -r aid name _; do
        [ -n "$aid" ] && [ "$name" != SHA256SUMS ] || continue
        keep=
        for file in "${files[@]}"; do
            if [ "$name" = "$(basename "$file")" ] && asset_ok "$name" "$(sha256 "$file")"; then keep=1; fi
        done
        if [ -z "$keep" ]; then
            write -X DELETE "repos/$repo/releases/assets/$aid"
            echo "Deleted the asset $name."
        fi
    done <<< "$assets"

    local uploads=0
    upload() {
        write -X POST "https://uploads.github.com/repos/$repo/releases/$id/assets?name=$(basename "$1")" \
            -H 'Content-Type: application/octet-stream' --input "$1" > /dev/null
        echo "Uploaded $(basename "$1")."
        uploads=$((uploads + 1))
        if [ -n "${RELEASE_FAIL_AFTER:-}" ] && [ "$uploads" -ge "$RELEASE_FAIL_AFTER" ]; then
            fail "Rehearsal: stopping after $uploads uploads."
        fi
    }
    for file in "${files[@]}"; do
        name=$(basename "$file")
        if asset_ok "$name" "$(sha256 "$file")"; then
            echo "Kept $name, the draft holds the same file."
        else
            upload "$file"
        fi
    done
    upload "$dist/SHA256SUMS"

    if [ -n "$dry_run" ]; then
        echo "Dry run: nothing changed on GitHub."
        return
    fi
    if ! verify "$id"; then
        discard_sums "$id"
        fail "The assets on the draft do not match SHA256SUMS, so SHA256SUMS is deleted again and the draft stays incomplete."
    fi

    if [ -z "$tagged" ]; then
        git push -q origin "$commit:refs/tags/$tag"
        echo "Tagged $commit as $tag."
    fi
    write -X PATCH "repos/$repo/releases/$id" --input - <<< '{"draft": false, "prerelease": false, "make_latest": "true"}' > /dev/null
    local url
    url=$(gh api "repos/$repo/releases/$id" --jq .html_url)
    echo "Published $tag: $url"
    if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
        echo "Published [Hinagata $version]($url) with ${#files[@]} packages, built from $commit." >> "$GITHUB_STEP_SUMMARY"
    fi
}

# Downloads the asset $2 of the release $1 into the file $3. Exits 1 when the release has none.
asset() {
    local list aid
    list=$(list_assets "$1") || fail "Could not list the files of the release $1."
    aid=$(awk -F'\t' -v name="$2" '$2 == name { print $1 }' <<< "$list")
    [ -n "$aid" ] || return 1
    gh api -H 'Accept: application/octet-stream' "repos/$repo/releases/assets/$aid" > "$3" || fail "Could not download $2."
}

# Downloads the Flatpak repository of the published release with the tag $1 into the folder $2,
# checks it and prints its path. Exits 1 when the release has none.
flatpak_repository() {
    local tag=$1 dir=$2 id name expected
    name=hinagata-${tag#v}-flatpak-repository.tar
    id=$(gh api "repos/$repo/releases/tags/$tag" --jq .id) || fail "Could not look up the release $tag."
    asset "$id" "$name" "$dir/$name" || return 1
    asset "$id" SHA256SUMS "$work/sums" || fail "The release $tag has no SHA256SUMS."
    expected=$(awk -v name="$name" '$2 == name { print $1 }' "$work/sums")
    [ "$(sha256 "$dir/$name")" = "$expected" ] || fail "$name does not match SHA256SUMS of $tag."
    echo "$dir/$name"
}

previous() {
    local dir=$1 tag
    tag=$(last)
    mkdir -p "$dir"
    if [ -z "$tag" ]; then
        echo none
    elif ! flatpak_repository "$tag" "$dir"; then
        echo "::warning::$tag has no Flatpak repository, so the new one starts without earlier versions." >&2
        echo none
    fi
}

# Fails when the folder $1 has $2 KB or more, and says $3. Pages takes no site above 1 GB.
pages_take() {
    local size
    size=$(du -sk "$1" | cut -f1)
    [ "$size" -lt "$2" ] || fail "$3 cad.hinagata.app would have $((size / 1000)) MB, and it must stay below $(($2 / 1000)) MB. Starting again does not help. Ask for help to make it smaller."
    echo "cad.hinagata.app has $((size / 1000)) MB."
}

fits() {
    [ -f "$2" ] || fail_missing "$(basename "$2")"
    cp -R "$1" "$work/site"
    tar -xf "$2" -C "$work/site"
    # Less than the final check allows, which also counts release.json.
    pages_take "$work/site" 940000 "Nothing was published."
}

site() {
    local dir=$1 version=${2:-} tag archive id
    if [ -n "$version" ]; then
        tag=v$version
        await_last "$tag"
    else
        tag=$(last)
    fi
    echo "tag=${tag:-none}" >> "${GITHUB_OUTPUT:-/dev/null}"
    if [ -z "$tag" ]; then
        echo "There is no release yet, so the web app goes out alone."
        return
    fi
    archive=$(flatpak_repository "$tag" "$work") || fail "$tag has no Flatpak repository, and without it the installed Flatpaks would find no updates."
    tar -xf "$archive" -C "$dir"
    [ -s "$dir/flatpak/repo/summary" ] || fail "$(basename "$archive") holds no Flatpak repository."
    id=$(gh api "repos/$repo/releases/tags/$tag" --jq .id)
    # The website reads this for its download buttons.
    gh api "repos/$repo/releases/$id" --jq '{tag: .tag_name, page: .html_url, date: (.published_at // "")[:10]}' > "$work/release"
    gh api --paginate "repos/$repo/releases/$id/assets" --jq '.[] | {name, size}' |
        jq -s --slurpfile release "$work/release" --rawfile sums "$work/sums" --arg files "https://github.com/$repo/releases/download/$tag" '
            ($sums | split("\n") | map(select(. != "") | split("  ") | {(.[1]): .[0]}) | add) as $sha256
            | $release[0] + {version: ($release[0].tag | ltrimstr("v")), files: map(select($sha256[.name]) | . + {url: "\($files)/\(.name)", sha256: $sha256[.name]})}
            | del(.tag)' > "$dir/release.json"
    pages_take "$dir" 950000 "The site stays as it was."
    echo "It has the Flatpak repository and the downloads of $tag."
}

current() {
    local commit=${2:-} tip
    [ -n "$1" ] || fail "This run does not say which release its site is of. Press Run workflow for a new one."
    await_last "$1"
    [ -n "$commit" ] || return 0
    tip=$(gh api "repos/$repo/commits/main" --jq .sha) || fail "Could not look up the tip of main."
    [ "$tip" = "$commit" ] || fail "main has moved on since this run built the web app. It deployed nothing. Press Run workflow for a new one."
}

case "${1:-}:$#" in
    last:1 | prereleases:1 | checks:2 | previous:2 | publish:7 | fits:3 | site:2 | site:3 | current:2 | current:3) "$@" ;;
    *)
        sed -n '4,22p' "$0" | cut -c3- >&2
        exit 2
        ;;
esac

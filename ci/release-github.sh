#!/usr/bin/env bash
# The GitHub side of the Release workflow, through `gh api` on GITHUB_REPOSITORY.
#
#   ci/release-github.sh last                prints the tag of the last published release, if any
#   ci/release-github.sh checks COMMIT       fails unless the workflows in RELEASE_REQUIRED (one name per
#                                            line) have a successful push run on COMMIT
#   ci/release-github.sh publish VERSION COMMIT NOTES DIST
#                                            tags COMMIT as vVERSION and makes the draft release with the
#                                            notes in the file NOTES and the packages in DIST
#
# publish keeps one draft per version, made by this workflow and marked as a pre-release so that
# release-drafter leaves it alone. Other drafts of the tag stay as they are. A run replaces the
# draft's whole set of assets with its own: an asset with the same name and sha256 stays, every
# other one is deleted or replaced. SHA256SUMS is deleted before anything else changes and uploaded
# last. The run ends by downloading every asset and checking it, and deletes SHA256SUMS again when
# that fails, so a draft without SHA256SUMS is incomplete. It never moves a tag and never touches
# a published release.
#
# RELEASE_DRY_RUN=1 makes publish print its writes instead of sending them. RELEASE_FAIL_AFTER=N
# makes it fail after N uploads, to rehearse a failed upload.
set -euo pipefail

repo=${GITHUB_REPOSITORY:?GITHUB_REPOSITORY missing}
dry_run=${RELEASE_DRY_RUN:-}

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
    local tags
    tags=$(gh api --paginate "repos/$repo/releases" --jq '.[] | select(.draft | not) | select(.prerelease | not) | .tag_name') ||
        fail "Could not list the releases, so the last release is unknown."
    { grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' <<< "$tags" || true; } | sort -V | tail -n 1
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

tag_commit() {
    local tag=$1 ref
    ref=$(gh api "repos/$repo/git/matching-refs/tags/$tag" --jq ".[] | select(.ref == \"refs/tags/$tag\") | .object.type + \" \" + .object.sha")
    case $ref in
        '') ;;
        'commit '*) echo "${ref#commit }" ;;
        'tag '*) gh api "repos/$repo/git/tags/${ref#tag }" --jq .object.sha ;;
        *) fail "refs/tags/$tag points at $ref." ;;
    esac
}

list_assets() {
    gh api --paginate "repos/$repo/releases/$1/assets" --jq '.[] | [.id, .name, .state, (.digest // "")] | @tsv'
}

# Deletes the draft's SHA256SUMS, which marks it as incomplete.
discard_sums() {
    local aid
    for aid in $(list_assets "$1" | awk -F'\t' '$2 == "SHA256SUMS" { print $1 }'); do
        write -X DELETE "repos/$repo/releases/assets/$aid"
        echo "Deleted SHA256SUMS, the draft counts as incomplete until it is uploaded again."
    done
}

# Downloads every asset of the draft and checks it against its SHA256SUMS, which must list all of them.
verify() {
    local check aid name listed status=0
    check=$(mktemp -d)
    listed=$(gh api --paginate "repos/$repo/releases/$1/assets" --jq '.[] | [.id, .name] | @tsv')
    while IFS=$'\t' read -r aid name; do
        gh api -H 'Accept: application/octet-stream' "repos/$repo/releases/assets/$aid" > "$check/$name"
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

publish() {
    local version=$1 commit=$2 notes=$3 dist=$4
    local tag=v$version
    dist=$(cd "$dist" && pwd)

    local files=() file
    for file in "$dist"/*; do
        case $file in
            *.sha256 | */SHA256SUMS) ;;
            *)
                [ -f "$file.sha256" ] || fail "$(basename "$file") has no .sha256 beside it."
                [ "$(sha256 "$file")" = "$(cut -d' ' -f1 "$file.sha256")" ] || fail "$(basename "$file") does not match its .sha256."
                files+=("$file")
                ;;
        esac
    done
    [ ${#files[@]} -gt 0 ] || fail "$dist holds no packages."
    for file in "${files[@]}"; do cat "$file.sha256"; done > "$dist/SHA256SUMS"

    local releases published ours others
    releases=$(gh api --paginate "repos/$repo/releases" \
        --jq ".[] | select(.tag_name == \"$tag\") | [.id, .draft, .prerelease, .author.login] | @tsv")
    published=$(awk -F'\t' '$2 == "false" { print $1 }' <<< "$releases")
    ours=$(awk -F'\t' '$2 == "true" && $3 == "true" && $4 == "github-actions[bot]" { print $1 }' <<< "$releases")
    [ -z "$published" ] || fail "$tag is already published (release $published). Raise the version for a new release."
    [ "$(wc -w <<< "$ours")" -le 1 ] || fail "Several draft pre-releases of this workflow carry $tag: $(tr '\n' ' ' <<< "$ours")Delete all but one."
    others=$(awk -F'\t' -v ours="$ours" '$2 == "true" && $1 != ours { print $1 }' <<< "$releases")

    local id assets=
    if [ -n "$ours" ]; then
        id=$ours
        assets=$(list_assets "$id")
        discard_sums "$id"
    fi

    local tagged
    tagged=$(tag_commit "$tag")
    if [ -z "$tagged" ]; then
        write "repos/$repo/git/refs" -f "ref=refs/tags/$tag" -f "sha=$commit" > /dev/null
        echo "Tagged $commit as $tag."
    elif [ "$tagged" = "$commit" ]; then
        echo "$tag already points at $commit."
    else
        fail "$tag points at $tagged, not at $commit. A release never moves a tag."
    fi

    local payload
    payload=$(jq -n --arg tag "$tag" --arg commit "$commit" --rawfile body "$notes" \
        '{tag_name: $tag, target_commitish: $commit, name: $tag, body: $body, draft: true, prerelease: true}')
    if [ -n "$ours" ]; then
        write -X PATCH "repos/$repo/releases/$id" --input - <<< "$payload" > /dev/null
        echo "Updated the draft release $id and replaced its notes, edit them after the last run."
    elif [ -n "$dry_run" ]; then
        write "repos/$repo/releases" --input - <<< "$payload"
        echo "Dry run: no draft of this workflow exists yet, so no assets are compared."
        return
    else
        id=$(gh api "repos/$repo/releases" --input - --jq .id <<< "$payload")
        echo "Created the draft release $id."
    fi

    asset_ok() { awk -F'\t' -v name="$1" -v digest="sha256:$2" '$2 == name && $3 == "uploaded" && $4 == digest { found = 1 } END { exit !found }' <<< "$assets"; }

    local aid name keep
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

    local url others_text=
    url=$(gh api "repos/$repo/releases/$id" --jq .html_url)
    echo "The draft $id is ready: $url"
    if [ -n "$others" ]; then
        others_text="Other drafts carry $tag too (ids $(tr '\n' ' ' <<< "$others")), release-drafter's or a person's. This run left them alone. Publish only draft $id, the one marked Pre-release with the assets. Release-drafter moves its own draft to the next version once $tag is published."
        echo "$others_text"
    fi
    if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
        cat >> "$GITHUB_STEP_SUMMARY" << EOF
### Draft release $tag

Draft $id ([$tag]($url)) is built from $commit and holds ${#files[@]} files and SHA256SUMS, checked after the upload.

Each run writes the notes again and replaces any edit, so edit them after the last run.

To publish it, open it with Edit, untick "Set as a pre-release", tick "Set as the latest release" and press "Publish release".

$others_text
EOF
    fi
}

case "${1:-}:$#" in
    last:1 | checks:2 | publish:5) "$@" ;;
    *)
        sed -n '4,10p' "$0" | cut -c3- >&2
        exit 2
        ;;
esac

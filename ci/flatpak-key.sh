#!/usr/bin/env bash
# Makes the key that signs Hinagata's Flatpaks. The owner runs it once, on their own computer.
#
#   ci/flatpak-key.sh create FOLDER             makes the key
#   ci/flatpak-key.sh change FOLDER             makes another one, only once and never after a leak
#   add --dry-run at the end                    does the same with nothing written or sent
#
# The key goes to three places. FOLDER, best on a USB stick, gets a copy locked with a passphrase you
# choose. GitHub gets the key itself, as a secret of the environment `release` that only runs from
# main can read. This repository gets the public key, commit it. Nothing else is kept on this computer.
#
# When it stopped halfway, run the same command with the same FOLDER again: it takes the key from there
# and does what is missing. That also puts a secret back that is gone on GitHub.
#
# `change` keeps the secret of the first key and stores the new one beside it. Releases are then signed
# with both, so installed apps follow. docs/release-workflow.md says what to do when a key leaked.
# FOLDER may be the same, the copy of the new key has a name of its own.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
public=$root/packaging/flatpak/hinagata.asc
# The public key from before the change, once there was one. It tells which copy is the first key.
before=$root/packaging/flatpak/hinagata-before-change.asc
repo=${FLATPAK_KEY_REPOSITORY:-maximmaxim345/hinagata}
environment=release
first=FLATPAK_SIGNING_KEY
second=FLATPAK_NEXT_SIGNING_KEY

usage() {
    sed -n '4,6p' "$0" | cut -c3- >&2
    exit 2
}

fail() {
    echo "$*" >&2
    exit 1
}

dry_run=
if [ "${!#}" = --dry-run ]; then
    dry_run=1
    set -- "${@:1:$#-1}"
fi
[ $# = 2 ] || usage
mode=$1
folder=$2
case $mode in
    create) secret=$first ;;
    change) secret=$second ;;
    *) usage ;;
esac

for tool in gpg gpgconf gh; do
    command -v "$tool" > /dev/null || fail "This needs $tool. On a Mac: brew install gnupg gh"
done

umask 077
# The socket of gpg-agent lies in it, and its path must be short.
work=$(mktemp -d /tmp/hinagata-key.XXXXXX)
export GNUPGHOME=$work
cleanup() {
    # Stopping it once more must not leave the key behind.
    trap '' INT TERM HUP
    gpgconf --kill all 2> /dev/null || true
    GNUPGHOME=$work gpgconf --kill all 2> /dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' INT TERM HUP

run_gpg() { gpg --batch --quiet --no-tty --pinentry-mode loopback "$@"; }
# The passphrase comes on descriptor 3, never as an argument that other programs can see.
with_passphrase() { run_gpg --passphrase-fd 3 "$@" 3<<< "$passphrase"; }
# The fingerprint of the key in the file $1.
fingerprint() { gpg --batch --with-colons --show-keys "$1" 2> /dev/null | awk -F: '$1 == "fpr" { print $10; exit }'; }

# Sets `stored` to the names of the secrets. Makes the environment when there is none, and fails
# unless only main can use it.
prepare_environment() {
    local policy branches rules="repos/$repo/environments/$environment/deployment-branch-policies"
    stored=
    # An error leaves its answer in `policy`, so only a success may count.
    if ! policy=$(gh api "repos/$repo/environments/$environment" --jq .deployment_branch_policy.custom_branch_policies 2> "$work/error"); then
        grep -q '(HTTP 404)' "$work/error" || fail "GitHub did not say whether it has the environment $environment: $(cat "$work/error"). Run this again."
        policy=
    else
        branches=$(gh api "$rules" --jq '[.branch_policies[] | .name] | join(" ")') || fail "Could not read who can use the environment $environment of $repo. Run this again."
        if [ "$policy" != true ] || { [ -n "$branches" ] && [ "$branches" != main ]; }; then
            fail "Other branches than main can use the environment $environment of $repo. Allow only main under Settings, Environments, $environment, then run this again."
        fi
        stored=$(gh secret list --repo "$repo" --env "$environment" | cut -f1) || fail "Could not list the secrets of $repo. Run this again."
        [ -z "$branches" ] || return 0
    fi
    if [ -n "$dry_run" ]; then
        echo "Dry run: would make the environment $environment on $repo, for runs from main only."
        return
    fi
    if [ -z "$policy" ]; then
        gh api -X PUT "repos/$repo/environments/$environment" --input - > /dev/null << 'JSON' || fail "GitHub did not make the environment $environment. Run this again."
{"deployment_branch_policy": {"protected_branches": false, "custom_branch_policies": true}}
JSON
    fi
    gh api -X POST "$rules" -f name=main > /dev/null || fail "GitHub did not limit the environment $environment to main. Run this again."
    echo "Made the environment $environment on $repo. Only runs from main can use it."
}
holds_secret() { grep -qx "$1" <<< "$stored"; }

ask_passphrase() {
    local again
    read -r -s -p "Passphrase of the key: " passphrase
    echo
    if [ "${1:-}" = new ]; then
        [ ${#passphrase} -ge 12 ] || fail "Use at least 12 characters."
        read -r -s -p "The same once more: " again
        echo
        [ "$passphrase" = "$again" ] || fail "The two are not the same."
    fi
}

# Makes a key locked with the passphrase and writes it to the file $1.
make_key() {
    with_passphrase --quick-generate-key 'Hinagata Flatpak signing <https://hinagata.app/>' ed25519 sign never
    with_passphrase --armor --export-secret-keys > "$work/locked.asc"
    if [ -n "$dry_run" ]; then
        echo "Dry run: would write the key to $1."
        return
    fi
    # Under its name only once it is complete.
    if ! cp "$work/locked.asc" "$1.part" || ! cmp -s "$work/locked.asc" "$1.part" || ! mv "$1.part" "$1"; then
        rm -f "$1.part"
        fail "The key was not written to $folder, and nothing else was done. Is the stick full or write protected?"
    fi
    echo "Wrote the key, locked with your passphrase, to $1."
}

# Opens the locked key in the file $1 and writes it without its passphrase to $work/open.asc,
# since nobody types one in a run of GitHub.
open_key() {
    local file=$1 key
    export GNUPGHOME=$work/open
    mkdir "$GNUPGHOME"
    with_passphrase --import "$file" 2> /dev/null || true
    key=$(fingerprint "$file")
    if run_gpg --passphrase '' --armor --export-secret-keys "$key" > /dev/null 2>&1; then
        fail "The key in $file opens without a passphrase. Delete the file and run this again."
    fi
    gpgconf --kill all
    # The passphrase, then twice none.
    printf '%s\n\n\n' "$passphrase" |
        gpg --quiet --no-tty --pinentry-mode loopback --command-fd 0 --change-passphrase "$key" > /dev/null 2>&1 || true
    gpgconf --kill all
    run_gpg --passphrase '' --armor --export-secret-keys "$key" > "$work/open.asc" 2> /dev/null ||
        fail "The passphrase does not open $file. Run this again."
    gpgconf --kill all
    rm -rf "$GNUPGHOME"
    export GNUPGHOME=$work
}

[ -d "$folder" ] || fail "$folder is no folder. Make it first, best on a USB stick."
folder=$(cd "$folder" && pwd)
case $folder/ in "$root"/*) fail "Choose a folder outside of this repository." ;; esac
backup=$folder/hinagata-flatpak-key.asc
changed=$folder/hinagata-flatpak-new-key.asc
# Whether the files $1 and $2 hold the same key.
same_key() { [ -s "$1" ] && [ -s "$2" ] && [ "$(fingerprint "$1")" = "$(fingerprint "$2")" ]; }
# Whether this repository has the public keys of a finished change.
was_changed() { [ -s "$public" ] && [ -s "$before" ] && ! same_key "$public" "$before"; }
gh auth status > /dev/null 2>&1 || fail "Sign in to GitHub first: gh auth login"
prepare_environment

if [ "$mode" = change ]; then
    backup=$changed
elif [ ! -e "$backup" ] && [ -e "$changed" ]; then
    backup=$changed
fi
if [ "$mode" = change ] && ! same_key "$backup" "$public" && { [ ! -s "$public" ] || ! holds_secret "$first"; }; then
    fail "There is no complete key to change yet. Use create."
fi
source=$backup
passphrase=
again=
if [ -e "$backup" ]; then
    key=$(fingerprint "$backup")
    [ -n "$key" ] || fail "$backup is no key that gpg can read."
    if [ "$mode" = change ]; then
        if was_changed && ! same_key "$backup" "$public"; then
            fail "The key was changed already, to another one than $backup. Nothing uses this copy, destroy it."
        fi
    elif was_changed && same_key "$backup" "$before"; then
        # Another key may have been stored in its place, and GitHub does not tell which one it has.
        again=1
    elif [ -s "$public" ] && ! same_key "$backup" "$public"; then
        fail "$backup is not the key of this repository. This never replaces a key. Get the newest version with git pull, or look for the right stick."
    elif { was_changed || [ "$backup" = "$changed" ]; } && ! holds_secret "$first"; then
        cat << WARNING

STOP AND READ THIS. $backup is the copy of the new key.
Everybody who has not updated Hinagata since the change only trusts the first key. When you go on,
their Hinagata finds no updates any more, and nothing tells them. They would have to remove it and
open the link again.
Look for the first key: a stick with the file hinagata-flatpak-key.asc.
Then run this again with that stick. Go on only when it is lost for good.
WARNING
        read -r -p "Type yes to go on, anything else to stop: " answer || true
        [ "${answer:-}" = yes ] || fail "Stopped, nothing was changed."
    fi
    echo "Going on with the key in $backup."
else
    if [ "$mode" = change ] && holds_secret "$secret"; then
        fail "The key was changed already, which works only once. docs/release-workflow.md says what else you can do."
    elif holds_secret "$secret"; then
        fail "The environment $environment of $repo has a $secret already, and $folder holds no copy of it. This never replaces a key."
    fi
    if [ "$mode" = create ] && [ -e "$public" ]; then
        fail "$public exists already, and $folder holds no copy of its key. This never replaces a key."
    fi
    echo "Choose a passphrase for the copy on the stick."
    ask_passphrase new
    make_key "$backup"
    if [ -n "$dry_run" ]; then source=$work/locked.asc; fi
    key=$(fingerprint "$source")
fi

if holds_secret "$secret" && [ -z "$again" ]; then
    echo "GitHub has a $secret already, it stays as it is."
else
    [ -n "$passphrase" ] || ask_passphrase
    open_key "$source"
    if [ -n "$dry_run" ]; then
        echo "Dry run: would store the key as $secret in the environment $environment of $repo."
    else
        gh secret set "$secret" --repo "$repo" --env "$environment" < "$work/open.asc" ||
            fail "GitHub did not take the key. Run this again with the same folder."
        echo "Stored the key as $secret in the environment $environment of $repo."
    fi
fi

if [ -n "$dry_run" ]; then
    echo "Dry run: would write the public key to $public. Nothing was changed."
elif [ -n "$again" ]; then
    holds_secret "$second" || echo "GitHub has no $second. Run change with the copy of the new key as well."
elif same_key "$public" "$backup"; then
    echo "The public key is at $public already."
else
    run_gpg --import "$source"
    run_gpg --armor --export-options export-minimal --export "$key" > "$work/public.asc"
    # The first key stays the one from before the change, also when the new one had to be made anew.
    keep_first() {
        if [ "$mode" = create ]; then rm -f "$before"; else was_changed || cat "$public" > "$before"; fi
    }
    (umask 022 && mkdir -p "$(dirname "$public")" && keep_first && cat "$work/public.asc" > "$public") ||
        fail "Could not write $public. Run this again with the same folder."
    if [ "$mode" = change ]; then
        echo "Wrote the public keys to $public and $before. Commit both."
    else
        echo "Wrote the public key to $public. Commit it."
    fi
fi
echo "The key has no end date. Its fingerprint is $key."
if [ "$mode" = change ]; then echo "The key can be changed only once, so keep this copy well."; fi

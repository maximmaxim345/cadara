#!/usr/bin/env bash
# Tries ci/flatpak-key.sh and ci/release-flatpak.sh with throwaway keys and a stand-in for `gh`.
#
#   ci/release-flatpak-test.sh
#
# Makes a key, also after stopping at each step, signs versions of a small app, serves them on this
# computer, installs one and updates it, also through a changed key and after a leaked one. Then the
# refusals: a wrong signature, other permissions, a missing or foreign key, a wrong first key after a change. Everything lies in a
# scratch folder with a bus of its own, the user's Flatpaks, keys and portals stay as they are. The
# part with flatpak needs Linux and is left out elsewhere.
set -euo pipefail

ci=$(cd "$(dirname "$0")" && pwd)
if [ "${1:-}" != on-own-bus ] && command -v flatpak dbus-run-session > /dev/null; then
    own=$(mktemp -d /tmp/hinagata-own.XXXXXX)
    trap 'rm -rf --one-file-system "$own"' EXIT
    mkdir -m 700 "$own/run" "$own/home"
    env -u XDG_DATA_HOME -u XDG_CONFIG_HOME -u XDG_CACHE_HOME -u XDG_STATE_HOME \
        HOME="$own/home" XDG_RUNTIME_DIR="$own/run" dbus-run-session -- "$ci/release-flatpak-test.sh" on-own-bus
    exit
fi
scratch=$(mktemp -d /tmp/hinagata-test.XXXXXX)
server=
trap 'if [ -n "$server" ]; then kill "$server"; fi; rm -rf "$scratch"' EXIT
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
    sed 's/^/    /' "$scratch/out"
}
expect() {
    local what=$1
    shift
    if "$@" > "$scratch/out" 2>&1; then pass "$what"; else miss "$what"; fi
}
refuse() {
    local what=$1 message=$2
    shift 2
    if "$@" > "$scratch/out" 2>&1; then
        miss "$what (it succeeded)"
    elif grep -q "$message" "$scratch/out"; then pass "$what"; else miss "$what (other error)"; fi
}
holds() {
    local what=$1
    shift
    : > "$scratch/out"
    if "$@"; then pass "$what"; else miss "$what"; fi
}

echo "== ci/flatpak-key.sh"
# A copy of the scripts, since they write the public key beside themselves.
tree=$scratch/tree
mkdir -p "$tree/ci" "$scratch/bin" "$scratch/usb" "$scratch/dry"
cp "$ci"/flatpak-key.sh "$ci"/release-flatpak.sh "$ci"/release-smoke.sh "$tree/ci/"
cp -R "$ci/../packaging" "$tree/packaging"
rm -rf "$tree/packaging/flatpak"
cat > "$scratch/bin/gh" << 'GH'
#!/usr/bin/env bash
# Keeps the environment as files. GH_STATE/branches exists once it was made. A request that holds the
# words in GH_FAIL fails.
echo "$*" >> "$GH_STATE/log"
# As the real one does, with the answer of GitHub where the result goes otherwise.
refuse() {
    echo "{\"message\":\"$2\",\"status\":\"$1\"}"
    echo "gh: $2 (HTTP $1)" >&2
    exit 1
}
if [ -n "${GH_FAIL:-}" ] && [[ $* = *"$GH_FAIL"* ]]; then refuse 502 "Bad Gateway"; fi
case "$*" in
    "auth status") ;;
    "api repos/"*"/environments/release --jq"*) [ -e "$GH_STATE/branches" ] || refuse 404 "Not Found"; echo true ;;
    "api repos/"*"/deployment-branch-policies --jq"*) cat "$GH_STATE/branches" ;;
    "api -X PUT "*"/environments/release --input -") cat > /dev/null && : > "$GH_STATE/branches" ;;
    "api -X POST "*"/deployment-branch-policies -f name=main") [ -e "$GH_STATE/branches" ] || refuse 404 "Not Found"; echo main > "$GH_STATE/branches" ;;
    "secret list "*) for name in "$GH_STATE"/FLATPAK_*; do [ ! -e "$name" ] || printf '%s\t2026-12-31\n' "${name##*/}"; done ;;
    "secret set FLATPAK_"*"--env release") cat > "$GH_STATE/$3" ;;
    *) echo "unexpected: gh $*" >&2 && exit 1 ;;
esac
GH
# Stops the script with STOP_CLEANUP once the secret is stored, when only its clean up is left.
cat > "$scratch/bin/gpgconf" << GPGCONF
#!/usr/bin/env bash
if [ -n "\${STOP_CLEANUP:-}" ] && [ -e "\$GH_STATE/FLATPAK_SIGNING_KEY" ]; then kill -TERM "\$PPID"; fi
exec "$(command -v gpgconf)" "\$@"
GPGCONF
# Puts the folders of ci/flatpak-key.sh here, where nobody else leaves one.
mkdir "$scratch/k"
cat > "$scratch/bin/mktemp" << MKTEMP
#!/usr/bin/env bash
if [ "\${2:-}" = /tmp/hinagata-key.XXXXXX ]; then touch "$scratch/made" && set -- -d "$scratch/k/XXXXXX"; fi
exec "$(command -v mktemp)" "\$@"
MKTEMP
chmod +x "$scratch/bin/gh" "$scratch/bin/gpgconf" "$scratch/bin/mktemp"
export PATH=$scratch/bin:$PATH GH_STATE=$scratch/github
mkdir "$GH_STATE"
secret=$GH_STATE/FLATPAK_SIGNING_KEY
word="correct horse battery"
key() { printf '%s\n' "$word" "$word" | "$tree/ci/flatpak-key.sh" "$@"; }
public=$tree/packaging/flatpak/hinagata.asc

expect "a dry run passes" key create "$scratch/dry" --dry-run
holds "a dry run writes no file" test -z "$(ls -A "$scratch/dry")" -a ! -e "$public"
holds "a dry run changes nothing on GitHub" test ! -e "$GH_STATE/branches" -a ! -e "$secret"
refuse "refuses a short passphrase" "at least 12" bash -c "printf 'short\nshort\n' | '$tree/ci/flatpak-key.sh' create '$scratch/usb'"
refuse "refuses two different passphrases" "not the same" bash -c "printf 'one long passphrase\nother long passphrase\n' | '$tree/ci/flatpak-key.sh' create '$scratch/usb'"
refuse "refuses a folder in the repository" "outside of this repository" key create "$tree/packaging"
echo "main topic" > "$GH_STATE/branches"
refuse "refuses an environment other branches can use" "Other branches than main" key create "$scratch/usb"
rm "$GH_STATE/branches"
stick=$scratch/usb/hinagata-flatpak-key.asc
again() { key create "$scratch/usb"; }
broken() (export GH_FAIL=$1 && again)
stopped() { (export STOP_CLEANUP=1 && again) || [ -s "$secret" ]; }
refuse "stops when GitHub does not tell whether the environment exists" "Run this again" broken "environments/release --jq"
refuse "stops when GitHub does not make the environment" "did not make the environment" broken "-X PUT"
refuse "stops when GitHub does not limit it to main" "did not limit" broken "-X POST"
holds "and has made no key yet" test ! -e "$stick"
refuse "goes on, and stops when GitHub does not take the secret" "same folder" broken "secret set"
holds "it has limited the environment to main" test "$(cat "$GH_STATE/branches")" = main
holds "the key lies on the stick" test -s "$stick" -a ! -e "$secret" -a ! -e "$public"
first=$(cksum < "$stick")
refuse "refuses to go on with a wrong passphrase" "passphrase does not open" bash -c "echo 'another passphrase' | '$tree/ci/flatpak-key.sh' create '$scratch/usb'"
touch "$tree/packaging/flatpak"
refuse "goes on, and stops when the public key can't be written" "same folder" again
rm "$tree/packaging/flatpak"
holds "GitHub has the key" test -s "$secret"
expect "goes on to the end, with no passphrase" bash -c "'$tree/ci/flatpak-key.sh' create '$scratch/usb' < /dev/null"
holds "it is still the first key" test "$(cksum < "$stick")" = "$first"
holds "shows neither the passphrase nor a secret key" test -z "$(grep -e "$word" -e 'PRIVATE KEY' "$scratch/out" "$GH_STATE/log")"
shown() { gpg --batch --with-colons --show-keys "$1" 2> /dev/null | awk -F: '$1 == "fpr" { print $10; exit }'; }
holds "the stick, GitHub and the repository hold the same key" test "$(shown "$stick") $(shown "$secret")" = "$(shown "$public") $(shown "$public")"
holds "it has no end date" test -z "$(gpg --batch --with-colons --show-keys "$public" 2> /dev/null | awk -F: '$1 == "pub" { print $7 }')"
holds "the public key holds nothing secret" test "$(grep -c 'PUBLIC KEY BLOCK' "$public"):$(grep -c PRIVATE "$public")" = 2:0
locked() { gpg --list-packets "$1" 2> /dev/null | grep -c 'protect count' || true; }
holds "the one on the stick is locked, the one on GitHub is not" test "$(locked "$stick") $(locked "$secret")" = "1 0"
expect "once more there is nothing to do" bash -c "'$tree/ci/flatpak-key.sh' create '$scratch/usb' < /dev/null"
refuse "a failed look at GitHub does not let another key in" "Run this again" bash -c "mv '$public' '$public.away'; status=0; printf '%s\n' '$word' '$word' | GH_FAIL='environments/release --jq' '$tree/ci/flatpak-key.sh' create '$scratch/dry' || status=1; mv '$public.away' '$public'; exit \$status"
holds "and the secret is the same" test "$(shown "$secret")" = "$(shown "$public")"
mv "$secret" "$scratch/secret"
expect "puts a deleted secret back from the stick, also when stopped twice at the end" stopped
holds "nothing of the key stays on this computer" test -e "$scratch/made" -a -z "$(ls -A "$scratch/k")"
holds "and it is the same key" test "$(shown "$secret")" = "$(shown "$public")"
rm "$scratch/secret"
refuse "never replaces a key on GitHub" "has a FLATPAK_SIGNING_KEY already" key create "$scratch/dry"
mv "$secret" "$scratch/secret"
refuse "never replaces a key of this repository" "exists already" key create "$scratch/dry"
refuse "changes no key that GitHub does not have" "no complete key" key change "$scratch/dry"
mv "$scratch/secret" "$secret"
holds "leaves no folder with keys behind" test -e "$scratch/made" -a -z "$(ls -A "$scratch/k")"

cp "$public" "$scratch/first.asc"
mkdir "$scratch/usb2" "$scratch/usb3"
expect "a dry run of a change passes" key change "$scratch/usb2" --dry-run
holds "and changes nothing" test -z "$(ls -A "$scratch/usb2")" -a "$(shown "$public")" = "$(shown "$scratch/first.asc")"
expect "changes the key" key change "$scratch/usb2"
cp "$public" "$scratch/second.asc"
holds "the repository gets the new one" test "$(shown "$public")" = "$(shown "$GH_STATE/FLATPAK_NEXT_SIGNING_KEY")"
holds "and GitHub keeps the first beside it" test "$(shown "$secret")" = "$(shown "$scratch/first.asc")"
refuse "refuses a second change" "only once" key change "$scratch/usb3"
next=$GH_STATE/FLATPAK_NEXT_SIGNING_KEY
both() { echo "$(shown "$secret") $(shown "$next") $(shown "$public")"; }
complete=$(both)
rm "$next"
expect "puts the new secret back when it is lost" key change "$scratch/usb2"
holds "beside the first one" test "$(both)" = "$complete"
rm "$secret"
expect "puts the first secret back when it is lost" key create "$scratch/usb"
holds "beside the new one" test "$(both)" = "$complete"
before=$tree/packaging/flatpak/hinagata-before-change.asc
holds "the repository keeps the first public key too" test "$(shown "$before")" = "$(shown "$scratch/first.asc")"
rm "$secret" "$next"
expect "puts both back, the first one" key create "$scratch/usb"
expect "and then the new one" key change "$scratch/usb2"
holds "and nothing else changed" test "$(both)" = "$complete"

rm "$secret"
answered() { printf '%s\n' "$1" "$word" | "$tree/ci/flatpak-key.sh" create "$2"; }
refuse "does not take the new key for the first one without a yes" "Stopped, nothing was changed" answered no "$scratch/usb2"
holds "it says who is cut off and which file to look for" test "$(grep -c -e 'finds no updates any more' -e 'the file hinagata-flatpak-key.asc' "$scratch/out")" = 2
holds "and GitHub got nothing" test ! -e "$secret"
expect "takes it after a yes" answered yes "$scratch/usb2"
holds "so that releases can go on" test "$(shown "$secret")" = "$(shown "$public")"
expect "the stick of the first key repairs it" key create "$scratch/usb"
holds "and all is as after the change" test "$(both)" = "$complete"
rm "$secret"
foreign=$scratch/usb3/hinagata-flatpak-key.asc
mkdir "$scratch/g"
GNUPGHOME=$scratch/g gpg --batch --quiet --passphrase '' --quick-generate-key old ed25519 sign never 2> /dev/null
GNUPGHOME=$scratch/g gpg --batch --armor --export-secret-keys > "$foreign"
GNUPGHOME=$scratch/g gpgconf --kill all
refuse "refuses a forgotten key that is neither of the two" "not the key of this repository" key create "$scratch/usb3"
mv "$foreign" "$scratch/usb3/hinagata-flatpak-new-key.asc"
cp "$GH_STATE/FLATPAK_NEXT_SIGNING_KEY" "$secret"
refuse "and as the new key" "destroy it" key change "$scratch/usb3"
rm "$scratch/usb3/hinagata-flatpak-new-key.asc" "$secret"
cp "$scratch/first.asc" "$public" && mv "$before" "$scratch/before.asc"
refuse "refuses the new key in a checkout from before the change" "git pull" key create "$scratch/usb2"
cp "$scratch/second.asc" "$public" && mv "$scratch/before.asc" "$before"
key create "$scratch/usb" > /dev/null
holds "nothing of that changed anything" test "$(both)" = "$complete"

early() { "$tree/ci/release-flatpak.sh" key; }
expect "the check before the builds takes the public key" early
echo nonsense > "$public"
refuse "it refuses a file that is no key" "not one key that can sign" early
cp "$scratch/first.asc" "$public"
echo nonsense > "$before"
refuse "nor one in the place of the first key" "before-change.asc is not one key" early
cp "$scratch/first.asc" "$before"
rm "$public"
refuse "it refuses to go on without the public key" "no public key" early
cp "$scratch/first.asc" "$public"

if ! command -v flatpak > /dev/null || ! command -v ostree > /dev/null; then
    echo "Skipped the part with flatpak, which is not installed."
else
    echo "== ci/release-flatpak.sh sign"
    id=app.hinagata.Hinagata
    export FLATPAK_USER_DIR=$scratch/flatpak FLATPAK_SIGNING_KEY
    FLATPAK_SIGNING_KEY=$(cat "$secret")
    port=$((20000 + RANDOM % 20000))
    export FLATPAK_URL=http://127.0.0.1:$port/flatpak
    mkdir "$scratch/web"
    python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$scratch/web" > /dev/null 2>&1 &
    server=$!

    # The permissions of the real app.
    permissions=()
    eval "$(sed -n '/^permissions=(/,/^)/p' "$ci/release-flatpak.sh")"
    # An unsigned repository with the version $1 of a small app, which asks for $2 as well.
    unsigned() {
        local app=$scratch/app-$1
        mkdir -p "$app/files/bin"
        echo "$1" > "$app/files/bin/hinagata"
        chmod +x "$app/files/bin/hinagata"
        printf '[Application]\nname=%s\nruntime=org.freedesktop.Platform/x86_64/26.08\nsdk=org.freedesktop.Sdk/x86_64/26.08\n' "$id" > "$app/metadata"
        flatpak build-finish "$app" --command=hinagata "${permissions[@]}" ${2:+"$2"} > /dev/null
        flatpak build-export --arch=x86_64 "$scratch/unsigned-$1" "$app" stable > /dev/null 2>&1
    }
    sign() { "$tree/ci/release-flatpak.sh" sign "$1" "$scratch/unsigned-$1" "$2" "$scratch/dist"; }
    packed() { echo "$scratch/dist/hinagata-$1-flatpak-repository.tar"; }
    serve() { rm -rf "$scratch/web/flatpak" && tar -xf "$1" -C "$scratch/web"; }
    installed() { cat "$(flatpak info --user --show-location "$id")/files/bin/hinagata"; }
    update() { flatpak update --user --noninteractive --no-deps "$id"; }
    for version in 1.0.0 1.1.0 1.2.0 1.3.0 1.4.0 1.5.0; do unsigned $version; done

    expect "signs the first version" sign 1.0.0 none
    serve "$(packed 1.0.0)"
    expect "installs from the link" flatpak install --user --noninteractive --no-deps --from "$FLATPAK_URL/hinagata.flatpakref"
    holds "and it is the first version" test "$(installed)" = 1.0.0
    holds "the link adds the repository, with signatures required" test "$(flatpak remotes --user --columns=name,options | grep -c 'hinagata.*no-gpg')" = 0 -a "$(flatpak remotes --user | grep -c hinagata)" = 1

    expect "signs a second version" sign 1.1.0 "$(packed 1.0.0)"
    serve "$(packed 1.1.0)"
    expect "updates to it" update
    holds "and it is the second version" test "$(installed)" = 1.1.0

    tar -xf "$(packed 1.1.0)" -C "$scratch/web"
    flatpak build-commit-from --src-repo="$scratch/unsigned-1.2.0" "$scratch/web/flatpak/repo" "app/$id/x86_64/stable" > /dev/null
    flatpak build-update-repo "$scratch/web/flatpak/repo" > /dev/null
    # Flatpak may only warn about it.
    update > "$scratch/out" 2>&1 || true
    holds "a package without a signature is not installed" test "$(installed)" = 1.1.0
    # Somebody who took over the server, with a key of their own.
    export GNUPGHOME=$scratch/other
    mkdir -m 700 "$GNUPGHOME"
    gpg --batch --quiet --passphrase '' --quick-generate-key other ed25519 sign never 2> /dev/null
    gpgconf --kill all
    refuse "a package with a foreign signature is refused" "GPG" bash -c "
        rm -rf '$scratch/web/flatpak' && tar -xf '$(packed 1.1.0)' -C '$scratch/web' &&
        flatpak build-commit-from --gpg-sign=other --src-repo='$scratch/unsigned-1.2.0' '$scratch/web/flatpak/repo' app/$id/x86_64/stable &&
        flatpak build-update-repo --gpg-sign=other '$scratch/web/flatpak/repo' &&
        flatpak update --user --noninteractive --no-deps $id"
    foreign=$(gpg --batch --armor --export-secret-keys other)
    gpgconf --kill all
    unset GNUPGHOME
    holds "and the second version stays installed" test "$(installed)" = 1.1.0

    expect "signs a third version" sign 1.2.0 "$(packed 1.1.0)"
    expect "signs a fourth version" sign 1.3.0 "$(packed 1.2.0)"
    held=$(cat "$scratch/out")
    holds "keeps the last three versions" grep -q "holds 3 versions" <<< "$held"
    serve "$(packed 1.3.0)"
    expect "updates past a skipped version" update
    holds "and it is the fourth version" test "$(installed)" = 1.3.0
    older=$(ostree log --repo="$scratch/web/flatpak/repo" "app/$id/x86_64/stable" | awk '$1 == "commit" { print $2 }' | sed -n 2p)
    expect "goes back to a version before" flatpak update --user --noninteractive --no-deps --commit="$older" "$id"
    holds "and it is the third version" test "$(installed)" = 1.2.0

    expect "signs a repository that starts anew" sign 1.3.0 none
    serve "$(packed 1.3.0)"
    expect "an installed app updates from it" update
    holds "and it is the fourth version again" test "$(installed)" = 1.3.0

    echo "== another key"
    refuse "refuses a changed public key without its secret" "FLATPAK_NEXT_SIGNING_KEY is missing .* Leave FLATPAK_SIGNING_KEY as it is" bash -c "cp '$scratch/second.asc' '$public'; '$tree/ci/release-flatpak.sh' sign 1.4.0 '$scratch/unsigned-1.4.0' none '$scratch/dist'"
    FLATPAK_NEXT_SIGNING_KEY=$(cat "$GH_STATE/FLATPAK_NEXT_SIGNING_KEY")
    export FLATPAK_NEXT_SIGNING_KEY
    right=$FLATPAK_SIGNING_KEY
    FLATPAK_SIGNING_KEY=$foreign
    refuse "refuses a wrong first key beside the new one" "FLATPAK_SIGNING_KEY is not the first key" sign 1.4.0 "$(packed 1.3.0)"
    FLATPAK_SIGNING_KEY=$(cat "$scratch/first.asc")
    refuse "refuses the public half of the first key beside the new one" "FLATPAK_SIGNING_KEY holds no secret key" sign 1.4.0 "$(packed 1.3.0)"
    FLATPAK_SIGNING_KEY=$right$'\n'$FLATPAK_NEXT_SIGNING_KEY
    refuse "refuses two keys in one secret, which may be the only copy" "more than one key. Leave it as it is" sign 1.4.0 "$(packed 1.3.0)"
    FLATPAK_SIGNING_KEY=$right
    mv "$before" "$scratch/before.asc"
    refuse "never says to delete the first key when only its public file is missing" "Leave it as it is.*hinagata-before-change.asc must be committed" sign 1.4.0 "$(packed 1.3.0)"
    mv "$scratch/before.asc" "$before"
    next=$FLATPAK_NEXT_SIGNING_KEY
    FLATPAK_NEXT_SIGNING_KEY=$foreign
    refuse "names the new key when that one is wrong" "FLATPAK_NEXT_SIGNING_KEY is missing or not .* Leave FLATPAK_SIGNING_KEY as it is" sign 1.4.0 "$(packed 1.3.0)"
    FLATPAK_NEXT_SIGNING_KEY=nonsense
    refuse "also when it is no key" "FLATPAK_NEXT_SIGNING_KEY is no key that gpg can read" sign 1.4.0 "$(packed 1.3.0)"
    FLATPAK_NEXT_SIGNING_KEY=$next
    expect "signs with both keys after a change" sign 1.4.0 "$(packed 1.3.0)"
    serve "$(packed 1.4.0)"
    expect "an app installed before the change updates" update
    holds "and it is the fifth version" test "$(installed)" = 1.4.0
    fresh() { FLATPAK_USER_DIR=$scratch/fresh flatpak install --user --noninteractive --no-deps --from "$FLATPAK_URL/hinagata.flatpakref"; }
    expect "a new one installs with the new key alone" fresh
    FLATPAK_SIGNING_KEY=$FLATPAK_NEXT_SIGNING_KEY
    FLATPAK_NEXT_SIGNING_KEY=
    expect "signs with the new key alone" sign 1.5.0 "$(packed 1.4.0)"
    serve "$(packed 1.5.0)"
    expect "the app follows, since it learned the new key" update
    holds "and it is the sixth version" test "$(installed)" = 1.5.0

    # As docs/release-workflow.md says for a leaked key: everything is deleted and made anew.
    rm "$GH_STATE"/FLATPAK_* "$public" "$before"
    expect "makes a new key after a leak" key create "$scratch/usb3"
    FLATPAK_SIGNING_KEY=$(cat "$secret")
    unsigned 1.6.0
    expect "signs with it" sign 1.6.0 "$(packed 1.5.0)"
    serve "$(packed 1.6.0)"
    # Flatpak calls it "Nothing to update" or "Nothing to do", depending on its version.
    expect "an installed app finds no update, without an error" update
    holds "and stays as it is" test "$(installed)" = 1.5.0
    expect "removing the app" flatpak uninstall --user --noninteractive "$id"
    expect "and its source" flatpak remote-delete --user hinagata
    expect "and opening the link again" flatpak install --user --noninteractive --no-deps --from "$FLATPAK_URL/hinagata.flatpakref"
    holds "brings the new version" test "$(installed)" = 1.6.0

    echo "== refusals of ci/release-flatpak.sh sign"
    unsigned 1.7.0 --filesystem=host
    refuse "refuses an app that asks for the whole disk" "other permissions" sign 1.7.0 none
    # Each file of the repository is named after its checksum. Here the harmless metadata stands under
    # the name of the one that asks for the whole disk.
    unsigned 1.9.0 --filesystem=host
    metadata() {
        local sum
        sum=$(ostree ls --repo="$1" -C "app/$id/x86_64/stable" /metadata | awk '{ print $5 }')
        echo "$1/objects/${sum:0:2}/${sum:2}.filez"
    }
    wide=$(metadata "$scratch/unsigned-1.9.0")
    harmless=$(metadata "$scratch/unsigned-1.6.0")
    rm "$wide"
    cp "$harmless" "$wide"
    refuse "refuses an app with another content under a checksum" "do not match their checksums" sign 1.9.0 none
    rm "$wide"
    ln -s "$harmless" "$wide"
    refuse "also as a link on the disk" "do not match their checksums" sign 1.9.0 none
    good=$FLATPAK_SIGNING_KEY
    FLATPAK_SIGNING_KEY=
    ostree checkout --repo="$scratch/unsigned-1.6.0" --user-mode "app/$id/x86_64/stable" "$scratch/linked"
    mv "$scratch/linked/metadata" "$scratch/linked/files/metadata"
    ln -s files/metadata "$scratch/linked/metadata"
    ostree init --repo="$scratch/unsigned-1.8.0" --mode=archive-z2
    ostree commit --repo="$scratch/unsigned-1.8.0" --branch="app/$id/x86_64/stable" --tree=dir="$scratch/linked" > /dev/null
    refuse "refuses an app whose permissions are a link" "no plain file" sign 1.8.0 none
    refuse "refuses to sign without the secret" "no signing key" sign 1.3.0 none
    FLATPAK_SIGNING_KEY=nonsense
    refuse "refuses a secret that is no key" "FLATPAK_SIGNING_KEY is no key that gpg can read" sign 1.3.0 none
    FLATPAK_SIGNING_KEY=$foreign
    refuse "refuses a key that is not the one of the repository" "FLATPAK_SIGNING_KEY does not belong to" sign 1.3.0 none
    FLATPAK_SIGNING_KEY=$good
    rm "$public"
    refuse "refuses to sign without the public key" "no public key" sign 1.3.0 none
    holds "a refused run packs nothing new" test "$(find "$scratch/dist" -name '*.tar' | wc -l)" -eq 7
fi

echo
if [ "$failures" = 0 ]; then echo "Passed $checks checks."; else
    echo "$failures of $checks checks failed."
    exit 1
fi

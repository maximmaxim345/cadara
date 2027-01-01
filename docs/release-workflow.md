# The Release workflow

The owner opens Actions, Release, presses "Run workflow" and waits. The
workflow checks the tip of `main`, builds and starts every package,
publishes the release with its tag and notes, and deploys
[cad.hinagata.app](https://cad.hinagata.app) with the same web app and the
Flatpak repository. Nothing is public before every package was built and
started. Nothing else starts a release.

## Once, before the first release

Run `ci/flatpak-key.sh create FOLDER` with a folder on a USB stick. It asks
for a passphrase and makes the key that signs the Flatpaks. A copy locked
with the passphrase goes into the folder, the key itself becomes the secret
`FLATPAK_SIGNING_KEY` of the environment `release`, which only runs from
`main` can read, and the public key goes to
`packaging/flatpak/hinagata.asc`. Merge that file. Without it and the secret
a release fails. When the script stops halfway, run it again with the same
folder.

The key of 1 January 2027 was made without the script. Its copy lies in the
owner's password manager and not on a stick, and it has no passphrase, so
the script does not take it. When the secret is gone, store that copy as
`FLATPAK_SIGNING_KEY` in the environment `release` again.

The key has no end date. An installed app learns of a new key only through
an update signed with one it knows already, so a key that ended would cut
off everybody who missed that update.

## Each release

1. Look at the draft that release-drafter keeps on the Releases page. It
   shows the notes and suggests a version. Labels and titles of the merged
   pull requests decide both.
2. Press "Run workflow" on Release and leave the version empty, or type a
   higher one. `dry-run` does everything but publish and deploy.
3. The summary of the run shows the version it takes. That is higher than
   the suggested one when the saved format changed or the number is taken.

The five workflows "Build and Test", "Test macOS and Windows", "Lint Rust
Source", "Lint Rust Documentation" and "Release Builds" must have passed on
the tip of `main`. Run a cancelled one again.

## The version

`main` always carries the version `0.0.0-dev`, and a build of it calls
itself a development build. The first release is `FIRST_VERSION` of
`.github/workflows/release-drafter.yml`, with notes from `FIRST_FROM` on.
Every later one is at least the version release-drafter works out from the
merged pull requests, and raises the minor when the saved format or the
version of a module changed since the last release
(`ci/release-check.sh`). A typed version follows the same rules.

The workflow makes the version commit itself (`ci/release-version.sh`): a
commit on top of the tip of `main` that changes the version in `Cargo.toml`
and `Cargo.lock` and nothing else. Every job makes the same commit, since
its author, date and message follow from its parent and the version. Only
the tag `vX.Y.Z` points at it, it is on no branch.

## The jobs

1. **Check** refuses anybody but the owner and any branch but `main`,
   checks the public key, decides the version and looks for the five green
   runs.
2. **Notices** writes the license notices (`ci/release-notices.sh`).
3. **Native** builds the app and `hinagata-mcp` for each system, packs them
   (`ci/release-package.sh`, `ci/release-flatpak.sh`) and starts each
   package. macOS gets a disk image with an ad hoc signed `Hinagata.app` for
   Apple chips, Windows an installer for the current user and a zip, Linux a
   tar file and a Flatpak made of the same program. The installer asks the
   user to close an open Hinagata, and an assistant that still uses it, and
   changes nothing before. Nothing is notarized or signed for Windows.
   "Release Builds" does the same on every merge.
4. **Web** builds the web app twice, for the download and for
   cad.hinagata.app, which also knows the signaling service, and starts both
   in a headless Chrome (`ci/release-web-test.py`). Each must say that it
   has drawn, and must not stop right after.
5. **Sign** is the only job with the signing key. It refuses an app that asks
   for other permissions than `ci/release-flatpak.sh` lists, and adds the Flatpak to the
   repository of the release before and keeps the last three versions. The
   next job has no key, installs the signed app and starts it.
6. **Publish** checks that all seven packages are there and that
   cad.hinagata.app stays below the 1 GB of GitHub Pages. It uploads
   everything to a draft, downloads it again and checks it against
   `SHA256SUMS`, pushes the tag and makes the release public last
   (`ci/release-github.sh`). A `dry-run` stops before the upload.
7. **Site** and **Deploy** put the web app, the Flatpak repository and
   `release.json`, which the website reads for its download buttons, on
   cad.hinagata.app. Deploy stops when a newer release is out by then, so
   repeating an old run never takes the site back.

The Windows programs link the C and C++ runtime of MSVC in, the UCRT
included (`.cargo/config.toml`), so they need no Visual C++ Redistributable
and run on Windows 10 or later, x64. The build fails when one of them
imports a DLL of that runtime (`VCRUNTIME*`, `MSVCP*`, `CONCRT*`,
`ucrtbase.dll`, `api-ms-win-crt-*`). Other API sets such as
`api-ms-win-core-synch-l1-2-0.dll` are part of Windows, so the check lets
them pass. The runner has the runtime installed, so only this check shows
that a PC without it can start the app.

The tar file needs a Linux with a glibc at least as new as the one of
GitHub's `ubuntu-latest`. The Flatpak brings its own.

## When a run fails

- **Before "Publish the release"**: nothing is public. When a download or a
  machine failed, press "Re-run failed jobs". When you merged a fix, press
  "Run workflow", since a repeated run keeps its old commit. Press it too
  when a package is missing because its artifact was deleted.
- **In "Publish the release"**: press "Re-run failed jobs" when nothing was
  merged. It keeps the files the draft holds already. When you merged a fix,
  press "Run workflow". The run before may have pushed its tag already. A
  tag never moves, so the new run then takes the next number, for example
  0.2.1 when v0.2.0 was never published, and says so in "Check the commit
  and the version". When nothing was merged since, a new run finishes the
  tagged version instead. GitHub may refuse the tag when a workflow file
  changed on `main` meanwhile. Nothing is public then, and a new run works.
- **After it**: the release is public and only the deploy is missing. Press
  "Re-run failed jobs". A new run would find nothing to release. When
  GitHub does not show the new release yet, the run says so: wait a minute
  and press it again.
- **An older run after a newer release**: leave it alone. It stops before it
  publishes or deploys anything.

A release never moves a tag and never changes a published release. No tag
has to be deleted, not even one of a pre-release: a number that is taken is
passed over. The draft of a run that never published, marked "Pre-release",
stays on the Releases page and can be deleted. Leave release-drafter's draft,
the one without that mark, alone.

## Deploying the web app by hand

"Deploy Web App" builds the tip of `main` and puts it on cad.hinagata.app,
for emergencies. The Flatpak repository and `release.json` come from the
last release, so installed Flatpaks still find their updates. The web app is
then newer than the desktop app until the next release. A repeated run
deploys only while its commit is still the tip of `main` and no release came
after it. When it failed and `main` moved on, start "Deploy Web App" again.
Leave a failed deploy of the last release alone afterwards, since repeating
it puts the web app of that release back.

## The Flatpak repository

The release holds it as `hinagata-X.Y.Z-flatpak-repository.tar`, and every
deploy unpacks that file into `/flatpak/`. GitHub Pages takes 1 GB, and a
release fails before anything is public when the site comes near that. A
release without the file is followed by a repository that starts anew,
which installed Flatpaks accept as well.

## When something happens to the signing key

- **The stick is lost, or you forgot the passphrase.** Releases go on, since
  GitHub has the key. To have a copy again, run
  `ci/flatpak-key.sh change FOLDER` with a new stick and merge the two
  public key files. Releases are then signed with the old and the new key,
  and installed apps follow by themselves. This works only once, and the old
  key stays valid: installed apps still accept what it signed. Do it only
  when nobody can have both the stick and the passphrase, otherwise the key
  leaked. When a change was started over with another stick, destroy the
  copy on the first one.
- **A secret on GitHub is gone.** Run the command again that made it, with
  the stick it wrote: `create` for `FLATPAK_SIGNING_KEY`, `change` for
  `FLATPAK_NEXT_SIGNING_KEY`. It puts the same key back. When the first key
  is lost everywhere, `create` with the stick of the new one takes that
  instead, after it asked. Everybody who has not updated since the change
  must then open the link again, as after a leak. When the first key turns
  up later, `create` with its stick repairs this.
- **A run says that a signing key is the wrong one.** Do what it says for
  the secret it names, and leave the other one alone. GitHub never shows a
  secret again, so one that is deleted without its stick is gone. After a change of the key a release checks both, since
  installed apps that missed the change find no update signed without the
  first one.
- **The key leaked**, for example the secret on GitHub was read. Whoever has
  it can sign a Flatpak that installed apps accept, but must also get it
  onto cad.hinagata.app. So first make sure that nobody else can use the
  GitHub account. Then:
  1. Delete `FLATPAK_SIGNING_KEY` and, when it is there,
     `FLATPAK_NEXT_SIGNING_KEY` under Settings, Environments, `release`.
  2. Delete the `.asc` files in `packaging/flatpak` in a checkout of `main` and
     `hinagata-flatpak-key.asc` and `hinagata-flatpak-new-key.asc` on the
     stick.
  3. Run `ci/flatpak-key.sh create FOLDER`, merge the public key and
     release.
  4. Tell people on the website and in the release notes. An installed
     Flatpak keeps working but finds no update any more, and
     `flatpak update` only says "Nothing to update" or "Nothing to do".
     They have to remove it and its source once and open the link again.
     Projects and settings stay:

     ```
     flatpak uninstall app.hinagata.Hinagata
     flatpak remote-delete hinagata
     ```

  When both the stick and the secret are lost, the steps are the same.

## Rehearsal

"Lint Release Workflow" runs on every pull request that changes these files.
`ci/release-rehearsal.sh` tries the scripts on a scratch repository and a
stand-in for GitHub, with failures at every step.
`ci/tests/test_release_web_test.py` starts pages whose app stops.
`ci/release-flatpak-test.sh` makes throwaway keys, installs a signed
Flatpak, updates it, also after a change of the key and a leak, and tries
wrong signatures and permissions. `ci/release-package-test.sh`
packs small programs. "Release Builds" packs, installs and starts the real
app on all three systems. A run with `dry-run` tries everything but the
publishing and the deploy.

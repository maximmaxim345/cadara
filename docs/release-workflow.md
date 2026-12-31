# The Release workflow

`.github/workflows/release.yml` turns one commit on `main` into a draft
release with the native packages, the web app, the license notices and
their checksums. The workflow never publishes: a person reads the draft and
publishes it with a click in GitHub's web interface.

## Before the run

1. Merge a pull request `chore: release X.Y.Z` that sets `version` under
   `[workspace.package]` in `Cargo.toml` to the new version and updates
   `Cargo.lock` (`cargo update --workspace`). Reviewing that pull request is
   where the version is confirmed. The minor rises when the saved format
   version or a module version rose since the last release, the patch only
   for releases with nothing but fixes. The workflow refuses a version below
   what release-drafter calls for. The first release has no earlier one to
   compare with, so it must be `FIRST_VERSION` of
   `.github/workflows/release-drafter.yml`, and its notes start at
   `FIRST_FROM` there.
2. Wait for "Build and Test", "Test macOS and Windows", "Lint Rust Source",
   "Lint Rust Documentation" and "Release Builds" to pass on the merge
   commit. Run a cancelled one again.

## The run

Start "Release" from `main` with the version, for example `0.2.0`. The
workflow:

1. Finds the commit on `main`'s first-parent line that raised the version to
   it (`ci/release-check.sh`), so commits merged after it change nothing,
   checks `Cargo.lock`, the last published release, the format and module
   versions and the five runs above. A failed lookup stops the run.
2. Writes the license notices once (`ci/release-notices.sh`), including
   the Rust crates of the desktop assistant helper.
3. Builds the app and `hinagata-mcp` on macOS arm64, Windows x64 and Linux
   x86_64 from that commit, packs both with the notices (`ci/release-package.sh`: a zipped
   ad hoc signed `Hinagata.app`, a zip and a tarball) and starts the packed app.
   The helper sits beside the executable, inside `Contents/MacOS` on macOS,
   where it is signed before the bundle. Windows checks both executables for
   runtime imports. See [setting up an assistant](specs/mcp.md).
   Builds the web app and packs it into a zip with the notices and no helper.
4. Tags the commit `vX.Y.Z`, writes the notes up to it with release-drafter
   and uploads everything with `SHA256SUMS` into a draft of its own, marked
   as a pre-release, which keeps release-drafter from rewriting it
   (`ci/release-github.sh`). It then downloads every asset and checks it.

The workflow files and the scripts of the check job come from `main` as
dispatched, the scripts of the later jobs from the release commit.

`dry-run` builds and checks everything and only prints what it would
change on GitHub.

The Windows app links the C and C++ runtime of MSVC in, the UCRT included
(`.cargo/config.toml`), so it needs no Visual C++ Redistributable and runs
on Windows 10 or later, x64. "Release Builds" fails when `hinagata.exe`
imports a DLL of that runtime (`VCRUNTIME*`, `MSVCP*`, `CONCRT*`,
`ucrtbase.dll`, `api-ms-win-crt-*`). Other API sets such as
`api-ms-win-core-synch-l1-2-0.dll` (`WaitOnAddress`, which Rust's standard
library uses) are contracts of Windows itself that the loader maps to its own
DLLs, so the check lets them pass. Starting the app on the runner proves
nothing about a PC without the runtime, since the runner has it installed:
the import check is what shows it.

## Runs that fail

Re-running a failed run, or a new run for the same version, is safe. It
never moves an existing tag and refuses a version that is already
published. It reuses its own draft of the version, keeps an asset whose
name and sha256 match, and replaces or deletes every other one.
`SHA256SUMS` is deleted before anything else changes and uploaded last,
and deleted again when the final check fails, so a draft without
`SHA256SUMS` is incomplete. Other drafts of the tag, release-drafter's or
a person's, stay as they are. A run writes the notes of its own draft again
and replaces any edit, so edit them after the last run.

To drop a version, delete its draft and its tag by hand, then merge a new
version bump. Before the first release, that pull request also raises
`FIRST_VERSION` in `.github/workflows/release-drafter.yml` to the new
version. After a release, the new version follows the same rule: when the
saved format or a module version rose since the last release, it raises
the minor again, so a dropped 0.3.0 is followed by 0.4.0.

## Publishing

Publishing is done by hand in GitHub's web interface, the workflow has no
input for it. Open the draft the run summary names, the one marked
"Pre-release" that holds the assets. Press Edit, untick "Set as a pre-release", tick "Set as
the latest release" and press "Publish release". Leave release-drafter's
draft of the same tag alone: once the release is published, release-drafter
moves it to the next version.

## Rehearsal

`ci/release-rehearsal.sh` rehearses the scripts on a scratch repository and
a stand-in for the GitHub API, and runs on every pull request that changes
them. `ci/release-package-test.sh` exercises the native layout on synthetic
archives, including the signed app bundle when run on macOS.

There is no rehearsal on GitHub before the first release. The first real
run is the rehearsal: it makes a draft that nobody sees until a person
publishes it, and that person goes through these checks first, with the
first version, `FIRST_VERSION` of `.github/workflows/release-drafter.yml`:

1. Merge the `chore: release X.Y.Z` bump. Pass: "Build and Test",
   "Test macOS and Windows", "Lint Rust Source", "Lint Rust Documentation"
   and "Release Builds" are green on the merge commit.
2. Run "Release" for the version with `dry-run`. Pass: green, the summary
   names the merge commit, the last step prints `dry run: gh api ...` lines,
   and no tag or release appears.
3. Merge any other pull request into `main` while step 4 runs.
4. Run "Release" for the version with `rehearse-failed-upload`. Pass: the
   release job fails with "Rehearsal: stopping after 1 uploads", tag
   `vX.Y.Z` points at the merge commit of step 1 and not at the newer tip,
   and one draft marked Pre-release holds exactly one asset and no
   `SHA256SUMS`.
5. Press "Re-run failed jobs". Pass: green, the same tag, the same draft
   (the summary's id equals the one step 4 logged as "Created the draft
   release N") with the 3 native packages, the web zip, the licenses zip
   and `SHA256SUMS`, and the log says "Kept" for the asset of step 4.
   Release-drafter's draft of `vX.Y.Z` is still there, not changed by the
   Release run.
6. Run "Release" for the version again. Pass: green, every package rebuilt
   and replaced (the builds differ byte for byte), `SHA256SUMS` deleted
   first and uploaded last, and still one draft of the workflow.
7. Download every asset. Pass: `shasum -a 256 -c SHA256SUMS` passes, and
   each package holds `licenses/` with `LICENSE`, `NOTICE.txt`,
   `OpenCASCADE/`, `fonts/` and `THIRD-PARTY-LICENSES.html`, plus `libcxx/`
   in the web and licenses zips.
8. Read the notes and edit them if needed, then publish the draft as above.
   Pass: the release is public, marked as the latest, with the tag of
   step 4.
9. Run "Release" for the version once more. Pass: the check job fails with
   "is not higher than the last release", and the tag and the release are
   unchanged.

When a check before step 8 fails, nothing is published, and the version is
dropped:

1. On the Releases page, open the workflow's draft of the version, the one
   marked "Pre-release", and delete it. Leave release-drafter's draft
   alone.
2. Delete the tag: `git push origin --delete refs/tags/vX.Y.Z`, and
   `git tag -d vX.Y.Z` in a checkout that fetched it.
3. Merge the fix, then a new version bump that also raises `FIRST_VERSION`,
   as described under "Runs that fail", and go through the checks again
   with the new version. A run for the same version would build the same
   commit again, so only a failure that a re-run cures, like a cancelled
   runner, is retried under the old version.

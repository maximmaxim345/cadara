# Prebuilt OpenCASCADE

CI builds OpenCASCADE (OCCT) from source on every cache miss, which took 22 minutes for wasm on
the last measured run. A release of the OCCT fork `maximmaxim345/cadara-occt` can hold OCCT
prebuilt for each CI target instead. CI uses an archive only when `ci/occt-prebuilt.sha256` pins its checksum,
and builds from source as before otherwise.

`cadara-prebuilt.yml` in this folder belongs in the fork, at
`.github/workflows/cadara-prebuilt.yml` on its default branch (`master`), since GitHub only
offers `workflow_dispatch` for workflows on the default branch. It cannot live in this
repository because it publishes releases of the fork.

## What an archive holds

`ci/occt-key.sh [TARGET]` prints an archive's name, which also keys the OCCT cache, for example
`occt-1a1955695d16-04b03289f496-x86_64-unknown-linux-gnu`. It is made of:

- the OCCT commit locked in `crates/occara/occt_commit_hash.lock`,
- the git tree of `Cargo.toml` and `src` in `crates/opencascade-sys`, so any change of the build
  script or its cmake options needs new archives, while files beside them (license texts) do not,
- the Rust target (`x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`,
  `aarch64-apple-darwin`, `wasm32-unknown-unknown`),
- for wasm the libc++ release `Makefile.toml` downloads.

Each archive holds `occt_lib`, `occt_include` and `cadara-occt.txt`, a manifest with the commit,
target, cmake profile and build configuration. The `opencascade-sys` build script uses the
folder named by `CADARA_OCCT_PREBUILT` only when that manifest matches its own build, else it
warns and builds from source. Without the variable a build behaves as it always did.

## Local builds

`cargo make setup` unpacks the pinned archives of the host and of wasm into
`~/.cache/cadara-occt`, which every checkout shares, and writes the path of the host archive
into `.cargo/occt-prebuilt`, which the build script reads when `CADARA_OCCT_PREBUILT` is not
set. The wasm tasks of `Makefile.toml` set the variable to the wasm archive. Run it again after `ci/occt-prebuilt.sha256` or
`crates/opencascade-sys` changes.

## Publishing archives

1. In the fork, enable Actions once (forks start with workflows disabled) and commit
   `cadara-prebuilt.yml` to `.github/workflows/` on `master`.
2. Run "CADara prebuilt OpenCASCADE" from the fork's Actions tab, or
   `gh workflow run cadara-prebuilt.yml --repo maximmaxim345/cadara-occt -f cadara_ref=<ref>`.
   `<ref>` is a pushed CADara branch, tag or commit that contains `ci/occt-prebuilt.sh`, with the
   same `crates/opencascade-sys` and lock file as the code CI should run. It builds on the
   runners CADara's CI uses.
3. The run creates the release `cadara-occt-<commit>-<tree>` targeting the OCCT commit and
   attaches the four archives and `SHA256SUMS`, which the run summary also shows. It fails when
   that release exists, so a pinned archive never changes. To rebuild, delete the release and replace its pins.
4. Append the lines of `SHA256SUMS` to `ci/occt-prebuilt.sha256` in CADara and commit.

Repeat after changing the lock file, `Cargo.toml` or `src` in `crates/opencascade-sys`, the
libc++ release, or when a runner image changes its compiler in a way the archives no longer link
with. Until then `ci/check-occt-prebuilt.sh`, the job "Check the prebuilt OpenCASCADE pins" of
Lint Rust Source, fails. Old
lines in `ci/occt-prebuilt.sha256` can go once no branch uses them.

//! Check the build script's pathspec from the same directory Cargo runs it in.
#[allow(dead_code)]
#[path = "../build/commit.rs"]
mod commit;

#[test]
fn the_build_tracks_sources_but_no_integration_tests() {
    // A source archive has only the version, with no files watched through Git.
    if commit::workspace_root().is_none() {
        return;
    }
    let files = commit::tracked_sources().unwrap();
    for source in [
        "Cargo.toml",
        "Cargo.lock",
        "crates/cadara/src/lib.rs",
        "crates/texts/build.rs",
    ] {
        assert!(files.lines().any(|file| file == source), "{source}");
    }
    assert!(!files.lines().any(|file| file.contains("/tests/")));
}

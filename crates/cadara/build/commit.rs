//! The commit a build is made of, apart from the rest of the build script since a test reads it too.

use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .ok()?;
    let stdout = String::from_utf8(output.stdout).ok()?;
    output.status.success().then(|| stdout.trim().to_owned())
}

// Use the same paths for Cargo's watches and Git's dirty mark. Integration
// tests and their fixtures are inputs to the test programs alone.
const SOURCES: &[&str] = &[
    ":/crates",
    ":(top,exclude,glob)crates/*/tests/**",
    ":/Cargo.toml",
    ":/Cargo.lock",
];

pub fn workspace_root() -> Option<String> {
    let top = git(&["rev-parse", "--show-toplevel"])?;
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if Path::new(&top).canonicalize().ok()? != workspace.canonicalize().ok()? {
        return None;
    }
    Some(top)
}

pub fn tracked_sources() -> Option<String> {
    git(&[&["ls-files", "--full-name", "--"][..], SOURCES].concat())
}

/// The short hash of `HEAD`, `-dirty` when tracked sources differ from it, and its commit date.
pub fn commit() -> Option<(String, String)> {
    let top = workspace_root()?;
    let mut watched: Vec<String> = ["HEAD", "logs/HEAD"]
        .into_iter()
        .map(str::to_owned)
        .chain(git(&["symbolic-ref", "-q", "HEAD"]))
        .filter_map(|name| git(&["rev-parse", "--git-path", &name]))
        .collect();
    let tracked = tracked_sources()?;
    watched.extend(tracked.lines().map(|file| format!("{top}/{file}")));
    for path in watched.iter().filter(|path| Path::new(path).exists()) {
        println!("cargo::rerun-if-changed={path}");
    }
    let hash = git(&["rev-parse", "--short=9", "HEAD"])?;
    let date = git(&["show", "-s", "--format=%cs", "HEAD"])?;
    let changes = git(&[
        &["status", "--porcelain", "--untracked-files=no", "--"][..],
        SOURCES,
    ]
    .concat())?;
    let mark = if changes.is_empty() { "" } else { "-dirty" };
    Some((format!("{hash}{mark}"), date))
}

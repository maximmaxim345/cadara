use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(debug_driver)");
    println!("cargo::rerun-if-changed=build.rs");
    let native = std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|arch| arch != "wasm32");
    let wanted = std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_some()
        || std::env::var_os("CARGO_FEATURE_DEBUG_DRIVER").is_some();
    if native && wanted {
        println!("cargo::rustc-cfg=debug_driver");
    }
    let version = std::env::var("CARGO_PKG_VERSION").expect("cargo sets the package version");
    let build_id = commit().map_or_else(
        || version.clone(),
        |(hash, date)| format!("{version} ({hash}, {date})"),
    );
    println!("cargo::rustc-env=CADARA_BUILD_ID={build_id}");
    #[cfg(windows)]
    describe_program();
}

/// Gives the Windows program its icon, and the name and version its properties show.
#[cfg(windows)]
fn describe_program() {
    const ICON: &str = "../../packaging/icon/hinagata.ico";
    println!("cargo::rerun-if-changed={ICON}");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .set("ProductName", "Hinagata")
            .set("FileDescription", "Hinagata")
            .compile_for("hinagata")
            .expect("the resource compiler of the Windows SDK runs");
    }
}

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
fn commit() -> Option<(String, String)> {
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

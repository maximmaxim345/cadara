//! Closing the window across an upgrade: an older project only looked at stays as it was, and
//! changes a blocked save could not store are kept as a copy.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// The shell with an empty Part saved in a new project, and the window of a build one module
/// version newer showing that Part.
fn older_project_in_a_newer_window() -> (ShellHarness, ShellHarness, std::path::PathBuf) {
    let mut older = ShellHarness::new();
    older.resize(1280.0, 800.0);
    older.msg("newproject:Personal");
    older.msg("newdoc");
    older.msg("save");
    let project = older.projects_dir().join("New project");
    std::env::set_var("CADARA_DEBUG_NEWER_VERSIONS", "1");
    let mut newer = older.another_window();
    std::env::remove_var("CADARA_DEBUG_NEWER_VERSIONS");
    newer.resize(1280.0, 800.0);
    newer.msg("openproject:0");
    newer.msg("opendoc:0");
    (older, newer, project)
}

/// The project folders in the projects folder of `shell` whose name starts with `prefix`.
fn folders(shell: &ShellHarness, prefix: &str) -> Vec<std::path::PathBuf> {
    let mut found: Vec<std::path::PathBuf> = std::fs::read_dir(shell.projects_dir())
        .expect("the projects folder lists")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix))
        })
        .collect();
    found.sort();
    found
}

fn log(project: &std::path::Path) -> Vec<u8> {
    std::fs::read(storage::layout::log_path(project)).expect("the project is saved")
}

#[test]
fn opening_an_older_project_and_closing_the_window_leaves_its_file() {
    let (older, mut newer, project) = older_project_in_a_newer_window();
    let saved = log(&project);
    // A section is user state like the camera, which waits for a real change while a copy is due.
    newer.workspace_msg("section");
    newer.workspace_msg("section:xy");
    newer.workspace_msg("section:ok");
    newer.close_window();
    assert_eq!(log(&project), saved, "the file stays at the older version");
    assert!(!project.join("backups").exists(), "no copy of it is due");
    assert_eq!(folders(&older, "New project"), [project]);
}

#[test]
fn closing_with_a_blocked_save_keeps_the_changes_as_a_copy() {
    let (older, mut newer, project) = older_project_in_a_newer_window();
    let saved = log(&project);
    std::fs::write(project.join("backups"), b"not a folder").expect("the folder is writable");
    newer.msg("docrename");
    newer.msg("docname:Bracket_kept");
    newer.msg("doccommit");
    newer.msg("save");
    assert_eq!(log(&project), saved, "the save is blocked");

    newer.close_window();
    assert_eq!(log(&project), saved);
    let copies = folders(&older, "New project (");
    assert_eq!(copies.len(), 1, "one copy beside it: {copies:?}");
    let body = project::format::decode(&log(&copies[0])).expect("a project log");
    assert!(String::from_utf8(body)
        .expect("JSON")
        .contains("Bracket kept"));
}

#[test]
fn closing_while_another_window_saves_slowly_keeps_no_copy() {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("save");
    let project = shell.projects_dir().join("New project");
    shell.msg("docrename");
    shell.msg("docname:Bracket");
    shell.msg("doccommit");
    let lock = std::fs::File::create(project.join("project.lock")).expect("the folder is ours");
    lock.lock().expect("no other window saves");
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(700));
        drop(lock);
    });
    shell.close_window();
    release.join().expect("the other window is done");
    let body = project::format::decode(&log(&project)).expect("a project log");
    assert!(String::from_utf8_lossy(&body).contains("Bracket"));
    assert_eq!(folders(&shell, "New project"), [project]);
}

/// Makes the folder at `path` read only until dropped, so every write into it fails.
#[cfg(unix)]
struct ReadOnly<'a>(&'a std::path::Path);

#[cfg(unix)]
impl<'a> ReadOnly<'a> {
    fn new(path: &'a std::path::Path) -> Self {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o555))
            .expect("the folder is ours");
        Self(path)
    }
}

#[cfg(unix)]
impl Drop for ReadOnly<'_> {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(self.0, std::fs::Permissions::from_mode(0o755));
    }
}

#[test]
#[cfg(unix)]
fn closing_a_read_only_project_after_only_looking_keeps_no_copy() {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("save");
    let project = shell.projects_dir().join("New project");
    let saved = log(&project);
    let _read_only = ReadOnly::new(&project);
    shell.workspace_msg("section");
    shell.workspace_msg("section:xy");
    shell.workspace_msg("section:ok");
    shell.close_window();
    assert_eq!(log(&project), saved);
    assert_eq!(
        folders(&shell, "New project"),
        std::slice::from_ref(&project),
        "a section alone is no change to keep"
    );

    shell.msg("docrename");
    shell.msg("docname:Bracket_kept");
    shell.msg("doccommit");
    shell.msg("save");
    let banner = shell
        .file_banner()
        .expect("the failed save shows")
        .to_owned();
    assert!(
        banner.contains("Closing CADara now keeps your changes as a copy"),
        "{banner}"
    );
    shell.close_window();
    let copies = folders(&shell, "New project (");
    assert_eq!(copies.len(), 1, "one copy beside it: {copies:?}");
    let body = project::format::decode(&log(&copies[0])).expect("a project log");
    assert!(String::from_utf8(body)
        .expect("JSON")
        .contains("Bracket kept"));
}

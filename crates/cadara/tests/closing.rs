//! Closing the window across an upgrade: an older project only looked at stays as it was, and
//! changes a blocked save could not store are kept as a copy.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use modeling_module::operation::{extrude::ExtrudeExtent, ModelingOperation};
use modeling_module::ModelingModule;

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
    let part = newer.tab_data().unwrap();
    newer.driver_msg("add:extrude");
    newer.driver_msg("value:55");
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
    // The copy was saved with the newer module versions.
    std::env::set_var("CADARA_DEBUG_NEWER_VERSIONS", "1");
    reopen_drafts(&mut newer, &copies[0], &[(part, 55.0)]);
    std::env::remove_var("CADARA_DEBUG_NEWER_VERSIONS");
    assert_eq!(newer.shown_document().as_deref(), Some("Bracket kept"));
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

#[test]
#[cfg(unix)]
fn a_kept_copy_is_named_for_the_local_time() {
    std::env::set_var("TZ", "<+14>-14");
    let (older, mut newer, project) = older_project_in_a_newer_window();
    std::fs::write(project.join("backups"), b"not a folder").expect("the folder is writable");
    newer.msg("docrename");
    newer.msg("docname:Bracket_kept");
    newer.msg("doccommit");
    newer.msg("save");
    let stamp = || {
        let (date, time) = storage::layout::utc_date_time(storage::layout::now_secs() + 14 * 3600);
        project.with_file_name(format!("New project ({date} {time})"))
    };
    let before = stamp();
    newer.close_window();
    let copies = folders(&older, "New project (");
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!([before, stamp()].contains(&copies[0]), "{copies:?}");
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
        banner.contains("If you close Hinagata now, it will try to save a copy"),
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

#[test]
#[cfg(unix)]
fn saving_counts_as_failing_until_a_save_works_also_under_another_error() {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("save");
    assert!(!shell.saving_fails());
    let project = shell.projects_dir().join("New project");
    let read_only = ReadOnly::new(&project);
    shell.msg("docrename");
    shell.msg("docname:Bracket_kept");
    shell.msg("doccommit");
    shell.msg("save");
    assert!(shell.saving_fails());
    // Its error takes the banner until the next retry of the save fails.
    shell.msg("renameproject:0");
    shell.msg("draft:.hidden");
    shell.msg("submitdraft");
    assert!(shell.saving_fails(), "another error saves nothing");

    drop(read_only);
    shell.msg("save");
    assert!(!shell.saving_fails());
}

/// The shell with a renamed Part in a new project whose folder and the folder above it take no
/// file until `run` returns.
#[cfg(unix)]
fn with_nowhere_to_save(run: impl FnOnce(&mut ShellHarness)) -> (ShellHarness, std::path::PathBuf) {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("save");
    let project = shell.projects_dir().join("New project");
    let root = shell.projects_dir().to_path_buf();
    shell.msg("docrename");
    shell.msg("docname:Bracket");
    shell.msg("doccommit");
    let read_only = [ReadOnly::new(&project), ReadOnly::new(&root)];
    run(&mut shell);
    drop(read_only);
    (shell, project)
}

#[test]
#[cfg(unix)]
fn the_first_close_with_nowhere_to_save_keeps_the_window_open() {
    let _ = with_nowhere_to_save(|shell| {
        shell.msg("save");
        assert!(shell.file_banner().is_some(), "the failed save shows");
        assert!(!shell.close_window(), "the changes are nowhere on disk");
        let banner = shell.file_banner().expect("the failure shows").to_owned();
        assert!(banner.contains("couldn't save a copy either"), "{banner}");
        assert!(shell.close_window(), "closing again closes anyway");
    });
}

#[test]
#[cfg(unix)]
fn a_failed_close_is_forgotten_once_a_save_lands() {
    let (mut shell, project) = with_nowhere_to_save(|shell| assert!(!shell.close_window()));
    shell.msg("save");
    assert_eq!(shell.file_banner(), None);
    let body = project::format::decode(&log(&project)).expect("a project log");
    assert!(String::from_utf8_lossy(&body).contains("Bracket"));

    shell.msg("docrename");
    shell.msg("docname:Later");
    shell.msg("doccommit");
    let root = shell.projects_dir().to_path_buf();
    let _read_only = [ReadOnly::new(&project), ReadOnly::new(&root)];
    assert!(!shell.close_window(), "this failure was not told of yet");
}

/// The shell with an empty Part saved in a new project and an Extrude dialog open in it, saved
/// with 44 mm, whose Depth then reads 55 mm.
#[cfg(unix)]
fn with_an_open_draft() -> (ShellHarness, std::path::PathBuf) {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.driver_msg("add:extrude");
    shell.driver_msg("value:44");
    shell.msg("save");
    let project = shell.projects_dir().join("New project");
    let saved = storage::recovery::read(&project, &modules::registry()).unwrap();
    assert_eq!(saved.len(), 1);
    let draft = modeling_module::saved_draft::deserialize(&saved[0].draft["draft"]).unwrap();
    assert_depth(&draft, 44.0);
    (shell, project)
}

fn assert_depth(draft: &modeling_module::session_data::Draft, depth: f64) {
    let ModelingOperation::Extrude(extrude) = &draft.item.operation else {
        panic!("expected an Extrude");
    };
    assert_eq!(extrude.extent, ExtrudeExtent::Blind { depth });
}

/// Open the saved project in a fresh shell and edit each restored Extrude on its own tab.
fn reopen_drafts(
    shell: &mut ShellHarness,
    path: &std::path::Path,
    drafts: &[(project::DataId, f64)],
) {
    shell.restart();
    shell.resize(1280.0, 800.0);
    let index = shell.project_index(path.file_name().unwrap().to_str().unwrap());
    shell.msg(&format!("openproject:{index}"));
    assert_eq!(shell.file_error(), None);
    shell.msg("opendoc:0");
    assert_eq!(shell.project_folder(), path);
    assert_eq!(shell.open_branch(), "Main");
    assert_eq!(shell.file_error(), None);
    for &(part, depth) in drafts {
        shell.open_data(part);
        assert_eq!(shell.tab_data(), Some(part));
        let check = |shell: &ShellHarness, depth| {
            let view = shell.view_on_screen();
            let session = view
                .open_data_by_id::<ModelingModule>(part)
                .unwrap()
                .session_data;
            assert_eq!(session.draft_notice, None);
            let draft = session.draft.as_ref().expect("the draft reopened");
            assert_depth(draft, depth);
        };
        check(shell, depth);
        shell.driver_msg("value:88");
        check(shell, 88.0);
    }
}

#[test]
#[cfg(unix)]
fn closing_a_read_only_project_with_only_a_draft_keeps_it_in_a_copy() {
    let (mut shell, project) = with_an_open_draft();
    let first = shell.tab_data().unwrap();
    shell.msg("newdoc");
    let second = shell.tab_data().unwrap();
    shell.driver_msg("add:extrude");
    shell.driver_msg("value:22");
    shell.open_data(first);
    shell.msg("save");
    let saved = log(&project);
    let read_only = ReadOnly::new(&project);
    shell.driver_msg("value:55");
    shell.msg("save");
    let banner = shell.file_banner().expect("the failed save shows");
    assert!(
        banner.contains("If you close Hinagata now, it will try to save a copy"),
        "{banner}"
    );
    assert!(shell.close_window(), "the draft is in a copy");
    drop(read_only);
    let copies = folders(&shell, "New project (");
    assert_eq!(copies.len(), 1, "one copy beside it: {copies:?}");
    reopen_drafts(&mut shell, &copies[0], &[(first, 55.0), (second, 22.0)]);
    assert_eq!(log(&project), saved);
    reopen_drafts(&mut shell, &project, &[(first, 44.0), (second, 22.0)]);
}

#[test]
#[cfg(unix)]
fn closing_after_another_app_took_the_project_away_keeps_its_open_draft() {
    for changed in [true, false] {
        let (mut shell, project) = with_an_open_draft();
        let part = shell.tab_data().unwrap();
        let moved = project.with_file_name("Moved");
        std::fs::rename(&project, &moved).expect("the folder is ours");
        if changed {
            shell.driver_msg("value:55");
        }
        shell.msg("save");
        let banner = shell.file_banner().expect("the failed save shows");
        assert!(
            banner.contains("When you close Hinagata, it will try to save them as a new project"),
            "{banner}"
        );
        assert!(shell.close_window(), "the draft is in a copy");
        let copies = folders(&shell, "New project (");
        assert_eq!(copies.len(), 1, "one copy: {copies:?}");
        let depth = if changed { 55.0 } else { 44.0 };
        reopen_drafts(&mut shell, &copies[0], &[(part, depth)]);
        reopen_drafts(&mut shell, &moved, &[(part, 44.0)]);
    }
}

#[test]
#[cfg(unix)]
fn the_first_close_with_nowhere_to_keep_a_draft_says_so() {
    let (mut shell, project) = with_an_open_draft();
    let root = shell.projects_dir().to_path_buf();
    let _read_only = [ReadOnly::new(&project), ReadOnly::new(&root)];
    shell.driver_msg("value:55");
    assert!(!shell.close_window(), "the draft is nowhere on disk");
    let banner = shell.file_banner().expect("the failure shows");
    assert!(banner.contains("couldn't save a copy either"), "{banner}");
    assert!(shell.close_window(), "closing again closes anyway");
}

#[test]
#[cfg(unix)]
fn a_draft_the_recovery_file_holds_or_that_was_cancelled_leaves_no_copy() {
    for cancelled in [true, false] {
        let (mut shell, project) = with_an_open_draft();
        let _read_only = ReadOnly::new(&project);
        if cancelled {
            shell.driver_msg("value:55");
            shell.msg("save");
            shell.driver_msg("cancel");
        }
        while !shell.close_window() {
            let banner = shell.file_banner().expect("the failure shows");
            assert!(!banner.contains("keep"), "{banner}");
        }
        assert_eq!(
            folders(&shell, "New project"),
            std::slice::from_ref(&project)
        );
    }
}

/// The older window with a change of its own and a log in the project folder that a newer window
/// saved, which the older one can not join.
#[cfg(unix)]
fn change_beside_a_newer_log() -> (ShellHarness, std::path::PathBuf) {
    let (mut older, mut newer, project) = older_project_in_a_newer_window();
    for (window, name) in [(&mut newer, "Newer"), (&mut older, "Older")] {
        window.msg("docrename");
        window.msg(&format!("docname:Bracket_{name}"));
        window.msg("doccommit");
        if name == "Newer" {
            window.msg("save");
        }
    }
    // The folder belongs to both windows and goes with the first one dropped.
    std::mem::forget(newer);
    (older, project)
}

#[cfg(unix)]
fn assert_kept_as_copy(shell: &ShellHarness, name: &str) {
    let copies = folders(shell, "New project (");
    assert_eq!(copies.len(), 1, "one copy beside it: {copies:?}");
    let body = project::format::decode(&log(&copies[0])).expect("a project log");
    assert!(String::from_utf8_lossy(&body).contains(name));
}

#[test]
#[cfg(unix)]
fn closing_tries_again_to_keep_a_copy_of_changes_that_can_not_be_joined() {
    let (mut older, project) = change_beside_a_newer_log();
    let saved = log(&project);
    let root = older.projects_dir().to_path_buf();
    let read_only = ReadOnly::new(&root);
    older.msg("save");
    let banner = older.file_banner().expect("the failed copy shows");
    assert!(banner.contains("as a copy failed"), "{banner}");
    assert!(!older.close_window(), "the changes are nowhere on disk");
    drop(read_only);
    assert!(older.close_window());
    assert_eq!(log(&project), saved);
    assert_kept_as_copy(&older, "Bracket Older");
}

#[test]
#[cfg(unix)]
fn changes_that_can_not_be_joined_are_kept_as_a_copy_once_there_is_room() {
    let (mut older, _) = change_beside_a_newer_log();
    let root = older.projects_dir().to_path_buf();
    let read_only = ReadOnly::new(&root);
    older.msg("closetab:1");
    older.msg("nav:0");
    assert_eq!(folders(&older, "New project (").len(), 0);
    drop(read_only);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while folders(&older, "New project (").is_empty() {
        assert!(std::time::Instant::now() < until, "autosave tries again");
        std::thread::sleep(std::time::Duration::from_millis(20));
        older.resize(1280.0, 800.0);
    }
    assert_kept_as_copy(&older, "Bracket Older");
}

#[test]
#[cfg(unix)]
fn the_copy_of_a_project_that_could_not_be_saved_lists_first() {
    let (mut shell, project) = with_an_open_draft();
    let read_only = ReadOnly::new(&project);
    shell.driver_msg("value:55");
    assert!(shell.close_window());
    drop(read_only);
    let mut next = shell.another_window();
    next.resize(1280.0, 800.0);
    let texts = next.texts();
    let at = |name: &dyn Fn(&str) -> bool| texts.iter().position(|text| name(text));
    let copy = at(&|text| text.starts_with("New project ("));
    let project = at(&|text| text == "New project");
    assert!(copy.is_some() && copy < project, "{texts:?}");
}

/// Whether the banner asks to reload the page, which also says that the projects are saved.
fn asks_for_reload(shell: &ShellHarness) -> bool {
    shell
        .file_banner()
        .is_some_and(|text| text.contains("Your projects are saved. Reload the page"))
}

#[test]
#[cfg(unix)]
fn a_failed_save_takes_the_request_to_reload_back_until_saves_work_again() {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("save");
    shell.refuse_worker();
    assert!(asks_for_reload(&shell), "{:?}", shell.file_banner());

    let project = shell.projects_dir().join("New project");
    let read_only = ReadOnly::new(&project);
    shell.msg("docrename");
    shell.msg("docname:Bracket_kept");
    shell.msg("doccommit");
    shell.msg("save");
    assert!(shell.saving_fails());
    assert!(!asks_for_reload(&shell));
    shell.close_banner();
    shell.poll();
    assert_eq!(shell.file_banner(), None, "behind the closed error");
    shell.msg("save");
    shell.poll();
    assert!(!asks_for_reload(&shell), "after the next try");

    drop(read_only);
    shell.msg("save");
    shell.poll();
    assert!(!shell.saving_fails());
    assert!(asks_for_reload(&shell), "{:?}", shell.file_banner());
    shell.close_banner();
    shell.refuse_worker();
    assert_eq!(shell.file_banner(), None, "once closed it stays away");
}

#[test]
fn the_request_to_reload_waits_until_an_edit_is_saved() {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("save");
    shell.msg("docrename");
    shell.msg("docname:Bracket_kept");
    shell.msg("doccommit");
    shell.refuse_worker();
    assert_eq!(shell.file_banner(), None);
    shell.msg("save");
    shell.poll();
    assert!(asks_for_reload(&shell), "{:?}", shell.file_banner());
}

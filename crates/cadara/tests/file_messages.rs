//! When the messages of the file banner end on their own.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

const JOINED: &str =
    "This project was also saved from another window. Its changes and yours are both kept.";

/// The shell with a project of its own and a Part in it on screen, saved.
fn shell_with_a_part() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("save");
    shell
}

fn rename_document(shell: &mut ShellHarness, name: &str) {
    shell.msg("docrename");
    shell.msg(&format!("docname:{name}"));
    shell.msg("doccommit");
}

/// The shell showing that the name of its second document is taken by the first.
fn shell_with_a_failed_rename() -> ShellHarness {
    let mut shell = shell_with_a_part();
    shell.msg("newdoc");
    rename_document(&mut shell, "Untitled_1");
    let banner = shell.file_banner().expect("the taken name is refused");
    assert!(banner.starts_with("Renaming failed."), "{banner}");
    shell
}

#[test]
fn a_failed_file_action_shows_until_another_page_does() {
    let mut shell = shell_with_a_failed_rename();
    shell.msg("save");
    assert!(shell.file_banner().is_some(), "it stays on its page");
    shell.msg("tab:1");
    assert_eq!(shell.file_banner(), None);
    shell.msg("tab:2");
    assert_eq!(shell.file_banner(), None, "it does not come back");

    let mut shell = shell_with_a_failed_rename();
    shell.msg("home");
    assert_eq!(shell.file_banner(), None);
}

#[test]
fn a_failed_file_action_shows_until_a_later_one_works() {
    let mut shell = shell_with_a_failed_rename();
    rename_document(&mut shell, "Bracket");
    assert_eq!(shell.file_banner(), None);
}

/// A second window on the Projects page, which joined the edit of the first on its way there.
///
/// The first window comes along, since the projects folder goes with it.
fn window_that_joined_on_its_way_home() -> (ShellHarness, ShellHarness) {
    let mut first = shell_with_a_part();
    let mut second = first.another_window();
    second.resize(1280.0, 800.0);
    second.msg("openproject:0");
    second.msg("opendoc:0");
    rename_document(&mut first, "Bracket_first");
    first.msg("save");
    rename_document(&mut second, "Bracket_second");
    second.msg("closetab:1");
    second.msg("nav:0");
    assert_eq!(
        second.file_banner(),
        Some(JOINED),
        "a notice of the way to a page shows on that page"
    );
    (second, first)
}

#[test]
fn the_notice_of_a_joined_save_ends_with_its_page() {
    let (mut shell, _first) = window_that_joined_on_its_way_home();
    shell.msg("openproject:0");
    assert_eq!(shell.file_banner(), None);
}

/// Deletes the project `New project` and those listed before it, with a Trash of the test's own.
#[cfg(target_os = "linux")]
fn delete_the_project(shell: &mut ShellHarness) {
    let trash = shell.projects_dir().with_extension("trash");
    std::env::set_var("XDG_DATA_HOME", &trash);
    let project = shell.projects_dir().join("New project");
    while project.exists() {
        let banner = shell.file_banner().map(str::to_owned);
        shell.msg("delproject:0");
        shell.msg("confirmdelproject");
        if project.exists() {
            assert_eq!(shell.file_banner().map(str::to_owned), banner);
        }
    }
    let _ = std::fs::remove_dir_all(trash);
}

#[test]
#[cfg(target_os = "linux")]
fn the_notice_of_a_joined_save_ends_with_its_project() {
    let (mut shell, _first) = window_that_joined_on_its_way_home();
    delete_the_project(&mut shell);
    assert_eq!(shell.file_banner(), None);
}

#[test]
fn a_message_of_changes_kept_as_a_copy_stays_until_closed() {
    let mut first = shell_with_a_part();
    std::env::set_var("CADARA_DEBUG_NEWER_VERSIONS", "1");
    let mut newer = first.another_window();
    std::env::remove_var("CADARA_DEBUG_NEWER_VERSIONS");
    newer.resize(1280.0, 800.0);
    newer.msg("openproject:0");
    newer.msg("opendoc:0");
    rename_document(&mut newer, "Bracket_newer");
    newer.msg("save");

    rename_document(&mut first, "Bracket_older");
    first.msg("save");
    let kept = first.file_banner().expect("the copy is told of").to_owned();
    assert!(kept.contains("your changes are kept as"), "{kept}");
    first.msg("home");
    assert_eq!(first.file_banner(), Some(kept.as_str()));
    let shown = (0..2).map(|project| {
        first.msg(&format!("openproject:{project}"));
        let shown = first.file_banner().expect("a message shows").to_owned();
        first.msg("home");
        first.msg("nav:0");
        shown
    });
    let shown: Vec<String> = shown.collect();
    assert!(
        shown
            .iter()
            .any(|shown| shown.starts_with("Couldn't open the project.")),
        "the original does not open here: {shown:?}"
    );
    first.msg("newproject:Personal");
    assert_eq!(first.file_banner(), Some(kept.as_str()), "it comes back");
    first.dismiss_file_banner();
    assert_eq!(first.file_banner(), None);
}

/// Refuses every write of the log of `project` until the lock is dropped, as another window that
/// keeps saving does.
fn block_saves(project: &std::path::Path) -> std::fs::File {
    let lock = storage::layout::log_path(project).with_extension("lock");
    let lock = std::fs::File::create(lock).expect("the project folder is writable");
    lock.lock().expect("no write runs");
    lock
}

/// The shell with a renamed Part whose save failed, as every later one does while the lock lives.
fn shell_with_a_failed_save() -> (ShellHarness, std::fs::File) {
    let mut shell = shell_with_a_part();
    let blocked = block_saves(&shell.projects_dir().join("New project"));
    rename_document(&mut shell, "Bracket");
    shell.msg("save");
    let banner = shell.file_banner().expect("the failed save shows");
    assert!(banner.starts_with("Autosave failed"), "{banner}");
    (shell, blocked)
}

#[test]
fn a_failed_save_shows_on_every_page_until_it_works() {
    let (mut shell, blocked) = shell_with_a_failed_save();
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    let other = storage::layout::log_path(&shell.projects_dir().join("New project (2)"));
    let created = std::fs::read(&other).expect("the other project is stored");
    let start = std::time::Instant::now();
    let mut saved = false;
    // Autosave stores the other project meanwhile, which solves nothing for the first.
    while start.elapsed() < std::time::Duration::from_secs(20) && !saved {
        shell.msg("tab:2");
        assert!(shell.file_banner().is_some(), "the failed save still shows");
        saved = std::fs::read(&other).expect("stored") != created;
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(saved, "autosave stored the other project");

    drop(blocked);
    shell.msg("save");
    assert_eq!(shell.file_banner(), None, "the save went through");
}

#[test]
#[cfg(target_os = "linux")]
fn a_failed_save_ends_with_its_project() {
    let (mut shell, _blocked) = shell_with_a_failed_save();
    shell.msg("home");
    assert!(shell.file_banner().is_some());
    delete_the_project(&mut shell);
    assert_eq!(shell.file_banner(), None, "nothing is left to save");
}

#[test]
fn a_project_deleted_elsewhere_says_so_and_where_the_changes_go() {
    let mut shell = shell_with_a_part();
    let project = shell.projects_dir().join("New project");
    let aside = shell.projects_dir().join("moved");
    std::fs::rename(&project, &aside).expect("the project moves away");
    shell.workspace_msg("section");
    shell.workspace_msg("section:xy");
    shell.workspace_msg("section:ok");
    shell.msg("save");
    assert_eq!(
        shell.file_banner(),
        Some("\u{201c}New project\u{201d} was deleted or moved in another window or app."),
        "a section alone is no change to keep"
    );

    rename_document(&mut shell, "Bracket_kept");
    shell.msg("save");
    let banner = shell.file_banner().expect("it still shows").to_owned();
    assert!(
        banner.ends_with("When you close Hinagata, it will try to save them as a new project named \u{201c}New project\u{201d} followed by the date and time."),
        "{banner}"
    );
    assert!(!banner.contains("os error"), "{banner}");
    shell.msg("home");
    assert_eq!(shell.file_banner(), Some(banner.as_str()));

    std::fs::rename(&aside, &project).expect("the project comes back");
    shell.msg("save");
    assert_eq!(shell.file_banner(), None, "the changes are saved");

    std::fs::remove_dir_all(&project).expect("the project goes");
    shell.msg("tab:1");
    rename_document(&mut shell, "Bracket_again");
    assert!(shell.close_window());
    let copies = std::fs::read_dir(shell.projects_dir())
        .expect("the projects folder lists")
        .filter(|entry| {
            let name = entry.as_ref().expect("an entry").file_name();
            name.to_string_lossy().starts_with("New project (")
        })
        .count();
    assert_eq!(
        copies, 1,
        "the changes are kept under the name the banner gave"
    );
}

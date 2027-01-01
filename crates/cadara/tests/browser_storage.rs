//! What the user hears where the browser may delete the projects or lost the connection to them,
//! and the export of all projects.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::collections::BTreeMap;
use storage::files::Unarchived;

const MAY_GO: &str = "This browser may delete your projects when space runs low or when you don't visit for a while. Export them to keep a backup.";
const LOST: &str = "This tab lost its connection to the browser's storage, so your latest changes aren't saved. Export your projects first, then reload this tab.";
const EXPORT: &str = "Export all projects";
const WEEK: u64 = 7 * 24 * 60 * 60;

/// A window of this size on the first page of a projects folder with the project `Pair`, in a
/// browser that may delete it.
fn shell(width: f32, height: f32) -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(width, height);
    shell.msg("browserstorage:maygo");
    shell
}

fn restart(shell: &mut ShellHarness) {
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("browserstorage:maygo");
}

/// Has the user have answered the note `ago` seconds before now.
fn answered(shell: &ShellHarness, ago: u64) {
    let then = storage::layout::now_secs() - ago;
    workspace_kit::ui::library::change_state(shell.projects_dir(), |state| {
        state.backup_answered = Some(then);
    })
    .expect("the projects folder is writable");
}

#[test]
fn the_note_shows_only_where_the_browser_may_delete_projects() {
    let mut fresh = ShellHarness::new();
    fresh.resize(1440.0, 900.0);
    fresh.msg("browserstorage:maygo");
    assert!(fresh.shows_text("Examples"));
    assert!(!fresh.shows_text(MAY_GO), "the user has nothing to lose");
    fresh.msg("newproject:Personal");
    restart(&mut fresh);
    assert!(fresh.shows_text(MAY_GO));

    for (width, height) in [(1440.0, 900.0), (390.0, 844.0)] {
        let shell = shell(width, height);
        assert!(shell.shows_text(MAY_GO) && shell.shows_text(EXPORT));
    }
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut safe = ShellHarness::with_projects(&projects);
    safe.resize(1440.0, 900.0);
    assert!(!safe.shows_text(MAY_GO));
}

#[test]
fn a_dismissed_note_comes_back_only_for_newer_work_and_after_a_week() {
    let mut shell = shell(1440.0, 900.0);
    shell.msg("dismissbackupnote");
    assert!(!shell.shows_text(MAY_GO));
    restart(&mut shell);
    assert!(!shell.shows_text(MAY_GO), "it was dismissed just now");

    answered(&shell, WEEK + 60);
    restart(&mut shell);
    assert!(shell.shows_text(MAY_GO), "the project was written since");

    let log = storage::layout::log_path(&shell.projects_dir().join("Pair"));
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * WEEK);
    let file = std::fs::File::options().write(true).open(&log).unwrap();
    file.set_modified(long_ago).unwrap();
    restart(&mut shell);
    assert!(!shell.shows_text(MAY_GO), "nothing is new");
}

#[test]
fn a_lost_connection_says_to_export_and_then_reload_on_every_page() {
    let mut shell = shell(1440.0, 900.0);
    shell.msg("browserstorage:lost");
    assert_eq!(shell.file_error(), Some(LOST));
    assert!(shell.shows_text(EXPORT));
    assert!(!shell.shows_text(MAY_GO), "one message is enough");

    shell.click_text("Pair");
    shell.msg("opendoc:0");
    shell.settle();
    assert_eq!(shell.file_error(), Some(LOST));
    assert!(shell.shows_text(EXPORT));

    shell.msg("browserstorage:back");
    assert_eq!(shell.file_error(), None);
    assert!(!shell.shows_text(EXPORT));
}

/// The `.hinagata` archives of an export of all projects by their path in it.
fn exported(shell: &mut ShellHarness) -> BTreeMap<String, Unarchived> {
    let file = shell.projects_dir().join(".library").join("all.zip");
    shell.msg(&format!("exportall:{}", file.display()));
    let zip = std::fs::File::open(&file).expect("the export is written");
    let mut zip = zip::ZipArchive::new(zip).unwrap();
    let paths: Vec<String> = (zip.file_names())
        .map(|name| name.unwrap().into_owned())
        .collect();
    let read = paths.into_iter().map(|path| {
        let mut archive = Vec::new();
        std::io::Read::read_to_end(&mut zip.by_name(&path).unwrap(), &mut archive).unwrap();
        (path, storage::files::unarchive_project(&archive).unwrap())
    });
    read.collect()
}

#[test]
fn all_projects_export_into_one_file_whose_archives_import() {
    let mut shell = shell(1440.0, 900.0);
    shell.msg("newproject:Prints");
    // One that can't be opened is worth keeping too.
    let broken = shell.projects_dir().join("Personal").join("Broken");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(storage::layout::log_path(&broken), b"not a project").unwrap();
    restart(&mut shell);

    let all = exported(&mut shell);

    let mut names = Vec::new();
    for (path, archive) in &all {
        let name = path.rsplit('/').next().unwrap();
        let broken = archive.project_file == b"not a project";
        assert_eq!(broken, name == "Broken.hinagata", "{path}");
        names.push(name);
    }
    names.sort_unstable();
    assert_eq!(
        names,
        ["Broken.hinagata", "New project.hinagata", "Pair.hinagata"]
    );
    assert_eq!(
        shell.file_error(),
        Some("1 project can't be opened here and was exported without its attached files.")
    );
    shell.msg("nav:0");
    assert!(!shell.shows_text(MAY_GO), "there is a backup now");
}

/// The tab that lost the storage may hold the last copy of everything.
#[test]
fn a_project_that_fails_to_save_takes_nothing_from_the_export_of_all() {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    let reg = modules::registry();
    let root = shell.projects_dir().to_path_buf();
    let mut pictured = project::Project::new();
    let mut changes = project::ChangeBuilder::from(&pictured);
    let picture = changes.add_attachment(b"a picture".to_vec());
    pictured.apply_changes(changes, &reg).unwrap();
    storage::files::create_project_folder(&root.join("Pictured"), &pictured, &reg).unwrap();
    storage::layout::store_attachment(&root, picture, b"a picture").unwrap();
    restart(&mut shell);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    let folder = shell.project_folder().to_path_buf();
    let lock = storage::layout::log_path(&folder).with_extension("lock");
    let lock = std::fs::File::create(lock).unwrap();
    lock.lock().expect("no write runs");
    for msg in ["docrename", "docname:Bracket", "doccommit"] {
        shell.msg(msg);
    }

    let all = exported(&mut shell);

    let archive = |name: &str| {
        let mut named = all.iter().filter(|(path, _)| path.ends_with(name));
        named.next().expect("every project is exported").1
    };
    let files = &archive("Pictured.hinagata").attachments;
    assert_eq!(files, &[(picture, b"a picture".to_vec())]);
    let edited = &archive("New project.hinagata").project_file;
    let edited = storage::files::deserialize_project(edited, &reg).unwrap();
    let view = edited.create_view(&reg).unwrap();
    let names: Vec<_> = (view.documents())
        .map(|document| document.name().into_owned())
        .collect();
    assert_eq!(names, ["Bracket"], "with what could not be saved");
}

#[test]
fn an_export_of_all_projects_says_when_a_sketch_is_not_finished() {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    exported(&mut shell);
    assert_eq!(shell.file_error(), None);
    shell.driver_msg("add:sketch");
    shell.driver_msg("plane:xy");
    assert!(shell.has_draft());
    for open in [true, false] {
        if !open {
            shell.quit();
            restart(&mut shell);
        }
        exported(&mut shell);
        let unfinished = "Steps and sketches you haven't finished are not in the export. Finish them and export again.";
        assert_eq!(shell.file_error(), Some(unfinished), "open: {open}");
    }
}

#[test]
fn an_answer_in_another_window_counts_here_and_one_from_a_wrong_clock_does_not() {
    let mut shell = shell(1440.0, 900.0);
    answered(&shell, 0);
    shell.msg("newproject:Personal");
    shell.msg("home");
    shell.msg("nav:0");
    assert!(!shell.shows_text(MAY_GO));

    workspace_kit::ui::library::change_state(shell.projects_dir(), |state| {
        state.backup_answered = Some(storage::layout::now_secs() + 50 * WEEK);
    })
    .expect("the projects folder is writable");
    restart(&mut shell);
    assert!(shell.shows_text(MAY_GO));
    shell.msg("dismissbackupnote");
    assert!(!shell.shows_text(MAY_GO));
}

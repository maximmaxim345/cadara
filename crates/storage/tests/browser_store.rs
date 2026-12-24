//! Two tabs of one browser writing one project across an upgrade keep both their edits and the
//! old log once, and both their open drafts, in a real `IndexedDB`.
#![cfg(target_arch = "wasm32")]

use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, ModuleId, ModuleRegistry, Project};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use storage::files::{create_project_folder, Autosave};
use storage::fs::{self, OtherTab};
use storage::layout::{
    backups_dir, card_cache_path, card_key_path, library_dir, log_path, projects_root,
    recovery_path,
};
use storage::recovery::{self, KeptDraft, OpenDraft};
use uuid::Uuid;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn registry(newer: bool) -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    if newer {
        reg.pretend_newer_version(ModuleId::from_module::<ModelingModule>());
    }
    reg
}

fn no_drafts(
    _: &project::ProjectView,
    _: project::BranchId,
) -> Result<Vec<OpenDraft>, serde_json::Error> {
    Ok(Vec::new())
}

async fn pause() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        web_sys::window()
            .expect("tests run in a page")
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 10)
            .expect("a timer starts");
    });
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .expect("a timer resolves");
}

/// Waits for every write of the current tab to land.
async fn stored() {
    for _ in 0..500 {
        if let Some(Err(e)) = fs::store().poll_writes() {
            panic!("a write failed: {e}");
        }
        if !fs::store().busy() {
            return;
        }
        pause().await;
    }
    panic!("writes still in flight after 5 s");
}

/// Waits for the current tab to learn that another one replaced what it wrote over.
async fn changed() -> Vec<fs::Changed> {
    for _ in 0..500 {
        let changed = fs::store().take_changed();
        if !changed.is_empty() {
            return changed;
        }
        pause().await;
    }
    panic!("no replaced file reported after 5 s");
}

/// A tab with the project open.
struct Writer {
    project: Project,
    reg: ModuleRegistry,
    autosave: Autosave,
    data: DataId,
}

impl Writer {
    fn open(path: &Path, data: DataId, reg: ModuleRegistry) -> Self {
        let stored = fs::store().read(&log_path(path)).unwrap();
        let loaded = Project::load(&stored, &reg).unwrap();
        let autosave = Autosave::opened(
            path.to_path_buf(),
            &loaded.project,
            no_drafts,
            &stored,
            loaded.upgraded,
        );
        Self {
            project: loaded.project,
            reg,
            autosave,
            data,
        }
    }

    fn add_sketch(&mut self, name: &str) {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        data.apply_persistent(
            ModelingTransaction::Create(Create {
                id: Uuid::new_v4(),
                before: None,
                name: name.into(),
                operation: ModelingOperation::Sketch(Sketch::default()),
                part_number: None,
                folder: None,
            }),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
        let view = Arc::new(self.project.create_view(&self.reg).unwrap());
        self.autosave
            .flush(&self.project, &view, &self.reg)
            .unwrap();
    }

    /// Writes what is due.
    fn save(&mut self) {
        let view = Arc::new(self.project.create_view(&self.reg).unwrap());
        self.autosave
            .flush(&self.project, &view, &self.reg)
            .unwrap();
    }

    /// What the app does last as the page goes away.
    fn leave(&mut self) {
        self.autosave.leave(&self.project, &self.reg).unwrap();
    }

    fn join_aside(&mut self) {
        let path = self.autosave.path().to_path_buf();
        let known = self.autosave.known_aside();
        let joined = storage::files::join_aside(&path, &mut self.project, &self.reg, &known);
        assert!(joined.grew);
        self.autosave.note_aside(joined);
    }

    fn take_in(&mut self, changed: &[fs::Changed]) -> Result<(), project::FromBytesError> {
        for changed in changed {
            let loaded = Project::load(&changed.stored, &self.reg)?;
            self.project
                .merge_remote(&loaded.project, &self.reg)
                .unwrap();
            self.autosave.rebase(&changed.stored, loaded.upgraded);
        }
        let view = Arc::new(self.project.create_view(&self.reg).unwrap());
        self.autosave
            .flush(&self.project, &view, &self.reg)
            .unwrap();
        Ok(())
    }
}

fn steps(bytes: &[u8], data: DataId) -> Vec<String> {
    let reg = registry(true);
    let project = Project::from_bytes(bytes, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let mut names: Vec<String> = view
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .persistent
        .steps()
        .iter()
        .map(|step| step.name.clone())
        .collect();
    names.sort();
    names
}

/// What storage holds at the project folder `path`, read by a tab that loads it afresh.
async fn in_storage(path: &Path) -> Vec<u8> {
    let mut reader = OtherTab::new();
    fs::swap_tab(&mut reader);
    fs::store().load().await;
    let stored = fs::store().read(&log_path(path)).unwrap();
    fs::swap_tab(&mut reader);
    stored
}

fn sorted(names: &[String]) -> Vec<String> {
    let mut names = names.to_vec();
    names.sort();
    names
}

/// A stored project with one part, and the part's data.
async fn new_project(name: &str) -> (PathBuf, DataId) {
    let path = PathBuf::from(format!("/Personal/{name} {}", Uuid::new_v4()));
    let reg = registry(false);
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = view
        .create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &reg).unwrap();
    create_project_folder(&path, &project, &reg).unwrap();
    stored().await;
    (path, data)
}

fn backups(path: &Path) -> Vec<PathBuf> {
    fs::store()
        .list(&backups_dir(path))
        .map(|entries| entries.into_iter().map(|entry| entry.path).collect())
        .unwrap_or_default()
}

#[wasm_bindgen_test]
async fn two_tabs_across_an_upgrade_both_keep_their_edits_and_the_old_log_once() {
    wasm_libc::init();
    fs::store().load().await;
    let path = PathBuf::from(format!("/Personal/Upgrade {}", Uuid::new_v4()));
    let old = registry(false);
    let mut project = Project::new();
    let view = project.create_view(&old).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = view
        .create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &old).unwrap();
    create_project_folder(&path, &project, &old).unwrap();
    stored().await;
    let saved = fs::store().read(&log_path(&path)).unwrap();

    // The second tab loads storage on its own, as another page does.
    let mut other = OtherTab::new();
    fs::swap_tab(&mut other);
    fs::store().load().await;
    let mut newer = Writer::open(&path, data, registry(true));
    fs::swap_tab(&mut other);
    let mut older = Writer::open(&path, data, registry(false));

    older.add_sketch("Older");
    stored().await;
    let written_by_older = fs::store().read(&log_path(&path)).unwrap();

    fs::swap_tab(&mut other);
    newer.add_sketch("Newer");
    let replaced = changed().await;
    assert_eq!(replaced.len(), 1);
    assert_eq!(replaced[0].stored, written_by_older);
    assert!(backups(&path).is_empty(), "a refused write keeps no copy");
    newer.add_sketch("Newer again");
    stored().await;
    assert_eq!(
        in_storage(&path).await,
        written_by_older,
        "a tab writes again only over what the other tab stored"
    );
    assert!(
        newer.autosave.held(),
        "its writes are held, not reported as stored"
    );
    newer.take_in(&replaced).unwrap();
    stored().await;
    assert!(!newer.autosave.held());
    let upgraded = fs::store().read(&log_path(&path)).unwrap();
    assert_eq!(steps(&upgraded, data), ["Newer", "Newer again", "Older"]);
    let kept = backups(&path);
    assert_eq!(kept.len(), 1);
    assert_eq!(fs::store().read(&kept[0]).unwrap(), written_by_older);
    assert_ne!(written_by_older, saved);

    // The tab of the older version is refused in turn and can not read what replaced its log.
    fs::swap_tab(&mut other);
    older.add_sketch("Older again");
    let replaced = changed().await;
    assert_eq!(replaced[0].stored, upgraded);
    assert!(matches!(
        older.take_in(&replaced),
        Err(project::FromBytesError::Version(
            project::VersionError::Newer(_)
        ))
    ));
    older.add_sketch("Older still");
    stored().await;
    assert!(
        older.autosave.held(),
        "a tab that can't take in the other log keeps saying its writes are held"
    );
    assert_eq!(in_storage(&path).await, upgraded);

    // A third tab finds the upgraded log and the one copy of the old log in storage.
    let mut third = OtherTab::new();
    fs::swap_tab(&mut third);
    fs::store().load().await;
    assert_eq!(fs::store().read(&log_path(&path)).unwrap(), upgraded);
    let kept = backups(&path);
    assert_eq!(kept.len(), 1);
    assert_eq!(fs::store().read(&kept[0]).unwrap(), written_by_older);
}

/// Waits for the writes of the current tab, taking in what it finds other tabs stored first.
async fn settle(tab: &mut Writer) {
    for _ in 0..500 {
        if let Some(Err(e)) = fs::store().poll_writes() {
            panic!("a write failed: {e}");
        }
        let changed = fs::store().take_changed();
        if !changed.is_empty() {
            tab.take_in(&changed).unwrap();
        } else if !fs::store().busy() {
            return;
        }
        pause().await;
    }
    panic!("writes still in flight after 5 s");
}

#[wasm_bindgen_test]
async fn two_tabs_editing_in_turn_and_at_the_same_moment_keep_every_edit() {
    wasm_libc::init();
    fs::store().load().await;
    let (path, data) = new_project("Two tabs").await;
    let mut other = OtherTab::new();
    fs::swap_tab(&mut other);
    fs::store().load().await;
    let mut second = Writer::open(&path, data, registry(false));
    fs::swap_tab(&mut other);
    let mut first = Writer::open(&path, data, registry(false));
    let mut edits = Vec::new();

    // Each tab writes over a log the other one replaced since.
    for round in 0..4 {
        for (tab, name) in [(&mut first, "first"), (&mut second, "second")] {
            let edit = format!("{name} in turn {round}");
            tab.add_sketch(&edit);
            edits.push(edit);
            settle(tab).await;
            fs::swap_tab(&mut other);
        }
        assert_eq!(steps(&in_storage(&path).await, data), sorted(&edits));
    }

    // Both writes are on their way before either lands, and each tab is first in turn.
    for round in 0..4 {
        let mut tabs = [(&mut first, "first"), (&mut second, "second")];
        if round % 2 == 1 {
            tabs.reverse();
            fs::swap_tab(&mut other);
        }
        for (tab, name) in &mut tabs {
            for part in ["a", "b"] {
                let edit = format!("{name} at once {round}{part}");
                tab.add_sketch(&edit);
                edits.push(edit);
            }
            fs::swap_tab(&mut other);
        }
        for (tab, _) in &mut tabs {
            settle(tab).await;
            fs::swap_tab(&mut other);
        }
        if round % 2 == 1 {
            fs::swap_tab(&mut other);
        }
        assert_eq!(steps(&in_storage(&path).await, data), sorted(&edits));
    }
}

/// How many logs are set aside for the project folder `path`.
fn aside(path: &Path) -> usize {
    fs::store().aside(&log_path(path)).len()
}

#[wasm_bindgen_test]
async fn a_tab_that_goes_away_with_its_write_refused_loses_no_edit() {
    wasm_libc::init();
    fs::store().load().await;
    let (path, data) = new_project("Leaving").await;
    let mut other = OtherTab::new();
    fs::swap_tab(&mut other);
    fs::store().load().await;
    let mut leaving = Writer::open(&path, data, registry(false));
    let mut leaving_too = Writer::open(&path, data, registry(false));
    fs::swap_tab(&mut other);
    let mut staying = Writer::open(&path, data, registry(false));

    // A write that lands leaves nothing behind.
    staying.add_sketch("Staying");
    staying.leave();
    assert_eq!(aside(&path), 1);
    settle(&mut staying).await;
    staying.save();
    assert_eq!(aside(&path), 0);

    // The page is gone before it learns that its write was refused.
    fs::swap_tab(&mut other);
    leaving.add_sketch("Leaving");
    leaving.add_sketch("Leaving, behind a write in flight");
    leaving.leave();
    drop(leaving);
    changed().await;
    assert_eq!(aside(&path), 1);
    fs::swap_tab(&mut other);
    assert_eq!(steps(&in_storage(&path).await, data), ["Staying"]);

    // The tab still open takes it in when it shows.
    staying.join_aside();
    staying.save();
    settle(&mut staying).await;
    staying.save();
    let mut edits = vec!["Staying", "Leaving", "Leaving, behind a write in flight"];
    edits.sort_unstable();
    assert_eq!(steps(&in_storage(&path).await, data), edits);
    assert_eq!(aside(&path), 0);

    // Nothing is open anymore, and the next page finds it in the project's folder, now renamed.
    fs::store()
        .set_aside(&log_path(&path), "strange", b"no log")
        .unwrap();
    leaving_too.add_sketch("Last");
    leaving_too.leave();
    drop(leaving_too);
    changed().await;
    let renamed = path.with_file_name(format!("Renamed {}", Uuid::new_v4()));
    fs::store().rename(&path, &renamed).unwrap();
    stored().await;
    assert_eq!((aside(&path), aside(&renamed)), (0, 2));
    let mut next = OtherTab::new();
    fs::swap_tab(&mut next);
    fs::store().load().await;
    let mut reopened = Writer::open(&renamed, data, registry(false));
    reopened.join_aside();
    reopened.save();
    settle(&mut reopened).await;
    reopened.save();
    edits.push("Last");
    edits.sort_unstable();
    assert_eq!(steps(&in_storage(&renamed).await, data), edits);
    assert_eq!(aside(&renamed), 1, "what does not join stays");
    fs::store().remove_dir_all(&renamed).unwrap();
    assert_eq!(aside(&renamed), 0);
}

#[wasm_bindgen_test]
async fn what_is_set_aside_for_a_project_that_is_gone_reaches_no_later_one() {
    wasm_libc::init();
    fs::store().load().await;
    let (path, _) = new_project("Gone").await;
    let (log, stays) = (log_path(&path), new_project("Stays").await.0);
    fs::store().remove_dir_all(&path).unwrap();
    stored().await;
    for path in [&path, &stays] {
        let log = log_path(path);
        fs::store().set_aside(&log, "late", b"a log").unwrap();
    }

    create_project_folder(&path, &Project::new(), &registry(false)).unwrap();
    stored().await;
    assert_eq!(aside(&path), 0, "a new project starts without it");

    fs::store().remove_dir_all(&path).unwrap();
    stored().await;
    fs::store().set_aside(&log, "late", b"a log").unwrap();
    let mut next = OtherTab::new();
    fs::swap_tab(&mut next);
    fs::store().load().await;
    assert_eq!((aside(&path), aside(&stays)), (0, 1));
    fs::store().drop_aside(&log_path(&stays), "late");
}

/// Fills `localStorage` up to `room` characters.
fn leave_room(room: usize) {
    let window = web_sys::window().expect("tests run in a page");
    let storage = window.local_storage().unwrap().expect("local storage");
    storage.set_item("room", &"x".repeat(room)).unwrap();
    let mut size = 4_000_000;
    let mut filler = 0;
    while size > 0 {
        let key = format!("filler {filler}");
        if storage.set_item(&key, &"x".repeat(size)).is_ok() {
            filler += 1;
        } else {
            size /= 2;
        }
    }
    storage.remove_item("room").unwrap();
}

fn free_room() {
    let window = web_sys::window().expect("tests run in a page");
    let storage = window.local_storage().unwrap().expect("local storage");
    let mut filler = 0;
    while storage
        .get_item(&format!("filler {filler}"))
        .unwrap()
        .is_some()
    {
        storage.remove_item(&format!("filler {filler}")).unwrap();
        filler += 1;
    }
}

#[wasm_bindgen_test]
async fn a_log_set_aside_takes_the_room_of_the_one_before_it() {
    wasm_libc::init();
    fs::store().load().await;
    let (path, data) = new_project("Room").await;
    let mut writer = Writer::open(&path, data, registry(false));
    writer.add_sketch("First");
    let size = fs::store().read(&log_path(&path)).unwrap().len();
    leave_room(size * 3 / 2);
    writer.leave();
    writer.add_sketch("Second");
    writer.leave();
    let kept = fs::store().aside(&log_path(&path));
    let newest = fs::store().read_aside(&log_path(&path), &kept[0]).unwrap();
    // The third is larger than all the room there is.
    writer.add_sketch(
        &(0..size)
            .map(|_| Uuid::new_v4().to_string())
            .collect::<String>(),
    );
    let left = writer.autosave.leave(&writer.project, &writer.reg);
    let still = fs::store().aside(&log_path(&path));
    free_room();
    assert_eq!(steps(&newest, data), ["First", "Second"]);
    assert!(left.is_err());
    assert_eq!(
        still, kept,
        "the one before stays when the new one never fits"
    );
    stored().await;
    writer.save();
    assert_eq!(aside(&path), 0);
}

#[wasm_bindgen_test]
fn a_refused_write_is_told_by_the_error_of_a_request_or_of_the_transaction() {
    let error = |name: &str| web_sys::DomException::new_with_message_and_name("", name).unwrap();
    // Chrome, Firefox and the specification in turn.
    assert!(fs::refused(
        &[error("ConstraintError"), error("AbortError")],
        Some(&error("ConstraintError"))
    ));
    assert!(fs::refused(
        &[error("ConstraintError")],
        Some(&error("AbortError"))
    ));
    assert!(fs::refused(
        &[error("AbortError"), error("AbortError")],
        Some(&error("ConstraintError"))
    ));
    assert!(!fs::refused(
        &[error("QuotaExceededError"), error("AbortError")],
        Some(&error("QuotaExceededError"))
    ));
    assert!(!fs::refused(&[], None));
}

#[wasm_bindgen_test]
async fn two_tabs_writing_over_a_stale_marker_at_once_both_keep_their_edits() {
    wasm_libc::init();
    fs::store().load().await;
    let (path, data) = new_project("Stale").await;
    let imported = fs::store().read(&log_path(&path)).unwrap();
    let mut writer = Writer::open(&path, data, registry(false));
    writer.add_sketch("Deleted");
    stored().await;
    // The marker for this content stays while the same content comes back.
    fs::store()
        .write_atomic(&log_path(&path), &imported)
        .unwrap();
    stored().await;

    let mut other = OtherTab::new();
    fs::swap_tab(&mut other);
    fs::store().load().await;
    let mut second = Writer::open(&path, data, registry(false));
    fs::swap_tab(&mut other);
    let mut first = Writer::open(&path, data, registry(false));
    first.add_sketch("First");
    fs::swap_tab(&mut other);
    second.add_sketch("Second");
    settle(&mut second).await;
    fs::swap_tab(&mut other);
    settle(&mut first).await;
    fs::swap_tab(&mut other);
    second.add_sketch("Third");
    settle(&mut second).await;
    assert_eq!(
        steps(&in_storage(&path).await, data),
        ["First", "Second", "Third"]
    );
}

#[wasm_bindgen_test]
async fn a_project_deleted_and_made_again_from_the_same_file_keeps_its_edits() {
    wasm_libc::init();
    fs::store().load().await;
    let path = PathBuf::from(format!("/Personal/Again {}", Uuid::new_v4()));
    let reg = registry(false);
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = view
        .create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &reg).unwrap();
    create_project_folder(&path, &project, &reg).unwrap();
    stored().await;
    let imported = fs::store().read(&log_path(&path)).unwrap();

    let mut writer = Writer::open(&path, data, registry(false));
    writer.add_sketch("First");
    stored().await;
    fs::store().remove_dir_all(&path).unwrap();
    stored().await;
    create_project_folder(&path, &project, &reg).unwrap();
    stored().await;
    assert_eq!(fs::store().read(&log_path(&path)).unwrap(), imported);

    // The first edit left a marker for this content, which is stored here again.
    let mut writer = Writer::open(&path, data, registry(false));
    writer.add_sketch("Again");
    stored().await;
    assert!(
        fs::store().take_changed().is_empty(),
        "no other tab saved it"
    );
    writer.add_sketch("Later");
    stored().await;

    let mut other = OtherTab::new();
    fs::swap_tab(&mut other);
    fs::store().load().await;
    let in_storage = fs::store().read(&log_path(&path)).unwrap();
    fs::swap_tab(&mut other);
    assert_eq!(steps(&in_storage, data), ["Again", "Later"]);
}

/// `create_file` asked again until storage answers.
async fn created(path: &Path, bytes: &[u8], unusable: Option<(&[u8], &Path)>) -> Vec<u8> {
    for _ in 0..500 {
        if let Some(stored) = fs::store().create_file(path, bytes, unusable).unwrap() {
            return stored;
        }
        pause().await;
    }
    panic!("storage did not answer within 5 s");
}

#[wasm_bindgen_test]
async fn two_tabs_creating_one_file_both_get_what_the_first_stored() {
    wasm_libc::init();
    fs::store().load().await;
    let dir = PathBuf::from(format!("/.library {}", Uuid::new_v4()));
    let (file, kept) = (dir.join("user.json"), dir.join("kept.json"));
    // Both tabs load storage before either stores the file.
    let mut other = OtherTab::new();
    fs::swap_tab(&mut other);
    fs::store().load().await;
    fs::swap_tab(&mut other);

    assert_eq!(created(&file, b"first", None).await, b"first");
    fs::swap_tab(&mut other);
    assert!(!fs::store().exists(&file));
    assert_eq!(created(&file, b"second", None).await, b"first");
    assert_eq!(fs::store().read(&file).unwrap(), b"first");

    // Both find it unusable, and the second keeps what the first replaced it with.
    let first = Some((&b"first"[..], &*kept));
    assert_eq!(created(&file, b"third", first).await, b"third");
    fs::swap_tab(&mut other);
    assert_eq!(created(&file, b"fourth", first).await, b"third");
    stored().await;

    let mut reader = OtherTab::new();
    fs::swap_tab(&mut reader);
    fs::store().load().await;
    assert_eq!(fs::store().read(&file).unwrap(), b"third");
    assert_eq!(fs::store().read(&kept).unwrap(), b"first");
}

#[wasm_bindgen_test]
async fn a_card_storage_refuses_is_dropped_without_a_save_error() {
    wasm_libc::init();
    let mut tab = OtherTab::new();
    fs::swap_tab(&mut tab);
    fs::store().load().await;
    let path = PathBuf::from(format!("/Personal/Card {}", Uuid::new_v4()));
    fs::store().create_dir_all(&path).unwrap();
    fs::store()
        .create_dir_all(&library_dir(&projects_root()))
        .unwrap();
    stored().await;

    fs::close_storage();
    fs::store()
        .write_atomic(&card_cache_path(&path), b"card")
        .unwrap();
    fs::store()
        .write_atomic(&card_key_path(&projects_root()), &[7; 32])
        .unwrap();
    assert!(fs::store().poll_writes().is_none());
    assert!(!fs::store().busy(), "nothing is retried");

    fs::store().write_atomic(&log_path(&path), b"log").unwrap();
    assert!(
        matches!(fs::store().poll_writes(), Some(Err(_))),
        "the log a closed storage refuses is reported"
    );
    fs::swap_tab(&mut tab);
}

thread_local! {
    static OPEN: std::cell::RefCell<Vec<KeptDraft>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The drafts open in the tab that writes, standing in for the workspaces.
fn open_drafts(
    _: &project::ProjectView,
    _: project::BranchId,
) -> Result<Vec<OpenDraft>, serde_json::Error> {
    Ok(OPEN.with_borrow(|open| open.iter().map(Into::into).collect()))
}

/// A tab with a project open whose log it never changes.
struct DraftTab {
    project: Project,
    view: Arc<project::ProjectView>,
    autosave: Autosave,
}

impl DraftTab {
    fn open(path: &Path) -> Self {
        let reg = registry(false);
        let stored = fs::store().read(&log_path(path)).unwrap();
        let project = Project::load(&stored, &reg).unwrap().project;
        let view = Arc::new(project.create_view(&reg).unwrap());
        let autosave = Autosave::opened(path.to_path_buf(), &project, open_drafts, &stored, false);
        Self {
            project,
            view,
            autosave,
        }
    }

    /// Issues the write that keeps `open`.
    fn keep(&mut self, open: &[KeptDraft]) {
        OPEN.with_borrow_mut(|drafts| *drafts = open.to_vec());
        self.autosave.check_drafts();
        self.autosave
            .flush(&self.project, &self.view, &registry(false))
            .unwrap();
    }
}

/// The values of the drafts the current tab knows of at the project folder `path`.
fn known(path: &Path) -> Vec<String> {
    let mut values: Vec<String> = recovery::read(path, &registry(false))
        .unwrap()
        .iter()
        .map(|kept| kept.draft["value"].as_str().unwrap().to_string())
        .collect();
    values.sort();
    values
}

/// The values of the drafts storage holds at the project folder `path`.
async fn kept_in_storage(path: &Path) -> Vec<String> {
    let mut reader = OtherTab::new();
    fs::swap_tab(&mut reader);
    fs::store().load().await;
    let values = known(path);
    assert_eq!(fs::store().exists(&recovery_path(path)), !values.is_empty());
    fs::swap_tab(&mut reader);
    values
}

#[wasm_bindgen_test]
async fn a_draft_accepted_after_a_reload_leaves_the_recovery_file() {
    wasm_libc::init();
    fs::store().load().await;
    let path = PathBuf::from(format!("/Personal/Accepted {}", Uuid::new_v4()));
    let reg = registry(false);
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let planned = view.create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap());
    let kept = KeptDraft {
        branch: project::BranchId::main(),
        data: planned.primary,
        document: project::DocumentId::from(planned),
        module: ModuleId::from_module::<ModelingModule>(),
        draft: serde_json::json!({ "value": "draft" }),
    };
    project.apply_changes(cb, &reg).unwrap();
    create_project_folder(&path, &project, &reg).unwrap();
    stored().await;
    DraftTab::open(&path).keep(&[kept]);
    stored().await;

    let mut reloaded = DraftTab::open(&path);
    let kept = recovery::read(&path, &reg).unwrap();
    assert_eq!(kept.len(), 1);
    reloaded.autosave.note_kept(&kept, &[]);
    // Accept makes the draft a change, so one save writes the log and then the drafts.
    let mut cb = ChangeBuilder::from(&*reloaded.view);
    let name = "/Accepted".try_into().unwrap();
    let _ = (reloaded.view).create_document::<ModelingModule>(&mut cb, name);
    reloaded.project.apply_changes(cb, &reg).unwrap();
    reloaded.view = Arc::new(reloaded.project.create_view(&reg).unwrap());
    reloaded.keep(&[]);
    stored().await;
    assert!(kept_in_storage(&path).await.is_empty());
}

#[wasm_bindgen_test]
async fn two_tabs_keep_both_their_open_drafts() {
    wasm_libc::init();
    fs::store().load().await;
    let path = PathBuf::from(format!("/Personal/Drafts {}", Uuid::new_v4()));
    let reg = registry(false);
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let planned = view.create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap());
    let data = planned.primary;
    let document = project::DocumentId::from(planned);
    project.apply_changes(cb, &reg).unwrap();
    create_project_folder(&path, &project, &reg).unwrap();
    stored().await;
    let draft = |value: &str| KeptDraft {
        branch: project::BranchId::main(),
        document,
        data,
        module: ModuleId::from_module::<ModelingModule>(),
        draft: serde_json::json!({ "value": value }),
    };

    let mut other = OtherTab::new();
    fs::swap_tab(&mut other);
    fs::store().load().await;
    let mut second = DraftTab::open(&path);
    fs::swap_tab(&mut other);
    let mut first = DraftTab::open(&path);

    first.keep(&[draft("first")]);
    stored().await;
    // The second tab still thinks there is no draft.
    fs::swap_tab(&mut other);
    assert!(known(&path).is_empty());
    second.keep(&[draft("second")]);
    stored().await;
    assert_eq!(kept_in_storage(&path).await, ["first", "second"]);
    assert_eq!(known(&path), ["first", "second"]);

    // The first ends its draft, which the second then does not bring back.
    fs::swap_tab(&mut other);
    first.keep(&[]);
    stored().await;
    assert_eq!(kept_in_storage(&path).await, ["second"]);
    fs::swap_tab(&mut other);
    second.keep(&[draft("second, edited")]);
    stored().await;
    assert_eq!(kept_in_storage(&path).await, ["second, edited"]);

    // Edits faster than storage answers.
    fs::swap_tab(&mut other);
    first.keep(&[draft("third")]);
    stored().await;
    fs::swap_tab(&mut other);
    for value in ["a", "b", "c", "d"] {
        second.keep(&[draft(value)]);
    }
    stored().await;
    assert_eq!(kept_in_storage(&path).await, ["d", "third"]);

    // A tab that lost its draft to one of the last build puts it back when it shows or hides.
    recovery::write(&path, &[], &reg).unwrap();
    stored().await;
    assert!(kept_in_storage(&path).await.is_empty());
    fs::swap_tab(&mut other);
    first.keep(&[draft("third")]);
    stored().await;
    assert_eq!(kept_in_storage(&path).await, ["third"]);
    first.keep(&[]);
    stored().await;
    assert!(kept_in_storage(&path).await.is_empty());
}

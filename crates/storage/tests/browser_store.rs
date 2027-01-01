//! Two tabs of one browser writing one project across an upgrade keep both their edits and the
//! old log once, and both their open drafts, in a real `IndexedDB`.
#![cfg(target_arch = "wasm32")]

use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use project::{
    AttachmentId, ChangeBuilder, DataId, ModuleId, ModuleRegistry, Project, ProjectSource,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use storage::files::{create_project_folder, Autosave};
use storage::fs::{self, FolderChange, OtherTab, Revision, WriteTrouble};
use storage::layout::{
    attachment_path, backups_dir, card_cache_path, card_key_path, library_dir, log_path,
    projects_root, recovery_path,
};
use storage::recovery::{self, KeptDraft, OpenDraft};
use storage::shared_json::{self, DatedList};
use storage::unused::{Swept, FRESH};
use uuid::Uuid;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
async fn unavailable_storage_is_not_a_missing_connection_file() {
    wasm_libc::init();
    let mut tab = OtherTab::new();
    fs::swap_tab(&mut tab);
    let root = projects_root().join(Uuid::new_v4().to_string());
    let path = storage::layout::connection_path(&root);
    let read_error = || fs::store().read(&path).unwrap_err().kind();
    // This tab has no database, as after a failed open.
    assert_ne!(read_error(), std::io::ErrorKind::NotFound);
    fs::store().load().await;
    assert_eq!(read_error(), std::io::ErrorKind::NotFound);
    fs::swap_tab(&mut tab);
}

#[wasm_bindgen_test]
async fn damaged_connection_record_stays_unreadable_until_replaced() {
    wasm_libc::init();
    let mut tab = OtherTab::new();
    fs::swap_tab(&mut tab);
    let root = projects_root();
    let path = storage::layout::connection_path(&root);
    let store = fs::store();
    store.load().await;
    store.create_dir_all(&library_dir(&root)).unwrap();
    stored().await;
    // The database opens but the saved record has lost its bytes.
    let key = serde_json::to_string(&path).unwrap();
    let damage = format!(
        "const db = await new Promise((resolve, reject) => {{
            const opened = indexedDB.open('cadara');
            opened.onsuccess = () => resolve(opened.result);
            opened.onerror = reject;
        }});
        await new Promise((resolve, reject) => {{
            const transaction = db.transaction('files', 'readwrite');
            transaction.objectStore('files').put({{modified: 1}}, {key});
            transaction.oncomplete = resolve;
            transaction.onabort = reject;
        }});
        db.close();"
    );
    script(&damage).await;
    store.load().await;
    assert_eq!(
        store.read(&path).unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );
    // A check without a replacement must not accept a broken file, and a
    // repair that aborts must leave the mirror blocked.
    assert!(fs::save_connection(&path, None).await.is_err());
    let replacement = br#"{"version":1,"service":"","local_network":false}"#;
    script(&format!(
        r"
        const put = IDBObjectStore.prototype.put;
        IDBObjectStore.prototype.put = function(...args) {{
            const request = put.apply(this, args);
            if (args[1] === {key}) {{
                IDBObjectStore.prototype.put = put;
                this.transaction.abort();
            }}
            return request;
        }};
    "
    ))
    .await;
    assert!(fs::save_connection(&path, Some(replacement.to_vec()))
        .await
        .is_err());
    assert_eq!(
        store.read(&path).unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );
    assert!(fs::save_connection(&path, Some(replacement.to_vec()))
        .await
        .unwrap());
    assert_eq!(store.read(&path).unwrap(), replacement);
    store.load().await;
    assert_eq!(store.read(&path).unwrap(), replacement);

    // A replacement through the ordinary file API also clears the error.
    script(&damage).await;
    store.load().await;
    assert!(store.read(&path).is_err());
    store.write_atomic(&path, replacement).unwrap();
    assert_eq!(store.read(&path).unwrap(), replacement);
    stored().await;
    store.load().await;
    assert_eq!(store.read(&path).unwrap(), replacement);
    store.remove_file(&path).unwrap();
    stored().await;
    fs::swap_tab(&mut tab);
}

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

/// Polls the current tab until its storage is quiet again, and gives what it was told on the way.
async fn outcomes() -> Vec<Result<(), WriteTrouble>> {
    let mut told = Vec::new();
    for _ in 0..1000 {
        told.extend(fs::store().poll_writes());
        if !fs::store().busy() || told.contains(&Err(WriteTrouble::Lost)) {
            return told;
        }
        pause().await;
    }
    panic!("nothing settled after 10 s, only {told:?}");
}

/// A tab on a project folder of its own whose log is stored.
async fn tab_with_a_log() -> (OtherTab, PathBuf) {
    wasm_libc::init();
    let mut tab = OtherTab::new();
    fs::swap_tab(&mut tab);
    fs::store().load().await;
    let log = log_path(Path::new(&format!("/Personal/Lost {}", Uuid::new_v4())));
    fs::store().create_dir_all(log.parent().unwrap()).unwrap();
    fs::store().write_atomic(&log, b"first").unwrap();
    stored().await;
    (tab, log)
}

/// As after `WebKit` ended its storage process.
#[wasm_bindgen_test]
async fn a_closed_connection_is_opened_again_and_stores_what_waited() {
    let (mut tab, log) = tab_with_a_log().await;
    let other = log.with_file_name("other");
    let base = Revision::of(b"first");

    fs::close_storage();
    fs::store()
        .write_guarded(&log, b"second", Some(base), None)
        .unwrap();
    fs::store().write_atomic(&other, b"beside").unwrap();

    let told = outcomes().await;
    assert!(told.contains(&Ok(())), "{told:?}");
    assert!(!told.contains(&Err(WriteTrouble::Lost)), "{told:?}");
    let read = |path: PathBuf| fs::store().read_stored(path);
    assert_eq!(read(log).await.unwrap(), b"second");
    assert_eq!(read(other).await.unwrap(), b"beside");
    fs::swap_tab(&mut tab);
}

/// Another tab may have saved the project while this one had no connection.
#[wasm_bindgen_test]
async fn opening_again_overwrites_no_log_another_tab_stored_meanwhile() {
    let (mut tab, log) = tab_with_a_log().await;
    let base = Revision::of(b"first");
    fs::close_storage();
    let mut other = OtherTab::new();
    fs::swap_tab(&mut other);
    fs::store().load().await;
    fs::store()
        .write_guarded(&log, b"theirs", Some(base), None)
        .unwrap();
    stored().await;
    fs::swap_tab(&mut other);

    fs::store()
        .write_guarded(&log, b"mine", Some(base), None)
        .unwrap();
    let mut changed = Vec::new();
    for _ in 0..500 {
        let _ = fs::store().poll_writes();
        changed.extend(fs::store().take_changed());
        if !changed.is_empty() {
            break;
        }
        pause().await;
    }
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].stored, b"theirs");
    let read = fs::store().read_stored(log).await.unwrap();
    assert_eq!(read, b"theirs");
    fs::swap_tab(&mut tab);
}

async fn delete_storage() {
    script(
        "await new Promise((resolve, reject) => {
            const deleted = indexedDB.deleteDatabase('cadara');
            deleted.onsuccess = resolve;
            deleted.onerror = reject;
        });",
    )
    .await;
}

/// As when the user deletes the data of the website while the app is open.
#[wasm_bindgen_test]
async fn deleted_storage_is_told_once_and_gets_no_half_a_project() {
    let (mut tab, log) = tab_with_a_log().await;
    fs::close_storage();
    delete_storage().await;

    fs::store().write_atomic(&log, b"second").unwrap();
    assert!(outcomes().await.contains(&Err(WriteTrouble::Lost)));
    fs::store().write_atomic(&log, b"third").unwrap();
    for _ in 0..50 {
        assert_eq!(fs::store().poll_writes(), None);
        pause().await;
    }
    assert!(fs::store().busy(), "nothing counts as saved");
    assert_eq!(fs::store().read(&log).unwrap(), b"third", "to export it");

    let mut next = OtherTab::new();
    fs::swap_tab(&mut next);
    fs::store().load().await;
    assert!(!fs::store().exists(&log));
    fs::swap_tab(&mut next);
    fs::swap_tab(&mut tab);
    // The tab the other tests share lost its storage as well.
    fs::swap_tab(&mut OtherTab::new());
    fs::store().load().await;
}

/// Each start on empty storage puts an example project of its own at the same place.
#[wasm_bindgen_test]
async fn storage_holding_another_project_at_the_same_place_is_not_the_one_lost() {
    delete_storage().await;
    let (mut tab, log) = tab_with_a_log().await;
    let reg = registry(false);
    let example = || Project::new().to_bytes(&reg).unwrap();
    fs::store().write_atomic(&log, &example()).unwrap();
    stored().await;
    fs::close_storage();
    let mut next = OtherTab::new();
    fs::swap_tab(&mut next);
    fs::store().load().await;
    let theirs = example();
    fs::store().write_atomic(&log, &theirs).unwrap();
    stored().await;
    fs::swap_tab(&mut next);

    fs::store()
        .write_atomic(&log.with_file_name("other"), b"beside")
        .unwrap();
    assert!(outcomes().await.contains(&Err(WriteTrouble::Lost)));

    fs::swap_tab(&mut tab);
    // The tab the other tests share lost its storage as well.
    fs::swap_tab(&mut OtherTab::new());
    fs::store().load().await;
    assert_eq!(fs::store().read(&log).unwrap(), theirs);
}

/// Browsers without a promise to keep the data may delete it.
#[wasm_bindgen_test]
async fn the_browsers_answer_to_lasting_storage_is_known() {
    wasm_libc::init();
    for (answer, may_be_deleted) in [("false", true), ("true", false)] {
        script(&format!(
            "navigator.storage.persist = () => Promise.resolve({answer});"
        ))
        .await;
        let mut tab = OtherTab::new();
        fs::swap_tab(&mut tab);
        fs::store().load().await;
        pause().await;
        assert_eq!(fs::store().may_be_deleted(), may_be_deleted, "{answer}");
        fs::swap_tab(&mut tab);
    }
    script("delete navigator.storage.persist;").await;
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

/// What the current tab finds stored as read from the attachment `id`.
async fn kept(root: &Path, id: AttachmentId) -> Option<Vec<u8>> {
    storage::layout::request_attachment(root, id);
    loop {
        if let Some(blob) = fs::store().take_blobs().pop() {
            return blob.beside;
        }
        pause().await;
    }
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
                joins_touching: true,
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

    fn holds_changes(&self) -> bool {
        let view = Arc::new(self.project.create_view(&self.reg).unwrap());
        self.autosave.holds_changes(&self.project, &view)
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
        for folder in fs::store().take_folders() {
            match folder {
                FolderChange::Moved { from, to } if tab.autosave.path() == from => {
                    tab.autosave.move_to(to);
                }
                folder => panic!("not expected here: {folder:?}"),
            }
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
    let strange = of_a_newer_build(&in_storage(&path).await);
    fs::store()
        .set_aside(&log_path(&path), "strange", &strange)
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
    stored().await;
    assert_eq!(aside(&renamed), 0);
}

/// `log` as a build with a later format would save it.
fn of_a_newer_build(log: &[u8]) -> Vec<u8> {
    let mut log = log.to_vec();
    log[6..8].copy_from_slice(&u16::MAX.to_le_bytes());
    log
}

#[wasm_bindgen_test]
async fn what_is_set_aside_for_a_project_that_is_gone_reaches_no_later_one() {
    let (dir, mut other, path, data) = two_tabs().await;
    let mut leaving = Writer::open(&path, data, registry(false));
    fs::swap_tab(&mut other);
    fs::store().remove_dir_all(&path).unwrap();
    stored().await;
    let later = create_project_folder(&path, &Project::new(), &registry(false)).unwrap();
    stored().await;
    assert_eq!(later, path);
    let log = in_storage(&path).await;
    fs::swap_tab(&mut other);
    leaving.add_sketch("Last");
    leaving.leave();
    drop(leaving);
    fs::store()
        .set_aside(&log_path(&path), "newer", &of_a_newer_build(&log))
        .unwrap();
    fs::store()
        .set_aside(&log_path(&dir.join("Gone")), "torn", b"a log")
        .unwrap();
    let gone = Project::new().to_bytes(&registry(false)).unwrap();
    fs::store()
        .set_aside(
            &log_path(&dir.join("Gone")),
            "newer",
            &of_a_newer_build(&gone),
        )
        .unwrap();

    let mut next = OtherTab::new();
    fs::swap_tab(&mut next);
    fs::store().load().await;
    stored_or_told().await;
    let again = dir.join("Old (2)");
    let restored = FolderChange::Restored {
        from: path.clone(),
        to: again.clone(),
    };
    assert_eq!(told(), [restored]);
    assert_eq!(projects_in(&dir).await, [path.clone(), again.clone()]);
    assert_eq!(in_storage(&path).await, log);
    assert_eq!(steps(&in_storage(&again).await, data), ["Last"]);
    assert_eq!(fs::store().aside(&log_path(&path)), ["newer"]);
    let gone = log_path(&dir.join("Gone"));
    assert_eq!(fs::store().aside(&gone), ["newer"], "it reads once updated");
    fs::store().drop_aside(&gone, "newer");
    fs::store().drop_aside(&log_path(&path), "newer");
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

/// The project logs storage holds under `dir`, listed as the Projects page finds them.
async fn projects_in(dir: &Path) -> Vec<PathBuf> {
    let mut reader = OtherTab::new();
    fs::swap_tab(&mut reader);
    fs::store().load().await;
    let listed = fs::store().list(dir).unwrap_or_default();
    let mut found: Vec<PathBuf> = listed
        .into_iter()
        .map(|entry| entry.path)
        .filter(|path| fs::store().exists(&log_path(path)))
        .collect();
    found.sort();
    stored().await;
    fs::swap_tab(&mut reader);
    found
}

/// A collection of its own for one test, two tabs that loaded storage with one project in it,
/// the second one current, and that project's folder and data.
async fn two_tabs() -> (PathBuf, OtherTab, PathBuf, DataId) {
    wasm_libc::init();
    fs::store().load().await;
    let (made, data) = new_project("Shared").await;
    let dir = PathBuf::from(format!("/Collection {}", Uuid::new_v4()));
    fs::store().create_dir_all(&dir).unwrap();
    let path = dir.join("Old");
    fs::store().rename(&made, &path).unwrap();
    stored().await;
    let mut other = OtherTab::new();
    fs::swap_tab(&mut other);
    fs::store().load().await;
    (dir, other, path, data)
}

/// The fields the browser checks, without any secrets.
fn host_record(project: Uuid, generation: Option<Uuid>, running: bool, written: u64) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "project": project, "generation": generation, "session": {"running": running}, "written": written
    }))
    .unwrap()
}

fn end_generation(marker: &Path, previous: Option<Uuid>, next: Uuid) {
    fs::store()
        .rewrite(
            marker,
            Box::new(move |held| {
                let expected = previous.as_ref().map(|id| id.as_bytes().as_slice());
                if held.last().map(Vec::as_slice) == expected {
                    Ok(fs::Rewritten::Bytes(next.as_bytes().to_vec()))
                } else {
                    Ok(fs::Rewritten::Same)
                }
            }),
        )
        .unwrap();
}

/// Earlier tabs use an IndexedDB add of this key to guard their writes.
async fn old_writer_is_blocked(host: &Path, revision: Revision) {
    let key = format!("replaced {} {}", host.to_string_lossy(), revision.hex());
    let key = serde_json::to_string(&key).unwrap();
    script(&format!(
        "const db = await new Promise((resolve, reject) => {{
            const opened = indexedDB.open('cadara');
            opened.onsuccess = () => resolve(opened.result);
            opened.onerror = reject;
        }});
        await new Promise((resolve, reject) => {{
            const read = db.transaction('blobs').objectStore('blobs').get({key});
            read.onsuccess = () => read.result === true ? resolve() : reject('missing guard');
            read.onerror = reject;
        }});
        db.close();"
    ))
    .await;
}

#[wasm_bindgen_test]
async fn end_follows_the_host_another_tab_moved_before_the_host_learned_of_it() {
    let (dir, mut other, old, data) = two_tabs().await;
    let store = fs::store();
    let mut editing = Writer::open(&old, data, registry(false));
    let project = editing.project.uuid();
    let marker = storage::layout::hosting_path(&projects_root(), project)
        .with_extension(storage::layout::END_MARKER);
    let host = storage::layout::host_state_path(&old);
    let active = host_record(project, None, true, 1);
    let base = Some(Revision::of(&active));
    assert!(store.write_guarded(&host, &active, None, None).unwrap());
    stored().await;
    fs::swap_tab(&mut other);
    let new = dir.join("New");
    store.rename(&old, &new).unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    old_writer_is_blocked(&host, Revision::of(&active)).await;
    fs::record_host_end(&marker, None, &host, base).unwrap();
    let ended = host_record(project, None, false, 2);
    assert!(store.write_guarded(&host, &ended, base, None).unwrap());
    stored_or_told().await;
    assert!(told().is_empty());
    assert!(store.read_stored(marker.clone()).await.is_ok());
    assert_eq!(
        store
            .read_stored(storage::layout::host_state_path(&new))
            .await
            .unwrap(),
        ended
    );
    editing.add_sketch("After");
    settle(&mut editing).await;
    assert_eq!(steps(&in_storage(&new).await, data), ["After"]);
    store.load().await;
    assert!(store.exists(&marker));
    assert!(!store.exists(&old));
}

#[wasm_bindgen_test]
async fn deleting_the_old_folder_cannot_end_a_resumed_and_moved_session() {
    let (dir, mut other, old, data) = two_tabs().await;
    let store = fs::store();
    let project = Writer::open(&old, data, registry(false)).project.uuid();
    let marker = storage::layout::hosting_path(&projects_root(), project)
        .with_extension(storage::layout::END_MARKER);
    let host = storage::layout::host_state_path(&old);
    let active = host_record(project, None, true, 1);
    assert!(store.write_guarded(&host, &active, None, None).unwrap());
    stored().await;
    assert!(fs::take_host_write(&host, Revision::of(&active)).unwrap());
    assert!(fs::has_host_notice(Revision::of(&active)));
    fs::swap_tab(&mut other);
    store.load().await;
    let current = host_record(project, None, true, 2);
    assert!(store
        .write_guarded(&host, &current, Some(Revision::of(&active)), None)
        .unwrap());
    stored().await;
    let new = dir.join("New");
    store.rename(&old, &new).unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    assert!(!fs::has_host_notice(Revision::of(&active)));
    assert!(fs::has_host_notice(Revision::of(&current)));
    store.remove_dir_all(&old).unwrap();
    assert!(!store.exists(&old));
    fs::record_host_end(&marker, None, &host, None).unwrap();
    stored_or_told().await;
    assert_eq!(
        told(),
        [FolderChange::Moved {
            from: old,
            to: new.clone()
        }]
    );
    store.load().await;
    assert!(!store.exists(&marker));
    assert!(fs::has_host_notice(Revision::of(&current)));
    assert_eq!(
        store.read(&storage::layout::host_state_path(&new)).unwrap(),
        current
    );
}

#[wasm_bindgen_test]
async fn deleting_a_project_revokes_a_host_success_before_the_tab_wakes() {
    let (_, mut other, folder, data) = two_tabs().await;
    let store = fs::store();
    let project = Writer::open(&folder, data, registry(false)).project.uuid();
    let host = storage::layout::host_state_path(&folder);
    let active = host_record(project, None, true, 1);
    assert!(store.write_guarded(&host, &active, None, None).unwrap());
    stored().await;
    fs::swap_tab(&mut other);
    store.remove_dir_all(&folder).unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    old_writer_is_blocked(&host, Revision::of(&active)).await;
    assert_eq!(store.read(&host).unwrap(), active);
    assert!(!matches!(
        fs::take_host_write(&host, Revision::of(&active)),
        Ok(true)
    ));
    let marker = storage::layout::hosting_path(&projects_root(), project)
        .with_extension(storage::layout::END_MARKER);
    let generation = store.read_stored(marker.clone()).await.unwrap();
    assert!(Uuid::from_slice(&generation).is_ok());
    // Moving the old mirror can restore unsaved edits, never the active file.
    let restored = folder.with_file_name("Recovered");
    store.rename(&folder, &restored).unwrap();
    stored_or_told().await;
    assert!(told().is_empty());
    store.load().await;
    assert!(store.exists(&log_path(&restored)));
    assert!(!store.exists(&storage::layout::host_state_path(&restored)));
    assert_eq!(store.read(&marker).unwrap(), generation);
}

#[wasm_bindgen_test]
async fn an_aborted_end_checks_the_owner_again_after_a_move() {
    let (dir, mut other, old, data) = two_tabs().await;
    let store = fs::store();
    let project = Writer::open(&old, data, registry(false)).project.uuid();
    let host = storage::layout::host_state_path(&old);
    let marker = storage::layout::hosting_path(&projects_root(), project)
        .with_extension(storage::layout::END_MARKER);
    let active = host_record(project, None, true, 1);
    let base = Revision::of(&active);
    assert!(store.write_guarded(&host, &active, None, None).unwrap());
    stored().await;
    assert!(fs::take_host_write(&host, base).unwrap());
    assert!(fs::has_host_notice(base));
    failing("put", &marker.to_string_lossy(), 1);
    fs::record_host_end(&marker, None, &host, Some(base)).unwrap();
    failed().await;
    fs::swap_tab(&mut other);
    store.load().await;
    assert!(!store.exists(&marker));
    let current = host_record(project, None, true, 2);
    assert!(store
        .write_guarded(&host, &current, Some(base), None)
        .unwrap());
    stored().await;
    let new = dir.join("New");
    store.rename(&old, &new).unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    stored().await;
    assert!(!store.exists(&marker));
    assert!(!fs::has_host_notice(base));
    fs::swap_tab(&mut other);
    let moved = storage::layout::host_state_path(&new);
    assert!(fs::take_host_write(&moved, Revision::of(&current)).unwrap());
    fs::record_host_end(&marker, None, &moved, Some(Revision::of(&current))).unwrap();
    stored().await;
    assert!(!fs::has_host_notice(Revision::of(&current)));
    store.load().await;
    assert!(store.exists(&marker));
}

#[wasm_bindgen_test]
async fn a_host_losing_its_notice_cannot_use_an_identical_refresh_by_another_tab() {
    let (_, mut other, folder, data) = two_tabs().await;
    let store = fs::store();
    let project = Writer::open(&folder, data, registry(false)).project.uuid();
    let host = storage::layout::host_state_path(&folder);
    let active = host_record(project, None, true, 1);
    let base = Revision::of(&active);
    assert!(store.write_guarded(&host, &active, None, None).unwrap());
    stored().await;
    assert!(fs::take_host_write(&host, base).unwrap());

    fs::swap_tab(&mut other);
    store.load().await;
    let refresh = host_record(project, None, true, 2);
    assert!(store
        .write_guarded(&host, &refresh, Some(base), None)
        .unwrap());
    stored().await;
    assert!(fs::take_host_write(&host, Revision::of(&refresh)).unwrap());

    // The old tab missed the takeover and still has a direct guest.
    // Its next guarded write can propose exactly the winner's bytes.
    fs::swap_tab(&mut other);
    assert!(!fs::has_host_notice(base));
    assert!(store
        .write_guarded(&host, &refresh, Some(base), None)
        .unwrap());
    assert!(fs::has_host_notice(Revision::of(&refresh)));
    assert!(store.unsettled(&host));
    assert_eq!(changed().await[0].stored, refresh);
    assert!(store.unsettled(&host));

    fs::swap_tab(&mut other);
    assert!(!store.unsettled(&host));
    assert!(fs::has_host_notice(Revision::of(&refresh)));
}

#[wasm_bindgen_test]
async fn a_confirmed_tab_cannot_end_a_session_resumed_in_the_same_generation() {
    let (_, mut other, folder, data) = two_tabs().await;
    let store = fs::store();
    let mut editing = Writer::open(&folder, data, registry(false));
    let project = editing.project.uuid();
    let marker = storage::layout::hosting_path(&projects_root(), project)
        .with_extension(storage::layout::END_MARKER);
    store.create_dir_all(marker.parent().unwrap()).unwrap();
    let host = storage::layout::host_state_path(&folder);
    let active = host_record(project, None, true, 1);
    assert!(store.write_guarded(&host, &active, None, None).unwrap());
    stored().await;
    fs::swap_tab(&mut other);
    store.load().await;
    let mut resumed = Writer::open(&folder, data, registry(false));
    let current = host_record(project, None, true, 2);
    assert!(store
        .write_guarded(&host, &current, Some(Revision::of(&active)), None)
        .unwrap());
    resumed.add_sketch("New");
    stored().await;

    fs::swap_tab(&mut other);
    // The local mirror still has the old record and the generation
    // hasn't changed. Only the transaction can see who took over.
    assert_eq!(store.read(&host).unwrap(), active);
    assert!(fs::take_host_write(&host, Revision::of(&active)).is_err());
    fs::record_host_end(&marker, None, &host, Some(Revision::of(&active))).unwrap();
    assert_eq!(
        store.read_stored(marker.clone()).await.unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    let ended = host_record(project, None, false, 2);
    assert!(store
        .write_guarded(&host, &ended, Some(Revision::of(&active)), None)
        .unwrap());
    assert_eq!(changed().await[0].stored, current);
    stored().await;
    assert!(!store.exists(&marker));
    editing.add_sketch("Old");
    settle(&mut editing).await;
    assert_eq!(steps(&in_storage(&folder).await, data), ["New", "Old"]);

    fs::swap_tab(&mut other);
    assert!(fs::take_host_write(&host, Revision::of(&current)).unwrap());
    let base = Some(Revision::of(&current));
    fs::record_host_end(&marker, None, &host, base).unwrap();
    assert!(store.write_guarded(&host, &ended, base, None).unwrap());
    stored().await;
    assert!(Uuid::from_slice(&store.read_stored(marker).await.unwrap()).is_ok());
    assert_eq!(store.read_stored(host).await.unwrap(), ended);
}

#[wasm_bindgen_test]
async fn a_stale_tab_cannot_end_the_next_session_or_lose_its_edits() {
    let (_, mut other, folder, data) = two_tabs().await;
    let store = fs::store();
    let mut editing = Writer::open(&folder, data, registry(false));
    let project = editing.project.uuid();
    let marker = storage::layout::hosting_path(&projects_root(), project)
        .with_extension(storage::layout::END_MARKER);
    store.create_dir_all(marker.parent().unwrap()).unwrap();
    let host = storage::layout::host_state_path(&folder);
    let active = host_record(project, None, true, 1);
    assert!(store.write_guarded(&host, &active, None, None).unwrap());
    stored().await;
    fs::swap_tab(&mut other);
    store.load().await;
    fs::swap_tab(&mut other);

    let generation = Uuid::new_v4();
    end_generation(&marker, None, generation);
    let ended = host_record(project, None, false, 2);
    assert!(store
        .write_guarded(&host, &ended, Some(Revision::of(&active)), None)
        .unwrap());
    stored().await;
    let next = host_record(project, Some(generation), true, 1);
    assert!(store
        .write_guarded(&host, &next, Some(Revision::of(&ended)), None)
        .unwrap());
    editing.add_sketch("New");
    stored().await;

    fs::swap_tab(&mut other);
    let mut stale = Writer::open(&folder, data, registry(false));
    end_generation(&marker, None, Uuid::new_v4());
    // Queue the read before the tab can repair an optimistic overwrite.
    assert_eq!(
        store.read_stored(marker.clone()).await.unwrap(),
        generation.as_bytes()
    );
    assert!(store
        .write_guarded(&host, &ended, Some(Revision::of(&active)), None)
        .unwrap());
    assert_eq!(changed().await[0].stored, next);
    stored().await;
    assert_eq!(store.read(&marker).unwrap(), generation.as_bytes());
    // A tab could also have seen the new file without its marker. Even
    // with the right revision, it must not clean up a live session.
    let cleanup = host_record(project, Some(generation), false, 2);
    assert!(store
        .write_guarded(&host, &cleanup, Some(Revision::of(&next)), None)
        .unwrap());
    assert_eq!(changed().await[0].stored, next);
    stored().await;
    assert_eq!(store.read_stored(host.clone()).await.unwrap(), next);
    stale.add_sketch("Old");
    settle(&mut stale).await;
    assert_eq!(steps(&in_storage(&folder).await, data), ["New", "Old"]);
    fs::swap_tab(&mut other);

    // The tab with the matching generation can still end the next session.
    let last = Uuid::new_v4();
    end_generation(&marker, Some(generation), last);
    assert!(store
        .write_guarded(&host, &cleanup, Some(Revision::of(&next)), None)
        .unwrap());
    stored().await;
    assert_eq!(store.read_stored(marker).await.unwrap(), last.as_bytes());
    assert_eq!(store.read_stored(host).await.unwrap(), cleanup);
}

#[wasm_bindgen_test]
async fn the_first_host_write_cannot_use_another_project_at_the_old_name() {
    let (_, mut other, folder, data) = two_tabs().await;
    let store = fs::store();
    let project = Writer::open(&folder, data, registry(false)).project.uuid();
    fs::swap_tab(&mut other);
    store.remove_dir_all(&folder).unwrap();
    stored().await;
    assert_eq!(empty_project(&folder), folder);
    stored().await;
    let replacement = in_storage(&folder).await;
    fs::swap_tab(&mut other);
    let host = storage::layout::host_state_path(&folder);
    let active = host_record(project, None, true, 1);
    assert!(store.write_guarded(&host, &active, None, None).unwrap());
    assert_eq!(changed().await[0].path, host);
    stored().await;
    assert!(store.read_stored(host).await.is_err());
    assert_eq!(in_storage(&folder).await, replacement);
}

#[wasm_bindgen_test]
async fn a_tab_cannot_save_an_active_host_after_only_the_end_marker_landed() {
    let (_, mut other, folder, data) = two_tabs().await;
    let store = fs::store();
    let project = Writer::open(&folder, data, registry(false)).project.uuid();
    let marker = storage::layout::hosting_path(&projects_root(), project)
        .with_extension(storage::layout::END_MARKER);
    store.create_dir_all(marker.parent().unwrap()).unwrap();
    let host = storage::layout::host_state_path(&folder);
    let active = host_record(project, None, true, 1);
    assert!(store.write_guarded(&host, &active, None, None).unwrap());
    stored().await;
    fs::swap_tab(&mut other);
    store.load().await;
    fs::swap_tab(&mut other);
    let generation = Uuid::new_v4();
    end_generation(&marker, None, generation);
    stored().await;

    fs::swap_tab(&mut other);
    let old_save = host_record(project, None, true, 2);
    assert!(store
        .write_guarded(&host, &old_save, Some(Revision::of(&active)), None)
        .unwrap());
    assert_eq!(changed().await[0].stored, active);
    stored().await;
    assert_eq!(store.read(&marker).unwrap(), generation.as_bytes());
    assert_eq!(store.read_stored(host.clone()).await.unwrap(), active);
    // Cleaning up the ended generation is still allowed.
    let ended = host_record(project, None, false, 2);
    assert!(store
        .write_guarded(&host, &ended, Some(Revision::of(&active)), None)
        .unwrap());
    stored().await;
    assert_eq!(store.read_stored(host).await.unwrap(), ended);
    fs::swap_tab(&mut other);
}

#[wasm_bindgen_test]
async fn a_missing_host_is_not_a_missing_project() {
    let (_, mut other, folder, data) = two_tabs().await;
    let store = fs::store();
    let mut editing = Writer::open(&folder, data, registry(false));
    let project = editing.project.uuid();
    let host = storage::layout::host_state_path(&folder);
    let active = host_record(project, None, true, 1);
    assert!(store.write_guarded(&host, &active, None, None).unwrap());
    stored().await;
    fs::swap_tab(&mut other);
    store.load().await;
    fs::swap_tab(&mut other);
    editing.add_sketch("Kept");
    store.remove_file(&host).unwrap();
    stored().await;

    fs::swap_tab(&mut other);
    let old_save = host_record(project, None, true, 2);
    assert!(store
        .write_guarded(&host, &old_save, Some(Revision::of(&active)), None)
        .unwrap());
    assert_eq!(changed().await[0].path, host);
    stored().await;
    assert!(!store.exists(&host));
    assert!(store.read_stored(host).await.is_err());
    assert_eq!(steps(&in_storage(&folder).await, data), ["Kept"]);
    fs::swap_tab(&mut other);
}

#[wasm_bindgen_test]
async fn renaming_a_project_keeps_what_another_tab_saved_and_that_tab_follows() {
    let (dir, mut other, old, data) = two_tabs().await;
    let mut editing = Writer::open(&old, data, registry(false));
    editing.add_sketch("Before");
    settle(&mut editing).await;

    // The first tab still holds the log from before that.
    fs::swap_tab(&mut other);
    let new = dir.join("New");
    fs::store().rename(&old, &new).unwrap();
    let changed = changed().await;
    assert_eq!(changed[0].path, log_path(&new));
    assert_eq!(steps(&changed[0].stored, data), ["Before"]);
    assert_eq!(
        fs::store().read(&log_path(&new)).unwrap(),
        changed[0].stored
    );
    stored().await;
    assert_eq!(steps(&in_storage(&new).await, data), ["Before"]);

    fs::swap_tab(&mut other);
    editing.add_sketch("After");
    editing.add_sketch("And more");
    settle(&mut editing).await;
    assert_eq!(editing.autosave.path(), new);
    assert_eq!(
        steps(&in_storage(&new).await, data),
        ["After", "And more", "Before"]
    );
    assert_eq!(projects_in(&dir).await, [new.clone()]);

    // Back again, where the markers of its first stay still are.
    fs::swap_tab(&mut other);
    fs::store().rename(&new, &old).unwrap();
    stored_or_told().await;
    fs::swap_tab(&mut other);
    editing.add_sketch("Back");
    settle(&mut editing).await;
    assert_eq!(editing.autosave.path(), old);
    assert_eq!(steps(&in_storage(&old).await, data).len(), 4);
    assert_eq!(projects_in(&dir).await, [old]);
}

#[wasm_bindgen_test]
async fn renaming_a_project_right_after_an_edit_keeps_the_edits_of_both_tabs() {
    let (dir, mut other, old, data) = two_tabs().await;
    let mut theirs = Writer::open(&old, data, registry(false));
    fs::swap_tab(&mut other);
    let mut ours = Writer::open(&old, data, registry(false));
    fs::swap_tab(&mut other);
    theirs.add_sketch("Theirs");
    settle(&mut theirs).await;

    // Neither the refused write nor the one behind it is over when the project moves.
    fs::swap_tab(&mut other);
    ours.add_sketch("Ours");
    ours.add_sketch("Ours too");
    let new = dir.join("New");
    fs::store().rename(&old, &new).unwrap();
    ours.autosave.move_to(new.clone());
    ours.add_sketch("Ours, after");
    settle(&mut ours).await;
    let all = ["Ours", "Ours too", "Ours, after", "Theirs"];
    assert_eq!(steps(&in_storage(&new).await, data), all);
    assert_eq!(projects_in(&dir).await, [new]);
}

#[wasm_bindgen_test]
async fn renaming_a_collection_takes_projects_along_as_other_tabs_left_them() {
    let (dir, mut other, old, data) = two_tabs().await;
    // The second tab edits one project, adds one and deletes one the first still knows.
    let deleted = dir.join("Deleted");
    fs::swap_tab(&mut other);
    create_project_folder(&deleted, &Project::new(), &registry(false)).unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    fs::store().load().await;
    let mut editing = Writer::open(&old, data, registry(false));
    editing.add_sketch("Theirs");
    settle(&mut editing).await;
    create_project_folder(&dir.join("Added"), &Project::new(), &registry(false)).unwrap();
    fs::store().remove_dir_all(&deleted).unwrap();
    stored().await;

    fs::swap_tab(&mut other);
    let new = PathBuf::from(format!("{} renamed", dir.display()));
    fs::store().rename(&dir, &new).unwrap();
    stored_or_told().await;
    let listed = [new.join("Added"), new.join("Old")];
    assert_eq!(projects_in(&new).await, listed);
    assert!(projects_in(&dir).await.is_empty());
    // The tab that renamed it knows as much.
    assert!(listed
        .iter()
        .all(|path| fs::store().exists(&log_path(path))));
    assert_eq!(told(), [FolderChange::Deleted(new.join("Deleted"))]);

    fs::swap_tab(&mut other);
    editing.add_sketch("Later");
    settle(&mut editing).await;
    assert_eq!(editing.autosave.path(), new.join("Old"));
    assert_eq!(
        steps(&in_storage(&new.join("Old")).await, data),
        ["Later", "Theirs"]
    );
}

/// Waits for the writes of the current tab to be over, whatever they found.
async fn stored_or_told() {
    for _ in 0..500 {
        let _ = fs::store().poll_writes();
        let folders = fs::store().take_folders();
        let changed = fs::store().take_changed();
        let busy = fs::store().busy();
        if !folders.is_empty() || !changed.is_empty() {
            TOLD.with_borrow_mut(|told| told.extend(folders));
        } else if !busy {
            return;
        }
        pause().await;
    }
    panic!("writes still in flight after 5 s");
}

thread_local! {
    /// What [`stored_or_told`] took.
    static TOLD: std::cell::RefCell<Vec<FolderChange>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn told() -> Vec<FolderChange> {
    TOLD.with_borrow_mut(std::mem::take)
}

#[wasm_bindgen_test]
async fn a_write_to_a_project_another_tab_deleted_says_so_and_can_store_it_again() {
    let (dir, mut other, path, data) = two_tabs().await;
    let mut editing = Writer::open(&path, data, registry(false));
    editing.add_sketch("Before");
    settle(&mut editing).await;
    // With its collection, which the second tab still knows.
    fs::swap_tab(&mut other);
    fs::store().remove_dir_all(&dir).unwrap();
    stored_or_told().await;
    assert!(told().is_empty());
    assert!(projects_in(&dir).await.is_empty());

    fs::swap_tab(&mut other);
    editing.add_sketch("After");
    for _ in 0..500 {
        if !fs::store().exists(&path) {
            break;
        }
        pause().await;
    }
    // Time goes on before the window hears of it.
    editing.save();
    assert!(editing.holds_changes(), "its edit is stored nowhere");
    stored_or_told().await;
    assert_eq!(told(), [FolderChange::Deleted(path.clone())]);
    assert!(!fs::store().exists(&path));
    assert!(projects_in(&dir).await.is_empty(), "nothing hidden stays");
    create_project_folder(&path, &editing.project, &editing.reg).unwrap();
    stored().await;
    assert_eq!(projects_in(&dir).await, [path.clone()]);
    assert_eq!(steps(&in_storage(&path).await, data), ["After", "Before"]);
}

#[wasm_bindgen_test]
async fn deleting_a_collection_leaves_the_project_another_tab_added() {
    let (dir, mut other, old, _) = two_tabs().await;
    let added = dir.join("Added");
    create_project_folder(&added, &Project::new(), &registry(false)).unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    fs::store().remove_dir_all(&dir).unwrap();
    stored_or_told().await;
    assert_eq!(projects_in(&dir).await, [added.clone()]);
    assert!(fs::store().exists(&log_path(&added)));
    assert!(!fs::store().exists(&old));
}

#[wasm_bindgen_test]
async fn two_tabs_moving_one_project_or_to_one_name_lose_none() {
    let (dir, mut other, old, data) = two_tabs().await;
    let (first, second) = (dir.join("First"), dir.join("Second"));
    let mut editing = Writer::open(&old, data, registry(false));
    fs::swap_tab(&mut other);
    fs::store().rename(&old, &first).unwrap();
    stored().await;
    // The second tab knows it only at the old place.
    fs::swap_tab(&mut other);
    fs::store().rename(&old, &second).unwrap();
    editing.autosave.move_to(second.clone());
    editing.add_sketch("Kept");
    settle(&mut editing).await;
    assert_eq!(projects_in(&dir).await, [second.clone()]);
    assert_eq!(steps(&in_storage(&second).await, data), ["Kept"]);

    // Deleting it at a place it left since tells where it is.
    fs::swap_tab(&mut other);
    fs::store().remove_dir_all(&first).unwrap();
    stored_or_told().await;
    let moved = FolderChange::Moved {
        from: first,
        to: second.clone(),
    };
    assert_eq!(told(), [moved]);
    assert_eq!(steps(&in_storage(&second).await, data), ["Kept"]);

    // A name the other tab gave away meanwhile.
    let mine = dir.join("Mine");
    create_project_folder(&mine, &Project::new(), &registry(false)).unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    let third = dir.join("Third");
    fs::store().rename(&second, &third).unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    fs::store().rename(&mine, &third).unwrap();
    stored_or_told().await;
    let renamed = FolderChange::Renamed {
        from: third.clone(),
        to: dir.join("Third (2)"),
    };
    assert_eq!(told(), [renamed]);
    assert_eq!(
        projects_in(&dir).await,
        [third.clone(), dir.join("Third (2)")]
    );
    assert_eq!(steps(&in_storage(&third).await, data), ["Kept"]);
}

#[wasm_bindgen_test]
async fn a_draft_kept_in_a_project_another_tab_renamed_goes_along() {
    let (dir, mut other, old, data) = two_tabs().await;
    let reg = registry(false);
    let project = Project::load(&fs::store().read(&log_path(&old)).unwrap(), &reg).unwrap();
    let view = project.project.create_view(&reg).unwrap();
    let document = view.documents().next().unwrap().id;
    let mut drafting = DraftTab::open(&old);
    fs::swap_tab(&mut other);
    let new = dir.join("New");
    fs::store().rename(&old, &new).unwrap();
    stored().await;

    fs::swap_tab(&mut other);
    let draft = KeptDraft {
        branch: project::BranchId::main(),
        document,
        data,
        module: ModuleId::from_module::<ModelingModule>(),
        draft: serde_json::json!({ "value": "open" }),
    };
    drafting.keep(std::slice::from_ref(&draft));
    stored_or_told().await;
    let moved = FolderChange::Moved {
        from: old.clone(),
        to: new.clone(),
    };
    assert_eq!(told(), [moved]);
    drafting.autosave.move_to(new.clone());
    drafting.keep(std::slice::from_ref(&draft));
    stored().await;
    assert_eq!(kept_in_storage(&new).await, ["open"]);
    assert!(kept_in_storage(&old).await.is_empty());
}

#[wasm_bindgen_test]
async fn a_full_store_keeps_the_old_key_until_the_new_one_fits() {
    let (dir, mut other, old, data) = two_tabs().await;
    let mut leaving = Writer::open(&old, data, registry(false));
    fs::swap_tab(&mut other);
    let mut staying = Writer::open(&old, data, registry(false));
    staying.add_sketch("First");
    staying.save();
    settle(&mut staying).await;
    let new = dir.join("A considerably longer project name than the original");
    fs::store().rename(&old, &new).unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    leaving.add_sketch("Last");
    leaving.leave();
    drop(leaving);

    // The leaving tab looks for its project as well once its last write is refused.
    leave_room(0);
    stored_or_told().await;
    let moved = FolderChange::Moved {
        from: old.clone(),
        to: new.clone(),
    };
    assert_eq!(told(), [moved]);
    fs::swap_tab(&mut other);
    fs::store().find_aside();
    stored_or_told().await;
    free_room();
    assert!(told().is_empty());
    assert_eq!((aside(&old), aside(&new)), (1, 0));

    // It outlives another project that got the name meanwhile.
    assert_eq!(empty_project(&old), old);
    stored().await;
    fs::store().remove_dir_all(&old).unwrap();
    stored().await;
    assert_eq!((aside(&old), aside(&new)), (1, 0));

    // Room for the longer key, but not for a second copy of the log.
    leave_room(200);
    fs::store().find_aside();
    stored_or_told().await;
    free_room();
    assert_eq!(told(), [FolderChange::Aside(new.clone())]);
    assert_eq!((aside(&old), aside(&new)), (0, 1));
    let mut reopened = Writer::open(&new, data, registry(false));
    reopened.join_aside();
    reopened.save();
    settle(&mut reopened).await;
    assert_eq!(steps(&in_storage(&new).await, data), ["First", "Last"]);
}

#[wasm_bindgen_test]
async fn what_a_tab_set_aside_for_a_project_moved_or_deleted_since_is_found() {
    let (dir, mut other, old, data) = two_tabs().await;
    let mut leaving = Writer::open(&old, data, registry(false));
    let mut third = OtherTab::new();
    fs::swap_tab(&mut third);
    fs::store().load().await;
    let mut leaving_too = Writer::open(&old, data, registry(false));
    fs::swap_tab(&mut third);
    let new = dir.join("New");
    fs::swap_tab(&mut other);
    fs::store().rename(&old, &new).unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    leaving.add_sketch("Last");
    leaving.leave();
    drop(leaving);
    fs::swap_tab(&mut other);
    assert_eq!((aside(&old), aside(&new)), (1, 0));
    fs::store().find_aside();
    stored_or_told().await;
    assert_eq!(told(), [FolderChange::Aside(new.clone())]);
    assert_eq!((aside(&old), aside(&new)), (0, 1));
    // The tab that left looks for its project as well once its last write is refused.
    fs::swap_tab(&mut other);
    stored_or_told().await;
    let moved = FolderChange::Moved {
        from: old.clone(),
        to: new.clone(),
    };
    assert_eq!(told(), [moved]);
    fs::swap_tab(&mut other);
    let mut staying = Writer::open(&new, data, registry(false));
    staying.join_aside();
    staying.save();
    settle(&mut staying).await;
    assert_eq!(steps(&in_storage(&new).await, data), ["Last"]);

    // Deleted, and only then changed by the tab that goes away, which the next page finds.
    fs::store().remove_dir_all(&new).unwrap();
    stored().await;
    fs::swap_tab(&mut third);
    leaving_too.add_sketch("Later");
    leaving_too.leave();
    drop(leaving_too);
    let mut next = OtherTab::new();
    fs::swap_tab(&mut next);
    fs::store().load().await;
    stored_or_told().await;
    assert_eq!(
        told(),
        [FolderChange::Restored {
            from: old.clone(),
            to: old.clone()
        }]
    );
    assert_eq!(aside(&old), 0);
    assert_eq!(projects_in(&dir).await, [old.clone()]);
    assert_eq!(steps(&in_storage(&old).await, data), ["Later"]);

    // A look around brings nothing back.
    fs::store().remove_dir_all(&old).unwrap();
    stored().await;
    let log = in_view_only(&old);
    fs::store().find_aside();
    stored_or_told().await;
    assert!(told().is_empty());
    assert_eq!(fs::store().aside(&log).len(), 0);
    assert!(projects_in(&dir).await.is_empty());
}

/// Has the next `times` calls of `method` on a file of storage whose key starts with `prefix`
/// fail.
fn failing(method: &str, prefix: &str, times: u32) {
    let body = "const stores = IDBObjectStore.prototype, real = stores[method]; let left = times;
        stores[method] = function (...args) {
            const key = args[args.length - 1];
            if (typeof key !== 'string' || !key.startsWith(prefix)) return real.apply(this, args);
            left -= 1;
            if (left === 0) stores[method] = real;
            throw new DOMException('No room, says a test.', 'QuotaExceededError');
        };";
    js_sys::Function::new_with_args("method, prefix, times", body)
        .call3(
            &js_sys::Object::new(),
            &method.into(),
            &prefix.into(),
            &times.into(),
        )
        .unwrap();
}

/// Waits for the failed writes of the current tab to land.
async fn landed_later() {
    let mut failed = false;
    for _ in 0..500 {
        failed |= matches!(fs::store().poll_writes(), Some(Err(_)));
        if !fs::store().busy() {
            assert!(failed, "nothing failed");
            return;
        }
        pause().await;
    }
    panic!("writes still in flight after 5 s");
}

fn empty_project(path: &Path) -> PathBuf {
    create_project_folder(path, &Project::new(), &registry(false)).unwrap()
}

#[wasm_bindgen_test]
async fn a_tab_never_follows_its_project_to_another_one_that_got_the_name() {
    let (dir, mut other, old, data) = two_tabs().await;
    let mut editing = Writer::open(&old, data, registry(false));
    let mut third = OtherTab::new();
    fs::swap_tab(&mut third);
    fs::store().load().await;
    fs::swap_tab(&mut third);
    fs::swap_tab(&mut other);
    let (desk, shelf) = (dir.join("Desk"), dir.join("Shelf"));
    fs::store().rename(&old, &desk).unwrap();
    fs::store().rename(&desk, &shelf).unwrap();
    assert_eq!(empty_project(&desk), desk);
    assert_eq!(empty_project(&old), old);
    stored().await;
    let names = [desk.clone(), old.clone(), shelf.clone()];
    assert_eq!(projects_in(&dir).await, names);

    // An edit goes to the project itself, and the tab lists the one that has its old name.
    fs::swap_tab(&mut other);
    editing.add_sketch("Edit");
    stored_or_told().await;
    let moved = FolderChange::Moved {
        from: old.clone(),
        to: shelf.clone(),
    };
    assert_eq!(told(), [moved]);
    assert!(fs::store().exists(&log_path(&old)));
    editing.autosave.move_to(shelf.clone());
    let stored_there = in_storage(&shelf).await;
    editing
        .take_in(&[fs::Changed {
            path: log_path(&shelf),
            stored: stored_there,
        }])
        .unwrap();
    settle(&mut editing).await;
    assert_eq!(steps(&in_storage(&shelf).await, data), ["Edit"]);

    // A tab that knows it at its first place moves it, not the one that is there.
    fs::swap_tab(&mut third);
    let table = dir.join("Table");
    fs::store().rename(&old, &table).unwrap();
    stored_or_told().await;
    told();
    let names = [desk.clone(), old.clone(), table.clone()];
    assert_eq!(projects_in(&dir).await, names);
    assert_eq!(steps(&in_storage(&table).await, data), ["Edit"]);

    // Deleted, and another project has the name.
    fs::store().remove_dir_all(&table).unwrap();
    stored_or_told().await;
    assert_eq!(empty_project(&table), table);
    stored().await;
    let another = in_storage(&table).await;
    fs::swap_tab(&mut third);
    editing.add_sketch("Late");
    stored_or_told().await;
    assert_eq!(told(), [FolderChange::Deleted(shelf)]);
    assert!(editing.holds_changes());
    assert_eq!(in_storage(&table).await, another);
}

#[wasm_bindgen_test]
async fn a_tab_never_deletes_or_replaces_another_project_that_got_the_name() {
    let (dir, mut other, old, data) = two_tabs().await;
    let mut editing = Writer::open(&old, data, registry(false));
    fs::swap_tab(&mut other);
    fs::store().remove_dir_all(&old).unwrap();
    assert_eq!(empty_project(&old), old);
    stored().await;
    let another = in_storage(&old).await;

    fs::swap_tab(&mut other);
    editing.add_sketch("Edit");
    stored_or_told().await;
    assert_eq!(told(), [FolderChange::Deleted(old.clone())]);
    // It lists the other project now, so its own comes back beside that.
    let kept = create_project_folder(&old, &editing.project, &editing.reg).unwrap();
    assert_eq!(kept, dir.join("Old (2)"));
    stored().await;
    assert_eq!(in_storage(&old).await, another);
    assert_eq!(steps(&in_storage(&kept).await, data), ["Edit"]);

    // The first tab knows nothing of that and deletes the project at the name another got.
    fs::store().remove_dir_all(&kept).unwrap();
    assert_eq!(empty_project(&kept), kept);
    stored().await;
    fs::swap_tab(&mut other);
    assert_eq!(empty_project(&kept), kept, "it knows of none");
    fs::store().remove_dir_all(&kept).unwrap();
    stored_or_told().await;
    assert_eq!(told(), []);
    assert_eq!(projects_in(&dir).await, [old, kept]);
}

#[wasm_bindgen_test]
async fn a_tab_never_follows_its_collection_to_another_one_that_got_the_name() {
    let (dir, mut other, old, data) = two_tabs().await;
    let mut editing = Writer::open(&old, data, registry(false));
    let mut third = OtherTab::new();
    fs::swap_tab(&mut third);
    fs::store().load().await;
    fs::swap_tab(&mut third);
    let beside = |name: &str| PathBuf::from(format!("{} {name}", dir.display()));
    let (garage, shop) = (beside("garage"), beside("shop"));
    fs::swap_tab(&mut other);
    fs::store().rename(&dir, &garage).unwrap();
    assert_eq!(empty_project(&old), old);
    stored().await;

    // A tab that knows only the first name renames the collection of its project.
    fs::swap_tab(&mut third);
    fs::store().rename(&dir, &shop).unwrap();
    stored_or_told().await;
    assert_eq!(told(), []);
    assert_eq!(projects_in(&shop).await, [shop.join("Old")]);
    assert_eq!(projects_in(&dir).await, [old.clone()]);
    fs::swap_tab(&mut third);

    fs::store().remove_dir_all(&old).unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    editing.add_sketch("Edit");
    stored_or_told().await;
    let moved = FolderChange::Moved {
        from: old,
        to: shop.join("Old"),
    };
    assert_eq!(told(), [moved]);
    assert_eq!(steps(&in_storage(&shop.join("Old")).await, data), [""; 0]);
}

#[wasm_bindgen_test]
async fn projects_created_with_one_name_in_two_tabs_are_both_kept() {
    let (dir, mut other, _, data) = two_tabs().await;
    let lamp = dir.join("Lamp");
    fs::swap_tab(&mut other);
    assert_eq!(empty_project(&lamp), lamp);
    stored().await;
    let first = in_storage(&lamp).await;

    fs::swap_tab(&mut other);
    assert_eq!(empty_project(&lamp), lamp, "it knows of none");
    let mut writer = Writer::open(&lamp, data, registry(false));
    let document = {
        let view = writer.project.create_view(&writer.reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let data = view
            .create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap())
            .primary;
        writer.project.apply_changes(cb, &writer.reg).unwrap();
        data
    };
    writer.data = document;
    writer.add_sketch("Right after");
    stored_or_told().await;
    let second = dir.join("Lamp (2)");
    let renamed = FolderChange::Renamed {
        from: lamp.clone(),
        to: second.clone(),
    };
    assert_eq!(told(), [renamed]);
    writer.autosave.move_to(second.clone());
    writer.add_sketch("Later");
    stored().await;
    assert_eq!(in_storage(&lamp).await, first);
    assert_eq!(
        steps(&in_storage(&second).await, document),
        ["Later", "Right after"]
    );
    assert_eq!(projects_in(&dir).await.len(), 3);
}

#[wasm_bindgen_test]
async fn collections_created_with_one_name_in_two_tabs_are_both_kept() {
    let (dir, mut other, _, _) = two_tabs().await;
    let beside = |name: &str| PathBuf::from(format!("{} {name}", dir.display()));
    let (shop, second) = (beside("shop"), beside("shop (2)"));
    fs::swap_tab(&mut other);
    assert_eq!(fs::store().create_folder(&shop, &[]).unwrap(), shop);
    stored().await;
    fs::swap_tab(&mut other);
    assert_eq!(fs::store().create_folder(&shop, &[]).unwrap(), shop);
    // Before it learns of the other one, and with a file to store first.
    fs::store()
        .write_blob(&dir.join("attachment"), &vec![7; 2_000_000])
        .unwrap();
    assert_eq!(empty_project(&shop.join("Lamp")), shop.join("Lamp"));
    stored_or_told().await;
    let renamed = FolderChange::Renamed {
        from: shop.clone(),
        to: second.clone(),
    };
    assert_eq!(told(), [renamed]);
    assert!(projects_in(&shop).await.is_empty());
    assert_eq!(projects_in(&second).await, [second.join("Lamp")]);
    assert!(fs::store().exists(&log_path(&second.join("Lamp"))));
}

#[wasm_bindgen_test]
async fn a_project_created_in_two_tabs_and_renamed_or_deleted_at_once_is_the_right_one() {
    let (dir, mut other, _, _) = two_tabs().await;
    let (lamp, light) = (dir.join("Lamp"), dir.join("Light"));
    fs::swap_tab(&mut other);
    empty_project(&lamp);
    empty_project(&light);
    stored().await;
    let first = in_storage(&lamp).await;
    let kept = in_storage(&light).await;

    // Moved on before the tab learns that both names were taken.
    fs::swap_tab(&mut other);
    empty_project(&lamp);
    let mine = fs::store().read(&log_path(&lamp)).unwrap();
    fs::store().rename(&lamp, &light).unwrap();
    stored_or_told().await;
    let second = dir.join("Light (2)");
    let renamed = FolderChange::Renamed {
        from: light.clone(),
        to: second.clone(),
    };
    assert_eq!(told(), [renamed]);
    assert_eq!(in_storage(&second).await, mine);

    empty_project(&lamp);
    fs::store().remove_dir_all(&lamp).unwrap();
    stored_or_told().await;
    assert_eq!(told(), []);
    assert_eq!(in_storage(&lamp).await, first);
    assert_eq!(in_storage(&light).await, kept);
    let names = [lamp, light, second, dir.join("Old")];
    assert_eq!(projects_in(&dir).await, sorted_paths(names));
}

fn sorted_paths(paths: impl Into<Vec<PathBuf>>) -> Vec<PathBuf> {
    let mut paths = paths.into();
    paths.sort();
    paths
}

#[wasm_bindgen_test]
async fn a_folder_change_that_failed_never_reaches_what_came_after_it() {
    let (dir, mut other, old, data) = two_tabs().await;
    // Deleted without and then with room for markers, both of which fail.
    failing("delete", &old.to_string_lossy(), 2);
    fs::store().remove_dir_all(&old).unwrap();
    assert_eq!(empty_project(&old), old);
    landed_later().await;
    assert_eq!(projects_in(&dir).await, [old.clone()]);
    let new = in_storage(&old).await;
    assert_eq!(fs::store().read(&log_path(&old)).unwrap(), new);

    // Renamed and then deleted.
    failing("delete", &old.to_string_lossy(), 1);
    let next = dir.join("Next");
    fs::store().rename(&old, &next).unwrap();
    fs::store().remove_dir_all(&next).unwrap();
    landed_later().await;
    assert!(projects_in(&dir).await.is_empty());

    // The other tab, which knew the first, replaced it before the deletion runs again.
    let project = Project::load(&new, &registry(false)).unwrap().project;
    create_project_folder(&old, &project, &registry(false)).unwrap();
    stored().await;
    failing("delete", &old.to_string_lossy(), 2);
    fs::store().remove_dir_all(&old).unwrap();
    while fs::store().poll_writes().is_none() {
        pause().await;
    }
    fs::swap_tab(&mut other);
    fs::store().load().await;
    fs::store().remove_dir_all(&old).unwrap();
    assert_eq!(empty_project(&old), old);
    stored().await;
    let theirs = in_storage(&old).await;
    fs::swap_tab(&mut other);
    stored_or_told().await;
    told();
    assert_eq!(in_storage(&old).await, theirs);
    let _ = data;
}

/// Waits until a write of the current tab failed, which it tries again only when asked how its
/// writes went.
async fn failed() {
    for _ in 0..500 {
        if matches!(fs::store().poll_writes(), Some(Err(_))) {
            return;
        }
        pause().await;
    }
    panic!("no write failed after 5 s");
}

#[wasm_bindgen_test]
async fn a_tab_that_goes_away_before_its_rename_landed_leaves_one_project_with_its_edit() {
    let (dir, mut other, old, data) = two_tabs().await;
    let mut leaving = Writer::open(&old, data, registry(false));
    let new = dir.join("New");
    failing("delete", &old.to_string_lossy(), 1);
    fs::store().rename(&old, &new).unwrap();
    leaving.autosave.move_to(new.clone());
    failed().await;
    leaving.add_sketch("Last");
    leaving.leave();
    drop(leaving);

    // The tab that stays has the project open, and the next page finds the edit too.
    fs::swap_tab(&mut other);
    fs::store().find_aside();
    stored_or_told().await;
    assert_eq!(told(), []);
    let mut next = OtherTab::new();
    fs::swap_tab(&mut next);
    fs::store().load().await;
    stored_or_told().await;
    assert_eq!(told(), []);
    assert_eq!(projects_in(&dir).await, [old.clone()]);
    let mut reopened = Writer::open(&old, data, registry(false));
    reopened.join_aside();
    reopened.save();
    settle(&mut reopened).await;
    reopened.save();
    assert_eq!(steps(&in_storage(&old).await, data), ["Last"]);
    assert_eq!((aside(&old), aside(&new)), (0, 0));
}

#[wasm_bindgen_test]
async fn what_a_tab_set_aside_before_its_rename_landed_stays_with_its_project() {
    let (dir, _, old, data) = two_tabs().await;
    let mut hiding = Writer::open(&old, data, registry(false));
    let new = dir.join("New");
    failing("delete", &old.to_string_lossy(), 1);
    fs::store().rename(&old, &new).unwrap();
    hiding.autosave.move_to(new.clone());
    failed().await;
    hiding.add_sketch("Hidden");
    hiding.leave();
    assert_eq!(aside(&new), 1);

    // The page was only hidden, so its rename lands after all.
    stored_or_told().await;
    settle(&mut hiding).await;
    assert_eq!(projects_in(&dir).await, [new.clone()]);
    assert_eq!(steps(&in_storage(&new).await, data), ["Hidden"]);
    hiding.save();
    assert_eq!((aside(&old), aside(&new)), (0, 0));

    // Renamed again and deleted before that landed: nothing is left to bring it back.
    failing("delete", &new.to_string_lossy(), 1);
    fs::store().rename(&new, &old).unwrap();
    hiding.autosave.move_to(old.clone());
    failed().await;
    hiding.add_sketch("Gone");
    hiding.leave();
    drop(hiding);
    fs::store().remove_dir_all(&old).unwrap();
    stored_or_told().await;
    let mut next = OtherTab::new();
    fs::swap_tab(&mut next);
    fs::store().load().await;
    stored_or_told().await;
    assert_eq!(told(), []);
    assert!(projects_in(&dir).await.is_empty());
}

#[wasm_bindgen_test]
async fn deleting_a_project_needs_no_room() {
    let (dir, mut other, old, data) = two_tabs().await;
    let mut editing = Writer::open(&old, data, registry(false));
    fs::swap_tab(&mut other);
    failing("put", "replaced ", 1);
    fs::store().remove_dir_all(&old).unwrap();
    stored().await;
    assert!(projects_in(&dir).await.is_empty());
    assert_eq!(empty_project(&old), old);
    stored().await;
    let new = in_storage(&old).await;
    fs::swap_tab(&mut other);
    editing.add_sketch("Edit");
    stored_or_told().await;
    assert_eq!(told(), [FolderChange::Deleted(old.clone())]);
    assert_eq!(in_storage(&old).await, new);
}

#[wasm_bindgen_test]
async fn a_project_deleted_without_a_marker_is_listed_again_with_the_edits_of_another_tab() {
    let (dir, mut other, old, data) = two_tabs().await;
    let mut editing = Writer::open(&old, data, registry(false));
    fs::swap_tab(&mut other);
    // As an older build deletes it.
    failing("put", "replaced ", 2);
    fs::store().remove_dir_all(&old).unwrap();
    stored().await;
    assert!(projects_in(&dir).await.is_empty());
    fs::swap_tab(&mut other);
    editing.add_sketch("Edit");
    stored_or_told().await;
    let restored = FolderChange::Restored {
        from: old.clone(),
        to: old.clone(),
    };
    assert_eq!(told(), [restored]);
    editing.add_sketch("Later");
    stored().await;
    assert_eq!(projects_in(&dir).await, [old.clone()]);
    assert_eq!(steps(&in_storage(&old).await, data), ["Edit", "Later"]);
}

#[wasm_bindgen_test]
async fn what_is_set_aside_moves_and_goes_only_with_its_project() {
    let (dir, mut other, old, _) = two_tabs().await;
    let ours = in_storage(&old).await;
    let set = |path: &Path, log: &[u8]| {
        fs::store().set_aside(&log_path(path), "late", log).unwrap();
    };
    set(&old, &ours);
    let new = dir.join("New");
    failing("delete", &old.to_string_lossy(), 1);
    fs::store().rename(&old, &new).unwrap();
    while fs::store().poll_writes().is_none() {
        pause().await;
    }
    assert_eq!(aside(&new), 1, "this tab finds it at the new name");
    fs::swap_tab(&mut other);
    assert_eq!(
        (aside(&old), aside(&new)),
        (1, 0),
        "the project is still there"
    );
    fs::swap_tab(&mut other);
    stored_or_told().await;
    assert_eq!((aside(&old), aside(&new)), (0, 1));

    // The name is another project's in storage, with something set aside too.
    let taken = dir.join("Taken");
    fs::swap_tab(&mut other);
    assert_eq!(empty_project(&taken), taken);
    stored().await;
    let theirs = in_storage(&taken).await;
    fs::store()
        .set_aside(&log_path(&taken), "theirs", &theirs)
        .unwrap();
    fs::swap_tab(&mut other);
    fs::store().rename(&new, &taken).unwrap();
    stored_or_told().await;
    let second = dir.join("Taken (2)");
    assert_eq!(told().len(), 1);
    assert_eq!(fs::store().aside(&log_path(&taken)), ["theirs"]);
    assert_eq!(fs::store().aside(&log_path(&second)), ["late"]);

    failing("delete", &second.to_string_lossy(), 2);
    fs::store().remove_dir_all(&second).unwrap();
    while fs::store().poll_writes().is_none() {
        pause().await;
    }
    assert_eq!(aside(&second), 1, "the project is still there");
    stored_or_told().await;
    assert_eq!((aside(&second), aside(&taken)), (0, 1));
    fs::store().drop_aside(&log_path(&taken), "theirs");
}

/// Sets a log that only moved the camera aside for `project`.
fn in_view_only(project: &Path) -> PathBuf {
    let bytes = Project::new().to_bytes(&registry(false)).unwrap();
    let name = format!("name{}", fs::VIEW_ONLY);
    let log = log_path(project);
    fs::store().set_aside(&log, &name, &bytes).unwrap();
    log
}

#[wasm_bindgen_test]
async fn a_comparison_finds_what_another_tab_stored_and_only_that() {
    wasm_libc::init();
    fs::store().load().await;
    let path = PathBuf::from(format!("/compared-{}.log", Uuid::new_v4()));
    let (first, second) = (Revision::of(b"first"), Revision::of(b"second"));
    fs::store().write_atomic(&path, b"first").unwrap();
    stored().await;
    let mut other = OtherTab::new();
    fs::swap_tab(&mut other);
    fs::store().load().await;
    fs::swap_tab(&mut other);

    assert!(!fs::store().report_replaced(&path, first));
    assert!(fs::store().busy(), "until storage was read");
    stored().await;
    assert!(fs::store().take_changed().is_empty());

    fs::store()
        .write_guarded(&path, b"second", Some(first), None)
        .unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    assert!(!fs::store().report_replaced(&path, first));
    let replaced = changed().await;
    assert_eq!(replaced[0].stored, b"second");
    assert!(
        fs::store().report_replaced(&path, first),
        "not taken in yet"
    );
    assert!(!fs::store().report_replaced(&path, second));
    assert!(fs::store()
        .write_guarded(&path, b"third", Some(second), None)
        .unwrap());
    stored().await;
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
async fn a_sweep_deletes_the_blobs_no_stored_project_names() {
    wasm_libc::init();
    let day = FRESH;
    // Another tab, whose mirror knows nothing of the project, sweeps.
    let mut sweeper = OtherTab::new();
    fs::swap_tab(&mut sweeper);
    fs::store().load().await;
    fs::swap_tab(&mut sweeper);
    fs::store().load().await;
    let root = PathBuf::from("/sweep");
    let reg = registry(false);
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    let named = cb.add_attachment(b"named".to_vec());
    project.apply_changes(cb, &reg).unwrap();
    let unused = AttachmentId::of(b"unused");
    for (id, bytes) in [(named, &b"named"[..]), (unused, &b"unused"[..])] {
        let path = attachment_path(&root, id);
        fs::store().write_blob(&path, bytes).unwrap();
        storage::layout::store_read(&root, id, b"read");
        while kept(&root, id).await.is_none() {
            pause().await;
        }
    }
    let path = root.join("Winch");
    create_project_folder(&path, &project, &reg).unwrap();
    stored().await;

    fs::swap_tab(&mut sweeper);
    let now = storage::layout::now_secs();
    let held = async |id| {
        let path = attachment_path(&root, id);
        fs::store().read_blob(&path).await.is_ok()
    };
    assert_eq!(
        fs::sweep_unused(&root, now).await.unwrap(),
        Swept::default()
    );
    let swept = fs::sweep_unused(&root, now + 2 * day).await.unwrap();
    assert_eq!((swept.set_aside, swept.deleted), (1, 0));
    let swept = fs::sweep_unused(&root, now + 31 * day).await.unwrap();
    assert_eq!(swept, Swept::default());
    assert!(held(unused).await, "its project may still be open");
    let swept = fs::sweep_unused(&root, now + 33 * day).await.unwrap();
    assert_eq!((swept.set_aside, swept.deleted), (0, 1));
    assert!(held(named).await && !held(unused).await);
    assert_eq!(kept(&root, named).await.as_deref(), Some(&b"read"[..]));
    assert_eq!(kept(&root, unused).await, None, "it goes with its file");

    // A project of a newer version may name any of them.
    fs::swap_tab(&mut sweeper);
    fs::store()
        .write_blob(&attachment_path(&root, unused), b"unused")
        .unwrap();
    fs::store()
        .write_atomic(&log_path(&path), b"CADARA\xff\xff newer")
        .unwrap();
    stored().await;
    assert!(fs::sweep_unused(&root, now + 2 * day).await.is_err());
    assert!(held(named).await && held(unused).await);
    fs::store().remove_dir_all(&path).unwrap();
    stored().await;
}

#[wasm_bindgen_test]
async fn a_tab_still_open_stores_the_files_of_a_project_another_tab_deleted() {
    wasm_libc::init();
    let root = storage::layout::projects_root();
    let path = root.join(format!("Open {}", Uuid::new_v4()));
    let bytes = Uuid::new_v4().to_string().into_bytes();
    let reg = registry(false);
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = view
        .create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap())
        .primary;
    let file = cb.add_attachment(bytes.clone());
    project.apply_changes(cb, &reg).unwrap();
    fs::store().load().await;
    storage::layout::store_attachment(&root, file, &bytes).unwrap();
    create_project_folder(&path, &project, &reg).unwrap();
    stored().await;
    let mut writer = Writer::open(&path, data, registry(false));
    writer.project.insert_attachment(file, bytes).unwrap();
    writer.autosave.note_stored(file);

    let mut other = OtherTab::new();
    fs::swap_tab(&mut other);
    fs::store().load().await;
    fs::store().remove_dir_all(&path).unwrap();
    stored().await;
    let (now, blob) = (storage::layout::now_secs(), attachment_path(&root, file));
    fs::sweep_unused(&root, now + 2 * FRESH).await.unwrap();
    assert!(fs::store().read_blob(&blob).await.is_ok());
    fs::sweep_unused(&root, now + 33 * FRESH).await.unwrap();
    assert!(fs::store().read_blob(&blob).await.is_err());

    fs::swap_tab(&mut other);
    writer.add_sketch("Still here");
    stored_or_told().await;
    assert_eq!(told(), [FolderChange::Deleted(path.clone())]);
    assert!(writer.holds_changes(), "its edit is stored nowhere");
    storage::files::create_deleted_again(&path, &writer.project, &writer.reg).unwrap();
    writer.autosave = writer.autosave.copy_at(path.clone(), &writer.project);
    writer.save();
    stored().await;
    assert!(fs::store().read_blob(&blob).await.is_ok());
    assert_eq!(steps(&in_storage(&path).await, data), ["Still here"]);
    fs::sweep_unused(&root, now + 66 * FRESH).await.unwrap();
    assert!(fs::store().read_blob(&blob).await.is_ok());
    fs::store().remove_dir_all(&path).unwrap();
    stored().await;
}

/// Runs `script` with what it returns.
async fn script(script: &str) {
    let promise: js_sys::Promise = js_sys::eval(&format!("(async () => {{ {script} }})()"))
        .expect("the script runs")
        .into();
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .expect("the script ends well");
}

#[wasm_bindgen_test]
async fn a_save_waits_for_no_kept_read_that_hangs_or_fails() {
    wasm_libc::init();
    fs::store().load().await;
    let root = storage::layout::projects_root();
    let path = root.join(format!("Kept {}", Uuid::new_v4()));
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
    let mut writer = Writer::open(&path, data, registry(false));
    let mut save = async |name: &str| {
        writer.add_sketch(name);
        let view = Arc::new(writer.project.create_view(&writer.reg).unwrap());
        let now = web_time::Instant::now();
        writer
            .autosave
            .poll(&writer.project, &view, &writer.reg, now);
        stored().await;
    };

    // A newer version waits for this connection to close, and every later one for the newer.
    script(
        "globalThis.cached = await new Promise((resolve, reject) => {
            const opened = indexedDB.open('cadara-cache', 1);
            opened.onupgradeneeded = () => opened.result.createObjectStore('reads');
            opened.onsuccess = () => resolve(opened.result);
            opened.onerror = reject;
        });
        globalThis.newer = new Promise((resolve) => {
            const opened = indexedDB.open('cadara-cache', 2);
            opened.onsuccess = () => { opened.result.close(); resolve(); };
        });",
    )
    .await;
    let bytes = Uuid::new_v4().to_string().into_bytes();
    let file = AttachmentId::of(&bytes);
    storage::layout::store_read(&root, file, b"read");
    storage::layout::store_attachment(&root, file, &bytes).unwrap();
    save("While it hangs").await;
    assert_eq!(steps(&in_storage(&path).await, data), ["While it hangs"]);
    assert!(fs::store()
        .read_blob(&attachment_path(&root, file))
        .await
        .is_ok());

    assert_eq!(kept(&root, file).await, None, "its file arrives without");

    // The newer version is there now, so the write fails.
    script("cached.close(); await newer;").await;
    storage::layout::store_read(&root, file, b"read");
    assert_eq!(kept(&root, file).await, None);
    assert!(fs::store().poll_writes().is_none());
    save("After it failed").await;
    assert_eq!(
        steps(&in_storage(&path).await, data),
        ["After it failed", "While it hangs"]
    );
    script(
        "await new Promise((resolve, reject) => {
            const gone = indexedDB.deleteDatabase('cadara-cache');
            gone.onsuccess = resolve;
            gone.onerror = reject;
        });",
    )
    .await;
    fs::store().remove_dir_all(&path).unwrap();
    stored().await;
}

#[wasm_bindgen_test]
async fn what_another_tab_did_to_a_file_is_read_from_storage() {
    wasm_libc::init();
    let mut tab = OtherTab::new();
    fs::swap_tab(&mut tab);
    fs::store().load().await;
    let dir = PathBuf::from(format!("/Personal/Copy {}", Uuid::new_v4()));
    let file = dir.join("project.cadara");
    fs::store().create_dir_all(&dir).unwrap();
    fs::store().write_atomic(&file, b"first").unwrap();
    stored().await;
    let storage = || fs::store().read_stored(file.clone());
    assert_eq!(storage().await.unwrap(), b"first");

    let mut other = OtherTab::new();
    fs::swap_tab(&mut other);
    fs::store().load().await;
    fs::store().write_atomic(&file, b"second").unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    assert_eq!(fs::store().read(&file).unwrap(), b"first");
    assert_eq!(storage().await.unwrap(), b"second");

    fs::swap_tab(&mut other);
    fs::store().remove_dir_all(&dir).unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    assert_eq!(fs::store().read(&file).unwrap(), b"first");
    let gone = storage().await.unwrap_err();
    assert_eq!(gone.kind(), std::io::ErrorKind::NotFound);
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

const RECENT: &[DatedList] = &[DatedList {
    field: "recent",
    id: &["path"],
    time: "opened",
}];

/// The JSON file at `path` as the current tab knows it.
fn known_json(path: &Path) -> serde_json::Value {
    fs::store().read(path).map_or_else(
        |_| serde_json::json!({ "recent": [], "touch": false }),
        |bytes| serde_json::from_slice(&bytes).unwrap(),
    )
}

/// The JSON file at `path` as a tab that loads storage now reads it.
async fn stored_json(path: &Path) -> serde_json::Value {
    let mut reader = OtherTab::new();
    fs::swap_tab(&mut reader);
    fs::store().load().await;
    let found = known_json(path);
    fs::swap_tab(&mut reader);
    found
}

/// Changes the JSON file at `path` as the app does the library state.
fn change_shared(path: &Path, change: impl FnOnce(&mut serde_json::Value)) {
    let before = known_json(path);
    let mut after = before.clone();
    change(&mut after);
    let fields = |value: &serde_json::Value| value.as_object().unwrap().clone();
    shared_json::change(path, fields(&before), fields(&after), RECENT).unwrap();
}

fn note_opened(path: &Path, project: &str, opened: u64) {
    change_shared(path, |state| {
        let recent = state["recent"].as_array_mut().unwrap();
        recent.retain(|entry| entry["path"] != project);
        recent.insert(0, serde_json::json!({ "path": project, "opened": opened }));
    });
}

/// A JSON file two tabs know, whose recents hold `Old`.
async fn shared_by_two_tabs() -> (PathBuf, OtherTab) {
    fs::store().load().await;
    let path = PathBuf::from(format!("/shared/{}/state.json", Uuid::new_v4()));
    note_opened(&path, "Old", 1);
    stored().await;
    let mut other = OtherTab::new();
    fs::swap_tab(&mut other);
    fs::store().load().await;
    fs::swap_tab(&mut other);
    (path, other)
}

#[wasm_bindgen_test]
async fn two_tabs_changing_one_json_file_keep_the_changes_of_both() {
    let (path, mut other) = shared_by_two_tabs().await;
    fs::swap_tab(&mut other);
    note_opened(&path, "Theirs", 5);
    note_opened(&path, "Old", 7);
    stored().await;

    fs::swap_tab(&mut other);
    note_opened(&path, "Mine", 6);
    note_opened(&path, "Old", 2);
    change_shared(&path, |state| state["touch"] = true.into());
    stored().await;
    let both = serde_json::json!({
        "recent": [
            { "path": "Old", "opened": 7 },
            { "path": "Mine", "opened": 6 },
            { "path": "Theirs", "opened": 5 },
        ],
        "touch": true,
    });
    assert_eq!(stored_json(&path).await, both);

    fs::swap_tab(&mut other);
    assert_ne!(known_json(&path), both, "it did not look yet");
    assert!(shared_json::look(&path, RECENT).unwrap());
    stored().await;
    assert_eq!(known_json(&path), both);

    // The first tab never makes a change again that landed long ago.
    let without = both.to_string().replace("true", "false");
    fs::store().write_atomic(&path, without.as_bytes()).unwrap();
    stored().await;
    fs::swap_tab(&mut other);
    note_opened(&path, "Later", 9);
    stored().await;
    let state = stored_json(&path).await;
    assert_eq!(state["touch"], false);
    assert_eq!(state["recent"].as_array().unwrap().len(), 4);
}

#[wasm_bindgen_test]
async fn a_change_of_a_json_file_that_failed_lands_beside_those_of_another_tab() {
    let (path, mut other) = shared_by_two_tabs().await;
    failing("put", &path.to_string_lossy(), 1);
    note_opened(&path, "Mine", 6);
    change_shared(&path, |state| state["touch"] = true.into());
    fs::swap_tab(&mut other);
    note_opened(&path, "Theirs", 5);
    stored().await;
    fs::swap_tab(&mut other);
    landed_later().await;

    let state = stored_json(&path).await;
    let recent = state["recent"].as_array().unwrap();
    let paths: Vec<_> = recent.iter().map(|entry| &entry["path"]).collect();
    assert_eq!(paths, ["Mine", "Theirs", "Old"]);
    assert_eq!(state["touch"], true);
}

#[wasm_bindgen_test]
async fn cleaning_the_relay_keeps_an_open_tabs_drafts_and_writes_behind_a_blob() {
    wasm_libc::init();
    let store = fs::store();
    store.load().await;
    let (path, data) = new_project("Relay cleanup").await;
    let mut drafts = DraftTab::open(&path);
    let mut writer = Writer::open(&path, data, registry(false));
    let document = drafts.view.documents().next().unwrap().id;
    let draft = |value| KeptDraft {
        branch: project::BranchId::main(),
        document,
        data,
        module: ModuleId::from_module::<ModelingModule>(),
        draft: serde_json::json!({ "value": value }),
    };
    let connection = storage::layout::connection_path(&projects_root());
    store
        .create_dir_all(&library_dir(&projects_root()))
        .unwrap();
    let legacy = br#"{"version":1,"local_network":false,"relay":{"address":"turn:relay.example","user":"alex","password":"fictional"}}"#;
    store.write_atomic(&connection, legacy).unwrap();
    stored().await;

    let attachment = path.join("attachment");
    store.write_blob(&attachment, &vec![7; 2_000_000]).unwrap();
    writer.add_sketch("Queued");
    drafts.keep(&[draft("pending")]);
    assert!(store.busy());
    let mut other = OtherTab::new();
    fs::swap_tab(&mut other);
    store.load().await;
    let cleaned = stored_json(&connection).await;
    assert!(cleaned["relay"].get("password").is_none());
    assert_eq!(cleaned["relay"]["password_required"], true);
    assert!(cleaned.get("service").is_none());
    fs::swap_tab(&mut other);
    stored().await;
    assert_eq!(
        store.read_blob(&attachment).await.unwrap(),
        vec![7; 2_000_000]
    );
    assert_eq!(steps(&in_storage(&path).await, data), ["Queued"]);
    assert_eq!(kept_in_storage(&path).await, ["pending"]);

    // The original handle must still accept edits after the cleanup.
    drafts.keep(&[draft("later")]);
    stored().await;
    assert_eq!(kept_in_storage(&path).await, ["later"]);
    store.remove_file(&connection).unwrap();
    stored().await;
}

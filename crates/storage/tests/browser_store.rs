//! Two tabs of one browser writing one project across an upgrade keep both their edits and the
//! old log once, in a real `IndexedDB`.
#![cfg(target_arch = "wasm32")]

use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use project::{AttachmentId, ChangeBuilder, DataId, ModuleId, ModuleRegistry, Project};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use storage::files::{create_project_folder, Autosave};
use storage::fs::{self, OtherTab};
use storage::layout::{
    attachment_path, backups_dir, card_cache_path, card_key_path, library_dir, log_path,
    projects_root,
};
use storage::recovery::OpenDraft;
use storage::unused::{Swept, FRESH};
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
    stored().await;
    assert!(writer.autosave.pending(), "the file is to be stored again");
    let view = Arc::new(writer.project.create_view(&writer.reg).unwrap());
    let polled = web_time::Instant::now();
    writer
        .autosave
        .poll(&writer.project, &view, &writer.reg, polled);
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

//! Writing a project that loading upgraded from an older module version keeps its old log
//! once, and two writers of one project folder keep each other's edits.
#![cfg(not(target_arch = "wasm32"))]

use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::persistent_user_data::UserChange;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, DocumentId, ModuleId, ModuleRegistry, Project, ProjectView};
use std::path::PathBuf;
use std::sync::Arc;
use storage::files::{create_project_folder, Autosave, SaveError};
use storage::layout::{backups_dir, log_path, recovery_path};
use storage::recovery::{KeptDraft, OpenDraft};
use uuid::Uuid;

/// The modules of a build, one version newer than the build of today when `newer`.
fn registry(newer: bool) -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    if newer {
        reg.pretend_newer_version(ModuleId::from_module::<ModelingModule>());
    }
    reg
}

thread_local! {
    static DRAFTS: std::cell::RefCell<Vec<KeptDraft>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The drafts a test set in [`DRAFTS`], standing in for the workspaces.
fn kept(_: &ProjectView, _: project::BranchId) -> Result<Vec<OpenDraft>, serde_json::Error> {
    Ok(DRAFTS.with_borrow(|drafts| drafts.iter().map(Into::into).collect()))
}

/// A project folder holding one empty part, saved by today's build.
struct Folder {
    root: PathBuf,
    path: PathBuf,
    document: DocumentId,
    data: DataId,
    saved: Vec<u8>,
    /// The files it started with.
    created: Vec<String>,
}

impl Folder {
    fn new() -> Self {
        let reg = registry(false);
        let mut project = Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let planned = view.create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap());
        let data = planned.primary;
        let document = DocumentId::from(planned);
        project.apply_changes(cb, &reg).unwrap();
        let root = std::env::temp_dir().join(format!("cadara-upgrade-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("Project");
        create_project_folder(&path, &project, &reg).unwrap();
        let saved = std::fs::read(log_path(&path)).unwrap();
        let mut folder = Self {
            root,
            path,
            document,
            data,
            saved,
            created: Vec::new(),
        };
        folder.created = folder.files();
        folder
    }

    fn stored(&self) -> Vec<u8> {
        std::fs::read(log_path(&self.path)).unwrap()
    }

    fn backups(&self) -> Vec<PathBuf> {
        std::fs::read_dir(backups_dir(&self.path))
            .map(|dir| dir.map(|entry| entry.unwrap().path()).collect())
            .unwrap_or_default()
    }

    /// The files in the project folder.
    fn files(&self) -> Vec<String> {
        let mut files: Vec<String> = std::fs::read_dir(&self.path)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        files
    }

    /// A writer that read the project folder as it is, with the modules of `reg`.
    fn open(&self, reg: ModuleRegistry) -> Writer {
        let stored = self.stored();
        let loaded = Project::load(&stored, &reg).unwrap();
        let autosave = Autosave::opened(
            self.path.clone(),
            &loaded.project,
            kept,
            &stored,
            loaded.upgraded,
        );
        Writer {
            project: loaded.project,
            reg,
            autosave,
            data: self.data,
            upgraded: loaded.upgraded,
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// One window with the project open.
struct Writer {
    project: Project,
    reg: ModuleRegistry,
    autosave: Autosave,
    data: DataId,
    upgraded: bool,
}

impl Writer {
    fn view(&self) -> Arc<ProjectView> {
        Arc::new(self.project.create_view(&self.reg).unwrap())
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
    }

    /// Hides a step for this user, as the app stores the camera and what is shown.
    fn set_user_state(&mut self) {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        data.apply_persistent_user(
            UserChange::SetStepVisibility(Uuid::new_v4(), Some(false)),
            &mut cb,
        );
        self.project.apply_user_state(cb, &self.reg).unwrap();
    }

    fn flush(&mut self) -> Result<(), SaveError> {
        let view = self.view();
        self.autosave.flush(&self.project, &view, &self.reg)
    }

    /// Joins what another writer stored in place of the log this one expected, as the app does,
    /// returning the error of a log it can not read.
    fn take_in_changes(&mut self) -> Result<usize, project::FromBytesError> {
        let changed = storage::fs::store().take_changed();
        for changed in &changed {
            let loaded = Project::load(&changed.stored, &self.reg)?;
            self.project
                .merge_remote(&loaded.project, &self.reg)
                .unwrap();
            self.autosave.rebase(&changed.stored, loaded.upgraded);
        }
        Ok(changed.len())
    }
}

/// The names of the steps of the part in the log `bytes`, read by today's build or a newer one.
fn steps(bytes: &[u8], data: DataId) -> Vec<String> {
    let reg = registry(modeling_version(bytes) > today());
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

/// The version of the modeling module of today's build.
fn today() -> u64 {
    registry(false)
        .version(ModuleId::from_module::<ModelingModule>())
        .unwrap()
        .into()
}

/// The version of the modeling module the log `bytes` was saved at.
fn modeling_version(bytes: &[u8]) -> u64 {
    let body: serde_json::Value =
        serde_json::from_slice(&project::format::decode(bytes).unwrap()).unwrap();
    let module = ModuleId::from_module::<ModelingModule>();
    body["modules"][serde_json::to_value(module).unwrap().as_str().unwrap()]
        .as_u64()
        .unwrap()
}

fn only_backup(folder: &Folder) -> PathBuf {
    let backups = folder.backups();
    assert_eq!(backups.len(), 1, "one copy of the old log: {backups:?}");
    backups[0].clone()
}

#[test]
fn opening_a_project_an_upgrade_reads_changes_nothing_on_disk() {
    let folder = Folder::new();
    let mut writer = folder.open(registry(true));
    assert!(
        writer.upgraded,
        "a log of an older module version loads as upgraded"
    );
    let view = writer.view();
    let start = web_time::Instant::now();
    for later in [0, 1, 5] {
        let now = start + std::time::Duration::from_secs(later);
        assert!(writer
            .autosave
            .poll(&writer.project, &view, &writer.reg, now)
            .is_none());
    }
    writer.flush().unwrap();
    assert_eq!(folder.stored(), folder.saved);
    assert_eq!(folder.files(), folder.created);
}

#[test]
fn closing_an_upgraded_project_that_only_moved_its_camera_leaves_its_file() {
    let folder = Folder::new();
    let mut writer = folder.open(registry(true));
    writer.set_user_state();
    writer.flush().unwrap();
    assert_eq!(
        folder.stored(),
        folder.saved,
        "user state alone waits for a change"
    );
    assert_eq!(folder.files(), folder.created);
    assert_eq!(writer.autosave.take_backup(), None);
    assert!(!writer.autosave.unsaved(&writer.project));

    writer.add_sketch("First");
    assert!(writer.autosave.unsaved(&writer.project));
    writer.flush().unwrap();
    assert_eq!(std::fs::read(only_backup(&folder)).unwrap(), folder.saved);
    let reg = registry(true);
    let stored = Project::from_bytes(&folder.stored(), &reg).unwrap();
    assert_eq!(
        stored.log_len(),
        writer.project.log_len(),
        "the held entries go out with it"
    );
}

#[test]
fn user_state_of_a_current_project_is_written_at_once() {
    let folder = Folder::new();
    let mut writer = folder.open(registry(false));
    writer.set_user_state();
    writer.flush().unwrap();
    assert_ne!(folder.stored(), folder.saved);
    assert!(folder.backups().is_empty());
}

#[test]
fn the_first_write_after_an_upgrade_keeps_the_old_log_once() {
    let folder = Folder::new();
    let mut writer = folder.open(registry(true));
    writer.add_sketch("First");
    writer.flush().unwrap();
    let backup = only_backup(&folder);
    assert_eq!(std::fs::read(&backup).unwrap(), folder.saved);
    assert_eq!(writer.autosave.take_backup(), Some(backup.clone()));
    assert_eq!(writer.autosave.take_backup(), None);
    assert_eq!(modeling_version(&folder.stored()), today() + 1);

    writer.add_sketch("Second");
    writer.flush().unwrap();
    assert_eq!(only_backup(&folder), backup);
    assert_eq!(writer.autosave.take_backup(), None);
    assert_eq!(steps(&folder.stored(), folder.data), ["First", "Second"]);
    let old = registry(false);
    assert!(
        Project::from_bytes(&folder.stored(), &old).is_err(),
        "today's build refuses what the newer one wrote"
    );
    assert!(Project::from_bytes(&std::fs::read(&backup).unwrap(), &old).is_ok());
}

#[test]
fn a_write_without_an_upgrade_keeps_no_copy() {
    let folder = Folder::new();
    let mut writer = folder.open(registry(false));
    assert!(!writer.upgraded);
    writer.add_sketch("First");
    writer.flush().unwrap();
    assert!(folder.backups().is_empty());
    assert_eq!(writer.autosave.take_backup(), None);
}

#[test]
fn a_failed_backup_blocks_the_write() {
    let folder = Folder::new();
    let mut writer = folder.open(registry(true));
    let obstacle = backups_dir(&folder.path);
    std::fs::write(&obstacle, b"not a folder").unwrap();
    writer.add_sketch("First");
    assert!(matches!(writer.flush(), Err(SaveError::Backup(_))));
    assert_eq!(folder.stored(), folder.saved, "the old log stays");
    assert_eq!(writer.autosave.take_backup(), None);

    std::fs::remove_file(&obstacle).unwrap();
    writer.flush().unwrap();
    assert_eq!(std::fs::read(only_backup(&folder)).unwrap(), folder.saved);
    assert_eq!(steps(&folder.stored(), folder.data), ["First"]);
}

#[test]
#[cfg(unix)]
fn retries_after_a_failed_write_keep_one_copy_of_the_old_log() {
    use std::os::unix::fs::PermissionsExt;

    let folder = Folder::new();
    let mut writer = folder.open(registry(true));
    std::fs::create_dir(backups_dir(&folder.path)).unwrap();
    let writable = std::fs::metadata(&folder.path).unwrap().permissions();
    std::fs::set_permissions(&folder.path, std::fs::Permissions::from_mode(0o555)).unwrap();
    writer.add_sketch("First");
    for _ in 0..4 {
        assert!(matches!(writer.flush(), Err(SaveError::Io(_))));
    }
    let kept = folder.backups();
    std::fs::set_permissions(&folder.path, writable).unwrap();
    assert_eq!(kept.len(), 1, "one copy across the retries: {kept:?}");
    assert_eq!(
        writer.autosave.take_backup(),
        None,
        "not kept until the write goes through"
    );

    writer.flush().unwrap();
    assert_eq!(only_backup(&folder), kept[0]);
    assert_eq!(std::fs::read(&kept[0]).unwrap(), folder.saved);
    assert_eq!(writer.autosave.take_backup(), Some(kept[0].clone()));
    assert_eq!(steps(&folder.stored(), folder.data), ["First"]);
}

#[test]
fn two_writers_from_one_loaded_file_both_keep_their_edits() {
    let folder = Folder::new();
    let mut a = folder.open(registry(false));
    let mut b = folder.open(registry(false));
    a.add_sketch("A");
    a.flush().unwrap();
    let written_by_a = folder.stored();

    b.add_sketch("B");
    b.flush().unwrap();
    assert_eq!(folder.stored(), written_by_a, "B leaves what A wrote");
    assert_eq!(b.take_in_changes().unwrap(), 1);
    b.flush().unwrap();
    assert_eq!(steps(&folder.stored(), folder.data), ["A", "B"]);

    a.add_sketch("A again");
    a.flush().unwrap();
    assert_eq!(a.take_in_changes().unwrap(), 1);
    a.flush().unwrap();
    assert_eq!(steps(&folder.stored(), folder.data), ["A", "A again", "B"]);
    assert!(folder.backups().is_empty());
}

#[test]
fn an_old_writer_meeting_an_upgraded_file_leaves_it_and_reads_it_as_newer() {
    let folder = Folder::new();
    let mut newer = folder.open(registry(true));
    let mut older = folder.open(registry(false));
    newer.add_sketch("Newer");
    newer.flush().unwrap();
    let upgraded = folder.stored();

    older.add_sketch("Older");
    older.flush().unwrap();
    assert_eq!(
        folder.stored(),
        upgraded,
        "the older writer leaves the upgraded log"
    );
    assert!(matches!(
        older.take_in_changes(),
        Err(project::FromBytesError::Version(
            project::VersionError::Newer(_)
        ))
    ));
    assert_eq!(std::fs::read(only_backup(&folder)).unwrap(), folder.saved);
}

#[test]
fn an_upgrading_writer_after_an_old_one_keeps_the_old_writers_log_and_both_edits() {
    let folder = Folder::new();
    let mut older = folder.open(registry(false));
    let mut newer = folder.open(registry(true));
    older.add_sketch("Older");
    older.flush().unwrap();
    let written_by_older = folder.stored();

    newer.add_sketch("Newer");
    newer.flush().unwrap();
    assert_eq!(folder.stored(), written_by_older);
    assert!(
        folder.backups().is_empty(),
        "nothing is kept before a write happens"
    );
    assert_eq!(
        newer.autosave.take_backup(),
        None,
        "no copy to tell about yet"
    );
    assert_eq!(newer.take_in_changes().unwrap(), 1);
    newer.flush().unwrap();
    let backup = only_backup(&folder);
    assert_eq!(std::fs::read(&backup).unwrap(), written_by_older);
    assert_eq!(newer.autosave.take_backup(), Some(backup));
    assert_eq!(steps(&folder.stored(), folder.data), ["Newer", "Older"]);
    assert_eq!(modeling_version(&folder.stored()), today() + 1);
}

#[test]
fn kept_drafts_come_back_across_an_upgrade_and_rewriting_them_keeps_the_log() {
    let folder = Folder::new();
    let draft = |value: u32| KeptDraft {
        branch: project::BranchId::main(),
        document: folder.document,
        data: folder.data,
        module: ModuleId::from_module::<ModelingModule>(),
        draft: serde_json::json!({ "value": value }),
    };
    storage::recovery::write(&folder.path, &[(&draft(1)).into()], &registry(false)).unwrap();
    let recovery = std::fs::read(recovery_path(&folder.path)).unwrap();

    let reg = registry(true);
    let read = storage::recovery::read(&folder.path, &reg).unwrap();
    assert_eq!(read, [draft(1)]);
    let mut writer = folder.open(reg);
    writer.autosave.note_kept(&read, &[]);
    DRAFTS.with_borrow_mut(|drafts| *drafts = vec![draft(1)]);
    writer.flush().unwrap();
    assert_eq!(
        std::fs::read(recovery_path(&folder.path)).unwrap(),
        recovery
    );

    DRAFTS.with_borrow_mut(|drafts| *drafts = vec![draft(2)]);
    writer.flush().unwrap();
    assert_eq!(
        folder.stored(),
        folder.saved,
        "a draft alone leaves the log"
    );
    assert!(folder.backups().is_empty());
    assert_eq!(
        storage::recovery::read(&folder.path, &writer.reg).unwrap(),
        [draft(2)]
    );

    writer.add_sketch("First");
    writer.flush().unwrap();
    assert_eq!(std::fs::read(only_backup(&folder)).unwrap(), folder.saved);
}

/// Saves as autosave does: a write that another writer kept waiting too long is tried again.
fn flush_until_saved(writer: &mut Writer) {
    loop {
        match writer.flush() {
            Err(SaveError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::yield_now();
            }
            saved => break saved.unwrap(),
        }
    }
}

#[test]
fn two_writers_saving_in_the_same_moment_never_lose_an_edit() {
    const ROUNDS: usize = 40;
    let folder = Arc::new(Folder::new());
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let lost = Arc::new(std::sync::Mutex::new(Vec::new()));
    let writers: Vec<_> = ["A", "B"]
        .into_iter()
        .map(|name| {
            let folder = Arc::clone(&folder);
            let barrier = Arc::clone(&barrier);
            let lost = Arc::clone(&lost);
            std::thread::spawn(move || {
                let mut writer = folder.open(registry(false));
                for round in 0..ROUNDS {
                    writer.add_sketch(&format!("{name}{round:02}"));
                    barrier.wait();
                    flush_until_saved(&mut writer);
                    while writer.take_in_changes().unwrap() > 0 {
                        flush_until_saved(&mut writer);
                    }
                    barrier.wait();
                    if name == "A" {
                        let stored = steps(&folder.stored(), folder.data);
                        let missing: Vec<String> = (0..=round)
                            .flat_map(|done| [format!("A{done:02}"), format!("B{done:02}")])
                            .filter(|edit| !stored.contains(edit))
                            .collect();
                        if !missing.is_empty() {
                            lost.lock()
                                .unwrap()
                                .push(format!("round {round}: {missing:?}"));
                        }
                    }
                    barrier.wait();
                }
            })
        })
        .collect();
    for writer in writers {
        writer.join().expect("no writer panics");
    }
    let lost = lost.lock().unwrap();
    assert!(
        lost.is_empty(),
        "saved edits missing from the file: {lost:?}"
    );
}

#[test]
fn a_write_waits_briefly_for_another_writer_and_fails_to_be_tried_again() {
    let folder = Folder::new();
    let mut writer = folder.open(registry(false));
    writer.add_sketch("First");
    let other = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.path.join("project.lock"))
        .unwrap();
    other.lock().unwrap();
    let started = std::time::Instant::now();
    let failed = writer.flush();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(1),
        "the drawing thread never waits long"
    );
    assert!(
        matches!(&failed, Err(SaveError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock),
        "{failed:?}"
    );
    assert_eq!(folder.stored(), folder.saved);

    drop(other);
    writer.flush().unwrap();
    assert_eq!(steps(&folder.stored(), folder.data), ["First"]);
}

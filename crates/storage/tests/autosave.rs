#![cfg(not(target_arch = "wasm32"))]

use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use std::path::{Path, PathBuf};
use std::time::Instant;
use storage::files::{deserialize_project, write_project, Autosave};
use storage::layout::{log_path, stored_attachment, viewer_path, waiting_path};
use uuid::Uuid;

/// The drafts of a project without open drafts.
fn no_drafts(
    _: &project::ProjectView,
    _: project::BranchId,
) -> Result<Vec<storage::recovery::OpenDraft>, serde_json::Error> {
    Ok(Vec::new())
}

struct Fixture {
    reg: project::ModuleRegistry,
    project: project::Project,
    data_id: project::DataId,
    dir: PathBuf,
    path: PathBuf,
}

impl Fixture {
    /// A project with one empty part, already written to a fresh directory.
    fn new() -> Self {
        let mut reg = project::ModuleRegistry::new();
        reg.register::<ModelingModule>();
        let mut project = project::Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = project::ChangeBuilder::from(&view);
        let data_id = view
            .create_document::<ModelingModule>(&mut cb, "/Part 1".try_into().unwrap())
            .primary;
        project.apply_changes(cb, &reg).unwrap();
        let dir = std::env::temp_dir().join(format!("cadara-autosave-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Project");
        std::fs::create_dir_all(&path).unwrap();
        write_project(&log_path(&path), &project, &reg).unwrap();
        Self {
            reg,
            project,
            data_id,
            dir,
            path,
        }
    }

    fn add_sketch(&mut self) {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view
            .open_data_by_id::<ModelingModule>(self.data_id)
            .unwrap();
        let mut cb = project::ChangeBuilder::from(&view);
        data.apply_persistent(
            ModelingTransaction::Create(Create {
                id: Uuid::new_v4(),
                before: None,
                name: "Sketch".into(),
                operation: ModelingOperation::Sketch(Sketch::default()),
                part_number: None,
                joins_touching: true,
                folder: None,
            }),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    fn view(&self) -> std::sync::Arc<project::ProjectView> {
        std::sync::Arc::new(self.project.create_view(&self.reg).unwrap())
    }

    fn steps_on_disk(&self, path: &Path) -> usize {
        let bytes = std::fs::read(log_path(path)).unwrap();
        let project = deserialize_project(&bytes, &self.reg).unwrap();
        let view = project.create_view(&self.reg).unwrap();
        let steps = view
            .open_data_by_id::<ModelingModule>(self.data_id)
            .unwrap()
            .persistent
            .steps()
            .len();
        steps
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn flush_writes_committed_changes() {
    let mut f = Fixture::new();
    let mut autosave = Autosave::new(f.path.clone(), &f.project, no_drafts);
    f.add_sketch();
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert_eq!(f.steps_on_disk(&f.path), 1);
    f.project.undo();
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert_eq!(f.steps_on_disk(&f.path), 0);
}

#[test]
fn poll_writes_once_changes_settle() {
    let mut f = Fixture::new();
    let mut autosave = Autosave::new(f.path.clone(), &f.project, no_drafts);
    let start = Instant::now();
    f.add_sketch();
    let view = f.view();
    assert!(autosave.poll(&f.project, &view, &f.reg, start).is_none());
    assert_eq!(f.steps_on_disk(&f.path), 0);
    assert!(matches!(
        autosave.poll(&f.project, &view, &f.reg, start + Autosave::QUIET),
        Some(Ok(()))
    ));
    assert_eq!(f.steps_on_disk(&f.path), 1);
    assert!(!autosave.pending());
}

#[test]
fn a_view_with_nothing_to_write_ends_the_wait() {
    let f = Fixture::new();
    let mut autosave = Autosave::new(f.path.clone(), &f.project, no_drafts);
    let (start, view) = (Instant::now(), f.view());
    assert!(autosave.poll(&f.project, &view, &f.reg, start).is_none());
    assert!(autosave.pending());
    let due = start + Autosave::QUIET;
    assert!(autosave.poll(&f.project, &view, &f.reg, due).is_none());
    assert!(!autosave.pending());
}

#[test]
fn poll_writes_during_continuous_changes() {
    let mut f = Fixture::new();
    let mut autosave = Autosave::new(f.path.clone(), &f.project, no_drafts);
    let start = Instant::now();
    let step = Autosave::QUIET / 2;
    let mut now = start;
    let mut added = 0;
    while now - start < Autosave::MAX_DELAY {
        f.add_sketch();
        added += 1;
        assert!(autosave.poll(&f.project, &f.view(), &f.reg, now).is_none());
        now += step;
    }
    f.add_sketch();
    assert!(matches!(
        autosave.poll(&f.project, &f.view(), &f.reg, now),
        Some(Ok(()))
    ));
    assert_eq!(f.steps_on_disk(&f.path), added + 1);
}

#[test]
fn flush_stores_new_attachments_once() {
    let mut f = Fixture::new();
    std::env::set_var("CADARA_PROJECTS_DIR", &f.dir);
    let mut autosave = Autosave::new(f.path.clone(), &f.project, no_drafts);
    let mut cb = project::ChangeBuilder::from(&f.project);
    let id = cb.add_attachment(b"blob".to_vec());
    f.project.apply_changes(cb, &f.reg).unwrap();
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();

    let stored = storage::layout::attachment_path(&f.dir, id);
    assert_eq!(
        stored_attachment(&std::fs::read(&stored).unwrap()).unwrap(),
        b"blob"
    );
    std::fs::remove_file(&stored).unwrap();
    f.add_sketch();
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert!(!stored.exists());
}

#[test]
fn flush_stores_an_attachment_added_again_after_its_bytes_went_missing() {
    let mut f = Fixture::new();
    std::env::set_var("CADARA_PROJECTS_DIR", &f.dir);
    let mut cb = project::ChangeBuilder::from(&f.project);
    let id = cb.add_attachment(b"blob".to_vec());
    f.project.apply_changes(cb, &f.reg).unwrap();
    let bytes = storage::files::serialize_project(&f.project, &f.reg).unwrap();
    f.project = deserialize_project(&bytes, &f.reg).unwrap();
    assert!(f.project.missing_attachments().contains(&id));

    let mut autosave = Autosave::new(f.path.clone(), &f.project, no_drafts);
    let mut cb = project::ChangeBuilder::from(&f.project);
    cb.add_attachment(b"blob".to_vec());
    f.project.apply_changes(cb, &f.reg).unwrap();
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();

    let stored = storage::layout::attachment_path(&f.dir, id);
    assert_eq!(
        stored_attachment(&std::fs::read(&stored).unwrap()).unwrap(),
        b"blob"
    );
}

#[test]
fn failed_attachment_write_keeps_the_saved_project() {
    let mut f = Fixture::new();
    std::env::set_var("CADARA_PROJECTS_DIR", &f.dir);
    let mut autosave = Autosave::new(f.path.clone(), &f.project, no_drafts);
    let mut cb = project::ChangeBuilder::from(&f.project);
    let id = cb.add_attachment(b"blob".to_vec());
    f.project.apply_changes(cb, &f.reg).unwrap();
    f.add_sketch();
    let stored = storage::layout::attachment_path(&f.dir, id);
    let store = stored.parent().unwrap();
    std::fs::create_dir_all(store.parent().unwrap()).unwrap();
    std::fs::write(store, b"not a folder").unwrap();

    assert!(autosave.flush(&f.project, &f.view(), &f.reg).is_err());
    assert_eq!(f.steps_on_disk(&f.path), 0);
    std::fs::remove_file(store).unwrap();
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert_eq!(f.steps_on_disk(&f.path), 1);
    assert_eq!(
        stored_attachment(&std::fs::read(&stored).unwrap()).unwrap(),
        b"blob"
    );
}

#[test]
fn writing_a_blob_replaces_a_corrupt_one() {
    let f = Fixture::new();
    let path = f.dir.join("blob");
    std::fs::write(&path, b"junk").unwrap();
    storage::fs::store().write_blob(&path, b"blob").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"blob");
}

/// What a guest sends who added two sketches, the last entry on top of the others.
fn guest_entries(f: &mut Fixture) -> Vec<project::LogEntry> {
    let mut guest = f.project.fork_replica(project::UserId::new());
    std::mem::swap(&mut guest, &mut f.project);
    f.add_sketch();
    f.add_sketch();
    std::mem::swap(&mut guest, &mut f.project);
    guest.missing_in(&f.project)
}

/// Nothing else changes, so only what waits calls for the write.
#[test]
fn an_entry_that_waits_is_written_beside_the_log_until_it_joins() {
    let mut f = Fixture::new();
    let mut autosave = Autosave::new(f.path.clone(), &f.project, no_drafts);
    let view = f.view();
    autosave.flush(&f.project, &view, &f.reg).unwrap();
    let sent = guest_entries(&mut f);
    let (child, parents) = sent.split_last().unwrap();
    f.project.receive(std::slice::from_ref(child), &f.reg);
    let start = Instant::now();
    assert!(autosave.poll(&f.project, &view, &f.reg, start).is_none());
    assert!(matches!(
        autosave.poll(&f.project, &view, &f.reg, start + Autosave::QUIET),
        Some(Ok(()))
    ));

    let bytes = std::fs::read(log_path(&f.path)).unwrap();
    f.project = deserialize_project(&bytes, &f.reg).unwrap();
    storage::beside::read(&f.path, &f.path, &mut f.project, &f.reg);
    assert_eq!(f.project.waiting().count(), 1);
    let mut autosave = Autosave::new(f.path.clone(), &f.project, no_drafts);
    f.project.receive(parents, &f.reg);
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert_eq!(f.steps_on_disk(&f.path), 2);
    assert!(!waiting_path(&f.path).exists());
}

#[test]
fn a_log_that_lost_refused_work_and_grew_again_is_written_whole() {
    let mut f = Fixture::new();
    f.add_sketch();
    let refused = f.project.log().last().unwrap().key();
    let mut autosave = Autosave::new(f.path.clone(), &f.project, no_drafts);
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert!(!autosave.unsaved(&f.project));

    let reasons = [(refused, project::Denial::ViewOnly)].into();
    let work = f.project.refused_work(&reasons).unwrap();
    let before = f.project.log_len();
    f.project.drop_refused(&work).unwrap();
    assert!(autosave.unsaved(&f.project));
    f.project.set_access(project::Access::Edit);
    while f.project.log_len() < before {
        f.add_sketch();
    }
    let kept = f.project.log().iter().map(project::LogEntry::key);
    let kept: Vec<_> = kept.collect();
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert!(!autosave.unsaved(&f.project));
    let bytes = std::fs::read(log_path(&f.path)).unwrap();
    let stored = deserialize_project(&bytes, &f.reg).unwrap();
    let stored = stored.log().iter().map(project::LogEntry::key);
    assert_eq!(stored.collect::<Vec<_>>(), kept);
}

#[test]
fn the_app_writes_a_log_that_lost_refused_work_by_itself() {
    let mut f = Fixture::new();
    f.add_sketch();
    let refused = f.project.log().last().unwrap().key();
    let mut autosave = Autosave::new(f.path.clone(), &f.project, no_drafts);
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    let reasons = [(refused, project::Denial::ViewOnly)].into();
    let work = f.project.refused_work(&reasons).unwrap();
    f.project.drop_refused(&work).unwrap();
    let view = f.view();
    let now = Instant::now();
    assert!(autosave.poll(&f.project, &view, &f.reg, now).is_none());
    let later = now + Autosave::QUIET;
    let wrote = autosave.poll(&f.project, &view, &f.reg, later);
    assert!(wrote.is_some_and(|wrote| wrote.is_ok()));
    assert_eq!(f.steps_on_disk(&f.path), 0);
}

/// The user of the install is not known yet, so the file may be theirs.
#[test]
fn the_file_of_a_viewer_stays_while_user_state_is_held() {
    let mut f = Fixture::new();
    f.project.set_user(project::UserId::new(), None);
    f.project.set_access(project::Access::View);
    storage::beside::write(&f.path, &f.project, &f.reg).unwrap();
    let theirs = std::fs::read(viewer_path(&f.path)).unwrap();

    f.project.set_user(project::UserId::new(), None);
    f.project.hold_user_state(true);
    let mut autosave = Autosave::new(f.path.clone(), &f.project, no_drafts);
    f.project.set_access(project::Access::Edit);
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert!(std::fs::read(viewer_path(&f.path)).unwrap() == theirs);
    f.project.hold_user_state(false);
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert!(!viewer_path(&f.path).exists(), "nothing is kept any more");
}

/// Another writer replaced the log, so the entry that joined is on disk only where it waited.
#[test]
fn a_held_back_save_leaves_the_file_of_what_waited() {
    let mut f = Fixture::new();
    let sent = guest_entries(&mut f);
    let (child, parents) = sent.split_last().unwrap();
    f.project.receive(std::slice::from_ref(child), &f.reg);
    let mut autosave = Autosave::new(f.path.clone(), &f.project, no_drafts);
    storage::beside::write(&f.path, &f.project, &f.reg).unwrap();
    f.project.receive(parents, &f.reg);
    let theirs = b"the log of another writer";
    std::fs::write(log_path(&f.path), theirs).unwrap();
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert!(autosave.held());
    assert!(waiting_path(&f.path).exists());
    autosave.rebase(theirs, false);
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert_eq!(f.steps_on_disk(&f.path), 2);
    assert!(!waiting_path(&f.path).exists());
}

#[test]
fn only_what_a_crash_can_not_take_counts_as_stored() {
    let mut f = Fixture::new();
    let mut autosave = Autosave::new(f.path.clone(), &f.project, no_drafts);
    let first = f.project.log_len();
    assert_eq!(autosave.stored(&f.project), first);
    f.add_sketch();
    assert_eq!(autosave.stored(&f.project), first);
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    let second = f.project.log_len();
    assert_eq!(autosave.stored(&f.project), second);

    // Another writer replaced the log, so the next entry is in no file.
    let ours = std::fs::read(log_path(&f.path)).unwrap();
    std::fs::write(log_path(&f.path), b"the log of another writer").unwrap();
    f.add_sketch();
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert!(autosave.held());
    assert_eq!(autosave.stored(&f.project), second);
    std::fs::write(log_path(&f.path), &ours).unwrap();
    autosave.rebase(&ours, false);
    assert_eq!(autosave.stored(&f.project), second);
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert_eq!(autosave.stored(&f.project), f.project.log_len());

    // A shorter log has to be written anew.
    let refused = f.project.log().last().unwrap().key();
    let reasons = [(refused, project::Denial::ViewOnly)].into();
    let work = f.project.refused_work(&reasons).unwrap();
    f.project.drop_refused(&work).unwrap();
    assert_eq!(autosave.stored(&f.project), 0);
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert_eq!(autosave.stored(&f.project), f.project.log_len());
}

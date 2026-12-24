//! Attachments no saved file names are set aside after a day and deleted a month later, and one
//! that a project, a backup, a kept draft or a waiting entry names stays, also when a file can't be read.
#![cfg(not(target_arch = "wasm32"))]

use project::{AttachmentId, ChangeBuilder, Project};
use std::path::{Path, PathBuf};
use storage::files::{create_project_folder, serialize_project, Autosave};
use storage::fs::{DiskStore, MemoryFs, MemoryStore, Store};
use storage::layout::{
    attachment_path, backups_dir, library_dir, log_path, now_secs, recovery_path, unused_dir,
    waiting_path,
};
use storage::unused::{sweep, SweepError, Swept, FRESH, KEPT_UNUSED};
use uuid::Uuid;

/// Runs `check` on a disk store over a fresh temp folder and on a memory store.
fn on_every_store(check: impl Fn(&dyn Store, &Path)) {
    let root = std::env::temp_dir().join(format!("cadara-unused-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    check(&DiskStore, &root);
    std::fs::remove_dir_all(&root).unwrap();

    let memory = MemoryStore::new(MemoryFs::default());
    let root = PathBuf::from("/projects");
    memory.create_dir_all(&root).unwrap();
    check(&memory, &root);
}

/// Stores `bytes` as an attachment now.
fn store_file(store: &dyn Store, root: &Path, bytes: &[u8]) -> AttachmentId {
    let id = AttachmentId::of(bytes);
    let stored = project::format::deflate(bytes);
    store
        .write_blob(&attachment_path(root, id), &stored)
        .unwrap();
    id
}

/// The log of a project that names the attachment holding `bytes`.
fn log_naming(bytes: &[u8]) -> Vec<u8> {
    let reg = modules::registry();
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    cb.add_attachment(bytes.to_vec());
    project.apply_changes(cb, &reg).unwrap();
    serialize_project(&project, &reg).unwrap()
}

fn write(store: &dyn Store, path: &Path, bytes: &[u8]) {
    store.create_dir_all(path.parent().unwrap()).unwrap();
    store.write_atomic(path, bytes).unwrap();
}

fn is_aside(store: &dyn Store, root: &Path, id: AttachmentId) -> bool {
    let aside = store.exists(&unused_dir(root).join(id.to_string()));
    assert_ne!(aside, store.exists(&attachment_path(root, id)));
    aside
}

#[test]
fn a_file_nothing_names_is_set_aside_after_a_day_and_deleted_after_a_month() {
    on_every_store(|store, root| {
        let id = store_file(store, root, b"unused");
        let stored = now_secs();
        assert_eq!(sweep(store, root, stored).unwrap(), Swept::default());
        assert!(
            !is_aside(store, root, id),
            "its log may still be on its way"
        );

        let swept = sweep(store, root, stored + FRESH + 60).unwrap();
        assert_eq!(swept.set_aside, 1);
        assert!(is_aside(store, root, id));

        let month = now_secs() + KEPT_UNUSED;
        sweep(store, root, month - 60).unwrap();
        assert!(is_aside(store, root, id));
        assert_eq!(sweep(store, root, month + 60).unwrap().deleted, 1);
        assert!(!store.exists(&unused_dir(root).join(id.to_string())));
    });
}

#[test]
fn what_a_project_a_backup_a_kept_draft_or_a_waiting_entry_names_stays() {
    on_every_store(|store, root| {
        let named =
            [&b"log"[..], b"old", b"new", b"waits"].map(|bytes| store_file(store, root, bytes));
        let unused = store_file(store, root, b"unused");
        let project = root.join("Collection").join("Winch");
        write(store, &log_path(&project), &log_naming(b"log"));
        let backup = backups_dir(&project).join("2026-12-20.log");
        write(store, &backup, &log_naming(b"old"));
        let drafts = format!(
            r#"{{"modules":{{}},"drafts":[{{"image":"{}"}}]}}"#,
            named[2]
        );
        let drafts = project::format::encode(drafts.as_bytes());
        write(store, &recovery_path(&root.join("Hoist")), &drafts);
        let waiting = format!(r#"{{"modules":{{}},"body":["{}"]}}"#, named[3]);
        let waiting = project::format::encode(waiting.as_bytes());
        write(store, &waiting_path(&project), &waiting);

        let swept = sweep(store, root, now_secs() + 2 * FRESH).unwrap();
        assert_eq!(swept.set_aside, 1);
        assert!(is_aside(store, root, unused));
        for id in named {
            assert!(!is_aside(store, root, id));
        }
    });
}

#[test]
fn a_project_of_a_newer_version_or_a_damaged_one_keeps_every_file() {
    on_every_store(|store, root| {
        let id = store_file(store, root, b"unused");
        let later = now_secs() + 2 * FRESH;
        let log = log_path(&root.join("Winch"));
        let mut newer = log_naming(b"other");
        newer[6..8].copy_from_slice(&u16::MAX.to_le_bytes());
        for unreadable in [&newer[..], b"no project", b""] {
            write(store, &log, unreadable);
            let swept = sweep(store, root, later);
            assert!(matches!(swept, Err(SweepError::Undecodable { .. })));
            assert!(!is_aside(store, root, id));
        }

        store.remove_file(&log).unwrap();
        assert_eq!(sweep(store, root, later).unwrap().set_aside, 1);
    });
}

#[test]
fn a_project_back_from_the_trash_takes_its_file_back() {
    on_every_store(|store, root| {
        let id = store_file(store, root, b"file");
        let later = now_secs() + 2 * FRESH;
        sweep(store, root, later).unwrap();
        assert!(is_aside(store, root, id));

        write(store, &log_path(&root.join("Winch")), &log_naming(b"file"));
        let swept = sweep(store, root, later + KEPT_UNUSED).unwrap();
        assert_eq!((swept.taken_back, swept.deleted), (1, 0));
        assert!(!is_aside(store, root, id));
    });
}

#[cfg(unix)]
#[test]
fn a_folder_that_can_not_be_followed_keeps_every_file() {
    let root = std::env::temp_dir().join(format!("cadara-unused-{}", Uuid::new_v4()));
    let id = store_file(&DiskStore, &root, b"file");
    let drive = root.with_extension("drive");
    let link = root.join("Drive");
    std::os::unix::fs::symlink(&drive, &link).unwrap();
    let later = now_secs() + 2 * FRESH;
    let assert_kept = || {
        let swept = sweep(&DiskStore, &root, later);
        assert!(matches!(&swept, Err(SweepError::Unreadable { path, .. }) if *path == root));
        let message = swept.unwrap_err().to_string();
        assert!(message.contains(&*link.to_string_lossy()), "{message}");
        assert!(!is_aside(&DiskStore, &root, id));
    };
    assert_kept();
    // The mount point of the drive is still there, without the drive.
    std::fs::create_dir(&drive).unwrap();
    assert_kept();

    // The drive is back, with the project that uses the file.
    write(
        &DiskStore,
        &log_path(&drive.join("Winch")),
        &log_naming(b"file"),
    );
    assert_eq!(sweep(&DiskStore, &root, later).unwrap(), Swept::default());
    std::fs::remove_dir_all(&drive).unwrap();
    std::fs::remove_file(&link).unwrap();
    assert_eq!(sweep(&DiskStore, &root, later).unwrap().set_aside, 1);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_date_ahead_of_the_clock_counts_as_new() {
    on_every_store(|store, root| {
        let id = store_file(store, root, b"unused");
        let before = now_secs() - 3 * FRESH;
        assert_eq!(sweep(store, root, before).unwrap(), Swept::default());
        assert!(!is_aside(store, root, id));

        sweep(store, root, now_secs() + 2 * FRESH).unwrap();
        assert!(is_aside(store, root, id));
        assert_eq!(sweep(store, root, before).unwrap(), Swept::default());
        assert!(is_aside(store, root, id));
    });
}

#[test]
fn a_project_deleted_while_open_stores_its_files_again() {
    let root = std::env::temp_dir().join(format!("cadara-unused-{}", Uuid::new_v4()));
    std::env::set_var("CADARA_PROJECTS_DIR", &root);
    let reg = modules::registry();
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    let id = cb.add_attachment(b"file".to_vec());
    project.apply_changes(cb, &reg).unwrap();
    let path = root.join("Winch");
    create_project_folder(&path, &project, &reg).unwrap();
    let mut autosave = Autosave::new(path.clone(), &project, |_, _| Ok(Vec::new()));

    // Another window deleted the log and a sweep the file.
    std::fs::remove_file(log_path(&path)).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    cb.add_attachment(b"another".to_vec());
    project.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(project.create_view(&reg).unwrap());
    autosave.flush(&project, &view, &reg).unwrap();
    assert!(attachment_path(&root, id).exists());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_file_stored_again_by_another_window_counts_as_new() {
    let root = std::env::temp_dir().join(format!("cadara-unused-{}", Uuid::new_v4()));
    let id = store_file(&DiskStore, &root, b"file");
    let path = attachment_path(&root, id);
    let days_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * FRESH);
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(days_ago).unwrap();

    // Another window imports the same file, and its log is not written yet.
    store_file(&DiskStore, &root, b"file");
    assert_eq!(
        sweep(&DiskStore, &root, now_secs()).unwrap(),
        Swept::default()
    );
    assert!(path.exists());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn what_was_read_from_a_file_goes_with_it() {
    on_every_store(|store, root| {
        let read = |id: AttachmentId| storage::layout::reads_dir(root).join(id.to_string());
        let ids = [&b"kept"[..], b"gone"].map(|bytes| store_file(store, root, bytes));
        for id in ids {
            store.write_cached(&read(id), b"read");
        }
        sweep(store, root, now_secs()).unwrap();
        assert!(ids.iter().all(|id| store.exists(&read(*id))));

        store.remove_file(&attachment_path(root, ids[1])).unwrap();
        sweep(store, root, now_secs()).unwrap();
        assert!(store.exists(&read(ids[0])));
        assert!(!store.exists(&read(ids[1])));
    });
}

#[test]
fn a_project_asking_for_an_unused_file_gets_it() {
    let root = std::env::temp_dir().join(format!("cadara-unused-{}", Uuid::new_v4()));
    let store = storage::fs::store();
    let id = store_file(store, &root, b"file");
    sweep(store, &root, now_secs() + 2 * FRESH).unwrap();
    assert!(is_aside(store, &root, id));

    storage::layout::request_attachment(&root, id);
    let [blob] = store.take_blobs().try_into().unwrap();
    assert_eq!(blob.path, attachment_path(&root, id));
    assert_eq!(
        storage::layout::stored_attachment(&blob.read.unwrap()).unwrap(),
        b"file"
    );
    assert!(!is_aside(store, &root, id));
    assert!(library_dir(&root).exists());
    std::fs::remove_dir_all(&root).unwrap();
}

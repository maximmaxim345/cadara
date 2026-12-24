//! The disk and the memory store keep the same promises: a guarded write replaces only the
//! content it expects and keeps the old one first, and files, folders and blobs behave alike.
#![cfg(not(target_arch = "wasm32"))]

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use storage::fs::{DiskStore, GuardedWriteError, MemoryFs, MemoryStore, Revision, Store};
use uuid::Uuid;

/// Runs `check` on a disk store over a fresh temp folder and on a memory store, each with an
/// empty projects root.
fn on_every_store(check: impl Fn(&dyn Store, &Path)) {
    let root = std::env::temp_dir().join(format!("cadara-stores-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    check(&DiskStore, &root);
    std::fs::remove_dir_all(&root).unwrap();

    let memory = MemoryStore::new(MemoryFs::default());
    let root = PathBuf::from("/projects");
    memory.create_dir_all(&root).unwrap();
    check(&memory, &root);
}

#[test]
fn a_guarded_write_replaces_only_the_content_it_expects() {
    on_every_store(|store, root| {
        let log = root.join("Project").join("project.log");
        store.create_dir_all(log.parent().unwrap()).unwrap();
        assert!(store.write_guarded(&log, b"first", None, None).unwrap());
        let first = Revision::of(b"first");
        assert!(store
            .write_guarded(&log, b"second", Some(first), None)
            .unwrap());
        assert!(store.take_changed().is_empty());

        let refused = store
            .write_guarded(&log, b"third", Some(first), None)
            .unwrap();
        assert!(!refused, "the log no longer holds what the write expects");
        assert_eq!(store.read(&log).unwrap(), b"second");
        let changed = store.take_changed();
        assert_eq!(changed.len(), 1);
        assert_eq!(
            (changed[0].path.as_path(), &changed[0].stored[..]),
            (&*log, &b"second"[..])
        );
        assert!(
            store.take_changed().is_empty(),
            "each refusal is reported once"
        );
    });
}

#[test]
fn a_guarded_write_keeps_the_old_content_once_before_replacing_it() {
    on_every_store(|store, root| {
        let folder = root.join("Project");
        let log = folder.join("project.log");
        let backup = folder.join("backups").join("2026-12-20.log");
        store.create_dir_all(&folder).unwrap();
        store.write_atomic(&log, b"old").unwrap();
        let old = Revision::of(b"old");
        assert!(store
            .write_guarded(&log, b"new", Some(old), Some(&backup))
            .unwrap());
        assert_eq!(store.read(&backup).unwrap(), b"old");
        assert_eq!(store.read(&log).unwrap(), b"new");

        // A blocked copy fails the write and leaves the log as it was.
        let blocked = folder.join("blocked");
        store.write_atomic(&blocked, b"a file").unwrap();
        let failed = store.write_guarded(
            &log,
            b"newer",
            Some(Revision::of(b"new")),
            Some(&blocked.join("copy.log")),
        );
        assert!(matches!(failed, Err(GuardedWriteError::Backup(_))));
        assert_eq!(store.read(&log).unwrap(), b"new");
    });
}

#[test]
fn a_file_is_created_only_while_none_or_an_unusable_one_is_there() {
    on_every_store(|store, root| {
        let dir = root.join(".library");
        let file = dir.join("user.json");
        let created = store.create_file(&file, b"first", None).unwrap();
        assert_eq!(created.as_deref(), Some(&b"first"[..]));
        let kept = dir.join("kept.json");
        for unusable in [None, Some((&b"bad"[..], &*kept))] {
            let found = store.create_file(&file, b"second", unusable).unwrap();
            assert_eq!(found.as_deref(), Some(&b"first"[..]));
        }
        assert!(!store.exists(&kept));

        store.write_atomic(&file, b"bad").unwrap();
        let replaced = store.create_file(&file, b"third", Some((b"bad", &kept)));
        assert_eq!(replaced.unwrap().as_deref(), Some(&b"third"[..]));
        assert_eq!(store.read(&file).unwrap(), b"third");
        assert_eq!(store.read(&kept).unwrap(), b"bad");
        let temp = |e: &storage::fs::Entry| e.path.extension().is_some_and(|e| e == "tmp");
        assert!(!store.list(&dir).unwrap().iter().any(temp));
    });
}

#[test]
fn files_folders_and_blobs_behave_alike() {
    on_every_store(|store, root| {
        let dir = root.join("Collection");
        store.create_dir(&dir).unwrap();
        assert_eq!(
            store.create_dir(&dir).unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        let file = dir.join("state.json");
        store.write_atomic(&file, b"{}").unwrap();
        let listed = store.list(&dir).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(
            (listed[0].path.as_path(), listed[0].is_dir),
            (&*file, false)
        );

        let moved = root.join("Moved");
        store.rename(&dir, &moved).unwrap();
        assert!(!store.exists(&file));
        assert_eq!(store.read(&moved.join("state.json")).unwrap(), b"{}");
        store.remove_file(&moved.join("state.json")).unwrap();
        store.remove_dir_all(&moved).unwrap();
        assert!(!store.exists(&moved));
        assert_eq!(store.read(&file).unwrap_err().kind(), ErrorKind::NotFound);

        let blob = root.join(".library").join("attachments").join("blob");
        store.write_blob(&blob, b"blob").unwrap();
        store.request_blob(&blob);
        let blobs = store.take_blobs();
        assert_eq!(blobs.len(), 1);
        assert_eq!(blobs[0].1.as_ref().unwrap(), b"blob");
        assert!(store.take_blobs().is_empty());
        assert!(!store.busy());
        assert!(store.poll_writes().is_none());
    });
}

#[test]
fn only_one_holds_a_path_until_it_lets_go() {
    let root = std::env::temp_dir().join(format!("cadara-stores-{}", Uuid::new_v4()));
    let path = storage::layout::hosting_path(&root, Uuid::from_u128(1));
    let other = storage::layout::hosting_path(&root, Uuid::from_u128(2));
    let first = DiskStore.hold(&path);
    assert!(first.is_some());
    assert!(DiskStore.hold(&path).is_none());
    assert!(DiskStore.hold(&other).is_some());
    drop(first);
    assert!(DiskStore.hold(&path).is_some());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn only_this_account_reads_a_file_with_secrets() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("cadara-stores-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let host = storage::layout::host_state_path(&root);
    DiskStore.create_file(&host, b"first", None).unwrap();
    assert_eq!(mode(&host), 0o600);
    let first = Some(Revision::of(b"first"));
    assert!(DiskStore
        .write_guarded(&host, b"second", first, None)
        .unwrap());
    assert_eq!(mode(&host), 0o600);
    let join = storage::layout::join_state_path(&root);
    // One an earlier build wrote for everybody.
    std::fs::write(&join, b"old").unwrap();
    DiskStore.write_atomic(&join, b"new").unwrap();
    assert_eq!(mode(&join), 0o600);
    std::fs::remove_dir_all(&root).unwrap();
}

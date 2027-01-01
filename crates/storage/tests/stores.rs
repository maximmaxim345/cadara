//! The disk and the memory store keep the same promises: a guarded write replaces only the
//! content it expects and keeps the old one first, and files, folders and blobs behave alike.
#![cfg(not(target_arch = "wasm32"))]

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use storage::fs::{
    DiskStore, GuardedWriteError, MemoryFs, MemoryStore, Revision, Rewritten, Store,
};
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
fn a_comparison_reports_only_a_file_another_writer_replaced() {
    on_every_store(|store, root| {
        let log = root.join("project.log");
        let first = Revision::of(b"first");
        assert!(!store.report_replaced(&log, first), "no file is there");
        store.write_atomic(&log, b"first").unwrap();
        assert!(!store.report_replaced(&log, first));
        assert!(store.take_changed().is_empty());

        store.write_atomic(&log, b"second").unwrap();
        assert!(store.report_replaced(&log, first));
        let changed = store.take_changed();
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].stored, b"second");
        assert_eq!(store.read(&log).unwrap(), b"second");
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
        let beside = root.join(".library").join("reads").join("blob");
        store.request_blob(&blob, &beside);
        store.write_cached(&beside, b"read");
        store.request_blob(&blob, &beside);
        let blobs = store.take_blobs();
        assert_eq!(blobs.len(), 2);
        assert_eq!(blobs[0].read.as_ref().unwrap(), b"blob");
        assert_eq!(blobs[0].beside, None);
        assert_eq!(blobs[1].beside.as_deref(), Some(&b"read"[..]));
        assert!(store.take_blobs().is_empty());
        assert!(!store.busy());
        assert!(store.poll_writes().is_none());
    });
}

/// How long that takes tells nobody whether another project has the file.
#[cfg(unix)]
#[test]
fn a_file_a_peer_sent_is_written_also_when_it_is_there() {
    use std::os::unix::fs::MetadataExt;
    let root = std::env::temp_dir().join(format!("cadara-sent-{}", uuid::Uuid::new_v4()));
    let blob = root.join("attachments").join("blob");
    let written = || std::fs::metadata(&blob).unwrap().ino();
    DiskStore.write_sent_blob(&blob, b"blob").unwrap();
    let first = written();
    DiskStore.write_blob(&blob, b"blob").unwrap();
    assert_eq!(written(), first);
    DiskStore.write_sent_blob(&blob, b"blob").unwrap();
    assert_ne!(written(), first);
    assert_eq!(std::fs::read(&blob).unwrap(), b"blob");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_rewrite_makes_a_file_from_what_it_holds() {
    on_every_store(|store, root| {
        let file = root.join("notes");
        let append = |line: &'static str| {
            store.rewrite(
                &file,
                Box::new(move |stored| {
                    let mut bytes = stored.last().cloned().unwrap_or_default();
                    bytes.extend_from_slice(line.as_bytes());
                    Ok(Rewritten::Bytes(bytes))
                }),
            )
        };
        store
            .rewrite(&file, Box::new(|_| Ok(Rewritten::Same)))
            .unwrap();
        assert!(!store.exists(&file));
        append("one ").unwrap();
        append("two").unwrap();
        assert_eq!(store.read(&file).unwrap(), b"one two");

        let refused = store.rewrite(&file, Box::new(|_| Err(ErrorKind::InvalidData.into())));
        assert_eq!(refused.unwrap_err().kind(), ErrorKind::InvalidData);
        assert_eq!(store.read(&file).unwrap(), b"one two");
        store
            .rewrite(&file, Box::new(|_| Ok(Rewritten::Removed)))
            .unwrap();
        assert!(!store.exists(&file));
    });
}

#[test]
fn folders_created_with_one_name_at_once_all_get_a_place_with_their_file() {
    on_every_store(|store, root| {
        let lamp = root.join("Collection").join("Lamp");
        for round in 0..20 {
            let lamp = lamp.with_file_name(format!("Lamp {round}"));
            let made: Vec<(PathBuf, Vec<u8>)> = std::thread::scope(|scope| {
                let windows: Vec<_> = (0..4_u8)
                    .map(|window| {
                        let lamp = &lamp;
                        scope.spawn(move || {
                            let bytes = vec![window; 1000];
                            let file = ("project.log", &bytes[..]);
                            (store.create_folder(lamp, &[file]).unwrap(), bytes)
                        })
                    })
                    .collect();
                windows.into_iter().map(|w| w.join().unwrap()).collect()
            });
            let mut names: Vec<_> = made.iter().map(|(path, _)| path.clone()).collect();
            names.sort();
            let numbered = |n| lamp.with_file_name(format!("Lamp {round} ({n})"));
            let expected = [lamp.clone(), numbered(2), numbered(3), numbered(4)];
            assert_eq!(names, expected);
            for (path, bytes) in made {
                assert_eq!(store.read(&path.join("project.log")).unwrap(), bytes);
            }
        }
        let listed = store.list(lamp.parent().unwrap()).unwrap();
        assert_eq!(listed.len(), 80, "nothing half made stays");
        let empty = store.create_folder(&lamp, &[]).unwrap();
        assert_eq!(empty, lamp);
        assert!(store.list(&empty).unwrap().is_empty());
        assert_ne!(store.create_folder(&lamp, &[]).unwrap(), lamp);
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
    for path in [
        storage::layout::viewer_path(&root),
        storage::layout::connection_path(&root),
    ] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        DiskStore.write_atomic(&path, b"first").unwrap();
        assert_eq!(mode(&path), 0o600);
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o644)).unwrap();
        DiskStore.write_atomic(&path, b"second").unwrap();
        assert_eq!(mode(&path), 0o600);
        assert_eq!(DiskStore.read(&path).unwrap(), b"second");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn reading_an_older_secret_restricts_it_without_changing_other_files() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    use storage::layout;

    let root = std::env::temp_dir().join(format!("cadara-stores-{}", Uuid::new_v4()));
    std::fs::create_dir_all(layout::library_dir(&root)).unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    for path in [
        layout::host_state_path(&root),
        layout::join_state_path(&root),
        layout::viewer_path(&root),
        layout::connection_path(&root),
    ] {
        std::fs::write(&path, b"old").unwrap();
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o444)).unwrap();
        assert_eq!(DiskStore.read(&path).unwrap(), b"old");
        assert_eq!(mode(&path), 0o400, "never add owner rights");
        std::fs::remove_file(path).unwrap();
    }

    let log = layout::log_path(&root);
    std::fs::write(&log, b"log").unwrap();
    std::fs::set_permissions(&log, PermissionsExt::from_mode(0o644)).unwrap();
    assert_eq!(DiskStore.read(&log).unwrap(), b"log");
    let viewer = layout::viewer_path(&root);
    symlink(&log, &viewer).unwrap();
    assert_eq!(DiskStore.read(&viewer).unwrap(), b"log");
    let join = layout::join_state_path(&root);
    std::fs::hard_link(&log, &join).unwrap();
    assert_eq!(DiskStore.read(&join).unwrap(), b"log");
    assert_eq!(mode(&log), 0o644);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn a_broken_link_to_connection_settings_is_not_a_missing_preference() {
    let root = std::env::temp_dir().join(format!("cadara-stores-{}", Uuid::new_v4()));
    std::fs::create_dir_all(storage::layout::library_dir(&root)).unwrap();
    let path = storage::layout::connection_path(&root);
    assert_eq!(
        DiskStore.read(&path).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    std::os::unix::fs::symlink(root.join("missing"), &path).unwrap();
    assert_ne!(
        DiskStore.read(&path).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    std::fs::remove_file(&path).unwrap();
    let library = storage::layout::library_dir(&root);
    std::fs::remove_dir(&library).unwrap();
    let elsewhere = root.join("elsewhere");
    std::os::unix::fs::symlink(&elsewhere, &library).unwrap();
    assert_ne!(
        DiskStore.read(&path).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    std::fs::create_dir(elsewhere).unwrap();
    assert_eq!(
        DiskStore.read(&path).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    std::fs::remove_dir_all(&root).unwrap();
}

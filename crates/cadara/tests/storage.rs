use cadara_lib::ui::storage::{Change, MemoryFs, Node};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Applies `changes` to persisted records the way the browser backend does.
fn persist(records: &mut BTreeMap<PathBuf, Node>, changes: Vec<Change>) {
    for change in changes {
        match change {
            Change::Put(path, node) => {
                records.insert(path, node);
            }
            Change::Delete(path) => {
                records.remove(&path);
            }
        }
    }
}

#[test]
fn reload_shows_the_renamed_files_and_folders() {
    let mut fs = MemoryFs::default();
    let mut records = BTreeMap::new();
    let root = Path::new("./CADara");
    persist(&mut records, fs.create_dir_all(&root.join("Work")).unwrap());
    persist(
        &mut records,
        fs.write(&root.join("Engine.cadara"), b"engine", 1).unwrap(),
    );
    persist(
        &mut records,
        fs.write(&root.join("Work/Drone.cadara"), b"drone", 2)
            .unwrap(),
    );
    persist(
        &mut records,
        fs.rename(&root.join("Engine.cadara"), &root.join("Motor.cadara"))
            .unwrap(),
    );
    persist(
        &mut records,
        fs.rename(&root.join("Work"), &root.join("Jobs")).unwrap(),
    );

    let reloaded = MemoryFs::from_records(records);

    assert_eq!(reloaded, fs);
    assert!(!reloaded.exists(&root.join("Engine.cadara")));
    assert_eq!(
        reloaded.read(&root.join("Jobs/Drone.cadara")).unwrap(),
        b"drone"
    );
}

#[test]
fn list_holds_only_direct_children() {
    let mut fs = MemoryFs::default();
    let root = Path::new("/CADara");
    fs.create_dir_all(&root.join(".library/thumbnails"))
        .unwrap();
    fs.write(&root.join(".library/state.json"), b"{}", 1)
        .unwrap();
    fs.write(&root.join("Engine.cadara"), b"engine", 1).unwrap();

    let listed: Vec<(PathBuf, bool)> = fs
        .list(root)
        .unwrap()
        .into_iter()
        .map(|e| (e.path, e.is_dir))
        .collect();
    assert_eq!(
        listed,
        [
            (root.join(".library"), true),
            (root.join("Engine.cadara"), false),
        ]
    );
}

#[test]
fn reload_drops_a_removed_file() {
    let mut fs = MemoryFs::default();
    let mut records = BTreeMap::new();
    let thumbnails = Path::new("./CADara/.library/thumbnails");
    persist(&mut records, fs.create_dir_all(thumbnails).unwrap());
    persist(
        &mut records,
        fs.write(&thumbnails.join("a.png"), b"png", 1).unwrap(),
    );
    persist(
        &mut records,
        fs.remove_file(&thumbnails.join("a.png")).unwrap(),
    );

    let reloaded = MemoryFs::from_records(records);

    assert!(!reloaded.exists(&thumbnails.join("a.png")));
}

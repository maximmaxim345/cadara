use modeling_module::ModelingModule;
use std::path::{Path, PathBuf};
use storage::files::write_project;
use storage::layout::{library_dir, log_path};
use workspace_kit::ui::library::{
    create_collection, describe_collection, load_state, move_project, record_document_opened,
    record_opened, rename_collection, scan, Listing, Reads, RenameCollectionError,
    RECENT_DOCUMENTS,
};

fn registry() -> project::ModuleRegistry {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg
}

fn fresh_root() -> PathBuf {
    let root = std::env::temp_dir().join(format!("cadara-library-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// Writes a project folder holding one part document at `document`.
fn write_part(reg: &project::ModuleRegistry, path: &Path, document: &str) {
    let mut project = project::Project::new();
    let view = project.create_view(reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let _ = view.create_document::<ModelingModule>(&mut cb, document.try_into().unwrap());
    project.apply_changes(cb, reg).unwrap();
    std::fs::create_dir_all(path).unwrap();
    write_project(&log_path(path), &project, reg).unwrap();
}

#[test]
fn scan_lists_project_folders_and_collections_but_not_app_state() {
    let reg = registry();
    let root = fresh_root();
    write_part(&reg, &root.join("Engine"), "/Parts/Crankshaft");
    write_part(&reg, &root.join("Work/Drone"), "/Frame");
    write_part(&reg, &root.join(".library/Hidden"), "/Ghost");
    std::fs::write(root.join("Loose.cadara"), b"an archive").unwrap();

    let listing = scan(
        &root,
        &reg,
        project::UserId::local(),
        &Listing::default(),
        &[],
        Reads::Now,
    );

    let collections: Vec<&str> = listing
        .collections
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(collections, ["Personal", "Work"]);
    let engine = listing.project(&root.join("Engine")).unwrap();
    assert_eq!(engine.collection, "Personal");
    assert_eq!(engine.documents.shown()[0].name, "Crankshaft");
    assert_eq!(
        engine.documents.shown()[0].folder,
        project::FolderPath::Path("/Parts".try_into().unwrap())
    );
    assert_eq!(
        listing
            .project(&root.join("Work/Drone"))
            .unwrap()
            .collection,
        "Work"
    );
    assert_eq!(listing.projects.len(), 2);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn scan_lists_a_loaded_project_from_memory() {
    let reg = registry();
    let root = fresh_root();
    write_part(&reg, &root.join("Engine"), "/On disk");
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let _ = view.create_document::<ModelingModule>(&mut cb, "/In memory".try_into().unwrap());
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();

    let path = root.join("Engine");
    let listing = scan(
        &root,
        &reg,
        project::UserId::local(),
        &Listing::default(),
        &[(&path, &project, &view)],
        Reads::Now,
    );

    let names: Vec<&str> = listing
        .project(&path)
        .unwrap()
        .documents
        .shown()
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(names, ["In memory"]);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_loaded_project_lists_its_new_documents_while_its_log_is_unchanged() {
    let reg = registry();
    let root = fresh_root();
    let path = root.join("Engine");
    let mut project = project::Project::new();
    std::fs::create_dir_all(&path).unwrap();
    write_project(&log_path(&path), &project, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let before = scan(
        &root,
        &reg,
        project::UserId::local(),
        &Listing::default(),
        &[(&path, &project, &view)],
        Reads::Now,
    );
    let mut cb = project::ChangeBuilder::from(&view);
    let _ = view.create_document::<ModelingModule>(&mut cb, "/Bracket".try_into().unwrap());
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();

    let listing = scan(
        &root,
        &reg,
        project::UserId::local(),
        &before,
        &[(&path, &project, &view)],
        Reads::Now,
    );

    assert_eq!(listing.project(&path).unwrap().documents.shown().len(), 1);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn recently_opened_projects_come_first() {
    let reg = registry();
    let root = fresh_root();
    write_part(&reg, &root.join("Old"), "/A");
    write_part(&reg, &root.join("New"), "/B");
    record_opened(&root, &root.join("Old"), 100).unwrap();
    record_opened(&root, &root.join("New"), 200).unwrap();
    record_opened(&root, &root.join("Old"), 300).unwrap();

    let listing = scan(
        &root,
        &reg,
        project::UserId::local(),
        &Listing::default(),
        &[],
        Reads::Now,
    );

    let names: Vec<&str> = listing.projects.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Old", "New"]);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn projects_opened_in_the_same_second_keep_the_order_they_were_opened() {
    let reg = registry();
    let root = fresh_root();
    for name in ["A", "B", "C"] {
        write_part(&reg, &root.join(name), "/D");
    }
    for name in ["B", "C", "A"] {
        record_opened(&root, &root.join(name), 100).unwrap();
    }

    let listing = scan(
        &root,
        &reg,
        project::UserId::local(),
        &Listing::default(),
        &[],
        Reads::Now,
    );

    let names: Vec<&str> = listing.projects.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["A", "C", "B"]);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn recent_documents_keep_the_latest_opening_of_each() {
    let reg = registry();
    let root = fresh_root();
    let path = root.join("Engine");
    write_part(&reg, &path, "/A");
    let ids: Vec<project::DocumentId> = (0..=RECENT_DOCUMENTS)
        .map(|_| serde_json::from_value(uuid::Uuid::new_v4().to_string().into()).unwrap())
        .collect();
    for (now, id) in (0..).zip(&ids) {
        record_document_opened(&root, &path, *id, None, now).unwrap();
    }
    record_document_opened(&root, &path, ids[5], None, 100).unwrap();

    let listing = scan(
        &root,
        &reg,
        project::UserId::local(),
        &Listing::default(),
        &[],
        Reads::Now,
    );

    let recent: Vec<project::DocumentId> = listing
        .recent_documents
        .iter()
        .map(|(_, id, _)| *id)
        .collect();
    let mut expected = vec![ids[5]];
    expected.extend(ids.iter().rev().filter(|id| **id != ids[5]));
    assert_eq!(recent, expected);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn unreadable_projects_stay_listed_with_their_error() {
    let reg = registry();
    let root = fresh_root();
    std::fs::create_dir_all(root.join("Broken")).unwrap();
    std::fs::write(log_path(&root.join("Broken")), b"not a project").unwrap();

    let listing = scan(
        &root,
        &reg,
        project::UserId::local(),
        &Listing::default(),
        &[],
        Reads::Now,
    );

    let broken = listing.project(&root.join("Broken")).unwrap();
    assert!(broken.error.is_some());
    assert!(broken.documents.shown().is_empty());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_project_with_an_entry_naming_a_later_one_lists_as_damaged() {
    let reg = registry();
    let root = fresh_root();
    let mut project = project::Project::new();
    let session = project.start_session().unwrap();
    let key = project::LogKey {
        lamport: 1,
        session,
    };
    project.write_unchecked(project::LogEntry::new(
        key,
        0,
        None,
        Some(vec![key]),
        project::LogPayload::Undo,
    ));
    let path = root.join("Broken");
    std::fs::create_dir_all(&path).unwrap();
    write_project(&log_path(&path), &project, &reg).unwrap();

    let listing = scan(
        &root,
        &reg,
        project::UserId::local(),
        &Listing::default(),
        &[],
        Reads::Now,
    );

    let error = listing.project(&path).unwrap().error.as_deref();
    assert_eq!(
        error,
        Some("The project file is damaged: an entry of its history names a later one.")
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn moved_projects_list_in_their_new_collection_and_stay_recent() {
    let reg = registry();
    let root = fresh_root();
    write_part(&reg, &root.join("Drone"), "/Frame");
    write_part(&reg, &root.join("Work/Drone"), "/Arm");
    record_opened(&root, &root.join("Drone"), 100).unwrap();

    let moved = move_project(&root, &root.join("Drone"), "Work").unwrap();

    assert_eq!(moved, root.join("Work/Drone (2)"));
    let listing = scan(
        &root,
        &reg,
        project::UserId::local(),
        &Listing::default(),
        &[],
        Reads::Now,
    );
    let recent = &listing.projects[0];
    assert_eq!(
        (recent.path.as_path(), recent.collection.as_str()),
        (moved.as_path(), "Work")
    );

    let back = move_project(&root, &moved, "Personal").unwrap();

    assert_eq!(back, root.join("Drone"));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn projects_two_windows_move_or_rename_to_one_name_at_once_both_stay() {
    let reg = registry();
    let root = fresh_root();
    create_collection(&root, "Work").unwrap();
    for round in 0..20 {
        let name = format!("Drone {round}");
        let moved = ["Left", "Right"].map(|collection| {
            let (root, from) = (root.clone(), root.join(collection).join(&name));
            write_part(&reg, &from, "/Frame");
            std::thread::spawn(move || move_project(&root, &from, "Work").unwrap())
        });
        let mut moved = moved.map(|moved| moved.join().unwrap());
        moved.sort();
        let second = format!("{name} (2)");
        assert_eq!(
            moved,
            [&name, &second].map(|name| root.join("Work").join(name))
        );
        assert!(moved.iter().all(|path| log_path(path).exists()));

        let (left, right) = (format!("Left {round}"), format!("Right {round}"));
        write_part(&reg, &root.join(&left).join("Drone"), "/Frame");
        write_part(&reg, &root.join(&right).join("Drone"), "/Arm");
        let renamed = [left, right].map(|from| {
            let (root, to) = (root.clone(), format!("Shop {round}"));
            std::thread::spawn(move || {
                let renamed = rename_collection(&root, &from, &to);
                let refused = matches!(renamed, Err(RenameCollectionError::Exists));
                assert_ne!(refused, !root.join(&from).exists(), "one is refused");
                refused
            })
        });
        let refused = renamed.map(|renamed| renamed.join().unwrap());
        assert_eq!(refused.iter().filter(|refused| **refused).count(), 1);
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_renamed_collection_keeps_its_projects_recents_and_details_and_leaves_its_neighbours() {
    let reg = registry();
    let root = fresh_root();
    create_collection(&root, "Work").unwrap();
    write_part(&reg, &root.join("Work/Drone"), "/Frame");
    write_part(&reg, &root.join("Workshop/Bench"), "/Top");
    let document = scan(
        &root,
        &reg,
        project::UserId::local(),
        &Listing::default(),
        &[],
        Reads::Now,
    )
    .project(&root.join("Work/Drone"))
    .unwrap()
    .documents
    .shown()[0]
        .id;
    record_opened(&root, &root.join("Work/Drone"), 100).unwrap();
    record_opened(&root, &root.join("Workshop").join("Bench"), 200).unwrap();
    record_document_opened(&root, &root.join("Work/Drone"), document, None, 100).unwrap();
    let icon = load_state(&root).collections["Work"].icon;

    rename_collection(&root, "Work", "Clients").unwrap();

    let listing = scan(
        &root,
        &reg,
        project::UserId::local(),
        &Listing::default(),
        &[],
        Reads::Now,
    );
    let drone = listing.project(&root.join("Clients/Drone")).unwrap();
    assert_eq!(
        (drone.collection.as_str(), drone.opened),
        ("Clients", Some(100))
    );
    assert_eq!(
        listing
            .project(&root.join("Workshop/Bench"))
            .unwrap()
            .opened,
        Some(200)
    );
    assert_eq!(
        listing.recent_documents,
        vec![(root.join("Clients/Drone"), document, None)]
    );
    let state = load_state(&root);
    assert!(!state.collections.contains_key("Work"));
    assert_eq!(state.collections["Clients"].icon, icon);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_collection_keeps_its_name_when_the_new_one_is_taken() {
    let reg = registry();
    let root = fresh_root();
    write_part(&reg, &root.join("Work/Drone"), "/Frame");
    std::fs::create_dir_all(root.join("Ideas")).unwrap();

    let taken = rename_collection(&root, "Work", "Ideas");
    let personal = rename_collection(&root, "Work", "Personal");

    assert!(matches!(taken, Err(RenameCollectionError::Exists)));
    assert!(matches!(personal, Err(RenameCollectionError::Exists)));
    assert!(log_path(&root.join("Work/Drone")).exists());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn draw_button_variants_missing_or_unknown_take_their_defaults_and_keep_the_rest_of_the_state() {
    let root = fresh_root();
    std::fs::create_dir_all(library_dir(&root)).unwrap();
    std::fs::write(
        library_dir(&root).join("state.json"),
        r#"{"recent":[{"path":"Old","opened":100}],"draw_variants":["CenterRectangle","Circle","Spiral"]}"#,
    )
    .unwrap();

    let state = load_state(&root);

    assert_eq!(state.recent.len(), 1);
    assert_eq!(
        serde_json::to_value(state.draw_variants).unwrap(),
        serde_json::json!(["CenterRectangle", "Circle", "Arc", "Polygon"])
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_renamed_collection_keeps_the_description_written_for_it() {
    let reg = registry();
    let root = fresh_root();
    create_collection(&root, "Work").unwrap();
    describe_collection(&root, "Work", " Client\nparts ").unwrap();
    rename_collection(&root, "Work", "Clients").unwrap();

    let listing = scan(
        &root,
        &reg,
        project::UserId::local(),
        &Listing::default(),
        &[],
        Reads::Now,
    );

    assert_eq!(listing.collections[1].name, "Clients");
    assert_eq!(listing.collections[1].description, "Client parts");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_move_stops_when_the_destination_disappears_or_becomes_a_project() {
    let reg = registry();
    let root = fresh_root();
    let lamp = root.join("Lamp");
    write_part(&reg, &lamp, "/Shade");
    create_collection(&root, "Work").unwrap();
    rename_collection(&root, "Work", "Archive").unwrap();
    assert!(move_project(&root, &lamp, "Work").is_err());
    let work = root.join("Work");
    write_part(&reg, &work, "/Desk");
    assert!(move_project(&root, &lamp, "Work").is_err());
    assert!(log_path(&lamp).is_file());
    assert!(!work.join("Lamp").exists());
    std::fs::remove_dir_all(&root).unwrap();
}

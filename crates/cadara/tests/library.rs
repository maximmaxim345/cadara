use cadara_lib::ui::files::write_project;
use cadara_lib::ui::library::{
    load_state, record_document_opened, record_opened, scan, set_hidden, Hidden, Listing,
    RECENT_DOCUMENTS,
};
use modeling_module::body::{BodyId, PartId};
use modeling_module::ModelingModule;
use std::path::{Path, PathBuf};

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

/// Writes a project holding one part document at `document`.
fn write_part(reg: &project::ModuleRegistry, path: &Path, document: &str) {
    let mut project = project::Project::new();
    let view = project.create_view(reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let mut doc = view.create_document(&mut cb, document.try_into().unwrap());
    let _ = doc.create_data::<ModelingModule>();
    project.apply_changes(cb, reg).unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    write_project(path, &project).unwrap();
}

#[test]
fn scan_lists_collections_and_documents_but_not_app_state() {
    let reg = registry();
    let root = fresh_root();
    write_part(&reg, &root.join("Engine.cadara"), "/Parts/Crankshaft");
    write_part(&reg, &root.join("Work/Drone.cadara"), "/Frame");
    write_part(&reg, &root.join(".library/Hidden.cadara"), "/Ghost");

    let listing = scan(&root, &reg, &Listing::default());

    let collections: Vec<&str> = listing
        .collections
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(collections, ["Personal", "Work"]);
    let engine = listing.project(&root.join("Engine.cadara")).unwrap();
    assert_eq!(engine.collection, "Personal");
    assert_eq!(engine.documents[0].name, "Crankshaft");
    assert_eq!(
        engine.documents[0].folder,
        project::FolderPath::Path("/Parts".try_into().unwrap())
    );
    assert_eq!(
        listing
            .project(&root.join("Work/Drone.cadara"))
            .unwrap()
            .collection,
        "Work"
    );
    assert_eq!(listing.projects.len(), 2);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn recently_opened_projects_come_first() {
    let reg = registry();
    let root = fresh_root();
    write_part(&reg, &root.join("Old.cadara"), "/A");
    write_part(&reg, &root.join("New.cadara"), "/B");
    record_opened(&root, &root.join("Old.cadara"), 100).unwrap();
    record_opened(&root, &root.join("New.cadara"), 200).unwrap();
    record_opened(&root, &root.join("Old.cadara"), 300).unwrap();

    let listing = scan(&root, &reg, &Listing::default());

    let names: Vec<&str> = listing.projects.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Old", "New"]);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn recent_documents_keep_the_latest_opening_of_each() {
    let reg = registry();
    let root = fresh_root();
    let path = root.join("Engine.cadara");
    write_part(&reg, &path, "/A");
    let ids: Vec<project::DocumentId> = (0..=RECENT_DOCUMENTS)
        .map(|_| serde_json::from_value(uuid::Uuid::new_v4().to_string().into()).unwrap())
        .collect();
    for (now, id) in (0..).zip(&ids) {
        record_document_opened(&root, &path, *id, now).unwrap();
    }
    record_document_opened(&root, &path, ids[5], 100).unwrap();

    let listing = scan(&root, &reg, &Listing::default());

    let recent: Vec<project::DocumentId> =
        listing.recent_documents.iter().map(|(_, id)| *id).collect();
    let mut expected = vec![ids[5]];
    expected.extend(ids.iter().rev().filter(|id| **id != ids[5]));
    assert_eq!(recent, expected);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn unreadable_projects_stay_listed_with_their_error() {
    let reg = registry();
    let root = fresh_root();
    std::fs::write(root.join("Broken.cadara"), b"not a project").unwrap();

    let listing = scan(&root, &reg, &Listing::default());

    let broken = listing.project(&root.join("Broken.cadara")).unwrap();
    assert!(broken.error.is_some());
    assert!(broken.documents.is_empty());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn hidden_parts_survive_a_reload_per_document() {
    let root = fresh_root();
    let document: project::DocumentId =
        serde_json::from_value(serde_json::json!(uuid::Uuid::new_v4())).unwrap();
    let hidden = Hidden {
        steps: [uuid::Uuid::new_v4()].into(),
        parts: [PartId::Body(BodyId {
            step: uuid::Uuid::new_v4(),
            seed: None,
            index: 1,
        })]
        .into(),
    };

    set_hidden(&root, document, hidden.clone()).unwrap();
    assert_eq!(load_state(&root).hidden.get(&document), Some(&hidden));
    set_hidden(&root, document, Hidden::default()).unwrap();
    assert!(load_state(&root).hidden.is_empty());
}

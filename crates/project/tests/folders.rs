mod common;
use common::{minimal_test_module::MinimalTestModule, setup_project};
use serde::de::DeserializeSeed;

use project::*;

fn path(p: &str) -> Path {
    Path::new(p.to_string()).unwrap()
}

/// Applies the changes `record` plans against the current view.
fn apply(setup: &mut common::ProjectSetup, record: impl FnOnce(&ProjectView, &mut ChangeBuilder)) {
    let view = setup.view();
    let mut cb = ChangeBuilder::from(&view);
    record(&view, &mut cb);
    setup.project.apply_changes(cb, &setup.reg).unwrap();
}

#[test]
fn moving_a_folder_moves_everything_inside_and_keeps_data() {
    let mut p = setup_project();
    let doc1 = p.doc1;
    apply(&mut p, |view, cb| {
        view.create_folder(cb, path("/Parts/Bolts")).unwrap();
        view.create_folder(cb, path("/Parts2")).unwrap();
        view.open_document(doc1)
            .unwrap()
            .move_to_folder(cb, FolderPath::Path(path("/Parts")))
            .unwrap();
    });
    apply(&mut p, |view, cb| {
        view.move_folder(cb, &path("/Parts"), path("/Kit/Parts"))
            .unwrap();
    });

    let view = p.view();
    let doc = view.open_document(p.doc1).unwrap();
    assert_eq!(doc.path(), Some(&path("/Kit/Parts/doc1")));
    assert!(doc
        .open_data_by_id::<MinimalTestModule>(p.doc1_minimal_data)
        .is_some());
    let folders: Vec<_> = view.folders().into_iter().collect();
    assert_eq!(
        folders,
        [
            path("/Kit"),
            path("/Kit/Parts"),
            path("/Kit/Parts/Bolts"),
            path("/Parts2")
        ]
    );
}

#[test]
fn empty_folders_survive_saving() {
    let mut p = setup_project();
    apply(&mut p, |view, cb| {
        view.create_folder(cb, path("/Empty")).unwrap();
    });

    let json = serde_json::to_string(&p.project).unwrap();
    let seed = ProjectDeserializer { registry: &p.reg };
    let loaded = seed
        .deserialize(&mut serde_json::Deserializer::from_str(&json))
        .unwrap();
    assert!(loaded
        .create_view(&p.reg)
        .unwrap()
        .folders()
        .contains(&path("/Empty")));
}

#[test]
fn moves_onto_taken_names_are_rejected() {
    let mut p = setup_project();
    apply(&mut p, |view, cb| {
        view.create_folder(cb, path("/A")).unwrap();
        view.create_folder(cb, path("/B")).unwrap();
    });

    let view = p.view();
    let mut cb = ChangeBuilder::from(&view);
    assert_eq!(
        view.move_folder(&mut cb, &path("/A"), path("/B")),
        Err(MoveFolderError::NameTaken)
    );
    assert_eq!(
        view.move_folder(&mut cb, &path("/A"), path("/doc2")),
        Err(MoveFolderError::NameTaken)
    );
    assert_eq!(
        view.move_folder(&mut cb, &path("/A"), path("/A/Inner")),
        Err(MoveFolderError::IntoItself)
    );
    assert_eq!(
        view.create_folder(&mut cb, path("/doc1")),
        Err(CreateFolderError::NameTaken)
    );
}

#[test]
fn deleting_a_folder_deletes_only_its_documents() {
    let mut p = setup_project();
    let doc1 = p.doc1;
    apply(&mut p, |view, cb| {
        view.open_document(doc1)
            .unwrap()
            .move_to_folder(cb, FolderPath::Path(path("/Old")))
            .unwrap();
    });
    apply(&mut p, |view, cb| view.delete_folder(cb, &path("/Old")));

    let view = p.view();
    assert!(view.open_document(p.doc1).is_none());
    assert!(view
        .open_data_by_id::<MinimalTestModule>(p.doc1_minimal_data)
        .is_none());
    assert!(view.open_document(p.doc2).is_some());
    assert!(view.folders().is_empty());
}

#[test]
fn deleting_a_folder_keeps_documents_another_session_moved_into_it() {
    let mut p = setup_project();
    let mut other = p.project.fork_replica(UserId::new());
    let (doc1, doc2) = (p.doc1, p.doc2);
    apply(&mut p, |view, cb| {
        view.open_document(doc1)
            .unwrap()
            .move_to_folder(cb, FolderPath::Path(path("/Old")))
            .unwrap();
    });
    // Orders the deletion after the other session's move, which opens a session first.
    apply(&mut p, |view, cb| {
        view.create_folder(cb, path("/New")).unwrap()
    });
    apply(&mut p, |view, cb| view.delete_folder(cb, &path("/Old")));

    let other_view = other.create_view(&p.reg).unwrap();
    let mut cb = ChangeBuilder::from(&other_view);
    other_view
        .open_document(doc2)
        .unwrap()
        .move_to_folder(&mut cb, FolderPath::Path(path("/Old")))
        .unwrap();
    other.apply_changes(cb, &p.reg).unwrap();
    p.project.merge_remote(&other, &p.reg).unwrap();

    let view = p.view();
    assert!(view.open_document(doc1).is_none());
    assert_eq!(
        view.open_document(doc2).unwrap().path(),
        Some(&path("/Old/doc2"))
    );
}

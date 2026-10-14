mod common;

use common::*;
use project::{ChangeBuilder, ModuleId, ModuleRegistry, Project, TrackedProjectView};
use std::sync::Arc;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    reg.register::<TestModule>();
    reg
}

#[test]
fn a_new_document_holds_its_primary_data_and_takes_its_module_as_kind() {
    let reg = registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let planned = view.create_document::<TestModule>(&mut cb, "/d".try_into().unwrap());
    let (doc, primary) = (planned.id, planned.primary);
    project.apply_changes(cb, &reg).unwrap();

    let view = project.create_view(&reg).unwrap();
    let document = view.open_document(doc).unwrap();
    assert_eq!(document.primary(), primary);
    assert_eq!(document.kind(), Some(ModuleId::from_module::<TestModule>()));
    assert_eq!(view.owner_of(primary), Some(doc));
}

#[test]
fn deleting_the_primary_data_leaves_the_document_without_kind() {
    let reg = registry();
    let p = setup_project();
    let mut project = p.project;
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<MinimalTestModule>(p.doc1_minimal_data)
        .unwrap()
        .delete(&mut cb);
    project.apply_changes(cb, &reg).unwrap();

    let view = project.create_view(&reg).unwrap();
    assert_eq!(view.open_document(p.doc1).unwrap().kind(), None);
    assert_eq!(view.owner_of(p.doc1_minimal_data), None);
}

#[test]
fn moving_data_deleted_meanwhile_adds_nothing_to_the_document() {
    let reg = registry();
    let p = setup_project();
    let mut project = p.project;
    let before = project.create_view(&reg).unwrap();

    let mut cb = ChangeBuilder::from(&before);
    before
        .open_data_by_id::<MinimalTestModule>(p.orphan_minimal_data)
        .unwrap()
        .delete(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let mut cb = ChangeBuilder::from(&before);
    before
        .open_data_by_id::<MinimalTestModule>(p.orphan_minimal_data)
        .unwrap()
        .move_to_document(&before.open_document(p.doc2).unwrap(), &mut cb);
    project.apply_changes(cb, &reg).unwrap();

    let view = project.create_view(&reg).unwrap();
    assert_eq!(view.owner_of(p.orphan_minimal_data), None);
}

#[test]
fn a_cache_reading_the_owner_of_data_is_invalid_once_the_data_moves() {
    let reg = registry();
    let p = setup_project();
    let mut project = p.project;
    let view = Arc::new(project.create_view(&reg).unwrap());
    let (tracked, recorder) = TrackedProjectView::new(Arc::clone(&view));
    assert_eq!(tracked.owner_of(p.orphan_minimal_data), None);
    let validator = recorder.freeze();

    let mut cb = ChangeBuilder::from(&*view);
    view.open_data_by_id::<MinimalTestModule>(p.orphan_minimal_data)
        .unwrap()
        .move_to_document(&view.open_document(p.doc2).unwrap(), &mut cb);
    project.apply_changes(cb, &reg).unwrap();

    let moved = project.create_view(&reg).unwrap();
    assert!(!validator.is_cache_valid(&view, &moved));
}

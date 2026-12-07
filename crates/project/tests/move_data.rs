mod common;

use common::*;
use project::{ChangeBuilder, DataId, DocumentId, ModuleId, MoveDataError, Project};

/// The setup project plus a second, non-primary data in `doc1` holding 5.
fn with_inline_data() -> (ProjectSetup, DataId) {
    let mut p = setup_project();
    let view = p.view();
    let mut cb = ChangeBuilder::from(&view);
    let document = view.open_document(p.doc1).unwrap();
    let mut data = document.create_data::<MinimalTestModule>(&mut cb);
    data.apply_persistent(5);
    let id = *data;
    p.project.apply_changes(cb, &p.reg).unwrap();
    (p, id)
}

fn move_out(project: &mut Project, p: &ProjectSetup, data: DataId, name: &str) -> DocumentId {
    let view = project.create_view(&p.reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let document = view
        .open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .move_to_new_document(&mut cb, name.try_into().unwrap())
        .unwrap();
    project.apply_changes(cb, &p.reg).unwrap();
    document
}

#[test]
fn moved_data_becomes_the_primary_data_of_its_new_document_and_keeps_its_content() {
    let (mut p, data) = with_inline_data();
    let mut project = std::mem::take(&mut p.project);

    let document = move_out(&mut project, &p, data, "/Leg");

    let view = project.create_view(&p.reg).unwrap();
    let moved = view.open_document(document).unwrap();
    assert_eq!(
        moved.kind(),
        Some(ModuleId::from_module::<MinimalTestModule>())
    );
    assert_eq!(moved.name(), "Leg");
    assert_eq!(view.owner_of(data), Some(document));
    let content = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
    assert_eq!(content.persistent.num, 5);
}

#[test]
fn undoing_a_move_to_a_new_document_returns_the_data_and_removes_the_document() {
    let (mut p, data) = with_inline_data();
    let mut project = std::mem::take(&mut p.project);
    let document = move_out(&mut project, &p, data, "/Leg");

    project.undo();

    let view = project.create_view(&p.reg).unwrap();
    assert!(view.open_document(document).is_none());
    assert_eq!(view.owner_of(data), Some(p.doc1));
}

#[test]
fn the_primary_data_of_a_document_refuses_to_move_to_a_new_document() {
    let p = setup_project();
    let view = p.view();
    let mut cb = ChangeBuilder::from(&view);

    let moved = view
        .open_data_by_id::<MinimalTestModule>(p.doc1_minimal_data)
        .unwrap()
        .move_to_new_document(&mut cb, "/Leg".try_into().unwrap());

    assert!(matches!(moved, Err(MoveDataError::Primary)));
}

#[test]
fn a_taken_name_refuses_the_move_to_a_new_document() {
    let (p, data) = with_inline_data();
    let view = p.view();
    let mut cb = ChangeBuilder::from(&view);

    let moved = view
        .open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .move_to_new_document(&mut cb, "/doc2".try_into().unwrap());

    assert!(matches!(moved, Err(MoveDataError::NameTaken)));
}

#[test]
fn of_two_concurrent_moves_the_later_document_holds_the_data_and_the_earlier_has_no_kind() {
    let (mut p, data) = with_inline_data();
    let mut project = std::mem::take(&mut p.project);
    let before = project.create_view(&p.reg).unwrap();
    let plan = |name: &str| {
        let mut cb = ChangeBuilder::from(&before);
        let document = before
            .open_data_by_id::<MinimalTestModule>(data)
            .unwrap()
            .move_to_new_document(&mut cb, name.try_into().unwrap())
            .unwrap();
        (cb, document)
    };
    let (first_cb, first) = plan("/Leg");
    let (second_cb, second) = plan("/Leg copy");

    project.apply_changes(first_cb, &p.reg).unwrap();
    project.apply_changes(second_cb, &p.reg).unwrap();

    let view = project.create_view(&p.reg).unwrap();
    assert_eq!(view.owner_of(data), Some(second));
    assert_eq!(view.open_document(first).unwrap().kind(), None);
}

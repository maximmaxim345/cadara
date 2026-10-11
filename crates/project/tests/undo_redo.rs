mod common;

use common::*;
use project::{ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project};

/// Build a project with one document, one MinimalTestModule data, and apply a
/// sequence of integer-setting transactions to its persistent data, with the
/// special markers 0 (Undo) and -1 (Redo).
fn run_sequence(seq: &[i32]) -> i32 {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();

    let mut project = Project::new();

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let doc = *view.create_document(&mut cb, "/d".try_into().unwrap());
    project.apply_changes(cb, &reg).unwrap();

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let data_id = *view
        .open_document(doc)
        .unwrap()
        .create_data::<MinimalTestModule>(&mut cb);
    project.apply_changes(cb, &reg).unwrap();

    // Start a fresh session so that undo/redo in the sequence below cannot
    // target the structural setup changes (CreateDocument, CreateData).
    project.reset_session();

    for &v in seq {
        match v {
            0 => project.undo(),
            -1 => project.redo(),
            n => {
                let mut cb = ChangeBuilder::from(&project);
                let view = project.create_view(&reg).unwrap();
                view.open_data_by_id::<MinimalTestModule>(data_id)
                    .unwrap()
                    .apply_persistent(n, &mut cb);
                project.apply_changes(cb, &reg).unwrap();
            }
        }
    }

    let view = project.create_view(&reg).unwrap();
    view.open_data_by_id::<MinimalTestModule>(data_id)
        .unwrap()
        .persistent
        .num
}

#[test]
fn trace_simple_undo_after_two_edits() {
    // [x6=6, x7=7, x8=8, Undo, x15=15] -> active includes x6, x7, x15 (x8 undone).
    // LWW per-field: lamport-ordered apply gives final num = 15.
    assert_eq!(run_sequence(&[6, 7, 8, 0, 15]), 15);
}

#[test]
fn trace_three_undos_after_branchy_history() {
    // [x6, x7, x8, Undo, x15, Undo, Undo] -> active = {x6}
    assert_eq!(run_sequence(&[6, 7, 8, 0, 15, 0, 0]), 6);
}

#[test]
fn trace_new_edit_after_undo_clears_redo() {
    // [x6, x7, Undo, x8, Redo, Undo] -> Redo is a no-op, active {x6}.
    assert_eq!(run_sequence(&[6, 7, 0, 8, -1, 0]), 6);
}

#[test]
fn trace_undo_after_redo_targets_max_active() {
    // [x6, x7, Undo, Redo, Undo] -> active {x6}; state [x6].
    assert_eq!(run_sequence(&[6, 7, 0, -1, 0]), 6);
}

#[test]
fn undo_on_empty_active_is_noop() {
    // Just an Undo on a fresh data; no edits to cancel. Expect default (0).
    assert_eq!(run_sequence(&[0]), 0);
}

#[test]
fn redo_on_empty_buffer_is_noop() {
    assert_eq!(run_sequence(&[5, -1]), 5);
}

#[test]
fn appended_builders_undo_as_one_unit() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();

    let mut project = Project::new();

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let doc = *view.create_document(&mut cb, "/d".try_into().unwrap());
    project.apply_changes(cb, &reg).unwrap();

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let data_id = *view
        .open_document(doc)
        .unwrap()
        .create_data::<MinimalTestModule>(&mut cb);
    project.apply_changes(cb, &reg).unwrap();

    project.reset_session();

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.open_data_by_id::<MinimalTestModule>(data_id)
        .unwrap()
        .apply_persistent(6, &mut cb);
    project.apply_changes(cb, &reg).unwrap();

    let mut cb1 = ChangeBuilder::from(&project);
    let mut cb2 = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let data = view.open_data_by_id::<MinimalTestModule>(data_id).unwrap();
    data.apply_persistent(7, &mut cb1);
    data.apply_persistent(8, &mut cb2);
    cb1.append(cb2).unwrap();
    project.apply_changes(cb1, &reg).unwrap();

    let view = project.create_view(&reg).unwrap();
    let num = view
        .open_data_by_id::<MinimalTestModule>(data_id)
        .unwrap()
        .persistent
        .num;
    assert_eq!(num, 8);

    // One undo reverts both appended changes, back to the pre-append state.
    project.undo();
    let view = project.create_view(&reg).unwrap();
    let num = view
        .open_data_by_id::<MinimalTestModule>(data_id)
        .unwrap()
        .persistent
        .num;
    assert_eq!(num, 6);
}

/// Two documents with one `MinimalTestModule` data each, created at project level.
fn two_documents(reg: &ModuleRegistry) -> (Project, [(DocumentId, DataId); 2]) {
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(reg).unwrap();
    let mut create = |path: &str| {
        let mut doc = view.create_document(&mut cb, path.try_into().unwrap());
        let data = *doc.create_data::<MinimalTestModule>();
        (doc.id, data)
    };
    let docs = [create("/a"), create("/b")];
    project.apply_changes(cb, reg).unwrap();
    (project, docs)
}

fn set_in(project: &mut Project, reg: &ModuleRegistry, (doc, data): (DocumentId, DataId), n: i32) {
    let mut cb = ChangeBuilder::from(&*project);
    let view = project.create_view(reg).unwrap();
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent(n, &mut cb);
    project.apply_changes_in(cb, doc, reg).unwrap();
}

fn num(project: &Project, reg: &ModuleRegistry, data: DataId) -> i32 {
    project
        .create_view(reg)
        .unwrap()
        .open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .persistent
        .num
}

#[test]
fn undo_in_document_skips_newer_edits_of_other_documents() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let (mut project, [a, b]) = two_documents(&reg);
    set_in(&mut project, &reg, a, 1);
    set_in(&mut project, &reg, b, 2);

    project.undo_in(a.0);

    assert_eq!(num(&project, &reg, a.1), 0);
    assert_eq!(num(&project, &reg, b.1), 2);
}

#[test]
fn undo_in_document_keeps_project_level_changes() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let (mut project, [a, _]) = two_documents(&reg);
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.open_document(a.0).unwrap().rename(&mut cb, "renamed");
    project.apply_changes(cb, &reg).unwrap();

    project.undo_in(a.0);

    let view = project.create_view(&reg).unwrap();
    assert_eq!(view.open_document(a.0).unwrap().name(), "renamed");
}

#[test]
fn redo_in_document_restores_only_that_documents_undo() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let (mut project, [a, b]) = two_documents(&reg);
    set_in(&mut project, &reg, a, 1);
    set_in(&mut project, &reg, b, 2);
    project.undo_in(a.0);
    project.undo_in(b.0);

    project.redo_in(a.0);

    assert_eq!(num(&project, &reg, a.1), 1);
    assert_eq!(num(&project, &reg, b.1), 0);
}

#[test]
fn undo_at_project_level_skips_newer_document_edits() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let (mut project, [a, _]) = two_documents(&reg);
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.open_document(a.0).unwrap().rename(&mut cb, "renamed");
    project.apply_changes(cb, &reg).unwrap();
    set_in(&mut project, &reg, a, 1);

    project.undo();

    let view = project.create_view(&reg).unwrap();
    assert_eq!(view.open_document(a.0).unwrap().name(), "a");
    assert_eq!(num(&project, &reg, a.1), 1);
}

#[test]
fn user_state_neither_takes_undo_nor_clears_redo() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let data_id = *view
        .create_document(&mut cb, "/d".try_into().unwrap())
        .create_data::<MinimalTestModule>();
    project.apply_changes(cb, &reg).unwrap();
    project.reset_session();
    let apply = |project: &mut Project, user: bool, value: i32| {
        let mut cb = ChangeBuilder::from(&*project);
        let view = project.create_view(&reg).unwrap();
        let data = view.open_data_by_id::<MinimalTestModule>(data_id).unwrap();
        if user {
            data.apply_persistent_user(value, &mut cb);
            project.apply_user_state(cb, &reg).unwrap();
        } else {
            data.apply_persistent(value, &mut cb);
            project.apply_changes(cb, &reg).unwrap();
        }
    };
    let nums = |project: &Project| {
        let view = project.create_view(&reg).unwrap();
        let data = view.open_data_by_id::<MinimalTestModule>(data_id).unwrap();
        (data.persistent.num, data.persistent_user.num)
    };

    apply(&mut project, false, 7);
    project.undo();
    apply(&mut project, true, 5);
    project.redo();
    assert_eq!(nums(&project), (7, 5));
    project.undo();
    assert_eq!(nums(&project), (0, 5));
}

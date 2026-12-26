mod common;

use common::*;
use project::{Change, ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project};

/// Build a project with one document, one MinimalTestModule data, and apply a
/// sequence of integer-setting transactions to its persistent data, with the
/// special markers 0 (Undo) and -1 (Redo).
fn run_sequence(seq: &[i32]) -> i32 {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();

    let mut project = Project::new();

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let doc = *view.create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap());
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
    let doc = *view.create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap());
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

/// One document holding two `MinimalTestModule` data, created at project level.
fn two_data(reg: &ModuleRegistry) -> (Project, DocumentId, [DataId; 2]) {
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(reg).unwrap();
    let mut doc = view.create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap());
    let data = [doc.primary, *doc.create_data::<MinimalTestModule>()];
    let doc = doc.id;
    project.apply_changes(cb, reg).unwrap();
    (project, doc, data)
}

fn set_in(project: &mut Project, reg: &ModuleRegistry, data: DataId, n: i32) {
    let mut cb = ChangeBuilder::from(&*project);
    let view = project.create_view(reg).unwrap();
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent(n, &mut cb);
    project.apply_changes_in(cb, data, reg).unwrap();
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
fn undo_in_data_skips_newer_edits_of_other_data_in_its_document() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let (mut project, _, [a, b]) = two_data(&reg);
    set_in(&mut project, &reg, a, 1);
    set_in(&mut project, &reg, b, 2);

    project.undo_in(a);

    assert_eq!(num(&project, &reg, a), 0);
    assert_eq!(num(&project, &reg, b), 2);
}

#[test]
fn undo_in_data_keeps_project_level_changes() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let (mut project, doc, [a, _]) = two_data(&reg);
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.open_document(doc).unwrap().rename(&mut cb, "renamed");
    project.apply_changes(cb, &reg).unwrap();

    project.undo_in(a);

    let view = project.create_view(&reg).unwrap();
    assert_eq!(view.open_document(doc).unwrap().name(), "renamed");
}

#[test]
fn redo_in_data_restores_only_its_own_undo() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let (mut project, _, [a, b]) = two_data(&reg);
    set_in(&mut project, &reg, a, 1);
    set_in(&mut project, &reg, b, 2);
    project.undo_in(a);
    project.undo_in(b);

    project.redo_in(a);

    assert_eq!(num(&project, &reg, a), 1);
    assert_eq!(num(&project, &reg, b), 0);
}

#[test]
fn undo_at_project_level_skips_newer_data_edits() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let (mut project, doc, [a, _]) = two_data(&reg);
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.open_document(doc).unwrap().rename(&mut cb, "renamed");
    project.apply_changes(cb, &reg).unwrap();
    set_in(&mut project, &reg, a, 1);

    project.undo();

    let view = project.create_view(&reg).unwrap();
    assert_eq!(view.open_document(doc).unwrap().name(), "d");
    assert_eq!(num(&project, &reg, a), 1);
}

#[test]
fn user_state_neither_takes_undo_nor_clears_redo() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let data_id = *view
        .create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap())
        .primary_data::<MinimalTestModule>();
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

#[test]
fn can_redo_in_follows_the_redo_buffer_of_its_data() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let (mut project, _, [a, b]) = two_data(&reg);
    set_in(&mut project, &reg, a, 1);
    set_in(&mut project, &reg, b, 2);
    assert!(!project.can_redo_in(a));

    project.undo_in(a);
    assert!(project.can_redo_in(a));
    assert!(!project.can_redo_in(b));

    set_in(&mut project, &reg, a, 3);
    assert!(!project.can_redo_in(a));
}

#[test]
fn can_undo_in_follows_the_live_changes_of_its_data() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let (mut project, _, [a, b]) = two_data(&reg);
    assert!(!project.can_undo_in(a));

    set_in(&mut project, &reg, a, 1);
    assert!(project.can_undo_in(a));
    assert!(!project.can_undo_in(b));

    project.undo_in(a);
    assert!(!project.can_undo_in(a));
}

#[test]
fn history_changes_in_data_are_those_its_undo_and_redo_reach() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let (mut project, _, [a, b]) = two_data(&reg);
    set_in(&mut project, &reg, a, 1);
    set_in(&mut project, &reg, a, 2);
    set_in(&mut project, &reg, a, 3);
    set_in(&mut project, &reg, b, 4);
    project.undo_in(a);

    let args = |redo| -> Vec<i32> {
        project
            .history_changes_in(a, redo)
            .iter()
            .filter_map(|c| c.transaction::<MinimalTestModule>())
            .map(|(_, n)| *n)
            .collect()
    };
    assert_eq!(args(false), [2]);
    assert_eq!(args(true), [3]);
}

#[test]
fn history_changes_of_the_project_leave_out_those_of_its_data() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let (mut project, doc, [a, _]) = two_data(&reg);
    set_in(&mut project, &reg, a, 1);
    assert!(matches!(
        project.history_changes(false),
        [Change::CreateDocument { .. }, ..]
    ));
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.open_document(doc).unwrap().delete(&mut cb);
    project.apply_changes(cb, &reg).unwrap();

    let deletes =
        |changes: &[Change]| matches!(changes, [Change::DeleteDocument(id)] if *id == doc);
    assert!(deletes(project.history_changes(false)));
    assert!(project.history_changes(true).is_empty());

    project.undo();
    assert!(!deletes(project.history_changes(false)));
    assert!(deletes(project.history_changes(true)));
}

#[test]
fn history_mark_moves_with_every_history_entry_but_user_state() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let (mut project, _, [a, b]) = two_data(&reg);
    set_in(&mut project, &reg, a, 1);
    project.undo_in(a);
    let mark = project.history_mark();

    let mut cb = ChangeBuilder::from(&project);
    project
        .create_view(&reg)
        .unwrap()
        .open_data_by_id::<MinimalTestModule>(a)
        .unwrap()
        .apply_persistent_user(3, &mut cb);
    project.apply_user_state(cb, &reg).unwrap();
    assert_eq!(project.history_mark(), mark);

    project.redo_in(a);
    let redone = project.history_mark();
    assert_ne!(redone, mark);
    project.undo_in(a);
    assert_ne!(project.history_mark(), mark);
    assert_ne!(project.history_mark(), redone);

    let mut marks = vec![project.history_mark()];
    set_in(&mut project, &reg, b, 2);
    marks.push(project.history_mark());
    let mut cb = ChangeBuilder::from(&project);
    let _ = project
        .create_view(&reg)
        .unwrap()
        .create_document::<MinimalTestModule>(&mut cb, "/e".try_into().unwrap());
    project.apply_changes(cb, &reg).unwrap();
    marks.push(project.history_mark());
    project.undo();
    marks.push(project.history_mark());
    project.merge_branch(project::BranchId::new(), project.current_branch());
    marks.push(project.history_mark());
    for pair in marks.windows(2) {
        assert_ne!(pair[0], pair[1]);
    }
}

#[test]
fn undo_and_redo_with_nothing_left_write_nothing() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let (mut project, doc, [a, b]) = two_data(&reg);
    project.reset_session();
    let step_all = |project: &mut Project| {
        project.undo();
        project.redo();
        project.undo_in(a);
        project.redo_in(a);
    };
    let fresh = project.log().len();
    step_all(&mut project);
    assert_eq!(project.log().len(), fresh, "not even a session starts");

    set_in(&mut project, &reg, b, 1);
    let of_other_data = project.log().len();
    step_all(&mut project);
    assert_eq!(project.log().len(), of_other_data);

    set_in(&mut project, &reg, a, 2);
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.open_document(doc).unwrap().rename(&mut cb, "renamed");
    project.apply_changes(cb, &reg).unwrap();
    let edited = project.log().len();
    for _ in 0..3 {
        project.undo_in(a);
        project.undo();
    }
    assert!(!project.can_undo_in(a));
    assert_eq!(project.log().len(), edited + 2, "one Undo per change");
    for _ in 0..3 {
        project.redo_in(a);
        project.redo();
    }
    assert!(!project.can_redo_in(a));
    assert_eq!(project.log().len(), edited + 4, "one Redo per change");
    assert_eq!(num(&project, &reg, a), 2);
    let view = project.create_view(&reg).unwrap();
    assert_eq!(view.open_document(doc).unwrap().name(), "renamed");
}

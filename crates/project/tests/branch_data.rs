//! Branch data (`docs/specs/branches.md` section 8): switching keeps each branch's Undo and
//! open drafts.

mod common;

use common::*;
use project::{BranchId, ChangeBuilder, DataId, LogPayload, ModuleRegistry, Project, UserId};
use wasm_bindgen_test::wasm_bindgen_test;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    reg
}

fn robin() -> UserId {
    UserId::from_uuid(uuid::uuid!("05e70000-0000-4000-8000-0000000000a1"))
}

/// A project of Robin with one document, its data at 5.
fn project_with_data(reg: &ModuleRegistry) -> (Project, DataId) {
    let mut project = Project::new();
    project.set_user(robin(), Some("Robin".into()));
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let data = *view
        .create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap())
        .primary_data::<MinimalTestModule>();
    project.apply_changes(cb, reg).unwrap();
    edit(&mut project, reg, data, 5);
    (project, data)
}

fn edit(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent(num, &mut cb);
    project.apply_changes(cb, reg).unwrap();
}

/// Sets the session data of `data`, as an open draft would.
fn draft(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_session(num, &mut cb);
    project.apply_changes(cb, reg).unwrap();
}

/// The saved and the session number of `data` on the open branch.
fn shown(project: &Project, reg: &ModuleRegistry, data: DataId) -> (i32, i32) {
    let view = project.create_view(reg).unwrap();
    let data = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
    (data.persistent.num, data.session_data.num)
}

#[wasm_bindgen_test(unsupported = test)]
fn switching_keeps_the_undo_and_open_draft_of_each_branch() {
    let reg = registry();
    let (mut p, data) = project_with_data(&reg);
    draft(&mut p, &reg, data, 1);
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    assert_eq!(shown(&p, &reg, data), (5, 0), "the draft stays on Main");
    edit(&mut p, &reg, data, 9);
    draft(&mut p, &reg, data, 2);

    p.switch_branch(BranchId::main());
    assert_eq!(shown(&p, &reg, data), (5, 1));
    p.undo();
    assert_eq!(shown(&p, &reg, data).0, 0, "Main's Undo steps Main's edit");

    p.switch_branch(tall);
    assert_eq!(shown(&p, &reg, data), (9, 2));
    p.undo();
    assert_eq!(
        shown(&p, &reg, data).0,
        5,
        "Tall's Undo steps Tall's edit, not the fork"
    );
    p.undo();
    assert_eq!(
        shown(&p, &reg, data).0,
        5,
        "the fork is not a step of Tall's Undo"
    );

    p.switch_branch(BranchId::main());
    p.redo();
    assert_eq!(
        shown(&p, &reg, data),
        (5, 1),
        "Main's Redo survives two switches"
    );
    assert_eq!(
        p.parked_branches().collect::<Vec<_>>(),
        vec![tall],
        "Tall's draft waits parked"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_switch_resumes_the_session_it_left() {
    let reg = registry();
    let (mut p, data) = project_with_data(&reg);
    let main_session = p.start_session();
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    let tall_session = p.start_session();
    assert_ne!(main_session, tall_session);
    p.switch_branch(BranchId::main());
    assert_eq!(p.start_session(), main_session);
    p.open_branch(tall);
    assert_eq!(p.start_session(), tall_session);
    edit(&mut p, &reg, data, 3);
    let starts = p
        .log()
        .iter()
        .filter(|e| matches!(e.payload(), LogPayload::NewSession { .. }))
        .count();
    assert_eq!(starts, 2, "no switch started a session");
}

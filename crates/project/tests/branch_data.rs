//! Branch data (`docs/specs/branches.md` sections 1, 4 and 8): switching keeps each branch's
//! Undo and open drafts, the list holds every branch with its author on every branch, and the
//! writer refuses a fork or a merge every other peer would refuse.

mod common;

use common::*;
use project::{
    BranchId, ChangeBuilder, CreateBranchError, DataId, DuplicateDocumentError, LogPayload,
    MergeBranchError, ModuleRegistry, Project, TakenError, UserId,
};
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

#[wasm_bindgen_test(unsupported = test)]
fn a_branch_made_on_another_branch_shows_in_the_list_on_main() {
    let reg = registry();
    let (mut p, _) = project_with_data(&reg);
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    let wide = BranchId::new();
    p.create_branch(wide, "Wide", &reg).unwrap();
    p.open_branch(BranchId::main());

    let list = p.branches(&reg).unwrap();
    let names: Vec<_> = list.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["Main", "Tall", "Wide"]);
    assert_eq!(list[2].parent, Some(tall));
    assert_eq!(list[1].parent, Some(BranchId::main()));
    assert!(list[1..]
        .iter()
        .all(|b| b.author == Some(robin()) && b.author_name.as_deref() == Some("Robin")));
    assert_eq!(list[0].author, None);

    let loaded = reload(&p, &reg);
    assert_eq!(loaded.branches(&reg).unwrap(), list);
    assert_eq!(loaded.open_branch_of_user(&reg).unwrap(), BranchId::main());
}

#[wasm_bindgen_test(unsupported = test)]
fn the_author_of_a_branch_is_the_user_who_made_it() {
    let reg = registry();
    let (p, _) = project_with_data(&reg);
    let mut alex = reload(&p, &reg);
    let alex_id = UserId::from_uuid(uuid::uuid!("05e70000-0000-4000-8000-0000000000a2"));
    alex.set_user(alex_id, Some("Alex".into()));
    let tall = BranchId::new();
    alex.create_branch(tall, "Tall", &reg).unwrap();
    let mut robin_again = reload(&alex, &reg);
    robin_again.set_user(robin(), Some("Robin".into()));
    let tall_line = robin_again
        .branches(&reg)
        .unwrap()
        .into_iter()
        .find(|b| b.id == tall)
        .unwrap();
    assert_eq!(tall_line.author, Some(alex_id));
    assert_eq!(tall_line.author_name.as_deref(), Some("Alex"));
    assert_eq!(
        robin_again.open_branch_of_user(&reg).unwrap(),
        BranchId::main(),
        "the branch Alex opened is Alex's own"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn the_open_branch_survives_a_reload() {
    let reg = registry();
    let (mut p, data) = project_with_data(&reg);
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    edit(&mut p, &reg, data, 9);
    let mut loaded = reload(&p, &reg);
    loaded.set_user(robin(), Some("Robin".into()));
    let open = loaded.open_branch_of_user(&reg).unwrap();
    assert_eq!(open, tall);
    loaded.switch_branch(open);
    assert_eq!(shown(&loaded, &reg, data).0, 9);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_name_is_needed_and_unique_ignoring_case() {
    let reg = registry();
    let (mut p, _) = project_with_data(&reg);
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    for name in ["", "  ", "tall", " TALL ", "main"] {
        assert!(
            matches!(
                p.create_branch(BranchId::new(), name, &reg),
                Err(CreateBranchError::Name)
            ),
            "{name:?}"
        );
    }
    assert!(matches!(
        p.create_branch(tall, "Other", &reg),
        Err(CreateBranchError::Exists)
    ));
    assert_eq!(p.current_branch(), tall, "a refused branch opens nothing");
    assert_eq!(p.branches(&reg).unwrap().len(), 2);
}

#[wasm_bindgen_test(unsupported = test)]
fn one_name_given_on_two_peers_at_once_keeps_both_in_the_same_order_everywhere() {
    let reg = registry();
    let (robin_p, _) = project_with_data(&reg);
    let mut alex = reload(&robin_p, &reg);
    alex.set_user(
        UserId::from_uuid(uuid::uuid!("05e70000-0000-4000-8000-0000000000a2")),
        Some("Alex".into()),
    );
    let mut robin_p = reload(&robin_p, &reg);
    robin_p.set_user(robin(), Some("Robin".into()));
    let (wide, wide_too) = (BranchId::new(), BranchId::new());
    robin_p.create_branch(wide, "Wide", &reg).unwrap();
    alex.create_branch(wide_too, "wide", &reg).unwrap();
    let robin_log = robin_p.log().to_vec();
    let alex_log = alex.log().to_vec();
    robin_p.receive(&alex_log, &reg);
    alex.receive(&robin_log, &reg);
    let listed = |p: &Project| -> Vec<(BranchId, String)> {
        p.branches(&reg)
            .unwrap()
            .into_iter()
            .map(|b| (b.id, b.name))
            .collect()
    };
    assert_eq!(listed(&robin_p), listed(&alex));
    assert_eq!(listed(&robin_p).len(), 3, "both are kept");
    assert!(matches!(
        robin_p.create_branch(BranchId::new(), "WIDE", &reg),
        Err(CreateBranchError::Name)
    ));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_fork_from_a_past_point_takes_that_history() {
    let reg = registry();
    let (mut p, data) = project_with_data(&reg);
    let at_five = p.heads();
    edit(&mut p, &reg, data, 6);
    let old = BranchId::new();
    p.create_branch_at(old, "Old", BranchId::main(), at_five, &reg)
        .unwrap();
    assert_eq!(shown(&p, &reg, data).0, 5);
    p.switch_branch(BranchId::main());
    assert_eq!(shown(&p, &reg, data).0, 6);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_fork_or_a_merge_outside_the_writers_history_is_refused() {
    let reg = registry();
    let (mut p, data) = project_with_data(&reg);
    let (other, _) = project_with_data(&reg);
    let foreign = other.heads();
    let log_len = p.log().len();

    assert!(matches!(
        p.create_branch_at(
            BranchId::new(),
            "A",
            BranchId::main(),
            foreign.clone(),
            &reg
        ),
        Err(CreateBranchError::Taken(TakenError::Outside))
    ));
    let unknown = BranchId::new();
    assert!(matches!(
        p.create_branch_at(BranchId::new(), "B", unknown, p.heads(), &reg),
        Err(CreateBranchError::Taken(TakenError::NoSuchBranch))
    ));
    assert_eq!(
        p.merge_branch_at(unknown, BranchId::main(), p.heads()),
        Err(MergeBranchError::Taken(TakenError::NoSuchBranch))
    );
    assert_eq!(
        p.merge_branch_at(BranchId::main(), BranchId::main(), p.heads()),
        Err(MergeBranchError::IntoItself)
    );
    assert_eq!(p.log().len(), log_len, "nothing refused was written");

    let tall = BranchId::new();
    let before_tall = p.heads();
    p.create_branch(tall, "Tall", &reg).unwrap();
    edit(&mut p, &reg, data, 9);
    let now = p.heads();
    assert_eq!(
        p.merge_branch_at(tall, BranchId::main(), now.clone()),
        Err(MergeBranchError::NotOpen)
    );
    p.switch_branch(BranchId::main());
    assert_eq!(
        p.merge_branch_at(tall, BranchId::main(), before_tall),
        Err(MergeBranchError::Taken(TakenError::NoSuchBranch)),
        "Tall does not exist before its fork"
    );
    assert_eq!(
        p.merge_branch_at(tall, BranchId::main(), foreign),
        Err(MergeBranchError::Taken(TakenError::Outside))
    );
    p.merge_branch_at(tall, BranchId::main(), now).unwrap();
    assert_eq!(shown(&p, &reg, data).0, 9);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_on_a_branch_that_does_not_exist_finds_no_document_and_writes_nothing() {
    let reg = registry();
    let (mut p, _) = project_with_data(&reg);
    let source = p.create_view(&reg).unwrap().documents().next().unwrap().id;
    p.switch_branch(BranchId::new());
    let before = p.log().len();
    assert!(matches!(
        p.duplicate_document(source, "/copy".try_into().unwrap(), &reg),
        Err(DuplicateDocumentError::UnknownDocument(_))
    ));
    assert_eq!(p.log().len(), before);
}

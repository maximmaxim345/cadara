//! Branch data (`docs/specs/branches.md` sections 1, 4 and 8): switching keeps each branch's
//! Undo and open drafts, the list holds every branch with its author on every branch, and the
//! writer refuses a fork or a merge every other peer would refuse.

mod common;

use common::*;
use project::{
    BranchId, ChangeBuilder, CreateBranchError, DataId, DuplicateDocumentError, LogKey, LogPayload,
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

/// Turns the camera, which the test module stands in for with a number.
fn orbit(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent_user(num, &mut cb);
    project.apply_user_state(cb, reg).unwrap();
}

/// The saved number of `data` on the open branch and the one of this user's state.
fn looks(project: &Project, reg: &ModuleRegistry, data: DataId) -> (i32, i32) {
    let view = project.create_view(reg).unwrap();
    let data = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
    (data.persistent.num, data.persistent_user.num)
}

/// The key of the newest design change, where a point of History lies.
fn newest_change(project: &Project) -> LogKey {
    let mut log = project.log().iter().rev();
    let change = log.find(|entry| matches!(entry.payload(), LogPayload::Changes(_)));
    change.unwrap().key()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_branch_starts_with_the_user_state_of_now_from_every_point() {
    let reg = registry();
    let (mut p, data) = project_with_data(&reg);
    orbit(&mut p, &reg, data, 1);
    let older = p.heads_at(newest_change(&p));
    edit(&mut p, &reg, data, 6);
    let newest = p.heads_at(newest_change(&p));
    orbit(&mut p, &reg, data, 2);
    for (name, taken, num) in [("Older", older, 5), ("Newest", newest, 6)] {
        p.switch_branch(BranchId::main());
        let branch = BranchId::new();
        p.create_branch_at(branch, name, BranchId::main(), taken, &reg)
            .unwrap();
        assert_eq!(looks(&p, &reg, data), (num, 2), "{name}");
        orbit(&mut p, &reg, data, 3);
        assert_eq!(looks(&p, &reg, data), (num, 3), "{name}");
        p.switch_branch(BranchId::main());
        assert_eq!(looks(&p, &reg, data), (6, 2), "Main keeps its own");
    }
    let mut saved = Project::from_bytes(&p.to_bytes(&reg).unwrap(), &reg).unwrap();
    saved.set_user(robin(), Some("Robin".into()));
    assert_eq!(looks(&saved, &reg, data), (6, 2));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_branch_at_the_present_repeats_no_user_state() {
    let reg = registry();
    let (mut p, data) = project_with_data(&reg);
    orbit(&mut p, &reg, data, 2);
    p.create_branch(BranchId::new(), "Tall", &reg).unwrap();
    assert_eq!(looks(&p, &reg, data), (5, 2));
    let states = p.log().iter();
    let states = states.filter(|entry| matches!(entry.payload(), LogPayload::UserState(_)));
    assert_eq!(states.count(), 2, "the camera and the open branch");
}

/// What another user turned is theirs, and what old builds wrote for everyone lies under what
/// the user turned.
#[wasm_bindgen_test(unsupported = test)]
fn a_branch_takes_the_state_of_its_maker_along_over_the_shared_one() {
    let reg = registry();
    let (mut p, data) = project_with_data(&reg);
    orbit(&mut p, &reg, data, 1);
    edit(&mut p, &reg, data, 6);
    let taken = p.heads_at(newest_change(&p));
    p.set_user(UserId::local(), None);
    orbit(&mut p, &reg, data, 7);
    p.set_user(UserId::new(), Some("Alex".into()));
    orbit(&mut p, &reg, data, 8);
    p.set_user(robin(), Some("Robin".into()));
    assert_eq!(looks(&p, &reg, data), (6, 1));
    p.create_branch_at(BranchId::new(), "Tall", BranchId::main(), taken, &reg)
        .unwrap();
    assert_eq!(looks(&p, &reg, data), (6, 1));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_branch_made_while_user_state_is_held_shows_it_and_writes_it_later() {
    let reg = registry();
    let (mut p, data) = project_with_data(&reg);
    p.hold_user_state(true);
    let taken = p.heads_at(newest_change(&p));
    orbit(&mut p, &reg, data, 4);
    p.create_branch_at(BranchId::new(), "Tall", BranchId::main(), taken, &reg)
        .unwrap();
    assert_eq!(looks(&p, &reg, data), (5, 4));
    p.hold_user_state(false);
    assert_eq!(looks(&p, &reg, data), (5, 4));
    p.switch_branch(BranchId::main());
    assert_eq!(looks(&p, &reg, data), (5, 4));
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

fn names(project: &Project, reg: &ModuleRegistry) -> Vec<String> {
    let branches = project.branches(reg).unwrap();
    branches.into_iter().map(|b| b.name).collect()
}

/// Two copies of `project` as two windows of Robin hold it.
fn two_windows(project: &Project, reg: &ModuleRegistry) -> (Project, Project) {
    let window = || {
        let mut window = reload(project, reg);
        window.set_user(robin(), Some("Robin".into()));
        window
    };
    (window(), window())
}

/// Hands each of two projects what the other wrote.
fn exchange(a: &mut Project, b: &mut Project, reg: &ModuleRegistry) {
    let (of_a, of_b) = (a.log().to_vec(), b.log().to_vec());
    a.receive(&of_b, reg);
    b.receive(&of_a, reg);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_fork_at_any_point_of_any_branch_shows_what_the_preview_there_showed() {
    let reg = registry();
    let (mut p, data) = project_with_data(&reg);
    edit(&mut p, &reg, data, 6);
    p.undo();
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    edit(&mut p, &reg, data, 9);
    p.switch_branch(BranchId::main());
    edit(&mut p, &reg, data, 7);
    p.merge_branch_at(tall, BranchId::main(), p.heads())
        .unwrap();
    p.undo();
    p.redo();
    p.switch_branch(tall);
    p.undo();
    p.switch_branch(BranchId::main());
    edit(&mut p, &reg, data, 8);

    let points: Vec<_> = p.log().iter().map(project::LogEntry::key).collect();
    let mut compared = 0;
    for from in [BranchId::main(), tall] {
        for point in &points {
            let preview = p
                .read_only_on(&reg, from, Some(*point), project::UserStateAt::Point)
                .unwrap();
            let view = preview.create_view(&reg).unwrap();
            let previewed = view
                .open_data_by_id::<MinimalTestModule>(data)
                .map(|data| data.persistent.num);
            let mut forked = reload(&p, &reg);
            let id = BranchId::new();
            let created = forked.create_branch_at(id, "Fork", from, p.heads_at(*point), &reg);
            if matches!(
                created,
                Err(CreateBranchError::Taken(TakenError::NoSuchBranch))
            ) {
                assert_eq!(from, tall, "Main is there from the start");
                continue;
            }
            created.unwrap();
            let view = forked.create_view(&reg).unwrap();
            let shown = view
                .open_data_by_id::<MinimalTestModule>(data)
                .map(|data| data.persistent.num);
            assert_eq!(shown, previewed, "{from:?} at {point:?}");
            compared += 1;
        }
    }
    assert!(compared > points.len());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_change_arriving_later_below_the_point_stays_out_of_the_fork() {
    let reg = registry();
    let (p, data) = project_with_data(&reg);
    let (mut p, mut offline) = two_windows(&p, &reg);
    let mut cb = ChangeBuilder::from(&offline);
    let _ = offline
        .create_view(&reg)
        .unwrap()
        .create_document::<MinimalTestModule>(&mut cb, "/late".try_into().unwrap());
    offline.apply_changes(cb, &reg).unwrap();
    for num in [6, 7, 8] {
        edit(&mut p, &reg, data, num);
    }
    let point = p.log().last().unwrap().key();
    assert!(offline.log().last().unwrap().key() < point);
    let fork = BranchId::new();
    p.create_branch_at(fork, "Fork", BranchId::main(), p.heads_at(point), &reg)
        .unwrap();
    exchange(&mut p, &mut offline, &reg);
    let documents = |branch| {
        let view = p.view_right_after(
            &reg,
            branch,
            p.log().iter().map(project::LogEntry::key).max().unwrap(),
        );
        view.unwrap().documents().count()
    };
    assert_eq!(documents(BranchId::main()), 2);
    assert_eq!(documents(fork), 1);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_branch_and_main_take_a_new_name_no_undo_takes_back() {
    let reg = registry();
    let (mut p, _) = project_with_data(&reg);
    p.rename_branch(BranchId::main(), " Table ", &reg).unwrap();
    assert_eq!(names(&p, &reg), ["Table"]);
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    for name in ["", " ", "table", "TABLE"] {
        assert!(
            matches!(
                p.rename_branch(tall, name, &reg),
                Err(project::RenameBranchError::Name)
            ),
            "{name:?}"
        );
    }
    p.rename_branch(tall, "TALL", &reg).unwrap();
    assert_eq!(names(&p, &reg), ["Table", "TALL"]);
    let len = p.log_len();
    p.rename_branch(tall, "TALL", &reg).unwrap();
    assert_eq!(p.log_len(), len, "the same name writes nothing");
    p.undo();
    assert_eq!(names(&p, &reg), ["Table", "TALL"]);
    assert!(matches!(
        p.rename_branch(BranchId::new(), "New", &reg),
        Err(project::RenameBranchError::Missing)
    ));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_deleted_branch_leaves_the_list_and_frees_its_name() {
    let reg = registry();
    let (mut p, data) = project_with_data(&reg);
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    edit(&mut p, &reg, data, 9);
    draft(&mut p, &reg, data, 2);
    let (kept, wide) = (p.heads(), BranchId::new());
    assert!(matches!(
        p.delete_branch(tall, &reg),
        Err(project::DeleteBranchError::Open)
    ));
    p.create_branch_at(wide, "Wide", tall, kept, &reg).unwrap();
    p.delete_branch(tall, &reg).unwrap();
    assert_eq!(names(&p, &reg), ["Main", "Wide"]);
    assert_eq!(p.parked_branches().count(), 0, "its draft went with it");
    assert_eq!(shown(&p, &reg, data).0, 9, "Wide keeps what it took");
    assert!(matches!(
        p.delete_branch(tall, &reg),
        Err(project::DeleteBranchError::Missing)
    ));
    assert!(matches!(
        p.rename_branch(tall, "Taller", &reg),
        Err(project::RenameBranchError::Missing)
    ));
    p.create_branch(BranchId::new(), "tall", &reg).unwrap();
    p.delete_branch(BranchId::main(), &reg).unwrap();
    assert_eq!(names(&p, &reg), ["Wide", "tall"]);
    let (loaded, _) = two_windows(&p, &reg);
    assert_eq!(names(&loaded, &reg), ["Wide", "tall"]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_user_whose_open_branch_was_deleted_opens_the_first_one_left() {
    let reg = registry();
    let (mut p, _) = project_with_data(&reg);
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    let (mut a, mut b) = two_windows(&p, &reg);
    b.switch_branch(tall);
    a.delete_branch(tall, &reg).unwrap();
    exchange(&mut a, &mut b, &reg);
    assert_eq!(b.open_branch_of_user(&reg).unwrap(), BranchId::main());
    b.switch_branch(tall);
    b.delete_branch(BranchId::main(), &reg).unwrap();
    assert_eq!(names(&b, &reg), ["Tall"], "a change on Tall keeps it");
    assert_eq!(b.open_branch_of_user(&reg).unwrap(), tall);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_change_the_deletion_did_not_know_keeps_the_branch_on_both_sides() {
    let reg = registry();
    let (mut p, data) = project_with_data(&reg);
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    p.switch_branch(BranchId::main());
    let (mut a, mut b) = two_windows(&p, &reg);
    a.delete_branch(tall, &reg).unwrap();
    b.switch_branch(tall);
    edit(&mut b, &reg, data, 9);
    exchange(&mut a, &mut b, &reg);
    assert_eq!(names(&a, &reg), ["Main", "Tall"]);
    assert_eq!(names(&b, &reg), ["Main", "Tall"]);

    a.delete_branch(tall, &reg).unwrap();
    exchange(&mut a, &mut b, &reg);
    assert_eq!(names(&a, &reg), ["Main"], "now it knew of the change");
    assert_eq!(names(&b, &reg), ["Main"]);

    b.keep_branch(tall, &reg).unwrap();
    exchange(&mut a, &mut b, &reg);
    assert_eq!(names(&a, &reg), ["Main", "Tall"]);

    b.switch_branch(BranchId::main());
    a.delete_branch(tall, &reg).unwrap();
    exchange(&mut a, &mut b, &reg);
    assert_eq!(names(&b, &reg), ["Main"]);
    assert_eq!(b.keep_branch(tall, &reg).unwrap(), "Tall");
    assert_eq!(b.current_branch(), BranchId::main(), "it stays closed");
    exchange(&mut a, &mut b, &reg);
    assert_eq!(names(&a, &reg), ["Main", "Tall"]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_branch_brought_back_takes_a_free_name() {
    let reg = registry();
    let (mut p, _) = project_with_data(&reg);
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    p.switch_branch(BranchId::main());
    p.delete_branch(tall, &reg).unwrap();
    for name in ["tall", "Tall 2"] {
        p.create_branch(BranchId::new(), name, &reg).unwrap();
    }
    assert_eq!(p.keep_branch(tall, &reg).unwrap(), "Tall 3");
    assert_eq!(p.keep_branch(tall, &reg).unwrap(), "Tall 3", "it is listed");
    assert_eq!(names(&p, &reg), ["Main", "Tall 3", "tall", "Tall 2"]);
}

#[wasm_bindgen_test(unsupported = test)]
fn looking_at_a_branch_does_not_keep_it_from_being_deleted() {
    let reg = registry();
    let (mut p, _) = project_with_data(&reg);
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    p.switch_branch(BranchId::main());
    let (mut a, mut b) = two_windows(&p, &reg);
    a.delete_branch(tall, &reg).unwrap();
    b.open_branch(tall);
    exchange(&mut a, &mut b, &reg);
    assert_eq!(names(&a, &reg), ["Main"]);
    assert_eq!(names(&b, &reg), ["Main"]);
}

#[wasm_bindgen_test(unsupported = test)]
fn two_windows_deleting_each_others_open_branch_keep_both() {
    let reg = registry();
    let (mut p, _) = project_with_data(&reg);
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    let (mut a, mut b) = two_windows(&p, &reg);
    a.switch_branch(BranchId::main());
    b.switch_branch(tall);
    a.delete_branch(tall, &reg).unwrap();
    b.delete_branch(BranchId::main(), &reg).unwrap();
    exchange(&mut a, &mut b, &reg);
    assert_eq!(names(&a, &reg), ["Main", "Tall"]);
    assert_eq!(names(&b, &reg), ["Main", "Tall"]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_change_on_another_branch_is_no_edit_of_the_document_here() {
    let reg = registry();
    let (mut p, data) = project_with_data(&reg);
    let times = |p: &Project| {
        let view = p.create_view(&reg).unwrap();
        let document = view.owner_of(data).unwrap();
        p.document_edit_times(&view, &reg)[&document]
    };
    let on_main = times(&p);
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    assert_eq!(times(&p), on_main, "a fork holds the edits before it");
    let later = project::now_wall_clock() + 5;
    while project::now_wall_clock() < later {}
    edit(&mut p, &reg, data, 9);
    let on_tall = times(&p);
    assert!(on_tall > on_main);
    p.switch_branch(BranchId::main());
    assert_eq!(times(&p), on_main);
    p.merge_branch_at(tall, BranchId::main(), p.heads())
        .unwrap();
    assert_eq!(times(&p), on_tall);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_project_with_one_branch_saves_nothing_of_branches() {
    let reg = registry();
    let (mut p, data) = project_with_data(&reg);
    let uuid = <project::BranchesModule as module::Module>::uuid().to_string();
    let body = |p: &Project| {
        let bytes = p.to_bytes(&reg).unwrap();
        String::from_utf8(project::format::decode(&bytes).unwrap()).unwrap()
    };
    let before = body(&p);
    assert!(!before.contains(&uuid), "{before}");
    assert_eq!(names(&p, &reg), ["Main"]);
    assert!(p.delete_branch(BranchId::main(), &reg).is_err());
    p.rename_branch(BranchId::main(), "Main", &reg).unwrap();
    assert_eq!(body(&p), before, "nothing was written");

    edit(&mut p, &reg, data, 6);
    assert!(!body(&p).contains(&uuid));
    p.create_branch(BranchId::new(), "Tall", &reg).unwrap();
    assert!(
        body(&p).contains(&format!("\"{uuid}\":2")),
        "an older build refuses the version"
    );
}

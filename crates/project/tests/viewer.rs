//! What a viewer of a live session turns, cuts and hides stays beside the log
//! (`docs/specs/sessions.md` section 3): no entry holds it and no `seen` names it, so what the
//! viewer writes once the host lets them edit builds only on entries the host holds.

#[path = "common/minimal_test_module.rs"]
mod minimal_test_module;

use minimal_test_module::MinimalTestModule;
use project::{
    Access, ApplyError, BranchId, BranchesModule, ChangeBuilder, CreateBranchError, DataId,
    LogEntry, LogKey, LogPayload, MergeBranchError, ModuleRegistry, Project, UserId, UserStateAt,
    WayBack, WriteRefusal,
};
use wasm_bindgen_test::wasm_bindgen_test;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    reg
}

/// The host's project with one document, and a guest's copy of it that may only view.
fn host_and_viewer(reg: &ModuleRegistry) -> (Project, Project, DataId) {
    let mut host = Project::new();
    host.set_user(UserId::new(), Some("Robin".into()));
    let view = host.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&host);
    let data = *view
        .create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap())
        .primary_data::<MinimalTestModule>();
    host.apply_changes(cb, reg).unwrap();
    edit(&mut host, reg, data, 5).unwrap();
    let mut guest = host.fork_replica(UserId::new());
    guest.set_access(Access::View);
    (host, guest, data)
}

fn edit(
    project: &mut Project,
    reg: &ModuleRegistry,
    data: DataId,
    num: i32,
) -> Result<(), ApplyError> {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent(num, &mut cb);
    project.apply_changes(cb, reg)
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

/// The model and the camera `project` shows.
fn shown(project: &Project, reg: &ModuleRegistry, data: DataId) -> (i32, i32) {
    let view = project.create_view(reg).unwrap();
    let d = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
    (d.persistent.num, d.persistent_user.num)
}

fn keys(project: &Project) -> Vec<LogKey> {
    project.log().iter().map(LogEntry::key).collect()
}

/// Sends the host what it lacks and asserts it takes every entry.
fn host_accepts(host: &mut Project, guest: &Project, reg: &ModuleRegistry) -> Vec<LogEntry> {
    let sent = guest.missing_in(host);
    let delivery = host.receive(&sent, reg);
    assert_eq!(delivery.exposed, sent.len(), "{:?}", host.refused());
    assert!(host.refused().is_empty());
    assert_eq!(host.waiting().count(), 0, "nothing waits for an entry");
    sent
}

/// The owner's case: orbit as a viewer, get edit access, edit. The host takes the edit.
#[wasm_bindgen_test(unsupported = test)]
fn the_host_takes_the_first_edit_of_a_viewer_who_orbited_and_got_edit_access() {
    let reg = registry();
    let (mut host, mut guest, data) = host_and_viewer(&reg);
    orbit(&mut guest, &reg, data, 30);
    orbit(&mut guest, &reg, data, 60);
    assert_eq!(shown(&guest, &reg, data), (5, 60), "the viewer sees it");
    assert_eq!(keys(&guest), keys(&host), "no entry holds it");
    assert_eq!(guest.heads(), host.heads());
    assert!(guest.missing_in(&host).is_empty(), "nothing to share");

    guest.set_access(Access::Edit);
    assert_eq!(shown(&guest, &reg, data), (5, 60), "the view stays");
    assert_eq!(keys(&guest), keys(&host), "access alone writes nothing");
    edit(&mut guest, &reg, data, 8).unwrap();

    let sent = host_accepts(&mut host, &guest, &reg);
    assert!(matches!(
        sent.iter().map(LogEntry::payload).collect::<Vec<_>>()[..],
        [
            LogPayload::NewSession { .. },
            LogPayload::UserState(_),
            LogPayload::Changes(_)
        ]
    ));
    assert_eq!(shown(&host, &reg, data), (8, 0), "the host's own camera");
    let as_guest = host
        .view_at_history(&reg, BranchId::main(), &host.heads(), guest.user())
        .unwrap();
    let as_guest = as_guest.open_data_by_id::<MinimalTestModule>(data).unwrap();
    assert_eq!(
        as_guest.persistent_user.num, 60,
        "written anew, it travels like any editor's"
    );
    assert_eq!(shown(&guest, &reg, data), (8, 60));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_viewer_changes_nothing_in_the_log() {
    let reg = registry();
    let (host, mut guest, data) = host_and_viewer(&reg);
    assert_eq!(guest.write_refusal(), Some(WriteRefusal::ViewOnly));
    assert!(matches!(
        edit(&mut guest, &reg, data, 9),
        Err(ApplyError::Refused(WriteRefusal::ViewOnly))
    ));
    assert!(matches!(
        guest.create_branch(BranchId::new(), "Tall", &reg),
        Err(CreateBranchError::Refused(WriteRefusal::ViewOnly))
    ));
    let view = guest.create_view(&reg).unwrap();
    let document = view.documents().next().unwrap().id;
    assert!(guest
        .duplicate_document(document, "/copy".try_into().unwrap(), &reg)
        .is_err());
    guest.undo();
    guest.redo();
    assert_eq!(
        guest.merge_branch_at(BranchId::new(), BranchId::main(), guest.heads()),
        Err(MergeBranchError::Refused(WriteRefusal::ViewOnly))
    );
    guest.merge_branch(BranchId::new(), BranchId::main());
    assert_eq!(guest.start_session(), None);
    // The session data a tool drafts in is no entry either.
    let view = guest.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&guest);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_session(3, &mut cb);
    guest.apply_changes(cb, &reg).unwrap();
    assert_eq!(keys(&guest), keys(&host));
}

/// Edit access that ends and comes back: what the guest turned while viewing is private again,
/// and the next edit starts a session of its own.
#[wasm_bindgen_test(unsupported = test)]
fn user_state_is_private_again_once_edit_access_ends() {
    let reg = registry();
    let (mut host, mut guest, data) = host_and_viewer(&reg);
    guest.set_access(Access::Edit);
    edit(&mut guest, &reg, data, 6).unwrap();
    orbit(&mut guest, &reg, data, 10);
    let first = guest.current_session().unwrap();
    host_accepts(&mut host, &guest, &reg);

    guest.set_access(Access::View);
    let len = guest.log_len();
    orbit(&mut guest, &reg, data, 20);
    assert_eq!(guest.log_len(), len);
    assert_eq!(shown(&guest, &reg, data), (6, 20));
    // The host works on in the meantime.
    edit(&mut host, &reg, data, 7).unwrap();
    guest.receive(&host.missing_in(&guest), &reg);
    assert_eq!(shown(&guest, &reg, data), (7, 20));

    guest.set_access(Access::Edit);
    edit(&mut guest, &reg, data, 8).unwrap();
    assert_ne!(guest.current_session(), Some(first));
    host_accepts(&mut host, &guest, &reg);
    assert_eq!(shown(&host, &reg, data).0, 8);
    assert_eq!(shown(&guest, &reg, data), (8, 20));
}

/// What a viewer hid on a branch is written with their first edit on that branch, never on
/// another, and the branch they have open with the first edit anywhere.
#[wasm_bindgen_test(unsupported = test)]
fn user_state_of_another_branch_waits_for_an_edit_there() {
    let reg = registry();
    let (mut host, _, data) = host_and_viewer(&reg);
    let tall = BranchId::new();
    host.create_branch(tall, "Tall", &reg).unwrap();
    host.open_branch(BranchId::main());
    let mut guest = host.fork_replica(UserId::new());
    guest.set_access(Access::View);
    orbit(&mut guest, &reg, data, 1);
    guest.open_branch(tall);
    orbit(&mut guest, &reg, data, 2);
    assert_eq!(shown(&guest, &reg, data).1, 2);
    guest.open_branch(BranchId::main());
    assert_eq!(shown(&guest, &reg, data).1, 1);
    let open = |project: &Project| {
        let view = project.create_view(&reg).unwrap();
        let list = project.fixed_id(None, project::fixed::BRANCH_LIST);
        let list = view.open_data_by_id::<BranchesModule>(list).unwrap();
        list.persistent_user.branch
    };
    guest.open_branch(tall);
    assert_eq!(open(&guest), Some(tall));

    guest.set_access(Access::Edit);
    edit(&mut guest, &reg, data, 8).unwrap();
    host_accepts(&mut host, &guest, &reg);
    let seen_by_guest = |host: &Project, branch: BranchId| {
        let view = host
            .view_at_history(&reg, branch, &host.heads(), guest.user())
            .unwrap();
        let num = view
            .open_data_by_id::<MinimalTestModule>(data)
            .unwrap()
            .persistent_user
            .num;
        num
    };
    assert_eq!(seen_by_guest(&host, tall), 2);
    assert_eq!(seen_by_guest(&host, BranchId::main()), 0, "not shared yet");
    guest.open_branch(BranchId::main());
    assert_eq!(shown(&guest, &reg, data).1, 1, "still shown");
    assert_eq!(open(&guest), None);
}

/// A branch a raised guest creates still starts with its fork.
#[wasm_bindgen_test(unsupported = test)]
fn a_branch_created_after_viewing_starts_with_its_fork() {
    let reg = registry();
    let (mut host, mut guest, data) = host_and_viewer(&reg);
    orbit(&mut guest, &reg, data, 4);
    guest.open_branch(BranchId::main());
    guest.set_access(Access::Edit);
    let tall = BranchId::new();
    guest.create_branch(tall, "Tall", &reg).unwrap();
    let sent = host_accepts(&mut host, &guest, &reg);
    assert!(matches!(sent[0].payload(), LogPayload::NewSession { branch, .. } if *branch == tall));
    assert!(matches!(sent[1].payload(), LogPayload::MergeBranch { into, .. } if *into == tall));
}

#[wasm_bindgen_test(unsupported = test)]
fn copies_of_a_viewers_project_keep_the_view_to_the_viewer() {
    let reg = registry();
    let (_, mut guest, data) = host_and_viewer(&reg);
    orbit(&mut guest, &reg, data, 40);

    let point = guest.log().last().unwrap().key();
    let mut first = guest
        .read_only_at(&reg, Some(point), UserStateAt::Present)
        .unwrap();
    assert_eq!(shown(&first, &reg, data), (5, 40));
    let since = first.log_len();
    orbit(&mut first, &reg, data, 50);
    let mut second = guest
        .read_only_at(&reg, Some(point), UserStateAt::Present)
        .unwrap();
    second.carry_view_state(&first, since);
    assert_eq!(shown(&second, &reg, data), (5, 50));
    let then = guest
        .read_only_at(&reg, Some(point), UserStateAt::Point)
        .unwrap();
    assert_eq!(shown(&then, &reg, data), (5, 0));

    let copy = guest.editable_copy();
    let user = copy.user();
    let mut copy = Project::from_bytes(&copy.to_bytes(&reg).unwrap(), &reg).unwrap();
    copy.set_user(user, None);
    assert_eq!(shown(&copy, &reg, data), (5, 40), "written into the copy");
    assert_eq!(copy.write_refusal(), None, "a copy is the viewer's own");
    edit(&mut copy, &reg, data, 6).unwrap();
    assert_eq!(shown(&copy, &reg, data), (6, 40));

    assert_eq!(
        shown(&guest.fork_replica(UserId::new()), &reg, data),
        (5, 0),
        "another device never gets it"
    );
    guest.set_user(UserId::new(), None);
    assert_eq!(shown(&guest, &reg, data), (5, 0), "nor another user");
}

/// A guest raised to an editor who has not edited yet looks at the history: what they turn in one
/// copy shows in the next, not what they had turned before.
#[wasm_bindgen_test(unsupported = test)]
fn a_history_copy_shows_what_was_turned_last_after_a_promotion() {
    let reg = registry();
    let (_, mut guest, data) = host_and_viewer(&reg);
    orbit(&mut guest, &reg, data, 40);
    guest.set_access(Access::Edit);
    let point = guest.log().last().unwrap().key();
    let copy = |guest: &Project| {
        guest
            .read_only_at(&reg, Some(point), UserStateAt::Present)
            .unwrap()
    };
    let mut first = copy(&guest);
    let since = first.log_len();
    orbit(&mut first, &reg, data, 50);
    let mut second = copy(&guest);
    second.carry_view_state(&first, since);
    assert_eq!(shown(&second, &reg, data), (5, 50));
    let since = second.log_len();
    orbit(&mut second, &reg, data, 60);
    let mut third = copy(&guest);
    third.carry_view_state(&second, since);
    assert_eq!(shown(&third, &reg, data).1, 60);
}

fn delete(project: &mut Project, reg: &ModuleRegistry, data: DataId) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    let document = view.owner_of(data).expect("a document holds the data");
    view.open_document(document).unwrap().delete(&mut cb);
    project.apply_changes(cb, reg).unwrap();
}

#[test]
fn undo_is_named_for_a_deleted_document_only_while_it_brings_it_back() {
    let reg = registry();
    let (host, _, data) = host_and_viewer(&reg);
    let shows = |project: &Project| project.create_view(&reg).unwrap().owner_of(data).is_some();

    let mut own = host.fork_replica(UserId::new());
    delete(&mut own, &reg, data);
    assert_eq!(own.way_back(data), Some(WayBack::Undo));
    own.undo();
    assert!(shows(&own));

    // Another step on the page comes first now.
    delete(&mut own, &reg, data);
    let view = own.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&own);
    let _ = view.create_document::<MinimalTestModule>(&mut cb, "/e".try_into().unwrap());
    own.apply_changes(cb, &reg).unwrap();
    assert_eq!(own.way_back(data), Some(WayBack::Branch));
    own.undo();
    assert!(!shows(&own));
    assert_eq!(own.way_back(data), Some(WayBack::Undo));

    let mut restarted = Project::from_bytes(&own.to_bytes(&reg).unwrap(), &reg).unwrap();
    assert_eq!(restarted.way_back(data), Some(WayBack::Branch));
    restarted.undo();
    assert!(!shows(&restarted));

    // Another person sees what the first one deleted, and only the first can undo it.
    let mut other = own.fork_replica(UserId::new());
    assert_eq!(other.way_back(data), Some(WayBack::Branch));
    other.set_access(Access::View);
    assert_eq!(other.way_back(data), None);
    other.set_access(Access::OwnBranch(other.current_branch()));
    assert_eq!(other.way_back(data), None);
    let never = DataId::from_uuid(uuid::Uuid::from_u128(1));
    assert_eq!(own.way_back(never), None);
}

#[test]
fn undo_is_not_named_for_a_document_another_person_deleted_too() {
    let reg = registry();
    let (host, _, data) = host_and_viewer(&reg);
    let mut own = host.fork_replica(UserId::new());
    let mut other = host.fork_replica(UserId::new());
    let held = other.log_len();
    delete(&mut own, &reg, data);
    delete(&mut other, &reg, data);
    own.receive(&other.log()[held..], &reg);
    assert_eq!(own.way_back(data), Some(WayBack::Branch));
    own.undo();
    assert!(own.create_view(&reg).unwrap().owner_of(data).is_none());
}

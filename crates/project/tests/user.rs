//! Whose sessions a project writes and whose user state it shows, when the user changes and
//! before the user is known for good.

#[path = "common/minimal_test_module.rs"]
mod minimal_test_module;

use minimal_test_module::MinimalTestModule;
use project::{
    BranchId, BranchesModule, ChangeBuilder, DataId, LogPayload, ModuleRegistry, Project,
    SessionId, UserId, UserStateAt,
};
use wasm_bindgen_test::wasm_bindgen_test;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    reg
}

/// A project of `user` with one data.
fn project_of(user: UserId, reg: &ModuleRegistry) -> (Project, DataId) {
    let mut project = Project::new();
    project.set_user(user, None);
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let data = view.create_data::<MinimalTestModule>(&mut cb);
    project.apply_changes(cb, reg).unwrap();
    (project, data)
}

fn set_user_state(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent_user(num, &mut cb);
    project.apply_user_state(cb, reg).unwrap();
}

fn edit(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent(num, &mut cb);
    project.apply_changes(cb, reg).unwrap();
}

/// The model and the user state `project` shows.
fn shown(project: &Project, reg: &ModuleRegistry, data: DataId) -> (i32, i32) {
    let view = project.create_view(reg).unwrap();
    let data = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
    (data.persistent.num, data.persistent_user.num)
}

/// The user of each session that wrote user state, in log order.
fn writers_of_user_state(project: &Project) -> Vec<UserId> {
    let user_of = |session: SessionId| {
        project
            .log()
            .iter()
            .find_map(|entry| match entry.payload() {
                LogPayload::NewSession { user, .. } if entry.key().session == session => {
                    Some(*user)
                }
                _ => None,
            })
    };
    project
        .log()
        .iter()
        .filter(|entry| matches!(entry.payload(), LogPayload::UserState(_)))
        .map(|entry| user_of(entry.key().session).unwrap())
        .collect()
}

#[wasm_bindgen_test(unsupported = test)]
fn another_user_writes_in_sessions_of_their_own_on_every_branch() {
    let reg = registry();
    let (a, b) = (UserId::new(), UserId::new());
    let (mut project, data) = project_of(a, &reg);
    set_user_state(&mut project, &reg, data, 1);
    let other = BranchId::new();
    project.merge_branch(BranchId::main(), other);
    project.resume_branch(other);
    set_user_state(&mut project, &reg, data, 2);

    project.set_user(b, None);
    set_user_state(&mut project, &reg, data, 3);
    // The session of A on Main was parked when the branch opened.
    project.resume_branch(BranchId::main());
    set_user_state(&mut project, &reg, data, 4);
    assert_eq!(writers_of_user_state(&project), [a, a, b, b]);
    assert_eq!(shown(&project, &reg, data).1, 4, "B sees their own change");
    project.set_user(a, None);
    assert_eq!(shown(&project, &reg, data).1, 1, "A still sees theirs");
}

#[wasm_bindgen_test(unsupported = test)]
fn the_same_user_goes_on_in_their_session() {
    let reg = registry();
    let a = UserId::new();
    let (mut project, data) = project_of(a, &reg);
    let session = project.current_session();
    project.set_user(a, Some("A".into()));
    edit(&mut project, &reg, data, 2);
    assert_eq!(project.current_session(), session);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_view_at_a_history_names_the_viewer_it_was_made_for() {
    let reg = registry();
    let (a, b) = (UserId::new(), UserId::new());
    let (mut project, data) = project_of(a, &reg);
    set_user_state(&mut project, &reg, data, 1);
    project.set_user(b, None);
    let of = |viewer| {
        project
            .view_at_history(&reg, BranchId::main(), &project.heads(), viewer)
            .unwrap()
    };
    let num = |viewer| {
        let view = of(viewer);
        let data = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
        data.persistent_user.num
    };
    assert_eq!((of(a).user(), num(a)), (a, 1));
    assert_eq!((of(b).user(), num(b)), (b, 0));
    assert_eq!(project.create_view(&reg).unwrap().user(), b);
}

#[wasm_bindgen_test(unsupported = test)]
fn held_user_state_shows_and_stays_out_of_the_log_until_it_is_let_go() {
    let reg = registry();
    let provisional = UserId::new();
    for stored in [provisional, UserId::new()] {
        let (mut project, data) = project_of(provisional, &reg);
        project.hold_user_state(true);
        set_user_state(&mut project, &reg, data, 1);
        edit(&mut project, &reg, data, 5);
        set_user_state(&mut project, &reg, data, 2);
        assert_eq!(shown(&project, &reg, data), (5, 2));
        assert_eq!(writers_of_user_state(&project), []);
        let saved = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &reg).unwrap();
        assert_eq!(shown(&saved, &reg, data), (5, 0), "the model is saved");

        // Another window may have stored another user first.
        project.set_user(stored, None);
        assert_eq!(shown(&project, &reg, data), (5, 2));
        project.hold_user_state(false);
        assert_eq!(writers_of_user_state(&project), [stored]);
        assert_eq!(shown(&project, &reg, data), (5, 2));
        let mut saved = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &reg).unwrap();
        saved.set_user(stored, None);
        assert_eq!(shown(&saved, &reg, data), (5, 2));
        set_user_state(&mut project, &reg, data, 3);
        assert_eq!(shown(&project, &reg, data).1, 3);
    }
}

/// The branch has a session to go on in, and is not open when the state is let go of.
#[wasm_bindgen_test(unsupported = test)]
fn state_held_on_a_branch_is_written_when_its_session_goes_on() {
    let reg = registry();
    let user = UserId::new();
    let (mut project, data) = project_of(user, &reg);
    project.hold_user_state(true);
    set_user_state(&mut project, &reg, data, 1);
    let other = BranchId::new();
    project.merge_branch(BranchId::main(), other);
    project.resume_branch(other);
    project.hold_user_state(false);
    assert_eq!(writers_of_user_state(&project), []);

    project.resume_branch(BranchId::main());
    assert_eq!(shown(&project, &reg, data).1, 1);
    set_user_state(&mut project, &reg, data, 2);
    assert_eq!(shown(&project, &reg, data).1, 2, "the newest on top");
    let mut saved = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &reg).unwrap();
    saved.set_user(user, None);
    assert_eq!(shown(&saved, &reg, data).1, 2);
    assert_eq!(writers_of_user_state(&project), [user, user]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_fork_of_a_project_that_holds_user_state_back_does_too() {
    let reg = registry();
    let (mut project, data) = project_of(UserId::new(), &reg);
    project.hold_user_state(true);
    let mut fork = project.fork_replica(UserId::new());
    set_user_state(&mut fork, &reg, data, 1);
    assert_eq!(shown(&fork, &reg, data).1, 1);
    assert_eq!(fork.log_len(), project.log_len());
}

/// The branch a user has open is user state too, of the whole project.
#[wasm_bindgen_test(unsupported = test)]
fn the_branch_opened_while_user_state_is_held_is_written_once_it_is_let_go() {
    let reg = registry();
    let (mut project, _) = project_of(UserId::new(), &reg);
    project.hold_user_state(true);
    let branch = BranchId::new();
    project.create_branch(branch, "Tall", &reg).unwrap();
    let list = project.fixed_id(None, project::fixed::BRANCH_LIST);
    let open = |project: &Project| {
        let view = project.create_view(&reg).unwrap();
        let list = view.open_data_by_id::<BranchesModule>(list).unwrap();
        list.persistent_user.branch
    };
    assert_eq!(open(&project), Some(branch));
    assert_eq!(writers_of_user_state(&project), []);
    project.hold_user_state(false);
    assert_eq!(writers_of_user_state(&project), [project.user()]);
    assert_eq!(open(&project), Some(branch));
}

#[wasm_bindgen_test(unsupported = test)]
fn letting_go_of_nothing_writes_nothing() {
    let reg = registry();
    let (project, _) = project_of(UserId::new(), &reg);
    let mut opened = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &reg).unwrap();
    opened.hold_user_state(true);
    opened.hold_user_state(false);
    assert_eq!(opened.log_len(), project.log_len());
}

/// History shows copies of the project, one after the other.
#[wasm_bindgen_test(unsupported = test)]
fn a_read_only_copy_shows_held_user_state_and_hands_on_its_own() {
    let reg = registry();
    let (mut project, data) = project_of(UserId::new(), &reg);
    project.hold_user_state(true);
    set_user_state(&mut project, &reg, data, 1);
    let point = project.log()[1].key();
    let copy = |at| project.read_only_at(&reg, Some(point), at).unwrap();
    assert_eq!(shown(&copy(UserStateAt::Point), &reg, data).1, 0);
    let mut first = copy(UserStateAt::Present);
    assert_eq!(shown(&first, &reg, data).1, 1);
    let since = first.log_len();
    set_user_state(&mut first, &reg, data, 2);
    let mut second = copy(UserStateAt::Present);
    second.carry_view_state(&first, since);
    assert_eq!(shown(&second, &reg, data).1, 2);
    assert_eq!(
        shown(&project, &reg, data).1,
        1,
        "the project keeps its own"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn the_names_of_the_users_are_the_last_each_wrote_under() {
    let reg = registry();
    let (ana, ben, unnamed) = (UserId::new(), UserId::new(), UserId::new());
    let (mut project, data) = project_of(unnamed, &reg);
    for (user, name) in [(ana, "Ana"), (ben, "Ben"), (ana, "Ana B.")] {
        project.set_user(user, Some(name.into()));
        project.reset_session();
        edit(&mut project, &reg, data, 1);
    }
    let names = project.user_names();
    assert_eq!(names.len(), 2);
    assert_eq!(names[&ana], "Ana B.");
    assert_eq!(names[&ben], "Ben");
}

#[wasm_bindgen_test(unsupported = test)]
fn only_the_same_user_can_resume_the_released_branch_sessions() {
    let reg = registry();
    let user = UserId::new();
    let (mut project, data) = project_of(user, &reg);
    let main = project.current_session().unwrap();
    let other = BranchId::new();
    project.merge_branch(BranchId::main(), other);
    project.switch_branch(other);
    edit(&mut project, &reg, data, 2);
    let branch = project.current_session().unwrap();
    let bytes = project.to_bytes(&reg).unwrap();
    let sessions = project.into_local_sessions().unwrap();

    let mut reopened = Project::from_bytes(&bytes, &reg).unwrap();
    reopened.set_user(user, None);
    reopened.resume_local_sessions(sessions);
    assert_eq!(reopened.current_session(), Some(main));
    reopened.switch_branch(other);
    assert_eq!(reopened.current_session(), Some(branch));

    let mut another = Project::from_bytes(&bytes, &reg).unwrap();
    another.set_user(UserId::new(), None);
    another.resume_local_sessions(reopened.into_local_sessions().unwrap());
    assert_eq!(another.current_session(), None);
    another.switch_branch(other);
    assert_eq!(another.current_session(), None);
}

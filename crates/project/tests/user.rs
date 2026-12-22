//! Whose sessions a project writes and whose user state it shows, when the user changes.

#[path = "common/minimal_test_module.rs"]
mod minimal_test_module;

use minimal_test_module::MinimalTestModule;
use project::{
    BranchId, ChangeBuilder, DataId, LogPayload, ModuleRegistry, Project, SessionId, UserId,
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

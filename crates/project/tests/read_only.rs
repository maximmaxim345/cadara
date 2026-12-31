//! A copy of a project at a point of its log shows what the log held right after that entry,
//! without open drafts, and nothing written to it reaches the project.

mod common;

use common::*;
use project::{
    ApplyError, ChangeBuilder, DataId, EntryKind, LogKey, ModuleRegistry, Project,
    TrackedProjectView, UserId, UserStateAt,
};
use std::sync::Arc;

fn setup() -> (Project, DataId, ModuleRegistry) {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let doc = *view.create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap());
    project.apply_changes(cb, &reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let data = *view
        .open_document(doc)
        .unwrap()
        .create_data::<MinimalTestModule>(&mut cb);
    project.apply_changes_in(cb, data, &reg).unwrap();
    (project, data, reg)
}

fn edit(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent(num, &mut cb);
    project.apply_changes_in(cb, data, reg).unwrap();
}

fn set_user(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent_user(num, &mut cb);
    project.apply_user_state(cb, reg).unwrap();
}

fn set_session(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_session(num, &mut cb);
    project.apply_changes_in(cb, data, reg).unwrap();
}

/// The persistent, user and session numbers of `data` in a view of `project`.
fn read(project: &Project, reg: &ModuleRegistry, data: DataId) -> (i32, i32, i32) {
    let view = project.create_view(reg).unwrap();
    let data = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
    (
        data.persistent.num,
        data.persistent_user.num,
        data.session_data.num,
    )
}

/// The key of every edit of the log, in log order, with what it set.
fn edits(project: &Project, reg: &ModuleRegistry) -> Vec<(LogKey, String)> {
    project
        .history(reg)
        .unwrap()
        .entries()
        .iter()
        .filter(|entry| matches!(entry.kind, EntryKind::Edit { .. }))
        .map(|entry| (entry.key, entry.label.clone()))
        .collect()
}

fn key_of(project: &Project, reg: &ModuleRegistry, label: &str) -> LogKey {
    edits(project, reg)
        .into_iter()
        .find(|(_, l)| l == label)
        .unwrap_or_else(|| panic!("an edit {label}"))
        .0
}

#[test]
fn a_point_shows_the_edits_up_to_it_without_the_open_draft() {
    let (mut project, data, reg) = setup();
    for num in [3, 7, 21] {
        edit(&mut project, &reg, data, num);
    }
    set_session(&mut project, &reg, data, 99);
    assert_eq!(read(&project, &reg, data).2, 99);
    for (num, label) in [
        (3, "Set num to 3"),
        (7, "Set num to 7"),
        (21, "Set num to 21"),
    ] {
        let point = key_of(&project, &reg, label);
        let copy = project
            .read_only_at(&reg, Some(point), UserStateAt::Point)
            .unwrap();
        assert_eq!(read(&copy, &reg, data), (num, 0, 0));
    }
    let present = project
        .read_only_at(&reg, None, UserStateAt::Point)
        .unwrap();
    assert_eq!(read(&present, &reg, data), (21, 0, 0));
}

#[test]
fn only_views_of_a_copy_say_they_are_of_one() {
    let (project, _, reg) = setup();
    let copy = project
        .read_only_at(&reg, None, UserStateAt::Present)
        .unwrap();
    assert!(copy.create_view(&reg).unwrap().is_read_only_copy());
    assert!(!project.create_view(&reg).unwrap().is_read_only_copy());
    let new = copy.as_new_project();
    assert!(!new.create_view(&reg).unwrap().is_read_only_copy());
}

#[test]
fn what_a_copy_read_holds_in_the_project_and_its_copies_while_alike() {
    let (mut project, data, reg) = setup();
    edit(&mut project, &reg, data, 3);
    edit(&mut project, &reg, data, 7);
    let at = |label: &str| {
        let point = key_of(&project, &reg, label);
        let copy = project
            .read_only_at(&reg, Some(point), UserStateAt::Point)
            .unwrap();
        Arc::new(copy.create_view(&reg).unwrap())
    };
    let seven = at("Set num to 7");
    let (tracked, recorder) = TrackedProjectView::new(Arc::clone(&seven));
    let read = tracked.open_data_by_id::<MinimalTestModule>(data).unwrap();
    assert_eq!(read.persistent().num, 7);
    let validator = recorder.freeze();
    assert!(validator.is_cache_valid(&seven, &at("Set num to 7")));
    assert!(!validator.is_cache_valid(&seven, &at("Set num to 3")));
    assert!(validator.is_cache_valid(&seven, &project.create_view(&reg).unwrap()));
    let other = project.as_new_project();
    assert!(!validator.is_cache_valid(&seven, &other.create_view(&reg).unwrap()));
}

#[test]
fn a_view_right_after_a_change_holds_nothing_later() {
    let (mut project, data, reg) = setup();
    edit(&mut project, &reg, data, 3);
    edit(&mut project, &reg, data, 7);
    project.undo_in(data);
    for num in [7, 3] {
        let point = key_of(&project, &reg, &format!("Set num to {num}"));
        let view = project
            .view_right_after(&reg, project.current_branch(), point)
            .unwrap();
        let read = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
        assert_eq!(read.persistent.num, num);
        assert!(!view.is_read_only_copy());
    }
    assert_eq!(read(&project, &reg, data).0, 3);
}

#[test]
fn going_on_along_the_history_replays_only_what_lies_between() {
    let (mut project, data, reg) = setup();
    for num in 1..=20 {
        edit(&mut project, &reg, data, num);
    }
    let branch = project.current_branch();
    let num_at = |num: i32| {
        let point = key_of(&project, &reg, &format!("Set num to {num}"));
        let view = project.view_right_after(&reg, branch, point).unwrap();
        let read = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
        read.persistent.num
    };
    let whole = project.whole_replays();
    assert_eq!(num_at(2), 2);
    assert_eq!(project.whole_replays(), whole + 1);
    for num in 3..=20 {
        assert_eq!(num_at(num), num);
    }
    let copy = project.read_only_at(&reg, None, UserStateAt::Present);
    assert_eq!(read(&copy.unwrap(), &reg, data).0, 20);
    assert_eq!(project.whole_replays(), whole + 1);
    assert_eq!(num_at(4), 4, "a point before starts over");
    assert_eq!(project.whole_replays(), whole + 2);
}

#[test]
fn an_edit_undone_later_shows_at_its_point() {
    let (mut project, data, reg) = setup();
    edit(&mut project, &reg, data, 3);
    edit(&mut project, &reg, data, 7);
    project.undo_in(data);
    assert_eq!(read(&project, &reg, data).0, 3);
    let point = key_of(&project, &reg, "Set num to 7");
    let copy = project
        .read_only_at(&reg, Some(point), UserStateAt::Point)
        .unwrap();
    assert_eq!(read(&copy, &reg, data).0, 7);
    let present = project
        .read_only_at(&reg, None, UserStateAt::Point)
        .unwrap();
    assert_eq!(read(&present, &reg, data).0, 3);
}

#[test]
fn a_point_is_a_full_key_not_a_clock() {
    let (mut a, data, reg) = setup();
    let mut b = a.fork_replica(UserId::local());
    a.reset_session();
    edit(&mut a, &reg, data, 3);
    edit(&mut b, &reg, data, 7);
    a.merge_remote(&b, &reg).unwrap();
    let edits = edits(&a, &reg);
    let [(first, _), (second, second_label)] = &edits[2..] else {
        panic!("two concurrent edits after the setup");
    };
    let (first, second) = (*first, *second);
    assert_eq!(first.lamport, second.lamport, "the edits share a clock");
    let first_num = if second_label == "Set num to 7" { 3 } else { 7 };
    let copy = a
        .read_only_at(&reg, Some(first), UserStateAt::Point)
        .unwrap();
    assert_eq!(read(&copy, &reg, data).0, first_num);
    let copy = a
        .read_only_at(&reg, Some(second), UserStateAt::Point)
        .unwrap();
    assert_eq!(read(&copy, &reg, data).0, 10 - first_num);
}

#[test]
fn the_present_user_state_shows_at_an_earlier_point_when_asked() {
    let (mut project, data, reg) = setup();
    set_user(&mut project, &reg, data, 1);
    edit(&mut project, &reg, data, 3);
    set_user(&mut project, &reg, data, 2);
    edit(&mut project, &reg, data, 7);
    let point = key_of(&project, &reg, "Set num to 3");
    let at_point = project
        .read_only_at(&reg, Some(point), UserStateAt::Point)
        .unwrap();
    assert_eq!(read(&at_point, &reg, data), (3, 1, 0));
    let present = project
        .read_only_at(&reg, Some(point), UserStateAt::Present)
        .unwrap();
    assert_eq!(read(&present, &reg, data), (3, 2, 0));
}

#[test]
fn writing_to_a_copy_leaves_the_project_as_it_was() {
    let (mut project, data, reg) = setup();
    edit(&mut project, &reg, data, 3);
    set_user(&mut project, &reg, data, 1);
    set_session(&mut project, &reg, data, 5);
    let saved = project.to_bytes(&reg).unwrap();
    let length = project.log_len();
    let point = key_of(&project, &reg, "Set num to 3");
    let mut copy = project
        .read_only_at(&reg, Some(point), UserStateAt::Present)
        .unwrap();
    edit(&mut copy, &reg, data, 40);
    set_user(&mut copy, &reg, data, 4);
    set_session(&mut copy, &reg, data, 6);
    assert_eq!(read(&copy, &reg, data), (40, 4, 6));
    let view = copy.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent(50, &mut cb);
    assert!(matches!(
        project.apply_changes_in(cb, data, &reg),
        Err(ApplyError::InvalidChangeBuilder)
    ));
    assert_eq!(project.log_len(), length);
    assert_eq!(project.to_bytes(&reg).unwrap(), saved);
    assert_eq!(read(&project, &reg, data), (3, 1, 5));
}

#[test]
fn a_copy_at_another_point_keeps_what_the_user_set_in_the_last_one_but_no_session_data() {
    let (mut project, data, reg) = setup();
    edit(&mut project, &reg, data, 3);
    edit(&mut project, &reg, data, 7);
    let mut first = project
        .read_only_at(&reg, None, UserStateAt::Present)
        .unwrap();
    let since = first.log_len();
    set_user(&mut first, &reg, data, 8);
    set_user(&mut first, &reg, data, 4);
    set_session(&mut first, &reg, data, 6);
    let point = key_of(&project, &reg, "Set num to 3");
    let mut second = project
        .read_only_at(&reg, Some(point), UserStateAt::Present)
        .unwrap();
    second.carry_view_state(&first, since);
    assert_eq!(read(&second, &reg, data), (3, 4, 0));
    set_user(&mut second, &reg, data, 5);
    assert_eq!(read(&second, &reg, data), (3, 5, 0));
}

#[test]
fn only_changes_beyond_session_data_write_the_log() {
    let (project, data, reg) = setup();
    let view = project.create_view(&reg).unwrap();
    let data = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    assert!(!cb.writes_log());
    data.apply_session(3, &mut cb);
    assert!(!cb.writes_log());
    data.apply_persistent_user(4, &mut cb);
    assert!(cb.writes_log());
    let mut cb = ChangeBuilder::from(&view);
    data.apply_persistent(5, &mut cb);
    assert!(cb.writes_log());
}

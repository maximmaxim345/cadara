mod common;

use common::*;
use project::{BranchId, ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project, UserId};

/// Checks the latest view, built on the replay of the view before, against a replay of the whole log.
#[track_caller]
fn assert_matches_full_replay(project: &Project, reg: &ModuleRegistry) {
    let latest = project.create_view(reg).unwrap();
    // A cutoff below `u64::MAX` replays the whole log and leaves the kept replay alone.
    let full = project
        .create_view_at(reg, project.current_branch(), u64::MAX - 1)
        .unwrap();
    assert_eq!(
        serde_json::to_value(&latest).unwrap(),
        serde_json::to_value(&full).unwrap()
    );
}

struct Setup {
    reg: ModuleRegistry,
    project: Project,
    doc: DocumentId,
    data: DataId,
    orphan: DataId,
}

/// A project with a document holding data with all four sections set, and an orphan data.
///
/// `TestModule` is left out since its default data differs on every replay.
fn setup() -> Setup {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let doc = view.create_document::<MinimalTestModule>(&mut cb, "/doc".try_into().unwrap());
    let (doc, data) = (doc.id, doc.primary);
    let orphan = view.create_data::<MinimalTestModule>(&mut cb);
    project.apply_changes(cb, &reg).unwrap();

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let minimal = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
    minimal.apply_persistent(10, &mut cb);
    minimal.apply_persistent_user(10, &mut cb);
    minimal.apply_session(10, &mut cb);
    minimal.apply_shared(10, &mut cb);
    project.apply_changes(cb, &reg).unwrap();
    Setup {
        reg,
        project,
        doc,
        data,
        orphan,
    }
}

fn edit(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let mut cb = ChangeBuilder::from(&*project);
    project
        .create_view(reg)
        .unwrap()
        .open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent(num, &mut cb);
    project.apply_changes(cb, reg).unwrap();
}

fn edit_user(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let mut cb = ChangeBuilder::from(&*project);
    project
        .create_view(reg)
        .unwrap()
        .open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent_user(num, &mut cb);
    project.apply_user_state(cb, reg).unwrap();
}

#[test]
fn appended_entries_match_a_full_replay() {
    let Setup {
        reg,
        mut project,
        doc,
        data,
        orphan,
        ..
    } = setup();
    assert_matches_full_replay(&project, &reg);

    edit(&mut project, &reg, data, 11);
    assert_matches_full_replay(&project, &reg);

    edit_user(&mut project, &reg, data, 12);
    assert_matches_full_replay(&project, &reg);

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.open_data_by_id::<MinimalTestModule>(orphan)
        .unwrap()
        .apply_persistent(13, &mut cb);
    project.apply_changes_in(cb, orphan, &reg).unwrap();
    assert_matches_full_replay(&project, &reg);

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let doc3 = view
        .create_document::<MinimalTestModule>(&mut cb, "/doc3".try_into().unwrap())
        .id;
    view.open_document(doc).unwrap().rename(&mut cb, "Renamed");
    project.apply_changes(cb, &reg).unwrap();
    assert_matches_full_replay(&project, &reg);

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.open_document(doc3).unwrap().delete(&mut cb);
    view.open_data_by_id::<MinimalTestModule>(orphan)
        .unwrap()
        .delete(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    assert_matches_full_replay(&project, &reg);
}

#[test]
fn undo_and_redo_match_a_full_replay() {
    let Setup {
        reg,
        mut project,
        data,
        orphan,
        ..
    } = setup();
    project.reset_session();
    for num in 1..=3 {
        edit(&mut project, &reg, data, num);
        assert_matches_full_replay(&project, &reg);
    }

    project.undo();
    assert_matches_full_replay(&project, &reg);
    project.undo();
    assert_matches_full_replay(&project, &reg);
    project.redo();
    assert_matches_full_replay(&project, &reg);

    edit(&mut project, &reg, data, 4);
    assert_matches_full_replay(&project, &reg);
    project.redo();
    assert_matches_full_replay(&project, &reg);

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.open_data_by_id::<MinimalTestModule>(orphan)
        .unwrap()
        .apply_persistent(5, &mut cb);
    project.apply_changes_in(cb, orphan, &reg).unwrap();
    assert_matches_full_replay(&project, &reg);
    project.undo_in(orphan);
    assert_matches_full_replay(&project, &reg);
    project.redo_in(orphan);
    assert_matches_full_replay(&project, &reg);
}

#[test]
fn session_and_shared_changes_match_a_full_replay() {
    let Setup {
        reg,
        mut project,
        data,
        ..
    } = setup();
    assert_matches_full_replay(&project, &reg);

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let minimal = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
    minimal.apply_session(20, &mut cb);
    minimal.apply_shared(21, &mut cb);
    project.apply_changes(cb, &reg).unwrap();
    assert_matches_full_replay(&project, &reg);

    edit(&mut project, &reg, data, 22);
    assert_matches_full_replay(&project, &reg);
}

#[test]
fn merged_sessions_match_a_full_replay() {
    let Setup {
        reg,
        mut project,
        data,
        ..
    } = setup();
    assert_matches_full_replay(&project, &reg);

    let mut other = project.fork_replica(UserId::new());
    edit(&mut other, &reg, data, 30);
    edit_user(&mut other, &reg, data, 31);
    project.merge_remote(&other, &reg).unwrap();
    assert_matches_full_replay(&project, &reg);

    edit(&mut project, &reg, data, 32);
    edit(&mut project, &reg, data, 33);
    edit(&mut other, &reg, data, 34);
    assert_matches_full_replay(&project, &reg);
    project.merge_remote(&other, &reg).unwrap();
    assert_matches_full_replay(&project, &reg);

    edit(&mut project, &reg, data, 35);
    assert_matches_full_replay(&project, &reg);
}

#[test]
fn branch_merges_match_a_full_replay() {
    let Setup {
        reg,
        mut project,
        data,
        ..
    } = setup();
    let main = project.current_branch();
    let feature = BranchId::new();
    assert_matches_full_replay(&project, &reg);

    project.switch_branch(feature);
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    let feature_data = view
        .create_document::<MinimalTestModule>(&mut cb, "/feature".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &reg).unwrap();
    assert_matches_full_replay(&project, &reg);

    project.switch_branch(main);
    assert_matches_full_replay(&project, &reg);
    project.merge_branch(feature, main);
    assert_matches_full_replay(&project, &reg);
    edit(&mut project, &reg, data, 41);
    assert_matches_full_replay(&project, &reg);

    let mut other = project.fork_replica(UserId::new());
    other.switch_branch(feature);
    edit(&mut other, &reg, feature_data, 42);
    project.merge_remote(&other, &reg).unwrap();
    assert_matches_full_replay(&project, &reg);
}

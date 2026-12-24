mod common;

use common::*;
use project::{
    BranchId, ChangeBuilder, DataId, DocumentId, LoadReport, ModuleRegistry, Project, UserId,
};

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
    setup_of(Project::new())
}

/// [`setup`] with a log of version 1, where an Undo goes on from the entry it reaches.
fn setup_version_1() -> Setup {
    let mut project = Project::new();
    project.write_as_version_1(true);
    setup_of(project)
}

fn setup_of(mut project: Project) -> Setup {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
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

/// Views of the undo histories of two data and of the project go over the whole log once, also as
/// a peer writes on the branch, and equal a replay of the whole log at every step.
#[test]
fn undo_and_redo_go_on_from_the_replay_of_the_view_before() {
    let Setup {
        reg,
        project,
        data,
        orphan,
        ..
    } = setup_version_1();
    // A fork holds no session and shared data, which leaves the entries of the log to compare.
    let fork = |project: &Project| project.fork_replica(UserId::local());
    let mut project = fork(&project);
    edit(&mut project, &reg, data, 11);
    let same = |project: &Project| {
        assert_eq!(
            serde_json::to_value(project.create_view(&reg).unwrap()).unwrap(),
            serde_json::to_value(fork(project).create_view(&reg).unwrap()).unwrap()
        );
    };
    same(&project);
    let whole = project.whole_replays();
    let edit_in = |project: &mut Project, data, num| {
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&*project);
        view.open_data_by_id::<MinimalTestModule>(data)
            .unwrap()
            .apply_persistent(num, &mut cb);
        project.apply_changes_in(cb, data, &reg).unwrap();
    };
    for round in 0..40 {
        edit_in(&mut project, data, 100 + round);
        edit_in(&mut project, orphan, 200 + round);
        edit(&mut project, &reg, data, 300 + round);
        edit_user(&mut project, &reg, data, 400 + round);
        same(&project);
    }
    // Reaches entries far from the tip, past those of the other histories.
    for _ in 0..30 {
        project.undo_in(data);
        same(&project);
        project.undo_in(orphan);
        project.undo();
        same(&project);
    }
    for _ in 0..12 {
        project.redo_in(orphan);
        project.redo();
        same(&project);
        project.redo_in(data);
        project.undo();
        same(&project);
    }
    edit_in(&mut project, data, 500);
    project.redo_in(data);
    same(&project);
    for _ in 0..80 {
        project.undo_in(data);
    }
    same(&project);
    assert_eq!(project.whole_replays(), whole);

    // The Undo of a peer reaches its own entries only.
    let mut peer = project.fork_replica(UserId::new());
    edit(&mut peer, &reg, data, 600);
    edit(&mut peer, &reg, data, 601);
    project.merge_remote(&peer, &reg).unwrap();
    same(&project);
    peer.undo();
    project.merge_remote(&peer, &reg).unwrap();
    same(&project);
    project.undo();
    same(&project);
    assert_eq!(project.whole_replays(), whole);
}

#[test]
fn undoing_a_branch_import_goes_over_the_whole_log_again() {
    let Setup {
        reg,
        mut project,
        data,
        ..
    } = setup();
    let main = project.current_branch();
    let other = BranchId::new();
    project.merge_branch(main, other);
    project.switch_branch(other);
    edit(&mut project, &reg, data, 20);
    project.switch_branch(main);
    edit(&mut project, &reg, data, 21);
    project.merge_branch(other, main);
    assert_matches_full_replay(&project, &reg);
    let whole = project.whole_replays();
    project.undo();
    assert_matches_full_replay(&project, &reg);
    project.redo();
    assert_matches_full_replay(&project, &reg);
    assert!(
        project.whole_replays() >= whole + 2 + 2,
        "both and the two they are checked against"
    );
    project.undo();
    project.undo();
    assert_matches_full_replay(&project, &reg);
}

/// Only a damaged file or one made by hand holds a key twice.
#[test]
fn a_file_holding_an_entry_twice_loads_it_once() {
    let Setup {
        reg,
        mut project,
        data,
        ..
    } = setup_version_1();
    edit(&mut project, &reg, data, 30);
    edit(&mut project, &reg, data, 31);
    let json = project::format::decode(&project.to_bytes(&reg).unwrap()).unwrap();
    let mut body: serde_json::Value = serde_json::from_slice(&json).unwrap();
    let log = body["log"].as_array_mut().unwrap();
    let entry = log[log.len() - 2].clone();
    log.push(entry);
    let file = project::format::encode(&serde_json::to_vec(&body).unwrap());

    let mut loaded = Project::from_bytes(&file, &reg).unwrap();
    loaded.write_as_version_1(true);
    assert_eq!(loaded.log_len(), project.log_len());
    let twice = project.log()[project.log_len() - 2].key();
    assert_eq!(loaded.load_reports(), [LoadReport::Repeated(twice)]);
    edit(&mut loaded, &reg, data, 32);
    assert_matches_full_replay(&loaded, &reg);
    let whole = loaded.whole_replays();
    loaded.undo();
    loaded.create_view(&reg).unwrap();
    assert_eq!(loaded.whole_replays(), whole);
    assert_matches_full_replay(&loaded, &reg);
}

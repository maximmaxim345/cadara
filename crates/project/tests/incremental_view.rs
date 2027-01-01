mod common;

use common::*;
use project::{
    BranchId, ChangeBuilder, DataId, DocumentId, LoadReport, LogEntry, LogKey, LogPayload,
    ModuleRegistry, Path, Project, UserId,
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
/// a peer writes on the branch.
#[test]
fn undo_and_redo_go_on_from_the_replay_of_the_view_before() {
    for setup in [setup(), setup_version_1()] {
        let (before, after) = undo_and_redo_in_three_histories(setup);
        assert_eq!(after, before);
    }
}

/// Undoes and redoes in the histories of two data and of the project, checking the view after
/// every step against a replay of the whole log. Gives the whole replays before and after.
fn undo_and_redo_in_three_histories(setup: Setup) -> (usize, usize) {
    let Setup {
        reg,
        project,
        data,
        orphan,
        ..
    } = setup;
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
    (whole, project.whole_replays())
}

/// Switching to and fro between branches goes on from the view each had last, over what was
/// written on the others meanwhile, and shows what a replay from the start does.
#[test]
fn switching_back_to_a_branch_goes_on_from_its_last_view() {
    let Setup {
        reg, project, data, ..
    } = setup();
    let mut project = project.fork_replica(UserId::local());
    let main = project.current_branch();
    let variant = BranchId::new();
    project.merge_branch(main, variant);
    let check = |project: &Project| {
        let from_start = project.fork_replica(UserId::local());
        assert_eq!(
            serde_json::to_value(project.create_view(&reg).unwrap()).unwrap(),
            serde_json::to_value(from_start.create_view(&reg).unwrap()).unwrap()
        );
    };
    for branch in [variant, main] {
        project.switch_branch(branch);
        check(&project);
    }
    let whole = project.whole_replays();
    for round in 0..10 {
        for (branch, num) in [(variant, 100), (main, 200)] {
            project.switch_branch(branch);
            check(&project);
            edit(&mut project, &reg, data, num + round);
            edit_user(&mut project, &reg, data, num + round);
            check(&project);
            project.undo();
            check(&project);
        }
    }
    assert_eq!(project.whole_replays(), whole);

    // An import brings entries from before the last view of its target.
    project.merge_branch(variant, main);
    check(&project);
    assert!(project.whole_replays() > whole);
}

/// By the rules of version 2 the views of Undos and Redos in the order of the changes go over
/// the whole log once, across two data, user state, a new change and the changes of a peer.
#[test]
fn undo_and_redo_in_the_order_of_the_changes_go_on_in_version_2() {
    let Setup {
        reg,
        project,
        data,
        orphan,
        ..
    } = setup();
    let mut project = project.fork_replica(UserId::local());
    let same = |project: &Project| {
        let whole = project.fork_replica(UserId::local());
        assert_eq!(
            serde_json::to_value(project.create_view(&reg).unwrap()).unwrap(),
            serde_json::to_value(whole.create_view(&reg).unwrap()).unwrap()
        );
    };
    let mut peer = project.fork_replica(UserId::new());
    edit(&mut peer, &reg, data, 1);
    project.merge_remote(&peer, &reg).unwrap();
    // Leaves a snapshot between the change that made the document and those undone, since placing
    // a document takes the rules.
    for num in 0..130 {
        edit(&mut project, &reg, data, num);
    }
    same(&project);
    let whole = project.whole_replays();
    for round in 0..40 {
        edit(&mut project, &reg, data, 100 + round);
        edit(&mut project, &reg, orphan, 200 + round);
        edit_user(&mut project, &reg, data, 400 + round);
        same(&project);
    }
    for _ in 0..60 {
        project.undo();
        same(&project);
    }
    for _ in 0..30 {
        project.redo();
        same(&project);
    }
    edit(&mut project, &reg, orphan, 500);
    same(&project);
    for _ in 0..20 {
        project.undo();
        project.undo();
        project.redo();
        same(&project);
    }
    for _ in 0..30 {
        project.redo();
        same(&project);
    }
    assert_eq!(project.whole_replays(), whole);
}

/// A view after an Undo below which a folder moved leaves snapshots that know of the move: a
/// document a peer who had not seen it puts into the old folder still follows it.
#[test]
fn an_undo_after_a_folder_moved_keeps_where_documents_made_apart_go() {
    let Setup {
        reg, project, data, ..
    } = setup();
    let mut project = project.fork_replica(UserId::local());
    let path = |path: &str| Path::try_from(path).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.create_folder(&mut cb, path("/Old")).unwrap();
    project.apply_changes(cb, &reg).unwrap();
    edit(&mut project, &reg, data, 0);
    // The move and the Undo lie between two places of snapshots, 16 entries apart, so the view
    // after the Undo starts below the move and the next snapshot comes from it.
    while project.log_len() < 40 || project.log_len() % 16 != 2 {
        edit(&mut project, &reg, data, 1);
    }
    let mut peer = project.fork_replica(UserId::new());

    let mut cb = ChangeBuilder::from(&project);
    let view = project.create_view(&reg).unwrap();
    view.move_folder(&mut cb, &path("/Old"), path("/Parts"))
        .unwrap();
    project.apply_changes(cb, &reg).unwrap();
    edit(&mut project, &reg, data, 2);
    edit(&mut project, &reg, data, 3);
    // The Undo has to take something back that a view applied.
    project.create_view(&reg).unwrap();
    project.undo();
    project.create_view(&reg).unwrap();
    for num in 0..20 {
        edit(&mut project, &reg, data, num);
    }

    // Undone edits change nothing below those snapshots and put the document above them.
    for num in 0..20 {
        edit(&mut peer, &reg, data, num);
        peer.undo();
    }
    let mut cb = ChangeBuilder::from(&peer);
    let view = peer.create_view(&reg).unwrap();
    let pin = view
        .create_document::<MinimalTestModule>(&mut cb, path("/Old/Pin"))
        .id;
    peer.apply_changes(cb, &reg).unwrap();
    project.merge_remote(&peer, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let pin = view.open_document(pin).unwrap();
    assert_eq!(pin.path(), Some(&path("/Parts/Pin")));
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
    } = setup();
    // Past a snapshot the Undo below can start from.
    for num in 0..40 {
        edit(&mut project, &reg, data, num);
    }
    let json = project::format::decode(&project.to_bytes(&reg).unwrap()).unwrap();
    let mut body: serde_json::Value = serde_json::from_slice(&json).unwrap();
    let log = body["log"].as_array_mut().unwrap();
    let entry = log[log.len() - 2].clone();
    log.push(entry);
    let file = project::format::encode(&serde_json::to_vec(&body).unwrap());

    let mut loaded = Project::from_bytes(&file, &reg).unwrap();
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

/// An import of format version 1 names nothing it took. It shows what the sessions of its source
/// leave of the entries before it, so an Undo written there later changes its target too.
#[test]
fn an_undo_after_an_import_of_version_1_shows_on_its_target() {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let side = BranchId::new();
    let add = |project: &mut Project, path: &str| {
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let _ = view.create_document::<MinimalTestModule>(&mut cb, path.try_into().unwrap());
        project.apply_changes(cb, &reg).unwrap();
        project.log().last().unwrap().key()
    };
    let documents = |project: &Project| project.create_view(&reg).unwrap().documents().count();
    for undo_of_version_1 in [true, false] {
        let mut project = Project::new();
        project.write_as_version_1(true);
        add(&mut project, "/first");
        project.switch_branch(side);
        let session = add(&mut project, "/on the side").session;
        project.switch_branch(BranchId::main());
        project.merge_branch(side, BranchId::main());
        // From here on the log follows the rules of version 2.
        project.write_as_version_1(false);
        project.reset_session();
        let last = add(&mut project, "/new");
        assert_eq!(documents(&project), 3);
        // The session on the side goes on and takes its document back.
        let key = LogKey {
            lamport: last.lamport + 1,
            session,
        };
        let seen = (!undo_of_version_1).then(|| project.heads());
        project.write_unchecked(LogEntry::new(key, 0, None, seen, LogPayload::Undo));
        assert_eq!(documents(&project), 2);
        assert_matches_full_replay(&project, &reg);
    }
}

/// What a fork writes stays in it, although it goes on from a copy of the kept replay, which shares
/// its data with the one of the project until one of them changes it.
#[test]
fn a_fork_going_on_from_the_kept_replay_never_reaches_the_project() {
    let Setup {
        reg,
        mut project,
        doc,
        data,
        orphan,
    } = setup();
    project.set_user(UserId::new(), None);
    edit_user(&mut project, &reg, data, 20);
    let numbers = |project: &Project| {
        let view = project.create_view(&reg).unwrap();
        view.open_data_by_id::<MinimalTestModule>(data)
            .map(|d| (d.persistent.num, d.persistent_user.num))
    };
    let json = |project: &Project| {
        let view = project.create_view(&reg).unwrap();
        serde_json::to_value(view).unwrap()
    };
    let before = json(&project);
    assert_eq!(numbers(&project), Some((10, 20)));
    let (whole, log) = (project.whole_replays(), project.log_len());

    for user in [project.user(), UserId::new()] {
        let mut fork = project.fork_going_on(user);
        let camera = if user == project.user() { 20 } else { 10 };
        assert_eq!(numbers(&fork), Some((10, camera)), "the camera of `user`");
        edit(&mut fork, &reg, data, 30);
        edit_user(&mut fork, &reg, data, 31);
        assert_eq!(numbers(&fork), Some((30, 31)));
        edit(&mut fork, &reg, orphan, 32);
        let mut cb = ChangeBuilder::from(&fork);
        let view = fork.create_view(&reg).unwrap();
        let _ = view.create_document::<MinimalTestModule>(&mut cb, "/more".try_into().unwrap());
        view.open_document(doc).unwrap().delete(&mut cb);
        fork.apply_changes(cb, &reg).unwrap();
        assert_eq!(numbers(&fork), None);
        assert_eq!(fork.whole_replays(), 0, "the fork went on");

        assert_eq!(json(&project), before);
        assert_eq!(project.whole_replays(), whole, "the project goes on");
        assert_eq!(project.log_len(), log);
    }

    // A fork for somebody whose entries the project holds shows their camera, which its own
    // replay left out.
    let mut peer = project.fork_going_on(UserId::new());
    edit_user(&mut peer, &reg, data, 35);
    project.merge_remote(&peer, &reg).unwrap();
    assert_eq!(numbers(&project), Some((10, 20)));
    let fork = project.fork_going_on(peer.user());
    assert_eq!(numbers(&fork), Some((10, 35)));

    // Nor does what the project writes later reach a fork.
    let fork = project.fork_going_on(project.user());
    edit(&mut project, &reg, data, 40);
    assert_eq!(numbers(&project), Some((40, 20)));
    assert_eq!(numbers(&fork), Some((10, 20)));
}

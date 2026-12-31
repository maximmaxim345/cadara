#[path = "common/random.rs"]
mod random;

use module::{DataSection, Module};
use project::{
    BranchId, ChangeBuilder, DataId, DataReferences, EntryKind, History, Mark, ModuleRegistry,
    Project, Relation, UserId,
};
use random::Random;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// A module whose data holds a number and reads other data, like a part an assembly places.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
struct HistoryTestModule {}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
struct Item {
    num: i32,
    reads: Vec<DataId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Edit {
    Set(i32),
    Read(DataId),
    Drop(DataId),
}

impl DataSection for Item {
    type Args = Edit;

    fn apply(&mut self, args: Edit) {
        match args {
            Edit::Set(num) => self.num = num,
            Edit::Read(data) => self.reads.push(data),
            Edit::Drop(data) => self.reads.retain(|read| *read != data),
        }
    }

    fn undo_history_name(args: &Edit) -> String {
        match args {
            Edit::Set(num) => format!("Set to {num}"),
            Edit::Read(_) => "Insert".into(),
            Edit::Drop(_) => "Remove".into(),
        }
    }
}

impl Module for HistoryTestModule {
    type PersistentData = Item;
    type PersistentUserData = Item;
    type SessionData = Item;
    type SharedData = Item;

    fn name() -> String {
        "History test".into()
    }

    fn uuid() -> Uuid {
        uuid::uuid!("890178c5-1247-45d1-baf8-b3f682eaeb52")
    }

    fn version() -> u32 {
        1
    }
}

impl DataReferences for HistoryTestModule {
    fn references(data: &Item) -> Vec<DataId> {
        data.reads.clone()
    }
}

/// A module whose data reads nothing, so an Undo of its edit leaves who reads whom alone.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
struct PlainTestModule {}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
struct Plain {
    num: i32,
}

impl DataSection for Plain {
    type Args = i32;

    fn apply(&mut self, num: i32) {
        self.num = num;
    }

    fn undo_history_name(num: &i32) -> String {
        format!("Set plain to {num}")
    }
}

impl Module for PlainTestModule {
    type PersistentData = Plain;
    type PersistentUserData = Plain;
    type SessionData = Plain;
    type SharedData = Plain;

    fn name() -> String {
        "Plain test".into()
    }

    fn uuid() -> Uuid {
        uuid::uuid!("8a61c0da-ecff-44f2-a678-a59a416246e6")
    }

    fn version() -> u32 {
        1
    }
}

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register_references::<HistoryTestModule>();
    reg.register::<PlainTestModule>();
    reg
}

/// Switches `project` to `branch` with a new session there, as switching did before sessions
/// were parked, so the entries of these tests keep their positions.
fn switch_ending_the_session(project: &mut Project, branch: BranchId) {
    project.reset_session();
    project.switch_branch(branch);
}

/// A project with one document per name, and the primary data of each.
fn documents(reg: &ModuleRegistry, names: &[&str]) -> (Project, Vec<DataId>) {
    let mut project = Project::new();
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = names
        .iter()
        .map(|name| {
            view.create_document::<HistoryTestModule>(
                &mut cb,
                format!("/{name}").try_into().unwrap(),
            )
            .primary
        })
        .collect();
    project.apply_changes(cb, reg).unwrap();
    (project, data)
}

fn edit(project: &mut Project, reg: &ModuleRegistry, edits: &[(DataId, Edit)]) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    for (data, edit) in edits {
        view.open_data_by_id::<HistoryTestModule>(*data)
            .unwrap()
            .apply_persistent(edit.clone(), &mut cb);
    }
    project.apply_changes_in(cb, edits[0].0, reg).unwrap();
}

/// `project` saved and loaded with the entry at each position, in log order, made at `clocks` milliseconds.
fn with_clocks(project: &Project, reg: &ModuleRegistry, clocks: &[u64]) -> Project {
    let json = project::format::decode(&project.to_bytes(reg).unwrap()).unwrap();
    let mut body: serde_json::Value = serde_json::from_slice(&json).unwrap();
    let log = body["log"].as_array_mut().unwrap();
    assert_eq!(log.len(), clocks.len(), "one clock per entry");
    let key = |entry: &serde_json::Value| {
        (
            entry["lamport"].as_u64().unwrap(),
            entry["session"].as_str().unwrap().to_owned(),
        )
    };
    let mut order: Vec<usize> = (0..log.len()).collect();
    order.sort_by_key(|&i| key(&log[i]));
    for (position, &i) in order.iter().enumerate() {
        log[i]["wall_clock"] = clocks[position].into();
    }
    let bytes = project::format::encode(&serde_json::to_vec(&body).unwrap());
    Project::from_bytes(&bytes, reg).unwrap()
}

fn at(millis: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(millis)
}

fn labels(history: &History) -> Vec<&str> {
    history
        .entries()
        .iter()
        .map(|entry| entry.label.as_str())
        .collect()
}

fn marks(history: &History, root: DataId) -> Vec<(usize, Relation)> {
    history
        .marks(root)
        .into_iter()
        .map(
            |Mark {
                 position, relation, ..
             }| (position, relation),
        )
        .collect()
}

fn marks_via(history: &History, root: DataId) -> Vec<(usize, Relation, Option<usize>)> {
    history
        .marks(root)
        .into_iter()
        .map(|mark| (mark.position, mark.relation, mark.via))
        .collect()
}

/// Session start, the documents, then one entry per edit.
fn edited(clock_count: usize) -> (Project, ModuleRegistry, DataId) {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Part"]);
    for num in 1..clock_count as i32 - 1 {
        edit(&mut project, &reg, &[(data[0], Edit::Set(num))]);
    }
    (project, reg, data[0])
}

#[test]
fn a_clock_running_back_never_maps_a_later_time_to_an_earlier_position() {
    let (project, reg, _) = edited(5);
    let project = with_clocks(&project, &reg, &[1000, 1000, 3000, 2000, 4000]);
    let history = project.history(&reg).unwrap();
    assert_eq!(history.position_at(at(999)), None, "before the first entry");
    assert_eq!(
        history.position_at(at(2500)),
        Some(1),
        "position 3 reads 2000 but follows an entry made at 3000"
    );
    assert_eq!(history.position_at(at(3000)), Some(3));
    assert_eq!(
        history.entry(3).unwrap().time,
        at(2000),
        "the entry keeps its clock"
    );
    let mut last = None;
    for millis in (0..5000).step_by(100) {
        let position = history.position_at(at(millis));
        assert!(position >= last, "{millis} ms maps before an earlier time");
        last = position;
    }
    assert_holds_nothing_later(&history);
}

#[test]
fn a_clock_running_ahead_holds_back_the_entries_after_it() {
    let (project, reg, _) = edited(5);
    let project = with_clocks(&project, &reg, &[1000, 5000, 2000, 2000, 2000]);
    let history = project.history(&reg).unwrap();
    assert_eq!(history.position_at(at(3000)), Some(0));
    assert_eq!(history.position_at(at(5000)), Some(4));
    assert_eq!(history.entry(2).unwrap().time, at(2000));
    assert_holds_nothing_later(&history);
}

/// Every answer of `position_at` holds no entry made after the time asked, and the next
/// position would.
fn assert_holds_nothing_later(history: &History) {
    let times: Vec<SystemTime> = history.entries().iter().map(|e| e.time).collect();
    for time in &times {
        let end = history.position_at(*time).map_or(0, |p| p + 1);
        assert!(times[..end].iter().all(|t| t <= time));
        assert!(end == times.len() || times[end] > *time);
    }
}

#[test]
fn equal_times_map_to_the_last_entry_made_then() {
    let (project, reg, _) = edited(5);
    let project = with_clocks(&project, &reg, &[1000, 1000, 2000, 2000, 2000]);
    let history = project.history(&reg).unwrap();
    assert_eq!(history.position_at(at(1999)), Some(1));
    assert_eq!(history.position_at(at(2000)), Some(4));
    assert_eq!(
        history.position_at(at(2000) + Duration::from_micros(999)),
        Some(4)
    );
}

#[test]
fn keys_find_their_positions_after_an_earlier_entry_arrives() {
    let reg = registry();
    let (mut a, data) = documents(&reg, &["Part"]);
    let mut b = a.fork_replica(UserId::new());
    edit(&mut a, &reg, &[(data[0], Edit::Set(1))]);
    edit(&mut a, &reg, &[(data[0], Edit::Set(2))]);
    let before = a.history(&reg).unwrap();
    let last = before.entries().last().unwrap().key;
    edit(&mut b, &reg, &[(data[0], Edit::Set(3))]);
    edit(&mut b, &reg, &[(data[0], Edit::Set(4))]);
    a.merge_remote(&b, &reg).unwrap();
    b.merge_remote(&a, &reg).unwrap();
    let after = a.history(&reg).unwrap();
    let moved = after.position_of(last).unwrap();
    assert_eq!(after.entry(moved).unwrap().key, last);
    assert_eq!(after.entry(moved).unwrap().label, "Set to 2");
    for replica in [&a, &b] {
        let keys: Vec<_> = replica
            .history(&reg)
            .unwrap()
            .entries()
            .iter()
            .map(|e| e.key)
            .collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted, "positions follow the log order");
    }
}

#[test]
fn undo_and_redo_name_and_reach_the_entry_they_step() {
    let (mut project, reg, part) = edited(2);
    edit(&mut project, &reg, &[(part, Edit::Set(1))]);
    edit(&mut project, &reg, &[(part, Edit::Set(2))]);
    project.undo_in(part);
    project.undo_in(part);
    project.redo_in(part);
    let history = project.history(&reg).unwrap();
    assert_eq!(
        labels(&history),
        [
            "Start session",
            "Create Part",
            "Set to 1",
            "Set to 2",
            "Undo set to 2",
            "Undo set to 1",
            "Redo set to 1",
        ]
    );
    let kinds: Vec<_> = history.entries().iter().map(|e| e.kind.clone()).collect();
    assert!(matches!(kinds[2], EntryKind::Edit { undone: false, .. }));
    assert!(matches!(kinds[3], EntryKind::Edit { undone: true, .. }));
    assert_eq!(kinds[4], EntryKind::Undo { target: Some(3) });
    assert_eq!(kinds[5], EntryKind::Undo { target: Some(2) });
    assert_eq!(kinds[6], EntryKind::Redo { target: Some(2) });
}

#[test]
fn an_undo_reaches_every_change_of_a_grouped_edit() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["A", "B"]);
    edit(
        &mut project,
        &reg,
        &[(data[0], Edit::Set(1)), (data[1], Edit::Set(2))],
    );
    project.undo_in(data[0]);
    let history = project.history(&reg).unwrap();
    let EntryKind::Edit { changes, undone } = &history.entry(2).unwrap().kind else {
        panic!("the grouped edit is one entry");
    };
    assert!(undone);
    assert_eq!(changes.len(), 2);
    assert_eq!(history.changes(2).len(), 2);
    assert!(history.changes(3).is_empty());
    let undo = history.entry(3).unwrap();
    assert_eq!(undo.kind, EntryKind::Undo { target: Some(2) });
    assert_eq!(undo.data, [data[0], data[1]].into_iter().collect());
}

#[test]
fn interleaved_sessions_keep_their_users_and_their_own_undo() {
    let reg = registry();
    let (mut a, data) = documents(&reg, &["Part"]);
    let part = data[0];
    let bob = UserId::new();
    let mut b = a.fork_replica(bob);
    edit(&mut a, &reg, &[(part, Edit::Set(1))]);
    edit(&mut b, &reg, &[(part, Edit::Set(2))]);
    a.merge_remote(&b, &reg).unwrap();
    edit(&mut a, &reg, &[(part, Edit::Set(3))]);
    b.undo_in(part);
    a.merge_remote(&b, &reg).unwrap();
    let history = a.history(&reg).unwrap();
    let find = |label: &str| {
        history
            .entries()
            .iter()
            .position(|e| e.label == label)
            .unwrap_or_else(|| panic!("{label} is in the history"))
    };
    let (one, two, three) = (find("Set to 1"), find("Set to 2"), find("Set to 3"));
    let undo = find("Undo set to 2");
    assert_eq!(history.entry(one).unwrap().user, Some(UserId::local()));
    assert_eq!(history.entry(two).unwrap().user, Some(bob));
    assert_eq!(history.entry(undo).unwrap().user, Some(bob));
    assert_eq!(
        history.entry(undo).unwrap().kind,
        EntryKind::Undo { target: Some(two) },
        "Bob's Undo reaches his own edit, not the later one of the local user"
    );
    assert!(matches!(
        history.entry(three).unwrap().kind,
        EntryKind::Edit { undone: false, .. }
    ));
    assert!(matches!(
        history.entry(two).unwrap().kind,
        EntryKind::Edit { undone: true, .. }
    ));
}

#[test]
fn a_data_beside_the_primary_changes_with_its_document_only_when_deleted() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Assembly"]);
    let view = project.create_view(&reg).unwrap();
    let document = view.owner_of(data[0]).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let inline = *view
        .open_document(document)
        .unwrap()
        .create_data::<HistoryTestModule>(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_document(document)
        .unwrap()
        .rename(&mut cb, "Table");
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_document(document).unwrap().delete(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let history = project.history(&reg).unwrap();
    assert_eq!(
        labels(&history)[1..],
        [
            "Create Assembly",
            "Create data",
            "Rename to Table",
            "Delete Table"
        ]
    );
    assert!(
        history.entry(2).unwrap().documents.contains(&document),
        "the new data is in its document right after its creation"
    );
    assert!(history.entry(3).unwrap().documents.contains(&document));
    let data_of = |position| history.entry(position).unwrap().data.clone();
    assert_eq!(data_of(2), [inline].into());
    assert_eq!(
        data_of(3),
        [data[0]].into(),
        "renaming the document changes its primary data only"
    );
    assert_eq!(
        data_of(4),
        [data[0], inline].into(),
        "deleting the document changes all its data"
    );
}

#[test]
fn user_state_is_named_in_its_module_words() {
    let (mut project, reg, part) = edited(2);
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<HistoryTestModule>(part)
        .unwrap()
        .apply_persistent_user(Edit::Set(5), &mut cb);
    project.apply_user_state(cb, &reg).unwrap();
    let history = project.history(&reg).unwrap();
    assert!(matches!(
        history.entry(2).unwrap().kind,
        EntryKind::UserState { .. }
    ));
    assert_eq!(history.entry(2).unwrap().label, "Set to 5");
}

#[test]
fn concurrent_sessions_keep_their_own_clocks() {
    let reg = registry();
    let (mut a, data) = documents(&reg, &["Part"]);
    let mut b = a.fork_replica(UserId::new());
    for num in 1..=5 {
        edit(&mut a, &reg, &[(data[0], Edit::Set(num))]);
    }
    edit(&mut b, &reg, &[(data[0], Edit::Set(10))]);
    edit(&mut b, &reg, &[(data[0], Edit::Set(11))]);
    a.merge_remote(&b, &reg).unwrap();
    let order: Vec<String> = a
        .history(&reg)
        .unwrap()
        .entries()
        .iter()
        .map(|e| e.label.clone())
        .collect();
    let clocks: Vec<u64> = order
        .iter()
        .enumerate()
        .map(|(position, label)| match label.as_str() {
            "Start session" if position == 0 => 0,
            "Create Part" => 1000,
            "Set to 10" => 101_000,
            "Set to 11" => 102_000,
            "Start session" => 100_000,
            set => 1000 * set["Set to ".len()..].parse::<u64>().unwrap() + 1000,
        })
        .collect();
    let a = with_clocks(&a, &reg, &clocks);
    let history = a.history(&reg).unwrap();
    let five = history
        .entries()
        .iter()
        .position(|e| e.label == "Set to 5")
        .unwrap();
    assert_eq!(
        five,
        history.entries().len() - 1,
        "A's last edit ends the log"
    );
    assert_eq!(history.entry(five).unwrap().time, at(6000));
    let b_starts = history
        .entries()
        .iter()
        .position(|e| e.time == at(100_000))
        .unwrap();
    assert!(b_starts < five);
    assert_eq!(
        history.position_at(at(6500)),
        Some(b_starts - 1),
        "the state at 6.5 s stops before B's session, lacking A's later edits"
    );
    assert_holds_nothing_later(&history);
}

#[test]
fn a_time_before_1970_has_no_position() {
    let (project, reg, _) = edited(3);
    let project = with_clocks(&project, &reg, &[0, 0, 0]);
    let history = project.history(&reg).unwrap();
    assert_eq!(history.position_at(at(0)), Some(2));
    assert_eq!(
        history.position_at(UNIX_EPOCH - Duration::from_secs(1)),
        None
    );
}

#[test]
fn an_undo_names_the_document_holding_its_data_then() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Table"]);
    let view = project.create_view(&reg).unwrap();
    let table = view.owner_of(data[0]).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let leg = *view
        .open_document(table)
        .unwrap()
        .create_data::<HistoryTestModule>(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    edit(&mut project, &reg, &[(leg, Edit::Set(1))]);
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let own = view
        .open_data_by_id::<HistoryTestModule>(leg)
        .unwrap()
        .move_to_new_document(&mut cb, "/Leg".try_into().unwrap())
        .unwrap();
    project.apply_changes(cb, &reg).unwrap();
    project.undo_in(leg);
    let history = project.history(&reg).unwrap();
    let last = history.entries().len() - 1;
    assert_eq!(history.entry(3).unwrap().label, "Set to 1");
    assert_eq!(history.entry(last).unwrap().label, "Undo set to 1");
    assert_eq!(history.entry(3).unwrap().documents, [table].into());
    assert_eq!(
        history.entry(last).unwrap().documents,
        [own].into(),
        "the leg left the table before the Undo"
    );
}

#[test]
fn an_entry_of_another_branch_names_its_document() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Part"]);
    let document = project
        .create_view(&reg)
        .unwrap()
        .owner_of(data[0])
        .unwrap();
    edit(&mut project, &reg, &[(data[0], Edit::Set(1))]);
    switch_ending_the_session(&mut project, BranchId::new());
    let history = project.history(&reg).unwrap();
    assert_eq!(history.entry(2).unwrap().label, "Set to 1");
    assert_eq!(
        history.entry(2).unwrap().documents,
        [document].into(),
        "the side branch has no document, Main's edit is described on Main"
    );
}

#[test]
fn an_undone_rename_gives_the_document_its_name_back() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Part"]);
    let document = project
        .create_view(&reg)
        .unwrap()
        .owner_of(data[0])
        .unwrap();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_document(document)
        .unwrap()
        .rename(&mut cb, "Bracket");
    project.apply_changes(cb, &reg).unwrap();
    project.undo();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_document(document).unwrap().delete(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let history = project.history(&reg).unwrap();
    assert_eq!(
        labels(&history)[2..],
        ["Rename to Bracket", "Undo rename to Bracket", "Delete Part"]
    );
}

#[test]
fn undone_edits_and_their_undos_and_redos_are_marks() {
    let (mut project, reg, part) = edited(2);
    edit(&mut project, &reg, &[(part, Edit::Set(1))]);
    edit(&mut project, &reg, &[(part, Edit::Set(2))]);
    project.undo_in(part);
    project.undo_in(part);
    project.redo_in(part);
    let history = project.history(&reg).unwrap();
    assert_eq!(
        marks(&history, part),
        (1..7).map(|p| (p, Relation::Direct)).collect::<Vec<_>>(),
        "undone entries and the Undos and Redos stay in the history"
    );
}

#[test]
fn a_grouped_edit_and_its_undo_mark_each_data_it_changed() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["A", "B"]);
    edit(
        &mut project,
        &reg,
        &[(data[0], Edit::Set(1)), (data[1], Edit::Set(2))],
    );
    project.undo_in(data[0]);
    let history = project.history(&reg).unwrap();
    for root in &data {
        assert_eq!(
            marks(&history, *root),
            [
                (1, Relation::Direct),
                (2, Relation::Direct),
                (3, Relation::Direct)
            ]
        );
    }
}

#[test]
fn a_data_is_held_from_its_creation_on_but_not_while_it_is_deleted() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Part"]);
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let document = view.owner_of(data[0]).unwrap();
    view.open_document(document).unwrap().delete(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    project.undo();
    let history = project.history(&reg).unwrap();
    let held: Vec<bool> = (0..5).map(|p| history.holds(p, data[0])).collect();
    assert_eq!(
        held,
        [false, true, false, true, false],
        "the session, created, deleted, the delete undone, past the end"
    );
}

#[test]
fn a_data_beside_the_primary_is_marked_with_its_document_only_when_deleted() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Assembly"]);
    let view = project.create_view(&reg).unwrap();
    let document = view.owner_of(data[0]).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let inline = *view
        .open_document(document)
        .unwrap()
        .create_data::<HistoryTestModule>(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_document(document)
        .unwrap()
        .rename(&mut cb, "Table");
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_document(document).unwrap().delete(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let history = project.history(&reg).unwrap();
    assert_eq!(
        labels(&history)[1..],
        [
            "Create Assembly",
            "Create data",
            "Rename to Table",
            "Delete Table"
        ]
    );
    assert!(
        history.entry(2).unwrap().documents.contains(&document),
        "the new data is in its document right after its creation"
    );
    assert!(history.entry(3).unwrap().documents.contains(&document));
    assert_eq!(
        marks(&history, inline),
        [(2, Relation::Direct), (4, Relation::Direct)],
        "renaming the document changes its primary data only"
    );
    assert_eq!(
        marks(&history, data[0]),
        [
            (1, Relation::Direct),
            (3, Relation::Direct),
            (4, Relation::Direct)
        ],
        "creating other data in the document leaves the primary data alone"
    );
}

#[test]
fn a_component_counts_only_while_in_use() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Table", "Leg"]);
    let (table, leg) = (data[0], data[1]);
    edit(&mut project, &reg, &[(leg, Edit::Set(1))]);
    edit(&mut project, &reg, &[(table, Edit::Read(leg))]);
    edit(&mut project, &reg, &[(leg, Edit::Set(2))]);
    edit(&mut project, &reg, &[(table, Edit::Drop(leg))]);
    edit(&mut project, &reg, &[(leg, Edit::Set(3))]);
    let history = project.history(&reg).unwrap();
    assert_eq!(
        labels(&history)[2..],
        ["Set to 1", "Insert", "Set to 2", "Remove", "Set to 3"]
    );
    assert_eq!(
        marks(&history, table),
        [
            (1, Relation::Direct),
            (3, Relation::Direct),
            (4, Relation::Component),
            (5, Relation::Direct),
        ],
        "edits of the leg before its insertion and after its removal are left out"
    );
    assert_eq!(
        marks(&history, leg),
        [
            (1, Relation::Direct),
            (2, Relation::Direct),
            (4, Relation::Direct),
            (6, Relation::Direct),
        ]
    );
}

#[test]
fn a_component_edit_counts_when_in_use_before_or_after_it() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Table", "Leg"]);
    let (table, leg) = (data[0], data[1]);
    edit(&mut project, &reg, &[(table, Edit::Read(leg))]);
    edit(
        &mut project,
        &reg,
        &[(leg, Edit::Set(1)), (table, Edit::Drop(leg))],
    );
    edit(&mut project, &reg, &[(leg, Edit::Set(2))]);
    project.undo_in(leg);
    edit(&mut project, &reg, &[(table, Edit::Read(leg))]);
    project.undo_in(table);
    project.undo_in(leg);
    let history = project.history(&reg).unwrap();
    assert_eq!(
        labels(&history)[4..],
        [
            "Set to 2",
            "Undo set to 2",
            "Insert",
            "Undo insert",
            "Undo set to 1"
        ]
    );
    assert_eq!(
        marks(&history, table),
        [
            (1, Relation::Direct),
            (2, Relation::Direct),
            (3, Relation::Direct),
            (6, Relation::Direct),
            (7, Relation::Direct),
            (8, Relation::Direct),
        ],
        "the edit and the Undo of the leg while it is out are left out"
    );
}

#[test]
fn an_undo_of_a_component_edit_counts_while_in_use() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Table", "Leg"]);
    let (table, leg) = (data[0], data[1]);
    edit(&mut project, &reg, &[(table, Edit::Read(leg))]);
    edit(&mut project, &reg, &[(leg, Edit::Set(1))]);
    project.undo_in(leg);
    project.redo_in(leg);
    let history = project.history(&reg).unwrap();
    assert_eq!(
        marks(&history, table),
        [
            (1, Relation::Direct),
            (2, Relation::Direct),
            (3, Relation::Component),
            (4, Relation::Component),
            (5, Relation::Component),
        ]
    );
}

#[test]
fn undoing_an_insertion_ends_the_use_and_redoing_it_starts_it_again() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Table", "Leg"]);
    let (table, leg) = (data[0], data[1]);
    edit(&mut project, &reg, &[(table, Edit::Read(leg))]);
    project.undo_in(table);
    edit(&mut project, &reg, &[(leg, Edit::Set(1))]);
    project.redo_in(table);
    edit(&mut project, &reg, &[(leg, Edit::Set(2))]);
    let history = project.history(&reg).unwrap();
    assert_eq!(
        marks(&history, table),
        [
            (1, Relation::Direct),
            (2, Relation::Direct),
            (3, Relation::Direct),
            (5, Relation::Direct),
            (6, Relation::Component),
        ]
    );
}

#[test]
fn nested_components_count_once_per_edit() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Room", "Table", "Leg"]);
    let (room, table, leg) = (data[0], data[1], data[2]);
    edit(&mut project, &reg, &[(room, Edit::Read(table))]);
    edit(&mut project, &reg, &[(table, Edit::Read(leg))]);
    edit(&mut project, &reg, &[(leg, Edit::Set(1))]);
    edit(&mut project, &reg, &[(room, Edit::Read(leg))]);
    edit(
        &mut project,
        &reg,
        &[(leg, Edit::Set(2)), (table, Edit::Set(1))],
    );
    edit(&mut project, &reg, &[(table, Edit::Drop(leg))]);
    edit(&mut project, &reg, &[(room, Edit::Drop(leg))]);
    edit(&mut project, &reg, &[(leg, Edit::Set(3))]);
    let history = project.history(&reg).unwrap();
    assert_eq!(
        marks(&history, room),
        [
            (1, Relation::Direct),
            (2, Relation::Direct),
            (3, Relation::Component),
            (4, Relation::Component),
            (5, Relation::Direct),
            (6, Relation::Component),
            (7, Relation::Component),
            (8, Relation::Direct),
        ],
        "the leg counts two deep, and once for an edit reaching it twice"
    );
}

#[test]
fn deleting_a_component_in_use_counts() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Table", "Leg"]);
    let (table, leg) = (data[0], data[1]);
    edit(&mut project, &reg, &[(table, Edit::Read(leg))]);
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let document = view.owner_of(leg).unwrap();
    view.open_document(document).unwrap().delete(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let history = project.history(&reg).unwrap();
    let deleted = history.entry(3).unwrap();
    assert_eq!(deleted.label, "Delete Leg");
    assert_eq!(deleted.documents, [document].into_iter().collect());
    assert_eq!(
        marks(&history, table),
        [
            (1, Relation::Direct),
            (2, Relation::Direct),
            (3, Relation::Component),
        ]
    );
}

#[test]
fn an_edit_of_another_branch_shows_with_the_merge_that_brought_it() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Part"]);
    let main = project.current_branch();
    let side = BranchId::new();
    switch_ending_the_session(&mut project, side);
    project.merge_branch(main, side);
    edit(&mut project, &reg, &[(data[0], Edit::Set(1))]);
    switch_ending_the_session(&mut project, main);
    project.merge_branch(side, main);
    let history = project.history(&reg).unwrap();
    assert_eq!(
        labels(&history),
        [
            "Start session",
            "Create Part",
            "Start session",
            "Merge",
            "Set to 1",
            "Start session",
            "Merge"
        ]
    );
    assert!(matches!(
        history.entry(6).unwrap().kind,
        EntryKind::Merge { .. }
    ));
    let brought = history.brought(6);
    assert_eq!(brought, [4]);
    assert_eq!(
        marks_via(&history, data[0]),
        [
            (1, Relation::Direct, None),
            (4, Relation::Direct, Some(6)),
            (6, Relation::Direct, None),
        ],
        "the merge into the side branch is left out"
    );
}

#[test]
fn a_branch_shows_the_entries_before_its_fork_through_its_first_merge() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Table", "Leg"]);
    let (table, leg) = (data[0], data[1]);
    edit(&mut project, &reg, &[(table, Edit::Read(leg))]);
    edit(&mut project, &reg, &[(leg, Edit::Set(1))]);
    let main = project.current_branch();
    let side = BranchId::new();
    switch_ending_the_session(&mut project, side);
    project.merge_branch(main, side);
    edit(&mut project, &reg, &[(leg, Edit::Set(2))]);
    switch_ending_the_session(&mut project, main);
    edit(&mut project, &reg, &[(leg, Edit::Set(3))]);
    switch_ending_the_session(&mut project, side);
    let history = project.history(&reg).unwrap();
    assert_eq!(
        marks_via(&history, table),
        [
            (1, Relation::Direct, Some(5)),
            (2, Relation::Direct, Some(5)),
            (3, Relation::Component, Some(5)),
            (5, Relation::Direct, None),
            (6, Relation::Component, None),
        ],
        "the fork's merge brought the table's own edits, and main's later edit stays out"
    );
    assert_eq!(history.entry(8).unwrap().label, "Set to 3");
    let set = history.entry(3).unwrap();
    assert_eq!(set.documents.len(), 1, "described on its own branch");
}

#[test]
fn a_merge_that_brought_nothing_used_is_another_mark() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Part", "Other"]);
    let main = project.current_branch();
    let side = BranchId::new();
    switch_ending_the_session(&mut project, side);
    project.merge_branch(main, side);
    edit(&mut project, &reg, &[(data[1], Edit::Set(1))]);
    switch_ending_the_session(&mut project, main);
    project.merge_branch(side, main);
    let history = project.history(&reg).unwrap();
    assert_eq!(
        marks_via(&history, data[0]),
        [(1, Relation::Direct, None), (6, Relation::Other, None)]
    );
    assert_eq!(
        marks_via(&history, data[1]),
        [
            (1, Relation::Direct, None),
            (4, Relation::Direct, Some(6)),
            (6, Relation::Direct, None),
        ]
    );
}

#[test]
fn an_undo_and_redo_of_a_merge_count_like_the_merge() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Part", "Other"]);
    let main = project.current_branch();
    let side = BranchId::new();
    switch_ending_the_session(&mut project, side);
    project.merge_branch(main, side);
    edit(&mut project, &reg, &[(data[0], Edit::Set(1))]);
    switch_ending_the_session(&mut project, main);
    project.merge_branch(side, main);
    project.undo();
    project.redo();
    let history = project.history(&reg).unwrap();
    assert_eq!(labels(&history)[6..], ["Merge", "Undo merge", "Redo merge"]);
    assert_eq!(
        marks(&history, data[0]),
        [
            (1, Relation::Direct),
            (4, Relation::Direct),
            (6, Relation::Direct),
            (7, Relation::Direct),
            (8, Relation::Direct),
        ]
    );
    assert_eq!(
        marks(&history, data[1]),
        [
            (1, Relation::Direct),
            (6, Relation::Other),
            (7, Relation::Other),
            (8, Relation::Other),
        ]
    );
}

#[test]
/// Today `merge_remote` ends B's session, so B has nothing to undo after the union and the
/// side's Undo of its brought edit can't happen. Plan step 21 resumes a session across a
/// union; then B's Undo lands after main's merge and this test asserts again what it did
/// before: in `a.history`, "Set to 1" < the merge into main < "Undo set to 1" < "Set to 2",
/// and `marks_via(data[0])` is `[(1, Direct, None), (set, Direct, Some(merge)),
/// (merge, Direct, None), (undo, Direct, None), (later, Direct, None)]`, since the side's Undo
/// takes the merged edit out of main where it lands.
fn an_undo_on_another_branch_of_a_brought_edit_counts_where_it_lands() {
    let reg = registry();
    let (mut a, data) = documents(&reg, &["Part"]);
    let main = a.current_branch();
    let side = BranchId::new();
    let mut b = a.fork_replica(UserId::new());
    switch_ending_the_session(&mut b, side);
    b.merge_branch(main, side);
    edit(&mut b, &reg, &[(data[0], Edit::Set(1))]);
    a.merge_remote(&b, &reg).unwrap();
    a.merge_branch(side, main);
    b.merge_remote(&a, &reg).unwrap();
    assert!(!b.can_undo_in(data[0]), "the union ended B's session");
    b.undo_in(data[0]);
    a.merge_remote(&b, &reg).unwrap();
    edit(&mut a, &reg, &[(data[0], Edit::Set(2))]);
    let history = a.history(&reg).unwrap();
    let at = |label: &str| labels(&history).iter().position(|l| *l == label);
    assert_eq!(at("Undo set to 1"), None, "B's Undo did nothing");
    let (set, later) = (at("Set to 1").unwrap(), at("Set to 2").unwrap());
    let merge = history
        .entries()
        .iter()
        .position(|e| matches!(e.kind, EntryKind::Merge { into, .. } if into == main))
        .unwrap();
    assert!(set < merge && merge < later);
    assert_eq!(
        marks_via(&history, data[0]),
        [
            (1, Relation::Direct, None),
            (set, Relation::Direct, Some(merge)),
            (merge, Relation::Direct, None),
            (later, Relation::Direct, None),
        ],
        "the merged edit stays in main"
    );
}

#[test]
fn undoing_a_merge_takes_out_the_reads_it_brought() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Table", "Leg"]);
    let (table, leg) = (data[0], data[1]);
    let main = project.current_branch();
    let side = BranchId::new();
    switch_ending_the_session(&mut project, side);
    project.merge_branch(main, side);
    edit(&mut project, &reg, &[(table, Edit::Read(leg))]);
    switch_ending_the_session(&mut project, main);
    project.merge_branch(side, main);
    project.undo();
    edit(&mut project, &reg, &[(leg, Edit::Set(1))]);
    let history = project.history(&reg).unwrap();
    assert_eq!(labels(&history)[6..], ["Merge", "Undo merge", "Set to 1"]);
    assert_eq!(
        marks_via(&history, table),
        [
            (1, Relation::Direct, None),
            (4, Relation::Direct, Some(6)),
            (6, Relation::Direct, None),
            (7, Relation::Direct, None),
        ],
        "the leg is no longer read on main after the Undo of the merge"
    );
}

#[test]
fn an_undo_of_an_edit_without_references_keeps_who_reads_whom() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Table", "Leg"]);
    let (table, leg) = (data[0], data[1]);
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let plain = view
        .create_document::<PlainTestModule>(&mut cb, "/Note".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &reg).unwrap();
    edit(&mut project, &reg, &[(table, Edit::Read(leg))]);
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<PlainTestModule>(plain)
        .unwrap()
        .apply_persistent(1, &mut cb);
    project.apply_changes_in(cb, plain, &reg).unwrap();
    project.undo_in(plain);
    edit(&mut project, &reg, &[(leg, Edit::Set(1))]);
    let history = project.history(&reg).unwrap();
    assert_eq!(
        labels(&history)[4..],
        ["Set plain to 1", "Undo set plain to 1", "Set to 1"]
    );
    assert!(matches!(
        history.entry(5).unwrap().kind,
        EntryKind::Undo { target: Some(4) }
    ));
    assert_eq!(
        marks(&history, table),
        [
            (1, Relation::Direct),
            (3, Relation::Direct),
            (6, Relation::Component),
        ]
    );
}

#[test]
fn a_merge_brings_only_the_edits_in_effect_then() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Part"]);
    let main = project.current_branch();
    let side = BranchId::new();
    switch_ending_the_session(&mut project, side);
    project.merge_branch(main, side);
    edit(&mut project, &reg, &[(data[0], Edit::Set(1))]);
    edit(&mut project, &reg, &[(data[0], Edit::Set(2))]);
    project.undo_in(data[0]);
    switch_ending_the_session(&mut project, main);
    project.merge_branch(side, main);
    let history = project.history(&reg).unwrap();
    assert_eq!(labels(&history)[4..6], ["Set to 1", "Set to 2"]);
    assert!(matches!(
        history.entry(8).unwrap().kind,
        EntryKind::Merge { .. }
    ));
    let brought = history.brought(8);
    assert_eq!(brought, [4], "the undone edit stays on the side");
}

#[test]
fn an_edit_shows_through_the_merge_still_in_effect() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Part"]);
    let main = project.current_branch();
    let side = BranchId::new();
    switch_ending_the_session(&mut project, side);
    project.merge_branch(main, side);
    edit(&mut project, &reg, &[(data[0], Edit::Set(1))]);
    switch_ending_the_session(&mut project, main);
    project.merge_branch(side, main);
    project.undo();
    project.merge_branch(side, main);
    let history = project.history(&reg).unwrap();
    assert_eq!(labels(&history)[6..], ["Merge", "Undo merge", "Merge"]);
    assert_eq!(
        marks_via(&history, data[0]),
        [
            (1, Relation::Direct, None),
            (4, Relation::Direct, Some(8)),
            (6, Relation::Direct, None),
            (7, Relation::Direct, None),
            (8, Relation::Direct, None),
        ]
    );
}

#[test]
fn marks_on_another_branch_are_those_of_that_branch() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Part"]);
    let main = project.current_branch();
    let side = BranchId::new();
    switch_ending_the_session(&mut project, side);
    project.merge_branch(main, side);
    edit(&mut project, &reg, &[(data[0], Edit::Set(1))]);
    switch_ending_the_session(&mut project, main);
    project.merge_branch(side, main);
    edit(&mut project, &reg, &[(data[0], Edit::Set(2))]);
    switch_ending_the_session(&mut project, side);
    let on_side = project.history(&reg).unwrap();
    switch_ending_the_session(&mut project, main);
    let on_main = project.history(&reg).unwrap();
    assert_eq!(on_side.marks_on(data[0], main), on_main.marks(data[0]));
    assert_eq!(on_main.marks_on(data[0], side), on_side.marks(data[0]));
    assert_ne!(on_main.marks(data[0]), on_side.marks(data[0]));
}

#[test]
fn a_step_of_another_branch_counts_only_while_the_merge_that_brought_its_edit_does() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Part"]);
    let main = project.current_branch();
    let side = BranchId::new();
    project.switch_branch(side);
    project.merge_branch(main, side);
    edit(&mut project, &reg, &[(data[0], Edit::Set(1))]);
    project.switch_branch(main);
    project.merge_branch(side, main);
    let mut counted = Vec::new();
    let steps: [fn(&mut Project); 3] = [|_| {}, Project::undo, Project::redo];
    for step in steps {
        step(&mut project);
        project.switch_branch(side);
        project.undo_in(data[0]);
        project.redo_in(data[0]);
        project.switch_branch(main);
        let newest = project.log_len() - 1;
        let marks = project.history(&reg).unwrap().marks_on(data[0], main);
        counted.push(marks.iter().any(|mark| mark.position == newest));
    }
    assert_eq!(counted, [true, false, true], "merged, undone and restored");
}

#[test]
fn a_branch_lacks_what_its_writer_had_not_seen() {
    let reg = registry();
    let (mut project, _) = documents(&reg, &["Part"]);
    let main = project.current_branch();
    let mut peer = project.fork_replica(UserId::new());
    let add = |project: &mut Project, path: &str| {
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let made = view
            .create_document::<HistoryTestModule>(&mut cb, path.try_into().unwrap())
            .primary;
        project.apply_changes(cb, &reg).unwrap();
        made
    };
    let unseen = add(&mut project, "/Unseen");
    for path in ["/One", "/Two", "/Three"] {
        add(&mut peer, path);
    }
    let side = BranchId::new();
    peer.create_branch(side, "Side", &reg).unwrap();
    project.receive(peer.log(), &reg);
    let history = project.history(&reg).unwrap();
    let start = history
        .entries()
        .iter()
        .position(|entry| matches!(entry.kind, EntryKind::Merge { into, .. } if into == side));
    let start = start.unwrap();
    assert!(history.holds_on(start, unseen, main));
    assert!(!history.holds_on(start, unseen, side));
}

#[test]
fn what_project_wide_data_reads_counts_on_every_branch() {
    let mut reg = registry();
    reg.register_project_wide::<HistoryTestModule>();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let part = view
        .create_document::<PlainTestModule>(&mut cb, "/Part".try_into().unwrap())
        .primary;
    let list = view.create_data::<HistoryTestModule>(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let main = project.current_branch();
    let side = BranchId::new();
    project.switch_branch(side);
    project.merge_branch(main, side);
    edit(&mut project, &reg, &[(list, Edit::Read(part))]);
    project.switch_branch(main);
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<PlainTestModule>(part)
        .unwrap()
        .apply_persistent(7, &mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let marks = project.history(&reg).unwrap().marks_on(list, main);
    assert_eq!(
        marks.last().map(|mark| (mark.position, mark.relation)),
        Some((project.log_len() - 1, Relation::Component)),
        "the list reads the part since the change on the side"
    );
}

#[test]
fn a_merge_written_on_another_branch_is_not_counted_yet() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Part"]);
    let main = project.current_branch();
    let side = BranchId::new();
    switch_ending_the_session(&mut project, side);
    project.merge_branch(main, side);
    edit(&mut project, &reg, &[(data[0], Edit::Set(1))]);
    project.merge_branch(side, main);
    let history = project.history(&reg).unwrap();
    assert_eq!(labels(&history)[4..], ["Set to 1", "Merge"]);
    assert_eq!(
        marks_via(&history.clone(), data[0]).len(),
        3,
        "on the side: the creation through the first merge, that merge and the edit"
    );
    assert_eq!(
        history.marks_on(data[0], main),
        [Mark {
            position: 1,
            relation: Relation::Direct,
            via: None
        }],
        "the merge into main came from a side session, see `History::marks_on`"
    );
}

#[test]
fn user_state_and_sessions_are_not_marks() {
    let (mut project, reg, part) = edited(2);
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<HistoryTestModule>(part)
        .unwrap()
        .apply_persistent_user(Edit::Set(5), &mut cb);
    project.apply_user_state(cb, &reg).unwrap();
    let history = project.history(&reg).unwrap();
    assert!(matches!(
        history.entry(2).unwrap().kind,
        EntryKind::UserState { .. }
    ));
    assert_eq!(history.entry(2).unwrap().label, "Set to 5");
    assert_eq!(marks(&history, part), [(1, Relation::Direct)]);
}

#[test]
/// Today `merge_remote` ends B's session, so B has nothing to undo after the union. Plan step
/// 21 resumes a session across a union; then this test asserts again what it did before: in
/// `a.history`, "Undo merge" comes before "Undo set to 1", and no mark of `data[0]` sits on
/// "Undo set to 1", since main took the merge back before the side's Undo, which changes only
/// the side.
fn an_undo_on_another_branch_after_main_undid_the_merge_is_not_a_mark() {
    let reg = registry();
    let (mut a, data) = documents(&reg, &["Part"]);
    let main = a.current_branch();
    let side = BranchId::new();
    let mut b = a.fork_replica(UserId::new());
    switch_ending_the_session(&mut b, side);
    b.merge_branch(main, side);
    edit(&mut b, &reg, &[(data[0], Edit::Set(1))]);
    a.merge_remote(&b, &reg).unwrap();
    a.merge_branch(side, main);
    a.undo();
    b.merge_remote(&a, &reg).unwrap();
    assert!(!b.can_undo_in(data[0]), "the union ended B's session");
    b.undo_in(data[0]);
    a.merge_remote(&b, &reg).unwrap();
    let history = a.history(&reg).unwrap();
    let at = |label: &str| labels(&history).iter().position(|l| *l == label);
    assert_eq!(at("Undo set to 1"), None, "B's Undo did nothing");
    let undo_merge = at("Undo merge").unwrap();
    assert!(
        marks(&history, data[0])
            .iter()
            .all(|(p, _)| *p <= undo_merge),
        "nothing after main took the merge back marks the part"
    );
}

#[test]
/// Today `merge_remote` ends B's session, so B has nothing to redo after the union. Plan step
/// 21 resumes a session across a union; then this test asserts again what it did before:
/// `marks(data[0])` is `[(1, Direct), (merge, Other), (redo, Direct)]` with `redo` the
/// position of "Redo set to 1", since the side's Redo brings the edit to main at once.
fn a_redo_on_another_branch_of_an_edit_main_shows_is_a_mark() {
    let reg = registry();
    let (mut a, data) = documents(&reg, &["Part"]);
    let main = a.current_branch();
    let side = BranchId::new();
    let mut b = a.fork_replica(UserId::new());
    switch_ending_the_session(&mut b, side);
    b.merge_branch(main, side);
    edit(&mut b, &reg, &[(data[0], Edit::Set(1))]);
    b.undo_in(data[0]);
    a.merge_remote(&b, &reg).unwrap();
    a.merge_branch(side, main);
    b.merge_remote(&a, &reg).unwrap();
    assert!(!b.can_redo_in(data[0]), "the union ended B's session");
    b.redo_in(data[0]);
    a.merge_remote(&b, &reg).unwrap();
    let history = a.history(&reg).unwrap();
    let at = |label: &str| labels(&history).iter().position(|l| *l == label);
    assert_eq!(at("Redo set to 1"), None, "B's Redo did nothing");
    let merge = history
        .entries()
        .iter()
        .position(|e| matches!(e.kind, EntryKind::Merge { into, .. } if into == main))
        .unwrap();
    assert!(
        history.brought(merge).is_empty(),
        "the edit was undone then"
    );
    assert_eq!(
        marks(&history, data[0]),
        [(1, Relation::Direct), (merge, Relation::Other)],
        "the edit stays undone on the side and out of main"
    );
}

/// Runs a random sequence on documents that read each other, then compares every entry and mark of
/// the history with those of a replay of the whole log at each position.
fn check_random_history(seed: u64, version_1: bool) {
    let reg = registry();
    let mut random = Random(seed);
    let (mut project, mut data) = documents(&reg, &["A", "B", "C"]);
    project.write_as_version_1(version_1);
    project.reset_session();
    let mut branches = vec![project.current_branch()];
    for step in 0..70 {
        let pick = data[random.below(data.len())];
        let other = data[random.below(data.len())];
        let view = project.create_view(&reg).unwrap();
        let shown = view.open_data_by_id::<HistoryTestModule>(pick).is_some();
        let document = view.documents().find(|d| d.primary() == pick);
        match random.below(20) {
            0..5 if shown => {
                let change = match random.below(3) {
                    0 => Edit::Set(step),
                    1 => Edit::Read(other),
                    _ => Edit::Drop(other),
                };
                edit(&mut project, &reg, &[(pick, change)]);
            }
            5..8 => project.undo_in(pick),
            8 => project.redo_in(pick),
            9..12 => project.undo(),
            12 => project.redo(),
            13..16 => {
                let mut cb = ChangeBuilder::from(&view);
                match (document, random.below(3)) {
                    (Some(document), 0) => document.delete(&mut cb),
                    (Some(document), 1) => document.rename(&mut cb, &format!("Named{step}")),
                    _ => {
                        let path = format!("/New{step}").try_into().unwrap();
                        let new = view.create_document::<HistoryTestModule>(&mut cb, path);
                        data.push(new.primary);
                    }
                }
                project.apply_changes(cb, &reg).unwrap();
            }
            16 if branches.len() < 3 => {
                let branch = BranchId::new();
                project.merge_branch(project.current_branch(), branch);
                branches.push(branch);
                project.switch_branch(branch);
            }
            16 | 17 => project.switch_branch(branches[random.below(branches.len())]),
            18 => {
                let from = branches[random.below(branches.len())];
                project.merge_branch(from, project.current_branch());
            }
            _ => project.reset_session(),
        }
    }
    let (history, whole) = (
        project.history(&reg).unwrap(),
        project.history_by_whole_replays(&reg).unwrap(),
    );
    for (entry, expected) in history.entries().iter().zip(whole.entries()) {
        assert_eq!(entry, expected, "seed {seed}, version 1: {version_1}");
    }
    for &root in &data {
        assert_eq!(
            marks_via(&history, root),
            marks_via(&whole, root),
            "seed {seed}, version 1: {version_1}"
        );
    }
    let open = project.current_branch();
    let (parts, pauses) = in_parts(project.history_in_parts(&reg, pause));
    let parts = parts.unwrap();
    assert_eq!(parts.entries(), history.entries(), "seed {seed}");
    for &root in &data {
        assert_eq!(parts.line(root, open), history.line(root, open));
    }
    assert!(pauses > project.log_len(), "each entry is a part");
    let (items, _) = in_parts(project.review_items_in_parts(&reg, open, pause));
    assert_eq!(items.unwrap(), project.review_items(&reg, open).unwrap());
}

/// A pause that ends when polled again.
async fn pause() {
    let mut polled = false;
    std::future::poll_fn(|_| {
        if std::mem::replace(&mut polled, true) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
}

/// What `work` comes to and how often it paused.
fn in_parts<T>(work: impl Future<Output = T>) -> (T, usize) {
    let mut work = std::pin::pin!(work);
    let mut pauses = 0;
    loop {
        match work.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(done) => return (done, pauses),
            Poll::Pending => pauses += 1,
        }
    }
}

#[test]
fn a_random_history_equals_one_replayed_whole_at_each_position() {
    for seed in 0..60 {
        check_random_history(seed, seed % 2 == 0);
    }
}

#[test]
fn an_entry_is_named_without_a_replay_like_in_the_history() {
    let reg = registry();
    let (mut project, data) = documents(&reg, &["Leg", "Shelf"]);
    edit(&mut project, &reg, &[(data[0], Edit::Set(3))]);
    let view = project.create_view(&reg).unwrap();
    let leg = view.owner_of(data[0]).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_document(leg).unwrap().rename(&mut cb, "Foot");
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_document(leg).unwrap().delete(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let history = project.history(&reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let label = |entry| project::entry_label(entry, &project, &view, &reg);
    for entry in project.log() {
        let position = history.position_of(entry.key()).unwrap();
        assert_eq!(label(entry), history.entry(position).unwrap().label);
    }
    let deletion = project.log().last().unwrap();
    assert_eq!(label(deletion), "Delete Foot");
}

use module::{DataSection, Module};
use project::{
    BranchId, ChangeBuilder, DataId, DataReferences, EntryKind, History, ModuleRegistry, Project,
    UserId,
};
use serde::{Deserialize, Serialize};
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

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register_references::<HistoryTestModule>();
    reg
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
    b.merge_remote(&a, &reg).unwrap();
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
    project.switch_branch(BranchId::new());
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

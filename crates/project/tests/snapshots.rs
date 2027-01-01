//! Views opened through replay snapshots equal a replay from the start, and the snapshots a
//! project keeps stay few while views near the tip or the last view replay little.

#[path = "common/random.rs"]
mod random;

use module::{DataSection, Module};
use project::{
    BranchId, Change, ChangeBuilder, DataId, DataReferences, FieldWrite, FieldWrites, LogEntry,
    LogKey, LogPayload, ModuleRegistry, Project, ProjectView, ProjectViewError, SessionId, UserId,
    UserStateAt,
};
use random::Random;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Every number applied to it, in order, so the order and the set of applied entries both show.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Record(Vec<u32>);

/// Records applied to a [`Record`], and records alive, of every test of this file.
static APPLIED: AtomicUsize = AtomicUsize::new(0);
static ALIVE: AtomicUsize = AtomicUsize::new(0);
/// Held by the tests that read [`APPLIED`] or [`ALIVE`].
static COUNTING: Mutex<()> = Mutex::new(());

impl Default for Record {
    fn default() -> Self {
        ALIVE.fetch_add(1, Ordering::Relaxed);
        Self(Vec::new())
    }
}

impl Clone for Record {
    fn clone(&self) -> Self {
        ALIVE.fetch_add(1, Ordering::Relaxed);
        Self(self.0.clone())
    }
}

impl Drop for Record {
    fn drop(&mut self) {
        ALIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

impl DataSection for Record {
    type Args = u32;

    fn apply(&mut self, args: u32) {
        APPLIED.fetch_add(1, Ordering::Relaxed);
        self.0.push(args);
    }

    fn undo_history_name(args: &u32) -> String {
        format!("Record {args}")
    }
}

#[derive(Debug, Clone, Default)]
struct RecordModule;

impl Module for RecordModule {
    type PersistentData = Record;
    type PersistentUserData = Record;
    type SessionData = Record;
    type SharedData = Record;

    fn name() -> String {
        "Record".into()
    }

    fn uuid() -> uuid::Uuid {
        uuid::uuid!("f745da9f-1766-4460-b6b9-43be5142b466")
    }

    fn version() -> u32 {
        1
    }
}

impl DataReferences for RecordModule {
    fn references(_: &Record) -> Vec<DataId> {
        Vec::new()
    }
}

/// The last number of each remainder by three is a field two writers can disagree on.
impl FieldWrites for RecordModule {
    fn field_writes(args: &u32) -> Vec<FieldWrite> {
        vec![FieldWrite {
            target: (args % 3).into(),
            value: (*args).into(),
        }]
    }

    fn write_field(_: &Record, _target: &Value, value: &Value) -> Option<u32> {
        u32::try_from(value.as_u64()?).ok()
    }

    fn field_value(data: &Record, target: &Value, _: &Value) -> Option<Value> {
        let target = target.as_u64()?;
        let last = data.0.iter().rfind(|n| u64::from(**n % 3) == target)?;
        Some((*last).into())
    }
}

/// A second module, for the registry test.
#[derive(Debug, Clone, Default)]
struct OtherModule;

impl Module for OtherModule {
    type PersistentData = Record;
    type PersistentUserData = Record;
    type SessionData = Record;
    type SharedData = Record;

    fn name() -> String {
        "Other".into()
    }

    fn uuid() -> uuid::Uuid {
        uuid::uuid!("3d1f0a6c-4b8e-4f6a-9c52-8e7d2b1a0f93")
    }

    fn version() -> u32 {
        1
    }
}

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register_field_writes::<RecordModule>();
    reg
}

/// What `view` shows with what the log could not apply and the purposes of its data.
fn shown(view: &ProjectView) -> (Value, String, BTreeMap<DataId, String>) {
    let purposes = view
        .data_ids()
        .filter_map(|id| Some((id, view.purpose_of(id)?.to_owned())))
        .collect();
    let json = serde_json::to_value(view).expect("a view serializes");
    (json, format!("{:?}", view.reports()), purposes)
}

/// The changes the next Undo of `session` in `scope` would reach in `log`, or the next Redo for
/// `redo`, `None` for none.
fn next_step(
    log: &[LogEntry],
    session: SessionId,
    scope: DataId,
    redo: bool,
) -> Option<&LogPayload> {
    let mut own: Vec<&LogEntry> = log
        .iter()
        .filter(|entry| entry.key().session == session && entry.scope() == Some(scope))
        .collect();
    own.sort_by_key(|entry| entry.key());
    let (mut done, mut undone) = (Vec::new(), Vec::new());
    for entry in own {
        match entry.payload() {
            LogPayload::Changes(_) | LogPayload::MergeBranch { .. } => {
                done.push(entry.payload());
                undone.clear();
            }
            LogPayload::Undo => undone.extend(done.pop()),
            LogPayload::Redo => done.extend(undone.pop()),
            _ => {}
        }
    }
    if redo { undone } else { done }.pop()
}

/// Checks what an Undo and a Redo of each of `data` would reach.
fn check_next_steps(project: &mut Project, data: &[DataId], at: &str) {
    let session = project.start_session().expect("the project takes changes");
    for &scope in data {
        for redo in [false, true] {
            let next = next_step(project.log(), session, scope, redo);
            let can = if redo {
                project.can_redo_in(scope)
            } else {
                project.can_undo_in(scope)
            };
            assert_eq!(can, next.is_some(), "{at}: a step is there, redo {redo}");
            let changes: &[Change] = match next {
                Some(LogPayload::Changes(changes)) => changes,
                _ => &[],
            };
            assert_eq!(
                format!("{:?}", project.history_changes_in(scope, redo)),
                format!("{changes:?}"),
                "{at}: the changes of the next step, redo {redo}"
            );
        }
    }
}

/// Records `number` in `data` of `project`, in the undo history of `data` when `scoped`, or as
/// user state when `user`. Does nothing when the current view of `project` lacks `data`.
fn record(
    project: &mut Project,
    reg: &ModuleRegistry,
    data: DataId,
    number: u32,
    scoped: bool,
    user: bool,
) {
    let view = project.create_view(reg).expect("the module is registered");
    let Some(data_view) = view.open_data_by_id::<RecordModule>(data) else {
        return;
    };
    let mut cb = ChangeBuilder::from(&view);
    if user {
        data_view.apply_persistent_user(number, &mut cb);
        project.apply_user_state(cb, reg).expect("only user state");
    } else {
        data_view.apply_persistent(number, &mut cb);
        if scoped {
            project.apply_changes_in(cb, data, reg)
        } else {
            project.apply_changes(cb, reg)
        }
        .expect("the change applies");
    }
}

fn new_document(project: &mut Project, reg: &ModuleRegistry, name: usize) -> DataId {
    let view = project.create_view(reg).expect("the module is registered");
    let mut cb = ChangeBuilder::from(&view);
    let planned = view.create_document::<RecordModule>(
        &mut cb,
        format!("/d{name}").try_into().expect("a valid path"),
    );
    let data = planned.primary;
    project.apply_changes(cb, reg).expect("the change applies");
    data
}

/// Undoes or redoes the last change of `project`, of its own history or of `data`'s.
fn step_history(project: &mut Project, data: DataId, undo: bool, scoped: bool) {
    match (undo, scoped) {
        (true, false) => project.undo(),
        (false, false) => project.redo(),
        (true, true) => project.undo_in(data),
        (false, true) => project.redo_in(data),
    }
}

/// Checks that forks of `project` going on from its kept replays show `users` what forks that start
/// over do, on each of `branches`, before and after they wrote to `data`, and that `project` then
/// shows what it did and still goes on from its own.
fn check_forks(project: &Project, users: &[UserId], branches: &[BranchId], data: DataId, at: &str) {
    let reg = registry();
    let all = |project: &Project| -> Vec<_> {
        let view = |branch: &BranchId| project.create_view_at(&reg, *branch, u64::MAX);
        let views = branches.iter().map(view);
        views.map(|v| shown(&v.expect("registered"))).collect()
    };
    let before = all(project);
    let whole = project.whole_replays();
    let entries = project.log_len();
    for &user in users {
        let mut fork = project.fork_going_on(user);
        assert_eq!(all(&fork), all(&project.fork_replica(user)), "{at}: a fork");
        let wrote = |entry: &LogEntry| matches!(entry.payload(), LogPayload::NewSession { user: writer, .. } if *writer == user);
        if user == project.user() || !project.log().iter().any(wrote) {
            assert_eq!(fork.whole_replays(), 0, "{at}: the fork goes on");
        }

        record(&mut fork, &reg, data, 1_000_000, true, false);
        record(&mut fork, &reg, data, 1_000_001, false, true);
        new_document(&mut fork, &reg, 1_000_000);
        record(&mut fork, &reg, data, 1_000_002, true, false);
        fork.undo_in(data);
        fork.merge_branch(fork.current_branch(), branches[0]);
        let over = fork.fork_replica(user);
        assert_eq!(all(&fork), all(&over), "{at}: a fork that wrote");
    }
    assert_eq!(all(project), before, "{at}: the project its forks wrote in");
    assert_eq!(project.whole_replays(), whole, "{at}: it goes on");
    assert_eq!(project.log_len(), entries);
}

/// The Undo and Redo steps of the random sequences that changed the log of format version 1 and
/// of version 2, and those of them the view after went on from.
#[derive(Default)]
struct Steps {
    all: [usize; 2],
    followed: [usize; 2],
}

/// Runs the random sequence `seed`, checking views of the project through its snapshots against
/// replays from the start after every step. Every third sequence writes entries of format version
/// 1, every second of these only in its first half.
#[allow(
    clippy::too_many_lines,
    reason = "one arm per kind of step of the sequence"
)]
fn run(seed: u64, steps: usize, counts: &mut Steps) {
    let _counting = COUNTING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let reg = registry();
    let mut random = Random(seed);
    let mut project = Project::new();
    let mut old = seed.is_multiple_of(3);
    project.write_as_version_1(old);
    let main = BranchId::main();
    let mut branches = vec![main];
    let mut data: Vec<DataId> = Vec::new();
    for name in 0..3 {
        data.push(new_document(&mut project, &reg, name));
    }
    let mut peer: Option<Project> = None;
    // Who wrote as the peer last, whose entries the project may hold by now.
    let mut last_peer = None;
    let mut number = 0;
    // The views opened so far, for the report of a mismatch.
    let mut opened = String::new();

    for step in 0..steps {
        number += 1;
        if step == steps / 2 && seed % 6 == 3 {
            old = false;
            project.write_as_version_1(false);
            peer = None;
        }
        let pick = data[random.below(data.len())];
        let what = random.below(100);
        let entries = project.log_len();
        let done = match what {
            0..4 if !old => {
                let source = project
                    .create_view(&reg)
                    .expect("the module is registered")
                    .documents()
                    .find(|document| document.data().contains(&pick))
                    .map(|document| document.id);
                if let Some(source) = source {
                    let path = format!("/copy{step}").try_into().expect("a valid path");
                    let copy = project
                        .duplicate_document(source, path, &reg)
                        .expect("the document exists");
                    let view = project.create_view(&reg).expect("registered");
                    data.push(view.open_document(copy).expect("just made").primary());
                }
                "copy"
            }
            4..8 if !old => {
                let branch = project.current_branch();
                let items = project.review_items(&reg, branch).expect("registered");
                if !items.is_empty() {
                    let item = &items[random.below(items.len())];
                    let (_, value) = &item.alternatives[random.below(item.alternatives.len())];
                    project.choose(&reg, item, value).expect("still open");
                }
                "choice"
            }
            0..30 => {
                let scoped = random.below(2) == 0;
                record(&mut project, &reg, pick, number, scoped, false);
                "edit"
            }
            30..38 => {
                record(&mut project, &reg, pick, number, false, true);
                "user state"
            }
            38..58 => {
                let undo = random.below(3) > 0;
                step_history(&mut project, pick, undo, random.below(2) == 0);
                if undo {
                    "undo"
                } else {
                    "redo"
                }
            }
            58..62 => {
                data.push(new_document(&mut project, &reg, data.len()));
                "new document"
            }
            62..70 => {
                let current = project.current_branch();
                if branches.len() < 4 && !old && random.below(2) == 0 {
                    // Adds to the branch list, which is project wide.
                    let branch = BranchId::new();
                    branches.push(branch);
                    let name = format!("b{step}");
                    project
                        .create_branch(branch, &name, &reg)
                        .expect("the project takes changes");
                } else if branches.len() < 3 && random.below(2) == 0 {
                    let branch = BranchId::new();
                    branches.push(branch);
                    project.merge_branch(current, branch);
                    project.switch_branch(branch);
                } else {
                    project.switch_branch(branches[random.below(branches.len())]);
                }
                "switch branch"
            }
            70..78 => {
                let from = branches[random.below(branches.len())];
                project.merge_branch(from, project.current_branch());
                "merge branch"
            }
            78..92 => {
                let peer = peer.get_or_insert_with(|| {
                    let mut peer = project.fork_replica(UserId::new());
                    peer.write_as_version_1(old);
                    last_peer = Some(peer.user());
                    peer
                });
                for _ in 0..=random.below(3) {
                    number += 1;
                    let pick = data[random.below(data.len())];
                    match random.below(4) {
                        0 => step_history(peer, pick, true, false),
                        1 => record(peer, &reg, pick, number, false, true),
                        _ => record(peer, &reg, pick, number, random.below(2) == 0, false),
                    }
                }
                "peer edit"
            }
            _ => {
                if let Some(peer) = peer.take() {
                    project.merge_remote(&peer, &reg).expect("one project");
                }
                "merge remote"
            }
        };

        let at = format!("seed {seed}, step {step} ({done})");
        let whole = project.whole_replays();
        let view = project.create_view(&reg).expect("registered");
        if matches!(done, "undo" | "redo") && project.log_len() > entries {
            let version = usize::from(!old);
            counts.all[version] += 1;
            counts.followed[version] += usize::from(project.whole_replays() == whole);
        }
        let from_start = project
            .fork_replica(UserId::local())
            .create_view(&reg)
            .expect("registered");
        assert_eq!(
            shown(&view),
            shown(&from_start),
            "{at}: the view at the tip"
        );
        check_next_steps(&mut project, &data, &at);

        let tip = u64::try_from(project.log_len()).expect("a log of fewer than 2^64 entries");
        for _ in 0..3 {
            let branch = branches[random.below(branches.len())];
            let as_of = if random.below(4) == 0 {
                u64::MAX
            } else {
                random.next() % (tip + 2)
            };
            let index = branches
                .iter()
                .position(|b| *b == branch)
                .expect("a known branch");
            opened.push_str(&format!(
                "step {step} ({done}), log of {tip} entries: branch {index} at {as_of}\n"
            ));
            let through_snapshots = project
                .create_view_at(&reg, branch, as_of)
                .expect("the module is registered");
            let from_start = project
                .fork_replica(UserId::local())
                .create_view_at(&reg, branch, as_of)
                .expect("the module is registered");
            if shown(&through_snapshots) != shown(&from_start) {
                let report = report(seed, &project, peer.as_ref(), &branches, &opened, &reg);
                panic!(
                    "seed {seed}, step {step} ({done}): the view of branch {index} at {as_of} \
                     differs from a replay from the start, the log and the views opened are in {}",
                    report.display()
                );
            }
        }
        if step % 24 == 23 {
            let users = [project.user(), UserId::local(), UserId::new()];
            let users: Vec<_> = users.into_iter().chain(last_peer).collect();
            check_forks(&project, &users, &branches, pick, &at);
            if let Some(peer) = &peer {
                check_forks(peer, &users, &branches, pick, &format!("{at}, the peer"));
            }
        }
        // The next step finds a kept replay to go on from.
        project.create_view(&reg).expect("registered");
    }
}

/// Writes the logs of `project` and `peer`, the branches and the views `opened` of the sequence
/// `seed` to a new folder and returns it. Session ids are random, so entries of two sessions at
/// one clock can apply in another order when the sequence runs again.
fn report(
    seed: u64,
    project: &Project,
    peer: Option<&Project>,
    branches: &[BranchId],
    opened: &str,
    reg: &ModuleRegistry,
) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!(
        "project-snapshots-seed-{seed}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&folder).expect("the temporary folder is writable");
    let bytes = project.to_bytes(reg).expect("only registered modules");
    std::fs::write(folder.join("project.cadara"), bytes).expect("writable");
    if let Some(peer) = peer {
        let bytes = peer.to_bytes(reg).expect("only registered modules");
        std::fs::write(folder.join("peer.cadara"), bytes).expect("writable");
    }
    let branches: String = branches
        .iter()
        .enumerate()
        .map(|(index, branch)| format!("branch {index}: {branch:?}\n"))
        .collect();
    std::fs::write(folder.join("views.txt"), format!("{branches}\n{opened}")).expect("writable");
    folder
}

/// Runs the sequences `seeds`, most of whose Undo and Redo steps go on from the view before.
fn check_sequences(seeds: std::ops::Range<u64>) {
    let mut counts = Steps::default();
    for seed in seeds {
        run(seed, 120, &mut counts);
    }
    // Those with nothing to reach write nothing and count in neither.
    let (all, followed) = (counts.all, counts.followed);
    assert!(
        all.iter().all(|all| *all > 50)
            && (0..2).all(|version| followed[version] > all[version] * 2 / 3),
        "{followed:?} of {all:?} steps of versions 1 and 2 went on from the view before"
    );
}

// In parts, which run at the same time.
#[test]
fn views_through_snapshots_equal_replays_from_the_start_1() {
    check_sequences(0..40);
}

#[test]
fn views_through_snapshots_equal_replays_from_the_start_2() {
    check_sequences(40..80);
}

#[test]
fn views_through_snapshots_equal_replays_from_the_start_3() {
    check_sequences(80..120);
}

/// A project of one document whose data recorded `edits` numbers.
fn long_history(reg: &ModuleRegistry, edits: u32) -> (Project, DataId) {
    let mut project = Project::new();
    let data = new_document(&mut project, reg, 0);
    for number in 0..edits {
        record(&mut project, reg, data, number, false, false);
    }
    (project, data)
}

/// The records `open` applies.
fn applied_by(open: impl FnOnce()) -> usize {
    let before = APPLIED.load(Ordering::Relaxed);
    open();
    APPLIED.load(Ordering::Relaxed) - before
}

#[test]
fn snapshots_stay_few_on_a_long_history() {
    let _counting = COUNTING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let alive = ALIVE.load(Ordering::Relaxed);
    let reg = registry();
    let (project, _) = long_history(&reg, 3000);
    for as_of in (0..3000).step_by(7) {
        drop(project.create_view_at(&reg, BranchId::main(), as_of));
    }
    drop(project.create_view(&reg));
    // Every snapshot and the replay of the tip hold their own version of the one data, of four
    // records.
    let snapshots = (ALIVE.load(Ordering::Relaxed) - alive) / 4 - 1;
    assert!(
        snapshots <= 32,
        "the project keeps {snapshots} snapshots of a history of 3000 edits"
    );
}

#[test]
fn views_near_the_tip_or_the_last_view_replay_few_entries() {
    let _counting = COUNTING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let reg = registry();
    let (mut project, _) = long_history(&reg, 2000);
    let main = BranchId::main();
    let view = |project: &Project, as_of| {
        drop(
            project
                .create_view_at(&reg, main, as_of)
                .expect("registered"),
        );
    };

    let first = applied_by(|| view(&project, 1000));
    assert!(
        first <= 1000 / 2 + 16,
        "the view at 1000 applied {first} records"
    );
    for as_of in [1001, 990, 1012] {
        let applied = applied_by(|| view(&project, as_of));
        assert!(
            applied <= 2 * 16,
            "the view at {as_of} near the last one applied {applied} records"
        );
    }
    view(&project, u64::MAX);
    project.undo();
    let undo = applied_by(|| view(&project, u64::MAX));
    assert!(undo <= 32, "an Undo at the tip applied {undo} records");
}

#[test]
fn opening_a_project_with_many_copies_replays_each_edit_once() {
    let _counting = COUNTING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let reg = registry();
    let (mut project, data) = long_history(&reg, 0);
    let view = project.create_view(&reg).expect("registered");
    let source = view.documents().next().expect("the document").id;
    let mut latest = 0;
    for copy in 0..40u32 {
        for edit in 0..10 {
            record(&mut project, &reg, data, copy * 10 + edit, false, false);
        }
        let path = format!("/Copy {copy}");
        project
            .duplicate_document(source, path.as_str().try_into().expect("a path"), &reg)
            .expect("the document copies");
        latest = applied_by(|| drop(project.create_view(&reg).expect("registered")));
    }
    assert!(
        latest <= 32,
        "the view after a copy applied {latest} records"
    );

    let saved = project.to_bytes(&reg).expect("the project saves");
    let opened = Project::from_bytes(&saved, &reg).expect("the project opens");
    let applied = applied_by(|| drop(opened.create_view(&reg).expect("registered")));
    assert!(
        applied <= 400,
        "opening 400 edits with 40 copies applied {applied} records"
    );
}

#[test]
fn stepping_read_only_copies_replays_few_entries() {
    let _counting = COUNTING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let reg = registry();
    let (project, _) = long_history(&reg, 2000);
    let keys: Vec<LogKey> = project
        .history(&reg)
        .expect("registered")
        .entries()
        .iter()
        .map(|entry| entry.key)
        .collect();
    let copy = |position: usize| {
        let copy = project
            .read_only_at(&reg, Some(keys[position]), UserStateAt::Point)
            .expect("registered");
        drop(copy.create_view(&reg).expect("registered"));
    };
    drop(project.create_view(&reg));
    for position in (1980..keys.len()).rev().chain((1000..1020).rev()) {
        copy(position);
        let previous = applied_by(|| copy(position - 1));
        assert!(
            previous <= 2 * 16,
            "the copy before {position} applied {previous} records"
        );
    }
}

#[test]
fn many_branches_replay_few_entries() {
    let _counting = COUNTING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut reg = ModuleRegistry::new();
    reg.register_references::<RecordModule>();
    let (mut project, data) = long_history(&reg, 1000);
    let main = BranchId::main();
    let mut branches = Vec::new();
    for number in 0..20 {
        project.switch_branch(main);
        let past = project.log()[40 * (number + 1)].key();
        let taken = if number % 2 == 0 {
            project.heads()
        } else {
            project.heads_at(past)
        };
        let branch = BranchId::new();
        let name = format!("Branch {number}");
        project
            .create_branch_at(branch, &name, main, taken, &reg)
            .expect("a new branch");
        record(&mut project, &reg, data, 2000, true, false);
        branches.push((branch, project.log().last().expect("an edit").key()));
    }

    let entries = project.log().len();
    let history = applied_by(|| drop(project.history(&reg).expect("registered")));
    assert!(
        history <= 2 * entries,
        "the history of {entries} entries on 20 branches applied {history} records"
    );
    for (branch, newest) in branches {
        let copy = project
            .read_only_on(&reg, branch, Some(newest), UserStateAt::Present)
            .expect("registered");
        let view = applied_by(|| drop(copy.create_view(&reg).expect("registered")));
        assert!(view <= 16, "the view of a copy applied {view} records");
    }
}

#[test]
fn views_with_a_registry_lacking_a_module_fail_like_a_replay_from_the_start() {
    let _counting = COUNTING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut both = registry();
    both.register::<OtherModule>();
    let (mut project, data) = long_history(&both, 100);
    let view = project
        .create_view(&both)
        .expect("both modules are registered");
    let mut cb = ChangeBuilder::from(&view);
    let _other =
        view.create_document::<OtherModule>(&mut cb, "/other".try_into().expect("a valid path"));
    project
        .apply_changes(cb, &both)
        .expect("the change applies");
    for number in 0..100 {
        record(&mut project, &both, data, number, false, false);
    }
    let tip = u64::try_from(project.log_len()).expect("a short log");
    for as_of in 0..tip {
        project
            .create_view_at(&both, BranchId::main(), as_of)
            .expect("both modules are registered");
    }

    // The second document needs the other module from here on.
    let as_of = tip - 30;
    let only_record = registry();
    let from_start =
        project
            .fork_replica(UserId::local())
            .create_view_at(&only_record, BranchId::main(), as_of);
    assert!(matches!(
        from_start,
        Err(ProjectViewError::UnknownModule(_))
    ));
    let through_snapshots = project.create_view_at(&only_record, BranchId::main(), as_of);
    assert!(
        matches!(through_snapshots, Err(ProjectViewError::UnknownModule(_))),
        "the view at {as_of} without the other module returned {:?}",
        through_snapshots.map(|_| "a view")
    );
}

/// Only a faulty writer starts a session twice. The start with the lower key tells who wrote, so
/// one arriving late moves the user state of the session to another user, also in what the project
/// kept of its views and hands to its forks.
#[test]
fn a_late_start_moves_the_user_state_of_its_session_in_kept_views_and_forks() {
    let _counting = COUNTING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let reg = registry();
    let main = BranchId::main();
    let users = [UserId::local(), UserId::new(), UserId::new()];
    let pairs = [(0, 1), (1, 0), (1, 2)];
    for ((first, late), viewer) in pairs.into_iter().flat_map(|p| users.map(|u| (p, u))) {
        let (mut project, data) = long_history(&reg, 3);
        project.set_user(viewer, None);
        let session = SessionId::new();
        let entry = |lamport, seen, payload| {
            LogEntry::new(LogKey { lamport, session }, 0, None, Some(seen), payload)
        };
        let next = |project: &Project| {
            let clocks = project.log().iter().map(|entry| entry.key().lamport);
            clocks.max().expect("entries") + 1
        };
        let start = |user: usize| LogPayload::NewSession {
            user: users[user],
            branch: main,
            root: None,
            name: None,
        };
        let lower = entry(next(&project), project.heads(), start(late));

        let mut other = project.fork_replica(UserId::new());
        record(&mut other, &reg, data, 10, false, false);
        project.merge_remote(&other, &reg).expect("one project");
        let higher = entry(next(&project), project.heads(), start(first));
        let mut writer = project.fork_replica(users[first]);
        record(&mut writer, &reg, data, 11, false, true);
        let payload = writer.log().last().expect("user state").payload().clone();
        let state = entry(higher.key().lamport + 1, vec![higher.key()], payload);
        let at = state.key().lamport;
        assert_eq!(project.receive(&[higher, state], &reg).exposed, 2);
        // Keeps a snapshot at the user state.
        drop(project.create_view_at(&reg, main, at).expect("registered"));
        drop(project.create_view(&reg).expect("registered"));

        assert_eq!(project.receive(&[lower], &reg).exposed, 1);
        let view = |project: &Project| shown(&project.create_view(&reg).expect("registered"));
        let over = |user| view(&project.fork_replica(user));
        let case = format!("from user {first} to {late}");
        assert_eq!(view(&project), over(viewer), "{case}: the project");
        for user in users {
            let fork = project.fork_going_on(user);
            assert_eq!(view(&fork), over(user), "{case}: a fork");
        }
    }
}

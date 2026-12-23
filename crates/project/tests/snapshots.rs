//! Views opened through replay snapshots equal a replay from the start, and the snapshots a
//! project keeps stay few while views near the tip or the last view replay little.

use module::{DataSection, Module};
use project::{
    BranchId, ChangeBuilder, DataId, DataReferences, LogKey, ModuleRegistry, Project, ProjectView,
    ProjectViewError, UserId, UserStateAt,
};
use serde::{Deserialize, Serialize};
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
    reg.register::<RecordModule>();
    reg
}

/// The generator of the random sequences, `SplitMix64`.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n).expect("a small n")).expect("below n")
    }
}

fn json(view: &ProjectView) -> serde_json::Value {
    serde_json::to_value(view).expect("a view serializes")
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

/// Runs the random sequence `seed`, checking views of the project through its snapshots against
/// replays from the start after every step.
#[allow(
    clippy::too_many_lines,
    reason = "one arm per kind of step of the sequence"
)]
fn run(seed: u64, steps: usize) {
    let _counting = COUNTING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let reg = registry();
    let mut random = Random(seed);
    let mut project = Project::new();
    let main = BranchId::main();
    let mut branches = vec![main];
    let mut data: Vec<DataId> = Vec::new();
    for name in 0..3 {
        data.push(new_document(&mut project, &reg, name));
    }
    let mut peer: Option<Project> = None;
    let mut number = 0;
    // The views opened so far, for the report of a mismatch.
    let mut opened = String::new();

    for step in 0..steps {
        number += 1;
        let pick = data[random.below(data.len())];
        let what = random.below(100);
        let done = match what {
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
                if branches.len() < 3 && random.below(2) == 0 {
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
                let peer = peer.get_or_insert_with(|| project.fork_replica(UserId::new()));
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
            if json(&through_snapshots) != json(&from_start) {
                let report = report(seed, &project, peer.as_ref(), &branches, &opened, &reg);
                panic!(
                    "seed {seed}, step {step} ({done}): the view of branch {index} at {as_of} \
                     differs from a replay from the start, the log and the views opened are in {}",
                    report.display()
                );
            }
        }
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

#[test]
fn views_through_snapshots_equal_replays_from_the_start() {
    for seed in 0..150 {
        run(seed, 120);
    }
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

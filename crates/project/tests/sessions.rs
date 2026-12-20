//! No path of the API writes a session whose entries skip a clock: every
//! session starts with its `NewSession` and goes on at consecutive clocks.

mod common;

use common::*;
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, UserId};
use std::collections::BTreeMap;

fn setup() -> (Project, DataId, ModuleRegistry) {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let data = view
        .create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &reg).unwrap();
    (project, data, reg)
}

fn edit(project: &mut Project, reg: &ModuleRegistry, data: DataId, value: i32) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent(value, &mut cb);
    project.apply_changes_in(cb, data, reg).unwrap();
}

/// The clocks of each session of the saved log, in order, with whether its lowest entry starts it.
fn sessions(project: &Project, reg: &ModuleRegistry) -> BTreeMap<String, (bool, Vec<u64>)> {
    let json = project::format::decode(&project.to_bytes(reg).unwrap()).unwrap();
    let body: serde_json::Value = serde_json::from_slice(&json).unwrap();
    let mut entries: Vec<(u64, String, bool)> = body["log"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["lamport"].as_u64().unwrap(),
                e["session"].to_string(),
                e["payload"].get("NewSession").is_some(),
            )
        })
        .collect();
    entries.sort();
    let mut sessions: BTreeMap<String, (bool, Vec<u64>)> = BTreeMap::new();
    for (lamport, session, starts) in entries {
        let (first, clocks) = sessions
            .entry(session)
            .or_insert_with(|| (starts, Vec::new()));
        if clocks.is_empty() {
            *first = starts;
        }
        clocks.push(lamport);
    }
    sessions
}

fn assert_no_gaps(project: &Project, reg: &ModuleRegistry, context: &str) {
    for (session, (starts, clocks)) in sessions(project, reg) {
        assert!(
            starts,
            "{context}: session {session} does not start with its NewSession"
        );
        let consecutive = clocks.windows(2).all(|w| w[1] == w[0] + 1);
        assert!(
            consecutive,
            "{context}: session {session} skips a clock: {clocks:?}"
        );
    }
}

#[test]
fn an_edit_after_merging_a_replica_starts_a_new_session() {
    let (mut a, data, reg) = setup();
    edit(&mut a, &reg, data, 1);
    let mut b = a.fork_replica(UserId::new());
    edit(&mut b, &reg, data, 2);
    edit(&mut b, &reg, data, 3);
    let before = a.current_session();

    a.merge_remote(&b, &reg).unwrap();
    edit(&mut a, &reg, data, 4);

    assert_ne!(a.current_session(), before);
    assert_no_gaps(&a, &reg, "after the merge");
}

/// A small deterministic generator, so a failing seed replays.
struct Steps(u64);

impl Steps {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }
}

#[test]
fn no_sequence_of_edits_undos_merges_and_reloads_writes_a_session_with_a_gap() {
    for seed in 0..200 {
        let (first, data, reg) = setup();
        let mut replicas = [
            first.fork_replica(UserId::local()),
            first.fork_replica(UserId::new()),
            first.fork_replica(UserId::new()),
        ];
        let mut steps = Steps(seed);
        for value in 0..40 {
            let at = usize::try_from(steps.next(3)).unwrap();
            match steps.next(6) {
                0 | 1 => edit(&mut replicas[at], &reg, data, value),
                2 => replicas[at].undo_in(data),
                3 => replicas[at].redo_in(data),
                4 => {
                    let from = (at + 1 + usize::try_from(steps.next(2)).unwrap()) % 3;
                    let other = replicas[from].fork_replica(UserId::local());
                    replicas[at].merge_remote(&other, &reg).unwrap();
                }
                _ => replicas[at] = reload(&replicas[at], &reg),
            }
            assert_no_gaps(&replicas[at], &reg, &format!("seed {seed}, step {value}"));
        }
    }
}

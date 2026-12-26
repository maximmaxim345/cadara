//! What a peer tells of entries that wait aside for their replay, or because it crashed.

use module::{DataSection, Module};
use project::{ChangeBuilder, Follower, LogEntry, LogKey, ModuleRegistry, Project, UserId};
use serde::{Deserialize, Serialize};
use sync::{Cause, Stuck};

/// The last number applied. 666 panics.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Fragile(u32);

impl DataSection for Fragile {
    type Args = u32;

    fn apply(&mut self, args: u32) {
        assert_ne!(args, 666, "no replay gets past this");
        self.0 = args;
    }

    fn undo_history_name(_: &u32) -> String {
        "Number".into()
    }
}

#[derive(Debug, Clone, Default)]
struct FragileModule;

impl Module for FragileModule {
    type PersistentData = Fragile;
    type PersistentUserData = Fragile;
    type SessionData = Fragile;
    type SharedData = Fragile;

    fn name() -> String {
        "Fragile".into()
    }

    fn uuid() -> uuid::Uuid {
        uuid::uuid!("3f0b6f0a-1f0b-4e39-9d5a-6a3f7c1c5a52")
    }

    fn version() -> u32 {
        1
    }
}

/// A project that defers its arrivals and what another person wrote in it: `numbers`, in turn.
fn written(numbers: &[u32]) -> (ModuleRegistry, Project, Vec<LogEntry>) {
    let mut reg = ModuleRegistry::new();
    reg.register::<FragileModule>();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = view.create_data::<FragileModule>(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let mut peer = project.fork_replica(UserId::new());
    let view = peer.create_view(&reg).unwrap();
    for number in numbers {
        let mut cb = ChangeBuilder::from(&view);
        let open = view.open_data_by_id::<FragileModule>(data).unwrap();
        open.apply_persistent(*number, &mut cb);
        peer.apply_changes(cb, &reg).unwrap();
    }
    let sent = peer.missing_in(&project);
    project.defer_arrivals(true);
    (reg, project, sent)
}

fn stuck(project: &Project) -> Vec<(LogKey, Cause)> {
    let stuck = sync::stuck(project).into_iter();
    stuck.map(|Stuck { key, cause }| (key, cause)).collect()
}

#[test]
fn entries_that_only_wait_for_their_replay_are_not_stuck() {
    let (reg, mut project, sent) = written(&[1, 2, 3]);
    project.receive(&sent, &reg);
    assert_eq!(project.waiting().count(), sent.len());
    assert_eq!(stuck(&project), []);

    let (reg, mut project, sent) = written(&[1, 2, 3]);
    let lost = sent[1].key();
    project.receive(&sent[2..], &reg);
    let missing = |entry: &LogEntry| (entry.key(), Cause::Missing(lost));
    let expected: Vec<_> = sent[2..].iter().map(missing).collect();
    assert_eq!(stuck(&project), expected, "those lack what they build on");
}

#[test]
fn an_entry_the_replay_crashed_on_is_named_as_the_cause() {
    let (reg, mut project, sent) = written(&[1, 666, 3]);
    project.receive(&sent, &reg);
    let mut follower = Follower::new(&project);
    let news = follower.news(&project);
    let caught_up = follower.catch_up(&news, &reg).unwrap();
    project.take_caught_up(caught_up, &reg).unwrap();
    let [.., crashed, after] = &sent[..] else {
        panic!("the peer wrote entries");
    };
    let cause = Cause::Unreadable(crashed.key());
    let expected = [(crashed.key(), cause), (after.key(), cause)];
    assert_eq!(stuck(&project), expected);
}

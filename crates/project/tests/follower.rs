//! What others wrote waits aside until a follower replayed it, and joins the project with that
//! replay, the same as if the project had received it itself.

use module::{DataSection, Module};
use project::{
    BranchId, CaughtUp, ChangeBuilder, DataId, Follower, LogEntry, LogKey, ModuleRegistry,
    NotCaughtUp, Project, UserId,
};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::collections::BTreeSet;

/// Every number applied to it, in order, so the order and the set of applied entries both show.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Record(Vec<u32>);

/// The number no replay gets past.
const CRASHES_ON: u32 = 666;

thread_local! {
    /// Records applied on this thread.
    static APPLIED: Cell<usize> = const { Cell::new(0) };
    /// Replays that crashed on this thread.
    static CRASHES: Cell<usize> = const { Cell::new(0) };
}

impl DataSection for Record {
    type Args = u32;

    fn apply(&mut self, args: u32) {
        APPLIED.set(APPLIED.get() + 1);
        if args == CRASHES_ON {
            CRASHES.set(CRASHES.get() + 1);
            panic!("no replay gets past this");
        }
        self.0.push(args);
    }

    fn undo_history_name(_: &u32) -> String {
        "Record".into()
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
        uuid::uuid!("a5d1d9b2-9a59-4ab1-8f3c-0b1c1f2a7d10")
    }

    fn version() -> u32 {
        1
    }
}

/// `SplitMix64`.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        usize::try_from(z % u64::try_from(n).expect("a small n")).expect("below n")
    }
}

fn record(project: &mut Project, reg: &ModuleRegistry, data: DataId, number: u32) {
    let view = project.create_view(reg).expect("the project replays");
    let Some(open) = view.open_data_by_id::<RecordModule>(data) else {
        return;
    };
    let mut cb = ChangeBuilder::from(&view);
    open.apply_persistent(number, &mut cb);
    project
        .apply_changes_in(cb, data, reg)
        .expect("the change applies");
}

fn user_state(project: &mut Project, reg: &ModuleRegistry, data: DataId, number: u32) {
    let view = project.create_view(reg).expect("the project replays");
    let Some(open) = view.open_data_by_id::<RecordModule>(data) else {
        return;
    };
    let mut cb = ChangeBuilder::from(&view);
    open.apply_persistent_user(number, &mut cb);
    project.apply_user_state(cb, reg).expect("only user state");
}

/// A project with one data that defers its arrivals, and another person's copy of it.
fn setup() -> (ModuleRegistry, Project, Project, DataId) {
    let mut reg = ModuleRegistry::new();
    reg.register::<RecordModule>();
    let mut project = Project::new();
    let view = project.create_view(&reg).expect("the project replays");
    let mut cb = ChangeBuilder::from(&view);
    let path = "/d".try_into().expect("a path");
    let data = view.create_document::<RecordModule>(&mut cb, path).primary;
    project.apply_changes(cb, &reg).expect("a document is made");
    for number in 0..40 {
        record(&mut project, &reg, data, number);
    }
    let peer = project.fork_replica(UserId::new());
    project.defer_arrivals(true);
    (reg, project, peer, data)
}

fn catch_up(follower: &mut Follower, project: &Project, reg: &ModuleRegistry) -> CaughtUp {
    let news = follower.news(project);
    follower.catch_up(&news, reg).expect("it replays")
}

fn numbers(project: &Project, reg: &ModuleRegistry, data: DataId) -> Vec<u32> {
    let view = project.create_view(reg).expect("the project replays");
    let open = view.open_data_by_id::<RecordModule>(data);
    open.expect("the data is there").persistent.0.clone()
}

/// The entries of `project` from position `from` on.
fn since(project: &Project, from: usize) -> Vec<LogEntry> {
    project.log()[from..].to_vec()
}

#[test]
fn what_arrives_shows_once_caught_up_and_without_a_replay_here() {
    let (reg, mut project, mut peer, data) = setup();
    let before = project.log_len();
    // The person here is ahead, so what arrives sorts below their last entries.
    for number in 100..110 {
        record(&mut project, &reg, data, number);
    }
    record(&mut peer, &reg, data, 500);
    let delivery = project.receive(&since(&peer, before), &reg);
    assert_eq!((delivery.exposed, delivery.refused), (0, 0));
    assert_eq!(project.log_len(), before + 10, "it waits aside");
    assert!(!numbers(&project, &reg, data).contains(&500));

    let mut follower = Follower::new(&project);
    assert!(project.has_news(Some(&follower)));
    let caught_up = catch_up(&mut follower, &project, &reg);
    assert!(!project.has_news(Some(&follower)), "it was handed over");

    APPLIED.set(0);
    let (view, delivery) = project
        .take_caught_up(caught_up, &reg)
        .expect("nothing changed");
    assert_eq!(APPLIED.get(), 0, "taking it replays nothing");
    assert!(follower.follows(&project), "no new copy is needed");
    assert_eq!(delivery.exposed, 2, "the start of the session and the edit");
    let shown = view
        .open_data_by_id::<RecordModule>(data)
        .expect("the data is there")
        .persistent
        .0
        .clone();
    assert!(shown.contains(&500));
    assert_ne!(shown.last(), Some(&500), "it sorts below the last entries");
    record(&mut project, &reg, data, 111);
    assert_eq!(numbers(&project, &reg, data).last(), Some(&111));
    assert_eq!(APPLIED.get(), 1, "the next edit goes on from the replay");
}

#[test]
fn an_edit_made_while_entries_wait_does_not_claim_to_have_seen_them() {
    let (reg, mut project, mut peer, data) = setup();
    let before = project.log_len();
    record(&mut peer, &reg, data, 500);
    let theirs: Vec<LogKey> = peer.log()[before..].iter().map(LogEntry::key).collect();
    project.receive(&since(&peer, before), &reg);
    let mut follower = Follower::new(&project);
    let stale = catch_up(&mut follower, &project, &reg);

    record(&mut project, &reg, data, 100);
    let seen = |project: &Project| {
        let last = project.log().last().expect("the log holds entries");
        last.seen().expect("an entry of version 2").to_vec()
    };
    assert!(!seen(&project).iter().any(|key| theirs.contains(key)));

    let refused = project.take_caught_up(stale, &reg);
    assert!(matches!(refused, Err(NotCaughtUp::Changed)));
    assert!(follower.follows(&project));
    let caught_up = catch_up(&mut follower, &project, &reg);
    project
        .take_caught_up(caught_up, &reg)
        .expect("nothing changed");
    let shown = numbers(&project, &reg, data);
    assert!(shown.contains(&500) && shown.contains(&100));
    record(&mut project, &reg, data, 101);
    assert!(seen(&project).iter().any(|key| theirs.contains(key)));
}

#[test]
fn what_is_kept_beside_the_log_stays() {
    let (reg, mut project, mut peer, data) = setup();
    let before = project.log_len();
    record(&mut peer, &reg, data, 500);
    project.receive(&since(&peer, before), &reg);
    let mut follower = Follower::new(&project);
    let caught_up = catch_up(&mut follower, &project, &reg);

    let view = project.create_view(&reg).expect("the project replays");
    let mut cb = ChangeBuilder::from(&view);
    let open = view.open_data_by_id::<RecordModule>(data);
    open.expect("the data is there").apply_session(7, &mut cb);
    project.apply_changes(cb, &reg).expect("the change applies");

    let (view, _) = project
        .take_caught_up(caught_up, &reg)
        .expect("the log is the same");
    let open = view.open_data_by_id::<RecordModule>(data);
    let open = open.expect("the data is there");
    assert_eq!(open.session_data.0, [7]);
    assert!(open.persistent.0.contains(&500));
}

/// An entry on top of all `peer` holds that takes a history its writer did not have.
fn faulty(peer: &Project) -> LogEntry {
    let mut faulty = peer.fork_replica(UserId::new());
    faulty.merge_branch(BranchId::main(), BranchId::new());
    let mut wrong = serde_json::to_value(faulty.log().last().expect("it wrote")).unwrap();
    let start = wrong["seen"][0].clone();
    wrong["payload"]["MergeBranch"]["taken"] = serde_json::json!([start]);
    wrong["seen"] = serde_json::to_value(peer.heads()).unwrap();
    let above = peer.heads()[0].lamport + 1;
    wrong["lamport"] = above.into();
    serde_json::from_value(wrong).expect("an entry")
}

#[test]
fn entries_wait_for_their_history_and_invalid_ones_are_refused() {
    let (reg, mut project, mut peer, data) = setup();
    let before = project.log_len();
    for number in 500..503 {
        record(&mut peer, &reg, data, number);
    }
    let arrives = since(&peer, before);
    let (first, rest) = arrives.split_first().expect("the peer wrote");
    project.receive(rest, &reg);
    let mut follower = Follower::new(&project);
    let caught_up = catch_up(&mut follower, &project, &reg);
    assert!(caught_up.is_empty(), "the start of the session is missing");
    assert!(!project.has_news(Some(&follower)));
    project
        .take_caught_up(caught_up, &reg)
        .expect("nothing changed");
    assert_eq!(project.waiting().count(), rest.len());

    // An entry reading a history outside what its writer had is refused once that is known.
    let wrong = faulty(&peer);
    project.receive(&[first.clone(), wrong.clone()], &reg);
    let caught_up = catch_up(&mut follower, &project, &reg);
    let (_, delivery) = project
        .take_caught_up(caught_up, &reg)
        .expect("nothing changed");
    assert_eq!((delivery.exposed, delivery.refused), (arrives.len(), 1));
    assert_eq!(project.refused(), [wrong.key()]);
    assert_eq!(project.waiting().count(), 0);
}

#[test]
fn a_refusal_is_told_also_when_an_edit_threw_the_first_replay_away() {
    let (reg, mut project, mut peer, data) = setup();
    let before = project.log_len();
    record(&mut peer, &reg, data, 500);
    let wrong = faulty(&peer);
    project.receive(&since(&peer, before), &reg);
    project.receive(std::slice::from_ref(&wrong), &reg);
    let mut follower = Follower::new(&project);
    let stale = catch_up(&mut follower, &project, &reg);
    record(&mut project, &reg, data, 100);
    let refused = project.take_caught_up(stale, &reg);
    assert!(matches!(refused, Err(NotCaughtUp::Changed)));

    let caught_up = catch_up(&mut follower, &project, &reg);
    let (_, delivery) = project.take_caught_up(caught_up, &reg).unwrap();
    assert_eq!(delivery.refused, 1);
    assert_eq!(project.refused(), [wrong.key()]);
    assert_eq!(project.waiting().count(), 0);
    assert!(follower.follows(&project));
    let caught_up = catch_up(&mut follower, &project, &reg);
    assert!(caught_up.is_empty(), "it is told once");
}

/// Entries that set `numbers`, written by a new person who sees none of them applied.
fn blind(project: &Project, reg: &ModuleRegistry, data: DataId, numbers: &[u32]) -> Vec<LogEntry> {
    let mut peer = project.fork_replica(UserId::new());
    let view = peer.create_view(reg).expect("the project replays");
    for number in numbers {
        let mut cb = ChangeBuilder::from(&view);
        let open = view.open_data_by_id::<RecordModule>(data);
        let open = open.expect("the data is there");
        open.apply_persistent(*number, &mut cb);
        peer.apply_changes_in(cb, data, reg).expect("it applies");
    }
    since(&peer, project.log_len())
}

#[test]
fn an_entry_that_crashes_the_replay_stays_aside_and_the_rest_shows() {
    let (reg, mut project, _, data) = setup();
    let robin = blind(&project, &reg, data, &[500, CRASHES_ON, 501]);
    let sam = blind(&project, &reg, data, &[700, 701]);
    let kim = blind(&project, &reg, data, &[CRASHES_ON, 800]);
    for theirs in [&robin, &sam, &kim] {
        project.receive(theirs, &reg);
    }
    let crashed = BTreeSet::from([robin[2].key(), kim[1].key()]);
    let left: BTreeSet<LogKey> = robin[2..]
        .iter()
        .chain(&kim[1..])
        .map(LogEntry::key)
        .collect();

    let mut follower = Follower::new(&project);
    let stale = catch_up(&mut follower, &project, &reg);
    record(&mut project, &reg, data, 100);
    assert!(project.take_caught_up(stale, &reg).is_err());
    let caught_up = catch_up(&mut follower, &project, &reg);
    assert_eq!(caught_up.unreadable().len(), 2);
    project.take_caught_up(caught_up, &reg).unwrap();
    let shown = numbers(&project, &reg, data);
    assert!([100, 500, 700, 701].iter().all(|n| shown.contains(n)));
    assert!(![CRASHES_ON, 501, 800].iter().any(|n| shown.contains(n)));
    assert_eq!(project.unreadable().collect::<BTreeSet<_>>(), crashed);
    let waits = |project: &Project| {
        let waiting = project.waiting().map(LogEntry::key);
        waiting.collect::<BTreeSet<_>>()
    };
    assert_eq!(waits(&project), left, "nothing is dropped");

    // Nothing tries them again, neither for something new nor in a new copy.
    CRASHES.set(0);
    assert!(!project.has_news(Some(&follower)) && !project.has_news(None));
    project.receive(&blind(&project, &reg, data, &[900]), &reg);
    for follower in [&mut follower, &mut Follower::new(&project)] {
        let news = follower.news(&project);
        follower.catch_up(&news, &reg).expect("it replays");
    }
    let mut another = project.fork_replica(project.user());
    another.receive(&[], &reg);
    another
        .create_view(&reg)
        .expect("receiving leaves them aside");
    assert_eq!(CRASHES.get(), 0);

    // Opened again, the project tries them once more, away from its view.
    let bytes = project.to_bytes(&reg).unwrap();
    let waiting = project.waiting_to_bytes(&reg).unwrap().unwrap();
    let mut again = Project::from_bytes(&bytes, &reg).unwrap();
    again.defer_arrivals(true);
    again.read_waiting(&waiting, &reg).unwrap();
    assert!(numbers(&again, &reg, data).contains(&700));
    assert_eq!(CRASHES.get(), 0, "opening it does not crash");
    let mut follower = Follower::new(&again);
    let caught_up = catch_up(&mut follower, &again, &reg);
    again.take_caught_up(caught_up, &reg).unwrap();
    assert!(numbers(&again, &reg, data).contains(&900));
    assert_eq!(waits(&again), left);
}

#[test]
fn joining_a_log_leaves_what_that_log_lacks_waiting() {
    let (reg, mut project, mut peer, data) = setup();
    let theirs = blind(&project, &reg, data, &[500]);
    project.receive(&theirs, &reg);
    record(&mut peer, &reg, data, 600);
    project.merge_remote(&peer, &reg).expect("one project");
    let shown = numbers(&project, &reg, data);
    assert!(shown.contains(&600) && !shown.contains(&500));
    assert_eq!(project.awaiting_replay().len(), theirs.len());
}

#[test]
fn joining_a_log_does_not_wait_and_takes_what_waited_along() {
    let (reg, mut project, mut peer, data) = setup();
    let before = project.log_len();
    record(&mut peer, &reg, data, 500);
    record(&mut peer, &reg, data, 501);
    // The start of the session is still on its way.
    project.receive(&since(&peer, before + 1), &reg);
    let mut follower = Follower::new(&project);
    let caught_up = catch_up(&mut follower, &project, &reg);
    project.merge_remote(&peer, &reg).expect("one project");
    assert!(project.defers_arrivals());
    let shown = numbers(&project, &reg, data);
    assert!(shown.contains(&500) && shown.contains(&501));
    assert!(matches!(
        project.take_caught_up(caught_up, &reg),
        Err(NotCaughtUp::Changed)
    ));
    let caught_up = catch_up(&mut follower, &project, &reg);
    assert!(caught_up.is_empty());
}

/// Random edits here and apart, arriving in pieces while the person here edits, undoes, switches
/// the branch or becomes another user. Every view equals a replay from the start.
fn run(seed: u64) {
    let (reg, mut project, mut peer, data) = setup();
    let mut random = Random(seed);
    let mut follower: Option<Follower> = None;
    let mut away: Option<CaughtUp> = None;
    let mut sent = project.log_len();
    let mut known = project.log_len();
    let other = BranchId::new();
    project.merge_branch(BranchId::main(), other);
    let mut taken = 0;
    for step in 0..200 {
        let number = 1000 + step;
        match random.below(12) {
            0 | 1 => record(&mut project, &reg, data, number),
            2 => user_state(&mut project, &reg, data, number),
            3 if random.below(2) == 0 => project.undo_in(data),
            3 => project.redo_in(data),
            4 => match random.below(4) {
                0 => project.switch_branch(other),
                1 => project.switch_branch(BranchId::main()),
                2 => project.merge_branch(other, project.current_branch()),
                _ => project.set_user(UserId::new(), None),
            },
            5 | 6 => match random.below(3) {
                0 => peer.undo_in(data),
                1 => user_state(&mut peer, &reg, data, number),
                _ => record(&mut peer, &reg, data, number),
            },
            7 => {
                // What was written here reaches the peer, in place of what it sent itself.
                peer.receive(&since(&project, known), &reg);
                known = project.log_len();
            }
            8 | 9 => {
                let end = sent + random.below(peer.log_len() - sent + 1);
                let mut arrives = peer.log()[sent..end].to_vec();
                sent = end;
                if random.below(2) == 0 {
                    arrives.reverse();
                }
                let delivery = project.receive(&arrives, &reg);
                assert_eq!(delivery.refused, 0, "a peer writes valid entries");
            }
            _ => {
                if let Some(caught_up) = away.take() {
                    match project.take_caught_up(caught_up, &reg) {
                        Ok((view, delivery)) => {
                            taken += delivery.exposed;
                            assert_shows(&project, &view, &reg, seed, step);
                        }
                        Err(NotCaughtUp::Changed) => {}
                        Err(e) => panic!("seed {seed}, step {step}: {e}"),
                    }
                } else {
                    let kept = follower.take().filter(|f| f.follows(&project));
                    let mut now = kept.unwrap_or_else(|| Follower::new(&project));
                    away = Some(catch_up(&mut now, &project, &reg));
                    follower = Some(now);
                }
            }
        }
        let view = project.create_view(&reg).expect("the project replays");
        assert_shows(&project, &view, &reg, seed, step);
    }
    assert!(taken > 0, "seed {seed} took nothing");

    // Once all is exchanged both hold the same.
    project.receive(&peer.missing_in(&project), &reg);
    let mut now = Follower::new(&project);
    let caught_up = catch_up(&mut now, &project, &reg);
    project
        .take_caught_up(caught_up, &reg)
        .expect("nothing changed");
    peer.receive(&project.missing_in(&peer), &reg);
    let keys = |project: &Project| -> BTreeSet<LogKey> {
        project.log().iter().map(LogEntry::key).collect()
    };
    assert_eq!(keys(&project), keys(&peer), "seed {seed}");
    assert_eq!(project.heads(), peer.heads(), "seed {seed}");
}

#[track_caller]
fn assert_shows(
    project: &Project,
    view: &project::ProjectView,
    reg: &ModuleRegistry,
    seed: u64,
    step: u32,
) {
    let whole = project
        .fork_replica(project.user())
        .create_view(reg)
        .expect("the project replays");
    let json = |view| serde_json::to_value(view).expect("a view serializes");
    assert_eq!(json(view), json(&whole), "seed {seed}, step {step}");
}

#[test]
fn a_followed_project_shows_what_a_replay_of_its_log_shows() {
    for seed in 0..20 {
        run(seed);
    }
}

//! No entry another peer sends can use up the clocks of a project, whatever clock it carries and
//! in whatever order it arrives, and a file whose clocks are used up still opens
//! (`docs/specs/saved-format.md` section 14.11).

#[path = "common/minimal_test_module.rs"]
mod minimal_test_module;

use minimal_test_module::MinimalTestModule;
use project::{
    ApplyError, BranchId, Change, ChangeBuilder, CreateBranchError, DataId, Denial, Invalid,
    LoadReport, LogEntry, LogKey, LogPayload, ModuleRegistry, Project, ProjectSource, SessionId,
    UserId, WriteRefusal, MAX_CLOCK, MAX_OLD_CLOCK,
};
use wasm_bindgen_test::wasm_bindgen_test;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    reg
}

fn project_with_data(reg: &ModuleRegistry) -> (Project, DataId) {
    let mut project = Project::new();
    project.set_user(UserId::new(), None);
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    let data = *view
        .create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap())
        .primary_data::<MinimalTestModule>();
    project.apply_changes(cb, reg).unwrap();
    edit(&mut project, reg, data, 5).unwrap();
    (project, data)
}

fn edit(
    project: &mut Project,
    reg: &ModuleRegistry,
    data: DataId,
    num: i32,
) -> Result<(), ApplyError> {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent(num, &mut cb);
    project.apply_changes(cb, reg)
}

fn orbit(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent_user(num, &mut cb);
    project.apply_user_state(cb, reg).unwrap();
}

fn shown(project: &Project, reg: &ModuleRegistry, data: DataId) -> (i32, i32) {
    let view = project.create_view(reg).unwrap();
    let d = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
    (d.persistent.num, d.persistent_user.num)
}

fn session(id: u128) -> SessionId {
    SessionId::from_uuid(uuid::Uuid::from_u128(id))
}

const fn key(lamport: u64, session: SessionId) -> LogKey {
    LogKey { lamport, session }
}

fn start() -> LogPayload {
    LogPayload::NewSession {
        user: UserId::local(),
        branch: BranchId::main(),
        root: None,
        name: None,
    }
}

fn set(data: DataId, num: i32) -> LogPayload {
    LogPayload::Changes(vec![Change::new_transaction::<MinimalTestModule>(
        data, num,
    )])
}

fn entry(key: LogKey, seen: Option<Vec<LogKey>>, payload: LogPayload) -> LogEntry {
    LogEntry::new(key, 0, None, seen, payload)
}

/// `project` can write: another peer holding what it held takes what it writes next.
fn assert_goes_on(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let mut peer = project.fork_replica(UserId::new());
    let refused = peer.refused().len();
    edit(project, reg, data, num).expect("the project takes a local edit");
    let sent = project.missing_in(&peer);
    assert_eq!(peer.receive(&sent, reg).exposed, sent.len());
    assert_eq!(peer.refused().len(), refused);
    assert_eq!(shown(&peer, reg, data).0, num);
}

/// The owner's case: a peer sends the highest clock there is. An entry can only carry it with
/// 2^53 entries below it, and the highest one that needs none leaves room for every later write.
#[wasm_bindgen_test(unsupported = test)]
fn an_entry_at_the_highest_accepted_clock_leaves_room_for_a_local_edit() {
    let reg = registry();
    let (mut project, data) = project_with_data(&reg);
    let hostile = session(7);
    let heads = project.heads();
    for clock in [MAX_CLOCK, MAX_CLOCK + 1, u64::MAX] {
        for seen in [Some(heads.clone()), Some(Vec::new()), None] {
            let sent = entry(key(clock, hostile), seen, set(data, 99));
            assert_eq!(project.receive(&[sent], &reg).refused, 1);
        }
    }
    // One naming a clock below it no one holds waits, and moves nothing.
    let below = key(MAX_CLOCK - 1, hostile);
    let waits = entry(key(MAX_CLOCK, session(8)), Some(vec![below]), set(data, 99));
    assert_eq!(project.receive(&[waits], &reg).exposed, 0);
    assert_goes_on(&mut project, &reg, data, 6);
    assert!(project.log().last().unwrap().key().lamport < 10);

    let first = key(MAX_OLD_CLOCK - 1, session(9));
    let highest = key(MAX_OLD_CLOCK, session(9));
    let old = [
        entry(first, None, start()),
        entry(highest, None, set(data, 7)),
    ];
    assert_eq!(project.receive(&old, &reg).exposed, 2);
    assert_eq!(shown(&project, &reg, data).0, 7);
    assert_goes_on(&mut project, &reg, data, 8);
    assert_eq!(
        project.log().last().unwrap().key().lamport,
        MAX_OLD_CLOCK + 1
    );
    let above = entry(key(MAX_OLD_CLOCK + 1, session(10)), None, start());
    assert_eq!(above.invalid(), Some(Invalid::ClockTooHigh));
}

/// A small generator, the same on every platform.
struct Rng(u64);

impl Rng {
    const fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn pick<T: Clone>(&mut self, from: &[T]) -> T {
        let n = self.next() % from.len() as u64;
        from[usize::try_from(n).unwrap()].clone()
    }

    fn shuffle<T>(&mut self, of: &mut [T]) {
        for i in (1..of.len()).rev() {
            let j = usize::try_from(self.next() % (i as u64 + 1)).unwrap();
            of.swap(i, j);
        }
    }
}

/// Entries that jump, that chain on a jump and that carry the clock their `seen` asks for.
fn hostile_clocks(rng: &mut Rng, project: &Project, data: DataId) -> Vec<LogEntry> {
    let mut keys = project.heads();
    let mut out: Vec<LogEntry> = Vec::new();
    for n in 0..40u32 {
        let of = session(100 + u128::from(rng.next() % 5));
        let mut seen: Vec<LogKey> = (0..rng.next() % 3).map(|_| rng.pick(&keys)).collect();
        seen.sort_unstable();
        seen.dedup();
        let next = seen.last().map_or(0, |k| k.lamport.saturating_add(1));
        let clock = match rng.next() % 4 {
            0 => rng.pick(&[
                MAX_OLD_CLOCK - 1,
                MAX_OLD_CLOCK,
                MAX_OLD_CLOCK + 1,
                MAX_CLOCK - 1,
                MAX_CLOCK,
                MAX_CLOCK + 1,
                u64::MAX,
            ]),
            1 => next.saturating_add(rng.next() % 1000),
            _ => next,
        };
        let key = key(clock, of);
        if out.iter().any(|e| e.key() == key) {
            continue;
        }
        let seen = (!rng.next().is_multiple_of(5)).then_some(seen);
        let payload = if rng.next().is_multiple_of(3) {
            start()
        } else {
            set(data, i32::try_from(n).unwrap() + 100)
        };
        keys.push(key);
        out.push(entry(key, seen, payload));
    }
    out
}

#[wasm_bindgen_test(unsupported = test)]
fn hostile_clocks_never_end_a_project_and_every_order_ends_the_same() {
    let reg = registry();
    let (base, data) = project_with_data(&reg);
    let (mut exposed, mut waited, mut refused) = (0, 0, 0);
    for seed in 1..=300u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let hostile = hostile_clocks(&mut rng, &base, data);
        let mut ends = Vec::new();
        for _ in 0..4 {
            let mut project = base.fork_replica(base.user());
            let mut order = hostile.clone();
            rng.shuffle(&mut order);
            while !order.is_empty() {
                let at = usize::try_from(rng.next() % 6).unwrap() + 1;
                let chunk: Vec<LogEntry> = order.drain(..at.min(order.len())).collect();
                project.receive(&chunk, &reg);
            }
            let mut log: Vec<LogKey> = project.log().iter().map(LogEntry::key).collect();
            log.sort_unstable();
            let mut out: Vec<LogKey> = project.refused().to_vec();
            out.sort_unstable();
            let waiting: Vec<LogKey> = project.waiting().map(LogEntry::key).collect();
            let view = shown(&project, &reg, data);
            assert_eq!(project.write_refusal(), None, "seed {seed}");
            assert_goes_on(&mut project, &reg, data, 6);
            let next = project.log().last().unwrap().key().lamport;
            ends.push((log, out, waiting, view, next));
        }
        assert!(ends.iter().all(|end| *end == ends[0]), "seed {seed}");
        exposed += ends[0].0.len() - base.log_len();
        refused += ends[0].1.len();
        waited += ends[0].2.len();
    }
    assert!(
        exposed > 1000 && refused > 1000 && waited > 1000,
        "every outcome is tried: {exposed} {refused} {waited}"
    );
}

/// A project on two branches with an import, whose last entry jumped to `clock`.
fn used_up(reg: &ModuleRegistry, clock: u64) -> (Project, DataId, BranchId) {
    let (mut project, data) = project_with_data(reg);
    orbit(&mut project, reg, data, 30);
    let tall = BranchId::new();
    project.create_branch(tall, "Tall", reg).unwrap();
    edit(&mut project, reg, data, 11).unwrap();
    project.open_branch(BranchId::main());
    project.merge_branch(tall, BranchId::main());
    project.undo();
    project.open_branch(tall);
    edit(&mut project, reg, data, 12).unwrap();
    project.open_branch(BranchId::main());
    let heads = project.heads();
    project.write_unchecked(entry(
        key(clock, session(1)),
        Some(heads.clone()),
        LogPayload::NewSession {
            user: project.user(),
            branch: BranchId::main(),
            root: None,
            name: None,
        },
    ));
    let user = project.user();
    let mut project = Project::from_bytes(&project.to_bytes(reg).unwrap(), reg).unwrap();
    project.set_user(user, None);
    (project, data, tall)
}

#[wasm_bindgen_test(unsupported = test)]
fn a_file_with_no_next_clock_opens_and_refuses_changes_with_a_reason() {
    let reg = registry();
    for clock in [MAX_CLOCK, u64::MAX] {
        let (mut project, data, _) = used_up(&reg, clock);
        let jumped = key(clock, session(1));
        let rule = if clock > MAX_CLOCK {
            Invalid::ClockTooHigh
        } else {
            Invalid::ClockNotNext
        };
        assert_eq!(project.load_reports(), [LoadReport::Invalid(jumped, rule)]);
        assert_eq!(shown(&project, &reg, data), (5, 30));
        let len = project.log_len();
        assert_eq!(project.write_refusal(), Some(WriteRefusal::ClocksUsedUp));
        assert!(matches!(
            edit(&mut project, &reg, data, 6),
            Err(ApplyError::Refused(WriteRefusal::ClocksUsedUp))
        ));
        assert!(matches!(
            project.create_branch(BranchId::new(), "Low", &reg),
            Err(CreateBranchError::Refused(WriteRefusal::ClocksUsedUp))
        ));
        project.undo();
        project.merge_branch(BranchId::new(), BranchId::main());
        assert_eq!(project.start_session(), None);
        orbit(&mut project, &reg, data, 40);
        assert_eq!(
            shown(&project, &reg, data),
            (5, 40),
            "looking around goes on"
        );
        assert_eq!(project.log_len(), len, "no entry is written");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_of_a_project_with_no_next_clock_shows_the_same_and_takes_changes() {
    let reg = registry();
    let (mut project, data, tall) = used_up(&reg, MAX_CLOCK);
    orbit(&mut project, &reg, data, 40);
    let mut copy = project.editable_copy();
    assert!(!copy.is_same_source_as(&project));
    assert_eq!(copy.write_refusal(), None);
    assert!(copy.log_len() > project.log_len(), "with its history");
    assert_eq!(shown(&copy, &reg, data), (5, 40));
    for branch in [BranchId::main(), tall] {
        let view = |of: &Project| {
            let view = of.create_view_at(&reg, branch, u64::MAX).unwrap();
            let num = view
                .open_data_by_id::<MinimalTestModule>(data)
                .unwrap()
                .persistent
                .num;
            num
        };
        assert_eq!(view(&copy), view(&project));
    }
    for entry in copy.log() {
        assert_eq!(entry.invalid(), None, "{:?}", entry.key());
    }
    let clocks: Vec<u64> = copy.log().iter().map(|e| e.key().lamport).collect();
    assert_eq!(clocks.last(), Some(&(copy.log_len() as u64 - 1)));
    assert_goes_on(&mut copy, &reg, data, 6);
    // Another peer takes the whole copy.
    let mut peer = Project::for_guest(copy.uuid(), copy.root(), UserId::new());
    let sent = copy.missing_in(&peer);
    assert_eq!(peer.receive(&sent, &reg).exposed, sent.len());
    assert_eq!(shown(&peer, &reg, data).0, 6);
}

/// The clocks of a copy move only where the project has none left.
#[wasm_bindgen_test(unsupported = test)]
fn a_copy_of_a_project_with_clocks_left_keeps_its_entries() {
    let reg = registry();
    let (project, _) = project_with_data(&reg);
    let copy = project.editable_copy();
    let keys = |p: &Project| p.log().iter().map(LogEntry::key).collect::<Vec<_>>();
    assert_eq!(keys(&copy), keys(&project));
}

/// The user is not known yet, so nothing may be written as them.
#[wasm_bindgen_test(unsupported = test)]
fn a_copy_made_while_user_state_is_held_holds_none_of_it() {
    let reg = registry();
    let (mut project, data) = project_with_data(&reg);
    project.hold_user_state(true);
    orbit(&mut project, &reg, data, 3);
    let copy = project.editable_copy();
    assert_eq!(copy.log().len(), project.log().len());
    assert_eq!(shown(&project, &reg, data), (5, 3));
}

/// Its copy numbers the clocks anew, so none of the refused keys is in there.
#[wasm_bindgen_test(unsupported = test)]
fn refused_work_of_a_log_without_clocks_is_known_in_its_copy() {
    let reg = registry();
    let (project, data, tall) = used_up(&reg, MAX_CLOCK);
    let refused = |changes: fn(&LogPayload) -> bool| {
        let last = project.log().iter().rfind(|entry| changes(entry.payload()));
        [(last.unwrap().key(), Denial::ViewOnly)].into()
    };
    let work = project
        .refused_work(&refused(|payload| {
            matches!(payload, LogPayload::Changes(_))
        }))
        .unwrap();
    assert!(work.changes_the_design());
    let copy = Project::from_bytes(&work.copy().to_bytes(&reg).unwrap(), &reg).unwrap();
    assert!(copy.write_refusal().is_none(), "numbered anew");
    assert!(work.is_kept_in(&copy));
    assert!(!work.is_kept_in(&project));
    let mut copy = copy;
    copy.open_branch(tall);
    assert_eq!(shown(&copy, &reg, data).0, 12);
    let end = project
        .refused_work(&refused(|payload| {
            matches!(payload, LogPayload::NewSession { .. })
        }))
        .unwrap();
    assert!(!end.changes_the_design());
}

//! Random edits of a host and its guests while connections come and go, apps end, disks are full
//! and the host changes what each guest may write. Some guests write whatever their app should
//! stop, or send entries no app makes. After every step the host holds nothing its author was not
//! allowed then. In the end the host and the guests hold the same, no change anybody stored is lost, and
//! nobody got a forged one.
//!
//! A failure prints its seed. `SYNC_SEED=<n>` runs one seed, `SYNC_SEEDS=<n>` the first n.

mod common;

use common::acts::{act, shown, Counts, Seed};
use common::messages::{frames, ENTRIES};
use common::{Rng, World};
use modeling_module::ModelingModule;
use project::{
    fixed, Access, BranchId, Change, DataId, DocumentId, LogEntry, LogKey, LogPayload, ModuleId,
    ProjectSource, RefusedWork, SessionId, UserId, FORKS_SCOPE,
};
use std::collections::{BTreeMap, BTreeSet};
use sync::Channel;
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

/// The guest who may only view all the time, and the one with a branch of their own.
const VIEWER: usize = 1;
const OWN: usize = 2;
const DEVICES: usize = 5;

/// The connection of each guest that has one.
fn cable_of(world: &World, guest: usize) -> Option<usize> {
    let cables = world.cables.iter();
    cables.enumerate().rev().find_map(|(at, cable)| {
        let open = cable.errors.iter().all(Option::is_none);
        (cable.ends[1] == guest && open).then_some(at)
    })
}

/// Stores the project of `device` and notes what it holds, which must not get lost from then on.
fn save(world: &mut World, device: usize, stored: &mut BTreeSet<LogKey>) {
    world.devices[device].save(&world.reg);
    stored.extend(world.devices[device].keys());
}

fn json(entry: &LogEntry) -> String {
    serde_json::to_string(entry).unwrap()
}

/// What the host holds, and entries it must never take.
struct Watch {
    held: BTreeSet<LogKey>,
    /// As JSON, since somebody else's entry may have the same key.
    forged: BTreeSet<String>,
    list: String,
    /// Each session and scope that wrote the list.
    wrote_list: BTreeSet<(SessionId, Option<DataId>)>,
}

impl Watch {
    fn writes_list(&self, entry: &LogEntry) -> bool {
        matches!(entry.payload(), LogPayload::Changes(changes)
            if serde_json::to_string(changes).unwrap().contains(&self.list))
    }

    /// Judges what the host took since the last step by what its author may write now, without
    /// asking the code under test.
    fn look(&mut self, world: &World) {
        let project = world.devices[0].project();
        let starts = project
            .log()
            .iter()
            .filter_map(|entry| match entry.payload() {
                LogPayload::NewSession { user, branch, .. } => {
                    Some((entry.key().session, (*user, *branch)))
                }
                _ => None,
            });
        let sessions: BTreeMap<SessionId, (UserId, BranchId)> = starts.collect();
        let mut held = BTreeSet::new();
        for entry in project.log() {
            held.insert(entry.key());
            if self.held.contains(&entry.key()) {
                continue;
            }
            assert!(!self.forged.contains(&json(entry)), "forged: {entry:?}");
            let started = sessions.get(&entry.key().session);
            let (user, branch) = *started.unwrap_or_else(|| panic!("no start: {entry:?}"));
            let writes_list = self.writes_list(entry);
            if writes_list {
                self.wrote_list.insert((entry.key().session, entry.scope()));
            }
            if user == world.devices[0].user {
                continue;
            }
            let guest = world.devices.iter().find(|device| device.user == user);
            let who = guest.unwrap().participant.unwrap();
            let admission = world.devices[0].peer.admission().unwrap();
            match admission.participant(who).unwrap().access() {
                Access::Edit => {}
                Access::View => panic!("of a viewer: {entry:?}"),
                Access::OwnBranch(own) => {
                    assert_eq!(branch, own, "{entry:?}");
                    assert!(!writes_list, "of every branch: {entry:?}");
                    let undoes = !matches!(
                        entry.payload(),
                        LogPayload::NewSession { .. } | LogPayload::UserState(_)
                    );
                    let scope = (entry.key().session, entry.scope());
                    assert!(
                        !undoes || !self.wrote_list.contains(&scope),
                        "undoes what every branch shows: {entry:?}"
                    );
                }
            }
        }
        self.held = held;
    }
}

/// Puts `entries` on the wire to the host.
fn send(world: &World, cable: usize, entries: &[LogEntry]) {
    let entries = serde_json::to_value(entries).unwrap();
    let frames = frames(ENTRIES, &entries).into_iter();
    let mut wire = world.cables[cable].wire.borrow_mut();
    wire.to[0].extend(frames.map(|frame| (Channel::Reliable, frame)));
}

/// Sends the host entries no app makes, as the guest with the fixed role `guest`.
fn forge(world: &World, guest: usize, watch: &mut Watch, rng: &mut Rng, counts: &mut Counts) {
    let Some(cable) = cable_of(world, guest) else {
        return;
    };
    let device = &world.devices[guest];
    let (project, who) = (device.project(), device.participant.unwrap());
    let admission = world.devices[0].peer.admission().unwrap();
    let grant = admission.grant(who).unwrap();
    let main = BranchId::main();
    let branch = match grant.access {
        Access::OwnBranch(own) if rng.chance(80) => own,
        _ => main,
    };
    let entry = |session, scope, seen: Vec<LogKey>, payload| {
        let lamport = seen.last().map_or(0, |key| key.lamport + 1);
        // No app of this test writes at this time.
        LogEntry::new(LogKey { lamport, session }, 1, scope, Some(seen), payload)
    };
    let session = grant.key.session(project.uuid(), branch);
    let start = LogPayload::NewSession {
        user: device.user,
        branch,
        root: None,
        name: None,
    };
    let mut seen = project.heads();
    let fixed = [fixed::BRANCH_LIST, fixed::MATERIAL_LIBRARY];
    let shared = project.fixed_id(None, fixed[rng.below(2)]);
    let taken = project.heads();
    let mut scope = None;
    let bad = match rng.below(6) {
        0 => LogPayload::Changes(vec![Change::CreateData {
            id: shared,
            module: ModuleId::from_module::<ModelingModule>(),
            owner: None,
        }]),
        1 => LogPayload::Changes(vec![Change::DeleteData(shared)]),
        2 => LogPayload::Changes(vec![Change::DuplicateDocument {
            source: DocumentId::from_uuid(Uuid::new_v4()),
            branch: main,
            taken,
            document: DocumentId::from_uuid(Uuid::new_v4()),
            path: "/Copy".try_into().unwrap(),
            data: vec![(DataId::from_uuid(Uuid::new_v4()), shared)],
        }]),
        3 => LogPayload::MergeBranch {
            from: branch,
            into: if branch == main {
                BranchId::new()
            } else {
                main
            },
            taken: Some(taken),
        },
        4 => {
            scope = Some(FORKS_SCOPE);
            LogPayload::MergeBranch {
                from: main,
                into: BranchId::new(),
                taken: Some(taken),
            }
        }
        // Its session starts on an entry nobody has.
        _ => {
            let session = SessionId::new();
            let lamport = seen.last().map_or(0, |key| key.lamport) + 1;
            seen.push(LogKey { lamport, session });
            LogPayload::Undo
        }
    };
    let start = entry(session, None, seen, start);
    let mut after = project.heads();
    if rng.chance(50) && start.seen().is_some_and(|seen| seen == after) {
        after = vec![start.key()];
    }
    let mut bad = entry(session, scope, after, bad);
    if bad.key() == start.key() {
        let after = vec![start.key()];
        bad = entry(session, bad.scope(), after, bad.payload().clone());
    }
    // Rubbish at the key the next change of somebody else can have.
    let starts = project
        .log()
        .iter()
        .filter_map(|entry| match entry.payload() {
            LogPayload::NewSession { user, .. } if *user == device.user => {
                Some(entry.key().session)
            }
            _ => None,
        });
    let own: BTreeSet<SessionId> = starts.collect();
    let keys = project.log().iter().map(LogEntry::key);
    let others: Vec<LogKey> = keys.filter(|key| !own.contains(&key.session)).collect();
    let last = others[rng.below(others.len())];
    let other = entry(last.session, None, vec![last], LogPayload::Undo);
    if guest == VIEWER {
        watch.forged.insert(json(&start));
    }
    watch.forged.extend([json(&bad), json(&other)]);
    let mut sent = vec![start, bad, other];
    if rng.chance(20) {
        sent.swap(0, 1);
    }
    send(world, cable, &sent);
    *counts.entry("forged").or_default() += 1;
}

/// Lets the connection go on for a while.
fn settle(world: &mut World, cable: usize, rng: &mut Rng) {
    for _ in 0..rng.below(40) {
        world.pump(cable, 0);
        world.pump(cable, 1);
    }
}

/// Lets `guest` make a branch, lowers them to it, and sends the host an undo, a redo or an older
/// change in the session and the scope that wrote its name.
fn undo_list(
    world: &mut World,
    guest: usize,
    name: &str,
    watch: &mut Watch,
    rng: &mut Rng,
    counts: &mut Counts,
) {
    let Some(cable) = cable_of(world, guest) else {
        return;
    };
    world.give(guest, Access::Edit);
    settle(world, cable, rng);
    let branch = BranchId::new();
    let device = &mut world.devices[guest];
    let project = &mut device.part.project;
    if project.access() != Access::Edit {
        return;
    }
    project.create_branch(branch, name, &world.reg).unwrap();
    let list = project.fixed_id(None, fixed::BRANCH_LIST);
    let mut entries = project.log().iter().rev();
    let wrote = entries.find(|entry| entry.scope() == Some(list));
    let wrote = wrote.expect("the branch has a name").key();
    device.save(&world.reg);
    settle(world, cable, rng);
    // What came until here is judged by the role until here.
    watch.look(world);
    if !watch.held.contains(&wrote) {
        return;
    }
    world.give(guest, Access::OwnBranch(branch));
    settle(world, cable, rng);

    let host = world.devices[0].project();
    let project = world.devices[guest].project();
    // Their app ended the session once it knew the role, so no entry of its own gets the key.
    if project.access() != Access::OwnBranch(branch) {
        return;
    }
    let session = host.log().iter().map(LogEntry::key);
    let last = session.filter(|key| key.session == wrote.session).max();
    let (seen, payload) = match rng.below(3) {
        0 => (host.heads(), LogPayload::Undo),
        1 => (host.heads(), LogPayload::Redo),
        _ => (vec![last.unwrap()], LogPayload::Changes(Vec::new())),
    };
    let key = LogKey {
        lamport: seen.last().unwrap().lamport + 1,
        session: wrote.session,
    };
    let mut held = host.log().iter().chain(project.log());
    if held.any(|entry| entry.key() == key) {
        return;
    }
    let entry = LogEntry::new(key, 1, Some(list), Some(seen), payload);
    send(world, cable, &[entry]);
    settle(world, cable, rng);
    *counts.entry("undone lists").or_default() += 1;
}

/// Refused work whose copy is stored, by the guest who has not let go of it yet.
type Late = BTreeMap<usize, RefusedWork>;

/// What a guest's app does about refused work. Its disk may be full, it may end in between, and
/// storing the copy may take long.
fn keep(world: &mut World, guest: usize, late: &mut Late, rng: &mut Rng, counts: &mut Counts) {
    let Some(cable) = cable_of(world, guest) else {
        return;
    };
    for _ in 0..rng.below(12) {
        world.pump(cable, 0);
        world.pump(cable, 1);
        world.devices[0].save(&world.reg);
        world.devices[guest].save(&world.reg);
    }
    let link = world.cables[cable].links[1];
    let device = &mut world.devices[guest];
    if let Some(work) = late.remove(&guest) {
        let gone = device.let_go(link, &work, &world.reg);
        *counts
            .entry(if gone { "late" } else { "too late" })
            .or_default() += 1;
        return;
    }
    if device.peer.refused_work(link, device.project()).is_none() {
        return;
    }
    device.disk.full = rng.chance(20);
    if device.disk.full {
        // A copy an app stored before it ended is enough.
        if !device.keep_refused(link, &world.reg) {
            *counts.entry("full disks").or_default() += 1;
        }
    } else if rng.chance(40) {
        late.extend(Some(guest).zip(device.store_copy(link, &world.reg)));
    } else if rng.chance(20) {
        assert!(device.store_copy(link, &world.reg).is_some());
        world.restart(guest);
        *counts.entry("ends in between").or_default() += 1;
    } else {
        assert!(device.keep_refused(link, &world.reg));
        *counts.entry("copies").or_default() += 1;
    }
    world.devices[guest].disk.full = false;
}

/// Cuts every connection and connects each guest anew.
fn connect_all(world: &mut World) {
    for cable in 0..world.cables.len() {
        world.cut(cable);
    }
    world.cables.clear();
    for guest in 1..DEVICES {
        world.connect_guest(guest);
    }
}

fn run(seed: u64, counts: &mut Counts) {
    let _seed = Seed(seed);
    let rng = &mut Rng(seed);
    let mut world = World::new(DEVICES as u128);
    let reg = modules::registry();
    let own = BranchId::new();
    let host = &mut world.devices[0].part.project;
    host.create_branch(own, "Alex", &reg).unwrap();
    host.open_branch(BranchId::main());
    world.host(Access::View);
    world.give(OWN, Access::OwnBranch(own));
    let mut made = 0;
    let mut stored = BTreeSet::new();
    let mut late = Late::new();
    let list = world.devices[0]
        .project()
        .fixed_id(None, fixed::BRANCH_LIST);
    let mut watch = Watch {
        held: world.devices[0].keys().into_iter().collect(),
        forged: BTreeSet::new(),
        list: list.uuid().to_string(),
        wrote_list: BTreeSet::new(),
    };
    for _ in 0..250 {
        world.now += 400;
        let guest = 1 + rng.below(DEVICES - 1);
        match rng.below(100) {
            0..=24 => {
                let device = rng.below(DEVICES);
                let project = &mut world.devices[device].part.project;
                if project.write_refusal().is_some() {
                    match project.access() {
                        Access::OwnBranch(own) => project.switch_branch(own),
                        // An app that lets them write anyway.
                        Access::View if rng.chance(25) => {
                            project.set_access(Access::Edit);
                            *counts.entry("cheats").or_default() += 1;
                        }
                        _ => continue,
                    }
                } else if device == OWN && rng.chance(10) {
                    project.set_access(Access::Edit);
                    *counts.entry("cheats").or_default() += 1;
                }
                act(&mut world.devices[device], &reg, rng, &mut made, counts);
            }
            25..=34 => {
                let device = rng.below(DEVICES);
                save(&mut world, device, &mut stored);
            }
            35..=42 => {
                world.connect_guest(guest);
                *counts.entry("connections").or_default() += 1;
            }
            43..=45 => {
                if let Some(cable) = cable_of(&world, guest) {
                    world.cut(cable);
                }
            }
            46 | 47 => {
                let device = rng.below(DEVICES);
                world.restart(device);
                *counts.entry("restarts").or_default() += 1;
            }
            48..=53 if guest > OWN => {
                let access = [Access::View, Access::OwnBranch(own), Access::Edit];
                world.give(guest, access[rng.below(3)]);
                *counts.entry("changes of access").or_default() += 1;
            }
            48..=53 => forge(&world, guest, &mut watch, rng, counts),
            54 if guest > OWN => {
                made += 1;
                let name = format!("Branch {made}");
                undo_list(&mut world, guest, &name, &mut watch, rng, counts);
            }
            54..=61 => keep(&mut world, guest, &mut late, rng, counts),
            _ => {
                if let Some(cable) = cable_of(&world, guest) {
                    world.pump(cable, rng.below(2));
                }
            }
        }
        watch.look(&world);
        // Every write of a guest goes to the disk at once, as the app does.
        for device in 1..DEVICES {
            if rng.chance(30) {
                save(&mut world, device, &mut stored);
            }
        }
    }
    for device in 0..DEVICES {
        save(&mut world, device, &mut stored);
    }
    connect_all(&mut world);
    world.run();
    watch.look(&world);
    for guest in 1..DEVICES {
        let link = world.cables[guest - 1].links[1];
        world.devices[guest].keep_refused(link, &reg);
        assert!(!world.devices[guest].keep_refused(link, &reg));
    }
    world.run();
    for device in &mut world.devices {
        device.part.project.switch_branch(BranchId::main());
    }
    world.assert_alike();
    let first = shown(&world.devices[0], &reg);
    for device in &world.devices[1..] {
        assert_eq!(first, shown(device, &reg));
    }

    let mut held: BTreeSet<LogKey> = world.devices[0].keys().into_iter().collect();
    for device in &world.devices {
        held.extend(device.kept(&reg));
    }
    let lost: Vec<_> = stored.difference(&held).collect();
    assert!(lost.is_empty(), "{lost:?}");

    let host = world.devices[0].project();
    let mut sessions: BTreeMap<SessionId, (UserId, BranchId)> = BTreeMap::new();
    for entry in host.log() {
        if let LogPayload::NewSession { user, branch, .. } = entry.payload() {
            sessions.insert(entry.key().session, (*user, *branch));
        }
    }
    let of = |guest: usize| {
        let user = world.devices[guest].user;
        let theirs = sessions.values().filter(move |(who, _)| *who == user);
        theirs.map(|(_, branch)| *branch).collect::<BTreeSet<_>>()
    };
    assert_eq!(of(VIEWER), BTreeSet::new());
    assert!(of(OWN).is_subset(&BTreeSet::from([own])));

    // Connecting again tells nothing new.
    let before = world.devices[0].keys();
    connect_all(&mut world);
    world.run();
    assert_eq!(world.devices[0].keys(), before);
    world.assert_alike();
}

#[wasm_bindgen_test(unsupported = test)]
fn guests_with_changing_access_lose_nothing_and_write_nothing_they_may_not() {
    let number = |name| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    let seeds = match number("SYNC_SEED") {
        Some(seed) => seed..seed + 1,
        None => {
            0..number("SYNC_SEEDS").unwrap_or(if cfg!(target_arch = "wasm32") { 10 } else { 40 })
        }
    };
    let all = seeds.end - seeds.start;
    let mut counts = Counts::new();
    if cfg!(target_arch = "wasm32") {
        seeds.for_each(|seed| run(seed, &mut counts));
    } else {
        std::thread::scope(|scope| {
            let seeds = &seeds;
            let parts = (0..4).map(|part| {
                scope.spawn(move || {
                    let mut counts = Counts::new();
                    let some = seeds.clone().filter(|seed| seed % 4 == part);
                    some.for_each(|seed| run(seed, &mut counts));
                    counts
                })
            });
            let parts: Vec<_> = parts.collect();
            for part in parts {
                for (kind, n) in part.join().expect("a seed failed, named above") {
                    *counts.entry(kind).or_default() += n;
                }
            }
        });
    }
    println!("{counts:?}");
    if all >= 40 {
        let kinds = [
            "edits",
            "branches",
            "merges",
            "cheats",
            "changes of access",
            "copies",
            "full disks",
            "ends in between",
            "forged",
            "undone lists",
            "late",
            "too late",
            "restarts",
        ];
        for kind in kinds {
            let enough = counts.get(kind).is_some_and(|n| *n >= 5);
            assert!(enough, "{kind}: {counts:?}");
        }
    }
}

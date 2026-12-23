//! What a project keeps beside its log comes back after a restart
//! (`docs/specs/saved-format.md` section 14.16).

#[path = "common/minimal_test_module.rs"]
mod minimal_test_module;

use minimal_test_module::MinimalTestModule;
use project::{
    Access, BranchId, Change, ChangeBuilder, DataId, LogEntry, LogKey, LogPayload, ModuleRegistry,
    Project, ReadBesideError, SessionId, UserId, MAX_REFUSED, MAX_WAITING_BYTES,
};
use wasm_bindgen_test::wasm_bindgen_test;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    reg
}

/// A host's project with one document at 5, and a guest's copy of it.
fn host_and_guest(reg: &ModuleRegistry) -> (Project, Project, DataId) {
    let mut host = Project::new();
    host.set_user(UserId::new(), None);
    let view = host.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&host);
    let data = *view
        .create_document::<MinimalTestModule>(&mut cb, "/d".try_into().unwrap())
        .primary_data::<MinimalTestModule>();
    host.apply_changes(cb, reg).unwrap();
    edit(&mut host, reg, data, 5);
    let guest = host.fork_replica(UserId::new());
    (host, guest, data)
}

fn edit(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent(num, &mut cb);
    project.apply_changes(cb, reg).unwrap();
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

/// `project` read back from its log alone, as the same user.
fn reopened(project: &Project, reg: &ModuleRegistry) -> Project {
    let mut again = Project::from_bytes(&project.to_bytes(reg).unwrap(), reg).unwrap();
    again.set_user(project.user(), None);
    again
}

/// `project` read back with what it kept beside its log.
fn restarted(project: &Project, reg: &ModuleRegistry) -> Project {
    let mut again = reopened(project, reg);
    if let Some(waiting) = project.waiting_to_bytes(reg).unwrap() {
        again.read_waiting(&waiting, reg).unwrap();
    }
    if let Some(viewer) = project.viewer_to_bytes(reg).unwrap() {
        again.read_viewer(&viewer, reg).unwrap();
    }
    again
}

/// The owner's case: a child arrives before its parent, the app restarts, the parent arrives.
#[wasm_bindgen_test(unsupported = test)]
fn a_child_that_arrived_before_its_parent_joins_the_log_after_a_restart_between_them() {
    let reg = registry();
    let (mut host, mut guest, data) = host_and_guest(&reg);
    edit(&mut guest, &reg, data, 6);
    edit(&mut guest, &reg, data, 7);
    let sent = guest.missing_in(&host);
    let [parents @ .., child] = &sent[..] else {
        panic!("the guest wrote entries");
    };
    assert_eq!(host.receive(std::slice::from_ref(child), &reg).exposed, 0);

    let mut host = restarted(&host, &reg);
    assert_eq!(
        host.waiting().map(LogEntry::key).collect::<Vec<_>>(),
        [child.key()]
    );
    assert_eq!(shown(&host, &reg, data).0, 5);
    let again = host.receive(std::slice::from_ref(child), &reg);
    assert_eq!((again.duplicates, again.exposed), (1, 0), "still held");
    assert_eq!(guest.missing_in(&host).len(), parents.len());

    let delivery = host.receive(parents, &reg);
    assert_eq!(delivery.exposed, sent.len(), "the child joins with them");
    assert_eq!(shown(&host, &reg, data).0, 7);
    assert_eq!(host.waiting_to_bytes(&reg).unwrap(), None, "nothing waits");
}

/// A replay that crashes ends the page on the web, so there no file brings back what waits for one.
#[wasm_bindgen_test(unsupported = test)]
fn an_entry_that_only_waits_for_its_replay_is_kept_except_on_the_web() {
    let reg = registry();
    let (mut host, mut guest, data) = host_and_guest(&reg);
    host.defer_arrivals(true);
    edit(&mut guest, &reg, data, 6);
    let first = guest.missing_in(&host);
    edit(&mut guest, &reg, data, 7);
    edit(&mut guest, &reg, data, 8);
    let last = guest.missing_in(&host).pop().unwrap();
    host.receive(&first, &reg);
    host.receive(std::slice::from_ref(&last), &reg);

    let mut kept: Vec<_> = first.iter().map(LogEntry::key).collect();
    if cfg!(target_arch = "wasm32") {
        kept.clear();
    }
    kept.push(last.key());
    let again = restarted(&host, &reg);
    let held = again.waiting().chain(again.log()).map(LogEntry::key);
    let held: Vec<_> = held.filter(|key| kept.contains(key)).collect();
    assert_eq!(held.len(), kept.len());
    assert_eq!(
        guest.missing_in(&again).len(),
        guest.missing_in(&reopened(&host, &reg)).len() - kept.len(),
        "a peer sends the rest again"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_waiting_entry_is_asked_for_again_once_its_file_is_lost() {
    let reg = registry();
    let (mut host, mut guest, data) = host_and_guest(&reg);
    edit(&mut guest, &reg, data, 6);
    let sent = guest.missing_in(&host);
    let child = sent.last().unwrap();
    host.receive(std::slice::from_ref(child), &reg);
    let file = host.waiting_to_bytes(&reg).unwrap().unwrap();
    let mut newer: serde_json::Value =
        serde_json::from_slice(&project::format::decode(&file).unwrap()).unwrap();
    newer["version"] = 2.into();
    let newer = project::format::encode(&serde_json::to_vec(&newer).unwrap());

    for damaged in [&file[..file.len() / 2], b"", b"nonsense", &newer] {
        let mut host = reopened(&host, &reg);
        assert!(host.read_waiting(damaged, &reg).is_err());
        assert_eq!(host.waiting().count(), 0);
        let again = guest.missing_in(&host);
        assert_eq!(again.len(), sent.len(), "the child is not held");
        assert_eq!(host.receive(&again, &reg).exposed, sent.len());
        assert_eq!(shown(&host, &reg, data).0, 6);
    }
    let (mut other, _, _) = host_and_guest(&reg);
    assert!(matches!(
        other.read_waiting(&file, &reg),
        Err(ReadBesideError::OtherProject)
    ));
    assert_eq!(host.as_new_project().waiting().count(), 0, "nor in a copy");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_refused_entry_stays_refused_after_a_restart() {
    let reg = registry();
    let (mut host, _, data) = host_and_guest(&reg);
    let bad = |n: u128| {
        filler(
            LogKey {
                lamport: 40,
                session: session(n),
            },
            Some(host.heads()),
            1,
        )
    };
    let bad = [bad(9), bad(3), bad(5)];
    assert_eq!(host.receive(&bad, &reg).refused, 3);
    let mut again = restarted(&host, &reg);
    assert_eq!(again.refused(), host.refused(), "in the order refused");
    assert_eq!(again.receive(&bad, &reg).duplicates, 3);
    let mut peer = again.fork_replica(UserId::new());
    for entry in &bad {
        peer.write_unchecked(entry.clone());
    }
    assert!(peer.missing_in(&again).is_empty(), "not asked for again");
    assert_eq!(shown(&again, &reg, data).0, 5);
}

fn session(n: u128) -> SessionId {
    SessionId::from_uuid(uuid::Uuid::from_u128(n))
}

/// A session start naming `seen` with a display name of `bytes` bytes.
fn filler(key: LogKey, seen: Option<Vec<LogKey>>, bytes: usize) -> LogEntry {
    let start = LogPayload::NewSession {
        user: UserId::local(),
        branch: BranchId::main(),
        root: None,
        name: Some("x".repeat(bytes)),
    };
    LogEntry::new(key, 0, None, seen, start)
}

/// A hostile peer sends entries whose history never arrives.
#[wasm_bindgen_test(unsupported = test)]
fn a_flood_of_waiting_entries_is_bounded_and_loses_no_entry_a_peer_sends_again() {
    let reg = registry();
    let (mut host, mut guest, data) = host_and_guest(&reg);
    edit(&mut guest, &reg, data, 6);
    edit(&mut guest, &reg, data, 7);
    let sent = guest.missing_in(&host);
    let flood: Vec<LogEntry> = (0..40u64)
        .map(|n| {
            let missing = LogKey {
                lamport: n,
                session: session(1),
            };
            let key = LogKey {
                lamport: n + 1,
                session: session(2),
            };
            let name = format!("/{}", "x".repeat(60 << 10));
            let folder = Change::CreateFolder(name.as_str().try_into().unwrap());
            let folders = LogPayload::Changes(vec![folder; 17]);
            LogEntry::new(key, 0, None, Some(vec![missing]), folders)
        })
        .collect();
    host.receive(&sent[1..], &reg);
    host.receive(&flood, &reg);
    let size = |project: &Project| -> usize {
        project
            .waiting()
            .map(|e| serde_json::to_vec(e).unwrap().len())
            .sum()
    };
    assert!(size(&host) <= MAX_WAITING_BYTES);
    assert!(host.waiting().count() >= 15, "what fits stays");
    let kept: Vec<LogKey> = host.waiting().map(LogEntry::key).collect();
    assert!(kept.iter().all(|k| k.lamport < 20), "the lowest keys stay");
    let host_again = restarted(&host, &reg);
    assert_eq!(host_again.waiting().count(), kept.len());

    let again = guest.missing_in(&host);
    host.receive(&again, &reg);
    assert_eq!(shown(&host, &reg, data).0, 7, "the guest's work arrives");
    assert!(host.refused().is_empty(), "nothing is refused for its size");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_flood_of_refused_entries_keeps_the_newest_keys() {
    let reg = registry();
    let (mut host, _, _) = host_and_guest(&reg);
    let bad: Vec<LogEntry> = (0..MAX_REFUSED as u128 + 50)
        .map(|n| {
            let key = LogKey {
                lamport: 9,
                session: session(n),
            };
            filler(key, Some(Vec::new()), 1)
        })
        .collect();
    host.receive(&bad, &reg);
    let newest: Vec<LogKey> = bad[50..].iter().map(LogEntry::key).collect();
    assert_eq!(host.refused(), newest);
    assert_eq!(restarted(&host, &reg).refused(), newest);
    assert_eq!(host.receive(&bad[..1], &reg).refused, 1, "judged again");
}

/// A viewer closes the project and opens it again: still a viewer, with the view they left on
/// each branch, which their first edit as an editor writes.
#[wasm_bindgen_test(unsupported = test)]
fn a_viewer_reopens_as_a_viewer_with_their_view() {
    let reg = registry();
    let (mut host, _, data) = host_and_guest(&reg);
    let tall = BranchId::new();
    host.create_branch(tall, "Tall", &reg).unwrap();
    host.open_branch(BranchId::main());
    let mut guest = host.fork_replica(UserId::new());
    assert_eq!(guest.viewer_to_bytes(&reg).unwrap(), None);
    guest.set_access(Access::View);
    assert_eq!(restarted(&guest, &reg).access(), Access::View);
    orbit(&mut guest, &reg, data, 30);
    guest.open_branch(tall);
    orbit(&mut guest, &reg, data, 40);

    let mut again = restarted(&guest, &reg);
    assert_eq!(again.access(), Access::View);
    assert_eq!(again.log_len(), host.log_len(), "still no entry");
    assert_eq!(shown(&again, &reg, data), (5, 30));
    again.switch_branch(tall);
    assert_eq!(shown(&again, &reg, data), (5, 40));

    again.set_access(Access::Edit);
    edit(&mut again, &reg, data, 8);
    let sent = again.missing_in(&host);
    assert_eq!(host.receive(&sent, &reg).exposed, sent.len());

    let mut other = reopened(&guest, &reg);
    other.set_user(UserId::new(), None);
    let file = guest.viewer_to_bytes(&reg).unwrap().unwrap();
    other.read_viewer(&file, &reg).unwrap();
    assert_eq!(other.access(), Access::View);
    assert_eq!(shown(&other, &reg, data), (5, 0), "another user's view");
}

/// The file naming the user of the install does not read at first, so the project opens as a user
/// made up for now.
#[wasm_bindgen_test(unsupported = test)]
fn a_viewer_whose_user_is_known_late_gets_their_view_back() {
    let reg = registry();
    let (mut host, _, data) = host_and_guest(&reg);
    let tall = BranchId::new();
    host.create_branch(tall, "Tall", &reg).unwrap();
    host.open_branch(BranchId::main());
    let mut guest = host.fork_replica(UserId::new());
    guest.set_access(Access::View);
    orbit(&mut guest, &reg, data, 30);
    guest.switch_branch(tall);
    orbit(&mut guest, &reg, data, 40);
    let file = guest.viewer_to_bytes(&reg).unwrap().unwrap();

    let mut again = reopened(&host, &reg);
    again.set_user(UserId::new(), None);
    again.hold_user_state(true);
    again.read_viewer(&file, &reg).unwrap();
    assert_eq!(shown(&again, &reg, data), (5, 0), "another user's view");
    orbit(&mut again, &reg, data, 31);
    again.set_user(guest.user(), None);
    again.hold_user_state(false);
    assert_eq!(shown(&again, &reg, data), (5, 31), "the newest on top");
    again.set_access(Access::Edit);
    again.switch_branch(tall);
    edit(&mut again, &reg, data, 6);
    assert_eq!(shown(&again, &reg, data), (6, 40), "what the file held");
}

#[wasm_bindgen_test(unsupported = test)]
fn the_mark_moves_with_what_is_kept() {
    let reg = registry();
    let (mut host, mut guest, data) = host_and_guest(&reg);
    edit(&mut guest, &reg, data, 6);
    let sent = guest.missing_in(&host);
    let start = host.beside_mark();
    host.receive(&sent[1..], &reg);
    let waits = host.beside_mark();
    assert_ne!(waits, start);
    host.receive(&sent[1..], &reg);
    assert_eq!(host.beside_mark(), waits, "a duplicate changes nothing");
    host.receive(&sent[..1], &reg);
    assert_ne!(host.beside_mark(), waits);
    guest.set_access(Access::View);
    let views = guest.beside_mark();
    orbit(&mut guest, &reg, data, 3);
    assert_ne!(guest.beside_mark(), views);
}

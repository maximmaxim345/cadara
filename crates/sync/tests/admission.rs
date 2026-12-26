//! A host and its guests: the host takes what a guest may write, nobody else gets the rest, and
//! the guest keeps it in a project of its own (`docs/specs/sessions.md` sections 3 and 6).

mod common;

use common::messages::{self, message, GRANT, UNSAVED};
use common::peers::{depth, depth_of, user, Peer as Part};
use common::{End, Rng, World};
use project::{Access, BranchId, Denial, LogEntry, LogKey, LogPayload, Project, ProjectSource};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use sync::{Channel, Disconnected, Event, LinkError, Local, Peer, Transport};
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

/// A host with two guests of one name who may write as `access`.
fn hosted(access: Access) -> World {
    let mut world = World::new(3);
    world.host(access);
    world.connect_guest(1);
    world.connect_guest(2);
    world.run();
    world.assert_alike();
    world
}

fn edit(world: &mut World, device: usize, size: f64) -> LogKey {
    let reg = &world.reg;
    let device = &mut world.devices[device];
    let key = device.part.commit(reg, depth(size));
    device.save(reg);
    key
}

fn has(world: &World, device: usize, key: &LogKey) -> bool {
    world.devices[device].keys().contains(key)
}

/// Why the host refused the changes of the guest on `cable`.
fn refused(world: &World, cable: usize) -> BTreeMap<LogKey, Denial> {
    let cable = &world.cables[cable];
    let device = &world.devices[cable.ends[1]];
    let work = device.peer.refused_work(cable.links[1], device.project());
    work.map_or_else(BTreeMap::new, |work| work.refused().clone())
}

fn keep(world: &mut World, cable: usize) -> bool {
    let (guest, link) = (world.cables[cable].ends[1], world.cables[cable].links[1]);
    world.devices[guest].keep_refused(link, &world.reg)
}

/// The only copy of refused work `device` has.
fn copy(world: &World, device: usize) -> Part {
    let device = &world.devices[device];
    let copies: Vec<&Vec<u8>> = device.disk.copies.values().collect();
    assert_eq!(copies.len(), 1);
    let project = Project::from_bytes(copies[0], &world.reg).unwrap();
    Part::open(project, device.part.part)
}

/// The host and the guests hold the same, and connecting again adds nothing.
fn assert_at_rest(world: &mut World) {
    world.assert_alike();
    let held = world.devices[0].keys();
    for guest in 1..world.devices.len() {
        world.connect_guest(guest);
    }
    world.run();
    world.cables.retain(|cable| cable.errors[0].is_none());
    world.assert_alike();
    assert_eq!(
        world.devices[0].keys(),
        held,
        "a second exchange adds nothing"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn what_an_editor_writes_reaches_everyone() {
    let mut world = hosted(Access::Edit);
    let first = edit(&mut world, 1, 12.0);
    let second = edit(&mut world, 2, 14.0);
    world.run();
    assert!(has(&world, 0, &first) && has(&world, 0, &second));
    assert_at_rest(&mut world);
}

/// An app that lets a viewer write anyway.
#[wasm_bindgen_test(unsupported = test)]
fn a_change_of_a_viewer_reaches_nobody_and_is_kept_by_its_author() {
    let mut world = hosted(Access::View);
    let before = world.devices[0].keys();
    world.devices[1].part.project.set_access(Access::Edit);
    let key = edit(&mut world, 1, 760.0);
    world.run();
    assert_eq!(world.devices[0].keys(), before);
    assert_eq!(world.devices[2].keys(), before);
    let reasons = refused(&world, 0);
    assert_eq!(reasons[&key], Denial::ViewOnly);
    let told = |event: &Event| matches!(event, Event::Refused);
    assert_eq!(
        world.devices[1].events.iter().filter(|e| told(e)).count(),
        1
    );

    assert!(keep(&mut world, 0));
    assert!((depth_of(&copy(&world, 1), &world.reg) - 760.0).abs() < 1e-9);
    assert_ne!(
        copy(&world, 1).project.uuid(),
        world.devices[1].project().uuid()
    );
    world.run();
    assert_at_rest(&mut world);
}

/// The leg on Main and the shelf on the own branch that builds on it.
#[wasm_bindgen_test(unsupported = test)]
fn offline_work_is_judged_by_the_access_that_holds_on_reconnect() {
    let mut world = hosted(Access::Edit);
    let tall = BranchId::new();
    let reg = modules::registry();
    let host = &mut world.devices[0].part.project;
    host.create_branch(tall, "Alex", &reg).unwrap();
    host.open_branch(BranchId::main());
    world.run();
    world.cut(0);
    world.devices[1].part.project.switch_branch(tall);
    let before = edit(&mut world, 1, 11.0);
    world.devices[1]
        .part
        .project
        .switch_branch(BranchId::main());
    let leg = edit(&mut world, 1, 760.0);
    world.devices[1].part.project.switch_branch(tall);
    let shelf = edit(&mut world, 1, 30.0);
    world.give(1, Access::OwnBranch(tall));
    world.restart(1);
    world.restart(0);
    let cable = world.connect_guest(1);
    let second = world.connect_guest(2);
    world.run();
    assert!(has(&world, 0, &before), "written before the leg");
    let reasons = refused(&world, cable);
    assert_eq!(reasons[&leg], Denial::OtherBranch);
    assert!(matches!(reasons[&shelf], Denial::BuildsOn(_)));
    for key in [&leg, &shelf] {
        assert!(!has(&world, 0, key) && !has(&world, 2, key));
    }
    assert!(keep(&mut world, cable));
    let mut copy = copy(&world, 1);
    for (branch, size) in [(BranchId::main(), 760.0), (tall, 30.0)] {
        copy.project.switch_branch(branch);
        assert!((depth_of(&copy, &world.reg) - size).abs() < 1e-9);
    }
    // They go on on their branch, on the same connection.
    let project = &mut world.devices[1].part.project;
    assert_eq!(project.access(), Access::OwnBranch(tall));
    project.switch_branch(tall);
    let next = edit(&mut world, 1, 31.0);
    world.run();
    assert!(has(&world, 0, &next) && has(&world, 2, &next));
    world.cables = vec![world.cables.remove(cable), world.cables.remove(second - 1)];
    world.devices[1]
        .part
        .project
        .switch_branch(BranchId::main());
    assert_at_rest(&mut world);
}

/// The connection drops after each message in turn, and the guest may only view when it is back.
#[wasm_bindgen_test(unsupported = test)]
fn a_drop_while_changes_are_taken_loses_none_and_takes_none_twice() {
    let mut outcomes = BTreeSet::new();
    for left in 0.. {
        let mut world = World::new(3);
        world.host(Access::Edit);
        world.connect_guest(1);
        world.run();
        world.cut(0);
        let first = edit(&mut world, 1, 11.0);
        let file = world.devices[1].add_file(vec![7; 100_000], &modules::registry());
        world.devices[1].save(&modules::registry());
        let second = world.devices[1].part.last();
        let third = edit(&mut world, 1, 13.0);
        let cable = world.connect_guest(1);
        world.cables[cable].wire.borrow_mut().left = Some(left);
        world.run();
        let done = !world.cables[cable].wire.borrow().cut;
        world.cut(cable);
        let before = world.devices[0].keys();
        let taken = [first, second, third].map(|key| before.contains(&key));
        outcomes.insert(taken);

        world.give(1, Access::View);
        world.cables.clear();
        let cable = world.connect_guest(1);
        world.connect_guest(2);
        world.run();
        assert_eq!(world.devices[0].keys(), before, "nothing more is taken");
        assert_eq!(keep(&mut world, cable), !taken[2]);
        world.run();
        for (key, taken) in [first, second, third].iter().zip(taken) {
            let kept = world.devices[1].kept(&world.reg).contains(key);
            assert!(taken || kept, "after {left} messages");
            assert_eq!(has(&world, 1, key), taken);
        }
        if !taken[1] {
            let copies = world.devices[1].disk.copies.values();
            assert!(copies
                .map(|c| Project::from_bytes(c, &world.reg).unwrap())
                .any(|copy| copy.attachment_ids().contains(&file)));
        }
        assert_at_rest(&mut world);
        if done {
            break;
        }
    }
    let all = [[false; 3], [true, false, false], [true; 3]];
    assert!(all.iter().all(|o| outcomes.contains(o)), "{outcomes:?}");
}

#[wasm_bindgen_test(unsupported = test)]
fn nothing_waiting_goes_before_its_copy_is_written() {
    let mut world = hosted(Access::Edit);
    world.cut(0);
    let key = edit(&mut world, 1, 760.0);
    world.give(1, Access::View);
    let cable = world.connect_guest(1);
    world.run();
    world.devices[1].disk.full = true;
    let before = world.devices[1].keys();
    assert!(!keep(&mut world, cable));
    assert_eq!(world.devices[1].keys(), before);
    // Also over a restart, which tells again.
    world.devices[1].events.clear();
    world.restart(1);
    let cable = world.connect_guest(1);
    world.run();
    assert_eq!(world.devices[1].keys(), before);
    let events = &world.devices[1].events;
    assert!(events.iter().any(|event| matches!(event, Event::Refused)));

    // The app ends after the copy is written and before the project lets go.
    world.devices[1].disk.full = false;
    let link = world.cables[cable].links[1];
    assert!(world.devices[1].store_copy(link, &world.reg).is_some());
    world.restart(1);
    assert!(has(&world, 1, &key));
    let cable = world.connect_guest(1);
    world.run();
    assert!(keep(&mut world, cable), "no second copy");
    assert!((depth_of(&copy(&world, 1), &world.reg) - 760.0).abs() < 1e-9);
    assert!(!has(&world, 1, &key));
    world.run();
    world.cables.retain(|cable| cable.errors[0].is_none());
    assert_at_rest(&mut world);
}

/// Storing the copy takes a while, and the host gives the role back meanwhile.
#[wasm_bindgen_test(unsupported = test)]
fn work_the_host_took_after_all_stays_though_its_copy_is_stored() {
    let mut world = hosted(Access::Edit);
    world.cut(0);
    let key = edit(&mut world, 1, 760.0);
    world.give(1, Access::View);
    let cable = world.connect_guest(1);
    world.run();
    let link = world.cables[cable].links[1];
    let work = world.devices[1].store_copy(link, &world.reg).unwrap();
    world.cut(cable);
    assert!(!world.devices[1].let_go(link, &work, &world.reg), "no host");
    world.give(1, Access::Edit);
    let cable = world.connect_guest(1);
    let link = world.cables[cable].links[1];
    let early = world.devices[1].let_go(link, &work, &world.reg);
    assert!(!early, "the host said nothing yet");
    world.run();
    assert!(has(&world, 0, &key));
    assert!(!world.devices[1].let_go(link, &work, &world.reg));
    let next = edit(&mut world, 0, 30.0);
    world.run();
    assert!(has(&world, 1, &key) && has(&world, 1, &next));
    world.cables.retain(|cable| cable.errors[0].is_none());
    assert_at_rest(&mut world);
}

/// One window let go of the work, and the other brought it to the host once the role was back.
#[wasm_bindgen_test(unsupported = test)]
fn a_window_that_let_work_go_takes_it_back_from_the_host() {
    for restart in [false, true] {
        let mut world = hosted(Access::Edit);
        world.cut(0);
        world.cut(1);
        let key = edit(&mut world, 1, 760.0);
        // The third device is the second window of the guest on the second one.
        let (user, participant) = (world.devices[1].user, world.devices[1].participant);
        let window = world.devices[1].project().fork_replica(user);
        let device = &mut world.devices[2];
        device.part = Part::open(window, device.part.part);
        (device.user, device.participant, device.stored) = (user, participant, 0);
        device.save(&world.reg);

        world.give(1, Access::View);
        let cable = world.connect_guest(1);
        world.run();
        assert!(keep(&mut world, cable));
        world.run();
        assert!(!has(&world, 1, &key));
        world.cut(cable);
        world.give(1, Access::Edit);
        let other = world.connect_guest(2);
        let next = edit(&mut world, 0, 30.0);
        world.run();
        assert!(has(&world, 0, &key));
        world.cut(other);
        if restart {
            world.restart(1);
        }
        world.connect_guest(1);
        world.run();
        assert!(has(&world, 1, &key) && has(&world, 1, &next));
        assert_eq!(world.devices[1].project().waiting().count(), 0);
        assert_eq!(world.devices[1].keys(), world.devices[0].keys());
    }
}

/// A removed guest who claims to hold every key there is.
#[wasm_bindgen_test(unsupported = test)]
fn a_removed_guest_does_not_learn_when_others_work() {
    let mut world = hosted(Access::Edit);
    let mine = edit(&mut world, 1, 11.0);
    world.run();
    world.cut(0);
    let who = world.devices[1].participant.unwrap();
    let admission = world.devices[0].peer.admission_mut().unwrap();
    admission.remove(who);
    let news = edit(&mut world, 0, 20.0);
    let cable = world.connect_guest(1);
    let sessions = world.devices[0].keys().into_iter().map(|key| key.session);
    let all: BTreeMap<_, _> = sessions.map(|s| (s, [[0, 1_u64 << 53]])).collect();
    let summary = message(
        messages::SUMMARY,
        &json!({"stored": all, "held": {}, "refused": {}, "files": 0}),
    );
    let mut told = String::new();
    let mut claimed = false;
    for round in 0..40 {
        if round == 30 {
            edit(&mut world, 0, 21.0);
        }
        world.pump(cable, 1);
        for (_, frame) in &mut world.cables[cable].wire.borrow_mut().to[0] {
            if messages::read(frame).0 == messages::SUMMARY {
                frame.clone_from(&summary);
                claimed = true;
            }
        }
        world.pump(cable, 0);
        for (_, frame) in &world.cables[cable].wire.borrow().to[1] {
            let (kind, body) = messages::read(frame);
            if [messages::SUMMARY, messages::STATUS].contains(&kind) {
                told += &body.to_string();
            }
        }
    }
    let session = |key: LogKey| key.session.uuid().to_string();
    assert!(claimed && told.contains(&session(mine)), "{told}");
    assert!(!told.contains(&session(news)), "{told}");

    // A key of somebody else says nothing either, whatever is there.
    let entry = LogEntry::new(news, 0, None, Some(vec![]), LogPayload::Undo);
    let reg = modules::registry();
    let host = &mut world.devices[0];
    let judged = &mut project::Judged::default();
    let admission = host.peer.admission().unwrap();
    let verdict = admission.judge(who, &entry, &mut host.part.project, &reg, judged);
    assert_eq!(verdict, project::Verdict::Refuse(Denial::Removed));
}

/// A host that did not say who is on a connection.
#[wasm_bindgen_test(unsupported = test)]
fn nobody_gets_the_project_without_a_name() {
    let mut world = hosted(Access::Edit);
    let before = world.devices[0].keys();
    let cable = world.connect(0, 1);
    edit(&mut world, 1, 11.0);
    let sent = world.cables[0].wire.borrow().sent;
    world.cut(0);
    world.run();
    assert_eq!(world.devices[0].keys(), before);
    assert_eq!(world.cables[0].wire.borrow().sent, sent);
    let link = world.cables[cable].links[1];
    assert!(world.devices[1].peer.stored_by(link).unwrap().is_empty());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_removed_guest_learns_nothing_new_and_keeps_their_work() {
    let mut world = hosted(Access::Edit);
    let taken = edit(&mut world, 1, 11.0);
    world.run();
    world.cut(0);
    let late = edit(&mut world, 1, 760.0);
    let who = world.devices[1].participant.unwrap();
    let admission = world.devices[0].peer.admission_mut().unwrap();
    admission.remove(who);
    let news = edit(&mut world, 0, 20.0);
    world.devices[0].add_file(vec![5; 1000], &modules::registry());
    let secret = json!("a draft");
    let draft = Uuid::from_u128(1);
    world.devices[0].peer.set_unsaved(draft, &secret).unwrap();
    world.run();
    let (files, copies) = (world.devices[1].disk.files.len(), BTreeSet::new());
    assert_eq!(world.devices[1].kept(&world.reg), copies);

    let cable = world.connect_guest(1);
    world.run();
    let link = world.cables[cable].links[1];
    let guest = &world.devices[1];
    assert_eq!(guest.peer.waiting(link, guest.project()), []);
    let removed = |event: &Event| matches!(event, Event::Granted { removed: true, .. });
    assert!(world.devices[1].events.iter().any(removed));
    assert!(!has(&world, 1, &news) && !has(&world, 0, &late));
    assert_eq!(world.devices[1].disk.files.len(), files);
    assert_eq!(world.devices[1].peer.unsaved().count(), 0);
    let stored = world.devices[1].peer.stored_by(link).unwrap();
    assert!(stored.contains(&taken) && !stored.contains(&news));
    assert_eq!(refused(&world, cable)[&late], Denial::Removed);
    assert!(keep(&mut world, cable));
    assert!(has(&world, 1, &taken) && !has(&world, 1, &late));
    // Nothing written since reaches them on the open connection either.
    let more = edit(&mut world, 0, 21.0);
    world.run();
    assert!(has(&world, 2, &more) && !has(&world, 1, &more));
}

/// The guest is there when the host removes them.
#[wasm_bindgen_test(unsupported = test)]
fn removing_a_guest_ends_what_they_get_and_show() {
    let mut world = hosted(Access::Edit);
    let draft = Uuid::from_u128(1);
    world.devices[1].peer.set_unsaved(draft, &json!(5)).unwrap();
    world.run();
    assert_eq!(world.devices[2].peer.unsaved().count(), 1);
    let who = world.devices[1].participant.unwrap();
    let admission = world.devices[0].peer.admission_mut().unwrap();
    admission.remove(who);
    let news = edit(&mut world, 0, 20.0);
    world.run();
    assert!(has(&world, 2, &news) && !has(&world, 1, &news));
    assert_eq!(world.devices[2].peer.unsaved().count(), 0);
    assert_eq!(world.devices[1].project().access(), Access::View);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_guest_has_one_connection_and_one_place() {
    let mut world = hosted(Access::Edit);
    let again = world.connect_guest(1);
    world.run();
    assert!(matches!(
        world.cables[0].errors[0],
        Some(LinkError::Replaced)
    ));
    assert!(matches!(
        world.cables[0].errors[1],
        Some(LinkError::Refused(None))
    ));
    assert!(world.cables[again].errors.iter().all(Option::is_none));
    assert!(
        world.cables[1].errors.iter().all(Option::is_none),
        "the other Alex"
    );

    // They lost their secret, and the host confirms the new request.
    let old = world.devices[1].participant.unwrap();
    let admission = world.devices[0].peer.admission().unwrap();
    let key = admission.grant(old).unwrap().key;
    let mut admission = admission.clone();
    let (host, user) = (world.devices[0].project(), world.devices[1].user);
    let new = admission.replace(host, user, "Alex".into(), Access::View);
    let new = new.unwrap();
    assert_ne!(admission.grant(new).unwrap().key, key);
    world.devices[0].peer.host(admission);
    world.run();
    assert!(matches!(
        world.cables[again].errors[0],
        Some(LinkError::Replaced)
    ));
    let late = world.connect_guest(1);
    world.run();
    assert!(matches!(
        world.cables[late].errors[0],
        Some(LinkError::Replaced)
    ));

    world.devices[1].participant = Some(new);
    let cable = world.connect_guest(1);
    world.run();
    assert!(world.cables[cable].errors.iter().all(Option::is_none));
    assert_eq!(world.devices[1].project().access(), Access::View);
}

/// A guest starts with no project: it gets one it can only look at.
#[wasm_bindgen_test(unsupported = test)]
fn a_new_guest_views_until_the_host_says_more() {
    let mut world = World::new(2);
    world.host(Access::View);
    let who = world.devices[1].participant.unwrap();
    let to_guest = world.devices[0].peer.connect();
    world.devices[0].peer.share_with(to_guest, who);
    let reg = modules::registry();
    let mut guest = Peer::new(&reg);
    let to_host = guest.connect();
    guest.join(to_host);
    let wire = Rc::default();
    let end = |side| End {
        wire: Rc::clone(&wire),
        side,
    };
    let mut project: Option<Project> = None;
    let mut granted = Vec::new();
    for round in 0..40 {
        if round == 20 {
            assert_eq!(project.as_ref().unwrap().access(), Access::View);
            world.give(1, Access::Edit);
        }
        let host = &mut world.devices[0];
        host.pump(to_guest, &mut end(0), &reg, 0).unwrap();
        let mut files = sync::NoFiles;
        let mut local = project.as_mut().map(|project| Local {
            stored: project.log_len(),
            project,
            reg: &reg,
            files: &mut files,
        });
        for event in guest.pump(to_host, &mut end(1), local.as_mut(), 0) {
            match event {
                Event::Shared { project: id, root } => {
                    project = Some(Project::for_guest(id, root, user(2)));
                    assert_eq!(project.as_ref().unwrap().access(), Access::View);
                    guest.share(to_host);
                }
                Event::Granted { access, removed } => granted.push((access, removed)),
                Event::Ended(error) => panic!("{error}"),
                _ => {}
            }
        }
    }
    assert_eq!(granted, [(Access::View, false), (Access::Edit, false)]);
    let project = project.unwrap();
    assert_eq!(project.log_len(), world.devices[0].project().log_len());
    assert_eq!(project.access(), Access::Edit);
}

/// What the guest on cable 0 of `world` sends that no app does.
fn send(world: &mut World, channel: Channel, message: Vec<u8>) {
    let wire = &world.cables[0].wire;
    wire.borrow_mut().to[0].push_back((channel, message));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_guest_says_nothing_about_what_the_host_may_write() {
    let mut world = hosted(Access::Edit);
    let id = Uuid::from_u128(3);
    let grant = json!({"access": "View", "key": [id, id]});
    send(&mut world, Channel::Reliable, message(GRANT, &grant));
    world.pump(0, 0);
    let error = &world.cables[0].errors[0];
    assert!(matches!(error, Some(LinkError::Broken(_))), "{error:?}");
    assert_eq!(world.devices[0].project().access(), Access::Edit);
}

fn drafts(world: &World, device: usize) -> Vec<Value> {
    let unsaved = world.devices[device].peer.unsaved();
    unsaved
        .map(|u| serde_json::from_str(u.json).unwrap())
        .collect()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_guest_shows_only_their_own_drafts() {
    let mut world = hosted(Access::Edit);
    let slot = Uuid::from_u128(1);
    world.devices[2]
        .peer
        .set_unsaved(slot, &json!("mine"))
        .unwrap();
    world.run();
    assert_eq!(drafts(&world, 0), ["mine"]);
    assert_eq!(drafts(&world, 1), ["mine"]);
    let seen = world.devices[1].peer.unsaved().next().unwrap().origin;
    // The first guest speaks as the second, under either name of it, and as the host.
    let origins = [
        seen,
        world.devices[2].peer.origin(),
        world.devices[0].peer.origin(),
    ];
    for (n, origin) in origins.into_iter().enumerate() {
        let update = json!({"origin": origin, "slot": slot, "number": 1_000_000, "value": n});
        send(&mut world, Channel::Reliable, message(UNSAVED, &update));
    }
    world.run();
    assert!(drafts(&world, 0).contains(&json!("mine")));
    let host = world.devices[0]
        .peer
        .unsaved()
        .map(|unsaved| unsaved.origin);
    let forged: Vec<_> = host.filter(|origin| *origin != seen).collect();
    assert_eq!(forged.len(), 3, "each shows as one of the first guest");
    assert!(origins.iter().all(|origin| !forged.contains(origin)));
    // Connecting again brings nobody their own draft back.
    world.connect_guest(2);
    world.run();
    assert!(!drafts(&world, 2).contains(&json!("mine")));
    assert!(drafts(&world, 0).contains(&json!("mine")));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_guest_who_may_only_view_shows_no_draft() {
    let mut world = hosted(Access::Edit);
    let slot = Uuid::from_u128(1);
    world.devices[1].peer.set_unsaved(slot, &json!(1)).unwrap();
    world.run();
    assert_eq!(drafts(&world, 2), [1]);
    world.give(1, Access::View);
    world.run();
    assert_eq!(drafts(&world, 0), Vec::<Value>::new());
    assert_eq!(drafts(&world, 2), Vec::<Value>::new());
    world.devices[1].peer.set_unsaved(slot, &json!(2)).unwrap();
    world.run();
    assert_eq!(drafts(&world, 0), Vec::<Value>::new());
    world.give(1, Access::Edit);
    world.run();
    world.devices[1].peer.set_unsaved(slot, &json!(3)).unwrap();
    world.run();
    assert_eq!(drafts(&world, 2), [3]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_guest_has_a_share_of_what_is_shown() {
    let mut world = hosted(Access::Edit);
    for n in 0..100 {
        let slot = Uuid::from_u128(n);
        world.devices[1].peer.set_unsaved(slot, &json!(1)).unwrap();
    }
    world.run();
    assert_eq!(drafts(&world, 0).len(), 64);
    let slot = Uuid::from_u128(200);
    world.devices[2]
        .peer
        .set_unsaved(slot, &json!("mine"))
        .unwrap();
    world.run();
    assert!(drafts(&world, 1).contains(&json!("mine")));
}

/// A viewer can't make the host fetch a file.
#[wasm_bindgen_test(unsupported = test)]
fn no_file_of_a_refused_change_is_asked_for() {
    let mut world = hosted(Access::View);
    let reg = modules::registry();
    let guest = &mut world.devices[1];
    guest.part.project.set_access(Access::Edit);
    guest.add_file(vec![9; 500_000], &reg);
    guest.save(&reg);
    let files = world.devices[0].disk.files.len();
    let sent = world.cables[0].wire.borrow().bytes;
    world.run();
    assert_eq!(world.devices[0].disk.files.len(), files);
    assert!(world.cables[0].wire.borrow().bytes - sent < 5_000);
    assert!(!refused(&world, 0).is_empty());
}

/// Rubbish at the key the next change of another guest gets.
#[wasm_bindgen_test(unsupported = test)]
fn a_hostile_guest_does_not_keep_the_next_change_of_another_out() {
    let mut world = hosted(Access::Edit);
    edit(&mut world, 2, 11.0);
    world.run();
    let last = world.devices[2].part.last();
    let session = last.session;
    let seen = Some(vec![last]);
    for lamport in last.lamport + 1..last.lamport + 5 {
        let key = LogKey { lamport, session };
        let entry = LogEntry::new(key, 0, None, seen.clone(), LogPayload::Undo);
        let entry = serde_json::to_value(entry).unwrap();
        for frame in messages::frames(messages::ENTRIES, &json!([entry])) {
            send(&mut world, Channel::Reliable, frame);
        }
    }
    world.run();
    assert_eq!(world.devices[0].project().refused(), []);
    let next = edit(&mut world, 2, 12.0);
    world.run();
    assert!(has(&world, 0, &next) && has(&world, 1, &next));
}

/// An entry of a guest that names what the host does not hold is neither kept nor refused.
#[wasm_bindgen_test(unsupported = test)]
fn an_entry_on_an_unknown_history_takes_no_room() {
    let mut world = hosted(Access::Edit);
    edit(&mut world, 1, 11.0);
    world.run();
    let before = world.devices[0].keys();
    let last = world.devices[1].part.last();
    let key = |lamport| LogKey { lamport, ..last };
    let seen = Some(vec![last, key(last.lamport + 5)]);
    let entry = LogEntry::new(key(last.lamport + 6), 0, None, seen, LogPayload::Undo);
    let entry = serde_json::to_value(entry).unwrap();
    for frame in messages::frames(messages::ENTRIES, &json!([entry])) {
        send(&mut world, Channel::Reliable, frame);
    }
    world.run();
    assert_eq!(world.devices[0].keys(), before);
    assert_eq!(world.devices[0].project().waiting().count(), 0);
    let ended = |end: &Option<LinkError>| end.is_some();
    assert!(!world.cables[0].errors.iter().any(ended));
}

/// The host says so also when it was in the middle of a long message.
#[wasm_bindgen_test(unsupported = test)]
fn a_replaced_guest_learns_why_after_a_message_sent_in_part() {
    for pumps in 1..12 {
        let mut world = hosted(Access::Edit);
        let long = json!(Rng(1).bytes(100_000));
        let peer = &mut world.devices[0].peer;
        peer.set_unsaved(Uuid::from_u128(1), &long).unwrap();
        let before = world.connect_guest(1);
        world.cables[before].wire.borrow_mut().room = Some(1);
        for _ in 0..pumps {
            world.pump(before, 0);
            world.pump(before, 1);
        }
        world.connect_guest(1);
        world.pump(before, 0);
        while world.cables[before].errors[1].is_none() {
            world.pump(before, 1);
        }
        let error = &world.cables[before].errors[1];
        let told = matches!(error, Some(LinkError::Refused(None)));
        assert!(told, "after {pumps}: {error:?}");
    }
}

/// A transport that is gone before the host could say why.
struct Gone;

impl Transport for Gone {
    fn send(&mut self, _: Channel, _: Vec<u8>) -> Result<(), Disconnected> {
        Err(Disconnected)
    }
    fn receive(&mut self) -> Result<Option<(Channel, Vec<u8>)>, Disconnected> {
        Err(Disconnected)
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_replaced_connection_ends_also_when_nobody_listens() {
    let mut world = hosted(Access::Edit);
    world.connect_guest(1);
    let link = world.cables[0].links[0];
    let reg = modules::registry();
    let ended = world.devices[0].pump(link, &mut Gone, &reg, 0);
    assert!(matches!(ended, Err(LinkError::Replaced)));
}

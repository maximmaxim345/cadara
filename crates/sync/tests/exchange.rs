//! What two and three devices exchange over connections that hold.

mod common;

use common::peers::{bracket, depth, depth_of, user, EXTRUDE};
use common::{large_changes, Device, End, Wire, World};
use modeling_module::persistent_data::{ModelingTransaction, Rename};
use project::{Change, Invalid, LogEntry, LogKey, LogPayload, Project, SessionId};
use std::cell::RefCell;
use std::rc::Rc;
use sync::{Cause, Event, LinkError, Local, NoFiles, Stuck};
use wasm_bindgen_test::wasm_bindgen_test;

#[wasm_bindgen_test(unsupported = test)]
fn each_side_gets_what_the_other_wrote_while_apart() {
    let mut world = World::new(2);
    let reg = modules::registry();
    world.devices[0].part.commit(&reg, depth(12.0));
    world.devices[1].part.commit(&reg, depth(15.0));
    world.connect(0, 1);
    world.run();
    world.assert_alike();
    assert_eq!(world.devices[0].part.items(&reg).len(), 1);
}

#[wasm_bindgen_test(unsupported = test)]
fn an_edit_made_while_connected_arrives_and_counts_as_stored() {
    let mut world = World::new(2);
    let reg = modules::registry();
    let cable = world.connect(0, 1);
    world.run();
    let key = world.devices[1].part.commit(&reg, depth(15.0));
    let link = world.cables[cable].links[1];
    let robin = &world.devices[1];
    assert_eq!(robin.peer.waiting(link, robin.project()), [key]);
    assert!(!robin.peer.settled(link, robin.project()));
    world.run();
    world.assert_alike();
    assert!((depth_of(&world.devices[0].part, &reg) - 15.0).abs() < 1e-9);
}

/// What arrived before the connection was lost joins the log, and the caller hears of both.
#[wasm_bindgen_test(unsupported = test)]
fn the_last_entries_of_a_lost_connection_are_told() {
    let mut world = World::new(2);
    let reg = modules::registry();
    let cable = world.connect(0, 1);
    world.run();
    world.devices[1].part.commit(&reg, depth(9.0));
    world.devices[1].save(&reg);
    world.pump(cable, 1);
    world.cables[cable].wire.borrow_mut().cut = true;
    world.devices[0].events.clear();
    world.pump(cable, 0);
    assert!(world.cables[cable].errors[0].is_some());
    let events = &world.devices[0].events;
    assert!(matches!(events[..], [Event::Received(delivery)] if delivery.exposed > 0));
    assert_eq!(world.devices[0].keys(), world.devices[1].keys());
}

#[wasm_bindgen_test(unsupported = test)]
fn an_entry_not_stored_yet_is_not_passed_on_and_not_called_stored() {
    let mut world = World::new(2);
    let reg = modules::registry();
    let cable = world.connect(0, 1);
    world.run();
    let key = world.devices[1].part.commit(&reg, depth(15.0));
    for _ in 0..4 {
        world.pump(cable, 1);
        world.pump(cable, 0);
    }
    assert_eq!(
        world.devices[0]
            .project()
            .log()
            .last()
            .unwrap()
            .seen()
            .unwrap()
            .len(),
        1
    );
    assert!(
        !world.devices[0].keys().contains(&key),
        "Robin has not stored it"
    );
    world.devices[1].save(&reg);
    for _ in 0..4 {
        world.pump(cable, 1);
        world.pump(cable, 0);
    }
    assert!(world.devices[0].keys().contains(&key));
    let link = world.cables[cable].links[1];
    let robin = &world.devices[1];
    let waiting = robin.peer.waiting(link, robin.project());
    assert_eq!(waiting, [key], "Alex has it but has not stored it");
    world.run();
    world.assert_alike();
}

#[wasm_bindgen_test(unsupported = test)]
fn a_second_exchange_sends_no_entry() {
    let mut world = World::new(2);
    let reg = modules::registry();
    world.devices[0].part.commit(&reg, depth(12.0));
    let first = world.connect(0, 1);
    world.run();
    world.cut(first);
    let held = world.devices[0].keys();
    world.devices[0].events.clear();
    let second = world.connect(0, 1);
    world.run();
    world.assert_alike();
    assert_eq!(world.devices[0].keys(), held);
    assert_eq!(world.messages(second), 6, "versions, project and summary");
    let received = |event: &Event| matches!(event, Event::Received(_));
    assert!(!world.devices[0].events.iter().any(received));
}

/// A ring of three, so every entry has two ways to every device.
#[wasm_bindgen_test(unsupported = test)]
fn entries_pass_through_a_device_in_between_and_arrive_once() {
    let mut world = World::new(3);
    let reg = modules::registry();
    for (i, device) in world.devices.iter_mut().enumerate() {
        device
            .part
            .commit(&reg, depth(12.0 + f64::from(u8::try_from(i).unwrap())));
    }
    world.connect(0, 1);
    world.connect(1, 2);
    world.run();
    world.assert_alike();
    world.connect(2, 0);
    world.run();
    for (i, device) in world.devices.iter_mut().enumerate() {
        device
            .part
            .commit(&reg, depth(20.0 + f64::from(u8::try_from(i).unwrap())));
    }
    world.run();
    world.assert_alike();
}

/// A guest without a project gets the host's id and root, then everything.
#[wasm_bindgen_test(unsupported = test)]
fn a_guest_gets_the_whole_project_once_the_host_lets_it() {
    wasm_libc::init();
    let reg = modules::registry();
    let mut host = Device::new(bracket(&reg), &reg);
    let mut guest = sync::Peer::new(&reg);
    let (to_guest, to_host) = (host.peer.connect(), guest.connect());
    let wire: Rc<RefCell<Wire>> = Rc::default();
    let end = |side| End {
        wire: Rc::clone(&wire),
        side,
    };
    let mut project: Option<Project> = None;
    let mut seen = Vec::new();
    for round in 0..12 {
        if round == 4 {
            assert!(matches!(seen[..], [Event::Agreed]));
            assert_eq!(
                wire.borrow().sent,
                2,
                "only versions pass before the host shares"
            );
            host.peer.share(to_guest);
        }
        host.pump(to_guest, &mut end(0), &reg, 0).unwrap();
        let mut local = project.as_mut().map(|project| {
            let stored = project.log_len();
            (project, stored, NoFiles)
        });
        let mut local = local.as_mut().map(|(project, stored, files)| Local {
            project,
            reg: &reg,
            files,
            stored: *stored,
        });
        let events = guest.pump(to_host, &mut end(1), local.as_mut(), 0);
        for event in &events {
            if let Event::Shared { project: id, root } = event {
                project = Some(Project::for_guest(*id, *root, user(2)));
                guest.share(to_host);
            }
        }
        seen.extend(events);
    }
    let project = project.unwrap();
    assert_eq!(project.root(), host.project().root());
    assert!(guest.settled(to_host, &project));
    let guest = common::peers::Peer::open(project, host.part.part);
    common::peers::assert_alike(&host.part, &guest, &reg);
}

#[wasm_bindgen_test(unsupported = test)]
fn devices_of_two_projects_exchange_nothing() {
    let mut world = World::new(2);
    let other = bracket(&world.reg);
    world.devices[1] = Device::new(other, &world.reg);
    let before = world.devices[1].keys();
    let cable = world.connect(0, 1);
    world.run();
    let errors = &world.cables[cable].errors;
    assert!(errors
        .iter()
        .any(|e| matches!(e, Some(LinkError::OtherProject))));
    assert_eq!(world.devices[1].keys(), before);
}

/// The other peer would refuse the change and leave out all that builds on it.
#[wasm_bindgen_test(unsupported = test)]
fn a_project_holding_a_change_others_refuse_is_not_shared_past_it() {
    let mut world = World::new(2);
    let reg = modules::registry();
    let rename = ModelingTransaction::Rename(Rename {
        id: EXTRUDE,
        new_name: "x".repeat(project::MAX_TEXT + 1),
    });
    let key = world.devices[0].part.commit(&reg, rename);
    let cable = world.connect(0, 1);
    world.run();
    let end = &world.cables[cable].errors[0];
    assert!(
        matches!(end, Some(LinkError::PastBounds(k, Invalid::TextTooLong)) if *k == key),
        "{end:?}"
    );
    assert!(!world.devices[1].keys().contains(&key));
}

/// An entry of its own session on top of everything the project holds, which only its clock
/// can make invalid.
fn forged(project: &Project, session: SessionId, clock: u64, named: &[LogKey]) -> LogEntry {
    let mut seen = project.heads();
    seen.extend(named);
    seen.sort_unstable();
    LogEntry::new(
        LogKey {
            lamport: clock,
            session,
        },
        0,
        None,
        Some(seen),
        LogPayload::Changes(vec![Change::CreateFolder("/Forged".try_into().unwrap())]),
    )
}

#[wasm_bindgen_test(unsupported = test)]
fn a_refused_entry_is_told_once_and_what_builds_on_it_waits() {
    let mut world = World::new(3);
    let writer = &mut world.devices[1].part.project;
    let session = SessionId::new();
    let next = writer.heads().last().unwrap().lamport + 1;
    let bad = forged(writer, session, next + 5, &[]);
    writer.write_unchecked(bad.clone());
    let child = forged(writer, SessionId::new(), next + 6, &[]);
    writer.write_unchecked(child.clone());
    world.connect(0, 1);
    world.run();
    let alex = &world.devices[0];
    assert_eq!(alex.project().refused(), [bad.key()]);
    let cause = Cause::Refused(bad.key());
    let expected = [Stuck {
        key: child.key(),
        cause,
    }];
    assert_eq!(sync::stuck(alex.project()), expected);
    let link = world.cables[0].links[1];
    let robin = &world.devices[1];
    assert!(robin.peer.refused_by(link).unwrap().contains(&bad.key()));
    assert_eq!(robin.peer.waiting(link, robin.project()), [child.key()]);

    // Neither goes on to a third device, and neither is sent again.
    world.connect(0, 2);
    world.run();
    assert!(!world.devices[2].keys().contains(&bad.key()));
    world.restart(0);
    let again = world.connect(0, 1);
    world.run();
    assert_eq!(world.messages(again), 6);
}

/// More waits on Alex's device for a refused entry than it keeps. Too slow for the web's debug build.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn an_entry_let_go_is_sent_again_and_never_counts_as_there() {
    let mut world = World::new(3);
    let reg = modules::registry();
    world.connect(0, 1);
    world.connect(1, 2);
    world.run();
    let project = &world.devices[1].part.project;
    let next = project.heads().last().unwrap().lamport + 1;
    let good = forged(project, SessionId::new(), next, &[]);
    let bad = forged(project, SessionId::new(), next + 5, &[]);
    let large = |session: &SessionId| {
        let key = LogKey {
            lamport: next + 6,
            session: *session,
        };
        let payload = LogPayload::Changes(large_changes(5 << 10));
        LogEntry::new(key, 0, None, Some(vec![bad.key()]), payload)
    };
    let mut sessions: Vec<SessionId> = (0..6).map(|_| SessionId::new()).collect();
    sessions.sort_unstable();
    let entries: Vec<LogEntry> = sessions.iter().map(large).collect();
    let (early, late) = entries.split_at(3);
    world.cut(0);
    world.cut(1);
    for (device, entries) in [(1, late), (2, early)] {
        let writer = &mut world.devices[device].part.project;
        writer.write_unchecked(bad.clone());
        for entry in entries {
            writer.write_unchecked(entry.clone());
        }
        world.devices[device].save(&reg);
    }
    let keys = |entries: &[LogEntry]| entries.iter().map(LogEntry::key).collect::<Vec<_>>();
    let held = |world: &World| {
        let waiting = world.devices[0].project().waiting();
        waiting.map(LogEntry::key).collect::<Vec<_>>()
    };
    let robin = world.connect(0, 1);
    world.run();
    assert_eq!(held(&world), keys(late));
    // Sam's come first in the history, so they stay and Robin's go.
    world.connect(0, 2);
    world.run();
    assert_eq!(held(&world), keys(early));
    let settled = |world: &World| {
        let device = &world.devices[1];
        let link = world.cables[robin].links[1];
        device.peer.settled(link, device.project())
    };
    assert!(!settled(&world));
    let sent = world.messages(robin);
    world.run();
    assert_eq!(world.messages(robin), sent, "nothing goes round in circles");

    // Once Alex stored more of what Robin has, Robin tries again.
    let bytes = |world: &World| world.cables[robin].wire.borrow().bytes;
    let before = bytes(&world);
    let writer = &mut world.devices[1];
    writer.part.project.write_unchecked(good.clone());
    writer.save(&reg);
    world.run();
    assert!(world.devices[0].keys().contains(&good.key()));
    assert!(bytes(&world) - before > 10_000, "all three went again");
    assert_eq!(held(&world), keys(early));
    assert!(!settled(&world));
}

#[wasm_bindgen_test(unsupported = test)]
fn other_content_at_a_held_key_counts_as_refused() {
    let mut world = World::new(3);
    let reg = modules::registry();
    world.connect(0, 2);
    world.connect(0, 1);
    world.run();
    let session = SessionId::new();
    let entry = |project: &Project, name: &str| {
        let seen = project.heads();
        let key = LogKey {
            lamport: seen.last().unwrap().lamport + 1,
            session,
        };
        let change = Change::CreateFolder(name.try_into().unwrap());
        LogEntry::new(key, 0, None, Some(seen), LogPayload::Changes(vec![change]))
    };
    // Alex has one entry at the key from Robin's file and has not told Sam when Sam sends another.
    let robins = entry(world.devices[0].project(), "/Robin");
    let sams = LogEntry::new(
        robins.key(),
        0,
        None,
        robins.seen().map(<[LogKey]>::to_vec),
        LogPayload::Changes(vec![Change::CreateFolder("/Sam".try_into().unwrap())]),
    );
    let cable = 0;
    world.devices[0]
        .part
        .project
        .receive(std::slice::from_ref(&robins), &reg);
    world.devices[2].part.project.write_unchecked(sams);
    world.devices[2].save(&reg);
    world.pump(cable, 1);
    world.pump(cable, 0);
    world.run();
    let sam = &world.devices[2];
    let link = world.cables[cable].links[1];
    assert!(sam.peer.refused_by(link).unwrap().contains(&robins.key()));
}

/// More entries than one window and one message take.
#[wasm_bindgen_test(unsupported = test)]
fn a_long_history_arrives_in_parts() {
    let mut world = World::new(2);
    let project = &mut world.devices[0].part.project;
    for _ in 0..12 {
        let last = project.log().last().unwrap().key();
        let key = LogKey {
            lamport: last.lamport + 1,
            ..last
        };
        let payload = LogPayload::Changes(large_changes(700));
        project.write_unchecked(LogEntry::new(key, 0, None, Some(vec![last]), payload));
    }
    world.connect(0, 1);
    world.run();
    world.assert_alike();
}

#[wasm_bindgen_test(unsupported = test)]
fn a_full_transport_is_not_overrun() {
    let mut world = World::new(2);
    let reg = modules::registry();
    for i in 0..20 {
        world.devices[0]
            .part
            .commit(&reg, depth(f64::from(i) + 1.0));
    }
    world.devices[0].add_file(common::Rng(1).bytes(1 << 20), &reg);
    let cable = world.connect(0, 1);
    world.cables[cable].wire.borrow_mut().room = Some(2);
    for _ in 0..200 {
        world.pump(cable, 0);
        assert!(world.cables[cable].wire.borrow().to[1].len() <= 2);
        world.pump(cable, 1);
        assert!(world.cables[cable].wire.borrow().to[0].len() <= 2);
        world.devices[1].save(&reg);
    }
    world.run();
    world.assert_alike();
}

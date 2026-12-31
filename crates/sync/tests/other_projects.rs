//! The files of this device's other projects. All of them lie in one place under the hash of their
//! bytes, so somebody who knows a hash must neither learn that the file is here nor get it.

mod common;

use common::messages::{frames, message, read, ENTRIES, HAVE, LACKS, PIECE, WANT};
use common::{Rng, World};
use project::{
    Access, AttachmentId, BranchId, Change, LogEntry, LogKey, LogPayload, ProjectSource,
};
use serde_json::json;
use sync::{Channel, LinkError};
use wasm_bindgen_test::wasm_bindgen_test;

/// A host and two guests who may edit, all connected.
fn hosted() -> World {
    let mut world = World::new(3);
    world.host(Access::Edit);
    world.connect_guest(1);
    world.connect_guest(2);
    world.run();
    world
}

/// A session of the first guest and a change in it that names `files`, as an app without them
/// would write it.
fn naming(world: &World, files: &[AttachmentId]) -> [LogEntry; 2] {
    let guest = &world.devices[1];
    let admission = world.devices[0].peer.admission().unwrap();
    let grant = admission.grant(guest.participant.unwrap()).unwrap();
    let session = grant.key.session(guest.project().uuid(), BranchId::main());
    let seen = guest.project().heads();
    let lamport = seen.iter().map(|key| key.lamport).max().unwrap() + 1;
    let start = LogPayload::NewSession {
        user: guest.user,
        branch: BranchId::main(),
        root: None,
        name: None,
    };
    let start = LogEntry::new(LogKey { lamport, session }, 0, None, Some(seen), start);
    let key = LogKey {
        lamport: lamport + 1,
        session,
    };
    let changes = files.iter().map(|file| Change::AddAttachment(*file));
    let changes = LogPayload::Changes(changes.collect());
    let change = LogEntry::new(key, 0, None, Some(vec![start.key()]), changes);
    [start, change]
}

/// Has the host read `messages` of the guest on `cable`, and gives what it answers.
fn answers(world: &mut World, cable: usize, messages: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    let wire = std::rc::Rc::clone(&world.cables[cable].wire);
    wire.borrow_mut().to[1].clear();
    let sent = messages.into_iter().map(|frame| (Channel::Reliable, frame));
    wire.borrow_mut().to[0].extend(sent);
    for _ in 0..5 {
        world.pump(cable, 0);
    }
    let answers = std::mem::take(&mut wire.borrow_mut().to[1]);
    answers.into_iter().map(|(_, frame)| frame).collect()
}

fn kinds(frames: &[Vec<u8>]) -> Vec<u8> {
    frames.iter().map(|frame| frame[1]).collect()
}

fn want(file: AttachmentId) -> Vec<u8> {
    message(WANT, &json!({"id": file, "request": 1, "offset": 0}))
}

/// The host answers the same whether it has the file for another project or not, and never sends
/// it, also after a restart, which reads the files of the project from the shared place.
#[wasm_bindgen_test(unsupported = test)]
fn a_guest_does_not_learn_of_a_file_of_another_project() {
    let secret = Rng(9).bytes(5000);
    let file = AttachmentId::of(&secret);
    let told = [true, false].map(|has| {
        let mut world = hosted();
        if has {
            world.devices[0].disk.files.insert(file, secret.clone());
        }
        let reads = world.devices[0].disk.reads;
        let entries = naming(&world, &[file]);
        let mut told = Vec::new();
        let sent = answers(&mut world, 0, frames(ENTRIES, &json!(entries)));
        assert!(
            sent.iter().any(|frame| frame[1] == WANT),
            "it asks the guest"
        );
        told.push(kinds(&sent));
        // The guest has no such file. Its change is taken like any other of a lost file.
        let sent = answers(&mut world, 0, vec![message(LACKS, &json!(file))]);
        told.push(kinds(&sent));
        assert!(world.devices[0].keys().contains(&entries[1].key()));
        assert_eq!(
            world.devices[0].disk.reads, reads,
            "the time a read takes tells too"
        );
        let sent = answers(&mut world, 0, vec![want(file)]);
        assert_eq!(read(&sent[0]), (LACKS, json!(file)));
        told.push(kinds(&sent));

        // The other guest gets the change and asks for the file as well.
        world.pump(1, 0);
        world.pump(1, 1);
        let sent = answers(&mut world, 1, vec![want(file)]);
        told.push(kinds(&sent));

        let reg = modules::registry();
        world.devices[0].save(&reg);
        world.restart(0);
        assert_eq!(world.devices[0].project().attachment(file).is_some(), has);
        world.devices[1].disk.files.clear();
        let cable = world.connect_guest(1);
        for _ in 0..5 {
            world.pump(cable, 0);
            world.pump(cable, 1);
        }
        let sent = answers(&mut world, cable, vec![want(file)]);
        told.push(kinds(&sent));
        assert!(told
            .iter()
            .flatten()
            .all(|kind| ![PIECE, HAVE].contains(kind)));
        told
    });
    assert_eq!(told[0], told[1]);
}

/// The other way around: a host names a file its guest has for a project of their own.
#[wasm_bindgen_test(unsupported = test)]
fn a_host_does_not_learn_of_a_file_of_a_guest() {
    let secret = Rng(9).bytes(5000);
    let mut world = hosted();
    let file = AttachmentId::of(&secret);
    world.devices[1].disk.files.insert(file, secret.clone());
    // The host's app names a file it does not have.
    let reg = modules::registry();
    assert_eq!(world.devices[0].add_file(secret, &reg), file);
    world.devices[0].save(&reg);
    world.devices[0].disk.files.clear();
    world.restart(0);
    let reads = world.devices[1].disk.reads;
    let cable = world.connect_guest(1);
    let mut asked = false;
    for _ in 0..20 {
        world.pump(cable, 0);
        world.pump(cable, 1);
        asked |= !world.wants(cable, 1).is_empty();
    }
    assert!(asked);
    assert_eq!(world.devices[1].disk.reads, reads);
    assert_eq!(world.devices[1].keys(), world.devices[0].keys());
    assert!(world.devices[0].project().attachment(file).is_none());
    assert!(world.devices[0].disk.files.is_empty());
}

/// A guest imports a file the host has for another project already: it comes over the connection
/// once more, and from then on it is the project's.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_the_guest_gives_is_passed_on() {
    let reg = modules::registry();
    let bytes = Rng(9).bytes(5000);
    let mut world = hosted();
    let file = AttachmentId::of(&bytes);
    world.devices[0].disk.files.insert(file, bytes.clone());
    world.devices[1].add_file(bytes.clone(), &reg);
    world.run();
    world.assert_alike();
    assert!(world.devices[0].peer.withheld().is_empty());
    let last = world.devices[2].project().attachment(file).unwrap();
    assert_eq!(last.to_vec(), bytes);
}

/// The guest lost the file and finds it later, or somebody else with it imports it.
#[wasm_bindgen_test(unsupported = test)]
fn a_withheld_file_comes_back_from_whoever_has_it() {
    let reg = modules::registry();
    let bytes = Rng(9).bytes(5000);
    let file = AttachmentId::of(&bytes);
    for finder in 0..3 {
        let mut world = hosted();
        world.devices[0].disk.files.insert(file, bytes.clone());
        world.devices[1].add_file(bytes.clone(), &reg);
        world.devices[1].save(&reg);
        world.devices[1].disk.files.clear();
        world.restart(1);
        world.connect_guest(1);
        world.run();
        for device in &world.devices {
            assert!(device
                .keys()
                .contains(world.devices[1].keys().last().unwrap()));
        }
        assert!(world.devices[0].peer.withheld().contains(&file));
        assert!(world.devices[2].project().attachment(file).is_none());

        assert_eq!(world.devices[finder].add_file(bytes.clone(), &reg), file);
        world.run();
        for device in &world.devices {
            assert!(
                device.project().attachment(file).is_some(),
                "found by {finder}"
            );
            assert!(device.peer.withheld().is_empty(), "found by {finder}");
        }
    }
}

/// Files nobody gives are remembered, so a guest may name only so many.
#[wasm_bindgen_test(unsupported = test)]
fn a_guest_names_a_bounded_number_of_files_it_does_not_have() {
    let mut world = hosted();
    let file = |n: usize| AttachmentId::of(&n.to_le_bytes());
    let mut refused = Vec::new();
    for round in 0..5 {
        let files: Vec<_> = (0..1000).map(|n| file(round * 1000 + n)).collect();
        let entries = naming(&world, &files);
        answers(&mut world, 0, frames(ENTRIES, &json!(entries)));
        // It says so for each it is asked for, 64 at a time.
        for _ in 0..20 {
            let lacks = files.iter().map(|file| message(LACKS, &json!(file)));
            answers(&mut world, 0, lacks.collect());
        }
        if !world.devices[0].keys().contains(&entries[1].key()) {
            refused.push(round);
        }
    }
    assert_eq!(refused, [4]);
    assert_eq!(world.devices[0].peer.withheld().len(), 4000);
    let goes_on: Option<&LinkError> = world.cables[0].errors[0].as_ref();
    assert!(goes_on.is_none(), "{goes_on:?}");
}

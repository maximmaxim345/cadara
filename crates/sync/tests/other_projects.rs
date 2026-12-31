//! The files of this device's other projects. All of them lie in one place under the hash of their
//! bytes, so somebody who knows a hash must neither learn that the file is here nor get it.

mod common;

use common::messages::{frames, message, read, ENTRIES, HAVE, LACKS, PIECE, WANT};
use common::{Rng, World};
use project::{Access, Admission, AttachmentId, LogKey};
use serde_json::json;
use sync::{Channel, LinkError, Withheld};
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
        let entries = world.naming(1, &[file]);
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
        let entries = world.naming(1, &files);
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

/// The bytes of a file the first guest has for a project of their own.
fn secret() -> Vec<u8> {
    Rng(9).bytes(5000)
}

/// The host writes an entry in the name of its first guest, which names a file of another project
/// of theirs. Gives the file and the key of the entry.
fn planted(world: &mut World) -> (AttachmentId, LogKey) {
    let file = AttachmentId::of(&secret());
    world.devices[1].disk.files.insert(file, secret());
    let entries = world.naming(1, &[file]);
    world.put(0, 1, frames(ENTRIES, &json!(entries)));
    world.pump(0, 1);
    world.put(0, 1, vec![message(LACKS, &json!(file))]);
    world.pump(0, 1);
    let key = entries[1].key();
    assert!(world.devices[1].keys().contains(&key));
    world.devices[1].save(&modules::registry());
    (file, key)
}

/// Whoever wrote it by name, an entry that came over a connection gives nobody the file. A host
/// that leaves it out of its summary makes it look like one it never had.
#[wasm_bindgen_test(unsupported = test)]
fn a_host_can_not_write_as_its_guest_to_get_a_file() {
    let mut world = hosted();
    let (file, key) = planted(&mut world);
    let mut cable = 0;
    for _ in 0..2 {
        // What an app keeps over a restart. It then reads the files of the project from the disk.
        let told = world.devices[1].peer.told().unwrap();
        world.restart(1);
        world.devices[1].peer.remember(told);
        assert!(world.devices[1].project().attachment(file).is_some());
        cable = world.connect_guest(1);
        let wire = std::rc::Rc::clone(&world.cables[cable].wire);
        for _ in 0..5 {
            // The host never gets the entries of the guest.
            world.pump(cable, 0);
            world.pump(cable, 1);
            wire.borrow_mut().to[0].retain(|(_, frame)| frame[1] != ENTRIES);
        }
        assert!(!world.devices[0].keys().contains(&key));
        assert!(world.devices[1].peer.withheld().contains(&file));
        world.devices[1].save(&modules::registry());
    }
    world.cables[cable].wire.borrow_mut().to[0].clear();
    world.put(cable, 1, vec![want(file)]);
    world.pump(cable, 1);
    let wire = world.cables[cable].wire.borrow();
    let sent: Vec<_> = wire.to[0].iter().map(|(_, frame)| read(frame)).collect();
    assert_eq!(sent, [(LACKS, json!(file))]);
}

/// The guest hosts the project themselves later, and a guest of theirs asks for the file.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_a_host_planted_stays_when_the_guest_hosts() {
    let mut world = hosted();
    let (file, key) = planted(&mut world);
    world.cut(0);
    world.cut(1);
    world.restart(1);
    let guest = world.devices[2].user;
    let host = &mut world.devices[1];
    host.part.project.set_access(Access::Edit);
    let mut admission = Admission::new(&host.part.project);
    let who = admission.admit(&host.part.project, guest, "Sam".into(), Access::View);
    host.peer.host(admission);
    let to_guest = host.peer.connect();
    host.peer.share_with(to_guest, who.unwrap());
    let peer = &mut world.devices[2].peer;
    let to_host = peer.connect();
    peer.join(to_host);
    peer.share(to_host);
    world.cables.push(common::Cable {
        ends: [1, 2],
        links: [to_guest, to_host],
        wire: std::rc::Rc::default(),
        errors: [None, None],
    });
    world.run();
    assert!(world.devices[2].keys().contains(&key));
    assert!(world.devices[1].peer.withheld().contains(&file));
    assert!(world.devices[2].project().attachment(file).is_none());
}

/// The user adds the same file to the project while no session runs, so no peer sees it.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_added_without_a_session_is_given_out_in_the_next() {
    let reg = modules::registry();
    let mut world = hosted();
    let (file, _) = planted(&mut world);
    let withheld = world.devices[1].peer.withheld().clone();
    world.cut(0);
    world.restart(1);
    assert!(withheld.now(world.devices[1].project()).contains(&file));
    world.devices[1].add_file(secret(), &reg);
    world.devices[1].save(&reg);
    world.devices[1].disk.withheld = withheld.clone();
    assert!(withheld.now(world.devices[1].project()).is_empty());
    world.restart(1);
    world.connect_guest(1);
    world.run();
    assert!(world.devices[1].peer.withheld().is_empty());
    for device in &world.devices {
        let there = device.project().attachment(file).unwrap();
        assert_eq!(there.to_vec(), secret());
    }
}

/// What came to a project came to its copy too, whatever the copy counts as.
#[wasm_bindgen_test(unsupported = test)]
fn a_copy_withholds_what_its_project_does() {
    let mut world = hosted();
    let (file, _) = planted(&mut world);
    let project = world.devices[1].project();
    let copy = project.editable_copy();
    let of_copy = world.devices[1].peer.withheld().of_copy(project, &copy);
    // Read back from its file.
    let bytes = serde_json::to_vec(&of_copy).unwrap();
    let of_copy: Withheld = serde_json::from_slice(&bytes).unwrap();
    assert!(of_copy.now(&copy).contains(&file));
}

//! Files travel by their hash, and an entry joins the log only with the files it adds.

mod common;

use common::messages::{message, piece, ENOUGH, HAVE, LACKS};
use common::{Rng, World};
use project::{AttachmentId, Change, LogEntry, LogKey, LogPayload, SessionId};
use serde_json::json;
use sync::{Channel, Event};
use wasm_bindgen_test::wasm_bindgen_test;

const MB: usize = 1 << 20;

#[wasm_bindgen_test(unsupported = test)]
fn an_entry_waits_for_its_file_and_what_follows_waits_too() {
    let mut world = World::new(2);
    let reg = modules::registry();
    let cable = world.connect(0, 1);
    world.run();
    let file = world.devices[0].add_file(Rng(1).bytes(MB), &reg);
    let entry = *world.devices[0].keys().last().unwrap();
    world.devices[0]
        .part
        .commit(&reg, common::peers::depth(9.0));
    world.devices[0].save(&reg);
    world.cables[cable].wire.borrow_mut().room = Some(1);
    for _ in 0..8 {
        world.pump(cable, 0);
        world.pump(cable, 1);
    }
    let robin = &world.devices[1];
    assert!(!robin.keys().contains(&entry), "half of the file is here");
    assert_eq!(robin.project().waiting().count(), 0);
    let progress = robin.peer.progress(world.cables[cable].links[1]).unwrap();
    assert!(progress.entries.0 < progress.entries.1);
    world.cables[cable].wire.borrow_mut().room = None;
    world.run();
    world.assert_alike();
    assert!(world.devices[1].disk.files.contains_key(&file));
    let progress = world.devices[1].peer.progress(world.cables[cable].links[1]);
    assert_eq!(progress.unwrap().files, (1, 1));
}

/// Cut in the middle of the file: what arrived is not sent again, over a restart the file is.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_cut_off_in_the_middle_carries_on() {
    for restart in [false, true] {
        let mut world = World::new(2);
        let reg = modules::registry();
        world.devices[0].add_file(Rng(1).bytes(4 * MB), &reg);
        world.devices[0].save(&reg);
        let first = world.connect(0, 1);
        world.cables[first].wire.borrow_mut().room = Some(1);
        while world.cables[first].wire.borrow().bytes < 3 * MB {
            world.pump(first, 0);
            world.pump(first, 1);
        }
        world.cut(first);
        assert_eq!(world.devices[1].project().attachments().count(), 0);
        if restart {
            world.restart(1);
        }
        let second = world.connect(0, 1);
        world.run();
        world.assert_alike();
        let bytes = world.cables[second].wire.borrow().bytes;
        assert_eq!(bytes > 4 * MB, restart, "{bytes}");
    }
}

/// The file is stored, its entry not yet: after the restart only the entry is sent.
#[wasm_bindgen_test(unsupported = test)]
fn a_restart_between_a_file_and_its_entry_does_not_fetch_the_file_again() {
    let mut world = World::new(2);
    let reg = modules::registry();
    let file = world.devices[0].add_file(Rng(1).bytes(MB), &reg);
    world.devices[0].save(&reg);
    let first = world.connect(0, 1);
    while !world.devices[1].disk.files.contains_key(&file) {
        world.pump(first, 0);
        world.pump(first, 1);
    }
    let entries = world.devices[1].stored;
    // The list of given files is written before the log.
    world.devices[1].disk.given = world.devices[1].project().given_files();
    world.restart(1);
    assert_eq!(world.devices[1].project().log_len(), entries);
    let second = world.connect(0, 1);
    world.run();
    world.assert_alike();
    assert!(world.cables[second].wire.borrow().bytes < MB / 2);
}

/// Its log is stored and one of its files is gone, as in a project copied by hand.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_the_log_names_but_this_device_lost_is_fetched() {
    let mut world = World::new(2);
    let reg = modules::registry();
    let file = world.devices[0].add_file(b"solid".to_vec(), &reg);
    let first = world.connect(0, 1);
    world.run();
    world.cut(first);
    world.devices[1].disk.files.clear();
    world.restart(1);
    assert!(world.devices[1]
        .project()
        .missing_attachments()
        .contains(&file));
    let second = world.connect(0, 1);
    world.run();
    world.assert_alike();
    assert_eq!(world.messages(second), 8, "a request and the file");
    assert!(world.devices[1].disk.files.contains_key(&file));
}

/// Nobody connected has the file: the entry arrives without it, as it is at its sender, and
/// the device that finds the file later gives it to both.
#[wasm_bindgen_test(unsupported = test)]
fn an_entry_whose_file_its_sender_lost_arrives_without_it() {
    let mut world = World::new(3);
    let reg = modules::registry();
    let file = world.devices[0].add_file(b"solid".to_vec(), &reg);
    world.devices[0].save(&reg);
    let kept = world.devices[0].disk.files.clone();
    let entry = *world.devices[0].keys().last().unwrap();
    let cable = world.connect(0, 2);
    world.run();
    world.cut(cable);
    world.devices[0].disk.files.clear();
    world.restart(0);
    world.connect(0, 1);
    world.run();
    assert!(world.devices[1].keys().contains(&entry));
    assert!(world.devices[1]
        .project()
        .missing_attachments()
        .contains(&file));
    let reads = world.devices[1].disk.reads;
    for _ in 0..10 {
        world.pump(1, 0);
        world.pump(1, 1);
    }
    assert_eq!(
        world.devices[1].disk.reads, reads,
        "it is not looked for again"
    );
    assert_eq!(world.devices[2].disk.files, kept);
    world.connect(2, 1);
    world.connect(2, 0);
    world.run();
    world.assert_alike();
    assert_eq!(world.devices[1].project().missing_attachments().len(), 0);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_file_that_can_not_be_stored_keeps_its_entry_waiting() {
    let mut world = World::new(2);
    let reg = modules::registry();
    let file = world.devices[0].add_file(b"solid".to_vec(), &reg);
    world.devices[1].disk.full = true;
    let entry = *world.devices[0].keys().last().unwrap();
    let cable = world.connect(0, 1);
    world.run();
    let robin = &world.devices[1];
    assert!(!robin.keys().contains(&entry));
    let failed = |e: &Event| matches!(e, Event::FileNotStored(id, _) if *id == file);
    assert!(robin.events.iter().any(failed));
    let link = world.cables[cable].links[0];
    let alex = &world.devices[0];
    assert_eq!(alex.peer.waiting(link, alex.project()), [entry]);
    world.devices[1].disk.full = false;
    world.run();
    world.assert_alike();
}

/// `count` devices whose first added a file, which every other one has lost.
fn all_but_the_first_lost_it(count: u128) -> (World, AttachmentId) {
    let mut world = World::new(count);
    let reg = modules::registry();
    let file = world.devices[0].add_file(b"solid".to_vec(), &reg);
    world.devices[0].save(&reg);
    for device in 1..world.devices.len() {
        let cable = world.connect(0, device);
        world.run();
        world.cut(cable);
        world.devices[device].disk.files.clear();
        world.restart(device);
    }
    (world, file)
}

/// Robin asked the host for the file in vain, and stays connected as the host gets it from Alex.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_that_comes_to_a_peer_goes_to_who_asked_it_before() {
    let (mut world, file) = all_but_the_first_lost_it(3);
    let host = 1;
    world.connect(host, 2);
    world.run();
    assert!(world.devices[2].disk.files.is_empty());
    world.connect(host, 0);
    world.run();
    world.assert_alike();
    assert!(world.devices[2].disk.files.contains_key(&file));
}

/// The one who lost the file imports it once more: the entry brings it, to everyone.
#[wasm_bindgen_test(unsupported = test)]
fn a_lost_file_imported_again_arrives_with_its_entry() {
    let (mut world, file) = all_but_the_first_lost_it(4);
    let reg = modules::registry();
    let cable = world.connect(1, 2);
    world.connect(1, 3);
    world.run();
    assert_eq!(world.devices[2].add_file(b"solid".to_vec(), &reg), file);
    let entry = *world.devices[2].keys().last().unwrap();
    world.devices[2].save(&reg);
    while !world.devices[1].keys().contains(&entry) {
        world.pump(cable, 1);
        world.pump(cable, 0);
    }
    assert!(world.devices[1].disk.files.contains_key(&file));
    world.run();
    assert_eq!(world.devices[3].project().missing_attachments().len(), 0);
}

/// Alex answers no request, or with a byte now and then, and Sam has the file too.
#[wasm_bindgen_test(unsupported = test)]
fn a_peer_that_takes_too_long_does_not_hold_a_file_up() {
    for trickles in [false, true] {
        let mut world = World::new(3);
        let reg = modules::registry();
        let bytes = Rng(1).bytes(1000);
        let file = world.devices[0].add_file(bytes.clone(), &reg);
        world.devices[0].save(&reg);
        let entry = *world.devices[0].keys().last().unwrap();
        let cable = world.connect(0, 2);
        world.run();
        world.cut(cable);
        let slow = world.connect(0, 1);
        while world.wants(slow, 1).is_empty() {
            world.pump(slow, 0);
            world.pump(slow, 1);
        }
        let (_, request, _) = world.wants(slow, 1)[0];
        world.cables[slow].wire.borrow_mut().to[0].clear();
        let quick = world.connect(2, 1);
        let mut seconds = 0;
        while !world.devices[1].keys().contains(&entry) {
            if trickles {
                let at = seconds as usize;
                let part = piece(file, request, at as u64, 1000, &bytes[at..=at]);
                let wire = &mut world.cables[slow].wire.borrow_mut().to[1];
                wire.push_back((Channel::Reliable, part));
            }
            seconds += 1;
            world.now += 1000;
            for _ in 0..4 {
                world.pump(slow, 1);
                world.pump(quick, 0);
                world.pump(quick, 1);
            }
            assert!(seconds < 30);
        }
        assert!(seconds >= 20, "after {seconds} s");
        let to = &world.cables[slow].wire.borrow().to[0];
        assert!(to.iter().any(|(_, frame)| frame[1] == ENOUGH));
        assert!(world.cables[slow].errors.iter().all(Option::is_none));
    }
}

/// Both peers that have the file are too slow, and it still arrives.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_only_slow_peers_have_arrives() {
    let mut world = World::new(3);
    let reg = modules::registry();
    world.devices[0].add_file(Rng(1).bytes(2 * MB), &reg);
    world.devices[0].save(&reg);
    let cable = world.connect(0, 2);
    world.run();
    world.cut(cable);
    let cables = [world.connect(0, 1), world.connect(2, 1)];
    for cable in cables {
        world.cables[cable].wire.borrow_mut().room = Some(1);
    }
    let mut seconds = 0;
    while world.devices[1].project().attachments().count() == 0 {
        seconds += 2;
        world.now += 2000;
        for cable in cables {
            world.pump(cable, 0);
            world.pump(cable, 1);
        }
        assert!(seconds < 600);
    }
    world.run();
    world.assert_alike();
}

/// A peer that had begun a file and is gone does not keep others from giving it.
#[wasm_bindgen_test(unsupported = test)]
fn another_peer_gives_a_file_anew() {
    let mut world = World::new(3);
    let reg = modules::registry();
    let file = world.devices[0].add_file(Rng(1).bytes(MB), &reg);
    world.devices[0].save(&reg);
    let cable = world.connect(0, 2);
    world.run();
    world.cut(cable);
    let first = world.connect(0, 1);
    world.cables[first].wire.borrow_mut().room = Some(1);
    while world.cables[first].wire.borrow().bytes < MB / 2 {
        world.pump(first, 0);
        world.pump(first, 1);
    }
    world.cut(first);
    let second = world.connect(2, 1);
    while world.wants(second, 1).is_empty() {
        world.pump(second, 0);
        world.pump(second, 1);
    }
    assert_eq!(world.wants(second, 1)[0].2, 0);
    world.run();
    assert!(world.devices[1].disk.files.contains_key(&file));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_piece_of_a_file_takes_one_frame() {
    let mut world = World::new(2);
    let reg = modules::registry();
    world.connect(0, 1);
    world.run();
    let before = world.messages(0);
    world.devices[0].add_file(Rng(1).bytes(4 * MB), &reg);
    world.run();
    // The entry, what became of it on either side, and the request.
    let pieces = (4 * MB).div_ceil(65_000);
    assert!(world.messages(0) - before <= pieces + 4);
}

/// Alex sent part of the file late, after Sam was asked, and is asked again as Sam says nothing.
/// What still comes of the first request does not fit the second, and Alex is not blamed.
#[wasm_bindgen_test(unsupported = test)]
fn late_pieces_of_a_request_given_up_do_no_harm() {
    let mut world = World::new(3);
    let reg = modules::registry();
    let bytes = Rng(1).bytes(1000);
    let file = world.devices[0].add_file(bytes.clone(), &reg);
    world.devices[0].save(&reg);
    let entry = *world.devices[0].keys().last().unwrap();
    let cable = world.connect(0, 2);
    world.run();
    world.cut(cable);
    let cables = [world.connect(0, 1), world.connect(2, 1)];
    let mut requests = Vec::new();
    // Nobody reads the requests, which go to Alex, Sam and Alex.
    for cable in [cables[0], cables[1], cables[0]] {
        while world.wants(cable, 1).is_empty() {
            for cable in cables {
                let quiet = !world.wants(cable, 1).is_empty();
                if !quiet {
                    world.pump(cable, 0);
                }
                world.pump(cable, 1);
            }
            world.now += 1000;
        }
        requests.push(world.wants(cable, 1)[0].1);
        world.cables[cable].wire.borrow_mut().to[0].clear();
    }
    assert!(requests.is_sorted());
    for (request, at) in [(0, 500), (2, 0), (0, 0), (2, 500)] {
        let part = piece(
            file,
            requests[request],
            at,
            1000,
            &bytes[at as usize..][..500],
        );
        let wire = &mut world.cables[cables[0]].wire.borrow_mut().to[1];
        wire.push_back((Channel::Reliable, part));
    }
    world.pump(cables[0], 1);
    assert!(world.cables[cables[0]].errors[1].is_none());
    assert!(world.devices[1].keys().contains(&entry));
}

/// Entries of the first device's project that name files nobody has, more than one pump looks at,
/// and one that only the first device has.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_arrives_beside_any_number_nobody_has() {
    let mut world = World::new(2);
    let reg = modules::registry();
    let last = *world.devices[0].keys().last().unwrap();
    let real = AttachmentId::of(b"real");
    let nobody = |n: u64| AttachmentId::of(&n.to_le_bytes());
    let naming = |files: Vec<AttachmentId>| {
        let key = LogKey {
            lamport: last.lamport + 1,
            session: SessionId::new(),
        };
        let changes = files.into_iter().map(Change::AddAttachment).collect();
        LogEntry::new(key, 0, None, Some(vec![last]), LogPayload::Changes(changes))
    };
    // The real one comes last of all.
    let many = (0..).map(nobody).filter(|file| *file < real).take(5000);
    let many: Vec<AttachmentId> = many.collect();
    let mut entries: Vec<LogEntry> = many.chunks(3000).map(|c| naming(c.to_vec())).collect();
    entries.push(naming(vec![real]));
    for device in &mut world.devices {
        let _ = device.part.project.receive(&entries, &reg);
        device.save(&reg);
    }
    world.devices[0].disk.files.insert(real, b"real".to_vec());
    world.devices[0].part.project.note_given([real]);
    let cable = world.connect(0, 1);
    world.pump(cable, 1);
    let first = world.devices[1].disk.reads;
    assert!(first <= 4096, "one call looks at a part, {first}");
    world.run();
    assert_eq!(world.devices[1].disk.files[&real], b"real");
    assert_eq!(world.devices[1].project().missing_attachments().len(), 5000);
    let (robin, link) = (&world.devices[1], world.cables[cable].links[1]);
    assert!(
        robin.peer.has_all(link),
        "nobody waits for what never comes"
    );
    let reads = world.devices[1].disk.reads;
    assert!(reads < 2 * 5001, "{reads}");
}

/// A world where Alex has a file, and Robin asks two others and then Alex for it, who are pumped
/// in that order. The others say nothing of it on their own.
fn asked_before_alex(size: usize) -> (World, AttachmentId, [usize; 3]) {
    let mut world = World::new(4);
    let reg = modules::registry();
    let bytes = Rng(1).bytes(size);
    let file = world.devices[0].add_file(bytes, &reg);
    world.devices[0].save(&reg);
    // Everybody has the entry, and only Alex the file.
    for device in 1..4 {
        let cable = world.connect(0, device);
        world.run();
        world.cut(cable);
        world.devices[device].disk.files.clear();
        world.restart(device);
    }
    let cables = [2, 3, 0].map(|device| world.connect(device, 1));
    (world, file, cables)
}

/// Says that the peer at the other end of `cable` has `file`, or lacks it.
fn say(world: &World, cable: usize, kind: u8, file: AttachmentId) {
    let wire = &mut world.cables[cable].wire.borrow_mut().to[1];
    wire.push_back((Channel::Reliable, message(kind, &json!(file))));
}

/// The peer at the other end of `cable` takes requests, and its answers never leave.
fn hush(world: &mut World, cable: usize) {
    world.pump(cable, 0);
    let to = &mut world.cables[cable].wire.borrow_mut().to[1];
    to.retain(|(_, frame)| frame[1] != LACKS);
}

/// Two peers take requests and never answer, and are always pumped before Alex.
#[wasm_bindgen_test(unsupported = test)]
fn silent_peers_do_not_pass_a_file_between_them() {
    let (mut world, file, [m1, m2, alex]) = asked_before_alex(1000);
    let mut seconds = 0;
    while world.devices[1].project().attachment(file).is_none() {
        for silent in [m1, m2] {
            hush(&mut world, silent);
        }
        for cable in [m1, m2, alex] {
            world.pump(cable, 1);
        }
        world.pump(alex, 0);
        world.now += 1000;
        seconds += 1;
        assert!(seconds < 60, "each silent peer costs its 20 s once");
    }
    assert!(seconds >= 40, "both were asked before, {seconds} s");
}

/// Alex connects anew while one of the others had the file asked of it and the other is not heard
/// of, as when it is busy.
#[wasm_bindgen_test(unsupported = test)]
fn a_peer_that_does_not_ask_in_its_turn_is_not_waited_for_long() {
    let (mut world, file, [silent, busy, alex]) = asked_before_alex(3 * MB);
    let open = |world: &mut World, cable: usize| {
        for _ in 0..4 {
            hush(world, cable);
            world.pump(cable, 1);
        }
    };
    open(&mut world, silent);
    world.now += 21_000;
    world.cables[alex].wire.borrow_mut().room = Some(1);
    open(&mut world, alex);
    open(&mut world, busy);
    world.cut(alex);
    assert!(world.devices[1].project().attachment(file).is_none());
    let alex = world.connect(0, 1);
    let mut seconds = 0;
    while world.devices[1].project().attachment(file).is_none() {
        world.pump(alex, 0);
        world.pump(alex, 1);
        world.now += 1000;
        seconds += 1;
        assert!(seconds < 60);
    }
}

/// Alex loses the connection again and again, and the others have only said that they lack the
/// file.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_carries_on_at_once_beside_peers_that_lack_it() {
    let (mut world, file, [_, _, mut alex]) = asked_before_alex(3 * MB);
    let mut losses = 0;
    while world.devices[1].project().attachment(file).is_none() {
        world.cables[alex].wire.borrow_mut().left = Some(20);
        world.cables[alex].wire.borrow_mut().room = Some(1);
        world.run();
        world.cut(alex);
        alex = world.connect(0, 1);
        losses += 1;
        assert!(losses < 50);
    }
    assert!(losses > 3, "{losses}");
    assert!(world.now < 20_000, "{}", world.now);
}

/// What a peer does that is asked for a file and never gives it.
#[derive(Clone, Copy, Debug)]
enum Lie {
    /// It says it lacks the file, and then that it has it.
    Alternates,
    ConnectsAgain,
    /// As before, with the new connection open before the old one ends.
    ConnectsBefore,
}

/// A lying peer beside Alex, who has the file and is slow.
#[wasm_bindgen_test(unsupported = test)]
fn a_lying_peer_does_not_keep_a_slow_one_from_giving_a_file() {
    for lie in [Lie::Alternates, Lie::ConnectsAgain, Lie::ConnectsBefore] {
        let (mut world, file, [mut liar, other, alex]) = asked_before_alex(3 * MB);
        world.cut(other);
        world.cables[alex].wire.borrow_mut().room = Some(1);
        let mut seconds = 0;
        let mut asked = 0;
        while world.devices[1].project().attachment(file).is_none() {
            world.pump(liar, 0);
            world.pump(liar, 1);
            if !world.wants(liar, 1).is_empty() {
                asked += 1;
                match lie {
                    Lie::Alternates => {
                        world.cables[liar].wire.borrow_mut().to[0].clear();
                        say(&world, liar, LACKS, file);
                        say(&world, liar, HAVE, file);
                    }
                    Lie::ConnectsAgain => {
                        world.cut(liar);
                        liar = world.connect(2, 1);
                    }
                    Lie::ConnectsBefore => {
                        let next = world.connect(2, 1);
                        for _ in 0..4 {
                            world.pump(next, 0);
                            world.pump(next, 1);
                        }
                        world.cut(liar);
                        liar = next;
                    }
                }
            }
            world.pump(alex, 1);
            if seconds % 2 == 0 {
                world.pump(alex, 0);
            }
            world.now += 1000;
            seconds += 1;
            assert!(seconds < 3600, "{lie:?}, asked {asked} times");
        }
        assert!(asked > 1, "{lie:?}, asked {asked} times");
        assert!(world.cables[alex].errors.iter().all(Option::is_none));
    }
}

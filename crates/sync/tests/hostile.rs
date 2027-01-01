//! What a broken or hostile peer sends ends its connection at most: nothing of it panics, takes
//! more memory than its bounds or changes the project, and an honest peer still gets everything.

mod common;

use common::messages::{
    frames, message, packed, piece, wants, ENOUGH, ENTRIES, HAVE, HELLO, LACKS, PIECE, STATUS,
    SUMMARY, UNSAVED, WANT, WELCOME,
};
use common::{large_changes, Rng, World};
use project::{AttachmentId, Change, LogEntry, LogKey, LogPayload, SessionId};
use serde_json::{json, Value};
use sync::{Channel, LinkError, MAX_FRAME};
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

fn want(id: AttachmentId) -> Vec<u8> {
    message(WANT, &json!({"id": id, "request": 1, "offset": 0}))
}

/// Frames of one message that goes on.
fn endless(kind: u8, frames: usize) -> Vec<Vec<u8>> {
    let mut first = vec![1; MAX_FRAME];
    first[1] = kind;
    let mut all = vec![first];
    all.resize(frames, vec![1; MAX_FRAME]);
    all
}

/// A message showing the JSON `value` unsaved.
fn shows(value: &str) -> Vec<u8> {
    let id = Uuid::from_u128(9);
    let json = format!(r#"{{"origin":"{id}","slot":"{id}","number":1,"value":{value}}}"#);
    packed(UNSAVED, json.as_bytes())
}

/// Two devices at rest, the second about to break the rules on cable 0.
fn connected() -> World {
    let mut world = World::new(3);
    world.connect(0, 1);
    world.run();
    world
}

/// Gives the first device `frames` as from the second, telling how its connection ended.
fn give(world: &mut World, channel: Channel, frames: Vec<Vec<u8>>) -> Option<LinkError> {
    let frames = frames.into_iter().map(|frame| (channel, frame));
    world.cables[0].wire.borrow_mut().to[0].extend(frames);
    for _ in 0..2000 {
        world.pump(0, 0);
    }
    world.cables[0].errors[0].take()
}

/// The first device still has `before` and shares it with a new peer.
fn assert_unharmed(world: &mut World, before: &[LogKey]) {
    assert_eq!(world.devices[0].keys(), before);
    assert_eq!(world.devices[0].project().waiting().count(), 0);
    world.cables[0].errors = [
        Some(sync::Disconnected.into()),
        Some(sync::Disconnected.into()),
    ];
    let new = world.connect(0, 2);
    world.run();
    let keys = world.devices[2].keys();
    assert!(before.iter().all(|key| keys.contains(key)));
    assert_eq!(world.devices[0].keys(), keys);
    assert!(world.cables[new].errors.iter().all(Option::is_none));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_message_that_breaks_the_rules_ends_the_connection() {
    let session = Uuid::from_u128(5);
    let unknown = AttachmentId::of(b"unknown");
    let spaces = vec![b' '; 40 << 20];
    let runs = |runs: Value| json!({ "stored": { session.to_string(): runs } });
    let cases: Vec<(&str, Vec<Vec<u8>>)> = vec![
        ("no bytes", vec![vec![]]),
        ("a frame without a message", vec![vec![0]]),
        ("a frame of no kind", vec![vec![2, STATUS]]),
        ("a message of no kind", vec![message(99, &json!(null))]),
        (
            "a long frame",
            vec![[vec![0, STATUS], vec![1; MAX_FRAME]].concat()],
        ),
        ("a message without an end", vec![vec![1; MAX_FRAME]; 600]),
        ("entries without an end", endless(ENTRIES, 600)),
        ("a request longer than any", endless(WANT, 2)),
        (
            "bytes that do not inflate",
            vec![vec![0, STATUS, 0xff, 0xff, 0xff]],
        ),
        (
            "a few bytes that inflate to many",
            vec![packed(ENTRIES, &spaces)],
        ),
        ("no entries", vec![message(ENTRIES, &json!([]))]),
        ("half a value", vec![shows("[1,")]),
        ("a value that is no JSON", vec![shows("draft")]),
        (
            "JSON of another shape",
            vec![message(STATUS, &json!([1, 2]))],
        ),
        (
            "an entry of another shape",
            vec![message(ENTRIES, &json!([{"key": 1}]))],
        ),
        (
            "the first message again",
            vec![[vec![0, 0], b"{}".to_vec()].concat()],
        ),
        (
            "the summary again",
            vec![message(
                SUMMARY,
                &json!({"stored": {}, "held": {}, "refused": {}, "files": 0}),
            )],
        ),
        (
            "runs out of order",
            vec![message(STATUS, &runs(json!([[5, 6], [1, 2]])))],
        ),
        (
            "a run that ends before it starts",
            vec![message(STATUS, &runs(json!([[5, 4]])))],
        ),
        (
            "the head of a piece cut short",
            vec![vec![0, PIECE, 1, 2, 3]],
        ),
    ];
    for (name, frames) in cases {
        let mut world = connected();
        let before = world.devices[0].keys();
        let end = give(&mut world, Channel::Reliable, frames);
        assert!(end.is_some(), "{name}");
        assert!(!matches!(end, Some(LinkError::Disconnected(_))), "{name}");
        assert_unharmed(&mut world, &before);
    }

    // What means nothing here is passed over.
    let harmless: Vec<(&str, Vec<u8>)> = vec![
        (
            "every entry there could be",
            message(STATUS, &runs(json!([[0, u64::MAX]]))),
        ),
        (
            "an entry never sent let go",
            message(STATUS, &json!({"gone": [[4, session]]})),
        ),
        ("a piece nobody asked for", piece(unknown, 1, 0, 3, b"abc")),
        ("a file nobody lacks", message(HAVE, &json!(unknown))),
        ("the end of no request", message(ENOUGH, &json!(unknown))),
        ("a file nobody asked for", message(LACKS, &json!(unknown))),
        ("a file the project does not name", want(unknown)),
    ];
    for (name, frame) in harmless {
        let mut world = connected();
        let before = world.devices[0].keys();
        let end = give(&mut world, Channel::Reliable, vec![frame]);
        assert!(end.is_none(), "{name}: {end:?}");
        assert_unharmed(&mut world, &before);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_change_does_not_come_by_the_unsaved_channel() {
    let mut world = connected();
    let before = world.devices[0].keys();
    let entries = message(ENTRIES, &json!([]));
    let end = give(&mut world, Channel::Unsaved, vec![entries]);
    assert!(matches!(end, Some(LinkError::Broken(_))), "{end:?}");
    assert_unharmed(&mut world, &before);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_file_is_only_given_to_who_shares_a_project_naming_it() {
    let mut world = connected();
    // It is on the device, of another project.
    let other = AttachmentId::of(b"other project");
    let files = &mut world.devices[0].disk.files;
    files.insert(other, b"other project".to_vec());
    let end = give(&mut world, Channel::Reliable, vec![want(other)]);
    assert!(end.is_none());
    let answer = world.cables[0].wire.borrow_mut().to[1].pop_back().unwrap();
    assert_eq!(answer.1, message(LACKS, &json!(other)));
}

#[wasm_bindgen_test(unsupported = test)]
fn wrong_bytes_of_a_file_are_not_stored() {
    let reg = modules::registry();
    let bytes = Rng(3).bytes(1000);
    for (name, wrong) in [
        ("other bytes", vec![7; 1000]),
        ("no bytes", vec![]),
        ("too many", vec![7; 1001]),
    ] {
        let mut world = connected();
        let before = world.devices[0].keys();
        let file = world.devices[1].add_file(bytes.clone(), &reg);
        world.devices[1].save(&reg);
        world.pump(0, 1);
        world.pump(0, 0);
        // The first device asked for the file, and gets something else.
        let request = take_request(&mut world, file);
        let end = give(
            &mut world,
            Channel::Reliable,
            vec![piece(file, request, 0, 1000, &wrong)],
        );
        assert!(matches!(end, Some(LinkError::Broken(_))), "{name}: {end:?}");
        assert!(world.devices[0].disk.files.is_empty(), "{name}");
        assert_eq!(world.devices[0].keys(), before);
        // An honest connection brings it.
        world.cables[0].errors = [
            Some(sync::Disconnected.into()),
            Some(sync::Disconnected.into()),
        ];
        world.connect(0, 1);
        world.run();
        assert_eq!(world.devices[0].disk.files[&file], bytes);
        assert_eq!(world.devices[0].keys(), world.devices[1].keys());
    }
}

/// The number of the first device's request for `file`, which the second never sees.
fn take_request(world: &mut World, file: AttachmentId) -> u64 {
    let wants = world.wants(0, 0);
    world.cables[0].wire.borrow_mut().to[1].clear();
    assert_eq!(wants.len(), 1);
    assert_eq!((wants[0].0, wants[0].2), (file, 0));
    wants[0].1
}

/// One peer sends a part of a file wrong and leaves. The next one is honest, whether it calls
/// itself the same or not, and gives all of it without being blamed.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_begun_wrong_is_fetched_again_from_the_start() {
    let reg = modules::registry();
    let bytes = Rng(3).bytes(1000);
    for honest in [1, 2] {
        for (part, total) in [(500, 1000), (1000, 2000), (2000, 3000), (1000, 1 << 30)] {
            let mut world = connected();
            let file = world.devices[1].add_file(bytes.clone(), &reg);
            world.devices[1].save(&reg);
            world.connect(1, 2);
            for _ in 0..8 {
                world.pump(1, 0);
                world.pump(1, 1);
            }
            assert!(world.devices[2].disk.files.contains_key(&file));
            world.devices[2].save(&reg);
            world.pump(0, 1);
            world.pump(0, 0);
            let request = take_request(&mut world, file);
            let wrong = piece(file, request, 0, total, &vec![7; part]);
            assert!(give(&mut world, Channel::Reliable, vec![wrong]).is_none());
            world.cut(0);
            let cable = world.connect(0, honest);
            world.run();
            let name = format!("{part} of {total}, then device {honest}");
            assert!(
                world.cables[cable].errors.iter().all(Option::is_none),
                "{name}"
            );
            assert_eq!(world.devices[0].disk.files[&file], bytes, "{name}");
        }
    }
}

/// The parts do not fit, or another file's bytes come in between.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_that_grows_past_its_length_ends_the_connection() {
    let reg = modules::registry();
    let part = vec![7; 600];
    let cases: [(&str, [(u64, u64); 2]); 3] = [
        ("past its end", [(0, 1000), (600, 1000)]),
        ("of another length", [(0, 1000), (600, 5000)]),
        ("with a gap", [(0, 5000), (700, 5000)]),
    ];
    for (name, pieces) in cases {
        let mut world = connected();
        let file = world.devices[1].add_file(Rng(3).bytes(1000), &reg);
        world.devices[1].save(&reg);
        world.pump(0, 1);
        world.pump(0, 0);
        let request = take_request(&mut world, file);
        let pieces = pieces.map(|(at, total)| piece(file, request, at, total, &part));
        let end = give(&mut world, Channel::Reliable, pieces.to_vec());
        assert!(matches!(end, Some(LinkError::Broken(_))), "{name}: {end:?}");
        // Nothing of it is left to go on with.
        world.cut(0);
        let cable = world.connect(0, 1);
        while world.wants(cable, 0).is_empty() {
            world.pump(cable, 1);
            world.pump(cable, 0);
        }
        assert_eq!(world.wants(cable, 0)[0].2, 0, "{name}");
        world.run();
        assert_eq!(world.devices[0].keys(), world.devices[1].keys());
    }
}

/// An entry of the second device's project adding `files`, one clock after its last.
fn adding(world: &World, files: Vec<AttachmentId>) -> LogEntry {
    let last = *world.devices[1].keys().last().unwrap();
    let key = LogKey {
        lamport: last.lamport + 1,
        session: SessionId::new(),
    };
    let changes = files.into_iter().map(Change::AddAttachment).collect();
    LogEntry::new(key, 0, None, Some(vec![last]), LogPayload::Changes(changes))
}

#[wasm_bindgen_test(unsupported = test)]
fn a_peer_holds_no_more_files_of_another_than_allowed() {
    let id = |n: u64| AttachmentId::of(&n.to_le_bytes());
    let mut world = connected();
    let before = world.devices[0].keys();
    let entry = adding(&world, (0..5000).map(id).collect());
    let entries = frames(ENTRIES, &json!([entry]));
    let end = give(&mut world, Channel::Reliable, entries);
    assert!(matches!(end, Some(LinkError::Broken(_))), "{end:?}");
    assert_unharmed(&mut world, &before);

    // Two files of one change that take more than allowed together, of which the start is here.
    let mut world = connected();
    let entry = adding(&world, (0..200).map(id).collect());
    let key = entry.key();
    let entries = message(ENTRIES, &json!([entry]));
    assert!(give(&mut world, Channel::Reliable, vec![entries]).is_none());
    let wants = world.wants(0, 0);
    assert_eq!(wants.len(), 64, "not all at once");
    let long = |(file, request, _): (AttachmentId, u64, u64)| {
        piece(file, request, 0, 600 << 20, &[7; 100])
    };
    let end = give(&mut world, Channel::Reliable, vec![long(wants[0])]);
    assert!(end.is_none());
    assert!(!world.devices[0].keys().contains(&key));
    let end = give(&mut world, Channel::Reliable, vec![long(wants[1])]);
    assert!(end.is_none(), "{end:?}");
    // The change goes on without them, and the second one waits for the first.
    assert!(world.devices[0].keys().contains(&key));
    let (file, request, _) = wants[1];
    let end = give(
        &mut world,
        Channel::Reliable,
        vec![piece(file, request, 100, 600 << 20, &[7; 100])],
    );
    assert!(end.is_none(), "{end:?}");

    // One that asks for more than it may.
    let mut world = connected();
    let before = world.devices[0].keys();
    let wants = (0..65).map(|n| want(id(n))).collect();
    let end = give(&mut world, Channel::Reliable, wants);
    assert!(matches!(end, Some(LinkError::Broken(_))), "{end:?}");
    assert_unharmed(&mut world, &before);
}

/// Two files that would take more than allowed together: the second is given up and asked for
/// again once the first is out of the way, and nobody is blamed.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_there_is_no_room_for_yet_is_asked_for_later() {
    let reg = modules::registry();
    let mut world = World::new(3);
    let [first, second] = [b"first", b"other"].map(|bytes| AttachmentId::of(bytes));
    let entry = adding(&world, vec![first, second]);
    let _ = world.devices[0].part.project.receive(&[entry], &reg);
    world.devices[0].save(&reg);
    let cables = [1, 2].map(|device| world.connect(0, device));
    let other = cables[1];
    world.run();
    let say = |world: &mut World, cable: usize, frame| {
        let wire = &mut world.cables[cable].wire.borrow_mut().to[0];
        wire.push_back((Channel::Reliable, frame));
    };
    // Takes what the first device sent on a cable.
    let told = |world: &World, cable: usize| {
        let sent = std::mem::take(&mut world.cables[cable].wire.borrow_mut().to[1]);
        sent.into_iter().map(|(_, frame)| frame).collect::<Vec<_>>()
    };
    // Both others lack them, until they say otherwise.
    for (cable, file) in [(0, first), (0, second), (other, first)] {
        say(&mut world, cable, message(HAVE, &json!(file)));
    }
    world.pump(0, 0);
    world.pump(other, 0);
    let asked = wants(&told(&world, 0));
    assert_eq!(asked.len(), 2);
    let long = |of: AttachmentId, bytes: &[u8]| {
        let (_, request, _) = *asked.iter().find(|(id, _, _)| *id == of).unwrap();
        piece(of, request, 0, 600 << 20, bytes)
    };
    say(&mut world, 0, long(first, &[7; 100]));
    say(&mut world, 0, long(second, &[7; 100]));
    world.pump(0, 0);
    world.pump(0, 0);
    let sent = told(&world, 0);
    assert!(sent.contains(&message(ENOUGH, &json!(second))));
    assert_eq!(wants(&sent), [], "there is no room for it");
    // The first one is late and fetched elsewhere.
    world.now += 41_000;
    world.pump(other, 0);
    assert_eq!(wants(&told(&world, other))[0].0, first);
    world.pump(0, 0);
    let sent = wants(&told(&world, 0));
    assert_eq!(sent.iter().map(|w| w.0).collect::<Vec<_>>(), [second]);
    assert!(world.cables[0].errors[0].is_none());
}

/// The project refuses the entry once its file is here, since its clock leaves a gap.
#[wasm_bindgen_test(unsupported = test)]
fn the_files_of_a_refused_entry_go() {
    let mut world = connected();
    let before = world.devices[0].keys();
    let bytes = b"nobody names this".to_vec();
    let file = AttachmentId::of(&bytes);
    let sound = adding(&world, vec![file]);
    let key = LogKey {
        lamport: sound.key().lamport + 5,
        session: sound.key().session,
    };
    let payload = LogPayload::Changes(vec![Change::AddAttachment(file)]);
    let seen = sound.seen().map(<[_]>::to_vec);
    let entry = LogEntry::new(key, 0, None, seen, payload);
    let entries = message(ENTRIES, &json!([entry]));
    let wire = std::rc::Rc::clone(&world.cables[0].wire);
    wire.borrow_mut().to[0].push_back((Channel::Reliable, entries));
    world.pump(0, 0);
    let request = take_request(&mut world, file);
    let end = give(
        &mut world,
        Channel::Reliable,
        vec![piece(file, request, 0, bytes.len() as u64, &bytes)],
    );
    assert!(end.is_none(), "{end:?}");
    assert_eq!(world.devices[0].project().refused(), [key]);
    assert!(world.devices[0].disk.files.is_empty());
    assert_unharmed(&mut world, &before);
}

/// Two files of an entry come, then their peer leaves for good.
#[wasm_bindgen_test(unsupported = test)]
fn the_files_of_a_peer_that_left_go_after_a_while() {
    let reg = modules::registry();
    let mut world = connected();
    let file = world.devices[1].add_file(Rng(3).bytes(1000), &reg);
    world.devices[1].save(&reg);
    // Its entry never joins the log, since the device can not store the second file.
    let entry = adding(&world, vec![file, AttachmentId::of(b"never")]);
    let entries = message(ENTRIES, &json!([entry]));
    let wire = std::rc::Rc::clone(&world.cables[0].wire);
    wire.borrow_mut().to[0].push_back((Channel::Reliable, entries));
    world.pump(0, 0);
    let (_, request, _) = *(world.wants(0, 0).iter())
        .find(|(id, _, _)| *id == file)
        .unwrap();
    let whole = piece(file, request, 0, 1000, &Rng(3).bytes(1000));
    assert!(give(&mut world, Channel::Reliable, vec![whole]).is_none());
    assert!(world.devices[0].disk.files.contains_key(&file));
    world.cut(0);
    let cable = world.connect(0, 2);
    for (minutes, kept) in [(9, true), (2, false)] {
        world.now += minutes * 60_000;
        world.pump(cable, 0);
        assert_eq!(world.devices[0].disk.files.contains_key(&file), kept);
    }
}

/// Nothing but its versions, and then its project, is read of a peer this one did not let in.
#[wasm_bindgen_test(unsupported = test)]
fn a_peer_not_let_in_can_only_name_its_project() {
    let empty = json!({"stored": {}, "held": {}, "refused": {}, "files": 0});
    let welcome = json!({
        "project": Uuid::from_u128(1), "root": Uuid::from_u128(2), "peer": Uuid::from_u128(3),
    });
    let long = |kind: u8, bytes: usize| vec![[vec![0, kind], vec![b' '; bytes]].concat()];
    let first: Vec<(&str, Vec<Vec<u8>>)> = vec![
        ("long versions", long(HELLO, 20_000)),
        ("versions of two frames", endless(HELLO, 1)),
        (
            "a project before its versions",
            vec![message(WELCOME, &welcome)],
        ),
        ("entries at once", endless(ENTRIES, 1)),
    ];
    let second: Vec<(&str, Vec<Vec<u8>>)> = vec![
        ("a long project", long(WELCOME, 5_000)),
        (
            "a project that inflates",
            vec![packed(WELCOME, &[b' '; 50_000])],
        ),
        ("its versions again", long(HELLO, 10)),
        ("a summary", vec![message(SUMMARY, &empty)]),
        ("entries", endless(ENTRIES, 1)),
        ("a value", vec![message(UNSAVED, &json!(1))]),
    ];
    let third: Vec<(&str, Vec<Vec<u8>>)> = vec![
        ("a summary too early", endless(SUMMARY, 1)),
        ("its project again", vec![message(WELCOME, &welcome)]),
    ];
    for (step, cases) in [first, second, third].into_iter().enumerate() {
        for (name, frames) in cases {
            let mut world = World::new(3);
            let before = world.devices[0].keys();
            let cable = world.connect(0, 1);
            // The first device was asked and did not answer yet.
            world.cables[cable].links[0] = world.devices[0].peer.connect();
            if step > 0 {
                world.pump(cable, 1);
                world.pump(cable, 0);
            }
            if step > 1 {
                world.pump(cable, 1);
                world.pump(cable, 0);
            }
            let end = give(&mut world, Channel::Reliable, frames);
            assert!(matches!(end, Some(LinkError::Read(_))), "{name}: {end:?}");
            assert_unharmed(&mut world, &before);
        }
    }
}

/// Entries that wait for a file the peer never gives, far more than it may send unanswered.
#[wasm_bindgen_test(unsupported = test)]
fn a_peer_that_does_not_wait_for_answers_is_cut_off() {
    let reg = modules::registry();
    let mut world = connected();
    let before = world.devices[0].keys();
    world.devices[1].add_file(vec![1; 1000], &reg);
    let first = world.devices[1].project().log().last().unwrap().clone();
    let large = |clock: u64| {
        let key = LogKey {
            lamport: first.key().lamport + clock,
            session: SessionId::new(),
        };
        let payload = LogPayload::Changes(large_changes(1 << 10));
        LogEntry::new(key, 0, None, Some(vec![first.key()]), payload)
    };
    let entries = std::iter::once(first.clone()).chain((1..40).map(large));
    let frames = entries.map(|entry| message(ENTRIES, &json!([entry])));
    let end = give(&mut world, Channel::Reliable, frames.collect());
    assert!(matches!(end, Some(LinkError::Broken(_))), "{end:?}");
    assert_unharmed(&mut world, &before);
}

#[wasm_bindgen_test(unsupported = test)]
fn unsaved_values_take_no_more_than_their_share() {
    let mut world = connected();
    let origin = Uuid::from_u128(9);
    let value = |slot: u128, value: Value| {
        let slot = Uuid::from_u128(slot);
        message(
            UNSAVED,
            &json!({"origin": origin, "slot": slot, "number": 1, "value": value}),
        )
    };
    let many = (0..5000)
        .map(|slot| value(slot, json!(slot.to_string())))
        .collect();
    assert!(give(&mut world, Channel::Unsaved, many).is_none());
    assert_eq!(world.devices[0].peer.unsaved().count(), 1024);

    let mut world = connected();
    let large = json!("a".repeat(1 << 20));
    let many = (0..40).map(|slot| value(slot, large.clone())).collect();
    assert!(give(&mut world, Channel::Reliable, many).is_none());
    assert_eq!(world.devices[0].peer.unsaved().count(), 15);
}

/// Valid JSON that does not parse as any value is text like any other until it is read.
#[wasm_bindgen_test(unsupported = test)]
fn a_shown_value_that_does_not_parse_does_no_harm() {
    let deep = ["[".repeat(200), "]".repeat(200)].concat();
    for json in ["1e999", r#""\ud800""#, &deep] {
        let mut world = connected();
        let before = world.devices[0].keys();
        let ended = give(&mut world, Channel::Reliable, vec![shows(json)]);
        assert!(ended.is_none(), "{json}: {ended:?}");
        let shown: Vec<&str> = world.devices[0].peer.unsaved().map(|v| v.json).collect();
        assert_eq!(shown, [json]);
        assert!(serde_json::from_str::<Value>(json).is_err());
        assert_unharmed(&mut world, &before);
    }
}

/// The transport breaks its promise: it drops, repeats and swaps frames. The connection may end,
/// but what arrives is never wrong, and the next honest one brings the rest.
#[wasm_bindgen_test(unsupported = test)]
fn frames_lost_repeated_and_swapped_never_make_a_wrong_project() {
    let reg = modules::registry();
    let mut ended = 0;
    for seed in 0..if cfg!(target_arch = "wasm32") { 10 } else { 60 } {
        let rng = &mut Rng(seed);
        let mut world = World::new(2);
        for device in [0, 1] {
            for _ in 0..3 {
                let bytes = rng.bytes(150_000);
                world.devices[device].add_file(bytes, &reg);
                let depth = common::peers::depth(f64::from(u8::try_from(rng.below(90)).unwrap()));
                world.devices[device].part.commit(&reg, depth);
            }
            world.devices[device].save(&reg);
        }
        let cable = world.connect(0, 1);
        for _ in 0..60 {
            world.pump(cable, 0);
            world.pump(cable, 1);
            let wire = &mut world.cables[cable].wire.borrow_mut().to;
            for way in wire {
                if way.is_empty() || !rng.chance(30) {
                    continue;
                }
                let at = rng.below(way.len());
                match rng.below(3) {
                    0 => drop(way.remove(at)),
                    1 => way.insert(at, way[at].clone()),
                    _ => way.swap(0, at),
                }
            }
        }
        ended += usize::from(world.cables[cable].errors.iter().any(Option::is_some));
        world.cut(cable);
        world.connect(0, 1);
        world.run();
        world.assert_alike();
        assert_eq!(world.devices[0].disk.files.len(), 6, "seed {seed}");
    }
    assert!(ended > 0);
}

/// Bytes changed anywhere in an honest exchange: whatever still reads, nothing panics or hangs.
#[wasm_bindgen_test(unsupported = test)]
fn changed_bytes_do_no_harm() {
    let reg = modules::registry();
    let mut ended = 0;
    let seeds = if cfg!(target_arch = "wasm32") {
        20
    } else {
        300
    };
    for seed in 0..seeds {
        let rng = &mut Rng(seed);
        let mut world = World::new(2);
        world.devices[1].add_file(rng.bytes(3000), &reg);
        world.devices[1].save(&reg);
        let cable = world.connect(0, 1);
        let when = rng.below(4);
        for round in 0..8 {
            world.pump(cable, 1);
            if round == when {
                let to = &mut world.cables[cable].wire.borrow_mut().to[0];
                if !to.is_empty() {
                    let at = rng.below(to.len());
                    let frame = &mut to[at].1;
                    for _ in 0..=rng.below(3) {
                        let at = rng.below(frame.len());
                        frame[at] = rng.next().to_le_bytes()[0];
                    }
                    if rng.chance(20) {
                        frame.truncate(rng.below(frame.len() + 1));
                    }
                }
            }
            world.pump(cable, 0);
        }
        ended += usize::from(world.cables[cable].errors[0].is_some());
        for id in world.devices[0].project().attachment_ids() {
            if let Some(file) = world.devices[0].project().attachment(id) {
                assert_eq!(AttachmentId::of(file), id);
            }
        }
        world.devices[0].project().create_view(&reg).unwrap();
    }
    assert!(ended > seeds as usize / 4, "{ended} of {seeds}");
}

/// What a peer that left claimed of a file's length takes no room from what another one sent.
#[wasm_bindgen_test(unsupported = test)]
fn a_length_only_claimed_does_not_push_out_the_files_of_others() {
    let reg = modules::registry();
    let mut world = connected();
    let file = world.devices[1].add_file(Rng(3).bytes(1000), &reg);
    world.devices[1].save(&reg);
    world.pump(0, 1);
    world.pump(0, 0);
    let request = take_request(&mut world, file);
    let start = piece(file, request, 0, 1000, &Rng(3).bytes(1000)[..400]);
    assert!(give(&mut world, Channel::Reliable, vec![start]).is_none());
    world.cut(0);

    let entry = adding(&world, vec![AttachmentId::of(b"long")]);
    let other = world.connect(0, 2);
    world.run();
    let say = |world: &mut World, frame| {
        world.now += 1000;
        let wire = &mut world.cables[other].wire.borrow_mut().to[0];
        wire.push_back((Channel::Reliable, frame));
    };
    say(&mut world, message(ENTRIES, &json!([entry])));
    world.pump(other, 0);
    let (long, request, _) = world.wants(other, 0)[0];
    say(&mut world, piece(long, request, 0, 1 << 30, &[7; 100]));
    world.pump(other, 0);
    world.cut(other);

    world.now += 1000;
    let cable = world.connect(0, 1);
    while world.wants(cable, 0).is_empty() {
        world.pump(cable, 1);
        world.pump(cable, 0);
    }
    assert_eq!(world.wants(cable, 0)[0].2, 400);
}

/// A few KB each, which take a second or more to read together.
#[wasm_bindgen_test(unsupported = test)]
fn one_call_inflates_no_more_than_a_long_message() {
    let mut world = connected();
    let before = world.devices[0].keys();
    let status = [b"{}".to_vec(), vec![b' '; 20 << 20]].concat();
    let frame = packed(STATUS, &status);
    let wire = std::rc::Rc::clone(&world.cables[0].wire);
    let frames = std::iter::repeat_n((Channel::Reliable, frame), 7);
    wire.borrow_mut().to[0].extend(frames);
    for left in [5, 3, 1, 0] {
        world.pump(0, 0);
        assert_eq!(wire.borrow().to[0].len(), left);
    }
    assert!(world.cables[0].errors[0].is_none());
    assert_unharmed(&mut world, &before);
}

/// The log may name any number of files nobody has, so an honest peer asks for all of them.
#[wasm_bindgen_test(unsupported = test)]
fn a_peer_may_ask_for_any_number_of_files_nobody_has() {
    let mut world = connected();
    let before = world.devices[0].keys();
    let wire = std::rc::Rc::clone(&world.cables[0].wire);
    for round in 0..300_u64 {
        let wants = (0..64).map(|n| want(AttachmentId::of(&(64 * round + n).to_le_bytes())));
        let wants = wants.map(|frame| (Channel::Reliable, frame));
        wire.borrow_mut().to[0].extend(wants);
        world.pump(0, 0);
        assert!(world.cables[0].errors[0].is_none(), "round {round}");
        let answers = std::mem::take(&mut wire.borrow_mut().to[1]);
        assert_eq!(answers.iter().filter(|(_, m)| m[1] == LACKS).count(), 64);
    }
    assert_unharmed(&mut world, &before);
}

/// A file of another project is not even read, since the time that takes would tell it is here.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_of_another_project_is_not_read() {
    let mut world = connected();
    let other = AttachmentId::of(b"other project");
    let files = &mut world.devices[0].disk.files;
    files.insert(other, b"other project".to_vec());
    let before = world.devices[0].disk.reads;
    assert!(give(&mut world, Channel::Reliable, vec![want(other)]).is_none());
    assert_eq!(world.devices[0].disk.reads, before);
}

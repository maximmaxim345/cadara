//! The last size a peer takes of each thing another one sends it, and the first one it refuses.

mod common;

use common::messages::{
    frames, message, packed, piece, ENTRIES, HELLO, PIECE, STATUS, UNSAVED, WANT,
};
use common::{Rng, World};
use project::{Access, AttachmentId, Change, LogEntry, LogKey, LogPayload, SessionId};
use serde_json::{json, Value};
use sync::{Channel, Keys, MAX_FRAME};
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

const MIB: usize = 1 << 20;

/// The JSON `json` made `length` bytes long.
fn padded(json: &Value, length: usize) -> Vec<u8> {
    let mut json = serde_json::to_vec(json).unwrap();
    assert!(json.len() <= length);
    json.resize(length, b' ');
    json
}

/// A zlib stream of `bytes` as they are, behind `empty` blocks that hold nothing.
fn stored(bytes: &[u8], empty: usize) -> Vec<u8> {
    let mut stream = vec![0x78, 0x01];
    stream.extend([0, 0, 0, 0xff, 0xff].repeat(empty));
    let blocks = bytes.chunks(usize::from(u16::MAX));
    let last = blocks.len() - 1;
    for (n, block) in blocks.enumerate() {
        let length = u16::try_from(block.len()).unwrap();
        stream.push(u8::from(n == last));
        stream.extend(length.to_le_bytes());
        stream.extend((!length).to_le_bytes());
        stream.extend(block);
    }
    let (mut low, mut high) = (1_u32, 0_u32);
    for byte in bytes {
        low = (low + u32::from(*byte)) % 65_521;
        high = (high + low) % 65_521;
    }
    stream.extend((high << 16 | low).to_be_bytes());
    stream
}

/// A request for a file the project does not name, which is only told so.
fn want() -> Value {
    json!({"id": AttachmentId::of(b"unknown"), "request": 1, "offset": 0})
}

/// An entry adding `files`, one clock after the last one both devices have.
fn adding(world: &World, files: &[AttachmentId]) -> LogEntry {
    let last = *world.devices[1].keys().last().unwrap();
    let key = LogKey {
        lamport: last.lamport + 1,
        session: SessionId::new(),
    };
    let changes = files.iter().copied().map(Change::AddAttachment).collect();
    LogEntry::new(key, 0, None, Some(vec![last]), LogPayload::Changes(changes))
}

/// Two devices at rest.
fn connected() -> World {
    let mut world = World::new(2);
    world.connect(0, 1);
    world.run();
    world
}

/// Gives the first device `frames` as from the second one, and tells whether it goes on.
fn takes(world: &mut World, frames: Vec<Vec<u8>>) -> bool {
    world.put(0, 0, frames);
    let wire = std::rc::Rc::clone(&world.cables[0].wire);
    while world.cables[0].errors[0].is_none() && !wire.borrow().to[0].is_empty() {
        world.pump(0, 0);
    }
    world.pump(0, 0);
    let end = world.cables[0].errors[0].take();
    assert!(!matches!(end, Some(sync::LinkError::Disconnected(_))));
    end.is_none()
}

/// The first device was told of a change with `count` files. Gives its requests for them.
fn asked(world: &mut World, count: u8) -> (LogKey, Vec<(AttachmentId, u64, u64)>) {
    let files: Vec<_> = (0..count).map(|n| AttachmentId::of(&[n])).collect();
    let entry = adding(world, &files);
    assert!(takes(world, frames(ENTRIES, &json!([entry]))));
    let wants = world.wants(0, 0);
    assert_eq!(wants.len(), files.len());
    (entry.key(), wants)
}

fn a_frame(length: usize) -> bool {
    let status = stored(&padded(&json!({}), 100_000), 0);
    let status = [vec![STATUS], status].concat();
    let (first, rest) = status.split_at(length - 1);
    let frames = vec![[&[1], first].concat(), [&[0], rest].concat()];
    takes(&mut connected(), frames)
}

/// The first message of a peer, before this one knows which build it is.
fn versions(length: usize) -> bool {
    let mut world = World::new(2);
    world.connect(0, 1);
    world.pump(0, 1);
    let (_, mut hello) = world.cables[0].wire.borrow_mut().to[0].pop_front().unwrap();
    assert_eq!(hello[..2], [0, HELLO]);
    hello.resize(1 + length, b' ');
    takes(&mut world, vec![hello])
}

fn a_short_message(length: usize) -> bool {
    let want = stored(&padded(&want(), length), 0);
    takes(&mut connected(), vec![[vec![0, WANT], want].concat()])
}

/// One whose JSON is no longer than allowed, and which is `length` bytes on its way.
fn a_short_message_as_sent(length: usize) -> bool {
    // The kind, the head of the stream, its last block and its sum take 12 bytes.
    let empty = (length - 12 - 1024).div_ceil(5);
    let want = stored(&padded(&want(), length - 12 - 5 * empty), empty);
    let want = [vec![0, WANT], want].concat();
    assert_eq!(want.len(), 1 + length);
    takes(&mut connected(), vec![want])
}

fn a_long_message(length: usize) -> bool {
    let status = packed(STATUS, &padded(&json!({}), length));
    takes(&mut connected(), vec![status])
}

fn a_message_showing_a_value(length: usize) -> bool {
    let id = Uuid::from_u128(9);
    let update = json!({"origin": id, "slot": id, "number": 1, "value": 1});
    let mut world = connected();
    let goes_on = takes(&mut world, vec![packed(UNSAVED, &padded(&update, length))]);
    assert_eq!(
        world.devices[0].peer.unsaved().count(),
        usize::from(goes_on)
    );
    goes_on
}

fn a_piece_of_a_file(length: usize) -> bool {
    let unknown = AttachmentId::of(b"unknown");
    let piece = piece(unknown, 1, 0, length as u64, &vec![7; length]);
    assert_eq!(piece[1], PIECE);
    takes(&mut connected(), vec![piece])
}

/// Changes behind one whose file never comes.
fn changes_that_wait(length: usize) -> bool {
    let mut world = connected();
    let first = adding(&world, &[AttachmentId::of(b"never")]);
    let next = adding(&world, &[]);
    let sizes = [32 * MIB, length - 32 * MIB];
    let messages = [first, next].into_iter().zip(sizes);
    let messages = messages.map(|(entry, size)| packed(ENTRIES, &padded(&json!([entry]), size)));
    let messages = messages.collect();
    takes(&mut world, messages)
}

fn files_of_a_change(count: usize) -> bool {
    let mut world = connected();
    let files: Vec<_> = (0..count)
        .map(|n| AttachmentId::of(&n.to_le_bytes()))
        .collect();
    let entry = adding(&world, &files);
    takes(&mut world, frames(ENTRIES, &json!([entry])))
}

fn requests_at_once(count: usize) -> bool {
    let id = |n: usize| AttachmentId::of(&n.to_le_bytes());
    let wants = (0..count).map(|n| json!({"id": id(n), "request": 1, "offset": 0}));
    let wants = wants.map(|want| message(WANT, &want)).collect();
    takes(&mut connected(), wants)
}

/// What the first piece of a file says of its whole length.
fn a_file(length: usize) -> bool {
    let mut world = connected();
    let (_, wants) = asked(&mut world, 1);
    let (file, request, _) = wants[0];
    let piece = piece(file, request, 0, length as u64, &[7; 100]);
    takes(&mut world, vec![piece])
}

/// The bytes are those of a message on its way, unless it says otherwise.
#[wasm_bindgen_test(unsupported = test)]
fn the_connection_ends_with_the_first_byte_too_many() {
    type Case = (&'static str, usize, fn(usize) -> bool);
    let cases: [Case; 11] = [
        ("a frame", 65_536, a_frame),
        ("the versions of a peer", 16_521, versions),
        ("the JSON of a short message", 1024, a_short_message),
        ("a short message", 1146, a_short_message_as_sent),
        ("the JSON of a long message", 32 * MIB, a_long_message),
        (
            "the JSON of a value shown unsaved",
            4 * MIB + 1024,
            a_message_showing_a_value,
        ),
        ("a piece of a file, inflated", 65_350, a_piece_of_a_file),
        (
            "the JSON of changes that wait for a file",
            40 * MIB,
            changes_that_wait,
        ),
        ("the files of a change", 4096, files_of_a_change),
        ("the files asked for at once", 64, requests_at_once),
        ("the length of a file", 1024 * MIB, a_file),
    ];
    assert_eq!(cases[0].1, MAX_FRAME);
    let wrong = cases.map(|(name, last, takes)| {
        let answers = (takes(last), takes(last + 1));
        (answers != (true, false)).then(|| format!("{name} of {last} and one more: {answers:?}"))
    });
    assert_eq!(
        wrong.into_iter().flatten().collect::<Vec<_>>(),
        Vec::<String>::new()
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_list_of_entries_holds_up_to_a_million_runs() {
    let runs = |count: u64| {
        let runs: Vec<[u64; 2]> = (0..count).map(|n| [2 * n, 2 * n]).collect();
        let list = json!({ Uuid::from_u128(5).to_string(): runs });
        serde_json::from_str::<Keys>(&list.to_string())
    };
    assert_eq!(runs(1_048_576).unwrap().count(), 1_048_576);
    assert!(runs(1_048_577).is_err());
}

/// The files of one change together. It goes on without them past the limit.
#[wasm_bindgen_test(unsupported = test)]
fn a_change_waits_for_files_of_a_gigabyte_together() {
    for (second, waits) in [(512 * MIB, true), (512 * MIB + 1, false)] {
        let mut world = connected();
        let (key, wants) = asked(&mut world, 2);
        for ((file, request, _), length) in wants.into_iter().zip([512 * MIB, second]) {
            let piece = piece(file, request, 0, length as u64, &[7; 100]);
            assert!(takes(&mut world, vec![piece]));
        }
        assert_eq!(!world.devices[0].keys().contains(&key), waits, "{second}");
    }
}

/// What a guest shows without saving it. More is passed over, and the guest stays.
#[wasm_bindgen_test(unsupported = test)]
fn a_guest_shows_up_to_four_megabytes_and_64_values() {
    let show = |slot: u128, value: Value| {
        let (origin, slot) = (Uuid::from_u128(9), Uuid::from_u128(slot));
        let update = json!({"origin": origin, "slot": slot, "number": 1, "value": value});
        message(UNSAVED, &update)
    };
    let shown = |frames: Vec<Vec<u8>>| {
        let mut world = World::new(2);
        world.host(Access::Edit);
        world.connect_guest(1);
        world.run();
        assert!(takes(&mut world, frames));
        world.devices[0].peer.unsaved().count()
    };
    // Its quotes count too.
    let text = |length: usize| vec![show(1, json!("a".repeat(length - 2)))];
    assert_eq!(shown(text(4 * MIB)), 1);
    assert_eq!(shown(text(4 * MIB + 1)), 0);
    assert_eq!(shown((0..64).map(|n| show(n, json!(1))).collect()), 64);
    assert_eq!(shown((0..65).map(|n| show(n, json!(1))).collect()), 64);
}

/// What a host takes of its guests in files, and what of it in one change.
#[wasm_bindgen_test(unsupported = test)]
fn a_host_takes_files_of_guests_up_to_the_last_byte_it_allows() {
    let reg = modules::registry();
    let limits: [fn(&mut sync::Peer); 2] = [
        |host| host.take_files_up_to(100_000),
        |host| host.take_changes_up_to(100_000),
    ];
    for limit in limits {
        for (length, taken) in [(100_000, 1), (100_001, 0)] {
            let mut world = World::new(2);
            world.host(Access::Edit);
            limit(&mut world.devices[0].peer);
            let cable = world.connect_guest(1);
            world.run();
            world.devices[1].add_file(Rng(1).bytes(length), &reg);
            world.run();
            // Files of a change that was refused go with the next look at them.
            world.now += 2000;
            world.run();
            let host = &world.devices[0];
            assert_eq!(host.project().attachments().count(), taken, "{length}");
            assert_eq!(host.disk.files.len(), taken, "{length}");
            assert!(world.cables[cable].errors.iter().all(Option::is_none));
        }
    }
}

/// The unsaved channel is one frame at most as well.
#[wasm_bindgen_test(unsupported = test)]
fn a_long_frame_on_the_unsaved_channel_ends_the_connection() {
    let id = Uuid::from_u128(9);
    let update = json!({"origin": id, "slot": id, "number": 1, "value": 1});
    // The flag, the kind and the stream around the JSON take 13 bytes.
    for (length, goes_on) in [(MAX_FRAME, true), (MAX_FRAME + 1, false)] {
        let mut world = connected();
        let update = stored(&padded(&update, length - 13), 0);
        let frame = [vec![0, UNSAVED], update].concat();
        assert_eq!(frame.len(), length);
        let wire = std::rc::Rc::clone(&world.cables[0].wire);
        wire.borrow_mut().to[0].push_back((Channel::Unsaved, frame));
        assert_eq!(takes(&mut world, vec![]), goes_on, "{length}");
    }
}

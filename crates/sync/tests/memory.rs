//! What a guest can make its host keep in memory with messages no app sends. Counts what is
//! allocated, so it has a process of its own.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::messages::{frames, message, packed, piece, split, ENTRIES, HAVE, LACKS, STATUS};
use common::peers::depth;
use common::World;
use project::{Access, AttachmentId, Denial, LogEntry};
use serde_json::{json, Map, Value};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use sync::Channel;
use uuid::Uuid;

struct Counting;

static HELD: AtomicUsize = AtomicUsize::new(0);
/// The tests of this file take turns, since they count together.
static TURN: Mutex<()> = Mutex::new(());

// SAFETY: hands everything to the allocator of the system and only counts.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        HELD.fetch_add(layout.size(), Ordering::Relaxed);
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size(), Ordering::Relaxed);
        System.dealloc(at, layout);
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const MIB: usize = 1 << 20;

fn hosted(access: Access) -> World {
    let mut world = World::new(2);
    world.host(access);
    world.connect_guest(1);
    world.run();
    world
}

/// Has the host read `rounds` messages of its guest, and gives by how much it grew at most.
fn grows_by(world: &mut World, rounds: u64, status: impl Fn(u64) -> Value) -> usize {
    let before = HELD.load(Ordering::Relaxed);
    let mut most = 0;
    for round in 0..rounds {
        let sent = frames(STATUS, &status(round));
        let sent = sent.into_iter().map(|frame| (Channel::Reliable, frame));
        world.cables[0].wire.borrow_mut().to[0].extend(sent);
        while world.cables[0].errors[0].is_none() && !world.cables[0].wire.borrow().to[0].is_empty()
        {
            world.pump(0, 0);
        }
        world.cables[0].wire.borrow_mut().to = Default::default();
        most = most.max(HELD.load(Ordering::Relaxed).saturating_sub(before));
    }
    most
}

#[test]
fn reasons_of_a_guest_take_no_memory_of_the_host() {
    let _turn = TURN.lock();
    let mut world = hosted(Access::View);
    let grown = grows_by(&mut world, 6, |round| {
        let session = Uuid::from_u128(u128::from(round) + 7);
        let denied = (0..200_000).map(|n| json!([[n, session], "ViewOnly"]));
        json!({ "denied": denied.collect::<Vec<_>>() })
    });
    assert!(grown < 4 * MIB, "the host grew by {} MiB", grown / MIB);
    assert!(world.cables[0].errors[0].is_none());
}

/// Entries of ever new sessions are the most a list of them can take.
#[test]
fn a_guest_that_lists_entries_nobody_has_takes_little_memory_of_the_host() {
    let _turn = TURN.lock();
    let mut world = hosted(Access::View);
    let grown = grows_by(&mut world, 18, |round| {
        let sessions = (0..100_000_u128).map(|n| {
            let session = Uuid::from_u128((u128::from(round) << 64) + n + 7);
            (session.to_string(), json!([[1, 1]]))
        });
        let kind = ["stored", "held", "refused"][usize::try_from(round % 3).unwrap()];
        json!({ kind: sessions.collect::<Map<_, _>>() })
    });
    assert!(grown < 160 * MIB, "the host grew by {} MiB", grown / MIB);
    let error = world.cables[0].errors[0].as_ref().map(ToString::to_string);
    assert!(error.is_some_and(|error| error.contains("too many entries")));
}

/// The host's own reasons still arrive, and only for what the guest wrote.
#[test]
fn a_guest_keeps_the_reasons_of_its_host_for_its_own_entries_alone() {
    let _turn = TURN.lock();
    let mut world = hosted(Access::Edit);
    world.cut(0);
    let reg = modules::registry();
    let refused = world.devices[1].part.commit(&reg, depth(42.0));
    world.devices[1].save(&reg);
    world.give(1, Access::View);
    let cable = world.connect_guest(1);
    world.run();
    let link = world.cables[cable].links[1];
    let work = world.devices[1]
        .peer
        .refused_work(link, world.devices[1].project());
    assert_eq!(
        work.unwrap().refused().get(&refused),
        Some(&Denial::ViewOnly)
    );

    let before = HELD.load(Ordering::Relaxed);
    let denied = (0..200_000).map(|n| json!([[n, Uuid::from_u128(7)], "Removed"]));
    let sent = frames(STATUS, &json!({ "denied": denied.collect::<Vec<_>>() }));
    let sent = sent.into_iter().map(|frame| (Channel::Reliable, frame));
    world.cables[cable].wire.borrow_mut().to[1].extend(sent);
    world.pump(cable, 1);
    let grown = HELD.load(Ordering::Relaxed).saturating_sub(before);
    assert!(grown < 4 * MIB, "the guest grew by {} MiB", grown / MIB);
}

/// Has a viewer who reads nothing send `entry` over and over, and gives by how much the host grew
/// after the first round.
fn repeats(world: &mut World, entry: &LogEntry) -> usize {
    world.cables[0].wire.borrow_mut().room = Some(0);
    let json = serde_json::to_string(entry).unwrap();
    let times = MIB / (json.len() + 1);
    let body = format!("[{}]", vec![json; times].join(","));
    let sent = split(&packed(ENTRIES, body.as_bytes())[1..]);
    drop(body);
    let mut round = || {
        world.put(0, 0, sent.clone());
        while !world.cables[0].wire.borrow().to[0].is_empty() {
            world.pump(0, 0);
        }
        assert!(world.cables[0].errors[0].is_none());
        // Only the test keeps them.
        world.devices[0].events = Vec::new();
    };
    round();
    let before = HELD.load(Ordering::Relaxed);
    for _ in 0..5 {
        round();
    }
    HELD.load(Ordering::Relaxed).saturating_sub(before)
}

#[test]
fn a_guest_who_reads_no_answer_can_not_fill_the_host_by_repeating_itself() {
    let _turn = TURN.lock();
    // One the host refuses, and one it has.
    for refused in [true, false] {
        let mut world = hosted(Access::View);
        let entry = if refused {
            world.naming(1, &[])[0].clone()
        } else {
            world.devices[0].project().log()[0].clone()
        };
        let grown = repeats(&mut world, &entry);
        assert!(grown < 64 << 10, "the host grew by {grown} bytes");
    }
}

/// Ever new entries take memory for each, so there is an end to them.
#[test]
fn a_guest_who_reads_no_answer_is_let_go() {
    let _turn = TURN.lock();
    let mut world = hosted(Access::View);
    world.cables[0].wire.borrow_mut().room = Some(0);
    let before = HELD.load(Ordering::Relaxed);
    for round in 0..40_u64 {
        let [start, _] = world.naming(1, &[]);
        let start = serde_json::to_value(start).unwrap();
        let entries = (0..10_000_u64).map(|n| {
            let mut entry = start.clone();
            entry["lamport"] = (1_000_000 + round * 10_000 + n).into();
            entry
        });
        let entries: Vec<Value> = entries.collect();
        world.put(0, 0, frames(ENTRIES, &json!(entries)));
        while world.cables[0].errors[0].is_none() && !world.cables[0].wire.borrow().to[0].is_empty()
        {
            world.pump(0, 0);
        }
        if world.cables[0].errors[0].is_some() {
            break;
        }
    }
    let error = world.cables[0].errors[0].as_ref().map(ToString::to_string);
    assert!(error.is_some_and(|error| error.contains("reads no answers")));
    let grown = HELD.load(Ordering::Relaxed).saturating_sub(before);
    assert!(grown < 64 * MIB, "the host grew by {} MiB", grown / MIB);
}

/// A guest that says in turn that it lacks a file and has it is asked anew each time, and one that
/// guesses the number of the next request has more of its files put off.
#[test]
fn requests_a_guest_does_not_read_take_no_memory_of_the_host() {
    let _turn = TURN.lock();
    for guesses in [false, true] {
        let mut world = hosted(Access::Edit);
        world.devices[0].peer.take_files_up_to(100_000);
        let file = AttachmentId::of(b"a file");
        world.put(0, 0, frames(ENTRIES, &json!(world.naming(1, &[file]))));
        world.pump(0, 0);
        world.pump(0, 0);
        let (_, first, _) = world.wants(0, 0)[0];
        world.cables[0].wire.borrow_mut().room = Some(0);
        let mut before = 0;
        for n in 0..3_000 {
            if n == 100 {
                before = HELD.load(Ordering::Relaxed);
            }
            if guesses {
                world.put(0, 0, vec![piece(file, first + n, 0, 90_000, b"a")]);
                world.pump(0, 0);
            }
            world.put(0, 0, vec![message(LACKS, &json!(file))]);
            world.put(0, 0, vec![message(HAVE, &json!(file))]);
            world.pump(0, 0);
        }
        assert!(world.cables[0].errors[0].is_none());
        let grown = HELD.load(Ordering::Relaxed).saturating_sub(before);
        assert!(grown < 32 << 10, "the host grew by {grown} bytes");
    }
}

/// The first change waits for a file that never comes, and the next ones for the first. Small
/// changes take several times the bytes of memory that they take on the wire.
#[test]
fn changes_that_wait_for_a_file_take_bounded_memory_of_the_host() {
    let _turn = TURN.lock();
    let file = json!({ "AddAttachment": AttachmentId::of(b"x") });
    for change in [
        json!({ "CreateFolder": "/a" }),
        json!({ "CreateFolder": "/a/b/c/d" }),
        file,
        json!({ "DeleteDocument": Uuid::nil() }),
    ] {
        let change = change.to_string();
        let mut world = hosted(Access::Edit);
        let entries = world.naming(1, &[AttachmentId::of(b"never sent")]);
        world.put(0, 0, frames(ENTRIES, &json!(entries)));
        world.pump(0, 0);
        let before = HELD.load(Ordering::Relaxed);
        for size in [31 * MIB, 4 * MIB] {
            let mut entry = serde_json::to_value(&entries[1]).unwrap();
            entry["lamport"] = (1_000_000 + size).into();
            entry["payload"] = json!({ "Changes": "HERE" });
            let list = vec![change.as_str(); size / (change.len() + 1)].join(",");
            let entry = entry.to_string().replace("\"HERE\"", &format!("[{list}]"));
            let sent = split(&packed(ENTRIES, format!("[{entry}]").as_bytes())[1..]);
            drop((list, entry));
            world.put(0, 0, sent);
            while world.cables[0].errors[0].is_none()
                && !world.cables[0].wire.borrow().to[0].is_empty()
            {
                world.pump(0, 0);
            }
        }
        world.cables[0].wire.borrow_mut().to = Default::default();
        let grown = HELD.load(Ordering::Relaxed).saturating_sub(before);
        assert!(
            grown < 80 * MIB,
            "the host grew by {} MiB with {change}",
            grown / MIB
        );
    }
}

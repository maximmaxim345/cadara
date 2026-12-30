//! What a guest can make its host keep in memory with messages no app sends. Counts what is
//! allocated, so it has a process of its own.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::messages::{frames, STATUS};
use common::peers::depth;
use common::World;
use project::{Access, Denial};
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

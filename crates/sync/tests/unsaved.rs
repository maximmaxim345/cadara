//! What peers show each other without saving it: the newest value shows, and what was taken back
//! or went silent is gone.

mod common;

use common::World;
use serde_json::{json, Value};
use sync::Channel;
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

const DRAFT: Uuid = Uuid::from_u128(1);

fn shown(world: &World, device: usize) -> Vec<Value> {
    let peer = &world.devices[device].peer;
    let shown = peer.unsaved();
    shown
        .map(|unsaved| serde_json::from_str(unsaved.json).unwrap())
        .collect()
}

/// Robin and Sam are guests of Alex, the first device.
fn hosted() -> World {
    let mut world = World::new(3);
    world.connect(0, 1);
    world.connect(0, 2);
    world.run();
    world
}

#[wasm_bindgen_test(unsupported = test)]
fn a_draft_shows_to_everyone_and_goes_when_taken_back() {
    let mut world = hosted();
    let before = world.devices[0].keys();
    world.devices[1]
        .peer
        .set_unsaved(DRAFT, &json!({"depth": 5}))
        .unwrap();
    world.devices[1]
        .peer
        .set_unsaved(DRAFT, &json!({"depth": 6}))
        .unwrap();
    world.run();
    for device in [0, 2] {
        assert_eq!(shown(&world, device), [json!({"depth": 6})]);
        let origin = world.devices[device].peer.unsaved().next().unwrap().origin;
        assert_eq!(origin, world.devices[1].peer.origin());
    }
    assert_eq!(
        shown(&world, 1),
        Vec::<Value>::new(),
        "its own is no one else's"
    );
    // Who joins later sees it too.
    world.connect(1, 2);
    world.cut(1);
    world.run();
    assert_eq!(shown(&world, 2), [json!({"depth": 6})]);
    world.devices[1].peer.clear_unsaved(DRAFT);
    world.run();
    assert!(shown(&world, 0).is_empty() && shown(&world, 2).is_empty());
    assert_eq!(world.devices[0].keys(), before, "none of it is in the log");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_late_message_does_not_bring_a_closed_draft_back() {
    let mut world = hosted();
    world.devices[1].peer.set_unsaved(DRAFT, &json!(1)).unwrap();
    world.pump(0, 1);
    let late = world.cables[0].wire.borrow_mut().to[0].pop_back().unwrap();
    assert_eq!(late.0, Channel::Unsaved);
    world.devices[1].peer.clear_unsaved(DRAFT);
    world.run();
    world.cables[0].wire.borrow_mut().to[0].push_back(late);
    world.run();
    assert!(shown(&world, 0).is_empty() && shown(&world, 2).is_empty());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_draft_goes_with_its_author_and_comes_back_with_them() {
    let mut world = hosted();
    world.devices[1].peer.set_unsaved(DRAFT, &json!(1)).unwrap();
    world.run();
    world.cut(0);
    world.run();
    assert!(shown(&world, 0).is_empty() && shown(&world, 2).is_empty());
    world.connect(0, 1);
    world.run();
    assert_eq!(shown(&world, 2), [json!(1)]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_lost_message_is_made_up_for_and_a_silent_author_forgotten() {
    let mut world = hosted();
    world.devices[1].peer.set_unsaved(DRAFT, &json!(1)).unwrap();
    world.pump(0, 1);
    world.cables[0].wire.borrow_mut().to[0].clear();
    world.run();
    assert!(shown(&world, 0).is_empty());
    world.now += 10_000;
    world.run();
    assert_eq!(shown(&world, 0), [json!(1)], "it is said again");
    for _ in 0..12 {
        world.now += 5_000;
        world.run();
        assert_eq!(
            shown(&world, 2),
            [json!(1)],
            "an open draft that rests stays"
        );
    }
    // Robin's app hangs with its connection open.
    for _ in 0..5 {
        world.now += 5_000;
        world.pump(0, 0);
        world.pump(1, 0);
        world.pump(1, 1);
    }
    assert_eq!(shown(&world, 2), [json!(1)]);
    for _ in 0..3 {
        world.now += 5_000;
        world.pump(0, 0);
        world.pump(1, 0);
        world.pump(1, 1);
    }
    assert!(shown(&world, 0).is_empty() && shown(&world, 2).is_empty());
}

/// A draft too large for one message arrives whole.
#[wasm_bindgen_test(unsupported = test)]
fn a_large_draft_goes_the_reliable_way() {
    let mut world = hosted();
    let bytes = common::Rng(1).bytes(300_000);
    let large: Vec<String> = bytes.chunks(16).map(|b| format!("{b:?}")).collect();
    world.devices[1]
        .peer
        .set_unsaved(DRAFT, &json!(large))
        .unwrap();
    world.run();
    assert_eq!(shown(&world, 2), [json!(large)]);
}

/// The host's draft rests open while guests come, more often than it is said again.
#[wasm_bindgen_test(unsupported = test)]
fn guests_that_join_do_not_hide_the_draft_of_the_host() {
    let mut world = hosted();
    world.devices[0].peer.set_unsaved(DRAFT, &json!(1)).unwrap();
    world.run();
    let mut last = 1;
    for _ in 0..10 {
        world.now += 8_000;
        world.cut(last);
        last = world.connect(0, 2);
        world.run();
        for guest in [1, 2] {
            assert_eq!(shown(&world, guest), [json!(1)], "{guest} at {}", world.now);
        }
    }
}

/// What the unsaved channel loses while a guest joins, and what comes too early on it, is not
/// waited for.
#[wasm_bindgen_test(unsupported = test)]
fn a_guest_sees_open_drafts_as_soon_as_it_joins() {
    let mut world = hosted();
    world.devices[0].peer.set_unsaved(DRAFT, &json!(1)).unwrap();
    world.devices[2].peer.set_unsaved(DRAFT, &json!(2)).unwrap();
    world.run();
    let mut cable = 0;
    for _ in 0..2 {
        world.cut(cable);
        cable = world.connect(0, 1);
        for _ in 0..20 {
            for side in [0, 1] {
                world.pump(cable, side);
                let to = &mut world.cables[cable].wire.borrow_mut().to[1 - side];
                to.retain(|(channel, _)| *channel == Channel::Reliable);
            }
        }
        let mut all = shown(&world, 1);
        all.sort_by_key(ToString::to_string);
        assert_eq!(all, [json!(1), json!(2)]);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_draft_too_large_to_show_is_refused_where_it_is_made() {
    let mut world = hosted();
    let peer = &mut world.devices[1].peer;
    peer.set_unsaved(DRAFT, &json!(1)).unwrap();
    let large = json!("a".repeat(5 << 20));
    assert!(peer.set_unsaved(DRAFT, &large).is_err());
    peer.set_unsaved(DRAFT, &json!("a".repeat(3 << 20)))
        .unwrap();
    world.run();
    assert_eq!(shown(&world, 2), [json!("a".repeat(3 << 20))]);
}

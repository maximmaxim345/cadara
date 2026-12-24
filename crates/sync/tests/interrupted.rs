//! A connection cut after any of its messages, with what was on its way lost and either app
//! ended: connecting again carries on, holds nothing twice and ends where it would have.

mod common;

use common::peers::depth;
use common::{Rng, World};
use sync::{Peer, Waited};
use wasm_bindgen_test::wasm_bindgen_test;

/// Alex and Robin wrote apart, and Robin's second of three changes adds a file of several pieces.
fn apart() -> World {
    let mut world = World::new(2);
    let reg = modules::registry();
    world.devices[0].part.commit(&reg, depth(8.0));
    world.devices[1].part.commit(&reg, depth(12.0));
    world.devices[1].add_file(Rng(3).bytes(200_000), &reg);
    world.devices[1].part.commit(&reg, depth(14.0));
    for device in &mut world.devices {
        device.save(&reg);
    }
    world
}

/// Pumps the connection with saves in between until it is cut or quiet.
fn run_until_cut(world: &mut World, cable: usize) {
    let reg = modules::registry();
    for _ in 0..40 {
        for side in [0, 1] {
            world.pump(cable, side);
        }
        let ends = world.cables[cable].ends;
        for device in ends {
            world.devices[device].save(&reg);
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn what_the_other_said_right_before_the_end_still_counts() {
    let mut world = World::new(2);
    let reg = modules::registry();
    let cable = world.connect(0, 1);
    world.run();
    let link = world.cables[cable].links[1];
    world.devices[1].part.commit(&reg, depth(14.0));
    world.devices[1].save(&reg);
    world.pump(cable, 1);
    world.pump(cable, 0);
    world.devices[0].save(&reg);
    world.pump(cable, 0);
    let late = world.devices[1].part.commit(&reg, depth(16.0));
    // The end arrives together with the last message, and one pump reads both.
    world.cables[cable].wire.borrow_mut().cut = true;
    world.pump(cable, 1);
    assert!(world.cables[cable].errors[1].is_some());
    let robin = &world.devices[1];
    assert_eq!(robin.peer.waiting(link, robin.project()), [late]);

    // Of a connection before the last one nothing is known any more.
    let second = world.connect(0, 1);
    world.run();
    world.cut(second);
    let robin = &world.devices[1];
    let all = robin.project().log().len();
    assert_eq!(robin.peer.waiting(link, robin.project()).len(), all);
    let link = world.cables[second].links[1];
    assert_eq!(robin.peer.waiting(link, robin.project()), []);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_connection_that_told_nothing_makes_nobody_forget_the_one_before() {
    let mut world = World::new(2);
    let reg = modules::registry();
    let first = world.connect(0, 1);
    world.run();
    let robin = &world.devices[1];
    assert_eq!(robin.peer.waited(robin.project()), Some(Waited::default()));
    world.cut(first);
    let offline = world.devices[1].part.commit(&reg, depth(14.0));
    let waits = Waited {
        missing: vec![offline],
        ..Waited::default()
    };
    for messages in 0..=2 {
        let cable = world.connect(0, 1);
        world.cables[cable].wire.borrow_mut().left = Some(messages);
        run_until_cut(&mut world, cable);
        world.cut(cable);
        let robin = &world.devices[1];
        let waited = robin.peer.waited(robin.project());
        assert_eq!(waited.as_ref(), Some(&waits), "{messages}");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn what_the_other_holds_aside_is_told_apart() {
    let mut world = World::new(2);
    let reg = modules::registry();
    let cable = world.connect(0, 1);
    world.run();
    let held = world.devices[1].part.commit(&reg, depth(14.0));
    world.devices[1].save(&reg);
    world.pump(cable, 1);
    // The other one reads it, says so and stores nothing any more.
    world.pump(cable, 0);
    world.pump(cable, 1);
    world.cut(cable);
    let late = world.devices[1].part.commit(&reg, depth(16.0));
    let robin = &world.devices[1];
    let waited = robin.peer.waited(robin.project()).unwrap();
    assert_eq!((waited.missing, waited.held), (vec![late], vec![held]));
}

#[wasm_bindgen_test(unsupported = test)]
fn what_somebody_else_wrote_does_not_wait() {
    let mut world = World::new(2);
    let reg = modules::registry();
    let cable = world.connect(0, 1);
    world.run();
    let told = world.devices[1].peer.told().unwrap();
    let _ = world.devices[0].part.commit(&reg, depth(14.0));
    world.run();
    world.cut(cable);
    let own = world.devices[1].part.commit(&reg, depth(16.0));
    // As after a crash before the caller kept what the peer said last.
    let robin = &mut world.devices[1];
    robin.peer = Peer::new(&reg);
    robin.peer.remember(told);
    let waited = robin.peer.waited(robin.project()).unwrap();
    assert_eq!(waited.missing, [own]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_connection_cut_after_each_message_carries_on() {
    let mut whole = apart();
    let cable = whole.connect(0, 1);
    whole.run();
    whole.assert_alike();
    let messages = whole.messages(cable);
    let result = whole.devices[0].keys();
    assert!(messages > 12);
    for cut in 0..=messages {
        // Who ends the app as the connection goes: nobody, the one writing or the one receiving.
        for restart in [None, Some(1), Some(0)] {
            let mut world = apart();
            let first = world.connect(0, 1);
            world.cables[first].wire.borrow_mut().left = Some(cut);
            run_until_cut(&mut world, first);
            world.cut(first);
            if let Some(device) = restart {
                world.restart(device);
            }
            let before: usize = world.devices[0].keys().len();
            let second = world.connect(0, 1);
            world.run();
            world.assert_alike();
            assert_eq!(world.devices[0].keys().len(), result.len());
            // Nothing Alex stored before is sent again.
            let received: usize = (world.devices[0].events.iter())
                .map(|event| match event {
                    sync::Event::Received(delivery) => delivery.duplicates,
                    _ => 0,
                })
                .sum();
            assert_eq!(received, 0, "cut after {cut} with {before} entries");
            world.cut(second);
            let third = world.connect(0, 1);
            world.run();
            assert_eq!(
                world.messages(third),
                6,
                "a further exchange has nothing to do"
            );
        }
    }
}

/// Every connection ends after a few messages, and the exchange still gets to its end.
#[wasm_bindgen_test(unsupported = test)]
fn many_short_connections_do_the_work_of_one() {
    let mut world = apart();
    for _ in 0..60 {
        let cable = world.connect(0, 1);
        world.cables[cable].wire.borrow_mut().left = Some(9);
        run_until_cut(&mut world, cable);
        world.cut(cable);
    }
    world.connect(0, 1);
    world.run();
    world.assert_alike();
}

/// The host in the middle ends its app with entries one guest sent and the other did not get.
#[wasm_bindgen_test(unsupported = test)]
fn a_host_that_ends_before_it_stored_left_nothing_with_others_it_does_not_have() {
    let mut world = World::new(3);
    let reg = modules::registry();
    world.connect(0, 1);
    world.connect(0, 2);
    world.run();
    let key = world.devices[1].part.commit(&reg, depth(12.0));
    world.devices[1].save(&reg);
    for _ in 0..6 {
        for cable in [0, 1] {
            world.pump(cable, 1);
            world.pump(cable, 0);
        }
    }
    assert!(world.devices[0].keys().contains(&key));
    assert!(!world.devices[2].keys().contains(&key));
    world.restart(0);
    assert!(!world.devices[0].keys().contains(&key));
    for guest in [1, 2] {
        world.connect(0, guest);
    }
    world.run();
    world.assert_alike();
    assert!(world.devices[2].keys().contains(&key));
}

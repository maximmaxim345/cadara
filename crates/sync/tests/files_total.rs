//! How much the guests of a host may add to its project in files, all of them together.

mod common;

use common::{Rng, World};
use project::{Access, AttachmentId, Denial};
use wasm_bindgen_test::wasm_bindgen_test;

/// What the host of these tests takes, and the length of the files.
const MOST: u64 = 100_000;
const FILE: usize = 20_000;

/// A host that takes [`MOST`] and two guests who may edit, all connected.
fn hosted() -> World {
    let mut world = World::new(3);
    world.host(Access::Edit);
    world.devices[0].peer.take_files_up_to(MOST);
    world.connect_guest(1);
    world.connect_guest(2);
    world.run();
    world
}

/// Has `device` add `count` files, a change for each.
fn add_files(world: &mut World, device: usize, count: u64, seed: u64) -> Vec<AttachmentId> {
    let reg = modules::registry();
    let files = (0..count).map(|n| Rng(seed + n).bytes(FILE));
    let files: Vec<_> = files
        .map(|bytes| world.devices[device].add_file(bytes, &reg))
        .collect();
    world.devices[device].save(&reg);
    files
}

/// The bytes the host has on its disk and in its project.
fn held(world: &World) -> [u64; 2] {
    let host = &world.devices[0];
    let disk = host.disk.files.values().map(Vec::len).sum::<usize>();
    let project = host.project().attachments().map(|(_, file)| file.len());
    [disk as u64, project.sum::<usize>() as u64]
}

fn goes_on(world: &World) -> bool {
    let errors = world.cables.iter().flat_map(|cable| &cable.errors);
    errors.flatten().next().is_none()
}

#[wasm_bindgen_test(unsupported = test)]
fn guests_can_not_fill_the_host_with_files() {
    let reg = modules::registry();
    let mut world = hosted();
    add_files(&mut world, 1, 20, 1);
    add_files(&mut world, 2, 20, 100);
    world.run();
    assert!(goes_on(&world));
    let after = held(&world);
    assert!(after.iter().all(|bytes| *bytes <= MOST), "{after:?}");
    assert!(after[1] >= MOST / 2, "{after:?}");
    let sent: usize = world.cables.iter().map(|c| c.wire.borrow().bytes).sum();
    assert!(
        sent < 4 * usize::try_from(MOST).unwrap(),
        "{sent} bytes came"
    );

    // After a restart no more fits either.
    world.devices[0].save(&reg);
    world.restart(0);
    world.devices[0].peer.take_files_up_to(MOST);
    world.connect_guest(1);
    world.connect_guest(2);
    add_files(&mut world, 1, 5, 200);
    world.run();
    let after = held(&world);
    assert!(after.iter().all(|bytes| *bytes <= MOST), "{after:?}");
}

/// The work moves into a copy, and the guest goes on without it.
#[wasm_bindgen_test(unsupported = test)]
fn a_change_past_the_total_moves_into_the_copy_of_its_writer() {
    let reg = modules::registry();
    let mut world = hosted();
    let files = add_files(&mut world, 1, 6, 1);
    world.run();
    let link = world.cables[0].links[1];
    let work = world.devices[1].store_copy(link, &reg).unwrap();
    assert!(work.refused().values().any(|why| *why == Denial::Invalid));
    assert!(world.devices[1].let_go(link, &work, &reg));
    world.run();
    world.assert_alike();
    let taken = world.devices[0].project().attachment_ids();
    assert!(taken.contains(&files[0]) && !taken.contains(&files[5]));
    // The first ones and what adds no file get in.
    let depth = world.devices[1]
        .part
        .commit(&reg, common::peers::depth(42.0));
    world.devices[1].save(&reg);
    world.run();
    world.assert_alike();
    assert!(world.devices[2].keys().contains(&depth));
}

/// Files the host adds are its own business, and so are those of the project from before.
#[wasm_bindgen_test(unsupported = test)]
fn the_files_of_the_host_do_not_count() {
    let mut world = hosted();
    add_files(&mut world, 0, 10, 1);
    world.run();
    let files = add_files(&mut world, 1, 3, 100);
    world.run();
    world.assert_alike();
    let taken = world.devices[2].project();
    assert!(files.iter().all(|file| taken.attachment(*file).is_some()));
}

/// Files a guest names without having them count little, until they come.
#[wasm_bindgen_test(unsupported = test)]
fn files_named_first_and_given_later_count_too() {
    let reg = modules::registry();
    let mut world = hosted();
    let files = add_files(&mut world, 1, 10, 1);
    let kept = std::mem::take(&mut world.devices[1].disk.files);
    world.restart(1);
    world.connect_guest(1);
    world.run();
    let named = world.devices[0].project().attachment_ids();
    assert!(files.iter().all(|file| named.contains(file)));

    world.devices[1].disk.files = kept;
    world.restart(1);
    world.connect_guest(1);
    world.run();
    let after = held(&world);
    assert!(after.iter().all(|bytes| *bytes <= MOST), "{after:?}");
    assert!(after[1] >= 2 * FILE as u64, "{after:?}");
    world.devices[0].save(&reg);
    assert!(world.devices[0].project().missing_attachments().len() >= 5);
}

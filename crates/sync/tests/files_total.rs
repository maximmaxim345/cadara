//! How much the guests of a host may add to its project in files, all of them together.

mod common;

use common::messages::{frames, piece, ENTRIES};
use common::{Rng, World};
use project::{Access, Admission, AttachmentId, Change, ChangeBuilder, Denial, LogKey};
use serde_json::json;
use sync::Event;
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
    assert!(files.iter().all(|file| work.copy().is_given(*file)));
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

/// The first guest tells a file of 90,000 bytes and sends `sent` of them.
fn announce(world: &mut World, sent: usize) -> (AttachmentId, u64, Vec<u8>) {
    let bytes = Rng(5).bytes(90_000);
    let file = AttachmentId::of(&bytes);
    world.put(0, 0, frames(ENTRIES, &json!(world.naming(1, &[file]))));
    world.pump(0, 0);
    let (_, request, _) = world.wants(0, 0)[0];
    let parts = bytes[..sent].chunks(9_000).zip((0..).step_by(9_000));
    let pieces = parts.map(|(part, at)| piece(file, request, at, 90_000, part));
    world.put(0, 0, pieces.collect());
    world.pump(0, 0);
    assert!(goes_on(world));
    (file, request, bytes)
}

/// The second guest and the host go on for a while, with the first one silent.
fn go_on(world: &mut World) {
    let reg = modules::registry();
    for _ in 0..40 {
        world.now += 1_000;
        world.pump(1, 1);
        world.pump(1, 0);
        world.pump(0, 0);
        world.devices[0].save(&reg);
    }
}

/// Has `device` name `files` in one change.
fn name_files(world: &mut World, device: usize, files: &[AttachmentId]) -> LogKey {
    let reg = modules::registry();
    let device = &mut world.devices[device];
    let mut changes = ChangeBuilder::from(&device.part.project);
    for file in files {
        changes.push(Change::AddAttachment(*file));
    }
    device.part.project.apply_changes(changes, &reg).unwrap();
    device.save(&reg);
    device.project().log().last().unwrap().key()
}

/// The project has every file already, so the guest has to send none.
#[wasm_bindgen_test(unsupported = test)]
fn a_change_with_too_large_files_shuts_nobody_out() {
    let mut world = hosted();
    let files = add_files(&mut world, 0, 3, 1);
    world.run();
    world.devices[0].peer.take_changes_up_to(2 * FILE as u64);
    let fits = name_files(&mut world, 1, &files[..2]);
    let large = name_files(&mut world, 1, &files);
    world.run();
    assert!(goes_on(&world));
    for device in [0, 2] {
        let keys = world.devices[device].keys();
        assert!(keys.contains(&fits) && !keys.contains(&large), "{device}");
    }
    let link = world.cables[0].links[1];
    let work = world.devices[1].store_copy(link, &modules::registry());
    assert_eq!(work.unwrap().refused().get(&large), Some(&Denial::Invalid));
    let depth = world.devices[2]
        .part
        .commit(&modules::registry(), common::peers::depth(42.0));
    world.devices[2].save(&modules::registry());
    world.run();
    assert!(world.devices[0].keys().contains(&depth));
    let events = &world.devices[0].events;
    assert!(!events.iter().any(|event| matches!(event, Event::FilesFull)));
}

/// The host has a file for another project. A guest that names it with some of the project hears
/// the same as when it has not.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_of_another_project_does_not_count_for_a_change() {
    let secret = Rng(9).bytes(FILE);
    let file = AttachmentId::of(&secret);
    for has in [true, false] {
        let mut world = hosted();
        let mut files = add_files(&mut world, 0, 2, 1);
        world.run();
        if has {
            world.devices[0].disk.files.insert(file, secret.clone());
        }
        // The project shows it from now on.
        name_files(&mut world, 1, &[file]);
        world.run();
        world.devices[0].save(&modules::registry());
        world.restart(0);
        assert_eq!(world.devices[0].project().attachment(file).is_some(), has);
        world.devices[0].peer.take_files_up_to(MOST);
        world.devices[0].peer.take_changes_up_to(2 * FILE as u64);
        let cable = world.connect_guest(1);
        files.push(file);
        let key = name_files(&mut world, 1, &files);
        world.run();
        assert!(world.devices[0].keys().contains(&key), "{has}");
        assert!(world.cables[cable].errors.iter().all(Option::is_none));
    }
}

/// One of the host, or from before hosts refused it. Whoever joins gets it and its files.
#[wasm_bindgen_test(unsupported = test)]
fn a_change_with_too_large_files_in_the_project_reaches_everybody() {
    let mut world = hosted();
    let reg = modules::registry();
    for device in &mut world.devices {
        device.peer.take_changes_up_to(2 * FILE as u64);
    }
    let mut changes = ChangeBuilder::from(&world.devices[0].part.project);
    let files: Vec<_> = (0..4)
        .map(|n| changes.add_attachment(Rng(n).bytes(FILE)))
        .collect();
    let host = &mut world.devices[0];
    host.part.project.apply_changes(changes, &reg).unwrap();
    host.save(&reg);
    world.run();
    assert!(goes_on(&world));
    world.assert_alike();
    for device in [1, 2] {
        let project = world.devices[device].project();
        assert!(files.iter().all(|file| project.attachment(*file).is_some()));
        assert!(files.iter().all(|file| project.is_given(*file)));
    }
}

/// Somebody who says to send much and doesn't takes no room from others.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_that_never_comes_holds_up_nobody() {
    let reg = modules::registry();
    // Ten bytes, and all but the last ones.
    for sent in [10, 89_000] {
        let mut world = hosted();
        announce(&mut world, sent);
        let given = add_files(&mut world, 2, 1, 6)[0];
        let depth = world.devices[2]
            .part
            .commit(&reg, common::peers::depth(42.0));
        world.devices[2].save(&reg);
        world.now += 20_000;
        go_on(&mut world);
        assert!(world.devices[0].project().attachment(given).is_some());
        assert!(world.devices[0].keys().contains(&depth), "{sent}");
        assert!(goes_on(&world));
        assert!(held(&world)[0] <= MOST);
    }
}

/// Room is only made for what fits then, and nobody hears that the host has all the files it takes.
#[wasm_bindgen_test(unsupported = test)]
fn a_file_that_can_not_fit_takes_no_other_ones_place() {
    // More than the host takes at all, and more than a peer may have on its way.
    for total in [1 << 20, 1 << 30] {
        let mut world = hosted();
        let (file, request, bytes) = announce(&mut world, 63_000);
        world.now += 20_500;
        let large = AttachmentId::of(b"large");
        world.put(1, 0, frames(ENTRIES, &json!(world.naming(2, &[large]))));
        world.pump(1, 0);
        let (_, asked, _) = world.wants(1, 0)[0];
        world.put(1, 0, vec![piece(large, asked, 0, total, b"a")]);
        world.pump(1, 0);
        world.pump(0, 0);

        let rest = bytes[63_000..].chunks(9_000).zip((63_000..).step_by(9_000));
        let pieces = rest.map(|(part, at)| piece(file, request, at, 90_000, part));
        world.put(0, 0, pieces.collect());
        world.pump(0, 0);
        assert!(world.devices[0].project().attachment(file).is_some());
        let events = &world.devices[0].events;
        assert!(!events.iter().any(|event| matches!(event, Event::FilesFull)));
    }
}

/// One that is only slow keeps its place, however long it takes.
#[wasm_bindgen_test(unsupported = test)]
fn a_slow_file_arrives_beside_those_of_others() {
    let mut world = hosted();
    world.devices[0].peer.take_files_up_to(2 * MOST);
    // A byte a millisecond, a sixtieth of what a peer is expected to send.
    let (file, request, bytes) = announce(&mut world, 9_000);
    let others = add_files(&mut world, 2, 2, 6);
    for at in (9_000..90_000).step_by(9_000) {
        world.now += 9_000;
        let part = &bytes[at..at + 9_000];
        world.put(0, 0, vec![piece(file, request, at as u64, 90_000, part)]);
        world.pump(0, 0);
        world.pump(1, 1);
        world.pump(1, 0);
    }
    world.pump(0, 0);
    assert!(goes_on(&world));
    let taken = world.devices[0].project();
    assert!(taken.attachment(file).is_some());
    assert!(others.iter().all(|file| taken.attachment(*file).is_some()));
}

/// The host hears of it once, and the next session takes as much again, from the same people and
/// after a restart too.
#[wasm_bindgen_test(unsupported = test)]
fn a_new_session_takes_more_files() {
    let reg = modules::registry();
    let mut world = hosted();
    add_files(&mut world, 1, 8, 1);
    world.run();
    let full = |event: &&Event| matches!(event, Event::FilesFull);
    let events = &world.devices[0].events;
    assert_eq!(events.iter().filter(full).count(), 1);
    let link = world.cables[0].links[1];
    assert!(world.devices[1].keep_refused(link, &reg));
    world.run();
    let before = world.devices[0].project().attachments().count();
    assert!(before >= 3, "{before}");

    world.cut(0);
    world.cut(1);
    let host = &mut world.devices[0];
    let mut admission = Admission::new(&host.part.project);
    let user = world.devices[1].user;
    let project = &world.devices[0].part.project;
    let who = admission.replace(project, user, "Alex".into(), Access::Edit);
    world.devices[1].participant = Some(who.unwrap());
    world.devices[0].disk.admission = Some(admission.to_bytes().unwrap());
    world.restart(0);
    world.devices[0].peer.take_files_up_to(MOST);
    world.connect_guest(1);
    world.run();
    let files = add_files(&mut world, 1, 2, 300);
    world.run();
    world.devices[0].save(&reg);
    world.restart(0);
    world.devices[0].peer.take_files_up_to(MOST);
    world.connect_guest(1);
    let more = add_files(&mut world, 1, 1, 400);
    world.run();
    let taken = world.devices[0].project();
    let new = files.iter().chain(&more);
    assert_eq!(
        new.filter(|file| taken.attachment(**file).is_some())
            .count(),
        3
    );
}

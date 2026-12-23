//! Random edits on devices whose connections come, go and overtake each other, that lose files
//! and show drafts, while one more peer sends files of wrong sizes and bytes. Once all are
//! connected and at rest, every device holds the same entries and shows the same branches, parts,
//! solved sketches, review items, lost edits, files and drafts, natively and on the web.
//!
//! A failure prints its seed. `SYNC_SEED=<n>` runs one seed, `SYNC_SEEDS=<n>` the first n.

mod common;

use common::messages::{self, message, piece, ENTRIES, HELLO, LACKS, SUMMARY, WANT, WELCOME};
use common::peers::{depth, point, sketch_edit, FILLET};
use common::{Device, End, Rng, Wire, World};
use modeling_module::expression::Parameter;
use modeling_module::operation::sketch::{DistanceAxis, Point2D, SketchChange, SketchConstraint};
use modeling_module::persistent_data::{Delete, ModelingTransaction};
use modeling_module::ModelingModule;
use project::{AttachmentId, BranchId, ChangeBuilder, ModuleRegistry};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use sync::{Channel, LinkError, LinkId};
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

struct Seed(u64);

impl Drop for Seed {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("failing seed {0}, run it alone with SYNC_SEED={0}", self.0);
        }
    }
}

/// The seeds are run in as many parts at once.
const PARTS: u64 = 4;

type Counts = BTreeMap<&'static str, usize>;

fn edit(device: &mut Device, reg: &ModuleRegistry, rng: &mut Rng, made: &mut u128) {
    *made += 1;
    let size = f64::from(u8::try_from(5 + rng.below(20)).unwrap());
    let distance = |a: u128, b: u128| {
        sketch_edit(SketchChange::AddConstraint {
            id: Uuid::from_u128(1000 + *made),
            constraint: SketchConstraint::Distance {
                a: point(a),
                b: point(b),
                value: size,
                axis: DistanceAxis::Aligned,
            },
        })
    };
    let args = match rng.below(7) {
        0 => depth(size),
        1 => distance(0, 1),
        2 => distance(1, 2),
        3 => sketch_edit(SketchChange::MovePoint {
            id: point(2),
            pos: Point2D::new(size, 2.0 * size),
        }),
        4 => sketch_edit(SketchChange::DeletePoint { id: point(3) }),
        5 => ModelingTransaction::SetParameter(Parameter::new("w", size.to_string())),
        _ => ModelingTransaction::Delete(Delete {
            id: FILLET,
            name: "Fillet 2".into(),
        }),
    };
    device.part.commit(reg, args);
}

/// One action of the user of `device`.
fn act(
    device: &mut Device,
    reg: &ModuleRegistry,
    rng: &mut Rng,
    made: &mut u128,
    counts: &mut Counts,
) {
    let part = device.part.part;
    let project = &mut device.part.project;
    let what = match rng.below(20) {
        0..=8 => {
            edit(device, reg, rng, made);
            "edits"
        }
        9 | 10 => {
            project.undo_in(part);
            "undos"
        }
        11 => {
            project.redo_in(part);
            "redos"
        }
        12 | 13 => {
            let length = [10, 1000, 100_000][rng.below(3)];
            let bytes = rng.bytes(length);
            device.add_file(bytes, reg);
            "files"
        }
        14 => {
            *made += 1;
            let view = project.create_view(reg).unwrap();
            let mut cb = ChangeBuilder::from(&view);
            let path = format!("/Plate {}", rng.below(3));
            let path = path.try_into().unwrap();
            let _ = view.create_document::<ModelingModule>(&mut cb, path);
            project.apply_changes(cb, reg).unwrap();
            "documents"
        }
        15 => {
            *made += 1;
            let name = format!("Branch {made}");
            project
                .create_branch(BranchId::new(), &name, reg)
                .expect("its name is new");
            "branches"
        }
        16 | 17 => {
            let branches = project.branches(reg).unwrap();
            let branch = branches[rng.below(branches.len())].id;
            project.switch_branch(branch);
            // The start of the bracket is on every branch.
            "switches"
        }
        _ => {
            let branches = project.branches(reg).unwrap();
            let from = branches[rng.below(branches.len())].id;
            let taken = project.heads();
            match project.merge_branch_at(from, project.current_branch(), taken) {
                Ok(()) => "merges",
                Err(_) => "refused merges",
            }
        }
    };
    *counts.entry(what).or_default() += 1;
}

/// What a device shows of every branch, with the sketches as solved and the errors of the build.
fn shown(device: &Device, reg: &ModuleRegistry) -> Vec<String> {
    let project = device.project();
    let mut out = Vec::new();
    for branch in project.branches(reg).unwrap() {
        let view = project.create_view_at(reg, branch.id, u64::MAX).unwrap();
        let documents = view.documents().map(|d| (d.id, d.path().cloned()));
        let mut documents: Vec<String> = documents.map(|d| format!("{d:?}")).collect();
        documents.sort();
        let part = view.open_data_by_id::<ModelingModule>(device.part.part);
        let built = part.map(|part| {
            let model = part.persistent.build();
            let bits = model.sketches.iter().map(|(id, sketch)| {
                let points = sketch.points.iter();
                let points = points.map(|(_, p)| (p.pos.x.to_bits(), p.pos.y.to_bits()));
                (*id, points.collect::<Vec<_>>())
            });
            let bits: Vec<_> = bits.collect();
            format!("{:?} {bits:?} {:?}", part.persistent, model.errors)
        });
        let items = project.review_items(reg, branch.id).unwrap();
        let lost = project.lost_edits(reg, branch.id).unwrap();
        let reports = view.reports();
        out.push(format!(
            "{branch:?} {documents:?} {built:?} {items:?} {lost:?} {reports:?}"
        ));
    }
    out
}

/// A peer that says it has the entries of a device and gives files as it likes.
struct Mallory {
    victim: usize,
    link: LinkId,
    wire: Rc<RefCell<Wire>>,
}

impl Mallory {
    fn connect(world: &mut World, victim: usize) -> Self {
        let peer = &mut world.devices[victim].peer;
        let link = peer.connect();
        peer.share(link);
        Self {
            victim,
            link,
            wire: Rc::default(),
        }
    }

    /// Answers what came and lets the victim read it, returning how that ended the connection.
    fn go_on(&self, world: &mut World, rng: &mut Rng) -> Option<LinkError> {
        let frames = std::mem::take(&mut self.wire.borrow_mut().to[1]);
        for (_, frame) in frames {
            let (kind, body) = messages::read(&frame);
            let answers = match kind {
                HELLO => vec![frame],
                WELCOME => {
                    let mut own = body;
                    own["peer"] = json!(Uuid::from_u128(666));
                    vec![message(WELCOME, &own)]
                }
                SUMMARY => {
                    // Only what a device stored, since other content may get the keys of the rest.
                    let from = &world.devices[rng.below(world.devices.len())];
                    let log = from.project().log()[..from.stored].to_vec();
                    let empty = json!({"stored": {}, "held": {}, "refused": {}, "files": 0});
                    let mut out = vec![message(SUMMARY, &empty)];
                    for entry in log {
                        out.extend(messages::frames(ENTRIES, &json!([entry])));
                    }
                    out
                }
                WANT => {
                    let (file, request, offset) = messages::wants([&frame])[0];
                    let length = [0, 10, 1000, 60_000][rng.below(4)];
                    let wrong = rng.bytes(length);
                    let n = length as u64;
                    let total = [offset + n, n, 10, 1000, 100_000, 1 << 30, u64::MAX];
                    let total = total[rng.below(total.len())];
                    let offset = [offset, offset, offset, 0, 7][rng.below(5)];
                    match rng.below(4) {
                        0 => vec![],
                        1 => vec![message(LACKS, &json!(file))],
                        _ => vec![piece(file, request, offset, total, &wrong)],
                    }
                }
                _ => vec![],
            };
            let to = &mut self.wire.borrow_mut().to[0];
            to.extend(answers.into_iter().map(|a| (Channel::Reliable, a)));
        }
        let mut end = End {
            wire: Rc::clone(&self.wire),
            side: 0,
        };
        let now = world.now;
        let victim = &mut world.devices[self.victim];
        victim.pump(self.link, &mut end, &world.reg, now).err()
    }
}

/// The drafts `device` shows, its own as `own`.
fn drafts(device: &Device, own: Option<&Value>) -> BTreeSet<String> {
    let others = device.peer.unsaved();
    let others = others.map(|unsaved| unsaved.json.to_owned());
    others.chain(own.map(ToString::to_string)).collect()
}

fn run(seed: u64, counts: &mut Counts) {
    let _seed = Seed(seed);
    let rng = &mut Rng(seed);
    let devices = 3 + rng.below(2);
    let mut world = World::new(devices as u128);
    let reg = modules::registry();
    let mut made = 0;
    let mut own: Vec<Option<Value>> = vec![None; devices];
    let mut mallory: Option<Mallory> = None;
    // A host in the middle, or everybody with everybody.
    let star = rng.chance(60);
    let pair = |rng: &mut Rng| {
        let a = rng.below(devices);
        let b = if star && a > 0 {
            0
        } else {
            (a + 1 + rng.below(devices - 1)) % devices
        };
        (a, b)
    };
    let open = |world: &World| -> Vec<usize> {
        let cables = world.cables.iter().enumerate();
        cables
            .filter(|(_, c)| c.errors.iter().all(Option::is_none))
            .map(|(i, _)| i)
            .collect()
    };
    for _ in 0..200 {
        world.now += 400;
        let cables = open(&world);
        if rng.chance(45) {
            match mallory.take() {
                None => {
                    let victim = rng.below(devices);
                    mallory = Some(Mallory::connect(&mut world, victim));
                }
                Some(peer) if rng.chance(8) => {
                    world.devices[peer.victim].peer.disconnect(peer.link);
                    *counts.entry("hostile left").or_default() += 1;
                }
                Some(peer) => match peer.go_on(&mut world, rng) {
                    None => mallory = Some(peer),
                    Some(LinkError::Broken(_)) => {
                        *counts.entry("hostile caught").or_default() += 1;
                    }
                    Some(error) => panic!("{error}"),
                },
            }
        }
        match rng.below(100) {
            0..=19 => {
                let device = &mut world.devices[rng.below(devices)];
                act(device, &reg, rng, &mut made, counts);
            }
            20..=29 => world.devices[rng.below(devices)].save(&reg),
            30..=36 => {
                let (a, b) = pair(rng);
                let cable = world.connect(a, b);
                let room = [None, Some(1), Some(3)][rng.below(3)];
                world.cables[cable].wire.borrow_mut().room = room;
            }
            37..=39 if !cables.is_empty() => {
                world.cut(cables[rng.below(cables.len())]);
                *counts.entry("cuts").or_default() += 1;
            }
            40 => {
                let device = rng.below(devices);
                let files: Vec<AttachmentId> =
                    world.devices[device].disk.files.keys().copied().collect();
                for file in files {
                    if rng.chance(50) {
                        world.devices[device].disk.files.remove(&file);
                        *counts.entry("lost files").or_default() += 1;
                    }
                }
                world.restart(device);
                own[device] = None;
                mallory = mallory.filter(|peer| peer.victim != device);
                *counts.entry("restarts").or_default() += 1;
            }
            41..=45 => {
                let device = rng.below(devices);
                let peer = &mut world.devices[device].peer;
                let slot = Uuid::from_u128(1);
                if rng.chance(70) {
                    made += 1;
                    let value = json!([device, made]);
                    peer.set_unsaved(slot, &value).unwrap();
                    own[device] = Some(value);
                } else {
                    peer.clear_unsaved(slot);
                    own[device] = None;
                }
                *counts.entry("drafts").or_default() += 1;
            }
            _ if !cables.is_empty() => {
                world.pump(cables[rng.below(cables.len())], rng.below(2));
            }
            _ => {}
        }
    }
    let duplicates = world.devices.iter().flat_map(|d| &d.events);
    let duplicates = duplicates.map(|event| match event {
        sync::Event::Received(delivery) => {
            assert_eq!(delivery.refused, 0);
            delivery.duplicates
        }
        _ => 0,
    });
    *counts.entry("duplicates").or_default() += duplicates.sum::<usize>();
    if let Some(peer) = mallory {
        world.devices[peer.victim].peer.disconnect(peer.link);
    }
    // Who is connected stays so: nothing has to wait for a new connection.
    for device in 1..devices {
        let ends = [[0, device], [device, 0]];
        if !open(&world)
            .iter()
            .any(|&c| ends.contains(&world.cables[c].ends))
        {
            world.connect(0, device);
        }
    }
    world.run();
    // Another device may repeat a draft whose author left, until nobody said it for a while.
    for _ in 0..4 {
        world.now += 10_000;
        world.run();
    }
    let all: BTreeSet<String> = own.iter().flatten().map(ToString::to_string).collect();
    for (device, own) in world.devices.iter().zip(&own) {
        assert_eq!(drafts(device, own.as_ref()), all);
    }
    for device in &mut world.devices {
        device.part.project.switch_branch(BranchId::main());
    }
    world.assert_alike();
    let first = shown(&world.devices[0], &reg);
    for device in &world.devices[1..] {
        assert_eq!(first, shown(device, &reg));
    }
    // A device that opens everything from its disk shows the same.
    world.restart(0);
    assert_eq!(first, shown(&world.devices[0], &reg));
    for cable in 0..world.cables.len() {
        world.cut(cable);
    }
    let last = world.connect(0, 1);
    world.run();
    // Both ask for each file nobody has, and the second tells its draft.
    let files = 4 * world.devices[0].project().missing_attachments().len();
    let draft = usize::from(own[1].is_some());
    assert_eq!(
        world.messages(last),
        6 + files + draft,
        "a second exchange adds nothing"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn random_edits_and_connections_end_alike_on_every_device() {
    let number = |name| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    let seeds = match number("SYNC_SEED") {
        Some(seed) => seed..seed + 1,
        None => {
            0..number("SYNC_SEEDS").unwrap_or(if cfg!(target_arch = "wasm32") { 10 } else { 40 })
        }
    };
    let all = seeds.end - seeds.start;
    let some = |part: u64| {
        let mut counts = Counts::new();
        for seed in seeds.clone().filter(|seed| seed % PARTS == part) {
            run(seed, &mut counts);
        }
        counts
    };
    let mut counts = Counts::new();
    let mut add = |part: Counts| {
        for (kind, n) in part {
            *counts.entry(kind).or_default() += n;
        }
    };
    if cfg!(target_arch = "wasm32") {
        (0..PARTS).map(some).for_each(add);
    } else {
        std::thread::scope(|scope| {
            let parts = (0..PARTS).map(|part| scope.spawn(move || some(part)));
            let parts: Vec<_> = parts.collect();
            for part in parts {
                add(part.join().expect("a seed failed, named above"));
            }
        });
    }
    println!("{counts:?}");
    if all >= 40 {
        let kinds = [
            "undos",
            "files",
            "branches",
            "merges",
            "cuts",
            "restarts",
            "duplicates",
            "lost files",
            "drafts",
            "hostile left",
            "hostile caught",
        ];
        for kind in kinds {
            assert!(
                counts.get(kind).is_some_and(|n| *n > 10),
                "{kind}: {counts:?}"
            );
        }
    }
}

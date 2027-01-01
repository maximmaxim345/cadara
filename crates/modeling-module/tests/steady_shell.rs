//! A Shell gives the same walls in the same order every time, wherever its part lies in memory.

use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::lid::Lid;
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::thread_step::{ThreadKind, ThreadLength, ThreadStep};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use occara::shape::{Face, Shape};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

mod common;
use common::threads::{extrude, rod, threaded};
use common::{add, rect_sketch};

const TRIES: usize = 20;

/// What `build` answers on each of [`TRIES`] tries, four at once.
fn answers(build: impl Fn() -> Vec<String> + Sync) -> Vec<Vec<String>> {
    let started = AtomicUsize::new(0);
    let answers = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while started.fetch_add(1, Ordering::Relaxed) < TRIES {
                    let answer = build();
                    answers.lock().unwrap().push(answer);
                }
            });
        }
    });
    answers.into_inner().unwrap()
}

/// Every face of `shape` in its order, by its middle and area.
fn faces(shape: &Shape) -> Vec<String> {
    let told = |face: Face| {
        let middle = face.centroid().expect("a face has a middle");
        let [x, y, z] = [middle.x(), middle.y(), middle.z()];
        format!("{x:?} {y:?} {z:?} {:?}", face.area())
    };
    shape.faces().map(told).collect()
}

/// The largest flat face of `shape` at height `z`.
fn flat_at(shape: &Shape, z: f64) -> Face {
    shape
        .faces()
        .filter(|face| face.surface().as_plane().is_some())
        .filter(|face| face.centroid().is_some_and(|c| (c.z() - z).abs() < 1e-6))
        .max_by(|a, b| a.area().unwrap().total_cmp(&b.area().unwrap()))
        .expect("a flat face up there")
}

/// Adds a Shell with walls of `wall`, open at the largest flat face at height `z`.
fn shell(pd: &mut PersistentData, id: u128, z: f64, wall: f64) {
    let built = pd.build();
    let open = Shape::from_face(&flat_at(&built.shape, z));
    let shell = Shell {
        thickness: -wall,
        faces: vec![built.names.reference(&open, &built.shape).unwrap()],
    };
    add(pd, id, ModelingOperation::Shell(shell));
}

/// The faces of `built` in their order and what each is called.
fn named_faces(built: &BuiltModel) -> Vec<String> {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid());
    let names = built.shape.faces().map(|face| {
        let name = built.names.name_of(&Shape::from_face(&face));
        format!("{:?}", name.expect("it has a name"))
    });
    let told = faces(&built.shape).into_iter().zip(names);
    told.map(|(face, name)| format!("{face} {name}")).collect()
}

#[track_caller]
fn assert_all_alike(answers: &[Vec<String>]) {
    assert_eq!(answers.len(), TRIES);
    let other = answers.iter().filter(|answer| **answer != answers[0]);
    assert_eq!(other.count(), 0, "answers unlike the first");
}

#[test]
fn a_part_with_a_lid_hollows_in_the_same_order_every_time() {
    let mut pd = PersistentData::default();
    let ground = SketchPlane::World(Plane::XY);
    let sketch = rect_sketch(ground, 1000, (0.0, 0.0), (60.0, 40.0));
    extrude(&mut pd, 200, sketch, 20.0, ExtrudeMode::Add);
    shell(&mut pd, 300, 20.0, 2.0);
    let open = pd.build();
    let rim = Shape::from_face(&flat_at(&open.shape, 20.0));
    let lid = Lid {
        rim: open.names.reference(&rim, &open.shape),
        ..Lid::default()
    };
    add(&mut pd, 400, ModelingOperation::Lid(lid));
    shell(&mut pd, 500, 22.0, 0.5);
    assert_all_alike(&answers(|| named_faces(&pd.build())));
}

#[test]
fn a_cup_hollowed_again_from_its_floor_fails_every_time() {
    let mut pd = rod(10.0, 12.0);
    shell(&mut pd, 300, 0.0, 2.0);
    shell(&mut pd, 400, 10.0, 0.4);
    let failures = answers(|| pd.build().errors.iter().map(|e| e.to_string()).collect());
    assert_eq!(failures[0].len(), 1);
    assert_all_alike(&failures);
}

/// A rod with the thread of a jar lid on its round side.
fn jar() -> PersistentData {
    let mut pd = rod(30.0, 20.0);
    let thread = ThreadStep {
        kind: ThreadKind::JarLid,
        pitch: 5.0,
        length: ThreadLength::Distance { length: 8.0 },
        play: ThreadKind::JarLid.usual_play(),
        ..ThreadStep::default()
    };
    let built = threaded(&mut pd, thread);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    pd
}

/// The faces of `solid` hollowed from its top with walls of `wall`, crossed in the given `order`, if the kernel finds them.
fn hollowed(solid: &Shape, wall: f64, order: u32) -> Option<Vec<String>> {
    let mut builder = solid.shell();
    builder
        .faces_to_remove(&[&flat_at(solid, 20.0)])
        .offset(-wall)
        .intersect_all(true)
        .order(order);
    Some(faces(&builder.build().ok()?))
}

#[test]
fn a_rod_with_a_thread_hollows_the_same_way_every_time() {
    let jar = jar();
    let solid = jar.build().shape;
    for wall in [3.0, 6.0] {
        let mut pd = jar.clone();
        shell(&mut pd, 950, 20.0, wall);
        let built = named_faces(&pd.build());
        // Which order is the first to build depends on how the platform rounds.
        let order = (0..4).find(|order| hollowed(&solid, wall, *order).is_some());
        let order = order.expect("the step built it in one of them");
        // Only the Shell step is at stake, and the thread takes seconds, so the other tries hollow copies of the rod,
        // which lie elsewhere in memory.
        let copies = (0..TRIES).map(|_| solid.deep_copy().unwrap());
        let copies = Mutex::new(copies.collect::<Vec<_>>());
        let tries = answers(|| {
            let copy = copies.lock().unwrap().pop().expect("one for each try");
            hollowed(&copy, wall, order).expect("the kernel builds the walls")
        });
        assert_all_alike(&tries);
        let mut told = built.iter().zip(&tries[0]);
        assert!(built.len() == tries[0].len() && told.all(|(a, b)| a.starts_with(b)));
    }
}

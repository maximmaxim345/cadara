//! Body picks after a curve of the body's profile was deleted and drawn again, or the region picked again.

use modeling_module::body::{Body, BodyId, PartId};
use modeling_module::operation::combine::{Combine, CombineMode};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::Sweep;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    BuiltModel, ModelingTransaction, PersistentData, RenameBody,
};
use modeling_module::placement::Placement;
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::session_data::SessionData;
use modeling_module::step_error::{CombineError, MoveError, PatternError, StepWarning, WalkError};
use module::DataSection;
use std::f64::consts::TAU;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const PROFILE: u128 = 1;
const PATH: u128 = 2;
const MAKER: u128 = 20;
const COPIES: u128 = 25;
const PICKING: u128 = 30;
const REDRAWN: u128 = 9000;

type Corners = ((f64, f64), (f64, f64));

/// Off the Z axis on XZ, so its full revolve is a ring.
const RING: Corners = ((5.0, 0.0), (10.0, 3.0));
/// With one line on the Z axis, which sweeps no face.
const SHAFT: Corners = ((0.0, 0.0), (10.0, 3.0));

#[derive(Debug, Clone, Copy, PartialEq)]
enum Made {
    Extruded,
    Revolved(f64),
    /// Along a circle, so without caps.
    SweptAround,
}

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn profile(plane: Plane, (min, max): Corners) -> Sketch {
    rect_sketch(SketchPlane::World(plane), 100, min, max)
}

/// `sketch` with the curves at `lines` deleted and drawn again where they were, so they come last.
fn redraw(sketch: &Sketch, lines: &[usize]) -> Sketch {
    let mut again = sketch.clone();
    again.entities.clear();
    let (mut redrawn, mut kept) = (vec![], vec![]);
    for (line, (entity, curve)) in sketch.entities.iter().cloned().enumerate() {
        if lines.contains(&line) {
            redrawn.push((id(REDRAWN + line as u128), curve));
        } else {
            kept.push((entity, curve));
        }
    }
    again.entities.extend(kept.into_iter().chain(redrawn));
    again
}

/// Every region of `sketch`, each as a click on it stores it.
fn picks(sketch: &Sketch) -> Vec<RegionRef> {
    build_profile(id(PROFILE), sketch)
        .regions
        .iter()
        .map(|region| RegionRef {
            key: region.key.clone(),
            probe: region.probe,
            boundary: region.key.boundary.clone(),
            pattern: None,
            accepted: vec![],
        })
        .collect()
}

/// The bodies `made` of the regions `picked` in `sketch`.
fn part(made: Made, sketch: Sketch, picked: Vec<RegionRef>) -> PersistentData {
    let mut pd = PersistentData::default();
    let regions = RegionSelection::Regions(picked);
    add(&mut pd, PROFILE, ModelingOperation::Sketch(sketch));
    let operation = match made {
        Made::Extruded => ModelingOperation::Extrude(Extrude {
            sketch_id: id(PROFILE),
            extent: ExtrudeExtent::Blind { depth: 4.0 },
            picked_mode: Some(ExtrudeMode::NewBody),
            regions,
            ..Extrude::default()
        }),
        Made::Revolved(angle) => ModelingOperation::Revolve(Revolve {
            sketch_id: id(PROFILE),
            axis: Some(Axis::world(WorldAxis::Z)),
            angle,
            mode: ExtrudeMode::NewBody,
            regions,
            extent: RevolveExtent::OneSide,
            owns_faces: false,
        }),
        Made::SweptAround => {
            let mut path = rect_sketch(SketchPlane::World(Plane::XY), 300, (0.0, 0.0), (1.0, 1.0));
            let center = SketchPoint {
                pos: Point2D::new(30.0, 0.0),
                fixed: false,
            };
            path.points = vec![(id(390), center)];
            path.entities = vec![(
                id(391),
                SketchEntity::Circle {
                    center: id(390),
                    radius: 22.5,
                },
            )];
            add(&mut pd, PATH, ModelingOperation::Sketch(path));
            ModelingOperation::Sweep(Sweep {
                profile_sketch: id(PROFILE),
                regions,
                path_sketch: id(PATH),
                path: vec![id(391)],
                chain: false,
                mode: ExtrudeMode::NewBody,
                ..Sweep::default()
            })
        }
    };
    add(&mut pd, MAKER, operation);
    pd
}

fn ring(sketch: Sketch, picked: Vec<RegionRef>) -> PersistentData {
    part(Made::Revolved(TAU), sketch, picked)
}

/// The line whose side face named the ring before, so drawing it again loses the ring's id.
const SEED: usize = 0;

/// The ring and its id before its seed line is drawn again, and the ring after that.
fn redrawn_ring() -> (BodyId, PersistentData) {
    let sketch = profile(Plane::XZ, RING);
    let before = ring(sketch.clone(), picks(&sketch));
    let old = only_body(&before.build());
    let after = ring(redraw(&sketch, &[SEED]), picks(&sketch));
    let now = only_body(&after.build());
    assert_ne!(old, now, "the ring has another id");
    (old, after)
}

fn only_body(built: &BuiltModel) -> BodyId {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let [body] = &built.bodies[..] else {
        panic!("one body, not {}", built.bodies.len());
    };
    body.id.clone()
}

fn mirrored(body: BodyId) -> ModelingOperation {
    ModelingOperation::Pattern(Pattern::Mirror {
        source: PatternSource::Bodies {
            bodies: vec![body],
            new_body: true,
        },
        plane: SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::XY)),
            distance: -8.0,
        },
    })
}

fn moved(body: BodyId) -> ModelingOperation {
    ModelingOperation::Move(MoveBody {
        body: Some(body),
        pivot: [0.0; 3],
        placement: Placement {
            translation: [0.0, 0.0, 50.0],
            rotation_deg: [0.0; 3],
        },
    })
}

#[test]
fn a_body_is_found_again_whichever_line_of_its_profile_is_redrawn() {
    let cases = [
        (Made::Extruded, Plane::XY, RING),
        (Made::Revolved(1.0), Plane::XZ, RING),
        (Made::Revolved(TAU), Plane::XZ, RING),
        (Made::Revolved(TAU), Plane::XZ, SHAFT),
        (Made::SweptAround, Plane::XZ, RING),
    ];
    for (made, plane, corners) in cases {
        let sketch = profile(plane, corners);
        let old = only_body(&part(made, sketch.clone(), picks(&sketch)).build());
        for line in 0..4 {
            let again = redraw(&sketch, &[line]);
            let built = part(made, again.clone(), picks(&sketch)).build();
            let found = built.body(&old).map(|body| body.id.clone());
            assert_eq!(found, Some(only_body(&built)), "{made:?} line {line}");
            // The cap a full turn lacks names the outline the region had.
            if matches!(made, Made::Extruded | Made::Revolved(1.0)) {
                let picked = picks(&again);
                let built = part(made, again, picked).build();
                let found = built.body(&old).map(|body| body.id.clone());
                assert_eq!(found, Some(only_body(&built)), "{made:?} repicked, {line}");
            }
        }
    }
}

#[test]
fn a_copy_of_a_redrawn_ring_is_found_again() {
    let (old, mut after) = redrawn_ring();
    let sketch = profile(Plane::XZ, RING);
    let mut before = ring(sketch.clone(), picks(&sketch));
    add(&mut before, COPIES, mirrored(old.clone()));
    let copy = before.build().bodies[1].id.clone();
    assert_eq!(copy.step, id(COPIES));
    add(&mut after, COPIES, mirrored(old));
    let built = after.build();
    assert_ne!(built.bodies[1].id, copy);
    let found = built.body(&copy).expect("the copy is found again");
    assert_eq!(found.id, built.bodies[1].id);
}

/// Adds `operation`, which picks the ring by the id it had, and asserts it builds what picking
/// the ring now does, warns once per field and stops warning once that is accepted.
fn assert_repaired(mut pd: PersistentData, operation: ModelingOperation, missing: &[WalkError]) {
    let mut picked_now = pd.clone();
    let ring = pd.build();
    let mut now = operation.clone();
    now.replace_bodies(|id| ring.body(id).map(|body| body.id.clone()));
    assert_ne!(now, operation);
    add(&mut picked_now, PICKING, now);
    add(&mut pd, PICKING, operation);

    let built = pd.build();
    let expected = picked_now.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), expected.bodies.len());
    assert_eq!(built.shape.bounding_box(), expected.shape.bounding_box());
    assert!((built.shape.volume() - expected.shape.volume()).abs() < 1e-6);

    let warnings = |built: &BuiltModel| -> Vec<StepWarning> {
        let of_step = built.warnings.iter().filter(|w| w.step == id(PICKING));
        of_step.cloned().collect()
    };
    let warned = warnings(&built);
    let again: Vec<_> = warned.iter().filter_map(|w| w.pick_again.clone()).collect();
    assert_eq!(again, missing);
    for warning in warned {
        assert_eq!(
            warning.message,
            "A picked body was repaired from its profile, check it."
        );
        pd.apply(warning.accept.expect("Looks right keeps the body"));
    }
    assert_eq!(pd, picked_now);
    assert!(warnings(&pd.build()).is_empty());
}

#[test]
fn a_pattern_of_a_redrawn_ring_copies_it_with_a_warning() {
    let (old, pd) = redrawn_ring();
    let operation = ModelingOperation::Pattern(Pattern::Linear {
        source: PatternSource::Bodies {
            bodies: vec![old],
            new_body: false,
        },
        direction: Axis::world(WorldAxis::Z),
        count: 3,
        spacing: 10.0,
    });
    assert_repaired(pd, operation, &[PatternError::MissingBody.into()]);
}

#[test]
fn a_mirror_of_a_redrawn_ring_copies_it_with_a_warning() {
    let (old, pd) = redrawn_ring();
    assert_repaired(pd, mirrored(old), &[PatternError::MissingBody.into()]);
}

#[test]
fn a_move_of_a_redrawn_ring_moves_it_with_a_warning() {
    let (old, pd) = redrawn_ring();
    assert_repaired(pd, moved(old), &[MoveError::MissingBody.into()]);
}

#[test]
fn a_combine_finds_a_redrawn_target_and_tool() {
    let (old, mut pd) = redrawn_ring();
    // A block through the ring's inner wall.
    let square = rect_sketch(SketchPlane::World(Plane::XY), 500, (4.5, 0.0), (5.5, 1.0));
    add(&mut pd, 50, ModelingOperation::Sketch(square));
    let block = Extrude {
        sketch_id: id(50),
        extent: ExtrudeExtent::Blind { depth: 1.0 },
        picked_mode: Some(ExtrudeMode::NewBody),
        ..Extrude::default()
    };
    add(&mut pd, 51, ModelingOperation::Extrude(block));
    let block = pd.build().bodies[1].id.clone();
    let combine = |target: &BodyId, tool: &BodyId| {
        ModelingOperation::Combine(Combine {
            target: Some(target.clone()),
            tools: vec![tool.clone()],
            mode: CombineMode::Join,
            keep_tools: false,
        })
    };
    let (target, tool) = (combine(&old, &block), combine(&block, &old));
    assert_repaired(pd.clone(), target, &[CombineError::MissingTarget.into()]);
    assert_repaired(pd, tool, &[CombineError::MissingTool.into()]);
}

#[test]
fn a_redrawn_ring_keeps_its_name_its_number_and_its_eye() {
    let (old, mut pd) = redrawn_ring();
    pd.apply(ModelingTransaction::RenameBody(RenameBody {
        id: old.clone(),
        new_name: "Ring".into(),
    }));
    let mut session = SessionData::default();
    session.hidden_parts.insert(PartId::Body(old));
    let built = pd.build_session(&session);
    let now = &built.bodies[0];
    assert_eq!(pd.body_name_in(&built, &now.id), Some("Ring"));
    assert_eq!(now.number, 1);
    assert_eq!(built.parts_of(&session.hidden_parts, &now.id).count(), 1);
    assert!(built.shape.solids().is_empty(), "the ring stays hidden");
}

/// The profiles of two equal rings, one above the other, in one sketch.
fn two_rings() -> Sketch {
    let mut both = profile(Plane::XZ, RING);
    let upper = rect_sketch(both.plane.clone(), 200, (5.0, 20.0), (10.0, 23.0));
    both.points.extend(upper.points);
    both.entities.extend(upper.entities);
    both
}

/// The body of `built` whose lowest point is at the height `z`.
fn body_at(built: &BuiltModel, z: f64) -> BodyId {
    built
        .bodies
        .iter()
        .find(|b| {
            b.shape
                .bounding_box()
                .is_some_and(|(min, _)| (min[2] - z).abs() < 1e-3)
        })
        .expect("a body starts there")
        .id
        .clone()
}

#[test]
fn of_two_equal_rings_each_pick_finds_its_own() {
    let sketch = two_rings();
    let built = ring(sketch.clone(), picks(&sketch)).build();
    let (lower, upper) = (body_at(&built, 0.0), body_at(&built, 20.0));
    // The seed line of each ring.
    let built = ring(redraw(&sketch, &[0, 4]), picks(&sketch)).build();
    assert_eq!(built.bodies.len(), 2);
    let found = |old: &BodyId| built.body(old).expect("the ring is found again").id.clone();
    assert_ne!(found(&lower), lower);
    assert_ne!(found(&upper), upper);
    assert_eq!(found(&lower), body_at(&built, 0.0));
    assert_eq!(found(&upper), body_at(&built, 20.0));
}

/// Cuts a slab one unit high at the height `z` out of every body of `pd`.
fn cut_slab(pd: &mut PersistentData, z: f64) {
    let plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: z,
    };
    let slab = rect_sketch(plane, 600, (-50.0, -50.0), (50.0, 50.0));
    add(pd, 40, ModelingOperation::Sketch(slab));
    let cut = Extrude {
        sketch_id: id(40),
        extent: ExtrudeExtent::Blind { depth: 1.0 },
        picked_mode: Some(ExtrudeMode::Subtract),
        ..Extrude::default()
    };
    add(pd, 41, ModelingOperation::Extrude(cut));
}

#[test]
fn a_ring_a_cut_split_is_lost_when_its_naming_line_is_redrawn() {
    let sketch = profile(Plane::XZ, RING);
    let halves = |profile: Sketch| {
        let mut pd = ring(profile, picks(&sketch));
        cut_slab(&mut pd, 1.0);
        pd
    };
    let before = halves(sketch.clone()).build();
    assert_eq!(before.bodies.len(), 2);
    let ring = before.bodies.iter().find(|b| b.id.step == id(MAKER));
    let lower = ring.expect("a half keeps the id of the ring").id.clone();
    assert_eq!(lower, body_at(&before, 0.0));

    let mut after = halves(redraw(&sketch, &[SEED]));
    after.apply(ModelingTransaction::RenameBody(RenameBody {
        id: lower.clone(),
        new_name: "Lower".into(),
    }));
    let built = after.build();
    assert_eq!(built.bodies.len(), 2);
    let named = |b: &Body| after.body_name_in(&built, &b.id) == Some("Lower");
    assert!(!built.bodies.iter().any(named));
    assert_lost(after, &lower);
}

#[test]
fn a_ring_moved_before_a_cut_split_it_is_found_again() {
    let (old, mut pd) = redrawn_ring();
    add(&mut pd, PICKING, moved(old));
    cut_slab(&mut pd, 51.0);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 2);
    let warned = built.warnings.iter().filter(|w| w.step == id(PICKING));
    assert_eq!(warned.count(), 1);
}

#[test]
fn a_pattern_of_a_ring_picked_by_its_old_and_its_new_id_copies_it_once() {
    let (old, mut pd) = redrawn_ring();
    let now = only_body(&pd.build());
    let copying = |bodies: Vec<BodyId>| {
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Bodies {
                bodies,
                new_body: true,
            },
            direction: Axis::world(WorldAxis::Z),
            count: 2,
            spacing: 10.0,
        })
    };
    add(&mut pd, COPIES, copying(vec![old, now.clone()]));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 2);
    let warning = built.warnings.iter().find(|w| w.step == id(COPIES));
    let accept = warning.expect("the old id is repaired").accept.clone();
    pd.apply(accept.expect("Looks right keeps the ring"));
    let stored = pd.steps().iter().find(|step| step.id == id(COPIES));
    let stored = stored.expect("the pattern is there");
    assert_eq!(stored.operation, copying(vec![now]));
}

#[test]
fn a_ring_is_found_again_with_lines_ending_on_its_profile() {
    let mut sketch = profile(Plane::XZ, RING);
    for (tee, x) in (0u128..).zip([6.0, 7.0, 8.0, 9.0]) {
        let at = 700 + 10 * tee;
        for (point, y) in [(at, 3.0), (at + 1, 6.0)] {
            let pos = Point2D::new(x, y);
            sketch
                .points
                .push((id(point), SketchPoint { pos, fixed: false }));
        }
        let (start, end) = (id(at), id(at + 1));
        sketch
            .entities
            .push((id(at + 2), SketchEntity::Line { start, end }));
    }
    let picked = picks(&sketch);
    assert_eq!(picked[0].boundary.len(), 8);
    let old = only_body(&ring(sketch.clone(), picked.clone()).build());
    let built = ring(redraw(&sketch, &[SEED]), picked).build();
    let now = only_body(&built);
    assert_ne!(old, now);
    let found = built.body(&old).expect("the ring is found again");
    assert_eq!(found.id, now);
}

/// Asserts that no body of `pd` stands for `old`, and that a Move of it says so.
fn assert_lost(mut pd: PersistentData, old: &BodyId) {
    let built = pd.build();
    assert!(!built.bodies.is_empty());
    assert!(built.body(old).is_none());
    add(&mut pd, PICKING, moved(old.clone()));
    let built = pd.build();
    assert!(built
        .errors
        .iter()
        .any(|e| e.step == id(PICKING) && e.error == MoveError::MissingBody.into()));
}

#[test]
fn a_ring_deleted_beside_an_equal_one_is_lost() {
    let sketch = two_rings();
    let built = ring(sketch.clone(), picks(&sketch)).build();
    let upper = body_at(&built, 20.0);
    let mut lower = sketch.clone();
    lower.entities.truncate(4);
    // Its region is gone while the Revolve still picks it, or no longer picked.
    for picked in [picks(&sketch), picks(&lower)] {
        assert_lost(ring(lower.clone(), picked), &upper);
    }
}

#[test]
fn a_body_whose_whole_outline_is_drawn_again_is_lost() {
    for (made, plane) in [
        (Made::Extruded, Plane::XY),
        (Made::Revolved(TAU), Plane::XZ),
    ] {
        let sketch = profile(plane, RING);
        let old = only_body(&part(made, sketch.clone(), picks(&sketch)).build());
        for lines in [&[0, 1][..], &[0, 1, 2, 3]] {
            let again = redraw(&sketch, lines);
            assert_lost(part(made, again.clone(), picks(&again)), &old);
        }
    }
}

#[test]
fn a_ring_of_two_adjoining_regions_is_lost_when_its_naming_line_is_redrawn() {
    let mut sketch = profile(Plane::XZ, RING);
    for (point, y) in [(700, 0.0), (701, 3.0)] {
        let pos = Point2D::new(7.0, y);
        let fixed = false;
        sketch.points.push((id(point), SketchPoint { pos, fixed }));
    }
    let divider = SketchEntity::Line {
        start: id(700),
        end: id(701),
    };
    sketch.entities.push((id(702), divider));
    let picked = picks(&sketch);
    assert_eq!(picked.len(), 2);
    let old = only_body(&ring(sketch.clone(), picked.clone()).build());
    let mut lost = 0;
    for line in 0..4 {
        let after = ring(redraw(&sketch, &[line]), picked.clone());
        if only_body(&after.build()) != old {
            assert_lost(after, &old);
            lost += 1;
        }
    }
    assert_eq!(lost, 1, "one line names the ring");
}

#[test]
fn a_ring_with_half_its_outline_drawn_again_is_lost() {
    let sketch = profile(Plane::XZ, RING);
    let old = only_body(&ring(sketch.clone(), picks(&sketch)).build());
    assert_lost(ring(redraw(&sketch, &[0, 1]), picks(&sketch)), &old);
}

/// A plate over X 0 to 40 cut by [`fork`], which leaves a piece between each two prongs and one after them.
fn forked(fork: &Sketch) -> PersistentData {
    let plate = profile(Plane::XY, ((0.0, 0.0), (40.0, 10.0)));
    let mut pd = part(Made::Extruded, plate.clone(), picks(&plate));
    add(&mut pd, 40, ModelingOperation::Sketch(fork.clone()));
    add(
        &mut pd,
        41,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(40),
            extent: ExtrudeExtent::Blind { depth: 9.0 },
            picked_mode: Some(ExtrudeMode::Subtract),
            regions: RegionSelection::Regions(vec![fork_pick()]),
            ..Extrude::default()
        }),
    );
    pd
}

/// Three prongs across the plate, the first over its near end, with the notch between the last two up to `notch`.
fn fork(notch: f64) -> Sketch {
    let mut sketch = rect_sketch(SketchPlane::World(Plane::XY), 400, (0.0, 0.0), (1.0, 1.0));
    let corners = [
        (-5.0, 20.0),
        (-5.0, -5.0),
        (5.0, -5.0),
        (5.0, 15.0),
        (20.0, 15.0),
        (20.0, -5.0),
        (22.0, -5.0),
        (22.0, notch),
        (30.0, notch),
        (30.0, -5.0),
        (32.0, -5.0),
        (32.0, 20.0),
    ];
    let point = |i: u128| id(400 + i % 12);
    sketch.points = (0..)
        .zip(corners)
        .map(|(i, (x, y))| {
            let pos = Point2D::new(x, y);
            (point(i), SketchPoint { pos, fixed: false })
        })
        .collect();
    sketch.entities = (0..12)
        .map(|i| {
            let (start, end) = (point(i), point(i + 1));
            (id(420 + i), SketchEntity::Line { start, end })
        })
        .collect();
    sketch
}

fn fork_pick() -> RegionRef {
    let regions = build_profile(id(40), &fork(15.0)).regions;
    RegionRef {
        key: regions[0].key.clone(),
        probe: Point2D::new(0.0, 0.0),
        boundary: regions[0].key.boundary.clone(),
        pattern: None,
        accepted: vec![],
    }
}

#[test]
fn a_piece_a_cut_left_is_not_found_in_the_piece_beside_it() {
    let built = forked(&fork(15.0)).build();
    assert_eq!(built.bodies.len(), 3, "{:?}", built.errors);
    let last = built.bodies.iter().find(|b| {
        b.shape
            .bounding_box()
            .is_some_and(|(min, _)| (min[0] - 22.0).abs() < 1e-3)
    });
    let last = last.expect("a piece lies in the second notch").id.clone();
    assert_eq!(last.step, id(41));
    // The notch ends before the plate now, so nothing is left between the last two prongs.
    let after = forked(&redraw(&fork(-2.0), &[6]));
    let pieces = after.build().bodies;
    assert_eq!(pieces.len(), 2);
    assert!(pieces.iter().any(|piece| piece.id.step == id(41)));
    assert_lost(after, &last);
}

#[test]
fn a_ring_whose_region_is_picked_again_is_lost() {
    let sketch = profile(Plane::XZ, RING);
    let old = only_body(&ring(sketch.clone(), picks(&sketch)).build());
    let again = redraw(&sketch, &[SEED]);
    assert_lost(ring(again.clone(), picks(&again)), &old);
}

/// Two regions sharing the three lines of a stepped divider, each closed by one arc of its own.
fn stepped_divider() -> Sketch {
    let mut sketch = rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), (1.0, 1.0));
    let at = [
        (-10.0, 0.0),
        (0.0, 0.0),
        (0.0, 2.0),
        (10.0, 2.0),
        (0.0, 1.0),
    ];
    sketch.points = (0..)
        .zip(at)
        .map(|(i, (x, y))| {
            let pos = Point2D::new(x, y);
            (id(100 + i), SketchPoint { pos, fixed: false })
        })
        .collect();
    let line = |from: u128, to: u128| SketchEntity::Line {
        start: id(from),
        end: id(to),
    };
    // Two halves of one circle.
    let arc = |start: u128, end: u128| SketchEntity::Arc {
        center: id(104),
        start: id(start),
        end: id(end),
    };
    sketch.entities = vec![
        (id(110), line(100, 101)),
        (id(111), line(101, 102)),
        (id(112), line(102, 103)),
        (id(113), arc(103, 100)),
        (id(114), arc(100, 103)),
    ];
    sketch
}

/// The divider with five lines across the arc of its upper region, which cut that arc in pieces.
fn ticked_divider() -> Sketch {
    let mut sketch = stepped_divider();
    let radius = 101f64.sqrt();
    for tick in 0u32..5 {
        let (sin, cos) = sketch_solver::math::sin_cos(0.35 * f64::from(tick) + 0.6);
        let at = 200 + 10 * u128::from(tick);
        for (point, r) in [(at, radius - 1.0), (at + 1, radius + 3.0)] {
            let pos = Point2D::new(r * cos, r * sin + 1.0);
            sketch
                .points
                .push((id(point), SketchPoint { pos, fixed: false }));
        }
        let (start, end) = (id(at), id(at + 1));
        sketch
            .entities
            .push((id(at + 2), SketchEntity::Line { start, end }));
    }
    sketch
}

#[test]
fn lines_across_the_arc_of_one_region_do_not_make_it_the_one_beside_it() {
    let (sketch, ticked) = (stepped_divider(), ticked_divider());
    let mut outlines: Vec<usize> = picks(&ticked).iter().map(|r| r.boundary.len()).collect();
    outlines.sort_unstable();
    assert_eq!(outlines, [4, 9]);
    let beside = |sketch: &Sketch, arc: u128| -> Vec<RegionRef> {
        let mut regions = picks(sketch);
        regions.retain(|r| r.boundary.iter().any(|curve| curve.entity == id(arc)));
        assert_eq!(regions.len(), 1);
        regions
    };
    for (first, then) in [(113, 114), (114, 113)] {
        let picked = beside(&sketch, first);
        let old = only_body(&part(Made::Extruded, sketch.clone(), picked).build());
        let picked = beside(&ticked, then);
        assert_lost(part(Made::Extruded, ticked.clone(), picked), &old);
    }
}

#[test]
fn a_body_of_a_region_is_not_found_in_the_region_beside_it() {
    let sketch = stepped_divider();
    let both = picks(&sketch);
    let [a, b] = &both[..] else {
        panic!("two regions, not {}", both.len());
    };
    let shared = a.boundary.iter().filter(|c| b.boundary.contains(c)).count();
    assert_eq!((shared, a.boundary.len(), b.boundary.len()), (3, 4, 4));
    for (first, then) in [(a, b), (b, a)] {
        let old = only_body(&part(Made::Extruded, sketch.clone(), vec![first.clone()]).build());
        assert_lost(
            part(Made::Extruded, sketch.clone(), vec![then.clone()]),
            &old,
        );
    }
}

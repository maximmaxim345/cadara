//! An axis picked from a flat face runs out of the part, also where the
//! face's plane axis points into it, and one saved before `Axis::oriented`
//! keeps the way it ran.

mod common;

use common::{add, cube, rect_sketch};
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, AxisRef, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::revolve::Revolve;
use modeling_module::operation::sketch::{Plane, SketchEntity, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::topo::name::TopoRef;
use nalgebra::Vector3;
use occara::shape::{Face, Shape};
use std::f64::consts::TAU;
use uuid::Uuid;

const TUBE_SKETCH: u128 = 1;
const TUBE: u128 = 2;
const RING_SKETCH: u128 = 3;
const RING: u128 = 4;
const REDRAWN: u128 = 500;
const STEP: u128 = 900;

/// A tube of radius 5 to 25 around Z, revolved 30 up from XY.
fn tube() -> PersistentData {
    let mut pd = PersistentData::default();
    let sketch = rect_sketch(SketchPlane::World(Plane::XZ), 100, (5.0, 0.0), (25.0, 30.0));
    add(&mut pd, TUBE_SKETCH, ModelingOperation::Sketch(sketch));
    revolve(&mut pd, TUBE_SKETCH, TUBE, Axis::world(WorldAxis::Z), TAU);
    pd
}

fn revolve(pd: &mut PersistentData, sketch: u128, step: u128, axis: Axis, angle: f64) {
    add(
        pd,
        step,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(sketch),
            axis: Some(axis),
            angle,
            regions: RegionSelection::All,
            ..Revolve::default()
        }),
    );
}

fn build(pd: &PersistentData) -> BuiltModel {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
}

fn reference(built: &BuiltModel, face: &Face) -> TopoRef {
    built
        .names
        .reference(&Shape::from_face(face), &built.shape)
        .expect("every face is named")
}

fn picked(face: TopoRef) -> Axis {
    Axis::picked(AxisRef::Face(Box::new(face)))
}

/// `axis` as a project saved before `Axis::oriented` holds it.
fn saved(axis: &Axis) -> Axis {
    Axis {
        oriented: false,
        ..axis.clone()
    }
}

fn direction(built: &BuiltModel, axis: &Axis) -> Vector3<f64> {
    built.axis_line(axis).expect("the axis resolves").1.into()
}

/// The axis of each flat face of `built` whose plane axis points into the part, once every
/// flat face `wanted` takes was checked to give an axis out of the part.
fn turned_axes(built: &BuiltModel, wanted: impl Fn(&TopoRef) -> bool) -> Vec<Axis> {
    let mut turned = Vec::new();
    for face in built.shape.faces() {
        let reference = reference(built, &face);
        if face.surface().as_plane().is_none() || !wanted(&reference) {
            continue;
        }
        let (x, y, z) = face
            .normal_at(&face.centroid().expect("a flat face has a center"))
            .expect("a flat face has a normal")
            .get_components();
        let out = Vector3::new(x, y, z);
        let axis = picked(reference);
        let along = direction(built, &axis);
        assert!((along - out).norm() < 1e-9, "{axis:?}: {along} not {out}");
        if direction(built, &saved(&axis)).dot(&out) < 0.0 {
            turned.push(axis);
        }
    }
    turned
}

/// The bottom cap of [`tube`], whose plane axis points up into it.
fn bottom_cap(built: &BuiltModel) -> Axis {
    let mut caps = turned_axes(built, |_| true);
    assert_eq!(caps.len(), 1, "one of the two caps is turned");
    let cap = caps.remove(0);
    assert!((direction(built, &cap) + Vector3::z()).norm() < 1e-9);
    cap
}

#[test]
fn both_caps_of_a_revolve_give_an_axis_out_of_it() {
    bottom_cap(&build(&tube()));
}

#[test]
fn the_faces_of_a_mirrored_copy_give_axes_out_of_it() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 1.0, 1);
    let body = build(&pd).bodies[0].id.clone();
    add(
        &mut pd,
        STEP,
        ModelingOperation::Pattern(Pattern::Mirror {
            source: PatternSource::Bodies {
                bodies: vec![body],
                new_body: true,
            },
            plane: SketchPlane::World(Plane::YZ),
        }),
    );
    let of_the_copy = |face: &TopoRef| face.fingerprint.centroid[0] < 0.0;
    assert_eq!(turned_axes(&build(&pd), of_the_copy).len(), 6);
}

#[test]
fn chamfer_faces_give_axes_out_of_the_part() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let sharp = build(&pd);
    let edges = sharp
        .shape
        .edges()
        .map(|edge| {
            sharp
                .names
                .reference(&Shape::from_edge(&edge), &sharp.shape)
                .expect("every edge is named")
        })
        .collect();
    add(
        &mut pd,
        STEP,
        ModelingOperation::Chamfer(Chamfer {
            target: ChamferTarget::Edges(edges),
            distance: 0.1,
            uneven: None,
        }),
    );
    let chamfered = |face: &TopoRef| face.name.step == Uuid::from_u128(STEP);
    assert!(!turned_axes(&build(&pd), chamfered).is_empty());
}

/// The bounds along Y of a small profile at x 40 revolved a quarter turn about `axis` of [`tube`].
fn quarter_ring_y(axis: Axis) -> (f64, f64) {
    let mut pd = tube();
    let sketch = rect_sketch(SketchPlane::World(Plane::XZ), 200, (40.0, 0.0), (45.0, 5.0));
    add(&mut pd, RING_SKETCH, ModelingOperation::Sketch(sketch));
    revolve(&mut pd, RING_SKETCH, RING, axis, TAU / 4.0);
    let built = build(&pd);
    let ring = built.bodies.last().expect("the ring is a body");
    let (min, max) = ring.shape.bounding_box().expect("the ring has bounds");
    (min[1], max[1])
}

#[test]
fn a_revolve_about_a_turned_cap_follows_the_flag_of_its_axis() {
    let cap = bottom_cap(&build(&tube()));
    // Right handed about -Z a profile on +X turns to -Y, about +Z to +Y.
    let (min, max) = quarter_ring_y(cap.clone());
    assert!((min + 45.0).abs() < 1e-3 && max < 1e-3, "{min} {max}");
    let (min, max) = quarter_ring_y(saved(&cap));
    assert!((max - 45.0).abs() < 1e-3 && min > -1e-3, "{min} {max}");
}

/// The full revolve about Z of the rectangle over X 5 to 25 and the height `z` with ids from `ids`,
/// its bottom line drawn again as [`REDRAWN`] when `redrawn`, from its other end when that is `true`.
fn tube_of(ids: u128, z: (f64, f64), redrawn: Option<bool>) -> BuiltModel {
    let mut sketch = rect_sketch(SketchPlane::World(Plane::XZ), ids, (5.0, z.0), (25.0, z.1));
    if let Some(reversed) = redrawn {
        let (id, line) = &mut sketch.entities[0];
        *id = Uuid::from_u128(REDRAWN);
        if let (true, SketchEntity::Line { start, end }) = (reversed, line) {
            std::mem::swap(start, end);
        }
    }
    let mut pd = PersistentData::default();
    add(&mut pd, TUBE_SKETCH, ModelingOperation::Sketch(sketch));
    revolve(&mut pd, TUBE_SKETCH, TUBE, Axis::world(WorldAxis::Z), TAU);
    build(&pd)
}

/// [`tube`] once the bottom line of its sketch was deleted and drawn again.
fn tube_with_a_redrawn_bottom(reversed: bool) -> BuiltModel {
    tube_of(100, (0.0, 30.0), Some(reversed))
}

/// [`tube`] once its whole sketch was deleted and drawn again 60 higher, where no pick on it is repaired.
fn tube_drawn_anew_higher() -> BuiltModel {
    tube_of(700, (60.0, 90.0), None)
}

/// The flat face of `built` with its center at `at`.
fn face_at(built: &BuiltModel, at: [f64; 3]) -> TopoRef {
    let face = built
        .shape
        .faces()
        .find(|f| {
            f.surface().as_plane().is_some()
                && f.centroid().is_some_and(|c| {
                    Vector3::new(c.x() - at[0], c.y() - at[1], c.z() - at[2]).norm() < 1e-6
                })
        })
        .expect("the model has a flat face there");
    reference(built, &face)
}

/// Extrudes a rectangle over `x` and Y 0 to 10 by the depth `z.1` from the height `z.0`, in steps `base` and `base + 1`.
fn extrude(pd: &mut PersistentData, base: u128, x: (f64, f64), z: (f64, f64), mode: ExtrudeMode) {
    let plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: z.0,
    };
    let sketch = rect_sketch(plane, base * 100, (x.0, 0.0), (x.1, 10.0));
    add(pd, base, ModelingOperation::Sketch(sketch));
    add(
        pd,
        base + 1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(base),
            extent: ExtrudeExtent::Blind { depth: z.1 },
            picked_mode: Some(mode),
            ..Extrude::default()
        }),
    );
}

fn resolves(built: &BuiltModel, axis: &Axis) -> bool {
    built.axis_line(axis).is_some()
}

#[test]
fn picking_the_held_face_again_keeps_the_way_a_saved_axis_runs() {
    let built = build(&tube());
    let cap = bottom_cap(&built);
    for flip in [false, true] {
        let held = Axis {
            flip,
            ..saved(&cap)
        };
        let again = built.repicked_axis(&held, cap.reference.clone());
        assert!(again.oriented);
        assert_eq!(again.flip, !flip);
        assert_eq!(direction(&built, &again), direction(&built, &held));
        // From then on another click on it changes nothing.
        assert_eq!(built.repicked_axis(&again, cap.reference.clone()), again);
    }
}

#[test]
fn picking_the_held_face_found_again_under_another_name_keeps_the_way_it_ran() {
    let old = bottom_cap(&build(&tube()));
    for reversed in [false, true] {
        let built = tube_with_a_redrawn_bottom(reversed);
        let now = picked(face_at(&built, [0.0; 3]));
        let (AxisRef::Face(before), AxisRef::Face(after)) = (&old.reference, &now.reference) else {
            panic!("both caps are faces");
        };
        assert_ne!(before.name, after.name);
        let turned = Axis {
            flip: true,
            ..old.clone()
        };
        for held in [saved(&old), turned] {
            assert!(resolves(&built, &held), "the cap is found again");
            let again = built.repicked_axis(&held, now.reference.clone());
            assert!(again.oriented && again.flip);
            assert_eq!(direction(&built, &again), direction(&built, &held));
        }
    }
}

#[test]
fn picking_a_face_for_a_saved_axis_that_lost_its_own_keeps_the_way_it_ran() {
    let built = tube_drawn_anew_higher();
    let old = bottom_cap(&build(&tube()));
    assert!(!resolves(&built, &old), "the cap is not found again");
    let cap = picked(face_at(&built, [0.0, 0.0, 60.0]));
    let top = picked(face_at(&built, [0.0, 0.0, 90.0]));
    for (flip, up) in [(false, 1.0), (true, -1.0)] {
        let held = Axis {
            flip,
            ..saved(&old)
        };
        for face in [&cap, &top] {
            let again = built.repicked_axis(&held, face.reference.clone());
            assert!(again.oriented);
            assert!((direction(&built, &again) - Vector3::z() * up).norm() < 1e-9);
        }
    }
    // An axis that already ran out of the part takes the new face as another one.
    let again = built.repicked_axis(&Axis { flip: true, ..old }, cap.reference.clone());
    assert_eq!(again, cap);
}

#[test]
fn a_face_that_does_not_resolve_leaves_the_held_axis() {
    let old = bottom_cap(&build(&tube()));
    let built = tube_drawn_anew_higher();
    let held = saved(&picked(face_at(&built, [0.0, 0.0, 60.0])));
    assert_eq!(built.repicked_axis(&held, old.reference), held);
}

#[test]
fn picking_another_face_drops_flip() {
    let built = build(&tube());
    let top = picked(face_at(&built, [0.0, 0.0, 30.0]));
    let held = Axis {
        flip: true,
        ..saved(&bottom_cap(&built))
    };
    assert_eq!(built.repicked_axis(&held, top.reference.clone()), top);
}

#[test]
fn picking_the_other_piece_of_a_split_face_drops_flip() {
    let mut pd = PersistentData::default();
    // A box 30 x 10 x 10, and a slot 2 deep across its top at x 10 to 20.
    extrude(&mut pd, 1, (0.0, 30.0), (0.0, 10.0), ExtrudeMode::Add);
    extrude(&mut pd, 3, (10.0, 20.0), (8.0, 5.0), ExtrudeMode::Subtract);
    let built = build(&pd);
    let left = picked(face_at(&built, [5.0, 5.0, 10.0]));
    let right = picked(face_at(&built, [25.0, 5.0, 10.0]));
    let (AxisRef::Face(a), AxisRef::Face(b)) = (&left.reference, &right.reference) else {
        panic!("both pieces are faces");
    };
    assert_eq!(a.name, b.name, "the pieces share a name");
    let held = Axis { flip: true, ..left };
    assert_eq!(built.repicked_axis(&held, right.reference.clone()), right);
}

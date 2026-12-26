//! A body extruded from or up to a face of another stays the same body whatever later steps do to it.

use modeling_module::body::{Body, BodyId};
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::coil::{Coil, CoilSize};
use modeling_module::operation::combine::{Combine, CombineMode};
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::Hole;
use modeling_module::operation::loft::{Loft, LoftChange};
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveChange};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{Plane, PlaneFrame, Point2D, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData, Step};
use modeling_module::placement::Placement;
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::tool::StepTool;
use modeling_module::topo::name::{CapSide, NameTag, RefSelector, TopoName, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::collections::BTreeSet;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const SKETCH: u128 = 100;
const EXTRUDE: u128 = 200;
const NEW_BODY: u128 = 300;
const LATER: u128 = 400;

/// A 20 x 30 x 10 block with its corner at (`x`, 0, 0), a body of its own.
fn block(pd: &mut PersistentData, x: f64, nth: u128) {
    let sketch = rect_sketch(
        SketchPlane::World(Plane::XY),
        1000 * (nth + 1),
        (x, 0.0),
        (x + 20.0, 30.0),
    );
    add(pd, SKETCH + nth, ModelingOperation::Sketch(sketch));
    let extrude = Extrude {
        sketch_id: Uuid::from_u128(SKETCH + nth),
        extent: ExtrudeExtent::Blind { depth: 10.0 },
        picked_mode: Some(ExtrudeMode::NewBody),
        regions: RegionSelection::All,
        ..Extrude::default()
    };
    add(pd, EXTRUDE + nth, ModelingOperation::Extrude(extrude));
}

fn faces(shape: &Shape) -> Vec<Shape> {
    shape.faces().map(|f| Shape::from_face(&f)).collect()
}

fn edges(shape: &Shape) -> Vec<Shape> {
    shape.edges().map(|e| Shape::from_edge(&e)).collect()
}

fn reference(built: &BuiltModel, sub: &Shape) -> TopoRef {
    TopoRef {
        name: built.names.name_of(sub).expect("it has a name").clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(sub),
        adjacency: vec![],
    }
}

fn distance(sub: &Shape, at: [f64; 3]) -> f64 {
    let center = NameRegistry::fingerprint(sub).centroid;
    (0..3).map(|i| (center[i] - at[i]).powi(2)).sum()
}

fn nearest(built: &BuiltModel, subs: Vec<Shape>, at: [f64; 3]) -> TopoRef {
    let sub = subs
        .into_iter()
        .min_by(|a, b| distance(a, at).total_cmp(&distance(b, at)))
        .expect("the shape has subshapes");
    reference(built, &sub)
}

/// The face at `at` extruded as a body of its own.
fn from_face(pd: &mut PersistentData, at: [f64; 3], extent: ExtrudeExtent, owns_faces: bool) {
    let built = pd.build();
    let extrude = Extrude {
        extent,
        picked_mode: Some(ExtrudeMode::NewBody),
        owns_faces,
        faces: vec![nearest(&built, faces(&built.shape), at)],
        ..Extrude::default()
    };
    add(pd, NEW_BODY, ModelingOperation::Extrude(extrude));
}

/// Every way a new body ends up holding a face of another one, each with where that face lies.
fn bodies_sharing_a_face(owns_faces: bool) -> Vec<(&'static str, [f64; 3], PersistentData)> {
    let blind = |depth| ExtrudeExtent::Blind { depth };
    let from_one = |at, extent| {
        let mut pd = PersistentData::default();
        block(&mut pd, 0.0, 0);
        from_face(&mut pd, at, extent, owns_faces);
        pd
    };
    let between = |to_next: bool| {
        let mut pd = PersistentData::default();
        block(&mut pd, 0.0, 0);
        block(&mut pd, 50.0, 1);
        let extent = if to_next {
            ExtrudeExtent::UpToNext
        } else {
            let built = pd.build();
            let end = nearest(&built, faces(&built.shape), [50.0, 15.0, 5.0]);
            ExtrudeExtent::UpToFace(Box::new(end))
        };
        from_face(&mut pd, [20.0, 15.0, 5.0], extent, owns_faces);
        pd
    };
    let up_to_the_whole_side = || {
        let mut pd = PersistentData::default();
        block(&mut pd, 20.0, 0);
        let outline = rect_sketch(
            SketchPlane::World(Plane::YZ),
            9000,
            (0.0, 0.0),
            (30.0, 10.0),
        );
        add(&mut pd, SKETCH + 9, ModelingOperation::Sketch(outline));
        let extrude = Extrude {
            sketch_id: Uuid::from_u128(SKETCH + 9),
            extent: ExtrudeExtent::UpToNext,
            picked_mode: Some(ExtrudeMode::NewBody),
            owns_faces,
            ..Extrude::default()
        };
        add(&mut pd, NEW_BODY, ModelingOperation::Extrude(extrude));
        pd
    };
    let the_other_way = || {
        let mut pd = PersistentData::default();
        block(&mut pd, 5.0, 0);
        let extrude = Extrude {
            sketch_id: Uuid::from_u128(SKETCH),
            extent: blind(-10.0),
            picked_mode: Some(ExtrudeMode::NewBody),
            owns_faces,
            ..Extrude::default()
        };
        add(&mut pd, NEW_BODY, ModelingOperation::Extrude(extrude));
        pd
    };
    let revolved = || {
        let mut pd = PersistentData::default();
        block(&mut pd, 5.0, 0);
        let revolve = Revolve {
            sketch_id: Uuid::from_u128(SKETCH),
            axis: Some(Axis::world(WorldAxis::Y)),
            angle: std::f64::consts::FRAC_PI_2,
            mode: ExtrudeMode::NewBody,
            owns_faces,
            ..Revolve::default()
        };
        add(&mut pd, NEW_BODY, ModelingOperation::Revolve(revolve));
        pd
    };
    let lofted = || {
        let mut pd = PersistentData::default();
        block(&mut pd, 5.0, 0);
        let below = rect_sketch(
            SketchPlane::World(Plane::XY).with_offset(-12.0),
            9000,
            (7.0, 2.0),
            (23.0, 28.0),
        );
        add(&mut pd, SKETCH + 9, ModelingOperation::Sketch(below));
        let loft = Loft {
            sections: vec![Uuid::from_u128(SKETCH), Uuid::from_u128(SKETCH + 9)],
            mode: ExtrudeMode::NewBody,
            owns_faces,
            ..Loft::default()
        };
        add(&mut pd, NEW_BODY, ModelingOperation::Loft(loft));
        pd
    };
    let (bottom, top) = ([10.0, 15.0, 0.0], [10.0, 15.0, 10.0]);
    let side = [20.0, 15.0, 5.0];
    vec![
        ("from the bottom", bottom, from_one(bottom, blind(10.0))),
        ("from the top", top, from_one(top, blind(10.0))),
        ("to a face", side, between(false)),
        ("to next", side, between(true)),
        ("a sketch to next", side, up_to_the_whole_side()),
        ("a sketch the other way", [15.0, 15.0, 0.0], the_other_way()),
        ("a sketch revolved", [15.0, 15.0, 0.0], revolved()),
        ("a sketch lofted", [15.0, 15.0, 0.0], lofted()),
    ]
}

fn new_body(built: &BuiltModel) -> &Body {
    built
        .bodies
        .iter()
        .find(|b| b.id.step == Uuid::from_u128(NEW_BODY))
        .expect("the extrude makes a body")
}

fn ids(built: &BuiltModel) -> BTreeSet<(BodyId, u32)> {
    let of = |b: &Body| (b.id.clone(), b.number);
    built.bodies.iter().map(of).collect()
}

/// Steps changing `body` away from the face at `shared`.
fn later_steps(
    built: &BuiltModel,
    body: &Body,
    shared: [f64; 3],
) -> Vec<(&'static str, ModelingOperation)> {
    let (min, max) = body.shape.bounding_box().expect("a body has bounds");
    let middle: [f64; 3] = std::array::from_fn(|i| f64::midpoint(min[i], max[i]));
    let opposite = std::array::from_fn(|i| middle[i] + (middle[i] - shared[i]));
    let edge = nearest(built, edges(&body.shape), opposite);
    let side = {
        // A loft has no flat side, so its far end stands in.
        let mut flat = faces(&body.shape);
        flat.retain(|face| {
            let face = face.as_face().expect("it is a face");
            face.surface().as_plane().is_some()
        });
        let mut at: [f64; 3] = std::array::from_fn(|i| 0.9 * middle[i] + 0.1 * opposite[i]);
        at[1] = 0.0;
        nearest(built, flat, at)
    };
    let centroid = side.fingerprint.centroid;
    let extrude = |depth, mode| {
        ModelingOperation::Extrude(Extrude {
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(mode),
            faces: vec![side.clone()],
            ..Extrude::default()
        })
    };
    let other = built.bodies.iter().find(|b| b.id != body.id);
    vec![
        (
            "Fillet",
            ModelingOperation::Fillet(Fillet {
                radius: 1.0,
                target: FilletTarget::Edges(vec![edge.clone()]),
                end: None,
                more_sets: Vec::new(),
            }),
        ),
        (
            "Chamfer",
            ModelingOperation::Chamfer(Chamfer {
                distance: 1.0,
                target: ChamferTarget::Edges(vec![edge]),
                uneven: None,
            }),
        ),
        (
            "Shell",
            ModelingOperation::Shell(Shell {
                thickness: -1.0,
                faces: vec![side.clone()],
            }),
        ),
        (
            "Hole",
            ModelingOperation::Hole(Hole {
                plane: SketchPlane::Face {
                    reference: Box::new(side.clone()),
                    frame_hint: PlaneFrame::new(centroid, [1.0, 0.0, 0.0]),
                },
                centers: vec![Point2D::new(0.0, 0.0)],
                extent: ExtrudeExtent::Blind { depth: 2.0 },
                ..Hole::new(2.0)
            }),
        ),
        ("cut", extrude(-2.0, ExtrudeMode::Subtract)),
        (
            "Move",
            ModelingOperation::Move(MoveBody {
                body: Some(body.id.clone()),
                pivot: [0.0; 3],
                placement: Placement {
                    translation: [0.0, 100.0, 0.0],
                    rotation_deg: [0.0; 3],
                },
                align: None,
            }),
        ),
        (
            "Combine",
            ModelingOperation::Combine(Combine {
                target: Some(body.id.clone()),
                tools: other.map(|b| b.id.clone()).into_iter().collect(),
                mode: CombineMode::Join,
                keep_tools: true,
                gap: 0.0,
            }),
        ),
    ]
}

#[test]
fn a_new_body_sharing_a_face_stays_itself_after_every_later_step() {
    for (how, shared, pd) in bodies_sharing_a_face(true) {
        let before = pd.build();
        assert!(before.errors.is_empty(), "{how}: {:?}", before.errors);
        for body in [new_body(&before), &before.bodies[0]] {
            for (step, operation) in later_steps(&before, body, shared) {
                let mut pd = pd.clone();
                add(&mut pd, LATER, operation);
                let after = pd.build();
                assert!(after.errors.is_empty(), "{how}, {step}: {:?}", after.errors);
                assert_eq!(ids(&before), ids(&after), "{how}, {step}");
            }
        }
    }
}

/// Joints, colors and names of a saved project point at the ids its bodies had.
#[test]
fn a_new_body_saved_sharing_a_face_keeps_the_ids_it_had() {
    for (how, shared, pd) in bodies_sharing_a_face(false) {
        let before = pd.build();
        let body = new_body(&before);
        for (step, operation) in later_steps(&before, body, shared) {
            // A Combine keeps its target's id. A body between two others and a loft kept theirs after some steps.
            if step == "Combine" || how == "to next" || how == "a sketch lofted" {
                continue;
            }
            let mut pd = pd.clone();
            add(&mut pd, LATER, operation);
            let after = pd.build();
            assert!(after.errors.is_empty(), "{how}, {step}: {:?}", after.errors);
            let made: Vec<&Body> = after
                .bodies
                .iter()
                .filter(|b| b.id.step == Uuid::from_u128(LATER))
                .collect();
            let [made] = made[..] else {
                panic!("{how}, {step}: {:?}", ids(&after));
            };
            assert_eq!(made.number, body.number + 1, "{how}, {step}");
            assert!(!ids(&after).contains(&(body.id.clone(), body.number)));
        }
    }
}

#[test]
fn a_new_body_owning_its_faces_shares_no_name_and_the_older_bodies_keep_theirs() {
    let names = |built: &BuiltModel, body: &Body| -> BTreeSet<TopoName> {
        let subs = faces(&body.shape).into_iter().chain(edges(&body.shape));
        subs.map(|sub| reference(built, &sub).name).collect()
    };
    for ((how, shared, pd), (_, _, saved)) in bodies_sharing_a_face(true)
        .into_iter()
        .zip(bodies_sharing_a_face(false))
    {
        let (built, saved) = (pd.build(), saved.build());
        let new = new_body(&built);
        let own = names(&built, new);
        for (body, was) in built.bodies.iter().zip(&saved.bodies) {
            if body.id != new.id {
                assert_eq!(body.id, was.id, "{how}");
                assert_eq!(names(&built, body), names(&saved, was), "{how}");
                assert!(own.is_disjoint(&names(&built, body)), "{how}");
            }
        }
        if !how.starts_with("a sketch") {
            let start = nearest(&built, faces(&new.shape), shared).name;
            let tag = NameTag::FaceExtrudeCap {
                side: CapSide::Start,
            };
            assert_eq!(start.tag, tag, "{how}");
        }
    }
}

#[test]
fn edges_on_and_up_to_the_face_two_bodies_meet_at_round_on_the_new_body_alone() {
    let (_, _, pd) = bodies_sharing_a_face(true).remove(1);
    let before = pd.build();
    for at in [[20.0, 15.0, 10.0], [20.0, 30.0, 15.0]] {
        let edge = nearest(&before, edges(&new_body(&before).shape), at);
        let mut pd = pd.clone();
        add(
            &mut pd,
            LATER,
            ModelingOperation::Fillet(Fillet {
                radius: 1.0,
                target: FilletTarget::Edges(vec![edge]),
                end: None,
                more_sets: Vec::new(),
            }),
        );
        let after = pd.build();
        assert!(after.errors.is_empty(), "{at:?}: {:?}", after.errors);
        assert_eq!(ids(&before), ids(&after));
        assert_eq!(after.bodies[0].shape.faces().count(), 6);
        assert_eq!(after.bodies[1].shape.faces().count(), 7);
    }
}

/// `pd` with a bar 4 mm wide and high along Y, added or cut, `up` from the middle of `shared`.
fn with_bar(pd: &PersistentData, shared: [f64; 3], up: f64, mode: ExtrudeMode) -> BuiltModel {
    let mut pd = pd.clone();
    let [x, _, z] = shared;
    let outline = rect_sketch(
        SketchPlane::World(Plane::XZ),
        7000,
        (x - 2.0, z + up - 2.0),
        (x + 2.0, z + up + 2.0),
    );
    add(&mut pd, SKETCH + 7, ModelingOperation::Sketch(outline));
    let bar = Extrude {
        sketch_id: Uuid::from_u128(SKETCH + 7),
        extent: ExtrudeExtent::Symmetric { depth: 20.0 },
        picked_mode: Some(mode),
        ..Extrude::default()
    };
    add(&mut pd, LATER, ModelingOperation::Extrude(bar));
    pd.build()
}

#[test]
fn a_cut_through_both_bodies_keeps_both_except_in_a_saved_project() {
    for (how, shared, pd) in bodies_sharing_a_face(false) {
        let cut = with_bar(&pd, shared, 0.0, ExtrudeMode::Subtract);
        assert!(cut.errors.is_empty(), "{how}: {:?}", cut.errors);
        assert_ne!(ids(&pd.build()), ids(&cut), "{how}");
    }
    for (how, shared, pd) in bodies_sharing_a_face(true) {
        let cut = with_bar(&pd, shared, 0.0, ExtrudeMode::Subtract);
        assert!(cut.errors.is_empty(), "{how}: {:?}", cut.errors);
        assert!(cut.shape.is_valid(), "{how}");
        assert_eq!(ids(&pd.build()), ids(&cut), "{how}");
    }
}

#[test]
fn an_add_reaching_into_both_bodies_leaves_no_face_inside_the_joined_one() {
    for ((how, shared, pd), (_, _, saved)) in bodies_sharing_a_face(true)
        .into_iter()
        .zip(bodies_sharing_a_face(false))
    {
        let built = with_bar(&pd, shared, 0.0, ExtrudeMode::Add);
        let was = with_bar(&saved, shared, 0.0, ExtrudeMode::Add);
        assert!(built.errors.is_empty(), "{how}: {:?}", built.errors);
        assert!(built.shape.is_valid(), "{how}");
        assert_eq!(built.bodies.len(), was.bodies.len(), "{how}");
        let count = |built: &BuiltModel| built.shape.faces().count();
        assert_eq!(count(&built), count(&was), "{how}");
        let volumes = (built.shape.volume(), was.shape.volume());
        assert!((volumes.0 - volumes.1).abs() < 1e-6, "{how}: {volumes:?}");
    }
}

#[test]
fn a_coil_reaching_into_both_bodies_leaves_no_face_inside_the_joined_one() {
    let mut pd = PersistentData::default();
    block(&mut pd, -20.0, 0);
    from_face(
        &mut pd,
        [0.0, 15.0, 5.0],
        ExtrudeExtent::Blind { depth: 20.0 },
        true,
    );
    let coil = Coil {
        axis: Some(Axis::world(WorldAxis::Z)),
        diameter: 12.0,
        revolutions: 2.0,
        size: CoilSize::Pitch { pitch: 3.0 },
        section_size: 1.0,
        ..Coil::default()
    };
    let before = pd.build().shape.volume();
    add(&mut pd, LATER, ModelingOperation::Coil(coil));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid());
    assert_eq!(built.bodies.len(), 1);
    assert!(built.shape.volume() > before);
    let on_the_seam = |face: &Shape| {
        let (min, max) = face.bounding_box().expect("a face has bounds");
        min[0].abs().max(max[0].abs()) < 1e-3
    };
    assert!(!faces(&built.shape).iter().any(on_the_seam));
}

/// The bar's edges lie on the plane the bodies meet at, so it meets the lower one only along a line.
#[test]
fn an_add_on_one_body_keeps_the_body_it_touches_apart() {
    let (_, shared, pd) = bodies_sharing_a_face(true).remove(1);
    let before = pd.build();
    let on_the_edge = [shared[0] + 12.0, shared[1], shared[2]];
    for up in [2.0, -2.0] {
        let after = with_bar(&pd, on_the_edge, up, ExtrudeMode::Add);
        assert!(after.errors.is_empty(), "{:?}", after.errors);
        assert_eq!(ids(&before), ids(&after), "{up}");
    }
}

/// Whether the dialog open on `operation`, new or already accepted, owns its faces after picking `modes`.
fn owns_after(operation: &ModelingOperation, accepted: bool, modes: &[ExtrudeMode]) -> bool {
    let mut pd = PersistentData::default();
    let id = Uuid::from_u128(NEW_BODY);
    let mut operation = operation.clone();
    if accepted {
        add(&mut pd, NEW_BODY, operation.clone());
    }
    for mode in modes {
        let session = SessionData {
            draft: Some(Draft {
                item: Step {
                    id,
                    name: String::new(),
                    operation,
                    part_number: None,
                    expressions: vec![],
                    suppressed: false,
                    merged: false,
                    piece_marks: vec![],
                    joins_touching: true,
                },
                origin: DraftOrigin::New(None),
                preview: true,
                history: vec![],
                redo: vec![],
            }),
            ..SessionData::default()
        };
        operation = StepTool::new(&pd, &session)
            .with_mode(*mode)
            .expect("a draft is open");
    }
    owns_faces(&operation)
}

fn owns_faces(operation: &ModelingOperation) -> bool {
    match operation {
        ModelingOperation::Extrude(e) => e.owns_faces,
        ModelingOperation::Revolve(r) => r.owns_faces,
        ModelingOperation::Loft(l) => l.owns_faces,
        _ => unreachable!("the step makes no New body that shares a face"),
    }
}

/// Each kind of step whose New body can share a face.
fn every_kind(mode: ExtrudeMode, owns_faces: bool) -> [ModelingOperation; 3] {
    [
        ModelingOperation::Extrude(Extrude {
            picked_mode: Some(mode),
            owns_faces,
            ..Extrude::default()
        }),
        ModelingOperation::Revolve(Revolve {
            mode,
            owns_faces,
            ..Revolve::default()
        }),
        ModelingOperation::Loft(Loft {
            mode,
            owns_faces,
            ..Loft::default()
        }),
    ]
}

#[test]
fn picking_new_body_owns_faces_except_on_a_saved_new_body() {
    use ExtrudeMode::{Add, NewBody, Subtract};
    for (new, body) in every_kind(Add, false)
        .iter()
        .zip(&every_kind(NewBody, false))
    {
        assert!(!owns_after(new, false, &[Subtract]));
        assert!(owns_after(new, false, &[NewBody]));
        assert!(!owns_after(new, false, &[NewBody, Add]));
        assert!(owns_after(new, true, &[NewBody]));
        assert!(!owns_after(body, true, &[Add, NewBody]));
    }
    for body in &every_kind(NewBody, true) {
        assert!(owns_after(body, true, &[Add, NewBody]));
    }
}

#[test]
fn an_edit_stores_that_a_new_body_owns_its_faces() {
    let changes = [
        ModelingChange::Extrude(ExtrudeChange::SetOwnsFaces(true)),
        ModelingChange::Revolve(RevolveChange::SetOwnsFaces(true)),
        ModelingChange::Loft(LoftChange::SetOwnsFaces(true)),
    ];
    let saved = every_kind(ExtrudeMode::NewBody, false);
    let owning = every_kind(ExtrudeMode::NewBody, true);
    for ((saved, owning), change) in saved.iter().zip(&owning).zip(changes) {
        assert_eq!(saved.changes_to(owning), vec![change.clone()]);
        let mut pd = PersistentData::default();
        add(&mut pd, NEW_BODY, saved.clone());
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(NEW_BODY),
            change,
        });
        assert!(owns_faces(&pd.steps()[0].operation));
    }
}

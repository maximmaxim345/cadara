//! Joints on sides whose sketch line was deleted and drawn again since.

use assembly_module::assembly::AssemblyTransaction;
use assembly_module::build::{BuiltAssembly, JointError};
use assembly_module::joint::{Joint, Snap};
use modeling_module::operation::extrude::{Extrude, RegionSelection};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{Point2D, SketchChange, SketchEntity, SketchPoint};
use modeling_module::operation::sketch_edit::trim_changes;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::snap::{SnapError, SnapGeometry};
use modeling_module::topo::name::TopoRef;
use module::DataSection;
use nalgebra::{Isometry3, Point3, Vector3};
use occara::shape::Shape;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{add, assembly_of, data_id, extrude, instance, sketch, Fixed};

type At = (f64, f64);

const BASE: u128 = 900;
const LID: u128 = 901;
const JOINT: u128 = 950;

const NOTCH: &[At] = &[(-10.0, -25.0), (-10.0, -15.0), (10.0, -15.0), (10.0, -25.0)];
const STEP_IN: &[At] = &[(-40.0, -15.0), (40.0, -15.0)];
const WEDGE: &[At] = &[(0.0, -15.0)];

fn line(start: u128, end: u128) -> SketchEntity {
    SketchEntity::Line {
        start: Uuid::from_u128(start),
        end: Uuid::from_u128(end),
    }
}

/// An 80 x 50 plate, 10 high, its front between corners 100 and 101.
fn plate() -> PersistentData {
    let corners = [(-40.0, -25.0), (40.0, -25.0), (40.0, 25.0), (-40.0, 25.0)];
    let points = (100..).zip(corners).map(|(id, (x, y))| (id, x, y));
    let lines = (0..4).map(|n| (110 + n, line(100 + n, 100 + (n + 1) % 4)));
    let sketch = sketch(points.collect(), lines.collect());
    let region = build_profile(Uuid::from_u128(1), &sketch).regions[0].clone();
    let picked = RegionRef {
        boundary: region.key.boundary.clone(),
        key: region.key,
        probe: region.probe,
        pattern: None,
        accepted: Vec::new(),
        must_keep_half: true,
        whole_sketch: false,
    };
    let ModelingOperation::Extrude(whole) = extrude(1, 10.0) else {
        unreachable!("it makes an extrude")
    };
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            regions: RegionSelection::Regions(vec![picked]),
            ..whole
        }),
    );
    pd
}

fn edit(pd: &mut PersistentData, change: SketchChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(1),
        change: ModelingChange::Sketch(change),
    });
}

/// The plate with its front line deleted and drawn again through `between`.
fn redrawn(between: &[At]) -> PersistentData {
    let mut pd = plate();
    let id = Uuid::from_u128(110);
    edit(&mut pd, SketchChange::DeleteEntity { id });
    let mut last = 100;
    for (n, (x, y)) in (200..).zip(between) {
        let point = SketchPoint {
            pos: Point2D::new(*x, *y),
            fixed: false,
        };
        let id = Uuid::from_u128(n);
        edit(&mut pd, SketchChange::AddPoint { id, point });
        add_line(&mut pd, n + 100, line(last, n));
        last = n;
    }
    add_line(&mut pd, 399, line(last, 101));
    pd
}

fn add_line(pd: &mut PersistentData, id: u128, entity: SketchEntity) {
    let id = Uuid::from_u128(id);
    edit(pd, SketchChange::AddEntity { id, entity });
}

fn build(pd: &PersistentData) -> Arc<BuiltModel> {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    Arc::new(built)
}

/// `reference` with the neighbors a pick in the view stores.
fn with_neighbors(source: &BuiltModel, reference: &TopoRef) -> TopoRef {
    let sub = source.names.resolve_single(reference).expect("it is live");
    let picked = source.names.reference(sub, &source.shape);
    picked.expect("it has a name")
}

fn face_at(source: &BuiltModel, center: [f64; 3]) -> TopoRef {
    with_neighbors(source, &common::face_at(source, center))
}

fn edge_at(source: &BuiltModel, center: [f64; 3]) -> TopoRef {
    with_neighbors(source, &common::edge_at(source, center))
}

/// The corner of `source` at `at`, as a snap along the edge centered at `edge`.
fn corner(source: &BuiltModel, at: [f64; 3], edge: [f64; 3]) -> SnapGeometry {
    let near = |s: &Shape| {
        let p = s.as_vertex().expect("a vertex").point();
        (Point3::new(p.x(), p.y(), p.z()) - Point3::from(at)).norm() < 1e-6
    };
    let vertex = (source.shape.vertices().map(|v| Shape::from_vertex(&v)))
        .find(near)
        .expect("the source has the corner");
    let vertex = source.names.reference(&vertex, &source.shape);
    SnapGeometry::Vertex {
        vertex: Box::new(vertex.expect("the corner has a name")),
        edge: edge_at(source, edge),
    }
}

/// The lid's snap at its front edge onto the base's `at` picked from `on`, after the base became
/// `now`. A `saved` snap stores no place.
fn hinged(
    then: &PersistentData,
    now: &PersistentData,
    at: impl Fn(&BuiltModel) -> SnapGeometry,
    on: Option<[f64; 3]>,
    saved: bool,
) -> BuiltAssembly {
    let (base, lid) = (data_id(), data_id());
    let (was, top) = (build(then), build(&plate()));
    let mut assembly = assembly_of(base, &[(BASE, 0.0, true)]);
    assembly.apply(AssemblyTransaction::AddInstance(instance(
        LID, lid, 100.0, false,
    )));
    let picked_on = assembly.build(None, &Fixed::of(&[(base, was.clone()), (lid, top.clone())]));
    let snap = Snap::new(
        Uuid::from_u128(BASE),
        at(&was),
        on.map(|on| face_at(&was, on)),
    );
    let snap = if saved {
        snap
    } else {
        snap.picked_in(&picked_on.model)
    };
    let front = Snap::new(
        Uuid::from_u128(LID),
        SnapGeometry::EdgeMidpoint(edge_at(&top, [0.0, -25.0, 0.0])),
        Some(face_at(&top, [0.0, 0.0, 0.0])),
    );
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        id: Uuid::from_u128(JOINT),
        first: Some(Box::new(front)),
        second: Some(Box::new(snap)),
        ..Joint::default()
    }));
    assembly.build(None, &Fixed::of(&[(base, build(now)), (lid, top)]))
}

/// Where the middle of the lid's front lies, and which way the lid runs from there.
fn lid(built: &BuiltAssembly) -> Result<([f64; 3], [f64; 3]), JointError> {
    if let Some((_, error)) = built.joint_errors.first() {
        return Err(error.clone());
    }
    let placement: Isometry3<f64> = built
        .model
        .occurrences
        .iter()
        .find(|o| o.id == Uuid::from_u128(LID))
        .expect("the lid is placed")
        .placement;
    let round = |v: f64| (v * 1e6).round() / 1e6 + 0.0;
    let front = placement * Point3::new(0.0, -25.0, 0.0);
    let into = placement * Vector3::y();
    Ok((
        [front.x, front.y, front.z].map(round),
        [into.x, into.y, into.z].map(round),
    ))
}

const TOP: Option<[f64; 3]> = Some([0.0, 0.0, 10.0]);
const FRONT: Option<[f64; 3]> = Some([0.0, -25.0, 5.0]);
const UP: [f64; 3] = [0.0, 1.0, 0.0];
const DOWN: [f64; 3] = [0.0, 0.0, -1.0];

fn front_edge(source: &BuiltModel) -> SnapGeometry {
    SnapGeometry::EdgeMidpoint(edge_at(source, [0.0, -25.0, 10.0]))
}

fn front_corner(source: &BuiltModel) -> SnapGeometry {
    corner(source, [40.0, -25.0, 10.0], [0.0, -25.0, 10.0])
}

fn front_face(source: &BuiltModel) -> SnapGeometry {
    SnapGeometry::FaceCenter(face_at(source, [0.0, -25.0, 5.0]))
}

#[test]
fn a_joint_on_a_side_a_notch_cut_goes_to_the_nearest_piece_and_warns() {
    let on = |at: fn(&BuiltModel) -> SnapGeometry, face| {
        let built = hinged(&plate(), &redrawn(NOTCH), at, face, false);
        assert_eq!(built.joint_warnings, [(Uuid::from_u128(JOINT), 1)]);
        lid(&built)
    };
    assert_eq!(on(front_edge, TOP), Ok(([-25.0, -25.0, 10.0], UP)));
    assert_eq!(on(front_edge, FRONT), Ok(([-25.0, -25.0, 10.0], DOWN)));
    assert_eq!(on(front_corner, TOP), Ok(([40.0, -25.0, 10.0], UP)));
    assert_eq!(on(front_corner, FRONT), Ok(([40.0, -25.0, 10.0], DOWN)));
    let across = [1.0, 0.0, 0.0];
    assert_eq!(on(front_face, None), Ok(([-25.0, -25.0, 5.0], across)));
}

#[test]
fn a_joint_on_a_side_that_is_gone_is_lost() {
    for between in [STEP_IN, WEDGE] {
        for (at, face, error) in [
            (front_edge as fn(&BuiltModel) -> _, TOP, SnapError::EdgeGone),
            (front_edge, FRONT, SnapError::EdgeGone),
            (front_corner, TOP, SnapError::EdgeGone),
            (front_face, None, SnapError::FaceGone),
        ] {
            let built = hinged(&plate(), &redrawn(between), at, face, false);
            assert_eq!(lid(&built), Err(JointError::Snap(error)));
        }
    }
}

#[test]
fn a_joint_on_a_corner_cut_off_is_lost() {
    // The front ends at (37, -25) now, and only the new corner on the right touches that side.
    let mut now = redrawn(&[(37.0, -25.0)]);
    let id = Uuid::from_u128(101);
    let pos = Point2D::new(40.0, -22.0);
    edit(&mut now, SketchChange::MovePoint { id, pos });
    for face in [TOP, FRONT] {
        let built = hinged(&plate(), &now, front_corner, face, false);
        let gone = Err(JointError::Snap(SnapError::VertexGone));
        assert_eq!(lid(&built), gone);
    }
    let built = hinged(&plate(), &now, front_edge, TOP, false);
    assert_eq!(lid(&built), Ok(([-1.5, -25.0, 10.0], UP)));
}

#[test]
fn a_joint_saved_without_its_place_is_repaired_as_the_build_that_saved_it_did() {
    let saved = |between| lid(&hinged(&plate(), &redrawn(between), front_edge, TOP, true));
    let back = Ok(([0.0, 25.0, 10.0], [0.0, -1.0, 0.0]));
    assert_eq!(saved(NOTCH), back);
    assert_eq!(saved(WEDGE), back);
}

/// An assembly of one instance [`BASE`] of `source`.
fn placed(source: &Arc<BuiltModel>) -> BuiltModel {
    let data = data_id();
    let assembly = assembly_of(data, &[(BASE, 0.0, true)]);
    let built = assembly.build(None, &Fixed::of(&[(data, Arc::clone(source))]));
    Arc::try_unwrap(built.model).expect("nobody else holds it")
}

fn snap(at: SnapGeometry, on: Option<TopoRef>) -> Snap {
    Snap::new(Uuid::from_u128(BASE), at, on)
}

fn origin(snap: &Snap, model: &BuiltModel) -> Option<[f64; 3]> {
    let at = snap.frame(model)?.translation.vector;
    Some([at.x, at.y, at.z].map(|v| (v * 1e6).round() / 1e6 + 0.0))
}

#[test]
fn picking_a_repaired_snap_again_stores_what_it_uses() {
    let (was, now) = (build(&plate()), build(&redrawn(NOTCH)));
    let model = placed(&now);
    let on = TOP.map(|on| face_at(&was, on));
    let picked = snap(front_corner(&was), on).picked_in(&placed(&was));
    assert_eq!(picked.settled(&placed(&was)), picked);

    let again = picked.picked_in(&model);
    assert_ne!(again, picked);
    assert_eq!(again.picked_in(&model), again);
    assert_eq!(origin(&again, &model), origin(&picked, &model));
    for reference in again.at.references() {
        assert_eq!(now.names.resolve_all(reference).len(), 1);
        assert!(!now.names.found_by_fingerprint(reference));
        assert!(!now.names.repaired_by_neighbors(reference));
    }
}

#[test]
fn a_joint_inside_a_sub_assembly_never_goes_to_another_part_at_its_place() {
    let (first, second) = (data_id(), data_id());
    let mut inner = assembly_of(first, &[(1, 0.0, true)]);
    inner.apply(AssemblyTransaction::AddInstance(instance(
        2, second, 0.0, true,
    )));
    let nested = |changed: &PersistentData| {
        let sources = [(first, build(changed)), (second, build(&plate()))];
        inner.build(None, &Fixed::of(&sources)).model
    };
    let was = nested(&plate());
    // Both parts have one there, so only the name tells them apart.
    let of_first = |sub: &Shape, at: [f64; 3]| {
        let (name, fingerprint) = was.names.live_of(sub).expect("every one is named");
        let apart = Point3::from(fingerprint.centroid) - Point3::from(at);
        name.step == Uuid::from_u128(1) && apart.norm() < 1e-6
    };
    let mut edges = was.shape.edges().map(|e| Shape::from_edge(&e));
    let edge = edges.find(|e| of_first(e, [0.0, -25.0, 10.0]));
    let mut faces = was.shape.faces().map(|f| Shape::from_face(&f));
    let top = faces.find(|f| of_first(f, [0.0, 0.0, 10.0]));
    let picked = |sub: Option<Shape>| was.names.reference(&sub?, &was.shape);
    let edge = picked(edge).expect("the first part has a front edge");
    let picked = snap(SnapGeometry::EdgeMidpoint(edge), picked(top)).picked_in(&placed(&was));
    assert_eq!(origin(&picked, &placed(&nested(&redrawn(WEDGE)))), None);
    assert_eq!(
        origin(&picked, &placed(&nested(&redrawn(NOTCH)))),
        Some([-25.0, -25.0, 10.0])
    );
}

#[test]
fn a_joint_on_a_copy_of_a_pattern_stays_on_that_copy() {
    let copies = |mut part: PersistentData| {
        let copies = Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(1), Uuid::from_u128(2)]),
            direction: Axis::world(WorldAxis::X),
            count: 3,
            spacing: 100.0,
            second: None,
        };
        add(&mut part, 3, ModelingOperation::Pattern(copies));
        build(&part)
    };
    let was = copies(plate());
    let edge = edge_at(&was, [100.0, -25.0, 10.0]);
    let top = face_at(&was, [100.0, 0.0, 10.0]);
    let picked = snap(SnapGeometry::EdgeMidpoint(edge), Some(top)).picked_in(&placed(&was));
    let after = |between| origin(&picked, &placed(&copies(redrawn(between))));
    assert_eq!(after(NOTCH), Some([75.0, -25.0, 10.0]));
    assert_eq!(after(WEDGE), None);
}

/// Pins of radius 5 and 20 high around `centers`, their circles numbered from `first`.
fn pins(centers: &[At], first: u128) -> Arc<BuiltModel> {
    let points = (100..).zip(centers).map(|(id, (x, y))| (id, *x, *y));
    let circle = |n| SketchEntity::Circle {
        center: Uuid::from_u128(n),
        radius: 5.0,
    };
    let circles = (0..centers.len() as u128).map(|n| (first + n, circle(100 + n)));
    let mut pd = PersistentData::default();
    let sketch = sketch(points.collect(), circles.collect());
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    add(&mut pd, 2, extrude(1, 20.0));
    build(&pd)
}

#[test]
fn a_joint_on_a_pin_drawn_again_never_goes_to_the_next_pin() {
    let was = pins(&[(0.0, 0.0), (12.0, 0.0)], 200);
    let rim = edge_at(&was, [0.0, 0.0, 20.0]);
    let side = (was.shape.faces().map(|f| Shape::from_face(&f)))
        .find(|f| {
            let axis = f.as_face().and_then(|f| f.revolution_axis());
            axis.is_some_and(|axis| axis.location().x().abs() < 1e-6)
        })
        .and_then(|side| was.names.reference(&side, &was.shape))
        .expect("the pin has a named side");
    let snaps = [
        SnapGeometry::CircleCenter(rim.clone()),
        SnapGeometry::CylinderAxis(side.clone()),
        SnapGeometry::CylinderEnd {
            face: Box::new(side),
            rim,
        },
    ];
    let same = placed(&pins(&[(0.0, 0.0), (12.0, 0.0)], 300));
    let other = placed(&pins(&[(30.0, 0.0), (12.0, 0.0)], 300));
    for (at, height) in snaps.into_iter().zip([20.0, 10.0, 20.0]) {
        let picked = snap(at, None).picked_in(&placed(&was));
        assert_eq!(origin(&picked, &same), Some([0.0, 0.0, height]));
        assert_eq!(origin(&picked, &other), None, "{picked:?}");
    }
}

#[test]
fn a_joint_on_a_pin_resized_and_then_cut_flat_stays_on_its_axis() {
    let mut pd = PersistentData::default();
    let (center, circle) = (Uuid::from_u128(100), Uuid::from_u128(200));
    let radius = 5.0;
    let round = SketchEntity::Circle { center, radius };
    let drawn = sketch(vec![(100, 0.0, 0.0)], vec![(200, round)]);
    let region = build_profile(Uuid::from_u128(1), &drawn).regions[0].clone();
    let ModelingOperation::Extrude(mut pin) = extrude(1, 20.0) else {
        unreachable!("it makes an extrude")
    };
    pin.regions = RegionSelection::Regions(vec![RegionRef::new(region.key, region.probe)]);
    add(&mut pd, 1, ModelingOperation::Sketch(drawn));
    add(&mut pd, 2, ModelingOperation::Extrude(pin));
    let was = build(&pd);
    let rim = SnapGeometry::CircleCenter(edge_at(&was, [0.0, 0.0, 20.0]));
    let picked = snap(rim, None).picked_in(&placed(&was));

    let (id, radius) = (circle, 10.0);
    edit(&mut pd, SketchChange::SetCircleRadius { id, radius });
    for (n, y) in [(300, -8.0), (301, 8.0)] {
        let pos = Point2D::new(6.0, y);
        let point = SketchPoint { pos, fixed: false };
        let id = Uuid::from_u128(n);
        edit(&mut pd, SketchChange::AddPoint { id, point });
    }
    add_line(&mut pd, 310, line(300, 301));
    let now = match &pd.steps()[0].operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("a sketch, not {other:?}"),
    };
    let mut fresh = 400;
    let cut = trim_changes(&now, circle, Point2D::new(10.0, 0.0), || {
        fresh += 1;
        Uuid::from_u128(fresh)
    });
    for change in cut.expect("the piece is trimmable") {
        edit(&mut pd, change);
    }
    let now = build(&pd);
    assert!(now.shape.volume() < 0.95 * std::f64::consts::PI * 100.0 * 20.0);
    assert_eq!(origin(&picked, &placed(&now)), Some([0.0, 0.0, 20.0]));
}

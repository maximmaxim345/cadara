//! A loft that runs on from its last section to the first.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::loft::{Loft, LoftChange, LoftPoint};
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, ResolvedFrame, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::step_error::{ProfileError, ProfileFeature, WalkError};
use modeling_module::topo::name::{NameTag, TopoName};
use module::DataSection;
use nalgebra::Point3;
use occara::shape::Shape;
use std::f64::consts::{PI, TAU};
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

/// How far the middles of the sections lie from Z.
const RING: f64 = 20.0;
const CENTERLINE: u128 = 500;
const LOFT: u128 = 600;
const LATER: u128 = 700;

const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

/// The sketch of section `i`.
const fn section(i: usize) -> Uuid {
    id(100 + i as u128)
}

/// `corners` joined by lines, or a circle for one center and its radius, on `plane` about `middle`.
fn outline(plane: SketchPlane, base: u128, middle: Point2D, shape: &[(f64, f64)]) -> Sketch {
    let ids = || (base..).take(shape.len());
    let circle = matches!(shape, [_]);
    let points = ids().zip(shape).map(|(i, (x, y))| {
        let (x, y) = if circle { (0.0, 0.0) } else { (*x, *y) };
        let pos = Point2D::new(middle.x + x, middle.y + y);
        (id(i), SketchPoint { pos, fixed: false })
    });
    let entities: Vec<(Uuid, SketchEntity)> = if circle {
        let (center, radius) = (id(base), shape[0].0);
        vec![(id(base + 10), SketchEntity::Circle { center, radius })]
    } else {
        let ends = ids().skip(1).chain(std::iter::once(base));
        let line = |(i, end)| {
            let (start, end) = (id(i), id(end));
            (id(i + 10), SketchEntity::Line { start, end })
        };
        ids().zip(ends).map(line).collect()
    };
    Sketch {
        points: points.collect(),
        entities: entities.into_iter().collect(),
        ..rect_sketch(plane, base, (0.0, 0.0), (1.0, 1.0))
    }
}

const fn circle(radius: f64) -> [(f64, f64); 1] {
    [(radius, radius)]
}

const fn square(half: f64) -> [(f64, f64); 4] {
    [(-half, -half), (half, -half), (half, half), (-half, half)]
}

/// Sketches of `shapes` spread evenly around Z, each on a datum plane through it.
fn sketched(shapes: &[&[(f64, f64)]]) -> PersistentData {
    let mut pd = PersistentData::default();
    let angles: Vec<f64> = (0..shapes.len())
        .map(|i| TAU * i as f64 / shapes.len() as f64)
        .collect();
    for (step, angle) in (1..).zip(&angles) {
        let datum = DatumPlane {
            base: SketchPlane::World(Plane::XZ),
            kind: DatumKind::Angle {
                axis: Some(Axis::world(WorldAxis::Z)),
                angle: *angle,
            },
            ..DatumPlane::default()
        };
        add(&mut pd, step, ModelingOperation::Datum(datum));
    }
    let planes = pd.build();
    let world = ResolvedFrame::world(Plane::XZ);
    for ((i, angle), shape) in angles.iter().enumerate().zip(shapes) {
        let datum = id(i as u128 + 1);
        let frame = planes.datum_frames.iter().find(|(step, _)| *step == datum);
        // The first section lies on an origin plane, as one drawn in the app does.
        let (plane, frame) = if i == 0 {
            (SketchPlane::World(Plane::XZ), &world)
        } else {
            let (_, frame) = frame.expect("every datum builds");
            (SketchPlane::Datum(datum), frame)
        };
        let middle = frame.project(Point3::new(RING * angle.cos(), RING * angle.sin(), 0.0));
        let sketch = outline(plane, 1000 * (i as u128 + 1), middle, shape);
        add(&mut pd, 100 + i as u128, ModelingOperation::Sketch(sketch));
    }
    pd
}

fn closed(count: usize) -> Loft {
    Loft {
        sections: (0..count).map(section).collect(),
        closed: true,
        ..Loft::default()
    }
}

fn lofted(mut pd: PersistentData, loft: Loft) -> PersistentData {
    add(&mut pd, LOFT, ModelingOperation::Loft(loft));
    pd
}

fn build(pd: &PersistentData) -> BuiltModel {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid());
    built
}

fn error(pd: &PersistentData) -> WalkError {
    let mut errors = pd.build().errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    errors.remove(0).error
}

fn face_names(built: &BuiltModel) -> Vec<TopoName> {
    let name = |face| built.names.name_of(&Shape::from_face(&face)).cloned();
    let mut names: Vec<TopoName> = built
        .shape
        .faces()
        .map(|face| name(face).expect("every face has a name"))
        .collect();
    names.sort();
    names
}

/// Whether `name` is that of a side, or of one of several from the same edge.
fn is_side(name: &TopoName) -> bool {
    match name.tag {
        NameTag::LoftSide { .. } => true,
        NameTag::Twin { .. } => name.parents.iter().all(is_side),
        _ => false,
    }
}

#[test]
fn a_closed_loft_through_circles_comes_close_to_a_torus() {
    let torus = TAU * RING * PI * 25.0;
    let round = circle(5.0);
    let built = build(&lofted(sketched(&[&round[..]; 12]), closed(12)));
    let off = (built.shape.volume() / torus - 1.0).abs();
    assert!(off < 3e-4, "{off}");
    assert!(face_names(&built).iter().all(is_side));
}

#[test]
fn moving_a_section_of_a_ring_of_three_keeps_it_closed_and_its_shape() {
    let (wide, narrow, flat) = (
        square(4.0),
        square(3.0),
        [(-4.0, -2.0), (4.0, -2.0), (4.0, 2.0), (-4.0, 2.0)],
    );
    let mut pd = lofted(sketched(&[&wide[..], &narrow, &flat]), closed(3));
    let before = build(&pd).shape.volume();
    for (from, to) in [(0, 1), (2, 0), (0, 2)] {
        let ModelingOperation::Loft(loft) = &pd.steps().last().unwrap().operation else {
            panic!("the last step is the loft");
        };
        let order = loft.reordered(from, to).unwrap();
        pd.apply(ModelingTransaction::Edit {
            step_id: id(LOFT),
            change: ModelingChange::Loft(LoftChange::SetSections(order.clone())),
        });
        let ModelingOperation::Loft(loft) = &pd.steps().last().unwrap().operation else {
            panic!("the last step is the loft");
        };
        assert!(loft.closed);
        assert_eq!(loft.sections, order);
        let off = build(&pd).shape.volume() / before - 1.0;
        assert!(off.abs() < 1e-3, "{from} to {to}: {off}");
    }
}

#[test]
fn closing_a_loft_keeps_the_names_of_its_sides() {
    let (wide, narrow) = (square(4.0), square(3.0));
    let pd = || sketched(&[&wide[..], &narrow, &wide]);
    let open = Loft {
        closed: false,
        ..closed(3)
    };
    let open = face_names(&build(&lofted(pd(), open)));
    let ring = face_names(&build(&lofted(pd(), closed(3))));
    assert_eq!(open.len(), 6);
    assert_eq!(ring.len(), 4);
    let sides: Vec<TopoName> = open.into_iter().filter(is_side).collect();
    assert_eq!(ring, sides);
}

#[test]
fn a_ring_of_unlike_sections_names_everything() {
    let (corners, round) = (square(4.0), circle(4.0));
    let built = build(&lofted(
        sketched(&[&corners[..], &round, &corners, &round]),
        closed(4),
    ));
    let names = face_names(&built);
    assert!(names.iter().all(is_side), "{names:?}");
    let edges = built.shape.edges().map(|e| Shape::from_edge(&e));
    let vertices = built.shape.vertices().map(|v| Shape::from_vertex(&v));
    for sub in edges.chain(vertices) {
        assert!(built.names.name_of(&sub).is_some());
    }
}

#[test]
fn a_fillet_runs_all_the_way_around_a_ring() {
    let (wide, narrow) = (square(4.0), square(3.0));
    let mut pd = lofted(sketched(&[&wide[..], &narrow, &wide]), closed(3));
    let ring = build(&pd);
    // An edge along the ring is longer than one across it.
    let edges = ring.shape.edges().map(|e| (Shape::from_edge(&e), e));
    let along: Vec<_> = edges
        .filter(|(_, e)| e.centroid_and_length().is_some_and(|(_, l)| l > 50.0))
        .map(|(sub, _)| ring.names.reference(&sub, &ring.shape))
        .map(|edge| edge.expect("the edge has a name"))
        .collect();
    assert_eq!(along.len(), 4);
    let fillet = Fillet {
        radius: 1.0,
        target: FilletTarget::Edges(along),
        end: None,
        more_sets: Vec::new(),
    };
    add(&mut pd, LATER, ModelingOperation::Fillet(fillet));
    let gone = ring.shape.volume() - build(&pd).shape.volume();
    // Each takes 1 - PI / 4 of a square, along less than the circle through the sections.
    let most = 4.0 * (1.0 - PI / 4.0) * TAU * RING;
    assert!((0.8 * most..most).contains(&gone), "{gone} of {most}");

    // The picks stay when a section moves out.
    let moved = SketchChange::MovePoint {
        id: id(1000),
        pos: Point2D::new(RING - 5.0, -4.0),
    };
    pd.apply(ModelingTransaction::Edit {
        step_id: section(0),
        change: ModelingChange::Sketch(moved),
    });
    build(&pd);
}

#[test]
fn a_ring_adds_cuts_and_makes_a_new_body() {
    let corners = square(4.0);
    let ring = build(&lofted(sketched(&[&corners[..]; 4]), closed(4)));
    let ring = ring.shape.volume();
    let block = 60.0 * 60.0 * 10.0;
    for (mode, volume, bodies) in [
        (ExtrudeMode::Subtract, block - ring / 2.0, 1),
        (ExtrudeMode::Add, block + ring / 2.0, 1),
        (ExtrudeMode::NewBody, block + ring, 2),
    ] {
        let mut pd = sketched(&[&corners[..]; 4]);
        let xy = SketchPlane::World(Plane::XY);
        let plate = rect_sketch(xy, 90_000, (-30.0, -30.0), (30.0, 30.0));
        add(&mut pd, LATER, ModelingOperation::Sketch(plate));
        let extrude = Extrude {
            sketch_id: id(LATER),
            extent: ExtrudeExtent::Blind { depth: 10.0 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            ..Extrude::default()
        };
        add(&mut pd, LATER + 1, ModelingOperation::Extrude(extrude));
        let built = build(&lofted(pd, Loft { mode, ..closed(4) }));
        let got = built.shape.volume();
        assert!((got - volume).abs() < 1e-4 * volume, "{mode:?}: {got}");
        assert_eq!(built.shape.solids().len(), bodies, "{mode:?}");
    }
}

#[test]
fn a_ring_through_sections_out_of_order_is_refused() {
    let round = circle(4.0);
    let mut loft = closed(4);
    loft.sections.swap(1, 2);
    let broken = error(&lofted(sketched(&[&round[..]; 4]), loft));
    assert_eq!(broken, ProfileError::LoftClosedBroken.into());
}

#[test]
fn a_loft_that_can_not_close_says_why() {
    let round = circle(5.0);
    let pd = || sketched(&[&round[..]; 4]);
    let waiting = build(&lofted(pd(), closed(2)));
    assert_eq!(waiting.shape.faces().count(), 0, "it waits for a third");

    let pointed = Loft {
        points: vec![LoftPoint {
            sketch: section(3),
            point: id(4000),
        }],
        ..closed(4)
    };
    let pointed = error(&lofted(pd(), pointed));
    assert_eq!(pointed, ProfileError::LoftClosedPoint.into());

    let along = |entity: SketchEntity| {
        let mut pd = pd();
        let xy = SketchPlane::World(Plane::XY);
        let mut sketch = rect_sketch(xy, 50_000, (0.0, 0.0), (1.0, 1.0));
        let point = |x, y| SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        };
        sketch.points = [
            (id(1), point(0.0, 0.0)),
            (id(2), point(RING, 0.0)),
            (id(3), point(0.0, -RING)),
        ]
        .into_iter()
        .collect();
        sketch.entities = std::iter::once((id(4), entity)).collect();
        add(&mut pd, CENTERLINE, ModelingOperation::Sketch(sketch));
        let centerline = CurveChain {
            sketch: id(CENTERLINE),
            curves: vec![id(4)],
        };
        lofted(
            pd,
            Loft {
                centerline,
                ..closed(4)
            },
        )
    };
    let center = id(1);
    let open = along(SketchEntity::Arc {
        center,
        start: id(2),
        end: id(3),
    });
    assert_eq!(error(&open), ProfileError::LoftClosedCenterlineOpen.into());
    let radius = RING;
    let round = build(&along(SketchEntity::Circle { center, radius }));
    let torus = TAU * RING * PI * 25.0;
    let volume = round.shape.volume();
    assert!((volume - torus).abs() < 1e-3 * torus, "{volume}");
}

#[test]
fn a_loft_saves_closed_only_when_it_is() {
    let saved = |loft: &Loft| serde_json::to_value(loft).expect("the loft serializes");
    let open = Loft {
        closed: false,
        ..closed(3)
    };
    assert!(saved(&open).get("closed").is_none());
    for loft in [open, closed(3)] {
        let read: Loft = serde_json::from_value(saved(&loft)).expect("the loft reads");
        assert_eq!(read, loft);
    }
}

#[test]
fn a_ring_on_one_plane_has_no_volume() {
    for shape in [&circle(4.0)[..], &square(4.0)] {
        for (x, y) in [(0.0, 20.0), (40.0, 0.0)] {
            let mut pd = PersistentData::default();
            for (i, (x, y)) in (0u128..).zip([(0.0, 0.0), (20.0, 0.0), (x, y)]) {
                let xy = SketchPlane::World(Plane::XY);
                let sketch = outline(xy, 1000 * (i + 1), Point2D::new(x, y), shape);
                add(&mut pd, 100 + i, ModelingOperation::Sketch(sketch));
            }
            let flat = error(&lofted(pd, closed(3)));
            assert_eq!(flat, ProfileError::NoVolume(ProfileFeature::Loft).into());
        }
    }
}

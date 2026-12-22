// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::number::Number;
use modeling_module::operation::datum::{midway_frame, DatumKind, DatumPlane};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, AxisRef};
use modeling_module::operation::sketch::{Plane, PlaneFrame, Point2D, ResolvedFrame, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Delete, ModelingTransaction, PersistentData};
use modeling_module::topo::name::TopoRef;
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use nalgebra::{Point3, Vector3};
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const BOX_SKETCH: u128 = 1;
const BOX: u128 = 2;
const DATUM: u128 = 3;
const SKETCH: u128 = 4;
const EXTRUDE: u128 = 5;

fn extrude(sketch: u128, depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
    })
}

/// A box from (0, 0, 0) to (10, 10, 5).
fn block() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        BOX_SKETCH,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            100,
            (0.0, 0.0),
            (10.0, 10.0),
        )),
    );
    add(&mut pd, BOX, extrude(BOX_SKETCH, 5.0));
    pd
}

/// A reference to the face or edge of the box whose centroid lies at `at`.
fn reference_at(pd: &PersistentData, edge: bool, at: [f64; 3]) -> TopoRef {
    let built = pd.build();
    let shapes: Vec<Shape> = if edge {
        built.shape.edges().map(|e| Shape::from_edge(&e)).collect()
    } else {
        built.shape.faces().map(|f| Shape::from_face(&f)).collect()
    };
    let sub = shapes
        .into_iter()
        .find(|s| {
            let c = NameRegistry::fingerprint(s).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the box has a subshape there");
    built
        .names
        .reference(&sub, &built.shape)
        .expect("every subshape is named")
}

fn face(pd: &PersistentData, at: [f64; 3]) -> SketchPlane {
    SketchPlane::Face {
        reference: Box::new(reference_at(pd, false, at)),
        frame_hint: PlaneFrame::new(at, [1.0, 0.0, 0.0]),
    }
}

fn edge_axis(pd: &PersistentData, at: [f64; 3]) -> Axis {
    Axis {
        reference: AxisRef::Edge(Box::new(reference_at(pd, true, at))),
        flip: false,
    }
}

fn frame(built: &BuiltModel) -> ResolvedFrame {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
        .datum_frames
        .iter()
        .find(|(id, _)| *id == Uuid::from_u128(DATUM))
        .map(|(_, frame)| frame.clone())
        .expect("the datum built")
}

/// The box with a datum through its top front edge, turned from its top face by `degrees`.
fn angled(degrees: f64) -> PersistentData {
    let mut pd = block();
    let datum = DatumPlane {
        base: face(&pd, [5.0, 5.0, 5.0]),
        kind: DatumKind::Angle {
            axis: Some(edge_axis(&pd, [5.0, 0.0, 5.0])),
            angle: degrees.to_radians(),
        },
        ..Default::default()
    };
    add(&mut pd, DATUM, ModelingOperation::Datum(datum));
    pd
}

fn set_angle(pd: &mut PersistentData, degrees: f64) {
    let mut operation = pd
        .steps()
        .iter()
        .find(|s| s.id == Uuid::from_u128(DATUM))
        .expect("the datum is a step")
        .operation
        .clone();
    Number::DatumAngle.set(&mut operation, degrees);
    let ModelingOperation::Datum(datum) = operation else {
        unreachable!("the step is a datum");
    };
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(DATUM),
        change: modeling_module::operation::ModelingChange::Datum(
            modeling_module::operation::datum::DatumChange::SetKind(Box::new(datum.kind)),
        ),
    });
}

fn distance(frame: &ResolvedFrame, point: [f64; 3]) -> f64 {
    frame
        .normal
        .dot(&(Point3::from(point) - frame.origin))
        .abs()
}

#[test]
fn an_angled_plane_holds_its_edge_and_turns_from_its_base() {
    let frame = frame(&angled(30.0).build());
    assert!(distance(&frame, [0.0, 0.0, 5.0]) < 1e-9);
    assert!(distance(&frame, [10.0, 0.0, 5.0]) < 1e-9);
    let turned = frame.normal.dot(&Vector3::z()).clamp(-1.0, 1.0).acos();
    assert!((turned.to_degrees() - 30.0).abs() < 1e-9, "{turned}");
}

#[test]
fn an_angle_of_zero_lays_the_plane_through_its_edge_parallel_to_the_base() {
    let mut pd = block();
    let datum = DatumPlane {
        base: SketchPlane::World(Plane::XY),
        kind: DatumKind::Angle {
            axis: Some(edge_axis(&pd, [5.0, 0.0, 5.0])),
            angle: 0.0,
        },
        ..Default::default()
    };
    let operation = ModelingOperation::Datum(datum);
    assert_eq!(Number::DatumAngle.refusal(&operation, 0.0), None);
    add(&mut pd, DATUM, operation);
    let frame = frame(&pd.build());
    assert!(frame.normal.cross(&Vector3::z()).norm() < 1e-9);
    assert!(distance(&frame, [3.0, 7.0, 5.0]) < 1e-9);
}

#[test]
fn a_negative_angle_turns_the_plane_the_other_way() {
    let up = frame(&angled(30.0).build()).normal;
    let down = frame(&angled(-30.0).build()).normal;
    assert!((up.z - down.z).abs() < 1e-9 && (up.y + down.y).abs() < 1e-9 && up.y.abs() > 0.1);
}

#[test]
fn an_axis_crossing_the_base_fails_the_angled_plane_with_a_readable_error() {
    let mut pd = block();
    let datum = DatumPlane {
        base: face(&pd, [5.0, 5.0, 5.0]),
        kind: DatumKind::Angle {
            axis: Some(edge_axis(&pd, [0.0, 0.0, 2.5])),
            angle: 45f64.to_radians(),
        },
        ..Default::default()
    };
    add(&mut pd, DATUM, ModelingOperation::Datum(datum));
    let errors: Vec<String> = pd.build().errors.iter().map(ToString::to_string).collect();
    assert_eq!(
        errors,
        ["The axis crosses the base plane. Pick an axis parallel to it, like an edge of the face."]
    );
}

#[test]
fn a_feature_on_an_angled_plane_follows_the_angle_and_keeps_its_edge_points() {
    let mut pd = angled(30.0);
    let on_datum = SketchPlane::Datum(Uuid::from_u128(DATUM));
    add(
        &mut pd,
        SKETCH,
        ModelingOperation::Sketch(rect_sketch(on_datum, 400, (-2.0, 0.0), (2.0, 3.0))),
    );
    add(&mut pd, EXTRUDE, extrude(SKETCH, 1.0));
    let top = |built: &BuiltModel| {
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let vertices = built.shape.mesh().expect("the body meshes").vertices();
        vertices
            .iter()
            .map(occara::geom::Point::z)
            .fold(f64::MIN, f64::max)
    };
    let before = pd.build();
    let corner = frame(&before).lift(Point2D::new(-2.0, 0.0));
    set_angle(&mut pd, 60.0);
    let after = pd.build();
    assert!(top(&after) > top(&before) + 0.5);
    let moved = frame(&after).lift(Point2D::new(-2.0, 0.0));
    assert!(
        (corner.x() - moved.x()).abs() < 1e-9
            && (corner.y() - moved.y()).abs() < 1e-9
            && (corner.z() - moved.z()).abs() < 1e-9
    );
}

fn midway(pd: &mut PersistentData, first: SketchPlane, second: SketchPlane) -> ResolvedFrame {
    let datum = DatumPlane {
        base: first,
        kind: DatumKind::Midway {
            second: Some(second),
        },
        ..Default::default()
    };
    add(pd, DATUM, ModelingOperation::Datum(datum));
    frame(&pd.build())
}

#[test]
fn a_midway_plane_between_opposite_sides_of_a_box_lies_in_the_middle() {
    let mut pd = block();
    let (left, right) = (face(&pd, [0.0, 5.0, 2.5]), face(&pd, [10.0, 5.0, 2.5]));
    let frame = midway(&mut pd, left, right);
    assert!(frame.normal.cross(&Vector3::x()).norm() < 1e-9);
    assert!(distance(&frame, [5.0, 7.0, 1.0]) < 1e-9);
}

#[test]
fn a_midway_plane_between_planes_facing_the_same_way_lies_in_the_middle() {
    let mut pd = block();
    let top = face(&pd, [5.0, 5.0, 5.0]);
    let frame = midway(&mut pd, SketchPlane::World(Plane::XY), top);
    assert!(frame.normal.cross(&Vector3::z()).norm() < 1e-9);
    assert!(distance(&frame, [3.0, 7.0, 2.5]) < 1e-9);
}

#[test]
fn a_midway_plane_between_faces_meeting_at_an_edge_cuts_through_their_corner() {
    let mut pd = block();
    let (top, front) = (face(&pd, [5.0, 5.0, 5.0]), face(&pd, [5.0, 0.0, 2.5]));
    let frame = midway(&mut pd, top, front);
    let bisector = Vector3::new(0.0, 1.0, 1.0).normalize();
    assert!(
        (frame.normal - bisector).norm() < 1e-9,
        "{:?}",
        frame.normal
    );
    assert!(distance(&frame, [0.0, 0.0, 5.0]) < 1e-9);
    assert!(distance(&frame, [5.0, 2.5, 2.5]) < 1e-9);
}

#[test]
fn a_midway_plane_between_nearly_parallel_planes_stays_between_them() {
    let bottom = ResolvedFrame::world(Plane::XY);
    for tilt in [1e-8_f64, 1e-4] {
        for facing in [1.0, -1.0] {
            let normal = Vector3::new(tilt.sin(), 0.0, facing * tilt.cos());
            let top = ResolvedFrame {
                origin: Point3::new(0.0, 0.0, 5.0),
                x_axis: Vector3::y().cross(&normal),
                y_axis: Vector3::y(),
                normal,
            };
            let frame = midway_frame(&bottom, &top);
            assert!(frame.normal.cross(&Vector3::z()).norm() < tilt, "{frame:?}");
            assert!(
                (frame.origin - Point3::new(0.0, 0.0, 2.5)).norm() < 1e-3,
                "{frame:?}"
            );
        }
    }
}

#[test]
fn a_lost_axis_edge_fails_the_angled_plane_with_a_readable_error() {
    let mut pd = block();
    let datum = DatumPlane {
        base: SketchPlane::World(Plane::XY),
        kind: DatumKind::Angle {
            axis: Some(edge_axis(&pd, [5.0, 0.0, 5.0])),
            angle: 45f64.to_radians(),
        },
        ..Default::default()
    };
    add(&mut pd, DATUM, ModelingOperation::Datum(datum));
    pd.apply(ModelingTransaction::Delete(Delete {
        id: Uuid::from_u128(BOX),
        name: "Extrude 1".into(),
    }));
    let built = pd.build();
    let errors: Vec<String> = built
        .errors
        .iter()
        .filter(|e| e.step == Uuid::from_u128(DATUM))
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        errors,
        ["The axis edge is no longer in the model. Pick another axis."]
    );
}

#[test]
fn a_datum_saved_before_its_type_loads_and_saves_as_an_offset() {
    let saved = r#"{"base":{"World":"XZ"},"offset":5.0}"#;
    let datum: DatumPlane = serde_json::from_str(saved).expect("an old datum reads");
    assert_eq!(datum.kind, DatumKind::Offset);
    assert_eq!(
        serde_json::to_string(&datum).expect("a datum writes"),
        saved
    );
}

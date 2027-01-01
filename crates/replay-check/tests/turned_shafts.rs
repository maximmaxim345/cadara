//! A hole on a shaft stays at the end it was picked at, with its angle running the same way round
//! that end, however the shaft is turned and whatever happened to the end, natively and on the web.

use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Drill, Hole, HoleKind, HoleTip};
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::on_cylinder::OnCylinder;
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::placement::Placement;
use modeling_module::topo::name::TopoRef;
use module::DataSection;
use occara::shape::{Face, Shape};
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

const DATUM: u128 = 1;
const SKETCH: u128 = 2;
const SHAFT: u128 = 3;
const CUT_SKETCH: u128 = 4;
const CUT: u128 = 5;
const MOVE: u128 = 6;
const HOLE: u128 = 7;

const RADIUS: f64 = 10.0;
const LENGTH: f64 = 40.0;

type Vector = [f64; 3];

fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: Vector) -> Vector {
    a.map(|c| c / dot(a, a).sqrt())
}

/// `a` turned by whole or broken degrees about X or Y.
fn turned(a: Vector, about: WorldAxis, degrees: f64) -> Vector {
    let (sin, cos) = degrees.to_radians().sin_cos();
    match about {
        WorldAxis::X => [a[0], a[1] * cos - a[2] * sin, a[1] * sin + a[2] * cos],
        WorldAxis::Y => [a[0] * cos + a[2] * sin, a[1], a[2] * cos - a[0] * sin],
        WorldAxis::Z => a,
    }
}

fn add(pd: &mut PersistentData, id: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: format!("Step {id}"),
        operation,
        part_number: None,
        folder: None,
        joins_touching: true,
    }));
}

fn point(id: u128, x: f64, y: f64) -> (Uuid, SketchPoint) {
    let pos = Point2D::new(x, y);
    (Uuid::from_u128(id), SketchPoint { pos, fixed: false })
}

fn extrude(sketch: u128, extent: ExtrudeExtent, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent,
        picked_mode: Some(mode),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

fn shaft_on(plane: SketchPlane) -> PersistentData {
    let mut pd = PersistentData::default();
    extend_shaft(&mut pd, plane);
    pd
}

fn extend_shaft(pd: &mut PersistentData, plane: SketchPlane) {
    let sketch = Sketch {
        plane,
        points: vec![point(100, 0.0, 0.0)],
        entities: vec![(
            Uuid::from_u128(101),
            SketchEntity::Circle {
                center: Uuid::from_u128(100),
                radius: RADIUS,
            },
        )],
        ..Sketch::default()
    };
    add(pd, SKETCH, ModelingOperation::Sketch(sketch));
    let extent = ExtrudeExtent::Blind { depth: LENGTH };
    add(pd, SHAFT, extrude(SKETCH, extent, ExtrudeMode::Add));
}

/// The shaft on the ground sketched on a plane turned about one of the part's axes.
fn shaft_turned(about: WorldAxis, degrees: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let datum = DatumPlane {
        base: SketchPlane::World(Plane::XY),
        offset: 0.0,
        kind: DatumKind::Angle {
            axis: Some(Axis::world(about)),
            angle: degrees.to_radians(),
        },
    };
    add(&mut pd, DATUM, ModelingOperation::Datum(datum));
    extend_shaft(&mut pd, SketchPlane::Datum(Uuid::from_u128(DATUM)));
    pd
}

/// The shaft turned about an axis of the part by a Move step of its own.
fn moved(mut pd: PersistentData, about: WorldAxis, degrees: f64) -> PersistentData {
    let body = pd.build().bodies[0].id.clone();
    let rotation_deg = match about {
        WorldAxis::X => [degrees, 0.0, 0.0],
        WorldAxis::Y => [0.0, degrees, 0.0],
        WorldAxis::Z => [0.0, 0.0, degrees],
    };
    let operation = MoveBody {
        body: Some(body),
        pivot: [0.0; 3],
        placement: Placement {
            translation: [0.0; 3],
            rotation_deg,
        },
        align: None,
    };
    add(&mut pd, MOVE, ModelingOperation::Move(operation));
    pd
}

fn cylinder(built: &BuiltModel) -> Face {
    let round = |f: &Face| {
        f.cylinder_radius()
            .is_some_and(|r| (r - RADIUS).abs() < 1e-6)
    };
    built.shape.faces().find(round).expect("the shaft is round")
}

fn clicked(pd: &PersistentData, at: Vector) -> OnCylinder {
    let built = pd.build();
    let face = Shape::from_face(&cylinder(&built));
    let reference = built.names.reference(&face, &built.shape).expect("named");
    built.place_on_cylinder(&reference, at).expect("a cylinder")
}

fn hole(placed: OnCylinder) -> ModelingOperation {
    ModelingOperation::Hole(Hole {
        kind: HoleKind::Simple { diameter: 4.0 },
        extent: ExtrudeExtent::Blind { depth: 6.0 },
        drill: Some(Drill {
            tip: HoleTip::Flat,
            flipped: false,
            oriented: true,
            both_ways: false,
        }),
        cylinder: Some(Box::new(placed)),
        ..Hole::default()
    })
}

/// Where the hole of `placed` starts in `pd`, after building it.
fn start_of(pd: &PersistentData, placed: &OnCylinder) -> Vector {
    let mut pd = pd.clone();
    add(&mut pd, HOLE, hole(placed.clone()));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    built.cylinder_seat(placed).expect("there").point().into()
}

fn assert_near(at: Vector, expected: Vector, what: &str) {
    assert!(
        (0..3).all(|i| (at[i] - expected[i]).abs() < 1e-6),
        "{what}: at {at:?}, not {expected:?}"
    );
}

/// The place `up` a shaft whose foot is at the origin and which runs along `axis`, at the angle `placed`
/// has from the part's X axis laid across `axis`, or from its Y axis on a shaft along X.
fn place(placed: &OnCylinder, axis: Vector, up: f64) -> Vector {
    let along = axis[0].abs() > 1.0 - 1e-9;
    let zero = if along {
        [0.0, 1.0, 0.0]
    } else {
        unit([0, 1, 2].map(|i| f64::from(i == 0) - axis[0] * axis[i]))
    };
    let side = cross(axis, zero);
    let (sin, cos) = placed.angle.sin_cos();
    [0, 1, 2].map(|i| axis[i] * up + (zero[i] * cos + side[i] * sin) * RADIUS)
}

/// A place 33 up the standing shaft, 7 below its upper end, and one 12 up, from its lower end.
const PICKS: [(Vector, f64); 2] = [([6.0, 8.0, 33.0], 33.0), ([6.0, -8.0, 12.0], 12.0)];

const TURNS: [f64; 8] = [80.0, 90.0, 100.0, 180.0, -80.0, -90.0, -100.0, 270.0];

#[wasm_bindgen_test(unsupported = test)]
fn a_shaft_turned_about_any_axis_keeps_the_end_and_the_way_round() {
    wasm_libc::init();
    let standing = shaft_on(SketchPlane::World(Plane::XY));
    for (at, up) in PICKS {
        let placed = clicked(&standing, at);
        assert!(placed.rim.is_some(), "the end has a flat face");
        for about in [WorldAxis::X, WorldAxis::Y] {
            for degrees in TURNS {
                let axis = turned([0.0, 0.0, 1.0], about, degrees);
                let expected = place(&placed, axis, up);
                let what = format!("{about:?} by {degrees}, {up} up");
                let on = shaft_turned(about, degrees);
                assert_near(start_of(&on, &placed), expected, &what);
                let by = moved(standing.clone(), about, degrees);
                assert_near(start_of(&by, &placed), expected, &format!("{what}, moved"));
            }
        }
        // About X the zero turns along, so the hole stays at its place on the shaft.
        let half = start_of(&shaft_turned(WorldAxis::X, 180.0), &placed);
        assert_near(half, turned(at, WorldAxis::X, 180.0), "turned upside down");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shaft_put_on_another_plane_keeps_the_end_and_the_way_round() {
    wasm_libc::init();
    let standing = shaft_on(SketchPlane::World(Plane::XY));
    for plane in [Plane::XZ, Plane::YZ] {
        let on = shaft_on(SketchPlane::World(plane));
        let span = cylinder(&on.build()).cylinder_span().expect("a cylinder");
        // The foot lies at the origin.
        let far = if dot(span.end, span.end) > 1.0 {
            span.end
        } else {
            span.start
        };
        for (at, up) in PICKS {
            let placed = clicked(&standing, at);
            let expected = place(&placed, unit(far), up);
            assert_near(start_of(&on, &placed), expected, &format!("{plane:?}"));
        }
    }
}

fn top_rim(pd: &PersistentData) -> TopoRef {
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .find(|e| {
            e.centroid_and_length()
                .is_some_and(|(at, _)| (at[2] - LENGTH).abs() < 1e-6)
        })
        .expect("the shaft has an upper rim");
    built
        .names
        .reference(&Shape::from_edge(&edge), &built.shape)
        .expect("named")
}

/// Cuts what lies above the line from (-20, `left`) to (20, `right`) in XZ off the standing shaft.
fn cut_off(pd: &mut PersistentData, left: f64, right: f64) {
    let corners = [(-20.0, left), (20.0, right), (20.0, 60.0), (-20.0, 60.0)];
    let id = |i: usize| Uuid::from_u128(200 + i as u128);
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: (200..)
            .zip(corners)
            .map(|(i, (x, y))| point(i, x, y))
            .collect(),
        entities: (0..4)
            .map(|i| {
                let line = SketchEntity::Line {
                    start: id(i),
                    end: id((i + 1) % 4),
                };
                (Uuid::from_u128(210 + i as u128), line)
            })
            .collect(),
        ..Sketch::default()
    };
    add(pd, CUT_SKETCH, ModelingOperation::Sketch(sketch));
    let extent = ExtrudeExtent::Symmetric { depth: 60.0 };
    add(pd, CUT, extrude(CUT_SKETCH, extent, ExtrudeMode::Subtract));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shaft_with_another_end_keeps_the_end_when_it_is_turned() {
    wasm_libc::init();
    let plain = shaft_on(SketchPlane::World(Plane::XY));
    let edges = || vec![top_rim(&plain)];
    let mut rounded = plain.clone();
    let fillet = Fillet {
        radius: 2.0,
        target: FilletTarget::Edges(edges()),
        more_sets: vec![],
        end: None,
    };
    add(&mut rounded, CUT, ModelingOperation::Fillet(fillet));
    let mut chamfered = plain.clone();
    let chamfer = Chamfer {
        distance: 2.0,
        target: ChamferTarget::Edges(edges()),
        uneven: None,
    };
    add(&mut chamfered, CUT, ModelingOperation::Chamfer(chamfer));
    let mut slanted = plain.clone();
    cut_off(&mut slanted, 30.0, 40.0);
    let mut shorter = plain.clone();
    cut_off(&mut shorter, 30.0, 30.0);
    // Where the cylinder ends and whether the face picked at that end is still there.
    let cases = [
        ("rounded", &rounded, 38.0, true),
        ("chamfered", &chamfered, 38.0, true),
        ("slanted", &slanted, 37.5, false),
        ("shorter", &shorter, 30.0, false),
    ];
    let before = clicked(&plain, [6.0, 8.0, 33.0]);
    for (name, pd, top, kept) in cases {
        assert_near(
            start_of(pd, &before),
            [6.0, 8.0, top - 7.0],
            &format!("{name}, standing"),
        );
        // Picked on the end as it is now, the hole keeps to it at every angle.
        let after = clicked(pd, [6.0, 8.0, top - 7.0]);
        for about in [WorldAxis::X, WorldAxis::Y] {
            for degrees in TURNS {
                let axis = turned([0.0, 0.0, 1.0], about, degrees);
                let on = moved(pd.clone(), about, degrees);
                let what = format!("{name}, {about:?} by {degrees}");
                assert_near(start_of(&on, &after), place(&after, axis, top - 7.0), &what);
                let up = axis[2].abs() < 1e-6;
                if kept || axis[2] > 1e-6 {
                    assert_near(
                        start_of(&on, &before),
                        place(&before, axis, top - 7.0),
                        &format!("{what}, picked before"),
                    );
                } else if !up {
                    // Without its face the end is the one on the side it was on.
                    let down = axis.map(|c| -c);
                    let expected = place(&before, down, -7.0);
                    assert_near(
                        start_of(&on, &before),
                        expected,
                        &format!("{what}, its face gone"),
                    );
                } else {
                    // Square to it, the end toward +Y or +X.
                    let rising = axis[0] + axis[1] > 0.0;
                    let expected = if rising {
                        place(&before, axis, top - 7.0)
                    } else {
                        place(&before, axis.map(|c| -c), -7.0)
                    };
                    assert_near(
                        start_of(&on, &before),
                        expected,
                        &format!("{what}, square with its face gone"),
                    );
                }
            }
        }
    }
}

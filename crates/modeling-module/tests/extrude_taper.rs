// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::draft::DraftFaces;
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::step_error::{ProfileError, WalkError};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const SKETCH: u128 = 100;
const EXTRUDE: u128 = 200;
const SECOND: u128 = 300;
const TILT: u128 = 400;

fn tapered(depth: f64, degrees: f64) -> Extrude {
    Extrude {
        sketch_id: Uuid::from_u128(SKETCH),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        regions: RegionSelection::All,
        taper: degrees.to_radians(),
        ..Extrude::default()
    }
}

/// `extrude` of a 20 x 30 rectangle on XY.
fn block(extrude: Extrude) -> PersistentData {
    let mut pd = PersistentData::default();
    let sketch = rect_sketch(SketchPlane::World(Plane::XY), 10, (0.0, 0.0), (20.0, 30.0));
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(&mut pd, EXTRUDE, ModelingOperation::Extrude(extrude));
    pd
}

/// `extrude` of a circle about the origin of XY.
fn round(radius: f64, extrude: Extrude) -> PersistentData {
    let center = Uuid::from_u128(1010);
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(
            center,
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(1011),
            SketchEntity::Circle { center, radius },
        )],
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(&mut pd, EXTRUDE, ModelingOperation::Extrude(extrude));
    pd
}

/// The volume over a `width` x `length` rectangle whose sides lean out by `degrees` over `height`.
fn flared(width: f64, length: f64, height: f64, degrees: f64) -> f64 {
    let slope = degrees.to_radians().tan();
    let around = slope * height * height * (width + length);
    width.mul_add(length * height, around) + 4.0 / 3.0 * slope * slope * height.powi(3)
}

fn assert_volume(built: &BuiltModel, expected: f64) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let volume = built.shape.volume();
    assert!(
        (volume - expected).abs() < 1e-6 * expected,
        "{volume} is not {expected}"
    );
}

/// The one error of the build.
fn failure(pd: &PersistentData) -> ProfileError {
    let built = pd.build();
    let [error] = built.errors.as_slice() else {
        panic!("one error: {:?}", built.errors);
    };
    let WalkError::Profile(error) = &error.error else {
        panic!("a profile error: {error}");
    };
    *error
}

/// The subshape of `subs` whose middle lies nearest `at`, as a pick of it.
fn pick(built: &BuiltModel, subs: impl Iterator<Item = Shape>, at: [f64; 3]) -> TopoRef {
    let (sub, fingerprint) = subs
        .map(|sub| {
            let fingerprint = NameRegistry::fingerprint(&sub);
            (sub, fingerprint)
        })
        .min_by(|(_, a), (_, b)| {
            let from = |c: [f64; 3]| (0..3).map(|i| (c[i] - at[i]).powi(2)).sum::<f64>();
            from(a.centroid).total_cmp(&from(b.centroid))
        })
        .expect("the model has subshapes");
    TopoRef {
        name: built.names.name_of(&sub).expect("it has a name").clone(),
        selector: RefSelector::Single,
        fingerprint,
        adjacency: vec![],
    }
}

#[test]
fn a_negative_taper_narrows_the_extrude_along_its_depth() {
    let built = block(tapered(10.0, -10.0)).build();
    assert_volume(&built, flared(20.0, 30.0, 10.0, -10.0));
    let (_, max) = built.shape.bounding_box().expect("the body has a size");
    assert!((max[0] - 20.0).abs() < 1e-3, "the sketch keeps its size");
}

#[test]
fn a_positive_taper_widens_the_extrude_along_its_depth() {
    let built = block(tapered(10.0, 10.0)).build();
    assert_volume(&built, flared(20.0, 30.0, 10.0, 10.0));
}

#[test]
fn an_extrude_the_other_way_tapers_away_from_its_sketch_too() {
    let built = block(tapered(-10.0, -10.0)).build();
    assert_volume(&built, flared(20.0, 30.0, 10.0, -10.0));
}

#[test]
fn a_tapered_circle_is_a_cone() {
    let built = round(10.0, tapered(10.0, -10.0)).build();
    let end = 10f64.mul_add(-10f64.to_radians().tan(), 10.0);
    let volume = PI * 10.0 / 3.0 * 10f64.mul_add(end, end.mul_add(end, 100.0));
    assert_volume(&built, volume);
}

#[test]
fn an_extruded_face_tapers_from_the_face() {
    let mut pd = block(tapered(10.0, 0.0));
    let built = pd.build();
    let faces = built.shape.faces().map(|f| Shape::from_face(&f));
    let top = pick(&built, faces, [10.0, 15.0, 10.0]);
    add(
        &mut pd,
        SECOND,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::nil(),
            faces: vec![top],
            ..tapered(5.0, -10.0)
        }),
    );
    assert_volume(&pd.build(), 6000.0 + flared(20.0, 30.0, 5.0, -10.0));
}

#[test]
fn a_step_after_the_extrude_keeps_its_picks_when_the_taper_changes() {
    let mut pd = block(tapered(10.0, 0.0));
    let built = pd.build();
    let edges = built.shape.edges().map(|e| Shape::from_edge(&e));
    let edge = pick(&built, edges, [20.0, 15.0, 10.0]);
    add(
        &mut pd,
        SECOND,
        ModelingOperation::Fillet(Fillet {
            radius: 1.0,
            target: FilletTarget::Edges(vec![edge]),
            end: None,
            more_sets: Vec::new(),
        }),
    );
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(EXTRUDE),
        change: ModelingChange::Extrude(ExtrudeChange::SetTaper(-10f64.to_radians())),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_eq!(built.shape.faces().count(), 7);
}

#[test]
fn a_taper_past_where_the_sides_meet_names_one_that_builds() {
    let ProfileError::TaperTooFar { builds } = failure(&block(tapered(30.0, -45.0))) else {
        panic!("the sides meet before the end");
    };
    // The 20 mm wide block closes at atan(10 / 30), about 18.4 degrees.
    assert!((-1843..=-1500).contains(&builds), "{builds}");
    let built = block(tapered(30.0, f64::from(builds) / 100.0)).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
}

#[test]
fn a_taper_past_the_tip_of_a_cone_names_one_that_builds() {
    let error = failure(&round(5.0, tapered(20.0, -30.0)));
    assert!(
        matches!(error, ProfileError::TaperTooFar { builds } if builds > -1404),
        "{error}"
    );
}

#[test]
fn a_side_along_an_ellipse_can_not_taper() {
    let mut pd = round(5.0, tapered(10.0, 0.0));
    let top = |built: &BuiltModel| {
        let faces = built.shape.faces().map(|f| Shape::from_face(&f));
        pick(built, faces, [0.0, 0.0, 10.0])
    };
    // Tilting the top of the cylinder leaves it an ellipse.
    let tilt = DraftFaces {
        faces: vec![top(&pd.build())],
        neutral: Some(SketchPlane::World(Plane::YZ)),
        flipped: false,
        angle: 60f64.to_radians(),
    };
    add(&mut pd, TILT, ModelingOperation::Draft(tilt));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let cap = Extrude {
        sketch_id: Uuid::nil(),
        faces: vec![top(&built)],
        ..tapered(5.0, -10.0)
    };
    add(&mut pd, SECOND, ModelingOperation::Extrude(cap));
    assert_eq!(failure(&pd), ProfileError::TaperCurved);
}

/// The dialog keeps the taper while another extent is tried.
#[test]
fn only_a_distance_extrude_tapers() {
    let built = block(Extrude {
        extent: ExtrudeExtent::Symmetric { depth: 10.0 },
        ..tapered(10.0, -10.0)
    })
    .build();
    assert_volume(&built, 6000.0);
}

/// The curves of `sketches` in one sketch on XY.
fn drawing(sketches: &[Sketch]) -> Sketch {
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: sketches.iter().flat_map(|s| s.points.clone()).collect(),
        entities: sketches.iter().flat_map(|s| s.entities.clone()).collect(),
        ..Sketch::default()
    }
}

/// A rectangle `width` wide and `length` long from (`x`, `y`), point ids from `id`.
fn rect(id: u128, at: (f64, f64), width: f64, length: f64) -> Sketch {
    let corner = (at.0 + width, at.1 + length);
    rect_sketch(SketchPlane::World(Plane::XY), id, at, corner)
}

fn disk(id: u128, at: (f64, f64), radius: f64) -> Sketch {
    let center = Uuid::from_u128(id);
    let pos = Point2D::new(at.0, at.1);
    Sketch {
        points: vec![(center, SketchPoint { pos, fixed: false })],
        entities: vec![(
            Uuid::from_u128(id + 1),
            SketchEntity::Circle { center, radius },
        )],
        ..Sketch::default()
    }
}

/// `extrude` of the regions of `sketch`.
fn extruded(sketch: Sketch, extrude: Extrude) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(&mut pd, EXTRUDE, ModelingOperation::Extrude(extrude));
    pd
}

/// The region of `sketch` around `probe`.
fn region_at(sketch: &Sketch, probe: Point2D) -> RegionSelection {
    let region = build_profile(Uuid::from_u128(SKETCH), sketch)
        .region_containing(probe)
        .expect("a region lies there")
        .clone();
    RegionSelection::Regions(vec![RegionRef {
        boundary: region.key.boundary.clone(),
        key: region.key,
        probe,
        pattern: None,
        accepted: Vec::new(),
    }])
}

/// The volume between z 0 and `height` of a solid whose section at z has the area `area(z)`, a quadratic.
fn between(height: f64, area: impl Fn(f64) -> f64) -> f64 {
    4.0f64.mul_add(area(height / 2.0), area(0.0) + area(height)) * height / 6.0
}

/// How far a side leaning by `degrees` lies outside its foot at `z`.
fn lean(degrees: f64, z: f64) -> f64 {
    z * degrees.to_radians().tan()
}

#[test]
fn a_hole_in_the_profile_leans_the_other_way() {
    let sketch = drawing(&[
        rect(10, (0.0, 0.0), 20.0, 30.0),
        disk(1010, (10.0, 15.0), 3.0),
    ]);
    let ring = Extrude {
        regions: region_at(&sketch, Point2D::new(2.0, 2.0)),
        ..tapered(10.0, -10.0)
    };
    let built = extruded(sketch, ring).build();
    let hole = between(10.0, |z| PI * (3.0 - lean(-10.0, z)).powi(2));
    assert_volume(&built, flared(20.0, 30.0, 10.0, -10.0) - hole);
}

#[test]
fn regions_apart_taper_each() {
    let sketch = drawing(&[
        rect(10, (0.0, 0.0), 20.0, 30.0),
        rect(50, (100.0, 0.0), 10.0, 10.0),
    ]);
    let built = extruded(sketch, tapered(10.0, -10.0)).build();
    assert_volume(
        &built,
        flared(20.0, 30.0, 10.0, -10.0) + flared(10.0, 10.0, 10.0, -10.0),
    );
}

#[test]
fn touching_regions_taper_as_one() {
    let sketch = drawing(&[
        rect(10, (0.0, 0.0), 20.0, 30.0),
        rect(50, (20.0, 0.0), 10.0, 30.0),
    ]);
    let built = extruded(sketch, tapered(10.0, -10.0)).build();
    assert_volume(&built, flared(30.0, 30.0, 10.0, -10.0));
}

#[test]
fn a_cut_and_a_new_body_taper_too() {
    let tool = flared(10.0, 10.0, 10.0, -5.0);
    for (mode, volumes) in [
        (ExtrudeMode::Subtract, vec![6000.0 - tool]),
        (ExtrudeMode::NewBody, vec![6000.0, tool]),
    ] {
        let mut pd = block(tapered(10.0, 0.0));
        let square = rect(1000, (5.0, 10.0), 10.0, 10.0);
        add(&mut pd, SECOND, ModelingOperation::Sketch(square));
        add(
            &mut pd,
            TILT,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(SECOND),
                picked_mode: Some(mode),
                ..tapered(10.0, -5.0)
            }),
        );
        let built = pd.build();
        assert!(built.errors.is_empty(), "{mode:?}: {:?}", built.errors);
        let got: Vec<f64> = built.bodies.iter().map(|b| b.shape.volume()).collect();
        assert_eq!(got.len(), volumes.len(), "{mode:?}");
        for (got, expected) in got.iter().zip(volumes) {
            assert!((got - expected).abs() < 1e-3, "{mode:?}: {got}, {expected}");
        }
    }
}

#[test]
fn a_parameter_sets_the_taper_angle() {
    let mut pd = block(tapered(10.0, 0.0));
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "lean", "-10 deg",
    )));
    pd.apply(ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(EXTRUDE),
        input: Input::Number(Number::Taper),
        expression: Some(Expression::new("lean", Units::default())),
        settled: None,
    });
    assert_volume(&pd.build(), flared(20.0, 30.0, 10.0, -10.0));
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "lean", "5 deg",
    )));
    assert_volume(&pd.build(), flared(20.0, 30.0, 10.0, 5.0));
}

/// The arcs of a slot run smoothly into its lines, so the kernel follows the whole outline from one side.
#[test]
fn a_slot_tapers_around_its_arcs() {
    let ids = |i: u128| Uuid::from_u128(i);
    let corners = [
        (0.0, 0.0),
        (0.0, -5.0),
        (20.0, -5.0),
        (20.0, 0.0),
        (20.0, 5.0),
        (0.0, 5.0),
    ];
    let line = |start, end| SketchEntity::Line {
        start: ids(start),
        end: ids(end),
    };
    let arc = |center, start, end| SketchEntity::Arc {
        center: ids(center),
        start: ids(start),
        end: ids(end),
    };
    let slot = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0u128..)
            .zip(corners)
            .map(|(i, (x, y))| {
                let pos = Point2D::new(x, y);
                (ids(i), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: vec![
            (ids(10), line(1, 2)),
            (ids(11), arc(3, 2, 4)),
            (ids(12), line(4, 5)),
            (ids(13), arc(0, 5, 1)),
        ],
        ..Sketch::default()
    };
    for degrees in [-10.0, 10.0] {
        let built = extruded(slot.clone(), tapered(10.0, degrees)).build();
        let area = |z: f64| {
            let radius = 5.0 + lean(degrees, z);
            40.0f64.mul_add(radius, PI * radius * radius)
        };
        assert_volume(&built, between(10.0, area));
    }
}

#[test]
fn a_taper_through_zero_to_the_other_sign_keeps_a_later_pick() {
    let mut pd = block(tapered(10.0, -10.0));
    let built = pd.build();
    let edges = built.shape.edges().map(|e| Shape::from_edge(&e));
    let edge = pick(&built, edges, [20.0, 15.0, 10.0]);
    add(
        &mut pd,
        SECOND,
        ModelingOperation::Fillet(Fillet {
            radius: 1.0,
            target: FilletTarget::Edges(vec![edge]),
            end: None,
            more_sets: Vec::new(),
        }),
    );
    let id = built.bodies[0].id.clone();
    for degrees in [-1.0, 0.0, 1.0, 10.0] {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(EXTRUDE),
            change: ModelingChange::Extrude(ExtrudeChange::SetTaper(f64::to_radians(degrees))),
        });
        let built = pd.build();
        assert!(built.errors.is_empty(), "{degrees}: {:?}", built.errors);
        assert!(built.warnings.is_empty(), "{degrees}: {:?}", built.warnings);
        assert_eq!(built.shape.faces().count(), 7, "{degrees}");
        assert_eq!(built.bodies[0].id, id, "{degrees}");
    }
}

/// The taper the failing `pd` names.
fn named_taper(pd: &PersistentData) -> f64 {
    let error = failure(pd);
    let ProfileError::TaperTooFar { builds } = error else {
        panic!("too far: {error}");
    };
    f64::from(builds) / 100.0
}

/// The sides of the first region meet at `atan(5 / 20)`, 14 degrees, those of the second one at 5.7.
#[test]
fn a_taper_too_far_for_two_regions_names_one_that_builds_for_both() {
    let pd = |degrees| {
        let sketch = drawing(&[
            rect(10, (0.0, 0.0), 10.0, 30.0),
            rect(50, (100.0, 0.0), 4.0, 30.0),
        ]);
        extruded(sketch, tapered(20.0, degrees))
    };
    let named = named_taper(&pd(-40.0));
    assert!((-5.71..=-4.0).contains(&named), "{named}");
    assert!(pd(named).build().errors.is_empty());
}

/// One face looks up and the other sideways, whose 5 mm height closes at `atan(2.5 / 20)`, 7.1 degrees.
#[test]
fn a_taper_too_far_for_two_faces_names_one_that_builds_for_both() {
    let sketch = drawing(&[
        rect(10, (0.0, 0.0), 10.0, 30.0),
        rect(50, (100.0, 0.0), 4.0, 30.0),
    ]);
    let feet = extruded(sketch, tapered(5.0, 0.0));
    let built = feet.build();
    let face = |at| {
        let faces = built.shape.faces().map(|f| Shape::from_face(&f));
        pick(&built, faces, at)
    };
    let pd = |degrees| {
        let mut pd = feet.clone();
        let caps = Extrude {
            sketch_id: Uuid::nil(),
            faces: vec![face([5.0, 15.0, 5.0]), face([104.0, 15.0, 2.5])],
            ..tapered(20.0, degrees)
        };
        add(&mut pd, SECOND, ModelingOperation::Extrude(caps));
        pd
    };
    let named = named_taper(&pd(-40.0));
    assert!((-7.12..=-5.0).contains(&named), "{named}");
    let added = flared(10.0, 30.0, 20.0, named) + flared(5.0, 30.0, 20.0, named);
    assert_volume(&pd(named).build(), built.shape.volume() + added);
}

/// A wall 2 thick and 20 high closes when both its sides lean by `atan(1 / 20)`, 2.9 degrees.
#[test]
fn a_ring_tapered_past_where_its_wall_closes_names_one_that_builds() {
    let sketch = drawing(&[disk(1010, (0.0, 0.0), 10.0), disk(1020, (0.0, 0.0), 8.0)]);
    let pd = |degrees| {
        let ring = Extrude {
            regions: region_at(&sketch, Point2D::new(9.0, 0.0)),
            ..tapered(20.0, degrees)
        };
        extruded(sketch.clone(), ring)
    };
    let named = named_taper(&pd(-10.0));
    assert!((-2.86..=-2.0).contains(&named), "{named}");
    assert!(pd(named).build().errors.is_empty());
}

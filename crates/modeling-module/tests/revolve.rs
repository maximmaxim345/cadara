use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::step_error::{ProfileError, ProfileFeature, WalkError};
use modeling_module::topo::name::{CapSide, NameTag, RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::{PI, TAU};
use uuid::Uuid;

mod common;
use common::add;

const SKETCH: u128 = 100;
const REVOLVE: u128 = 300;
const AXIS_LINE: u128 = 30;

/// Unit square at x in [1, 2] plus a detached axis line along the y axis.
fn ring_sketch() -> Sketch {
    let corners = [(1.0, 0.0), (2.0, 0.0), (2.0, 1.0), (1.0, 1.0)];
    let mut points: Vec<(Uuid, SketchPoint)> = corners
        .iter()
        .enumerate()
        .map(|(i, (x, y))| {
            (
                Uuid::from_u128(10 + i as u128),
                SketchPoint {
                    pos: Point2D::new(*x, *y),
                    fixed: false,
                },
            )
        })
        .collect();
    points.push((
        Uuid::from_u128(14),
        SketchPoint {
            pos: Point2D::new(0.0, 0.0),
            fixed: false,
        },
    ));
    points.push((
        Uuid::from_u128(15),
        SketchPoint {
            pos: Point2D::new(0.0, 1.0),
            fixed: false,
        },
    ));
    let mut entities: Vec<(Uuid, SketchEntity)> = (0..4u128)
        .map(|i| {
            (
                Uuid::from_u128(20 + i),
                SketchEntity::Line {
                    start: Uuid::from_u128(10 + i),
                    end: Uuid::from_u128(10 + (i + 1) % 4),
                },
            )
        })
        .collect();
    entities.push((
        Uuid::from_u128(AXIS_LINE),
        SketchEntity::Line {
            start: Uuid::from_u128(14),
            end: Uuid::from_u128(15),
        },
    ));
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points,
        entities,
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
    }
}

fn revolved_ring(angle: f64) -> PersistentData {
    revolved_ring_with(angle, RevolveExtent::OneSide)
}

fn revolved_ring_with(angle: f64, extent: RevolveExtent) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(ring_sketch()));
    add(
        &mut pd,
        REVOLVE,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(SKETCH),
            axis: Some(Axis {
                reference: AxisRef::SketchLine {
                    sketch: Uuid::from_u128(SKETCH),
                    entity: Uuid::from_u128(AXIS_LINE),
                },
                flip: false,
            }),
            angle,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions: RegionSelection::All,
            extent,
        }),
    );
    pd
}

#[test]
fn full_revolution_builds_ring() {
    let pd = revolved_ring(TAU);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = PI * 3.0;
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
    // Side faces carry revolve step names from profile fragments.
    assert!(built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
        .any(
            |n| n.step == Uuid::from_u128(REVOLVE) && matches!(n.tag, NameTag::ExtrudeSide { .. })
        ));
}

#[test]
fn partial_revolution_names_caps() {
    let pd = revolved_ring(PI);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = PI * 3.0 / 2.0;
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
    let cap_sides: Vec<CapSide> = built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
        .filter(|n| n.step == Uuid::from_u128(REVOLVE))
        .filter_map(|n| match n.tag {
            NameTag::ExtrudeCap { side, .. } => Some(side),
            _ => None,
        })
        .collect();
    assert!(cap_sides.contains(&CapSide::Start), "{cap_sides:?}");
    assert!(cap_sides.contains(&CapSide::End), "{cap_sides:?}");
}

#[test]
fn revolve_side_ref_survives_sketch_edit() {
    let mut pd = revolved_ring(TAU);
    let first = pd.build();
    let side_ref = first
        .shape
        .faces()
        .find_map(|f| {
            let sub = Shape::from_face(&f);
            let name = first.names.name_of(&sub)?;
            matches!(name.tag, NameTag::ExtrudeSide { .. }).then(|| TopoRef {
                name: name.clone(),
                selector: RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&sub),
                adjacency: vec![],
            })
        })
        .expect("the ring has a named side face");
    // Widen the profile: outer radius 2 -> 2.5.
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(11),
            pos: Point2D::new(2.5, 0.0),
        }),
    });
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(12),
            pos: Point2D::new(2.5, 1.0),
        }),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = PI * (2.5 * 2.5 - 1.0);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
    assert_eq!(
        built.names.resolve(&side_ref.name).len(),
        1,
        "the picked side face still resolves after the sketch edit"
    );
}

#[test]
fn revolve_with_missing_axis_reports_error() {
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(ring_sketch()));
    add(
        &mut pd,
        REVOLVE,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(SKETCH),
            axis: Some(Axis {
                reference: AxisRef::SketchLine {
                    sketch: Uuid::from_u128(SKETCH),
                    entity: Uuid::from_u128(999),
                },
                flip: false,
            }),
            angle: TAU,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
    let built = pd.build();
    assert!(
        built
            .errors
            .iter()
            .any(|e| e.step == Uuid::from_u128(REVOLVE)),
        "{:?}",
        built.errors
    );
}

#[test]
fn world_axis_revolves_like_the_matching_sketch_line() {
    use modeling_module::operation::pattern::WorldAxis;
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(ring_sketch()));
    add(
        &mut pd,
        REVOLVE,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(SKETCH),
            axis: Some(Axis::world(WorldAxis::Y)),
            regions: RegionSelection::All,
            ..Revolve::default()
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((built.shape.volume() - PI * 3.0).abs() < 1e-6);
}

#[test]
fn revolve_without_axis_builds_nothing_quietly() {
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(ring_sketch()));
    add(
        &mut pd,
        REVOLVE,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(SKETCH),
            regions: RegionSelection::All,
            ..Revolve::default()
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.volume().abs() < 1e-9);
}

#[test]
fn missing_revolve_region_names_the_revolve() {
    use modeling_module::profile::{build_profile, RegionRef};
    let sketch = ring_sketch();
    let mut gone = build_profile(Uuid::from_u128(SKETCH), &sketch).regions[0]
        .key
        .clone();
    gone.sketch = Uuid::from_u128(9999);
    gone.boundary.clear();
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        REVOLVE,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(SKETCH),
            axis: Some(Axis {
                reference: AxisRef::SketchLine {
                    sketch: Uuid::from_u128(SKETCH),
                    entity: Uuid::from_u128(AXIS_LINE),
                },
                flip: false,
            }),
            regions: RegionSelection::Regions(vec![RegionRef {
                key: gone,
                probe: Point2D::new(-5.0, -5.0),
                boundary: vec![],
                pattern: None,
                accepted: Vec::new(),
            }]),
            ..Revolve::default()
        }),
    );
    let built = pd.build();
    assert!(
        built
            .errors
            .iter()
            .any(|e| e.step == Uuid::from_u128(REVOLVE)
                && e.error
                    == WalkError::Profile(ProfileError::MissingRegion(ProfileFeature::Revolve))),
        "{:?}",
        built.errors
    );
}

#[test]
fn flipped_axis_revolves_the_other_way() {
    use modeling_module::operation::pattern::WorldAxis;
    let z_range = |flip| {
        let mut pd = PersistentData::default();
        add(&mut pd, SKETCH, ModelingOperation::Sketch(ring_sketch()));
        add(
            &mut pd,
            REVOLVE,
            ModelingOperation::Revolve(Revolve {
                sketch_id: Uuid::from_u128(SKETCH),
                axis: Some(Axis {
                    flip,
                    ..Axis::world(WorldAxis::Y)
                }),
                angle: PI / 2.0,
                regions: RegionSelection::All,
                ..Revolve::default()
            }),
        );
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let (min, max) = built.shape.bounding_box().unwrap();
        (min[2], max[2])
    };
    let (min, max) = z_range(false);
    assert!(max < 1e-3 && min < -1.9, "{min} {max}");
    let (min, max) = z_range(true);
    assert!(min > -1e-3 && max > 1.9, "{min} {max}");
}

/// A 40 x 30 x 10 box, then a revolve of a rectangle on XZ around `axis`.
fn box_and_revolve_around(axis: Axis) -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(common::rect_sketch(
            SketchPlane::World(Plane::XY),
            100,
            (-40.0, -30.0),
            (0.0, 0.0),
        )),
    );
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 10.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
        }),
    );
    add(
        &mut pd,
        SKETCH,
        ModelingOperation::Sketch(common::rect_sketch(
            SketchPlane::World(Plane::XZ),
            1000,
            (5.0, 2.0),
            (12.0, 8.0),
        )),
    );
    add(
        &mut pd,
        REVOLVE,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(SKETCH),
            axis: Some(axis),
            angle: PI / 2.0,
            regions: RegionSelection::All,
            ..Revolve::default()
        }),
    );
    pd
}

#[test]
fn axis_across_the_profile_plane_is_refused() {
    use modeling_module::operation::pattern::WorldAxis;
    let pd = box_and_revolve_around(Axis::world(WorldAxis::Y));
    let errors: Vec<_> = pd
        .build()
        .errors
        .into_iter()
        .filter(|e| e.step == Uuid::from_u128(REVOLVE))
        .map(|e| e.error)
        .collect();
    assert_eq!(errors, [WalkError::Profile(ProfileError::AxisAcrossPlane)]);
}

#[test]
fn axis_parallel_to_the_profile_plane_builds() {
    let pd = box_and_revolve_around(Axis {
        reference: AxisRef::SketchLine {
            sketch: Uuid::from_u128(1),
            entity: Uuid::from_u128(110),
        },
        flip: false,
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(
        built.shape.volume() > 12000.0 + 1.0,
        "{}",
        built.shape.volume()
    );
}

#[test]
fn extrude_after_a_refused_revolve_keeps_the_box() {
    use modeling_module::operation::pattern::WorldAxis;
    let mut pd = box_and_revolve_around(Axis::world(WorldAxis::Y));
    add(
        &mut pd,
        5,
        ModelingOperation::Sketch(common::rect_sketch(
            SketchPlane::World(Plane::XY).with_offset(10.0),
            2000,
            (-25.0, -20.0),
            (-15.0, -10.0),
        )),
    );
    add(
        &mut pd,
        6,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(5),
            extent: ExtrudeExtent::Blind { depth: 8.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
        }),
    );
    let built = pd.build();
    assert_eq!(built.shape.solids().len(), 1);
    assert!(
        (built.shape.volume() - 12800.0).abs() < 1e-6,
        "{}",
        built.shape.volume()
    );
}

/// A revolve about the world X axis of `sketch` on XY.
fn revolved_about_x(sketch: Sketch) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        REVOLVE,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(SKETCH),
            axis: Some(Axis::world(WorldAxis::X)),
            angle: TAU,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
    pd
}

#[test]
fn a_profile_crossing_the_axis_is_refused() {
    let square = common::rect_sketch(SketchPlane::World(Plane::XY), 100, (-1.0, -1.0), (1.0, 1.0));
    let errors: Vec<_> = revolved_about_x(square)
        .build()
        .errors
        .into_iter()
        .map(|e| e.error)
        .collect();
    assert_eq!(errors, [WalkError::Profile(ProfileError::CrossesAxis)]);
}

#[test]
fn a_profile_with_an_edge_on_the_axis_builds() {
    let square = common::rect_sketch(SketchPlane::World(Plane::XY), 100, (-1.0, 0.0), (1.0, 1.0));
    let built = revolved_about_x(square).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((built.shape.volume() - 2.0 * PI).abs() < 1e-6);
}

/// A full turn about the world Z axis of a 100 x 10 rectangle on XZ whose inner edge lies at `inner_x`.
fn disc_drawn_to_the_axis(inner_x: f64) -> Shape {
    let mut pd = PersistentData::default();
    let profile = common::rect_sketch(
        SketchPlane::World(Plane::XZ),
        100,
        (inner_x, 0.5),
        (100.0, 10.5),
    );
    add(&mut pd, SKETCH, ModelingOperation::Sketch(profile));
    add(
        &mut pd,
        REVOLVE,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(SKETCH),
            axis: Some(Axis::world(WorldAxis::Z)),
            angle: TAU,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built.shape
}

#[test]
fn a_profile_reaching_a_hair_past_the_axis_builds_the_solid_disc() {
    // The cursor over the axis pixel with snapping off lands here.
    let overshot = disc_drawn_to_the_axis(-2.149_797_211_359_327_8e-7);
    let on_axis = disc_drawn_to_the_axis(0.0);
    assert!(overshot.is_valid());
    assert_eq!(overshot.faces().count(), on_axis.faces().count());
    assert!((overshot.volume() - on_axis.volume()).abs() < 1e-6 * on_axis.volume());
}

fn built_ring(angle: f64, extent: RevolveExtent) -> Shape {
    let built = revolved_ring_with(angle, extent).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid());
    built.shape
}

#[test]
fn symmetric_turns_half_the_angle_each_way_from_the_sketch_plane() {
    let one_side = built_ring(PI / 2.0, RevolveExtent::OneSide);
    let symmetric = built_ring(PI / 2.0, RevolveExtent::Symmetric);
    assert!((symmetric.volume() - one_side.volume()).abs() < 1e-6);
    let (min, max) = symmetric.bounding_box().expect("the ring has bounds");
    assert!((min[2] + max[2]).abs() < 1e-6, "{min:?} {max:?}");
    assert!(max[2] > 1.0);
}

#[test]
fn two_sides_turn_the_angle_forward_and_the_second_angle_back() {
    let one_side = built_ring(PI * 2.0 / 3.0, RevolveExtent::OneSide);
    let two_sides = built_ring(
        PI / 2.0,
        RevolveExtent::TwoSides {
            second_angle: PI / 6.0,
        },
    );
    assert!((two_sides.volume() - one_side.volume()).abs() < 1e-6);
    let (min, max) = two_sides.bounding_box().expect("the ring has bounds");
    assert!((min[2] + 2.0).abs() < 1e-3, "{min:?}");
    assert!((max[2] - 1.0).abs() < 1e-3, "{max:?}");
}

#[test]
fn a_full_turn_builds_the_same_ring_with_every_extent() {
    let one_side = built_ring(TAU, RevolveExtent::OneSide);
    for (angle, extent) in [
        (TAU, RevolveExtent::Symmetric),
        (
            TAU * 2.0 / 3.0,
            RevolveExtent::TwoSides {
                second_angle: TAU / 3.0,
            },
        ),
    ] {
        let ring = built_ring(angle, extent);
        assert!(
            (ring.volume() - one_side.volume()).abs() < 1e-6,
            "{extent:?}"
        );
        assert_eq!(ring.faces().count(), one_side.faces().count(), "{extent:?}");
    }
}

#[test]
fn a_revolve_saved_without_an_extent_turns_one_side() {
    let saved = serde_json::json!({
        "sketch_id": "00000000-0000-4000-8000-000000000001",
        "axis": null,
        "angle": 1.0,
        "mode": "Add",
        "regions": "All"
    });
    let revolve: Revolve = serde_json::from_value(saved).expect("the saved revolve reads");
    assert_eq!(revolve.extent, RevolveExtent::OneSide);
}

#[test]
fn two_sides_take_angles_turning_one_way_up_to_a_full_turn() {
    let revolve = ModelingOperation::Revolve(Revolve {
        angle: 200f64.to_radians(),
        extent: RevolveExtent::TwoSides { second_angle: 0.0 },
        ..Revolve::default()
    });
    assert_eq!(Number::SecondAngle.refusal(&revolve, 160.0), None);
    assert!(Number::SecondAngle.refusal(&revolve, 170.0).is_some());
    assert!(Number::SecondAngle.refusal(&revolve, -30.0).is_some());
    assert!(Number::Angle.refusal(&revolve, 361.0).is_some());
}

#[test]
fn angles_reading_one_parameter_are_checked_together_after_it_changes() {
    let mut pd = revolved_ring_with(
        100f64.to_radians(),
        RevolveExtent::TwoSides {
            second_angle: 250f64.to_radians(),
        },
    );
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "p", "250 deg",
    )));
    for (number, text) in [(Number::Angle, "350 deg - p"), (Number::SecondAngle, "p")] {
        pd.apply(ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(REVOLVE),
            input: Input::Number(number),
            expression: Some(Expression::new(text, Units::default())),
            settled: None,
        });
    }
    let whole = built_ring(350f64.to_radians(), RevolveExtent::OneSide).volume();
    for p in ["250 deg", "10 deg"] {
        pd.apply(ModelingTransaction::SetParameter(Parameter::new("p", p)));
        let built = pd.build();
        assert!(built.errors.is_empty(), "p = {p}: {:?}", built.errors);
        assert!((built.shape.volume() - whole).abs() < 1e-6, "p = {p}");
    }
}

#[test]
fn typed_angles_past_a_full_turn_fail_the_step() {
    let built = revolved_ring_with(
        300f64.to_radians(),
        RevolveExtent::TwoSides {
            second_angle: 100f64.to_radians(),
        },
    )
    .build();
    assert_eq!(built.errors.len(), 1, "{:?}", built.errors);
    assert!(built.shape.volume().abs() < 1e-9);
}

//! Holes on a cylinder, which point straight at its axis.

use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Drill, Hole, HoleChange, HoleKind, HoleTip};
use modeling_module::operation::hole_size::{HoleFit, MetricSize, ISO_METRIC};
use modeling_module::operation::on_cylinder::{AxisEnd, OnCylinder};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{
    BuiltModel, HandleAnchor, ModelingTransaction, PersistentData, Step,
};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{HoleError, WalkError};
use modeling_module::topo::name::{hole_section, NameTag, TopoRef};
use module::DataSection;
use nalgebra::Point3;
use occara::shape::{PointState, Shape};
use sketch_solver::math;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const SKETCH: u128 = 1;
const SHAFT: u128 = 2;
const BORE_SKETCH: u128 = 3;
const BORE: u128 = 4;
const HOLE: u128 = 5;
const LATER: u128 = 6;
const LATER_SKETCH: u128 = 7;
const CENTER: u128 = 100;
const CIRCLE: u128 = 101;

fn circle(plane: SketchPlane, center: (f64, f64), radius: f64, id: u128) -> Sketch {
    let center_id = Uuid::from_u128(id);
    let mut sketch = Sketch {
        plane,
        ..Sketch::default()
    };
    sketch.points.push((
        center_id,
        SketchPoint {
            pos: Point2D::new(center.0, center.1),
            fixed: false,
        },
    ));
    sketch.entities.push((
        Uuid::from_u128(id + 1),
        SketchEntity::Circle {
            center: center_id,
            radius,
        },
    ));
    sketch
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

/// A shaft of `radius` and `length` along the normal of `plane` from its origin.
fn shaft_on(plane: Plane, radius: f64, length: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let sketch = circle(SketchPlane::World(plane), (0.0, 0.0), radius, CENTER);
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    let extent = ExtrudeExtent::Blind { depth: length };
    add(&mut pd, SHAFT, extrude(SKETCH, extent, ExtrudeMode::Add));
    pd
}

/// A shaft of `radius` and `length` up from the ground with a hole of radius `inner` along its axis.
fn tube(radius: f64, inner: f64, length: f64) -> PersistentData {
    let mut pd = shaft_on(Plane::XY, radius, length);
    let sketch = circle(
        SketchPlane::World(Plane::XY),
        (0.0, 0.0),
        inner,
        CENTER + 10,
    );
    add(&mut pd, BORE_SKETCH, ModelingOperation::Sketch(sketch));
    let bore = extrude(
        BORE_SKETCH,
        ExtrudeExtent::ThroughAll,
        ExtrudeMode::Subtract,
    );
    add(&mut pd, BORE, bore);
    pd
}

fn cylinder_of(built: &BuiltModel, radius: f64) -> TopoRef {
    let face = built
        .shape
        .faces()
        .find(|f| {
            f.cylinder_radius()
                .is_some_and(|r| (r - radius).abs() < 1e-9 * radius)
        })
        .expect("the model has a cylinder of that radius");
    built
        .names
        .reference(&Shape::from_face(&face), &built.shape)
        .expect("every face is named")
}

/// A place on the cylinder of `radius` clicked at `at`.
fn clicked(pd: &PersistentData, radius: f64, at: [f64; 3]) -> OnCylinder {
    let built = pd.build();
    built
        .place_on_cylinder(&cylinder_of(&built, radius), at)
        .expect("a cylinder takes a hole")
}

fn hole_at(placed: OnCylinder, kind: HoleKind, extent: ExtrudeExtent, tip: HoleTip) -> Hole {
    Hole {
        kind,
        extent,
        drill: Some(Drill {
            tip,
            flipped: false,
            oriented: true,
            both_ways: false,
        }),
        cylinder: Some(Box::new(placed)),
        ..Hole::default()
    }
}

fn simple(placed: OnCylinder, diameter: f64, depth: f64) -> Hole {
    hole_at(
        placed,
        HoleKind::Simple { diameter },
        ExtrudeExtent::Blind { depth },
        HoleTip::Flat,
    )
}

fn drilled(pd: &PersistentData, hole: &Hole) -> BuiltModel {
    let mut pd = pd.clone();
    add(&mut pd, HOLE, ModelingOperation::Hole(hole.clone()));
    pd.build()
}

fn error_of(built: &BuiltModel) -> Option<&WalkError> {
    built
        .errors
        .iter()
        .find(|e| e.step == Uuid::from_u128(HOLE))
        .map(|e| &e.error)
}

fn assert_built(built: &BuiltModel) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid(), "the body is sound");
}

fn holds(built: &BuiltModel, at: [f64; 3]) -> bool {
    built
        .shape
        .classify_points(&[at], 1e-7)
        .expect("classified")[0]
        == PointState::Inside
}

/// The area of a circle of `radius` within `half` of a line through its center.
fn strip(radius: f64, half: f64) -> f64 {
    if half >= radius {
        return std::f64::consts::PI * radius * radius;
    }
    2.0 * (half * (radius * radius - half * half).sqrt()
        + radius * radius * math::atan2(half, (radius * radius - half * half).sqrt()))
}

/// What a tool along x takes from a tube around z between `outer` and `inner`, where `section`
/// gives the tool's radius at x, computed without the kernel.
fn removed(outer: f64, inner: f64, section: impl Fn(f64) -> f64) -> f64 {
    let steps = 200_000;
    let width = 2.0 * outer / f64::from(steps);
    let half = |radius: f64, x: f64| (radius * radius - x * x).max(0.0).sqrt();
    (0..steps)
        .map(|i| {
            let x = (f64::from(i) + 0.5) * width - outer;
            let radius = section(x);
            if radius <= 0.0 {
                0.0
            } else {
                (strip(radius, half(outer, x)) - strip(radius, half(inner, x))) * width
            }
        })
        .sum()
}

/// How far off the kernel measures a volume with trimmed round faces, as a share of the volume.
const MEASURED: f64 = 3e-6;

fn assert_removes(pd: &PersistentData, hole: &Hole, expected: f64) -> BuiltModel {
    let before = pd.build().shape.volume();
    let built = drilled(pd, hole);
    assert_built(&built);
    let taken = before - built.shape.volume();
    assert!(
        (taken - expected).abs() < expected * 1e-4 + before * MEASURED,
        "takes {taken}, not {expected}"
    );
    built
}

const COUNTERBORE: HoleKind = HoleKind::Counterbore {
    diameter: 4.0,
    bore_diameter: 8.0,
    bore_depth: 3.0,
};
const COUNTERSINK: HoleKind = HoleKind::Countersink {
    diameter: 4.0,
    sink_diameter: 8.0,
    angle: std::f64::consts::FRAC_PI_2,
};

#[test]
fn a_click_holds_the_hole_from_the_nearer_end_and_the_part_x_axis() {
    let shaft = shaft_on(Plane::XY, 10.0, 40.0);
    let low = clicked(&shaft, 10.0, [0.0, 10.0, 12.0]);
    assert_eq!(low.end, AxisEnd::Start);
    assert!((low.distance - 12.0).abs() < 1e-9);
    assert!((low.angle.to_degrees() - 90.0).abs() < 1e-9);
    let high = clicked(&shaft, 10.0, [0.0, -10.0, 33.0]);
    assert_eq!(high.end, AxisEnd::End);
    assert!((high.distance - 7.0).abs() < 1e-9);
    assert!((high.angle.to_degrees() + 90.0).abs() < 1e-9);
    // Along X the part's Y axis gives the zero.
    let lying = clicked(&shaft_on(Plane::YZ, 10.0, 40.0), 10.0, [5.0, 10.0, 0.0]);
    assert!(lying.angle.abs() < 1e-9);
    assert!((lying.distance - 5.0).abs() < 1e-9);
}

/// The rim of the shaft at height 40.
fn top_rim(pd: &PersistentData) -> TopoRef {
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .find(|e| {
            e.circle_axis()
                .is_some_and(|a| (a.location().z() - 40.0).abs() < 1e-9)
        })
        .expect("the shaft has a top rim");
    built
        .names
        .reference(&Shape::from_edge(&edge), &built.shape)
        .expect("every edge is named")
}

#[test]
fn a_flat_face_and_a_cone_give_no_place() {
    let mut pd = shaft_on(Plane::XY, 10.0, 40.0);
    let chamfer = Chamfer {
        distance: 2.0,
        target: ChamferTarget::Edges(vec![top_rim(&pd)]),
        uneven: None,
    };
    add(&mut pd, BORE, ModelingOperation::Chamfer(chamfer));
    let built = pd.build();
    let others: Vec<TopoRef> = built
        .shape
        .faces()
        .filter(|f| f.cylinder_radius().is_none())
        .filter_map(|f| built.names.reference(&Shape::from_face(&f), &built.shape))
        .collect();
    assert_eq!(others.len(), 3, "two flat ends and the cone");
    for face in others {
        assert!(built.place_on_cylinder(&face, [0.0; 3]).is_none());
    }
}

#[test]
fn a_hole_points_at_the_axis_from_outside() {
    let shaft = shaft_on(Plane::XY, 10.0, 40.0);
    let hole = simple(clicked(&shaft, 10.0, [10.0, 0.0, 12.0]), 4.0, 6.0);
    let built = assert_removes(
        &shaft,
        &hole,
        removed(10.0, 0.0, |x| if x > 4.0 { 2.0 } else { 0.0 }),
    );
    assert!(!holds(&built, [4.1, 0.0, 12.0]));
    assert!(holds(&built, [3.9, 0.0, 12.0]));
}

#[test]
fn a_recess_on_a_shaft_counts_from_where_its_rim_meets_the_sides() {
    let shaft = shaft_on(Plane::XY, 10.0, 40.0);
    let place = clicked(&shaft, 10.0, [10.0, 0.0, 20.0]);
    let rim = 84.0_f64.sqrt();
    let depth = ExtrudeExtent::Blind { depth: 8.0 };
    let bored = hole_at(place.clone(), COUNTERBORE, depth.clone(), HoleTip::Flat);
    assert_removes(
        &shaft,
        &bored,
        removed(10.0, 0.0, |x| match x {
            x if x > rim - 3.0 => 4.0,
            x if x > 2.0 => 2.0,
            _ => 0.0,
        }),
    );
    // The cone goes on widening above its typed diameter, so nothing of the shaft stands over it.
    let sunk = hole_at(place, COUNTERSINK, depth, HoleTip::Flat);
    assert_removes(
        &shaft,
        &sunk,
        removed(10.0, 0.0, |x| match x {
            x if x > 2.0 => (4.0 + x - rim).max(2.0),
            _ => 0.0,
        }),
    );
}

#[test]
fn a_recess_inside_a_tube_counts_from_the_clicked_point() {
    let tube = tube(20.0, 10.0, 40.0);
    let place = clicked(&tube, 10.0, [10.0, 0.0, 20.0]);
    let depth = ExtrudeExtent::Blind { depth: 7.0 };
    let bored = hole_at(place.clone(), COUNTERBORE, depth.clone(), HoleTip::Flat);
    let built = assert_removes(
        &tube,
        &bored,
        removed(20.0, 10.0, |x| match x {
            x if x > 0.0 && x < 13.0 => 4.0,
            x if x > 0.0 && x < 17.0 => 2.0,
            _ => 0.0,
        }),
    );
    assert!(holds(&built, [-10.5, 0.0, 20.0]), "the far wall stays");
    let sunk = hole_at(place, COUNTERSINK, depth, HoleTip::Flat);
    assert_removes(
        &tube,
        &sunk,
        removed(20.0, 10.0, |x| match x {
            x if x > 0.0 && x < 17.0 => (14.0 - x).clamp(2.0, 4.0),
            _ => 0.0,
        }),
    );
}

/// The center of the only circle of `radius` the hole left, which bounds the bore at its recess.
fn seat_of(built: &BuiltModel, radius: f64) -> [f64; 3] {
    let centers: Vec<[f64; 3]> = built
        .shape
        .edges()
        .filter_map(|e| e.centroid_and_length())
        .filter(|(_, length)| (length - std::f64::consts::TAU * radius).abs() < 1e-6)
        .map(|(center, _)| center)
        .collect();
    assert_eq!(centers.len(), 1, "one circle of {radius}: {centers:?}");
    centers[0]
}

/// Puts the head of every metric screw, as wide and high as its recess is typed, into the hole of `kind` in a
/// round face from 1.2 times as wide as the recess on, and asserts that nothing of it stands out of the face
/// or runs into the body.
fn assert_heads_sink_in(inside: bool, kind: impl Fn(&MetricSize) -> Option<(HoleKind, f64, f64)>) {
    let mut sizes = 0;
    for size in ISO_METRIC {
        let Some((kind, wide, high)) = kind(size) else {
            continue;
        };
        sizes += 1;
        let bore = Hole {
            kind,
            ..Hole::default()
        }
        .diameter()
            / 2.0;
        for share in [1.2, 1.6, 4.0] {
            let radius = wide * share;
            let length = wide * 8.0;
            let pd = if inside {
                tube(radius + 3.0 * high + wide, radius, length)
            } else {
                shaft_on(Plane::XY, radius, length)
            };
            let place = clicked(&pd, radius, [radius, 0.0, length / 2.0]);
            let hole = hole_at(place, kind, ExtrudeExtent::ThroughAll, HoleTip::Flat);
            let built = drilled(&pd, &hole);
            assert_built(&built);
            let what = format!("{} on {radius}, inside: {inside}", size.designation);
            let seat = seat_of(&built, bore)[0];
            let sunk = matches!(kind, HoleKind::Countersink { .. });
            let mut head = Vec::new();
            for layer in 0..=10 {
                let up = f64::from(layer) / 10.0;
                let widest = if sunk {
                    bore + (wide - bore) * up
                } else {
                    wide
                };
                for ring in 0..=4 {
                    for spoke in 0..24 {
                        let (sin, cos) =
                            math::sin_cos(f64::from(spoke) * std::f64::consts::TAU / 24.0);
                        let aside = widest * f64::from(ring) / 4.0;
                        let x = if inside {
                            seat - high * up
                        } else {
                            seat + high * up
                        };
                        head.push([x, aside * cos, length / 2.0 + aside * sin]);
                    }
                }
            }
            for [x, y, _] in &head {
                let off = (x * x + y * y).sqrt();
                assert!(
                    if inside {
                        off >= radius - 1e-6
                    } else {
                        off <= radius + 1e-6
                    },
                    "{what}: the head stands {} out",
                    (off - radius).abs()
                );
            }
            let states = built
                .shape
                .classify_points(&head, 1e-6)
                .expect("classified");
            assert!(
                !states.contains(&PointState::Inside),
                "{what}: the head fits"
            );
        }
    }
    assert!(sizes > 9, "{sizes} sizes have one");
}

fn cap_screw(size: &MetricSize) -> Option<(HoleKind, f64, f64)> {
    let recess = size.counterbore?;
    let kind = HoleKind::Counterbore {
        diameter: size.diameter(HoleFit::Normal),
        bore_diameter: recess.diameter,
        bore_depth: recess.depth,
    };
    Some((kind, recess.diameter / 2.0, recess.depth))
}

fn countersunk_screw(size: &MetricSize) -> Option<(HoleKind, f64, f64)> {
    let sink_diameter = size.countersink?;
    let diameter = size.diameter(HoleFit::Normal);
    let kind = HoleKind::Countersink {
        diameter,
        sink_diameter,
        angle: std::f64::consts::FRAC_PI_2,
    };
    let wide = sink_diameter / 2.0;
    Some((kind, wide, wide - diameter / 2.0))
}

#[test]
fn every_cap_screw_sinks_into_a_shaft() {
    assert_heads_sink_in(false, cap_screw);
}

#[test]
fn every_cap_screw_sinks_into_the_wall_of_a_bore() {
    assert_heads_sink_in(true, cap_screw);
}

#[test]
fn every_countersunk_screw_sinks_into_a_shaft() {
    assert_heads_sink_in(false, countersunk_screw);
}

#[test]
fn every_countersunk_screw_sinks_into_the_wall_of_a_bore() {
    assert_heads_sink_in(true, countersunk_screw);
}

#[test]
fn only_through_all_drills_the_other_side_of_a_tube() {
    let tube = tube(10.0, 6.0, 40.0);
    let place = clicked(&tube, 10.0, [10.0, 0.0, 20.0]);
    let near = removed(10.0, 6.0, |x| if x > 0.0 { 2.0 } else { 0.0 });
    let deep = simple(place.clone(), 4.0, 18.0);
    let built = assert_removes(&tube, &deep, near);
    assert_eq!(built.notes.len(), 1, "it says that it stops");
    // The tip of a hole that ends in the hollow stays off the far wall too.
    let tipped = hole_at(
        place.clone(),
        HoleKind::Simple { diameter: 4.0 },
        ExtrudeExtent::Blind { depth: 15.5 },
        HoleTip::Angle {
            angle: 60.0_f64.to_radians(),
        },
    );
    assert_eq!(assert_removes(&tube, &tipped, near).notes.len(), 1);
    let short = simple(place.clone(), 4.0, 9.0);
    assert!(assert_removes(&tube, &short, near).notes.is_empty());
    let through = Hole {
        extent: ExtrudeExtent::ThroughAll,
        ..deep
    };
    assert!(assert_removes(&tube, &through, 2.0 * near).notes.is_empty());
}

#[test]
fn a_solid_shaft_and_one_with_a_narrow_channel_take_a_hole_past_the_axis() {
    let hole = |pd: &PersistentData| simple(clicked(pd, 10.0, [10.0, 0.0, 20.0]), 4.0, 15.0);
    let section = |x: f64| if x > -5.0 { 2.0 } else { 0.0 };
    let shaft = shaft_on(Plane::XY, 10.0, 40.0);
    assert_removes(&shaft, &hole(&shaft), removed(10.0, 0.0, section));
    let oiled = tube(10.0, 0.8, 40.0);
    assert_removes(&oiled, &hole(&oiled), removed(10.0, 0.8, section));
}

/// `pd` with a hole of diameter 4 through all of it from (10, 0, 20) turned by `degrees` about Z.
fn crossed(mut pd: PersistentData, step: u128, degrees: f64) -> PersistentData {
    let (sin, cos) = math::sin_cos(degrees.to_radians());
    let place = clicked(&pd, 10.0, [10.0 * cos, 10.0 * sin, 20.0]);
    let kind = HoleKind::Simple { diameter: 4.0 };
    let hole = hole_at(place, kind, ExtrudeExtent::ThroughAll, HoleTip::Flat);
    add(&mut pd, step, ModelingOperation::Hole(hole));
    pd
}

#[test]
fn a_cross_hole_is_no_hollow() {
    let one = crossed(shaft_on(Plane::XY, 10.0, 40.0), 20, 90.0);
    let two = crossed(one.clone(), 21, 45.0);
    for (pd, name) in [(&one, "one"), (&two, "two")] {
        let place = clicked(pd, 10.0, [10.0, 0.0, 20.0]);
        let built = drilled(pd, &simple(place, 4.0, 15.0));
        assert_built(&built);
        assert!(built.notes.is_empty(), "{name}: {:?}", built.notes);
        assert!(!holds(&built, [-4.9, 0.0, 20.0]), "{name}: 15 deep");
        assert!(holds(&built, [-5.1, 0.0, 20.0]), "{name}: no deeper");
    }
}

#[test]
fn a_cross_hole_that_breaks_out_at_the_end_is_no_hollow() {
    let mut pd = shaft_on(Plane::XY, 10.0, 40.0);
    let first = simple(clicked(&pd, 10.0, [0.0, 10.0, 1.5]), 4.0, 20.0);
    add(&mut pd, 20, ModelingOperation::Hole(first));
    let place = clicked(&pd, 10.0, [10.0, 0.0, 1.5]);
    let built = drilled(&pd, &simple(place, 4.0, 15.0));
    assert_built(&built);
    assert!(built.notes.is_empty(), "{:?}", built.notes);
    assert!(!holds(&built, [-4.9, 0.0, 1.5]), "15 deep");
}

#[test]
fn a_hole_through_the_wall_of_a_shallow_cap_stops_in_it() {
    let mut pd = shaft_on(Plane::XY, 10.0, 9.0);
    let datum = DatumPlane {
        base: SketchPlane::World(Plane::XY),
        offset: 3.0,
        kind: DatumKind::Offset,
    };
    add(&mut pd, LATER_SKETCH, ModelingOperation::Datum(datum));
    let plane = SketchPlane::Datum(Uuid::from_u128(LATER_SKETCH));
    let pocket = circle(plane, (0.0, 0.0), 8.0, 1200);
    add(&mut pd, BORE_SKETCH, ModelingOperation::Sketch(pocket));
    let extent = ExtrudeExtent::Blind { depth: 20.0 };
    let cut = extrude(BORE_SKETCH, extent, ExtrudeMode::Subtract);
    add(&mut pd, BORE, cut);
    let place = clicked(&pd, 10.0, [10.0, 0.0, 6.0]);
    let built = drilled(&pd, &simple(place, 2.0, 19.0));
    assert_built(&built);
    assert_eq!(built.notes.len(), 1, "it says that it stops");
    assert!(holds(&built, [-9.0, 0.0, 6.0]), "the far wall stays");
}

#[test]
fn a_tube_with_a_cross_hole_is_still_hollow() {
    let pd = crossed(tube(10.0, 6.0, 40.0), 20, 90.0);
    let place = clicked(&pd, 10.0, [10.0, 0.0, 20.0]);
    let built = drilled(&pd, &simple(place, 4.0, 18.0));
    assert_built(&built);
    assert_eq!(built.notes.len(), 1, "it says that it stops");
    assert!(!holds(&built, [8.0, 0.0, 20.0]));
    assert!(holds(&built, [-7.0, 0.0, 20.0]), "the far wall stays");
}

/// Drills two holes of 8 and 1 across the axis of `pd` at the height of 5, then a deep one from (10, 0, 5).
fn assert_stops_in_crossed(mut pd: PersistentData, what: &str) {
    for (step, turn, diameter) in [(20, 90.0_f64, 8.0), (21, 50.0, 1.0)] {
        let mut place = clicked(&pd, 10.0, [0.0, 10.0, 5.0]);
        place.angle = turn.to_radians();
        let kind = HoleKind::Simple { diameter };
        let hole = hole_at(place, kind, ExtrudeExtent::ThroughAll, HoleTip::Flat);
        add(&mut pd, step, ModelingOperation::Hole(hole));
    }
    let mut place = clicked(&pd, 10.0, [0.0, 10.0, 5.0]);
    place.angle = 0.0;
    let built = drilled(&pd, &simple(place, 4.0, 18.0));
    assert_built(&built);
    assert_eq!(built.notes.len(), 1, "{what}: it says that it stops");
    assert!(
        holds(&built, [-7.0, 0.0, 5.0]),
        "{what}: the far wall stays"
    );
}

#[test]
fn a_tube_with_cross_holes_wider_than_its_bore_is_still_hollow() {
    assert_stops_in_crossed(tube(10.0, 3.0, 10.0), "short");
    assert_stops_in_crossed(tube(10.0, 3.0, 40.0), "long");
}

#[test]
fn a_tube_cut_open_along_its_side_is_still_hollow() {
    let mut pd = tube(10.0, 6.0, 40.0);
    let plane = SketchPlane::World(Plane::XY);
    let flat = rect_sketch(plane, 1200, (4.0, -20.0), (20.0, 20.0));
    add(&mut pd, LATER_SKETCH, ModelingOperation::Sketch(flat));
    let extent = ExtrudeExtent::ThroughAll;
    let cut = extrude(LATER_SKETCH, extent, ExtrudeMode::Subtract);
    add(&mut pd, LATER, cut);
    for (step, turn) in [(20, 0.0_f64), (21, 45.0)] {
        let mut place = clicked(&pd, 10.0, [0.0, 10.0, 20.0]);
        place.angle = turn.to_radians();
        let kind = HoleKind::Simple { diameter: 3.0 };
        let hole = hole_at(place, kind, ExtrudeExtent::ThroughAll, HoleTip::Flat);
        add(&mut pd, step, ModelingOperation::Hole(hole));
    }
    let place = clicked(&pd, 10.0, [0.0, 10.0, 20.0]);
    let built = drilled(&pd, &simple(place, 4.0, 18.0));
    assert_built(&built);
    assert_eq!(built.notes.len(), 1, "it says that it stops");
    assert!(holds(&built, [0.0, -8.0, 20.0]), "the far wall stays");
}

/// Adds the ring between `inner` and `outer` around the shaft, `height` up from `plane`, in the three steps from `id` on.
fn add_ring(
    pd: &mut PersistentData,
    id: u128,
    (plane, height): (SketchPlane, f64),
    [outer, inner]: [f64; 2],
    mode: ExtrudeMode,
) {
    let mut ring = circle(plane, (0.0, 0.0), outer, id + 10);
    ring.entities.push((
        Uuid::from_u128(id + 12),
        SketchEntity::Circle {
            center: Uuid::from_u128(id + 10),
            radius: inner,
        },
    ));
    let probe = Point2D::new(f64::midpoint(outer, inner), 0.0);
    let region = build_profile(Uuid::from_u128(id), &ring)
        .region_containing(probe)
        .map(|region| RegionRef {
            key: region.key.clone(),
            probe,
            boundary: region.key.boundary.clone(),
            pattern: None,
            accepted: Vec::new(),
            must_keep_half: true,
            whole_sketch: false,
        })
        .expect("the ring is a region");
    add(pd, id, ModelingOperation::Sketch(ring));
    let extent = ExtrudeExtent::Blind { depth: height };
    let mut ring = extrude(id, extent, mode);
    if let ModelingOperation::Extrude(extrude) = &mut ring {
        extrude.regions = RegionSelection::Regions(vec![region]);
    }
    add(pd, id + 1, ring);
}

/// Cuts `height` of the shaft of radius 10 down to radius 8, from `from` up.
fn grooved(mut pd: PersistentData, id: u128, from: f64, height: f64) -> PersistentData {
    let datum = DatumPlane {
        base: SketchPlane::World(Plane::XY),
        offset: from,
        kind: DatumKind::Offset,
    };
    add(&mut pd, id, ModelingOperation::Datum(datum));
    let plane = SketchPlane::Datum(Uuid::from_u128(id));
    let sizes = [12.0, 8.0];
    add_ring(
        &mut pd,
        id + 1,
        (plane, height),
        sizes,
        ExtrudeMode::Subtract,
    );
    pd
}

#[test]
fn a_groove_leaves_the_hole_where_it_is() {
    let plain = shaft_on(Plane::XY, 10.0, 40.0);
    let low = clicked(&plain, 10.0, [10.0, 0.0, 10.0]);
    let high = clicked(&plain, 10.0, [0.0, 10.0, 30.0]);
    let near = grooved(plain.clone(), 1000, 2.0, 2.0);
    let far = grooved(plain.clone(), 1000, 36.0, 2.0);
    let middle = grooved(plain, 1000, 19.0, 2.0);
    let both = grooved(near.clone(), 1100, 36.0, 2.0);
    for (name, pd) in [
        ("near", near),
        ("far", far),
        ("middle", middle),
        ("both", both),
    ] {
        for (placed, expected) in [(&low, [10.0, 0.0, 10.0]), (&high, [0.0, 10.0, 30.0])] {
            let mut pd = pd.clone();
            add(
                &mut pd,
                HOLE,
                ModelingOperation::Hole(simple(placed.clone(), 4.0, 6.0)),
            );
            let built = pd.build();
            assert!(built.warnings.is_empty(), "{name}: {:?}", built.warnings);
            assert_at(start_of(&pd), expected);
        }
        // A click after the groove counts from the same end.
        let after = clicked(&pd, 10.0, [10.0, 0.0, 10.0]);
        assert!(
            (after.distance - 10.0).abs() < 1e-9,
            "{name}: {}",
            after.distance
        );
    }
}

/// A shaft of radius 10 and a bushing around it with a wall of 5, bodies of their own.
fn shaft_in_bushing() -> PersistentData {
    let mut pd = shaft_on(Plane::XY, 10.0, 40.0);
    let ground = SketchPlane::World(Plane::XY);
    add_ring(
        &mut pd,
        1000,
        (ground, 40.0),
        [15.0, 10.0],
        ExtrudeMode::NewBody,
    );
    pd
}

/// The place at `at` on the round face of radius 10 of the shaft or of the bushing around it.
fn clicked_flush(pd: &PersistentData, boss: bool, at: [f64; 3]) -> OnCylinder {
    let built = pd.build();
    let face = built
        .shape
        .faces()
        .find(|f| {
            f.cylinder_radius().is_some_and(|r| (r - 10.0).abs() < 1e-9)
                && f.cylinder_span().is_some_and(|span| span.boss == boss)
        })
        .expect("both have one");
    let face = Shape::from_face(&face);
    let reference = built.names.reference(&face, &built.shape).expect("named");
    built.place_on_cylinder(&reference, at).expect("a cylinder")
}

/// The volumes of the shaft and the bushing, by their size.
fn volumes(built: &BuiltModel) -> [f64; 2] {
    let mut volumes: Vec<f64> = built.shape.solids().iter().map(Shape::volume).collect();
    volumes.sort_by(f64::total_cmp);
    <[f64; 2]>::try_from(volumes).expect("a shaft and a bushing")
}

#[test]
fn a_body_flush_with_the_face_keeps_what_lies_in_front_of_it() {
    let pd = shaft_in_bushing();
    let [shaft, bushing] = volumes(&pd.build());
    let same = |a: f64, b: f64| (a - b).abs() < 1e-3;
    let kinds = [HoleKind::Simple { diameter: 5.0 }, COUNTERBORE, COUNTERSINK];
    for boss in [true, false] {
        let place = clicked_flush(&pd, boss, [10.0, 0.0, 20.0]);
        for kind in &kinds {
            let what = format!("{kind:?} on the shaft: {boss}");
            let extent = ExtrudeExtent::Blind { depth: 4.5 };
            let hole = hole_at(place.clone(), *kind, extent, HoleTip::Flat);
            let built = drilled(&pd, &hole);
            assert_built(&built);
            let [inner, outer] = volumes(&built);
            assert_eq!(same(inner, shaft), !boss, "{what}: the shaft holds {inner}");
            assert_eq!(
                same(outer, bushing),
                boss,
                "{what}: the bushing holds {outer}"
            );
            // All goes on through what lies past the face.
            let through = Hole {
                extent: ExtrudeExtent::ThroughAll,
                ..hole
            };
            let built = drilled(&pd, &through);
            assert_built(&built);
            let [inner, _] = volumes(&built);
            assert_eq!(
                same(inner, shaft),
                !boss,
                "{what}, All: the shaft holds {inner}"
            );
            for x in [10.01, 10.5, 14.0] {
                assert_eq!(holds(&built, [x, 0.0, 20.0]), boss, "{what}, All: at {x}");
                assert_eq!(
                    holds(&built, [-x, 0.0, 20.0]),
                    !boss,
                    "{what}, All: at -{x}"
                );
            }
        }
    }
}

#[test]
fn a_hole_through_the_shaft_and_its_bushing_names_its_walls_in_both() {
    let pd = shaft_in_bushing();
    let place = clicked_flush(&pd, true, [10.0, 0.0, 20.0]);
    let through = Hole {
        extent: ExtrudeExtent::ThroughAll,
        ..simple(place, 4.0, 1.0)
    };
    let built = drilled(&pd, &through);
    assert_built(&built);
    for solid in built.shape.solids() {
        let walls = solid
            .faces()
            .filter(|f| f.cylinder_radius().is_some_and(|r| (r - 2.0).abs() < 1e-9))
            .map(|f| Shape::from_face(&f))
            .collect::<Vec<_>>();
        assert!(!walls.is_empty(), "both are drilled");
        for wall in walls {
            // One wall in two solids is named as pieces of it.
            let name = built.names.name_of(&wall).expect("the wall has a name");
            let bore = NameTag::HoleWall {
                center: 0,
                section: hole_section::BORE,
            };
            assert_eq!(name.step, Uuid::from_u128(HOLE));
            assert!(
                name.tag == bore || name.parents.iter().any(|parent| parent.tag == bore),
                "{name:?}"
            );
        }
    }
}

#[test]
fn a_hole_wider_than_the_shaft_leaves_the_front_of_the_bushing() {
    let pd = shaft_in_bushing();
    let mut place = clicked_flush(&pd, true, [10.0, 0.0, 20.0]);
    // Nearly straight at the plane where the kernel lays the seams of round faces.
    for degrees in [0.0_f64, 0.01, 30.0] {
        place.angle = degrees.to_radians();
        let built = drilled(&pd, &simple(place.clone(), 24.0, 15.0));
        assert_built(&built);
        for (at, stays) in [
            ([10.5, 0.0], true),
            ([1.0, 11.0], true),
            ([1.0, -11.0], true),
            ([-1.0, 11.0], false),
            ([-1.0, -11.0], false),
            ([0.0, 0.0], false),
        ] {
            let (sin, cos) = math::sin_cos(place.angle);
            let point = [at[0] * cos - at[1] * sin, at[0] * sin + at[1] * cos, 20.0];
            assert_eq!(holds(&built, point), stays, "{at:?} at {degrees} degrees");
        }
    }
}

#[test]
fn a_flipped_hole_leaves_the_body_its_face_bounds() {
    let pd = shaft_in_bushing();
    for (boss, kept, gone) in [(true, 9.9, 10.1), (false, 10.1, 9.9)] {
        let mut hole = simple(clicked_flush(&pd, boss, [10.0, 0.0, 20.0]), 4.0, 3.0);
        hole.drill = hole.drill.map(|drill| Drill {
            flipped: true,
            ..drill
        });
        let built = drilled(&pd, &hole);
        assert_built(&built);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        assert!(holds(&built, [kept, 0.0, 20.0]), "on the shaft: {boss}");
        assert!(!holds(&built, [gone, 0.0, 20.0]), "on the shaft: {boss}");
    }
}

#[test]
fn a_flipped_hole_in_an_empty_bore_says_that_it_removes_nothing() {
    let tube = tube(20.0, 10.0, 40.0);
    let place = clicked(&tube, 10.0, [10.0, 0.0, 20.0]);
    let kinds = [
        HoleKind::Simple { diameter: 12.0 },
        HoleKind::Counterbore {
            diameter: 6.0,
            bore_diameter: 12.0,
            bore_depth: 3.0,
        },
    ];
    for kind in kinds {
        for depth in [0.5, 1.9, 10.0] {
            for tip in [HoleTip::Flat, HoleTip::Angle { angle: 2.0 }] {
                if matches!(kind, HoleKind::Counterbore { .. }) && depth < 6.0 {
                    continue;
                }
                let extent = ExtrudeExtent::Blind { depth };
                let mut hole = hole_at(place.clone(), kind, extent, tip);
                hole.drill = hole.drill.map(|drill| Drill {
                    flipped: true,
                    ..drill
                });
                let built = drilled(&tube, &hole);
                assert_built(&built);
                let said: Vec<_> = built.warnings.iter().map(|w| w.message.as_str()).collect();
                assert_eq!(
                    said,
                    ["This hole removes nothing. Press Flip to drill the other way."],
                    "{kind:?} {depth} deep"
                );
            }
        }
    }
}

#[test]
fn a_hole_through_a_long_lever_cuts_both_walls_of_its_collar() {
    let mut pd = tube(10.0, 8.0, 20.0);
    let lever = rect_sketch(
        SketchPlane::World(Plane::XY),
        600,
        (9.0, -3.0),
        (400.0, 3.0),
    );
    add(&mut pd, 601, ModelingOperation::Sketch(lever));
    let extent = ExtrudeExtent::Blind { depth: 6.0 };
    add(&mut pd, 602, extrude(601, extent, ExtrudeMode::Add));
    let place = clicked(&pd, 10.0, [-10.0, 0.0, 13.0]);
    let kind = HoleKind::Simple { diameter: 4.0 };
    let hole = hole_at(place, kind, ExtrudeExtent::ThroughAll, HoleTip::Flat);
    let near = removed(10.0, 8.0, |_| 2.0);
    let built = assert_removes(&pd, &hole, near);
    assert!(!holds(&built, [-9.0, 0.0, 13.0]) && !holds(&built, [9.0, 0.0, 13.0]));
}

#[test]
fn a_slanted_end_counts_from_its_outermost_place() {
    let mut pd = PersistentData::default();
    let sketch = circle(SketchPlane::World(Plane::XY), (0.0, 0.0), 10.0, CENTER);
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    let extent = ExtrudeExtent::Symmetric { depth: 40.0 };
    add(&mut pd, SHAFT, extrude(SKETCH, extent, ExtrudeMode::Add));
    let datum = DatumPlane {
        base: SketchPlane::World(Plane::XY),
        offset: 0.0,
        kind: DatumKind::Angle {
            axis: Some(Axis::world(WorldAxis::Y)),
            angle: 20.0_f64.to_radians(),
        },
    };
    add(&mut pd, LATER_SKETCH, ModelingOperation::Datum(datum));
    let plane = SketchPlane::Datum(Uuid::from_u128(LATER_SKETCH));
    let square = rect_sketch(plane, 700, (-60.0, -60.0), (60.0, 60.0));
    add(&mut pd, BORE_SKETCH, ModelingOperation::Sketch(square));
    let extent = ExtrudeExtent::Blind { depth: -60.0 };
    let cut = extrude(BORE_SKETCH, extent, ExtrudeMode::Subtract);
    add(&mut pd, BORE, cut);
    let (sin, cos) = math::sin_cos(20.0_f64.to_radians());
    let lowest = -10.0 * sin / cos;
    let place = clicked(&pd, 10.0, [0.0, 10.0, 6.0]);
    assert!(
        (place.distance - (6.0 - lowest)).abs() < 1e-6,
        "{}",
        place.distance
    );
    let hole = ModelingOperation::Hole(simple(place, 4.0, 6.0));
    add(&mut pd, HOLE, hole);
    assert_at(start_of(&pd), [0.0, 10.0, 6.0]);
}

/// `pd` with a flat cut into it at x = -5, and that flat.
fn flattened(mut pd: PersistentData) -> (PersistentData, TopoRef) {
    let flat = rect_sketch(
        SketchPlane::World(Plane::XY),
        300,
        (-12.0, -12.0),
        (-5.0, 12.0),
    );
    add(&mut pd, BORE_SKETCH, ModelingOperation::Sketch(flat));
    let cut = extrude(
        BORE_SKETCH,
        ExtrudeExtent::ThroughAll,
        ExtrudeMode::Subtract,
    );
    add(&mut pd, BORE, cut);
    let built = pd.build();
    let end = built
        .shape
        .faces()
        .find(|f| {
            f.centroid()
                .is_some_and(|c| (c.x() + 5.0).abs() < 1e-6 && f.surface().as_plane().is_some())
        })
        .and_then(|f| built.names.reference(&Shape::from_face(&f), &built.shape))
        .expect("the flat is there");
    (pd, end)
}

#[test]
fn a_hole_reaches_a_flat_face_past_a_cross_hole() {
    let (pd, end) = flattened(crossed(shaft_on(Plane::XY, 10.0, 40.0), 20, 90.0));
    let hole = Hole {
        extent: ExtrudeExtent::UpToFace(Box::new(end)),
        ..simple(clicked(&pd, 10.0, [10.0, 0.0, 20.0]), 4.0, 1.0)
    };
    let built = drilled(&pd, &hole);
    assert_built(&built);
    assert!(built.notes.is_empty(), "{:?}", built.notes);
    assert!(!holds(&built, [-4.9, 0.0, 20.0]), "it goes on to the flat");
}

#[test]
fn a_hole_reaches_a_flat_face() {
    let (pd, end) = flattened(shaft_on(Plane::XY, 10.0, 40.0));
    let hole = Hole {
        extent: ExtrudeExtent::UpToFace(Box::new(end)),
        ..simple(clicked(&pd, 10.0, [10.0, 0.0, 20.0]), 4.0, 1.0)
    };
    let section = |x: f64| if x > -5.0 { 2.0 } else { 0.0 };
    assert_removes(&pd, &hole, removed(10.0, 0.0, section));
}

/// Where the hole starts, from the seat the model gives its place.
fn start_of(pd: &PersistentData) -> [f64; 3] {
    let step = pd
        .steps()
        .iter()
        .find(|s| s.id == Uuid::from_u128(HOLE))
        .expect("the hole is a step");
    let ModelingOperation::Hole(hole) = &step.operation else {
        panic!("the step is a hole");
    };
    let built = pd.build();
    assert_built(&built);
    built
        .cylinder_seat(hole.on_cylinder().expect("it sits on a cylinder"))
        .expect("its face is there")
        .point()
        .into()
}

fn assert_at(at: [f64; 3], expected: [f64; 3]) {
    assert!(
        (0..3).all(|i| (at[i] - expected[i]).abs() < 1e-6),
        "at {at:?}, not {expected:?}"
    );
}

fn edit(pd: &mut PersistentData, step: u128, change: ModelingChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(step),
        change,
    });
}

/// A shaft of radius 10 with a cross bore of 6 along X at the height of 20.
fn cross_bored() -> PersistentData {
    let mut pd = shaft_on(Plane::XY, 10.0, 40.0);
    let place = clicked(&pd, 10.0, [10.0, 0.0, 20.0]);
    let kind = HoleKind::Simple { diameter: 6.0 };
    let bore = hole_at(place, kind, ExtrudeExtent::ThroughAll, HoleTip::Flat);
    add(&mut pd, BORE, ModelingOperation::Hole(bore));
    pd
}

#[test]
fn a_hole_in_a_cross_bore_keeps_to_its_mouth_when_that_gets_a_recess() {
    for x in [6.0, -6.0] {
        let mut pd = cross_bored();
        let place = clicked(&pd, 3.0, [x, 0.0, 23.0]);
        assert!(place.rim.is_none(), "the shaft lies at both ends");
        let hole = simple(place, 1.0, 2.0);
        add(&mut pd, HOLE, ModelingOperation::Hole(hole));
        assert_at(start_of(&pd), [x, 0.0, 23.0]);
        let kind = HoleKind::Counterbore {
            diameter: 6.0,
            bore_diameter: 8.0,
            bore_depth: 3.0,
        };
        let change = ModelingChange::Hole(HoleChange::SetKind(kind));
        edit(&mut pd, BORE, change);
        // The recess at +X ends the bore 3 below the lowest place of the shaft under it.
        let shorter = if x > 0.0 {
            10.0 - 84.0_f64.sqrt() + 3.0
        } else {
            0.0
        };
        assert_at(start_of(&pd), [x - shorter, 0.0, 23.0]);
    }
}

#[test]
fn a_hole_in_a_cross_bore_keeps_to_its_mouth_when_that_is_chamfered() {
    let plain = cross_bored();
    let built = plain.build();
    let mouth = built
        .shape
        .edges()
        .filter(|edge| !edge.is_line())
        .find(|edge| {
            edge.centroid_and_length()
                .is_some_and(|(at, _)| at[0] > 5.0 && (at[2] - 20.0).abs() < 1.0)
        })
        .expect("the bore has a mouth at +X");
    let chamfer = Chamfer {
        distance: 0.5,
        target: ChamferTarget::Edges(vec![built
            .names
            .reference(&Shape::from_edge(&mouth), &built.shape)
            .expect("every edge is named")]),
        uneven: None,
    };
    let mut chamfered = plain.clone();
    add(&mut chamfered, LATER, ModelingOperation::Chamfer(chamfer));
    for x in [6.0, -6.0] {
        let place = clicked(&plain, 3.0, [x, 0.0, 23.0]);
        let mut pd = chamfered.clone();
        add(
            &mut pd,
            HOLE,
            ModelingOperation::Hole(simple(place, 1.0, 2.0)),
        );
        let at = start_of(&pd);
        assert!(
            (at[0] - x).abs() < 1.0 && (at[2] - 23.0).abs() < 1e-6,
            "from {x} to {at:?}"
        );
    }
}

/// A cone from radius 12 at the ground to 6 at the height of 40, with a bore of 4 through it that
/// climbs by 30 degrees, so both of its different mouths lie on one face.
fn slanted_bore_in_a_cone() -> PersistentData {
    let mut pd = PersistentData::default();
    let corners = [(0.0, 0.0), (12.0, 0.0), (6.0, 40.0), (0.0, 40.0)];
    let mut half = rect_sketch(SketchPlane::World(Plane::XZ), 300, (0.0, 0.0), (12.0, 40.0));
    for ((_, point), (x, y)) in half.points.iter_mut().zip(corners) {
        point.pos = Point2D::new(x, y);
    }
    add(&mut pd, SKETCH, ModelingOperation::Sketch(half));
    let turn = Revolve {
        sketch_id: Uuid::from_u128(SKETCH),
        axis: Some(Axis::world(WorldAxis::Z)),
        angle: std::f64::consts::TAU,
        mode: ExtrudeMode::Add,
        owns_faces: false,
        regions: RegionSelection::All,
        extent: RevolveExtent::OneSide,
    };
    add(&mut pd, SHAFT, ModelingOperation::Revolve(turn));
    let across = DatumPlane {
        base: SketchPlane::World(Plane::YZ),
        offset: 0.0,
        kind: DatumKind::Angle {
            axis: Some(Axis::world(WorldAxis::Y)),
            angle: -30.0_f64.to_radians(),
        },
    };
    add(&mut pd, LATER_SKETCH, ModelingOperation::Datum(across));
    let plane = SketchPlane::Datum(Uuid::from_u128(LATER_SKETCH));
    let built = pd.build();
    let (_, frame) = built.datum_frames.first().expect("the plane is there");
    let middle = frame.project(Point3::new(0.0, 0.0, 20.0));
    let bore = circle(plane, (middle.x, middle.y), 2.0, 1200);
    add(&mut pd, BORE_SKETCH, ModelingOperation::Sketch(bore));
    let extent = ExtrudeExtent::Symmetric { depth: 60.0 };
    add(
        &mut pd,
        BORE,
        extrude(BORE_SKETCH, extent, ExtrudeMode::Subtract),
    );
    pd
}

#[test]
fn a_click_near_either_mouth_of_a_bore_in_one_face_stays_there() {
    let pd = slanted_bore_in_a_cone();
    let built = pd.build();
    assert_built(&built);
    let face = cylinder_of(&built, 2.0);
    let first = built.place_on_cylinder(&face, [0.0; 3]).expect("a bore");
    let seat = built.cylinder_seat(&first).expect("it is there");
    for share in [0.2, 0.45, 0.55, 0.8] {
        // On the wall of the bore, `share` of the way along it.
        let far = if seat.into.dot(&seat.axis) > 0.0 {
            share
        } else {
            1.0 - share
        };
        let at = seat.end + seat.into * (seat.length * far) + seat.out * 2.0;
        let place = built
            .place_on_cylinder(&face, at.into())
            .expect("the click takes a hole");
        assert!(place.rim.is_none(), "the cone lies at both ends");
        let mut pd = pd.clone();
        add(
            &mut pd,
            HOLE,
            ModelingOperation::Hole(simple(place, 1.0, 1.0)),
        );
        assert_at(start_of(&pd), at.into());
    }
}

#[test]
fn the_numbers_keep_their_ends_and_zero_when_the_shaft_changes() {
    let mut pd = shaft_on(Plane::XY, 10.0, 40.0);
    let hole = simple(clicked(&pd, 10.0, [0.0, 10.0, 33.0]), 4.0, 6.0);
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    assert_at(start_of(&pd), [0.0, 10.0, 33.0]);
    // Another length keeps the distance from the picked end.
    let ModelingOperation::Extrude(before) = extrude(
        SKETCH,
        ExtrudeExtent::Blind { depth: 40.0 },
        ExtrudeMode::Add,
    ) else {
        unreachable!();
    };
    let sized = |depth: f64| Extrude {
        extent: ExtrudeExtent::Blind { depth },
        ..before.clone()
    };
    for change in before.changes_to(&sized(60.0)) {
        edit(&mut pd, SHAFT, ModelingChange::Extrude(change));
    }
    assert_at(start_of(&pd), [0.0, 10.0, 53.0]);
    // Turned round, the shaft lies below the ground, and so does the end that was picked.
    for change in sized(60.0).changes_to(&sized(-60.0)) {
        edit(&mut pd, SHAFT, ModelingChange::Extrude(change));
    }
    assert_at(start_of(&pd), [0.0, -10.0, -53.0]);
    // A larger circle elsewhere takes the hole along.
    edit(
        &mut pd,
        SKETCH,
        ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(CENTER),
            pos: Point2D::new(5.0, 3.0),
        }),
    );
    edit(
        &mut pd,
        SKETCH,
        ModelingChange::Sketch(SketchChange::SetCircleRadius {
            id: Uuid::from_u128(CIRCLE),
            radius: 12.0,
        }),
    );
    assert_at(start_of(&pd), [5.0, -9.0, -53.0]);
}

#[test]
fn a_round_shaft_sketched_as_two_arcs_reads_the_same_zero() {
    // The seam of the kernel lies elsewhere on each half.
    let mut pd = PersistentData::default();
    let ids = [1, 2, 3].map(|i| Uuid::from_u128(200 + i));
    let sketch = Sketch {
        points: ids
            .into_iter()
            .zip([(0.0, 0.0), (0.0, 10.0), (0.0, -10.0)])
            .map(|(id, (x, y))| {
                (
                    id,
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: [(1, 2), (2, 1)]
            .into_iter()
            .enumerate()
            .map(|(n, (start, end))| {
                (
                    Uuid::from_u128(210 + n as u128),
                    SketchEntity::Arc {
                        center: ids[0],
                        start: ids[start],
                        end: ids[end],
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    };
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    let extent = ExtrudeExtent::Blind { depth: 40.0 };
    add(&mut pd, SHAFT, extrude(SKETCH, extent, ExtrudeMode::Add));
    let built = pd.build();
    let halves: Vec<_> = built
        .shape
        .faces()
        .filter(|f| f.cylinder_radius().is_some())
        .collect();
    for face in halves {
        let reference = built
            .names
            .reference(&Shape::from_face(&face), &built.shape)
            .expect("named");
        let placed = built
            .place_on_cylinder(&reference, [6.0, 8.0, 10.0])
            .expect("a cylinder");
        assert!((placed.angle - math::atan2(8.0, 6.0)).abs() < 1e-9);
        assert_eq!(placed.zero, [1.0, 0.0, 0.0]);
    }
}

#[test]
fn a_fillet_on_the_end_counts_the_distance_from_where_the_cylinder_ends() {
    let mut pd = shaft_on(Plane::XY, 10.0, 40.0);
    let fillet = Fillet {
        radius: 2.0,
        target: FilletTarget::Edges(vec![top_rim(&pd)]),
        more_sets: vec![],
        end: None,
    };
    add(&mut pd, BORE, ModelingOperation::Fillet(fillet));
    let hole = simple(clicked(&pd, 10.0, [10.0, 0.0, 33.0]), 4.0, 6.0);
    assert!((hole.on_cylinder().expect("placed").distance - 5.0).abs() < 1e-6);
}

#[test]
fn a_wall_too_narrow_for_the_hole_and_material_over_it_fail() {
    let tube = tube(20.0, 4.0, 40.0);
    let inside = clicked(&tube, 4.0, [4.0, 0.0, 20.0]);
    let bored = hole_at(
        inside,
        COUNTERBORE,
        ExtrudeExtent::Blind { depth: 8.0 },
        HoleTip::Flat,
    );
    let built = drilled(&tube, &bored);
    assert_eq!(
        error_of(&built),
        Some(&WalkError::Hole(HoleError::WiderThanInside))
    );
    // A collar fused around the lower half of a shaft covers what lies there.
    let mut stepped = shaft_on(Plane::XY, 10.0, 40.0);
    let collar = circle(SketchPlane::World(Plane::XY), (0.0, 0.0), 20.0, 400);
    add(&mut stepped, BORE_SKETCH, ModelingOperation::Sketch(collar));
    let extent = ExtrudeExtent::Blind { depth: 10.0 };
    add(
        &mut stepped,
        BORE,
        extrude(BORE_SKETCH, extent, ExtrudeMode::Add),
    );
    let mut placed = clicked(&stepped, 10.0, [10.0, 0.0, 35.0]);
    assert!((placed.distance - 5.0).abs() < 1e-9);
    placed.distance = 34.0;
    let built = drilled(&stepped, &simple(placed, 4.0, 6.0));
    assert_eq!(error_of(&built), Some(&WalkError::Hole(HoleError::Buried)));
}

#[test]
fn a_hole_whose_face_is_gone_asks_for_it_again() {
    let shaft = shaft_on(Plane::XY, 10.0, 40.0);
    let placed = clicked(&shaft, 10.0, [10.0, 0.0, 12.0]);
    let mut other = PersistentData::default();
    let square = rect_sketch(SketchPlane::World(Plane::XY), 500, (0.0, 0.0), (9.0, 9.0));
    add(&mut other, LATER_SKETCH, ModelingOperation::Sketch(square));
    let extent = ExtrudeExtent::Blind { depth: 5.0 };
    add(
        &mut other,
        LATER,
        extrude(LATER_SKETCH, extent, ExtrudeMode::Add),
    );
    let built = drilled(&other, &simple(placed, 4.0, 6.0));
    assert!(
        matches!(
            error_of(&built),
            Some(WalkError::Hole(HoleError::MissingCylinder))
        ),
        "{:?}",
        built.errors
    );
}

#[test]
fn the_walls_floor_and_shoulder_keep_their_names() {
    let shaft = shaft_on(Plane::XY, 10.0, 40.0);
    let tube = tube(20.0, 10.0, 40.0);
    for (pd, radius) in [(&shaft, 10.0), (&tube, 10.0)] {
        let place = clicked(pd, radius, [10.0, 0.0, 20.0]);
        let hole = hole_at(
            place,
            COUNTERBORE,
            ExtrudeExtent::Blind { depth: 8.0 },
            HoleTip::Flat,
        );
        let built = drilled(pd, &hole);
        assert_built(&built);
        let tags: Vec<&NameTag> = built
            .shape
            .faces()
            .filter_map(|f| built.names.name_of(&Shape::from_face(&f)))
            .filter(|n| n.step == Uuid::from_u128(HOLE))
            .map(|n| &n.tag)
            .collect();
        let of = |section| {
            [
                NameTag::HoleWall { center: 0, section },
                NameTag::HoleFloor { center: 0, section },
            ]
        };
        let expected: Vec<NameTag> = [hole_section::BORE, hole_section::COUNTER]
            .into_iter()
            .flat_map(of)
            .collect();
        assert_eq!(tags.len(), 4, "{tags:?}");
        assert!(expected.iter().all(|tag| tags.contains(&tag)), "{tags:?}");
    }
}

#[test]
fn a_circular_pattern_repeats_the_hole_around_the_shaft() {
    let mut pd = tube(10.0, 6.0, 40.0);
    let before = pd.build().shape.volume();
    let hole = simple(clicked(&pd, 10.0, [10.0, 0.0, 20.0]), 4.0, 6.0);
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let one = before - pd.build().shape.volume();
    add(
        &mut pd,
        LATER,
        ModelingOperation::Pattern(Pattern::Circular {
            source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
            axis: Axis::world(WorldAxis::Z),
            count: 3,
            angle: std::f64::consts::TAU,
        }),
    );
    let built = pd.build();
    assert_built(&built);
    let taken = before - built.shape.volume();
    assert!(
        (taken - 3.0 * one).abs() < before * MEASURED,
        "{taken} for {one}"
    );
}

#[test]
fn a_pattern_of_a_pattern_of_wide_holes_leaves_a_sound_body() {
    let mut pd = tube(10.0, 6.0, 60.0);
    let mut placed = clicked(&pd, 10.0, [10.0, 0.0, 13.0]);
    placed.angle = 0.3;
    let hole = hole_at(
        placed,
        HoleKind::Counterbore {
            diameter: 16.0,
            bore_diameter: 24.0,
            bore_depth: 0.4,
        },
        ExtrudeExtent::ThroughAll,
        HoleTip::Flat,
    );
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let around = Pattern::Circular {
        source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
        axis: Axis::world(WorldAxis::Z),
        count: 4,
        angle: std::f64::consts::PI,
    };
    add(&mut pd, LATER, ModelingOperation::Pattern(around));
    let along = Pattern::Linear {
        source: PatternSource::Features(vec![Uuid::from_u128(LATER)]),
        direction: Axis::world(WorldAxis::Z),
        count: 3,
        spacing: 16.0,
        second: None,
    };
    add(&mut pd, LATER + 1, ModelingOperation::Pattern(along));
    assert_built(&pd.build());
}

#[test]
fn the_handles_run_from_the_end_and_around_the_axis() {
    let pd = shaft_on(Plane::XY, 10.0, 40.0);
    let hole = simple(clicked(&pd, 10.0, [0.0, 10.0, 33.0]), 4.0, 6.0);
    let session = SessionData {
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(HOLE),
                name: String::new(),
                operation: ModelingOperation::Hole(hole),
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
    let built = pd.build_session(&session);
    let preview = built.preview.expect("the draft previews");
    let handle = |number| {
        preview
            .number_handles
            .iter()
            .find(|(n, _)| *n == number)
            .map(|(_, h)| h.clone())
            .expect("the number has a handle")
    };
    let HandleAnchor::Arrow { origin, direction } = handle(Number::FromEnd) else {
        panic!("a distance has an arrow");
    };
    assert_at(origin, [0.0, 10.0, 40.0]);
    assert_at(direction, [0.0, 0.0, -1.0]);
    let HandleAnchor::Arc {
        origin, axis, from, ..
    } = handle(Number::Around)
    else {
        panic!("an angle has an arc");
    };
    assert_at(origin, [0.0, 0.0, 33.0]);
    assert_at(axis, [0.0, 0.0, 1.0]);
    assert_at(from, [10.0, 0.0, 33.0]);
}

#[test]
fn another_end_or_cylinder_drops_the_expressions_of_both_numbers() {
    let mut pd = shaft_on(Plane::XY, 10.0, 40.0);
    let low = clicked(&pd, 10.0, [10.0, 0.0, 12.0]);
    add(
        &mut pd,
        HOLE,
        ModelingOperation::Hole(simple(low.clone(), 4.0, 6.0)),
    );
    pd.apply(ModelingTransaction::SetParameter(Parameter::new("a", "9")));
    let typed = |pd: &mut PersistentData| {
        pd.apply(ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(HOLE),
            input: Input::Number(Number::FromEnd),
            expression: Some(Expression::new("a", Units::default())),
            settled: None,
        });
    };
    let place = |pd: &mut PersistentData, on: OnCylinder| {
        let change = HoleChange::SetCylinder(Some(Box::new(on)));
        edit(pd, HOLE, ModelingChange::Hole(change));
    };
    let count = |pd: &PersistentData| {
        pd.steps()
            .iter()
            .find(|s| s.id == Uuid::from_u128(HOLE))
            .map(|s| s.expressions.len())
    };
    typed(&mut pd);
    assert_eq!(count(&pd), Some(1));
    let moved = OnCylinder {
        angle: 1.0,
        ..low.clone()
    };
    place(&mut pd, moved);
    assert_eq!(count(&pd), Some(1));
    place(
        &mut pd,
        OnCylinder {
            end: AxisEnd::End,
            ..low
        },
    );
    assert_eq!(count(&pd), Some(0));
}

#[test]
fn a_tilt_past_the_limit_of_x_does_not_jump_the_zero() {
    // The rule for a new pick changes 26 degrees off the X axis.
    let tilted = |degrees: f64| {
        let mut pd = PersistentData::default();
        let datum = DatumPlane {
            base: SketchPlane::World(Plane::YZ),
            offset: 0.0,
            kind: DatumKind::Angle {
                axis: Some(Axis::world(WorldAxis::Z)),
                angle: degrees.to_radians(),
            },
        };
        add(&mut pd, LATER_SKETCH, ModelingOperation::Datum(datum));
        let plane = SketchPlane::Datum(Uuid::from_u128(LATER_SKETCH));
        let sketch = circle(plane, (0.0, 0.0), 10.0, CENTER);
        add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
        let extent = ExtrudeExtent::Blind { depth: 40.0 };
        add(&mut pd, SHAFT, extrude(SKETCH, extent, ExtrudeMode::Add));
        pd
    };
    let (before, after) = (tilted(25.0), tilted(27.0));
    let on = |degrees: f64| {
        let (sin, cos) = math::sin_cos(degrees.to_radians());
        [20.0 * cos - 10.0 * sin, 20.0 * sin + 10.0 * cos, 0.0]
    };
    let mut kept = clicked(&before, 10.0, on(25.0));
    assert!(kept.angle.abs() < 1e-9, "Y gives the zero");
    kept.distance = 20.0;
    let mut pd = after.clone();
    let hole = ModelingOperation::Hole(simple(kept.clone(), 4.0, 6.0));
    add(&mut pd, HOLE, hole);
    assert_at(start_of(&pd), on(27.0));
    let fresh = clicked(&after, 10.0, on(27.0));
    assert!(
        (fresh.angle - kept.angle).abs() > 1.0,
        "a new pick counts from X"
    );
}

#[test]
fn a_pocket_on_a_cylinder_fails() {
    let shaft = shaft_on(Plane::XY, 10.0, 40.0);
    let placed = clicked(&shaft, 10.0, [10.0, 0.0, 20.0]);
    let hexagon = HoleKind::Hexagon {
        width: 5.0,
        turn: 0.0,
    };
    let d_shaft = HoleKind::DShaft {
        diameter: 5.0,
        flat: 4.0,
        turn: 0.0,
    };
    for kind in [hexagon, d_shaft] {
        let extent = ExtrudeExtent::Blind { depth: 6.0 };
        let built = drilled(
            &shaft,
            &hole_at(placed.clone(), kind, extent, HoleTip::Flat),
        );
        assert_eq!(
            error_of(&built),
            Some(&WalkError::Hole(HoleError::PocketOnRound))
        );
    }
}

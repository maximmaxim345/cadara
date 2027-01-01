//! Copies of cuts where the wall lies further out than at the original, or is freeform.
// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::inputs::NoProject;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Drill, Hole, HoleKind, HoleTip};
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::pattern::{
    Axis, Pattern, PatternSource, SecondDirection, WorldAxis,
};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_spline::SplinePoint;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData, WalkCache};
use modeling_module::placement::Placement;
use modeling_module::topo::name::{NameTag, TopoName};
use occara::geom::Point;
use occara::shape::Shape;
use std::time::{Duration, Instant};
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

const OUTLINE: u128 = 1;
const BODY: u128 = 2;
const CIRCLES: u128 = 3;
const CUT: u128 = 4;
const FILLET: u128 = 5;
const PATTERN: u128 = 6;

fn points(base: u128, at: &[(f64, f64)]) -> std::collections::HashMap<Uuid, SketchPoint> {
    (0..)
        .zip(at)
        .map(|(i, &(x, y))| {
            let pos = Point2D::new(x, y);
            (id(base + i), SketchPoint { pos, fixed: false })
        })
        .collect()
}

fn circles(plane: Plane, radius: f64, centers: &[(f64, f64)]) -> Sketch {
    Sketch {
        plane: SketchPlane::World(plane),
        points: points(300, centers).into_iter().collect(),
        entities: (0..)
            .zip(centers)
            .map(|(i, _)| {
                (
                    id(350 + i),
                    SketchEntity::Circle {
                        center: id(300 + i),
                        radius,
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    }
}

fn extrude(sketch: u128, extent: ExtrudeExtent, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch),
        extent,
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        ..Extrude::default()
    })
}

/// A closed spline through the points `at`.
fn closed_spline(plane: Plane, at: [(f64, f64); 5]) -> ModelingOperation {
    ModelingOperation::Sketch(Sketch {
        plane: SketchPlane::World(plane),
        points: points(100, &at).into_iter().collect(),
        entities: [(
            id(150),
            SketchEntity::Spline {
                through: (0..5).map(|i| SplinePoint::new(id(100 + i))).collect(),
                closed: true,
            },
        )]
        .into_iter()
        .collect(),
        ..Sketch::default()
    })
}

/// A plate 10 high whose outline is one closed spline.
fn curved_plate() -> PersistentData {
    let at = [
        (-25.0, 0.0),
        (-8.0, 14.0),
        (12.0, 11.0),
        (25.0, -2.0),
        (5.0, -14.0),
    ];
    let mut pd = PersistentData::default();
    add(&mut pd, OUTLINE, closed_spline(Plane::XY, at));
    add(
        &mut pd,
        BODY,
        extrude(
            OUTLINE,
            ExtrudeExtent::Blind { depth: 10.0 },
            ExtrudeMode::Add,
        ),
    );
    pd
}

fn row(sources: &[u128], count: u32, spacing: f64) -> ModelingOperation {
    ModelingOperation::Pattern(Pattern::Linear {
        source: PatternSource::Features(sources.iter().map(|s| id(*s)).collect()),
        direction: Axis::world(WorldAxis::X),
        count,
        spacing,
        second: None,
    })
}

fn volume(built: &BuiltModel) -> f64 {
    built
        .shape
        .measures()
        .expect("the body has a volume")
        .volume
}

fn hole_at(x: f64) -> ModelingOperation {
    ModelingOperation::Hole(Hole {
        plane: SketchPlane::World(Plane::XZ),
        centers: vec![Point2D::new(x, 5.0)],
        kind: HoleKind::Simple { diameter: 5.0 },
        extent: ExtrudeExtent::ThroughAll,
        drill: None,
        ..Hole::default()
    })
}

/// The curved plate with holes of 5 mm drawn at each of `xs`.
fn drawn(xs: &[f64]) -> BuiltModel {
    let mut pd = curved_plate();
    let centers: Vec<(f64, f64)> = xs.iter().map(|x| (*x, 5.0)).collect();
    add(
        &mut pd,
        CIRCLES,
        ModelingOperation::Sketch(circles(Plane::XZ, 2.5, &centers)),
    );
    add(
        &mut pd,
        CUT,
        extrude(CIRCLES, ExtrudeExtent::ThroughAll, ExtrudeMode::Subtract),
    );
    pd.build()
}

#[track_caller]
fn assert_like_drawn(built: &BuiltModel, xs: &[f64]) {
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_built(built, xs);
}

#[track_caller]
fn assert_built(built: &BuiltModel, xs: &[f64]) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid());
    let [solid] = &built.shape.solids()[..] else {
        panic!("one solid");
    };
    assert_eq!(solid.children().len(), 1, "no hollow inside");
    let (made, wanted) = (volume(built), volume(&drawn(xs)));
    assert!((made - wanted).abs() < 1e-3, "{made} vs {wanted}");
}

#[test]
fn copies_of_a_cut_go_through_a_wall_that_bulges_out() {
    for extent in [
        ExtrudeExtent::Symmetric { depth: 80.0 },
        ExtrudeExtent::ThroughAll,
    ] {
        let mut pd = curved_plate();
        let circle = circles(Plane::XZ, 2.5, &[(-10.0, 5.0)]);
        add(&mut pd, CIRCLES, ModelingOperation::Sketch(circle));
        add(
            &mut pd,
            CUT,
            extrude(CIRCLES, extent, ExtrudeMode::Subtract),
        );
        add(&mut pd, PATTERN, row(&[CUT], 3, 8.0));
        assert_like_drawn(&pd.build(), &[-10.0, -2.0, 6.0]);
    }
}

/// The place in names of each wall of a hole the pattern copied.
fn copied_walls(built: &BuiltModel) -> Vec<u32> {
    built
        .shape
        .faces()
        .filter_map(|face| {
            let name = built.names.name_of(&Shape::from_face(&face))?;
            let NameTag::PatternInstance { index } = name.tag else {
                return None;
            };
            let wall = matches!(name.parents[0].tag, NameTag::HoleWall { .. });
            (wall && name.step == id(PATTERN)).then_some(index)
        })
        .collect()
}

#[test]
fn copies_of_a_hole_go_through_and_name_their_walls() {
    let mut pd = curved_plate();
    add(&mut pd, CUT, hole_at(-10.0));
    // The walk that adds the pattern goes on from the one before it.
    let cache = WalkCache::default();
    let _ = pd.build_cached(&NoProject, &cache.walk());
    add(&mut pd, PATTERN, row(&[CUT], 3, 8.0));
    let built = pd.build_cached(&NoProject, &cache.walk());
    assert_like_drawn(&built, &[-10.0, -2.0, 6.0]);
    let copies = copied_walls(&built);
    assert_eq!(copies.len(), 2);
    assert!(copies.contains(&1) && copies.contains(&2));
}

#[test]
fn copies_of_a_hole_in_two_directions_go_through_and_name_their_walls() {
    let holes = |centers: &[(f64, f64)]| {
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XZ),
            centers: centers.iter().map(|(x, y)| Point2D::new(*x, *y)).collect(),
            extent: ExtrudeExtent::ThroughAll,
            ..Hole::new(3.0)
        })
    };
    let mut pd = curved_plate();
    add(&mut pd, CUT, holes(&[(-10.0, 2.5)]));
    let grid = Pattern::Linear {
        source: PatternSource::Features(vec![id(CUT)]),
        direction: Axis::world(WorldAxis::X),
        count: 3,
        spacing: 8.0,
        second: Some(SecondDirection {
            direction: Axis::world(WorldAxis::Z),
            count: 2,
            spacing: 5.0,
        }),
    };
    add(&mut pd, PATTERN, ModelingOperation::Pattern(grid));
    let built = pd.build();
    assert_eq!(built.errors, []);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let mut pd = curved_plate();
    let row = |y| [-10.0, -2.0, 6.0].map(|x| (x, y));
    add(&mut pd, CUT, holes(&[row(2.5), row(7.5)].concat()));
    let (made, wanted) = (volume(&built), volume(&pd.build()));
    assert!((made - wanted).abs() < 1e-3, "{made} vs {wanted}");
    // The second row counts from 65536 in names, whichever way a copy was cut.
    let mut copies = copied_walls(&built);
    copies.sort_unstable();
    assert_eq!(copies, [1, 2, 65_536, 65_537, 65_538]);
}

#[test]
fn copies_of_copied_holes_go_through_too() {
    let mut pd = curved_plate();
    add(&mut pd, CUT, hole_at(-10.0));
    add(&mut pd, PATTERN, row(&[CUT], 2, 8.0));
    add(&mut pd, PATTERN + 1, row(&[PATTERN], 2, 8.0));
    add(&mut pd, PATTERN + 2, row(&[PATTERN + 1], 2, 8.0));
    let built = pd.build();
    // The last copies lie where the wall is thinner.
    assert_built(&built, &[-10.0, -2.0, 6.0, 14.0]);
}

/// A plate 10 high with a foot 5 deep under its right half, and a pocket 3 deep in its bottom on the left.
fn pocket_beside_a_foot() -> PersistentData {
    let mut pd = PersistentData::default();
    let plane = || SketchPlane::World(Plane::XY);
    let plate = rect_sketch(plane(), 100, (0.0, 0.0), (40.0, 20.0));
    add(&mut pd, OUTLINE, ModelingOperation::Sketch(plate));
    let depth = |depth| ExtrudeExtent::Blind { depth };
    add(
        &mut pd,
        BODY,
        extrude(OUTLINE, depth(10.0), ExtrudeMode::Add),
    );
    let foot = rect_sketch(plane(), 200, (20.0, 0.0), (40.0, 20.0));
    add(&mut pd, 10, ModelingOperation::Sketch(foot));
    add(&mut pd, 11, extrude(10, depth(-5.0), ExtrudeMode::Add));
    let circle = circles(Plane::XY, 2.0, &[(10.0, 10.0)]);
    add(&mut pd, CIRCLES, ModelingOperation::Sketch(circle));
    add(
        &mut pd,
        CUT,
        extrude(CIRCLES, depth(3.0), ExtrudeMode::Subtract),
    );
    pd
}

#[test]
fn a_pocket_copied_under_a_foot_says_it_stays_covered() {
    let mut pd = pocket_beside_a_foot();
    add(&mut pd, PATTERN, row(&[CUT], 2, 20.0));
    let built = pd.build();
    assert_eq!(built.errors, []);
    let warnings: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(
        warnings,
        ["Instance 2 stays covered in places, as the body reaches further out there than at the original."]
    );
    let wanted = 24.0f64.mul_add(-std::f64::consts::PI, 10_000.0);
    assert!((volume(&built) - wanted).abs() < 1e-3);
}

/// Rounds the rim the pocket has in the bottom by 0.5 mm.
fn round_rim(pd: &mut PersistentData) {
    let built = pd.build();
    let rim = built
        .shape
        .edges()
        .map(|edge| Shape::from_edge(&edge))
        .find(|edge| {
            let edge = edge.as_edge().expect("an edge");
            let on_bottom = edge.centroid().is_some_and(|c| c.z().abs() < 1e-6);
            on_bottom && edge.circle_radius().is_some()
        })
        .expect("the pocket has a rim");
    let rim = built.names.reference(&rim, &built.shape).unwrap();
    let round = Fillet::new(0.5, FilletTarget::Edges(vec![rim]));
    add(pd, FILLET, ModelingOperation::Fillet(round));
}

#[test]
fn a_rounded_hole_copied_into_a_closed_hollow_fails() {
    let mut pd = pocket_beside_a_foot();
    round_rim(&mut pd);
    let before = volume(&pd.build());
    add(&mut pd, PATTERN, row(&[CUT, FILLET], 2, 20.0));
    let built = pd.build();
    let errors: Vec<String> = built.errors.iter().map(|e| e.error.to_string()).collect();
    assert_eq!(
        errors,
        ["Instance 2 would be a closed hollow, as the body reaches further out there than at the original. Pattern only the cut, without the other steps."]
    );
    assert!((volume(&built) - before).abs() < 1e-6);
}

/// A closed outline through the (x, z) corners `at` on the XZ plane.
fn profile(base: u128, at: &[(f64, f64)]) -> ModelingOperation {
    let count = at.len() as u128;
    let line = |i: u128| {
        let (start, end) = (id(base + i), id(base + (i + 1) % count));
        (id(base + 50 + i), SketchEntity::Line { start, end })
    };
    ModelingOperation::Sketch(Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: points(base, at).into_iter().collect(),
        entities: (0..count).map(line).collect(),
        ..Sketch::default()
    })
}

fn revolved(sketch: u128, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Revolve(Revolve {
        sketch_id: id(sketch),
        axis: Some(Axis::world(WorldAxis::Z)),
        angle: std::f64::consts::TAU,
        mode,
        owns_faces: false,
        regions: RegionSelection::All,
        extent: RevolveExtent::OneSide,
    })
}

#[test]
fn a_groove_copied_onto_a_wider_shaft_reaches_its_wall() {
    let mut pd = PersistentData::default();
    let shaft = [
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 20.0),
        (15.0, 20.0),
        (15.0, 40.0),
        (0.0, 40.0),
    ];
    add(&mut pd, OUTLINE, profile(100, &shaft));
    add(&mut pd, BODY, revolved(OUTLINE, ExtrudeMode::Add));
    let groove = [(8.0, 9.0), (18.0, 9.0), (18.0, 11.0), (8.0, 11.0)];
    add(&mut pd, CIRCLES, profile(200, &groove));
    add(&mut pd, CUT, revolved(CIRCLES, ExtrudeMode::Subtract));
    let before = volume(&pd.build());
    let copy = ModelingOperation::Pattern(Pattern::Linear {
        source: PatternSource::Features(vec![id(CUT)]),
        direction: Axis::world(WorldAxis::Z),
        count: 2,
        spacing: 20.0,
        second: None,
    });
    add(&mut pd, PATTERN, copy);
    let built = pd.build();
    assert_eq!(built.errors, []);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let gone = (15.0f64.powi(2) - 8.0f64.powi(2)) * std::f64::consts::TAU;
    let made = volume(&built);
    assert!(
        (made - (before - gone)).abs() < 1e-3,
        "{made} from {before}"
    );
}

#[test]
fn a_notch_copied_inward_stays_as_narrow_as_it_was() {
    let mut pd = PersistentData::default();
    let plane = || SketchPlane::World(Plane::XY);
    let depth = |depth| ExtrudeExtent::Blind { depth };
    let plate = rect_sketch(plane(), 100, (0.0, 0.0), (40.0, 20.0));
    add(&mut pd, OUTLINE, ModelingOperation::Sketch(plate));
    add(
        &mut pd,
        BODY,
        extrude(OUTLINE, depth(10.0), ExtrudeMode::Add),
    );
    // Only 3 of the 5 mm of the sketch lie in the plate.
    let notch = rect_sketch(plane(), 200, (-2.0, 8.0), (3.0, 12.0));
    add(&mut pd, CIRCLES, ModelingOperation::Sketch(notch));
    add(
        &mut pd,
        CUT,
        extrude(CIRCLES, depth(10.0), ExtrudeMode::Subtract),
    );
    add(&mut pd, PATTERN, row(&[CUT], 3, 10.0));
    let built = pd.build();
    assert_eq!(built.errors, []);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert!((volume(&built) - (8000.0 - 3.0 * 120.0)).abs() < 1e-6);
}

/// A plate 40 by 20 and 10 high, with the edge over x = 0 beveled by 1 mm.
fn beveled_plate() -> PersistentData {
    let mut pd = plate();
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .map(|edge| Shape::from_edge(&edge))
        .find(|edge| {
            let middle = edge.as_edge().and_then(|edge| edge.centroid());
            middle.is_some_and(|c| c.x().abs() < 1e-6 && (c.z() - 10.0).abs() < 1e-6)
        })
        .expect("the plate has an edge over x = 0");
    let edge = built.names.reference(&edge, &built.shape).unwrap();
    let bevel = Chamfer::new(1.0, ChamferTarget::Edges(vec![edge]));
    add(&mut pd, 20, ModelingOperation::Chamfer(bevel));
    pd
}

/// Cuts a slot `from` a corner of a sketch `to` the other through all 10 mm of a plate, and copies it twice, 10 mm apart.
fn copy_slot(pd: &mut PersistentData, from: (f64, f64), to: (f64, f64)) -> (f64, BuiltModel) {
    let before = volume(&pd.build());
    let slot = rect_sketch(SketchPlane::World(Plane::XY), 200, from, to);
    add(pd, CIRCLES, ModelingOperation::Sketch(slot));
    let depth = ExtrudeExtent::Blind { depth: 10.0 };
    add(pd, CUT, extrude(CIRCLES, depth, ExtrudeMode::Subtract));
    let removed = before - volume(&pd.build());
    add(pd, PATTERN, row(&[CUT], 3, 10.0));
    let built = pd.build();
    assert_eq!(built.errors, []);
    assert!(built.shape.is_valid());
    (before - 3.0 * removed, built)
}

/// For each face the pattern named, the copy it belongs to and the step of what it copies, or 0 and the first
/// step it is named after for one named by its neighbors. A face with no parent has step 0.
fn named_by_pattern(built: &BuiltModel) -> Vec<(u32, u128)> {
    let mut found: Vec<(u32, u128)> = built
        .shape
        .faces()
        .filter_map(|face| {
            let name = built.names.name_of(&Shape::from_face(&face))?;
            let copy = match name.tag {
                NameTag::PatternInstance { index } => index,
                _ => 0,
            };
            let parent = name
                .parents
                .first()
                .map_or(0, |parent| parent.step.as_u128());
            (name.step == id(PATTERN)).then_some((copy, parent))
        })
        .collect();
    found.sort_unstable();
    found
}

#[test]
fn a_notch_in_a_beveled_plate_stays_as_narrow_when_copied_inward() {
    // Only 3 of the 5 mm of the sketch lie in the plate.
    let (wanted, built) = copy_slot(&mut beveled_plate(), (-2.0, 8.0), (3.0, 12.0));
    let made = volume(&built);
    assert!((made - wanted).abs() < 1e-6, "{made} vs {wanted}");
    // As before there were whole tools, only the walls the sketch drew count as copies of the cut.
    let names = [[(0, BODY); 4].as_slice(), &[(1, CUT); 3], &[(2, CUT); 3]];
    assert_eq!(named_by_pattern(&built), names.concat());
    let warnings: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(
        warnings,
        ["Instances 2, 3 stay covered in places, as the body reaches further out there than at the original."]
    );
}

#[test]
fn a_notch_in_a_slanted_side_stays_as_narrow_when_copied_inward() {
    let mut pd = PersistentData::default();
    // The side leans by 10 degrees.
    let lean = 10.0 * 10.0f64.to_radians().tan();
    let plate = [(0.0, 0.0), (40.0, 0.0), (40.0, 10.0), (lean, 10.0)];
    add(&mut pd, OUTLINE, profile(100, &plate));
    let depth = ExtrudeExtent::Symmetric { depth: 40.0 };
    add(&mut pd, BODY, extrude(OUTLINE, depth, ExtrudeMode::Add));
    let (wanted, built) = copy_slot(&mut pd, (-2.0, -2.0), (5.0, 2.0));
    let made = volume(&built);
    assert!((made - wanted).abs() < 1e-6, "{made} vs {wanted}");
}

/// A plate 40 by 20 and 10 high.
fn plate() -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, OUTLINE, rectangle(100, (0.0, 0.0), (40.0, 20.0)));
    add(&mut pd, BODY, blind(OUTLINE, 10.0, ExtrudeMode::Add));
    pd
}

fn rectangle(base: u128, from: (f64, f64), to: (f64, f64)) -> ModelingOperation {
    ModelingOperation::Sketch(rect_sketch(SketchPlane::World(Plane::XY), base, from, to))
}

fn blind(sketch: u128, depth: f64, mode: ExtrudeMode) -> ModelingOperation {
    extrude(sketch, ExtrudeExtent::Blind { depth }, mode)
}

/// Joins a layer 2 thick under the whole plate.
fn join_layer(pd: &mut PersistentData) {
    add(pd, 40, rectangle(500, (0.0, 0.0), (40.0, 20.0)));
    add(pd, 41, blind(40, -2.0, ExtrudeMode::Add));
}

#[test]
fn copies_of_a_hole_a_later_layer_closed_end_at_the_layer() {
    let mut pd = plate();
    let circle = circles(Plane::XY, 2.0, &[(5.0, 10.0)]);
    add(&mut pd, CIRCLES, ModelingOperation::Sketch(circle));
    add(
        &mut pd,
        CUT,
        extrude(CIRCLES, ExtrudeExtent::ThroughAll, ExtrudeMode::Subtract),
    );
    join_layer(&mut pd);
    add(&mut pd, PATTERN, row(&[CUT], 3, 10.0));
    let built = pd.build();
    assert_eq!(built.errors, []);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let wanted = 120.0f64.mul_add(-std::f64::consts::PI, 9600.0);
    let made = volume(&built);
    assert!((made - wanted).abs() < 1e-3, "{made} vs {wanted}");
    // Each hole ends in a face of the layer.
    let flat_ends = built.shape.faces().filter(|face| {
        let face = Shape::from_face(face);
        let flat = |(low, high): ([f64; 3], [f64; 3])| {
            low[2].abs() < 1e-3 && high[2].abs() < 1e-3 && high[0] - low[0] < 5.0
        };
        face.bounding_box().is_some_and(flat)
    });
    assert_eq!(flat_ends.count(), 3);
    let copies = named_by_pattern(&built);
    let walls = copies.iter().filter(|(copy, _)| *copy > 0);
    assert!(walls.eq(&[(1, CUT), (2, CUT)]), "{copies:?}");
}

#[test]
fn a_covered_copy_of_a_hole_a_later_layer_closed_leaves_the_layer_whole() {
    let mut pd = plate();
    let circle = circles(Plane::XY, 2.0, &[(5.0, 10.0)]);
    // The copy lies under a step on the plate.
    add(&mut pd, 10, rectangle(200, (20.0, 0.0), (40.0, 20.0)));
    add(&mut pd, 11, blind(10, 15.0, ExtrudeMode::Add));
    add(&mut pd, CIRCLES, ModelingOperation::Sketch(circle));
    add(
        &mut pd,
        CUT,
        extrude(CIRCLES, ExtrudeExtent::ThroughAll, ExtrudeMode::Subtract),
    );
    join_layer(&mut pd);
    let before = volume(&pd.build());
    add(&mut pd, PATTERN, row(&[CUT], 2, 20.0));
    let built = pd.build();
    assert_eq!(built.errors, []);
    let warnings: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(
        warnings,
        ["Instance 2 stays covered in places, as the body reaches further out there than at the original."]
    );
    let gone = before - volume(&built);
    assert!((gone - 40.0 * std::f64::consts::PI).abs() < 1e-3, "{gone}");
}

#[test]
fn a_pocket_a_later_lid_closed_copies_with_its_fillet() {
    for rounded in [false, true] {
        let mut pd = plate();
        let circle = circles(Plane::XY, 2.0, &[(10.0, 10.0)]);
        add(&mut pd, CIRCLES, ModelingOperation::Sketch(circle));
        add(&mut pd, CUT, blind(CIRCLES, 3.0, ExtrudeMode::Subtract));
        let mut sources = vec![CUT];
        if rounded {
            round_rim(&mut pd);
            sources.push(FILLET);
        }
        let hollow = 8000.0 - volume(&pd.build());
        join_layer(&mut pd);
        add(&mut pd, PATTERN, row(&sources, 2, 20.0));
        let built = pd.build();
        assert_eq!(built.errors, []);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        let made = volume(&built);
        assert!((made - 2.0f64.mul_add(-hollow, 9600.0)).abs() < 1e-3);
    }
}

#[test]
fn a_hole_to_a_depth_copied_in_front_of_a_post_ends_at_the_post() {
    let mut pd = plate();
    add(&mut pd, 10, rectangle(200, (20.0, 0.0), (40.0, 20.0)));
    add(&mut pd, 11, blind(10, 30.0, ExtrudeMode::Add));
    let circle = circles(Plane::XY, 2.0, &[(10.0, 10.0)]);
    add(&mut pd, CIRCLES, ModelingOperation::Sketch(circle));
    // Comes out of the plate by 5 mm, and would end that deep in the post.
    add(&mut pd, CUT, blind(CIRCLES, 15.0, ExtrudeMode::Subtract));
    let before = volume(&pd.build());
    add(&mut pd, PATTERN, row(&[CUT], 2, 20.0));
    let built = pd.build();
    assert_eq!(built.errors, []);
    let warnings: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(
        warnings,
        ["Instance 2 stays covered in places, as the body reaches further out there than at the original."]
    );
    let gone = before - volume(&built);
    assert!((gone - 40.0 * std::f64::consts::PI).abs() < 1e-3, "{gone}");
}

#[test]
fn copies_of_a_drilled_hole_go_through_where_its_tip_comes_out() {
    for extent in [
        ExtrudeExtent::Blind { depth: 18.0 },
        ExtrudeExtent::ThroughAll,
    ] {
        let drilled = |xs: &[f64]| {
            ModelingOperation::Hole(Hole {
                plane: SketchPlane::World(Plane::XZ),
                centers: xs.iter().map(|x| Point2D::new(*x, 5.0)).collect(),
                extent: extent.clone(),
                ..Hole::new(5.0)
            })
        };
        let mut pd = curved_plate();
        add(&mut pd, CUT, drilled(&[-10.0]));
        add(&mut pd, PATTERN, row(&[CUT], 3, 8.0));
        let built = pd.build();
        assert_eq!(built.errors, []);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        let mut pd = curved_plate();
        add(&mut pd, CUT, drilled(&[-10.0, -2.0, 6.0]));
        let (made, wanted) = (volume(&built), volume(&pd.build()));
        assert!((made - wanted).abs() < 1e-3, "{made} vs {wanted}");
    }
}

#[test]
fn many_copies_beside_a_post_build_in_time() {
    let mut pd = PersistentData::default();
    let plane = || SketchPlane::World(Plane::XY);
    let depth = |depth| ExtrudeExtent::Blind { depth };
    let plate = rect_sketch(plane(), 100, (0.0, 0.0), (4010.0, 20.0));
    add(&mut pd, OUTLINE, ModelingOperation::Sketch(plate));
    add(
        &mut pd,
        BODY,
        extrude(OUTLINE, depth(10.0), ExtrudeMode::Add),
    );
    // The post puts the openings of the holes into the box of the body.
    let post = rect_sketch(plane(), 200, (4005.0, 0.0), (4010.0, 20.0));
    add(&mut pd, 10, ModelingOperation::Sketch(post));
    add(&mut pd, 11, extrude(10, depth(30.0), ExtrudeMode::Add));
    let circle = circles(Plane::XY, 2.0, &[(5.0, 10.0)]);
    add(&mut pd, CIRCLES, ModelingOperation::Sketch(circle));
    add(
        &mut pd,
        CUT,
        extrude(CIRCLES, depth(10.0), ExtrudeMode::Subtract),
    );
    let one = pd.build();
    add(&mut pd, PATTERN, row(&[CUT], 400, 10.0));
    let started = Instant::now();
    let built = pd.build();
    let elapsed = started.elapsed();
    assert_eq!(built.errors, []);
    let hole = 40.0 * std::f64::consts::PI;
    assert!((volume(&one) - 399.0 * hole - volume(&built)).abs() < 1e-2);
    if std::env::var_os("CADARA_TEST_TIME_LIMITS").is_some() {
        assert!(elapsed < Duration::from_secs(10), "{elapsed:?}");
    }
}

#[test]
fn only_copies_that_end_in_the_body_cut_with_the_whole_tool() {
    let mut pd = PersistentData::default();
    let block = |base, x: (f64, f64)| {
        let plane = SketchPlane::World(Plane::XY);
        ModelingOperation::Sketch(rect_sketch(plane, base, (x.0, 0.0), (x.1, 20.0)))
    };
    let depth = |depth| ExtrudeExtent::Blind { depth };
    // A plate 10 high with a foot 5 deep under its right half.
    add(&mut pd, OUTLINE, block(100, (0.0, 40.0)));
    add(
        &mut pd,
        BODY,
        extrude(OUTLINE, depth(10.0), ExtrudeMode::Add),
    );
    add(&mut pd, 10, block(200, (20.0, 40.0)));
    add(&mut pd, 11, extrude(10, depth(-5.0), ExtrudeMode::Add));
    let circle = circles(Plane::XY, 2.0, &[(5.0, 10.0)]);
    add(&mut pd, CIRCLES, ModelingOperation::Sketch(circle));
    add(
        &mut pd,
        CUT,
        extrude(CIRCLES, ExtrudeExtent::ThroughAll, ExtrudeMode::Subtract),
    );
    // A body of its own under the second hole, in reach of the tool.
    add(&mut pd, 12, block(400, (10.0, 19.0)));
    add(&mut pd, 13, extrude(12, depth(-3.0), ExtrudeMode::NewBody));
    add(&mut pd, PATTERN, row(&[CUT], 4, 10.0));
    let built = pd.build();
    assert_eq!(built.errors, []);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let mut volumes: Vec<f64> = built.shape.solids().iter().map(Shape::volume).collect();
    volumes.sort_by(f64::total_cmp);
    let holes = (2.0 * 10.0 + 2.0 * 15.0) * 4.0 * std::f64::consts::PI;
    let [resting, plate] = volumes[..] else {
        panic!("two bodies, not {volumes:?}");
    };
    assert!((resting - 540.0).abs() < 1e-6, "{resting}");
    assert!((plate - (10_000.0 - holes)).abs() < 1e-3, "{plate}");
    // The rims of the copy that opens on both sides are copies of the rims the cut left.
    let edges = built.shape.edges().map(|edge| Shape::from_edge(&edge));
    let rims = edges
        .filter_map(|edge| built.names.name_of(&edge))
        .filter(|name| name.tag == NameTag::PatternInstance { index: 1 });
    let of_rim = |name: &&TopoName| matches!(name.parents[0].tag, NameTag::EdgeBetween { .. });
    assert_eq!(rims.filter(of_rim).count(), 2);
}

#[test]
fn a_part_cut_through_by_a_patterned_slot_still_joins_its_mirror_image() {
    let mut pd = PersistentData::default();
    let tube = [
        (41.6, 0.0),
        (36.9, 4.7),
        (29.0, 4.7),
        (29.6, -4.2),
        (37.3, -5.8),
    ];
    add(&mut pd, OUTLINE, closed_spline(Plane::XZ, tube));
    add(&mut pd, BODY, revolved(OUTLINE, ExtrudeMode::Add));
    let ring = pd.build().bodies[0].id.clone();
    let round = circles(Plane::XY, 25.6, &[(25.6, 0.0)]);
    add(&mut pd, CIRCLES, ModelingOperation::Sketch(round));
    let depth = ExtrudeExtent::Blind { depth: 23.7 };
    add(&mut pd, 10, extrude(CIRCLES, depth, ExtrudeMode::NewBody));
    let slot = rect_sketch(SketchPlane::World(Plane::XZ), 400, (-8.1, 5.9), (9.5, 7.3));
    add(&mut pd, 11, ModelingOperation::Sketch(slot));
    let through = extrude(11, ExtrudeExtent::ThroughAll, ExtrudeMode::Subtract);
    add(&mut pd, CUT, through);
    let mirrored = Pattern::Mirror {
        source: PatternSource::Bodies {
            bodies: vec![ring],
            new_body: false,
        },
        plane: SketchPlane::World(Plane::XZ),
    };
    add(&mut pd, 12, ModelingOperation::Pattern(mirrored));
    add(&mut pd, PATTERN, row(&[CUT], 2, 33.2));

    let built = pd.build();

    // The kernel finds where the ring and its image meet only when the cut left triangles on them.
    assert_eq!(built.errors, []);
    assert_eq!(built.bodies.len(), 1);
    let of_image = |name: &TopoName| {
        name.step == id(12) && matches!(name.tag, NameTag::PatternInstance { .. })
    };
    assert!(built.names.named().any(|(name, _)| of_image(name)));
}

/// How far the top of the wheel in [`plate_beside_a_wheel`] lies above the bottom of the plate.
const TOP: f64 = 30_100.0;

/// A plate 10 high beside a wheel so large that the view shows it with fewer points around it than the kernel takes, and
/// how far the points of the view stay below its top. The wheel is turned so that they stay far below.
fn plate_beside_a_wheel() -> (PersistentData, f64) {
    let mut pd = PersistentData::default();
    let plate = rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), (40.0, 20.0));
    add(&mut pd, OUTLINE, ModelingOperation::Sketch(plate));
    let depth = ExtrudeExtent::Blind { depth: 10.0 };
    add(&mut pd, BODY, extrude(OUTLINE, depth, ExtrudeMode::Add));
    let radius = TOP - 100.0;
    let rim = circles(Plane::XZ, radius, &[(0.0, 100.0)]);
    add(&mut pd, 10, ModelingOperation::Sketch(rim));
    let aside = ExtrudeExtent::TwoSides {
        start: 110.0,
        end: -100.0,
    };
    add(&mut pd, 11, extrude(10, aside, ExtrudeMode::NewBody));
    let bodies = pd.build().bodies;
    let wheel = bodies.iter().find(|body| body.shape.volume() > 1e9);
    let wheel = wheel.expect("the wheel is a body").id.clone();
    let turned = (0..8).map(|eighth| {
        let turn = MoveBody {
            body: Some(wheel.clone()),
            pivot: [0.0, 0.0, 100.0],
            placement: Placement {
                translation: [0.0; 3],
                rotation_deg: [0.0, 360.0 / 5_000.0 / 8.0 * f64::from(eighth), 0.0],
            },
            align: None,
        };
        let mut pd = pd.clone();
        add(&mut pd, 12, ModelingOperation::Move(turn));
        let shown = pd.build().shape.deep_copy().expect("the kernel copies it");
        shown.triangulate_bounded(0.01).expect("it has triangles");
        let points = shown.mesh().expect("it has triangles").vertices();
        let highest = points.iter().map(Point::z).fold(0.0, f64::max);
        (pd, TOP - highest)
    });
    let (mut pd, below) = turned
        .max_by(|(_, a), (_, b)| a.total_cmp(b))
        .expect("eight turns");
    let circle = circles(Plane::XY, 2.0, &[(5.0, 10.0)]);
    add(&mut pd, CIRCLES, ModelingOperation::Sketch(circle));
    (pd, below)
}

#[test]
fn a_copy_cuts_as_far_through_a_later_post_beside_a_very_large_body() {
    let sketched = extrude(CIRCLES, ExtrudeExtent::ThroughAll, ExtrudeMode::Subtract);
    let drilled = ModelingOperation::Hole(Hole {
        plane: SketchPlane::World(Plane::XY),
        centers: vec![Point2D::new(5.0, 10.0)],
        extent: ExtrudeExtent::ThroughAll,
        drill: Some(Drill {
            tip: HoleTip::Flat,
            flipped: true,
            oriented: false,
            both_ways: false,
        }),
        ..Hole::new(4.0)
    });
    let (wheel, below) = plate_beside_a_wheel();
    // The kernel's own points stay at most 0.00125 mm below.
    assert!(below > 0.004, "{below}");
    // The tool is twice as long as the points it is measured by are high. One made for the view ends below the top of the
    // post.
    let end = 2.0 * (TOP - below) + 0.003;
    for (cut, opens) in [(sketched, true), (drilled, false)] {
        let mut pd = wheel.clone();
        add(&mut pd, CUT, cut);
        let foot = rect_sketch(
            SketchPlane::World(Plane::XY),
            400,
            (20.0, 5.0),
            (30.0, 15.0),
        );
        add(&mut pd, 13, ModelingOperation::Sketch(foot));
        let depth = ExtrudeExtent::Blind { depth: end };
        add(&mut pd, 14, extrude(13, depth, ExtrudeMode::Add));
        let cache = WalkCache::default();
        let before = pd.build_cached(&NoProject, &cache.walk());
        assert_eq!(before.errors, []);
        add(&mut pd, PATTERN, row(&[CUT], 2, 20.0));
        // A walk that takes the steps before the pattern from the one without it, and one as when the part opens.
        let added = pd.build_cached(&NoProject, &cache.walk());
        for built in std::iter::once(added).chain(opens.then(|| pd.build())) {
            assert_eq!(built.errors, []);
            let volumes = built.bodies.iter().map(|body| body.shape.volume());
            let plate = volumes.fold(f64::INFINITY, f64::min);
            let hole = 4.0 * std::f64::consts::PI;
            let wanted = 8_000.0 + 100.0 * (end - 10.0) - hole * (10.0 + end);
            assert!((plate - wanted).abs() < 1.0, "{plate}, not {wanted}");
        }
    }
}

/// A grip revolved about Z whose wall is a spline, 18 mm high at a `scale` of 1.
fn grip(scale: f64) -> PersistentData {
    let at = [
        (10.0, 18.0),
        (0.0, 18.0),
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, 4.0),
        (21.0, 9.0),
        (15.0, 14.0),
    ];
    let at = at.map(|(x, z)| (x * scale, z * scale));
    let mut entities: Vec<(Uuid, SketchEntity)> = (0..4)
        .map(|i| {
            (
                id(150 + i),
                SketchEntity::Line {
                    start: id(100 + i),
                    end: id(101 + i),
                },
            )
        })
        .collect();
    entities.push((
        id(154),
        SketchEntity::Spline {
            through: [4, 5, 6, 0].map(|i| SplinePoint::new(id(100 + i))).to_vec(),
            closed: false,
        },
    ));
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: points(100, &at).into_iter().collect(),
        entities: entities.into_iter().collect(),
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, OUTLINE, ModelingOperation::Sketch(sketch));
    add(&mut pd, BODY, revolved(OUTLINE, ExtrudeMode::Add));
    pd
}

/// A ring of `count` scoops with rounded rims in the grip has to be as many times the one it copies.
fn ring_of_rounded_scoops(radius: f64, count: u32, scale: f64) {
    let mut pd = grip(scale);
    let whole = volume(&pd.build());
    let circle = circles(Plane::XY, 7.0, &[(25.0, 0.0)]);
    add(&mut pd, CIRCLES, ModelingOperation::Sketch(circle));
    let depth = ExtrudeExtent::Symmetric { depth: 60.0 };
    add(&mut pd, CUT, extrude(CIRCLES, depth, ExtrudeMode::Subtract));
    let built = pd.build();
    let mut faces = built.shape.faces().map(|face| Shape::from_face(&face));
    let of_cut = |f: &Shape| built.names.name_of(f).is_some_and(|n| n.step == id(CUT));
    let wall = faces.find(of_cut).expect("the scoop has a wall");
    let wall = built.names.reference(&wall, &built.shape).unwrap();
    let round = Fillet::new(radius, FilletTarget::Face(Box::new(wall)));
    add(&mut pd, FILLET, ModelingOperation::Fillet(round));
    let one = volume(&pd.build());
    let ring = ModelingOperation::Pattern(Pattern::Circular {
        source: PatternSource::Features(vec![id(CUT), id(FILLET)]),
        axis: Axis::world(WorldAxis::Z),
        count,
        angle: std::f64::consts::TAU,
    });
    add(&mut pd, PATTERN, ring);
    let built = pd.build();
    assert_eq!(built.errors, []);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert!(built.shape.is_valid());
    assert_eq!(built.shape.solids().len(), 1);
    let names = named_by_pattern(&built);
    assert!(
        names.contains(&(1, CUT)),
        "copied scoop wall missing from {names:?}"
    );
    let (made, wanted) = (volume(&built), f64::from(count).mul_add(one - whole, whole));
    // The kernel measures a freeform body to about 1e-5 of its volume.
    assert!((made - wanted).abs() < 0.2, "{made} vs {wanted}");
}

#[test]
fn two_scoops_rounded_by_0_1_mm_match() {
    ring_of_rounded_scoops(0.1, 2, 1.0);
}

#[test]
fn a_rounded_scoop_copies_when_the_grip_rounds_either_way() {
    // At this radius the kernel can find the right volume for the scoop
    // and still leave a broken face on it. Which way it rounds varies by platform.
    for scale in [1.0_f64.next_up(), 1.0_f64.next_down()] {
        ring_of_rounded_scoops(0.1, 2, scale);
    }
}

#[test]
fn two_scoops_rounded_by_0_3_mm_match() {
    ring_of_rounded_scoops(0.3, 2, 1.0);
}

#[test]
fn two_scoops_rounded_by_0_8_mm_match() {
    ring_of_rounded_scoops(0.8, 2, 1.0);
}

#[test]
fn six_scoops_rounded_by_0_8_mm_match() {
    ring_of_rounded_scoops(0.8, 6, 1.0);
}

/// Rounds the rim of one of two scoops in a grip by 0.1 mm and copies that onto the other.
fn copy_a_tiny_fillet(scale: f64) {
    let mut pd = grip(scale);
    for (sketch, x) in [(30, 25.0 * scale), (32, -25.0 * scale)] {
        let circle = circles(Plane::XY, 7.0 * scale, &[(x, 0.0)]);
        add(&mut pd, sketch, ModelingOperation::Sketch(circle));
        let depth = ExtrudeExtent::Symmetric { depth: 400.0 };
        add(
            &mut pd,
            sketch + 1,
            extrude(sketch, depth, ExtrudeMode::Subtract),
        );
    }
    let built = pd.build();
    let whole = volume(&built);
    let mut faces = built.shape.faces().map(|face| Shape::from_face(&face));
    let of_scoop = |f: &Shape| built.names.name_of(f).is_some_and(|n| n.step == id(31));
    let wall = faces.find(of_scoop).expect("the scoop has a wall");
    let wall = built.names.reference(&wall, &built.shape).unwrap();
    let round = Fillet::new(0.1, FilletTarget::Face(Box::new(wall)));
    add(&mut pd, FILLET, ModelingOperation::Fillet(round));
    let one = whole - volume(&pd.build());
    let onto_other = ModelingOperation::Pattern(Pattern::Circular {
        source: PatternSource::Features(vec![id(FILLET)]),
        axis: Axis::world(WorldAxis::Z),
        count: 2,
        angle: std::f64::consts::TAU,
    });
    add(&mut pd, PATTERN, onto_other);
    let built = pd.build();
    assert_eq!(built.errors, []);
    assert!(built.shape.is_valid());
    assert_eq!(built.shape.solids().len(), 1);
    let both = whole - volume(&built);
    assert!(both > one * 1.5, "both lost {both}, one {one}");
}

#[test]
fn a_tiny_fillet_in_a_large_grip_copies() {
    // The kernel measures a body this large worse than the fillet changes it.
    copy_a_tiny_fillet(3.0);
}

#[test]
fn a_tiny_fillet_in_a_grip_copies() {
    // The kernel finds more changed there than the fillet did.
    copy_a_tiny_fillet(1.0);
}

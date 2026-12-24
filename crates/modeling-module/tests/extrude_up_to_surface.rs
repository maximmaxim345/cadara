// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::step_error::{ExtentError, ProfileError, WalkError};
use modeling_module::topo::name::{CapSide, NameTag, TopoName, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const CYLINDER_SKETCH: u128 = 100;
const CYLINDER: u128 = 200;
const SKETCH: u128 = 300;
const EXTRUDE: u128 = 400;

fn extrude(extent: ExtrudeExtent, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(SKETCH),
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

/// A cylinder of radius 5 lying along x from -10 to 10.
fn lying_cylinder() -> PersistentData {
    let center = Uuid::from_u128(CYLINDER_SKETCH + 1);
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        CYLINDER_SKETCH,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::YZ),
            points: vec![(
                center,
                SketchPoint {
                    pos: Point2D::new(0.0, 0.0),
                    fixed: false,
                },
            )],
            entities: vec![(
                Uuid::from_u128(CYLINDER_SKETCH + 2),
                SketchEntity::Circle {
                    center,
                    radius: 5.0,
                },
            )],
            ..Sketch::default()
        }),
    );
    add(
        &mut pd,
        CYLINDER,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(CYLINDER_SKETCH),
            extent: ExtrudeExtent::Symmetric { depth: 20.0 },
            ..Extrude::default()
        }),
    );
    pd
}

/// The cylinder with a square of side 2 centered on (`x`, `y`) sketched at height `z`, extruded by `extent`.
fn square_over_cylinder(
    (x, y, z): (f64, f64, f64),
    extent: ExtrudeExtent,
    mode: ExtrudeMode,
) -> PersistentData {
    let mut pd = lying_cylinder();
    add(
        &mut pd,
        SKETCH,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY).with_offset(z),
            SKETCH + 10,
            (x - 1.0, y - 1.0),
            (x + 1.0, y + 1.0),
        )),
    );
    add(&mut pd, EXTRUDE, extrude(extent, mode));
    pd
}

/// The cylinder's round wall.
fn wall() -> TopoRef {
    let built = lying_cylinder().build();
    let wall = built
        .shape
        .faces()
        .find(|face| face.cylinder_radius().is_some())
        .expect("the cylinder has a round wall");
    built
        .names
        .reference(&Shape::from_face(&wall), &built.shape)
        .expect("every face is named")
}

/// Area under `sqrt(r^2 - y^2)` for `y` from -1 to 1 at `r` = 5.
fn under_arc() -> f64 {
    let f = |y: f64| 0.5 * (y * (25.0 - y * y).sqrt() + 25.0 * (y / 5.0).asin());
    f(1.0) - f(-1.0)
}

const CYLINDER_VOLUME: f64 = PI * 25.0 * 20.0;

fn assert_volume(pd: &PersistentData, expected: f64) {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let volume = built.shape.volume();
    assert!((volume - expected).abs() < 1e-6, "{volume} != {expected}");
}

fn failure(pd: &PersistentData) -> Vec<WalkError> {
    pd.build()
        .errors
        .into_iter()
        .filter(|e| e.step == Uuid::from_u128(EXTRUDE))
        .map(|e| e.error)
        .collect()
}

#[test]
fn a_boss_up_to_next_ends_on_the_round_wall() {
    let pd = square_over_cylinder((0.0, 0.0, 10.0), ExtrudeExtent::UpToNext, ExtrudeMode::Add);
    assert_volume(&pd, CYLINDER_VOLUME + 2.0 * (2.0 * 10.0 - under_arc()));
}

#[test]
fn a_cut_up_to_next_ends_on_the_round_wall() {
    let pd = square_over_cylinder(
        (0.0, 0.0, 3.0),
        ExtrudeExtent::UpToNext,
        ExtrudeMode::Subtract,
    );
    assert_volume(&pd, CYLINDER_VOLUME - 2.0 * (under_arc() - 2.0 * 3.0));
}

#[test]
fn a_boss_up_to_the_round_wall_ends_on_it() {
    let pd = square_over_cylinder(
        (0.0, 0.0, 10.0),
        ExtrudeExtent::UpToFace(Box::new(wall())),
        ExtrudeMode::Add,
    );
    assert_volume(&pd, CYLINDER_VOLUME + 2.0 * (2.0 * 10.0 - under_arc()));
}

#[test]
fn a_profile_half_off_the_body_fails_up_to_next() {
    let pd = square_over_cylinder((0.0, 5.0, 10.0), ExtrudeExtent::UpToNext, ExtrudeMode::Add);
    assert_eq!(
        failure(&pd),
        vec![WalkError::Profile(ProfileError::Extent(
            ExtentError::MissesBody
        ))]
    );
}

#[test]
fn a_profile_past_the_end_of_the_round_wall_fails_up_to_it() {
    let pd = square_over_cylinder(
        (10.0, 0.0, 10.0),
        ExtrudeExtent::UpToFace(Box::new(wall())),
        ExtrudeMode::Add,
    );
    assert_eq!(
        failure(&pd),
        vec![WalkError::Profile(ProfileError::Extent(
            ExtentError::MissesEndFace
        ))]
    );
}

/// The face of the boss on the round wall and the names of its edges, the boss extruded up to next in `mode`.
fn boss_end(mode: ExtrudeMode) -> (Option<TopoName>, Vec<TopoName>) {
    let pd = square_over_cylinder((0.0, 0.0, 10.0), ExtrudeExtent::UpToNext, mode);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let edges: Vec<TopoName> = built
        .shape
        .edges()
        .map(|edge| Shape::from_edge(&edge))
        .filter(|edge| {
            let centroid = NameRegistry::fingerprint(edge).centroid;
            centroid[2] > 4.8 && centroid[2] < 5.0
        })
        .map(|edge| {
            built
                .names
                .name_of(&edge)
                .expect("every edge is named")
                .clone()
        })
        .collect();
    let face = built
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .find(|face| {
            let centroid = NameRegistry::fingerprint(face).centroid;
            let curved = face.as_face().and_then(|f| f.cylinder_radius()).is_some();
            curved && centroid[2] > 4.8 && centroid[2] < 5.0
        })
        .map(|face| {
            built
                .names
                .name_of(&face)
                .expect("every face is named")
                .clone()
        });
    (face, edges)
}

fn is_end_edge(name: &TopoName) -> bool {
    name.step == Uuid::from_u128(EXTRUDE)
        && matches!(
            name.tag,
            NameTag::ExtrudeCapEdge {
                side: CapSide::End,
                ..
            }
        )
}

#[test]
fn a_new_body_up_to_next_names_its_curved_end_the_end_cap() {
    let (face, edges) = boss_end(ExtrudeMode::NewBody);
    let face = face.expect("the new body ends on a piece of the round wall");
    assert_eq!(face.step, Uuid::from_u128(EXTRUDE));
    assert!(
        matches!(
            face.tag,
            NameTag::ExtrudeCap {
                side: CapSide::End,
                ..
            }
        ),
        "{face:?}"
    );
    assert_eq!(edges.len(), 4);
    assert!(edges.iter().all(is_end_edge), "{edges:?}");
}

#[test]
fn a_boss_up_to_next_names_the_edges_where_it_meets_the_wall_its_end_cap_edges() {
    let (_, edges) = boss_end(ExtrudeMode::Add);
    let mut edges: Vec<TopoName> = edges.into_iter().filter(is_end_edge).collect();
    edges.sort();
    edges.dedup();
    assert_eq!(edges.len(), 4, "{edges:?}");
}

/// The names of every face and edge of the built model, sorted.
fn names_of(pd: &PersistentData) -> Vec<TopoName> {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let mut names: Vec<TopoName> = built
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .chain(built.shape.edges().map(|edge| Shape::from_edge(&edge)))
        .filter_map(|sub| built.names.name_of(&sub).cloned())
        .collect();
    names.sort();
    names
}

#[test]
fn up_to_next_onto_a_flat_face_builds_and_names_like_the_distance_there() {
    let flat = |extent: ExtrudeExtent| {
        let mut pd = PersistentData::default();
        add(
            &mut pd,
            CYLINDER_SKETCH,
            ModelingOperation::Sketch(rect_sketch(
                SketchPlane::World(Plane::XY).with_offset(1.0),
                CYLINDER_SKETCH + 10,
                (0.0, 0.0),
                (1.0, 1.0),
            )),
        );
        add(
            &mut pd,
            CYLINDER,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(CYLINDER_SKETCH),
                extent: ExtrudeExtent::Blind { depth: 0.3 },
                ..Extrude::default()
            }),
        );
        add(
            &mut pd,
            SKETCH,
            ModelingOperation::Sketch(rect_sketch(
                SketchPlane::World(Plane::XY),
                SKETCH + 10,
                (0.25, 0.25),
                (0.75, 0.75),
            )),
        );
        add(&mut pd, EXTRUDE, extrude(extent, ExtrudeMode::Add));
        pd
    };
    let next = flat(ExtrudeExtent::UpToNext);
    let distance = flat(ExtrudeExtent::Blind { depth: 1.0 });
    assert_volume(&next, 0.3 + 0.25);
    assert_eq!(names_of(&next), names_of(&distance));
}

/// The lower and upper corners of a square on a sketch.
type Corners = ((f64, f64), (f64, f64));

const BLOCK_SKETCH: u128 = 500;
const BLOCK: u128 = 600;
const PLATE_SKETCH: u128 = 700;
const PLATE: u128 = 800;

/// A sketch on `plane` holding one square per `(min, max)`.
fn squares(plane: SketchPlane, id_base: u128, corners: &[Corners]) -> Sketch {
    let mut sketch = rect_sketch(plane.clone(), id_base, corners[0].0, corners[0].1);
    for (i, (min, max)) in corners.iter().enumerate().skip(1) {
        let more = rect_sketch(plane.clone(), id_base + 100 * i as u128, *min, *max);
        sketch.points.extend(more.points);
        sketch.entities.extend(more.entities);
    }
    sketch
}

/// A block of 20 by 20 by 5 on XY centered on the origin, and above it from 15 to 18 a plate
/// over `plate`'s corners as a new body.
fn block_under_plate(plate: Corners) -> PersistentData {
    let mut pd = PersistentData::default();
    for (sketch, step, offset, corners, depth, mode) in [
        (
            BLOCK_SKETCH,
            BLOCK,
            0.0,
            ((-10.0, -10.0), (10.0, 10.0)),
            5.0,
            ExtrudeMode::Add,
        ),
        (PLATE_SKETCH, PLATE, 15.0, plate, 3.0, ExtrudeMode::NewBody),
    ] {
        add(
            &mut pd,
            sketch,
            ModelingOperation::Sketch(rect_sketch(
                SketchPlane::World(Plane::XY).with_offset(offset),
                sketch + 10,
                corners.0,
                corners.1,
            )),
        );
        add(
            &mut pd,
            step,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(sketch),
                extent: ExtrudeExtent::Blind { depth },
                picked_mode: Some(mode),
                ..Extrude::default()
            }),
        );
    }
    pd
}

/// The block and plate with `pillars` sketched on the block's top, extruded up to next.
fn pillars_on_block(plate: Corners, pillars: &[Corners]) -> PersistentData {
    let mut pd = block_under_plate(plate);
    add(
        &mut pd,
        SKETCH,
        ModelingOperation::Sketch(squares(
            SketchPlane::World(Plane::XY).with_offset(5.0),
            SKETCH + 10,
            pillars,
        )),
    );
    add(
        &mut pd,
        EXTRUDE,
        extrude(ExtrudeExtent::UpToNext, ExtrudeMode::Add),
    );
    pd
}

const WHOLE: Corners = ((-10.0, -10.0), (10.0, 10.0));
const RIGHT_HALF: Corners = ((0.0, -10.0), (10.0, 10.0));

#[test]
fn a_pillar_on_a_block_goes_up_to_the_plate_over_it_although_the_block_bottom_is_nearer() {
    let pd = pillars_on_block(WHOLE, &[((2.0, 2.0), (4.0, 4.0))]);
    assert_volume(&pd, 2000.0 + 1200.0 + 4.0 * 10.0);
}

#[test]
fn up_to_next_turns_when_one_profile_meets_nothing_on_the_side_another_lands() {
    let pd = pillars_on_block(
        RIGHT_HALF,
        &[((2.0, 2.0), (4.0, 4.0)), ((-4.0, 2.0), (-2.0, 4.0))],
    );
    assert_volume(&pd, 2000.0 + 600.0);
    assert_eq!(
        warnings(&pd),
        [
            "Part of the profile misses the body on the side this was made for, so it now runs to the other side.",
            "This adds nothing.",
        ]
    );
}

/// A sketch on `plane` of circles of `radii` around the origin.
fn circles(plane: SketchPlane, id_base: u128, radii: &[f64]) -> Sketch {
    let center = Uuid::from_u128(id_base);
    Sketch {
        plane,
        points: vec![(
            center,
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )],
        entities: radii
            .iter()
            .enumerate()
            .map(|(i, radius)| {
                (
                    Uuid::from_u128(id_base + 1 + i as u128),
                    SketchEntity::Circle {
                        center,
                        radius: *radius,
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    }
}

#[test]
fn a_ring_around_a_through_hole_goes_up_to_next_onto_the_block() {
    const HOLE_SKETCH: u128 = 900;
    const HOLE: u128 = 1000;
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        BLOCK_SKETCH,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            BLOCK_SKETCH + 10,
            WHOLE.0,
            WHOLE.1,
        )),
    );
    add(
        &mut pd,
        BLOCK,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(BLOCK_SKETCH),
            extent: ExtrudeExtent::Blind { depth: 5.0 },
            ..Extrude::default()
        }),
    );
    add(
        &mut pd,
        HOLE_SKETCH,
        ModelingOperation::Sketch(circles(
            SketchPlane::World(Plane::XY),
            HOLE_SKETCH + 10,
            &[2.0],
        )),
    );
    add(
        &mut pd,
        HOLE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(HOLE_SKETCH),
            extent: ExtrudeExtent::ThroughAll,
            picked_mode: Some(ExtrudeMode::Subtract),
            ..Extrude::default()
        }),
    );
    let ring = circles(
        SketchPlane::World(Plane::XY).with_offset(15.0),
        SKETCH + 10,
        &[3.0, 5.0],
    );
    let region = build_profile(Uuid::from_u128(SKETCH), &ring)
        .region_containing(Point2D::new(4.0, 0.0))
        .expect("the ring holds the probe")
        .clone();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(ring));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH),
            extent: ExtrudeExtent::UpToNext,
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::Regions(vec![RegionRef {
                boundary: region.key.boundary.clone(),
                key: region.key,
                probe: region.probe,
                pattern: None,
                accepted: Vec::new(),
            }]),
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let volume = built.shape.volume();
    let expected = 2000.0 - PI * 4.0 * 5.0 + PI * (25.0 - 9.0) * 10.0;
    assert!((volume - expected).abs() < 1e-3, "{volume} != {expected}");
}

/// The top face of the block under the plate extruded by `extent` in `mode`.
fn block_top_extruded(extent: ExtrudeExtent, mode: ExtrudeMode) -> PersistentData {
    let mut pd = block_under_plate(WHOLE);
    let built = pd.build();
    let top = built
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .find(|face| {
            let centroid = NameRegistry::fingerprint(face).centroid;
            (centroid[2] - 5.0).abs() < 1e-9
        })
        .expect("the block has a top face");
    let top = built
        .names
        .reference(&top, &built.shape)
        .expect("every face is named");
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            extent,
            picked_mode: Some(mode),
            faces: vec![top],
            faces_oriented: true,
            ..Extrude::default()
        }),
    );
    pd
}

#[test]
fn a_face_extruded_up_to_next_ends_on_the_plate_above_it() {
    let pd = block_top_extruded(ExtrudeExtent::UpToNext, ExtrudeMode::Add);
    assert_volume(&pd, 2000.0 + 1200.0 + 400.0 * 10.0);
}

#[test]
fn a_face_extruded_up_to_next_and_flipped_runs_into_its_own_body() {
    let pd = block_top_extruded(ExtrudeExtent::UpToNextBackward, ExtrudeMode::Subtract);
    assert_volume(&pd, 1200.0);
}

/// A box of 20 by 20 by 10 on XY centered on the origin around a closed cavity of 16 by 16
/// from 2 to 8, with a square of side 2 at the origin sketched at height `z`, cut up to next
/// or by `depth` downward.
fn square_cut_into_hollow_box(z: f64, depth: Option<f64>) -> PersistentData {
    const CAVITY_SKETCH: u128 = 1100;
    const CAVITY: u128 = 1200;
    let mut pd = PersistentData::default();
    for (sketch, step, offset, corners, depth, mode) in [
        (BLOCK_SKETCH, BLOCK, 0.0, WHOLE, 10.0, ExtrudeMode::Add),
        (
            CAVITY_SKETCH,
            CAVITY,
            2.0,
            ((-8.0, -8.0), (8.0, 8.0)),
            6.0,
            ExtrudeMode::Subtract,
        ),
        (
            SKETCH,
            EXTRUDE,
            z,
            ((-1.0, -1.0), (1.0, 1.0)),
            -depth.unwrap_or(0.0),
            ExtrudeMode::Subtract,
        ),
    ] {
        add(
            &mut pd,
            sketch,
            ModelingOperation::Sketch(rect_sketch(
                SketchPlane::World(Plane::XY).with_offset(offset),
                sketch + 10,
                corners.0,
                corners.1,
            )),
        );
        let extent = if step == EXTRUDE && depth == 0.0 {
            ExtrudeExtent::UpToNext
        } else {
            ExtrudeExtent::Blind { depth }
        };
        add(
            &mut pd,
            step,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(sketch),
                extent,
                picked_mode: Some(mode),
                ..Extrude::default()
            }),
        );
    }
    pd
}

const HOLLOW_BOX_VOLUME: f64 = 4000.0 - 16.0 * 16.0 * 6.0;

#[test]
fn a_cut_up_to_next_from_outside_a_hollow_box_goes_through_its_top_wall_only() {
    let pd = square_cut_into_hollow_box(15.0, None);
    assert_volume(&pd, HOLLOW_BOX_VOLUME - 4.0 * 2.0);
}

#[test]
fn a_cut_up_to_next_from_outside_a_solid_cylinder_goes_through_all_of_it() {
    let pd = square_over_cylinder(
        (0.0, 0.0, 10.0),
        ExtrudeExtent::UpToNext,
        ExtrudeMode::Subtract,
    );
    assert_volume(&pd, CYLINDER_VOLUME - 4.0 * under_arc());
}

#[test]
fn a_cut_up_to_next_sketched_on_the_top_of_a_hollow_box_builds_and_names_like_the_distance_to_its_cavity(
) {
    let next = square_cut_into_hollow_box(10.0, None);
    let distance = square_cut_into_hollow_box(10.0, Some(2.0));
    assert_volume(&next, HOLLOW_BOX_VOLUME - 4.0 * 2.0);
    assert_eq!(names_of(&next), names_of(&distance));
}

/// A square of side 2 at the origin sketched at height 7 in the gap between the block and the
/// plate, extruded by `extent`.
fn square_in_the_gap(plate: Corners, extent: ExtrudeExtent, mode: ExtrudeMode) -> PersistentData {
    square_at(7.0, plate, extrude(extent, mode))
}

/// The block and plate with a square of side 2 at the origin sketched at height `z` for `operation`.
fn square_at(z: f64, plate: Corners, operation: ModelingOperation) -> PersistentData {
    let mut pd = block_under_plate(plate);
    add(
        &mut pd,
        SKETCH,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY).with_offset(z),
            SKETCH + 10,
            (-1.0, -1.0),
            (1.0, 1.0),
        )),
    );
    add(&mut pd, EXTRUDE, operation);
    pd
}

/// What the extrude's build warns about.
fn warnings(pd: &PersistentData) -> Vec<String> {
    let built = pd.build();
    built.warnings.into_iter().map(|w| w.message).collect()
}

#[test]
fn a_flipped_up_to_next_between_two_walls_reaches_the_other_one() {
    let add = |extent| square_in_the_gap(WHOLE, extent, ExtrudeMode::Add);
    let walls = 2000.0 + 1200.0;
    assert_volume(&add(ExtrudeExtent::UpToNext), walls + 4.0 * 8.0);
    let flipped = add(ExtrudeExtent::UpToNextBackward);
    assert_volume(&flipped, walls + 4.0 * 2.0);
    assert_eq!(warnings(&flipped), Vec::<String>::new());
}

#[test]
fn a_flipped_cut_up_to_next_between_two_walls_goes_through_the_other_one() {
    let cut = |extent| square_in_the_gap(WHOLE, extent, ExtrudeMode::Subtract);
    assert_volume(&cut(ExtrudeExtent::UpToNext), 2000.0 + 1200.0 - 4.0 * 3.0);
    assert_volume(
        &cut(ExtrudeExtent::UpToNextBackward),
        2000.0 + 1200.0 - 4.0 * 5.0,
    );
}

#[test]
fn a_flipped_up_to_next_with_one_wall_builds_as_before_and_warns_when_it_turned() {
    let beside = ((5.0, 5.0), (10.0, 10.0));
    let build = |extent| square_in_the_gap(beside, extent, ExtrudeMode::Add);
    let volume = 2000.0 + 75.0 + 4.0 * 2.0;
    let straight = build(ExtrudeExtent::UpToNext);
    assert_volume(&straight, volume);
    assert_eq!(warnings(&straight), Vec::<String>::new());
    let flipped = build(ExtrudeExtent::UpToNextBackward);
    assert_volume(&flipped, volume);
    assert_eq!(warnings(&flipped), Vec::<String>::new());

    let below = square_over_cylinder(
        (0.0, 0.0, -10.0),
        ExtrudeExtent::UpToNextBackward,
        ExtrudeMode::Add,
    );
    assert_volume(&below, CYLINDER_VOLUME + 2.0 * (2.0 * 10.0 - under_arc()));
    assert_eq!(
        warnings(&below),
        ["The profile meets no body on the side this was made for, so it now runs to the other side."]
    );
}

#[test]
fn an_up_to_next_that_adds_nothing_points_to_flip_when_that_adds_something() {
    let on = |z: f64, extent: ExtrudeExtent, picked_mode: Option<ExtrudeMode>| {
        let operation = ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH),
            extent,
            picked_mode,
            ..Extrude::default()
        });
        let built = square_at(z, WHOLE, operation).build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        built
            .warnings
            .into_iter()
            .map(|w| w.message)
            .collect::<Vec<_>>()
    };
    let up = ExtrudeExtent::UpToNext;
    let down = ExtrudeExtent::UpToNextBackward;
    let press_flip = ["This adds nothing. Press Flip to extrude the other way."];
    let add = Some(ExtrudeMode::Add);
    // The underside of the plate is 10 above the block.
    assert_eq!(on(15.0, up.clone(), add), press_flip);
    assert_eq!(on(15.0, up.clone(), None), press_flip);
    assert_eq!(on(15.0, down.clone(), add), Vec::<String>::new());
    assert_eq!(on(5.0, down, add), press_flip);
    // In the middle of the plate both ways stay inside it.
    assert_eq!(on(16.0, up.clone(), add), ["This adds nothing."]);
    assert_eq!(
        on(16.0, up, None),
        ["This adds nothing. Pick Subtract to cut it."]
    );

    let into_the_block = block_top_extruded(ExtrudeExtent::UpToNextBackward, ExtrudeMode::Add);
    let warnings = into_the_block.build().warnings;
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].message, press_flip[0]);
}

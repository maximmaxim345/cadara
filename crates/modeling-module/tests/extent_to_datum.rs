// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::datum::{DatumChange, DatumKind, DatumPlane};
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Drill, Hole, HoleTip};
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::sketch::{Plane, Point2D, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, Delete, ModelingTransaction, PersistentData};
use modeling_module::step_error::{ExtentError, HoleError, ProfileError, WalkError};
use modeling_module::topo::name::TopoRef;
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use nalgebra::{Point3, Vector3};
use occara::shape::Shape;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, assert_names_in_messages_follow, rect_sketch};

const DATUM: u128 = 1;
const PLATE_SKETCH: u128 = 2;
const PLATE: u128 = 3;
const POST_SKETCH: u128 = 4;
const POST: u128 = 5;
const HOLE: u128 = 6;
const TILTED: u128 = 7;
const FILLET: u128 = 11;
const MOVED: u128 = 10;

/// A datum `offset` above XY on `base`, then a 10 x 10 x 5 plate on XY.
fn plate_under_datum(base: Plane, offset: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        DATUM,
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(base),
            offset,
            ..Default::default()
        }),
    );
    add(
        &mut pd,
        PLATE_SKETCH,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            100,
            (0.0, 0.0),
            (10.0, 10.0),
        )),
    );
    add(
        &mut pd,
        PLATE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(PLATE_SKETCH),
            extent: ExtrudeExtent::Blind { depth: 5.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    pd
}

/// The plate and a 4 x 4 post beside it on XY, extruded up to the datum.
fn post_to_datum(base: Plane, offset: f64) -> PersistentData {
    let mut pd = plate_under_datum(base, offset);
    add(
        &mut pd,
        POST_SKETCH,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            200,
            (20.0, 0.0),
            (24.0, 4.0),
        )),
    );
    add(
        &mut pd,
        POST,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(POST_SKETCH),
            extent: ExtrudeExtent::UpToDatum(Uuid::from_u128(DATUM)),
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    pd
}

const PLATE_VOLUME: f64 = 10.0 * 10.0 * 5.0;

fn post_volume(pd: &PersistentData) -> f64 {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built.shape.volume() - PLATE_VOLUME
}

fn errors_of(pd: &PersistentData, step: u128) -> Vec<(WalkError, String)> {
    pd.build()
        .errors
        .iter()
        .filter(|e| e.step == Uuid::from_u128(step))
        .map(|e| (e.error.clone(), e.to_string()))
        .collect()
}

#[test]
fn an_extrude_ends_on_the_datum_plane() {
    assert!((post_volume(&post_to_datum(Plane::XY, 12.0)) - 16.0 * 12.0).abs() < 1e-6);
}

#[test]
fn a_datum_behind_the_sketch_extrudes_backward() {
    let pd = post_to_datum(Plane::XY, -6.0);
    assert!((post_volume(&pd) - 16.0 * 6.0).abs() < 1e-6);
    let (min, _) = pd.build().shape.bounding_box().unwrap();
    assert!((min[2] + 6.0).abs() < 1e-6, "{min:?}");
}

#[test]
fn the_extrude_follows_the_datum_when_it_moves() {
    let mut pd = post_to_datum(Plane::XY, 12.0);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(DATUM),
        change: ModelingChange::Datum(DatumChange::SetOffset(20.0)),
    });
    assert!((post_volume(&pd) - 16.0 * 20.0).abs() < 1e-6);
}

#[test]
fn a_deleted_datum_fails_the_extrude_on_its_end_plane() {
    let mut pd = post_to_datum(Plane::XY, 12.0);
    pd.apply(ModelingTransaction::Delete(Delete {
        id: Uuid::from_u128(DATUM),
        name: "Datum 1".into(),
    }));
    assert_eq!(
        errors_of(&pd, POST),
        vec![(
            WalkError::Profile(ProfileError::Extent(ExtentError::MissingEndDatum)),
            "The end plane is no longer in the model. Pick another face or plane.".into()
        )]
    );
}

#[test]
fn a_suppressed_datum_fails_the_extrude_naming_it() {
    let mut pd = post_to_datum(Plane::XY, 12.0);
    pd.apply(ModelingTransaction::Suppress {
        step_id: Uuid::from_u128(DATUM),
        suppressed: true,
    });
    let errors: Vec<String> = errors_of(&pd, POST).into_iter().map(|(_, e)| e).collect();
    assert_eq!(errors, vec!["Step 1 is suppressed.".to_string()]);
    assert_names_in_messages_follow(&pd);
}

#[test]
fn the_extrude_reads_its_datum() {
    let pd = post_to_datum(Plane::XY, 12.0);
    let post = pd
        .steps()
        .iter()
        .find(|s| s.id == Uuid::from_u128(POST))
        .unwrap();
    assert!(post
        .operation
        .referenced_steps()
        .contains(&Uuid::from_u128(DATUM)));
}

#[test]
fn a_datum_on_the_sketch_plane_or_across_it_fails_naming_the_plane() {
    assert_eq!(
        errors_of(&post_to_datum(Plane::XY, 0.0), POST),
        vec![(
            WalkError::Profile(ProfileError::Extent(ExtentError::EndPlaneOnSketchPlane)),
            "The end plane lies on the sketch plane. Pick a plane away from it.".into()
        )]
    );
    assert_eq!(
        errors_of(&post_to_datum(Plane::YZ, 5.0), POST),
        vec![(
            WalkError::Profile(ProfileError::Extent(ExtentError::NeverMeetsEndPlane)),
            "The profile never meets the end plane. Pick a plane the profile meets, or pick Distance.".into()
        )]
    );
}

/// A hole 2 across drilled down from the plate's top at its middle, to the datum.
fn hole_to_datum(offset: f64) -> PersistentData {
    let mut pd = plate_under_datum(Plane::XY, offset);
    add(
        &mut pd,
        HOLE,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY).with_offset(5.0),
            centers: vec![Point2D::new(5.0, 5.0)],
            extent: ExtrudeExtent::UpToDatum(Uuid::from_u128(DATUM)),
            drill: Some(Drill {
                tip: HoleTip::Flat,
                flipped: false,
                oriented: true,
                both_ways: false,
            }),
            ..Hole::new(2.0)
        }),
    );
    pd
}

#[test]
fn a_hole_drills_to_the_datum_plane() {
    let pd = hole_to_datum(2.0);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((PLATE_VOLUME - built.shape.volume() - PI * 3.0).abs() < 1e-3);
}

#[test]
fn a_hole_fails_on_a_datum_behind_it_or_gone() {
    assert_eq!(
        errors_of(&hole_to_datum(8.0), HOLE),
        vec![(
            WalkError::Hole(HoleError::EndPlaneBehind),
            "The end plane is not ahead of the hole. Pick a plane it drills toward, or press Flip."
                .into()
        )]
    );
    let mut gone = hole_to_datum(2.0);
    gone.apply(ModelingTransaction::Delete(Delete {
        id: Uuid::from_u128(DATUM),
        name: "Datum 1".into(),
    }));
    assert_eq!(
        errors_of(&gone, HOLE),
        vec![(
            WalkError::Hole(HoleError::MissingEndDatum),
            "The end plane is no longer in the model. Pick another face or plane.".into()
        )]
    );
}

/// A datum through the X axis turned `degrees` from XY, the plane z = y tan(`degrees`), moved
/// `offset` along its normal (0, -sin, cos) by a second datum when not 0.
fn tilted_datum(pd: &mut PersistentData, degrees: f64, offset: f64) -> u128 {
    add(
        pd,
        TILTED,
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            kind: DatumKind::Angle {
                axis: Some(Axis::world(WorldAxis::X)),
                angle: degrees.to_radians(),
            },
            ..Default::default()
        }),
    );
    if offset == 0.0 {
        return TILTED;
    }
    add(
        pd,
        MOVED,
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::Datum(Uuid::from_u128(TILTED)),
            offset,
            ..Default::default()
        }),
    );
    MOVED
}

/// A rectangle from `min` to `max` on `plane` extruded up to the datum `end`.
fn extrude_to(
    pd: &mut PersistentData,
    (sketch, step): (u128, u128),
    plane: SketchPlane,
    (min, max): ((f64, f64), (f64, f64)),
    end: u128,
    mode: ExtrudeMode,
) {
    add(
        pd,
        sketch,
        ModelingOperation::Sketch(rect_sketch(plane, sketch * 100, min, max)),
    );
    add(
        pd,
        step,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(sketch),
            extent: ExtrudeExtent::UpToDatum(Uuid::from_u128(end)),
            picked_mode: Some(mode),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
}

/// The frame of the datum `id` in `built`, as its origin and normal.
fn plane_of(built: &BuiltModel, id: u128) -> (Point3<f64>, Vector3<f64>) {
    let (_, frame) = built
        .datum_frames
        .iter()
        .find(|(datum, _)| *datum == Uuid::from_u128(id))
        .expect("the datum is built");
    (frame.origin, frame.normal)
}

/// The corners of `built` off the XY plane and away from the plate at x 0 to 10.
fn corners_beside_the_plate(built: &BuiltModel, lowest: f64) -> Vec<Point3<f64>> {
    built
        .shape
        .vertices()
        .map(|v| {
            let p = v.point();
            Point3::new(p.x(), p.y(), p.z())
        })
        .filter(|p| p.x > 15.0 && p.z.abs() > lowest)
        .collect()
}

fn on_plane((origin, normal): (Point3<f64>, Vector3<f64>), corner: &Point3<f64>) -> bool {
    (corner - origin).dot(&normal).abs() < 1e-6
}

/// Each of the four top corners of a post on XY lies on the tilted plane, at its own height.
fn assert_post_top_on(built: &BuiltModel, end: u128) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let plane = plane_of(built, end);
    let top = corners_beside_the_plate(built, 1e-6);
    assert_eq!(top.len(), 4, "{top:?}");
    assert!(top.iter().all(|corner| on_plane(plane, corner)), "{top:?}");
    for corner in &top {
        let below = Point3::new(corner.x, corner.y, 0.0);
        let height = (plane.0 - below).dot(&plane.1) / plane.1.z;
        assert!((corner.z - height).abs() < 1e-6, "{corner:?} {height}");
    }
}

#[test]
fn an_extrude_ends_on_a_datum_tilted_through_the_sketch_origin() {
    let mut pd = plate_under_datum(Plane::XY, 50.0);
    let end = tilted_datum(&mut pd, 30.0, 0.0);
    let xy = SketchPlane::World(Plane::XY);
    extrude_to(
        &mut pd,
        (POST_SKETCH, POST),
        xy,
        ((20.0, 20.0), (24.0, 24.0)),
        end,
        ExtrudeMode::Add,
    );
    let built = pd.build();
    assert_post_top_on(&built, end);
    let tan = 30.0_f64.to_radians().tan();
    let (_, max) = built.shape.bounding_box().unwrap();
    assert!((max[2] - 24.0 * tan).abs() < 1e-6, "{max:?}");
    assert!((built.shape.volume() - PLATE_VOLUME - 16.0 * 22.0 * tan).abs() < 1e-6);
}

#[test]
fn an_extrude_ends_on_a_tilted_datum_away_from_the_sketch_origin() {
    let mut pd = plate_under_datum(Plane::XY, 50.0);
    let end = tilted_datum(&mut pd, 30.0, 10.0);
    let xy = SketchPlane::World(Plane::XY);
    extrude_to(
        &mut pd,
        (POST_SKETCH, POST),
        xy,
        ((20.0, 20.0), (24.0, 24.0)),
        end,
        ExtrudeMode::Add,
    );
    let built = pd.build();
    assert_post_top_on(&built, end);
    let lowest = corners_beside_the_plate(&built, 1e-6)
        .iter()
        .fold(f64::INFINITY, |low, c| low.min(c.z));
    assert!(lowest > 23.0, "{lowest}");
}

/// A To face step saved before `Extrude::ends_on_plane` keeps it off when a datum is picked as
/// its End face, and still ends on the datum's plane.
#[test]
fn an_extrude_ends_on_a_tilted_datum_whatever_its_end_plane_flag() {
    let mut pd = plate_under_datum(Plane::XY, 50.0);
    let end = tilted_datum(&mut pd, 30.0, 10.0);
    let xy = SketchPlane::World(Plane::XY);
    extrude_to(
        &mut pd,
        (POST_SKETCH, POST),
        xy,
        ((20.0, 20.0), (24.0, 24.0)),
        end,
        ExtrudeMode::Add,
    );
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(POST),
        change: ModelingChange::Extrude(ExtrudeChange::SetEndsOnPlane(false)),
    });
    assert_post_top_on(&pd.build(), end);
}

#[test]
fn a_tilted_datum_across_the_profile_fails_naming_the_plane() {
    let mut pd = plate_under_datum(Plane::XY, 50.0);
    let end = tilted_datum(&mut pd, 30.0, 0.0);
    let xy = SketchPlane::World(Plane::XY);
    extrude_to(
        &mut pd,
        (POST_SKETCH, POST),
        xy,
        ((20.0, -2.0), (24.0, 2.0)),
        end,
        ExtrudeMode::Add,
    );
    assert_eq!(
        errors_of(&pd, POST),
        vec![(
            WalkError::Profile(ProfileError::Extent(ExtentError::EndPlaneCrossesProfile)),
            "The end plane crosses the profile. Pick a plane the whole profile lies on one side of, or pick Distance.".into()
        )]
    );
}

#[test]
fn a_cut_ends_on_a_tilted_datum_inside_the_plate() {
    let mut pd = plate_under_datum(Plane::XY, 50.0);
    let end = tilted_datum(&mut pd, 10.0, 3.0);
    let top = SketchPlane::World(Plane::XY).with_offset(5.0);
    extrude_to(
        &mut pd,
        (POST_SKETCH, POST),
        top,
        ((2.0, 2.0), (8.0, 8.0)),
        end,
        ExtrudeMode::Subtract,
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let plane = plane_of(&built, end);
    let floor: Vec<Point3<f64>> = built
        .shape
        .vertices()
        .map(|v| {
            let p = v.point();
            Point3::new(p.x(), p.y(), p.z())
        })
        .filter(|p| p.z < 5.0 - 1e-6 && p.z > 1e-6)
        .collect();
    assert_eq!(floor.len(), 4, "{floor:?}");
    assert!(
        floor.iter().all(|corner| on_plane(plane, corner)),
        "{floor:?}"
    );
    let middle = Point3::new(5.0, 5.0, 0.0);
    let depth = 5.0 - (plane.0 - middle).dot(&plane.1) / plane.1.z;
    assert!((PLATE_VOLUME - built.shape.volume() - 36.0 * depth).abs() < 1e-6);
}

/// The subshape of `built` whose centroid lies at `at`, as a reference.
fn face_at(built: &BuiltModel, at: [f64; 3]) -> TopoRef {
    let face = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|s| {
            let c = NameRegistry::fingerprint(s).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the model has a face there");
    built
        .names
        .reference(&face, &built.shape)
        .expect("every face is named")
}

#[test]
fn a_face_of_the_plate_extrudes_up_to_the_datum() {
    let mut pd = plate_under_datum(Plane::XY, 12.0);
    let top = face_at(&pd.build(), [5.0, 5.0, 5.0]);
    add(
        &mut pd,
        POST,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::nil(),
            extent: ExtrudeExtent::UpToDatum(Uuid::from_u128(DATUM)),
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: vec![top],
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((built.shape.volume() - 10.0 * 10.0 * 12.0).abs() < 1e-6);
}

#[test]
fn the_end_face_keeps_its_name_when_the_datum_moves() {
    let mut pd = post_to_datum(Plane::XY, 12.0);
    let end = face_at(&pd.build(), [22.0, 2.0, 12.0]);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(DATUM),
        change: ModelingChange::Datum(DatumChange::SetOffset(20.0)),
    });
    let built = pd.build();
    let face = built
        .names
        .resolve_single(&end)
        .expect("the end face resolves");
    let centroid = NameRegistry::fingerprint(face).centroid;
    assert!((centroid[2] - 20.0).abs() < 1e-6, "{centroid:?}");
}

#[test]
fn each_hole_drills_to_a_tilted_datum_at_its_own_depth() {
    let mut pd = plate_under_datum(Plane::XY, 50.0);
    let end = tilted_datum(&mut pd, 15.0, 2.0);
    add(
        &mut pd,
        HOLE,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY).with_offset(5.0),
            centers: vec![Point2D::new(5.0, 2.0), Point2D::new(5.0, 8.0)],
            extent: ExtrudeExtent::UpToDatum(Uuid::from_u128(end)),
            drill: Some(Drill {
                tip: HoleTip::Flat,
                flipped: false,
                oriented: true,
                both_ways: false,
            }),
            ..Hole::new(1.0)
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let plane = plane_of(&built, end);
    let depth = |y: f64| 5.0 - (plane.0 - Point3::new(5.0, y, 0.0)).dot(&plane.1) / plane.1.z;
    let drilled = PI * 0.25 * (depth(2.0) + depth(8.0));
    assert!((depth(8.0) - depth(2.0)).abs() > 1.0);
    assert!((PLATE_VOLUME - built.shape.volume() - drilled).abs() < 1e-3);
}

/// Turns the datum `TILTED` to `kind`.
fn turn(pd: &mut PersistentData, kind: DatumKind) {
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(TILTED),
        change: ModelingChange::Datum(DatumChange::SetKind(Box::new(kind))),
    });
}

fn angle(degrees: f64) -> DatumKind {
    DatumKind::Angle {
        axis: Some(Axis::world(WorldAxis::X)),
        angle: degrees.to_radians(),
    }
}

#[test]
fn a_fillet_on_the_end_edges_survives_turning_the_datum_and_switching_to_parallel() {
    let mut pd = plate_under_datum(Plane::XY, 50.0);
    let end = tilted_datum(&mut pd, 20.0, 0.0);
    let xy = SketchPlane::World(Plane::XY);
    extrude_to(
        &mut pd,
        (POST_SKETCH, POST),
        xy,
        ((20.0, 20.0), (24.0, 24.0)),
        end,
        ExtrudeMode::Add,
    );
    let built = pd.build();
    let plane = plane_of(&built, end);
    let top_edges: Vec<TopoRef> = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .filter(|edge| {
            let c = NameRegistry::fingerprint(edge).centroid;
            c[0] > 15.0 && on_plane(plane, &Point3::from(c))
        })
        .map(|edge| built.names.reference(&edge, &built.shape).unwrap())
        .collect();
    assert_eq!(top_edges.len(), 4);
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet::new(0.5, FilletTarget::Edges(top_edges))),
    );
    let unfilleted = |pd: &PersistentData| {
        let mut bare = pd.clone();
        bare.apply(ModelingTransaction::Delete(Delete {
            id: Uuid::from_u128(FILLET),
            name: "Fillet".into(),
        }));
        bare.build().shape.volume()
    };
    let assert_rounded = |pd: &PersistentData, when: &str| {
        let built = pd.build();
        assert!(built.errors.is_empty(), "{when}: {:?}", built.errors);
        assert!(built.shape.volume() < unfilleted(pd) - 1e-3, "{when}");
    };
    assert_rounded(&pd, "at 20 degrees");
    turn(&mut pd, angle(35.0));
    assert_rounded(&pd, "turned to 35 degrees");
    turn(&mut pd, DatumKind::Offset);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(TILTED),
        change: ModelingChange::Datum(DatumChange::SetOffset(12.0)),
    });
    assert_rounded(&pd, "switched to a parallel datum");
    turn(&mut pd, angle(20.0));
    assert_rounded(&pd, "turned back to 20 degrees");
}

#[test]
fn a_steep_datum_builds_within_a_kilometer_and_fails_naming_the_distance_past_it() {
    let steep = |degrees: f64| {
        let mut pd = plate_under_datum(Plane::XY, 50.0);
        let end = tilted_datum(&mut pd, degrees, 0.0);
        let xy = SketchPlane::World(Plane::XY);
        extrude_to(
            &mut pd,
            (POST_SKETCH, POST),
            xy,
            ((20.0, 20.0), (24.0, 24.0)),
            end,
            ExtrudeMode::Add,
        );
        pd
    };
    // The post's top rises 20 to 24 times tan(degrees): 0.57 m at 88, 172 m at 89.99 and
    // 1.15 km at 89.999.
    for degrees in [88.0, 89.99] {
        let near = steep(degrees).build();
        assert!(near.errors.is_empty(), "{degrees}: {:?}", near.errors);
        assert_post_top_on(&near, TILTED);
    }
    for degrees in [89.999, 89.9999, 89.99999] {
        assert_eq!(
            errors_of(&steep(degrees), POST),
            vec![(
                WalkError::Profile(ProfileError::Extent(ExtentError::EndPlaneTooFar)),
                "The end plane meets the profile more than 1 km away. Pick a plane nearer the profile, or pick Distance.".into()
            )],
            "{degrees}"
        );
    }
}

#[test]
fn a_hole_along_the_datum_says_it_never_reaches_it() {
    assert_eq!(
        errors_of(&{
            let mut pd = hole_to_datum(2.0);
            pd.apply(ModelingTransaction::Edit {
                step_id: Uuid::from_u128(DATUM),
                change: ModelingChange::Datum(DatumChange::SetBase(Box::new(
                    SketchPlane::World(Plane::YZ),
                ))),
            });
            pd
        }, HOLE),
        vec![(
            WalkError::Hole(HoleError::EndPlaneParallel),
            "The hole runs parallel to the end plane and never reaches it. Pick a plane it drills toward.".into()
        )]
    );
}

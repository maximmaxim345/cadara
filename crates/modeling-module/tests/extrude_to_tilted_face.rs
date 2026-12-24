// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::step_error::{ExtentError, ProfileError, WalkError};
use modeling_module::topo::name::TopoRef;
use modeling_module::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const WEDGE_SKETCH: u128 = 1;
const WEDGE: u128 = 2;
const POST_SKETCH: u128 = 3;
const POST: u128 = 4;

/// A wedge 10 deep behind XZ (y -10 to 0) whose sloped top runs through the corners `slope` of
/// its section on XZ, the quad from (`from`, 0) to (`to`, 0) up to the slope.
fn wedge(from: f64, to: f64, slope: [(f64, f64); 2]) -> PersistentData {
    let mut sketch = rect_sketch(
        SketchPlane::World(Plane::XZ),
        WEDGE_SKETCH * 100,
        (from, 0.0),
        (to, 1.0),
    );
    let corners = [(from, 0.0), (to, 0.0), slope[1], slope[0]];
    for (i, (x, y)) in corners.into_iter().enumerate() {
        sketch.points[i].1.pos = Point2D::new(x, y);
    }
    let mut pd = PersistentData::default();
    add(&mut pd, WEDGE_SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        WEDGE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(WEDGE_SKETCH),
            extent: ExtrudeExtent::Blind { depth: 10.0 },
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

/// A wedge whose top lies on the plane z = -x / 2, through the origin, at x -40 to -2.
fn wedge_through_the_origin() -> PersistentData {
    wedge(-40.0, -2.0, [(-40.0, 20.0), (-2.0, 1.0)])
}

/// The face of `built` whose centroid lies at `at`, as a reference.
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

/// The sketch `sketch` on `plane` extruded as a new body up to the wedge's top, centered at `top`.
fn post_to_the_top(pd: &mut PersistentData, sketch: Sketch, top: [f64; 3]) {
    post_to_the_top_as(pd, sketch, top, true);
}

/// Like `post_to_the_top`, the post saved before `Extrude::ends_on_plane` when not `ends_on_plane`.
fn post_to_the_top_as(pd: &mut PersistentData, sketch: Sketch, top: [f64; 3], ends_on_plane: bool) {
    let slope = face_at(&pd.build(), top);
    add(pd, POST_SKETCH, ModelingOperation::Sketch(sketch));
    add(
        pd,
        POST,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(POST_SKETCH),
            extent: ExtrudeExtent::UpToFace(Box::new(slope)),
            picked_mode: Some(ExtrudeMode::NewBody),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane,
            taper: 0.0,
        }),
    );
}

fn square(plane: SketchPlane, min: (f64, f64), max: (f64, f64)) -> Sketch {
    rect_sketch(plane, POST_SKETCH * 100, min, max)
}

/// A circle of `radius` around `center` on XY.
fn circle(center: (f64, f64), radius: f64) -> Sketch {
    let mut sketch = square(SketchPlane::World(Plane::XY), (0.0, 0.0), (1.0, 1.0));
    let id = Uuid::from_u128(POST_SKETCH * 100 + 50);
    sketch.points = vec![(
        id,
        SketchPoint {
            pos: Point2D::new(center.0, center.1),
            fixed: false,
        },
    )];
    sketch.entities = vec![(
        Uuid::from_u128(POST_SKETCH * 100 + 60),
        SketchEntity::Circle { center: id, radius },
    )];
    sketch
}

/// The plane of the wedge's sloped top: a point on it and its normal.
fn slope_plane(on: [f64; 3], toward: [f64; 3]) -> (Point3<f64>, Vector3<f64>) {
    let along = Vector3::from(toward) - Vector3::from(on);
    (Point3::from(on), along.cross(&Vector3::y()).normalize())
}

/// The corners of the post, off the plane z = `floor` and beside the wedge (y above 5).
fn post_corners(built: &BuiltModel, floor: f64) -> Vec<Point3<f64>> {
    built
        .shape
        .vertices()
        .map(|v| {
            let p = v.point();
            Point3::new(p.x(), p.y(), p.z())
        })
        .filter(|p| p.y > 5.0 && (p.z - floor).abs() > 1e-6)
        .collect()
}

fn errors_of(pd: &PersistentData) -> Vec<(WalkError, String)> {
    pd.build()
        .errors
        .iter()
        .filter(|e| e.step == Uuid::from_u128(POST))
        .map(|e| (e.error.clone(), e.to_string()))
        .collect()
}

fn assert_on(plane: (Point3<f64>, Vector3<f64>), corners: &[Point3<f64>]) {
    assert_eq!(corners.len(), 4, "{corners:?}");
    for corner in corners {
        assert!((corner - plane.0).dot(&plane.1).abs() < 1e-6, "{corner:?}");
    }
}

#[test]
fn a_post_beside_a_tilted_face_through_the_sketch_origin_ends_on_its_plane() {
    let mut pd = wedge_through_the_origin();
    let xy = SketchPlane::World(Plane::XY);
    post_to_the_top(
        &mut pd,
        square(xy, (-70.0, 10.0), (-60.0, 20.0)),
        [-21.0, -5.0, 10.5],
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let top = post_corners(&built, 0.0);
    assert_on(slope_plane([0.0, 0.0, 0.0], [-2.0, 0.0, 1.0]), &top);
    let heights: Vec<f64> = top.iter().map(|c| c.z).collect();
    assert!(
        heights.iter().any(|z| (z - 30.0).abs() < 1e-6),
        "{heights:?}"
    );
    assert!(
        heights.iter().any(|z| (z - 35.0).abs() < 1e-6),
        "{heights:?}"
    );
}

#[test]
fn a_post_below_a_tilted_face_ends_on_its_plane_not_at_the_sketch_origin_depth() {
    let mut pd = wedge_through_the_origin();
    let below = SketchPlane::World(Plane::XY).with_offset(-5.0);
    post_to_the_top(
        &mut pd,
        square(below, (-70.0, 10.0), (-60.0, 20.0)),
        [-21.0, -5.0, 10.5],
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_on(
        slope_plane([0.0, 0.0, 0.0], [-2.0, 0.0, 1.0]),
        &post_corners(&built, -5.0),
    );
}

#[test]
fn a_tilted_face_plane_across_the_profile_fails_naming_it() {
    let mut pd = wedge_through_the_origin();
    let xy = SketchPlane::World(Plane::XY);
    post_to_the_top(
        &mut pd,
        square(xy, (-5.0, 10.0), (5.0, 20.0)),
        [-21.0, -5.0, 10.5],
    );
    assert_eq!(
        errors_of(&pd),
        vec![(
            WalkError::Profile(ProfileError::Extent(ExtentError::EndFaceCrossesProfile)),
            "The plane of the end face crosses the profile. Pick a face the whole profile lies on one side of, or pick Distance.".into()
        )]
    );
}

#[test]
fn a_circle_touching_the_plane_builds_and_one_reaching_past_it_fails() {
    let mut touching = wedge_through_the_origin();
    post_to_the_top(
        &mut touching,
        circle((-4.0, 15.0), 4.0),
        [-21.0, -5.0, 10.5],
    );
    assert_eq!(errors_of(&touching), vec![]);
    let mut past = wedge_through_the_origin();
    post_to_the_top(&mut past, circle((-3.999, 15.0), 4.0), [-21.0, -5.0, 10.5]);
    assert_eq!(
        errors_of(&past)[0].0,
        WalkError::Profile(ProfileError::Extent(ExtentError::EndFaceCrossesProfile))
    );
}

#[test]
fn a_nearly_level_face_ends_a_far_profile_on_its_plane() {
    let rise = 0.001_f64.to_radians().tan() * 1000.0;
    let mut pd = wedge(
        -1000.0,
        1000.0,
        [(-1000.0, 10.0 - rise), (1000.0, 10.0 + rise)],
    );
    let xy = SketchPlane::World(Plane::XY);
    post_to_the_top(
        &mut pd,
        square(xy, (495.0, 10.0), (505.0, 20.0)),
        [0.0, -5.0, 10.0],
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_on(
        slope_plane([-1000.0, 0.0, 10.0 - rise], [1000.0, 0.0, 10.0 + rise]),
        &post_corners(&built, 0.0),
    );
}

#[test]
fn a_level_face_ends_a_far_profile_flat_at_its_height() {
    let mut pd = wedge(-1000.0, 1000.0, [(-1000.0, 10.0), (1000.0, 10.0)]);
    let xy = SketchPlane::World(Plane::XY);
    post_to_the_top(
        &mut pd,
        square(xy, (495.0, 10.0), (505.0, 20.0)),
        [0.0, -5.0, 10.0],
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let top = post_corners(&built, 0.0);
    assert_eq!(top.len(), 4, "{top:?}");
    assert!(top.iter().all(|c| (c.z - 10.0).abs() < 1e-6), "{top:?}");
}

#[test]
fn a_steep_face_builds_up_to_a_kilometer_away_and_fails_past_it() {
    // The top rises 20 m per mm, so it lies 0.9 km above x = -45 and 1.2 km above x = -60.
    let steep = || wedge(-0.06, -0.01, [(-0.06, 1200.0), (-0.01, 200.0)]);
    let xy = SketchPlane::World(Plane::XY);
    let mut near = steep();
    post_to_the_top(
        &mut near,
        square(xy.clone(), (-45.0, 10.0), (-44.0, 11.0)),
        [-0.035, -5.0, 700.0],
    );
    let built = near.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_on(
        slope_plane([-0.01, 0.0, 200.0], [-0.06, 0.0, 1200.0]),
        &post_corners(&built, 0.0),
    );
    let mut far = steep();
    post_to_the_top(
        &mut far,
        square(xy, (-60.0, 10.0), (-59.0, 11.0)),
        [-0.035, -5.0, 700.0],
    );
    assert_eq!(
        errors_of(&far),
        vec![(
            WalkError::Profile(ProfileError::Extent(ExtentError::EndFaceTooFar)),
            "The plane of the end face meets the profile more than 1 km away. Pick a face nearer the profile, or pick Distance.".into()
        )]
    );
}

#[test]
fn a_steep_face_across_a_wide_profile_says_it_crosses_it() {
    // The top meets XY at x = -0.02 and lies 2 km above x = -100 and below x = 100.
    let mut pd = wedge(-0.06, -0.01, [(-0.06, 1200.0), (-0.01, 200.0)]);
    let xy = SketchPlane::World(Plane::XY);
    post_to_the_top(
        &mut pd,
        square(xy, (-100.0, 10.0), (100.0, 11.0)),
        [-0.035, -5.0, 700.0],
    );
    assert_eq!(
        errors_of(&pd)[0].0,
        WalkError::Profile(ProfileError::Extent(ExtentError::EndFaceCrossesProfile))
    );
}

#[test]
fn a_post_saved_before_ends_flat_where_the_plane_crosses_or_lies_far_from_it() {
    let xy = SketchPlane::World(Plane::XY);
    // The top lies on z = 10 - x / 2, meeting XY at x = 20 inside the profile.
    let mut crossing = wedge(-40.0, -2.0, [(-40.0, 30.0), (-2.0, 11.0)]);
    let profile = square(xy.clone(), (15.0, 10.0), (25.0, 20.0));
    post_to_the_top_as(&mut crossing, profile, [-21.0, -5.0, 20.5], false);
    // The top lies on z = 10 - 20000 x, 1.2 km above the profile.
    let mut far = wedge(-0.06, -0.01, [(-0.06, 1210.0), (-0.01, 210.0)]);
    let profile = square(xy, (-60.0, 10.0), (-59.0, 11.0));
    post_to_the_top_as(&mut far, profile, [-0.035, -5.0, 710.0], false);
    for pd in [crossing, far] {
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let top = post_corners(&built, 0.0);
        assert_eq!(top.len(), 4, "{top:?}");
        assert!(top.iter().all(|c| (c.z - 10.0).abs() < 1e-6), "{top:?}");
    }
}

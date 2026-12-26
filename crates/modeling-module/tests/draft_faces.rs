// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::body::BodyId;
use modeling_module::operation::draft::{DraftFaces, DraftFacesChange};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{
    Plane, PlaneFrame, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData, Step};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{DraftFacesError, PlaneError, WalkError};
use modeling_module::topo::name::{RefSelector, TopoName, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::{Shape, SurfaceType};
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const SKETCH: u128 = 100;
const EXTRUDE: u128 = 200;
const FILLET: u128 = 300;
const SHELL: u128 = 400;
const DRAFT: u128 = 500;

fn extrude(sketch: u128, depth: f64, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        ..Extrude::default()
    })
}

/// A box from the origin to `size`, standing on XY.
fn block(size: [f64; 3]) -> PersistentData {
    let mut pd = PersistentData::default();
    let sketch = rect_sketch(
        SketchPlane::World(Plane::XY),
        10,
        (0.0, 0.0),
        (size[0], size[1]),
    );
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(&mut pd, EXTRUDE, extrude(SKETCH, size[2], ExtrudeMode::Add));
    pd
}

/// A circle about (`x`, `y`) on XY.
fn circle(x: f64, y: f64, radius: f64) -> ModelingOperation {
    let center = Uuid::from_u128(1010);
    ModelingOperation::Sketch(Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(
            center,
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(1011),
            SketchEntity::Circle { center, radius },
        )],
        ..Sketch::default()
    })
}

/// A cylinder about Z standing on XY.
fn cylinder(radius: f64, height: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, circle(0.0, 0.0, radius));
    add(&mut pd, EXTRUDE, extrude(SKETCH, height, ExtrudeMode::Add));
    pd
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

fn face(built: &BuiltModel, at: [f64; 3]) -> TopoRef {
    pick(built, built.shape.faces().map(|f| Shape::from_face(&f)), at)
}

fn edge(built: &BuiltModel, at: [f64; 3]) -> TopoRef {
    pick(built, built.shape.edges().map(|e| Shape::from_edge(&e)), at)
}

/// The names of the faces and edges of the model, in the order of the shape.
fn names(built: &BuiltModel) -> Vec<Option<TopoName>> {
    let faces = built.shape.faces().map(|f| Shape::from_face(&f));
    let edges = built.shape.edges().map(|e| Shape::from_edge(&e));
    faces
        .chain(edges)
        .map(|sub| built.names.name_of(&sub).cloned())
        .collect()
}

/// The faces of the model at `at`, tilted by `degrees` about XY.
fn draft(pd: &PersistentData, at: &[[f64; 3]], degrees: f64) -> DraftFaces {
    let built = pd.build();
    DraftFaces {
        faces: at.iter().map(|at| face(&built, *at)).collect(),
        neutral: Some(SketchPlane::World(Plane::XY)),
        flipped: false,
        angle: degrees.to_radians(),
    }
}

fn with_draft(mut pd: PersistentData, draft: DraftFaces) -> PersistentData {
    add(&mut pd, DRAFT, ModelingOperation::Draft(draft));
    pd
}

fn assert_volume(built: &BuiltModel, expected: f64) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let volume = built.shape.volume();
    assert!(
        (volume - expected).abs() < 1e-6 * expected,
        "{volume} is not {expected}"
    );
}

/// The one error of the build, which left the body as it was.
fn failure(pd: &PersistentData) -> DraftFacesError {
    let built = pd.build();
    let [error] = built.errors.as_slice() else {
        panic!("one error: {:?}", built.errors);
    };
    let WalkError::Draft(error) = &error.error else {
        panic!("a Draft error: {error}");
    };
    *error
}

/// What a side `width` wide and `height` high gives up tilting by `degrees` about its foot.
fn wedge(width: f64, height: f64, degrees: f64) -> f64 {
    0.5 * height * height * degrees.to_radians().tan() * width
}

const SIDE: [f64; 3] = [20.0, 15.0, 5.0];

#[test]
fn a_tilted_side_narrows_the_body_the_way_the_plane_faces() {
    let pd = block([20.0, 30.0, 10.0]);
    let draft = draft(&pd, &[SIDE], 10.0);
    let built = with_draft(pd, draft).build();
    assert_volume(&built, 6000.0 - wedge(30.0, 10.0, 10.0));
}

#[test]
fn flip_widens_the_body_the_way_the_plane_faces() {
    let pd = block([20.0, 30.0, 10.0]);
    let draft = DraftFaces {
        flipped: true,
        ..draft(&pd, &[SIDE], 10.0)
    };
    let built = with_draft(pd, draft).build();
    assert_volume(&built, 6000.0 + wedge(30.0, 10.0, 10.0));
}

#[test]
fn a_flat_face_as_neutral_plane_pulls_out_of_the_body() {
    let pd = block([20.0, 30.0, 10.0]);
    let bottom = face(&pd.build(), [10.0, 15.0, 0.0]);
    let draft = DraftFaces {
        neutral: Some(SketchPlane::Face {
            reference: Box::new(bottom),
            frame_hint: PlaneFrame::new([10.0, 15.0, 0.0], [1.0, 0.0, 0.0]),
        }),
        ..draft(&pd, &[SIDE], 10.0)
    };
    let built = with_draft(pd, draft).build();
    // The bottom faces down, so the body narrows downward and widens above it.
    assert_volume(&built, 6000.0 + wedge(30.0, 10.0, 10.0));
}

#[test]
fn a_step_after_the_draft_keeps_its_picks_when_the_angle_changes() {
    let pd = block([20.0, 30.0, 10.0]);
    let before = pd.build();
    let draft = draft(&pd, &[SIDE], 10.0);
    let side = draft.faces[0].name.clone();
    let mut pd = with_draft(pd, draft);
    let tilted = pd.build();
    assert_eq!(names(&before), names(&tilted));
    assert_eq!(face(&tilted, SIDE).name, side);
    assert_eq!(before.bodies[0].id, tilted.bodies[0].id);
    let inset = 10.0 * 10f64.to_radians().tan();
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet {
            radius: 1.0,
            target: FilletTarget::Edges(vec![edge(&tilted, [20.0 - inset, 15.0, 10.0])]),
            end: None,
            more_sets: Vec::new(),
        }),
    );
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(DRAFT),
        change: ModelingChange::Draft(DraftFacesChange::SetAngle(-5f64.to_radians())),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.shape.faces().count(), 7);
}

/// A block with its four upright edges rounded.
fn rounded_block(radius: f64) -> PersistentData {
    let mut pd = block([20.0, 30.0, 10.0]);
    let built = pd.build();
    let corners = [[0.0, 0.0], [20.0, 0.0], [20.0, 30.0], [0.0, 30.0]];
    let edges = corners
        .iter()
        .map(|[x, y]| edge(&built, [*x, *y, 5.0]))
        .collect();
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet {
            radius,
            target: FilletTarget::Edges(edges),
            end: None,
            more_sets: Vec::new(),
        }),
    );
    pd
}

#[test]
fn the_faces_running_smoothly_on_from_a_side_tilt_with_it() {
    let pd = rounded_block(4.0);
    let draft = draft(&pd, &[SIDE], 5.0);
    let built = with_draft(pd, draft).build();
    // Every section is the bottom one shrunk by `inset`, corner radius included.
    let area = |z: f64| {
        let inset = z * 5f64.to_radians().tan();
        let radius = 4.0 - inset;
        2.0f64
            .mul_add(-inset, 20.0)
            .mul_add(2.0f64.mul_add(-inset, 30.0), -(4.0 - PI) * radius * radius)
    };
    assert_volume(
        &built,
        (4.0f64.mul_add(area(5.0), area(0.0)) + area(10.0)) * 10.0 / 6.0,
    );
}

/// Corners of radius 1 shrink to a point 10 up at 5.7 degrees.
#[test]
fn rounded_corners_tilted_past_their_tip_name_an_angle_that_builds() {
    let pd = rounded_block(1.0);
    let steep = with_draft(pd.clone(), draft(&pd, &[SIDE], 10.0));
    let DraftFacesError::TooSteep { builds } = failure(&steep) else {
        panic!("too steep: {}", failure(&steep));
    };
    assert!((400..571).contains(&builds), "{builds}");
}

/// Adds a box of `size` from `at` as a body of its own, `i` telling the added ones apart.
fn add_body(pd: &mut PersistentData, i: u128, at: (f64, f64), size: [f64; 3]) {
    let corner = (at.0 + size[0], at.1 + size[1]);
    let sketch = rect_sketch(SketchPlane::World(Plane::XY), 1000 * i, at, corner);
    add(pd, SKETCH + i, ModelingOperation::Sketch(sketch));
    add(
        pd,
        EXTRUDE + i,
        extrude(SKETCH + i, size[2], ExtrudeMode::NewBody),
    );
}

#[test]
fn faces_of_two_bodies_tilt_and_a_third_stays() {
    let mut pd = block([20.0, 30.0, 10.0]);
    add_body(&mut pd, 1, (100.0, 0.0), [20.0, 30.0, 10.0]);
    add_body(&mut pd, 2, (200.0, 0.0), [20.0, 30.0, 10.0]);
    let before = pd.build();
    let draft = draft(&pd, &[SIDE, [220.0, 15.0, 5.0]], 10.0);
    let built = with_draft(pd, draft).build();
    assert_volume(&built, 2.0f64.mul_add(-wedge(30.0, 10.0, 10.0), 18000.0));
    assert_eq!(body_ids(&before), body_ids(&built));
    assert!((built.bodies[1].shape.volume() - 6000.0).abs() < 1e-6);
}

fn body_ids(built: &BuiltModel) -> Vec<BodyId> {
    built.bodies.iter().map(|b| b.id.clone()).collect()
}

/// No face of either box stays as it was, so only the names tell what became of the second one.
#[test]
fn every_side_of_two_bodies_tilts_and_both_keep_their_names() {
    let mut pd = block([20.0, 30.0, 10.0]);
    add_body(&mut pd, 1, (100.0, 0.0), [20.0, 30.0, 10.0]);
    let before = pd.build();
    let later = edge(&before, [120.0, 15.0, 10.0]);
    let sides: Vec<[f64; 3]> = [0.0, 100.0]
        .iter()
        .flat_map(|x| {
            [
                [*x, 15.0, 5.0],
                [x + 20.0, 15.0, 5.0],
                [x + 10.0, 0.0, 5.0],
                [x + 10.0, 30.0, 5.0],
            ]
        })
        .collect();
    let draft = draft(&pd, &sides, 10.0);
    let mut pd = with_draft(pd, draft);
    let tilted = pd.build();
    assert_eq!(names(&before), names(&tilted));
    assert_eq!(body_ids(&before), body_ids(&tilted));
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet {
            radius: 1.0,
            target: FilletTarget::Edges(vec![later]),
            end: None,
            more_sets: Vec::new(),
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let faces: Vec<usize> = built
        .bodies
        .iter()
        .map(|b| b.shape.faces().count())
        .collect();
    assert_eq!(faces, [6, 7]);
}

/// A block 10 high with one of its flat faces extruded 10 as a body of its own. Both hold that face.
fn blocks_sharing_a_face(at: [f64; 3]) -> PersistentData {
    let mut pd = block([20.0, 30.0, 10.0]);
    let shared = face(&pd.build(), at);
    let extruded = Extrude {
        extent: ExtrudeExtent::Blind { depth: 10.0 },
        picked_mode: Some(ExtrudeMode::NewBody),
        faces: vec![shared],
        faces_oriented: true,
        ..Extrude::default()
    };
    add(&mut pd, EXTRUDE + 1, ModelingOperation::Extrude(extruded));
    pd
}

/// The faces and edges of each body with their names.
fn named_by_body(built: &BuiltModel) -> Vec<Vec<(Shape, TopoName)>> {
    let name = |sub: Shape| {
        let name = built.names.name_of(&sub).expect("it has a name").clone();
        (sub, name)
    };
    let of = |shape: &Shape| {
        let faces = shape.faces().map(|f| Shape::from_face(&f));
        let edges = shape.edges().map(|e| Shape::from_edge(&e));
        faces.chain(edges).map(name).collect()
    };
    built.bodies.iter().map(|b| of(&b.shape)).collect()
}

/// Tilts `side` by 5 degrees about XY on two bodies sharing the face at `shared` and rounds the edge at
/// `edge_at` of the body `tilted`. Both bodies stay themselves and share a name only on what is still one.
fn assert_told_apart(shared: [f64; 3], side: [f64; 3], tilted: usize, edge_at: [f64; 3]) {
    let pd = blocks_sharing_a_face(shared);
    let before = pd.build();
    assert_eq!(before.bodies.len(), 2);
    let mut pd = with_draft(pd.clone(), draft(&pd, &[side], 5.0));
    let after = pd.build();
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    assert_eq!(body_ids(&before), body_ids(&after));
    let (was, is) = (named_by_body(&before), named_by_body(&after));
    let only_names = |body: &[(Shape, TopoName)]| -> Vec<TopoName> {
        body.iter().map(|(_, name)| name.clone()).collect()
    };
    assert_eq!(only_names(&was[0]), only_names(&is[0]));
    for ((_, was), (sub, now)) in was[1].iter().zip(&is[1]) {
        // Only what the bodies shared gets a name of its own.
        assert!(
            was == now || now.parents == [was.clone()],
            "{was:?}, {now:?}"
        );
        let elsewhere = is[0].iter().find(|(_, name)| name == now);
        assert!(elsewhere.is_none_or(|(s, _)| s.is_same(sub)), "{now:?}");
    }
    let edges = after.bodies[tilted].shape.edges();
    let picked = pick(&after, edges.map(|e| Shape::from_edge(&e)), edge_at);
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet {
            radius: 1.0,
            target: FilletTarget::Edges(vec![picked]),
            end: None,
            more_sets: Vec::new(),
        }),
    );
    let rounded = pd.build();
    assert!(rounded.errors.is_empty(), "{:?}", rounded.errors);
    assert_eq!(body_ids(&before), body_ids(&rounded));
    let faces: Vec<usize> = (rounded.bodies.iter())
        .map(|b| b.shape.faces().count())
        .collect();
    assert_eq!(faces[tilted], 7);
    assert_eq!(faces[1 - tilted], 6);
}

#[test]
fn a_body_extruded_from_the_bottom_of_a_block_tilts_as_itself() {
    let edge = [20.0, 15.0, 0.0];
    assert_told_apart([10.0, 15.0, 0.0], [20.0, 15.0, -5.0], 1, edge);
}

#[test]
fn a_body_extruded_from_the_top_of_a_block_tilts_as_itself() {
    let edge = [20.0 - 10.0 * 5f64.to_radians().tan(), 15.0, 10.0];
    assert_told_apart([10.0, 15.0, 10.0], [20.0, 15.0, 15.0], 1, edge);
}

#[test]
fn a_block_tilts_as_itself_below_a_body_extruded_from_it() {
    let edge = [20.0 - 10.0 * 5f64.to_radians().tan(), 15.0, 10.0];
    assert_told_apart([10.0, 15.0, 10.0], [20.0, 15.0, 5.0], 0, edge);
}

/// A bar of radius 10 cut flat at x = 8, whose flat side leans past the middle and leaves a sliver at the top.
#[test]
fn a_flat_side_leans_past_the_middle_of_a_round_bar() {
    let mut pd = cylinder(10.0, 40.0);
    let cut = rect_sketch(
        SketchPlane::World(Plane::XY),
        2000,
        (8.0, -20.0),
        (20.0, 20.0),
    );
    add(&mut pd, SKETCH + 1, ModelingOperation::Sketch(cut));
    add(
        &mut pd,
        EXTRUDE + 1,
        extrude(SKETCH + 1, 40.0, ExtrudeMode::Subtract),
    );
    let draft = draft(&pd, &[[8.0, 0.0, 20.0]], 22.0);
    let built = with_draft(pd, draft).build();
    // The part of the circle left of a line at x.
    let section = |z: f64| {
        let x = 8.0 - z * 22f64.to_radians().tan();
        100.0 * (PI - (x / 10.0).acos()) + x * (100.0 - x * x).sqrt()
    };
    let steps = 4000;
    let volume: f64 = (0..steps)
        .map(|i| section((f64::from(i) + 0.5) * 40.0 / f64::from(steps)) * 40.0 / f64::from(steps))
        .sum();
    assert_volume(&built, volume);
}

/// The wall of the hole meets the bore and the tilted cone, all round.
#[test]
fn the_outside_of_a_bushing_with_a_cross_hole_tilts() {
    let mut pd = cylinder(10.0, 20.0);
    add(&mut pd, SKETCH + 1, circle(0.0, 0.0, 5.0));
    add(
        &mut pd,
        EXTRUDE + 1,
        extrude(SKETCH + 1, 20.0, ExtrudeMode::Subtract),
    );
    let ModelingOperation::Sketch(across) = circle(0.0, 8.0, 2.0) else {
        unreachable!("a circle is a sketch");
    };
    let across = Sketch {
        plane: SketchPlane::World(Plane::XZ),
        ..across
    };
    add(&mut pd, SKETCH + 2, ModelingOperation::Sketch(across));
    add(
        &mut pd,
        EXTRUDE + 2,
        extrude(SKETCH + 2, 15.0, ExtrudeMode::Subtract),
    );
    let before = pd.build();
    assert!(before.errors.is_empty(), "{:?}", before.errors);
    let outside = before
        .shape
        .faces()
        .find(|f| matches!(f.surface_type(), Some(SurfaceType::Cylinder { radius, .. }) if radius > 9.0))
        .expect("the bushing has an outside");
    let draft = DraftFaces {
        faces: vec![pick(
            &before,
            std::iter::once(Shape::from_face(&outside)),
            [0.0; 3],
        )],
        ..draft(&pd, &[], 3.0)
    };
    let built = with_draft(pd, draft).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid());
    let top = 20.0f64.mul_add(-3f64.to_radians().tan(), 10.0);
    let ring = PI * 20.0 * 10.0f64.mul_add(10.0 + top, top * top) / 3.0 - PI * 25.0 * 20.0;
    // The cross hole takes about 5 mm of its length out of the wall.
    let hole = ring - built.shape.volume();
    assert!((50.0..80.0).contains(&hole), "{hole}");
}

/// The sides of the first body meet at `atan(5 / 20)`, 14 degrees, those of the second one at 5.7.
#[test]
fn a_draft_too_steep_for_two_bodies_names_an_angle_that_builds_for_both() {
    let mut pd = block([10.0, 30.0, 20.0]);
    add_body(&mut pd, 1, (100.0, 0.0), [4.0, 30.0, 20.0]);
    let sides = [
        [0.0, 15.0, 10.0],
        [10.0, 15.0, 10.0],
        [100.0, 15.0, 10.0],
        [104.0, 15.0, 10.0],
    ];
    let steep = with_draft(pd.clone(), draft(&pd, &sides, 40.0));
    let DraftFacesError::TooSteep { builds } = failure(&steep) else {
        panic!("too steep: {}", failure(&steep));
    };
    assert!((400..571).contains(&builds), "{builds}");
    let fits = with_draft(pd.clone(), draft(&pd, &sides, f64::from(builds) / 100.0));
    assert!(fits.build().errors.is_empty());
}

#[test]
fn a_face_that_tilts_at_no_angle_is_named_before_a_steep_body() {
    let mut pd = block([4.0, 30.0, 20.0]);
    add_body(&mut pd, 1, (100.0, 0.0), [20.0, 30.0, 10.0]);
    let picks = [[0.0, 15.0, 10.0], [4.0, 15.0, 10.0], [110.0, 15.0, 10.0]];
    let pd = with_draft(pd.clone(), draft(&pd, &picks, 20.0));
    assert_eq!(failure(&pd), DraftFacesError::Parallel { face: 3 });
}

/// The sides pass through the inner walls, which they share no edge with, at `atan(2 / 18)`, 6.3 degrees.
#[test]
fn sides_tilted_through_the_walls_of_a_shell_name_an_angle_that_builds() {
    let mut pd = block([40.0, 30.0, 20.0]);
    let bottom = face(&pd.build(), [20.0, 15.0, 0.0]);
    add(
        &mut pd,
        SHELL,
        ModelingOperation::Shell(Shell {
            thickness: -2.0,
            faces: vec![bottom],
        }),
    );
    let sides = [
        [0.0, 15.0, 10.0],
        [40.0, 15.0, 10.0],
        [20.0, 0.0, 10.0],
        [20.0, 30.0, 10.0],
    ];
    let steep = with_draft(pd.clone(), draft(&pd, &sides, 10.0));
    let DraftFacesError::TooSteep { builds } = failure(&steep) else {
        panic!("too steep: {}", failure(&steep));
    };
    assert!((400..634).contains(&builds), "{builds}");
    let fits = with_draft(pd.clone(), draft(&pd, &sides, f64::from(builds) / 100.0));
    assert!(fits.build().errors.is_empty());
}

#[test]
fn a_draft_without_a_neutral_plane_changes_nothing() {
    let pd = block([20.0, 30.0, 10.0]);
    let draft = DraftFaces {
        neutral: None,
        ..draft(&pd, &[SIDE], 10.0)
    };
    assert_volume(&with_draft(pd, draft).build(), 6000.0);
}

#[test]
fn a_lost_face_shows_while_the_others_tilt() {
    let pd = block([20.0, 30.0, 10.0]);
    let mut draft = draft(&pd, &[SIDE, [0.0, 15.0, 5.0]], 10.0);
    draft.faces[1].name.step = Uuid::from_u128(999);
    draft.faces[1].fingerprint.centroid = [500.0; 3];
    let pd = with_draft(pd, draft);
    assert_eq!(failure(&pd), DraftFacesError::MissingFace);
    let volume = pd.build().shape.volume();
    assert!((volume - (6000.0 - wedge(30.0, 10.0, 10.0))).abs() < 1e-6);
}

#[test]
fn a_lost_neutral_datum_is_named() {
    let pd = block([20.0, 30.0, 10.0]);
    let draft = DraftFaces {
        neutral: Some(SketchPlane::Datum(Uuid::from_u128(999))),
        ..draft(&pd, &[SIDE], 10.0)
    };
    assert_eq!(
        failure(&with_draft(pd, draft)),
        DraftFacesError::Neutral(PlaneError::MissingDatum)
    );
}

#[test]
fn a_face_parallel_to_the_neutral_plane_is_named_by_its_place() {
    let pd = block([20.0, 30.0, 10.0]);
    let draft = draft(&pd, &[SIDE, [10.0, 15.0, 10.0]], 10.0);
    let pd = with_draft(pd, draft);
    assert_eq!(failure(&pd), DraftFacesError::Parallel { face: 2 });
    assert!((pd.build().shape.volume() - 6000.0).abs() < 1e-6);
}

#[test]
fn a_cylinder_lying_along_the_neutral_plane_can_not_tilt() {
    let pd = cylinder(5.0, 10.0);
    let draft = DraftFaces {
        neutral: Some(SketchPlane::World(Plane::YZ)),
        ..draft(&pd, &[[0.0, 0.0, 5.0]], 10.0)
    };
    assert_eq!(
        failure(&with_draft(pd, draft)),
        DraftFacesError::AxisNotSquare { face: 1 }
    );
}

#[test]
fn a_side_running_into_a_fillet_names_the_chain() {
    let mut pd = block([20.0, 30.0, 10.0]);
    let top = edge(&pd.build(), [20.0, 15.0, 10.0]);
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet {
            radius: 2.0,
            target: FilletTarget::Edges(vec![top]),
            end: None,
            more_sets: Vec::new(),
        }),
    );
    let draft = draft(&pd, &[[20.0, 15.0, 4.0]], 10.0);
    assert_eq!(
        failure(&with_draft(pd, draft)),
        DraftFacesError::Chain { face: 1 }
    );
}

/// Two sides 4 apart and 20 high meet at `atan(2 / 20)`, 5.7 degrees.
#[test]
fn sides_tilted_past_where_they_meet_name_an_angle_that_builds() {
    let pd = block([4.0, 30.0, 20.0]);
    let sides = [[0.0, 15.0, 10.0], [4.0, 15.0, 10.0]];
    let steep = with_draft(pd.clone(), draft(&pd, &sides, 20.0));
    let DraftFacesError::TooSteep { builds } = failure(&steep) else {
        panic!("too steep: {}", failure(&steep));
    };
    assert!((400..571).contains(&builds), "{builds}");
    let fits = with_draft(pd.clone(), draft(&pd, &sides, f64::from(builds) / 100.0));
    assert!(fits.build().errors.is_empty());
}

#[test]
fn a_cylinder_tilted_past_its_tip_fails() {
    let pd = cylinder(5.0, 10.0);
    let side = [0.0, 0.0, 5.0];
    let cone = with_draft(pd.clone(), draft(&pd, &[side], 20.0)).build();
    let top = 10.0f64.mul_add(-20f64.to_radians().tan(), 5.0);
    assert_volume(
        &cone,
        PI * 10.0 * 5.0f64.mul_add(5.0 + top, top * top) / 3.0,
    );
    let steep = with_draft(pd.clone(), draft(&pd, &[side], 40.0));
    assert!(matches!(failure(&steep), DraftFacesError::TooSteep { .. }));
}

/// At 45 degrees the tip lies halfway up and the top comes out as large as it was, turned inside out.
#[test]
fn a_cylinder_tilted_to_twice_its_tip_fails() {
    let pd = cylinder(10.0, 20.0);
    let steep = with_draft(pd.clone(), draft(&pd, &[[0.0, 0.0, 10.0]], 45.0));
    let DraftFacesError::TooSteep { builds } = failure(&steep) else {
        panic!("too steep: {}", failure(&steep));
    };
    assert!((2000..2657).contains(&builds), "{builds}");
}

#[test]
fn a_hole_widens_the_way_the_plane_faces() {
    let mut pd = block([20.0, 30.0, 10.0]);
    add(&mut pd, SKETCH + 1, circle(10.0, 15.0, 3.0));
    add(
        &mut pd,
        EXTRUDE + 1,
        extrude(SKETCH + 1, 10.0, ExtrudeMode::Subtract),
    );
    let draft = draft(&pd, &[[10.0, 15.0, 5.0]], 5.0);
    let built = with_draft(pd, draft).build();
    let top = 10.0f64.mul_add(5f64.to_radians().tan(), 3.0);
    let hole = PI * 10.0 * 3.0f64.mul_add(3.0 + top, top * top) / 3.0;
    assert_volume(&built, 6000.0 - hole);
}

/// The top of the side would pass through the hole, which lies 2 behind it.
#[test]
fn a_side_tilted_into_a_hole_names_an_angle_that_stays_clear_of_it() {
    let mut pd = block([20.0, 30.0, 10.0]);
    add(&mut pd, SKETCH + 1, circle(15.0, 15.0, 3.0));
    add(
        &mut pd,
        EXTRUDE + 1,
        extrude(SKETCH + 1, 10.0, ExtrudeMode::Subtract),
    );
    let steep = with_draft(pd.clone(), draft(&pd, &[SIDE], 20.0));
    let DraftFacesError::TooSteep { builds } = failure(&steep) else {
        panic!("too steep: {}", failure(&steep));
    };
    assert!((800..1131).contains(&builds), "{builds}");
}

/// A cup standing upside down, 10 wide outside and 8 inside, whose outer wall reaches the inner one at `atan(2 / 8)`, 14 degrees.
#[test]
fn a_round_wall_tilts_until_it_reaches_the_hollow_behind_it() {
    let mut pd = cylinder(10.0, 10.0);
    add(&mut pd, SKETCH + 1, circle(0.0, 0.0, 8.0));
    add(
        &mut pd,
        EXTRUDE + 1,
        extrude(SKETCH + 1, 8.0, ExtrudeMode::Subtract),
    );
    let tilted = |degrees: f64| with_draft(pd.clone(), draft(&pd, &[[0.0, 0.0, 5.0]], degrees));
    let top = 10.0f64.mul_add(-5f64.to_radians().tan(), 10.0);
    let outer = PI * 10.0 * 10.0f64.mul_add(10.0 + top, top * top) / 3.0;
    assert_volume(&tilted(5.0).build(), outer - PI * 64.0 * 8.0);
    let DraftFacesError::TooSteep { builds } = failure(&tilted(20.0)) else {
        panic!("too steep: {}", failure(&tilted(20.0)));
    };
    assert!((1000..1404).contains(&builds), "{builds}");
}

/// A block with a hole 4 wide and 10 deep, whose walls meet at 11.3 degrees and turn it inside
/// out beyond, and a Draft tilting those walls by `degrees`.
fn narrowed_hole(degrees: f64) -> (PersistentData, DraftFaces) {
    let mut pd = block([20.0, 30.0, 10.0]);
    let plane = SketchPlane::World(Plane::XY);
    let square = rect_sketch(plane, 1000, (8.0, 13.0), (12.0, 17.0));
    add(&mut pd, SKETCH + 1, ModelingOperation::Sketch(square));
    add(
        &mut pd,
        EXTRUDE + 1,
        extrude(SKETCH + 1, 10.0, ExtrudeMode::Subtract),
    );
    let walls = [
        [8.0, 15.0, 5.0],
        [12.0, 15.0, 5.0],
        [10.0, 13.0, 5.0],
        [10.0, 17.0, 5.0],
    ];
    let draft = draft(&pd, &walls, degrees);
    (pd, draft)
}

#[test]
fn hole_walls_tilted_past_where_they_meet_name_a_negative_angle() {
    let (pd, draft) = narrowed_hole(-30.0);
    let steep = with_draft(pd, draft);
    let DraftFacesError::TooSteep { builds } = failure(&steep) else {
        panic!("too steep: {}", failure(&steep));
    };
    assert!((-1131..=-800).contains(&builds), "{builds}");
}

/// A handle drag skips the slow checks of the kernel.
#[test]
fn a_handle_drag_past_where_the_walls_meet_shows_no_body_turned_inside_out() {
    let (pd, draft) = narrowed_hole(-30.0);
    let session = SessionData {
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(DRAFT),
                name: String::new(),
                operation: ModelingOperation::Draft(draft),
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
        handle_drag: true,
        ..SessionData::default()
    };
    let built = pd.build_session(&session);
    assert_eq!(built.errors.len(), 1, "{:?}", built.errors);
    assert!((built.shape.volume() - 5840.0).abs() < 1e-6);
}

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;
use common::plates::{
    assert_volume, block, filleted, imported, in_pocket, is_round, near, plate, pocketed, refs,
    rod, Files, PLATE,
};
use common::{add, cube, drafting};
use modeling_module::inputs::NoProject;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::thicken::Thicken;
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, HandleAnchor, PersistentData};
use modeling_module::step_error::{Length, ThickenError, WalkError};
use modeling_module::topo::name::{NameTag, TopoRef};
use occara::geom::{Direction, Point};
use occara::shape::{Edge, Face, Loft, Shape, Wire};
use std::f64::consts::PI;
use uuid::Uuid;

const THICKEN: u128 = 2;

/// A rod of radius 20 and height 30 standing at (50, 30).
fn post() -> Shape {
    rod(50.0, 0.0, 20.0, 30.0)
}

/// The volume of a rod of `radius` and height 30.
fn cylinder(radius: f64) -> f64 {
    PI * radius * radius * 30.0
}

/// `solid` imported, with a step thickening the faces `pick` chooses.
fn with_thicken(
    solid: &Shape,
    thickness: f64,
    mode: ExtrudeMode,
    pick: impl Fn(&Face, [f64; 3]) -> bool,
) -> (Files, PersistentData) {
    let (files, mut pd) = imported(solid);
    let faces = refs(&pd.build_with(&files), pick);
    assert!(!faces.is_empty());
    let thicken = Thicken {
        faces,
        thickness,
        mode,
    };
    add(&mut pd, THICKEN, ModelingOperation::Thicken(thicken));
    (files, pd)
}

fn thickened(
    solid: &Shape,
    thickness: f64,
    mode: ExtrudeMode,
    pick: impl Fn(&Face, [f64; 3]) -> bool,
) -> BuiltModel {
    let (files, pd) = with_thicken(solid, thickness, mode, pick);
    pd.build_with(&files)
}

fn round(face: &Face, _: [f64; 3]) -> bool {
    is_round(face)
}

/// Asserts that the step failed with `error` and left the body as it was.
fn assert_refused(built: &BuiltModel, error: ThickenError, volume: f64) {
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    assert_eq!(errors, [&WalkError::Thicken(error)]);
    assert!((built.shape.volume() - volume).abs() < volume * 1e-7);
}

fn warnings(built: &BuiltModel) -> Vec<&str> {
    built.warnings.iter().map(|w| &*w.message).collect()
}

#[test]
fn a_round_side_grows_outward_with_the_body() {
    let built = thickened(&post(), 2.0, ExtrudeMode::Add, round);
    assert_volume(&built, cylinder(22.0));
    assert_eq!(built.shape.solids().len(), 1);
}

#[test]
fn a_half_round_side_grows_by_its_exact_volume() {
    let half = post()
        .subtract(&block([0.0, 30.0, -1.0], [100.0, 60.0, 31.0]))
        .unwrap();
    let built = thickened(&half, 2.0, ExtrudeMode::NewBody, round);
    assert_volume(&built, cylinder(22.0) / 2.0);
    assert_eq!(built.shape.solids().len(), 2);
}

#[test]
fn a_new_body_stays_apart_from_the_one_it_covers() {
    let built = thickened(&post(), 2.0, ExtrudeMode::NewBody, round);
    let mut volumes: Vec<f64> = built.shape.solids().iter().map(Shape::volume).collect();
    volumes.sort_by(f64::total_cmp);
    assert_eq!(volumes.len(), 2);
    assert!((volumes[0] - (cylinder(22.0) - cylinder(20.0))).abs() < 1e-3);
    assert!((volumes[1] - cylinder(20.0)).abs() < 1e-3);
}

#[test]
fn an_inside_wall_cuts_the_body_with_subtract() {
    let built = thickened(&post(), -2.0, ExtrudeMode::Subtract, round);
    assert_volume(&built, cylinder(18.0));
}

#[test]
fn an_inside_wall_adds_nothing_and_says_so() {
    let built = thickened(&post(), -2.0, ExtrudeMode::Add, round);
    assert_volume(&built, cylinder(20.0));
    assert_eq!(
        warnings(&built),
        ["This adds nothing. Pick Subtract to cut it."]
    );
}

#[test]
fn an_outside_wall_removes_nothing_and_names_the_way_in() {
    let built = thickened(&post(), 2.0, ExtrudeMode::Subtract, round);
    assert_volume(&built, cylinder(20.0));
    assert_eq!(
        warnings(&built),
        ["This cut removes nothing. Pick Inside to cut into the body."]
    );
}

#[test]
fn faces_meeting_at_sharp_edges_grow_as_one_piece() {
    let built = thickened(&plate(), 2.0, ExtrudeMode::Add, |_, at| at[2] > 0.1);
    assert_volume(&built, 104.0 * 64.0 * 12.0);
}

#[test]
fn faces_running_smoothly_into_each_other_grow_as_one_piece() {
    let corners = filleted(&plate(), 6.0, |at| near(at[2], 5.0));
    let built = thickened(&corners, 2.0, ExtrudeMode::Add, |_, at| near(at[2], 5.0));
    let gone = (4.0 - PI) * 64.0;
    assert_volume(&built, 10.0 * (104.0 * 64.0 - gone));
}

#[test]
fn faces_without_a_common_edge_become_separate_pieces() {
    let built = thickened(&plate(), 2.0, ExtrudeMode::NewBody, |_, at| {
        near(at[0], 0.0) || near(at[0], 100.0)
    });
    assert_volume(&built, PLATE + 2.0 * 60.0 * 10.0 * 2.0);
    assert_eq!(built.shape.solids().len(), 3);
}

#[test]
fn a_new_body_names_every_face_after_the_picked_ones() {
    let built = thickened(&post(), 2.0, ExtrudeMode::NewBody, round);
    let step = Uuid::from_u128(THICKEN);
    let count = |tag: &NameTag| {
        built
            .shape
            .faces()
            .filter_map(|f| built.names.name_of(&Shape::from_face(&f)))
            .filter(|n| n.step == step && n.tag == *tag)
            .count()
    };
    assert_eq!(count(&NameTag::ThickenBase), 1);
    assert_eq!(count(&NameTag::ThickenOffset), 1);
    assert_eq!(count(&NameTag::ThickenSide), 2);
}

fn outer_rim(built: &BuiltModel) -> TopoRef {
    let around = built.names.neighbors(&built.shape);
    built
        .shape
        .edges()
        .filter(|e| near(e.centroid().unwrap().z(), 30.0))
        .max_by(|a, b| a.length().unwrap().total_cmp(&b.length().unwrap()))
        .map(|e| around.reference(&Shape::from_edge(&e)).unwrap())
        .unwrap()
}

#[test]
fn a_later_step_keeps_its_edge_when_the_thickness_changes() {
    let (files, pd) = with_thicken(&post(), 2.0, ExtrudeMode::NewBody, round);
    let edge = outer_rim(&pd.build_with(&files));
    let (files, mut pd) = with_thicken(&post(), 5.0, ExtrudeMode::NewBody, round);
    let chamfer = Chamfer {
        distance: 1.0,
        target: ChamferTarget::Edges(vec![edge]),
        uneven: None,
    };
    let before = pd.build_with(&files).shape.volume();
    add(&mut pd, 3, ModelingOperation::Chamfer(chamfer));
    // Half a square millimetre turned around the axis, its middle a third of a millimetre inside the rim.
    let gone = 0.5 * 2.0 * PI * (25.0 - 1.0 / 3.0);
    assert_volume(&pd.build_with(&files), before - gone);
}

#[test]
fn a_thickness_up_to_the_radius_or_past_it_is_refused() {
    for thickness in [-20.0, -21.0, -45.0] {
        let built = thickened(&post(), thickness, ExtrudeMode::Subtract, round);
        let error = ThickenError::TooTight(Length::mm(20.0));
        assert_refused(&built, error, cylinder(20.0));
    }
}

#[test]
fn a_ball_is_refused_past_its_radius_and_not_before() {
    let corners = filleted(&plate(), 4.0, |_| true);
    let volume = corners.volume();
    let inside = |thickness| thickened(&corners, thickness, ExtrudeMode::Subtract, |_, _| true);
    let error = ThickenError::TooTight(Length::mm(4.0));
    assert_refused(&inside(-4.5), error, volume);
    let built = inside(-3.0);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // The box of the corner balls' centers grown by the radius that is left.
    let (a, b, c, r) = (92.0, 52.0, 2.0, 1.0);
    let left = a * b * c
        + 2.0 * r * (a * b + b * c + a * c)
        + PI * r * r * (a + b + c)
        + 4.0 / 3.0 * PI * r * r * r;
    assert_volume(&built, left);
}

#[test]
fn a_hole_takes_a_thickness_only_up_to_its_radius() {
    let drilled = plate().subtract(&rod(30.0, -1.0, 5.0, 12.0)).unwrap();
    let volume = 250.0f64.mul_add(-PI, PLATE);
    let built = thickened(&drilled, 6.0, ExtrudeMode::Add, round);
    assert_refused(&built, ThickenError::TooTight(Length::mm(5.0)), volume);
    let built = thickened(&drilled, -6.0, ExtrudeMode::NewBody, round);
    assert_volume(&built, volume + (121.0 - 25.0) * PI * 10.0);
    let built = thickened(&drilled, 2.0, ExtrudeMode::Add, round);
    assert_volume(&built, 90.0f64.mul_add(-PI, PLATE));
}

#[test]
fn a_cone_that_ends_in_a_point_is_refused() {
    let axis = Point::new(50.0, 30.0, 0.0).plane_axis_with(&Direction::z());
    let tip = Shape::cone(&axis, 20.0, 0.0, 30.0).unwrap();
    let volume = tip.volume();
    let built = thickened(&tip, 2.0, ExtrudeMode::Add, round);
    assert_refused(&built, ThickenError::Tip, volume);
    let blunt = Shape::cone(&axis, 20.0, 10.0, 30.0).unwrap();
    let built = thickened(&blunt, 2.0, ExtrudeMode::Add, round);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
}

#[test]
fn walls_that_would_cross_are_refused() {
    let built = thickened(&pocketed(), 11.0, ExtrudeMode::Add, |_, at| {
        in_pocket(at) && at[2] > 5.0
    });
    assert_refused(&built, ThickenError::TooThick, PLATE - 4800.0);
}

/// A plate with a pocket from each side and a web of 2 mm between their floors.
fn webbed() -> Shape {
    let pocket = |z| block([30.0, 20.0, z], [70.0, 40.0, z + 5.0]);
    let upper = plate().subtract(&pocket(6.0)).unwrap();
    upper.subtract(&pocket(-1.0)).unwrap()
}

#[test]
fn picked_faces_that_would_pass_each_other_are_refused() {
    let webbed = webbed();
    let volume = webbed.volume();
    let inside = |thickness| thickened(&webbed, thickness, ExtrudeMode::Subtract, |_, _| true);
    let built = inside(-0.5);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_refused(&inside(-1.5), ThickenError::TooThick, volume);
}

/// A Thicken of all faces of [`webbed`] whose walls pass each other.
fn crossing() -> (Files, PersistentData) {
    with_thicken(&webbed(), -1.5, ExtrudeMode::Subtract, |_, _| true)
}

#[test]
fn a_dragged_thickness_is_checked_for_crossing_walls_on_release() {
    let (files, pd) = crossing();
    let (_, body) = imported(&webbed());
    let mut session = drafting(pd.steps()[1].operation.clone());
    let mut errors = |dragged| -> Vec<WalkError> {
        session.handle_drag = dragged;
        let built = body.build_session_with(&session, &files);
        built.errors.into_iter().map(|e| e.error).collect()
    };
    assert_eq!(errors(true), []);
    assert_eq!(errors(false), [WalkError::Thicken(ThickenError::TooThick)]);
}

#[test]
fn dragging_another_step_leaves_no_crossing_wall_unchecked() {
    let (files, pd) = crossing();
    let mut session = drafting(ModelingOperation::Thicken(Thicken {
        faces: refs(&pd.build_with(&files), |_, at| near(at[0], 0.0)),
        ..Thicken::default()
    }));
    session.handle_drag = true;
    let built = pd.build_session_with(&session, &files);
    assert_refused(&built, ThickenError::TooThick, built.shape.volume());
}

#[test]
fn a_thickness_the_kernel_takes_for_none_is_refused() {
    let volume = post().volume();
    let built = thickened(&post(), 0.001, ExtrudeMode::Add, round);
    assert_volume(&built, cylinder(20.001));
    for thickness in [0.0009, -0.0001, 0.0] {
        let built = thickened(&post(), thickness, ExtrudeMode::Add, round);
        assert_refused(&built, ThickenError::TooThin, volume);
    }
}

#[test]
fn a_tiny_thickness_is_told_too_thick_when_a_smaller_one_works() {
    let slotted = plate()
        .subtract(&block([50.0, -1.0, 4.0], [50.015, 61.0, 12.0]))
        .unwrap();
    let volume = slotted.volume();
    let built = thickened(&slotted, 0.01, ExtrudeMode::Add, |_, at| {
        at[0] > 49.99 && at[0] < 50.02 && at[2] > 1.0
    });
    assert_refused(&built, ThickenError::TooThick, volume);
}

/// A solid lofted through circles around (50, 30), given by radius and height.
fn lofted(rings: &[(f64, f64)]) -> Shape {
    let rings: Vec<Wire> = rings
        .iter()
        .map(|&(radius, z)| {
            let ring = Edge::circle(&Point::new(50.0, 30.0, z), &Direction::z(), radius);
            Wire::new(&[&ring.unwrap()]).unwrap()
        })
        .collect();
    Loft::new_solid()
        .add_wires(&rings.iter().collect::<Vec<_>>())
        .build()
        .unwrap()
}

#[test]
fn a_waist_thinner_than_the_thickness_is_refused() {
    let waisted = lofted(&[(10.0, 0.0), (4.0, 15.0), (10.0, 30.0)]);
    let volume = waisted.volume();
    let inside = |thickness| thickened(&waisted, thickness, ExtrudeMode::Subtract, round);
    let built = inside(-3.5);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let error = ThickenError::TooTight(Length::mm(4.0));
    assert_refused(&inside(-5.0), error, volume);
}

#[test]
fn a_solid_the_kernel_turns_inside_out_is_refused() {
    let bulged = lofted(&[(3.0, 0.0), (20.0, 5.0), (3.0, 10.0)]);
    let volume = bulged.volume();
    // The kernel returns the body inside out, without its new faces, and calls it valid.
    for thickness in [0.8, 1.1] {
        let built = thickened(&bulged, thickness, ExtrudeMode::NewBody, |_, _| true);
        assert_refused(&built, ThickenError::TooThick, volume);
    }
}

/// The volume of a profile turned around the axis, given by radius and height.
fn turned(profile: &[(f64, f64)]) -> f64 {
    let next = profile.iter().cycle().skip(1);
    let twice = profile.iter().zip(next).map(|(a, b)| {
        let cross = a.0.mul_add(b.1, -(b.0 * a.1));
        (a.0 + b.0) * cross
    });
    (PI / 3.0 * twice.sum::<f64>()).abs()
}

#[test]
fn a_cone_on_a_rod_grows_with_it_by_its_exact_volume() {
    let cone = lofted(&[(20.0, 30.0), (10.0, 60.0)]);
    let handle = post().fuse(&cone).unwrap();
    let along = f64::hypot(10.0, 30.0);
    let (out, up) = (30.0 / along, 10.0 / along);
    for thickness in [2.0, -2.0] {
        let built = thickened(&handle, thickness, ExtrudeMode::NewBody, round);
        let edge = 30.0 + thickness * (1.0 - out) / up;
        let grown = turned(&[
            (20.0, 0.0),
            (20.0, 30.0),
            (10.0, 60.0),
            (thickness.mul_add(out, 10.0), thickness.mul_add(up, 60.0)),
            (20.0 + thickness, edge),
            (20.0 + thickness, 0.0),
        ]);
        // The bodies overlap where the walls grow inward.
        let volumes: f64 = built.shape.solids().iter().map(Shape::volume).sum();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!((volumes - handle.volume() - grown).abs() < 1e-3);
    }
}

#[test]
fn round_faces_that_cross_sharply_are_refused() {
    let axis = Point::new(0.0, 30.0, 15.0).plane_axis_with(&Direction::x());
    let across = Shape::cylinder(&axis, 6.0, 100.0).unwrap();
    let crossed = post().subtract(&across).unwrap();
    let volume = crossed.volume();
    let built = thickened(&crossed, 1.0, ExtrudeMode::Add, round);
    assert_refused(&built, ThickenError::Kernel, volume);
}

#[test]
fn a_part_without_a_body_is_refused() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let faces = refs(&pd.build(), |_, at| near(at[2], 1.0));
    let mut empty = PersistentData::default();
    let thicken = Thicken {
        faces,
        ..Thicken::default()
    };
    add(&mut empty, THICKEN, ModelingOperation::Thicken(thicken));
    let built = empty.build_with(&NoProject);
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    assert_eq!(errors, [&WalkError::Thicken(ThickenError::NoBody)]);
}

#[test]
fn the_handle_points_to_the_side_also_when_the_step_fails() {
    for (thickness, side) in [(1.0, 1.0), (-1.0, -1.0), (-30.0, -1.0)] {
        let (files, pd) = imported(&post());
        let thicken = Thicken {
            faces: refs(&pd.build_with(&files), round),
            thickness,
            mode: ExtrudeMode::NewBody,
        };
        let session = drafting(ModelingOperation::Thicken(thicken));
        let built = pd.build_session_with(&session, &files);
        let Some(HandleAnchor::Arrow { origin, direction }) = built.preview.unwrap().handle else {
            panic!("an arrow for {thickness}");
        };
        let out = [(origin[0] - 50.0) / 20.0, (origin[1] - 30.0) / 20.0];
        assert!((out[0].hypot(out[1]) - 1.0).abs() < 1e-6);
        assert!((direction[0] - out[0] * side).abs() < 1e-6);
        assert!((direction[1] - out[1] * side).abs() < 1e-6);
    }
}

#[test]
fn the_changes_between_two_states_reach_the_second() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let to = Thicken {
        faces: refs(&pd.build(), |_, at| near(at[2], 1.0)),
        thickness: -2.5,
        mode: ExtrudeMode::Subtract,
    };
    let mut from = ModelingOperation::Thicken(Thicken::default());
    for change in from.changes_to(&ModelingOperation::Thicken(to.clone())) {
        from.apply_change(change);
    }
    assert_eq!(from, ModelingOperation::Thicken(to));
}

#[test]
fn a_previewed_cover_is_shown_beside_the_body() {
    let (files, pd) = imported(&post());
    let thicken = Thicken {
        faces: refs(&pd.build_with(&files), round),
        thickness: 2.0,
        mode: ExtrudeMode::Add,
    };
    let session = drafting(ModelingOperation::Thicken(thicken));
    let built = pd.build_session_with(&session, &files);
    let added = &built.preview.unwrap().added;
    let cover = cylinder(22.0) - cylinder(20.0);
    assert!((added[0].volume() - cover).abs() < 1e-3);
}

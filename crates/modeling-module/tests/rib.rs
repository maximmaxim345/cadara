// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::rib::{Rib, RibChange, RibSide};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_spline::SplinePoint;
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{
    BuiltModel, HandleAnchor, ModelingTransaction, PersistentData,
};
use modeling_module::session_data::SessionData;
use modeling_module::step_error::{ProfileError, RibError, WalkError};
use modeling_module::tool::StepTool;
use modeling_module::topo::name::{CapSide, NameTag, TopoName};
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::add;

const CURVE: u128 = 500;
const RIB: u128 = 501;

const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

const XZ: SketchPlane = SketchPlane::World(Plane::XZ);

/// Lines through `points` on XZ, closed or open, with point ids from `base` and line ids from `base + 50`.
fn lines(base: u128, points: &[(f64, f64)], closed: bool) -> Sketch {
    let count = points.len() as u128;
    Sketch {
        plane: XZ,
        points: (0..)
            .zip(points)
            .map(|(i, &(x, y))| {
                (
                    id(base + i),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..if closed { count } else { count - 1 })
            .map(|i| {
                (
                    id(base + 50 + i),
                    SketchEntity::Line {
                        start: id(base + i),
                        end: id(base + (i + 1) % count),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    }
}

const fn extrude(sketch: u128, extent: ExtrudeExtent, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch),
        extent,
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    })
}

/// A profile on XZ extruded `depth` along Y, half to each side.
fn add_profile(
    pd: &mut PersistentData,
    step: u128,
    points: &[(f64, f64)],
    depth: f64,
    mode: ExtrudeMode,
) {
    add(
        pd,
        step,
        ModelingOperation::Sketch(lines(step * 100, points, true)),
    );
    add(
        pd,
        step + 1,
        extrude(step, ExtrudeExtent::Symmetric { depth }, mode),
    );
}

/// An L bracket 40 wide: a floor 100 long and 10 thick with a wall 10 thick and 80 high at its end.
fn bracket() -> PersistentData {
    let mut pd = PersistentData::default();
    let corners = [
        (0.0, 0.0),
        (100.0, 0.0),
        (100.0, 10.0),
        (10.0, 10.0),
        (10.0, 80.0),
        (0.0, 80.0),
    ];
    add_profile(&mut pd, 1, &corners, 40.0, ExtrudeMode::Add);
    pd
}

fn circle(plane: SketchPlane, base: u128, radius: f64) -> Sketch {
    Sketch {
        plane,
        points: vec![(
            id(base),
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )],
        entities: vec![(
            id(base + 50),
            SketchEntity::Circle {
                center: id(base),
                radius,
            },
        )],
        ..Sketch::default()
    }
}

/// A round housing 80 across and 40 high with a wall and a floor of 3 and a boss 12 across and 30 high in its middle.
fn round_housing() -> PersistentData {
    round_housing_with_boss(30.0)
}

fn round_housing_with_boss(top: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let floor = SketchPlane::World(Plane::XY).with_offset(3.0);
    for (step, plane, radius, depth, mode) in [
        (
            1,
            SketchPlane::World(Plane::XY),
            40.0,
            40.0,
            ExtrudeMode::Add,
        ),
        (3, floor.clone(), 37.0, 50.0, ExtrudeMode::Subtract),
        (5, floor, 6.0, top - 3.0, ExtrudeMode::Add),
    ] {
        add(
            &mut pd,
            step,
            ModelingOperation::Sketch(circle(plane, step * 100, radius)),
        );
        add(
            &mut pd,
            step + 1,
            extrude(step, ExtrudeExtent::Blind { depth }, mode),
        );
    }
    pd
}

fn rib(sketch: &Sketch) -> Rib {
    Rib {
        curve: CurveChain {
            sketch: id(CURVE),
            curves: sketch.entities.iter().map(|(id, _)| *id).collect(),
        },
        flipped: true,
        side: RibSide::Both,
        thickness: 6.0,
    }
}

fn with_rib(mut pd: PersistentData, sketch: Sketch, rib: Rib) -> PersistentData {
    add(&mut pd, CURVE, ModelingOperation::Sketch(sketch));
    add(&mut pd, RIB, ModelingOperation::Rib(rib));
    pd
}

/// `pd` with a rib 6 thick right of the lines through `points`.
fn ribbed(pd: PersistentData, points: &[(f64, f64)]) -> BuiltModel {
    let sketch = lines(50000, points, false);
    let rib = rib(&sketch);
    with_rib(pd, sketch, rib).build()
}

fn added(before: &PersistentData, after: &BuiltModel) -> f64 {
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    assert_eq!(after.shape.solids().len(), 1);
    assert!(after.shape.is_valid());
    after.shape.volume() - before.build().shape.volume()
}

fn only_error(built: &BuiltModel) -> WalkError {
    let [error] = built.errors.as_slice() else {
        panic!("expected one error, got {:?}", built.errors);
    };
    assert_eq!(error.step, id(RIB));
    error.error.clone()
}

/// What the closed profile `points`, reaching into the body, adds when extruded 6 thick.
fn profile_adds(pd: &PersistentData, points: &[(f64, f64)]) -> f64 {
    let mut with = pd.clone();
    add_profile(&mut with, 600, points, 6.0, ExtrudeMode::Add);
    with.build().shape.volume() - pd.build().shape.volume()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

const GUSSET: f64 = 0.5 * 50.0 * 50.0 * 6.0;

#[test]
fn a_line_on_both_faces_of_a_bracket_fills_its_corner() {
    let built = ribbed(bracket(), &[(10.0, 60.0), (60.0, 10.0)]);
    let volume = added(&bracket(), &built);
    assert!(close(volume, GUSSET), "added {volume}");
}

#[test]
fn a_curve_ending_short_of_the_body_runs_on_to_it() {
    let built = ribbed(bracket(), &[(20.0, 50.0), (50.0, 20.0)]);
    let volume = added(&bracket(), &built);
    assert!(close(volume, GUSSET), "added {volume}");
}

#[test]
fn a_curve_ending_in_the_body_stops_at_its_surface() {
    let built = ribbed(bracket(), &[(5.0, 65.0), (65.0, 5.0)]);
    let volume = added(&bracket(), &built);
    assert!(close(volume, GUSSET), "added {volume}");
    assert!(built.notes.is_empty(), "{:?}", built.notes);
}

#[test]
fn a_curve_running_through_the_walls_leaves_out_what_lies_behind_them() {
    let built = ribbed(bracket(), &[(-10.0, 80.0), (80.0, -10.0)]);
    let volume = added(&bracket(), &built);
    assert!(close(volume, GUSSET), "added {volume}");
    let [note] = built.notes.as_slice() else {
        panic!("expected one note, got {:?}", built.notes);
    };
    assert_eq!(
        note.message,
        "Part of the curve has no body behind it, so the rib leaves it out."
    );
}

#[test]
fn a_curve_with_a_corner_makes_one_rib() {
    let built = ribbed(bracket(), &[(20.0, 60.0), (40.0, 60.0), (40.0, 20.0)]);
    let volume = added(&bracket(), &built);
    assert!(close(volume, 30.0 * 50.0 * 6.0), "added {volume}");
}

/// A point of the circle of 50 about (60, 60), which touches both inner faces of the bracket.
fn on_the_circle(degrees: f64) -> Point2D {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Point2D::new(50.0f64.mul_add(cos, 60.0), 50.0f64.mul_add(sin, 60.0))
}

/// Joined arcs of that circle from each of `degrees` to the next. Counterclockwise about their
/// center, they have the corner of the bracket on their right.
fn arcs(degrees: &[f64]) -> Sketch {
    let ends = degrees.iter().map(|d| on_the_circle(*d));
    Sketch {
        plane: XZ,
        points: (0..)
            .zip([Point2D::new(60.0, 60.0)].into_iter().chain(ends))
            .map(|(i, pos)| (id(50000 + i), SketchPoint { pos, fixed: false }))
            .collect(),
        entities: (1..degrees.len() as u128)
            .map(|i| {
                (
                    id(50050 + i),
                    SketchEntity::Arc {
                        center: id(50000),
                        start: id(50000 + i),
                        end: id(50001 + i),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    }
}

#[test]
fn an_arc_runs_on_along_its_tangents() {
    let at = on_the_circle;
    // Its ends stop 10 degrees short of the faces.
    let sketch = arcs(&[190.0, 260.0]);
    let rib = rib(&sketch);
    let built = with_rib(bracket(), sketch, rib).build();
    let volume = added(&bracket(), &built);
    // From the arc's end the tangent runs on to the wall, where it meets it off the arc.
    let mut outline: Vec<(f64, f64)> = (0..=700)
        .map(|i| at(f64::from(i).mul_add(0.1, 190.0)))
        .map(|p| (p.x, p.y))
        .collect();
    let tangent = 10f64.to_radians().tan();
    let (first, last) = (outline[0], outline[700]);
    outline.insert(0, (10.0, (first.0 - 10.0).mul_add(1.0 / tangent, first.1)));
    outline.push(((last.1 - 10.0).mul_add(1.0 / tangent, last.0), 10.0));
    outline.push((10.0, 10.0));
    let area = outline
        .iter()
        .zip(outline.iter().cycle().skip(1))
        .map(|(a, b)| a.0.mul_add(b.1, -(b.0 * a.1)))
        .sum::<f64>()
        .abs()
        / 2.0;
    assert!(
        (volume - area * 6.0).abs() < 0.1,
        "added {volume}, expected {}",
        area * 6.0
    );
}

#[test]
fn a_rib_meets_a_round_boss_and_a_curved_wall() {
    let built = ribbed(round_housing(), &[(10.0, 28.0), (30.0, 20.0)]);
    let volume = added(&round_housing(), &built);
    let slope = |x: f64| (x - 10.0).mul_add(-0.4, 28.0);
    let expected = profile_adds(
        &round_housing(),
        &[
            (5.1, 1.0),
            (38.0, 1.0),
            (38.0, slope(38.0)),
            (5.1, slope(5.1)),
        ],
    );
    assert!(
        close(volume, expected),
        "added {volume}, expected {expected}"
    );
}

#[test]
fn the_thickness_goes_to_the_picked_side() {
    let sketch = lines(50000, &[(10.0, 60.0), (60.0, 10.0)], false);
    // The normal of XZ points along -Y.
    for (side, low, high) in [
        (RibSide::Both, -3.0, 3.0),
        (RibSide::One, -6.0, 0.0),
        (RibSide::Other, 0.0, 6.0),
    ] {
        let rib = Rib {
            side,
            ..rib(&sketch)
        };
        let built = with_rib(bracket(), sketch.clone(), rib).build();
        let flanks: Vec<f64> = named(&built, |tag| matches!(tag, NameTag::RibFlank { .. }))
            .iter()
            .map(|(_, face)| face.bounding_box().unwrap().0[1])
            .collect();
        for wanted in [low, high] {
            assert!(
                flanks.iter().any(|y| (y - wanted).abs() < 1e-3),
                "{side:?} makes {flanks:?}"
            );
        }
    }
}

#[test]
fn a_rib_flush_with_the_side_of_the_body_joins_it() {
    let sketch = Sketch {
        plane: XZ.with_offset(20.0),
        ..lines(50000, &[(10.0, 60.0), (60.0, 10.0)], false)
    };
    let rib = Rib {
        side: RibSide::Other,
        ..rib(&sketch)
    };
    let built = with_rib(bracket(), sketch, rib).build();
    let volume = added(&bracket(), &built);
    assert!(close(volume, GUSSET), "added {volume}");
}

#[test]
fn a_rib_joins_the_bodies_it_meets() {
    let mut pd = PersistentData::default();
    let floor = [(0.0, 0.0), (100.0, 0.0), (100.0, 10.0), (0.0, 10.0)];
    let wall = [(0.0, 10.0), (10.0, 10.0), (10.0, 80.0), (0.0, 80.0)];
    add_profile(&mut pd, 1, &floor, 40.0, ExtrudeMode::Add);
    add_profile(&mut pd, 3, &wall, 40.0, ExtrudeMode::NewBody);
    assert_eq!(pd.build().bodies.len(), 2);
    let built = ribbed(pd, &[(20.0, 50.0), (50.0, 20.0)]);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 1);
}

#[test]
fn a_rib_on_the_wrong_side_names_flip() {
    let sketch = lines(50000, &[(20.0, 50.0), (50.0, 20.0)], false);
    let rib = Rib {
        flipped: false,
        ..rib(&sketch)
    };
    let built = with_rib(bracket(), sketch, rib).build();
    assert_eq!(only_error(&built), RibError::OtherSide.into());
}

#[test]
fn a_curve_past_the_body_names_its_end() {
    let built = ribbed(bracket(), &[(20.0, 100.0), (90.0, 90.0)]);
    assert_eq!(only_error(&built), RibError::EndPastBody.into());
}

#[test]
fn a_curve_between_two_posts_has_nothing_to_grow_to() {
    let mut pd = PersistentData::default();
    for (step, x) in [(1, 0.0), (3, 50.0)] {
        let post = [(x, 0.0), (x + 10.0, 0.0), (x + 10.0, 40.0), (x, 40.0)];
        add_profile(&mut pd, step, &post, 40.0, ExtrudeMode::Add);
    }
    let built = ribbed(pd, &[(20.0, 20.0), (40.0, 20.0)]);
    assert_eq!(only_error(&built), RibError::Open.into());
}

#[test]
fn a_rib_thicker_than_the_body_names_the_thickness() {
    let sketch = lines(50000, &[(20.0, 50.0), (50.0, 20.0)], false);
    let rib = Rib {
        thickness: 41.0,
        ..rib(&sketch)
    };
    let built = with_rib(bracket(), sketch, rib).build();
    assert_eq!(only_error(&built), RibError::TooThick.into());
}

#[test]
fn a_rib_thicker_than_the_boss_it_ends_in_names_the_thickness() {
    // Level, so the housing's far wall would close what runs on around the boss.
    for height in [20.0, 30.0] {
        let sketch = lines(50000, &[(10.0, height), (30.0, height)], false);
        for (side, thickness) in [
            (RibSide::Both, 14.0),
            (RibSide::One, 7.0),
            (RibSide::Other, 7.0),
        ] {
            let rib = Rib {
                side,
                thickness,
                ..rib(&sketch)
            };
            let built = with_rib(round_housing(), sketch.clone(), rib).build();
            assert_eq!(only_error(&built), RibError::TooThick.into(), "{side:?}");
        }
    }
}

#[test]
fn a_rib_fills_what_lies_behind_a_bar_it_runs_under() {
    let mut pd = PersistentData::default();
    let channel = [
        (0.0, 0.0),
        (100.0, 0.0),
        (100.0, 80.0),
        (90.0, 80.0),
        (90.0, 10.0),
        (10.0, 10.0),
        (10.0, 80.0),
        (0.0, 80.0),
    ];
    let bar = [(30.0, 40.0), (54.0, 40.0), (54.0, 50.0), (30.0, 50.0)];
    add_profile(&mut pd, 1, &channel, 40.0, ExtrudeMode::Add);
    add_profile(&mut pd, 10, &bar, 40.0, ExtrudeMode::Add);
    // The end at the bar runs through it to the far wall, but the rib reaches there under the bar.
    let built = ribbed(pd.clone(), &[(54.0, 45.0), (90.0, 45.0)]);
    let volume = added(&pd, &built);
    assert!(
        close(volume, (80.0 * 35.0 - 24.0 * 5.0) * 6.0),
        "added {volume}"
    );
}

#[test]
fn a_rib_as_thick_as_the_body_is_wide_joins_it() {
    let sketch = lines(50000, &[(20.0, 50.0), (50.0, 20.0)], false);
    let wide = Rib {
        thickness: 40.0,
        ..rib(&sketch)
    };
    let volume = added(&bracket(), &with_rib(bracket(), sketch, wide).build());
    assert!(close(volume, GUSSET * 40.0 / 6.0), "added {volume}");
}

#[test]
fn a_rib_as_thick_as_a_boss_joins_it() {
    let sketch = lines(50000, &[(10.0, 20.0), (30.0, 20.0)], false);
    for (side, thickness) in [(RibSide::Both, 12.0), (RibSide::One, 6.0)] {
        let rib = Rib {
            side,
            thickness,
            ..rib(&sketch)
        };
        let volume = added(
            &round_housing(),
            &with_rib(round_housing(), sketch.clone(), rib).build(),
        );
        // Under the line between the boss's circle and the housing's, 17 high.
        let reach = |radius: f64, y: f64| {
            0.5f64.mul_add(
                y * radius.mul_add(radius, -(y * y)).sqrt(),
                0.5 * radius * radius * (y / radius).asin(),
            )
        };
        let expected = 17.0 * (reach(37.0, 6.0) - reach(6.0, 6.0)) * thickness / 6.0;
        assert!(
            (volume - expected).abs() < 1e-2,
            "{side:?} adds {volume}, expected {expected}"
        );
    }
}

#[test]
fn a_line_from_the_edge_of_the_wall_to_the_edge_of_the_floor_makes_the_whole_gusset() {
    let built = ribbed(bracket(), &[(10.0, 80.0), (100.0, 10.0)]);
    let volume = added(&bracket(), &built);
    assert!(close(volume, 0.5 * 90.0 * 70.0 * 6.0), "added {volume}");
}

#[test]
fn a_line_flush_with_the_top_of_a_boss_and_a_wall_joins_both() {
    let housing = round_housing_with_boss(40.0);
    let built = ribbed(housing.clone(), &[(10.0, 40.0), (30.0, 40.0)]);
    let volume = added(&housing, &built);
    let expected = profile_adds(
        &housing,
        &[(5.1, 1.0), (38.0, 1.0), (38.0, 40.0), (5.1, 40.0)],
    );
    assert!(
        close(volume, expected),
        "added {volume}, expected {expected}"
    );
}

#[test]
fn a_curve_in_the_body_adds_nothing() {
    let built = ribbed(bracket(), &[(20.0, 5.0), (60.0, 5.0)]);
    assert_eq!(only_error(&built), RibError::InsideBody.into());
}

#[test]
fn a_curve_that_crosses_itself_is_refused() {
    let built = ribbed(
        bracket(),
        &[(20.0, 60.0), (60.0, 20.0), (60.0, 60.0), (20.0, 20.0)],
    );
    assert_eq!(only_error(&built), RibError::MeetsItself.into());
}

#[test]
fn a_curve_whose_ends_cross_before_the_body_is_refused() {
    let mut pd = PersistentData::default();
    let post = [(0.0, 0.0), (10.0, 0.0), (10.0, 80.0), (0.0, 80.0)];
    add_profile(&mut pd, 1, &post, 40.0, ExtrudeMode::Add);
    // Both ends slope toward (30, 40), in front of the post.
    let built = ribbed(
        pd.clone(),
        &[(40.0, 50.0), (60.0, 70.0), (60.0, 10.0), (40.0, 30.0)],
    );
    assert_eq!(only_error(&built), RibError::EndsCross.into());
    // Toward (-20, 40), behind it, they reach the post first.
    let built = ribbed(
        pd.clone(),
        &[
            (40.0, 60.0),
            (60.0, 60.0 + 20.0 / 3.0),
            (60.0, 40.0 - 80.0 / 3.0),
            (40.0, 20.0),
        ],
    );
    let volume = added(&pd, &built);
    let expected = profile_adds(
        &pd,
        &[
            (5.0, 40.0 + 25.0 / 3.0),
            (60.0, 40.0 + 80.0 / 3.0),
            (60.0, 40.0 - 80.0 / 3.0),
            (5.0, 40.0 - 25.0 / 3.0),
        ],
    );
    assert!(
        close(volume, expected),
        "added {volume}, expected {expected}"
    );
}

#[test]
fn a_curve_an_end_runs_across_again_behind_the_body_names_what_to_turn() {
    let mut pd = PersistentData::default();
    let post = [(0.0, 0.0), (10.0, 0.0), (10.0, 80.0), (0.0, 80.0)];
    add_profile(&mut pd, 1, &post, 40.0, ExtrudeMode::Add);
    // A hoop over the post, counterclockwise from its right face to its left one.
    let hoop = |right: [f64; 2], left: [f64; 2]| {
        let points = [
            (10.0, right[0]),
            (30.0, right[1]),
            (30.0, 100.0),
            (-20.0, 100.0),
            (-20.0, left[1]),
            (0.0, left[0]),
        ];
        let sketch = lines(50000, &points, false);
        let rib = Rib {
            flipped: false,
            ..rib(&sketch)
        };
        with_rib(pd.clone(), sketch, rib).build()
    };
    let built = hoop([60.0, 60.0], [40.0, 40.0]);
    assert_eq!(only_error(&built), RibError::EndMeetsCurve.into());
    // As the message says, ends that point at each other build.
    let volume = added(&pd, &hoop([60.0, 60.0], [60.0, 60.0]));
    assert!(
        close(volume, 6.0 * (50.0 * 40.0 - 10.0 * 20.0)),
        "added {volume}"
    );
    let volume = added(&pd, &hoop([60.0, 70.0], [56.0, 50.0]));
    let right = 20.0 * (40.0 + 30.0) / 2.0;
    let left = 20.0 * (44.0 + 50.0) / 2.0;
    assert!(
        close(volume, 6.0 * (right + left + 10.0 * 20.0)),
        "added {volume}"
    );
}

#[test]
fn curves_that_form_no_open_chain_are_refused() {
    let closed = lines(50000, &[(20.0, 20.0), (50.0, 20.0), (20.0, 50.0)], true);
    let mut apart = lines(
        50000,
        &[(20.0, 50.0), (30.0, 40.0), (40.0, 30.0), (50.0, 20.0)],
        false,
    );
    apart.entities.remove(1);
    for (sketch, error) in [(closed, RibError::Closed), (apart, RibError::Gap)] {
        let rib = rib(&sketch);
        let built = with_rib(bracket(), sketch, rib).build();
        assert_eq!(only_error(&built), error.into());
    }
}

#[test]
fn a_spline_among_the_curves_is_refused_by_its_name() {
    let mut mixed = lines(50000, &[(20.0, 60.0), (20.0, 50.0), (50.0, 20.0)], false);
    let through = [50001, 50002].map(|point| SplinePoint::new(id(point)));
    mixed.entities[1].1 = SketchEntity::Spline {
        through: through.to_vec(),
        closed: false,
    };
    let mut alone = mixed.clone();
    alone.entities.remove(0);
    for sketch in [mixed, alone] {
        let rib = rib(&sketch);
        let built = with_rib(bracket(), sketch, rib).build();
        assert_eq!(only_error(&built), RibError::Spline.into());
    }
}

#[test]
fn a_rib_without_a_body_asks_for_one() {
    let built = ribbed(PersistentData::default(), &[(20.0, 50.0), (50.0, 20.0)]);
    assert_eq!(only_error(&built), RibError::NoBody.into());
}

#[test]
fn a_deleted_curve_asks_to_pick_again() {
    let sketch = lines(50000, &[(20.0, 50.0), (50.0, 20.0)], false);
    let mut gone = rib(&sketch);
    gone.curve.curves = vec![id(9)];
    let built = with_rib(bracket(), sketch, gone).build();
    assert_eq!(only_error(&built), ProfileError::MissingRibCurve.into());
}

fn named(built: &BuiltModel, wanted: impl Fn(&NameTag) -> bool) -> Vec<(TopoName, Shape)> {
    built
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .filter_map(|face| Some((built.names.name_of(&face)?.clone(), face)))
        .filter(|(name, _)| wanted(&name.tag))
        .collect()
}

#[test]
fn a_rib_names_its_free_faces() {
    let built = ribbed(bracket(), &[(20.0, 60.0), (40.0, 60.0), (40.0, 20.0)]);
    let mut tags: Vec<NameTag> = named(&built, |_| true)
        .into_iter()
        .filter(|(name, _)| name.step == id(RIB))
        .map(|(name, _)| name.tag)
        .collect();
    tags.sort();
    // The ends run on straight, so they are part of the faces along the lines.
    let mut expected = vec![
        NameTag::RibEdge { entity: id(50050) },
        NameTag::RibEdge { entity: id(50051) },
        NameTag::RibFlank {
            side: CapSide::Start,
        },
        NameTag::RibFlank { side: CapSide::End },
    ];
    expected.sort();
    assert_eq!(tags, expected);
}

#[test]
fn a_rib_names_the_faces_its_ends_run_on_along_from_the_start_of_its_first_curve() {
    let whole = arcs(&[190.0, 260.0]);
    let split = arcs(&[190.0, 225.0, 260.0]);
    let mut second_first = split.clone();
    second_first.entities.reverse();
    for sketch in [whole, split, second_first] {
        let rib = rib(&sketch);
        let built = with_rib(bracket(), sketch, rib).build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        for (side, axis) in [(CapSide::Start, 0), (CapSide::End, 2)] {
            let faces = named(&built, |tag| *tag == NameTag::RibEnd { side });
            let [(_, face)] = faces.as_slice() else {
                panic!("one face runs on from the {side:?}, got {}", faces.len());
            };
            // The arcs run from the wall at x = 10 to the floor at z = 10.
            let low = face.bounding_box().unwrap().0;
            assert!((low[axis] - 10.0).abs() < 1e-3, "{side:?} lies at {low:?}");
            assert!(low[2 - axis] > 40.0, "{side:?} lies at {low:?}");
        }
    }
}

#[test]
fn the_side_of_a_chain_is_that_of_its_first_curve_as_drawn() {
    // From the free end near the wall to the joint and on to the free end near the floor.
    let toward = lines(50000, &[(20.0, 60.0), (40.0, 60.0), (40.0, 20.0)], false);
    let mut away = toward.clone();
    let SketchEntity::Line { start, end } = &mut away.entities[0].1 else {
        panic!("a line");
    };
    std::mem::swap(start, end);
    for (sketch, right) in [(toward, true), (away, false)] {
        let on = |flipped| {
            let rib = Rib {
                flipped,
                ..rib(&sketch)
            };
            with_rib(bracket(), sketch.clone(), rib).build()
        };
        let volume = added(&bracket(), &on(right));
        assert!(close(volume, 30.0 * 50.0 * 6.0), "added {volume}");
        assert_eq!(only_error(&on(!right)), RibError::OtherSide.into());
    }
}

#[test]
fn a_fillet_on_a_rib_follows_its_thickness() {
    let sketch = lines(50000, &[(20.0, 50.0), (50.0, 20.0)], false);
    let rib = rib(&sketch);
    let mut pd = with_rib(bracket(), sketch, rib);
    let built = pd.build();
    let free = named(&built, |tag| matches!(tag, NameTag::RibEdge { .. }));
    let flank = named(&built, |tag| {
        *tag == NameTag::RibFlank {
            side: CapSide::Start,
        }
    });
    let edge = free[0]
        .1
        .edges()
        .map(|edge| Shape::from_edge(&edge))
        .find(|edge| {
            flank[0]
                .1
                .edges()
                .any(|e| Shape::from_edge(&e).is_same(edge))
        })
        .expect("the free face meets the flank");
    let reference = built.names.reference(&edge, &built.shape).unwrap();
    add(
        &mut pd,
        600,
        ModelingOperation::Fillet(Fillet {
            radius: 1.0,
            target: FilletTarget::Edges(vec![reference]),
            end: None,
            more_sets: Vec::new(),
        }),
    );
    assert!(pd.build().errors.is_empty(), "{:?}", pd.build().errors);
    pd.apply(ModelingTransaction::Edit {
        step_id: id(RIB),
        change: ModelingChange::Rib(RibChange::SetThickness(10.0)),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
}

#[test]
fn a_rib_repeats_in_a_pattern() {
    let sketch = Sketch {
        plane: XZ.with_offset(10.0),
        ..lines(50000, &[(20.0, 50.0), (50.0, 20.0)], false)
    };
    let rib = rib(&sketch);
    let mut pd = with_rib(bracket(), sketch, rib);
    add(
        &mut pd,
        600,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![id(RIB)]),
            direction: Axis::world(WorldAxis::Y),
            count: 2,
            spacing: 20.0,
            second: None,
        }),
    );
    let volume = added(&bracket(), &pd.build());
    assert!(close(volume, 2.0 * GUSSET), "added {volume}");
}

#[test]
fn the_thickness_takes_a_parameter() {
    let sketch = lines(50000, &[(20.0, 50.0), (50.0, 20.0)], false);
    let rib = rib(&sketch);
    let mut pd = with_rib(bracket(), sketch, rib);
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "web", "12 mm",
    )));
    pd.apply(ModelingTransaction::SetExpression {
        step_id: id(RIB),
        input: Input::Number(Number::Thickness),
        expression: Some(Expression::new("web", Units::default())),
        settled: None,
    });
    let volume = added(&bracket(), &pd.build());
    assert!(close(volume, 2.0 * GUSSET), "added {volume}");
}

#[test]
fn the_nearer_side_of_the_body_is_found() {
    for (points, right) in [
        ([(20.0, 50.0), (50.0, 20.0)], Some(true)),
        ([(50.0, 20.0), (20.0, 50.0)], Some(false)),
        // On the wall's face, with the body only behind it.
        ([(10.0, 30.0), (10.0, 60.0)], None),
        ([(200.0, 300.0), (300.0, 300.0)], None),
    ] {
        let mut pd = bracket();
        let sketch = lines(50000, &points, false);
        let curve = rib(&sketch).curve;
        add(&mut pd, CURVE, ModelingOperation::Sketch(sketch));
        assert_eq!(pd.build().rib_grows_right(&curve), right, "{points:?}");
    }
}

#[test]
fn a_previewed_rib_stays_out_of_the_body_and_hands_out_its_thickness() {
    let mut pd = bracket();
    let sketch = lines(50000, &[(20.0, 50.0), (50.0, 20.0)], false);
    let operation = ModelingOperation::Rib(Rib {
        side: RibSide::One,
        ..rib(&sketch)
    });
    add(&mut pd, CURVE, ModelingOperation::Sketch(sketch));
    let session = SessionData {
        draft: Some(StepTool::new_draft(
            id(RIB),
            "Rib 1".into(),
            operation,
            None,
            None,
        )),
        ..SessionData::default()
    };
    let built = pd.build_session(&session);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(close(
        built.shape.volume(),
        bracket().build().shape.volume()
    ));
    let preview = built.preview.expect("the draft shows a preview");
    assert!(close(preview.added.iter().map(Shape::volume).sum(), GUSSET));
    assert_eq!(
        preview.handle,
        Some(HandleAnchor::Arrow {
            origin: [35.0, 0.0, 35.0],
            direction: [0.0, -1.0, 0.0],
        })
    );
}

#[test]
fn every_field_of_a_rib_changes_on_its_own() {
    let from = Rib::default();
    let to = Rib {
        curve: CurveChain {
            sketch: id(1),
            curves: vec![id(2)],
        },
        flipped: true,
        side: RibSide::Other,
        thickness: 3.5,
    };
    let changes = from.changes_to(&to);
    assert_eq!(changes.len(), 4);
    let mut changed = from;
    for change in changes {
        changed.apply_change(change);
    }
    assert_eq!(changed, to);
}

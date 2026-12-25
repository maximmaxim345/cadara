//! Hollow bodies made into sheets by the Convert to sheet step.
// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::convert_to_sheet::{ConvertToSheet, ConvertToSheetChange};
use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::flange::{Flange, FlangePosition};
use modeling_module::operation::sketch::Plane;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::snap::FaceNormal;
use modeling_module::step_error::{BendRefusal, ConvertError, Length, PickedEdge, WalkError};
use modeling_module::topo::name::{NameTag, TopoRef};
use module::DataSection;
use nalgebra::Vector3;
use occara::shape::{Edge, Face, Shape};
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI};
use uuid::Uuid;

mod common;
use common::hollow::{
    add, assert_sound, boxed, converted, cut, dented, edge_at, extrude, face_to, inward, propose,
    reference, shapes, sheet, shell, solid, tub, with, BACK, CONVERT, DOWN, FRONT, GAP, RADIUS,
    RECT, REFLEX, RELIEF, RIGHT, SIZE, T, UP,
};

#[track_caller]
fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-6 * expected.abs().max(1.0),
        "{actual} is not {expected}"
    );
}

/// What the part held before the step and why it was refused, checked to leave the body alone.
#[track_caller]
fn refusal(pd: PersistentData, convert: ConvertToSheet) -> ConvertError {
    let before = pd.build().shape.volume();
    let built = with(pd, convert).build();
    assert_close(built.shape.volume(), before);
    assert_eq!(built.errors.len(), 1, "{:?}", built.errors);
    match &built.errors[0].error {
        WalkError::ConvertToSheet(error) => *error,
        other => panic!("{other}"),
    }
}

#[track_caller]
fn assert_refused(pd: PersistentData, out: [f64; 3], error: ConvertError) {
    let convert = converted(&pd, out);
    assert_eq!(refusal(pd, convert), error);
}

/// The section of a bend by 90 degrees less that of the walls it takes the place of.
fn bend_gain(radius: f64) -> f64 {
    let bend = PI / 4.0 * ((radius + T).powi(2) - radius.powi(2));
    bend - ((radius + T).powi(2) - radius.powi(2))
}

#[test]
fn every_shape_becomes_one_sound_sheet() {
    for (name, pd) in shapes() {
        let built = sheet(pd, DOWN).build();
        println!("{name}: {}", built.shape.volume());
        assert_sound(&built);
    }
}

#[test]
fn a_box_becomes_the_tray_flush_flanges_on_a_plate_make() {
    let built = sheet(boxed(&[UP]), DOWN).build();
    assert_sound(&built);

    let mut plate = solid(Plane::XY, &RECT, T);
    let flat = plate.build();
    let edges = face_to(&flat, UP).edges();
    let edges = edges.map(|edge| reference(&flat, &Shape::from_edge(&edge)));
    let flange = Flange {
        edges: edges.collect(),
        length: SIZE[2],
        bend_radius: RADIUS,
        gap: GAP,
        position: FlangePosition::Flush,
        ..Flange::default()
    };
    add(&mut plate, 30, ModelingOperation::Flange(flange));
    let tray = plate.build();
    assert_sound(&tray);
    assert_close(built.shape.volume(), tray.shape.volume());
    let (min, max) = built.shape.bounding_box().expect("it has a size");
    for axis in 0..3 {
        assert!(min[axis].abs() < 1e-6 && (max[axis] - SIZE[axis]).abs() < 1e-6);
    }
}

#[test]
fn walls_that_meet_nothing_at_their_ends_bend_over_the_whole_edge() {
    let [x, y, z] = SIZE;
    for radius in [0.1, 2.0, 7.5] {
        let pd = boxed(&[UP, FRONT, BACK]);
        let convert = ConvertToSheet {
            bend_radius: radius,
            ..converted(&pd, DOWN)
        };
        let built = with(pd, convert).build();
        assert_sound(&built);
        let section = x.mul_add(T, 2.0 * (z - T) * T) + 2.0 * bend_gain(radius);
        assert_close(built.shape.volume(), section * y);
    }
}

#[test]
fn every_wall_can_stay_in_place() {
    for (pd, outs) in [
        (boxed(&[UP]), vec![DOWN, FRONT, RIGHT]),
        (boxed(&[FRONT]), vec![DOWN, UP, BACK, RIGHT]),
    ] {
        for out in outs {
            assert_sound(&sheet(pd.clone(), out).build());
        }
    }
}

#[test]
fn an_inner_face_stands_for_its_wall() {
    let pd = boxed(&[UP]);
    let built = pd.build();
    let floor = inner_floor(&built);
    let bends = built
        .hollow_sheet(&floor)
        .expect("it has walls")
        .proposed(&ConvertToSheet::default());
    let inner = ConvertToSheet {
        face: Some(floor),
        bends,
        ..converted(&pd, DOWN)
    };
    let inner = with(pd.clone(), inner).build();
    assert_sound(&inner);
    assert_close(inner.shape.volume(), sheet(pd, DOWN).build().shape.volume());
}

#[test]
fn sizes_far_apart_build() {
    let pd = boxed(&[UP]);
    let of = |bend_radius, gap, relief| {
        let convert = ConvertToSheet {
            bend_radius,
            gap,
            relief,
            ..converted(&pd, DOWN)
        };
        with(pd.clone(), convert).build()
    };
    for radius in [0.1, 1.0, 5.0, 12.0] {
        assert_sound(&of(radius, GAP, RELIEF));
    }
    for gap in [0.01, 2.0] {
        assert_sound(&of(RADIUS, gap, RELIEF));
    }
    for relief in [0.1, 6.0] {
        assert_sound(&of(RADIUS, GAP, relief));
    }
}

#[test]
fn the_faces_of_the_walls_keep_their_names() {
    let pd = boxed(&[UP]);
    let hollow = pd.build();
    let built = sheet(pd, DOWN).build();
    for face in hollow.shape.faces() {
        let name = hollow.names.name_of(&Shape::from_face(&face));
        let name = name.expect("every face has a name");
        assert!(!built.names.resolve(name).is_empty(), "{name:?}");
    }
    let new = built.shape.faces().filter_map(|face| {
        let name = built.names.name_of(&Shape::from_face(&face));
        let name = name.expect("every face has a name");
        (name.step == Uuid::from_u128(CONVERT)).then(|| name.tag.clone())
    });
    let new: Vec<NameTag> = new.collect();
    assert!(
        new.iter().any(|tag| matches!(tag, NameTag::SheetRip)),
        "{new:?}"
    );
    common::assert_numbered_apart(&built);
}

#[test]
fn a_hole_in_a_wall_and_a_slot_over_a_bend_stay() {
    let whole = sheet(boxed(&[UP]), DOWN).build().shape.volume();
    let drilled = sheet(cut(Plane::XY, (40.0, 25.0), (50.0, 35.0), 3.0), DOWN).build();
    assert_sound(&drilled);
    assert_close(drilled.shape.volume(), whole - 200.0);

    // 10 wide, 10 into the floor and 20 up the wall, through the bend between them.
    let slotted = sheet(cut(Plane::XY, (40.0, -1.0), (50.0, 10.0), 20.0), DOWN).build();
    assert_sound(&slotted);
    let gone = (10.0 * T + 18.0 * T + bend_gain(RADIUS)) * 10.0;
    assert_close(slotted.shape.volume(), whole - gone);
}

#[test]
fn a_hole_that_reaches_into_one_side_of_a_bend_leaves_it_open_there_and_warns() {
    let built = sheet(cut(Plane::XY, (40.0, 3.0), (50.0, 13.0), 3.0), DOWN).build();
    assert!(built.errors.is_empty(), "{}", built.errors[0]);
    assert_eq!(built.warnings.len(), 1, "{:?}", built.warnings);
    let message = &built.warnings[0].message;
    assert!(
        message.contains("A hole reaches into the bend"),
        "{message}"
    );
    assert_eq!(built.shape.solids().len(), 1);
    assert!(built.shape.is_valid() && built.shape.is_closed_solid());
}

#[test]
fn other_bodies_of_the_part_stay() {
    let mut pd = boxed(&[UP]);
    let far = [(200.0, 0.0), (210.0, 0.0), (210.0, 10.0), (200.0, 10.0)];
    extrude(&mut pd, 40, (Plane::XY, &far), 10.0, ExtrudeMode::Add);
    let built = sheet(pd, DOWN).build();
    assert!(built.errors.is_empty(), "{}", built.errors[0]);
    assert_eq!(built.shape.solids().len(), 2);
    let alone = sheet(boxed(&[UP]), DOWN).build().shape.volume();
    assert_close(built.shape.volume(), alone + 1000.0);
}

#[test]
fn a_flange_and_a_hole_follow_on_the_sheet() {
    let mut pd = sheet(boxed(&[UP, FRONT, BACK]), DOWN);
    let built = pd.build();
    let rim = edge_at(&built, [0.0, 30.0, 40.0]);
    let flange = Flange {
        edges: vec![rim],
        length: 15.0,
        ..Flange::default()
    };
    add(&mut pd, 600, ModelingOperation::Flange(flange));
    let hole = [(45.0, 25.0), (55.0, 25.0), (55.0, 35.0), (45.0, 35.0)];
    extrude(&mut pd, 610, (Plane::XY, &hole), 5.0, ExtrudeMode::Subtract);
    assert_sound(&pd.build());
}

#[test]
fn a_wider_box_keeps_its_bends() {
    use modeling_module::operation::sketch::{Point2D, SketchChange};
    let mut pd = sheet(boxed(&[UP]), DOWN);
    for (point, x, y) in [(1, 140.0, 0.0), (2, 140.0, 60.0)] {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(10),
            change: ModelingChange::Sketch(SketchChange::MovePoint {
                id: Uuid::from_u128(10_000 + point),
                pos: Point2D::new(x, y),
            }),
        });
    }
    let built = pd.build();
    assert_sound(&built);
    let (min, max) = built.shape.bounding_box().expect("the part has a size");
    assert!((max[0] - min[0] - 140.0).abs() < 1e-3);
}

#[test]
fn a_new_face_brings_its_bends_in_one_change() {
    let mut pd = sheet(boxed(&[UP]), DOWN);
    let hollow = boxed(&[UP]);
    let other = converted(&hollow, FRONT);
    let edit = |change| ModelingTransaction::Edit {
        step_id: Uuid::from_u128(CONVERT),
        change: ModelingChange::ConvertToSheet(change),
    };
    pd.apply(edit(ConvertToSheetChange::SetFace {
        face: other.face.clone().map(Box::new),
        bends: other.bends.clone(),
    }));
    pd.apply(edit(ConvertToSheetChange::SetBendRadius(4.0)));
    let built = pd.build();
    assert_sound(&built);
    let from_front = ConvertToSheet {
        bend_radius: 4.0,
        ..other
    };
    let expected = with(hollow, from_front).build().shape.volume();
    assert_close(built.shape.volume(), expected);
}

#[test]
fn a_block_is_too_thick_and_a_plate_has_one_wall() {
    let block = solid(Plane::XY, &RECT, SIZE[2]);
    assert_refused(block, DOWN, ConvertError::TooThick(Length::mm(40.0)));
    let plate = solid(Plane::XY, &RECT, T);
    assert_refused(plate, DOWN, ConvertError::OneWall);
}

#[test]
fn a_thicker_wall_is_refused_with_both_sizes() {
    let mut pd = solid(Plane::XY, &RECT, SIZE[2]);
    let room = [(3.0, 2.0), (98.0, 2.0), (98.0, 58.0), (3.0, 58.0)];
    extrude(&mut pd, 20, (Plane::XY, &room), 38.0, ExtrudeMode::Subtract);
    let error = ConvertError::OtherThickness {
        wall: Length::mm(3.0),
        sheet: Length::mm(2.0),
    };
    assert_refused(pd, UP, error);
}

#[test]
fn a_strip_half_as_thick_is_refused_with_what_is_left() {
    // A groove 1 deep across the floor from below.
    let pd = cut(Plane::XY, (40.0, -1.0), (50.0, 61.0), 1.0);
    let error = ConvertError::Thinner {
        left: Length::mm(1.0),
        sheet: Length::mm(2.0),
    };
    assert_refused(pd, DOWN, error);
}

#[test]
fn a_divider_branches_the_sheet() {
    let mut pd = boxed(&[UP]);
    let divider = [(50.0, 1.0), (52.0, 1.0), (52.0, 59.0), (50.0, 59.0)];
    extrude(&mut pd, 40, (Plane::XY, &divider), 40.0, ExtrudeMode::Add);
    assert_refused(pd, DOWN, ConvertError::Branches);
}

#[test]
fn a_boss_at_a_bend_is_in_the_way() {
    let mut pd = boxed(&[UP]);
    let boss = [(1.0, 20.0), (8.0, 20.0), (8.0, 26.0), (1.0, 26.0)];
    extrude(&mut pd, 40, (Plane::XY, &boss), 12.0, ExtrudeMode::Add);
    assert_refused(pd, DOWN, ConvertError::InTheWay);
}

#[test]
fn a_rounded_corner_is_refused() {
    let mut pd = boxed(&[UP]);
    let built = pd.build();
    let edges = vec![edge_at(&built, [0.0, 0.0, 20.0])];
    let fillet = Fillet {
        radius: 1.5,
        target: FilletTarget::Edges(edges),
        more_sets: Vec::new(),
        end: None,
    };
    add(&mut pd, 40, ModelingOperation::Fillet(fillet));
    assert_refused(pd, DOWN, ConvertError::Rounded);
}

/// A box open at the top and at both ends along Y, its right bottom edge changed by `change`, which gets the lines
/// of that edge outside and inside.
fn channel(change: impl Fn([TopoRef; 2]) -> ModelingOperation) -> PersistentData {
    let mut pd = boxed(&[UP, FRONT, BACK]);
    let built = pd.build();
    let lines = [[100.0, 30.0, 0.0], [98.0, 30.0, 2.0]].map(|at| edge_at(&built, at));
    add(&mut pd, 40, change(lines));
    pd
}

fn fillet(radius: f64, edge: TopoRef) -> ModelingOperation {
    let target = FilletTarget::Edges(vec![edge]);
    ModelingOperation::Fillet(Fillet {
        radius,
        target,
        more_sets: Vec::new(),
        end: None,
    })
}

fn chamfer(distance: f64, edge: TopoRef) -> ModelingOperation {
    let target = ChamferTarget::Edges(vec![edge]);
    ModelingOperation::Chamfer(Chamfer {
        distance,
        target,
        uneven: None,
    })
}

#[test]
fn a_wall_behind_a_rounded_edge_is_refused_beside_one_that_bends() {
    let outside = channel(|[outer, _]| fillet(3.0, outer));
    assert_refused(outside, DOWN, ConvertError::Rounded);
    let inside = channel(|[_, inner]| fillet(3.0, inner));
    assert_refused(inside, DOWN, ConvertError::Rounded);
}

#[test]
fn a_wall_behind_a_chamfered_edge_is_refused_beside_one_that_bends() {
    for distance in [1.0, 3.0] {
        for line in 0..2 {
            let pd = channel(|lines| chamfer(distance, lines[line].clone()));
            let convert = converted(&pd, DOWN);
            let error = refusal(pd, convert).to_string();
            assert!(error.contains("other than a sharp edge"), "{error}");
        }
    }
}

#[test]
fn a_chamfer_between_walls_that_hang_together_elsewhere_is_in_the_way() {
    let mut pd = boxed(&[UP]);
    let edge = edge_at(&pd.build(), [0.0, 0.0, 20.0]);
    add(&mut pd, 40, chamfer(1.0, edge));
    assert_refused(pd, DOWN, ConvertError::InTheWay);
}

/// A block open at the bottom and at both ends along Y, hollowed out from below by blocks between two places along
/// X, each with its depth.
fn hollowed(rooms: &[(f64, f64, f64)]) -> PersistentData {
    let mut pd = solid(Plane::XY, &RECT, SIZE[2]);
    for (id, &(from, to, depth)) in (20..).step_by(2).zip(rooms) {
        let room = [(from, -1.0), (to, -1.0), (to, 61.0), (from, 61.0)];
        let mode = ExtrudeMode::Subtract;
        extrude(&mut pd, id, (Plane::XY, &room), depth, mode);
    }
    pd
}

#[test]
fn a_thicker_wall_behind_a_rounded_edge_is_refused_with_both_sizes() {
    let mut pd = hollowed(&[(2.0, 97.0, 38.0)]);
    let edge = edge_at(&pd.build(), [100.0, 30.0, 40.0]);
    add(&mut pd, 40, fillet(1.0, edge));
    let error = ConvertError::OtherThickness {
        wall: Length::mm(3.0),
        sheet: Length::mm(2.0),
    };
    assert_refused(pd, UP, error);
}

#[test]
fn a_floor_thinned_beside_a_wall_is_refused_with_what_is_left() {
    let pd = hollowed(&[(2.0, 98.0, 38.0), (90.0, 98.0, 39.0)]);
    let error = ConvertError::Thinner {
        left: Length::mm(1.0),
        sheet: Length::mm(2.0),
    };
    assert_refused(pd, UP, error);
}

#[test]
fn a_tab_that_a_bend_cuts_off_is_refused_at_both_ends_of_a_wall() {
    for from in [2.0, 90.0] {
        // 8 wide, 2 thick and 20 above the rim of the front wall, all of it nearer to the edge than the bend starts.
        let mut pd = boxed(&[UP]);
        let to = from + 8.0;
        let tab = [(from, 0.0), (to, 0.0), (to, T), (from, T)];
        extrude(&mut pd, 40, (Plane::XY, &tab), 60.0, ExtrudeMode::Add);
        let convert = converted(&pd, FRONT);
        assert_sound(&with(pd.clone(), convert.clone()).build());
        let wide = ConvertToSheet {
            bend_radius: 12.0,
            ..convert
        };
        assert_eq!(refusal(pd, wide), ConvertError::CutsOff);
    }
}

/// Whether `error` says that nothing is left of an edge for its bend.
const fn is_no_room(error: ConvertError) -> bool {
    matches!(
        error,
        ConvertError::Edge {
            why: BendRefusal::NoRoom,
            ..
        }
    )
}

#[test]
fn a_strip_of_a_wall_narrower_than_its_bend_is_refused() {
    // Two upright walls. The front one is 20 high but for a strip beside the edge, which goes down to the floor.
    let l = [
        (0.0, 0.0),
        (100.0, 0.0),
        (100.0, T),
        (T, T),
        (T, 60.0),
        (0.0, 60.0),
    ];
    for (to, radius, is_wide) in [
        (10.0, 12.0, false),
        (10.0, RADIUS, true),
        (3.5, RADIUS, false),
    ] {
        let mut pd = solid(Plane::XY, &l, 60.0);
        let gone = [(to, -1.0), (101.0, -1.0), (101.0, 3.0), (to, 3.0)];
        let mode = ExtrudeMode::Subtract;
        extrude(&mut pd, 40, (Plane::XY, &gone), 40.0, mode);
        let convert = ConvertToSheet {
            bend_radius: radius,
            ..converted(&pd, FRONT)
        };
        if is_wide {
            assert_sound(&with(pd, convert).build());
        } else {
            let error = refusal(pd, convert);
            assert!(is_no_room(error), "{error}");
        }
    }
}

#[test]
fn a_strip_of_a_wall_narrower_than_a_corner_gap_is_refused() {
    let mut pd = boxed(&[DOWN]);
    // The front wall is 20 high but for strips 10 wide at both ends.
    let gone = [(10.0, -1.0), (90.0, -1.0), (90.0, T), (10.0, T)];
    extrude(&mut pd, 40, (Plane::XY, &gone), 20.0, ExtrudeMode::Subtract);
    let convert = converted(&pd, UP);
    assert_sound(&with(pd.clone(), convert.clone()).build());
    let wide = ConvertToSheet {
        gap: 12.0,
        ..convert
    };
    assert_eq!(refusal(pd, wide), ConvertError::CutsOff);
}

#[test]
fn a_hole_that_takes_the_end_of_a_bend_warns() {
    let built = sheet(cut(Plane::XY, (3.0, 3.0), (20.0, 13.0), 3.0), DOWN).build();
    assert!(built.errors.is_empty(), "{}", built.errors[0]);
    let messages = built.warnings.iter().map(|warning| &warning.message);
    let messages: Vec<&String> = messages.collect();
    // Both the front and the left bend.
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(messages[0].contains("A hole reaches into the bend"));
}

#[test]
fn a_gusset_in_a_bend_is_refused_wherever_it_lies() {
    for open in [FRONT, BACK] {
        let y = if open == BACK {
            (2.0, 7.0)
        } else {
            (58.0, 53.0)
        };
        for x in [(2.0, 7.0), (98.0, 93.0)] {
            // Three upright walls with a triangle 2 high in a corner.
            let mut pd = boxed(&[UP, DOWN, open]);
            let gusset = [(x.0, y.0), (x.1, y.0), (x.0, y.1)];
            extrude(&mut pd, 40, (Plane::XY, &gusset), 2.0, ExtrudeMode::Add);
            let wide = ConvertToSheet {
                bend_radius: 12.0,
                ..converted(&pd, if open == BACK { FRONT } else { BACK })
            };
            assert_eq!(refusal(pd, wide), ConvertError::CutsOff, "{gusset:?}");
        }
    }
}

#[test]
fn a_groove_that_ends_at_a_bend_is_refused() {
    // 1 deep on the inside of the floor, up to the right wall.
    let mut pd = hollowed(&[(2.0, 98.0, 38.0)]);
    let groove = [(60.0, 20.0), (98.0, 20.0), (98.0, 30.0), (60.0, 30.0)];
    let mode = ExtrudeMode::Subtract;
    extrude(&mut pd, 40, (Plane::XY, &groove), 39.0, mode);
    let convert = converted(&pd, UP);
    let error = refusal(pd, convert);
    let is_uneven =
        |error| matches!(error, ConvertError::Edge { why, .. } if why == BendRefusal::Uneven);
    assert!(is_uneven(error), "{error}");
}

#[test]
fn a_groove_outside_that_runs_into_a_wall_is_refused_with_both_sizes() {
    let pd = cut(Plane::XY, (40.0, -1.0), (50.0, 30.0), 1.0);
    let error = ConvertError::OtherThickness {
        wall: Length::mm(1.0),
        sheet: Length::mm(2.0),
    };
    assert_refused(pd, DOWN, error);
}

#[test]
fn a_relief_that_reaches_the_bend_across_is_refused() {
    let left = [-1.0, 0.0, 0.0];
    let mut pd = boxed(&[UP, left, RIGHT]);
    // The front wall ends 30 before the floor does, so a relief is cut into the floor there.
    let corner = [(-1.0, -1.0), (30.0, -1.0), (30.0, T), (-1.0, T)];
    let mode = ExtrudeMode::Subtract;
    extrude(&mut pd, 40, (Plane::XY, &corner), 41.0, mode);
    let convert = converted(&pd, DOWN);
    assert_sound(&with(pd.clone(), convert.clone()).build());
    let deep = ConvertToSheet {
        relief: 54.0,
        ..convert
    };
    let error = refusal(pd, deep);
    let is_relief =
        |error| matches!(error, ConvertError::Edge { why, .. } if why == BendRefusal::Relief);
    assert!(is_relief(error), "{error}");
}

/// A pick of an edge that was never there.
fn lost(mut edge: TopoRef) -> TopoRef {
    edge.name.step = Uuid::from_u128(999);
    edge.adjacency.clear();
    edge.fingerprint.centroid = [1e4; 3];
    edge
}

#[test]
fn lost_edges_are_refused_together_and_warned_of_alone() {
    let pd = boxed(&[UP]);
    let proposed = converted(&pd, DOWN);
    let all = ConvertToSheet {
        bends: proposed.bends.iter().cloned().map(lost).collect(),
        ..proposed.clone()
    };
    assert_eq!(refusal(pd.clone(), all), ConvertError::MissingEdge);

    let mut some = proposed.clone();
    some.bends.push(lost(proposed.bends[0].clone()));
    let built = with(pd, some).build();
    assert!(built.errors.is_empty(), "{}", built.errors[0]);
    let message = &built.warnings[0].message;
    assert!(
        message.starts_with("1 of 5 picked edges was lost"),
        "{message}"
    );
}

/// The floor of a box on the inside.
fn inner_floor(built: &BuiltModel) -> TopoRef {
    let floor = built.shape.faces().find(|face| {
        let at = face.outer_centroid().expect("the face has a middle");
        (at.z() - T).abs() < 1e-6 && (at.x() - 50.0).abs() < 1e-6
    });
    let floor = floor.expect("the box has a floor");
    reference(built, &Shape::from_face(&floor))
}

#[test]
fn what_stands_free_on_the_floor_stays_from_both_sides_of_it() {
    let whole = sheet(boxed(&[UP]), DOWN).build().shape.volume();
    let boss = [(30.0, 20.0), (50.0, 20.0), (50.0, 40.0), (30.0, 40.0)];
    let rib = [(30.0, 15.0), (32.0, 15.0), (32.0, 45.0), (30.0, 45.0)];
    let wedge = [(30.0, 20.0), (50.0, 20.0), (30.0, 40.0)];
    for (corners, area) in [(&boss[..], 400.0_f64), (&rib, 60.0), (&wedge, 200.0)] {
        let mut pd = boxed(&[UP]);
        extrude(&mut pd, 40, (Plane::XY, corners), 12.0, ExtrudeMode::Add);
        let built = pd.build();
        let floor = inner_floor(&built);
        let inside = ConvertToSheet {
            bends: built
                .hollow_sheet(&floor)
                .expect("it has walls")
                .proposed(&ConvertToSheet::default()),
            face: Some(floor),
            ..converted(&pd, DOWN)
        };
        for convert in [inside, converted(&pd, DOWN)] {
            let built = with(pd.clone(), convert).build();
            assert_sound(&built);
            assert_close(built.shape.volume(), area.mul_add(10.0, whole));
        }
    }
}

#[test]
fn an_inward_corner_of_the_floor_bends_from_every_wall() {
    for out in [DOWN, FRONT, BACK, RIGHT] {
        assert_sound(&sheet(tub(Plane::XY, &REFLEX, 40.0), out).build());
    }
}

#[test]
fn a_floor_ends_in_one_clean_corner_at_an_inward_corner() {
    for (name, pd) in inward() {
        let built = sheet(pd, DOWN).build();
        assert_sound(&built);
        let lengths = built.shape.edges().filter_map(|edge| edge.length());
        let shortest = lengths.fold(f64::MAX, f64::min);
        // Half the gap at a corner of 90 degrees is the shortest length the step makes. Under a wall that leans over the
        // floor the cut along its other edge takes less than 0.1 mm off the end of the floor, within its thickness.
        let least = if name == "notch leaning out" {
            0.05
        } else {
            GAP / 2.0
        };
        assert!(shortest > least, "{name}: {shortest}");
    }
    let built = sheet(tub(Plane::XY, &REFLEX, 40.0), DOWN).build();
    // The floor under the walls at the inward corner is cut back along the one that bends and the one that is ripped.
    let ripped = T + GAP * FRAC_1_SQRT_2;
    let corners = [
        (48.0 - RADIUS, 30.0 - ripped),
        (50.0 - ripped, 28.0 - RADIUS),
    ];
    let is_corner = |(x, y): (f64, f64)| {
        built
            .shape
            .edges()
            .filter_map(|edge| edge.ends())
            .any(|(from, to)| {
                let is = |at: [f64; 3]| (at[0] - x).abs() < 1e-6 && (at[1] - y).abs() < 1e-6;
                is(from) && is(to)
            })
    };
    assert_eq!(corners.into_iter().filter(|at| is_corner(*at)).count(), 1);
}

#[test]
fn a_bend_is_as_long_as_its_wall_up_to_a_blunt_inward_corner() {
    // The outline turns by 28, 6 and 1 degrees. A cut that ended where it meets the one beside it would end up to 50
    // times the radius before the corner, for the large radius beyond the other end of the edge.
    for (deep, bend_radius) in [
        (24.7, 2.0),
        (24.7, 12.0),
        (5.2, 2.0),
        (5.2, 15.0),
        (0.9, 5.0),
    ] {
        let pd = tub(Plane::XY, &dented(deep), 60.0);
        let mut convert = ConvertToSheet {
            bend_radius,
            ..converted(&pd, DOWN)
        };
        propose(&pd.build(), &mut convert);
        let built = with(pd, convert).build();
        assert_sound(&built);
        // The longer wall at the corner bends from the floor. It runs along `along` up to the corner of the insides.
        let along = Vector3::new(110.0, -deep, 0.0).normalize();
        let out = Vector3::new(deep, 110.0, 0.0).normalize();
        let end = |faces: &dyn Fn(&Face) -> bool| {
            let faces = built.shape.faces().filter(faces);
            let ends = faces.flat_map(|face| {
                face.edges()
                    .filter_map(|edge| edge.ends())
                    .collect::<Vec<_>>()
            });
            let ends = ends.flat_map(|(a, b)| [Vector3::from(a), Vector3::from(b)]);
            let off = ends.map(|at| at - Vector3::new(110.0, 100.0 - deep, 0.0));
            // Not the wall across the floor.
            let own = off.filter(|off| off.dot(&out).abs() < 20.0);
            own.map(|off| off.dot(&along)).fold(f64::MIN, f64::max)
        };
        // Up to the rim, unlike the end of the floor.
        let is_high = |face: &Face| {
            face.edges()
                .filter_map(|edge| edge.ends())
                .any(|(at, _)| at[2] > 50.0)
        };
        let wall = end(&|face| {
            let normal = FaceNormal::Outward.of(face);
            is_high(face) && normal.is_some_and(|normal| (normal - out).norm() < 1e-9)
        });
        let bend = end(&|face| {
            face.cylinder_radius()
                .is_some_and(|radius| (radius - bend_radius).abs() < 1e-9)
                && face
                    .edges()
                    .filter(Edge::is_line)
                    .filter_map(|edge| edge.ends())
                    .all(|(a, b)| {
                        (Vector3::from(b) - Vector3::from(a))
                            .normalize()
                            .cross(&along)
                            .norm()
                            < 1e-9
                    })
        });
        assert!(
            (wall - bend).abs() < 1e-6,
            "{deep} {bend_radius}: {bend} of {wall}"
        );
        assert!(wall.abs() < T, "{deep} {bend_radius}: {wall}");
    }
}

#[test]
fn every_face_at_an_inward_corner_has_a_name_of_its_own() {
    for (_, pd) in inward() {
        let built = sheet(pd, DOWN).build();
        for face in built.shape.faces() {
            assert!(built.names.name_of(&Shape::from_face(&face)).is_some());
        }
        common::assert_numbered_apart(&built);
    }
}

/// The two edges of the floor of [`REFLEX`] at its inward corner.
fn at_the_corner(built: &BuiltModel) -> [TopoRef; 2] {
    [[75.0, 30.0, 0.0], [50.0, 55.0, 0.0]].map(|at| edge_at(built, at))
}

#[test]
fn both_walls_at_an_inward_corner_bend_from_the_floor_with_a_warning() {
    let pd = tub(Plane::XY, &REFLEX, 40.0);
    let built = pd.build();
    let mut convert = converted(&pd, DOWN);
    let sheet = built.hollow_sheet(convert.face.as_ref().expect("it has a face"));
    let sheet = sheet.expect("it is hollow");
    for edge in at_the_corner(&built) {
        let mut picked = convert.bends.clone();
        if !picked.contains(&edge) {
            picked.push(edge);
        }
        convert.bends = sheet.settled(&convert.bends, &picked).0;
    }
    for (bend_radius, gap) in [(RADIUS, GAP), (6.0, 0.02), (0.1, 1.9)] {
        let convert = ConvertToSheet {
            bend_radius,
            gap,
            ..convert.clone()
        };
        let built = with(pd.clone(), convert).build();
        assert!(built.errors.is_empty(), "{}", built.errors[0]);
        assert!(built.shape.is_valid() && built.shape.solids().len() == 1);
        let [warning] = built.warnings.as_slice() else {
            panic!("{:?}", built.warnings);
        };
        let text = "would lie on another one. Click another of its edges to bend it there instead.";
        assert!(warning
            .message
            .starts_with("Laid flat, the wall bent at Edge "));
        assert!(warning.message.ends_with(text), "{}", warning.message);
    }
}

#[test]
fn a_large_radius_beside_a_small_gap_leaves_nothing_at_a_slanted_inward_corner() {
    for corner in [(60.0, 45.0), (60.0, 25.0), (75.0, 20.0)] {
        let floor = [(0.0, 0.0), (120.0, 0.0), (120.0, 90.0), corner, (0.0, 90.0)];
        let pd = tub(Plane::XY, &floor, 60.0);
        for (bend_radius, gap) in [(7.0, 0.02), (0.1, 1.9)] {
            let mut convert = ConvertToSheet {
                bend_radius,
                gap,
                ..converted(&pd, DOWN)
            };
            propose(&pd.build(), &mut convert);
            assert_sound(&with(pd.clone(), convert).build());
        }
    }
}

#[test]
fn the_walls_of_a_shaft_lie_on_each_other_and_warn() {
    let mut pd = solid(Plane::XY, &RECT, 12.0);
    let hole = [(30.0, 15.0), (70.0, 15.0), (70.0, 45.0), (30.0, 45.0)];
    let through = ExtrudeMode::Subtract;
    extrude(&mut pd, 20, (Plane::XY, &hole), 12.0, through);
    shell(&mut pd, &[UP]);
    let convert = converted(&pd, DOWN);
    // No choice lies flat, so it is the plain one: each wall bends from the floor.
    let floor = [(50.0, 0.0), (100.0, 30.0), (50.0, 60.0), (0.0, 30.0)];
    let hole = [(50.0, 15.0), (70.0, 30.0), (50.0, 45.0), (30.0, 30.0)];
    let built = pd.build();
    for (x, y) in floor.into_iter().chain(hole) {
        assert!(convert.bends.contains(&edge_at(&built, [x, y, 0.0])));
    }
    assert_eq!(convert.bends.len(), 8);
    let built = with(pd, convert).build();
    assert!(built.errors.is_empty(), "{}", built.errors[0]);
    assert_eq!(built.warnings.len(), 1);
}

#[test]
fn an_inward_corner_without_a_floor_bends() {
    let mut pd = solid(Plane::XY, &REFLEX, 40.0);
    shell(&mut pd, &[UP, DOWN]);
    assert_sound(&sheet(pd, FRONT).build());
}

#[test]
fn bends_too_large_for_the_walls_are_refused() {
    let pd = boxed(&[UP]);
    let convert = ConvertToSheet {
        bend_radius: 60.0,
        ..converted(&pd, DOWN)
    };
    let error = refusal(pd, convert);
    assert!(
        matches!(
            error,
            ConvertError::Edge {
                why: BendRefusal::NoRoom,
                ..
            }
        ),
        "{error}"
    );
}

#[test]
fn edges_that_hold_no_sheet_together_are_refused() {
    let pd = boxed(&[UP]);
    let built = pd.build();
    let proposed = converted(&pd, DOWN);

    let three = ConvertToSheet {
        bends: proposed.bends[..3].to_vec(),
        ..proposed.clone()
    };
    assert_eq!(refusal(pd.clone(), three), ConvertError::LooseWall);

    let refused = |edge: [f64; 3], why| {
        let mut convert = proposed.clone();
        convert.bends.push(edge_at(&built, edge));
        let edge = PickedEdge(Some(4));
        assert_eq!(
            refusal(pd.clone(), convert),
            ConvertError::Edge { edge, why }
        );
    };
    refused([0.0, 0.0, 20.0], BendRefusal::Ring);
    refused([50.0, 0.0, 40.0], BendRefusal::NotBetweenWalls);
}

#[test]
fn both_lines_of_an_edge_bend_it_once() {
    let pd = boxed(&[UP]);
    let built = pd.build();
    let mut convert = converted(&pd, DOWN);
    for at in [[50.0, 0.0, 0.0], [50.0, 2.0, 2.0]] {
        let line = edge_at(&built, at);
        if !convert.bends.contains(&line) {
            convert.bends.push(line);
        }
    }
    assert_eq!(convert.bends.len(), 5);
    let both = with(pd.clone(), convert).build();
    assert_sound(&both);
    assert_close(both.shape.volume(), sheet(pd, DOWN).build().shape.volume());
}

#[test]
fn a_face_that_is_gone_and_a_curved_one_are_refused() {
    let pd = boxed(&[UP]);
    let mut convert = converted(&pd, DOWN);
    let face = convert.face.as_mut().expect("it has a face");
    face.name.step = Uuid::from_u128(999);
    face.adjacency.clear();
    face.fingerprint.centroid = [1e4; 3];
    assert_eq!(refusal(pd, convert), ConvertError::MissingFace);

    let mut round = solid(Plane::XY, &RECT, SIZE[2]);
    let built = round.build();
    let edges = vec![edge_at(&built, [0.0, 0.0, 20.0])];
    let fillet = Fillet {
        radius: 10.0,
        target: FilletTarget::Edges(edges),
        more_sets: Vec::new(),
        end: None,
    };
    add(&mut round, 20, ModelingOperation::Fillet(fillet));
    let built = round.build();
    let curved = built
        .shape
        .faces()
        .find(|face| FaceNormal::Outward.of(face).is_none());
    let curved = Shape::from_face(&curved.expect("the fillet is curved"));
    let convert = ConvertToSheet {
        face: Some(reference(&built, &curved)),
        ..converted(&round, DOWN)
    };
    assert_eq!(refusal(round, convert), ConvertError::CurvedFace);
}

#[test]
fn a_step_without_a_face_changes_nothing() {
    let pd = boxed(&[UP]);
    let before = pd.build().shape.volume();
    let built = with(pd, ConvertToSheet::default()).build();
    assert!(built.errors.is_empty());
    assert_close(built.shape.volume(), before);
}

#[test]
fn a_bend_by_90_degrees_is_round_inside_and_outside() {
    let built = sheet(boxed(&[UP, FRONT, BACK]), DOWN).build();
    let mut radii: Vec<f64> = built
        .shape
        .faces()
        .filter_map(|face| face.cylinder_radius())
        .collect();
    radii.sort_by(f64::total_cmp);
    assert_eq!(radii.len(), 4);
    for (radius, expected) in radii.iter().zip([2.0, 2.0, 4.0, 4.0]) {
        assert_close(*radius, expected);
    }
    let curved: f64 = built
        .shape
        .faces()
        .filter(|face| FaceNormal::Outward.of(face).is_none())
        .filter_map(|face| face.area())
        .sum();
    assert_close(curved, 2.0 * FRAC_PI_2 * (2.0 + 4.0) * SIZE[1]);
}

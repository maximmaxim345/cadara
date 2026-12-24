// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::number::Number;
use modeling_module::operation::contour_flange::{ContourFlange, WidthSide};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::open_chain::OpenChain;
use modeling_module::operation::sketch::{
    Plane, PlaneFrame, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{
    BuiltModel, HandleAnchor, ModelingTransaction, PersistentData,
};
use modeling_module::session_data::SessionData;
use modeling_module::snap::FaceNormal;
use modeling_module::step_error::{
    ContourFlangeError, Length, PlaneError, ProfileError, SketchError, WalkError,
};
use modeling_module::tool::contour_flange::take_curve;
use modeling_module::tool::StepTool;
use modeling_module::topo::name::{CapSide, NameTag, SheetFace, TopoRef};
use occara::shape::Shape;
use std::f64::consts::FRAC_PI_2;
use uuid::Uuid;

use module::DataSection;

mod common;
use common::{add, rect_sketch};

const CURVE: u128 = 500;
const FLANGE: u128 = 501;
/// The first line of a curve drawn by [`lines`].
const LINE: u128 = 50_050;

const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

/// A curve drawn on XZ, whose normal is -Y: lines joined through `points`, the first [`LINE`].
fn lines(points: &[(f64, f64)]) -> Sketch {
    Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: (50_000..)
            .zip(points)
            .map(|(point, &(x, y))| {
                (
                    id(point),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..points.len() as u128 - 1)
            .map(|i| {
                (
                    id(LINE + i),
                    SketchEntity::Line {
                        start: id(50_000 + i),
                        end: id(50_001 + i),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    }
}

/// A channel with a lip: 30 down, 50 along, 30 up and 10 back, each corner a left turn.
const LIPPED_U: [(f64, f64); 5] = [
    (0.0, 30.0),
    (0.0, 0.0),
    (50.0, 0.0),
    (50.0, 30.0),
    (40.0, 30.0),
];

fn flange_along(sketch: &Sketch) -> ContourFlange {
    ContourFlange {
        curve: CurveChain {
            sketch: id(CURVE),
            curves: sketch.entities.iter().map(|(id, _)| *id).collect(),
        },
        width: 25.0,
        bend_radius: 3.0,
        ..ContourFlange::default()
    }
}

/// `flange` with the sheet to the right of all its lines when `flipped`, else to their left.
fn on_side(mut flange: ContourFlange, flipped: bool) -> ContourFlange {
    flange.put_right_of(|_| flipped);
    flange
}

/// `flange` along `sketch` after the steps `pd` already holds.
fn after(mut pd: PersistentData, sketch: Sketch, flange: ContourFlange) -> PersistentData {
    add(&mut pd, CURVE, ModelingOperation::Sketch(sketch));
    add(&mut pd, FLANGE, ModelingOperation::ContourFlange(flange));
    pd
}

fn build(sketch: Sketch, flange: ContourFlange) -> BuiltModel {
    after(PersistentData::default(), sketch, flange).build()
}

fn build_lines(
    points: &[(f64, f64)],
    change: impl FnOnce(ContourFlange) -> ContourFlange,
) -> BuiltModel {
    let sketch = lines(points);
    let flange = change(flange_along(&sketch));
    build(sketch, flange)
}

fn error(built: &BuiltModel) -> Option<&WalkError> {
    assert!(built.errors.len() < 2, "{:?}", built.errors);
    built.errors.first().map(|e| &e.error)
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-6 * expected.abs().max(1.0),
        "{actual} is not {expected}"
    );
}

/// The area of the sheet's section by hand: the lines less what each bend takes, and a ring piece per bend.
fn section_area(points: &[(f64, f64)], flipped: bool, thickness: f64, radius: f64) -> f64 {
    let direction = |i: usize| {
        let ((ax, ay), (bx, by)) = (points[i], points[i + 1]);
        (by - ay).atan2(bx - ax)
    };
    let legs: f64 = points
        .windows(2)
        .map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1))
        .sum();
    let bends: f64 = (1..points.len() - 1)
        .map(|i| {
            let turn = direction(i) - direction(i - 1);
            let turn = turn.sin().atan2(turn.cos());
            let on_curve = if (turn > 0.0) == flipped {
                radius
            } else {
                radius + thickness
            };
            let middle = radius + thickness / 2.0;
            turn.abs()
                .mul_add(middle, -2.0 * on_curve * (turn.abs() / 2.0).tan())
        })
        .sum();
    (legs + bends) * thickness
}

fn face_with(built: &BuiltModel, tag: &NameTag) -> Shape {
    let faces: Vec<Shape> = built
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .filter(|face| {
            built
                .names
                .name_of(face)
                .is_some_and(|name| name.tag == *tag && name.step == id(FLANGE))
        })
        .collect();
    let [face] = &faces[..] else {
        panic!("{} faces are named {tag:?}", faces.len());
    };
    face.clone()
}

const fn leg(line: u128, face: SheetFace) -> NameTag {
    NameTag::ContourLeg {
        entity: id(LINE + line),
        face,
    }
}

const fn bend(first: u128, face: SheetFace) -> NameTag {
    NameTag::ContourBend {
        curves: [id(LINE + first), id(LINE + first + 1)],
        face,
    }
}

/// The cut end at the start or end of the line `line`.
const fn end(line: u128, side: CapSide) -> NameTag {
    NameTag::ContourEnd {
        entity: id(LINE + line),
        side,
    }
}

#[test]
fn an_open_u_with_four_legs_has_the_exact_volume_on_both_sides() {
    for flipped in [false, true] {
        let built = build_lines(&LIPPED_U, |flange| on_side(flange, flipped));
        assert_eq!(error(&built), None);
        assert!(built.shape.is_valid());
        assert_eq!(built.shape.solids().len(), 1);
        // Two faces per leg and per bend, two ends and two flanks.
        assert_eq!(built.shape.faces().count(), 4 * 2 + 3 * 2 + 4);
        assert_close(
            built.shape.volume(),
            section_area(&LIPPED_U, flipped, 2.0, 3.0) * 25.0,
        );
    }
}

#[test]
fn the_drawn_lines_measure_the_outside_or_the_inside_of_the_sheet() {
    let channel = [(0.0, 30.0), (0.0, 0.0), (50.0, 0.0), (50.0, 30.0)];
    let size = |flipped| {
        let built = build_lines(&channel, |flange| on_side(flange, flipped));
        let (min, max) = built.shape.enclosing_box().unwrap();
        max[0] - min[0]
    };
    assert!((size(false) - 50.0).abs() < 1e-3, "{}", size(false));
    assert!((size(true) - 54.0).abs() < 1e-3, "{}", size(true));
}

#[test]
fn bends_of_any_angle_to_both_sides_have_the_exact_volume() {
    for turn in [1.0f64, 20.0, 45.0, 90.0, 120.0, 150.0] {
        for sign in [-1.0, 1.0] {
            for back in [-1.0, 1.0] {
                let mut at = (0.0, 0.0);
                let mut angle = 0.3f64;
                let mut points = vec![at];
                for next in [sign * turn, back * 30.0, 0.0] {
                    at = (
                        angle.cos().mul_add(40.0, at.0),
                        angle.sin().mul_add(40.0, at.1),
                    );
                    points.push(at);
                    angle += next.to_radians();
                }
                let built = build_lines(&points, |flange| ContourFlange {
                    thickness: 1.5,
                    ..flange
                });
                assert_eq!(error(&built), None, "{turn} {sign} {back}");
                assert!(built.shape.is_valid());
                assert_close(
                    built.shape.volume(),
                    section_area(&points, false, 1.5, 3.0) * 25.0,
                );
            }
        }
    }
}

#[test]
fn a_straight_line_makes_a_flat_plate() {
    let built = build_lines(&[(0.0, 0.0), (40.0, 0.0)], |flange| flange);
    assert_eq!(built.shape.faces().count(), 6);
    assert_close(built.shape.volume(), 40.0 * 2.0 * 25.0);
}

#[test]
fn lines_that_run_straight_on_get_no_bend() {
    let built = build_lines(&[(0.0, 0.0), (15.0, 0.0), (40.0, 0.0)], |flange| flange);
    assert_eq!(error(&built), None);
    assert_close(built.shape.volume(), 40.0 * 2.0 * 25.0);
}

#[test]
fn bends_that_take_a_whole_line_meet_without_a_flat_between_them() {
    // Each bend takes the outside radius of 5 of the 10 between them.
    let built = build_lines(
        &[(0.0, 30.0), (0.0, 0.0), (10.0, 0.0), (10.0, 30.0)],
        |flange| flange,
    );
    assert_eq!(error(&built), None);
    assert!(built.shape.is_valid());
    let middle = 2.0 * FRAC_PI_2 * 4.0;
    assert_close(built.shape.volume(), (50.0 + middle) * 2.0 * 25.0);
}

/// A line, a quarter turn to the left of the given radius and a line up.
fn line_arc_line(radius: f64) -> Sketch {
    let mut sketch = lines(&[
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0 + radius, radius),
        (40.0 + radius, 40.0 + radius),
    ]);
    let center = id(60_000);
    sketch.points.push((
        center,
        SketchPoint {
            pos: Point2D::new(40.0, radius),
            fixed: false,
        },
    ));
    sketch.entities[1].1 = SketchEntity::Arc {
        center,
        start: id(50_001),
        end: id(50_002),
    };
    sketch
}

#[test]
fn a_drawn_arc_is_a_bend_of_its_own_radius() {
    for (flipped, middle) in [(false, 9.0), (true, 11.0)] {
        let sketch = line_arc_line(10.0);
        let flange = on_side(flange_along(&sketch), flipped);
        let built = build(sketch, flange);
        assert_eq!(error(&built), None);
        assert_close(
            built.shape.volume(),
            (80.0 + FRAC_PI_2 * middle) * 2.0 * 25.0,
        );
        let arc = face_with(&built, &leg(1, SheetFace::Drawn));
        assert_close(arc.as_face().unwrap().cylinder_radius().unwrap(), 10.0);
    }
}

#[test]
fn an_arc_tighter_than_the_thickness_builds_on_its_outside_only() {
    let sketch = line_arc_line(1.5);
    let flange = flange_along(&sketch);
    let built = build(sketch.clone(), flange.clone());
    assert_eq!(
        error(&built),
        Some(&ContourFlangeError::ArcTooTight(Length::mm(2.0)).into())
    );
    assert_eq!(error(&build(sketch, on_side(flange, true))), None);
}

#[test]
fn an_arc_met_at_a_corner_is_refused() {
    let mut sketch = line_arc_line(10.0);
    sketch.points[3].1.pos = Point2D::new(80.0, 20.0);
    let flange = flange_along(&sketch);
    assert_eq!(
        error(&build(sketch, flange)),
        Some(&ContourFlangeError::ArcCorner.into())
    );
}

#[test]
fn a_curve_that_crosses_itself_is_refused() {
    let built = build_lines(
        &[
            (0.0, 0.0),
            (50.0, 0.0),
            (50.0, 30.0),
            (20.0, 30.0),
            (20.0, -30.0),
        ],
        |flange| flange,
    );
    assert_eq!(error(&built), Some(&ContourFlangeError::MeetsItself.into()));
    assert_eq!(built.shape.solids().len(), 0);
}

#[test]
fn a_line_that_runs_back_over_the_one_before_is_refused() {
    let built = build_lines(&[(0.0, 0.0), (50.0, 0.0), (10.0, 0.0)], |flange| flange);
    assert_eq!(error(&built), Some(&ContourFlangeError::MeetsItself.into()));
}

#[test]
fn a_sheet_whose_thickness_runs_into_another_leg_is_refused() {
    // The last line ends 3 above the floor, so a sheet of 1 leaves a gap there.
    let hook = [
        (0.0, 0.0),
        (60.0, 0.0),
        (60.0, 40.0),
        (30.0, 40.0),
        (30.0, 3.0),
    ];
    let with = |thickness| {
        build_lines(&hook, |flange| ContourFlange {
            thickness,
            ..flange
        })
    };
    assert_eq!(error(&with(1.0)), None);
    assert_eq!(
        error(&with(4.0)),
        Some(&ContourFlangeError::SheetMeetsItself.into())
    );
    // Touching without overlapping would leave a body that meets itself.
    assert_eq!(
        error(&with(3.0)),
        Some(&ContourFlangeError::SheetMeetsItself.into())
    );
}

#[test]
fn a_line_shorter_than_its_bends_names_the_length_they_need() {
    let built = build_lines(
        &[(0.0, 30.0), (0.0, 0.0), (8.0, 0.0), (8.0, 30.0)],
        |flange| flange,
    );
    assert_eq!(
        error(&built),
        Some(&ContourFlangeError::LineTooShort(Length::mm(10.0)).into())
    );
    assert!(error(&built).unwrap().to_string().contains("need 10 mm"));
}

#[test]
fn a_lip_shorter_than_the_sheet_is_thick_never_blames_the_radius() {
    let lip = |flipped| {
        build_lines(&[(0.0, 1.5), (0.0, 0.0), (30.0, 0.0)], |flange| {
            let bend_radius = 1.0;
            on_side(
                ContourFlange {
                    bend_radius,
                    ..flange
                },
                flipped,
            )
        })
    };
    assert_eq!(
        error(&lip(false)),
        Some(&ContourFlangeError::LineTooShortForThickness(Length::mm(3.0)).into())
    );
    assert_eq!(error(&lip(true)), None);
}

#[test]
fn a_projected_edge_seen_end_on_is_named_as_the_cause() {
    let mut pd = plate();
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .find(|edge| {
            let ends = edge.endpoints().unwrap();
            let (a, b) = (ends.0.point(), ends.1.point());
            a.x().hypot(b.x()) < 1e-9 && (a.y() - b.y()).abs() > 1.0
        })
        .expect("an edge of the plate runs along Y");
    let reference = built
        .names
        .reference(&Shape::from_edge(&edge), &built.shape);
    let reference = std::sync::Arc::new(reference.expect("edges are named"));
    let mut sketch = lines(&[(0.0, 0.0), (1.0, 0.0)]);
    sketch.entities[0].1 = SketchEntity::Projected { reference };
    let flange = flange_along(&sketch);
    pd = after(pd, sketch, flange);
    assert_eq!(
        error(&pd.build()),
        Some(&ContourFlangeError::MissingEdge.into())
    );
}

#[test]
fn closed_and_parted_curves_are_refused() {
    let square = [
        (0.0, 0.0),
        (50.0, 0.0),
        (50.0, 50.0),
        (0.0, 50.0),
        (0.0, 0.0),
    ];
    assert_eq!(
        error(&build_lines(&square, |flange| flange)),
        Some(&ContourFlangeError::Closed.into())
    );
    let parted = build_lines(&LIPPED_U, |mut flange| {
        flange.curve.curves.remove(1);
        flange
    });
    assert_eq!(error(&parted), Some(&ContourFlangeError::Gap.into()));
}

#[test]
fn a_deleted_curve_asks_for_another_pick() {
    let mut sketch = lines(&LIPPED_U);
    let flange = flange_along(&sketch);
    sketch.entities.pop();
    assert_eq!(
        error(&build(sketch, flange)),
        Some(&ProfileError::MissingFlangeCurve.into())
    );
}

#[test]
fn no_curve_yet_builds_nothing_and_fails_nothing() {
    let built = build(lines(&LIPPED_U), ContourFlange::default());
    assert_eq!(error(&built), None);
    assert_eq!(built.shape.solids().len(), 0);
}

#[test]
fn the_width_runs_to_the_picked_side_of_the_sketch() {
    for (side, low, high) in [
        (WidthSide::One, -25.0, 0.0),
        (WidthSide::Symmetric, -12.5, 12.5),
        (WidthSide::Other, 0.0, 25.0),
    ] {
        let built = build_lines(&LIPPED_U, |flange| ContourFlange { side, ..flange });
        let (min, max) = built.shape.enclosing_box().unwrap();
        assert!(
            (min[1] - low).abs() < 1e-3 && (max[1] - high).abs() < 1e-3,
            "{side:?}: {min:?} {max:?}"
        );
    }
}

/// The names of a face, with where the middle of the face lies.
fn places(built: &BuiltModel, tags: &[NameTag]) -> Vec<[f64; 3]> {
    tags.iter()
        .map(|tag| {
            let point = face_with(built, tag).as_face().unwrap().centroid().unwrap();
            [point.x(), point.y(), point.z()]
        })
        .collect()
}

#[test]
fn names_survive_an_added_corner() {
    let both = [SheetFace::Drawn, SheetFace::Offset];
    let kept: Vec<NameTag> = both
        .into_iter()
        .flat_map(|face| [leg(0, face), leg(1, face), bend(0, face), bend(1, face)])
        .chain([end(0, CapSide::Start)])
        .collect();
    let before = build_lines(&LIPPED_U[..4], |flange| flange);
    let after = build_lines(&LIPPED_U, |flange| flange);
    let (before, after) = (places(&before, &kept), places(&after, &kept));
    for (tag, (a, b)) in kept.iter().zip(before.iter().zip(&after)) {
        assert!(
            a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6),
            "{tag:?} moved from {a:?} to {b:?}"
        );
    }
}

/// An edge of the leg `line` between its drawn face and the flank at the start of the width.
fn flank_edge(built: &BuiltModel, line: u128) -> TopoRef {
    let sides = [
        leg(line, SheetFace::Drawn),
        NameTag::ContourFlank {
            side: CapSide::Start,
        },
    ]
    .map(|tag| face_with(built, &tag));
    let edge = sides[0]
        .edges()
        .map(|edge| Shape::from_edge(&edge))
        .find(|edge| {
            sides[1]
                .edges()
                .any(|other| Shape::from_edge(&other).is_same(edge))
        })
        .expect("the two faces share an edge");
    built
        .names
        .reference(&edge, &built.shape)
        .expect("edges are named")
}

#[test]
fn a_fillet_keeps_its_edge_when_a_corner_is_added_before_it() {
    let fillet = |points: &[(f64, f64)], edge: TopoRef| {
        let sketch = lines(points);
        let flange = flange_along(&sketch);
        let mut pd = after(PersistentData::default(), sketch, flange);
        add(
            &mut pd,
            600,
            ModelingOperation::Fillet(Fillet {
                target: FilletTarget::Edges(vec![edge]),
                radius: 0.5,
                more_sets: Vec::new(),
                end: None,
            }),
        );
        pd.build()
    };
    let edge = flank_edge(&build_lines(&LIPPED_U[..4], |flange| flange), 1);
    let built = fillet(&LIPPED_U, edge);
    assert_eq!(error(&built), None);
    assert_eq!(built.warnings.len(), 0, "{:?}", built.warnings);
    assert!(built.shape.volume() < section_area(&LIPPED_U, false, 2.0, 3.0) * 25.0 - 0.01);
}

/// A channel drawn from the middle of its floor outward: lines 0 and 1 to the right, 2 and 3 to the
/// left, where a mirror puts the copies of the first two.
fn mirrored_channel() -> Sketch {
    let mut sketch = lines(&[
        (0.0, 0.0),
        (25.0, 0.0),
        (25.0, 30.0),
        (-25.0, 0.0),
        (-25.0, 30.0),
    ]);
    for (line, start, end) in [(2, 50_000, 50_003), (3, 50_003, 50_004)] {
        sketch.entities[line].1 = SketchEntity::Line {
            start: id(start),
            end: id(end),
        };
    }
    sketch
}

/// The flange along `sketch` that a click on `line` makes of `before`.
fn clicked(sketch: &Sketch, line: u128, before: &ContourFlange) -> ContourFlange {
    let mut flange = flange_along(sketch);
    flange.curve.curves = sketch.connected_chain(id(LINE + line));
    let chain = OpenChain::of(sketch, &flange.curve.curves).expect("the lines are one open chain");
    take_curve(&mut flange, before, &chain);
    flange
}

/// A sketch on the end `tag` of the flange `pd` builds, as step 700.
fn sketch_on_end(pd: &mut PersistentData, tag: &NameTag) {
    let built = pd.build();
    let face = face_with(&built, tag);
    let at = face.as_face().unwrap().centroid().unwrap();
    let plane = SketchPlane::Face {
        reference: Box::new(built.names.reference(&face, &built.shape).unwrap()),
        frame_hint: PlaneFrame::new([at.x(), at.y(), at.z()], [0.0, 1.0, 0.0]),
    };
    let sketch = rect_sketch(plane, 800, (-0.5, -0.5), (0.5, 0.5));
    add(pd, 700, ModelingOperation::Sketch(sketch));
}

/// Where the sketch of [`sketch_on_end`] lies.
fn end_sketch_at(built: &BuiltModel) -> [f64; 3] {
    let (_, frame) = built
        .sketch_frames
        .iter()
        .find(|(step, _)| *step == id(700))
        .expect("the sketch has a plane");
    frame.origin.into()
}

fn change_flange(pd: &mut PersistentData, to: &ContourFlange) {
    let from = pd.steps().iter().find_map(|step| match &step.operation {
        ModelingOperation::ContourFlange(flange) => Some(flange.clone()),
        _ => None,
    });
    for change in from.expect("the part has a flange").changes_to(to) {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(FLANGE),
            change: ModelingChange::ContourFlange(change),
        });
    }
}

#[test]
fn a_mirrored_channel_is_the_same_sheet_picked_from_either_side() {
    let sketch = mirrored_channel();
    let (right, left) = (
        clicked(&sketch, 0, &ContourFlange::default()),
        clicked(&sketch, 2, &ContourFlange::default()),
    );
    assert_ne!(
        right.curve.curves, left.curve.curves,
        "the picks walk it from opposite ends"
    );
    let mut pd = after(PersistentData::default(), sketch.clone(), right);
    let before = pd.build();
    let ends = [end(1, CapSide::End), end(3, CapSide::End)];
    sketch_on_end(&mut pd, &ends[0]);
    let on_end = end_sketch_at(&pd.build());
    change_flange(&mut pd, &left);
    let built = pd.build();
    assert_eq!(error(&built), None);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_close(built.shape.volume(), before.shape.volume());
    for (a, b) in places(&before, &ends).iter().zip(places(&built, &ends)) {
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6));
    }
    assert_eq!(end_sketch_at(&built), on_end);

    let mut flipped = clicked(&sketch, 0, &ContourFlange::default());
    flipped.flip();
    let again = clicked(&sketch, 2, &flipped);
    assert_close(
        build(sketch.clone(), again).shape.volume(),
        build(sketch, flipped).shape.volume(),
    );
}

/// The part along `to` with the sketch picked on the last end of the sheet along `from`.
fn with_picked_end(from: &Sketch, to: Sketch) -> BuiltModel {
    let part = |sketch: Sketch| {
        let flange = flange_along(&sketch);
        after(PersistentData::default(), sketch, flange)
    };
    let mut before = part(from.clone());
    sketch_on_end(
        &mut before,
        &end(from.entities.len() as u128 - 1, CapSide::End),
    );
    let mut changed = part(to);
    add(&mut changed, 700, before.steps()[2].operation.clone());
    changed.build()
}

#[test]
fn a_pick_on_an_end_asks_again_when_a_leg_is_added_or_removed_there() {
    let (channel, lipped) = (lines(&LIPPED_U[..4]), lines(&LIPPED_U));
    for (from, to) in [(&channel, &lipped), (&lipped, &channel)] {
        let built = with_picked_end(from, to.clone());
        assert_eq!(built.shape.solids().len(), 1);
        assert_eq!(
            error(&built),
            Some(&SketchError::Plane(PlaneError::MissingFace).into())
        );
    }
}

#[test]
fn a_pick_on_the_end_of_a_line_drawn_anew_stays_there_with_a_warning() {
    let channel = lines(&LIPPED_U[..4]);
    let mut redrawn = channel.clone();
    redrawn.entities[2].0 = id(LINE + 9);
    let built = with_picked_end(&channel, redrawn);
    assert_eq!(error(&built), None);
    assert!(built.warnings.iter().any(|w| w.step == id(700)));
    let at = end_sketch_at(&built);
    assert!((at[2] - 30.0).abs() < 1e-9, "{at:?}");
}

/// A plate from x 0 to 50 under z 0, over the width of the flange.
fn plate() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XZ),
            100,
            (0.0, -5.0),
            (50.0, 0.0),
        )),
    );
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(1),
            extent: ExtrudeExtent::Blind { depth: 25.0 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        }),
    );
    pd
}

#[test]
fn the_operation_joins_cuts_or_keeps_the_sheet_apart() {
    let sheet = section_area(&LIPPED_U, false, 2.0, 3.0) * 25.0;
    let on_plate = |mode, points: &[(f64, f64)]| {
        let sketch = lines(points);
        let flange = ContourFlange {
            mode,
            ..flange_along(&sketch)
        };
        after(plate(), sketch, flange).build()
    };
    let joined = on_plate(ExtrudeMode::Add, &LIPPED_U);
    assert_eq!(joined.shape.solids().len(), 1);
    assert_close(joined.shape.volume(), 50.0f64.mul_add(125.0, sheet));

    let apart = on_plate(ExtrudeMode::NewBody, &LIPPED_U);
    assert_eq!(apart.bodies.len(), 2);

    let groove = [(-10.0, -3.0), (60.0, -3.0)];
    let cut = on_plate(ExtrudeMode::Subtract, &groove);
    assert_eq!(error(&cut), None);
    assert_close(cut.shape.volume(), 50.0 * 25.0 * 3.0);
}

#[test]
fn a_previewed_flange_hands_out_its_width_and_thickness() {
    let sketch = lines(&[(0.0, 0.0), (40.0, 0.0)]);
    let operation = ModelingOperation::ContourFlange(ContourFlange {
        side: WidthSide::Symmetric,
        ..flange_along(&sketch)
    });
    let mut pd = PersistentData::default();
    add(&mut pd, CURVE, ModelingOperation::Sketch(sketch));
    let name = "Contour flange 1".to_string();
    let session = SessionData {
        draft: Some(StepTool::new_draft(id(FLANGE), name, operation, None, None)),
        ..SessionData::default()
    };
    let preview = pd
        .build_session(&session)
        .preview
        .expect("the draft shows a preview");
    let arrow = |direction| HandleAnchor::Arrow {
        origin: [20.0, 0.0, 0.0],
        direction,
    };
    assert_eq!(preview.handle, Some(arrow([0.0, -0.5, 0.0])));
    assert_eq!(
        preview.number_handles,
        [(Number::Thickness, arrow([0.0, 0.0, 1.0]))]
    );
}

/// The upright face of `built` that looks along `out`.
fn side_facing(built: &BuiltModel, out: [f64; 3]) -> TopoRef {
    let mut faces = built.shape.faces().filter(|face| {
        FaceNormal::Outward.of(face).is_some_and(|normal| {
            let along = [normal.x, normal.y, normal.z];
            let cos: f64 = along.iter().zip(out).map(|(a, b)| a * b).sum();
            cos > 1.0 - 1e-9
        })
    });
    let face = Shape::from_face(&faces.next().expect("a face looks there"));
    let name = built.names.reference(&face, &built.shape);
    name.expect("the face has a name")
}

#[test]
fn a_tiny_bend_far_from_the_origin_is_round() {
    for (bend_radius, far) in [(0.1, 1000.0), (0.5, 2000.0)] {
        for turned in [0.3, 0.6435, 1.1, 2.0_f64] {
            let (sin, cos) = turned.sin_cos();
            let mut block = rect_sketch(
                SketchPlane::World(Plane::XY),
                1000,
                (0.0, 0.0),
                (60.0, 40.0),
            );
            for (_, point) in &mut block.points {
                let Point2D { x, y } = point.pos;
                point.pos = Point2D::new(x * cos - y * sin + far, x * sin + y * cos - far);
            }
            let mut pd = PersistentData::default();
            add(&mut pd, 1, ModelingOperation::Sketch(block));
            let extrude = Extrude {
                sketch_id: id(1),
                extent: ExtrudeExtent::Blind { depth: 5.0 },
                picked_mode: Some(ExtrudeMode::Add),
                regions: RegionSelection::All,
                ..Extrude::default()
            };
            add(&mut pd, 2, ModelingOperation::Extrude(extrude));
            let out = [sin, -cos, 0.0];
            let reference = side_facing(&pd.build(), out);
            let origin = [30.0f64.mul_add(cos, far), 30.0f64.mul_add(sin, -far), 2.5];
            let mut sketch = lines(&[(0.0, 0.0), (50.0, 0.0), (50.0, 30.0), (80.0, 30.0)]);
            sketch.plane = SketchPlane::Offset {
                base: Box::new(SketchPlane::Face {
                    reference: Box::new(reference),
                    frame_hint: PlaneFrame::new(origin, out),
                }),
                distance: 40.0,
            };
            let flange = ContourFlange {
                bend_radius,
                mode: ExtrudeMode::NewBody,
                ..flange_along(&sketch)
            };
            let thickness = flange.thickness;
            let built = after(pd, sketch, flange).build();
            assert!(built.errors.is_empty(), "{}", built.errors[0]);
            assert!(built.shape.is_valid());
            let radii = built
                .shape
                .faces()
                .filter_map(|face| face.cylinder_radius());
            let mut radii: Vec<f64> = radii.collect();
            radii.sort_by(f64::total_cmp);
            assert_eq!(radii.len(), 4, "{radii:?} at {far}, turned by {turned}");
            for (radius, expected) in radii.into_iter().zip([0.0, 0.0, thickness, thickness]) {
                assert_close(radius, bend_radius + expected);
            }
        }
    }
}

#[test]
fn every_field_of_a_contour_flange_changes_on_its_own() {
    let from = ContourFlange::default();
    let to = ContourFlange {
        curve: CurveChain {
            sketch: id(1),
            curves: vec![id(2)],
        },
        right_of: vec![id(2)],
        width: 1.5,
        side: WidthSide::Other,
        thickness: 3.5,
        bend_radius: 4.5,
        mode: ExtrudeMode::NewBody,
    };
    let changes = from.changes_to(&to);
    assert_eq!(changes.len(), 7);
    let mut changed = from;
    for change in changes {
        changed.apply_change(change);
    }
    assert_eq!(changed, to);
}

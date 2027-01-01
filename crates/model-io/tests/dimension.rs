//! What dimensions read from a part and how they lie on the sheet.
//!
//! The part is a plate of 40 x 30 x 8 mm seen from the top, its middle in the middle of the view.
//! The corner at the upper right is cut off by an edge from (20, 5) to (10, 15), and a hole of
//! 6 mm goes through at (-10, 0).
#![cfg(not(target_arch = "wasm32"))]

use drawing_module::{
    Area, Dimension, DimensionText, Finite, ItemRef, LengthUnit, Measures, Ray, Seen, Tolerance,
};
use model_io::dimension::{
    self, confirmed, reference, Flat, Kind, Looking, Mark, Pick, Picker, Refused, Trust,
    Unmeasured, Writing, NO_RAYS,
};
use model_io::font;
use modeling_module::occurrence::Occurrence;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Hole, SketchPoints};
use modeling_module::operation::pattern::{Axis, AxisRef, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use module::DataSection;
use nalgebra::{Isometry3, Vector3};
use project::DataId;
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::Arc;
use uuid::Uuid;
use view_lines::{Curve2, Frame, Item, LineKind, Source, ViewLine};

const TOP: Seen = Seen::Along {
    right: [1, 0, 0],
    up: [0, 1, 0],
};
const MM: Writing = Writing {
    unit: LengthUnit::Millimeters,
    decimals: None,
};
const INCHES: Writing = Writing {
    unit: LengthUnit::Inches,
    decimals: None,
};

fn add(part: &mut PersistentData, id: u128, operation: ModelingOperation) {
    part.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: format!("Step {id}"),
        operation,
        part_number: None,
        folder: None,
        joins_touching: true,
    }));
}

/// Adds a sketch of the closed outlines `loops` on XY, moved down by `below`, as the step `id`.
/// Its points and lines are numbered in their order.
fn outline(part: &mut PersistentData, id: u128, below: f64, loops: &[&[[f64; 2]]]) {
    let number = |of: u128, at: usize, i: usize| {
        Uuid::from_u128(1000 * id + of + 10 * at as u128 + i as u128)
    };
    let mut sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        ..Sketch::default()
    };
    if below != 0.0 {
        sketch.plane = SketchPlane::Offset {
            base: Box::new(sketch.plane),
            distance: -below,
        };
    }
    for (at, corners) in loops.iter().enumerate() {
        for (i, [x, y]) in corners.iter().enumerate() {
            let pos = Point2D::new(*x, *y);
            let point = SketchPoint { pos, fixed: false };
            sketch.points.push((number(100, at, i), point));
            let line = SketchEntity::Line {
                start: number(100, at, i),
                end: number(100, at, (i + 1) % corners.len()),
            };
            sketch.entities.push((number(200, at, i), line));
        }
    }
    add(part, id, ModelingOperation::Sketch(sketch));
}

fn extrude(part: &mut PersistentData, id: u128, sketch: u128, depth: f64, mode: ExtrudeMode) {
    let extrude = Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    };
    add(part, id, ModelingOperation::Extrude(extrude));
}

/// Drills holes of 6 mm through everything at `centers` as the step `id`.
fn drill(part: &mut PersistentData, id: u128, centers: &[[f64; 2]]) {
    let hole = Hole {
        plane: SketchPlane::World(Plane::XY),
        centers: centers.iter().map(|[x, y]| Point2D::new(*x, *y)).collect(),
        extent: ExtrudeExtent::ThroughAll,
        drill: None,
        ..Hole::new(6.0)
    };
    add(part, id, ModelingOperation::Hole(hole));
}

fn built(part: &PersistentData) -> BuiltModel {
    let built = part.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
}

/// The corners of a rectangle.
const fn rectangle(low: [f64; 2], high: [f64; 2]) -> [[f64; 2]; 4] {
    [low, [high[0], low[1]], high, [low[0], high[1]]]
}

/// A plate 8 mm thick with these corners, drilled at `centers`.
fn drilled(corners: &[[f64; 2]], centers: &[[f64; 2]]) -> BuiltModel {
    let mut part = PersistentData::default();
    outline(&mut part, 1, 0.0, &[corners]);
    extrude(&mut part, 2, 1, 8.0, ExtrudeMode::Add);
    if !centers.is_empty() {
        drill(&mut part, 3, centers);
    }
    built(&part)
}

/// The plate, its hole drilled by the step `hole`, or without one.
fn plate(hole: Option<u128>) -> BuiltModel {
    let corners = [
        [-20.0, -15.0],
        [20.0, -15.0],
        [20.0, 5.0],
        [10.0, 15.0],
        [-20.0, 15.0],
    ];
    let mut part = PersistentData::default();
    outline(&mut part, 1, 0.0, &[&corners]);
    extrude(&mut part, 2, 1, 8.0, ExtrudeMode::Add);
    if let Some(step) = hole {
        drill(&mut part, step, &[[-10.0, 0.0]]);
    }
    built(&part)
}

fn looking(seen: Seen, factor: f64) -> Looking {
    let frame = match seen {
        Seen::Along { right, up } => Frame::new(right.map(f64::from), up.map(f64::from)),
        Seen::Iso => Frame::new([1.0, 1.0, 0.0], [-1.0, 1.0, 2.0]),
        Seen::Cut { right, up, .. } => Frame::new(right.map(Finite::get), up.map(Finite::get)),
    };
    Looking {
        frame: frame.unwrap(),
        seen,
        factor,
        middle: [0.0; 2],
        apart: BTreeMap::new(),
        left_out: BTreeSet::new(),
        whole: BTreeSet::new(),
    }
}

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6
}

/// The edge of `model` that shows as `wanted` from the top.
fn found(model: &BuiltModel, wanted: impl Fn(&Flat) -> bool) -> ItemRef {
    let edges = u32::try_from(model.shape.edges().count()).unwrap();
    let mut items =
        (0..edges).filter_map(|edge| reference(model, None, &model.shape, Item::Edge(edge)));
    items
        .find(|item| {
            let flat = looking(TOP, 1.0).items(model, std::slice::from_ref(item));
            wanted(&flat.unwrap()[0])
        })
        .expect("the plate has the edge")
}

/// The straight edge between two corners.
fn edge(model: &BuiltModel, from: [f64; 2], to: [f64; 2]) -> ItemRef {
    found(model, |flat| {
        let ends = &flat.outline()[0];
        ends.len() == 2
            && ((near(ends[0], from) && near(ends[1], to))
                || (near(ends[0], to) && near(ends[1], from)))
    })
}

fn circle(model: &BuiltModel) -> ItemRef {
    found(model, |flat| flat.name() == "Circle")
}

fn bottom(model: &BuiltModel) -> ItemRef {
    edge(model, [-20.0, -15.0], [20.0, -15.0])
}

fn left(model: &BuiltModel) -> ItemRef {
    edge(model, [-20.0, -15.0], [-20.0, 15.0])
}

fn slanted(model: &BuiltModel) -> ItemRef {
    edge(model, [20.0, 5.0], [10.0, 15.0])
}

/// The kinds of dimension `items` can have seen from the top.
fn kinds(model: &BuiltModel, items: &[ItemRef]) -> Vec<Kind> {
    let looking = looking(TOP, 1.0);
    looking.kinds(&looking.items(model, items).unwrap(), None)
}

fn measures(kind: Kind, items: &[ItemRef]) -> Option<Measures> {
    dimension::measures(kind, items, NO_RAYS)
}

/// The dimension a click `at` a place of the view makes of `items`.
fn placed(
    model: &BuiltModel,
    looking: &Looking,
    kind: Kind,
    items: &[ItemRef],
    at: [f64; 2],
) -> Measures {
    let rays = looking.rays(&looking.items(model, items).unwrap(), Some(at));
    dimension::measures(kind, items, rays).unwrap()
}

/// `measures` with its directions to nine digits, since the kernel's last ones differ by build.
fn rounded(mut measures: Measures) -> Measures {
    if let Measures::Angle { rays, .. } = &mut measures {
        for Ray::Toward(way) | Ray::Away(way) | Ray::Along(way) in rays {
            *way = way.map(|at| ((at.get() * 1e9).round() / 1e9).try_into().unwrap());
        }
    }
    measures
}

/// The dimension of `items` with its number `at` a place of the view.
fn mark(
    model: &BuiltModel,
    looking: &Looking,
    kind: Kind,
    items: &[ItemRef],
    at: [f64; 2],
) -> Mark {
    let measured = looking.measure(model, &placed(model, looking, kind, items, at), MM);
    assert_eq!(measured.trust, Trust::Sure);
    measured.mark([at[0] - measured.anchor[0], at[1] - measured.anchor[1]])
}

fn words(model: &BuiltModel, kind: Kind, items: &[ItemRef], writing: Writing) -> String {
    let measured = looking(TOP, 0.5).measure(model, &measures(kind, items).unwrap(), writing);
    assert_eq!(measured.trust, Trust::Sure);
    measured.words().to_owned()
}

fn ends(line: &Curve2) -> [[f64; 2]; 2] {
    let points = line.points(0.01);
    [points[0], *points.last().unwrap()]
}

/// Where the middle of the line of letters lies.
fn middle(mark: &Mark) -> [f64; 2] {
    let [start, end, ..] = mark.text.corners();
    [0, 1].map(|axis| f64::midpoint(start[axis], end[axis]))
}

#[test]
fn what_is_picked_says_which_kinds_there_are() {
    let plate = plate(Some(3));
    let [bottom, left, slanted, circle] = [bottom, left, slanted, circle].map(|of| of(&plate));
    let top = edge(&plate, [-20.0, 15.0], [10.0, 15.0]);
    let of = |items: &[&ItemRef]| {
        let items: Vec<_> = items.iter().map(|item| (*item).clone()).collect();
        kinds(&plate, &items)
    };
    assert_eq!(of(&[&bottom]), [Kind::Aligned]);
    assert_eq!(
        of(&[&slanted]),
        [Kind::Aligned, Kind::Horizontal, Kind::Vertical]
    );
    assert_eq!(of(&[&circle]), [Kind::Diameter, Kind::Radius]);
    assert_eq!(of(&[&bottom, &top]), [Kind::Aligned]);
    assert_eq!(of(&[&bottom, &left]), [Kind::Angle]);
    assert_eq!(of(&[&circle, &left]), [Kind::Aligned]);
    assert_eq!(of(&[&bottom, &bottom]), [], "nothing lies between them");
}

#[test]
fn numbers_are_those_of_the_part_whatever_the_scale() {
    let plate = plate(Some(3));
    let [bottom, left, slanted, circle] = [bottom, left, slanted, circle].map(|of| of(&plate));
    let one =
        |kind, item: &ItemRef, writing| words(&plate, kind, std::slice::from_ref(item), writing);
    assert_eq!(one(Kind::Aligned, &bottom, MM), "40");
    assert_eq!(one(Kind::Aligned, &slanted, MM), "14.14");
    assert_eq!(one(Kind::Horizontal, &slanted, MM), "10");
    assert_eq!(one(Kind::Diameter, &circle, MM), "Ø6");
    assert_eq!(one(Kind::Radius, &circle, MM), "R3");
    // Inches keep their zeros.
    assert_eq!(one(Kind::Aligned, &bottom, INCHES), "1.575");
    assert_eq!(one(Kind::Diameter, &circle, INCHES), "Ø0.236");
    let digits = |decimals, unit| Writing {
        decimals: Some(decimals),
        unit,
    };
    let mm = LengthUnit::Millimeters;
    assert_eq!(one(Kind::Aligned, &slanted, digits(0, mm)), "14");
    assert_eq!(one(Kind::Aligned, &slanted, digits(4, mm)), "14.1421");
    assert_eq!(one(Kind::Aligned, &bottom, digits(4, mm)), "40");
    let four = digits(4, LengthUnit::Inches);
    assert_eq!(one(Kind::Aligned, &bottom, four), "1.5748");

    let two = |a: &ItemRef, b: &ItemRef| words(&plate, Kind::Aligned, &[a.clone(), b.clone()], MM);
    assert_eq!(two(&circle, &left), "10", "square from the middle");
    assert_eq!(two(&circle, &bottom), "15");
}

#[test]
fn the_place_of_the_number_says_which_way_a_slanted_edge_is_measured() {
    let plate = plate(None);
    let looking = looking(TOP, 1.0);
    let slanted = looking.items(&plate, &[slanted(&plate)]).unwrap();
    for (at, kind) in [
        ([15.0, 30.0], Kind::Horizontal),
        ([15.0, -30.0], Kind::Horizontal),
        ([30.0, 10.0], Kind::Vertical),
        ([30.0, 30.0], Kind::Aligned),
        ([15.0, 10.0], Kind::Aligned),
    ] {
        assert_eq!(looking.kind_at(&slanted, None, at), Some(kind), "{at:?}");
    }
    assert_eq!(looking.kind_at(&[], None, [0.0; 2]), None);
}

#[test]
fn a_length_stands_between_two_lines_out_from_its_ends() {
    let plate = plate(None);
    let mark = mark(
        &plate,
        &looking(TOP, 1.0),
        Kind::Aligned,
        &[bottom(&plate)],
        [5.0, -25.0],
    );
    let lines: Vec<_> = mark.lines.iter().map(ends).collect();
    let has = |a: [f64; 2], b: [f64; 2]| {
        (lines.iter())
            .any(|[from, to]| (near(*from, a) && near(*to, b)) || (near(*from, b) && near(*to, a)))
    };
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(has([-20.0, -25.0], [20.0, -25.0]), "{lines:?}");
    // They leave the edge a gap and pass the arrows.
    assert!(has([-20.0, -16.0], [-20.0, -27.0]), "{lines:?}");
    assert!(has([20.0, -16.0], [20.0, -27.0]), "{lines:?}");
    // The arrows point out at the ends and lie between them.
    let tips: Vec<_> = mark.arrows.iter().map(|arrow| arrow[0]).collect();
    assert!(near(tips[0], [-20.0, -25.0]) && near(tips[1], [20.0, -25.0]));
    for arrow in &mark.arrows {
        assert!(arrow[1..].iter().all(|corner| corner[0].abs() < 20.0));
    }
    assert!(near(middle(&mark), [5.0, -24.0]), "above the line");
    assert_eq!(mark.text.words(), "40");
}

#[test]
fn an_upright_number_reads_from_the_right_on_both_sides() {
    let plate = plate(None);
    for x in [-30.0, 30.0] {
        let mark = mark(
            &plate,
            &looking(TOP, 1.0),
            Kind::Aligned,
            &[left(&plate)],
            [x, 0.0],
        );
        assert!(
            (mark.text.turn - FRAC_PI_2).abs() < 1e-9,
            "{}",
            mark.text.turn
        );
        assert!(near(middle(&mark), [x - 1.0, 0.0]), "left of its line");
    }
}

#[test]
fn arrows_of_a_short_length_point_in_from_outside() {
    let plate = plate(None);
    let mark = mark(
        &plate,
        &looking(TOP, 0.1),
        Kind::Aligned,
        &[bottom(&plate)],
        [0.0, -10.0],
    );
    let [low, high] = [mark.arrows[0], mark.arrows[1]];
    assert!(near(low[0], [-2.0, -10.0]) && near(high[0], [2.0, -10.0]));
    assert!(low[1][0] < -2.0 && high[1][0] > 2.0);
    assert_eq!(mark.text.words(), "40");
}

#[test]
fn an_angle_is_the_one_its_number_lies_in() {
    let plate = plate(None);
    let sides = [edge(&plate, [-20.0, 15.0], [10.0, 15.0]), slanted(&plate)];
    for (at, words) in [
        ([5.0, 5.0], "135°"),
        ([20.0, 25.0], "135°"),
        ([25.0, 10.0], "45°"),
        ([-5.0, 20.0], "45°"),
    ] {
        let mark = mark(&plate, &looking(TOP, 1.0), Kind::Angle, &sides, at);
        assert_eq!(mark.text.words(), words, "{at:?}");
        // The arrows lie on the arc around the corner.
        let far = (at[0] - 10.0f64).hypot(at[1] - 15.0);
        for arrow in &mark.arrows {
            let [x, y] = arrow[0];
            assert!(((x - 10.0).hypot(y - 15.0) - far).abs() < 1e-6);
        }
    }
}

#[test]
fn a_circle_has_its_number_on_a_line_through_it_or_beside_it() {
    let plate = plate(Some(3));
    let circle = [circle(&plate)];
    let large = looking(TOP, 5.0);
    let inside = mark(&plate, &large, Kind::Diameter, &circle, [-45.0, 2.0]);
    let around = |arrow: &[[f64; 2]; 3]| {
        let far = (arrow[0][0] + 50.0).hypot(arrow[0][1]);
        assert!((far - 15.0).abs() < 1e-6, "{arrow:?}");
    };
    assert_eq!(inside.arrows.len(), 2);
    inside.arrows.iter().for_each(around);
    let beside = mark(&plate, &large, Kind::Diameter, &circle, [-10.0, 40.0]);
    beside.arrows.iter().for_each(around);
    assert_eq!(beside.text.turn, 0.0, "level on its own line");
    let radius = mark(&plate, &large, Kind::Radius, &circle, [-10.0, 40.0]);
    assert_eq!(radius.arrows.len(), 1);
    radius.arrows.iter().for_each(around);
}

#[test]
fn a_new_number_goes_beside_the_view() {
    let plate = plate(Some(3));
    let looking = looking(TOP, 1.0);
    let view = Area {
        low: [-20.0, -15.0],
        high: [20.0, 15.0],
    };
    for (kind, item) in [
        (Kind::Aligned, bottom(&plate)),
        (Kind::Aligned, left(&plate)),
        (Kind::Diameter, circle(&plate)),
        (Kind::Horizontal, slanted(&plate)),
    ] {
        let measures = measures(kind, std::slice::from_ref(&item)).unwrap();
        let measured = looking.measure(&plate, &measures, MM);
        let mark = measured.mark(measured.beside(view)[0]);
        let clear = |[x, y]: [f64; 2]| x < -20.0 || x > 20.0 || y < -15.0 || y > 15.0;
        let level = kind != Kind::Diameter;
        assert!(
            !level || mark.text.corners().into_iter().all(clear),
            "{:?}",
            mark.text
        );
        if item == bottom(&plate) {
            let other = measured.mark(measured.beside(view)[1]);
            let above = |[_, y]: [f64; 2]| y > 15.0;
            assert!(other.text.corners().into_iter().all(above));
        }
    }
}

#[test]
fn an_iso_view_measures_true_lengths_and_refuses_the_rest() {
    let plate = plate(Some(3));
    let iso = looking(Seen::Iso, 1.0);
    let [bottom, left, circle] = [bottom, left, circle].map(|of| of(&plate));
    let trust = |kind, items: &[ItemRef]| {
        let measured = iso.measure(&plate, &measures(kind, items).unwrap(), MM);
        (measured.trust, measured.words().to_owned())
    };
    let one = std::slice::from_ref;
    assert_eq!(
        trust(Kind::Aligned, one(&bottom)),
        (Trust::Sure, "40".into())
    );
    assert_eq!(
        trust(Kind::Diameter, one(&circle)),
        (Trust::Sure, "Ø6".into())
    );
    for (kind, items) in [
        (Kind::Horizontal, vec![bottom.clone()]),
        (Kind::Aligned, vec![circle, left.clone()]),
        (Kind::Angle, vec![bottom, left]),
    ] {
        let lost = Trust::Lost(Unmeasured::Shortened);
        assert_eq!(trust(kind, &items), (lost, "?".into()));
    }
}

#[test]
fn a_hole_that_is_gone_leaves_its_old_number_struck_where_it_was() {
    let drilled = plate(Some(3));
    let looking = looking(TOP, 1.0);
    let measures = measures(Kind::Diameter, &[circle(&drilled)]).unwrap();
    let before = looking.measure(&drilled, &measures, MM);
    let after = looking.measure(&plate(None), &measures, MM);
    assert_eq!(after.trust, Trust::Lost(Unmeasured::Gone));
    assert_eq!(before.value(), Some(6.0));
    assert_eq!(after.value(), None);
    assert!(near(after.anchor, before.anchor));
    let at = [10.0, 20.0];
    assert_eq!(after.words(), "Ø6");
    let [before, after] = [before.mark(at), after.mark(at)];
    assert_eq!(after.lines.len(), before.lines.len() + 1);
    let [from, to] = ends(after.lines.last().unwrap());
    let wide = font::width("Ø6", model_io::dimension::HEIGHT);
    assert!((to[0] - from[0]).abs() > wide, "through the whole number");
}

#[test]
fn a_hole_drilled_anew_is_likely_the_same_until_confirmed() {
    let looking = looking(TOP, 1.0);
    let drilled = plate(Some(3));
    let item = circle(&drilled);
    let measures = measures(Kind::Diameter, std::slice::from_ref(&item)).unwrap();
    let anew = plate(Some(4));
    let doubted = looking.measure(&anew, &measures, MM);
    assert_eq!(doubted.trust, Trust::Repaired);
    assert_eq!(doubted.words(), "Ø6");
    let right = measures.with_items(|item| confirmed(&anew, &looking, item).unwrap());
    assert_eq!(looking.measure(&anew, &right, MM).trust, Trust::Sure);
    assert_eq!(
        confirmed(&plate(None), &looking, &item),
        None,
        "nothing to confirm"
    );
}

#[test]
fn a_kind_takes_only_as_many_items_as_it_needs() {
    let plate = plate(Some(3));
    let [bottom, circle] = [bottom, circle].map(|of| of(&plate));
    let two = [bottom.clone(), circle.clone()];
    assert!(measures(Kind::Radius, &two).is_none());
    assert!(measures(Kind::Diameter, &two).is_none());
    assert!(measures(Kind::Angle, std::slice::from_ref(&bottom)).is_none());
    assert!(measures(Kind::Aligned, &[]).is_none());
    assert!(measures(Kind::Vertical, &two).is_some());
}

/// A corner of 60 degrees between an edge of `long` along X and one of 20.
fn wedge(long: f64) -> BuiltModel {
    drilled(&[[0.0, 0.0], [long, 0.0], tip()], &[])
}

fn tip() -> [f64; 2] {
    [10.0, 300.0f64.sqrt()]
}

/// Where the number of `measured` lies in the view, saved for `before` at `at` in it.
fn number_at(before: [f64; 2], at: [f64; 2], after: [f64; 2]) -> [f64; 2] {
    [0, 1].map(|axis| at[axis] - before[axis] + after[axis])
}

#[test]
fn an_angle_stays_the_same_one_at_another_scale_and_with_shorter_edges() {
    let long = wedge(100.0);
    let sides = [
        edge(&long, [0.0, 0.0], [100.0, 0.0]),
        edge(&long, [0.0, 0.0], tip()),
    ];
    let one = looking(TOP, 1.0);
    // 10 mm from the corner, in the middle of the angle, of its supplement and of both opposite.
    let [far, up] = [75.0f64.sqrt(), 5.0];
    for (at, words) in [
        ([far, up], "60°"),
        ([-up, far], "120°"),
        ([-far, -up], "60°"),
        ([up, -far], "120°"),
    ] {
        let angle = placed(&long, &one, Kind::Angle, &sides, at);
        let before = one.measure(&long, &angle, MM);
        assert_eq!(before.words(), words);
        for (model, factor) in [(&long, 0.5), (&long, 0.1), (&wedge(20.0), 1.0)] {
            let looking = looking(TOP, factor);
            let after = looking.measure(model, &angle, MM);
            assert_eq!((after.trust, after.words()), (Trust::Sure, words));
            // It keeps its place from the corner, so it stays in its angle.
            let lies = number_at(before.anchor, at, after.anchor);
            assert!(near(lies, at), "{lies:?}");
            let again = placed(model, &looking, Kind::Angle, &sides, lies);
            assert_eq!(rounded(again), rounded(angle.clone()));
        }
    }
}

#[test]
fn an_angle_in_the_middle_of_an_edge_keeps_its_side() {
    let cross = |low: f64, high: f64| {
        let mut part = PersistentData::default();
        outline(&mut part, 1, 0.0, &[&rectangle([-30.0, low], [30.0, high])]);
        extrude(&mut part, 2, 1, 8.0, ExtrudeMode::Add);
        let slant = [[0.0, -40.0], [40.0, 0.0], [45.0, -5.0], [5.0, -45.0]];
        outline(&mut part, 3, -8.0, &[&slant]);
        extrude(&mut part, 4, 3, 8.0, ExtrudeMode::Add);
        built(&part)
    };
    // The right edge of the plate crosses the slanted one 20 mm above its lower end.
    let part = cross(-30.0, 5.0);
    let sides = [
        edge(&part, [30.0, -30.0], [30.0, 5.0]),
        edge(&part, [0.0, -40.0], [40.0, 0.0]),
    ];
    let looking = looking(TOP, 1.0);
    for (at, words) in [([33.0, 0.0], "45°"), ([20.0, -5.0], "135°")] {
        let angle = placed(&part, &looking, Kind::Angle, &sides, at);
        for part in [&part, &cross(-30.0, 60.0), &cross(-12.0, -8.0)] {
            let read = looking.measure(part, &angle, MM);
            assert_eq!((read.trust, read.words()), (Trust::Sure, words));
        }
    }
}

/// A wall and a base `long`, both 10 mm thick, and a narrower gusset with legs of `legs` between
/// them, seen from the front.
fn bracket(long: f64, legs: f64) -> BuiltModel {
    let mut part = PersistentData::default();
    let profile = [
        [0.0, 0.0],
        [long, 0.0],
        [long, 10.0],
        [10.0, 10.0],
        [10.0, 120.0],
        [0.0, 120.0],
    ];
    outline(&mut part, 1, 0.0, &[&profile]);
    extrude(&mut part, 2, 1, 30.0, ExtrudeMode::Add);
    let gusset = [[10.0, 10.0], [10.0 + legs, 10.0], [10.0, 10.0 + legs]];
    outline(&mut part, 3, -10.0, &[&gusset]);
    extrude(&mut part, 4, 3, 10.0, ExtrudeMode::Add);
    built(&part)
}

#[test]
fn an_angle_keeps_its_side_when_its_corner_moves_into_an_edge() {
    let part = bracket(100.0, 90.0);
    let sides = [
        edge(&part, [10.0, 10.0], [100.0, 10.0]),
        edge(&part, [100.0, 10.0], [10.0, 100.0]),
    ];
    let looking = looking(TOP, 1.0);
    for (at, words) in [([80.0, 15.0], "45°"), ([110.0, 20.0], "135°")] {
        let angle = placed(&part, &looking, Kind::Angle, &sides, at);
        for (long, legs) in [(100.0, 90.0), (100.0, 40.0), (250.0, 90.0)] {
            let read = looking.measure(&bracket(long, legs), &angle, MM);
            let read = (read.trust, read.words());
            assert_eq!(read, (Trust::Sure, words), "base {long}, legs {legs}");
        }
    }
}

#[test]
fn a_number_beside_its_angle_has_the_arc_run_on_to_it() {
    let part = wedge(100.0);
    let sides = [
        edge(&part, [0.0, 0.0], [100.0, 0.0]),
        edge(&part, [0.0, 0.0], tip()),
    ];
    let measured = looking(TOP, 1.0).measure(&part, &measures(Kind::Angle, &sides).unwrap(), MM);
    let round = |at: [f64; 2]| {
        let mark = measured.mark(at);
        assert_eq!(mark.text.words(), "60°");
        let arcs = mark.lines.iter().filter_map(|line| match line {
            Curve2::Arc { start, sweep, .. } => Some([*start, start + sweep].map(f64::to_degrees)),
            _ => None,
        });
        arcs.collect::<Vec<_>>()[0]
    };
    let same = |[a, b]: [f64; 2], [c, d]: [f64; 2]| (a - c).abs() < 1e-6 && (b - d).abs() < 1e-6;
    let [far, up] = [30.0 * 75.0f64.sqrt() / 10.0, 15.0];
    assert!(same(round([far, up]), [0.0, 60.0]));
    assert!(
        same(round([-up, far]), [0.0, 120.0]),
        "{:?}",
        round([-up, far])
    );
    assert!(
        same(round([far, -up]), [-30.0, 60.0]),
        "{:?}",
        round([far, -up])
    );
}

/// A plate with holes at `x` in a row, 20 mm from its left edge to the middle.
fn row(wide: f64, x: &[f64]) -> BuiltModel {
    let centers: Vec<_> = x.iter().map(|x| [*x, 15.0]).collect();
    drilled(&rectangle([0.0, 0.0], [wide, 30.0]), &centers)
}

/// The circle around the hole at `x` of a [`row`].
fn rim(model: &BuiltModel, x: f64) -> ItemRef {
    found(model, |flat| {
        flat.name() == "Circle" && near(flat.outline()[0][0], [x + 3.0, 15.0])
    })
}

/// How far the hole a dimension measured is from the left edge, and how sure that is.
fn from_left(before: &BuiltModel, x: f64, after: &BuiltModel) -> (Trust, String) {
    let left = edge(before, [0.0, 0.0], [0.0, 30.0]);
    let measures = measures(Kind::Aligned, &[left, rim(before, x)]).unwrap();
    let measured = looking(TOP, 1.0).measure(after, &measures, MM);
    (measured.trust, measured.words().to_owned())
}

#[test]
fn a_dimension_to_a_hole_stays_on_it_or_says_so_when_another_goes() {
    let three = row(60.0, &[10.0, 20.0, 30.0]);
    let two = row(60.0, &[20.0, 30.0]);
    let (trust, _) = from_left(&three, 10.0, &two);
    assert_ne!(trust, Trust::Sure, "its hole is gone");
    for x in [20.0, 30.0] {
        let same = (Trust::Sure, x.to_string());
        assert_eq!(from_left(&three, x, &two), same, "the hole at {x} stands");
    }
}

#[test]
fn a_hole_drawn_in_place_of_another_keeps_no_dimension_sure() {
    let three = row(60.0, &[10.0, 20.0, 30.0]);
    let redrawn = row(60.0, &[20.0, 30.0, 45.0]);
    let doubts = |x| from_left(&three, x, &redrawn);
    assert_eq!(doubts(10.0).0, Trust::Repaired, "its hole is gone");
    assert_eq!(doubts(20.0), (Trust::Repaired, "20".into()));
    assert_eq!(doubts(30.0), (Trust::Repaired, "30".into()));
}

/// A row drilled at sketch points, with the point ids independent of their order.
fn row_at_points(ids: [u128; 3], x: [f64; 3]) -> BuiltModel {
    let mut part = PersistentData::default();
    outline(&mut part, 1, 0.0, &[&rectangle([0.0; 2], [60.0, 30.0])]);
    extrude(&mut part, 2, 1, 8.0, ExtrudeMode::Add);
    let points = ids.map(Uuid::from_u128);
    let mut sketch = Sketch {
        plane: SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::XY)),
            distance: 8.0,
        },
        ..Sketch::default()
    };
    for (id, x) in points.into_iter().zip(x) {
        let pos = Point2D::new(x, 15.0);
        sketch.points.push((id, SketchPoint { pos, fixed: false }));
    }
    add(&mut part, 3, ModelingOperation::Sketch(sketch));
    let hole = Hole {
        points: Some(SketchPoints {
            sketch: Uuid::from_u128(3),
            points: points.to_vec(),
        }),
        extent: ExtrudeExtent::ThroughAll,
        ..Hole::new(6.0)
    };
    add(&mut part, 4, ModelingOperation::Hole(hole));
    built(&part)
}

#[test]
fn a_shifted_row_can_hide_a_replacement_even_with_as_many_holes() {
    let three = row_at_points([101, 102, 103], [10.0, 20.0, 30.0]);
    // Point 102 is now at 21 after removing the first and adding a fourth,
    // or at 31 after moving all three. Both edits leave the same axes.
    let axes = [21.0, 31.0, 45.0];
    let replaced = row_at_points([102, 103, 104], axes);
    let moved = row_at_points([101, 102, 103], axes);
    for after in [&replaced, &moved] {
        assert_eq!(
            from_left(&three, 20.0, after),
            (Trust::Repaired, "31".into())
        );
        let accepted = confirmed(after, &looking(TOP, 1.0), &rim(&three, 20.0)).unwrap();
        assert_eq!(accepted, rim(after, 31.0));
    }
}

#[test]
fn a_centered_row_can_grow_in_both_directions() {
    let plate = rectangle([-20.0, 0.0], [20.0, 30.0]);
    let before = drilled(&plate, &[[-10.0, 15.0], [0.0, 15.0], [10.0, 15.0]]);
    let after = drilled(&plate, &[[-12.0, 18.0], [0.0, 18.0], [12.0, 18.0]]);
    let base = edge(&before, [-20.0, 0.0], [20.0, 0.0]);
    let distance = measures(Kind::Aligned, &[base, rim(&before, 0.0)]).unwrap();
    let read = looking(TOP, 1.0).measure(&after, &distance, MM);
    assert_eq!((read.trust, read.words()), (Trust::Sure, "18"));
}

#[test]
fn a_row_can_grow_until_a_hole_takes_its_neighbors_place() {
    let three = row(60.0, &[10.0, 20.0, 30.0]);
    let spread = row(90.0, &[15.0, 30.0, 45.0]);
    assert_eq!(
        from_left(&three, 20.0, &spread),
        (Trust::Repaired, "30".into())
    );
    assert_eq!(from_left(&three, 30.0, &spread).0, Trust::Repaired);
}

#[test]
fn an_accepted_dimension_follows_its_hole_from_there_on() {
    let three = row(60.0, &[10.0, 20.0, 30.0]);
    let redrawn = row(60.0, &[20.0, 30.0, 45.0]);
    let item = confirmed(&redrawn, &looking(TOP, 1.0), &rim(&three, 20.0)).unwrap();
    assert_eq!(item, rim(&redrawn, 20.0));
    let left = edge(&redrawn, [0.0, 0.0], [0.0, 30.0]);
    let measures = measures(Kind::Aligned, &[left, item]).unwrap();
    let fewer = row(60.0, &[20.0, 45.0]);
    let measured = looking(TOP, 1.0).measure(&fewer, &measures, MM);
    assert_eq!((measured.trust, measured.words()), (Trust::Sure, "20"));
}

/// A plate `long` with slots across it and a channel along it, all cut from below.
fn channeled(long: f64, slots: &[[f64; 2]]) -> BuiltModel {
    let mut part = PersistentData::default();
    outline(&mut part, 1, 0.0, &[&rectangle([0.0, 0.0], [long, 50.0])]);
    extrude(&mut part, 2, 1, 20.0, ExtrudeMode::Add);
    let slots: Vec<_> = (slots.iter())
        .map(|[from, to]| rectangle([*from, -5.0], [*to, 55.0]))
        .collect();
    let slots: Vec<_> = slots.iter().map(<[_; 4]>::as_slice).collect();
    outline(&mut part, 3, 5.0, &slots);
    extrude(&mut part, 4, 3, 13.0, ExtrudeMode::Subtract);
    outline(
        &mut part,
        5,
        5.0,
        &[&rectangle([-5.0, 20.0], [200.0, 30.0])],
    );
    extrude(&mut part, 6, 5, 9.0, ExtrudeMode::Subtract);
    built(&part)
}

#[test]
fn a_dimension_on_one_of_several_edges_between_two_faces_doubts_when_there_are_more() {
    let part = channeled(100.0, &[[40.0, 60.0]]);
    let second = found(&part, |flat| {
        let ends = &flat.outline()[0];
        ends.len() == 2 && near(ends[0], [60.0, 20.0]) && near(ends[1], [100.0, 20.0])
            || ends.len() == 2 && near(ends[1], [60.0, 20.0]) && near(ends[0], [100.0, 20.0])
    });
    let measures = measures(Kind::Aligned, &[second]).unwrap();
    let read = |model: &BuiltModel| {
        let measured = looking(TOP, 1.0).measure(model, &measures, MM);
        (measured.trust, measured.words().to_owned())
    };
    assert_eq!(read(&part), (Trust::Sure, "40".into()));
    let longer = channeled(110.0, &[[40.0, 60.0]]);
    assert_eq!(read(&longer), (Trust::Sure, "50".into()));
    let slotted = channeled(110.0, &[[40.0, 60.0], [20.0, 30.0]]);
    let (trust, words) = read(&slotted);
    assert_eq!(trust, Trust::Repaired, "{words}");
}

/// `corners` turned by `degrees` to the left around `middle`.
fn turned(corners: [[f64; 2]; 4], middle: [f64; 2], degrees: f64) -> [[f64; 2]; 4] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    corners.map(|[x, y]| {
        let [x, y] = [x - middle[0], y - middle[1]];
        [middle[0] + x * cos - y * sin, middle[1] + x * sin + y * cos]
    })
}

#[test]
fn a_dimension_on_an_edge_never_goes_to_the_next_one_unsaid_when_their_wall_turns() {
    // A plate with a slot across it and a channel along Y, turned around the end of its left wall.
    let channeled = |degrees: f64| {
        let mut part = PersistentData::default();
        outline(&mut part, 1, 0.0, &[&rectangle([0.0; 2], [50.0, 100.0])]);
        extrude(&mut part, 2, 1, 20.0, ExtrudeMode::Add);
        outline(&mut part, 3, 5.0, &[&rectangle([-5.0, 30.0], [55.0, 50.0])]);
        extrude(&mut part, 4, 3, 13.0, ExtrudeMode::Subtract);
        let channel = rectangle([20.0, -20.0], [30.0, 200.0]);
        let channel = turned(channel, [20.0, 0.0], degrees);
        outline(&mut part, 5, 5.0, &[&channel]);
        extrude(&mut part, 6, 5, 9.0, ExtrudeMode::Subtract);
        built(&part)
    };
    let straight = channeled(0.0);
    for (ends, long, turned) in [([0.0, 30.0], "30", "30.04"), ([50.0, 100.0], "50", "50.07")] {
        let item = edge(&straight, [20.0, ends[0]], [20.0, ends[1]]);
        let measures = measures(Kind::Aligned, &[item]).unwrap();
        for (degrees, right) in [(0.0, long), (3.0, turned), (-3.0, turned)] {
            let read = looking(TOP, 1.0).measure(&channeled(degrees), &measures, MM);
            println!(
                "{long} turned by {degrees}: {:?} {}",
                read.trust,
                read.words()
            );
            let is_right = read.trust == Trust::Sure && read.words() == right;
            assert!(is_right || read.trust == Trust::Repaired && degrees > 0.0);
        }
    }
}

#[test]
fn a_dimension_on_an_edge_of_a_flat_never_goes_to_the_other_one_unsaid_when_the_flat_turns() {
    // A bar of 20 mm on a plate, with a flat 6 mm from its axis that faces to the right.
    let bar = |degrees: f64| {
        let mut part = PersistentData::default();
        outline(&mut part, 1, 0.0, &[&rectangle([-20.0; 2], [20.0; 2])]);
        extrude(&mut part, 2, 1, 8.0, ExtrudeMode::Add);
        let center = Uuid::from_u128(3100);
        let point = SketchPoint {
            pos: Point2D::new(0.0, 0.0),
            fixed: false,
        };
        let around = SketchEntity::Circle {
            center,
            radius: 10.0,
        };
        let round = Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: vec![(center, point)],
            entities: vec![(Uuid::from_u128(3200), around)],
            ..Sketch::default()
        };
        add(&mut part, 3, ModelingOperation::Sketch(round));
        extrude(&mut part, 4, 3, 50.0, ExtrudeMode::Add);
        let away = turned(rectangle([6.0, -15.0], [15.0, 15.0]), [0.0; 2], degrees);
        outline(&mut part, 5, -20.0, &[&away]);
        extrude(&mut part, 6, 5, 40.0, ExtrudeMode::Subtract);
        built(&part)
    };
    let straight = bar(0.0);
    let bottom = edge(&straight, [-20.0, -20.0], [20.0, -20.0]);
    for (y, was) in [(-8.0, "12"), (8.0, "28")] {
        let item = edge(&straight, [6.0, y], [6.0, y]);
        let measures = measures(Kind::Aligned, &[bottom.clone(), item]).unwrap();
        for degrees in [0.0f64, 3.0, -3.0] {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let right = 20.0 + 6.0 * sin + y * cos;
            let read = looking(TOP, 1.0).measure(&bar(degrees), &measures, MM);
            println!(
                "{was} turned by {degrees}: {:?} {}",
                read.trust,
                read.words()
            );
            let off = (read.words().parse::<f64>().unwrap() - right).abs();
            let is_right = read.trust == Trust::Sure && off < 0.01;
            assert!(is_right || read.trust == Trust::Repaired && degrees > 0.0);
        }
    }
}

#[test]
fn a_changed_length_leaves_the_dimensions_of_every_hole_sure() {
    let at = [10.0, 20.0, 30.0, 40.0];
    let before = row(60.0, &at);
    let wider = row(75.0, &at);
    let spread = row(75.0, &at.map(|x| x * 1.1));
    for x in at {
        let same = (Trust::Sure, x.to_string());
        assert_eq!(from_left(&before, x, &wider), same);
        let moved = (Trust::Sure, (x * 1.1).round().to_string());
        assert_eq!(from_left(&before, x, &spread), moved);
    }
}

#[test]
fn edges_almost_parallel_have_a_distance_and_no_angle_written_as_none() {
    // The upper edge of 40 mm rises by `rise`.
    let plate = |rise: f64| {
        let corners = [[0.0, 0.0], [40.0, 0.0], [40.0, 30.0 + rise], [0.0, 30.0]];
        drilled(&corners, &[])
    };
    let sides = |model: &BuiltModel, rise: f64| {
        [
            edge(model, [0.0, 0.0], [40.0, 0.0]),
            edge(model, [40.0, 30.0 + rise], [0.0, 30.0]),
        ]
    };
    for (rise, expected) in [
        (1e-5, vec![Kind::Aligned]),
        (0.01, vec![]),
        (0.1, vec![Kind::Angle]),
    ] {
        let part = plate(rise);
        assert_eq!(kinds(&part, &sides(&part, rise)), expected, "{rise}");
    }
    let looking = looking(TOP, 1.0);
    let part = plate(0.01);
    let items = looking.items(&part, &sides(&part, 0.01)).unwrap();
    assert_eq!(looking.refused(&items), Refused::AlmostParallel);
    assert_eq!(looking.kinds(&items, Some(3)), [Kind::Angle], "0.014°");

    // No change below the limit takes a number.
    let part = plate(3.9e-4);
    let distance = measures(Kind::Aligned, &sides(&part, 3.9e-4)).unwrap();
    for rise in [0.0, 3.9e-4, 7.8e-4] {
        let read = looking.measure(&plate(rise), &distance, MM);
        assert_eq!((read.trust, read.words()), (Trust::Sure, "30"), "{rise}");
    }
}

#[test]
fn an_edge_seen_at_an_angle_says_how_long_it_is() {
    let plate = plate(None);
    let front = looking(
        Seen::Along {
            right: [1, 0, 0],
            up: [0, 0, 1],
        },
        0.5,
    );
    let long = |looking: &Looking, item: ItemRef, writing| {
        let items = looking.items(&plate, &[item]).unwrap();
        looking.true_length(&items, writing)
    };
    let read = front.measure(
        &plate,
        &measures(Kind::Aligned, &[slanted(&plate)]).unwrap(),
        MM,
    );
    assert_eq!(read.words(), "10", "as the view shows it");
    assert_eq!(long(&front, slanted(&plate), MM), Some("14.14".into()));
    assert_eq!(long(&front, slanted(&plate), INCHES), Some("0.557".into()));
    assert_eq!(long(&front, bottom(&plate), MM), None);
    assert_eq!(long(&looking(TOP, 0.5), slanted(&plate), MM), None);
    assert_eq!(long(&looking(Seen::Iso, 0.5), slanted(&plate), MM), None);
}

#[test]
fn the_number_before_formatting_keeps_mm_and_degrees_even_in_inches() {
    let model = plate(Some(3));
    let view = looking(TOP, 0.5);
    let read = |kind, items: &[ItemRef]| {
        let measures = placed(&model, &view, kind, items, [2.5, 2.5]);
        view.measure(&model, &measures, INCHES).value().unwrap()
    };
    assert!((read(Kind::Aligned, &[slanted(&model)]) - 10.0 * 2.0_f64.sqrt()).abs() < 1e-8);
    assert!((read(Kind::Diameter, &[circle(&model)]) - 6.0).abs() < 1e-8);
    assert!((read(Kind::Radius, &[circle(&model)]) - 3.0).abs() < 1e-8);
    let sides = [edge(&model, [-20.0, 15.0], [10.0, 15.0]), slanted(&model)];
    assert!((read(Kind::Angle, &sides) - 135.0).abs() < 1e-8);
}

/// What `item` reads with `tolerance` and `text`, and its number alone.
fn read(
    model: &BuiltModel,
    (kind, items): (Kind, &[ItemRef]),
    unit: LengthUnit,
    tolerance: Option<Tolerance>,
    text: Option<DimensionText>,
) -> (String, String) {
    let view = looking(TOP, 0.5);
    let mut dimension = Dimension {
        id: Uuid::nil(),
        view: Uuid::nil(),
        measures: placed(model, &view, kind, items, [2.5, 2.5]),
        at: [Finite::ZERO; 2],
        decimals: None,
        tolerance: None,
        text,
    };
    dimension.give(tolerance);
    let measured = view.read(model, &dimension, unit);
    (measured.words().to_owned(), measured.number().to_owned())
}

fn finite(number: f64) -> Finite {
    number.try_into().unwrap()
}

fn limits(upper: f64, lower: f64) -> Tolerance {
    let [upper, lower] = [upper, lower].map(finite);
    Tolerance::Limits { upper, lower }
}

#[test]
fn a_tolerance_stands_behind_the_number_with_the_digits_it_needs() {
    let model = plate(Some(3));
    let [bottom, circle] = [bottom(&model), circle(&model)];
    let symmetric = |off| Tolerance::Symmetric(finite(off));
    let one = |kind, item: &ItemRef, unit, tolerance| {
        let items = std::slice::from_ref(item);
        read(&model, (kind, items), unit, Some(tolerance), None).0
    };
    let (mm, inches) = (LengthUnit::Millimeters, LengthUnit::Inches);
    for (tolerance, reads) in [
        (symmetric(0.1), "40 ±0.1"),
        (symmetric(0.0125), "40 ±0.0125"),
        (symmetric(2.0), "40 ±2"),
        (limits(0.2, -0.1), "40 +0.2/-0.1"),
        (limits(0.0, -0.05), "40 0/-0.05"),
        (limits(0.2, 0.1), "40 +0.2/+0.1"),
        (limits(0.1, -0.1), "40 ±0.1"),
        (Tolerance::Fit("h9".into()), "40 h9"),
    ] {
        assert_eq!(one(Kind::Aligned, &bottom, mm, tolerance), reads);
    }
    let fit = Tolerance::Fit("H7/g6".into());
    assert_eq!(one(Kind::Diameter, &circle, mm, fit), "Ø6 H7/g6");
    // In inches with the zeros of the number.
    let half = one(Kind::Aligned, &bottom, inches, symmetric(0.127));
    assert_eq!(half, "1.575 ±0.005");
    let limits = one(Kind::Aligned, &bottom, inches, limits(0.254, -0.0127));
    assert_eq!(limits, "1.5748 +0.0100/-0.0005");

    let sides = [edge(&model, [-20.0, 15.0], [10.0, 15.0]), slanted(&model)];
    let sides = (Kind::Angle, &sides[..]);
    let angle = read(&model, sides, inches, Some(symmetric(0.5)), None).0;
    assert_eq!(angle, "135° ±0.5°");
}

#[test]
fn an_own_text_stands_around_the_number_or_hides_it() {
    let model = plate(Some(3));
    let circle = [circle(&model)];
    let reads = |tolerance, text| {
        let of = (Kind::Diameter, &circle[..]);
        read(&model, of, LengthUnit::Millimeters, tolerance, Some(text))
    };
    let around = |before: &str, after: &str| DimensionText::Around {
        before: before.into(),
        after: after.into(),
    };
    let number = String::from("Ø6");
    let fit = Some(Tolerance::Fit("H7".into()));
    let all = reads(fit, around("4x ", " through"));
    assert_eq!(all, ("4x Ø6 H7 through".into(), number.clone()));
    let own = DimensionText::Instead("see note".into());
    assert_eq!(reads(None, own), ("see note".into(), number));
}

/// A plate `width` wide and its bottom edge.
fn wide(width: f64) -> (BuiltModel, ItemRef) {
    let model = drilled(&rectangle([0.0, 0.0], [width, 10.0]), &[]);
    let bottom = edge(&model, [0.0, 0.0], [width, 0.0]);
    (model, bottom)
}

#[test]
fn a_number_is_as_fine_as_its_tolerance() {
    let symmetric = |off| Tolerance::Symmetric(finite(off));
    let (mm, inches) = (LengthUnit::Millimeters, LengthUnit::Inches);
    for (width, unit, tolerance, reads) in [
        (12.345, mm, symmetric(0.001), "12.345 ±0.001"),
        (12.345, mm, symmetric(0.1), "12.35 ±0.1"),
        (20.004, mm, symmetric(0.003), "20.004 ±0.003"),
        (20.004, mm, limits(0.0, -0.002), "20.004 0/-0.002"),
        (20.0, mm, symmetric(0.0001), "20 ±0.0001"),
        (40.0, inches, symmetric(0.00254), "1.5748 ±0.0001"),
        (40.0, inches, symmetric(0.127), "1.575 ±0.005"),
    ] {
        let (model, bottom) = wide(width);
        let (words, _) = read(
            &model,
            (Kind::Aligned, &[bottom]),
            unit,
            Some(tolerance),
            None,
        );
        assert_eq!(words, reads);
    }
    let model = drilled(&[[0.0, 0.0], [100.0, 0.0], [100.0, 57.8]], &[]);
    let sides = [[100.0, 0.0], [100.0, 57.8]].map(|end| edge(&model, [0.0, 0.0], end));
    let of = (Kind::Angle, &sides[..]);
    let (words, _) = read(&model, of, mm, Some(symmetric(0.01)), None);
    assert_eq!(words, "149.97° ±0.01°");
}

#[test]
fn decimals_someone_chose_stay_and_tell_what_they_round_away() {
    let (model, bottom) = wide(12.345);
    let view = looking(TOP, 0.5);
    let mut dimension = Dimension {
        id: Uuid::nil(),
        view: Uuid::nil(),
        measures: placed(&model, &view, Kind::Aligned, &[bottom], [2.5, 2.5]),
        at: [Finite::ZERO; 2],
        decimals: Some(1),
        tolerance: None,
        text: None,
    };
    let read = |dimension: &Dimension, unit| {
        let read = view.read(&model, dimension, unit);
        (read.words().to_owned(), read.finer().map(str::to_owned))
    };
    let mm = LengthUnit::Millimeters;
    assert_eq!(read(&dimension, mm), ("12.3".into(), None));
    dimension.give(Some(Tolerance::Symmetric(finite(0.001))));
    let finer = Some("12.345".into());
    assert_eq!(read(&dimension, mm), ("12.3 ±0.001".into(), finer));
    dimension.decimals = Some(3);
    assert_eq!(read(&dimension, mm), ("12.345 ±0.001".into(), None));
    // A zero more or less is no other size.
    dimension.decimals = Some(4);
    let inches = read(&dimension, LengthUnit::Inches);
    assert_eq!(inches, ("0.4860 ±0.000039".into(), Some("0.486024".into())));
    dimension.decimals = None;
    assert_eq!(read(&dimension, mm), ("12.345 ±0.001".into(), None));
    // A number never showed more than six, unlike its tolerance in inches.
    dimension.decimals = Some(9);
    let (inches, _) = read(&dimension, LengthUnit::Inches);
    assert_eq!(inches, "0.486024 ±0.000039370");
}

#[test]
fn no_text_beside_a_number_makes_another_number_of_it() {
    let model = plate(Some(3));
    let circle = [circle(&model)];
    let reads = |tolerance: Option<Tolerance>, [before, after]: [&str; 2]| {
        let text = DimensionText::Around {
            before: before.into(),
            after: after.into(),
        };
        let of = (Kind::Diameter, &circle[..]);
        read(&model, of, LengthUnit::Millimeters, tolerance, Some(text)).0
    };
    let off = || Some(Tolerance::Symmetric(finite(0.1)));
    for (tolerance, text, words) in [
        (None, ["4x", ""], "4x Ø6"),
        (None, ["4x ", ""], "4x Ø6"),
        (None, ["", "5"], "Ø6 5"),
        (None, ["1.", ",5"], "1. Ø6 ,5"),
        (None, ["(", ")"], "(Ø6)"),
        (None, ["", ", see note"], "Ø6, see note"),
        (off(), ["", "5"], "Ø6 ±0.1 5"),
        (off(), ["", " typ."], "Ø6 ±0.1 typ."),
    ] {
        assert_eq!(reads(tolerance, text), words);
    }
    let sides = [edge(&model, [-20.0, 15.0], [10.0, 15.0]), slanted(&model)];
    let text = DimensionText::Around {
        before: String::new(),
        after: "5".into(),
    };
    let of = (Kind::Angle, &sides[..]);
    let (words, _) = read(&model, of, LengthUnit::Millimeters, None, Some(text));
    assert_eq!(words, "135° 5");
}

/// Seen from the front, with all before `y` cut away.
fn cut_open(y: f64) -> Looking {
    let seen = Seen::Cut {
        right: [1.0, 0.0, 0.0].map(finite),
        up: [0.0, 0.0, 1.0].map(finite),
        depth: finite(-y),
    };
    looking(seen, 1.0)
}

/// What a click on the line between two places where `looking` cuts a face of `model` picks.
fn click(model: &BuiltModel, looking: &Looking, ends: [[f64; 2]; 2]) -> Pick {
    let line = |face| ViewLine {
        curve: Curve2::Line(ends),
        kind: LineKind::Edge,
        hidden: false,
        from: Source {
            solid: 0,
            item: Item::Cut(face),
        },
    };
    let is_on = |pick: &Pick| {
        let flat = looking.items(model, std::slice::from_ref(&pick.beside));
        let flat = flat.and_then(|flat| flat.into_iter().next());
        flat.is_some_and(|flat| {
            // On the line of the face, which can be longer than what was clicked.
            let outline = &flat.outline()[0];
            let [from, to] = [outline[0], outline[outline.len() - 1]];
            ends.iter().all(|at| {
                let at = at.map(|v| v * looking.factor);
                let whole = (to[0] - from[0]).hypot(to[1] - from[1]);
                let parts = [from, to].map(|end| (at[0] - end[0]).hypot(at[1] - end[1]));
                (parts[0] + parts[1] - whole).abs() < 1e-6
            })
        })
    };
    let faces = u32::try_from(model.shape.faces().count()).unwrap();
    let mut picker = Picker::new(model, looking);
    let mut picks = (0..faces).filter_map(|face| picker.picked((None, &model.shape), &line(face)));
    picks.find(is_on).expect("the cut has the line")
}

/// The number and its trust that `items` read in `model`, the first kind they can have.
fn reads(model: &BuiltModel, looking: &Looking, items: &[ItemRef]) -> (Trust, String) {
    let flat = looking.items(model, items).unwrap();
    let kind = looking.kinds(&flat, None)[0];
    let measures = dimension::measures(kind, items, NO_RAYS).unwrap();
    let read = looking.measure(model, &measures, MM);
    (read.trust, read.words().to_owned())
}

/// The block of 40 x 30 x 8 mm with a hole of 6 mm at `x` that goes through it upright.
fn holed(x: f64) -> BuiltModel {
    drilled(&rectangle([-20.0, -15.0], [20.0, 15.0]), &[[x, 0.0]])
}

#[test]
fn two_clicks_on_the_lines_of_a_wall_beside_a_hole_read_its_thickness() {
    let model = holed(-10.0);
    let cut = cut_open(0.0);
    let click = |x: f64| click(&model, &cut, [[x, 0.0], [x, 8.0]]);
    let [end, near, far, other] = [-20.0, -13.0, -7.0, 20.0].map(click);
    let sure = |number: &str| (Trust::Sure, number.to_owned());
    let between = |a: &Pick, b: &Pick| {
        let items = [a, b].map(|pick| pick.beside.clone());
        [&model, &holed(-9.0)].map(|model| reads(model, &cut, &items))
    };
    assert_eq!(between(&end, &near), [sure("7"), sure("8")]);
    assert_eq!(between(&far, &other), [sure("27"), sure("26")]);
    assert_eq!(between(&near, &far), [sure("6"), sure("6")]);
    // Off the axis the hole is narrower, and the wall as thick as it is there.
    let wall = [&end, &near].map(|pick| pick.beside.clone());
    let read = cut_open(1.8);
    assert_eq!(reads(&model, &read, &wall), sure("7.6"));

    // One click on the wall of the hole still reads the hole.
    let flat = cut.items(&model, &near.alone).unwrap();
    assert_eq!(near.alone, far.alone);
    assert_eq!(flat[0].name(), "Round face");
    assert_eq!(reads(&model, &cut, &near.alone), sure("Ø6"));
}

#[test]
fn a_click_on_one_piece_of_a_face_a_hole_splits_reads_that_piece() {
    let model = holed(-10.0);
    let cut = cut_open(0.0);
    let wall = click(&model, &cut, [[-20.0, 0.0], [-13.0, 0.0]]);
    let rest = click(&model, &cut, [[-7.0, 0.0], [20.0, 0.0]]);
    assert_eq!(
        reads(&model, &cut, &wall.alone),
        (Trust::Sure, "7".to_owned())
    );
    assert_eq!(
        reads(&holed(-9.0), &cut, &wall.alone),
        (Trust::Sure, "8".to_owned())
    );
    assert_eq!(
        reads(&model, &cut, &rest.alone),
        (Trust::Sure, "27".to_owned())
    );
    // Where nothing splits it, it is one line and reads as before.
    let whole = click(&model, &cut_open(5.0), [[-20.0, 0.0], [20.0, 0.0]]);
    assert_eq!(whole.alone, std::slice::from_ref(&whole.beside));
    assert!(whole.beside.cut.is_none());
    // Another body that lies on it covers a part of the line, but doesn't split it.
    let covered = click(&model, &cut_open(5.0), [[-20.0, 0.0], [4.0, 0.0]]);
    assert_eq!(covered.alone, whole.alone);
}

/// A rod of 20 mm upright on the origin, drilled 6 mm wide along its axis moved by `off`.
fn tube(off: f64) -> BuiltModel {
    let [center, circle] = [101, 201].map(Uuid::from_u128);
    let mut part = PersistentData::default();
    let pos = Point2D::new(0.0, 0.0);
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(center, SketchPoint { pos, fixed: false })],
        entities: vec![(
            circle,
            SketchEntity::Circle {
                center,
                radius: 10.0,
            },
        )],
        ..Sketch::default()
    };
    add(&mut part, 1, ModelingOperation::Sketch(sketch));
    extrude(&mut part, 2, 1, 8.0, ExtrudeMode::Add);
    drill(&mut part, 3, &[[off, 0.0]]);
    built(&part)
}

#[test]
fn both_walls_of_a_tube_read_their_thickness_and_go_with_its_hole() {
    let model = tube(0.0);
    let cut = cut_open(0.0);
    let click = |x: f64| click(&model, &cut, [[x, 0.0], [x, 8.0]]).beside;
    let [left, right] = [[-10.0, -3.0], [3.0, 10.0]].map(|wall| wall.map(click));
    let sure = |number: &str| (Trust::Sure, number.to_owned());
    for wall in [&left, &right] {
        assert_eq!(reads(&model, &cut, wall), sure("7"));
    }
    let moved = tube(2.0);
    assert_eq!(reads(&moved, &cut, &left), sure("9"));
    assert_eq!(reads(&moved, &cut, &right), sure("5"));
    // Past the hole nothing is left of its side, and the number does not pass for a sure one.
    let measures = dimension::measures(Kind::Aligned, &left, NO_RAYS).unwrap();
    let past = cut_open(4.0).measure(&model, &measures, MM);
    assert_eq!(past.trust, Trust::Lost(Unmeasured::CutAway));
}

/// The plate with a hole of 6 mm at -10, whatever is taken out of it next to that, cut through its
/// middle.
fn beside_the_hole(others: impl Fn(&mut PersistentData)) -> BuiltModel {
    let mut part = PersistentData::default();
    let block = rectangle([-20.0, -15.0], [20.0, 15.0]);
    outline(&mut part, 1, 0.0, &[&block]);
    extrude(&mut part, 2, 1, 8.0, ExtrudeMode::Add);
    drill(&mut part, 3, &[[-10.0, 0.0]]);
    others(&mut part);
    built(&part)
}

/// A slot 4 mm wide along the cut, from one `x` to the other.
fn slot(from: f64, to: f64) -> impl Fn(&mut PersistentData) {
    move |part| {
        outline(part, 4, 1.0, &[&rectangle([from, -2.0], [to, 2.0])]);
        extrude(part, 5, 4, 10.0, ExtrudeMode::Subtract);
    }
}

#[test]
fn a_wall_never_jumps_to_the_other_side_of_its_hole() {
    let cut = cut_open(0.0);
    let trust = |model: &BuiltModel, items: &[ItemRef]| {
        let measures = dimension::measures(Kind::Aligned, items, NO_RAYS).unwrap();
        cut.measure(model, &measures, MM).trust
    };
    let gone = Trust::Lost(Unmeasured::CutAway);
    let one_hole = beside_the_hole(|_| ());
    let left = click(&one_hole, &cut, [[-20.0, 0.0], [-13.0, 0.0]]).alone;
    let right = click(&one_hole, &cut, [[-7.0, 0.0], [20.0, 0.0]]).alone;
    let sure = |number: &str| (Trust::Sure, number.to_owned());

    let second = |x: f64| beside_the_hole(move |part| drill(part, 4, &[[x, 0.0]]));
    let slotted = |from, to| beside_the_hole(slot(from, to));
    for (what, model, taken, other, number) in [
        ("a hole to the left", second(-14.0), &left, &right, "27"),
        (
            "a slot to the left",
            slotted(-16.0, -10.0),
            &left,
            &right,
            "27",
        ),
        ("a hole to the right", second(-6.0), &right, &left, "7"),
        (
            "a slot to the right",
            slotted(-10.0, 5.0),
            &right,
            &left,
            "7",
        ),
    ] {
        assert_eq!(trust(&model, taken), gone, "{what}");
        assert_eq!(reads(&model, &cut, other), sure(number), "{what}");
    }

    // Picked where a slot had already opened the hole, and the slot changes sides.
    let to_the_right = slotted(-10.0, 5.0);
    let left = click(&to_the_right, &cut, [[-20.0, 0.0], [-13.0, 0.0]]).alone;
    assert_eq!(reads(&to_the_right, &cut, &left), sure("7"));
    assert_eq!(trust(&slotted(-16.0, -10.0), &left), gone);
    assert_eq!(reads(&one_hole, &cut, &left), sure("7"));
}

#[test]
fn the_walls_beside_the_copies_of_a_hole_stay_theirs() {
    let cut = cut_open(0.0);
    let source = || PatternSource::Features(vec![Uuid::from_u128(3)]);
    let row = |spacing: f64| Pattern::Linear {
        source: source(),
        direction: Axis::picked(AxisRef::World(WorldAxis::X)),
        count: 3,
        spacing,
        second: None,
    };
    let around = || Pattern::Circular {
        source: source(),
        axis: Axis::picked(AxisRef::World(WorldAxis::Z)),
        count: 2,
        angle: 2.0 * PI,
    };
    let mirror = || Pattern::Mirror {
        source: source(),
        plane: SketchPlane::World(Plane::YZ),
    };
    let copied = |pattern: Pattern, slot: Option<[f64; 2]>| {
        beside_the_hole(|part| {
            add(part, 6, ModelingOperation::Pattern(pattern.clone()));
            if let Some([from, to]) = slot {
                self::slot(from, to)(part);
            }
        })
    };
    let sure = |number: &str| (Trust::Sure, number.to_owned());
    let gone = |model: &BuiltModel, items: &[ItemRef]| {
        let measures = dimension::measures(Kind::Aligned, items, NO_RAYS).unwrap();
        cut.measure(model, &measures, MM).trust == Trust::Lost(Unmeasured::CutAway)
    };
    // The holes stand at -10, 0 and 10, and each copy brings its own sides along.
    let model = copied(row(10.0), None);
    let between = click(&model, &cut, [[3.0, 0.0], [7.0, 0.0]]).alone;
    let last = click(&model, &cut, [[13.0, 0.0], [20.0, 0.0]]).alone;
    assert_eq!(reads(&model, &cut, &between), sure("4"));
    assert_eq!(reads(&model, &cut, &last), sure("7"));
    let closer = copied(row(9.0), None);
    assert_eq!(reads(&closer, &cut, &between), sure("3"));
    assert_eq!(reads(&closer, &cut, &last), sure("9"));
    // They run into each other, so nothing is left between them.
    let merged = dimension::measures(Kind::Aligned, &between, NO_RAYS).unwrap();
    let merged = cut.measure(&copied(row(5.0), None), &merged, MM);
    assert!(matches!(merged.trust, Trust::Lost(_)));

    for pattern in [mirror(), around()] {
        let model = copied(pattern.clone(), None);
        let wall = click(&model, &cut, [[13.0, 0.0], [20.0, 0.0]]).alone;
        let between = click(&model, &cut, [[-7.0, 0.0], [7.0, 0.0]]).alone;
        assert_eq!(reads(&model, &cut, &wall), sure("7"));
        assert_eq!(reads(&model, &cut, &between), sure("14"));
        let slotted = copied(pattern.clone(), Some([10.0, 16.0]));
        assert!(gone(&slotted, &wall), "{pattern:?}");
        assert_eq!(reads(&slotted, &cut, &between), sure("14"));
        let slotted = copied(pattern.clone(), Some([4.0, 10.0]));
        assert!(gone(&slotted, &between), "{pattern:?}");
        assert_eq!(reads(&slotted, &cut, &wall), sure("7"));
    }
}

/// A rod of 5 mm, 8 mm long, upright on the origin.
fn pin() -> BuiltModel {
    let [center, circle] = [101, 201].map(Uuid::from_u128);
    let mut part = PersistentData::default();
    let pos = Point2D::new(0.0, 0.0);
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(center, SketchPoint { pos, fixed: false })],
        entities: vec![(
            circle,
            SketchEntity::Circle {
                center,
                radius: 2.5,
            },
        )],
        ..Sketch::default()
    };
    add(&mut part, 1, ModelingOperation::Sketch(sketch));
    extrude(&mut part, 2, 1, 8.0, ExtrudeMode::Add);
    built(&part)
}

/// `source` placed as the instance `id`, turned by `degrees` around the hole of the plate, which
/// stands at (-10, 0).
fn set_turned(id: u128, source: &Arc<BuiltModel>, middle: f64, degrees: f64) -> Occurrence {
    let hole = Isometry3::translation(-10.0, 0.0, 0.0);
    let turn = Isometry3::rotation(Vector3::z() * degrees.to_radians());
    Occurrence {
        id: Uuid::from_u128(id),
        data: DataId::from_uuid(Uuid::from_u128(id)),
        source: Arc::clone(source),
        drawn: None,
        placement: hole * turn * Isometry3::translation(-middle, 0.0, 0.0),
        grounded: false,
        shown: true,
        file_color: None,
        copy: None,
        document: None,
    }
}

#[test]
fn a_part_that_turned_leaves_the_gap_beside_it_unsure() {
    let (housing, pin) = (Arc::new(holed(-10.0)), Arc::new(pin()));
    let assembly = |housing_turned: f64, pin_turned: f64| BuiltModel {
        occurrences: vec![
            set_turned(1, &housing, -10.0, housing_turned),
            set_turned(2, &pin, 0.0, pin_turned),
        ],
        ..BuiltModel::clone(&housing)
    };
    let (model, cut) = (assembly(0.0, 0.0), cut_open(0.0));
    // The side of a round face at `x`.
    let side = |id: u128, body: &BuiltModel, x: f64| {
        let line = |face| ViewLine {
            curve: Curve2::Line([[x, 0.0], [x, 8.0]]),
            kind: LineKind::Edge,
            hidden: false,
            from: Source {
                solid: 0,
                item: Item::Cut(face),
            },
        };
        let faces = u32::try_from(body.shape.faces().count()).unwrap();
        let on = (Some(Uuid::from_u128(id)), &body.shape);
        let mut picker = Picker::new(&model, &cut);
        let mut picks = (0..faces).filter_map(|face| picker.picked(on, &line(face)));
        let is_there = |pick: &Pick| {
            let flat = cut.items(&model, std::slice::from_ref(&pick.beside));
            let flat = flat.and_then(|flat| flat.into_iter().next());
            flat.is_some_and(|flat| flat.outline()[0].iter().all(|at| (at[0] - x).abs() < 1e-6))
        };
        picks.find(is_there).expect("the cut has the line").beside
    };
    let gap = [side(1, &housing, -7.0), side(2, &pin, -7.5)];
    let unsure = |number: &str| (Trust::PartTurned, number.to_owned());
    for (degrees, reads_as) in [
        (0.0, (Trust::Sure, "0.5".to_owned())),
        (59.0, (Trust::Sure, "0.5".to_owned())),
        (61.0, unsure("0.5")),
        (90.0, unsure("0.5")),
        (180.0, unsure("0.5")),
        (360.0, (Trust::Sure, "0.5".to_owned())),
    ] {
        let now = assembly(0.0, degrees);
        assert_eq!(reads(&now, &cut, &gap), reads_as, "pin at {degrees}");
        // `Looks right` counts from how it stands now.
        let measures = dimension::measures(Kind::Aligned, &gap, NO_RAYS).unwrap();
        let kept = dimension::confirmed_measures(&now, &cut, &measures).unwrap();
        for (turned_on, trust) in [
            (0.0, Trust::Sure),
            (59.0, Trust::Sure),
            (61.0, Trust::PartTurned),
        ] {
            let read = cut.measure(&assembly(0.0, degrees + turned_on), &kept, MM);
            assert_eq!((read.trust, read.words()), (trust, "0.5"));
        }
    }
    assert_eq!(reads(&assembly(180.0, 0.0), &cut, &gap), unsure("0.5"));
    assert_eq!(reads(&assembly(180.0, 180.0), &cut, &gap), unsure("0.5"));

    // A wall within the housing turns with it and stays the same one.
    let wall = [side(1, &housing, -7.0), side(1, &housing, -13.0)];
    assert_eq!(
        reads(&assembly(180.0, 0.0), &cut, &wall),
        (Trust::Sure, "6".to_owned())
    );
}

#[test]
fn a_dimension_on_what_a_section_takes_away_says_so() {
    let model = holed(-10.0);
    let front = edge(&model, [-20.0, -15.0], [20.0, -15.0]);
    let measures = measures(Kind::Aligned, &[front]).unwrap();
    let trust = |looking: &Looking| looking.measure(&model, &measures, MM).trust;
    assert_eq!(trust(&cut_open(0.0)), Trust::Lost(Unmeasured::CutAway));
    assert_eq!(trust(&cut_open(-16.0)), Trust::Sure, "it lies behind");
}

#[test]
fn a_section_split_four_times_by_one_spline_never_reads_across_the_gaps() {
    use modeling_module::operation::sketch_spline::SplinePoint;

    let mut part = PersistentData::default();
    let mut sketch = Sketch::default();
    let point = Uuid::from_u128;
    for (i, y) in [-2., 0., 2., 0., -2., 0., 2., 0., -2., 15., 15.]
        .into_iter()
        .enumerate()
    {
        let x = match i {
            9 => 40.,
            10 => 0.,
            _ => 5. * f64::from(u32::try_from(i).unwrap()),
        };
        let pos = Point2D::new(x, y);
        sketch
            .points
            .push((point(i as u128 + 1), SketchPoint { pos, fixed: false }));
    }
    let through = (1..=9).map(|id| SplinePoint::new(point(id))).collect();
    sketch.entities.push((
        point(101),
        SketchEntity::Spline {
            through,
            closed: false,
        },
    ));
    for (a, b) in [(9, 10), (10, 11), (11, 1)] {
        sketch.entities.push((
            point(100 + a),
            SketchEntity::Line {
                start: point(a),
                end: point(b),
            },
        ));
    }
    add(&mut part, 1, ModelingOperation::Sketch(sketch));
    extrude(&mut part, 2, 1, 8., ExtrudeMode::Add);
    let model = built(&part);
    for factor in [1., 0.5] {
        let mut cut = cut_open(0.);
        cut.factor = factor;
        for [start, end] in [[0., 5.], [15., 25.], [35., 40.]] {
            let pick = click(&model, &cut, [[start, 8.], [end, 8.]]);
            assert!(pick.alone.is_empty(), "a fragment read the whole face");
            let bottom = click(&model, &cut, [[start, 0.], [end, 0.]]);
            assert_eq!(
                reads(&model, &cut, &[pick.beside, bottom.beside]),
                (Trust::Sure, "8".into())
            );
        }
    }
}

#[test]
fn an_existing_drawing_never_prints_the_same_limit_twice_after_conversion() {
    let model = plate(Some(3));
    let tolerance = limits(0.001_001 * 25.4, 0.001 * 25.4);
    let (words, _) = read(
        &model,
        (Kind::Aligned, &[bottom(&model)]),
        LengthUnit::Millimeters,
        Some(tolerance),
        None,
    );
    assert_eq!(words, "40 +0.0254254/+0.0254");
}

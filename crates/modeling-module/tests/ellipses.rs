//! Ellipses and elliptical arcs: their curve, the areas and solids they bound, their sizes and how a solve moves them.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::inputs::NoProject;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    compute_regions, DistanceAxis, Plane, Point2D, ResolvedFrame, Sketch, SketchChange,
    SketchConstraint, SketchEntity, SketchPoint, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, PatternRow, SketchPattern};
use modeling_module::operation::sketch_solve::{
    apply_solution, solve_drag, solve_sketch, touch_point,
};
use modeling_module::operation::sketch_transform::{copy_changes, move_changes, Transform};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::oval::{Oval, OvalPart};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, Profile};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use sketch_solver::SolveStatus;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use uuid::Uuid;

mod common;
use common::add;

const OVAL: Uuid = Uuid::from_u128(0xe1);
const CENTER: Uuid = Uuid::from_u128(1);
const MAJOR: Uuid = Uuid::from_u128(2);
const START: Uuid = Uuid::from_u128(3);
const END: Uuid = Uuid::from_u128(4);

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn at(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

/// An ellipse around (1, 2) with an axis ending at (`x`, `y`) past the center.
fn ellipse(x: f64, y: f64, minor: f64) -> Sketch {
    let mut sketch = Sketch {
        points: vec![(CENTER, at(1.0, 2.0)), (MAJOR, at(1.0 + x, 2.0 + y))],
        ..Sketch::default()
    };
    sketch.entities.push((
        OVAL,
        SketchEntity::Ellipse {
            center: CENTER,
            major: MAJOR,
            minor,
        },
    ));
    sketch
}

/// The part of [`ellipse`] between two angles.
fn arc(x: f64, y: f64, minor: f64, [from, to]: [f64; 2]) -> Sketch {
    let mut sketch = ellipse(x, y, minor);
    let oval = part(&sketch, OVAL).oval;
    for (point, angle) in [(START, from), (END, to)] {
        let p = oval.at(angle);
        sketch.points.push((point, at(p.x, p.y)));
    }
    sketch.entities[0].1 = SketchEntity::EllipticalArc {
        center: CENTER,
        major: MAJOR,
        minor,
        start: START,
        end: END,
    };
    sketch
}

fn part(sketch: &Sketch, entity: Uuid) -> OvalPart {
    OvalPart::of(sketch, &sketch.entity(entity).expect("stored")).expect("it has a size")
}

fn line(sketch: &mut Sketch, entity: u128, [a, b]: [(u128, f64, f64); 2]) {
    for (n, x, y) in [a, b] {
        sketch.points.push((id(n), at(x, y)));
    }
    sketch.entities.push((
        id(entity),
        SketchEntity::Line {
            start: id(a.0),
            end: id(b.0),
        },
    ));
}

fn constrain(sketch: &mut Sketch, n: u128, constraint: SketchConstraint) {
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(n),
        constraint,
    });
}

fn profile(sketch: &Sketch) -> Profile {
    build_profile(id(1000), sketch)
}

fn pieces_of(sketch: &Sketch, entity: Uuid) -> usize {
    profile(sketch)
        .fragments
        .iter()
        .filter(|f| f.key.entity == entity)
        .count()
}

fn region_areas(sketch: &Sketch) -> Vec<f64> {
    let mut areas: Vec<f64> = compute_regions(
        id(1000),
        sketch,
        &ResolvedFrame::world(Plane::XY),
        &NoProject,
    )
    .expect("the regions build")
    .iter()
    .map(|r| {
        Shape::from_face(&r.face)
            .area()
            .expect("a flat face has an area")
    })
    .collect();
    areas.sort_by(f64::total_cmp);
    areas
}

fn solved(sketch: &Sketch) -> Sketch {
    let solution = solve_sketch(sketch, None);
    assert_eq!(solution.status, SolveStatus::Converged);
    let mut sketch = sketch.clone();
    apply_solution(&mut sketch, &solution);
    sketch
}

fn body(sketch: Sketch) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, 100, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        200,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(100),
            extent: ExtrudeExtent::Blind { depth: 10.0 },
            ..Extrude::default()
        }),
    );
    pd
}

fn built(pd: &PersistentData) -> BuiltModel {
    let built = pd.build();
    assert_eq!(built.errors, vec![]);
    assert!(built.shape.is_valid(), "a valid body");
    built
}

#[test]
fn the_nearest_place_is_the_nearest_however_thin_the_ellipse_is() {
    for minor in [50.0, 20.0, 1.0, 0.01] {
        let oval = part(&ellipse(16.0, 12.0, minor), OVAL).oval;
        for i in 0..60 {
            let (sin, cos) = (f64::from(i) * 0.37).sin_cos();
            let reach = f64::from(i % 7) * 6.0;
            let p = Point2D::new(1.0 + reach * cos, 2.0 + reach * sin);
            let found = oval.at(oval.nearest(p)).distance(p);
            let sampled = (0..20_000)
                .map(|k| oval.at(TAU * f64::from(k) / 20_000.0).distance(p))
                .fold(f64::INFINITY, f64::min);
            assert!(found <= sampled + 1e-9, "{found} past {sampled} at {p:?}");
        }
    }
}

#[test]
fn an_ellipse_bounds_one_exact_area() {
    for (x, y, minor) in [(5.0, 0.0, 3.0), (3.0, 4.0, 2.0), (3.0, 0.0, 5.0)] {
        let sketch = ellipse(x, y, minor);
        let [area] = region_areas(&sketch)[..] else {
            panic!("one area");
        };
        let expected = PI * x.hypot(y) * minor;
        assert!(
            (area / expected - 1.0).abs() < 1e-3,
            "{area} for {expected}"
        );
        let volume = built(&body(sketch)).shape.volume();
        assert!((volume / (10.0 * expected) - 1.0).abs() < 1e-9, "{volume}");
    }
}

/// The axis of the second one ends elsewhere on the same curve, as two projected rims start at different points.
#[test]
fn two_ellipses_on_one_curve_bound_one_area() {
    for (x, y, minor) in [(-3.0, -4.0, 2.0), (-1.6, 1.2, 5.0)] {
        let mut sketch = ellipse(3.0, 4.0, 2.0);
        sketch.points.push((START, at(1.0 + x, 2.0 + y)));
        let again = SketchEntity::Ellipse {
            center: CENTER,
            major: START,
            minor,
        };
        sketch.entities.push((id(0xe2), again));
        let [area] = region_areas(&sketch)[..] else {
            panic!("one area");
        };
        assert!((area / (PI * 10.0) - 1.0).abs() < 1e-3, "{area}");
        let volume = built(&body(sketch.clone())).shape.volume();
        assert!((volume / (PI * 100.0) - 1.0).abs() < 1e-9, "{volume}");
        line(&mut sketch, 0x20, [(20, -9.0, 2.0), (21, 11.0, 2.0)]);
        assert_eq!(region_areas(&sketch).len(), 2, "cut by a line");
    }
}

#[test]
fn an_ellipse_an_arc_a_circle_and_a_line_cut_each_other() {
    let mut sketch = ellipse(5.0, 0.0, 3.0);
    line(&mut sketch, 0x10, [(10, -10.0, 2.0), (11, 10.0, 2.0)]);
    assert_eq!(
        (pieces_of(&sketch, OVAL), pieces_of(&sketch, id(0x10))),
        (2, 3)
    );
    assert_eq!(region_areas(&sketch).len(), 2);

    let mut sketch = ellipse(5.0, 0.0, 3.0);
    sketch.entities.push((
        id(0x20),
        SketchEntity::Circle {
            center: CENTER,
            radius: 4.0,
        },
    ));
    assert_eq!(
        (pieces_of(&sketch, OVAL), pieces_of(&sketch, id(0x20))),
        (4, 4)
    );
    assert_eq!(region_areas(&sketch).len(), 5);

    // The same ellipse a quarter turn round crosses it four times.
    let mut sketch = ellipse(5.0, 0.0, 3.0);
    sketch.points.push((id(20), at(1.0, 7.0)));
    sketch.entities.push((
        id(0x21),
        SketchEntity::Ellipse {
            center: CENTER,
            major: id(20),
            minor: 3.0,
        },
    ));
    assert_eq!(
        (pieces_of(&sketch, OVAL), pieces_of(&sketch, id(0x21))),
        (4, 4)
    );
}

#[test]
fn the_pieces_of_an_ellipse_across_a_circle_keep_their_names_while_it_turns() {
    let (at, radius) = (Point2D::new(5.5, 2.0), 2.0);
    let names = |turn: u32| {
        let angle = (f64::from(turn) + 0.3) / 24.0 * TAU;
        let mut sketch = ellipse(5.0 * angle.cos(), 5.0 * angle.sin(), 4.0);
        let center = id(20);
        (sketch.points).push((
            center,
            SketchPoint {
                pos: at,
                fixed: false,
            },
        ));
        (sketch.entities).push((id(0x20), SketchEntity::Circle { center, radius }));
        let fragments = profile(&sketch).fragments;
        let pieces = fragments.iter().filter(|f| f.key.entity == OVAL);
        let mut names: Vec<_> = pieces
            .map(|f| (f.curve.points(2)[1].distance(at) < radius, f.key.start))
            .collect();
        names.sort_by_key(|(inside, _)| *inside);
        assert_eq!(names.len(), 2, "turn {turn}");
        names
    };
    for turn in 1..24 {
        assert_eq!(names(turn), names(0), "turn {turn}");
    }
}

#[test]
fn a_line_touching_an_ellipse_is_one_contact() {
    let split = |y: f64| {
        let mut sketch = ellipse(5.0, 0.0, 3.0);
        line(&mut sketch, 0x10, [(10, -10.0, y), (11, 10.0, y)]);
        (pieces_of(&sketch, OVAL), pieces_of(&sketch, id(0x10)))
    };
    assert_eq!(split(5.0).1, 2);
    assert_eq!(split(5.0 + 1e-6), (1, 1), "past the curve");
    assert_eq!(split(5.0 - 1e-5), (2, 3), "through the curve");
}

#[test]
fn an_elliptical_arc_and_its_chord_bound_an_area() {
    for range in [[0.3, 2.5], [2.5, 0.3]] {
        let mut sketch = arc(4.0, 3.0, 2.0, range);
        sketch.entities.push((
            id(0x10),
            SketchEntity::Line {
                start: START,
                end: END,
            },
        ));
        let sweep = (range[1] - range[0]).rem_euclid(TAU);
        let expected = 0.5 * 5.0 * 2.0 * (sweep - sweep.sin());
        let volume = built(&body(sketch)).shape.volume();
        assert!((volume / (10.0 * expected) - 1.0).abs() < 1e-9, "{volume}");
    }
}

#[test]
fn a_fillet_on_an_elliptical_edge_holds_while_the_ellipse_changes() {
    let mut pd = body(ellipse(20.0, 0.0, 12.0));
    let plain = built(&pd);
    let edges: Vec<TopoRef> = plain
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .filter(|s| (NameRegistry::fingerprint(s).centroid[2] - 10.0).abs() < 1e-6)
        .map(|shape| TopoRef {
            name: plain.names.name_of(&shape).expect("named").clone(),
            selector: RefSelector::Single,
            fingerprint: NameRegistry::fingerprint(&shape),
            adjacency: vec![],
        })
        .collect();
    assert_eq!(edges.len(), 1);
    add(
        &mut pd,
        300,
        ModelingOperation::Fillet(Fillet {
            radius: 1.0,
            target: FilletTarget::Edges(edges),
            end: None,
            more_sets: vec![],
        }),
    );
    let before = built(&pd).shape.volume();
    assert!(before < plain.shape.volume());
    for change in [
        SketchChange::SetCircleRadius {
            id: OVAL,
            radius: 9.0,
        },
        // The first axis is now the shorter one.
        SketchChange::MovePoint {
            id: MAJOR,
            pos: Point2D::new(7.0, 2.0),
        },
    ] {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(100),
            change: ModelingChange::Sketch(change),
        });
        let after = built(&pd);
        assert!(after.warnings.is_empty(), "no pick was lost");
        assert!((after.shape.volume() - before).abs() > 1.0);
    }
}

type Moved = fn(Point2D) -> Point2D;

#[test]
fn copies_of_an_ellipse_and_an_arc_are_the_same_curves_moved() {
    let row = PatternRow {
        direction: X_AXIS,
        count: 2,
        spacing: 30.0,
    };
    let kinds: [(PatternKind, Moved); 2] = [
        (PatternKind::Mirror { axis: Y_AXIS }, |p| {
            Point2D::new(-p.x, p.y)
        }),
        (
            PatternKind::Linear {
                first: row,
                second: None,
            },
            |p| Point2D::new(p.x + 30.0, p.y),
        ),
    ];
    for source in [ellipse(4.0, 3.0, 2.0), arc(4.0, 3.0, 2.0, [0.3, 2.5])] {
        for (kind, moved) in &kinds {
            let mut sketch = source.clone();
            sketch.apply_change(SketchChange::SetPattern {
                id: id(0x77),
                pattern: SketchPattern {
                    sources: vec![OVAL],
                    kind: kind.clone(),
                    mixed_ids: false,
                },
            });
            let own = part(&sketch, OVAL);
            let copy = part(&sketch, copy_id(id(0x77), OVAL, 1));
            assert!((own.sweep - copy.sweep).abs() < 1e-9);
            for p in own.points(40) {
                assert!(copy.nearest(moved(p)).1 < 1e-9);
            }
        }
    }
}

#[test]
fn both_sizes_of_an_ellipse_read_and_take_its_whole_width() {
    let mut sketch = ellipse(4.0, 0.0, 2.0);
    let along = SketchConstraint::Distance {
        a: CENTER,
        b: MAJOR,
        value: 4.0,
        axis: DistanceAxis::Aligned,
    };
    let across = SketchConstraint::Radius {
        entity: OVAL,
        value: 2.0,
    };
    constrain(&mut sketch, 0x30, along);
    constrain(&mut sketch, 0x31, across);
    assert!(sketch.shows_diameter(id(0x30)) && sketch.shows_diameter(id(0x31)));
    sketch.set_dimension(id(0x30), 12.0);
    sketch.set_dimension(id(0x31), 7.0);
    let radii = part(&solved(&sketch), OVAL).oval.radii();
    assert!((radii[0] - 6.0).abs() < 1e-9 && (radii[1] - 3.5).abs() < 1e-9);
}

#[test]
fn a_point_stays_on_an_ellipse_and_a_line_touches_it() {
    let mut sketch = ellipse(5.0, 0.0, 3.0);
    line(&mut sketch, 0x10, [(10, -6.0, 6.5), (11, 9.0, 5.5)]);
    sketch.points.push((id(12), at(5.0, 5.0)));
    constrain(
        &mut sketch,
        0x30,
        SketchConstraint::PointOnEntity {
            point: id(12),
            entity: OVAL,
        },
    );
    constrain(
        &mut sketch,
        0x31,
        SketchConstraint::Tangent {
            a: id(0x10),
            b: OVAL,
            internal: false,
        },
    );
    let after = solved(&sketch);
    let oval = part(&after, OVAL).oval;
    let on = after.point_position(id(12)).expect("stored");
    assert!(oval.at(oval.nearest(on)).distance(on) < 1e-7);
    let [a, b] = [id(10), id(11)].map(|p| after.point_position(p).expect("stored"));
    let length = a.distance(b);
    let off = |p: Point2D| ((b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)) / length;
    let farthest = (0..100_000)
        .map(|i| off(oval.at(TAU * f64::from(i) / 100_000.0)))
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        farthest.abs() < 1e-7,
        "{farthest} through or short of the line"
    );
    assert_eq!(touch_point(&after, id(0x10), OVAL), None);
}

#[test]
fn the_ends_of_an_arc_stay_on_it() {
    let mut sketch = arc(5.0, 0.0, 3.0, [0.4, 2.0]);
    sketch.apply_change(SketchChange::SetCircleRadius {
        id: OVAL,
        radius: 4.0,
    });
    let after = solved(&sketch);
    let oval = part(&after, OVAL).oval;
    for end in [START, END] {
        let p = after.point_position(end).expect("stored");
        let off = oval.at(oval.nearest(p)).distance(p);
        assert!(off < 1e-7, "{off} off the arc");
    }
}

#[test]
fn an_ellipse_moves_whole_with_its_center() {
    for sketch in [ellipse(4.0, 3.0, 2.0), arc(4.0, 3.0, 2.0, [0.3, 2.5])] {
        let target = Point2D::new(9.0, -4.0);
        let moved = solve_drag(&sketch, CENTER, target, &[], &[]).expect("the drag solves");
        for (point, before) in &sketch.points {
            let after = moved
                .positions
                .iter()
                .find(|(id, _)| id == point)
                .map(|(_, p)| *p)
                .expect("solved");
            let expected = Point2D::new(before.pos.x + 8.0, before.pos.y - 6.0);
            assert!(
                after.distance(expected) < 1e-6,
                "{after:?} for {expected:?}"
            );
        }
        for (_, radius) in &moved.radii {
            assert!((radius - 2.0).abs() < 1e-7, "{radius}");
        }
    }
}

#[test]
fn an_ellipse_without_a_width_makes_nothing() {
    assert!(Oval::new(Point2D::new(0.0, 0.0), Point2D::new(3.0, 0.0), 0.0).is_none());
    assert!(Oval::new(Point2D::new(1.0, 1.0), Point2D::new(1.0, 1.0), 2.0).is_none());
    let sketch = ellipse(4.0, 0.0, 0.0);
    assert!(profile(&sketch).fragments.is_empty());
    let oval = part(&ellipse(4.0, 0.0, 2.0), OVAL).oval;
    assert!(oval.at(FRAC_PI_2).distance(Point2D::new(1.0, 4.0)) < 1e-12);
}

fn applied(sketch: &Sketch, changes: Vec<SketchChange>) -> Sketch {
    let mut after = sketch.clone();
    for change in changes {
        after.apply_change(change);
    }
    after
}

/// The points of `part` lie on `other` and its sweep is the same.
fn assert_same_curve(part: OvalPart, other: OvalPart) {
    for p in part.points(16) {
        assert!(other.nearest(p).1 < 1e-9, "{p:?} is off");
    }
    assert!((part.sweep - other.sweep).abs() < 1e-9);
}

#[test]
fn picked_ellipses_move_turn_and_scale_whole() {
    let transform = Transform {
        center: Point2D::new(-3.0, 1.0),
        shift: Point2D::new(5.0, 3.0),
        angle: 0.5,
        factor: 2.0,
    };
    for sketch in [
        ellipse(4.0, 1.0, 2.0),
        arc(4.0, 1.0, 2.0, [0.3, FRAC_PI_2 + 1.0]),
    ] {
        let before = part(&sketch, OVAL);
        let place = |p: Point2D| transform.place(p);
        let vector = |v: Point2D| {
            let (from, to) = (place(Point2D::default()), place(v));
            Point2D::new(to.x - from.x, to.y - from.y)
        };
        let expected = OvalPart {
            oval: Oval {
                center: place(before.oval.center),
                first: vector(before.oval.first),
                second: vector(before.oval.second),
            },
            ..before
        };
        // The center alone takes the ellipse along, as in a drag.
        for pick in [OVAL, CENTER] {
            let changes = move_changes(&sketch, &[pick], transform, &[], id(9000));
            let moved = applied(&sketch, changes.expect("it moves").changes);
            assert_same_curve(part(&moved, OVAL), expected);
        }
        let changes = copy_changes(&sketch, &[OVAL], transform, id(9000));
        let copied = applied(&sketch, changes.expect("it copies").changes);
        assert_same_curve(part(&copied, OVAL), before);
        assert_same_curve(part(&copied, copy_id(id(9000), OVAL, 1)), expected);
    }
}

#[test]
fn a_fix_holds_the_size_of_an_ellipse() {
    let mut sketch = ellipse(4.0, 0.0, 2.0);
    constrain(&mut sketch, 50, SketchConstraint::Fix { geometry: OVAL });
    line(&mut sketch, 0xe2, [(5, -9.0, 5.0), (6, 9.0, 5.5)]);
    constrain(
        &mut sketch,
        51,
        SketchConstraint::Tangent {
            a: OVAL,
            b: id(0xe2),
            internal: false,
        },
    );
    let after = solved(&sketch);
    assert_eq!(part(&after, OVAL), part(&sketch, OVAL));
    assert!(
        after.point_position(id(5)) != sketch.point_position(id(5)),
        "the line goes to the ellipse"
    );
}

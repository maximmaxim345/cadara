//! Splines: their curve, the regions they bound, the steps built on them and how two writers' edits join.

use modeling_module::free_curve::{Chain, Cubic, FitPoint};
use modeling_module::inputs::NoProject;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{
    compute_regions, DistanceAxis, Plane, Point2D, ResolvedFrame, Sketch, SketchChange,
    SketchConstraint, SketchEntity, SketchPlane, SketchPoint, X_AXIS,
};
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, SketchPattern};
use modeling_module::operation::sketch_scale::first_dimension_scale;
use modeling_module::operation::sketch_solve::{converged_moves, solve_drag, solve_sketch};
use modeling_module::operation::sketch_spline::{
    add_point_changes, arm_changes, pulled_arm, remove_point_changes, tangent_changes, SplinePoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, FragmentCurve, Profile};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::ModelingModule;
use module::DataSection;
use occara::shape::Shape;
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, UserId};
use sketch_solver::SolveStatus;
use uuid::Uuid;

mod common;
use common::add;

const SPLINE: Uuid = Uuid::from_u128(0x5b);

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn at(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

/// Ids counting up from `n`.
fn ids(n: u128) -> impl FnMut() -> Uuid {
    let mut next = n;
    move || {
        next += 1;
        id(next)
    }
}

/// Adds a spline through new points numbered from `first`.
fn spline(sketch: &mut Sketch, entity: Uuid, first: u128, points: &[(f64, f64)], closed: bool) {
    let through = (first..)
        .zip(points)
        .map(|(n, (x, y))| {
            sketch.points.push((id(n), at(*x, *y)));
            SplinePoint::new(id(n))
        })
        .collect();
    sketch
        .entities
        .push((entity, SketchEntity::Spline { through, closed }));
}

fn line(sketch: &mut Sketch, entity: Uuid, start: Uuid, end: Uuid) {
    sketch
        .entities
        .push((entity, SketchEntity::Line { start, end }));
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

/// The area the curve and its chord enclose, summed over a great many straight lines.
fn area_by_steps(chain: &Chain) -> f64 {
    let steps = 200_000;
    let mut twice = 0.0;
    let mut from = chain.at(0.0);
    for i in 1..=steps {
        let to = chain.at(chain.end() * f64::from(i) / f64::from(steps));
        twice += from.x * to.y - from.y * to.x;
        from = to;
    }
    let first = chain.at(0.0);
    twice += from.x * first.y - from.y * first.x;
    (twice / 2.0).abs()
}

fn region_areas(sketch: &Sketch) -> Vec<f64> {
    compute_regions(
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
    .collect()
}

const WAVE: [(f64, f64); 5] = [
    (0.0, 0.0),
    (10.0, 8.0),
    (22.0, 5.0),
    (30.0, 12.0),
    (41.0, 0.0),
];

/// A spline and the line between its ends.
fn wave_on_its_chord() -> Sketch {
    let mut sketch = Sketch::default();
    spline(&mut sketch, SPLINE, 1, &WAVE, false);
    line(&mut sketch, id(0x10), id(1), id(5));
    sketch
}

#[test]
fn a_spline_runs_through_its_points_smoothly() {
    let sketch = wave_on_its_chord();
    let chain = Chain::of_spline(&sketch, SPLINE).expect("the spline has a curve");
    for (i, (x, y)) in WAVE.iter().enumerate() {
        assert!(chain.at(i as f64).distance(Point2D::new(*x, *y)) < 1e-12);
    }
    for joint in chain.pieces().windows(2) {
        let (a, b) = (joint[0], joint[1]);
        let same = |p: Point2D, q: Point2D, order: i32| {
            let (sa, sb) = (a.span.powi(order), b.span.powi(order));
            Point2D::new(p.x / sa, p.y / sa).distance(Point2D::new(q.x / sb, q.y / sb)) < 1e-9
        };
        assert!(same(a.first(1.0), b.first(0.0), 1), "one direction");
        assert!(same(a.second(1.0), b.second(0.0), 2), "one bend");
    }
}

#[test]
fn an_area_between_a_spline_and_its_chord_is_exact() {
    let sketch = wave_on_its_chord();
    let chain = Chain::of_spline(&sketch, SPLINE).expect("the spline has a curve");
    let areas = region_areas(&sketch);
    assert_eq!(areas.len(), 1);
    let profile = profile(&sketch);
    let sides: Vec<&FragmentCurve> = profile
        .fragments
        .iter()
        .filter(|f| f.key.entity == SPLINE)
        .map(|f| &f.curve)
        .collect();
    assert!(
        matches!(sides[..], [FragmentCurve::Spline { pieces }] if *pieces == chain.pieces()),
        "the region is bounded by the curve itself"
    );
    // The kernel's own integral along an edge of many pieces is this rough.
    let expected = area_by_steps(&chain);
    assert!(
        (areas[0] - expected).abs() < 1e-3 * expected,
        "{} instead of {expected}",
        areas[0]
    );
}

#[test]
fn two_splines_crossing_five_times_bound_four_areas() {
    let up: Vec<(f64, f64)> = (0..7)
        .map(|i| (f64::from(i) * 10.0, if i % 2 == 0 { -4.0 } else { 4.0 }))
        .collect();
    let down: Vec<(f64, f64)> = up.iter().map(|(x, y)| (*x, -y)).collect();
    let mut sketch = Sketch::default();
    spline(&mut sketch, SPLINE, 1, &up[..6], false);
    spline(&mut sketch, id(0x5c), 20, &down[..6], false);
    let profile = profile(&sketch);
    assert_eq!(profile.regions.len(), 4);
    assert_eq!(pieces_of(&sketch, SPLINE), 6);
    assert_eq!(region_areas(&sketch).len(), 4);
}

#[test]
fn a_line_touching_a_spline_is_one_contact() {
    let mut sketch = Sketch::default();
    // Symmetric about x = 10, so its top lies there.
    spline(
        &mut sketch,
        SPLINE,
        1,
        &[(0.0, 0.0), (10.0, 6.0), (20.0, 0.0)],
        false,
    );
    sketch.points.push((id(10), at(-5.0, 6.0)));
    sketch.points.push((id(11), at(25.0, 6.0)));
    line(&mut sketch, id(0x10), id(10), id(11));
    let split = |dy: f64| {
        let mut moved = sketch.clone();
        for (_, p) in moved.points.iter_mut().rev().take(2) {
            p.pos.y += dy;
        }
        (pieces_of(&moved, SPLINE), pieces_of(&moved, id(0x10)))
    };
    for touching in [0.0, 5e-8, -5e-8] {
        assert_eq!(split(touching), (2, 2), "{touching} mm off");
    }
    assert_eq!(split(1e-6), (1, 1), "past the curve");
    assert_eq!(split(-1e-5), (3, 3), "through the curve");
}

#[test]
fn a_spline_and_an_arc_meet_where_both_run() {
    let mut sketch = Sketch::default();
    spline(&mut sketch, SPLINE, 1, &WAVE, false);
    sketch.points.push((id(10), at(20.0, 0.0)));
    sketch.entities.push((
        id(0x10),
        SketchEntity::Circle {
            center: id(10),
            radius: 9.0,
        },
    ));
    assert_eq!(
        (pieces_of(&sketch, SPLINE), pieces_of(&sketch, id(0x10))),
        (3, 2)
    );
    for f in &profile(&sketch).fragments {
        for p in f.curve.points(64) {
            if let FragmentCurve::Arc { center, radius, .. } = &f.curve {
                assert!((p.distance(*center) - radius).abs() < 1e-9);
            }
        }
    }
}

#[test]
fn a_spline_on_itself_cuts_itself() {
    let mut sketch = Sketch::default();
    spline(
        &mut sketch,
        SPLINE,
        1,
        &[
            (0.0, 0.0),
            (20.0, 10.0),
            (10.0, 20.0),
            (0.0, 10.0),
            (20.0, 0.0),
        ],
        false,
    );
    let profile = profile(&sketch);
    assert_eq!(profile.fragments.len(), 3);
    assert_eq!(profile.regions.len(), 1);
    assert_eq!(region_areas(&sketch).len(), 1);
}

/// Eight points round a flat oval, 60 by 34 mm.
fn blob() -> Sketch {
    let mut sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        ..Sketch::default()
    };
    let round = [
        (30.0, 0.0),
        (24.0, 13.0),
        (4.0, 17.0),
        (-18.0, 12.0),
        (-30.0, 1.0),
        (-20.0, -13.0),
        (0.0, -15.0),
        (22.0, -14.0),
    ];
    spline(&mut sketch, SPLINE, 1, &round, true);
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
            extent: ExtrudeExtent::Blind { depth: 20.0 },
            ..Extrude::default()
        }),
    );
    pd
}

fn reference(built: &BuiltModel, shape: &Shape) -> TopoRef {
    TopoRef {
        name: built.names.name_of(shape).expect("named").clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(shape),
        adjacency: vec![],
    }
}

fn top_edges(pd: &PersistentData) -> Vec<TopoRef> {
    let built = pd.build();
    let edges = built.shape.edges().map(|e| Shape::from_edge(&e));
    edges
        .filter(|s| (NameRegistry::fingerprint(s).centroid[2] - 20.0).abs() < 1e-6)
        .map(|s| reference(&built, &s))
        .collect()
}

fn built(pd: &PersistentData) -> BuiltModel {
    let built = pd.build();
    assert_eq!(built.errors, vec![]);
    assert!(built.shape.is_valid(), "a valid body");
    built
}

#[test]
fn a_closed_spline_makes_a_body_that_takes_a_fillet_and_a_shell() {
    let mut pd = body(blob());
    let plain = built(&pd);
    assert_eq!(plain.shape.faces().count(), 3, "one side all round");
    let edges = top_edges(&pd);
    assert_eq!(edges.len(), 1);
    add(
        &mut pd,
        300,
        ModelingOperation::Fillet(Fillet {
            radius: 2.0,
            target: FilletTarget::Edges(edges),
            more_sets: vec![],
            end: None,
        }),
    );
    let rounded = built(&pd);
    assert!(rounded.shape.volume() < plain.shape.volume());
    let bottom = rounded
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| NameRegistry::fingerprint(f).centroid[2].abs() < 1e-6)
        .expect("the body has a bottom");
    let faces = vec![reference(&rounded, &bottom)];
    add(
        &mut pd,
        400,
        ModelingOperation::Shell(Shell {
            thickness: -2.0,
            faces,
        }),
    );
    let hollow = built(&pd);
    assert!(hollow.shape.volume() < 0.5 * rounded.shape.volume());
}

/// Rounds the edges around the top of the wave, then edits its spline three times. `by` moves every point a little, by
/// another part of it each.
fn edit_a_rounded_wave(by: f64) {
    let mut wave = wave_on_its_chord();
    let mut off = [1.0, -0.6, 0.3, -0.9, 0.7].into_iter().cycle();
    let mut near = |x: f64, y: f64| {
        let mut next = || off.next().expect("it goes round") * by;
        Point2D::new(x + next(), y + next())
    };
    for (_, point) in &mut wave.points {
        point.pos = near(point.pos.x, point.pos.y);
    }
    let mut pd = body(wave);
    let edges = top_edges(&pd);
    assert_eq!(edges.len(), 2);
    add(
        &mut pd,
        300,
        ModelingOperation::Fillet(Fillet {
            radius: 1.0,
            target: FilletTarget::Edges(edges),
            more_sets: vec![],
            end: None,
        }),
    );
    let before = built(&pd).shape.volume();
    for change in [
        SketchChange::MovePoint {
            id: id(3),
            pos: near(21.0, 9.0),
        },
        SketchChange::AddPoint {
            id: id(40),
            point: SketchPoint {
                pos: near(15.0, 9.5),
                fixed: false,
            },
        },
        SketchChange::AddSplinePoint {
            entity: SPLINE,
            between: [Some(id(2)), Some(id(3))],
            point: SplinePoint::new(id(40)),
        },
    ] {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(100),
            change: ModelingChange::Sketch(change),
        });
        let after = built(&pd);
        assert_eq!(after.warnings, vec![], "moved by {by:e}");
        assert!((after.shape.volume() - before).abs() > 1.0);
    }
}

#[test]
fn a_fillet_beside_a_spline_side_holds_after_a_point_moved() {
    edit_a_rounded_wave(0.0);
}

/// Rounding decides whether the kernel closes the corners where the two fillets meet, so some of these come out broken at
/// the radius itself.
#[test]
fn a_fillet_beside_a_spline_side_holds_wherever_its_points_lie() {
    for step in 1..=12 {
        edit_a_rounded_wave(1e-9 * f64::from(step));
    }
}

#[test]
fn a_small_hole_and_a_small_boss_on_a_spline_side_count() {
    let pd = body(blob());
    let whole = built(&pd).shape.volume();
    let around = Chain::of_spline(&blob(), SPLINE).expect("the spline has a curve");
    let exact = 20.0 * area_by_steps(&around);
    assert!((whole / exact - 1.0).abs() < 1e-7, "{whole} for {exact}");

    for (mode, sign) in [(ExtrudeMode::Subtract, -1.0), (ExtrudeMode::Add, 1.0)] {
        let mut pd = pd.clone();
        let mut small = Sketch {
            plane: SketchPlane::World(Plane::XZ),
            ..Sketch::default()
        };
        small.points = vec![(id(50), at(5.0, 10.0))];
        small.entities = vec![(
            id(52),
            SketchEntity::Circle {
                center: id(50),
                radius: 0.5,
            },
        )];
        add(&mut pd, 300, ModelingOperation::Sketch(small));
        add(
            &mut pd,
            400,
            ModelingOperation::Extrude(Extrude {
                sketch_id: id(300),
                extent: ExtrudeExtent::Blind { depth: 20.0 },
                picked_mode: Some(mode),
                ..Extrude::default()
            }),
        );
        let after = built(&pd);
        assert_eq!(after.warnings, vec![], "{mode:?}");
        let change = after.shape.volume() - whole;
        assert!(change * sign > 1.0, "{mode:?} changes {change}");
    }
}

#[test]
fn a_mirrored_spline_is_the_same_curve() {
    let mut sketch = Sketch::default();
    spline(&mut sketch, SPLINE, 1, &WAVE, false);
    let (_, changes) = arm_changes(&sketch, SPLINE, 2, Point2D::new(27.0, 3.0), ids(30))
        .expect("the point takes an arm");
    for change in changes {
        sketch.apply_change(change);
    }
    sketch.apply_change(side(3, 31, 9.0));
    let mirror = id(0x77);
    sketch.apply_change(SketchChange::SetPattern {
        id: mirror,
        pattern: SketchPattern {
            sources: vec![SPLINE],
            kind: PatternKind::Mirror {
                axis: modeling_module::operation::sketch::Y_AXIS,
            },
            mixed_ids: false,
        },
    });
    let (own, copy) = (
        Chain::of_spline(&sketch, SPLINE).expect("the spline has a curve"),
        Chain::of_spline(&sketch, copy_id(mirror, SPLINE, 1)).expect("so has its copy"),
    );
    for i in 0..=400 {
        let param = own.end() * f64::from(i) / 400.0;
        let (p, q) = (own.at(param), copy.at(param));
        assert!(p.distance(Point2D::new(-q.x, q.y)) < 1e-12);
    }
}

fn through(sketch: &Sketch) -> Vec<u128> {
    sketch
        .spline_points(SPLINE)
        .expect("the spline is there")
        .iter()
        .map(|p| p.point.as_u128())
        .collect()
}

fn beside(point: u128, between: [Option<u128>; 2]) -> [SketchChange; 2] {
    beside_at(point, (point as f64, 3.0), between)
}

fn beside_at(point: u128, (x, y): (f64, f64), between: [Option<u128>; 2]) -> [SketchChange; 2] {
    [
        SketchChange::AddPoint {
            id: id(point),
            point: at(x, y),
        },
        SketchChange::AddSplinePoint {
            entity: SPLINE,
            between: between.map(|b| b.map(id)),
            point: SplinePoint::new(id(point)),
        },
    ]
}

fn edited(changes: impl IntoIterator<Item = SketchChange>) -> Sketch {
    let mut sketch = Sketch::default();
    spline(&mut sketch, SPLINE, 1, &WAVE, false);
    for change in changes {
        sketch.apply_change(change);
    }
    sketch
}

fn curve(sketch: &Sketch) -> Chain {
    Chain::of_spline(sketch, SPLINE).expect("the spline has a curve")
}

/// Sets how long the arm of `point` ending at `handle` is on its other side.
fn side(point: u128, handle: u128, back: f64) -> SketchChange {
    SketchChange::SetSplineHandle {
        entity: SPLINE,
        point: id(point),
        handle: Some(id(handle)),
        back: Some(back),
    }
}

/// `sketch` with an arm where the curve has it at each place in `at`, their ends numbered from 31.
fn armed(mut sketch: Sketch, at: &[usize]) -> Sketch {
    for (index, next) in at.iter().zip(30..) {
        let (forward, _) = sketch
            .arm_ends(SPLINE, *index)
            .expect("every point has arms");
        let (_, changes) = arm_changes(&sketch, SPLINE, *index, forward, ids(next))
            .expect("the point takes an arm");
        for change in changes {
            sketch.apply_change(change);
        }
    }
    sketch
}

#[test]
fn points_two_writers_add_in_one_gap_go_in_the_order_they_lie() {
    let gap = [Some(2), Some(3)];
    let near = beside_at(50, (13.0, 8.0), gap);
    let far = beside_at(60, (19.0, 6.0), gap);
    let one = edited(near.clone().into_iter().chain(far.clone()));
    let other = edited(far.into_iter().chain(near));
    assert_eq!(through(&one), [1, 2, 50, 60, 3, 4, 5]);
    assert_eq!(curve(&one), curve(&other));
    let along = |sketch: &Sketch| {
        let chain = curve(sketch);
        (0..=300).all(|i| chain.direction(1.0 + f64::from(i) / 100.0).x > 0.0)
    };
    assert!(along(&one), "the curve never turns back");

    // Past the last point of a closed one the first comes again.
    let round = |changes: Vec<SketchChange>| {
        let mut sketch = blob();
        for change in changes {
            sketch.apply_change(change);
        }
        through(&sketch)
    };
    let gap = [Some(8), Some(1)];
    let near = beside_at(50, (25.0, -11.0), gap);
    let far = beside_at(60, (29.0, -5.0), gap);
    let expected = [1, 2, 3, 4, 5, 6, 7, 8, 50, 60];
    assert_eq!(round([near.clone(), far.clone()].concat()), expected);
    assert_eq!(round([far, near].concat()), expected);
}

#[test]
fn points_added_on_one_spot_go_by_their_ids() {
    let gap = [Some(2), Some(3)];
    let (one, other) = (
        beside_at(50, (13.0, 8.0), gap),
        beside_at(60, (13.0, 8.0), gap),
    );
    let first = edited(one.clone().into_iter().chain(other.clone()));
    let second = edited(other.into_iter().chain(one));
    assert_eq!(through(&first), [1, 2, 50, 60, 3, 4, 5]);
    assert_eq!(through(&second), through(&first));
}

const CLOSE: SketchChange = SketchChange::SetSplineClosed {
    entity: SPLINE,
    closed: true,
};

#[test]
fn closing_a_spline_keeps_what_another_writer_changed() {
    let closed =
        |sketch: &Sketch| {
            sketch.entities.iter().any(|(id, e)| {
                *id == SPLINE && matches!(e, SketchEntity::Spline { closed: true, .. })
            }) && curve(sketch).is_closed()
        };
    let deleted = edited([SketchChange::DeletePoint { id: id(3) }, CLOSE]);
    assert!(closed(&deleted));
    assert_eq!(through(&deleted), [1, 2, 4, 5]);
    let added = edited(
        beside(50, [Some(2), Some(3)])
            .into_iter()
            .chain(std::iter::once(CLOSE)),
    );
    assert!(closed(&added));
    assert_eq!(through(&added), [1, 2, 50, 3, 4, 5]);
    let mut shaped = armed(edited([]), &[2]);
    let mirror = id(0x77);
    shaped.apply_change(SketchChange::SetPattern {
        id: mirror,
        pattern: SketchPattern {
            sources: vec![SPLINE],
            kind: PatternKind::Mirror {
                axis: modeling_module::operation::sketch::Y_AXIS,
            },
            mixed_ids: false,
        },
    });
    shaped.apply_change(CLOSE);
    assert!(closed(&shaped));
    assert_eq!(shaped.patterns.len(), 1, "the mirror stays");
    assert!(shaped.point_position(id(31)).is_some(), "the arm stays");
    assert!(Chain::of_spline(&shaped, copy_id(mirror, SPLINE, 1))
        .expect("the copy has a curve")
        .is_closed());

    let few = edited([3, 4, 5].map(|n| SketchChange::DeletePoint { id: id(n) }));
    let mut still = few.clone();
    still.apply_change(CLOSE);
    assert_eq!(still, few, "two points hold no area");
    let mut open = deleted;
    open.apply_change(SketchChange::SetSplineClosed {
        entity: SPLINE,
        closed: false,
    });
    assert!(!curve(&open).is_closed());
}

#[test]
fn a_spline_runs_on_past_a_point_that_is_missing() {
    let mut points = WAVE.to_vec();
    points.remove(2);
    let mut without = Sketch::default();
    spline(&mut without, SPLINE, 1, &points, false);
    let mut sketch = edited([]);
    sketch.points.retain(|(point, _)| *point != id(3));
    assert_eq!(curve(&sketch).pieces(), curve(&without).pieces());
    assert_eq!(sketch.arm_ends(SPLINE, 3), without.arm_ends(SPLINE, 2));
    assert_eq!(sketch.arm_ends(SPLINE, 2), None);
}

#[test]
fn an_arm_parts_the_curve_before_it_from_the_curve_after() {
    let sketch = armed(edited([]), &[2]);
    let before = curve(&sketch);
    for (x, y) in [(24.0, 7.0), (50.0, 30.0), (22.1, 5.1)] {
        for (moved, still) in [(4, 0..2), (2, 2..4)] {
            let mut after = sketch.clone();
            after.apply_change(SketchChange::MovePoint {
                id: id(moved),
                pos: Point2D::new(x, y),
            });
            let after = curve(&after);
            assert_eq!(after.pieces()[still.clone()], before.pieces()[still]);
            assert_ne!(after.pieces(), before.pieces());
        }
    }
}

#[test]
fn pulling_one_end_of_an_arm_leaves_the_length_of_the_other() {
    let sketch = armed(edited([]), &[2]);
    let at = Point2D::new(22.0, 5.0);
    let lengths = |sketch: &Sketch| {
        let (ahead, behind) = sketch.arm_ends(SPLINE, 2).expect("the point has arms");
        let across = (ahead.x - at.x) * (behind.y - at.y) - (ahead.y - at.y) * (behind.x - at.x);
        assert!(across.abs() < 1e-9, "both ends lie on one line");
        (ahead.distance(at), behind.distance(at))
    };
    let whole = lengths(&sketch);
    for (ahead, to) in [(true, (30.0, 1.0)), (false, (15.0, 1.0))] {
        let to = Point2D::new(to.0, to.1);
        let (end, back) = pulled_arm(&sketch, SPLINE, 2, ahead, to).expect("the arm turns");
        let mut after = sketch.clone();
        after.apply_change(SketchChange::MovePoint {
            id: id(31),
            pos: end,
        });
        after.apply_change(side(3, 31, back.expect("a middle arm has two lengths")));
        let turned = lengths(&after);
        let (pulled, kept, before) = if ahead {
            (turned.0, turned.1, whole.1)
        } else {
            (turned.1, turned.0, whole.0)
        };
        assert!((pulled - to.distance(at)).abs() < 1e-9);
        assert!((kept - before).abs() < 1e-9);
    }
}

/// The lengths of both sides of the arm at place `index`, the one toward the next point first.
fn sides(sketch: &Sketch, index: usize) -> (f64, f64) {
    let point = sketch.spline_points(SPLINE).expect("the spline is there")[index].point;
    let at = sketch.point_position(point).expect("the point is there");
    let (ahead, behind) = sketch.arm_ends(SPLINE, index).expect("the point has arms");
    (ahead.distance(at), behind.distance(at))
}

fn stored_back(sketch: &Sketch, index: usize) -> Option<f64> {
    sketch.spline_points(SPLINE).expect("the spline is there")[index].back
}

/// Whether the pieces `now` run where the pieces `then` ran.
fn same_pieces(now: &[Cubic], then: &[Cubic]) -> bool {
    let mut pairs = now.iter().zip(then);
    now.len() == then.len()
        && pairs.all(|(a, b)| {
            let mut ends = a.control.iter().zip(&b.control);
            ends.all(|(p, q)| p.distance(*q) < 1e-9)
        })
}

#[test]
fn an_arm_at_a_free_end_has_one_length_which_shapes_the_curve() {
    for (index, piece, control) in [(0, 0, 1), (4, 3, 2)] {
        let sketch = armed(edited([]), &[index]);
        assert_eq!(stored_back(&sketch, index), None);
        let at = curve(&sketch).pieces()[piece].control[if index == 0 { 0 } else { 3 }];
        for ahead in [true, false] {
            let to = Point2D::new(at.x + 3.0, at.y + 4.0);
            let (end, back) = pulled_arm(&sketch, SPLINE, index, ahead, to).expect("it turns");
            assert_eq!(back, None);
            let mut after = sketch.clone();
            after.apply_change(SketchChange::MovePoint {
                id: id(31),
                pos: end,
            });
            let (next, before) = sides(&after, index);
            assert!((next - 5.0).abs() < 1e-9 && (before - 5.0).abs() < 1e-9);
            let shaped = curve(&after).pieces()[piece].control[control];
            assert!(
                (shaped.distance(at) - 5.0).abs() < 1e-9,
                "it shapes the curve"
            );
        }
        // A length somebody sends all the same tells nothing there.
        let mut sent = sketch.clone();
        let point = if index == 0 { 1 } else { 5 };
        sent.apply_change(side(point, 31, 9.0));
        assert_eq!(sent, sketch);
    }
}

#[test]
fn a_dimension_of_the_last_arm_changes_the_curve() {
    let mut sketch = armed(edited([]), &[4]);
    for point in 1..=5 {
        sketch.apply_change(SketchChange::SetPointFixed {
            id: id(point),
            fixed: true,
        });
    }
    let before = curve(&sketch);
    let (length, _) = sides(&sketch, 4);
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(70),
        constraint: aligned(5, 31, length / 2.0),
    });
    for change in converged_moves(&sketch) {
        sketch.apply_change(change);
    }
    let (ahead, behind) = sides(&sketch, 4);
    assert!((ahead - length / 2.0).abs() < 1e-6 && (behind - ahead).abs() < 1e-9);
    assert!(!same_pieces(
        &curve(&sketch).pieces()[3..],
        &before.pieces()[3..]
    ));
}

fn aligned(a: u128, b: u128, value: f64) -> SketchConstraint {
    SketchConstraint::Distance {
        a: id(a),
        b: id(b),
        value,
        axis: DistanceAxis::Aligned,
    }
}

#[test]
fn an_arm_whose_point_becomes_an_end_keeps_the_curve() {
    let mut sketch = armed(edited([]), &[2]);
    sketch.apply_change(side(3, 31, 4.0));
    let (ahead, _) = sides(&sketch, 2);
    let before = curve(&sketch);
    let level = SketchConstraint::Parallel {
        a: id(31),
        b: X_AXIS,
    };
    for (n, constraint) in [(70, aligned(3, 31, ahead)), (71, level)] {
        let id = id(n);
        sketch.apply_change(SketchChange::AddConstraint { id, constraint });
    }

    let without = |points: [u128; 2]| {
        let mut after = sketch.clone();
        for point in points {
            after.apply_change(SketchChange::DeletePoint { id: id(point) });
        }
        after
    };
    let last = without([5, 4]);
    assert_eq!(through(&last), [1, 2, 3]);
    assert!(same_pieces(curve(&last).pieces(), &before.pieces()[..2]));
    assert_eq!(stored_back(&last, 2), None);
    let held: Vec<Uuid> = last.constraints.iter().map(|(id, _)| *id).collect();
    assert_eq!(held, [id(71)], "only the direction still holds");

    let first = without([1, 2]);
    assert_eq!(through(&first), [3, 4, 5]);
    assert!(same_pieces(curve(&first).pieces(), &before.pieces()[2..]));
    assert_eq!(stored_back(&first, 0), None);
    assert_eq!(first.constraints, sketch.constraints);
}

#[test]
fn an_arm_whose_point_stops_being_an_end_keeps_the_curve() {
    for (index, between) in [(4, [Some(5), None]), (0, [None, Some(1)])] {
        let sketch = armed(edited([]), &[index]);
        let (length, _) = sides(&sketch, index);
        let before = curve(&sketch);
        let mut longer = sketch.clone();
        for change in beside_at(9, (60.0, 40.0), between) {
            longer.apply_change(change);
        }
        let own = if index == 0 { 1 } else { index };
        assert_eq!(stored_back(&longer, own), Some(length));
        let after = curve(&longer);
        let old = if index == 0 { 1..5 } else { 0..4 };
        assert!(same_pieces(&after.pieces()[old], before.pieces()));

        let mut closed = sketch.clone();
        closed.apply_change(SketchChange::SetSplineClosed {
            entity: SPLINE,
            closed: true,
        });
        assert_eq!(stored_back(&closed, index), Some(length));
        let shaped = if index == 0 { 0..1 } else { 3..4 };
        let near = |chain: &Chain| {
            let piece = chain.pieces()[shaped.clone()][0].control;
            if index == 0 {
                [piece[0], piece[1]]
            } else {
                [piece[3], piece[2]]
            }
        };
        let pairs = near(&curve(&closed)).into_iter().zip(near(&before));
        assert!(pairs.into_iter().all(|(p, q)| p.distance(q) < 1e-9));

        closed.apply_change(SketchChange::SetSplineClosed {
            entity: SPLINE,
            closed: false,
        });
        assert_eq!(closed, sketch);
    }
}

#[test]
fn a_mirrored_spline_follows_an_arm_at_an_end() {
    let mut sketch = armed(edited([]), &[2, 4]);
    sketch.apply_change(side(3, 31, 4.0));
    let mirror = id(0x77);
    sketch.apply_change(SketchChange::SetPattern {
        id: mirror,
        pattern: SketchPattern {
            sources: vec![SPLINE],
            kind: PatternKind::Mirror {
                axis: modeling_module::operation::sketch::Y_AXIS,
            },
            mixed_ids: false,
        },
    });
    let mirrored = |sketch: &Sketch, says: &str| {
        let copy = copy_id(mirror, SPLINE, 1);
        let copied = Chain::of_spline(sketch, copy).expect("the copy has a curve");
        for (own, copy) in curve(sketch).pieces().iter().zip(copied.pieces()) {
            for (p, q) in own.control.iter().zip(&copy.control) {
                assert!(p.distance(Point2D::new(-q.x, q.y)) < 1e-9, "{says}");
            }
        }
        let last = sketch.spline_points(copy).and_then(|points| points.last());
        assert_eq!(last.expect("it has points").back, None, "{says}");
    };
    let handle = sketch.spline_points(SPLINE).expect("the spline is there")[4]
        .handle
        .expect("the last arm is used");
    let pos = Point2D::new(47.0, 9.0);
    sketch.apply_change(SketchChange::MovePoint { id: handle, pos });
    mirrored(&sketch, "pulled at the last point");
    for point in [5, 4] {
        sketch.apply_change(SketchChange::DeletePoint { id: id(point) });
    }
    assert!((sides(&sketch, 2).0 - 4.0).abs() < 1e-9);
    mirrored(&sketch, "with a new last point");
}

#[test]
fn a_point_added_beside_an_arm_at_an_end_keeps_both_parts() {
    for (index, param) in [(4, 3.5), (0, 0.5)] {
        let sketch = armed(edited([]), &[index]);
        let mut after = sketch.clone();
        for change in add_point_changes(&sketch, SPLINE, param, ids(60)).expect("it takes one") {
            after.apply_change(change);
        }
        let before = curve(&sketch);
        let after = curve(&after);
        for i in 0..=400 {
            let p = before.at(before.end() * f64::from(i) / 400.0);
            assert!(after.nearest(p).1 < 0.7, "{param}: {i}");
        }
        let (length, _) = sides(&sketch, index);
        let own = if index == 0 { 0 } else { 5 };
        let (ahead, behind) = after.arms(own).expect("the arm stays");
        assert!(
            (ahead.distance(behind) - length).abs() < 1e-9,
            "half as long"
        );
    }
}

#[test]
fn a_length_no_arm_can_have_is_not_stored() {
    let sketch = armed(edited([]), &[2]);
    for back in [f64::NAN, f64::INFINITY, 0.0, -3.0, 1e-9] {
        let mut after = sketch.clone();
        after.apply_change(side(3, 31, back));
        let point = after.spline_points(SPLINE).expect("the spline is there")[2];
        assert_eq!((point.handle, point.back), (Some(id(31)), None), "{back}");
        let (ahead, behind) = after.arm_ends(SPLINE, 2).expect("the point has arms");
        assert!(ahead.x > 22.0 && behind.x < 22.0);
    }
    let mut taken = sketch;
    taken.apply_change(SketchChange::SetSplineHandle {
        entity: SPLINE,
        point: id(3),
        handle: None,
        back: Some(4.0),
    });
    assert_eq!(
        taken.spline_points(SPLINE).expect("the spline is there")[2],
        SplinePoint::new(id(3))
    );
}

#[test]
fn a_point_added_between_two_arms_changes_nothing() {
    for param in [1.03, 1.4, 1.5, 1.9] {
        let sketch = armed(edited([]), &[1, 2]);
        let before = curve(&sketch);
        let mut after = sketch.clone();
        for change in add_point_changes(&sketch, SPLINE, param, ids(60)).expect("it takes one") {
            after.apply_change(change);
        }
        assert_eq!(through(&after), [1, 2, 61, 3, 4, 5]);
        let after = curve(&after);
        for i in 0..=400 {
            let p = before.at(before.end() * f64::from(i) / 400.0);
            assert!(after.nearest(p).1 < 1e-9, "{param}: {i}");
        }
    }
}

#[test]
fn a_point_added_beside_an_arm_keeps_the_curve_on_its_other_side() {
    let sketch = armed(edited([]), &[2]);
    let before = curve(&sketch);
    for (param, still) in [(2.05, 0..2), (2.2, 0..2), (1.9, 3..5)] {
        let mut after = sketch.clone();
        for change in add_point_changes(&sketch, SPLINE, param, ids(60)).expect("it takes one") {
            after.apply_change(change);
        }
        let after = curve(&after);
        let shift = usize::from(still.start > 0);
        for (now, then) in after.pieces()[still.clone()]
            .iter()
            .zip(&before.pieces()[still.start - shift..still.end - shift])
        {
            for (p, q) in now.control.iter().zip(&then.control) {
                assert!(p.distance(*q) < 1e-12, "{param}");
            }
        }
        for i in 0..=400 {
            let p = before.at(before.end() * f64::from(i) / 400.0);
            assert!(after.nearest(p).1 < 0.7, "{param}: {i}");
        }
    }
}

#[test]
fn no_point_is_added_where_one_is() {
    let sketch = edited([]);
    for param in [0.0, 2.0, 4.0] {
        assert_eq!(add_point_changes(&sketch, SPLINE, param, ids(60)), None);
    }
}

#[test]
fn a_spline_whose_ends_are_joined_bounds_one_area_without_a_warning() {
    let mut sketch = Sketch::default();
    let drop = [
        (0.0, 0.0),
        (20.0, 9.0),
        (34.0, 0.0),
        (20.0, -9.0),
        (0.0, 0.0),
    ];
    spline(&mut sketch, SPLINE, 1, &drop, false);
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(20),
        constraint: SketchConstraint::Coincident { a: id(1), b: id(5) },
    });
    let found = profile(&sketch);
    assert_eq!((found.regions.len(), found.fragments.len()), (1, 1));
    let built = built(&body(sketch));
    assert_eq!(built.warnings, vec![]);
    assert_eq!(built.shape.faces().count(), 3);
}

#[test]
fn a_point_added_beside_a_deleted_one_goes_next_to_the_other_neighbor() {
    let gone = |n| SketchChange::DeletePoint { id: id(n) };
    let gap = [Some(2), Some(3)];
    let after =
        |deleted: Vec<SketchChange>| through(&edited(deleted.into_iter().chain(beside(50, gap))));
    assert_eq!(after(vec![gone(2)]), [1, 50, 3, 4, 5]);
    assert_eq!(after(vec![gone(3)]), [1, 2, 50, 4, 5]);
    assert_eq!(after(vec![gone(2), gone(3)]), [1, 4, 5, 50]);
}

#[test]
fn the_same_point_is_added_once_and_a_deleted_spline_takes_none() {
    let gap = [Some(2), Some(3)];
    let twice = edited(beside(50, gap).into_iter().chain(beside(50, gap)));
    assert_eq!(through(&twice), [1, 2, 50, 3, 4, 5]);
    let none =
        edited(std::iter::once(SketchChange::DeleteEntity { id: SPLINE }).chain(beside(50, gap)));
    assert!(none.spline_points(SPLINE).is_none());
}

#[test]
fn a_spline_goes_on_without_a_deleted_point_and_goes_with_its_last_two() {
    let mut sketch = edited([]);
    for (point, left) in [(3, vec![1, 2, 4, 5]), (1, vec![2, 4, 5]), (5, vec![2, 4])] {
        for change in remove_point_changes(&sketch, SPLINE, id(point)) {
            sketch.apply_change(change);
        }
        assert_eq!(through(&sketch), left);
        assert_eq!(sketch.points.len(), left.len(), "no point is left over");
    }
    for change in remove_point_changes(&sketch, SPLINE, id(4)) {
        sketch.apply_change(change);
    }
    assert_eq!(sketch, Sketch::default());
}

#[test]
fn an_arm_goes_with_its_point_its_spline_and_when_it_is_taken() {
    let armed = {
        let sketch = edited([]);
        let (_, changes) = arm_changes(&sketch, SPLINE, 1, Point2D::new(14.0, 12.0), ids(30))
            .expect("the point takes an arm");
        edited(changes)
    };
    let arm = id(31);
    assert!(armed.point_position(arm).is_some());
    assert!(armed.lone_points().is_empty());
    for change in [
        SketchChange::DeletePoint { id: id(2) },
        SketchChange::RemoveSplinePoint {
            entity: SPLINE,
            point: id(2),
        },
        SketchChange::DeleteEntity { id: SPLINE },
        SketchChange::SetSplineHandle {
            entity: SPLINE,
            point: id(2),
            handle: None,
            back: None,
        },
    ] {
        let mut after = armed.clone();
        after.apply_change(change.clone());
        assert!(after.point_position(arm).is_none(), "{change:?}");
    }
    let mut late = edited([SketchChange::DeleteEntity { id: SPLINE }]);
    late.apply_change(SketchChange::AddPoint {
        id: arm,
        point: at(1.0, 1.0),
    });
    late.apply_change(SketchChange::SetSplineHandle {
        entity: SPLINE,
        point: id(2),
        handle: Some(arm),
        back: None,
    });
    assert!(
        late.point_position(arm).is_none(),
        "nothing is left to shape"
    );
}

/// A project with one part that holds [`edited`] without changes as its sketch.
fn shared_part() -> (Project, ModuleRegistry, DataId) {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let part = "/Part".try_into().unwrap();
    let data = view
        .create_document::<ModelingModule>(&mut cb, part)
        .primary;
    project.apply_changes(cb, &reg).unwrap();
    let create = ModelingTransaction::Create(Create {
        id: id(100),
        before: None,
        name: "Sketch 1".into(),
        operation: ModelingOperation::Sketch(edited([])),
        part_number: None,
        folder: None,
        joins_touching: true,
    });
    commit(&mut project, &reg, data, vec![create]);
    (project, reg, data)
}

fn commit(
    project: &mut Project,
    reg: &ModuleRegistry,
    data: DataId,
    txs: Vec<ModelingTransaction>,
) {
    let view = project.create_view(reg).unwrap();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let mut cb = ChangeBuilder::from(&part);
    for tx in txs {
        part.apply_persistent(tx, &mut cb);
    }
    project.apply_changes(cb, reg).unwrap();
}

#[test]
fn an_arm_whose_end_another_window_took_back_is_no_arm_and_the_next_pull_starts_one() {
    let (project, reg, data) = shared_part();
    let sketch_in = |project: &Project| -> Sketch {
        let view = project.create_view(&reg).unwrap();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let ModelingOperation::Sketch(sketch) = &part.persistent.steps()[0].operation else {
            panic!("the step is a sketch");
        };
        sketch.clone()
    };
    let pull = |project: &mut Project, to: Point2D, first: u128| {
        let pulled = arm_changes(&sketch_in(project), SPLINE, 2, to, ids(first));
        let edit = |change| ModelingTransaction::Edit {
            step_id: id(100),
            change: ModelingChange::Sketch(change),
        };
        let (_, changes) = pulled.expect("the point takes an arm");
        commit(project, &reg, data, changes.into_iter().map(edit).collect());
    };
    let own = |sketch: &Sketch| sketch.spline_points(SPLINE).expect("the spline is there")[2];

    let plain = sketch_in(&project);
    let mut first = project.fork_replica(UserId::new());
    pull(&mut first, Point2D::new(26.0, 6.0), 30);
    let mut second = first.fork_replica(UserId::new());
    pull(&mut second, Point2D::new(27.0, 9.0), 40);
    assert_eq!(own(&sketch_in(&second)).handle, Some(id(31)));

    first.undo();
    first.merge_remote(&second, &reg).unwrap();
    let left = sketch_in(&first);
    assert_eq!(own(&left), SplinePoint::new(id(3)), "no arm without an end");
    assert_eq!(curve(&left), curve(&plain));
    pull(&mut first, Point2D::new(27.0, 9.0), 50);
    let again = sketch_in(&first);
    assert_eq!(own(&again).handle, Some(id(51)));
    assert_ne!(curve(&again), curve(&plain), "the arm shapes the curve");
}

#[test]
fn a_point_added_with_an_arm_whose_end_is_gone_has_no_arm() {
    let gone = SplinePoint {
        handle: Some(id(77)),
        back: Some(3.0),
        ..SplinePoint::new(id(50))
    };
    let sketch = edited([
        SketchChange::AddPoint {
            id: id(50),
            point: at(17.0, 9.0),
        },
        SketchChange::AddSplinePoint {
            entity: SPLINE,
            between: [Some(id(2)), Some(id(3))],
            point: gone,
        },
    ]);
    let points = sketch.spline_points(SPLINE).expect("the spline is there");
    assert_eq!(points[2], SplinePoint::new(id(50)));
}

#[test]
fn a_new_arm_where_the_curve_has_it_changes_nothing() {
    let sketch = edited([]);
    let before = Chain::of_spline(&sketch, SPLINE).expect("the spline has a curve");
    let (forward, _) = sketch.arm_ends(SPLINE, 2).expect("every point has arms");
    let (_, changes) =
        arm_changes(&sketch, SPLINE, 2, forward, ids(30)).expect("the point takes an arm");
    let after = Chain::of_spline(&edited(changes), SPLINE).expect("the spline has a curve");
    for i in 0..=200 {
        let param = before.end() * f64::from(i) / 200.0;
        assert!(before.at(param).distance(after.at(param)) < 1e-9);
    }
}

#[test]
fn a_point_added_on_the_curve_shifts_it_little() {
    let sketch = edited([]);
    let before = Chain::of_spline(&sketch, SPLINE).expect("the spline has a curve");
    let changes =
        add_point_changes(&sketch, SPLINE, 1.4, ids(30)).expect("the curve takes a point");
    let sketch = edited(changes);
    assert_eq!(through(&sketch), [1, 2, 31, 3, 4, 5]);
    let after = Chain::of_spline(&sketch, SPLINE).expect("the spline has a curve");
    for i in 0..=100 {
        let p = before.at(before.end() * f64::from(i) / 100.0);
        assert!(after.nearest(p).1 < 1.0, "{i}");
    }
}

/// A line from (-20, 0) ending where the wave starts.
fn wave_after_a_line() -> Sketch {
    let mut sketch = edited([]);
    sketch.points.push((id(10), at(-20.0, 0.0)));
    line(&mut sketch, id(0x10), id(10), id(1));
    sketch
}

fn direction(sketch: &Sketch) -> (f64, f64) {
    let chain = Chain::of_spline(sketch, SPLINE).expect("the spline has a curve");
    let d = chain.direction(0.0);
    let length = d.distance(Point2D::default());
    (d.x / length, d.y / length)
}

#[test]
fn a_spline_tangent_to_a_line_leaves_the_way_the_line_comes() {
    let mut sketch = wave_after_a_line();
    let (changes, constraint) =
        tangent_changes(&sketch, id(0x10), SPLINE, ids(30)).expect("the curves share an end");
    for change in changes {
        sketch.apply_change(change);
    }
    let (x, y) = direction(&sketch);
    assert!((x - 1.0).abs() < 1e-12 && y.abs() < 1e-12);
    assert!(matches!(constraint, SketchConstraint::Parallel { .. }));
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(0xc0),
        constraint,
    });
    // The line turns, and the spline with it.
    sketch.apply_change(SketchChange::SetPointFixed {
        id: id(10),
        fixed: true,
    });
    let turned = solve_drag(&sketch, id(1), Point2D::new(0.0, 8.0), &[], &[]).expect("it solves");
    for (point, pos) in turned.positions {
        sketch.apply_change(SketchChange::MovePoint { id: point, pos });
    }
    let end = sketch.point_position(id(1)).expect("the end is there");
    let (dx, dy) = (end.x + 20.0, end.y);
    let length = Point2D::new(dx, dy).distance(Point2D::default());
    let (x, y) = direction(&sketch);
    assert!(end.y > 5.0, "the end followed the cursor");
    assert!((x - dx / length).abs() < 1e-6 && (y - dy / length).abs() < 1e-6);
}

#[test]
fn a_spline_tangent_to_an_arc_goes_on_round_it() {
    let mut sketch = edited([]);
    // A quarter from (0, -20) up to the start of the wave, coming in straight up.
    sketch.points.push((id(10), at(-20.0, 0.0)));
    sketch.points.push((id(11), at(-20.0, -20.0)));
    sketch.entities.push((
        id(0x10),
        SketchEntity::Arc {
            center: id(10),
            start: id(11),
            end: id(1),
        },
    ));
    let (changes, constraint) =
        tangent_changes(&sketch, SPLINE, id(0x10), ids(30)).expect("the curves share an end");
    for change in changes {
        sketch.apply_change(change);
    }
    let (x, y) = direction(&sketch);
    assert!(x.abs() < 1e-12 && (y - 1.0).abs() < 1e-12);
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(0xc0),
        constraint,
    });
    assert_eq!(solve_sketch(&sketch, None).status, SolveStatus::Converged);
    assert_eq!(converged_moves(&sketch), vec![], "it holds already");
}

#[test]
fn a_second_tangent_holds_the_other_corner_of_a_loop() {
    let mut sketch = edited([]);
    line(&mut sketch, id(0x10), id(1), id(5));
    let mut next = 30;
    let mut held = Vec::new();
    for _ in 0..3 {
        let (changes, constraint) = tangent_changes(&sketch, SPLINE, id(0x10), || {
            next += 1;
            id(next)
        })
        .expect("the curves share both ends");
        if sketch.has_equivalent(&constraint) {
            break;
        }
        for change in changes {
            sketch.apply_change(change);
        }
        held.push(id(0xc0 + next));
        sketch.apply_change(SketchChange::AddConstraint {
            id: id(0xc0 + next),
            constraint,
        });
    }
    assert_eq!(held.len(), 2, "one per corner");
    let chain = curve(&sketch);
    for param in [0.0, chain.end()] {
        let d = chain.direction(param);
        assert!(d.x < 0.0 && d.y.abs() < 1e-12, "out along the line");
    }
}

#[test]
fn an_arm_goes_along_when_its_point_moves() {
    let sketch = edited([]);
    let (arm, changes) = arm_changes(&sketch, SPLINE, 1, Point2D::new(14.0, 12.0), ids(30))
        .expect("the point takes an arm");
    let sketch = edited(changes);
    let moved = solve_drag(&sketch, id(2), Point2D::new(12.0, 3.0), &[], &[]).expect("it solves");
    let place = |of: Uuid| {
        moved
            .positions
            .iter()
            .find(|(p, _)| *p == of)
            .expect("it is solved")
            .1
    };
    let (p, end) = (place(id(2)), place(arm));
    assert!((end.x - p.x - 4.0).abs() < 1e-9 && (end.y - p.y - 4.0).abs() < 1e-9);
    // Pulling the arm turns the curve and leaves its point.
    let pulled = solve_drag(&sketch, arm, Point2D::new(16.0, 6.0), &[], &[]).expect("it solves");
    assert!(pulled
        .positions
        .iter()
        .all(|(p, pos)| *p != id(2) || pos.distance(Point2D::new(10.0, 8.0)) < 1e-9));
}

#[test]
fn a_copy_shows_the_carried_arm_of_its_source() {
    let mut sketch = armed(edited([]), &[1]);
    let mirror = id(0x77);
    sketch.apply_change(SketchChange::SetPattern {
        id: mirror,
        pattern: SketchPattern {
            sources: vec![SPLINE],
            kind: PatternKind::Mirror {
                axis: modeling_module::operation::sketch::Y_AXIS,
            },
            mixed_ids: false,
        },
    });
    let moved = solve_drag(&sketch, id(2), Point2D::new(14.0, 25.0), &[], &[]).expect("it solves");
    let place = |of: Uuid| {
        let found = moved.positions.iter().find(|(p, _)| *p == of);
        found.expect("it is solved").1
    };
    for point in [2, 31] {
        let (own, copy) = (place(id(point)), place(copy_id(mirror, id(point), 1)));
        assert!(copy.distance(Point2D::new(-own.x, own.y)) < 1e-6, "{point}");
    }
}

fn bits(points: &[(f64, f64)], arms: &[(usize, f64, f64)], closed: bool) -> Vec<[u64; 2]> {
    let points: Vec<FitPoint> = points
        .iter()
        .enumerate()
        .map(|(i, (x, y))| FitPoint {
            at: Point2D::new(*x, *y),
            arm: arms
                .iter()
                .find(|(of, _, _)| *of == i)
                .map(|(_, x, y)| Point2D::new(*x, *y)),
            back: None,
        })
        .collect();
    Chain::through(&points, closed)
        .expect("the points lie apart")
        .pieces()
        .iter()
        .flat_map(|p| [p.control[1], p.control[2]])
        .map(|p| [p.x.to_bits(), p.y.to_bits()])
        .collect()
}

#[test]
fn points_on_one_spot_and_arms_of_no_length_do_no_harm() {
    let doubled = [
        (0.0, 0.0),
        (0.0, 0.0),
        (10.0, 5.0),
        (10.0, 5.0),
        (20.0, 0.0),
    ];
    let plain = [(0.0, 0.0), (10.0, 5.0), (20.0, 0.0)];
    assert_eq!(bits(&doubled, &[], false), bits(&plain, &[], false));
    assert_eq!(
        bits(&plain, &[(1, 10.0, 5.0)], false),
        bits(&plain, &[], false)
    );
    let one_spot = FitPoint {
        at: Point2D::new(1.0, 1.0),
        arm: None,
        back: None,
    };
    assert!(Chain::through(&[one_spot, one_spot], false).is_none());
    assert!(Chain::through(&[one_spot], false).is_none());
}

#[test]
fn an_arm_grows_with_its_sketch() {
    let mut sketch = armed(edited([]), &[2]);
    sketch.apply_change(side(3, 31, 7.0));
    let before = curve(&sketch);
    let width = SketchConstraint::Distance {
        a: id(1),
        b: id(5),
        value: 123.0,
        axis: DistanceAxis::Aligned,
    };
    let (factor, changes) = first_dimension_scale(&sketch, &width).expect("nothing holds a size");
    for change in changes {
        sketch.apply_change(change);
    }
    let after = curve(&sketch);
    assert!((factor - 3.0).abs() < 1e-12);
    for i in 0..=100 {
        let param = before.end() * f64::from(i) / 100.0;
        let p = before.at(param);
        assert!(
            after
                .at(param)
                .distance(Point2D::new(p.x * factor, p.y * factor))
                < 1e-9,
            "{i}"
        );
    }
}

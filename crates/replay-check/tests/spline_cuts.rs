//! Trim and Extend leave the rest of a spline where it ran, natively and on the web.

use modeling_module::free_curve::Chain;
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
    Y_AXIS,
};
use modeling_module::operation::sketch_edit::{extend_changes, trim_changes};
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, SketchPattern};
use modeling_module::operation::sketch_solve::{apply_solution, solve_sketch};
use modeling_module::operation::sketch_spline::{
    arm_changes, pulled_arm, tangent_changes, SplinePoint,
};
use modeling_module::operation::Operation;
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

/// How far the kept curve may lie off the one before, in millimeters.
const NEAR: f64 = 1e-9;
const SPLINE: Uuid = Uuid::from_u128(0x5b);
/// Rises, falls and turns back on itself nowhere, so a vertical line crosses it once.
const WAVE: [(f64, f64); 6] = [
    (0.3, 0.7),
    (9.1, 13.9),
    (19.7, 4.1),
    (31.3, 17.3),
    (43.9, 9.7),
    (55.1, 21.1),
];

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn fresh(from: u128) -> impl FnMut() -> Uuid {
    let mut next = from;
    move || {
        next += 1;
        id(next)
    }
}

fn add_point(sketch: &mut Sketch, point: Uuid, (x, y): (f64, f64)) {
    let pos = Point2D::new(x, y);
    sketch
        .points
        .push((point, SketchPoint { pos, fixed: false }));
}

fn spline(points: &[(f64, f64)], closed: bool) -> Sketch {
    wasm_libc::init();
    let mut sketch = Sketch::default();
    let mut through = vec![];
    for (n, at) in (1..).zip(points) {
        add_point(&mut sketch, id(n), *at);
        through.push(SplinePoint::new(id(n)));
    }
    let entity = SketchEntity::Spline { through, closed };
    sketch.entities.push((SPLINE, entity));
    sketch
}

/// Gives the point at place `index` an arm that turns the curve there.
fn arm(sketch: &mut Sketch, index: usize, by: (f64, f64)) {
    let (end, _) = sketch
        .arm_ends(SPLINE, index)
        .expect("every point has an arm");
    let to = Point2D::new(end.x + by.0, end.y + by.1);
    let handles = fresh(0x100 + index as u128);
    let (_, changes) = arm_changes(sketch, SPLINE, index, to, handles).expect("it takes an arm");
    apply(sketch, changes);
}

/// Makes the side of an arm toward the point before `share` as long as it was.
fn shorter_back(sketch: &mut Sketch, index: usize, share: f64) {
    let own = sketch.spline_points(SPLINE).expect("it is a spline")[index];
    let at = sketch
        .point_position(own.point)
        .expect("the point is there");
    let (_, back) = sketch.arm_ends(SPLINE, index).expect("it has an arm");
    let to = Point2D::new(
        at.x + (back.x - at.x) * share,
        at.y + (back.y - at.y) * share,
    );
    let (handle, back) = pulled_arm(sketch, SPLINE, index, false, to).expect("the arm turns");
    let changes = vec![
        SketchChange::MovePoint {
            id: own.handle.expect("the arm is used"),
            pos: handle,
        },
        SketchChange::SetSplineHandle {
            entity: SPLINE,
            point: own.point,
            handle: own.handle,
            back: Some(back),
        },
    ];
    apply(sketch, changes);
}

fn upright(sketch: &mut Sketch, n: u128, x: f64) {
    let (a, b) = (id(n + 1), id(n + 2));
    add_point(sketch, a, (x, -40.0));
    add_point(sketch, b, (x, 60.0));
    let line = SketchEntity::Line { start: a, end: b };
    sketch.entities.push((id(n), line));
}

fn apply(sketch: &mut Sketch, changes: Vec<SketchChange>) {
    for change in changes {
        sketch.apply_change(change);
    }
}

fn settle(sketch: &mut Sketch) {
    let solved = solve_sketch(sketch, None);
    apply_solution(sketch, &solved);
}

fn chain(sketch: &Sketch, entity: Uuid) -> Chain {
    Chain::of_spline(sketch, entity).expect("the spline has a curve")
}

/// The largest distance of `part` from `whole`.
fn off(part: &Chain, whole: &Chain) -> f64 {
    (0..=600)
        .map(|i| part.at(part.end() * f64::from(i) / 600.0))
        .map(|p| whole.nearest(p).1)
        .fold(0.0, f64::max)
}

fn assert_on(part: &Chain, whole: &Chain, says: &str) {
    let off = off(part, whole);
    assert!(off < NEAR, "{says}: {off} off");
}

#[test]
#[wasm_bindgen_test]
fn five_cuts_leave_the_kept_part_where_it_ran() {
    for armed in [false, true] {
        let mut sketch = spline(&WAVE, false);
        if armed {
            arm(&mut sketch, 0, (1.0, -2.0));
            arm(&mut sketch, 2, (2.0, 3.0));
            shorter_back(&mut sketch, 2, 0.4);
            arm(&mut sketch, 5, (-1.0, 4.0));
        }
        let before = chain(&sketch, SPLINE);
        for (n, x) in (1..).zip([49.3, 4.7, 41.1, 13.3, 23.9]) {
            upright(&mut sketch, 0x1000 * n, x);
            // A cut right of the middle takes what lies right of it.
            let ends = chain(&sketch, SPLINE);
            let end = if x > 20.0 { ends.end() } else { 0.0 };
            let ids = fresh(0x1000 * n + 0x10);
            let changes = trim_changes(&sketch, SPLINE, ends.at(end), ids);
            apply(&mut sketch, changes.expect("the line cuts the spline"));
            let kept = chain(&sketch, SPLINE);
            assert_on(&kept, &before, &format!("cut {n}, arms {armed}"));
            let cut = kept.at(if x > 20.0 { kept.end() } else { 0.0 });
            assert!((cut.x - x).abs() < 1e-6, "it ends at the line: {cut:?}");
        }
        let kept = chain(&sketch, SPLINE);
        let (from, to) = (kept.at(0.0), kept.at(kept.end()));
        assert!((from.x - 13.3).abs() < 1e-6 && (to.x - 23.9).abs() < 1e-6);
    }
}

#[test]
#[wasm_bindgen_test]
fn a_cut_from_the_middle_leaves_two_splines() {
    let mut sketch = spline(&WAVE, false);
    arm(&mut sketch, 3, (2.0, 1.0));
    shorter_back(&mut sketch, 3, 0.6);
    let before = chain(&sketch, SPLINE);
    // Both cuts between the same two points.
    upright(&mut sketch, 0x1000, 33.7);
    upright(&mut sketch, 0x2000, 38.3);
    let (at, _) = before.nearest(Point2D::new(36.0, 15.0));
    let changes = trim_changes(&sketch, SPLINE, before.at(at), fresh(0x3000));
    apply(&mut sketch, changes.expect("the lines cut the spline"));
    let parts: Vec<Uuid> = sketch
        .entities
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| sketch.spline_points(*id).is_some())
        .collect();
    assert_eq!(parts.len(), 2);
    for part in &parts {
        assert_on(&chain(&sketch, *part), &before, "a part");
    }
    let ends = |id: Uuid| {
        let chain = chain(&sketch, id);
        [chain.at(0.0).x, chain.at(chain.end()).x]
    };
    let mut ends: Vec<f64> = parts.into_iter().flat_map(ends).collect();
    ends.sort_by(f64::total_cmp);
    for (end, expected) in ends.iter().zip([0.3, 33.7, 38.3, 55.1]) {
        assert!((end - expected).abs() < 1e-6, "{ends:?}");
    }
}

#[test]
#[wasm_bindgen_test]
fn a_cut_opens_a_closed_spline_and_keeps_the_rest() {
    let outline = [
        (0.0, 0.0),
        (21.0, -7.0),
        (39.0, 5.0),
        (31.0, 27.0),
        (9.0, 29.0),
    ];
    for (armed, at) in [(false, 45.0), (true, 45.0), (false, -20.0), (true, -20.0)] {
        let mut sketch = spline(&outline, true);
        if armed {
            arm(&mut sketch, 2, (1.0, 5.0));
        }
        let before = chain(&sketch, SPLINE);
        upright(&mut sketch, 0x1000, 17.0);
        let changes = trim_changes(
            &sketch,
            SPLINE,
            before.at(before.nearest(Point2D::new(at, 11.0)).0),
            fresh(0x2000),
        );
        apply(&mut sketch, changes.expect("the line cuts the spline"));
        let kept = chain(&sketch, SPLINE);
        assert!(!kept.is_closed());
        assert_on(&kept, &before, &format!("arm {armed}, click at {at}"));
        let side = kept.at(kept.end() / 2.0).x - 17.0;
        assert!(side * (at - 17.0) < 0.0, "the other side stays");
        for end in [0.0, kept.end()] {
            assert!((kept.at(end).x - 17.0).abs() < 1e-6, "it ends at the line");
        }
        assert!(kept.at(0.0).distance(kept.at(kept.end())) > 10.0);
    }
}

#[test]
#[wasm_bindgen_test]
fn a_cut_beside_a_tangent_keeps_the_curve_and_the_tangent() {
    let mut sketch = spline(&WAVE, false);
    add_point(&mut sketch, id(0x51), (-14.0, -11.0));
    let line = SketchEntity::Line {
        start: id(0x51),
        end: id(1),
    };
    sketch.entities.push((id(0x50), line));
    let (changes, held) =
        tangent_changes(&sketch, SPLINE, id(0x50), fresh(0x52)).expect("they share an end");
    apply(&mut sketch, changes);
    sketch.apply_change(SketchChange::AddConstraint {
        id: id(0x60),
        constraint: held.clone(),
    });
    settle(&mut sketch);
    let before = chain(&sketch, SPLINE);
    // Both cuts lie in the piece after the end the line is tangent to.
    for (n, x) in [(1, 7.9), (2, 4.3)] {
        upright(&mut sketch, 0x1000 * n, x);
        let curve = chain(&sketch, SPLINE);
        let ids = fresh(0x1000 * n + 0x10);
        let changes = trim_changes(&sketch, SPLINE, curve.at(curve.end()), ids);
        apply(&mut sketch, changes.expect("the line cuts the spline"));
        let kept = chain(&sketch, SPLINE);
        assert_on(&kept, &before, &format!("cut {n}"));
        assert!((kept.at(kept.end()).x - x).abs() < 1e-6);
    }
    assert!(sketch.constraints.iter().any(|(_, c)| *c == held));
    // What the cut left holds, so solving moves nothing.
    settle(&mut sketch);
    let off = off(&chain(&sketch, SPLINE), &before);
    assert!(off < 1e-6, "{off} off");
}

#[test]
#[wasm_bindgen_test]
fn an_extended_spline_runs_straight_on_and_stays_where_it_was() {
    for armed in [false, true] {
        for (end, x) in [(6, 71.0), (1, -13.0)] {
            let mut sketch = spline(&WAVE, false);
            if armed {
                arm(&mut sketch, 0, (1.0, -3.0));
                arm(&mut sketch, 5, (2.0, -3.0));
            }
            let before = chain(&sketch, SPLINE);
            upright(&mut sketch, 0x1000, x);
            let changes = extend_changes(&sketch, SPLINE, id(end), fresh(0x2000));
            apply(&mut sketch, changes.expect("the line lies ahead"));
            let after = chain(&sketch, SPLINE);
            assert_on(&before, &after, &format!("end {end}, arms {armed}"));
            // The new piece is straight from the old end to the line.
            let last = if end == 6 { before.end() } else { 0.0 };
            let (from, way) = (before.at(last), before.direction(last));
            let new = if end == 6 { after.end() - 0.5 } else { 0.5 };
            for param in [new - 0.3, new, new + 0.3] {
                let p = after.at(param);
                let aside = (p.x - from.x) * way.y - (p.y - from.y) * way.x;
                assert!(aside.abs() / way.x.hypot(way.y) < NEAR, "{p:?}");
            }
            let tip = after.at(if end == 6 { after.end() } else { 0.0 });
            assert!((tip.x - x).abs() < NEAR, "{tip:?}");
        }
    }
}

/// A spline cut twice, so its ends and the points next to them have arms.
fn cut() -> Sketch {
    let mut sketch = spline(&WAVE, false);
    for (n, x, end) in [(1, 47.0, 1.0), (2, 13.0, 0.0)] {
        upright(&mut sketch, 0x1000 * n, x);
        let curve = chain(&sketch, SPLINE);
        let ids = fresh(0x1000 * n + 0x10);
        let changes = trim_changes(&sketch, SPLINE, curve.at(curve.end() * end), ids);
        apply(&mut sketch, changes.expect("the line cuts the spline"));
    }
    let through = sketch.spline_points(SPLINE).expect("it is a spline");
    for p in [&through[..2], &through[through.len() - 2..]].concat() {
        assert!(p.handle.is_some() && p.back.is_some(), "{p:?}");
    }
    sketch
}

#[test]
#[wasm_bindgen_test]
fn a_scaled_or_mirrored_cut_spline_keeps_its_shape() {
    let mut sketch = cut();
    let before = chain(&sketch, SPLINE);
    let mirror = id(0x77);
    let axis = Y_AXIS;
    sketch.apply_change(SketchChange::SetPattern {
        id: mirror,
        pattern: SketchPattern {
            sources: vec![SPLINE],
            kind: PatternKind::Mirror { axis },
        },
    });
    let copy = chain(&sketch, copy_id(mirror, SPLINE, 1));
    for (_, point) in &mut sketch.points {
        point.pos = Point2D::new(point.pos.x * 2.5, point.pos.y * 2.5);
    }
    for (_, entity) in &mut sketch.entities {
        if let SketchEntity::Spline { through, .. } = entity {
            for p in through {
                p.back = p.back.map(|back| back * 2.5);
            }
        }
    }
    let scaled = chain(&sketch, SPLINE);
    for i in 0..=300 {
        let param = before.end() * f64::from(i) / 300.0;
        let (p, q, r) = (before.at(param), copy.at(param), scaled.at(param));
        assert!(p.distance(Point2D::new(-q.x, q.y)) < NEAR);
        assert!(r.distance(Point2D::new(p.x * 2.5, p.y * 2.5)) < NEAR);
    }
}

/// The nearest point that stays got its arm from the cut, and gives it back like any other.
#[test]
#[wasm_bindgen_test]
fn the_arm_of_a_cut_can_be_deleted() {
    let mut sketch = cut();
    let own = sketch.spline_points(SPLINE).expect("it is a spline")[1];
    sketch.apply_change(SketchChange::SetSplineHandle {
        entity: SPLINE,
        point: own.point,
        handle: None,
        back: None,
    });
    let left = sketch.spline_points(SPLINE).expect("it is a spline")[1];
    assert_eq!(left, SplinePoint::new(own.point));
    let handle = own.handle.expect("the cut gave it an arm");
    assert_eq!(sketch.point_position(handle), None);
}

/// The arm of the point at place `index` and its length dimension, as `Dimension` on both its points stores it.
fn dimension_arm(sketch: &mut Sketch, index: usize) -> Uuid {
    let own = sketch.spline_points(SPLINE).expect("it is a spline")[index];
    let handle = own.handle.expect("the arm is used");
    let ends = [own.point, handle].map(|p| sketch.point_position(p).expect("stored"));
    let held = id(0x6000);
    sketch.apply_change(SketchChange::AddConstraint {
        id: held,
        constraint: SketchConstraint::Distance {
            a: own.point,
            b: handle,
            value: ends[0].distance(ends[1]),
            axis: DistanceAxis::Aligned,
        },
    });
    held
}

#[test]
#[wasm_bindgen_test]
fn a_cut_or_a_longer_curve_frees_the_length_of_the_arm_it_shortens() {
    // A cut after point 3, one before it, one far from it, and Extend at the end.
    for (index, x, stays) in [(2, 25.0, false), (2, 47.0, true), (5, 62.0, false)] {
        let mut sketch = spline(&WAVE, false);
        arm(&mut sketch, index, (3.0, 2.0));
        let held = dimension_arm(&mut sketch, index);
        settle(&mut sketch);
        let before = chain(&sketch, SPLINE);
        upright(&mut sketch, 0x1000, x);
        let ids = fresh(0x2000);
        let changes = if index == 5 {
            extend_changes(&sketch, SPLINE, id(6), ids)
        } else {
            trim_changes(&sketch, SPLINE, before.at(before.end()), ids)
        };
        apply(&mut sketch, changes.expect("the line meets the spline"));
        settle(&mut sketch);
        let after = chain(&sketch, SPLINE);
        let off = if index == 5 {
            off(&before, &after)
        } else {
            off(&after, &before)
        };
        assert!(off < 1e-6, "{off} off, {x}");
        let kept = sketch.constraints.iter().any(|(c, _)| *c == held);
        assert_eq!(kept, stays, "{x}");
    }
}

#[test]
#[wasm_bindgen_test]
fn a_cut_right_beside_a_point_ends_at_it() {
    for (beside, end) in [(5e-8, 1.0), (-5e-8, 1.0), (5e-8, 0.0), (-5e-8, 0.0)] {
        let mut sketch = spline(&WAVE, false);
        let before = chain(&sketch, SPLINE);
        upright(&mut sketch, 0x1000, WAVE[2].0 + beside);
        let changes = trim_changes(
            &sketch,
            SPLINE,
            before.at(before.end() * end),
            fresh(0x2000),
        );
        apply(&mut sketch, changes.expect("the line cuts the spline"));
        let mut points: Vec<Uuid> = sketch
            .spline_points(SPLINE)
            .expect("it is a spline")
            .iter()
            .map(|p| p.point)
            .collect();
        points.sort_unstable();
        let count = points.len();
        points.dedup();
        assert_eq!(points.len(), count, "no point twice, {beside} {end}");
        assert_on(&chain(&sketch, SPLINE), &before, &format!("{beside} {end}"));
    }
}

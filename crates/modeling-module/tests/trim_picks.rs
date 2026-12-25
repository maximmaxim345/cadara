//! A region pick beside a trim in the middle of a curve, which puts the rest of that curve on a new
//! one with an id of its own. A region the trim leaves as it was is still the picked one.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;

use common::picks::{
    draw_line, edit_sketch, found_again, lost, model_with_selected_region, pt, saved_before, DEPTH,
    SKETCH_STEP,
};
use modeling_module::operation::sketch::{Point2D, Sketch, SketchChange, SketchEntity};
use modeling_module::operation::sketch_edit::{extend_changes, trim_changes};
use modeling_module::operation::sketch_pattern::{PatternKind, PatternRow, SketchPattern};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::PersistentData;
use modeling_module::profile::{
    build_profile, CurveFragment, FragmentCurve, Profile, ProfileRegion, RegionLookup, RegionRef,
};
use std::f64::consts::TAU;
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn at(radius: f64, angle: f64) -> Point2D {
    Point2D::new(radius * angle.cos(), radius * angle.sin())
}

fn moved(p: Point2D, by: Point2D) -> Point2D {
    Point2D::new(p.x + by.x, p.y + by.y)
}

/// What a layout is drawn from.
#[derive(Clone, Copy)]
enum Curve {
    /// Through the point at this distance from the origin, at an angle.
    Line(f64, f64),
    /// Around a point with a radius.
    Circle(Point2D, f64),
    /// Around the origin with radius 10, from one angle to another.
    Arc(f64, f64),
    /// Like it on an ellipse 8 high.
    Flat(f64, f64),
    /// From one point to another.
    Segment((f64, f64), (f64, f64)),
}

/// The curves with the ids that `ids` gives, their points from 1000 on.
fn drawn(curves: &[Curve], ids: impl Fn(u128) -> u128) -> Sketch {
    let mut sketch = Sketch::default();
    let mut points = 1000;
    let mut point = |sketch: &mut Sketch, p: Point2D| {
        points += 1;
        sketch.points.push((id(points), pt(p.x, p.y)));
        id(points)
    };
    for (n, curve) in (0..).zip(curves) {
        let entity = match *curve {
            Curve::Line(angle, distance) => {
                let middle = at(distance, angle + TAU / 4.0);
                SketchEntity::Line {
                    start: point(&mut sketch, moved(middle, at(-16.0, angle))),
                    end: point(&mut sketch, moved(middle, at(16.0, angle))),
                }
            }
            Curve::Circle(center, radius) => SketchEntity::Circle {
                center: point(&mut sketch, center),
                radius,
            },
            Curve::Arc(from, to) => SketchEntity::Arc {
                center: point(&mut sketch, Point2D::new(0.0, 0.0)),
                start: point(&mut sketch, at(10.0, from)),
                end: point(&mut sketch, at(10.0, to)),
            },
            Curve::Flat(from, to) => {
                let [start, end] = [from, to].map(|angle| {
                    let p = at(10.0, angle);
                    Point2D::new(p.x, p.y * 0.8)
                });
                SketchEntity::EllipticalArc {
                    center: point(&mut sketch, Point2D::new(0.0, 0.0)),
                    major: point(&mut sketch, Point2D::new(10.0, 0.0)),
                    minor: 8.0,
                    start: point(&mut sketch, start),
                    end: point(&mut sketch, end),
                }
            }
            Curve::Segment(from, to) => SketchEntity::Line {
                start: point(&mut sketch, Point2D::new(from.0, from.1)),
                end: point(&mut sketch, Point2D::new(to.0, to.1)),
            },
        };
        sketch.entities.push((id(ids(n)), entity));
    }
    sketch
}

fn profile(sketch: &Sketch) -> Profile {
    build_profile(id(SKETCH_STEP), sketch)
}

/// The start, middle and end of a fragment.
fn spots(fragment: &CurveFragment) -> [Point2D; 3] {
    match fragment.curve {
        FragmentCurve::Line { from: a, to: b } => {
            let middle = Point2D::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y));
            [a, middle, b]
        }
        FragmentCurve::Arc {
            center,
            radius,
            start,
            end,
        } => [start, f64::midpoint(start, end), end].map(|angle| moved(center, at(radius, angle))),
        FragmentCurve::Ellipse(part) => [0.0, part.sweep / 2.0, part.sweep].map(|to| part.at(to)),
        FragmentCurve::Spline { .. } => unreachable!("no sketch here holds a spline"),
    }
}

/// The middles of the pieces around a region.
fn outline(profile: &Profile, region: &ProfileRegion) -> Vec<Point2D> {
    (profile.fragments.iter())
        .filter(|f| region.key.boundary.contains(&f.key))
        .map(|f| spots(f)[1])
        .collect()
}

/// The sketch after trimming the piece of `entity` nearest to `at`, new ids counting from `fresh`.
fn trimmed(sketch: &Sketch, entity: Uuid, at: Point2D, fresh: u128) -> Sketch {
    let mut fresh = fresh;
    let changes = trim_changes(sketch, entity, at, || {
        fresh += 1;
        id(fresh)
    });
    let mut after = sketch.clone();
    for change in changes.expect("the piece is trimmable") {
        after.apply_change(change);
    }
    after
}

/// Every sketch a trim in the middle of a line or arc makes of `sketch`, and what extending an end
/// at the gap back over it makes of that.
fn trims(sketch: &Sketch, fresh: u128) -> Vec<(Sketch, Vec<Sketch>)> {
    (profile(sketch).fragments.iter())
        .map(|f| {
            (
                f.key.entity,
                trimmed(sketch, f.key.entity, spots(f)[1], fresh),
            )
        })
        .filter(|(_, after)| after.entities.len() > sketch.entities.len())
        .map(|(entity, after)| {
            let (rest, definition) = after.entities.last().expect("the trim added a curve");
            let old = after.entities.iter().find(|(id, _)| *id == entity);
            let ends = [
                old.map(|(id, e)| (id, e, true)),
                Some((rest, definition, false)),
            ];
            let back = (ends.into_iter().flatten())
                .filter_map(|(id, e, end)| {
                    let (SketchEntity::Line { start, end: last }
                    | SketchEntity::Arc {
                        start, end: last, ..
                    }
                    | SketchEntity::EllipticalArc {
                        start, end: last, ..
                    }) = e
                    else {
                        return None;
                    };
                    let mut back = after.clone();
                    for change in
                        extend_changes(&after, *id, if end { *last } else { *start }, Uuid::new_v4)?
                    {
                        back.apply_change(change);
                    }
                    Some(back)
                })
                .collect();
            (after, back)
        })
        .collect()
}

/// Fails unless a new pick of each region of `before` that `after` still has is that region, also
/// after the sketch moved away from the picked points, and unless a pick of one it no longer has is
/// lost or says so. How many of the regions it still has go by other names there.
fn stay_picked(before: &Sketch, after: &Sketch) -> usize {
    let (was, now) = (profile(before), profile(after));
    let mut lookup = RegionLookup::new(&now, after);
    let mut renamed = 0;
    for region in &was.regions {
        let around = outline(&was, region);
        let same = |profile: &Profile, region: &ProfileRegion, by: Point2D| {
            let here = outline(profile, region);
            here.len() == around.len()
                && (around.iter()).all(|p| here.iter().any(|q| moved(*p, by).distance(*q) < 1e-6))
        };
        let pick = RegionRef::new(region.key.clone(), region.probe);
        let still = |r: &&ProfileRegion| same(&now, r, Point2D::new(0.0, 0.0));
        let found = lookup.pick(&pick);
        let Some(there) = now.regions.iter().find(still) else {
            assert!(
                found.is_none_or(|found| !found.same_outline),
                "{:?} changed without a word in {after:?}",
                region.probe
            );
            continue;
        };
        let found = found.unwrap_or_else(|| panic!("{:?} is lost in {after:?}", region.probe));
        assert!(
            found.same_outline && found.regions == [there],
            "{:?} is {found:?} in {after:?}",
            region.probe
        );
        if there.key == region.key {
            continue;
        }
        renamed += 1;
        for by in [(30.0, 40.0), (8.0, 0.0), (0.0, -8.0)] {
            let by = Point2D::new(by.0, by.1);
            let mut elsewhere = after.clone();
            for (_, point) in &mut elsewhere.points {
                point.pos = moved(point.pos, by);
            }
            let there = profile(&elsewhere);
            let found = there.picked_by(&elsewhere, &pick);
            assert!(
                matches!(found.as_deref(), Some([only]) if same(&there, only, by)),
                "{:?} moved by {by:?} is {found:?} in {after:?}",
                region.probe
            );
        }
    }
    renamed
}

#[test]
fn a_region_beside_a_trim_in_the_middle_of_a_curve_stays_picked() {
    use Curve::{Arc, Circle, Flat, Line, Segment};
    let origin = Point2D::new(0.0, 0.0);
    let layouts: [&[Curve]; 8] = [
        &[Circle(origin, 10.0), Line(0.6, 0.0), Line(1.4, 1.0)],
        &[
            Line(0.1, 6.0),
            Line(0.1, -6.0),
            Line(1.6, 6.0),
            Line(1.6, -6.0),
        ],
        &[
            Circle(origin, 9.0),
            Circle(at(12.0, 0.3), 7.0),
            Line(0.3, 1.0),
        ],
        &[Arc(0.4, 5.4), Line(1.4, 2.0), Line(2.9, 0.0)],
        &[Flat(0.4, 5.4), Line(1.4, 2.0), Line(2.9, 0.0)],
        &[
            Circle(origin, 5.0),
            Line(0.2, 0.0),
            Line(0.3, 7.0),
            Line(1.7, 3.0),
        ],
        // Regions with a hole.
        &[
            Line(0.0, 6.0),
            Line(0.0, -6.0),
            Line(TAU / 4.0, 6.0),
            Line(TAU / 4.0, -6.0),
            Circle(origin, 2.0),
        ],
        // Lines drawn end to end, meeting on a crossing line and between two of them.
        &[
            Segment((-12.0, 3.0), (0.0, 3.0)),
            Segment((0.0, 3.0), (12.0, 3.0)),
            Segment((-12.0, -3.0), (4.0, -3.0)),
            Segment((4.0, -3.0), (12.0, -3.0)),
            Segment((-8.0, -9.0), (-8.0, 9.0)),
            Segment((0.0, -9.0), (0.0, 9.0)),
            Segment((8.0, -9.0), (8.0, 9.0)),
        ],
    ];
    // New curves get ids above or below those drawn, which decides who names a shared corner.
    for (fresh, up) in [(5000, true), (10, false), (10, true)] {
        let (mut renamed, mut extended) = (0, 0);
        for curves in layouts {
            let sketch = drawn(curves, |n| if up { 100 + n } else { 200 - n });
            for (once, back) in trims(&sketch, fresh) {
                renamed += stay_picked(&sketch, &once);
                for back in back {
                    extended += stay_picked(&sketch, &back);
                }
                for (twice, _) in trims(&once, fresh + 50) {
                    renamed += stay_picked(&once, &twice) + stay_picked(&sketch, &twice);
                }
            }
        }
        assert!(renamed > 50, "only {renamed} regions got new names");
        assert!(extended > 50, "only {extended} after extending back");
    }
}

#[test]
fn a_region_beside_many_trims_stays_picked() {
    use Curve::Segment;
    let mut curves = vec![
        Segment((-1.0, 0.0), (25.0, 0.0)),
        Segment((-1.0, 1.0), (25.0, 1.0)),
    ];
    let up = |x: u32| Segment((f64::from(x), -1.0), (f64::from(x), 2.0));
    curves.extend((0..=24).map(up));
    let before = drawn(&curves, |n| 100 + n);
    let mut after = before.clone();
    for (x, fresh) in (0..24).step_by(2).zip((5000..).step_by(50)) {
        let at = Point2D::new(f64::from(x) + 0.5, 0.0);
        let piece = |f: &&CurveFragment| spots(f)[1].distance(at) < 1e-6;
        let entity = profile(&after)
            .fragments
            .iter()
            .find(piece)
            .unwrap()
            .key
            .entity;
        after = trimmed(&after, entity, at, fresh);
    }
    assert_eq!(after.entities.len(), before.entities.len() + 12);
    assert_eq!(stay_picked(&before, &after), 12);
}

/// Fails unless the region at `probe` stays picked when the piece of `entity` at `cut` goes.
fn keeps(curves: &[Curve], ids: impl Fn(u128) -> u128, probe: Point2D, entity: u128, cut: Point2D) {
    let before = drawn(curves, ids);
    let after = trimmed(&before, id(entity), cut, 5000);
    assert_eq!(after.entities.len(), before.entities.len() + 1);
    let was = profile(&before);
    let key = was.region_containing(probe).expect("a region").key.clone();
    let now = profile(&after);
    let found = RegionLookup::new(&now, &after).pick(&RegionRef::new(key, probe));
    let found = found.unwrap_or_else(|| panic!("lost in {after:?}"));
    assert!(found.same_outline, "{found:?}");
    assert_eq!(found.regions, [now.region_containing(probe).unwrap()]);
}

#[test]
fn a_curve_ending_where_a_trimmed_one_does_is_not_taken_for_it() {
    use Curve::{Arc, Circle, Segment};
    let up = |x: f64| Segment((x, -1.0), (x, 4.0));
    let ray = |angle: f64| {
        let (from, to) = (at(4.0, angle), at(12.0, angle));
        Segment((from.x, from.y), (to.x, to.y))
    };
    // The second curve lies on the first one up to the piece that goes.
    let lines = [
        Segment((0.0, 0.0), (12.0, 0.0)),
        Segment((1.0, 0.0), (5.0, 0.0)),
        up(5.0),
        up(7.0),
        up(9.0),
        Segment((0.0, 3.0), (12.0, 3.0)),
    ];
    let circle = Circle(Point2D::new(0.0, 0.0), 6.0);
    let arcs = [
        Arc(0.2, 5.0),
        Arc(0.3, 1.1),
        ray(1.1),
        ray(1.7),
        ray(2.4),
        circle,
    ];
    for (curves, probe, cut) in [
        (lines, Point2D::new(8.0, 1.0), Point2D::new(6.0, 0.0)),
        (arcs, at(8.0, 2.0), at(10.0, 1.4)),
    ] {
        for up in [true, false] {
            let ids = |n| if up { 100 + n } else { 200 - n };
            keeps(&curves, ids, probe, ids(0), cut);
            let mut swapped = curves;
            swapped.swap(0, 1);
            keeps(&swapped, ids, probe, ids(1), cut);
        }
    }
}

#[test]
fn a_short_piece_left_of_a_long_line_still_shows_its_direction() {
    for step in 0..12 {
        let angle = f64::from(step).mul_add(0.5, 0.1);
        let start = Point2D::new(-7000.0, 4000.0);
        // Along the long line and beside it.
        let on = |along: f64, beside: f64| {
            moved(
                moved(start, at(along, angle)),
                at(beside, angle + TAU / 4.0),
            )
        };
        let from_to = |a: Point2D, b: Point2D| Curve::Segment((a.x, a.y), (b.x, b.y));
        let across = |along: f64| from_to(on(along, -20.0), on(along, 80.0));
        let curves = [
            from_to(start, on(20_000.0, 0.0)),
            from_to(on(0.0, 50.0), on(20_000.0, 50.0)),
            across(0.01),
            across(100.0),
            across(19_000.0),
            across(19_900.0),
        ];
        keeps(&curves, |n| 100 + n, on(19_500.0, 25.0), 100, on(50.0, 0.0));
    }
}

/// A sector of a disc cut by lines 110 and 111, picked and extruded.
fn sector() -> PersistentData {
    let circle = Curve::Circle(Point2D::new(0.0, 0.0), 10.0);
    let lines = [Curve::Line(0.58, 0.0), Curve::Line(1.38, 0.0)];
    let sketch = drawn(&[lines[0], lines[1], circle], |n| 110 + n);
    model_with_selected_region(sketch, Point2D::new(4.5, -2.7))
}

fn sketch(pd: &PersistentData) -> Sketch {
    let step = pd.steps().iter().find(|s| s.id == id(SKETCH_STEP)).unwrap();
    let ModelingOperation::Sketch(sketch) = &step.operation else {
        panic!("a sketch");
    };
    sketch.clone()
}

fn trim(pd: &mut PersistentData, entity: u128, at: Point2D) {
    let sketch = sketch(pd);
    let points = sketch.points.iter().map(|(id, _)| id);
    let used = points.chain(sketch.constraints.iter().map(|(id, _)| id));
    let mut fresh = used.map(|id| id.as_u128()).fold(5000, u128::max);
    let changes = trim_changes(&sketch, id(entity), at, || {
        fresh += 1;
        id(fresh)
    });
    for change in changes.expect("the piece is trimmable") {
        edit_sketch(pd, change);
    }
}

#[test]
fn a_body_beside_a_trim_in_the_middle_of_a_line_stays_without_a_warning() {
    let angle = TAU / 2.0 - (1.38 - 0.58);
    let area = 50.0 * angle;
    for old in [false, true] {
        let mut pd = sector();
        if old {
            pd = saved_before(&pd);
        }
        trim(&mut pd, 110, at(-5.0, 0.58));
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!((built.shape.volume() - area * DEPTH).abs() < 1e-6);
        // A pick saved before keeps the rule and the warning it had.
        assert_eq!(found_again(&built), old);
    }
}

#[test]
fn a_line_drawn_later_still_splits_a_pick_beside_a_trim() {
    let volume = sector().build().shape.volume();
    for (from, to) in [
        ((3.0, -12.0), (4.0, 12.0)),
        ((-12.0, -3.0), (12.0, -2.0)),
        ((0.0, -12.0), (12.0, 3.0)),
    ] {
        let mut pd = sector();
        trim(&mut pd, 110, at(-5.0, 0.58));
        draw_line(&mut pd, 700, from, to);
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!((built.shape.volume() - volume).abs() < 1e-6, "{from:?}");
    }
}

/// Lines 100 (y = -6), 101 (y = 6), 102 (x = -6), 103 (x = 6), 104 (x = -10) and 105 (x = 12), the
/// middle cell extruded.
fn cells() -> PersistentData {
    let across = |y: f64| Curve::Segment((-16.0, y), (16.0, y));
    let up = |x: f64| Curve::Segment((x, -16.0), (x, 16.0));
    let curves = [
        across(-6.0),
        across(6.0),
        up(-6.0),
        up(6.0),
        up(-10.0),
        up(12.0),
    ];
    model_with_selected_region(drawn(&curves, |n| 100 + n), Point2D::new(1.0, 1.0))
}

#[test]
fn a_corner_cut_off_after_a_trim_beside_the_pick_still_warns() {
    let whole = 144.0 * DEPTH;
    for beside in [false, true] {
        let mut pd = cells();
        if beside {
            trim(&mut pd, 100, Point2D::new(-8.0, -6.0));
            let built = pd.build();
            assert!((built.shape.volume() - whole).abs() < 1e-6);
            assert!(!found_again(&built));
        }
        draw_line(&mut pd, 700, (2.0, 7.0), (7.0, 2.0));
        // The top and the right side go back to it from their far ends.
        for at in [(14.0, 6.0), (9.0, 6.0), (4.5, 6.0)] {
            trim(&mut pd, 101, Point2D::new(at.0, at.1));
        }
        trim(&mut pd, 103, Point2D::new(6.0, 11.0));
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!((built.shape.volume() - 4.5f64.mul_add(-DEPTH, whole)).abs() < 1e-6);
        assert!(found_again(&built), "trimmed beside it: {beside}");
    }
}

#[test]
fn a_cell_opened_by_a_trim_is_lost() {
    // Closing the gap would give the pick all its walls, but it has no region.
    let mut pd = cells();
    trim(&mut pd, 100, Point2D::new(0.0, -6.0));
    let built = pd.build();
    assert!(lost(&built), "{:?}", built.errors);
}

#[test]
fn a_pick_whose_trimmed_curve_is_gone_or_elsewhere_does_not_change_silently() {
    let mut trimmed = cells();
    trim(&mut trimmed, 100, Point2D::new(-8.0, -6.0));
    // Without the old curve nothing says where the new one came from.
    let mut gone = trimmed.clone();
    edit_sketch(&mut gone, SketchChange::DeleteEntity { id: id(100) });
    // The new one a little lower is still a wall of the cell, but not in line.
    let mut lower = trimmed;
    let Some((_, SketchEntity::Line { start, end })) = sketch(&lower).entities.last().cloned()
    else {
        panic!("the trim added a line");
    };
    for (id, x) in [(start, -6.0), (end, 16.0)] {
        let pos = Point2D::new(x, -7.0);
        edit_sketch(&mut lower, SketchChange::MovePoint { id, pos });
    }
    for pd in [gone, lower] {
        let built = pd.build();
        assert!(lost(&built) || found_again(&built), "{:?}", built.errors);
    }
}

#[test]
fn copies_of_a_curve_trimmed_in_the_middle_do_not_change_silently() {
    // A cell between four longer lines and a fifth across an overhang, twice more along X.
    let across = |y: f64| Curve::Segment((-3.0, y), (5.0, y));
    let up = |x: f64| Curve::Segment((x, -1.0), (x, 5.0));
    let curves = [across(0.0), across(4.0), up(0.0), up(4.0), up(-2.0)];
    let mut before = drawn(&curves, |n| 100 + n);
    let row = PatternRow {
        spacing: 20.0,
        count: 3,
        direction: id(101),
    };
    before.apply_change(SketchChange::SetPattern {
        id: id(610),
        pattern: SketchPattern::new(
            (100..105).map(id).collect(),
            PatternKind::Linear {
                first: row,
                second: None,
            },
        ),
    });
    let cells = [2.0, 22.0, 42.0].map(|x| Point2D::new(x, 1.0));
    let was = profile(&before);
    let pick = |p: &Point2D| {
        let region = was.region_containing(*p).expect("a cell");
        RegionRef::new(region.key.clone(), *p)
    };
    let picks = before.region_picks(id(SKETCH_STEP), cells.iter().map(pick).collect());
    assert!(picks.iter().all(|r| r.pattern.is_some_and(|p| p.follows)));
    // The rest of the bottom line is on a new curve, which the pattern does not copy.
    let after = trimmed(&before, id(100), Point2D::new(-1.0, 0.0), 5000);
    assert_eq!(after.entities.len(), before.entities.len() + 1);
    let now = profile(&after);
    assert!(now.region_containing(cells[0]).is_some());
    assert!(now.region_containing(cells[1]).is_none());
    let mut lookup = RegionLookup::new(&now, &after);
    for r in &picks {
        assert!(
            lookup.pick(r).is_none_or(|found| !found.same_outline),
            "{r:?}"
        );
    }
}

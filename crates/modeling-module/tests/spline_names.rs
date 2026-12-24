//! The names of the pieces closed splines and other closed curves cut each other into, while the points of a spline change.

use modeling_module::free_curve::Chain;
use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchEntity, SketchPoint, Y_AXIS,
};
use modeling_module::operation::sketch_edit::trim_changes;
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, SketchPattern};
use modeling_module::operation::sketch_spline::{
    add_point_changes, remove_point_changes, SplinePoint,
};
use modeling_module::operation::Operation;
use modeling_module::profile::{build_profile, CurveFragment, RegionRef};
use modeling_module::topo::name::FragmentStart;
use sketch_solver::math;
use uuid::Uuid;

const SPLINE: Uuid = Uuid::from_u128(0x5b);
const OTHER: Uuid = Uuid::from_u128(0x5c);

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// Eight points round a flat oval, 60 by 34 mm.
const BLOB: [(f64, f64); 8] = [
    (30.0, 0.0),
    (24.0, 13.0),
    (4.0, 17.0),
    (-18.0, 12.0),
    (-30.0, 1.0),
    (-20.0, -13.0),
    (0.0, -15.0),
    (22.0, -14.0),
];

fn closed_spline(sketch: &mut Sketch, entity: Uuid, first: u128, points: &[(f64, f64)]) {
    let through = (first..)
        .zip(points)
        .map(|(n, (x, y))| {
            let pos = Point2D::new(*x, *y);
            sketch
                .points
                .push((id(n), SketchPoint { pos, fixed: false }));
            SplinePoint::new(id(n))
        })
        .collect();
    let closed = true;
    sketch
        .entities
        .push((entity, SketchEntity::Spline { through, closed }));
}

fn circle(sketch: &mut Sketch, center: (f64, f64), radius: f64) {
    let pos = Point2D::new(center.0, center.1);
    sketch
        .points
        .push((id(90), SketchPoint { pos, fixed: false }));
    let center = id(90);
    sketch
        .entities
        .push((OTHER, SketchEntity::Circle { center, radius }));
}

fn line(sketch: &mut Sketch, a: (f64, f64), b: (f64, f64)) {
    for (n, (x, y)) in [(91, a), (92, b)] {
        let pos = Point2D::new(x, y);
        sketch
            .points
            .push((id(n), SketchPoint { pos, fixed: false }));
    }
    let (start, end) = (id(91), id(92));
    sketch
        .entities
        .push((id(0x5d), SketchEntity::Line { start, end }));
}

/// `points` in the order given and the other way round.
fn both_ways(points: &[(f64, f64)]) -> [Vec<(f64, f64)>; 2] {
    [points.to_vec(), points.iter().rev().copied().collect()]
}

/// Points round an oval of half `width` by half `height` about (`x`, 0).
fn oval(x: f64, width: f64, height: f64, count: u32) -> Vec<(f64, f64)> {
    (0..count)
        .map(|i| {
            let angle = std::f64::consts::TAU * (f64::from(i) + 0.3) / f64::from(count);
            let (sin, cos) = math::sin_cos(angle);
            (x + width * cos, height * sin)
        })
        .collect()
}

fn pieces(sketch: &Sketch) -> Vec<CurveFragment> {
    build_profile(id(1000), sketch).fragments
}

/// How far two pieces lie apart, each point of one from the nearest of the other.
fn apart(a: &CurveFragment, b: &CurveFragment) -> f64 {
    let (a, b) = (a.curve.points(256), b.curve.points(256));
    let far = |a: &[Point2D], b: &[Point2D]| {
        let nearest = |p: &Point2D| b.iter().map(|q| p.distance(*q)).fold(f64::MAX, f64::min);
        a.iter().map(nearest).fold(0.0, f64::max)
    };
    far(&a, &b).max(far(&b, &a))
}

/// How many names of `before` are left in `after`, each checked to be on the piece it was on.
fn kept(before: &[CurveFragment], after: &[CurveFragment], what: &str) -> usize {
    let own = |of: &CurveFragment| {
        let same = after.iter().filter(|f| f.key.entity == of.key.entity);
        same.min_by(|a, b| apart(a, of).total_cmp(&apart(b, of)))
            .expect("the curve is still there")
            .key
    };
    before
        .iter()
        .filter(|f| {
            let named = after.iter().any(|now| now.key == f.key);
            assert!(
                !named || own(f) == f.key,
                "{what}: a name went to another piece"
            );
            named
        })
        .count()
}

/// Every sketch one point added to or taken out of spline `entity` leads to.
fn edits(sketch: &Sketch, entity: Uuid) -> Vec<(String, Sketch)> {
    let points: Vec<Uuid> = sketch
        .spline_points(entity)
        .expect("the spline is there")
        .iter()
        .map(|p| p.point)
        .collect();
    let edited = |changes: Vec<SketchChange>| {
        let mut after = sketch.clone();
        for change in changes {
            after.apply_change(change);
        }
        after
    };
    let mut all = Vec::new();
    for (i, point) in points.iter().enumerate() {
        let without = edited(remove_point_changes(sketch, entity, *point));
        all.push((format!("without point {i}"), without));
        for part in [0.1, 0.5, 0.9] {
            let mut next = 500;
            let changes = add_point_changes(sketch, entity, i as f64 + part, || {
                next += 1;
                id(next)
            });
            let with = edited(changes.expect("the curve takes a point"));
            all.push((format!("with a point at {i} + {part}"), with));
        }
    }
    all
}

#[test]
fn two_crossings_keep_their_names_whatever_happens_to_the_points() {
    let backwards: Vec<(f64, f64)> = BLOB.iter().rev().copied().collect();
    for blob in [&BLOB[..], &backwards] {
        let mut on_circle = Sketch::default();
        closed_spline(&mut on_circle, SPLINE, 1, blob);
        let mut on_spline = on_circle.clone();
        circle(&mut on_circle, (30.0, 0.0), 12.0);
        closed_spline(&mut on_spline, OTHER, 20, &oval(30.0, 12.0, 11.0, 7));
        for (sketch, splines) in [(on_circle, &[SPLINE][..]), (on_spline, &[SPLINE, OTHER])] {
            let before = pieces(&sketch);
            assert_eq!(before.len(), 4);
            for entity in splines {
                for (what, after) in edits(&sketch, *entity) {
                    assert_eq!(kept(&before, &pieces(&after), &what), 4, "{what}");
                }
            }
        }
    }
}

#[test]
fn a_name_of_more_crossings_stays_on_its_piece_or_is_gone() {
    let mut on_circle = Sketch::default();
    closed_spline(&mut on_circle, SPLINE, 1, &BLOB);
    let mut on_spline = on_circle.clone();
    circle(&mut on_circle, (0.0, 0.0), 22.0);
    closed_spline(&mut on_spline, OTHER, 20, &oval(0.0, 14.0, 30.0, 7));
    for (sketch, splines) in [(on_circle, &[SPLINE][..]), (on_spline, &[SPLINE, OTHER])] {
        let before = pieces(&sketch);
        assert_eq!(before.len(), 8);
        let (mut held, mut lost) = (0, 0);
        for entity in splines {
            for (what, after) in edits(&sketch, *entity) {
                let kept = kept(&before, &pieces(&after), &what);
                held += usize::from(kept == 8);
                lost += usize::from(kept < 8);
            }
        }
        assert!(held > 5 && lost > 5, "{held} held, {lost} lost");
    }
}

#[test]
fn trimming_a_circle_across_a_closed_spline_keeps_a_picked_region() {
    for outline in both_ways(&oval(0.0, 20.0, 20.0, 6)) {
        let mut sketch = Sketch::default();
        closed_spline(&mut sketch, SPLINE, 1, &outline);
        circle(&mut sketch, (25.0, 0.0), 15.0);
        line(&mut sketch, (32.0, -30.0), (32.0, 30.0));
        let before = build_profile(id(1000), &sketch);
        for picked in [(15.0, 0.0), (-5.0, 0.0), (25.0, 0.0)].map(|(x, y)| Point2D::new(x, y)) {
            let region = before.region_containing(picked).expect("it is enclosed");
            let stored = RegionRef::new(region.key.clone(), picked);
            let mut next = 500;
            let trimmed = trim_changes(&sketch, OTHER, Point2D::new(40.0, 0.0), || {
                next += 1;
                id(next)
            });
            let mut after = sketch.clone();
            for change in trimmed.expect("the line cuts the circle") {
                after.apply_change(change);
            }
            let after = build_profile(id(1000), &after);
            let names = |of: &[CurveFragment]| -> Vec<_> {
                let cut = of.iter().map(|f| f.key);
                cut.filter(|k| k.entity == SPLINE).collect()
            };
            assert!(names(&after.fragments)
                .iter()
                .all(|name| !names(&before.fragments).contains(name)));
            let found = after.covered_by(&stored);
            assert_eq!(found.len(), 1);
            let there = after.region_containing(picked).expect("it is enclosed");
            assert_eq!(found[0].key, there.key, "{picked:?} became another region");
        }
    }
}

#[test]
fn a_new_pick_beside_a_closed_spline_stays_when_its_points_change() {
    let mut sketch = Sketch::default();
    closed_spline(&mut sketch, SPLINE, 1, &BLOB);
    circle(&mut sketch, (0.0, 0.0), 22.0);
    let before = build_profile(id(1000), &sketch);
    let mut renamed = 0;
    for picked in [
        (0.0, 0.0),
        (26.0, 0.0),
        (-26.0, 0.0),
        (0.0, 20.0),
        (0.0, -20.0),
    ] {
        let picked = Point2D::new(picked.0, picked.1);
        let region = before.region_containing(picked).expect("it is enclosed");
        let stored = RegionRef::new(region.key.clone(), picked);
        for (what, after) in edits(&sketch, SPLINE) {
            let after = build_profile(id(1000), &after);
            // Without some points the curve no longer runs beside the pick.
            let Some(there) = after.region_containing(picked) else {
                continue;
            };
            renamed += usize::from(there.key != stored.key);
            assert_eq!(after.covered_by(&stored), [there], "{what} at {picked:?}");
        }
    }
    assert!(renamed > 20, "{renamed} edits renamed the region");
}

#[test]
fn four_names_never_move_on_by_one_as_an_oval_turns() {
    let round = [(20.0, 0.0), (0.0, 20.0), (-20.0, 0.0), (0.0, -20.0)];
    for outline in both_ways(&round) {
        for flat in both_ways(&oval(0.0, 27.0, 14.0, 8)) {
            // Each name with whether its piece lies inside the other curve.
            let named = |tilt: f64| -> Vec<_> {
                let (sin, cos) = math::sin_cos(tilt.to_radians());
                let turned: Vec<(f64, f64)> = flat
                    .iter()
                    .map(|(x, y)| (x * cos - y * sin, x * sin + y * cos))
                    .collect();
                let mut sketch = Sketch::default();
                closed_spline(&mut sketch, SPLINE, 1, &outline);
                closed_spline(&mut sketch, OTHER, 20, &turned);
                let inside = |f: &CurveFragment| {
                    let all = f.curve.points(256);
                    let p = all[all.len() / 2];
                    let (x, y) = (p.x * cos + p.y * sin, p.y * cos - p.x * sin);
                    if f.key.entity == SPLINE {
                        math::hypot(x / 27.0, y / 14.0) < 1.0
                    } else {
                        math::hypot(x, y) < 20.0
                    }
                };
                let all = pieces(&sketch);
                assert_eq!(all.len(), 8, "at {tilt} degrees");
                all.iter().map(|f| (f.key, inside(f))).collect()
            };
            let before = named(30.0);
            let mut kept = 0;
            for tilt in 20..=75 {
                for (name, inside) in named(f64::from(tilt)) {
                    if let Some((_, was)) = before.iter().find(|(n, _)| *n == name) {
                        assert_eq!(*was, inside, "a name moved on by {tilt} degrees");
                        kept += 1;
                    }
                }
            }
            assert!(kept > 8, "the names stay for a small turn");
        }
    }
}

#[test]
fn a_circle_over_one_lobe_of_an_eight_keeps_its_names_as_the_other_lobe_grows() {
    let mut areas = vec![];
    for way in 0..2 {
        let eight = |far: f64| {
            let points = [
                (0.0, 0.0),
                (18.0, 10.0),
                (30.0, 1.0),
                (17.0, -9.0),
                (1.0, 1.5),
                (-19.0, 9.0),
                (-far, 0.0),
                (-17.0, -11.0),
            ];
            let mut sketch = Sketch::default();
            closed_spline(&mut sketch, SPLINE, 1, &both_ways(&points)[way]);
            circle(&mut sketch, (30.0, 1.0), 12.0);
            sketch
        };
        let area = |sketch: &Sketch| {
            let chain = Chain::of_spline(sketch, SPLINE).expect("the spline has a curve");
            let at = |i: u32| chain.at(chain.end() * f64::from(i % 4000) / 4000.0);
            let twice = (0..4000).map(|i| (at(i), at(i + 1)));
            twice.map(|(a, b)| a.x * b.y - a.y * b.x).sum::<f64>()
        };
        let mut before = pieces(&eight(18.0));
        assert_eq!(before.len(), 6);
        for far in 19..=45 {
            let sketch = eight(f64::from(far));
            areas.push(area(&sketch) > 0.0);
            let after = pieces(&sketch);
            assert_eq!(kept(&before, &after, &format!("{far} mm out")), 6);
            before = after;
        }
    }
    assert!(areas.contains(&true) && areas.contains(&false));
}

#[test]
fn a_closed_spline_across_itself_keeps_or_loses_its_names() {
    let eight = [
        (0.0, 0.0),
        (18.0, 10.0),
        (30.0, 1.0),
        (17.0, -9.0),
        (1.0, 1.5),
        (-19.0, 9.0),
        (-31.0, 0.0),
        (-17.0, -11.0),
    ];
    let mut sketch = Sketch::default();
    closed_spline(&mut sketch, SPLINE, 1, &eight);
    let before = pieces(&sketch);
    assert_eq!(before.len(), 2);
    for (what, after) in edits(&sketch, SPLINE) {
        kept(&before, &pieces(&after), &what);
    }
}

#[test]
fn a_cut_on_a_point_of_the_spline_keeps_its_name_as_the_point_wobbles() {
    let mut sketch = Sketch::default();
    closed_spline(&mut sketch, SPLINE, 1, &BLOB);
    let radius = 22.0;
    circle(&mut sketch, (0.0, 0.0), radius);
    let near = |n: u128, off: f64| {
        let (x, y) = BLOB[n as usize - 1];
        let share = (radius + off) / math::hypot(x, y);
        SketchChange::MovePoint {
            id: id(n),
            pos: Point2D::new(x * share, y * share),
        }
    };
    let names = |off: f64| {
        let mut moved = sketch.clone();
        for point in [1, 4, 6] {
            moved.apply_change(near(point, off));
        }
        let mut names: Vec<_> = pieces(&moved).iter().map(|f| f.key).collect();
        names.sort_unstable();
        names
    };
    assert_eq!(names(1e-9), names(-1e-9));
}

#[test]
fn a_copy_shares_the_names_of_its_source() {
    let mut sketch = Sketch::default();
    let away: Vec<(f64, f64)> = BLOB.iter().map(|(x, y)| (x + 50.0, *y)).collect();
    closed_spline(&mut sketch, SPLINE, 1, &away);
    closed_spline(&mut sketch, OTHER, 20, &oval(50.0, 14.0, 30.0, 7));
    let mirror = id(0x77);
    sketch.apply_change(SketchChange::SetPattern {
        id: mirror,
        pattern: SketchPattern {
            sources: vec![SPLINE, OTHER],
            kind: PatternKind::Mirror { axis: Y_AXIS },
            mixed_ids: false,
        },
    });
    let all = pieces(&sketch);
    assert_eq!(all.len(), 16);
    for source in [SPLINE, OTHER] {
        for piece in all.iter().filter(|f| f.key.entity == source) {
            let FragmentStart::Cut { by, nth } = piece.key.start else {
                panic!("a closed curve starts at a cut");
            };
            let by = copy_id(mirror, by, 1);
            let copy = all
                .iter()
                .find(|f| {
                    f.key.entity == copy_id(mirror, source, 1)
                        && f.key.start == FragmentStart::Cut { by, nth }
                })
                .expect("the copy has a piece of that name");
            let (own, copied) = (piece.curve.points(64), copy.curve.points(64));
            assert!(own
                .iter()
                .zip(&copied)
                .all(|(p, q)| p.distance(Point2D::new(-q.x, q.y)) < 1e-9));
        }
    }
}

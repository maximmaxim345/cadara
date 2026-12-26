//! Trimming a circle leaves the names of the pieces it doesn't touch as they were.
// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;

use common::add;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchEntity, SketchPoint, X_AXIS,
};
use modeling_module::operation::sketch_edit::{extend_changes, trim_changes};
use modeling_module::operation::sketch_fillet::{fillet_changes, CornerSize};
use modeling_module::operation::sketch_pattern::{
    AngleSpread, PatternKind, PatternRegion, PatternRow, SketchPattern,
};
use modeling_module::operation::sketch_spline::SplinePoint;
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::profile::{
    build_profile, CurveFragment, FragmentCurve, ProfileRegion, RegionRef,
};
use modeling_module::topo::name::FragmentStart;
use occara::shape::{Shape, SurfaceType};
use std::f64::consts::TAU;
use uuid::Uuid;

/// The circle that is trimmed, of radius 10 around the origin.
const CIRCLE: Uuid = Uuid::from_u128(50);

fn at(radius: f64, angle: f64) -> Point2D {
    Point2D::new(radius * angle.cos(), radius * angle.sin())
}

/// What crosses the circle.
#[derive(Debug, Clone, Copy)]
enum Other {
    /// A circle of this radius around a point.
    Circle(Point2D, f64),
    Line(Point2D, Point2D),
    /// Counterclockwise around a point, from one point to another.
    Arc(Point2D, Point2D, Point2D),
    /// Around a point, with the end of one axis and the other radius.
    Ellipse(Point2D, Point2D, f64),
    /// Through four points, `true` for a closed one.
    Spline([Point2D; 4], bool),
}

/// A sketch of [`CIRCLE`] and `others`, whose ids run on from `first`.
fn sketch(first: u128, others: &[Other]) -> Sketch {
    let mut sketch = Sketch::default();
    let mut points = 1000;
    let mut point = |sketch: &mut Sketch, pos| {
        points += 1;
        let id = Uuid::from_u128(points);
        sketch.points.push((id, SketchPoint { pos, fixed: false }));
        id
    };
    let center = point(&mut sketch, Point2D::new(0.0, 0.0));
    let radius = 10.0;
    (sketch.entities).push((CIRCLE, SketchEntity::Circle { center, radius }));
    for (id, other) in (first..).zip(others) {
        let entity = match *other {
            Other::Circle(center, radius) => SketchEntity::Circle {
                center: point(&mut sketch, center),
                radius,
            },
            Other::Line(start, end) => SketchEntity::Line {
                start: point(&mut sketch, start),
                end: point(&mut sketch, end),
            },
            Other::Arc(center, start, end) => SketchEntity::Arc {
                center: point(&mut sketch, center),
                start: point(&mut sketch, start),
                end: point(&mut sketch, end),
            },
            Other::Ellipse(center, major, minor) => SketchEntity::Ellipse {
                center: point(&mut sketch, center),
                major: point(&mut sketch, major),
                minor,
            },
            Other::Spline(through, closed) => SketchEntity::Spline {
                through: through
                    .map(|p| SplinePoint {
                        point: point(&mut sketch, p),
                        handle: None,
                        back: None,
                    })
                    .to_vec(),
                closed,
            },
        };
        sketch.entities.push((Uuid::from_u128(id), entity));
    }
    sketch
}

/// `sketch` with an ellipse in place of [`CIRCLE`], as wide and less high.
fn squeezed(mut sketch: Sketch) -> Sketch {
    let major = Uuid::from_u128(999);
    let pos = Point2D::new(10.0, 0.0);
    sketch
        .points
        .push((major, SketchPoint { pos, fixed: false }));
    for (id, entity) in &mut sketch.entities {
        if let (true, SketchEntity::Circle { center, .. }) = (*id == CIRCLE, &*entity) {
            *entity = SketchEntity::Ellipse {
                center: *center,
                major,
                minor: 8.0,
            };
        }
    }
    sketch
}

fn fragments(sketch: &Sketch) -> Vec<CurveFragment> {
    build_profile(Uuid::nil(), sketch).fragments
}

/// The start, middle and end of a fragment.
fn spots(fragment: &CurveFragment) -> [Point2D; 3] {
    match fragment.curve {
        FragmentCurve::Spline { .. } | FragmentCurve::Ellipse(_) => {
            let points = fragment.curve.points(32);
            let last = points.len() - 1;
            [0, last / 2, last].map(|i| points[i])
        }
        FragmentCurve::Line { from: a, to: b } => {
            let middle = Point2D::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y));
            [a, middle, b]
        }
        FragmentCurve::Arc {
            center,
            radius,
            start,
            end,
        } => [start, f64::midpoint(start, end), end].map(|angle| {
            let p = at(radius, angle);
            Point2D::new(center.x + p.x, center.y + p.y)
        }),
    }
}

fn applied(sketch: &Sketch, changes: impl IntoIterator<Item = SketchChange>) -> Sketch {
    let mut after = sketch.clone();
    for change in changes {
        after.apply_change(change);
    }
    after
}

/// The changes trimming `entity` at `at`, new ids following those in the sketch.
fn trim(sketch: &Sketch, entity: Uuid, at: Point2D) -> Vec<SketchChange> {
    let mut fresh = 5000 + 100 * sketch.points.len() as u128;
    let changes = trim_changes(sketch, entity, at, || {
        fresh += 1;
        Uuid::from_u128(fresh)
    });
    changes.expect("the entity is trimmable")
}

fn trimmed(sketch: &Sketch, at: Point2D) -> (Sketch, Vec<SketchChange>) {
    let changes = trim(sketch, CIRCLE, at);
    (applied(sketch, changes.clone()), changes)
}

/// Whether `entity` is what trims left of the circle.
fn of_circle(sketch: &Sketch, entity: Uuid) -> bool {
    entity == CIRCLE || sketch.from_circles.contains(&(entity, CIRCLE))
}

/// Fails unless every piece of `after` that starts where one of `before` did has its name, on the
/// entity a trim made of the rest of the circle as well. How many pieces that are.
fn keeps_names(before: &[CurveFragment], after: &Sketch, case: &str) -> usize {
    let mut kept = 0;
    let pieces = fragments(after);
    let on = |p: Point2D, q: Point2D| p.distance(q) < 1e-6;
    for piece in &pieces {
        let [at, ..] = spots(piece);
        let same = |old: &&CurveFragment| {
            let entity = old.key.entity;
            let there = entity == piece.key.entity
                || entity == CIRCLE && of_circle(after, piece.key.entity);
            there && on(spots(old)[0], at)
        };
        let Some(old) = before.iter().find(same) else {
            continue;
        };
        // Names by an end of an arc that lies elsewhere now or by a part of the circle that is gone.
        let cut = (pieces.iter().filter(|f| of_circle(after, f.key.entity)))
            .any(|f| on(spots(f)[0], at) || on(spots(f)[2], at));
        let gone = |start: &FragmentStart| match *start {
            FragmentStart::Own => of_circle(after, piece.key.entity),
            FragmentStart::Cut { by, .. } => by == CIRCLE && !cut,
        };
        let there: Vec<_> = old.starts.iter().filter(|start| !gone(start)).collect();
        let first = there.first().copied().unwrap_or(&old.key.start);
        assert_eq!(piece.key.start, *first, "{case}: {old:?} is {piece:?}");
        let kept_all = there.iter().all(|start| piece.starts.contains(start));
        assert!(kept_all, "{case}: {old:?} is {piece:?}");
        kept += 1;
    }
    kept
}

/// Fails unless trimming away any piece of the circle, and then any other, leaves the names of the
/// rest.
fn names_stay(before: &Sketch) {
    let pieces = fragments(before);
    for click in pieces.iter().filter(|f| f.key.entity == CIRCLE) {
        let gone = spots(click)[1];
        let once = trimmed(before, gone).0;
        let case = format!("{:?} trimmed at {gone:?}", before.entities);
        assert!(keeps_names(&pieces, &once, &case) > 0, "{case}");
        let left = fragments(&once);
        for click in left.iter().filter(|f| of_circle(&once, f.key.entity)) {
            let gone = spots(click)[1];
            let twice = applied(&once, trim(&once, click.key.entity, gone));
            keeps_names(&pieces, &twice, &format!("{case} and {gone:?}"));
        }
    }
}

#[test]
fn trimming_a_circle_or_an_ellipse_keeps_the_names_of_every_other_piece() {
    for turn in 0..3 {
        let angle = (f64::from(turn) + 0.3) / 3.0 * TAU;
        let circle = Other::Circle(at(12.0, angle), 7.0);
        let small = Other::Circle(at(10.0, angle + 2.0), 3.0);
        let [a, b] = [angle + 1.0, angle + 1.0 + TAU / 2.0].map(|angle| at(15.0, angle));
        let line = Other::Line(at(20.0, angle), at(20.0, angle + 2.2));
        let arc = Other::Arc(at(8.0, angle), at(20.0, angle + 0.7), at(20.0, angle - 0.7));
        let [forth, back] = [Other::Line(a, b), Other::Line(b, a)];
        // Crosses `forth` on the circle.
        let on = at(10.0, angle + 1.0);
        let ends = [-25.0, 25.0].map(|x| Point2D::new(on.x + x, on.y + x / 2.0));
        let through = Other::Line(ends[0], ends[1]);
        // Closed ones across the circle in two and in four places, and an open one in two.
        let ring = |along: f64, across: f64, off: f64| {
            let (u, v) = (at(1.0, angle), at(1.0, angle + TAU / 4.0));
            let place = |a: f64, b: f64| {
                let a = a + off;
                Point2D::new(a.mul_add(u.x, b * v.x), a.mul_add(u.y, b * v.y))
            };
            [
                place(along, 0.0),
                place(0.0, across),
                place(-along, 0.0),
                place(0.0, -across),
            ]
        };
        let twice = Other::Spline(ring(6.0, 5.0, 10.0), true);
        let four_times = Other::Spline(ring(14.0, 6.0, 0.5), true);
        let open = Other::Spline(ring(6.0, 5.0, 10.0), false);
        let tip = at(17.0, angle + 0.2);
        let oval = Other::Ellipse(at(11.0, angle), tip, 4.0);
        let crossed: [&[Other]; 18] = [
            &[oval],
            &[oval, forth],
            &[circle, oval],
            &[twice],
            &[four_times],
            &[open],
            &[four_times, forth],
            &[circle, twice],
            &[circle],
            &[forth],
            &[back],
            &[line],
            &[arc],
            &[circle, small],
            &[circle, forth],
            &[back, small, arc],
            &[forth, through],
            &[back, through],
        ];
        for others in crossed {
            names_stay(&sketch(10, others));
            names_stay(&sketch(90, others));
            names_stay(&squeezed(sketch(10, others)));
            names_stay(&squeezed(sketch(90, others)));
        }
    }
}

/// The body extruded from the pick of `region` in `sketch`.
fn build(sketch: &Sketch, region: &ProfileRegion) -> BuiltModel {
    let mut part = PersistentData::default();
    add(&mut part, 1, ModelingOperation::Sketch(sketch.clone()));
    let pick = RegionRef {
        key: region.key.clone(),
        probe: region.probe,
        boundary: region.key.boundary.clone(),
        pattern: None,
        must_keep_half: true,
        whole_sketch: false,
        accepted: Vec::new(),
    };
    add(
        &mut part,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 5.0 },
            owns_faces: false,
            taper: 0.0,
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::Regions(vec![pick]),
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
        }),
    );
    part.build()
}

#[test]
fn bodies_of_crossing_circles_stay_when_one_is_trimmed() {
    let crossed = sketch(90, &[Other::Circle(Point2D::new(12.0, 0.0), 7.0)]);
    assert_eq!(bodies_beside_trims(&crossed), 2);
}

#[test]
fn bodies_of_a_circle_across_an_ellipse_stay_when_that_is_trimmed() {
    let crossed = sketch(90, &[Other::Circle(Point2D::new(12.0, 0.0), 7.0)]);
    assert_eq!(bodies_beside_trims(&squeezed(crossed)), 3);
}

/// How many regions stay when either piece of [`CIRCLE`] is trimmed. Fails unless each keeps its body.
fn bodies_beside_trims(before: &Sketch) -> usize {
    let id = Uuid::from_u128;
    let profile = build_profile(id(1), before);
    let mut kept = 0;
    for click in [Point2D::new(10.0, 0.0), Point2D::new(-10.0, 0.0)] {
        let (after, _) = trimmed(before, click);
        let there = build_profile(id(1), &after);
        for region in &profile.regions {
            // A region the removed piece bounded is open now or part of another.
            if !there.regions.iter().any(|r| r.probe == region.probe) {
                continue;
            }
            kept += 1;
            let [was, now] = [build(before, region), build(&after, region)];
            assert!(
                now.errors.is_empty() && now.warnings.is_empty(),
                "{:?} {:?}",
                now.errors,
                now.warnings
            );
            let [was, now] = [was, now].map(|built| built.shape.volume());
            assert!((was - now).abs() < 1e-6, "{was} became {now} at {click:?}");
        }
    }
    kept
}

#[test]
fn walls_of_trimmed_circles_are_found_after_a_fillet_of_their_corners() {
    let id = Uuid::from_u128;
    let other = id(90);
    let circles = sketch(90, &[Other::Circle(Point2D::new(12.0, 0.0), 7.0)]);
    // Only the outline of both circles together is left.
    let (half, _) = trimmed(&circles, Point2D::new(10.0, 0.0));
    let outline = applied(&half, trim(&half, other, Point2D::new(5.0, 0.0)));
    let profile = build_profile(id(1), &outline);
    let [region] = profile.regions.as_slice() else {
        panic!("{:?}", profile.regions);
    };
    let picked = build(&outline, region);
    let wall = |built: &BuiltModel, radius: f64| {
        let mut faces = built.shape.faces();
        let wall = faces.find(|f| matches!(f.surface_type(), Some(SurfaceType::Cylinder { radius: r, .. }) if (r - radius).abs() < 1e-6));
        Shape::from_face(&wall.expect("each circle makes a wall"))
    };
    let Some(SketchEntity::Arc { start, end, .. }) = outline.entity(CIRCLE) else {
        panic!("the circle is an arc");
    };
    let corners: Vec<_> = [start, end]
        .map(|corner| outline.corner_at(corner).expect("two arcs meet there"))
        .into();
    let changes = fillet_changes(&outline, id(80), &corners, CornerSize::Radius(1.0));
    let round = applied(&outline, changes.expect("the fillets fit"));
    let rounded = build(&round, region);
    assert!(rounded.errors.is_empty(), "{:?}", rounded.errors);
    for radius in [10.0, 7.0] {
        let pick = (picked.names).reference(&wall(&picked, radius), &picked.shape);
        let found = pick
            .as_ref()
            .and_then(|pick| rounded.names.resolve_single(pick));
        let found = found.unwrap_or_else(|| panic!("{pick:?} is lost"));
        assert!(
            found.is_same(&wall(&rounded, radius)),
            "the wall of radius {radius}"
        );
    }
}

/// `sketch` with a pattern `id` of `sources`.
fn with_pattern(sketch: &Sketch, id: u128, sources: Vec<Uuid>, kind: PatternKind) -> Sketch {
    let (id, pattern) = (Uuid::from_u128(id), SketchPattern::new(sources, kind));
    applied(sketch, [SketchChange::SetPattern { id, pattern }])
}

/// Three instances along the X axis, `spacing` apart.
const fn row(spacing: f64) -> PatternKind {
    PatternKind::Linear {
        first: PatternRow {
            direction: X_AXIS,
            count: 3,
            spacing,
        },
        second: None,
    }
}

fn entities(sketch: &Sketch) -> Vec<Uuid> {
    sketch.entities.iter().map(|(id, _)| *id).collect()
}

#[test]
fn trimming_the_source_of_a_pattern_keeps_the_names_of_its_copies() {
    let line = Other::Line(at(15.0, 0.4), at(15.0, 0.4 + TAU / 2.0));
    for first in [10, 90] {
        let mut source = sketch(first, &[Other::Circle(at(12.0, 1.0), 7.0), line]);
        let all = entities(&source);
        // The axis of the mirror, whose start is the center of the circular pattern.
        let [center, end, axis] = [900, 901, 902].map(Uuid::from_u128);
        for (id, y) in [(center, 0.0), (end, 10.0)] {
            let pos = Point2D::new(40.0, y);
            let point = SketchPoint { pos, fixed: false };
            source.apply_change(SketchChange::AddPoint { id, point });
        }
        let entity = SketchEntity::Line { start: center, end };
        source.apply_change(SketchChange::AddEntity { id: axis, entity });
        let circular = PatternKind::Circular {
            center,
            count: 3,
            angle: TAU,
            spread: AngleSpread::Total,
        };
        for kind in [row(60.0), PatternKind::Mirror { axis }, circular] {
            let copied = with_pattern(&source, 70, all.clone(), kind);
            names_stay(&copied);
            let copies = entities(&copied).split_off(all.len() + 1);
            names_stay(&with_pattern(&copied, 71, copies, row(200.0)));
        }
        // The copies of an offset end beside the curves that cut the circle.
        for distance in [-2.0, 2.0] {
            let right = Vec::new();
            let offset = PatternKind::Offset { distance, right };
            names_stay(&with_pattern(&source, 70, vec![CIRCLE], offset));
        }
    }
}

#[test]
fn copies_of_one_arc_of_a_circle_have_the_regions_of_their_source() {
    let p = Point2D::new;
    let id = Uuid::from_u128;
    for flip in [false, true] {
        let line = |a, b| {
            if flip {
                Other::Line(b, a)
            } else {
                Other::Line(a, b)
            }
        };
        let crossed = [
            line(p(-15.0, 0.0), p(15.0, 0.0)),
            line(p(-15.0, 0.0), p(-15.0, 6.0)),
            line(p(-15.0, 6.0), p(0.0, 6.0)),
            line(p(-1.0, -13.0), p(13.0, 1.0)),
        ];
        let clicks = [at(10.0, -TAU / 8.0), p(0.0, 10.0)];
        let stages = trims(&sketch(90, &crossed), &clicks);
        let twice = &stages[2];
        // The new arc with another radius, between the same lines as before.
        let apart = moved(
            twice,
            added_arc(twice),
            [p(-45_f64.sqrt(), 6.0), slanted_at(9.0)],
        );
        let regions = [twice, &apart].map(|sketch| build_profile(id(1), sketch).regions);
        assert_eq!(regions.each_ref().map(Vec::len), [3, 3], "{regions:?}");
        let cases = [twice, &apart].into_iter().zip(regions);
        for (twice, region) in cases.flat_map(|(s, r)| r.into_iter().map(move |r| (s, r))) {
            let boundary = &region.key.boundary;
            let mut sources: Vec<Uuid> = boundary.iter().map(|key| key.entity).collect();
            sources.sort_unstable();
            sources.dedup();
            let copied = with_pattern(twice, 70, sources, row(60.0));
            let there = build_profile(id(1), &copied);
            for must_keep_half in [false, true] {
                let pick = RegionRef {
                    key: region.key.clone(),
                    probe: region.probe,
                    boundary: boundary.clone(),
                    pattern: Some(PatternRegion {
                        pattern: id(70),
                        follows: true,
                    }),
                    must_keep_half,
                    whole_sketch: false,
                    accepted: Vec::new(),
                };
                let family = there.picked_by(&copied, &pick);
                let family = family.expect("the source is an instance");
                assert_eq!(family.len(), 3, "{region:?} in {:?}", there.regions);
            }
        }
    }
}

#[test]
fn a_missing_copy_of_a_trimmed_circle_changes_no_other_name() {
    let once = trimmed(&cut_disc(90), at(10.0, TAU / 4.0)).0;
    let copied = with_pattern(&once, 70, vec![CIRCLE], row(60.0));
    let mut damaged = copied.clone();
    let (gone, _) = damaged.entities.pop().expect("the last copy");
    let mut left = fragments(&copied);
    left.retain(|f| f.key.entity != gone);
    assert_eq!(fragments(&damaged), left);
}

#[test]
fn extending_a_trimmed_circle_keeps_the_names_of_the_pieces_it_reaches() {
    let id = Uuid::from_u128;
    let chord = Other::Line(Point2D::new(-15.0, -4.0), Point2D::new(15.0, -4.0));
    for first in [10, 90] {
        for (start, end) in [(7000, 7001), (7001, 7000)] {
            let mut open = trimmed(&sketch(first, &[chord]), Point2D::new(0.0, -10.0)).0;
            let Some(SketchEntity::Arc {
                start: a, end: b, ..
            }) = open.entity(CIRCLE)
            else {
                panic!("the circle is an arc");
            };
            // A line drawn through the gap and out on the other side.
            for (n, x, y) in [(7000, -3.0, -15.0), (7001, 3.0, 15.0)] {
                let pos = Point2D::new(x, y);
                let point = SketchPoint { pos, fixed: false };
                open.apply_change(SketchChange::AddPoint { id: id(n), point });
            }
            let (start, end) = (id(start), id(end));
            let entity = SketchEntity::Line { start, end };
            let id = id(first + 5);
            open.apply_change(SketchChange::AddEntity { id, entity });
            for tip in [a, b] {
                let changes =
                    extend_changes(&open, CIRCLE, tip, Uuid::new_v4).expect("the line is ahead");
                let longer = applied(&open, changes);
                assert_eq!(fragments(&longer).len(), fragments(&open).len() + 2);
                let kept = keeps_names(&fragments(&open), &longer, "extended");
                assert!(kept >= fragments(&open).len() - 1, "{kept} pieces");
            }
        }
    }
}

#[test]
fn a_later_trim_keeps_the_names_when_the_first_is_undone() {
    // Lines from the center to the circle, whose ends the trims use for the arc.
    let spokes =
        [0.3, 1.9, 3.5, 5.1].map(|angle| Other::Line(Point2D::new(1.0, 0.0), at(10.0, angle)));
    let crossing = Other::Line(at(15.0, 1.2), at(15.0, 4.0));
    let mut others = spokes.to_vec();
    others.push(crossing);
    let before = sketch(90, &others);
    let once = trimmed(&before, at(10.0, 5.9)).0;
    let later = trim(&once, CIRCLE, at(10.0, 4.8));
    let alone = applied(&before, later);
    assert!(matches!(
        alone.entity(CIRCLE),
        Some(SketchEntity::Arc { .. })
    ));
    let kept = keeps_names(&fragments(&before), &alone, "undone");
    assert!(kept > 5, "{kept} pieces");
}

/// The sketch after a trim as builds before [`Sketch::from_circles`] saved it.
fn trimmed_before(sketch: &Sketch, at: Point2D) -> Sketch {
    let recorded = |change: &SketchChange| matches!(change, SketchChange::SetFromCircle { .. });
    let changes = trimmed(sketch, at).1;
    applied(
        sketch,
        changes.into_iter().filter(|change| !recorded(change)),
    )
}

#[test]
fn a_circle_trimmed_before_keeps_the_names_it_got() {
    let id = Uuid::from_u128(90);
    let circle = Other::Circle(Point2D::new(12.0, 0.0), 7.0);
    let line = Other::Line(Point2D::new(-15.0, 5.0), Point2D::new(15.0, 5.0));
    let cut = |nth| FragmentStart::Cut { by: CIRCLE, nth };
    // Where the middles of the pieces of the other curve lie, in the order of their names.
    for (other, click, middles) in [
        (circle, [10.0, 0.0], [[5, 0], [19, 0]]),
        (circle, [-10.0, 0.0], [[19, 0], [5, 0]]),
        (line, [0.0, 10.0], [[0, 5], [12, 5]]),
        (line, [0.0, -10.0], [[12, 5], [0, 5]]),
    ] {
        let after = trimmed_before(&sketch(90, &[other]), Point2D::new(click[0], click[1]));
        let left = fragments(&after);
        let of = |entity| left.iter().filter(move |f| f.key.entity == entity);
        let own: Vec<FragmentStart> = of(CIRCLE).map(|f| f.key.start).collect();
        assert_eq!(own, [FragmentStart::Own], "{other:?} trimmed at {click:?}");
        let cuts = of(id).filter(|f| f.key.start != FragmentStart::Own);
        for (nth, (piece, [x, y])) in (0..).zip(cuts.zip(middles)) {
            let middle = spots(piece)[1];
            assert_eq!(piece.key.start, cut(nth), "{other:?} trimmed at {click:?}");
            assert!(
                middle.distance(Point2D::new(f64::from(x), f64::from(y))) < 1.0,
                "{other:?} trimmed at {click:?}: {nth} lies at {middle:?}"
            );
        }
        assert_eq!(
            of(id).filter(|f| f.key.start != FragmentStart::Own).count(),
            2
        );
    }
}

/// The sketch before and after trimming what is left of the circle at each of `clicks` in turn.
fn trims(sketch: &Sketch, clicks: &[Point2D]) -> Vec<Sketch> {
    let mut stages = vec![sketch.clone()];
    for click in clicks {
        let before = &stages[stages.len() - 1];
        let pieces = fragments(before);
        let away = |f: &CurveFragment| spots(f)[1].distance(*click);
        let clicked = (pieces.iter().filter(|f| of_circle(before, f.key.entity)))
            .min_by(|a, b| away(a).total_cmp(&away(b)))
            .expect("some of the circle is left");
        stages.push(applied(before, trim(before, clicked.key.entity, *click)));
    }
    stages
}

/// The circle, a line through its center and a slanted one that crosses both.
fn cut_disc(first: u128) -> Sketch {
    let level = Other::Line(Point2D::new(-15.0, 0.0), Point2D::new(15.0, 0.0));
    let slanted = Other::Line(Point2D::new(-1.0, -13.0), Point2D::new(13.0, 1.0));
    sketch(first, &[level, slanted])
}

#[test]
fn bodies_stay_when_a_trimmed_circle_is_trimmed_again_in_its_middle() {
    let middle = Point2D::new(0.0, -5.0);
    for first in [10, 90] {
        let stages = trims(
            &cut_disc(first),
            &[at(10.0, -TAU / 8.0), at(10.0, TAU / 4.0)],
        );
        for (picked, stage) in stages.iter().enumerate() {
            let saved = serde_json::to_string(stage).expect("a sketch is saved");
            assert_eq!(*stage, serde_json::from_str(&saved).expect("it opens"));
            let profile = build_profile(Uuid::from_u128(1), stage);
            let region = profile.region_containing(middle).expect("the half disc");
            let was = build(stage, region).shape.volume();
            for (trimmed, later) in stages.iter().enumerate().skip(picked) {
                let now = build(later, region);
                assert!(now.errors.is_empty(), "{:?}", now.errors);
                let volume = now.shape.volume();
                assert!(
                    (was - volume).abs() < 1e-6,
                    "picked after {picked} trims, {was} became {volume} after {trimmed}"
                );
            }
        }
    }
}

/// Where the slanted line of [`cut_disc`] enters a circle of this radius, from 8.5 on, around the
/// origin.
fn slanted_at(radius: f64) -> Point2D {
    let x = 6.0 - (radius * radius / 2.0 - 36.0).sqrt();
    assert!(x.is_finite(), "the line misses a radius of {radius}");
    Point2D::new(x, x - 12.0)
}

/// The arc the last trim in the middle of another one added.
fn added_arc(sketch: &Sketch) -> Uuid {
    let (id, _) = sketch.from_circles.last().expect("an arc of the circle");
    *id
}

/// `sketch` with the start and end of `arc` at `ends`.
fn moved(sketch: &Sketch, arc: Uuid, ends: [Point2D; 2]) -> Sketch {
    let Some(SketchEntity::Arc { start, end, .. }) = sketch.entity(arc) else {
        panic!("{arc} is an arc");
    };
    let moves = [start, end].into_iter().zip(ends);
    applied(
        sketch,
        moves.map(|(id, pos)| SketchChange::MovePoint { id, pos }),
    )
}

/// The names of the pieces that start on `arc`, without those of the arc itself.
fn names_on(sketch: &Sketch, arc: Uuid) -> Vec<(Uuid, Vec<FragmentStart>)> {
    let pieces = fragments(sketch);
    let ends = |f: &CurveFragment| {
        let [start, _, end] = spots(f);
        [start, end]
    };
    let arcs = pieces.iter().filter(|f| f.key.entity == arc);
    let on: Vec<Point2D> = arcs.flat_map(ends).collect();
    let starts = |f: &&CurveFragment| on.iter().any(|p| p.distance(spots(f)[0]) < 1e-6);
    (pieces.iter().filter(|f| f.key.entity != arc))
        .filter(starts)
        .map(|f| (f.key.entity, f.starts.clone()))
        .collect()
}

/// Whether a cut by `by` names one of `names`.
fn cut_by(names: &[(Uuid, Vec<FragmentStart>)], by: Uuid) -> bool {
    (names.iter().flat_map(|(_, starts)| starts))
        .any(|start| matches!(start, FragmentStart::Cut { by: cutter, .. } if *cutter == by))
}

/// Fails unless the body of `region` in `before` is the same in `after`, without a warning.
fn body_stays(before: &Sketch, after: &Sketch, region: &ProfileRegion, case: &str) {
    let [was, now] = [before, after].map(|sketch| build(sketch, region));
    assert!(now.errors.is_empty(), "{case}: {:?}", now.errors);
    assert!(now.warnings.is_empty(), "{case}: {:?}", now.warnings);
    let [was, now] = [was, now].map(|built| built.shape.volume());
    assert!((was - now).abs() < 1e-6, "{case}: {was} became {now}");
}

#[test]
fn arcs_that_leave_their_circle_name_their_own_cuts() {
    let level = Point2D::new(-9.0, 0.0);
    let sliver = Point2D::new(10.8, -0.5);
    for first in [10, 90] {
        let clicks = [at(10.0, -TAU / 8.0), at(10.0, TAU / 4.0)];
        let together = trims(&cut_disc(first), &clicks).remove(2);
        let arc = added_arc(&together);
        let profile = build_profile(Uuid::from_u128(1), &together);
        let region = profile.region_containing(sliver).expect("the sliver");
        let apart = moved(&together, arc, [level, slanted_at(9.0)]);
        let of_kept = names_on(&together, CIRCLE);
        assert_eq!(names_on(&apart, CIRCLE), of_kept);
        assert!(!cut_by(&names_on(&apart, arc), CIRCLE));
        body_stays(&together, &apart, region, "apart");
        // The half disc has a wall on both arcs, so it changes, but it stays the half disc.
        let middle = Point2D::new(0.0, -5.0);
        let there = build_profile(Uuid::from_u128(1), &apart);
        let [was, now] = [&profile, &there].map(|profile| profile.region_containing(middle));
        let [was, now] = [was, now].map(|region| build(&apart, region.expect("the half disc")));
        let [was, now] = [was, now].map(|built| built.shape.volume());
        assert!((was - now).abs() < 1e-6, "{was} is not {now}");
        // Back on one circle they share the name again.
        let ends = [Point2D::new(-10.0, 0.0), slanted_at(10.0)];
        let back = moved(&apart, arc, ends);
        assert_eq!(names_on(&back, CIRCLE), of_kept);
        assert_eq!(names_on(&back, arc), names_on(&together, arc));
        body_stays(&together, &back, region, "back");
        // An arc that has left the circle doesn't take its name when the other one goes.
        let alone = applied(&apart, [SketchChange::DeleteEntity { id: CIRCLE }]);
        assert!(!cut_by(&names_on(&alone, arc), CIRCLE));
        assert!(cut_by(&names_on(&alone, arc), arc));
        // One that is still on it keeps the name.
        let alone = applied(&together, [SketchChange::DeleteEntity { id: CIRCLE }]);
        assert_eq!(names_on(&alone, arc), names_on(&together, arc));
    }
}

/// [`cut_disc`] with two upright lines that cut the lower left of the circle, trimmed to an arc on
/// the right and one on the lower left.
fn two_arcs(first: u128) -> Sketch {
    let p = Point2D::new;
    let upright = |x| Other::Line(p(x, -15.0), p(x, 5.0));
    let level = Other::Line(p(-15.0, 0.0), p(15.0, 0.0));
    let slanted = Other::Line(p(-1.0, -13.0), p(13.0, 1.0));
    let crossed = sketch(first, &[level, slanted, upright(-5.0), upright(-2.0)]);
    trims(&crossed, &[at(10.0, -TAU / 8.0), at(10.0, TAU / 4.0)]).remove(2)
}

#[test]
fn arcs_left_beside_a_deleted_one_name_their_own_cuts_when_they_come_apart() {
    let p = Point2D::new;
    for first in [10, 90] {
        let two = two_arcs(first);
        let middle = added_arc(&two);
        let three = applied(&two, trim(&two, middle, at(10.0, -1.92)));
        let last = added_arc(&three);
        assert_ne!(last, middle);
        let left = applied(&three, [SketchChange::DeleteEntity { id: middle }]);
        let names = [CIRCLE, last].map(|arc| names_on(&left, arc));
        assert_eq!(names, [CIRCLE, last].map(|arc| names_on(&three, arc)));

        let profile = build_profile(Uuid::from_u128(1), &left);
        let sliver = profile.region_containing(p(10.8, -0.5));
        let sliver = sliver.expect("the sliver");
        let apart = moved(&left, last, [p(-2.0, -77_f64.sqrt()), slanted_at(9.0)]);
        assert_eq!(names_on(&apart, CIRCLE), names[0]);
        assert!(!cut_by(&names_on(&apart, last), CIRCLE));
        assert!(cut_by(&names_on(&apart, last), last));
        body_stays(&left, &apart, sliver, "apart");

        let back = moved(&apart, last, [p(-2.0, -96_f64.sqrt()), slanted_at(10.0)]);
        assert_eq!([CIRCLE, last].map(|arc| names_on(&back, arc)), names);
        body_stays(&left, &back, sliver, "back");
    }
}

#[test]
fn arcs_that_left_their_circle_keep_their_names_when_others_are_deleted() {
    let two = two_arcs(90);
    let middle = added_arc(&two);
    let three = applied(&two, trim(&two, middle, at(10.0, -1.92)));
    let last = added_arc(&three);
    // Both arcs that left lie on one circle again, or each on its own.
    for radius in [9.0, 8.7] {
        let y = |radius: f64, x: f64| -(radius * radius - x * x).sqrt();
        let ends = [Point2D::new(-9.0, 0.0), Point2D::new(-5.0, y(9.0, 5.0))];
        let apart = moved(&three, middle, ends);
        let ends = [Point2D::new(-2.0, y(radius, 2.0)), slanted_at(radius)];
        let apart = moved(&apart, last, ends);
        assert_eq!(cut_by(&names_on(&apart, last), middle), radius > 8.8);
        for deleted in [
            &[CIRCLE][..],
            &[middle],
            &[CIRCLE, middle],
            &[middle, CIRCLE],
        ] {
            let gone = deleted.iter().map(|&id| SketchChange::DeleteEntity { id });
            let left = applied(&apart, gone);
            for arc in [CIRCLE, middle, last] {
                if !deleted.contains(&arc) {
                    let [was, now] = [&apart, &left].map(|sketch| names_on(sketch, arc));
                    assert_eq!(now, was, "{arc} without {deleted:?}, radius {radius}");
                }
            }
        }
    }
}

#[test]
fn an_arc_that_left_its_circle_keeps_its_name_through_a_trim_in_its_middle() {
    let two = two_arcs(90);
    let arc = added_arc(&two);
    let apart = moved(&two, arc, [Point2D::new(-9.0, 0.0), slanted_at(9.0)]);
    let before = names_on(&apart, arc);
    // The arc this adds has the smaller id.
    let mut fresh = 40;
    let changes = trim_changes(&apart, arc, at(9.0, -1.96), || {
        fresh -= 1;
        Uuid::from_u128(fresh)
    });
    let after = applied(&apart, changes.expect("the arc is trimmable"));
    let added = added_arc(&after);
    assert!(added < arc);
    let beside = [arc, added].map(|arc| names_on(&after, arc)).concat();
    assert_eq!(beside.len(), 4, "{beside:?}");
    for (entity, starts) in &beside {
        let kept = (before.iter())
            .any(|(old, there)| old == entity && starts.iter().all(|start| there.contains(start)));
        assert!(kept, "{entity} {starts:?} in {before:?}");
    }
    assert_eq!(names_on(&after, CIRCLE), names_on(&apart, CIRCLE));
}

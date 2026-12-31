//! The lines of shapes whose drawing is known.

#![cfg(not(target_arch = "wasm32"))]

mod common;

use occara::shape::Shape;
use std::f64::consts::TAU;
use view_lines::{
    joined, view_lines, Curve2, Direction, Frame, Item, LineKind, Options, Placed, Solid, ViewLine,
    Work,
};

fn seen(shape: &Shape, from: Direction) -> Vec<ViewLine> {
    view_lines(&Solid::read_all(shape).unwrap(), from.frame())
}

/// The lines of `solids` worked out in slices, with `options`.
fn sliced(solids: &[Solid], from: Direction, options: Options) -> Vec<ViewLine> {
    let mut work = Work::new(solids.iter().map(Placed::from), from.frame(), options);
    loop {
        if let Some(lines) = work.advance(|| true) {
            return lines;
        }
    }
}

fn visible(lines: &[ViewLine]) -> Vec<&Curve2> {
    lines
        .iter()
        .filter(|l| !l.hidden)
        .map(|l| &l.curve)
        .collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn length(lines: &[ViewLine], hidden: bool) -> f64 {
    let of = lines.iter().filter(|l| l.hidden == hidden);
    of.map(|l| l.curve.length(0.001)).sum()
}

#[test]
fn a_plate_from_above_is_four_lines_and_four_circles() {
    let lines = seen(&common::plate(), Direction::Top);
    assert!(
        lines.iter().all(|l| !l.hidden),
        "all lies below what is drawn"
    );
    let mut circles = 0;
    let mut ends = Vec::new();
    for line in &lines {
        match line.curve {
            Curve2::Arc { radius, sweep, .. } => {
                assert!(near(radius, 3.0) && near(sweep, TAU));
                circles += 1;
            }
            Curve2::Line(line) => ends.extend(line),
            ref other => panic!("{other:?}"),
        }
    }
    assert_eq!((lines.len(), circles), (8, 4));
    // Every corner ends two lines, so the outline is closed.
    for end in &ends {
        let same = ends
            .iter()
            .filter(|e| near(e[0], end[0]) && near(e[1], end[1]));
        assert_eq!(same.count(), 2);
    }
}

#[test]
fn a_rod_is_a_rectangle_from_the_side_and_two_ellipses_and_two_lines_from_an_angle() {
    let rod = common::rod([0.0; 3], 10.0, 30.0);
    let side = seen(&rod, Direction::Front);
    assert_eq!(visible(&side).len(), 4);
    assert!(near(length(&side, false), 100.0));

    let angle = seen(&rod, Direction::Iso);
    let full = |hidden: bool| {
        angle
            .iter()
            .filter(move |l| l.hidden == hidden)
            .map(|l| match l.curve {
                Curve2::Ellipse { sweep, .. } => sweep,
                Curve2::Line(_) => 0.0,
                ref other => panic!("{other:?}"),
            })
    };
    let seen: Vec<f64> = full(false).collect();
    assert_eq!(seen.iter().filter(|s| **s == 0.0).count(), 2);
    assert!(seen.iter().any(|s| near(*s, TAU)), "the near rim is whole");
    let far: Vec<f64> = full(true).collect();
    // The rim can change sides up to one side of the triangles away from the outline.
    let back: f64 = far.iter().sum();
    assert!(
        (back - TAU / 2.0).abs() < 0.05,
        "the back of the far rim is hidden"
    );
}

#[test]
fn boxes_that_touch_keep_the_edge_they_share() {
    let lines = seen(&common::touching(), Direction::Front);
    let shared = lines.iter().any(|l| {
        !l.hidden
            && matches!(l.curve, Curve2::Line([a, b])
                if near(a[0], 20.0) && near(b[0], 20.0) && a[1].min(b[1]) < 1e-6)
    });
    assert!(shared);
}

#[test]
fn a_pin_hides_the_rim_of_its_hole_behind_it() {
    let lines = seen(&common::pinned(), Direction::Iso);
    // The rim on top of the plate lies at the height 10, half of it behind the pin.
    let rim = |hidden: bool| {
        lines
            .iter()
            .filter(|l| l.hidden == hidden)
            .filter_map(|l| match l.curve {
                Curve2::Ellipse { center, sweep, .. } if (center[1] - 6.123_724).abs() < 1e-3 => {
                    Some(sweep)
                }
                _ => None,
            })
            .sum::<f64>()
    };
    assert!((rim(false) - TAU / 2.0).abs() < 0.2, "{}", rim(false));
}

#[test]
fn a_ball_is_one_circle() {
    for view in [Direction::Front, Direction::Top, Direction::Iso] {
        let lines = seen(&common::ball(20.0), view);
        let [line] = lines.as_slice() else {
            panic!("{view:?}: {lines:?}");
        };
        assert_eq!(line.kind, LineKind::Outline);
        assert!(matches!(line.curve, Curve2::Arc { radius, sweep, .. }
            if near(radius, 20.0) && near(sweep, TAU)));
    }
}

#[test]
fn a_ring_from_the_side_shows_both_ends_whole() {
    let lines = seen(&common::ring(20.0, 6.0), Direction::Front);
    let expected = 2.0 * (40.0 + TAU / 2.0 * 6.0);
    assert!((length(&lines, false) - expected).abs() < 1.5);
}

#[test]
fn the_crests_of_rings_from_their_side_are_drawn_once_and_whole() {
    // Whether a crest turns back between two evenly placed corners is up to the triangles.
    for (major, minor) in [
        (6.0, 1.0),
        (8.0, 2.0),
        (12.0, 3.0),
        (20.0, 5.0),
        (30.0, 6.0),
    ] {
        // Farther out the round ends leave the crest.
        let end = major - 1.0;
        for from in SIDES {
            let lines = seen(&common::ring(major, minor), from);
            for crest in [minor, -minor] {
                let mut along: Vec<[f64; 2]> = Vec::new();
                for line in &lines {
                    for pair in line.curve.points(0.001).windows(2) {
                        if pair.iter().all(|p| (p[1] - crest).abs() < 0.05) {
                            let [a, b] = [pair[0][0], pair[1][0]].map(|x| x.clamp(-end, end));
                            along.push([a.min(b), a.max(b)]);
                        }
                    }
                }
                let drawn: f64 = along.iter().map(|[a, b]| b - a).sum();
                assert!(
                    (drawn - 2.0 * end).abs() < 0.05,
                    "{major} {minor} {from:?}: {drawn}"
                );
                along.sort_by(|a, b| a[0].total_cmp(&b[0]));
                along.retain(|[a, b]| a < b);
                let whole = along.windows(2).all(|p| (p[1][0] - p[0][1]).abs() < 0.05);
                assert!(whole, "{major} {minor} {from:?}: {along:?}");
            }
        }
    }
}

#[test]
fn a_wall_of_a_hundredth_hides_what_is_behind_it() {
    let lines = seen(&common::tray(0.01), Direction::Front);
    assert!(near(length(&lines, false), 120.0));
}

#[test]
fn a_long_rod_hides_the_bore_in_it() {
    let lines = seen(&common::bored(), Direction::Front);
    assert_eq!(visible(&lines).len(), 4);
    assert!(near(length(&lines, true), 400.0));
}

#[test]
fn a_cut_through_the_seam_of_a_rod_keeps_its_edge() {
    let cut = common::block([0.0, 0.0, -1.0], [20.0, 20.0, 40.0]);
    let quartered = common::rod([0.0; 3], 10.0, 30.0).subtract(&cut).unwrap();
    // The kernel calls the edge at x = 10, y = 0 the seam of the round face, which ends there.
    let lines = seen(&quartered, Direction::Right);
    let edge = lines.iter().any(|l| {
        !l.hidden && matches!(l.curve, Curve2::Line([a, b]) if near(a[0], 0.0) && near(b[0], 0.0))
    });
    assert!(edge);
}

#[test]
fn a_rounded_block_has_whole_smooth_edges_and_a_closed_outline() {
    let lines = seen(&common::rounded_block(5.0), Direction::Front);
    let smooth: Vec<f64> = lines
        .iter()
        .filter(|l| !l.hidden && l.kind == LineKind::Smooth)
        .map(|l| l.curve.length(0.001))
        .collect();
    // Four around the flat face and two at each corner, all in one piece.
    assert_eq!(smooth.len(), 12);
    assert!(smooth.iter().all(|l| *l > 4.999), "{smooth:?}");
    // Lines and arcs that meet leave no gap.
    let outline = length(&lines, false) - smooth.iter().sum::<f64>();
    assert!((outline - (80.0 + 5.0 * TAU)).abs() < 0.01, "{outline}");
}

#[test]
fn a_flat_top_seen_edge_on_closes_the_outline_over_a_rim_that_almost_runs_into_it() {
    for kink in [0.0, 1e-3, 5e-3, -5e-3] {
        let lines = seen(&common::rounded_disc(kink), Direction::Front);
        let top = lines.iter().any(|l| {
            !l.hidden
                && l.kind != LineKind::Smooth
                && matches!(l.curve, Curve2::Line([a, b]) if (a[1] - 4.0).abs() < 0.01 && (b[0] - a[0]).abs() > 15.9)
        });
        assert!(top, "{kink}: {lines:?}");
    }
}

#[test]
fn stopping_between_slices_changes_nothing() {
    let bottle = Solid::read_all(&common::bottle()).unwrap();
    assert_eq!(
        sliced(&bottle, Direction::Iso, Options::default()),
        view_lines(&bottle, Direction::Iso.frame())
    );
}

#[test]
fn the_lines_come_once() {
    let solids = Solid::read_all(&common::plate()).unwrap();
    let frame = Direction::Top.frame();
    let mut work = Work::new(solids.iter().map(Placed::from), frame, Options::default());
    assert!(work.advance(|| false).is_some());
    assert!(work.advance(|| false).is_none());
}

const SIDES: [Direction; 4] = [
    Direction::Front,
    Direction::Back,
    Direction::Left,
    Direction::Right,
];

/// The ends of the straight outlines, the lower one first.
fn outlines(lines: &[ViewLine]) -> Vec<[[f64; 2]; 2]> {
    lines
        .iter()
        .filter(|l| l.kind == LineKind::Outline)
        .map(|l| match l.curve {
            Curve2::Line([a, b]) if a[1] > b[1] => [b, a],
            Curve2::Line(ends) => ends,
            ref other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn both_outlines_of_a_cone_end_at_its_tip() {
    for from in SIDES {
        let mut found = outlines(&seen(&common::pointed_cone(), from));
        found.sort_by(|a, b| a[0][0].total_cmp(&b[0][0]));
        assert_eq!(found.len(), 2, "{from:?}: {found:?}");
        for (line, x) in found.iter().zip([-10.0, 10.0]) {
            let [foot, tip] = *line;
            assert!(near(foot[0], x) && near(foot[1], 0.0), "{from:?}: {foot:?}");
            assert!(near(tip[0], 0.0) && near(tip[1], 15.0), "{from:?}: {tip:?}");
        }
    }
}

#[test]
fn both_outlines_of_a_drill_tip_end_at_its_tip() {
    let deepest = 10.0 - common::drill_tip();
    for from in SIDES {
        let lines = seen(&common::drilled(), from);
        assert!(lines
            .iter()
            .all(|l| l.hidden || l.kind != LineKind::Outline));
        let tip = outlines(&lines)
            .into_iter()
            .filter(|[low, _]| near(low[0], 0.0) && near(low[1], deepest));
        let mut tops: Vec<f64> = tip
            .map(|[_, top]| {
                assert!(near(top[1], 10.0), "{from:?}: {top:?}");
                top[0]
            })
            .collect();
        tops.sort_by(f64::total_cmp);
        assert!(
            tops.len() == 2 && near(tops[0], -5.0) && near(tops[1], 5.0),
            "{from:?}: {tops:?}"
        );
    }
}

/// Whether a line of `kind` stands upright at `x` over all of `height`.
fn upright(lines: &[ViewLine], x: f64, height: f64, is: impl Fn(&ViewLine) -> bool) -> bool {
    lines.iter().filter(|l| is(l)).any(|l| {
        matches!(l.curve, Curve2::Line([a, b])
            if near(a[0], x) && near(b[0], x) && near((a[1] - b[1]).abs(), height))
    })
}

#[test]
fn a_smooth_edge_covers_the_hidden_edge_below_it_only_when_shown() {
    let block = Solid::read_all(&common::fillet_over_chamfer()).unwrap();
    let hidden = |l: &ViewLine| l.hidden && l.kind == LineKind::Edge;
    let smooth = |l: &ViewLine| l.kind == LineKind::Smooth;

    let all = sliced(&block, Direction::Top, Options::default());
    assert!(upright(&all, 5.0, 30.0, smooth) && !upright(&all, 5.0, 30.0, hidden));

    let without = Options {
        smooth: false,
        ..Options::default()
    };
    let sharp = sliced(&block, Direction::Top, without);
    assert!(!sharp.iter().any(smooth));
    assert!(upright(&sharp, 5.0, 30.0, hidden));
}

#[test]
fn hidden_lines_that_are_off_leave_the_visible_ones_as_they_are() {
    let without = Options {
        hidden: false,
        ..Options::default()
    };
    let bottle = Solid::read_all(&common::bottle()).unwrap();
    let mut all = view_lines(&bottle, Direction::Iso.frame());
    all.retain(|l| !l.hidden);
    assert_eq!(sliced(&bottle, Direction::Iso, without), all);
}

#[test]
fn the_sharp_corner_of_a_face_that_closes_on_itself_is_an_edge() {
    let drop = common::teardrop();
    assert_eq!(drop.faces().count(), 3, "one side face, a top and a foot");
    for from in [Direction::Left, Direction::Right] {
        // The corner points to -X, so it is hidden from the right.
        let corner =
            |l: &ViewLine| l.kind == LineKind::Edge && l.hidden == (from == Direction::Right);
        let lines = seen(&drop, from);
        assert!(upright(&lines, 0.0, 10.0, corner), "{from:?}: {lines:?}");
    }
    let rod = seen(&common::rod([0.0; 3], 10.0, 30.0), Direction::Iso);
    assert!(rod.iter().all(|l| l.kind != LineKind::Smooth), "{rod:?}");
}

#[test]
fn the_border_of_a_face_without_a_body_is_four_edges() {
    let lines = seen(&common::sheet(), Direction::Top);
    assert_eq!(lines.len(), 4);
    assert!(lines
        .iter()
        .all(|l| l.kind == LineKind::Edge && !l.hidden && near(l.curve.length(0.001), 10.0)));
}

#[test]
fn a_rim_of_two_edges_names_both() {
    let lines = seen(&common::halved_rod(), Direction::Top);
    let mut edges: Vec<Item> = lines.iter().map(|l| l.from.item).collect();
    edges.dedup();
    assert_eq!(edges.len(), 2, "{lines:?}");
    assert!(lines.iter().all(
        |l| matches!(l.curve, Curve2::Arc { radius, sweep, .. } if near(radius, 10.0) && near(sweep, TAU / 2.0))
    ));
}

#[test]
fn a_round_end_from_its_side_is_drawn_once_and_whole() {
    // The ends of the wire are circles of 3 mm the kernel holds as free curves.
    let mut lines = seen(&common::spring(5.0), Direction::Left);
    lines.retain(|l| l.kind == LineKind::Edge);
    let drawn = length(&lines, false) + length(&lines, true);
    assert!((drawn - 6.0).abs() < 0.05, "{drawn}: {lines:?}");
    for end in [0.0, 20.0] {
        let points = lines.iter().flat_map(|l| l.curve.points(0.001));
        let (low, high) = points
            .filter(|p| (p[1] - end).abs() < 2.0)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), p| {
                (low.min(p[1]), high.max(p[1]))
            });
        assert!((high - low - 3.0).abs() < 0.01, "{low} to {high}");
    }
}

#[test]
fn a_solid_that_is_inside_out_draws_the_same() {
    for solid in [common::drilled(), common::ball(20.0), common::bottle()] {
        let turned = common::inside_out(&solid);
        assert!(solid.volume() > 0.0 && turned.volume() < 0.0);
        for from in Direction::ALL {
            let (lines, same) = (seen(&turned, from), seen(&solid, from));
            for hidden in [false, true] {
                let (here, there) = (length(&lines, hidden), length(&same, hidden));
                assert!((here - there).abs() < 1e-3, "{from:?}: {here} {there}");
            }
        }
    }
}

#[test]
fn thin_walls_show_their_lines_and_no_more() {
    for wall in common::THIN {
        let count = |shape: &Shape, from| visible(&seen(shape, from)).len();
        let (tube, tray) = (common::tube(wall), common::tray(wall));
        for from in SIDES {
            assert_eq!(count(&tube, from), 4, "tube {wall} {from:?}");
            assert_eq!(count(&tray, from), 4, "tray {wall} {from:?}");
        }
        // Two rims are one line where they lie as close as the chords of their triangles to them.
        let rims = if wall > 0.01 { 2 } else { 1 };
        for (from, tray_lines) in [(Direction::Top, 8), (Direction::Bottom, 4)] {
            assert_eq!(count(&tube, from), rims, "tube {wall} {from:?}");
            assert_eq!(count(&tray, from), tray_lines, "tray {wall} {from:?}");
        }
    }
}

/// Turned by 90 degrees about Z, by about 25 about X, then moved.
const AWAY: occara::step::Location = [
    [0.0, -1.0, 0.0, 30.0],
    [0.904, 0.0, -0.427_532_454_908_396_3, -12.0],
    [0.427_532_454_908_396_3, 0.0, 0.904, 7.5],
];

#[test]
fn a_placed_solid_draws_what_its_moved_shape_does() {
    use occara::geom::{Axis, Direction as Way, Point, Transformation, Vector};
    let origin = Point::origin();
    let about = |axis: Axis, angle: f64| Transformation::rotation(&axis, angle);
    let steps = [
        about(origin.axis_with(&Way::z()), TAU / 4.0),
        about(
            origin.axis_with(&Way::x()),
            libm::atan2(0.427_532_454_908_396_3, 0.904),
        ),
        Transformation::translation(&Vector::new(30.0, -12.0, 7.5)),
    ];
    for (name, shape) in [
        ("bottle", common::bottle()),
        ("drilled", common::drilled()),
        ("ball", common::ball(20.0)),
        ("ring", common::ring(20.0, 6.0)),
    ] {
        let solids = Solid::read_all(&shape).unwrap();
        let moved = steps
            .iter()
            .fold(shape, |shape, step| shape.moved_op(step).shape().unwrap());
        for from in Direction::ALL {
            let placed = solids.iter().map(|s| Placed::new(s, AWAY).unwrap());
            let mut work = Work::new(placed, from.frame(), Options::default());
            let lines = work.advance(|| false).unwrap();
            let expected = seen(&moved, from);
            for hidden in [false, true] {
                let (here, there) = (length(&lines, hidden), length(&expected, hidden));
                assert!(
                    (here - there).abs() < 0.01,
                    "{name} {from:?}: {here} {there}"
                );
            }
            let corner = |lines: &[ViewLine]| {
                let all = lines.iter().flat_map(|l| l.curve.points(0.001));
                all.fold([f64::INFINITY; 2], |low, p| {
                    [low[0].min(p[0]), low[1].min(p[1])]
                })
            };
            let (here, there) = (corner(&lines), corner(&expected));
            assert!(
                (0..2).all(|i| (here[i] - there[i]).abs() < 0.001),
                "{name} {from:?}: {here:?} {there:?}"
            );
        }
    }
}

#[test]
fn one_solid_stands_in_two_places() {
    let block = Solid::read(&common::block([0.0; 3], [20.0, 20.0, 20.0])).unwrap();
    let mut beside = occara::step::IDENTITY;
    beside[0][3] = 20.0;
    let mut work = Work::new(
        [Placed::from(&block), Placed::new(&block, beside).unwrap()],
        Direction::Front.frame(),
        Options::default(),
    );
    let lines = work.advance(|| false).unwrap();
    // Two squares with one side in common.
    assert!(near(length(&lines, false), 140.0));
    assert!(lines.iter().any(|l| l.from.solid == 1));
}

#[test]
fn the_nearer_of_two_places_hides_the_farther() {
    let block = Solid::read(&common::block([0.0; 3], [20.0, 20.0, 20.0])).unwrap();
    // The viewer sits toward -Y, so a block moved by +Y lies behind.
    for (depth, behind) in [(30.0, 1), (-30.0, 0)] {
        let mut aside = occara::step::IDENTITY;
        (aside[0][3], aside[1][3], aside[2][3]) = (10.0, depth, 5.0);
        let mut work = Work::new(
            [Placed::from(&block), Placed::new(&block, aside).unwrap()],
            Direction::Front.frame(),
            Options::default(),
        );
        let mut lines = work.advance(|| false).unwrap();
        lines.retain(|l| l.hidden);
        // The corner of the farther square inside the nearer one, 10 by 15 mm.
        assert!(
            (length(&lines, true) - 25.0).abs() < 1e-3,
            "{depth}: {lines:?}"
        );
        assert!(
            lines.iter().all(|l| l.from.solid == behind),
            "{depth}: {lines:?}"
        );
    }
}

/// A plate with a hole, turned by `turned`, on a boss as wide as the hole, seen from above.
fn hole_over_a_boss(turned: f64, first: usize, aside: Option<Shape>) -> Vec<ViewLine> {
    let boss = common::block([-20.0, -20.0, 0.0], [40.0, 40.0, 5.0])
        .fuse(&common::rod([0.0; 3], 4.0, 10.0))
        .unwrap();
    let link = common::block([-10.0, -7.0, 0.0], [40.0, 14.0, 6.0])
        .subtract(&common::rod([0.0, 0.0, -1.0], 4.0, 8.0))
        .unwrap();
    let [boss, link] = [boss, link].map(|shape| Solid::read(&shape).unwrap());
    let aside = aside.map(|shape| Solid::read(&shape).unwrap());
    let mut over = occara::step::IDENTITY;
    let (sin, cos) = (libm::sin(turned), libm::cos(turned));
    (over[0][0], over[0][1], over[1][0], over[1][1]) = (cos, -sin, sin, cos);
    over[2][3] = 10.0;
    let mut placed = vec![Placed::from(&boss), Placed::new(&link, over).unwrap()];
    placed.rotate_left(first);
    placed.extend(aside.as_ref().map(Placed::from));
    let mut work = Work::new(placed, Direction::Top.frame(), Options::default());
    work.advance(|| false).unwrap()
}

/// The sweeps of the visible arcs of 4 mm around the middle.
fn rims(lines: &[ViewLine]) -> Vec<f64> {
    let rim = |curve: &&Curve2| matches!(curve, Curve2::Arc { radius, .. } if near(*radius, 4.0));
    let sweep = |curve: &Curve2| match curve {
        Curve2::Arc { sweep, .. } => *sweep,
        _ => unreachable!("only arcs are kept"),
    };
    visible(lines).into_iter().filter(rim).map(sweep).collect()
}

#[test]
fn a_turned_hole_over_a_boss_of_its_size_is_one_circle() {
    for turned in [0.0, 5.0, 37.0, 90.0, 121.5] {
        for first in [0, 1] {
            let rims = rims(&hole_over_a_boss(f64::to_radians(turned), first, None));
            assert_eq!(rims, [TAU], "{turned} degrees, {first} first");
        }
    }
}

#[test]
fn a_turned_hole_over_a_boss_half_under_a_bar_is_one_arc() {
    for first in [0, 1] {
        let bar = common::block([0.0, -30.0, 30.0], [30.0, 60.0, 2.0]);
        let rims = rims(&hole_over_a_boss(f64::to_radians(37.0), first, Some(bar)));
        assert_eq!(rims.len(), 1, "{rims:?}");
        assert!((rims[0] - TAU / 2.0).abs() < 0.01, "{rims:?}");
    }
}

#[test]
fn a_placement_that_stretches_or_mirrors_is_refused() {
    let block = Solid::read(&common::block([0.0; 3], [1.0; 3])).unwrap();
    let scaled = |by: f64| {
        let mut at = occara::step::IDENTITY;
        at[0][0] = by;
        Placed::new(&block, at)
    };
    assert!(scaled(1.0).is_some());
    assert!(scaled(2.0).is_none() && scaled(-1.0).is_none());
}

#[test]
fn a_frame_is_square_whatever_it_is_made_of() {
    let frame = Frame::new([2.0, 0.0, 0.0], [5.0, 0.0, 3.0]).unwrap();
    assert_eq!(
        (frame.right(), frame.up()),
        ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0])
    );
    assert!(Frame::new([1.0, 0.0, 0.0], [-2.0, 0.0, 0.0]).is_none());
    assert!(Frame::new([1.0, 0.0, 0.0], [0.0; 3]).is_none());
}

#[test]
fn reading_a_built_part_meshes_nothing_again() {
    // Else it would write triangles into a shape other threads read.
    assert_eq!(view_lines::DEFLECTION, modeling_module::VIEW_DEFLECTION);
}

/// The pieces of `trails` seen from the front past `solids`, each hidden or not with where it
/// starts and ends along X.
fn trail_pieces(solids: &[Solid], trails: &[Vec<[f64; 3]>]) -> Vec<(bool, [f64; 2])> {
    let work = Work::new(
        solids.iter().map(Placed::from),
        Direction::Front.frame(),
        Options::default(),
    );
    let mut work = work.with_trails(trails);
    let lines = loop {
        if let Some(lines) = work.advance(|| true) {
            break lines;
        }
    };
    let mut pieces: Vec<_> = (lines.iter())
        .filter(|line| line.kind == LineKind::Trail)
        .map(|line| {
            assert_eq!(line.from.solid, u32::MAX, "it belongs to no solid");
            let Curve2::Line([a, b]) = line.curve else {
                panic!("a trail is straight, not {:?}", line.curve);
            };
            assert!(near(a[1], b[1]), "it runs level");
            (line.hidden, [a[0].min(b[0]), a[0].max(b[0])])
        })
        .collect();
    pieces.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
    pieces
}

#[test]
fn a_trail_is_hidden_behind_and_inside_a_solid_and_not_before_it() {
    let block = Solid::read_all(&common::block([0.0; 3], [40.0, 30.0, 20.0])).unwrap();
    let along = |y: f64| vec![vec![[-20.0, y, 10.0], [60.0, y, 10.0]]];
    for y in [50.0, 15.0] {
        let pieces = trail_pieces(&block, &along(y));
        let wanted = [
            (false, [-20.0, 0.0]),
            (true, [0.0, 40.0]),
            (false, [40.0, 60.0]),
        ];
        assert_eq!(pieces.len(), 3, "{pieces:?}");
        for (got, wanted) in pieces.iter().zip(wanted) {
            // What hides a line reaches a little past its sides.
            let same = (0..2).all(|end| (got.1[end] - wanted.1[end]).abs() < 1e-4);
            assert!(
                got.0 == wanted.0 && same,
                "{got:?}, not {wanted:?} at y {y}"
            );
        }
    }
    let before = trail_pieces(&block, &along(-10.0));
    assert_eq!(before, [(false, [-20.0, 60.0])]);
}

#[test]
fn a_trail_over_a_hidden_edge_leaves_it_and_is_whole_itself() {
    let read = |at, size| Solid::read_all(&common::block(at, size)).unwrap();
    let mut solids = read([0.0; 3], [40.0, 10.0, 20.0]);
    solids.extend(read([10.0, 20.0, 5.0], [20.0, 10.0, 10.0]));
    // Before both, along the lower edges of the one behind.
    let trail = vec![[5.0, -10.0, 5.0], [35.0, -10.0, 5.0]];
    let twice = [trail.clone(), trail.clone()];
    assert_eq!(trail_pieces(&solids, &twice), [(false, [5.0, 35.0])]);

    for hidden in [true, false] {
        let options = Options {
            hidden,
            ..Options::default()
        };
        let placed = solids.iter().map(Placed::from);
        let mut work = Work::new(placed, Direction::Front.frame(), options)
            .with_trails(std::slice::from_ref(&trail));
        let mut lines = loop {
            if let Some(lines) = work.advance(|| true) {
                break lines;
            }
        };
        let trails = lines.iter().filter(|line| line.kind == LineKind::Trail);
        assert_eq!(trails.count(), 1, "hidden lines {hidden}");
        lines.retain(|line| line.kind != LineKind::Trail);
        assert_eq!(lines, sliced(&solids, Direction::Front, options));
        let level = |line: &&ViewLine| {
            let Curve2::Line([a, b]) = line.curve else {
                return false;
            };
            line.hidden && near(a[1], 5.0) && near(b[1], 5.0)
        };
        assert_eq!(lines.iter().filter(level).count(), usize::from(hidden));
    }
}

#[test]
fn a_trail_toward_the_viewer_is_no_line_and_none_changes_the_others() {
    let block = Solid::read_all(&common::block([0.0; 3], [40.0, 30.0, 20.0])).unwrap();
    let toward = vec![vec![[50.0, 0.0, 10.0], [50.0, 90.0, 10.0]]];
    assert_eq!(trail_pieces(&block, &toward), []);

    let work = Work::new(
        block.iter().map(Placed::from),
        Direction::Iso.frame(),
        Options::default(),
    );
    let mut work = work.with_trails(&[vec![[20.0, 15.0, 10.0], [20.0, 15.0, 80.0]]]);
    let mut lines = loop {
        if let Some(lines) = work.advance(|| true) {
            break lines;
        }
    };
    assert!(lines.iter().any(|line| line.kind == LineKind::Trail));
    lines.retain(|line| line.kind != LineKind::Trail);
    assert_eq!(lines, sliced(&block, Direction::Iso, Options::default()));
}

#[test]
fn parts_that_overlap_join_without_the_points_before_the_end() {
    let line = vec![[-10.0, 0.0], [0.0, 0.0]];
    let on = vec![[-0.01, 0.0], [-0.002, 0.0], [0.004, 0.0], [5.0, 0.0]];
    let whole = vec![vec![[-10.0, 0.0], [0.0, 0.0], [0.004, 0.0], [5.0, 0.0]]];
    assert_eq!(joined(vec![on, line]), whole);
}

#[test]
fn a_part_that_turns_right_after_the_join_keeps_its_turn() {
    let line = vec![[-10.0, 0.0], [0.0, 0.0]];
    let turning = vec![
        [-0.01, 0.0],
        [-0.002, 0.0],
        [-0.002, -5.0],
        [-5.0, -5.0],
        [5.0, -8.0],
    ];
    let whole = vec![vec![
        [-10.0, 0.0],
        [0.0, 0.0],
        [-0.002, -5.0],
        [-5.0, -5.0],
        [5.0, -8.0],
    ]];
    assert_eq!(joined(vec![turning, line]), whole);
}

/// The ends of the axes of `solids` seen `from` a side, lower and left ends first.
fn axes(solids: &[Solid], from: Direction) -> Vec<[[f64; 2]; 2]> {
    let on = Options {
        axes: true,
        ..Options::default()
    };
    let mut lines = sliced(solids, from, on);
    let mut found = Vec::new();
    lines.retain(|line| {
        let Curve2::Line([a, b]) = line.curve else {
            return line.kind != LineKind::Axis;
        };
        if line.kind == LineKind::Axis {
            assert!(!line.hidden, "one is drawn over what lies before it");
            let round = |end: [f64; 2]| end.map(|at| (at * 1e6).round() / 1e6 + 0.0);
            let (a, b) = (round(a), round(b));
            found.push(if a < b { [a, b] } else { [b, a] });
        }
        line.kind != LineKind::Axis
    });
    let without = sliced(solids, from, Options::default());
    assert_eq!(lines, without, "the other lines stay as they are");
    found.sort_by(|a, b| a.partial_cmp(b).unwrap());
    found
}

#[test]
fn holes_from_the_side_have_an_axis_each_and_none_from_elsewhere() {
    let plate = Solid::read_all(&common::plate()).unwrap();
    let upright = |x: f64| [[x, 0.0], [x, 4.0]];
    // Two holes lie behind the two in front.
    let found = [10.0, 10.0, 110.0, 110.0].map(upright);
    assert_eq!(axes(&plate, Direction::Front), found);
    assert_eq!(axes(&plate, Direction::Right).len(), 4);
    for from in [Direction::Top, Direction::Bottom, Direction::Iso] {
        assert!(axes(&plate, from).is_empty(), "{from:?}");
    }
}

#[test]
fn faces_around_one_axis_share_it_over_their_whole_height() {
    let upright = |to: f64| [[[0.0, 0.0], [0.0, to]]];
    let read = |shape: &Shape| Solid::read_all(shape).unwrap();
    assert_eq!(
        axes(&read(&common::tube(2.0)), Direction::Front),
        upright(40.0)
    );
    assert_eq!(
        axes(&read(&common::bored()), Direction::Left),
        upright(200.0)
    );
    let cone = read(&common::pointed_cone());
    assert_eq!(axes(&cone, Direction::Front), upright(15.0));
}

#[test]
fn rounded_edges_and_balls_have_no_axis() {
    for shape in [common::rounded_block(5.0), common::ball(20.0)] {
        let solids = Solid::read_all(&shape).unwrap();
        for from in Direction::ALL {
            assert!(axes(&solids, from).is_empty(), "{from:?}");
        }
    }
}

#[test]
fn a_placed_solid_takes_its_axis_along() {
    let rod = Solid::read(&common::rod([0.0; 3], 10.0, 30.0)).unwrap();
    let on = Options {
        axes: true,
        ..Options::default()
    };
    let mut beside = occara::step::IDENTITY;
    beside[0][3] = 50.0;
    let placed = [Placed::from(&rod), Placed::new(&rod, beside).unwrap()];
    let mut work = Work::new(placed, Direction::Front.frame(), on);
    let lines = work.advance(|| false).unwrap();
    let axes = lines.iter().filter(|line| line.kind == LineKind::Axis);
    let found: Vec<_> = axes
        .map(|line| (line.from.solid, line.curve.points(0.1)[0][0]))
        .collect();
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].0 == 0 && near(found[0].1, 0.0), "{found:?}");
    assert!(found[1].0 == 1 && near(found[1].1, 50.0), "{found:?}");
}

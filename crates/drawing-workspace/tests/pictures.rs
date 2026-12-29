//! How the lines of a view are drawn on paper.

use drawing_workspace::lines::{Picture, Stroke};
use model_io::page::Pen;
use view_lines::{Curve2, Item, LineKind, Source, ViewLine};

fn line(kind: LineKind, hidden: bool, ends: [[f64; 2]; 2]) -> ViewLine {
    ViewLine {
        curve: Curve2::Line(ends),
        kind,
        hidden,
        from: Source {
            solid: 0,
            item: Item::Edge(0),
        },
    }
}

/// A visible line 20 mm long at y 10, a hidden one below it and a smooth edge of each.
fn lines() -> Vec<ViewLine> {
    vec![
        line(LineKind::Edge, false, [[0.0, 10.0], [20.0, 10.0]]),
        line(LineKind::Edge, true, [[0.0, 4.0], [20.0, 4.0]]),
        line(LineKind::Smooth, false, [[0.0, 12.0], [20.0, 12.0]]),
        line(LineKind::Smooth, true, [[0.0, 2.0], [20.0, 2.0]]),
        line(LineKind::Outline, false, [[20.0, 10.0], [20.0, 0.0]]),
    ]
}

fn count(picture: &Picture, pen: Pen) -> usize {
    strokes(picture, pen).len()
}

fn strokes(picture: &Picture, pen: Pen) -> Vec<Stroke> {
    let all = picture.strokes.iter().copied();
    all.filter(|stroke| stroke.pen == pen).collect()
}

/// The hidden strokes of `picture` of a hidden line through `points`, beside a visible one.
fn hidden(points: &[[f64; 2]], factor: f64) -> Vec<Stroke> {
    let curve = ViewLine {
        curve: Curve2::Polyline(points.to_vec()),
        ..line(LineKind::Edge, true, [[0.0; 2]; 2])
    };
    let frame = line(LineKind::Edge, false, [[-1.0, -1.0], [1.0, 1.0]]);
    strokes(
        &Picture::of(&[curve, frame], factor, true, false),
        Pen::Hidden,
    )
}

#[test]
fn hidden_lines_come_when_asked_and_hidden_tangent_edges_never() {
    let without = Picture::of(&lines(), 0.5, false, false);
    let pens = [Pen::Visible, Pen::Smooth, Pen::Hidden];
    assert_eq!(pens.map(|pen| count(&without, pen)), [2, 1, 0]);
    // However long it is on paper, a straight line is one stroke.
    for factor in [0.5, 1000.0] {
        let picture = Picture::of(&lines(), factor, true, false);
        assert_eq!(pens.map(|pen| count(&picture, pen)), [2, 1, 1]);
        assert_eq!(picture.strokes[0].pen, Pen::Hidden, "below the others");
    }
}

#[test]
fn what_else_is_drawn_leaves_the_middle_and_the_size_alone() {
    let without = Picture::of(&lines(), 2.0, false, false);
    let with = Picture::of(&lines(), 2.0, true, false);
    assert_eq!((without.size, with.size), ([40.0, 20.0], [40.0, 20.0]));
    let top = |picture: &Picture| strokes(picture, Pen::Visible)[0].ends;
    assert_eq!(top(&without), [[-20.0, 10.0], [20.0, 10.0]]);
    assert_eq!(top(&with), top(&without));
}

#[test]
fn dashes_run_on_around_the_corners_of_a_curve() {
    let runs = |points: &[[f64; 2]]| -> Vec<f32> {
        hidden(points, 1.0)
            .iter()
            .map(|stroke| stroke.run)
            .collect()
    };
    assert_eq!(runs(&[[0.0, 0.0], [2.3, 0.0], [2.3, 10.0]]), [0.0, 2.3]);
    // A dash and a space are 4 mm, so the third side starts 3 mm into the second dash.
    let square = [[0.0, 0.0], [2.0, 0.0], [2.0, 5.0], [0.0, 5.0]];
    assert_eq!(runs(&square), [0.0, 2.0, 3.0]);
}

#[test]
fn dashes_stay_in_step_along_uneven_lines_of_any_length() {
    // Whole thousandths of a millimeter, so the length so far is known exactly.
    let mut next = 1_u64;
    let mut random = |below: u64| {
        next = next
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (next >> 33) % below
    };
    for longest in [20, 900, 7_000, 90_000, 5_000_000] {
        for _ in 0..200 {
            let steps: Vec<u64> = (0..100).map(|_| 1 + random(longest)).collect();
            let (mut points, mut passed) = (vec![[0.0, 0.0]], vec![0]);
            let mut at = [0_u64; 2];
            for (n, step) in steps.iter().enumerate() {
                at[n % 2] += step;
                #[expect(clippy::cast_precision_loss, reason = "far below 2^53")]
                points.push(at.map(|along| along as f64 / 1000.0));
                passed.push(passed[n] + step);
            }
            let strokes = hidden(&points, 1.0);
            assert_eq!(strokes.len(), steps.len());
            for (stroke, passed) in strokes.iter().zip(passed) {
                #[expect(clippy::cast_precision_loss, reason = "below 4000")]
                let wanted = (passed % 4000) as f32 / 1000.0;
                let off = (stroke.run - wanted).abs();
                assert!((0.0..=4.0).contains(&stroke.run), "{stroke:?}");
                assert!(off.min(4.0 - off) < 1e-4, "{stroke:?}, not {wanted}");
            }
        }
    }
}

#[test]
fn a_trail_is_a_chain_line_and_never_drawn_behind_material() {
    let trail = |hidden, points: &[[f64; 2]]| ViewLine {
        curve: Curve2::Polyline(points.to_vec()),
        ..line(LineKind::Trail, hidden, [[0.0; 2]; 2])
    };
    let mut lines = lines();
    lines.push(trail(false, &[[0.0, 0.0], [10.0, 0.0], [10.0, 8.0]]));
    lines.push(trail(true, &[[4.0, 5.0], [9.0, 5.0]]));
    let picture = Picture::of(&lines, 1.0, true, false);
    let runs: Vec<f32> = (strokes(&picture, Pen::Trail).iter())
        .map(|stroke| stroke.run)
        .collect();
    // Its dashes start over every 9 mm.
    assert_eq!(runs, [0.0, 1.0]);
    assert_eq!(count(&picture, Pen::Hidden), 1, "only the hidden edge");
}

#[test]
fn a_view_reaches_as_far_as_its_visible_trails() {
    let mut lines = lines();
    lines.push(line(LineKind::Trail, false, [[5.0, 0.0], [5.0, 30.0]]));
    lines.push(line(LineKind::Trail, true, [[5.0, -30.0], [5.0, 0.0]]));
    assert_eq!(Picture::of(&lines, 1.0, false, false).size, [20.0, 30.0]);
}

#[test]
fn the_stroke_limit_counts_every_chord_before_allocating_the_next_curve() {
    use model_io::page::{Line, Page};
    let mut page = Page::default();
    assert_eq!(Picture::around_bounded(&page, 0), Some(Picture::default()));
    let circle = |radius| Line {
        pen: Pen::Visible,
        curve: Curve2::Arc {
            center: [0.; 2],
            radius,
            start: 0.,
            sweep: std::f64::consts::TAU,
        },
    };
    page.lines.push(circle(10.));
    page.lines.push(Line {
        pen: Pen::Hidden,
        curve: Curve2::Polyline(vec![[0., 0.], [1., 0.], [1., 1.]]),
    });
    let all = Picture::around(&page);
    let count = all.strokes.len();
    assert_eq!(Picture::around_bounded(&page, count - 1), None);
    assert_eq!(Picture::around_bounded(&page, count), Some(all));
    page.lines.push(circle(f64::MAX));
    assert_eq!(Picture::around_bounded(&page, count + 1), None);
}

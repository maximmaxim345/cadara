//! Where the curves of a sketch that encloses nothing end, and whether they look like a shape meant to close.

use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_module::profile::{build_profile, LooseEnds};
use uuid::Uuid;

/// Lines from point to point, each corner one shared point, or two on each other when `apart`.
fn chain(points: &[(f64, f64)], apart: bool) -> Sketch {
    let mut sketch = Sketch::default();
    let mut next = 0;
    let mut id = || {
        next += 1;
        Uuid::from_u128(next)
    };
    let mut last = None;
    for (i, (x, y)) in points.iter().enumerate() {
        let mut point = || {
            let id = id();
            let pos = Point2D::new(*x, *y);
            sketch.points.push((id, SketchPoint { pos, fixed: false }));
            id
        };
        let end = point();
        let start = if apart && i > 0 { point() } else { end };
        if let Some(last) = last.replace(start) {
            sketch
                .entities
                .push((id(), SketchEntity::Line { start: last, end }));
        }
    }
    sketch
}

fn loose(sketch: &Sketch) -> Option<LooseEnds> {
    build_profile(Uuid::from_u128(1000), sketch).loose_ends()
}

/// `v` without what rounding on the way left of it.
fn snapped(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

fn places(loose: &LooseEnds) -> Vec<(f64, f64)> {
    let mut places: Vec<_> = loose
        .ends
        .iter()
        .map(|p| (snapped(p.x), snapped(p.y)))
        .collect();
    places.sort_by(|a, b| a.partial_cmp(b).expect("no NaN"));
    places
}

#[test]
fn three_sides_of_a_box_leave_two_ends() {
    let sketch = chain(&[(0.0, 0.0), (40.0, 0.0), (40.0, 25.0), (0.0, 25.0)], false);
    let loose = loose(&sketch).expect("nothing is enclosed");
    assert_eq!(places(&loose), [(0.0, 0.0), (0.0, 25.0)]);
    assert!(loose.meant_closed);
}

#[test]
fn a_line_and_a_corner_are_not_meant_to_close() {
    for points in [
        &[(0.0, 0.0), (40.0, 0.0)][..],
        &[(0.0, 0.0), (40.0, 0.0), (40.0, 25.0)],
    ] {
        let loose = loose(&chain(points, false)).expect("nothing is enclosed");
        assert_eq!(loose.ends.len(), 2);
        assert!(!loose.meant_closed, "{points:?}");
    }
}

#[test]
fn a_closed_outline_and_an_empty_sketch_have_none() {
    let mut closed = chain(&[(0.0, 0.0), (40.0, 0.0), (40.0, 25.0)], false);
    let (start, end) = (closed.points[2].0, closed.points[0].0);
    closed
        .entities
        .push((Uuid::from_u128(99), SketchEntity::Line { start, end }));
    assert_eq!(loose(&closed), None);
    assert_eq!(loose(&Sketch::default()), None);
}

#[test]
fn a_gap_too_small_to_see_is_marked_on_both_sides() {
    let sketch = chain(
        &[
            (0.0, 0.0),
            (40.0, 0.0),
            (40.0, 25.0),
            (0.0, 25.0),
            (0.0, 0.4),
        ],
        false,
    );
    let loose = loose(&sketch).expect("the last corner is open");
    assert_eq!(places(&loose), [(0.0, 0.0), (0.0, 0.4)]);
    assert!(loose.meant_closed);
}

#[test]
fn construction_lines_are_left_out() {
    let mut sketch = chain(&[(0.0, 0.0), (40.0, 0.0), (40.0, 25.0), (0.0, 25.0)], false);
    sketch.construction = sketch.entities.iter().map(|(id, _)| *id).collect();
    assert_eq!(loose(&sketch), None);
}

#[test]
fn corners_of_points_on_each_other_are_joined() {
    let sketch = chain(&[(0.0, 0.0), (40.0, 0.0), (40.0, 25.0), (0.0, 25.0)], true);
    let loose = loose(&sketch).expect("nothing is enclosed");
    assert_eq!(places(&loose), [(0.0, 0.0), (0.0, 25.0)]);
}

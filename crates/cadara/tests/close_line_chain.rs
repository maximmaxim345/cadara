//! The first point of a chain of lines closes it wherever the pointer comes from, whatever shows
//! beside it.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::{Point, Rectangle};
use modeling_module::inputs::NoProject;
use modeling_module::operation::sketch::{
    compute_regions, Plane, ResolvedFrame, Sketch, SketchConstraint, SketchEntity,
};
use modeling_module::operation::sketch_solve::sketch_definition;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use uuid::Uuid;

fn sketching() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part
}

fn open_sketch(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data.session_data.draft.clone().expect("a sketch is open");
    match draft.item.operation {
        ModelingOperation::Sketch(sketch) => sketch,
        other => panic!("a sketch is open, not {other:?}"),
    }
}

/// How many lines the sketch has and whether the last one ends on the first point.
fn drawn(part: &WorkspaceHarness) -> (usize, bool) {
    let sketch = open_sketch(part);
    let lines: Vec<_> = sketch
        .entities
        .iter()
        .filter_map(|(_, entity)| match entity {
            SketchEntity::Line { start, end } => Some((*start, *end)),
            _ => None,
        })
        .collect();
    let closed = lines
        .first()
        .zip(lines.last())
        .is_some_and(|(a, b)| a.0 == b.1);
    (lines.len(), closed)
}

const SIZES: [f64; 3] = [5.0, 10.0, 30.0];

/// The corners of small shapes, closed from every side: each turned by quarters and mirrored.
fn shapes(size: f64) -> Vec<(String, Vec<(f64, f64)>)> {
    let shapes: [(&str, &[(f64, f64)]); 4] = [
        ("triangle", &[(0.0, 0.0), (1.0, 0.0), (0.5, 0.9)]),
        ("square", &[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]),
        ("flat", &[(0.0, 0.0), (1.0, 0.0), (1.0, 0.6), (0.0, 0.6)]),
        (
            "short last line",
            &[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 0.7)],
        ),
    ];
    let mut all = vec![];
    for (name, corners) in shapes {
        for quarter in 0..4 {
            for mirror in [1.0, -1.0] {
                let corners = corners
                    .iter()
                    .map(|&(x, y)| {
                        let at = (x * size * mirror, y * size);
                        let (x, y) = (0..quarter).fold(at, |(x, y), _| (-y, x));
                        (x + 12.0, y + 7.0)
                    })
                    .collect();
                all.push((
                    format!("{name} of {size} mm, turned {quarter}, mirrored {mirror}"),
                    corners,
                ));
            }
        }
    }
    all
}

/// Moves the mouse from `from` to `to` over many frames, `wiggle` pixels off the way every other one.
fn travel(part: &mut WorkspaceHarness, from: Point, to: Point, wiggle: f32) {
    travel_in(12, part, from, to, wiggle);
}

/// Like [`travel`], over `steps` frames and the one that arrives.
fn travel_in(steps: u8, part: &mut WorkspaceHarness, from: Point, to: Point, wiggle: f32) {
    for step in 1..=steps {
        let off = if step % 2 == 0 { wiggle } else { -wiggle };
        let at = from + (to - from) * (f32::from(step) / f32::from(steps));
        part.ui_move(at + iced::Vector::new(off, -off));
    }
    part.ui_move(to);
}

/// Where the last corner's click left the pointer and where the first point shows, with every
/// corner but the first drawn to. The way to a corner that does not close the chain takes few
/// frames, as each lays out the whole page.
fn draw_corners(
    part: &mut WorkspaceHarness,
    tool: &str,
    corners: &[(f64, f64)],
    wiggle: f32,
) -> (Point, Point) {
    part.msg(&format!("tool:{tool}"));
    let mut from = part.sketch_on_screen(0.0, 0.0);
    for &(x, y) in corners {
        let at = part.sketch_on_screen(x, y);
        travel_in(3, part, from, at, wiggle);
        part.ui_click(at);
        from = at;
    }
    (from, part.sketch_on_screen(corners[0].0, corners[0].1))
}

/// The length shown at the running line, its text's bounds.
fn length(part: &mut WorkspaceHarness) -> Option<Rectangle> {
    (part.ui_texts().into_iter())
        .find(|(text, _)| text.ends_with(" mm"))
        .map(|(_, bounds)| bounds)
}

#[test]
fn a_click_on_the_first_point_closes_small_shapes_from_every_side() {
    let mut wrong = vec![];
    for size in SIZES {
        for (i, (name, corners)) in shapes(size).into_iter().enumerate() {
            let wiggle = f32::from(u8::try_from(i % 3).expect("below 3"));
            let mut part = sketching();
            let (from, first) = draw_corners(&mut part, "line", &corners, wiggle);
            travel(&mut part, from, first, wiggle);
            if !part.view_state().view.pointer_free {
                wrong.push(format!("{name}: something takes the pointer"));
            }
            if length(&mut part).is_some_and(|text| text.expand(5.0).contains(first)) {
                wrong.push(format!("{name}: the length covers the first point"));
            }
            part.ui_click(first + iced::Vector::new(wiggle, -wiggle));
            if drawn(&part) != (corners.len(), true) {
                wrong.push(format!("{name}: {:?}", drawn(&part)));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_click_on_the_first_point_closes_the_chain_over_a_typed_length() {
    let mut wrong = vec![];
    for size in SIZES {
        for (i, (name, corners)) in shapes(size).into_iter().enumerate() {
            let wiggle = f32::from(u8::try_from(i % 3).expect("below 3"));
            let mut part = sketching();
            let (from, first) = draw_corners(&mut part, "line", &corners, wiggle);
            let middle = from + (first - from) * 0.5;
            travel_in(3, &mut part, from, middle, wiggle);
            for key in ["2", ".", "5"] {
                part.ui_key(key);
            }
            let before = open_sketch(&part);
            travel(&mut part, middle, first, wiggle);
            if !part.view_state().view.pointer_free {
                wrong.push(format!("{name}: something takes the pointer"));
            }
            part.ui_click(first + iced::Vector::new(wiggle, -wiggle));
            if drawn(&part) != (corners.len(), true) {
                wrong.push(format!("{name}: {:?}", drawn(&part)));
            }
            let after = open_sketch(&part);
            let moved = (before.points.iter()).any(|(id, point)| {
                (after.point_position(*id))
                    .is_none_or(|at| (at.x - point.pos.x).hypot(at.y - point.pos.y) > 1e-6)
            });
            if moved {
                wrong.push(format!("{name}: the click moved what was drawn"));
            }
            if (after.constraints.iter())
                .any(|(_, c)| matches!(c, SketchConstraint::Distance { .. }))
            {
                wrong.push(format!("{name}: the typed length left a dimension"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_tap_on_the_first_point_closes_small_shapes() {
    let mut wrong = vec![];
    for size in SIZES {
        for typed in [false, true] {
            for (name, corners) in shapes(size).into_iter().step_by(3) {
                let mut part = sketching();
                part.msg("tool:line");
                for &(x, y) in &corners {
                    part.tap_sketch(x + 0.2, y - 0.2);
                }
                if typed {
                    part.ui_key("4");
                }
                part.tap_sketch(corners[0].0 - 0.1, corners[0].1 + 0.5);
                if drawn(&part) != (corners.len(), true) {
                    wrong.push(format!("{name}, typed {typed}: {:?}", drawn(&part)));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn constraint_signs_leave_the_first_point_to_the_click() {
    let mut wrong = vec![];
    for tool in ["line", "spline"] {
        for (name, corners) in shapes(5.0) {
            let mut part = sketching();
            part.shift_key("C");
            let (from, first) = draw_corners(&mut part, tool, &corners, 1.0);
            travel(&mut part, from, first, 1.0);
            part.ui_click(first);
            if part.view_state().tools.tool_state.chain_end().is_some() {
                wrong.push(format!("{tool} {name}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn the_length_of_a_running_line_rests_and_still_takes_a_click() {
    let corners = [(0.0, 0.0), (30.0, 0.0), (30.0, 30.0)];
    let mut part = sketching();
    let (from, _) = draw_corners(&mut part, "line", &corners, 1.0);
    let at = part.sketch_on_screen(-10.0, 30.0);
    travel(&mut part, from, at, 1.0);
    let shown = length(&mut part).expect("the running line shows its length");
    for _ in 0..5 {
        part.ui_move(at);
        assert_eq!(
            length(&mut part),
            Some(shown),
            "the length moves on its own"
        );
    }
    part.ui_move(shown.center());
    assert!(
        !part.view_state().view.pointer_free,
        "the length lies under the pointer"
    );
    part.ui_click(shown.center());
    assert_eq!(drawn(&part), (2, false), "the click types into the length");
}

#[test]
fn a_typed_length_at_the_last_point_lets_the_mouse_through() {
    let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
    let mut part = sketching();
    let (last, _) = draw_corners(&mut part, "line", &corners, 0.0);
    let away = part.sketch_on_screen(-10.0, 10.0);
    travel(&mut part, last, away, 0.0);
    part.ui_key("7");
    travel(&mut part, away, last, 0.0);
    let (_, name) = (part.ui_texts().into_iter())
        .find(|(text, _)| text == "Length")
        .expect("the length takes typing");
    part.ui_move(name.center());
    assert!(
        part.view_state().view.pointer_free,
        "the next line stops at its length"
    );
}

/// Draws lines from the first corner by typing the length of each and Enter, the pointer on its way
/// to the next corner.
fn type_sides(part: &mut WorkspaceHarness, corners: &[(f64, f64)], lengths: &[&str]) {
    part.msg("tool:line");
    let mut from = part.sketch_on_screen(corners[0].0, corners[0].1);
    part.ui_click(from);
    let to = corners.iter().cycle().skip(1);
    for (length, &(x, y)) in lengths.iter().zip(to) {
        let at = part.sketch_on_screen(x, y);
        travel(part, from, at, 1.0);
        part.ui_type(length);
        part.ui_key("Enter");
        from = at;
    }
}

/// The values of the sketch's lengths, whether they are without conflict and how many closed regions it has.
fn solved(part: &WorkspaceHarness) -> (Vec<f64>, bool, usize) {
    let sketch = open_sketch(part);
    let lengths = (sketch.constraints.iter())
        .filter_map(|(_, c)| match c {
            SketchConstraint::Distance { value, .. } => Some(*value),
            _ => None,
        })
        .collect();
    let solves = sketch_definition(&sketch).conflicts.is_empty();
    let regions = compute_regions(
        Uuid::nil(),
        &sketch,
        &ResolvedFrame::world(Plane::XY),
        &NoProject,
    )
    .expect("the regions");
    (lengths, solves, regions.len())
}

#[test]
fn a_square_typed_all_around_closes_with_enter() {
    let corners = [(12.0, 7.0), (22.0, 7.0), (22.0, 17.0), (12.0, 17.0)];
    let mut part = sketching();
    type_sides(&mut part, &corners, &["10", "10", "10", "10"]);
    assert_eq!(drawn(&part), (4, true));
    assert!(part.view_state().tools.tool_state.chain_end().is_none());
    assert_eq!(solved(&part), (vec![10.0; 3], true, 1));
}

#[test]
fn a_triangle_typed_all_around_closes_with_enter() {
    let corners = [(12.0, 7.0), (42.0, 7.0), (42.0, 47.0)];
    let mut part = sketching();
    type_sides(&mut part, &corners, &["30", "40", "50"]);
    assert_eq!(drawn(&part), (3, true));
    assert_eq!(solved(&part), (vec![30.0, 40.0], true, 1));
}

#[test]
fn a_typed_last_side_1_mm_short_leaves_the_square_open() {
    let corners = [(12.0, 7.0), (22.0, 7.0), (22.0, 17.0), (12.0, 17.0)];
    let mut part = sketching();
    type_sides(&mut part, &corners, &["10", "10", "10", "9"]);
    assert_eq!(drawn(&part), (4, false));
    assert!(part.view_state().tools.tool_state.chain_end().is_some());
    assert_eq!(solved(&part), (vec![10.0, 10.0, 10.0, 9.0], true, 0));
}

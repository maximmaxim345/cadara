//! Where constraint glyphs sit: in a row beside the curve they hold, clear of it, of each other
//! and of the values, and a press on one takes that one.
//!
//! Touch density is process wide, so each test holds [`density`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::{Point, Rectangle, Size};
use modeling_module::operation::sketch::Point2D;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Window pixels per millimeter the sketches are shown at.
const PX_PER_MM: f64 = 8.0;

/// Size of a glyph as drawn.
const PLATE: Size = Size::new(24.0, 18.0);

/// Builds the widgets for touch or a mouse while the guard lives.
fn density(touch: bool) -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    let guard = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    icara::density::set_forced(touch);
    guard
}

/// A glyph as `dump` lists it.
#[derive(Debug, Clone, PartialEq)]
struct Glyph {
    what: String,
    beside: String,
    at: Point,
    selected: bool,
}

impl Glyph {
    fn plate(&self) -> Rectangle {
        Rectangle::new(
            Point::new(
                self.at.x - PLATE.width / 2.0,
                self.at.y - PLATE.height / 2.0,
            ),
            PLATE,
        )
    }
}

fn glyphs(part: &WorkspaceHarness) -> Vec<Glyph> {
    let dump = part.dump();
    let line = dump
        .iter()
        .find_map(|line| line.strip_prefix("debug dump glyphs: "))
        .expect("a sketch is being edited");
    line.split('[')
        .skip(1)
        .map(|glyph| {
            let (what, rest) = glyph.split_once("] beside ").expect("names its element");
            let (beside, at) = rest.split_once(" at ").expect("names its place");
            let mut at = at.trim_end_matches(", ").split(' ');
            let mut number = || at.next().and_then(|n| n.parse().ok()).expect("a number");
            Glyph {
                what: what.into(),
                beside: beside.into(),
                at: Point::new(number(), number()),
                selected: at.next() == Some("selected"),
            }
        })
        .collect()
}

/// The glyphs in the row beside `element`.
fn row(part: &WorkspaceHarness, element: &str) -> Vec<Glyph> {
    let mut row = glyphs(part);
    row.retain(|glyph| glyph.beside == element);
    row
}

/// The checkbox that shows every glyph without a hover.
const SHOW_ALL: &str = "Show all constraints";

/// Clicks the checkbox `label` of the Sketch dialog.
fn toggle(part: &mut WorkspaceHarness, label: &str) {
    let label = part.ui_text(label).expect("the Sketch dialog shows");
    part.ui_click(label.center());
}

/// A Part with an open sketch on the XY plane that shows all its constraints and adds none itself.
fn sketch() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.frame_sketch(Point2D::new(0.0, 0.0), PX_PER_MM);
    toggle(&mut part, SHOW_ALL);
    toggle(&mut part, "Snap and add constraints");
    part
}

fn draw(part: &mut WorkspaceHarness, tool: &str, clicks: &[(f64, f64)]) {
    part.msg(&format!("tool:{tool}"));
    for (x, y) in clicks {
        part.click_sketch(*x, *y);
    }
    part.msg("escape");
    part.msg("escape");
}

fn constrain(part: &mut WorkspaceHarness, name: &str, picks: &[(f64, f64)]) {
    for (x, y) in picks {
        part.click_sketch(*x, *y);
    }
    part.msg(&format!("constraint:{name}"));
    part.msg("escape");
}

/// Two parallel lines of the same length, `angle` degrees steep, with a row of glyphs each.
fn lines(part: &mut WorkspaceHarness, angle: f64, length: f64) -> [[(f64, f64); 2]; 2] {
    let (sin, cos) = angle.to_radians().sin_cos();
    let line = |side: f64| {
        let (x, y) = (-sin * side * 9.0, cos * side * 9.0);
        let (dx, dy) = (cos * length / 2.0, sin * length / 2.0);
        [(x - dx, y - dy), (x + dx, y + dy)]
    };
    let lines = [line(1.0), line(-1.0)];
    let middle = |[a, b]: [(f64, f64); 2]| (f64::midpoint(a.0, b.0), f64::midpoint(a.1, b.1));
    for line in &lines {
        draw(part, "line", line);
    }
    let picks = lines.map(middle);
    if angle % 90.0 == 0.0 {
        let name = if angle == 0.0 {
            "horizontal"
        } else {
            "vertical"
        };
        for pick in picks {
            constrain(part, name, &[pick]);
        }
    } else {
        constrain(part, "parallel", &picks);
    }
    constrain(part, "equal", &picks);
    lines
}

/// Pixels from `rect` to the nearest of `points` of the sketch.
fn gap(part: &WorkspaceHarness, rect: Rectangle, points: impl Iterator<Item = (f64, f64)>) -> f32 {
    points
        .map(|(x, y)| {
            let at = part.sketch_on_screen(x, y);
            let x = at.x.clamp(rect.x, rect.x + rect.width);
            let y = at.y.clamp(rect.y, rect.y + rect.height);
            Point::new(x, y).distance(at)
        })
        .fold(f32::INFINITY, f32::min)
}

/// Asserts that the row beside `element` holds `count` glyphs close to the curve through
/// `points`, clear of it and of each other.
fn assert_row(
    part: &WorkspaceHarness,
    element: &str,
    count: usize,
    points: impl Iterator<Item = (f64, f64)> + Clone,
) {
    let row = row(part, element);
    assert_eq!(row.len(), count, "{element}: {row:?}");
    for (i, glyph) in row.iter().enumerate() {
        let gap = gap(part, glyph.plate(), points.clone());
        assert!(gap >= 8.0, "{glyph:?} is {gap} px from its curve");
        for other in &row[..i] {
            assert!(
                !glyph.plate().intersects(&other.plate()),
                "{glyph:?} covers {other:?}"
            );
        }
    }
    #[allow(clippy::cast_precision_loss)]
    let count = count as f32;
    let middle = row
        .iter()
        .fold(Point::ORIGIN, |sum, g| sum + (g.at - Point::ORIGIN));
    let middle = Point::new(middle.x / count, middle.y / count);
    let near = gap(part, Rectangle::new(middle, Size::ZERO), points);
    assert!(near < 40.0, "the row of {element} is {near} px off");
}

/// Where the sketch's `number`-th point lies, as `dump` lists it.
fn point_at(part: &WorkspaceHarness, number: usize) -> (f64, f64) {
    let dump = part.dump().join("\n");
    let (_, rest) = dump
        .split_once(&format!("Point {number} ("))
        .expect("the point is listed");
    let (at, _) = rest.split_once(')').expect("ends its place");
    let (x, y) = at.split_once(", ").expect("two numbers");
    (x.parse().expect("a number"), y.parse().expect("a number"))
}

fn along([a, b]: [(f64, f64); 2]) -> impl Iterator<Item = (f64, f64)> + Clone {
    (0..=100).map(move |i| {
        let t = f64::from(i) / 100.0;
        ((b.0 - a.0).mul_add(t, a.0), (b.1 - a.1).mul_add(t, a.1))
    })
}

/// Points of the circle around `center` from `from` to `to` degrees.
fn around(
    center: (f64, f64),
    radius: f64,
    from: f64,
    to: f64,
) -> impl Iterator<Item = (f64, f64)> + Clone {
    (0..=200).map(move |i| {
        let angle = (to - from).mul_add(f64::from(i) / 200.0, from).to_radians();
        (
            radius.mul_add(angle.cos(), center.0),
            radius.mul_add(angle.sin(), center.1),
        )
    })
}

#[test]
fn two_glyphs_of_a_line_lie_beside_it_at_any_angle() {
    for touch in [false, true] {
        let _density = density(touch);
        for angle in [0.0, 20.0, 45.0, 73.0, 90.0, 110.0, 135.0, 160.0] {
            let mut part = sketch();
            let lines = lines(&mut part, angle, 30.0);
            assert_row(&part, "Line 1", 2, along(lines[0]));
            assert_row(&part, "Line 2", 2, along(lines[1]));
        }
    }
}

#[test]
fn glyphs_of_a_line_shorter_than_their_row_keep_off_its_ends() {
    for touch in [false, true] {
        let _density = density(touch);
        for angle in [0.0, 35.0, 90.0] {
            let mut part = sketch();
            let lines = lines(&mut part, angle, 4.0);
            assert_row(&part, "Line 1", 2, along(lines[0]));
            assert_row(&part, "Line 2", 2, along(lines[1]));
        }
    }
}

#[test]
fn glyphs_of_a_circle_or_arc_lie_outside_its_rim() {
    for touch in [false, true] {
        let _density = density(touch);
        let mut part = sketch();
        draw(&mut part, "circle", &[(-30.0, 0.0), (-20.0, 0.0)]);
        draw(&mut part, "circle", &[(0.0, 0.0), (10.0, 0.0)]);
        draw(
            &mut part,
            "arc-center",
            &[(30.0, 0.0), (40.0, 0.0), (30.0, 10.0)],
        );
        let (rim, arc) = ((-30.0, -10.0), (37.071, 7.071));
        constrain(&mut part, "equal", &[rim, (0.0, -10.0)]);
        constrain(&mut part, "equal", &[rim, arc]);

        assert_row(&part, "Circle 1", 2, around((-30.0, 0.0), 10.0, 0.0, 360.0));
        assert_row(&part, "Arc 1", 1, around((30.0, 0.0), 10.0, 0.0, 90.0));
        for (circle, center) in [("Circle 1", (-30.0, 0.0)), ("Arc 1", (30.0, 0.0))] {
            let center = part.sketch_on_screen(center.0, center.1);
            for glyph in row(&part, circle) {
                assert!(
                    glyph.at.distance(center) > 80.0,
                    "{glyph:?} is inside the rim"
                );
            }
        }
    }
}

/// Rectangles, lines and circles close together where the Sketch dialog covers none, most with several glyphs.
fn crowded() -> WorkspaceHarness {
    let mut part = sketch();
    draw(&mut part, "rect", &[(-40.0, -30.0), (-22.0, -20.0)]);
    draw(&mut part, "rect", &[(-15.0, -30.0), (2.0, -19.0)]);
    constrain(&mut part, "equal", &[(-31.0, -20.0), (-6.5, -19.0)]);
    draw(&mut part, "line", &[(10.0, -30.0), (28.0, -18.0)]);
    draw(&mut part, "line", &[(10.0, -24.0), (29.0, -11.0)]);
    let lines = [(19.0, -24.0), (19.5, -17.5)];
    constrain(&mut part, "parallel", &lines);
    constrain(&mut part, "equal", &lines);
    draw(&mut part, "circle", &[(16.0, 14.0), (22.0, 14.0)]);
    draw(&mut part, "circle", &[(34.0, 14.0), (41.0, 14.0)]);
    constrain(&mut part, "equal", &[(16.0, 8.0), (34.0, 7.0)]);
    part
}

#[test]
fn a_press_anywhere_on_a_glyph_selects_that_glyph() {
    for touch in [false, true] {
        let _density = density(touch);
        let mut part = crowded();
        let shown = glyphs(&part);
        assert!(shown.len() > 14, "{shown:?}");
        // A finger's Sketch dialog reaches down over the lowest ones on the left.
        let finish = part.ui_text("Finish").expect("the Sketch dialog shows");
        let covered =
            |at: Point| at.x < finish.x + finish.width + 20.0 && at.y < finish.y + finish.height;
        for glyph in shown.iter().filter(|glyph| !covered(glyph.at)) {
            for (dx, dy) in [(0.0, 0.0), (-11.0, -8.0), (11.0, 8.0)] {
                let at = Point::new(glyph.at.x + dx, glyph.at.y + dy);
                if touch {
                    part.ui_tap(at);
                } else {
                    part.ui_click(at);
                }
                let selected: Vec<Glyph> =
                    glyphs(&part).into_iter().filter(|g| g.selected).collect();
                assert!(
                    selected.iter().any(|g| g.at == glyph.at),
                    "a press at {at} selected {selected:?}, not {glyph:?}"
                );
                part.msg("escape");
            }
        }
    }
}

#[test]
fn the_delete_button_of_a_glyph_leaves_the_next_glyph_free() {
    for touch in [false, true] {
        let _density = density(touch);
        for angle in [0.0, 20.0, 45.0] {
            let mut part = sketch();
            lines(&mut part, angle, 30.0);
            let row = row(&part, "Line 1");
            part.ui_click(row[0].at);
            part.ui_click(row[1].at);
            let after = self::row(&part, "Line 1");
            assert_eq!(after.len(), 2, "the second press deleted a constraint");
            assert!(after[1].selected, "{after:?}");
        }
    }
}

#[test]
fn the_ruler_of_a_selected_line_keeps_off_its_row_which_stays() {
    for touch in [false, true] {
        let _density = density(touch);
        let mut part = sketch();
        lines(&mut part, 0.0, 30.0);
        for (element, y) in [("Line 1", 9.0), ("Line 2", -9.0)] {
            let before = row(&part, element);
            part.click_sketch(0.0, y);
            assert_eq!(row(&part, element), before, "the row moved");
            let ruler = part.ui_text("30 mm  +").expect("the line's length shows");
            for glyph in before {
                assert!(
                    !glyph.plate().intersects(&ruler),
                    "{glyph:?} covers {ruler:?}"
                );
            }
            part.msg("escape");
        }
    }
}

#[test]
fn a_row_takes_the_other_side_of_its_line_from_a_dimension_value() {
    // Right of the Sketch dialog, which a value keeps off.
    for touch in [false, true] {
        let _density = density(touch);
        for side in [1.0, -1.0] {
            let mut part = sketch();
            draw(&mut part, "line", &[(15.0, -10.0), (45.0, -10.0)]);
            constrain(&mut part, "horizontal", &[(38.0, -10.0)]);
            part.msg("constraint:dimension");
            part.click_sketch(35.0, -10.0);
            part.click_sketch(32.0, 3.0f64.mul_add(side, -10.0));
            part.msg("dimval:30");
            part.msg("dimcommit");
            part.msg("escape");
            let value = part
                .ui_text("30 mm")
                .unwrap_or_else(|| panic!("no dimension: {:?}", part.notice()));
            let row = row(&part, "Line 1");
            assert_eq!(row.len(), 1);
            assert!(
                !row[0].plate().intersects(&value),
                "{row:?} covers {value:?}"
            );
            let line = part.sketch_on_screen(30.0, -10.0);
            assert!(
                (row[0].at.y - line.y).abs() < 30.0,
                "{row:?} is far from its line"
            );
        }
    }
}

#[test]
fn a_row_stays_as_the_cursor_moves_along_it() {
    let _density = density(false);
    let mut part = sketch();
    lines(&mut part, 20.0, 30.0);
    let row = row(&part, "Line 1");
    toggle(&mut part, SHOW_ALL);
    let idle = part.sketch_on_screen(0.0, 0.0);
    part.ui_move(idle);
    assert_eq!(glyphs(&part), [], "hidden while nothing is hovered");
    let (sin, cos) = 20.0f64.to_radians().sin_cos();
    part.ui_move(part.sketch_on_screen(-sin * 9.0, cos * 9.0));
    for i in 0..=10u8 {
        let t = f32::from(i) / 10.0;
        let at = row[0].at + (row[1].at - row[0].at) * t;
        part.ui_move(at);
        assert_eq!(self::row(&part, "Line 1"), row, "with the cursor at {at}");
    }
}

#[test]
fn a_press_on_a_line_takes_the_line_not_its_glyphs() {
    for touch in [false, true] {
        let _density = density(touch);
        for angle in [0.0, 20.0, 45.0, 90.0] {
            let mut part = sketch();
            // Clear of the Sketch dialog, which reaches over the middle of the window.
            part.frame_sketch(Point2D::new(-25.0, 0.0), PX_PER_MM);
            lines(&mut part, angle, 30.0);
            let (sin, cos) = angle.to_radians().sin_cos();
            part.ui_click(part.sketch_on_screen(-sin * 9.0, cos * 9.0));
            assert!(
                part.ui_text("30 mm  +").is_some(),
                "the line at {angle} degrees is not selected, touch {touch}"
            );
        }
    }
}

/// Squares of 10 mm side, 18 mm apart, at the zoom a new sketch opens with.
fn grid() -> WorkspaceHarness {
    let mut part = sketch();
    part.frame_sketch(Point2D::new(0.0, 0.0), 4.0);
    for (column, row) in grid_cells() {
        draw(
            &mut part,
            "rect",
            &[(column, row), (column + 10.0, row + 10.0)],
        );
    }
    part
}

/// The lower left corners of the squares of [`grid`], right of the Sketch dialog.
fn grid_cells() -> impl Iterator<Item = (f64, f64)> {
    (0..9).map(|i| {
        (
            18.0f64.mul_add(f64::from(i % 3), 20.0),
            18.0f64.mul_add(-f64::from(i / 3), 14.0),
        )
    })
}

/// The middles of the sides of the squares of [`grid`].
fn grid_sides() -> Vec<(f64, f64)> {
    grid_cells()
        .flat_map(|(x, y)| {
            [
                (x + 5.0, y),
                (x + 10.0, y + 5.0),
                (x + 5.0, y + 10.0),
                (x, y + 5.0),
            ]
        })
        .collect()
}

#[test]
fn a_hovered_line_among_many_shows_its_glyph_beside_it_and_a_click_there_takes_it() {
    let _density = density(false);
    let mut part = grid();
    toggle(&mut part, SHOW_ALL);
    for (x, y) in grid_sides() {
        let side = part.sketch_on_screen(x, y);
        part.ui_move(side);
        let shown = glyphs(&part);
        assert_eq!(shown.len(), 1, "at {x} {y}: {shown:?}");
        let glyph = &shown[0];
        assert!(
            glyph.at.distance(side) <= 24.0,
            "{glyph:?} is far from {side}"
        );
        for i in 1..=4u8 {
            part.ui_move(side + (glyph.at - side) * (f32::from(i) / 4.0));
        }
        assert_eq!(glyphs(&part), shown, "with the cursor on it");
        part.ui_click(glyph.at);
        let selected: Vec<Glyph> = glyphs(&part).into_iter().filter(|g| g.selected).collect();
        assert_eq!(selected.len(), 1, "{selected:?}");
        assert_eq!(selected[0].beside, glyph.beside);
        part.msg("escape");
        part.msg("escape");
    }
}

#[test]
fn glyphs_keep_their_places_whichever_others_show() {
    for touch in [false, true] {
        let _density = density(touch);
        let mut part = grid();
        let all = glyphs(&part);
        assert_eq!(all.len(), 36);
        toggle(&mut part, SHOW_ALL);
        for (x, y) in grid_sides() {
            part.move_to(part.sketch_on_screen(x, y));
            for glyph in glyphs(&part) {
                assert!(all.contains(&glyph), "{glyph:?} moved");
            }
        }
    }
}

#[test]
fn the_icons_inside_a_small_square_stand_apart() {
    let _density = density(false);
    let part = grid();
    let icon = |glyph: &Glyph| {
        let (width, height) = if glyph.what.starts_with("Vertical") {
            (6.0, 16.0)
        } else {
            (16.0, 6.0)
        };
        let corner = Point::new(glyph.at.x - width / 2.0, glyph.at.y - height / 2.0);
        Rectangle::new(corner, Size::new(width, height))
    };
    let shown = glyphs(&part);
    for (i, a) in shown.iter().enumerate() {
        for b in &shown[..i] {
            assert!(!icon(a).intersects(&icon(b)), "{a:?} touches {b:?}");
        }
    }
}

#[test]
fn a_press_among_overlapping_glyphs_takes_the_one_drawn_there() {
    for touch in [false, true] {
        let _density = density(touch);
        let mut part = grid();
        for glyph in glyphs(&part) {
            let drawn = drawn_at(&part, glyph.at).expect("a glyph lies there");
            if touch {
                part.ui_tap(glyph.at);
            } else {
                part.ui_click(glyph.at);
            }
            let selected: Vec<Glyph> = glyphs(&part).into_iter().filter(|g| g.selected).collect();
            assert_eq!(selected.len(), 1, "{selected:?}");
            assert_eq!(selected[0].beside, drawn.beside, "touch {touch}");
            part.msg("escape");
        }
    }
}

/// The glyph drawn on top at `at`, the last one listed there.
fn drawn_at(part: &WorkspaceHarness, at: Point) -> Option<Glyph> {
    glyphs(part)
        .into_iter()
        .rfind(|glyph| glyph.plate().contains(at))
}

#[test]
fn a_line_under_the_cursor_brings_its_glyph_above_the_others_and_a_click_takes_the_one_drawn() {
    let _density = density(false);
    let mut part = grid();
    part.frame_sketch(Point2D::new(-30.0, 0.0), 2.5);
    let mut raised = 0;
    for (x, y) in grid_sides() {
        let side = part.sketch_on_screen(x, y);
        part.ui_move(side);
        let top = glyphs(&part).pop().expect("all glyphs show");
        if drawn_at(&part, side).is_none() {
            raised += 1;
            assert!(
                top.at.distance(side) <= 24.0,
                "{top:?} is not beside {side}"
            );
        }
        for i in 1..=4u8 {
            part.ui_move(side + (top.at - side) * (f32::from(i) / 4.0));
        }
        let drawn = drawn_at(&part, top.at).expect("a glyph lies there");
        assert!(
            !part.view_state().inbox.highlighted.is_empty(),
            "the line of {drawn:?} is not lit"
        );
        part.ui_click(top.at);
        let selected: Vec<Glyph> = glyphs(&part).into_iter().filter(|g| g.selected).collect();
        assert_eq!(selected.len(), 1, "{selected:?}");
        assert_eq!(selected[0].beside, drawn.beside);
        part.msg("escape");
        part.msg("escape");
    }
    assert!(raised > 12, "only {raised} lines are free of glyphs");
}

#[test]
fn the_delete_button_stays_as_the_cursor_moves_to_it() {
    let _density = density(false);
    let mut part = sketch();
    lines(&mut part, 0.0, 30.0);
    toggle(&mut part, SHOW_ALL);
    part.ui_move(part.sketch_on_screen(0.0, 9.0));
    let row = row(&part, "Line 1");
    assert_eq!(row.len(), 2);
    part.ui_move(row[0].at);
    part.ui_click(row[0].at);
    let button = Point::new(row[1].at.x + 28.0, row[1].at.y);
    for i in 0..=20u8 {
        let at = row[0].at + (button - row[0].at) * (f32::from(i) / 20.0);
        part.ui_move(at);
        assert_eq!(
            self::row(&part, "Line 1").len(),
            2,
            "with the cursor at {at}"
        );
    }
    part.ui_click(button);
    part.ui_move(part.sketch_on_screen(0.0, 9.0));
    let left = self::row(&part, "Line 1");
    assert_eq!(left.len(), 1, "the button deleted nothing");
    assert_eq!(left[0].what, row[1].what, "the other constraint is left");
}

#[test]
fn the_glyph_of_an_axis_keeps_off_the_other_axis() {
    for touch in [false, true] {
        let _density = density(touch);
        let mut part = sketch();
        draw(&mut part, "line", &[(12.0, -14.0), (34.0, -18.0)]);
        draw(&mut part, "line", &[(12.0, -24.0), (34.0, -28.0)]);
        constrain(&mut part, "parallel", &[(23.0, -16.0), (30.0, 0.0)]);
        constrain(&mut part, "perpendicular", &[(23.0, -26.0), (0.0, -30.0)]);
        for axis in ["X axis", "Y axis"] {
            let row = row(&part, axis);
            assert_eq!(row.len(), 1, "{axis}");
            let axes = (-400..=400).map(f64::from);
            let axes = axes.flat_map(|i| [(i / 10.0, 0.0), (0.0, i / 10.0)]);
            let gap = gap(&part, row[0].plate(), axes);
            assert!(gap >= 8.0, "{:?} is {gap} px from an axis", row[0]);
        }
    }
}

#[test]
fn rows_of_a_narrow_slot_take_the_side_away_from_its_center_line() {
    let _density = density(false);
    let mut part = sketch();
    part.frame_sketch(Point2D::new(0.0, 0.0), 4.0);
    let lines = [6.0, 0.0, -6.0].map(|y| [(-10.0, y), (30.0, y)]);
    for line in &lines {
        draw(&mut part, "line", line);
        constrain(&mut part, "horizontal", &[(10.0, line[0].1)]);
    }
    for i in 1..=3 {
        let row = row(&part, &format!("Line {i}"));
        assert_eq!(row.len(), 1);
        let gap = gap(&part, row[0].plate(), lines.iter().flat_map(|l| along(*l)));
        assert!(gap >= 2.5, "{:?} is {gap} px from a line", row[0]);
    }
    let (top, bottom) = (row(&part, "Line 1")[0].at.y, row(&part, "Line 3")[0].at.y);
    assert!(
        top < part.sketch_on_screen(0.0, 6.0).y,
        "inside the slot at {top}"
    );
    assert!(
        bottom > part.sketch_on_screen(0.0, -6.0).y,
        "inside the slot at {bottom}"
    );
}

#[test]
fn a_row_stays_on_its_side_of_the_line_at_every_zoom() {
    for touch in [false, true] {
        let _density = density(touch);
        let mut part = crowded();
        let elements: Vec<String> = glyphs(&part).into_iter().map(|g| g.beside).collect();
        let sides = |part: &WorkspaceHarness| -> Vec<(bool, bool)> {
            let shown = glyphs(part);
            let ends = |a: (f64, f64), b: (f64, f64)| {
                let (a, b) = (
                    part.sketch_on_screen(a.0, a.1),
                    part.sketch_on_screen(b.0, b.1),
                );
                move |at: Point| {
                    (b.x - a.x).mul_add(at.y - a.y, -((b.y - a.y) * (at.x - a.x))) > 0.0
                }
            };
            let first = ends((10.0, -30.0), (28.0, -18.0));
            let second = ends((10.0, -24.0), (29.0, -11.0));
            shown
                .iter()
                .filter(|g| g.beside == "Line 9" || g.beside == "Line 10")
                .map(|g| (first(g.at), second(g.at)))
                .collect()
        };
        part.frame_sketch(Point2D::new(0.0, -10.0), 14.0);
        let start = sides(&part);
        assert_eq!(start.len(), 4);
        let mut scale = 14.0;
        while scale > 4.0 {
            scale *= 0.97;
            part.frame_sketch(Point2D::new(0.0, -10.0), scale);
            assert_eq!(sides(&part), start, "at {scale} px per mm, touch {touch}");
            let now: Vec<String> = glyphs(&part).into_iter().map(|g| g.beside).collect();
            assert_eq!(now, elements);
        }
    }
}

#[test]
fn the_rows_of_a_slot_stay_on_their_sides_at_every_zoom() {
    let _density = density(false);
    let mut part = sketch();
    let heights = [6.0, 0.0, -6.0];
    for y in heights {
        draw(&mut part, "line", &[(-10.0, y), (30.0, y)]);
        constrain(&mut part, "horizontal", &[(10.0, y)]);
    }
    let mut scale = 14.0;
    while scale > 2.5 {
        part.frame_sketch(Point2D::new(-10.0, 0.0), scale);
        let above = heights.map(|y| {
            let line = part.sketch_on_screen(10.0, y);
            let glyph = glyphs(&part)
                .into_iter()
                .find(|g| g.beside == format!("Line {}", 2.0 - y / 6.0));
            glyph.expect("the line's glyph shows").at.y < line.y
        });
        assert_eq!(above, [true, true, false], "at {scale} px per mm");
        scale *= 0.95;
    }
}

#[test]
fn a_glyph_beside_a_point_keeps_off_its_curve_and_that_curves_row() {
    for touch in [false, true] {
        let _density = density(touch);
        let mut part = sketch();
        let line = [(-15.0, 0.0), (15.0, 0.0)];
        draw(&mut part, "line", &line);
        constrain(&mut part, "horizontal", &[(8.0, 0.0)]);
        draw(&mut part, "point", &[(3.0, 14.0)]);
        constrain(&mut part, "midpoint", &[(3.0, 14.0), (8.0, 0.0)]);
        let shown = glyphs(&part);
        assert_eq!(shown.len(), 2, "{shown:?}");
        let point = shown.iter().find(|g| g.beside.starts_with("Point"));
        let point = point.expect("the midpoint shows beside its point");
        // The constraint moved the line onto the point as well.
        let ends = [1, 2].map(|i| point_at(&part, i));
        let gap = gap(&part, point.plate(), along(ends));
        assert!(gap >= 5.0, "{point:?} is {gap} px from the line");
        assert!(!shown[0].plate().intersects(&shown[1].plate()), "{shown:?}");
    }
}

#[test]
fn glyphs_of_two_points_at_one_place_share_a_row() {
    for touch in [false, true] {
        let _density = density(touch);
        let mut part = sketch();
        draw(&mut part, "line", &[(-11.0, 0.0), (19.0, 0.0)]);
        draw(&mut part, "line", &[(4.0, 0.0), (4.0, 20.0)]);
        constrain(&mut part, "midpoint", &[(4.0, 0.0), (-6.0, 0.0)]);
        draw(&mut part, "point", &[(12.0, 8.0)]);
        constrain(&mut part, "midpoint", &[(12.0, 8.0), (-6.0, 0.0)]);
        let shown = glyphs(&part);
        assert_eq!(shown.len(), 2, "{shown:?}");
        assert_ne!(shown[0].beside, shown[1].beside);
        assert!(!shown[0].plate().intersects(&shown[1].plate()), "{shown:?}");
    }
}

#[test]
fn a_glyph_beside_a_midpoint_keeps_its_side_while_zooming_and_panning() {
    let _density = density(false);
    let mut part = sketch();
    // Right of the Sketch dialog, which would take the clicks.
    let shown = |k: u8| {
        let (zoom, pan) = (1.004f64.powi(k.into()), f64::from(k) * 0.013);
        (Point2D::new(-15.0 + pan, 24.0 - pan), 6.0 * zoom)
    };
    let (center, scale) = shown(0);
    part.frame_sketch(center, scale);
    // Lines in common directions and just beside them, those on either side of one agreeing.
    let angles = [0.0, 22.5, 30.0, 45.0, 60.0, 90.0, 120.0, 135.0, 150.0];
    let nudges = [-0.05, 0.0, 0.05];
    let mut middles = vec![];
    for (column, angle) in angles.into_iter().enumerate() {
        for (row, nudge) in nudges.into_iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let (x, y) = (column as f64 * 11.0 - 15.0, row as f64 * 24.0);
            let (sin, cos) = f64::to_radians(angle + nudge).sin_cos();
            let end = |t: f64| (t.mul_add(cos, x), t.mul_add(sin, y));
            draw(&mut part, "line", &[end(-5.0), end(5.0)]);
            draw(&mut part, "point", &[(x, y)]);
            constrain(&mut part, "midpoint", &[(x, y), end(2.5)]);
            middles.push((angle, nudge, x, y));
        }
    }
    let sides = |part: &WorkspaceHarness| -> Vec<(bool, bool)> {
        let glyphs = glyphs(part);
        assert_eq!(glyphs.len(), middles.len(), "{:?}", part.notice());
        middles
            .iter()
            .enumerate()
            .map(|(line, (_, _, x, y))| {
                // Each line comes with its two ends before its point.
                let name = format!("Point {}", 3 * line + 3);
                let glyph = glyphs.iter().find(|g| g.beside == name);
                let glyph = glyph.unwrap_or_else(|| panic!("no glyph beside {name}"));
                let from = part.sketch_on_screen(*x, *y);
                assert!(glyph.at.distance(from) < 40.0, "{glyph:?} of {from}");
                (glyph.at.x > from.x, glyph.at.y > from.y)
            })
            .collect()
    };
    let first = sides(&part);
    for (sides, middles) in first.chunks(3).zip(middles.chunks(3)) {
        assert!(
            sides.iter().all(|s| *s == sides[0]),
            "{sides:?} {middles:?}"
        );
    }
    for k in 1..=150 {
        let (center, scale) = shown(k);
        part.frame_sketch(center, scale);
        for ((now, first), middle) in sides(&part).iter().zip(&first).zip(&middles) {
            assert_eq!(now, first, "step {k}, {middle:?}");
        }
    }
}

#[test]
fn a_glyph_beside_a_point_on_top_of_a_circle_keeps_its_side_while_zooming() {
    let _density = density(false);
    let mut part = sketch();
    draw(&mut part, "circle", &[(20.0, 0.0), (28.0, 0.0)]);
    draw(&mut part, "point", &[(20.0, 8.0)]);
    constrain(&mut part, "coincident", &[(20.0, 8.0), (12.0, 0.0)]);
    let side = |part: &WorkspaceHarness| {
        let shown = glyphs(part);
        assert_eq!(shown.len(), 1, "{shown:?} {:?}", part.notice());
        let from = part.sketch_on_screen(20.0, 8.0);
        assert!(shown[0].at.distance(from) < 40.0, "{shown:?} of {from}");
        (shown[0].at.x > from.x, shown[0].at.y > from.y)
    };
    let first = side(&part);
    for k in 1..=150 {
        let k = f64::from(k);
        part.frame_sketch(Point2D::new(k * 0.013, k * 0.007), PX_PER_MM + k * 0.021);
        assert_eq!(side(&part), first, "step {k}");
    }
}

#[test]
fn a_glyph_beside_a_midpoint_keeps_off_the_row_of_a_short_line_at_any_angle() {
    for touch in [false, true] {
        let _density = density(touch);
        for angle in [0.0, 30.0, 45.0, 90.0, 135.0, 150.0] {
            let mut part = sketch();
            let [line, _] = lines(&mut part, angle, 14.0);
            let at = |t: f64| {
                let [a, b] = line;
                ((b.0 - a.0).mul_add(t, a.0), (b.1 - a.1).mul_add(t, a.1))
            };
            draw(&mut part, "point", &[at(0.5)]);
            constrain(&mut part, "midpoint", &[at(0.5), at(0.2)]);
            let (points, row): (Vec<_>, Vec<_>) = glyphs(&part)
                .into_iter()
                .filter(|g| g.beside != "Line 2")
                .partition(|g| g.beside.starts_with("Point"));
            assert_eq!((points.len(), row.len()), (1, 2), "{:?}", part.notice());
            for glyph in &row {
                assert!(
                    !glyph.plate().intersects(&points[0].plate()),
                    "at {angle}, touch {touch}: {glyph:?} {points:?}"
                );
            }
        }
    }
}

#[test]
fn a_selected_glyph_lies_above_the_others() {
    let _density = density(false);
    let mut part = grid();
    let shown = glyphs(&part);
    let covered = |list: &[Glyph], at: Point| {
        let index = list.iter().position(|g| g.at == at).expect("it stays");
        (list[index + 1..].iter()).any(|over| over.plate().intersects(&list[index].plate()))
    };
    let mut raised = 0;
    for glyph in &shown {
        if drawn_at(&part, glyph.at).is_some_and(|top| top.at == glyph.at)
            && covered(&shown, glyph.at)
        {
            part.ui_click(glyph.at);
            // Off every line, whose own glyphs lie on top too.
            part.ui_move(Point::new(700.0, 20.0));
            assert!(!covered(&glyphs(&part), glyph.at), "{glyph:?}");
            part.msg("escape");
            raised += 1;
        }
    }
    assert!(raised > 0, "no glyph lies partly under another");
}

/// A horizontal line with its length as a value, and the middle of the line on screen.
fn valued() -> (WorkspaceHarness, Point) {
    let mut part = sketch();
    draw(&mut part, "line", &[(15.0, -10.0), (45.0, -10.0)]);
    constrain(&mut part, "horizontal", &[(38.0, -10.0)]);
    part.msg("constraint:dimension");
    part.click_sketch(35.0, -10.0);
    part.click_sketch(30.0, -4.0);
    part.msg("dimval:30");
    part.msg("dimcommit");
    part.msg("escape");
    let middle = part.sketch_on_screen(30.0, -10.0);
    (part, middle)
}

/// Where the value of [`valued`] shows.
fn value(part: &mut WorkspaceHarness) -> Rectangle {
    part.ui_text("30 mm")
        .unwrap_or_else(|| panic!("no value shows: {:?}", part.dump()))
}

#[test]
fn a_row_keeps_off_a_value_while_it_is_dragged_past() {
    let _density = density(false);
    let (mut part, line) = valued();
    let from = value(&mut part).center();
    part.ui_press(from);
    let mut rows = vec![];
    for step in 0..=30u8 {
        let y = f32::from(step).mul_add(-2.0, line.y);
        part.ui_move(Point::new(line.x, y));
        let value = value(&mut part);
        let glyph = row(&part, "Line 1").remove(0);
        assert!(
            !glyph.plate().intersects(&value),
            "{glyph:?} covers {value:?}"
        );
        rows.push(glyph.at);
    }
    rows.dedup();
    assert!(rows.len() > 1, "the value never reached the row: {rows:?}");
}

#[test]
fn a_tap_on_a_value_beside_a_glyph_takes_the_value() {
    let _density = density(true);
    let (mut part, line) = valued();
    let mut near = 0;
    let mut seen = vec![];
    for step in 0..30u8 {
        let y = f32::from(step).mul_add(-3.0, line.y);
        part.msg(&format!("dimdrag:0:{}:{y}", line.x));
        let value = value(&mut part);
        let at = row(&part, "Line 1")[0].at;
        seen.push((value, at));
        // Just inside the edge of the value's pill, 44 px tall under touch density.
        let pill = value.expand([12.0, 4.0]);
        let edge = Point::new(
            at.x.clamp(pill.x, pill.x + pill.width),
            at.y.clamp(pill.y, pill.y + pill.height),
        );
        if (edge.x - at.x).abs() < 21.0 && (edge.y - at.y).abs() < 21.0 {
            part.ui_tap(edge);
            let glyph = row(&part, "Line 1").remove(0);
            assert!(
                !glyph.selected,
                "a tap at {edge} on {value:?} took {glyph:?}"
            );
            near += 1;
            part.msg("escape");
        }
    }
    assert!(near > 0, "no value lay within reach of the glyph: {seen:?}");
}

#[test]
fn a_row_spreads_when_a_finger_takes_over() {
    let guard = density(false);
    let mut part = sketch();
    lines(&mut part, 0.0, 30.0);
    let mouse = row(&part, "Line 1");
    icara::density::set_forced(true);
    let touch = row(&part, "Line 1");
    drop(guard);
    assert!(
        touch[1].at.x - touch[0].at.x > mouse[1].at.x - mouse[0].at.x + 5.0,
        "{mouse:?} {touch:?}"
    );
}

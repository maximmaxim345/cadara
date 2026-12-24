//! On a phone held sideways the suggestion bar takes the lower half of the view. A value it would
//! cover shows on top of it, and the lines the view draws run to the value there.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::touch::{Event, Finger};
use iced::{Point, Rectangle, Vector};
use modeling_module::operation::sketch::{Point2D, Sketch};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::dimension_lines;
use modeling_workspace::viewport::ruler::{Measure, Ruler, OFFSET_PX};
use modeling_workspace::viewport::value_floor::ValueRoom;

/// A Part on a phone held sideways, with an open sketch shown at 4 px per mm around `center`.
fn phone_sketch(center: Point2D) -> WorkspaceHarness {
    sketch_in((844.0, 390.0), center)
}

/// A Part in a window of `width` by `height` at touch size, with an open sketch shown at 4 px per
/// mm around `center`.
fn sketch_in((width, height): (f32, f32), center: Point2D) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.resize(width, height, true);
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.frame_sketch(center, 4.0);
    part
}

fn drafted(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data.session_data.draft.as_ref();
    match &draft.expect("the sketch is open").item.operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("expected a sketch, got {other:?}"),
    }
}

fn room(part: &WorkspaceHarness) -> ValueRoom {
    ValueRoom::of(&part.view_state(), part.window())
}

fn bar_top(part: &WorkspaceHarness) -> f32 {
    room(part).bar.expect("the suggestion bar shows").y
}

/// The rulers of `measure` the view draws, each with where its value sits on its lines in the
/// window and the spot they are laid out for.
fn lines(part: &WorkspaceHarness, measure: Measure) -> Vec<(Ruler, Point, Option<Point2D>)> {
    let state = part.view_state();
    let camera = &state.view.camera;
    let frame = state
        .view
        .last_sketch_frame
        .as_ref()
        .expect("a sketch shows");
    let offset = OFFSET_PX * f64::from(camera.world_per_pixel(part.window().height));
    dimension_lines(&drafted(part), &state, (camera, frame, part.window()))
        .into_iter()
        .filter(|(ruler, ..)| ruler.measure == measure)
        .map(|(ruler, at, _)| {
            let value = ruler.layout(at, offset).1;
            let shown = part.sketch_on_screen(value.x, value.y);
            (ruler, shown, at)
        })
        .collect()
}

/// The text of the value that starts with `start`.
fn value(part: &mut WorkspaceHarness, start: &str) -> Rectangle {
    part.ui_texts()
        .into_iter()
        .find(|(text, _)| text.starts_with(start))
        .unwrap_or_else(|| panic!("no value starting with `{start}` shows"))
        .1
}

fn assert_on_line(value: Rectangle, line: Point, what: &str) {
    let gap = value.center() - line;
    assert!(
        gap.y.abs() < 4.0 && gap.x.abs() < value.width / 2.0 + 30.0,
        "{what} shows at {value:?}, its lines run to {line:?}"
    );
}

/// A finger drags out a shape of `tool` from `start` by `drag` and stays down.
fn drag(part: &mut WorkspaceHarness, tool: &str, start: Point, drag: Vector) -> Point {
    part.msg(&format!("tool:{tool}"));
    let id = Finger(1);
    part.touch(Event::FingerPressed {
        id,
        position: start,
    });
    let mut at = start;
    for step in 1..=6u8 {
        part.wait(16);
        at = start + drag * (f32::from(step) / 6.0);
        part.touch(Event::FingerMoved { id, position: at });
    }
    at
}

/// A line 40 mm long across the middle of the view, selected.
fn selected_line(part: &mut WorkspaceHarness) {
    part.msg("tool:line");
    part.click_sketch(-20.0, 0.0);
    part.click_sketch(20.0, 0.0);
    part.msg("escape");
    part.msg("escape");
    part.click_sketch(5.0, 0.0);
}

/// Clicks the length the selected line shows, which opens its field.
fn open_length(part: &mut WorkspaceHarness) {
    let length = value(part, "40 mm").center();
    part.ui_click(length);
}

#[test]
fn the_lines_of_a_dimension_under_the_bar_run_to_its_value_on_top_of_it() {
    let mut part = phone_sketch(Point2D::new(0.0, 0.0));
    selected_line(&mut part);
    open_length(&mut part);
    part.msg("dimval:40");
    part.msg("dimcommit");
    let bar = bar_top(&part);
    part.msg(&format!("dimdrag:0:500:{}", bar + 60.0));

    let shown = value(&mut part, "40 mm");
    assert!(shown.y + shown.height <= bar, "{shown:?} above {bar}");
    let (_, line, _) = lines(&part, Measure::Length).remove(0);
    assert_on_line(shown, line, "the length");
}

#[test]
fn the_lines_of_a_dimension_run_to_the_field_typing_it_on_top_of_the_bar() {
    let mut part = phone_sketch(Point2D::new(0.0, 25.0));
    selected_line(&mut part);

    open_length(&mut part);

    let texts = part.ui_field_texts();
    let typed = texts.iter().position(|text| text.starts_with("40"));
    let field = part.ui_fields()[typed.expect("a field types the length")];
    let bar = bar_top(&part);
    assert!(field.center_y() < bar, "{field:?} above {bar}");
    let (_, line, _) = lines(&part, Measure::Length).remove(0);
    assert!(
        field.contains(line),
        "the field shows at {field:?}, its lines run to {line:?}"
    );
}

#[test]
fn the_length_a_selected_line_offers_shows_on_top_of_the_bar_and_the_finish_button() {
    // The line lies under the bar, then under the Finish button right of it.
    for right in [0.0, 70.0] {
        let mut part = phone_sketch(Point2D::new(-right, 25.0));
        selected_line(&mut part);

        let shown = value(&mut part, "40 mm  +");
        let bar = bar_top(&part);
        assert!(
            shown.center_y() + 22.0 <= bar + 0.5,
            "{shown:?} above {bar}"
        );
        let (_, line, _) = lines(&part, Measure::Length).remove(0);
        assert_on_line(shown, line, "the offered length");
    }
}

#[test]
fn the_arc_of_an_angle_keeps_running_through_its_value() {
    let mut part = phone_sketch(Point2D::new(0.0, 0.0));
    let bar = bar_top(&part);
    let corner = part.sketch_on_screen(0.0, 0.0);
    let mm = |px: f32| f64::from(px) / 4.0;
    // The corner sits 30 px above the bar, a spot below its first line under it.
    let low = mm(corner.y - (bar - 30.0));
    part.msg("tool:line");
    part.click_sketch(0.0, low);
    part.click_sketch(40.0, low);
    part.msg("escape");
    part.click_sketch(0.0, low);
    part.click_sketch(30.0, low + 25.0);
    part.msg("escape");
    part.msg("escape");
    part.msg("constraint:dimension");
    part.click_sketch(35.0, low);
    part.click_sketch(24.0, low + 20.0);
    part.click_sketch(10.0, low - 15.0);
    part.msg("dimcommit");

    let shown = value(&mut part, "39").center();
    let (_, line, placed) = lines(&part, Measure::Angle).remove(0);
    let placed = placed.expect("the angle was placed by a click");
    let spot = part.sketch_on_screen(placed.x, placed.y);
    assert!(spot.y > bar, "the click at {spot:?} lies under the bar");
    assert!(
        shown.distance(line) < 6.0,
        "the value shows at {shown:?}, its arc runs through {line:?}"
    );
}

#[test]
fn a_polygon_drawn_beside_the_bar_shows_its_side_count_on_top_of_its_diameter() {
    let mut part = phone_sketch(Point2D::new(0.0, 0.0));
    let bar = bar_top(&part);

    let finger = drag(
        &mut part,
        "polygon",
        Point::new(680.0, 300.0),
        Vector::new(30.0, 40.0),
    );

    let diameter = value(&mut part, "\u{2300}");
    let sides = value(&mut part, "Sides");
    assert!(
        diameter.y + diameter.height <= bar && diameter.y < finger.y,
        "the diameter at {diameter:?} sits on the bar at {bar}"
    );
    assert!(
        (diameter.center_y() - sides.center_y() - 46.0).abs() < 2.0,
        "the side count at {sides:?} sits on top of the diameter at {diameter:?}"
    );
    let (_, line, _) = lines(&part, Measure::Diameter).remove(0);
    assert_on_line(diameter, line, "the diameter");
}

#[test]
fn a_polygon_at_the_header_keeps_its_side_count_below_it() {
    let mut part = phone_sketch(Point2D::new(0.0, 0.0));
    let ceiling = room(&part).ceiling;
    assert!(ceiling > 0.0, "the header covers the top of the view");

    // The top of the shape leaves room for the diameter alone.
    let radius = 40.0;
    let center = Point::new(600.0, ceiling + 44.0 + 12.0 + radius);
    drag(
        &mut part,
        "polygon",
        center,
        Vector::new(0.0, radius + 40.0),
    );

    let diameter = value(&mut part, "\u{2300}");
    let sides = value(&mut part, "Sides");
    assert!(
        sides.center_y() - 22.0 >= ceiling - 0.5,
        "the side count at {sides:?} stays below the header, which ends at {ceiling}"
    );
    assert!(
        (diameter.center_y() - sides.center_y() - 46.0).abs() < 2.0,
        "the diameter at {diameter:?} makes room for the side count at {sides:?}"
    );
    let (_, line, _) = lines(&part, Measure::Diameter).remove(0);
    assert_on_line(diameter, line, "the diameter");
}

/// Whether the pills around the texts of the `diameter` and of the side count on its left or on
/// top of it lie apart, 44 px high and 10 px wider on each side than their text.
fn pills_apart(diameter: Rectangle, sides: Rectangle) -> bool {
    let sides_pill = icara::text_width("Sides 6", icara::theme::TEXT_BODY) + 20.0;
    diameter.center_y() - sides.center_y() >= 43.5 || diameter.x - sides.x >= sides_pill
}

#[test]
fn a_polygon_shows_both_values_apart_between_the_header_and_the_bar_on_every_phone() {
    for (width, height) in [
        (844.0, 390.0),
        (667.0, 375.0),
        (750.0, 369.0),
        (800.0, 360.0),
    ] {
        let mut part = sketch_in((width, height), Point2D::new(0.0, 0.0));
        let ValueRoom { ceiling, .. } = room(&part);
        let bar = bar_top(&part);

        drag(
            &mut part,
            "polygon",
            Point::new(width - 160.0, height - 90.0),
            Vector::new(30.0, 40.0),
        );

        let window = format!("{width} x {height}, header to {ceiling}, bar from {bar}");
        let diameter = value(&mut part, "\u{2300}");
        let sides = value(&mut part, "Sides");
        assert!(
            pills_apart(diameter, sides),
            "{diameter:?} and {sides:?} in {window}"
        );
        for shown in [diameter, sides] {
            let (top, bottom) = (shown.center_y() - 22.0, shown.center_y() + 22.0);
            assert!(bottom <= bar + 0.5, "{shown:?} in {window}");
            assert!(
                top >= ceiling.min(bar - 44.0) - 0.5,
                "{shown:?} in {window}"
            );
        }
        let (_, line, _) = lines(&part, Measure::Diameter).remove(0);
        assert_on_line(diameter, line, "the diameter");
    }
}

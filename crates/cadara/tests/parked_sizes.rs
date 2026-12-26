//! After a finger's tap placed the first point of a shape, its sizes wait on the suggestion bar,
//! where they take no tap meant for the next corner.
#![cfg(debug_driver)]

#[path = "common/player.rs"]
mod player;

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use iced::{Point, Rectangle};
use player::{serial, Player, PHONE};

/// How far from the first point the next corner of a short line may land.
const REACH: f32 = 70.0;

/// A Part with an open sketch and `tool` holding a first point tapped at the sketch point `x`, `y`.
fn tapped(tool: &str, x: f64, y: f64) -> (WorkspaceHarness, Point) {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg(&format!("tool:{tool}"));
    icara::pointer::note_kind(icara::pointer::Kind::Touch);
    part.click_sketch(x, y);
    let first = part.sketch_on_screen(x, y);
    (part, first)
}

fn shown(part: &mut WorkspaceHarness, text: &str) -> Rectangle {
    part.ui_text(text)
        .unwrap_or_else(|| panic!("the size `{text}` shows"))
}

#[test]
fn the_sizes_keep_clear_of_the_next_corner() {
    for (tool, sizes) in [
        ("line", &["Length 0 mm"][..]),
        ("rect", &["Width 0 mm", "Height 0 mm"]),
        ("circle", &["\u{2300} 0 mm"]),
        ("polygon", &["\u{2300} 0 mm", "Sides 6"]),
    ] {
        let (mut part, first) = tapped(tool, 0.0, 0.0);
        for size in sizes {
            let at = shown(&mut part, size);
            assert!(
                at.distance(first) > REACH,
                "`{size}` at {at:?} is clear of {first:?}"
            );
        }
    }
}

#[test]
fn the_sizes_change_ends_when_the_first_point_lies_under_them() {
    let (mut part, _) = tapped("line", 0.0, 0.0);
    let left = shown(&mut part, "Length 0 mm");
    let above_left = Point::new(left.center_x(), left.y - 20.0);
    let origin = part.sketch_on_screen(0.0, 0.0);
    let one = part.sketch_on_screen(1.0, 0.0).x - origin.x;
    let mm = |px: f32| f64::from(px / one);

    let (mut part, first) = tapped(
        "line",
        mm(above_left.x - origin.x),
        mm(origin.y - above_left.y),
    );
    let right = shown(&mut part, "Length 0 mm");
    assert!(right.x > left.x);
    assert!(right.distance(first) > REACH);
}

#[test]
fn a_tap_on_a_waiting_size_types_it() {
    let (mut part, _) = tapped("line", 0.0, 0.0);
    let at = shown(&mut part, "Length 0 mm").center();
    part.ui_tap(at);
    part.ui_type("40");
    part.ui_key("Enter");
    let drawn = |part: &WorkspaceHarness| {
        let dump = part.dump();
        let line = dump
            .into_iter()
            .find(|line| line.starts_with("debug dump draft:"))
            .expect("the sketch is open");
        line.contains("\"Sketch 1\", 1, 0")
    };
    assert!(!drawn(&part), "the line has no direction yet");
    part.click_sketch(20.0, 0.0);
    assert!(drawn(&part), "a tap gives it one");
}

#[test]
fn a_mouse_keeps_the_size_beside_its_first_point() {
    let (mut part, first) = tapped("line", 0.0, 0.0);
    icara::pointer::note_kind(icara::pointer::Kind::Mouse);
    let at = shown(&mut part, "0 mm");
    assert!(at.distance(first) < REACH);
}

#[test]
fn the_sizes_lie_below_the_card_of_a_lesson() {
    let _serial = serial();
    let mut player = Player::started(PHONE);
    player.start_sketch();
    player.press_named("Rect");
    let corner = Point::new(90.0, 520.0);
    player.press(corner);
    let text = player.shell.lesson_text().expect("the lesson goes on");
    assert!(text.contains("Tap Width, type 60"), "{text}");
    let card = player.shell.lesson_card().expect("the lesson goes on");
    for size in ["Width 0 mm", "Height 0 mm"] {
        let at = player.shell.text_bounds(size).expect("the size shows");
        assert!(at.y > card.y + card.height, "`{size}` at {at:?}, {card:?}");
        assert!(at.distance(corner) > REACH, "`{size}` at {at:?}");
    }
}

/// The bar has one line for what a tool waits for, and cuts what is longer.
#[test]
fn what_a_sketch_tool_waits_for_fits_the_bar_of_a_phone() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(375.0, 667.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    icara::pointer::note_kind(icara::pointer::Kind::Touch);
    for tool in [
        "line", "rect", "circle", "arc", "slot", "spline", "text", "point", "trim", "extend",
        "project",
    ] {
        shell.workspace_msg(&format!("tool:{tool}"));
        shell.settle_page();
        let texts = shell.texts();
        let line = texts.iter().find(|text| text.contains(": Tap "));
        let line = line.unwrap_or_else(|| panic!("{tool} says what to tap: {texts:?}"));
        let room = shell.text_bounds(line).expect("it shows").width + 1.0;
        let width = icara::text_width(line, icara::theme::TEXT_SMALL);
        assert!(width < room, "`{line}` is {width} px wide in {room} px");
    }
}

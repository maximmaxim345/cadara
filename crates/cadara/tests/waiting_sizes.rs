//! Typing the sizes of a new shape one after the other with a finger on a phone: they keep
//! waiting in their row above the tools, so a tap on the next one never draws a corner.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use iced::touch::{Event, Finger};
use iced::{Point, Rectangle};

const WIDTH: f32 = 390.0;
const HEIGHT: f32 = 844.0;
/// What the system keyboard of a phone leaves of the window.
const ABOVE_KEYBOARD: f32 = 500.0;

/// The tools with the first size typed and the next one waiting, as their pills read.
const TWO_SIZES: [(&str, &str, &str); 2] = [
    ("rect", "Width 0 mm", "Height 0 mm"),
    ("polygon", "\u{2300} 0 mm", "Sides 6"),
];

/// Taps the view at `position`, the finger lifting some frames after it touched.
fn tap_view(shell: &mut ShellHarness, position: Point) {
    let id = Finger(1);
    shell.finger(Event::FingerPressed { id, position });
    assert!(shell.comes_to_rest());
    shell.finger(Event::FingerLifted { id, position });
}

/// A phone with an open sketch, after a tap placed the first point of `tool`.
fn started(tool: &str) -> ShellHarness {
    started_at(tool, (WIDTH, HEIGHT), Point::new(150.0, 330.0))
}

/// A window of `size` with an open sketch, after a tap at `first` placed the first point of `tool`.
fn started_at(tool: &str, size: (f32, f32), first: Point) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(size.0, size.1);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell.settle_builds();
    shell.workspace_msg(&format!("tool:{tool}"));
    assert!(shell.comes_to_rest());
    tap_view(&mut shell, first);
    assert!(shell.comes_to_rest());
    shell
}

fn shown(shell: &ShellHarness, text: &str) -> Rectangle {
    shell
        .text_bounds(text)
        .unwrap_or_else(|| panic!("`{text}` shows"))
}

/// Taps the size reading `first`, opens the system keyboard for it if `keyboard` and types 40.
fn type_first(shell: &mut ShellHarness, first: &str, keyboard: bool) {
    shell.tap_at(shown(shell, first).center());
    if keyboard {
        shell.resize(WIDTH, ABOVE_KEYBOARD);
        assert!(shell.comes_to_rest());
    }
    shell.key("4");
    shell.key("0");
}

fn line(shell: &ShellHarness, start: &str) -> String {
    shell
        .dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("the dump has a line `{start}`"))
}

/// Whether the shape was placed, as the one undo step of the sketch.
fn placed(shell: &ShellHarness) -> bool {
    line(shell, "debug dump draft:").contains("\"Sketch 1\", 1, 0")
}

#[test]
fn a_tap_on_the_next_size_types_it_and_draws_no_corner() {
    for (tool, first, next) in TWO_SIZES {
        for keyboard in [false, true] {
            let mut shell = started(tool);
            let before = shown(&shell, next);
            type_first(&mut shell, first, keyboard);

            let after = shown(&shell, next);
            if !keyboard {
                assert!(
                    (after.y - before.y).abs() < 1.0,
                    "{tool}: `{next}` moved from {before:?} to {after:?}"
                );
            }
            shell.tap_at(after.center());

            assert!(!placed(&shell), "{tool}, keyboard {keyboard}: no corner");
            let sizes = line(&shell, "debug dump drawsize:");
            assert!(sizes.contains("target=1 text=Some"), "{tool}: {sizes}");
            assert!(sizes.contains("=40.000 typed"), "{tool}: {sizes}");
        }
    }
}

#[test]
fn a_tap_beside_the_row_places_the_corner() {
    for (tool, first) in [
        ("line", "Length 0 mm"),
        ("rect", "Width 0 mm"),
        ("polygon", "\u{2300} 0 mm"),
    ] {
        for keyboard in [false, true] {
            let mut shell = started(tool);
            type_first(&mut shell, first, keyboard);

            tap_view(&mut shell, Point::new(230.0, 120.0));

            assert!(placed(&shell), "{tool}, keyboard {keyboard}");
        }
    }
}

#[test]
fn the_length_of_a_line_stays_in_the_row_while_it_is_typed() {
    for keyboard in [false, true] {
        let mut shell = started("line");
        shell.tap_at(shown(&shell, "Length 0 mm").center());
        if keyboard {
            shell.resize(WIDTH, ABOVE_KEYBOARD);
            assert!(shell.comes_to_rest());
        }
        let field = shown(&shell, "Length");
        shell.key("4");
        shell.key("0");

        assert_eq!(shown(&shell, "Length"), field);
        assert!(!placed(&shell));
        shell.key("Enter");
        assert!(!placed(&shell), "the line has no direction yet");
        tap_view(&mut shell, Point::new(230.0, 120.0));
        assert!(placed(&shell), "the tap draws the line");
    }
}

#[test]
fn both_sizes_wait_in_the_row_until_enter_places_the_shape() {
    let mut shell = started("rect");
    type_first(&mut shell, "Width 0 mm", true);
    let row = shown(&shell, "Height 0 mm").center();
    shell.tap_at(row);
    shell.key("3");

    let width = shown(&shell, "Width 40 mm");
    assert!((width.center_y() - row.y).abs() < 1.0, "{width:?}");
    shell.tap_at(width.center());
    assert!(!placed(&shell));
    assert!(line(&shell, "debug dump drawsize:").contains("target=0 text=Some"));

    shell.key("Enter");
    assert!(placed(&shell));
}

/// Where the row of a new rectangle sits.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    Left,
    Right,
    UnderSketchBox,
}

fn place(shell: &ShellHarness) -> Place {
    let (width, sketch) = (shown(shell, "Width 0 mm"), shown(shell, "Sketch 1"));
    assert!(
        width.y > sketch.y + sketch.height,
        "{width:?} on {sketch:?}"
    );
    if width.y < sketch.y + 80.0 {
        Place::UnderSketchBox
    } else if width.x < 100.0 {
        Place::Left
    } else {
        Place::Right
    }
}

#[test]
fn the_row_takes_the_first_place_clear_of_the_first_point() {
    for (size, points) in [
        (
            (390.0, 844.0),
            [
                ((150.0, 330.0), Place::Left),
                ((24.0, 470.0), Place::Right),
                ((200.0, 550.0), Place::UnderSketchBox),
            ],
        ),
        (
            (390.0, 500.0),
            [
                ((200.0, 80.0), Place::Left),
                ((24.0, 150.0), Place::Right),
                ((168.0, 195.0), Place::UnderSketchBox),
            ],
        ),
        (
            (844.0, 200.0),
            [
                ((620.0, 60.0), Place::UnderSketchBox),
                ((700.0, 110.0), Place::UnderSketchBox),
                ((200.0, 120.0), Place::UnderSketchBox),
            ],
        ),
    ] {
        for ((x, y), expected) in points {
            let shell = started_at("rect", size, Point::new(x, y));
            assert_eq!(place(&shell), expected, "({x}, {y}) in {size:?}");
        }
    }
}

#[test]
fn the_row_stays_while_a_finger_is_down_and_the_keyboard_closes() {
    let mut shell = started("rect");
    type_first(&mut shell, "Width 0 mm", true);
    let height = shown(&shell, "Height 0 mm");
    let (id, position) = (Finger(1), height.center());

    shell.finger(Event::FingerPressed { id, position });
    shell.resize(WIDTH, HEIGHT);
    assert_eq!(shown(&shell, "Height 0 mm"), height);

    shell.finger(Event::FingerLifted { id, position });
    shell.resize(WIDTH, HEIGHT);
    assert!(shown(&shell, "Height 0 mm").y > height.y + 100.0);
    assert!(!placed(&shell));
}

#[test]
fn the_row_goes_below_the_open_menu_of_the_sketch_box() {
    let mut shell = started_at("rect", (WIDTH, HEIGHT), Point::new(200.0, 550.0));
    assert_eq!(place(&shell), Place::UnderSketchBox);

    assert!(shell.msg_at_rest("chip:open"));
    let menu = shown(&shell, "Cancel sketch");
    let row = shown(&shell, "Width 0 mm");
    assert!(row.y > menu.y + menu.height, "{row:?} below {menu:?}");

    shell.msg("chip:close");
    assert!(shell.comes_to_rest());
    assert_eq!(place(&shell), Place::UnderSketchBox);
}

#[test]
fn a_menu_that_leaves_no_room_hides_the_row_until_it_closes() {
    let first = Point::new(168.0, 195.0);
    let mut shell = started_at("rect", (WIDTH, ABOVE_KEYBOARD), first);
    assert!(shell.msg_at_rest("chip:open"));
    assert!(!shell.shows_text("Width 0 mm"));

    shell.msg("chip:close");
    assert!(shell.comes_to_rest());
    assert!(shell.shows_text("Width 0 mm"));
}

/// The open sketch as the dump counts it, which changes with each line.
fn lines_drawn(shell: &ShellHarness) -> String {
    line(shell, "debug dump draft:")
}

#[test]
fn the_length_of_the_next_line_of_a_chain_takes_typing() {
    let mut shell = started("line");
    tap_view(&mut shell, Point::new(150.0, 200.0));
    assert!(shell.comes_to_rest());
    let before = lines_drawn(&shell);

    let at = shown(&shell, "Length 0 mm").center();
    shell.tap_at(at);
    assert!(shell.comes_to_rest());
    shell.key("4");
    shell.key("0");

    let sizes = line(&shell, "debug dump drawsize:");
    assert!(
        sizes.contains("40\") sizes=[Length=40.000 typed"),
        "{sizes}"
    );
    assert_eq!(lines_drawn(&shell), before, "nothing is placed yet");
}

#[test]
fn a_length_typed_before_a_direction_waits_for_a_tap() {
    let mut shell = started("line");
    // The first line ends beside the point the tap was aimed at.
    tap_view(&mut shell, Point::new(153.0, 200.0));
    assert!(shell.comes_to_rest());
    let before = lines_drawn(&shell);
    type_first(&mut shell, "Length 0 mm", false);

    shell.key("Enter");

    assert_eq!(lines_drawn(&shell), before, "no line without a direction");
    let bar = line(&shell, "debug dump suggestions:");
    assert!(bar.contains("Tap where the line goes"), "{bar}");
    let sizes = line(&shell, "debug dump drawsize:");
    assert!(sizes.contains("text=None"), "the keyboard closes: {sizes}");
    assert!(sizes.contains("Length=40.000 typed"), "{sizes}");

    tap_view(&mut shell, Point::new(260.0, 206.0));
    assert_ne!(lines_drawn(&shell), before, "the tap gives the direction");
}

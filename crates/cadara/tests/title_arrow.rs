//! The arrow beside the document's name, which says that the title box opens a menu.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use icara::theme::{DIMMED_INK, INK};
use icara::Icon;
use iced::mouse::Cursor;
use iced::{Point, Rectangle};

/// Too long for one line beside the arrow, short enough for one across the whole box.
const LONG: &str = "Mounting plate for the left pump";
/// Where the arrow starts in the title box of a wide window.
const ARROW: f32 = 286.0;

/// A place in the view, far from the title box.
const AWAY: Point = Point::new(900.0, 700.0);

/// A Part named `name` in a window of `width` by `height`, with where its name lies in the title box.
fn part(name: &str, width: f32, height: f32) -> (ShellHarness, Rectangle) {
    let mut shell = ShellHarness::new();
    shell.resize(width, height);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("docrename");
    shell.msg(&format!("docname:{}", name.replace(' ', "_")));
    shell.msg("doccommit");
    shell.settle();
    let place = shell.top_text_bounds(name).expect("the title box shows it");
    assert!(place.y > 50.0, "the title box, not the tab, at {place:?}");
    (shell, place)
}

/// The shade of each pixel in `area` of the window drawn with the mouse at `mouse`, 0 for black.
fn shades(shell: &ShellHarness, mouse: Point, area: Rectangle) -> Vec<(Point, u8)> {
    let mut found = Vec::new();
    for (y, row) in shell.picture(mouse).iter().enumerate() {
        for (x, pixel) in row.iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "a window is small")]
            let at = Point::new(x as f32, y as f32);
            if area.contains(at) {
                found.push((at, pixel[1]));
            }
        }
    }
    found
}

#[test]
fn a_grey_arrow_stands_beside_the_name_and_turns_to_ink_under_the_mouse() {
    let (shell, name) = part("Bracket", 1280.0, 900.0);
    let arrows = |mouse, color| {
        let icons = shell.icons_under(Cursor::Available(mouse)).into_iter();
        icons
            .filter(|icon| *icon == (Icon::ChevronDown, color))
            .count()
    };
    assert_eq!(arrows(AWAY, DIMMED_INK), 1);
    let others = arrows(AWAY, INK);
    assert_eq!(arrows(name.center(), INK), others + 1);
}

#[test]
fn a_long_name_wraps_the_same_with_the_mouse_on_it() {
    let (shell, name) = part(LONG, 1280.0, 900.0);
    let area = Rectangle {
        width: ARROW - name.x,
        ..name
    };
    // The lowest and the rightmost pixel of the letters.
    let ends = |mouse| {
        let letters = shades(&shell, mouse, area);
        let letters = letters.into_iter().filter(|(_, shade)| *shade < 120);
        letters.fold((0.0_f32, 0.0_f32), |(x, y), (at, _)| {
            (x.max(at.x), y.max(at.y))
        })
    };
    let (idle, hovered) = (ends(AWAY), ends(name.center()));
    assert!(idle.0 > name.x, "the name is drawn");
    assert!(
        (idle.0 - hovered.0).abs() <= 1.0 && (idle.1 - hovered.1).abs() <= 1.0,
        "{idle:?} without the mouse, {hovered:?} with it"
    );
}

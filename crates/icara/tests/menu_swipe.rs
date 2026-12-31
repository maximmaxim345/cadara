//! A finger or the mouse moving over a menu and its submenu (`docs/specs/ux-core.md` section 6.1).

use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::{touch, Event, Font, Pixels, Point, Rectangle, Size};

/// What a menu in a window `height` high sends for `events`, an entry's submenu opened by its
/// index. Its entries 1 and 2 have one.
fn sent(height: f32, events: &[(Event, Point)]) -> Vec<Option<usize>> {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let window = Size::new(400.0, height);
    let unit =
        |label| icara::menu_item(label, None).submenu(vec![icara::menu_item("Inches", None)]);
    let mut items = vec![
        icara::menu_item("Rename", None),
        unit("Length"),
        unit("Angle"),
    ];
    items.extend(["Export", "Print", "History"].map(|label| icara::menu_item(label, None)));
    let mut menu =
        icara::menu::bounded_context_menu(Point::ORIGIN, window, &items, None, |entry| entry, None);
    let mut tree = Tree::new(&menu);
    let limits = layout::Limits::new(Size::ZERO, window);
    let node = menu.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let mut messages = Vec::new();
    for (event, at) in events {
        menu.as_widget_mut().update(
            &mut tree,
            event,
            Layout::new(&node),
            mouse::Cursor::Available(*at),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &Rectangle::with_size(window),
        );
    }
    messages.retain(Option::is_some);
    messages
}

/// The middle of the entry `index`.
fn entry(index: u8) -> Point {
    let height = icara::menu::menu_height(&[icara::menu_item::<()>("Rename", None)]) - 8.0;
    Point::new(60.0, height.mul_add(f32::from(index) + 0.5, 4.0))
}

/// A finger down on `from`, moved to `to` in steps and lifted.
fn finger(from: Point, to: Point) -> Vec<(Event, Point)> {
    let id = touch::Finger(1);
    let mut events = vec![(touch::Event::FingerPressed { id, position: from }, from)];
    events.extend((1..=10_u8).map(|step| {
        let position = from + (to - from) * (f32::from(step) / 10.0);
        (touch::Event::FingerMoved { id, position }, position)
    }));
    events.push((touch::Event::FingerLifted { id, position: to }, to));
    let event = |(event, at)| (Event::Touch(event), at);
    events.into_iter().map(event).collect()
}

const LOW: f32 = 90.0;
const TALL: f32 = 600.0;

#[test]
fn a_swipe_over_an_entry_with_a_submenu_opens_none() {
    for height in [LOW, TALL] {
        assert_eq!(sent(height, &finger(entry(2), entry(0))), [], "{height}");
        assert_eq!(sent(height, &finger(entry(0), entry(2))), [], "{height}");
    }
}

#[test]
fn a_tap_opens_the_submenu_and_so_does_the_mouse_over_it() {
    for height in [LOW, TALL] {
        let tap = finger(entry(1), entry(1));
        assert_eq!(sent(height, &tap), [Some(1)], "{height}");
        let position = entry(1);
        let mouse = Event::Mouse(mouse::Event::CursorMoved { position });
        assert_eq!(sent(height, &[(mouse, position)]), [Some(1)], "{height}");
    }
}

/// What a menu whose entry 1 has its submenu open sends while the mouse moves to each of `path`:
/// the entry of the submenu it is on, `""` for none.
fn told(path: &[Point]) -> Vec<&'static str> {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let window = Size::new(900.0, 600.0);
    let inner =
        ["Inches", "Meters"].map(|label| icara::menu_item(label, Some(label)).on_enter(label));
    let items = [
        icara::menu_item("Rename", Some("Rename")),
        icara::menu_item("Length", None).submenu(inner.to_vec()),
    ];
    let mut menu =
        icara::menu::bounded_context_menu(Point::ORIGIN, window, &items, Some(1), |_| "", "close");
    let mut tree = Tree::new(&menu);
    let limits = layout::Limits::new(Size::ZERO, window);
    let node = menu.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let mut messages = Vec::new();
    for &position in path {
        menu.as_widget_mut().update(
            &mut tree,
            &Event::Mouse(mouse::Event::CursorMoved { position }),
            Layout::new(&node),
            mouse::Cursor::Available(position),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &Rectangle::with_size(window),
        );
    }
    messages
}

#[test]
fn a_pointer_that_leaves_a_submenu_is_on_none_of_its_entries() {
    let first = entry(1) + iced::Vector::new(icara::menu::MENU_WIDTH, 0.0);
    let below = Point::new(first.x, 500.0);
    assert_eq!(told(&[first]).last(), Some(&"Inches"));
    assert_eq!(told(&[first, below]).last(), Some(&""));
    // Back on the entry it belongs to.
    assert_eq!(told(&[first, entry(1)]).last(), Some(&""));
}

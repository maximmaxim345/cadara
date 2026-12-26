//! Where the tip of a dialog row opens beside, above or below the row.

use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, Layout, Shell};
use iced::{mouse, Element, Event, Font, Pixels, Point, Rectangle, Size, Vector};

const TIP: &str = "This joint closes a loop, so the other joints set its angle.";
const ROW: Size = Size::new(300.0, 24.0);

/// Where the tip of a row at `at` opens in a `window` once the cursor is on the row.
fn tip_at(at: Point, window: Size) -> Rectangle {
    let row = iced::widget::space().width(ROW.width).height(ROW.height);
    let cursor = at + Vector::new(ROW.width / 2.0, ROW.height / 2.0);
    let shown = overlay_of(icara::side_tooltip(row, TIP), at, cursor, window);
    shown[1]
}

/// The bounds of the overlay `element` at `at` opens under the `cursor`, then those of its last child, that one's last child and so on.
fn overlay_of(element: Element<'_, ()>, at: Point, cursor: Point, window: Size) -> Vec<Rectangle> {
    let moved = Event::Mouse(mouse::Event::CursorMoved { position: cursor });
    let shown = overlay_after(element, at, &[(moved, cursor)], window);
    assert!(!shown.is_empty(), "the tip opens under the cursor");
    shown
}

/// Like [`overlay_of`] after `events`, each with where the cursor is, empty without an overlay.
fn overlay_after(
    mut element: Element<'_, ()>,
    at: Point,
    events: &[(Event, Point)],
    window: Size,
) -> Vec<Rectangle> {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut tree = Tree::new(&element);
    let limits = layout::Limits::new(Size::ZERO, window);
    let node = element
        .as_widget_mut()
        .layout(&mut tree, &renderer, &limits)
        .move_to(at);
    let layout = Layout::new(&node);
    let viewport = Rectangle::with_size(window);
    let mut messages = vec![];
    let frame = Event::Window(iced::window::Event::RedrawRequested(
        iced::time::Instant::now(),
    ));
    for (event, cursor) in events {
        for event in [event, &frame] {
            element.as_widget_mut().update(
                &mut tree,
                event,
                layout,
                mouse::Cursor::Available(*cursor),
                &renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut messages),
                &viewport,
            );
        }
    }
    let overlay =
        (element.as_widget_mut()).overlay(&mut tree, layout, &renderer, &viewport, Vector::ZERO);
    let Some(mut overlay) = overlay else {
        return Vec::new();
    };
    let node = overlay.as_overlay_mut().layout(&renderer, window);
    std::iter::successors(Some(Layout::new(&node)), |shown| shown.children().last())
        .map(|shown| shown.bounds())
        .collect()
}

#[test]
fn a_tip_opens_beside_its_row_where_the_window_has_room() {
    let at = Point::new(16.0, 300.0);
    let tip = tip_at(at, Size::new(1440.0, 900.0));
    assert!(tip.x >= at.x + ROW.width, "{tip:?}");
    assert!(
        (tip.center_y() - (at.y + ROW.height / 2.0)).abs() <= 1.0,
        "{tip:?}"
    );
}

#[test]
fn a_tip_without_room_beside_its_row_opens_above_it() {
    for window in [Size::new(390.0, 844.0), Size::new(820.0, 1180.0)] {
        let at = Point::new(window.width - ROW.width - 16.0, 500.0);
        let tip = tip_at(at, window);
        assert!(
            tip.y + tip.height < at.y,
            "{tip:?} covers the row in {window:?}"
        );
        assert!(
            tip.y + tip.height > at.y - 8.0,
            "{tip:?} is far off in {window:?}"
        );
        assert!(
            tip.x >= 0.0 && tip.x + tip.width <= window.width,
            "{tip:?} leaves {window:?}"
        );
    }
}

#[test]
fn a_tip_without_room_beside_or_above_its_row_opens_below_it() {
    let at = Point::new(45.0, 4.0);
    let tip = tip_at(at, Size::new(390.0, 844.0));
    assert!(tip.y > at.y + ROW.height, "{tip:?}");
    assert!(tip.y < at.y + ROW.height + 8.0, "{tip:?}");
}

#[test]
fn the_whole_name_of_a_cut_menu_entry_without_room_beside_it_lies_over_that_entry() {
    let items = [
        "Another folder with a long name",
        "Brackets and plates for the wall",
    ]
    .map(|name| icara::menu_item(name, Some(())));
    let window = Size::new(390.0, 844.0);
    let corner = Point::new(180.0, 300.0);
    let height = icara::menu::menu_height(&items);
    let second = corner + Vector::new(100.0, height * 0.75);
    let menu = icara::context_menu(corner, &items, None, |_| (), ());

    let name = *overlay_of(menu, Point::ORIGIN, second, window)
        .last()
        .expect("the overlay holds the name");

    let middle = corner.y + height / 2.0;
    assert!(
        name.y >= middle && name.y + name.height <= corner.y + height,
        "{name:?} lies off the second entry"
    );
}

#[test]
fn the_tip_of_a_panel_row_opens_clear_of_the_panel_or_close_above_the_row() {
    let at = Point::new(44.0, 300.0);
    let tip_in = |window| {
        let row = iced::widget::space().width(ROW.width).height(ROW.height);
        let cursor = at + Vector::new(ROW.width / 2.0, ROW.height / 2.0);
        overlay_of(icara::row_tooltip(row, "No material"), at, cursor, window)[1]
    };
    let panel_padding = 12.0;
    let beside = tip_in(Size::new(1440.0, 900.0));
    assert!(beside.x > at.x + ROW.width + panel_padding, "{beside:?}");
    let above = tip_in(Size::new(390.0, 844.0));
    let gap = at.y - (above.y + above.height);
    assert!((0.0..8.0).contains(&gap), "{above:?}");
}

#[test]
fn a_press_on_a_row_closes_its_tip_until_the_mouse_has_left_it() {
    let at = Point::new(16.0, 300.0);
    let moved = |position| {
        (
            Event::Mouse(mouse::Event::CursorMoved { position }),
            position,
        )
    };
    let on = at + Vector::new(100.0, 12.0);
    let button = mouse::Button::Left;
    let rests = [
        moved(on),
        (Event::Mouse(mouse::Event::ButtonPressed(button)), on),
        (Event::Mouse(mouse::Event::ButtonReleased(button)), on),
        moved(on + Vector::new(3.0, 1.0)),
    ];
    let comes_back = [moved(at + Vector::new(100.0, 80.0)), moved(on)];
    let shown = |events: &[(Event, Point)]| {
        let row = iced::widget::space().width(ROW.width).height(ROW.height);
        let tip = icara::row_tooltip(row, TIP);
        overlay_after(tip, at, events, Size::new(1440.0, 900.0))
    };
    assert!(shown(&rests).is_empty());
    assert!(!shown(&[&rests[..], &comes_back[..]].concat()).is_empty());
}

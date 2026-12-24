//! Which box around a label `point_out` takes for the control.

use icara::{point_out, PointOut, Pointed, NO_CONTROL, USER_NAMES};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::time::Instant;
use iced::widget::{button, column, container, row, scrollable, space, text, Id};
use iced::{window, Element, Event, Font, Pixels, Rectangle, Size};

const WINDOW: Size = Size::new(400.0, 300.0);
/// Around the button opening a menu with Hole.
const MORE: Id = Id::new("more");

/// Where `label` is found on `page`.
fn found(page: Element<'static, Pointed>, label: &str) -> Option<Rectangle> {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let wanted = PointOut {
        labels: vec![label.to_owned()],
        turn: 0,
        behind: vec![("Hole".into(), MORE), ("Trim".into(), icara::STRIP_MORE)],
        ring: true,
    };
    let mut element = point_out(page, wanted, |pointed| pointed);
    let mut tree = Tree::new(&element);
    let limits = layout::Limits::new(Size::ZERO, WINDOW);
    let node = element
        .as_widget_mut()
        .layout(&mut tree, &renderer, &limits);
    let mut messages = Vec::new();
    element.as_widget_mut().update(
        &mut tree,
        &Event::Window(window::Event::RedrawRequested(Instant::now())),
        Layout::new(&node),
        mouse::Cursor::Unavailable,
        &renderer,
        &mut clipboard::Null,
        &mut Shell::new(&mut messages),
        &Rectangle::with_size(WINDOW),
    );
    messages.into_iter().find_map(|message| match message {
        Pointed::Found(at) => at,
        Pointed::Pressed => None,
    })
}

fn bounds(x: f32, y: f32, width: f32, height: f32) -> Option<Rectangle> {
    Some(Rectangle {
        x,
        y,
        width,
        height,
    })
}

#[test]
fn a_button_with_an_icon_beside_its_label_is_found_whole() {
    let icon = space().width(18).height(30);
    let pill = button(row![icon, text("Finish")].spacing(6)).padding([7, 16]);
    let page = column![space().height(100), row![pill, space().width(200)]];
    let pill = found(page.into(), "Finish").expect("the button");
    assert_eq!((pill.x, pill.y, pill.height), (0.0, 100.0, 44.0));
}

#[test]
fn a_dialogs_button_is_found_and_not_the_dialog() {
    let footer = icara::dialog_footer(("Cancel", None), ("Finish", Some(Pointed::Pressed)));
    let page = container(column![space().height(200), footer]).width(301);
    let finish = found(page.into(), "Finish").expect("the button");
    assert!(finish.x >= 150.0 && finish.width <= 151.0, "{finish:?}");
    assert!(finish.y >= 200.0 && finish.height <= 40.0, "{finish:?}");
}

#[test]
fn a_button_beside_another_in_its_frame_is_found_alone() {
    let tool = button(text("Rect")).width(40).height(40);
    let frame = row![tool, button(text("v")).width(14).height(40)];
    assert_eq!(found(frame.into(), "Rect"), bounds(0.0, 0.0, 40.0, 40.0));
}

#[test]
fn a_label_that_is_not_on_the_page_is_not_found() {
    assert_eq!(found(text("Line").into(), "Rect"), None);
}

#[test]
fn a_name_is_found_last_or_not_at_all() {
    let tool = || button(text("Hole")).width(40).height(40);
    let row = || container(button(text("Hole")).width(90).height(30));
    let page = column![tool(), row().id(USER_NAMES)];
    assert_eq!(found(page.into(), "Hole"), bounds(0.0, 0.0, 40.0, 40.0));
    let page = column![space().height(40), row().id(USER_NAMES)];
    assert_eq!(found(page.into(), "Hole"), bounds(0.0, 40.0, 90.0, 30.0));
    let page = column![tool(), row().id(NO_CONTROL)];
    assert_eq!(found(page.into(), "Hole"), bounds(0.0, 0.0, 40.0, 40.0));
    assert_eq!(found(row().id(NO_CONTROL).into(), "Hole"), None);
}

#[test]
fn the_button_of_a_menu_stands_in_for_a_control_that_does_not_show() {
    let more = || container(button(text("3 more")).width(60).height(40)).id(MORE);
    let named = container(button(text("Hole")).width(90).height(30)).id(USER_NAMES);
    let page = column![more(), named];
    assert_eq!(found(page.into(), "Hole"), bounds(0.0, 0.0, 60.0, 40.0));
    assert_eq!(found(more().into(), "Line"), None, "only for its own tools");
    let tool = button(text("Hole")).width(40).height(40);
    let page = row![more(), tool];
    assert_eq!(found(page.into(), "Hole"), bounds(60.0, 0.0, 40.0, 40.0));
}

#[test]
fn a_control_scrolled_out_of_view_is_brought_into_it() {
    let page = || {
        let rows = column![
            space().height(250),
            button(text("Fillet")).width(80).height(30),
            space().height(250),
        ];
        scrollable(rows).height(100)
    };
    let shown = found(page().into(), "Fillet").expect("the button");
    assert!(
        shown.y >= 0.0 && shown.y + shown.height <= 100.0,
        "{shown:?}"
    );
}

#[test]
fn more_of_the_tool_strip_stands_in_for_a_tool_outside_it() {
    let line = icara::Tool::new(icara::Icon::Line, "Line", false, Some(Pointed::Pressed));
    let strip = || icara::tool_strip(vec![line.clone()], None, Pointed::Pressed, false, 200.0);
    let line = found(strip(), "Line").expect("the strip has Line");
    let more = found(strip(), "Trim").expect("the strip has More");
    assert!(more.x >= line.x + line.width, "{more:?} beside {line:?}");
    assert!(more.x + more.width <= 200.0, "{more:?}");
}

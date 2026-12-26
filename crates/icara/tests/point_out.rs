//! Which box around a label `point_out` takes for the control.

use icara::{point_out, PointOut, Pointed, NO_CONTROL, REPEATS, TOOLS, USER_NAMES};
use iced::advanced::renderer::{Headless, Style};
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::time::Instant;
use iced::widget::{button, column, container, row, scrollable, space, stack, text, Id};
use iced::{window, Color, Element, Event, Font, Pixels, Point, Rectangle, Size};

const WINDOW: Size = Size::new(400.0, 300.0);
/// Around the button opening a menu with Hole.
const MORE: Id = Id::new("more");

/// What the app is told of `label` on `page`.
fn told(page: Element<'static, Pointed>, label: &str) -> Vec<Pointed> {
    let wanted = PointOut {
        labels: vec![label.to_owned()],
        behind: vec![("Hole".into(), MORE), ("Trim".into(), icara::STRIP_MORE)],
        ring: true,
        ..PointOut::default()
    };
    told_of(page, wanted)
}

fn told_of(page: Element<'static, Pointed>, wanted: PointOut) -> Vec<Pointed> {
    told_after(page, wanted, None)
}

/// What the app is told of `wanted`, and of a press at `press` once the ring is drawn.
fn told_after(
    page: Element<'static, Pointed>,
    wanted: PointOut,
    press: Option<Point>,
) -> Vec<Pointed> {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut element = point_out(page, wanted, |pointed| pointed);
    let mut tree = Tree::new(&element);
    let limits = layout::Limits::new(Size::ZERO, WINDOW);
    let node = element
        .as_widget_mut()
        .layout(&mut tree, &renderer, &limits);
    let mut messages = Vec::new();
    let redraw = Event::Window(window::Event::RedrawRequested(Instant::now()));
    let button = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let press = press.map(|at| (button, mouse::Cursor::Available(at)));
    for (event, cursor) in [(redraw, mouse::Cursor::Unavailable)]
        .into_iter()
        .chain(press)
    {
        element.as_widget_mut().update(
            &mut tree,
            &event,
            Layout::new(&node),
            cursor,
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &Rectangle::with_size(WINDOW),
        );
    }
    messages
}

/// Where the ring around `label` is drawn on `page`.
fn ring(page: Element<'static, Pointed>, label: &str) -> Rectangle {
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let wanted = PointOut {
        labels: vec![label.to_owned()],
        ring: true,
        ..PointOut::default()
    };
    let mut element = point_out(page, wanted, |pointed| pointed);
    let mut tree = Tree::new(&element);
    let limits = layout::Limits::new(Size::ZERO, WINDOW);
    let node = element
        .as_widget_mut()
        .layout(&mut tree, &renderer, &limits);
    let window = Rectangle::with_size(WINDOW);
    element.as_widget_mut().update(
        &mut tree,
        &Event::Window(window::Event::RedrawRequested(Instant::now())),
        Layout::new(&node),
        mouse::Cursor::Unavailable,
        &renderer,
        &mut clipboard::Null,
        &mut Shell::new(&mut Vec::new()),
        &window,
    );
    iced::advanced::Renderer::reset(&mut renderer, window);
    element.as_widget().draw(
        &tree,
        &mut renderer,
        &iced::Theme::Light,
        &Style::default(),
        Layout::new(&node),
        mouse::Cursor::Unavailable,
        &window,
    );
    let pixels = renderer.screenshot(Size::new(400, 300), 1.0, Color::WHITE);
    let blue = |&(x, y): &(u16, u16)| {
        let at = 4 * (usize::from(y) * 400 + usize::from(x));
        pixels[at + 2] > pixels[at].saturating_add(60)
    };
    let drawn: Vec<_> = (0..300)
        .flat_map(|y| (0..400).map(move |x| (x, y)))
        .filter(blue)
        .map(|(x, y)| Point::new(f32::from(x), f32::from(y)))
        .collect();
    let (first, rest) = drawn.split_first().expect("a ring is drawn");
    let around = rest.iter().fold((*first, *first), |(low, high), at| {
        (
            Point::new(low.x.min(at.x), low.y.min(at.y)),
            Point::new(high.x.max(at.x), high.y.max(at.y)),
        )
    });
    Rectangle::new(
        around.0,
        Size::new(around.1.x - around.0.x + 1.0, around.1.y - around.0.y + 1.0),
    )
}

/// Where `label` is found on `page`.
fn found(page: Element<'static, Pointed>, label: &str) -> Option<Rectangle> {
    told(page, label).into_iter().find_map(|told| match told {
        Pointed::Found(at) => at,
        Pointed::Pressed | Pointed::Missing => None,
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
fn a_tool_is_looked_for_among_the_tools_alone() {
    let tool = || PointOut {
        labels: vec!["Offset".to_owned()],
        ring: true,
        tools: true,
        ..PointOut::default()
    };
    let button = || button(text("Offset")).width(60).height(40);
    let page = column![button(), container(button()).id(TOOLS)];
    let at = bounds(0.0, 40.0, 60.0, 40.0);
    assert_eq!(told_of(page.into(), tool()), [Pointed::Found(at)]);
    assert_eq!(told_of(button().into(), tool()), [Pointed::Missing]);
}

#[test]
fn an_icon_is_found_by_the_name_of_its_container() {
    let icon = || container(space().width(30).height(30));
    let page = column![icon(), icon().id("Undo")];
    let at = bounds(0.0, 30.0, 30.0, 30.0);
    assert_eq!(found(page.into(), "Undo"), at);
}

#[test]
fn the_ring_lies_on_the_way_to_a_control_the_page_does_not_show() {
    let (drawer, name) = (Id::new("drawer"), Id::new("name"));
    let wanted = || PointOut {
        labels: vec!["History".to_owned()],
        ring: true,
        way: vec![drawer.clone(), name.clone()],
        ..PointOut::default()
    };
    let stop = |id: &Id| container(space().width(50).height(40)).id(id.clone());
    let at = |y| Pointed::Found(bounds(0.0, y, 50.0, 40.0));

    // The last one there is the next to press, wherever it lies.
    let page = column![stop(&name), stop(&drawer)];
    assert_eq!(told_of(page.into(), wanted()), [at(0.0)]);
    let history = button(text("History")).width(50).height(40);
    let page = column![stop(&name), stop(&drawer), history];
    assert_eq!(told_of(page.into(), wanted()), [at(80.0)]);
    assert_eq!(told_of(space().into(), wanted()), [Pointed::Missing]);

    // A press on it goes on to the next one, any other ends the ring.
    let press = |y| told_after(stop(&drawer).into(), wanted(), Some(Point::new(10.0, y)));
    assert_eq!(press(10.0), [at(0.0)]);
    assert_eq!(press(200.0), [at(0.0), Pointed::Pressed]);
}

#[test]
fn a_button_is_found_before_a_field_of_the_same_name_in_its_dialog() {
    let segment = || button(text("Angle")).width(60).height(40);
    let field = || container(text("Angle")).width(200).height(30);
    let dialog = container(column![segment(), field()]).width(200);
    let page = container(dialog).width(WINDOW.width).height(WINDOW.height);
    assert_eq!(found(page.into(), "Angle"), bounds(0.0, 0.0, 60.0, 40.0));
    // Of two layers the one on top counts.
    let layer = |content| container(content).width(WINDOW.width).height(WINDOW.height);
    let below = layer(container(segment()).width(80));
    let page = stack![below, layer(field())];
    assert_eq!(found(page.into(), "Angle"), bounds(0.0, 0.0, 200.0, 30.0));
}

#[test]
fn a_control_scrolls_into_view_past_a_text_that_scrolls_itself() {
    let card = container(scrollable(text("Press Slot")).height(20)).id(NO_CONTROL);
    let tool = |label| button(text(label)).width(40).height(100);
    let tools = scrollable(column![tool("Line"), tool("Rect"), tool("Slot")]).height(120);
    let slot = found(column![card, tools].into(), "Slot").expect("the tool");
    assert!(slot.y >= 20.0 && slot.y + slot.height <= 140.0, "{slot:?}");
}

#[test]
fn a_link_in_the_header_of_a_panel_is_found_alone() {
    let link = Some(("+ Parameter", Some(Pointed::Pressed), ""));
    let panel = icara::collapsible_panel("Parameters", false, Pointed::Pressed, link, "None");
    let panel = container(panel).width(200);
    let link = found(panel.into(), "+ Parameter").expect("the link");
    assert!(link.x >= 60.0 && link.width <= 110.0, "{link:?}");
}

#[test]
fn a_label_that_is_not_on_the_page_is_not_found() {
    assert_eq!(told(text("Line").into(), "Rect"), [Pointed::Missing]);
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
fn a_small_button_at_the_end_of_a_heading_is_found_alone() {
    let button = Some(("+ Parameter", Some(Pointed::Pressed), ""));
    let list = icara::collapsible_panel("Parameters", false, Pointed::Pressed, button, space());
    let button = found(list.width(300).into(), "+ Parameter").expect("the button");
    assert!(button.x > 150.0 && button.width < 120.0, "{button:?}");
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

#[test]
fn the_ring_stays_clear_of_what_is_beside_its_control() {
    // As far apart as the buttons of the suggestion bar and its frame are.
    const APART: f32 = 5.0;
    let page = || {
        let named = |name| button(text(name)).width(80).height(60).style(button::text);
        container(row![named("Insert"), named("New part")].spacing(APART))
            .padding(APART)
            .into()
    };
    let control = found(page(), "Insert").expect("the page has it");
    let ring = ring(page(), "Insert");
    assert!(control.is_within(&ring), "{ring:?} around {control:?}");
    assert!(
        ring.is_within(&control.expand(APART / 2.0)),
        "{ring:?} around {control:?}"
    );
}

#[test]
fn the_title_of_a_dialog_is_no_control() {
    let dialog = || icara::footed_panel("Insert", text("Hinge leaf"), text("Cancel"));
    assert_eq!(found(dialog().into(), "Insert"), None);
    let tool = button(text("Insert")).width(80).height(60);
    let at = found(column![dialog(), tool].into(), "Insert").expect("the tool shows");
    assert_eq!((at.width, at.height), (80.0, 60.0));
}

#[test]
fn a_greyed_button_of_a_footer_comes_last() {
    let footer = || icara::dialog_footer(("Cancel", None), ("Insert", None));
    assert!(found(footer(), "Insert").is_some(), "it is on the page");
    let tool = button(text("Insert")).width(80).height(60);
    let at = found(column![tool, footer()].into(), "Insert").expect("the tool shows");
    assert_eq!((at.width, at.height), (80.0, 60.0));
    // The other name is on the page too, and it can be pressed.
    let leaf = button(text("Hinge leaf")).width(90).height(30);
    let wanted = PointOut {
        labels: vec!["Insert".into(), "Hinge leaf".into()],
        ..PointOut::default()
    };
    let told = told_of(column![leaf, footer()].into(), wanted);
    let [Pointed::Found(Some(at))] = told[..] else {
        panic!("{told:?}");
    };
    assert_eq!((at.width, at.height), (90.0, 30.0));
}

#[test]
fn a_repeated_control_is_found_only_where_no_other_shows() {
    let tool = || button(text("Rect")).width(40).height(40);
    let bar = || container(button(text("Rect")).width(90).height(30)).id(REPEATS);
    let page = column![tool(), bar()];
    assert_eq!(found(page.into(), "Rect"), bounds(0.0, 0.0, 40.0, 40.0));
    let page = column![space().height(40), bar()];
    assert_eq!(found(page.into(), "Rect"), bounds(0.0, 40.0, 90.0, 30.0));
}

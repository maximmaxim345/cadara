use icara::icon::Icon;
use icara::toolbar::{scrolling_toolbar, Tool, ToolGroup};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::widget::{button, row, space, text};
use iced::{touch, Element, Event, Font, Pixels, Point, Rectangle, Size, Vector};

fn renderer() -> iced::Renderer {
    iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless")
}

fn send<Message>(
    element: &mut Element<'_, Message>,
    size: Size,
    translation: Vector,
    events: &[(Event, mouse::Cursor)],
) -> Vec<Message> {
    let renderer = renderer();
    let mut tree = Tree::new(&*element);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    let viewport = Rectangle::with_size(Size::new(1000.0, 1000.0));
    let mut messages = Vec::new();
    for (event, cursor) in events {
        drop(element.as_widget_mut().overlay(
            &mut tree,
            Layout::new(&node),
            &renderer,
            &viewport,
            translation,
        ));
        let mut shell = Shell::new(&mut messages);
        element.as_widget_mut().update(
            &mut tree,
            event,
            Layout::new(&node),
            *cursor,
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &viewport,
        );
    }
    messages
}

fn click(at: Point) -> [(Event, mouse::Cursor); 2] {
    let cursor = mouse::Cursor::Available(at);
    [
        (
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            cursor,
        ),
        (
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            cursor,
        ),
    ]
}

#[test]
fn a_button_scrolled_out_of_a_side_scroll_takes_no_click_beside_it() {
    let tools = || -> Element<'_, &str> {
        icara::side_scroll::side_scroll(row![
            button(text("Trim")).width(100).on_press("Trim"),
            button(text("Project")).width(100).on_press("Project"),
        ])
    };
    let room = Size::new(120.0, 40.0);
    assert!(send(
        &mut tools(),
        room,
        Vector::ZERO,
        &click(Point::new(150.0, 10.0))
    )
    .is_empty());
    assert_eq!(
        send(
            &mut tools(),
            room,
            Vector::ZERO,
            &click(Point::new(110.0, 10.0))
        ),
        vec!["Project"]
    );
}

#[test]
fn a_press_outside_a_scrolled_timeline_reports_its_window_position() {
    let mut timeline: Element<'_, Point> =
        icara::timeline(vec![(text("Extrude 1").into(), icara::RailMark::Active)])
            .on_press_outside(|at| at)
            .into();
    let window = Point::new(300.0, 84.0);
    let scroll = Vector::new(0.0, 147.0);
    let messages = send(
        &mut timeline,
        Size::new(200.0, 40.0),
        -scroll,
        &[(
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            mouse::Cursor::Available(window + scroll),
        )],
    );
    assert_eq!(messages, vec![window]);
}

/// The tools in view once a toolbar 280 wide is scrolled to its last group, after a finger
/// dragged to the left from `from`.
fn last_tools_after_drag(from: Option<Point>) -> Vec<String> {
    let named = |caption: &str, tools: usize| {
        ToolGroup::new(
            caption,
            (0..tools)
                .map(|i| {
                    let label = format!("{caption} {i}");
                    Tool::new(Icon::Check, label.clone(), false, Some(label))
                })
                .collect(),
        )
    };
    let groups = [
        ToolGroup {
            pinned: true,
            ..named("A", 1)
        },
        named("B", 8),
        named("C", 8),
    ];
    let end: Element<'_, String> = space().width(60).height(40).into();
    let mut toolbar = scrolling_toolbar(&groups, end, |_, _| String::new());
    let mut events = Vec::new();
    // The caption row above the tools scrolls the groups as a whole.
    let to_the_last_group = (Point::new(200.0, 5.0), 1000.0);
    for (from, travel) in from
        .map(|from| (from, 80.0))
        .into_iter()
        .chain([to_the_last_group])
    {
        let id = touch::Finger(1);
        let to = Point::new(from.x - travel, from.y);
        for (event, at) in [
            (touch::Event::FingerPressed { id, position: from }, from),
            (touch::Event::FingerMoved { id, position: to }, to),
            (touch::Event::FingerLifted { id, position: to }, to),
        ] {
            events.push((Event::Touch(event), mouse::Cursor::Available(at)));
        }
    }
    for x in (0..280u16).step_by(10) {
        events.extend(click(Point::new(f32::from(x), 35.0)));
    }
    let room = Size::new(280.0, 200.0);
    let mut taken = send(&mut toolbar, room, Vector::ZERO, &events);
    taken.dedup();
    taken
}

#[test]
fn a_finger_dragged_beside_the_groups_scrolls_none_out_of_view() {
    let still = last_tools_after_drag(None);
    assert!(still.contains(&"C 0".to_owned()), "{still:?}");
    // The end lies 60 wide over the groups scrolled out of view.
    for x in [225.0, 235.0, 245.0] {
        let end = Point::new(x, 35.0);
        assert_eq!(last_tools_after_drag(Some(end)), still, "from {end}");
    }
}

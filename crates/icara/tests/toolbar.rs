use icara::icon::Icon;
use icara::toolbar::{scrolling_toolbar, Tool, ToolGroup};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
use iced::widget::space;
use iced::{Element, Event, Font, Pixels, Point, Rectangle, Size};

fn renderer() -> iced::Renderer {
    iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless")
}

fn group(caption: &str, tools: usize) -> ToolGroup<()> {
    ToolGroup::new(
        caption,
        (0..tools)
            .map(|i| Tool::new(Icon::Check, format!("Tool {i}"), false, Some(())))
            .collect(),
    )
}

#[test]
fn a_toolbar_too_narrow_for_its_groups_keeps_its_first_group_and_end_in_view() {
    let renderer = renderer();
    let last = ToolGroup {
        narrows_last: true,
        ..group("A", 6)
    };
    let groups = [last, group("B", 3), group("C", 8)];
    let end: Element<'_, ()> = space().width(60).height(40).into();
    let mut toolbar = scrolling_toolbar(&groups, end, |_, _| ());
    let mut tree = Tree::new(&toolbar);
    let limits = layout::Limits::new(Size::ZERO, Size::new(300.0, 200.0));
    let node = toolbar
        .as_widget_mut()
        .layout(&mut tree, &renderer, &limits);
    let children = node.children();
    let (first, groups, end) = (
        children[0].bounds(),
        children[1].bounds(),
        children[2].bounds(),
    );
    assert_eq!(first.x, 0.0);
    assert!(
        first.x + first.width <= groups.x,
        "{first:?} reaches {groups:?}"
    );
    assert_eq!(end.x + end.width, 300.0);
    assert!(
        groups.x + groups.width <= end.x,
        "{groups:?} reaches {end:?}"
    );
}

/// The tools a click takes anywhere on a toolbar 300 wide whose last group's last tool is armed or not.
fn clickable_tools(armed: bool) -> Vec<String> {
    let renderer = renderer();
    let groups = [
        ToolGroup {
            narrows_last: true,
            ..group("A", 1)
        }
        .map(|()| String::new()),
        group("B", 4).map(|()| String::new()),
        ToolGroup::new(
            "C",
            (0..8)
                .map(|i| {
                    let label = format!("C {i}");
                    Tool::new(Icon::Check, label.clone(), armed && i == 7, Some(label))
                })
                .collect(),
        ),
    ];
    let mut taken = Vec::new();
    for x in (0..300).step_by(10) {
        for y in (0..120).step_by(10) {
            let end: Element<'_, String> = space().width(60).height(40).into();
            let mut toolbar = scrolling_toolbar(&groups, end, |_, _| String::new());
            let mut tree = Tree::new(&toolbar);
            let limits = layout::Limits::new(Size::ZERO, Size::new(300.0, 200.0));
            let node = toolbar
                .as_widget_mut()
                .layout(&mut tree, &renderer, &limits);
            let cursor = mouse::Cursor::Available(Point::new(x as f32, y as f32));
            for event in [
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ] {
                toolbar.as_widget_mut().update(
                    &mut tree,
                    &Event::Mouse(event),
                    Layout::new(&node),
                    cursor,
                    &renderer,
                    &mut clipboard::Null,
                    &mut Shell::new(&mut taken),
                    &Rectangle::with_size(Size::new(1000.0, 1000.0)),
                );
            }
        }
    }
    taken
}

#[test]
fn a_tool_armed_out_of_view_scrolls_into_view() {
    assert!(!clickable_tools(false).contains(&"C 7".to_string()));
    assert!(clickable_tools(true).contains(&"C 7".to_string()));
}

/// The tool a click takes in the middle of a toolbar 300 wide of one group named `caption`,
/// after a wheel scroll by `lines`.
fn tool_in_the_middle(tree: &mut Tree, caption: &str, lines: f32) -> Vec<String> {
    let renderer = renderer();
    let named = |caption: &str, tools: usize| {
        let tools = (0..tools)
            .map(|i| {
                let label = format!("{caption} {i}");
                Tool::new(Icon::Check, label.clone(), false, Some(label))
            })
            .collect();
        ToolGroup::new(caption, tools)
    };
    let groups = [named("History", 1), named(caption, 12)];
    let mut toolbar = scrolling_toolbar(&groups, space().into(), |_, _| String::new());
    tree.diff(&toolbar);
    let limits = layout::Limits::new(Size::ZERO, Size::new(300.0, 200.0));
    let node = toolbar.as_widget_mut().layout(tree, &renderer, &limits);
    let mut taken = Vec::new();
    for event in [
        mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y: -lines },
        },
        mouse::Event::ButtonPressed(mouse::Button::Left),
        mouse::Event::ButtonReleased(mouse::Button::Left),
    ] {
        toolbar.as_widget_mut().update(
            tree,
            &Event::Mouse(event),
            Layout::new(&node),
            mouse::Cursor::Available(Point::new(180.0, 25.0)),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut taken),
            &Rectangle::with_size(Size::new(1000.0, 1000.0)),
        );
    }
    taken
}

#[test]
fn a_toolbar_in_the_place_of_another_starts_at_its_beginning() {
    let mut tree = Tree::empty();
    let first = tool_in_the_middle(&mut tree, "Draw", 0.0);
    assert_eq!(first.len(), 1);
    let scrolled = tool_in_the_middle(&mut tree, "Draw", 5.0);
    assert_ne!(scrolled, first);
    assert_eq!(tool_in_the_middle(&mut tree, "Draw", 0.0), scrolled);
    assert_eq!(
        tool_in_the_middle(&mut tree, "Create", 0.0),
        tool_in_the_middle(&mut Tree::empty(), "Create", 0.0),
    );
}

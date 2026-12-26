use icara::icon::Icon;
use icara::toolbar::{fitting_toolbar, hidden_tools, Tool, ToolGroup};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::Tree;
use iced::advanced::{layout, Layout};
use iced::widget::space;
use iced::{Element, Pixels, Rectangle, Size};

fn renderer() -> iced::Renderer {
    icara::fonts::load();
    iced::futures::executor::block_on(iced::Renderer::new(
        icara::fonts::SANS,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless")
}

fn group(caption: &str, tools: usize) -> ToolGroup<()> {
    ToolGroup::new(
        caption,
        (0..tools)
            .map(|i| {
                let mut tool =
                    Tool::new(Icon::Check, format!("{caption} tool {i}"), false, Some(()));
                tool.place = i;
                tool
            })
            .collect(),
    )
}

/// The bounds of the texts of `groups` laid out `width` wide with their end 60 wide, and of the first group, the others and the end.
fn laid_out(groups: Vec<ToolGroup<()>>, width: f32) -> (Vec<(String, Rectangle)>, [Rectangle; 3]) {
    struct Texts(Vec<(String, Rectangle)>);
    impl iced::advanced::widget::Operation for Texts {
        fn traverse(
            &mut self,
            operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
        ) {
            operate(self);
        }

        fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: Rectangle, text: &str) {
            self.0.push((text.to_owned(), bounds));
        }
    }
    let renderer = renderer();
    let end: Element<'_, ()> = space().width(60).height(40).into();
    let mut toolbar = fitting_toolbar(groups, end, |_, _| ());
    let mut tree = Tree::new(&toolbar);
    let limits = layout::Limits::new(Size::ZERO, Size::new(width, 200.0));
    let node = toolbar
        .as_widget_mut()
        .layout(&mut tree, &renderer, &limits);
    let parts = [0, 1, 2].map(|part: usize| node.children()[part].bounds());
    let mut texts = Texts(Vec::new());
    toolbar
        .as_widget_mut()
        .operate(&mut tree, Layout::new(&node), &renderer, &mut texts);
    (texts.0, parts)
}

fn groups() -> Vec<ToolGroup<()>> {
    vec![group("A", 6), group("B", 3), group("C", 8)]
}

#[test]
fn the_row_shows_as_many_tools_as_fit_between_its_first_group_and_its_end() {
    let mut shown = Vec::new();
    for width in (300..1300).step_by(7).map(|width| width as f32) {
        let (texts, [first, _, end]) = laid_out(groups(), width);
        assert_eq!(first.x, 0.0);
        assert_eq!(end.x + end.width, width);
        for (text, bounds) in &texts {
            assert!(
                bounds.x + bounds.width <= end.x,
                "{text} at {bounds:?} reaches {end:?} at {width}"
            );
        }
        let has = |label: &str| texts.iter().any(|(text, _)| text == label);
        for tool in 0..6 {
            assert!(
                has(&format!("A tool {tool}")),
                "the first group stays whole"
            );
        }
        let tools = texts.iter().filter(|(text, _)| {
            text.strip_prefix("B ")
                .or_else(|| text.strip_prefix("C "))
                .is_some()
        });
        shown.push(tools.count());
    }
    assert!(shown.is_sorted(), "a wider row shows no fewer: {shown:?}");
    assert_eq!(shown.first(), Some(&0));
    assert_eq!(shown.last(), Some(&11));
}

#[test]
fn a_tool_leaves_the_row_only_when_it_does_not_fit() {
    let shows_last = |width| {
        let texts = laid_out(groups(), width).0;
        texts.iter().any(|(text, _)| text == "C tool 7")
    };
    let whole = (300..1300)
        .map(|width| width as f32)
        .find(|&width| shows_last(width))
        .expect("the tools fit in 1300 px");
    let (texts, [_, _, end]) = laid_out(groups(), whole);
    let last = texts
        .iter()
        .find(|(text, _)| text == "C tool 7")
        .expect("every tool shows")
        .1;
    // The gap before the end, the group's padding and the button's side.
    let around = 10.0 + 4.0 + 5.0;
    let spare = end.x - (last.x + last.width) - around;
    assert!((0.0..3.0).contains(&spare), "{spare} px stay free");
}

#[test]
fn the_highest_places_leave_first_and_a_group_never_hides_a_single_tool() {
    let groups = groups();
    assert_eq!(hidden_tools(&groups, 11), [vec![], vec![], vec![]]);
    assert_eq!(hidden_tools(&groups, 10), [vec![], vec![], vec![]]);
    assert_eq!(hidden_tools(&groups, 9), [vec![], vec![], vec![6, 7]]);
    assert_eq!(
        hidden_tools(&groups, 5),
        [vec![], vec![], (2..8).collect::<Vec<_>>()]
    );
    assert_eq!(
        hidden_tools(&groups, 0),
        [vec![], vec![0, 1, 2], (0..8).collect::<Vec<_>>()]
    );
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

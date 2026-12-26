//! The headings the tools of a group are listed under where they don't stand in a row.

use icara::icon::Icon;
use icara::toolbar::{Tool, ToolGroup};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{layout, Layout};
use iced::{Element, Font, Pixels, Rectangle, Size};

fn create() -> ToolGroup<()> {
    let tools = ["Select", "Extrude", "Move", "Fillet", "Loft"];
    let tools = tools.map(|label| Tool::new(Icon::Extrude, label, false, Some(())));
    ToolGroup::new("Create", tools.into()).sections(&[
        ("Shapes", &["Loft", "Extrude"]),
        ("Sheet metal", &["Flange"]),
        ("Bodies", &["Move"]),
    ])
}

/// The texts of `element` from top to bottom.
fn texts(mut element: Element<'_, ()>) -> Vec<String> {
    struct Texts(Vec<String>);
    impl Operation for Texts {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn text(&mut self, _id: Option<&iced::widget::Id>, _bounds: Rectangle, text: &str) {
            self.0.push(text.to_owned());
        }
    }
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut tree = Tree::new(&element);
    let limits = layout::Limits::new(Size::ZERO, Size::new(360.0, 2000.0));
    let node = element
        .as_widget_mut()
        .layout(&mut tree, &renderer, &limits);
    let mut texts = Texts(Vec::new());
    element
        .as_widget_mut()
        .operate(&mut tree, Layout::new(&node), &renderer, &mut texts);
    texts.0
}

#[test]
fn the_gallery_lists_tools_under_their_headings_after_those_of_none() {
    let shown = texts(icara::tool_gallery(&[create()]));
    assert_eq!(
        shown,
        ["Create", "Select", "Fillet", "Shapes", "Loft", "Extrude", "Bodies", "Move"]
    );
}

#[test]
fn a_group_without_sections_keeps_its_order_under_its_caption() {
    let tools = ["Line", "Arc"].map(|label| Tool::new(Icon::Line, label, false, Some(())));
    let shown = texts(icara::tool_gallery(&[ToolGroup::new("Draw", tools.into())]));
    assert_eq!(shown, ["Draw", "Line", "Arc"]);
}

#[test]
fn a_heading_in_a_menu_takes_no_press_and_adds_to_its_height() {
    let heading = icara::menu_heading::<()>("Bodies");
    assert!(!heading.is_enabled());
    let entry = icara::menu_item("Move", Some(()));
    let alone = icara::menu::menu_height(std::slice::from_ref(&entry));
    assert!(icara::menu::menu_height(&[heading, entry]) > alone + 10.0);
}

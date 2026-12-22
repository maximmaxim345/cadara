//! Scrolling a list to a text field in it.

use iced::advanced::renderer::Headless;
use iced::advanced::widget::operation::{Outcome, Scrollable};
use iced::advanced::widget::{Id, Operation, Tree};
use iced::advanced::{layout, Layout};
use iced::widget::{column, scrollable, space, text_input};
use iced::{Element, Font, Pixels, Rectangle, Size, Vector};

const LIST: &str = "list";
const FIELD: &str = "field";
/// The height of the list.
const SEEN: f32 = 100.0;

fn page<'a>(above: f32) -> Element<'a, String> {
    let field = text_input("", "Name").id(FIELD).size(16).padding(2);
    column![
        scrollable(column![space().height(above), field, space().height(300)])
            .id(LIST)
            .height(SEEN),
        text_input("", "Other").id("other"),
    ]
    .into()
}

/// How far the list is scrolled and where its field lies in the content.
#[derive(Default)]
struct Read {
    scrolled: f32,
    field: Rectangle,
}

impl<T> Operation<T> for Read {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.scrolled = translation.y;
    }

    fn text_input(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _state: &mut dyn iced::advanced::widget::operation::TextInput,
    ) {
        if id == Some(&Id::new(FIELD)) {
            self.field = bounds;
        }
    }
}

/// The list with its field `above` pixels down and scrolled by `scrolled`, after showing `field`.
fn shown(above: f32, scrolled: f32, field: &'static str) -> Read {
    let renderer: iced::Renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let mut page = page(above);
    let mut tree = Tree::new(&page);
    let limits = layout::Limits::new(Size::ZERO, Size::new(200.0, 400.0));
    let node = page.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let mut run = |operation: &mut dyn Operation| {
        let layout = Layout::new(&node);
        page.as_widget_mut()
            .operate(&mut tree, layout, &renderer, operation);
    };
    let offset = scrollable::AbsoluteOffset {
        x: 0.0,
        y: scrolled,
    };
    run(&mut iced::advanced::widget::operation::scrollable::scroll_by(Id::new(LIST), offset));
    let mut show: Box<dyn Operation> = Box::new(icara::show_field(LIST, field));
    loop {
        run(&mut *show);
        match show.finish() {
            Outcome::Chain(next) => show = next,
            _ => break,
        }
    }
    let mut read = Read::default();
    run(&mut read);
    read
}

fn in_view(list: &Read) -> bool {
    list.scrolled <= list.field.y && list.field.y + list.field.height <= list.scrolled + SEEN
}

#[test]
fn a_field_out_of_view_scrolls_into_it() {
    for (above, scrolled) in [(200.0, 0.0), (200.0, 350.0), (90.0, 0.0), (90.0, 100.0)] {
        let list = shown(above, scrolled, FIELD);
        assert!(in_view(&list), "{above} from {scrolled}: {}", list.scrolled);
        assert!(list.scrolled > 0.0);
    }
}

#[test]
fn a_field_in_view_or_outside_the_list_moves_nothing() {
    assert!(shown(40.0, 0.0, FIELD).scrolled.abs() < 0.5);
    assert!((shown(200.0, 150.0, FIELD).scrolled - 150.0).abs() < 0.5);
    assert!(shown(200.0, 0.0, "other").scrolled.abs() < 0.5);
}

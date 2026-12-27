//! A list scrolls just far enough to show the field a row of it is typed into.

use iced::advanced::renderer::Headless;
use iced::advanced::widget::operation::scrollable::Scrollable;
use iced::advanced::widget::operation::Outcome;
use iced::advanced::widget::{Id, Operation, Tree};
use iced::advanced::{layout, Layout};
use iced::widget::{column, container, scrollable, space, text_input};
use iced::{Element, Font, Pixels, Rectangle, Size, Vector};

const LIST: &str = "list";
const FIELD: &str = "field";

/// Reads how far the list is scrolled.
#[derive(Default)]
struct Scrolled(f32);

impl Operation for Scrolled {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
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
        self.0 = translation.y;
    }
}

/// How far a 100 px high list of `rows` 40 px high rows, scrolled to `from`, is scrolled once
/// the field in row `at` was asked to show.
fn scrolled(rows: u16, at: u16, from: f32) -> f32 {
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let row = |n: u16| -> Element<'_, String> {
        if n == at {
            container(
                text_input("", "")
                    .id(FIELD)
                    .padding(0)
                    .line_height(Pixels(20.0)),
            )
            .center_y(40.0)
            .into()
        } else {
            space().height(40.0).into()
        }
    };
    let mut list: Element<'_, String> = scrollable(column((0..rows).map(row)))
        .id(LIST)
        .height(100.0)
        .into();
    let mut tree = Tree::new(&list);
    let node = list.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, Size::new(200.0, 100.0)),
    );
    let mut run = |operation: &mut dyn Operation| {
        list.as_widget_mut()
            .operate(&mut tree, Layout::new(&node), &renderer, operation);
    };
    let to = iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: from };
    run(
        &mut iced::advanced::widget::operation::scrollable::scroll_to::<()>(LIST.into(), to.into()),
    );
    let mut show = icara::show_field_operation(LIST, FIELD);
    run(&mut show);
    if let Outcome::Chain(mut next) = show.finish() {
        run(&mut *next);
    }
    let mut now = Scrolled::default();
    run(&mut now);
    now.0
}

#[test]
fn a_field_below_the_shown_part_scrolls_up_to_its_bottom() {
    assert!((scrolled(10, 9, 0.0) - 300.0).abs() < 0.5);
    assert!((scrolled(10, 4, 0.0) - 100.0).abs() < 0.5);
}

#[test]
fn a_field_above_the_shown_part_scrolls_down_to_its_top() {
    assert!((scrolled(10, 1, 300.0) - 40.0).abs() < 0.5);
}

#[test]
fn a_field_that_shows_leaves_the_list_where_it_is() {
    assert!((scrolled(10, 1, 20.0) - 20.0).abs() < 0.5);
    assert!(scrolled(2, 1, 0.0).abs() < 0.5);
}

/// How far a list of ten 40 px high rows is scrolled when its height goes from `from` to `to`
/// while the field in row `at` has the caret or, without `typing`, none has.
fn resized([from, to]: [f32; 2], at: u16, typing: bool) -> f32 {
    use iced::advanced::widget::operation::focusable;
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless");
    let row = |n: u16| -> Element<'_, String> {
        if n == at {
            text_input("", "")
                .id(FIELD)
                .padding(10)
                .line_height(Pixels(20.0))
                .into()
        } else {
            space().height(40.0).into()
        }
    };
    let mut list: Element<'_, String> = icara::scrollable(column((0..10).map(row))).into();
    let mut tree = Tree::new(&list);
    let mut now = Scrolled::default();
    for height in [from, to] {
        let limits = layout::Limits::new(Size::ZERO, Size::new(200.0, height));
        let widget = list.as_widget_mut();
        let node = widget.layout(&mut tree, &renderer, &limits);
        let mut run = |operation: &mut dyn Operation| {
            widget.operate(&mut tree, Layout::new(&node), &renderer, operation);
        };
        run(&mut now);
        if typing {
            run(&mut focusable::focus::<()>(FIELD.into()));
        }
    }
    now.0
}

#[test]
fn a_list_that_gets_shorter_shows_the_field_typed_into() {
    // The field's bottom at 280 px and half its height below it.
    assert!((resized([400.0, 120.0], 6, true) - 180.0).abs() < 0.5);
    assert!(resized([400.0, 120.0], 1, true).abs() < 0.5, "it shows");
}

#[test]
fn a_short_list_shows_the_text_before_leaving_space_around_the_field() {
    // Row 6 fills 240..280. With 10 px of padding, its text fills 250..270.
    let field_top = 240.0;
    for height in [30.0, 40.0, 50.0] {
        let top = field_top - resized([400.0, height], 6, true);
        assert!(top >= -0.5, "the top of the field shows at {height} px");
        assert!(top + 30.0 <= height + 0.5, "the text fits at {height} px");
        if height >= 40.0 {
            assert!(top + 40.0 <= height + 0.5, "the field fits at {height} px");
        }
    }
}

#[test]
fn a_list_scrolls_for_nothing_else() {
    assert!(resized([400.0, 120.0], 6, false).abs() < 0.5, "no caret");
    assert!(resized([120.0, 400.0], 6, true).abs() < 0.5, "it grew");
}

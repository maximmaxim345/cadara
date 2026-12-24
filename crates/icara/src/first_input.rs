//! Marks the inputs of a dialog, so a bottom sheet opens down to its first number, or to the
//! end of the inputs a dialog marks to show first.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Id, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::widget::container;
use iced::{window, Element, Event, Length, Rectangle, Size, Vector};

const NUMBER: Id = Id::new("icara-number-input");
const INPUT: Id = Id::new("icara-input");
const SHORT_END: Id = Id::new("icara-short-end");

/// `inputs` a short bottom sheet shows down to their end, before its first number.
pub fn short_end<'a, Message: 'a>(inputs: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(inputs).id(SHORT_END).into()
}

/// `field` marked as a number input.
pub fn number<'a, Message: 'a>(field: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(field).id(NUMBER).into()
}

/// `field` marked as an input that takes no number.
pub fn input<'a, Message: 'a>(field: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(field).id(INPUT).into()
}

/// Wraps a dialog body, sending `on_measure` of its height and of its height down to the
/// end of what [`short_end`] marks, else of its first number, else of its first input, plus `bottom`,
/// which is the whole height when no more than another `bottom` is left.
pub fn measure<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    bottom: f32,
    on_measure: impl Fn(f32, f32) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(SheetBody {
        content: content.into(),
        bottom,
        on_measure: Box::new(on_measure),
    })
}

struct SheetBody<'a, Message> {
    content: Element<'a, Message>,
    bottom: f32,
    on_measure: Box<dyn Fn(f32, f32) -> Message + 'a>,
}

/// The heights last sent.
#[derive(Default)]
struct Sent(Option<(f32, f32)>);

/// Bounds of the first marked number, input and short end.
#[derive(Default)]
struct FirstMarks {
    number: Option<Rectangle>,
    input: Option<Rectangle>,
    short_end: Option<Rectangle>,
}

impl Operation for FirstMarks {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&NUMBER) {
            self.number.get_or_insert(bounds);
        } else if id == Some(&INPUT) {
            self.input.get_or_insert(bounds);
        } else if id == Some(&SHORT_END) {
            self.short_end.get_or_insert(bounds);
        }
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for SheetBody<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Sent>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Sent::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.content]);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            let mut marks = FirstMarks::default();
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout,
                renderer,
                &mut marks,
            );
            let bounds = layout.bounds();
            let short = marks
                .short_end
                .or(marks.number)
                .or(marks.input)
                .map_or(bounds.height, |mark| {
                    (mark.y + mark.height - bounds.y + self.bottom).min(bounds.height)
                });
            let short = if bounds.height - short < self.bottom + 1.0 {
                bounds.height
            } else {
                short
            };
            // Whole pixels rounded up, so a body never scrolls by a fraction and marks a rounding error off stay put.
            let short = short.ceil();
            let heights = (bounds.height.ceil(), short);
            let sent = tree.state.downcast_mut::<Sent>();
            if sent.0 != Some(heights) {
                sent.0 = Some(heights);
                shell.publish((self.on_measure)(heights.0, heights.1));
            }
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

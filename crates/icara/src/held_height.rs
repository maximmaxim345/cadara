//! Content that keeps the tallest height it had while its key and the width it is given stay the same.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

/// `content` at the bottom of the tallest height it had while `key` and the width it is given stayed the same.
pub fn held_height<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    key: u64,
) -> Element<'a, Message> {
    Element::new(HeldHeight {
        content: content.into(),
        key,
        top: false,
    })
}

/// `content` at the top of the tallest height it had while `key` and the width it is given stayed the same.
pub fn held_height_top<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    key: u64,
) -> Element<'a, Message> {
    Element::new(HeldHeight {
        content: content.into(),
        key,
        top: true,
    })
}

struct HeldHeight<'a, Message> {
    content: Element<'a, Message>,
    key: u64,
    top: bool,
}

#[derive(Default)]
struct Held {
    key: u64,
    width: f32,
    height: f32,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for HeldHeight<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Held>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Held::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let node = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        let size = node.size();
        let width = limits.max().width;
        let held = tree.state.downcast_mut::<Held>();
        let height = if held.key == self.key && (held.width - width).abs() < f32::EPSILON {
            size.height.max(held.height)
        } else {
            size.height
        };
        *held = Held {
            key: self.key,
            width,
            height,
        };
        layout::Node::with_children(
            Size::new(size.width, height),
            vec![node.move_to(Point::new(
                0.0,
                if self.top { 0.0 } else { height - size.height },
            ))],
        )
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
        if let Some(layout) = layout.children().next() {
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
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(layout) = layout.children().next() {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout,
                renderer,
                operation,
            );
        }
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
        if let Some(layout) = layout.children().next() {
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
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        layout.children().next().map_or_default(|layout| {
            self.content.as_widget().mouse_interaction(
                &tree.children[0],
                layout,
                cursor,
                viewport,
                renderer,
            )
        })
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let layout = layout.children().next()?;
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

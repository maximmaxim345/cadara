//! What a mouse opens or lights by moving over it, which a finger scrolling past leaves alone.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{Element, Event, Length, Rectangle, Size, Vector};

/// Wraps `content` so `on_enter` is sent when the mouse enters it, but not when a finger does.
pub fn mouse_enter<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_enter: Message,
) -> Element<'a, Message> {
    Element::new(MouseEnter {
        content: content.into(),
        on_enter,
    })
}

struct MouseEnter<'a, Message> {
    content: Element<'a, Message>,
    on_enter: Message,
}

/// Whether the mouse is over the content.
#[derive(Default)]
struct Over(bool);

impl<Message: Clone> Widget<Message, iced::Theme, iced::Renderer> for MouseEnter<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Over>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Over::default())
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
        if shell.is_event_captured() {
            return;
        }
        // The window's cursor follows the last finger too.
        let mouse = match event {
            Event::Touch(_) => false,
            Event::Mouse(_) => true,
            _ => crate::pointer::last_kind() == crate::pointer::Kind::Mouse,
        };
        let Over(over) = tree.state.downcast_mut::<Over>();
        let was_over = std::mem::replace(over, mouse && cursor.is_over(layout.bounds()));
        if *over && !was_over {
            shell.publish(self.on_enter.clone());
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

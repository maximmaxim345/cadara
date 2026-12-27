//! A press beside a focused text field that should leave it focused.

use crate::tab_between::IsFocused;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Id, Operation, Tree};
use iced::advanced::{mouse, renderer, Clipboard, Shell, Widget};
use iced::{Element, Event, Length, Rectangle, Size, Vector};

/// Wraps `content` so a press inside it that takes the focus from its text field `field` sends
/// `on_lost`, also when a widget inside captured the press, like a list a finger may scroll.
pub fn keep_focus<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    field: impl Into<Id>,
    on_lost: Message,
) -> Element<'a, Message> {
    Element::new(KeepFocus {
        content: content.into(),
        field: field.into(),
        on_lost,
    })
}

struct KeepFocus<'a, Message> {
    content: Element<'a, Message>,
    field: Id,
    on_lost: Message,
}

impl<Message> KeepFocus<'_, Message> {
    fn focused(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer) -> bool {
        let mut op = IsFocused {
            target: self.field.clone(),
            focused: false,
        };
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, &mut op);
        op.focused
    }
}

impl<Message: Clone> Widget<Message, iced::Theme, iced::Renderer> for KeepFocus<'_, Message> {
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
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
        self.content.as_widget_mut().layout(tree, renderer, limits)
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
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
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
            .operate(tree, layout, renderer, operation);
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
        let press = crate::pointer::Pointer::from_event(event, cursor).is_some_and(|p| {
            (p.phase == crate::pointer::Phase::Press
                || (p.kind == crate::pointer::Kind::Touch
                    && p.phase == crate::pointer::Phase::Release))
                && layout.bounds().contains(p.position)
        });
        let focused = press && self.focused(tree, layout, renderer);
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        if focused && !self.focused(tree, layout, renderer) {
            shell.publish(self.on_lost.clone());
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
        self.content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}

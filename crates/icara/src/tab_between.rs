//! Tab from one text field of a group to the next, inside the widget tree.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::{focusable, text_input, Focusable};
use iced::advanced::widget::{tree, Id, Operation, Tree};
use iced::advanced::{mouse, renderer, Clipboard, Shell, Widget};
use iced::keyboard::{self, key::Named, Key};
use iced::{Element, Event, Length, Rectangle, Size, Vector};

/// Wraps `content` so Tab in its field `from` focuses its field `to` with the text selected.
pub fn tab_to<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    from: impl Into<Id>,
    to: impl Into<Id>,
) -> Element<'a, Message> {
    Element::new(TabTo {
        content: content.into(),
        from: from.into(),
        to: to.into(),
    })
}

struct TabTo<'a, Message> {
    content: Element<'a, Message>,
    from: Id,
    to: Id,
}

/// Finds whether the focusable widget `target` has the focus.
pub(crate) struct IsFocused {
    pub(crate) target: Id,
    pub(crate) focused: bool,
}

impl Operation for IsFocused {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn focusable(&mut self, id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        self.focused |= id == Some(&self.target) && state.is_focused();
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for TabTo<'_, Message> {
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
        if let Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Tab),
            modifiers,
            ..
        }) = event
        {
            let mut from = IsFocused {
                target: self.from.clone(),
                focused: false,
            };
            let content = self.content.as_widget_mut();
            content.operate(tree, layout, renderer, &mut from);
            if from.focused && modifiers.is_empty() {
                content.operate(
                    tree,
                    layout,
                    renderer,
                    &mut focusable::focus(self.to.clone()),
                );
                content.operate(
                    tree,
                    layout,
                    renderer,
                    &mut text_input::select_all(self.to.clone()),
                );
                shell.capture_event();
                shell.request_redraw();
                return;
            }
        }
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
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

//! Tab from one text field of a group to the next, inside the widget tree.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::{focusable, text_input, Focusable};
use iced::advanced::widget::{tree, Id, Operation, Tree};
use iced::advanced::{mouse, renderer, Clipboard, Shell, Widget};
use iced::keyboard::{self, key::Named, Key, Modifiers};
use iced::{Element, Event, Length, Rectangle, Size, Vector};

/// Wraps `content` so Tab and Shift+Tab in one of its two `fields` focus the other with its text selected.
pub fn tab_between<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    fields: [Id; 2],
) -> Element<'a, Message> {
    Element::new(TabBetween {
        content: content.into(),
        fields: fields.into(),
        wraps: true,
    })
}

/// Wraps `content` so Tab in one of its `fields` focuses the one after it and Shift+Tab the one
/// before, with its text selected. Tab in the last and Shift+Tab in the first lead out of them.
pub fn tab_along<'a, Message: 'a, const N: usize>(
    content: impl Into<Element<'a, Message>>,
    fields: [Id; N],
) -> Element<'a, Message> {
    Element::new(TabBetween {
        content: content.into(),
        fields: fields.into(),
        wraps: false,
    })
}

struct TabBetween<'a, Message> {
    content: Element<'a, Message>,
    fields: Vec<Id>,
    /// Whether the first field follows the last.
    wraps: bool,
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

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for TabBetween<'_, Message> {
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
            let content = self.content.as_widget_mut();
            let mut focused = |field: &Id| {
                let mut found = IsFocused {
                    target: field.clone(),
                    focused: false,
                };
                content.operate(tree, layout, renderer, &mut found);
                found.focused
            };
            let count = self.fields.len();
            let to = self.fields.iter().position(&mut focused).and_then(|at| {
                let to = if modifiers.shift() {
                    at.checked_sub(1).or_else(|| self.wraps.then(|| count - 1))
                } else {
                    Some(at + 1).map(|to| if self.wraps { to % count } else { to })
                };
                self.fields.get(to?)
            });
            if let Some(to) = to.filter(|_| modifiers.difference(Modifiers::SHIFT).is_empty()) {
                content.operate(tree, layout, renderer, &mut focusable::focus(to.clone()));
                content.operate(
                    tree,
                    layout,
                    renderer,
                    &mut text_input::select_all(to.clone()),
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

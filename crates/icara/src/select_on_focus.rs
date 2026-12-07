//! Text inputs that select their whole value when a click focuses them.

use crate::pointer::{Kind, Phase, Pointer};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::widget::text_input;
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

type InputState = text_input::State<<iced::Renderer as iced::advanced::text::Renderer>::Paragraph>;

/// Wraps a text input so a click or tap that focuses it selects all of its text.
///
/// This is how CAD dialogs let typing replace a value. Publishes `on_focus` when it gains focus,
/// `on_blur` when it loses it and `on_escape` on Esc while focused.
pub fn select_on_focus<'a, Message: Clone + 'a>(
    input: text_input::TextInput<'a, Message>,
    on_focus: Option<Message>,
    on_blur: Option<Message>,
    on_escape: Option<Message>,
) -> Element<'a, Message> {
    Element::new(SelectOnFocus {
        input: input.into(),
        on_focus,
        on_blur,
        on_escape,
    })
}

struct SelectOnFocus<'a, Message> {
    input: Element<'a, Message>,
    on_focus: Option<Message>,
    on_blur: Option<Message>,
    on_escape: Option<Message>,
}

#[derive(Default)]
struct State {
    /// Where the press that focused the input happened, and its kind.
    focused_at: Option<(Point, Kind)>,
    focused: bool,
}

impl<Message: Clone> Widget<Message, iced::Theme, iced::Renderer> for SelectOnFocus<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.input)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.input));
    }

    fn size(&self) -> Size<Length> {
        self.input.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.input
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
        self.input.as_widget().draw(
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
        self.input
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
        let was_focused = tree.children[0]
            .state
            .downcast_ref::<InputState>()
            .is_focused();
        if was_focused
            && matches!(
                event,
                Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                    ..
                })
            )
        {
            if let Some(message) = self.on_escape.clone() {
                shell.publish(message);
            }
        }
        self.input.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let input = tree.children[0].state.downcast_mut::<InputState>();
        let state = tree.state.downcast_mut::<State>();
        if input.is_focused() != state.focused {
            state.focused = input.is_focused();
            let message = if state.focused {
                self.on_focus.clone()
            } else {
                self.on_blur.clone()
            };
            if let Some(message) = message {
                shell.publish(message);
            }
        }
        let Some(pointer) = Pointer::from_event(event, cursor) else {
            return;
        };
        let primary = pointer.kind == Kind::Touch || pointer.button == Some(mouse::Button::Left);
        match pointer.phase {
            Phase::Press if primary => {
                state.focused_at = (!was_focused && input.is_focused())
                    .then_some((pointer.position, pointer.kind));
            }
            Phase::Release if primary => {
                let clicked = state.focused_at.take().filter(|(from, kind)| {
                    *kind == pointer.kind && from.distance(pointer.position) <= kind.slop()
                });
                if clicked.is_some() && input.is_focused() {
                    input.select_all();
                    shell.request_redraw();
                }
            }
            _ => {}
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
        self.input.as_widget().mouse_interaction(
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
        self.input.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

//! Hover that a finger shows only while it is down.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{touch, Element, Event, Length, Rectangle, Size, Vector};
use std::collections::BTreeSet;

/// Wraps `content` so a lifted finger leaves no hover behind.
///
/// The window keeps the cursor where the last finger lifted, which would
/// keep a tip open and a row highlighted after a tap. Once every finger is
/// up the content sees the cursor levitate, until the mouse moves again.
/// A press anywhere in the content closes the tip an earlier press opened.
pub fn touch_hover<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(TouchHover {
        content: content.into(),
    })
}

struct TouchHover<'a, Message> {
    content: Element<'a, Message>,
}

#[derive(Default)]
struct State {
    fingers: BTreeSet<u64>,
    touched: bool,
}

impl State {
    fn cursor(&self, cursor: mouse::Cursor) -> mouse::Cursor {
        if self.touched && self.fingers.is_empty() {
            cursor.levitate()
        } else {
            cursor
        }
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for TouchHover<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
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
        let cursor = tree.state.downcast_ref::<State>().cursor(cursor);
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
        let kind = match event {
            Event::Touch(_) => Some(crate::pointer::Kind::Touch),
            Event::Mouse(_) => Some(crate::pointer::Kind::Mouse),
            _ => None,
        };
        crate::pointer::note_mouse(event);
        crate::pointer::note_press(event);
        // Hints read the device when the view is built, so a new one rebuilds it.
        if let Some(kind) = kind.filter(|kind| Some(*kind) != crate::pointer::noted_kind()) {
            crate::pointer::note_kind(kind);
            shell.invalidate_widgets();
        }
        // Ahead of the content, which may open a tip of its own on the same press.
        let pressed = matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(_))
                | Event::Touch(touch::Event::FingerPressed { .. })
        );
        if pressed && crate::press_tip::close_open() {
            shell.request_redraw();
        }
        let state = tree.state.downcast_mut::<State>();
        let cursor = match event {
            Event::Touch(touch) => {
                state.touched = true;
                match *touch {
                    touch::Event::FingerPressed { id, .. } => {
                        state.fingers.insert(id.0);
                    }
                    touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. } => {
                        state.fingers.remove(&id.0);
                        // The widget that kept the press may be gone.
                        crate::pointer::release_kept(id);
                    }
                    touch::Event::FingerMoved { .. } => {}
                }
                crate::pointer::note_touching(!state.fingers.is_empty());
                cursor
            }
            Event::Mouse(_) => {
                state.touched = false;
                cursor
            }
            _ => state.cursor(cursor),
        };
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
            tree.state.downcast_ref::<State>().cursor(cursor),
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

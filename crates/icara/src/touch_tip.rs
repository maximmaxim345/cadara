//! Tips a finger opens with a long press.

use crate::pointer::{Gesture, Tracker};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{touch, window, Element, Event, Length, Rectangle, Size, Vector};

/// Wraps `tooltip`, an iced tooltip, so a finger opens its tip only with a
/// long press, and lifting after the long press doesn't press what it covers.
pub fn touch_tip<'a, Message: 'a>(
    tooltip: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(TouchTip {
        content: tooltip.into(),
    })
}

struct TouchTip<'a, Message> {
    content: Element<'a, Message>,
}

#[derive(Default)]
struct State {
    tracker: Tracker,
    /// The finger down on the content held still long enough to open the tip.
    held: bool,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for TouchTip<'_, Message> {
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
        // The tip opening under the mouse takes the place of the one a press opened.
        if matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. }))
            && cursor.is_over(layout.bounds())
            && crate::press_tip::close_open()
        {
            shell.request_redraw();
        }
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        // The press is followed before the content captures it, the long press after the
        // content had its own chance at it.
        let pressed = matches!(event, Event::Touch(touch::Event::FingerPressed { .. }));
        if pressed {
            state.held = false;
            state
                .tracker
                .update(event, cursor, bounds, (false, true), shell);
        }
        let mut forwarded = event.clone();
        let mut content_cursor = cursor;
        match *event {
            Event::Touch(touch::Event::FingerLifted { id, position }) if state.held => {
                state.held = false;
                forwarded = Event::Touch(touch::Event::FingerLost { id, position });
                shell.request_redraw();
            }
            Event::Window(window::Event::RedrawRequested(_)) | Event::Mouse(_)
                if state.tracker.press().is_some() && !state.held =>
            {
                content_cursor = cursor.levitate();
            }
            _ => {}
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            &forwarded,
            layout,
            content_cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let state = tree.state.downcast_mut::<State>();
        let gesture = if pressed {
            None
        } else {
            state
                .tracker
                .update(event, cursor, bounds, (false, true), shell)
        };
        if let Some(Gesture::LongPress(_)) = gesture {
            state.held = true;
            shell.request_redraw();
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

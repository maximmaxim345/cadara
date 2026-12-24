//! Tips a finger opens with a long press.

use crate::pointer::{Gesture, Kind, Tracker};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{touch, Element, Event, Length, Point, Rectangle, Size, Vector};

/// Wraps `tooltip`, an iced tooltip showing `tip`, so a finger opens its tip only with a
/// long press, and lifting after the long press doesn't press what it covers.
pub fn touch_tip<'a, Message: 'a>(
    tip: crate::tooltip::TipOf,
    tooltip: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(TouchTip {
        tip,
        content: tooltip.into(),
    })
}

struct TouchTip<'a, Message> {
    tip: crate::tooltip::TipOf,
    content: Element<'a, Message>,
}

#[derive(Default)]
struct State {
    tracker: Tracker,
    /// The finger down on the content held still long enough to open the tip.
    held: bool,
}

impl State {
    /// Whether the press of `finger` at `position` is the one that opened the tip.
    fn held_by(&self, finger: touch::Finger, position: Point) -> bool {
        self.held
            && self
                .tracker
                .press()
                .is_some_and(|press| press.finger == finger && press.start == position)
    }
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
        operation.custom(None, layout.bounds(), &mut self.tip);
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
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        // The press is followed before the content captures it, the long press after the
        // content had its own chance at it.
        let pressed = if let Event::Touch(touch::Event::FingerPressed { id, position }) = *event {
            // A finger tap hands on the press it kept once the finger lifts.
            if state.held_by(id, position) {
                return;
            }
            state.held = false;
            state
                .tracker
                .update(event, cursor, bounds, (false, true), shell);
            true
        } else {
            if state.tracker.press().is_none() && cursor.is_over(bounds) {
                if let Some(press) = crate::pointer::kept() {
                    state.tracker.follow(press);
                }
            }
            false
        };
        let lifted = match *event {
            Event::Touch(touch::Event::FingerLifted { id, position }) if state.held => {
                shell.request_redraw();
                Some(Event::Touch(touch::Event::FingerLost { id, position }))
            }
            _ => None,
        };
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            lifted.as_ref().unwrap_or(event),
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if pressed {
            return;
        }
        let state = tree.state.downcast_mut::<State>();
        let was_held = state.held;
        let gesture = state
            .tracker
            .update(event, cursor, bounds, (false, true), shell);
        state.held = state.tracker.press().is_some()
            && (was_held || matches!(gesture, Some(Gesture::LongPress(_))));
        if state.held != was_held {
            shell.invalidate_layout();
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
        // The content still sees the finger as hover, so a button lights up under it.
        let held = tree.state.downcast_ref::<State>().held;
        if !held && crate::pointer::last_kind() == Kind::Touch {
            return None;
        }
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

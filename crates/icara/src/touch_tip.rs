//! Tips a finger opens with a long press and a press of the mouse closes.

use crate::pointer::{Gesture, Kind, Tracker};
use crate::tooltip::TIP_GAP;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{touch, Element, Event, Length, Point, Rectangle, Size, Vector};

/// Wraps `tooltip`, an iced tooltip showing `tip`, so a finger opens its tip only with a
/// long press, and lifting after the long press doesn't press what it covers. A press of the
/// mouse closes the tip until the mouse has left what it pressed.
pub fn touch_tip<'a, Message: 'a>(
    tip: crate::tooltip::TipOf,
    tooltip: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(TouchTip {
        tip,
        content: tooltip.into(),
        beside: None,
    })
}

/// A [`touch_tip`] of a tooltip that opens right of its content by `gap`, or close above or below it where the window has no room there.
pub fn touch_tip_beside<'a, Message: 'a>(
    tip: crate::tooltip::TipOf,
    tooltip: impl Into<Element<'a, Message>>,
    gap: f32,
) -> Element<'a, Message> {
    Element::new(TouchTip {
        tip,
        content: tooltip.into(),
        beside: Some(gap),
    })
}

struct TouchTip<'a, Message> {
    tip: crate::tooltip::TipOf,
    content: Element<'a, Message>,
    /// The gap to a tip right of the content, which moves where it doesn't fit there.
    beside: Option<f32>,
}

#[derive(Default)]
struct State {
    tracker: Tracker,
    /// The finger down on the content held still long enough to open the tip.
    held: bool,
    /// The state of the tooltip whose tip a press of the mouse closed.
    closed: Option<tree::State>,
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
        let was = tree.children.first().map(|content| content.tag);
        tree.diff_children(std::slice::from_ref(&self.content));
        if was != Some(self.content.as_widget().tag()) {
            tree.state.downcast_mut::<State>().closed = None;
        }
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
        // The tip opening under the mouse takes the place of the one a press opened.
        if matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. }))
            && cursor.is_over(layout.bounds())
            && crate::press_tip::close_open()
        {
            shell.request_redraw();
        }
        let bounds = layout.bounds();
        crate::pointer::note_mouse(event);
        // With the state it had, the tooltip sees the same mouse over it and asks for no new layout.
        if let Some(state) = tree.state.downcast_mut::<State>().closed.take() {
            tree.children[0].state = state;
            if !crate::pointer::rests_after_press() {
                shell.invalidate_layout();
                shell.request_redraw();
            }
        }
        if let (Event::Mouse(mouse::Event::ButtonPressed(_)), Some(at)) =
            (event, cursor.position_over(bounds))
        {
            crate::pointer::note_press_on(bounds, at);
            shell.invalidate_layout();
            shell.request_redraw();
        }
        let state = tree.state.downcast_mut::<State>();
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
        // The tip a tap opened inside the content shows alone, without the one under the finger.
        let alone = matches!(
            event,
            Event::Window(iced::window::Event::RedrawRequested(_))
        ) && !state.held
            && crate::pointer::last_kind() == Kind::Touch
            && crate::press_tip::tapped_open();
        let content_cursor = if alone {
            mouse::Cursor::Unavailable
        } else {
            cursor
        };
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            lifted.as_ref().unwrap_or(event),
            layout,
            content_cursor,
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
        if !held && crate::pointer::last_kind() == Kind::Touch && !crate::press_tip::tapped_open() {
            return None;
        }
        let closed = crate::pointer::rests_after_press();
        if closed {
            // The tooltip opens for any mouse over it, so it forgets that one until the next event.
            let fresh = self.content.as_widget().state();
            let state = std::mem::replace(&mut tree.children[0].state, fresh);
            let closed = &mut tree.state.downcast_mut::<State>().closed;
            closed.get_or_insert(state);
        }
        let tip = self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )?;
        let Some(gap) = self.beside.filter(|_| !closed) else {
            return Some(tip);
        };
        Some(overlay::Element::new(Box::new(Beside {
            tip,
            content: layout.bounds() + translation,
            gap,
        })))
    }
}

/// The overlay of an iced tooltip right of `content`, its tip moved where it would cover `content`.
struct Beside<'a, Message> {
    tip: overlay::Element<'a, Message, iced::Theme, iced::Renderer>,
    content: Rectangle,
    gap: f32,
}

impl<Message> overlay::Overlay<Message, iced::Theme, iced::Renderer> for Beside<'_, Message> {
    fn layout(&mut self, renderer: &iced::Renderer, window: Size) -> layout::Node {
        let node = self.tip.as_overlay_mut().layout(renderer, window);
        let mut layers = node.children().to_vec();
        // iced puts the tip over the overlays of its content.
        if let Some(tip) = layers.last_mut() {
            let size = tip.size();
            let right = self.content.x + self.content.width + self.gap;
            if right + size.width > window.width {
                let centered = self.content.center_x() - size.width / 2.0;
                let x = centered.clamp(0.0, (window.width - size.width).max(0.0));
                let above = self.content.y - TIP_GAP - size.height;
                let y = if above >= 0.0 {
                    above
                } else {
                    self.content.y + self.content.height + TIP_GAP
                };
                tip.move_to_mut(Point::new(x, y));
            }
        }
        layout::Node::with_children(node.size(), layers)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.tip
            .as_overlay()
            .draw(renderer, theme, style, layout, cursor);
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.tip
            .as_overlay_mut()
            .operate(layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        self.tip
            .as_overlay_mut()
            .update(event, layout, cursor, renderer, clipboard, shell);
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.tip
            .as_overlay()
            .mouse_interaction(layout, cursor, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.tip.as_overlay_mut().overlay(layout, renderer)
    }

    fn index(&self) -> f32 {
        self.tip.as_overlay().index()
    }
}

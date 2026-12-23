//! Tips a finger opens with a long press.

use crate::pointer::{Gesture, Tracker};
use crate::tooltip::TIP_GAP;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{touch, window, Element, Event, Length, Point, Rectangle, Size, Vector};

/// Wraps `tooltip`, an iced tooltip, so a finger opens its tip only with a
/// long press, and lifting after the long press doesn't press what it covers.
pub fn touch_tip<'a, Message: 'a>(
    tooltip: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(TouchTip {
        content: tooltip.into(),
        beside: None,
    })
}

/// A [`touch_tip`] of a tooltip that opens right of its content by `gap`, or close above or below it where the window has no room there.
pub fn touch_tip_beside<'a, Message: 'a>(
    tooltip: impl Into<Element<'a, Message>>,
    gap: f32,
) -> Element<'a, Message> {
    Element::new(TouchTip {
        content: tooltip.into(),
        beside: Some(gap),
    })
}

struct TouchTip<'a, Message> {
    content: Element<'a, Message>,
    /// The gap to a tip right of the content, which moves where it doesn't fit there.
    beside: Option<f32>,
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
        let tip = self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )?;
        let Some(gap) = self.beside else {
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

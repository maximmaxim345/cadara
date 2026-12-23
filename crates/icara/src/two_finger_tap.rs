//! A tap of two fingers anywhere on a page.

use crate::pointer::{TAP_SLOP, TAP_TIME};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::time::Instant;
use iced::{touch, Element, Event, Length, Point, Rectangle, Size, Vector};

/// Wraps `content` so two fingers that touch and lift in place within [`TAP_TIME`] send `on_tap`
/// and press nothing under them.
///
/// Until the tap is complete the content sees every event, so a scroll, a drag or a long press
/// goes on as without the wrapper.
pub fn two_finger_tap<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_tap: Option<Message>,
) -> Element<'a, Message> {
    Element::new(TwoFingerTap {
        content: content.into(),
        on_tap,
    })
}

struct TwoFingerTap<'a, Message> {
    content: Element<'a, Message>,
    on_tap: Option<Message>,
}

#[derive(Default)]
struct State {
    /// The fingers down with where they touched.
    down: Vec<(touch::Finger, Point)>,
    /// When the first finger touched, `None` once the fingers can no longer tap.
    since: Option<Instant>,
    /// The finger still down after a tap, whose events the content doesn't see.
    left: Option<touch::Finger>,
}

/// What a finger event means for the content.
enum Step {
    Pass,
    /// The event belongs to a finger the content lost already.
    Hide,
    /// The fingers tapped, so the content loses them.
    Tap(Vec<(touch::Finger, Point)>),
}

impl State {
    fn follow(&mut self, event: touch::Event, now: Instant) -> Step {
        let (touch::Event::FingerPressed { id, position }
        | touch::Event::FingerMoved { id, position }
        | touch::Event::FingerLifted { id, position }
        | touch::Event::FingerLost { id, position }) = event;
        match event {
            touch::Event::FingerPressed { .. } => {
                self.down.retain(|(finger, _)| *finger != id);
                self.left.take_if(|finger| *finger == id);
                match self.down.len() {
                    0 => self.since = Some(now),
                    1 => {}
                    _ => self.since = None,
                }
                self.down.push((id, position));
                Step::Pass
            }
            touch::Event::FingerMoved { .. } => {
                if self
                    .down
                    .iter()
                    .any(|(finger, from)| *finger == id && from.distance(position) > TAP_SLOP)
                {
                    self.since = None;
                }
                self.pass_unless_left(id)
            }
            touch::Event::FingerLifted { .. } => {
                let since = self.since.take();
                let fingers = self.down.clone();
                self.down.retain(|(finger, _)| *finger != id);
                if fingers.len() == 2
                    && since.is_some_and(|since| now.duration_since(since) <= TAP_TIME)
                {
                    self.left = self.down.first().map(|(finger, _)| *finger);
                    return Step::Tap(fingers);
                }
                self.end_left(id)
            }
            touch::Event::FingerLost { .. } => {
                self.since = None;
                self.down.retain(|(finger, _)| *finger != id);
                self.end_left(id)
            }
        }
    }

    fn pass_unless_left(&self, id: touch::Finger) -> Step {
        if self.left == Some(id) {
            Step::Hide
        } else {
            Step::Pass
        }
    }

    fn end_left(&mut self, id: touch::Finger) -> Step {
        if self.left.take_if(|finger| *finger == id).is_some() {
            Step::Hide
        } else {
            Step::Pass
        }
    }
}

impl<Message: Clone> Widget<Message, iced::Theme, iced::Renderer> for TwoFingerTap<'_, Message> {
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
        let step = match event {
            Event::Touch(touch) => state.follow(*touch, Instant::now()),
            _ => Step::Pass,
        };
        let mut update = |event: &Event, shell: &mut Shell<'_, Message>| {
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
        };
        match (step, &self.on_tap) {
            (Step::Tap(fingers), Some(on_tap)) => {
                for (id, position) in fingers {
                    let lost = Event::Touch(touch::Event::FingerLost { id, position });
                    let mut messages = Vec::new();
                    let mut inner = Shell::new(&mut messages);
                    update(&lost, &mut inner);
                    shell.merge(inner, std::convert::identity);
                }
                shell.publish(on_tap.clone());
                shell.capture_event();
            }
            (Step::Tap(_), None) => {
                // The content never lost these fingers, so it sees the last one lift too.
                state.left = None;
                update(event, shell);
            }
            (Step::Pass, _) => update(event, shell),
            (Step::Hide, _) => shell.capture_event(),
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

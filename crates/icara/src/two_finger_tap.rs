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
        editor: None,
    })
}

/// Finishes the editor before the action of a tap outside it.
///
/// The tapped control can precede the editor in the layout and send its message first.
/// When the commit changes the page or refuses the edit, it takes the whole tap.
/// A menu opened by a right press needs its target recorded before the same press
/// commits an edit that can rename it.
pub fn commit_before_tap<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    is_commit: fn(&Message) -> bool,
    takes_tap: bool,
    opens_menu: Option<fn(&Message) -> bool>,
) -> Element<'a, Message> {
    Element::new(TwoFingerTap {
        content: content.into(),
        on_tap: None,
        editor: Some(Editor {
            is_commit,
            takes_tap,
            opens_menu,
        }),
    })
}

struct Editor<Message> {
    is_commit: fn(&Message) -> bool,
    takes_tap: bool,
    opens_menu: Option<fn(&Message) -> bool>,
}

struct TwoFingerTap<'a, Message> {
    content: Element<'a, Message>,
    on_tap: Option<Message>,
    editor: Option<Editor<Message>>,
}

#[derive(Default)]
struct State {
    /// The fingers down with where they touched.
    down: Vec<(touch::Finger, Point)>,
    /// Once fingers overlap, neither may activate a control beside the editor on lift.
    multiple: bool,
    /// When the first finger touched, `None` once the fingers can no longer tap.
    since: Option<Instant>,
    /// The finger still down after a tap, whose events the content doesn't see.
    left: Option<touch::Finger>,
}

/// What a finger event means for the content.
enum Step {
    Pass,
    /// One finger lifted in place before the hold threshold.
    SingleTap,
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
                self.multiple = self.down.len() > 1;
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
                if since.is_some_and(|since| now.duration_since(since) <= TAP_TIME) {
                    if fingers.len() == 2 {
                        self.left = self.down.first().map(|(finger, _)| *finger);
                        return Step::Tap(fingers);
                    }
                    if matches!(fingers.as_slice(), [(finger, start)] if *finger == id && start.distance(position) <= TAP_SLOP)
                    {
                        return Step::SingleTap;
                    }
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
        let priority = match (&self.editor, event) {
            (Some(editor), Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))) => {
                editor.opens_menu.map(|open| (open, false))
            }
            (Some(_), Event::Touch(touch)) if state.multiple => {
                // A scrollable only remembers one position. Cancel the first finger before
                // the second can replace it and turn their separation into a scroll.
                state.left = None;
                if matches!(touch, touch::Event::FingerPressed { .. }) && state.down.len() == 2 {
                    let (id, position) = state.down[0];
                    update(
                        &Event::Touch(touch::Event::FingerLost { id, position }),
                        shell,
                    );
                }
                return;
            }
            (Some(editor), Event::Touch(touch::Event::FingerLifted { id, position })) => {
                // A plain button still fires on a lift inside it after a drag or hold.
                // Give it the same cancellation as the edit a tap would have finished.
                if !matches!(step, Step::SingleTap) {
                    update(
                        &Event::Touch(touch::Event::FingerLost {
                            id: *id,
                            position: *position,
                        }),
                        shell,
                    );
                    return;
                }
                Some((editor.is_commit, editor.takes_tap))
            }
            _ => None,
        };
        if let Some((first, takes_event)) = priority {
            if shell.is_event_captured() {
                update(event, shell);
                return;
            }
            let (captured, mut messages) =
                crate::scrollable::collect_messages(shell, |inner| update(event, inner));
            if captured {
                shell.capture_event();
            }
            if let Some(at) = messages.iter().position(first) {
                shell.publish(messages.remove(at));
                if takes_event {
                    shell.capture_event();
                    return;
                }
            }
            for message in messages {
                shell.publish(message);
            }
            return;
        }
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
            (Step::Pass | Step::SingleTap, _) => update(event, shell),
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

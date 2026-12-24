//! Reporting a tap that lands outside a widget.

use crate::pointer::{Kind, Phase, Pointer, TAP_TIME};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::time::Instant;
use iced::{Element, Event, Length, Rectangle, Size, Vector};

/// Wraps `content` so a click or tap outside it sends `on_tap`, if any.
///
/// A drag, a scroll or a long press outside sends nothing, and neither does a press a layer above
/// took.
pub fn tap_outside<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_tap: Option<Message>,
) -> Element<'a, Message> {
    Element::new(TapOutside {
        content: content.into(),
        on_tap,
    })
}

struct TapOutside<'a, Message> {
    content: Element<'a, Message>,
    on_tap: Option<Message>,
}

#[derive(Default)]
struct State {
    /// The press outside that may still become a tap.
    press: Option<(Pointer, Instant)>,
}

impl State {
    /// Whether `pointer` ends a tap that began outside.
    fn taps(&mut self, pointer: Pointer, over: bool) -> bool {
        match pointer.phase {
            Phase::Press => {
                // A second finger makes it a pinch.
                let pinch = self
                    .press
                    .is_some_and(|(press, _)| press.finger != pointer.finger);
                self.press = (!pinch && !over && pointer.is_primary_press())
                    .then(|| (pointer, Instant::now()));
                false
            }
            Phase::Move => {
                self.press.take_if(|(press, _)| {
                    press.finger == pointer.finger
                        && press.position.distance(pointer.position) > press.kind.slop()
                });
                false
            }
            Phase::Release => self
                .press
                .take_if(|(press, _)| press.finger == pointer.finger)
                .is_some_and(|(press, at)| press.kind == Kind::Mouse || at.elapsed() <= TAP_TIME),
            Phase::Cancel => {
                self.press = None;
                false
            }
        }
    }
}

impl<Message: Clone> Widget<Message, iced::Theme, iced::Renderer> for TapOutside<'_, Message> {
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
        match (&self.on_tap, Pointer::from_event(event, cursor)) {
            (Some(on_tap), Some(pointer)) => {
                if state.taps(pointer, cursor.is_over(layout.bounds())) {
                    shell.publish(on_tap.clone());
                }
            }
            (None, _) => state.press = None,
            _ => {}
        }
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

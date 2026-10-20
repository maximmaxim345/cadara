//! Content that takes a sideways finger swipe, like a carousel.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{touch, Element, Event, Length, Point, Rectangle, Size, Vector};

/// How far a finger travels sideways before its lift counts as a swipe.
const SWIPE: f32 = 40.0;

/// Wraps `content` so a finger swiping sideways across it sends `on_swipe`,
/// `true` for a swipe to the left, toward what comes next.
///
/// A finger press reaches `content` only once it lifts in place, so a swipe never presses it.
pub fn swipe<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    on_swipe: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(Swipe {
        content: crate::finger_tap(content),
        on_swipe: Box::new(move |left| Some(on_swipe(left))),
    })
}

/// Wraps `content` so a finger swiping to the left across it sends
/// `on_swipe`, while every finger event still reaches `content`.
pub fn swipe_left<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_swipe: Message,
) -> Element<'a, Message> {
    Element::new(Swipe {
        content: content.into(),
        on_swipe: Box::new(move |left| left.then(|| on_swipe.clone())),
    })
}

struct Swipe<'a, Message> {
    content: Element<'a, Message>,
    on_swipe: Box<dyn Fn(bool) -> Option<Message> + 'a>,
}

/// The finger that went down on the content and where.
#[derive(Default)]
struct State(Option<(touch::Finger, Point)>);

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Swipe<'_, Message> {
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
        match event {
            Event::Touch(touch::Event::FingerPressed { id, position })
                if layout.bounds().contains(*position) =>
            {
                state.0 = Some((*id, *position));
            }
            Event::Touch(touch::Event::FingerLifted { id, position }) => {
                if let Some((_, start)) = state.0.take_if(|(finger, _)| finger == id) {
                    let (dx, dy) = (position.x - start.x, position.y - start.y);
                    let swiped = dx.abs() > SWIPE && dy.abs() < dx.abs();
                    if let Some(message) = (swiped && !crate::pointer::claimed(*id))
                        .then(|| (self.on_swipe)(dx < 0.0))
                        .flatten()
                    {
                        shell.publish(message);
                    }
                }
            }
            Event::Touch(touch::Event::FingerLost { id, .. }) => {
                state.0.take_if(|(finger, _)| finger == id);
            }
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

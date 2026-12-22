//! Controls a finger hits from farther than they are drawn.

use crate::density::TOUCH_TARGET;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{touch, Element, Event, Length, Point, Rectangle, Size, Vector};

/// Wraps `content` so under touch density a press within a [`TOUCH_TARGET`]
/// square around it hits it, while it keeps its size and drawing.
pub fn hit_area<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let content = content.into();
    if crate::density::touch() {
        Element::new(HitArea { content })
    } else {
        content
    }
}

struct HitArea<'a, Message> {
    content: Element<'a, Message>,
}

/// The cursor the content sees: a cursor in the reach of `bounds` but outside them moves onto
/// their nearest point, by the returned shift.
fn reach(cursor: mouse::Cursor, bounds: Rectangle) -> (mouse::Cursor, Vector) {
    let Some(at) = cursor.position() else {
        return (cursor, Vector::ZERO);
    };
    let grow = |side: f32| ((TOUCH_TARGET - side) / 2.0).max(0.0);
    let reach = bounds.expand(iced::Padding::from([
        grow(bounds.height),
        grow(bounds.width),
    ]));
    let squeezed = bounds.width < 1.0 || bounds.height < 1.0;
    if squeezed || bounds.contains(at) || !reach.contains(at) {
        return (cursor, Vector::ZERO);
    }
    let inner = bounds.shrink(0.5);
    let near = Point::new(
        at.x.clamp(inner.x, inner.x + inner.width),
        at.y.clamp(inner.y, inner.y + inner.height),
    );
    (mouse::Cursor::Available(near), near - at)
}

fn shifted(event: &Event, shift: Vector) -> Event {
    use touch::Event::{FingerLifted, FingerLost, FingerMoved, FingerPressed};
    match *event {
        Event::Touch(FingerPressed { id, position }) => Event::Touch(FingerPressed {
            id,
            position: position + shift,
        }),
        Event::Touch(FingerMoved { id, position }) => Event::Touch(FingerMoved {
            id,
            position: position + shift,
        }),
        Event::Touch(FingerLifted { id, position }) => Event::Touch(FingerLifted {
            id,
            position: position + shift,
        }),
        Event::Touch(FingerLost { id, position }) => Event::Touch(FingerLost {
            id,
            position: position + shift,
        }),
        _ => event.clone(),
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for HitArea<'_, Message> {
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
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
        self.content.as_widget_mut().layout(tree, renderer, limits)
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
        let (cursor, _) = reach(cursor, layout.bounds());
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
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
            .operate(tree, layout, renderer, operation);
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
        // A neighbor that took the event already keeps the overlap of both reaches.
        let (cursor, shift) = if shell.is_event_captured() {
            (cursor, Vector::ZERO)
        } else {
            reach(cursor, layout.bounds())
        };
        let event = shifted(event, shift);
        self.content.as_widget_mut().update(
            tree, &event, layout, cursor, renderer, clipboard, shell, viewport,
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
        let (cursor, _) = reach(cursor, layout.bounds());
        self.content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}

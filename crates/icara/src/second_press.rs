//! The second press of a double click on something the first press replaced or covered.

use crate::pointer::{self, Gesture, Kind, NotedPress, Tracker};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{Element, Event, Length, Rectangle, Size, Vector};

/// Sends `on_second` for the second press of a double click on `content`, which the first opened.
///
/// That press does nothing to what `content` has there. A finger sends it with its second tap, once
/// it lifts. With `None` a second press does nothing at all.
pub fn second_press<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_second: Option<Message>,
) -> Element<'a, Message> {
    Element::new(SecondPress {
        content: content.into(),
        on_second,
    })
}

struct SecondPress<'a, Message> {
    content: Element<'a, Message>,
    on_second: Option<Message>,
}

struct State {
    /// The press that opened the content, until the next one.
    first: Option<NotedPress>,
    /// The second press of a finger, until it lifts or can't become a tap anymore.
    second: Tracker,
}

impl<Message: Clone> Widget<Message, iced::Theme, iced::Renderer> for SecondPress<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            first: pointer::last_press(),
            second: Tracker::default(),
        })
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
        if let Some(press) = pointer::press_of(event) {
            state.second = Tracker::default();
            let second = (state.first.take()).is_some_and(|first| first.doubled_by(&press));
            if second && cursor.is_over(bounds) && !shell.is_event_captured() {
                if press.kind() == Kind::Touch {
                    let _ = (state.second).update(event, cursor, bounds, (true, false), shell);
                } else if let Some(message) = &self.on_second {
                    shell.publish(message.clone());
                }
                shell.capture_event();
                return;
            }
        } else if state.second.press().is_some() {
            let gesture = (state.second).update(event, cursor, bounds, (true, false), shell);
            if matches!(gesture, Some(Gesture::Tap { .. })) {
                if let Some(message) = &self.on_second {
                    shell.publish(message.clone());
                }
                return;
            }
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

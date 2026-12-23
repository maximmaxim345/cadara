//! An area that acts on mouse presses and on finger taps and long presses.

use crate::pointer::{Gesture, Tracker};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::widget::container;
use iced::{touch, Element, Event, Length, Point, Rectangle, Size, Vector};

/// Wraps `content` so presses on it send messages, like a mouse area that
/// leaves finger drags to the list it sits in.
///
/// A mouse acts on the press, or on the release for `on_click`. A finger
/// acts on a tap (`on_tap_maybe`, else `on_press` or `on_click`) and a long press
/// (`on_long_press`, else `on_right_press`), so a finger that starts a
/// scroll on it sends nothing.
#[must_use]
pub fn tap_area<'a, Message>(content: impl Into<Element<'a, Message>>) -> TapArea<'a, Message> {
    TapArea {
        content: content.into(),
        on_press: None,
        on_click: None,
        on_tap: None,
        on_double_click: None,
        on_right_press: None,
        on_long_press: None,
        on_menu: None,
        on_finger_drag: None,
        interaction: None,
        style: None,
    }
}

/// An area from [`tap_area`].
pub struct TapArea<'a, Message> {
    content: Element<'a, Message>,
    on_press: Option<Message>,
    on_click: Option<Message>,
    on_tap: Option<Message>,
    on_double_click: Option<Message>,
    on_right_press: Option<Message>,
    on_long_press: Option<Message>,
    on_menu: Option<Box<dyn Fn(Point) -> Message + 'a>>,
    on_finger_drag: Option<Message>,
    interaction: Option<mouse::Interaction>,
    style: Option<Box<dyn Fn(bool) -> container::Style + 'a>>,
}

impl<'a, Message> TapArea<'a, Message> {
    /// Sends `message` on a left press, and on a tap unless [`Self::on_tap_maybe`] sets one.
    #[must_use]
    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    /// Sends `message` on a left press released over the area, like a button,
    /// and on a tap unless [`Self::on_tap_maybe`] sets one.
    #[must_use]
    pub fn on_click(mut self, message: Message) -> Self {
        self.on_click = Some(message);
        self
    }

    /// Sends `message`, if any, on a tap in place of the press or click message.
    #[must_use]
    pub fn on_tap_maybe(mut self, message: Option<Message>) -> Self {
        self.on_tap = message;
        self
    }

    /// Sends `message` on a double click or a double tap.
    #[must_use]
    pub fn on_double_click(mut self, message: Message) -> Self {
        self.on_double_click = Some(message);
        self
    }

    /// Sends `message` on a right press, and on a long press unless [`Self::on_long_press`] is set.
    #[must_use]
    pub fn on_right_press(mut self, message: Message) -> Self {
        self.on_right_press = Some(message);
        self
    }

    /// Sends `message` on a long press in place of the right press message.
    #[must_use]
    pub fn on_long_press(mut self, message: Message) -> Self {
        self.on_long_press = Some(message);
        self
    }

    /// Sends `message`, if any, on a long press in place of the right press message.
    #[must_use]
    pub fn on_long_press_maybe(mut self, message: Option<Message>) -> Self {
        self.on_long_press = message;
        self
    }

    /// Sends `message` of the pointer's position on a right press or a long press, for a menu there.
    #[must_use]
    pub fn on_menu(mut self, message: impl Fn(Point) -> Message + 'a) -> Self {
        self.on_menu = Some(Box::new(message));
        self
    }

    /// Sends `message` when a finger pressed on the area travels past the tap slop, to start a
    /// drag, in place of a scroll of the list around it.
    #[must_use]
    pub fn on_finger_drag(mut self, message: Message) -> Self {
        self.on_finger_drag = Some(message);
        self
    }

    /// Draws a background behind the content, `style(hovered)` while the mouse is over it.
    #[must_use]
    pub fn style(mut self, style: impl Fn(bool) -> container::Style + 'a) -> Self {
        self.style = Some(Box::new(style));
        self
    }

    /// The cursor shown over the area.
    #[must_use]
    pub const fn interaction(mut self, interaction: mouse::Interaction) -> Self {
        self.interaction = Some(interaction);
        self
    }

    /// What a right press at `at` sends, or a long press of a `finger`.
    fn menu_press(&self, at: Point, finger: bool) -> Option<Message>
    where
        Message: Clone,
    {
        self.on_long_press
            .as_ref()
            .filter(|_| finger)
            .or(self.on_right_press.as_ref())
            .cloned()
            .or_else(|| self.on_menu.as_ref().map(|message| message(at)))
    }
}

#[derive(Default)]
struct State {
    previous_click: Option<mouse::Click>,
    /// A left press on the area waits for its release, for `on_click`.
    clicking: bool,
    tracker: Tracker,
}

impl<Message: Clone> Widget<Message, iced::Theme, iced::Renderer> for TapArea<'_, Message> {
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
        if let Some(style) = &self.style {
            let bounds = layout.bounds();
            container::draw_background(renderer, &style(cursor.is_over(bounds)), bounds);
        }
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
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let on_tap = self
            .on_tap
            .as_ref()
            .or(self.on_press.as_ref())
            .or(self.on_click.as_ref());
        let tap = on_tap.is_some();
        let long_press =
            self.on_long_press.is_some() || self.on_right_press.is_some() || self.on_menu.is_some();
        let pressed = state.tracker.press().copied();
        let gesture = state
            .tracker
            .update(event, cursor, bounds, (tap, long_press), shell);
        if let (Some(message), Some(press), Event::Touch(touch::Event::FingerMoved { id, .. })) =
            (&self.on_finger_drag, pressed, event)
        {
            if press.finger == *id && state.tracker.press().is_none() {
                shell.publish(message.clone());
                shell.capture_event();
                return;
            }
        }
        match gesture {
            Some(Gesture::Tap { double, .. }) => {
                if let Some(message) = on_tap {
                    shell.publish(message.clone());
                }
                if let Some(message) = self.on_double_click.as_ref().filter(|_| double) {
                    shell.publish(message.clone());
                }
                return;
            }
            Some(Gesture::LongPress(at)) => {
                if let Some(message) = self.menu_press(at, true) {
                    shell.publish(message);
                }
                return;
            }
            None => {}
        }
        if shell.is_event_captured() {
            return;
        }
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
        ) {
            if std::mem::take(&mut state.clicking) && cursor.is_over(bounds) {
                if let Some(message) = &self.on_click {
                    shell.publish(message.clone());
                    shell.capture_event();
                }
            }
            return;
        }
        let Some(position) = cursor.position_over(bounds) else {
            return;
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if self.on_click.is_some() {
                    state.clicking = true;
                    shell.capture_event();
                }
                if let Some(message) = &self.on_press {
                    shell.publish(message.clone());
                    shell.capture_event();
                }
                if let Some(message) = &self.on_double_click {
                    let click =
                        mouse::Click::new(position, mouse::Button::Left, state.previous_click);
                    if click.kind() == mouse::click::Kind::Double {
                        shell.publish(message.clone());
                    }
                    state.previous_click = Some(click);
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                if let Some(message) = self.menu_press(position, false) {
                    shell.publish(message);
                    shell.capture_event();
                }
            }
            _ => {}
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
        let content = self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        );
        match self.interaction {
            Some(interaction)
                if content == mouse::Interaction::None && cursor.is_over(layout.bounds()) =>
            {
                interaction
            }
            _ => content,
        }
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

impl<'a, Message: Clone + 'a> From<TapArea<'a, Message>> for Element<'a, Message> {
    fn from(area: TapArea<'a, Message>) -> Self {
        Self::new(area)
    }
}

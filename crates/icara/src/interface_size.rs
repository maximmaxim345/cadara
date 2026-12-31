//! The page drawn larger than the system asks for (`docs/specs/settings.md`, Size of the interface).

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{keyboard, window, Element, Event, Length, Rectangle, Size, Vector};
use std::cell::Cell;

thread_local! {
    /// How many times larger the page that heard of the last event is drawn.
    static DRAWN: Cell<f32> = const { Cell::new(1.0) };
}

/// Wraps `content`, the whole page, which iced draws `scale` times as large.
///
/// iced hands out how far a touchpad scrolled in pixels of the screen. The content gets it in its
/// own larger pixels, so a list still follows the fingers, and [`zoom_pixels`] gives them back.
///
/// A key that changes the size ([`size_key`](crate::size_key())) reaches the content without the
/// sign it types, which a field with the caret would write.
pub fn interface_size<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    scale: f32,
) -> InterfaceSize<'a, Message> {
    InterfaceSize {
        content: content.into(),
        scale,
        window: None,
    }
}

type OnWindow<Message> = fn(Size) -> Message;

/// See [`interface_size`].
pub struct InterfaceSize<'a, Message> {
    content: Element<'a, Message>,
    scale: f32,
    window: Option<(Size, OnWindow<Message>)>,
}

impl<Message> InterfaceSize<'_, Message> {
    /// Sends the size of the window, in pixels of the system, where it is not the `known` one.
    ///
    /// iced divides the size in its resize event by the scale of that moment, which the shell may
    /// have changed before the event reaches it. The size a page is laid out in always goes with
    /// the scale it was built for.
    #[must_use]
    pub fn on_window(mut self, known: Size, message: OnWindow<Message>) -> Self {
        self.window = Some((known, message));
        self
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for InterfaceSize<'_, Message> {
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
        if let (Event::Window(window::Event::RedrawRequested(_)), Some((known, message))) =
            (event, self.window)
        {
            let window = viewport.size() * self.scale;
            // The window is a whole number of pixels wide, which the scales don't divide evenly.
            if (window.width - known.width).abs() > 1.0
                || (window.height - known.height).abs() > 1.0
            {
                shell.publish(message(window));
            }
        }
        DRAWN.set(self.scale);
        let changed = scrolled(event, self.scale).or_else(|| without_text(event));
        self.content.as_widget_mut().update(
            tree,
            changed.as_ref().unwrap_or(event),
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

/// `event` in the pixels of a page `scale` times as large, `None` where it stays as it is.
fn scrolled(event: &Event, scale: f32) -> Option<Event> {
    let Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x, y },
    }) = event
    else {
        return None;
    };
    let delta = mouse::ScrollDelta::Pixels {
        x: x / scale,
        y: y / scale,
    };
    Some(Event::Mouse(mouse::Event::WheelScrolled { delta }))
}

/// The key press of `event` without its text where it changes the size of the interface.
fn without_text(event: &Event) -> Option<Event> {
    crate::size_key(event)?;
    let mut event = event.clone();
    if let Event::Keyboard(keyboard::Event::KeyPressed { text, .. }) = &mut event {
        *text = None;
    }
    Some(event)
}

/// How far `delta` scrolled up in pixels of the screen, a line of a wheel as 40, for a widget that
/// zooms by it: as fast in a page drawn larger, whose own pixels are fewer.
#[must_use]
pub fn zoom_pixels(delta: mouse::ScrollDelta) -> f32 {
    match delta {
        mouse::ScrollDelta::Lines { y, .. } => y * 40.0,
        mouse::ScrollDelta::Pixels { y, .. } => y * DRAWN.get(),
    }
}

impl<'a, Message: 'a> From<InterfaceSize<'a, Message>> for Element<'a, Message> {
    fn from(page: InterfaceSize<'a, Message>) -> Self {
        Self::new(page)
    }
}

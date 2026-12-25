//! An event shield for floating layers stacked over the viewport.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, renderer, Clipboard, Shell, Widget};
use iced::{touch, Element, Event, Length, Point, Rectangle, Size, Vector};

/// Wraps a floating layer so pointer input over it never reaches the
/// viewport underneath.
///
/// Captures presses, finger touches and wheel scrolls inside the layer
/// bounds. Releases and moves stay uncaptured so a drag started on the
/// viewport still ends when the cursor lands on a panel, and the viewport
/// ignores the moves of a finger it never saw touch down.
pub fn shield<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Shield {
        content: content.into(),
        on_press: None,
    })
}

/// A [`shield`] that also sends `on_press` with where a left press or finger press on it landed,
/// in window coordinates.
pub fn backdrop<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    on_press: impl Fn(Point) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(Shield {
        content: content.into(),
        on_press: Some(Box::new(on_press)),
    })
}

/// `content` drawn as it is, with no press, hover or key reaching it.
pub fn inert<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    iced::widget::stack![
        crate::focus::unreachable(content),
        iced::widget::opaque(
            iced::widget::space()
                .width(Length::Fill)
                .height(Length::Fill)
        ),
    ]
    .into()
}

/// The panel `content`, faded with no press or hover reaching it while `waiting`. It keeps what
/// it scrolled to either way.
pub fn waiting_panel<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    waiting: bool,
) -> Element<'a, Message> {
    veiled(content, waiting, crate::theme::RADIUS_XL)
}

/// Like [`waiting_panel`], for one floating button.
pub fn waiting_button<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    waiting: bool,
) -> Element<'a, Message> {
    veiled(content, waiting, crate::floating::FLOATING_HEIGHT / 2.0)
}

fn veiled<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    waiting: bool,
    radius: f32,
) -> Element<'a, Message> {
    let cover = waiting.then(|| {
        iced::widget::opaque(
            iced::widget::container(iced::widget::space())
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| crate::theme::waiting_style(radius)),
        )
    });
    iced::widget::stack![content.into(), iced::widget::container(cover)].into()
}

struct Shield<'a, Message> {
    content: Element<'a, Message>,
    on_press: Option<Box<dyn Fn(Point) -> Message + 'a>>,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Shield<'_, Message> {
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
        let shielded = match event {
            Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. }) => {
                cursor.is_over(layout.bounds())
            }
            Event::Touch(touch::Event::FingerPressed { position, .. }) => {
                layout.bounds().contains(*position)
            }
            _ => false,
        };
        let pressed_at = match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                cursor.position_over(layout.bounds())
            }
            Event::Touch(touch::Event::FingerPressed { position, .. })
                if layout.bounds().contains(*position) =>
            {
                Some(*position)
            }
            _ => None,
        };
        if let (Some(on_press), Some(at)) = (&self.on_press, pressed_at) {
            shell.publish(on_press(at));
        }

        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );

        if shielded {
            shell.capture_event();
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
        let interaction = self
            .content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer);

        if interaction == mouse::Interaction::None && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Idle
        } else {
            interaction
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}

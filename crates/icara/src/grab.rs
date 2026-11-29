//! A press that grabs its content for a drag the viewport underneath follows.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, renderer, Clipboard, Shell, Widget};
use iced::{touch, Element, Event, Length, Rectangle, Size, Vector};

/// Sends `on_press` for a left press or a finger press on `content`, keeping the press from it,
/// and `on_release` for a left release or the pressing finger's lift over it.
///
/// A left press is kept from the viewport too, a finger press reaches it so
/// the viewport follows that finger. Moves and the release stay uncaptured,
/// so the viewport follows the drag and decides whether it was a click.
/// `on_release` arrives after the viewport saw the release, so a release in
/// the same frame as the press can still end the grab.
pub fn grab<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_press: Message,
    on_release: Message,
) -> Element<'a, Message> {
    Element::new(Grab {
        content: content.into(),
        on_press,
        on_release,
    })
}

/// The finger that pressed the content, whose lift alone releases it.
#[derive(Default)]
struct Pressing(Option<touch::Finger>);

struct Grab<'a, Message> {
    content: Element<'a, Message>,
    on_press: Message,
    on_release: Message,
}

impl<Message: Clone> Widget<Message, iced::Theme, iced::Renderer> for Grab<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Pressing>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Pressing::default())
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
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if cursor.is_over(layout.bounds()) =>
            {
                shell.publish(self.on_press.clone());
                shell.capture_event();
                return;
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if cursor.is_over(layout.bounds()) =>
            {
                shell.publish(self.on_release.clone());
            }
            Event::Touch(touch::Event::FingerPressed { id, position })
                if layout.bounds().contains(*position) && !shell.is_event_captured() =>
            {
                tree.state.downcast_mut::<Pressing>().0 = Some(*id);
                shell.publish(self.on_press.clone());
                return;
            }
            Event::Touch(
                lift @ (touch::Event::FingerLifted { id, position }
                | touch::Event::FingerLost { id, position }),
            ) if tree.state.downcast_ref::<Pressing>().0 == Some(*id) => {
                tree.state.downcast_mut::<Pressing>().0 = None;
                if matches!(lift, touch::Event::FingerLifted { .. })
                    && layout.bounds().contains(*position)
                {
                    shell.publish(self.on_release.clone());
                }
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
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::None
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
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

//! The grab bar on top of a bottom sheet, which drags the sheet between its heights.

use crate::theme::OUTLINE;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Tree};
use iced::advanced::{mouse, renderer, Clipboard, Shell, Widget};
use iced::{touch, Color, Element, Event, Length, Rectangle, Size};

/// Height of the bar, room for a finger.
const HEIGHT: f32 = 20.0;
/// Size of the drawn handle.
const HANDLE: Size = Size::new(38.0, 5.0);

/// A bar drawing a short handle, sending `on_drag` with how far a press on it
/// moved down so far, and `on_release` with the whole distance when it lifts.
pub fn drag_bar<'a, Message: 'a>(
    on_drag: impl Fn(f32) -> Message + 'a,
    on_release: impl Fn(f32) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(DragBar {
        on_drag: Box::new(on_drag),
        on_release: Box::new(on_release),
    })
}

struct DragBar<'a, Message> {
    on_drag: Box<dyn Fn(f32) -> Message + 'a>,
    on_release: Box<dyn Fn(f32) -> Message + 'a>,
}

/// The pointer holding the bar and the height it pressed at.
#[derive(Default)]
struct State(Option<(Option<touch::Finger>, f32)>);

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for DragBar<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(HEIGHT))
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(Length::Fill, Length::Fixed(HEIGHT), Size::ZERO))
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let bounds = layout.bounds();
        renderer.fill_quad(
            renderer::Quad {
                bounds: Rectangle {
                    x: bounds.center_x() - HANDLE.width / 2.0,
                    y: bounds.center_y() - HANDLE.height / 2.0,
                    width: HANDLE.width,
                    height: HANDLE.height,
                },
                border: iced::Border::default().rounded(HANDLE.height / 2.0),
                ..renderer::Quad::default()
            },
            Color { a: 0.45, ..OUTLINE },
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        match (event, state.0) {
            (Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), None) => {
                if let Some(at) = cursor.position_over(bounds) {
                    state.0 = Some((None, at.y));
                    shell.capture_event();
                }
            }
            (Event::Touch(touch::Event::FingerPressed { id, position }), None)
                if bounds.contains(*position) =>
            {
                state.0 = Some((Some(*id), position.y));
                shell.capture_event();
            }
            (Event::Mouse(mouse::Event::CursorMoved { position }), Some((None, start))) => {
                shell.publish((self.on_drag)(position.y - start));
                shell.capture_event();
            }
            (
                Event::Touch(touch::Event::FingerMoved { id, position }),
                Some((Some(finger), start)),
            ) if *id == finger => {
                shell.publish((self.on_drag)(position.y - start));
                shell.capture_event();
            }
            (
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                Some((None, start)),
            ) => {
                let y = cursor.position().map_or(start, |p| p.y);
                state.0 = None;
                shell.publish((self.on_release)(y - start));
                shell.capture_event();
            }
            (
                Event::Touch(
                    touch::Event::FingerLifted { id, position }
                    | touch::Event::FingerLost { id, position },
                ),
                Some((Some(finger), start)),
            ) if *id == finger => {
                state.0 = None;
                shell.publish((self.on_release)(position.y - start));
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if tree.state.downcast_ref::<State>().0.is_some() {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::None
        }
    }
}

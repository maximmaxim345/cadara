//! Rings naming places over the viewport.

use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{mouse, Element, Length, Point, Rectangle, Renderer, Theme, Vector};

const RADIUS: f32 = 7.0;

struct RingMarks(Vec<(Point, bool)>);

/// A window-sized layer with a ring around each place, a strong one where `true`.
#[must_use]
pub fn ring_marks<'a, Message: 'a>(places: Vec<(Point, bool)>) -> Element<'a, Message> {
    canvas::Canvas::new(RingMarks(places))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

impl<Message> canvas::Program<Message> for RingMarks {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let origin = Vector::new(bounds.x, bounds.y);
        for &(place, strong) in &self.0 {
            let ring = Path::circle(place - origin, if strong { RADIUS + 2.0 } else { RADIUS });
            let width = if strong { 3.0 } else { 2.0 };
            for (color, width) in [
                (crate::theme::INVERSE_INK, width + 2.5),
                (crate::theme::DANGER, width),
            ] {
                let stroke = Stroke::default().with_color(color).with_width(width);
                frame.stroke(&ring, stroke);
            }
        }
        vec![frame.into_geometry()]
    }
}

//! A measured distance drawn over the viewport.

use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{mouse, Element, Length, Point, Rectangle, Renderer, Theme, Vector};

struct DimensionLine {
    from: Point,
    to: Point,
}

/// A window-sized layer with a line from `from` to `to` and a tick across each end.
#[must_use]
pub fn dimension_line<'a, Message: 'a>(from: Point, to: Point) -> Element<'a, Message> {
    canvas::Canvas::new(DimensionLine { from, to })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

impl<Message> canvas::Program<Message> for DimensionLine {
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
        let (from, to) = (self.from - origin, self.to - origin);
        let along = to - from;
        let length = along.x.hypot(along.y).max(f32::EPSILON);
        let across = Vector::new(-along.y / length * 6.0, along.x / length * 6.0);
        let path = Path::new(|b| {
            b.move_to(from);
            b.line_to(to);
            for end in [from, to] {
                b.move_to(end + across);
                b.line_to(end - across);
            }
        });
        frame.stroke(
            &path,
            Stroke::default()
                .with_color(crate::theme::INVERSE_INK)
                .with_width(4.0),
        );
        frame.stroke(
            &path,
            Stroke::default()
                .with_color(crate::theme::INK)
                .with_width(1.5),
        );
        vec![frame.into_geometry()]
    }
}

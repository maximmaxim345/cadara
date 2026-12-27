//! Scrolls a list until a field inside it shows, as a new row opened for typing.

use iced::advanced::widget::operation::scrollable::{scroll_by, AbsoluteOffset, Scrollable};
use iced::advanced::widget::operation::{Focusable, Outcome};
use iced::advanced::widget::{operate, Id, Operation};
use iced::{Rectangle, Vector};

/// Scrolls the vertical scrollable `list` as little as needed until the field or container `field` inside it
/// shows, with half the field's height to spare above and below. Nothing moves while it shows.
pub fn show_field<Message: Send + 'static>(
    list: impl Into<Id> + 'static,
    field: impl Into<Id> + 'static,
) -> iced::Task<Message> {
    operate(show_field_operation(list, field)).discard()
}

/// The widget operation of [`show_field`].
#[must_use]
pub fn show_field_operation(list: impl Into<Id>, field: impl Into<Id>) -> impl Operation {
    ShowField {
        list: list.into(),
        field: field.into(),
        view: None,
        found: None,
    }
}

struct ShowField {
    list: Id,
    field: Id,
    /// The list's bounds and how far it is scrolled.
    view: Option<(Rectangle, Vector)>,
    /// The field's bounds in the unscrolled list.
    found: Option<Rectangle>,
}

impl Operation for ShowField {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id == Some(&self.list) {
            self.view = Some((bounds, translation));
        }
    }

    fn focusable(&mut self, id: Option<&Id>, bounds: Rectangle, _state: &mut dyn Focusable) {
        self.container(id, bounds);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&self.field) {
            self.found = Some(bounds);
        }
    }

    fn finish(&self) -> Outcome<()> {
        let (Some((list, scrolled)), Some(field)) = (self.view, self.found) else {
            return Outcome::None;
        };
        let spare = field.height / 2.0;
        let above = field.y - spare - scrolled.y - list.y;
        let below = field.y + field.height + spare - scrolled.y - (list.y + list.height);
        let y = if above < 0.0 { above } else { below.max(0.0) };
        if y == 0.0 {
            return Outcome::None;
        }
        Outcome::Chain(Box::new(scroll_by(
            self.list.clone(),
            AbsoluteOffset { x: 0.0, y },
        )))
    }
}

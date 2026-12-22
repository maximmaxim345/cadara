//! Scrolls a list so a text field in it shows.

use iced::advanced::widget::operation::scrollable::{self, AbsoluteOffset, Scrollable};
use iced::advanced::widget::operation::{Outcome, TextInput};
use iced::advanced::widget::{Id, Operation};
use iced::{Rectangle, Vector};

/// Kept free above and below the field.
const MARGIN: f32 = 6.0;

/// Scrolls the scrollable `list` just as far as the text field `field` in it needs to show.
pub fn show_field<T: Send + 'static>(
    list: impl Into<Id>,
    field: impl Into<Id>,
) -> impl Operation<T> {
    ShowField {
        list: list.into(),
        field: field.into(),
        seen: None,
        entering: false,
        inside: false,
        bounds: None,
    }
}

struct ShowField {
    list: Id,
    field: Id,
    /// What of the list's content shows, where the content lies unscrolled.
    seen: Option<Rectangle>,
    /// The list was visited last, so the widgets in it come next.
    entering: bool,
    inside: bool,
    bounds: Option<Rectangle>,
}

impl<T: Send + 'static> Operation<T> for ShowField {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
        let inside = std::mem::take(&mut self.entering) || self.inside;
        let outer = std::mem::replace(&mut self.inside, inside);
        operate(self);
        self.inside = outer;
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
            self.seen = Some(bounds + translation);
            self.entering = true;
        }
    }

    fn text_input(&mut self, id: Option<&Id>, bounds: Rectangle, _state: &mut dyn TextInput) {
        if self.inside && id == Some(&self.field) {
            self.bounds = Some(bounds);
        }
    }

    fn finish(&self) -> Outcome<T> {
        let (Some(seen), Some(field)) = (self.seen, self.bounds) else {
            return Outcome::None;
        };
        let field = field.expand(MARGIN);
        let above = field.y - seen.y;
        let below = field.y + field.height - (seen.y + seen.height);
        let y = if above < 0.0 {
            above
        } else {
            below.clamp(0.0, above)
        };
        Outcome::Chain(Box::new(scrollable::scroll_by(
            self.list.clone(),
            AbsoluteOffset { x: 0.0, y },
        )))
    }
}

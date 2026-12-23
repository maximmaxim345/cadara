//! Scrolls a list so one of its items shows.

use iced::advanced::widget::operation::{scrollable, Operation, Outcome, Scrollable};
use iced::advanced::widget::{operate, Id};
use iced::widget::scrollable::AbsoluteOffset;
use iced::{Rectangle, Vector};

/// Scrolls the scrollable `list` as little as needed to show the container `item` in it, from its
/// top when it is taller than the list.
pub fn reveal<T: Send + 'static>(list: Id, item: Id) -> iced::Task<T> {
    operate(Reveal {
        list,
        item,
        shown: None,
        at: None,
    })
}

struct Reveal {
    list: Id,
    item: Id,
    /// The bounds of the list and how far it is scrolled.
    shown: Option<(Rectangle, f32)>,
    /// The bounds of the item as if the list were not scrolled.
    at: Option<Rectangle>,
}

impl<T: 'static> Operation<T> for Reveal {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&self.item) {
            self.at = Some(bounds);
        }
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
            self.shown = Some((bounds, translation.y));
        }
    }

    fn finish(&self) -> Outcome<T> {
        let (Some((list, scrolled)), Some(item)) = (self.shown, self.at) else {
            return Outcome::None;
        };
        let top = item.y - list.y;
        let y = scrolled.max(top + item.height - list.height).min(top);
        if (y - scrolled).abs() < 0.5 {
            return Outcome::None;
        }
        Outcome::Chain(Box::new(scrollable::scroll_to(
            self.list.clone(),
            AbsoluteOffset {
                x: None,
                y: Some(y),
            },
        )))
    }
}

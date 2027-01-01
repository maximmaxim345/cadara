//! What the views of a drawing are called.

use crate::{Direction, Drawing, Seen, Shows, Side, View};
use std::borrow::Cow;

texts::area!(pub(crate) words, "drawing");

impl Direction {
    pub const ALL: [Self; 7] = [
        Self::Front,
        Self::Back,
        Self::Top,
        Self::Bottom,
        Self::Left,
        Self::Right,
        Self::Iso,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Front => words::drawing_front(),
            Self::Back => words::drawing_back(),
            Self::Top => words::drawing_top(),
            Self::Bottom => words::drawing_bottom(),
            Self::Left => words::drawing_left(),
            Self::Right => words::drawing_right(),
            Self::Iso => words::drawing_iso(),
        }
    }
}

impl Side {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Left => words::drawing_left_side(),
            Self::Right => words::drawing_right_side(),
            Self::Above => words::drawing_from_above(),
            Self::Below => words::drawing_from_below(),
        }
    }
}

/// What `view` of `drawing` is called: the letters of a section, the direction it shows, or the
/// side when that turns the model in a way no direction does.
#[must_use]
pub fn view_name(drawing: &Drawing, view: &View) -> Cow<'static, str> {
    let seen = drawing.seen(view.id);
    let direction = seen.and_then(|(_, seen)| Seen::direction(seen));
    let name = match (direction, &view.shows) {
        (_, Shows::Section { letter, .. }) => return words::drawing_section_name(letter).into(),
        (Some(direction), _) | (None, &Shows::Model { direction, .. }) => direction.name(),
        (None, Shows::Side { side, .. }) => side.name(),
    };
    name.into()
}

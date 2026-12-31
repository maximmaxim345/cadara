//! How a new Thicken starts from the part, what it takes from its first faces and the side it grows to.

use super::faces::within_bends;
use super::last_sizes::{Sizes, StartSizes};
use crate::built_model::BuiltModel;
use crate::operation::thicken::Thicken;

/// Starts a new Thicken with the thickness accepted last, else one that suits the part.
pub fn start(thicken: &mut Thicken, from: &StartSizes) {
    let thickness = from.last.thicken.or_else(|| from.fraction(0.05));
    thicken.thickness = thickness.unwrap_or(thicken.thickness);
}

/// Keeps the thickness of a new Thicken from closing a bend of its first faces, unless one was accepted `last`.
pub fn size_to_faces(thicken: &mut Thicken, model: &BuiltModel, last: &Sizes) {
    if last.thicken.is_none() {
        thicken.thickness = within_bends(model, &thicken.faces, thicken.thickness);
    }
}

/// Grows into the body, or out of it, keeping the thickness.
pub const fn set_inside(thicken: &mut Thicken, inside: bool) {
    let thickness = thicken.thickness.abs();
    thicken.thickness = if inside { -thickness } else { thickness };
}

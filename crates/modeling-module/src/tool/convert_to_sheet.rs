//! The inputs of the Convert to sheet dialog: how a new one starts from the part and what it takes from the
//! walls behind its face.

use super::contour_flange::Sheet;
use super::inputs::words;
use super::kind::{FirstPick, Kind, NewStep, NoSwitch, Takes};
use super::sizes::Rounding;
use crate::operation::convert_to_sheet::ConvertToSheet;
use crate::topo::name::TopoRef;
use crate::walk::HollowSheet;
use std::borrow::Cow;

/// An input of a Convert to sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConvertInput {
    /// The face that stays in place.
    Face,
    /// The edges to bend.
    Edges,
}

impl ConvertInput {
    /// Every input, in the order the step asks for them.
    pub const ALL: [Self; 2] = [Self::Face, Self::Edges];

    /// The sentence asking for this input's picks.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Face => words::inputs_convert_face(),
            Self::Edges => words::inputs_convert_edges(),
        }
    }
}

/// The first input `convert` still needs before Accept. A sheet can have no bends.
#[must_use]
pub const fn missing(convert: &ConvertToSheet) -> Option<ConvertInput> {
    if convert.face.is_none() {
        Some(ConvertInput::Face)
    } else {
        None
    }
}

/// Starts a new conversion with the bends of the `last` sheet, as a part is mostly bent with one tool.
pub const fn start(convert: &mut ConvertToSheet, last: Option<Sheet>) {
    if let Some(last) = last {
        convert.bend_radius = last.bend_radius;
    }
}

/// Fits a new conversion to the `thickness` of its walls.
pub fn size_to_walls(
    convert: &mut ConvertToSheet,
    thickness: f64,
    last: Option<Sheet>,
    rounding: Rounding,
) {
    convert.bend_radius = last.map_or(thickness, |last| last.bend_radius);
    convert.relief = thickness;
    convert.gap = rounding.nice(thickness / 4.0);
}

/// Keeps `face` in place. The held reference stays while its face is picked again.
pub fn take_face(convert: &mut ConvertToSheet, face: TopoRef) {
    if convert.face.as_ref().map(|held| &held.name) != Some(&face.name) {
        convert.face = Some(face);
    }
}

/// Settles the edges to bend after a pick, `sheet` being the hollow body behind the face.
///
/// Another face than `before` held brings its own edges, unless edges were picked before any face,
/// which are the ones to bend. Else only edges where two walls meet stay. Returns whether the pick was
/// another edge and changed nothing.
pub fn settle(
    convert: &mut ConvertToSheet,
    before: Option<&ConvertToSheet>,
    sheet: &HollowSheet<'_>,
) -> bool {
    let name = |convert: &ConvertToSheet| convert.face.as_ref().map(|face| face.name.clone());
    let held = before.and_then(name);
    let picked_first = held.is_none() && !convert.bends.is_empty();
    if held != name(convert) && !picked_first {
        convert.bends = sheet.proposed(convert);
        return false;
    }
    let bends = match before {
        Some(before) if !picked_first => before.bends.as_slice(),
        _ => &[],
    };
    let (settled, missed) = sheet.settled(bends, &convert.bends);
    // A face clicked for its edges brings those at the rim too, which nobody meant.
    let is_unchanged = settled == bends;
    convert.bends = settled;
    missed && is_unchanged
}

/// Empties `input`. The edges came with the face, and another one brings its own.
pub fn clear(convert: &mut ConvertToSheet, input: ConvertInput) {
    convert.bends.clear();
    if input == ConvertInput::Face {
        convert.face = None;
    }
}

impl Kind for ConvertToSheet {
    type Input = ConvertInput;
    type Switch = NoSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<ConvertInput> {
        ConvertInput::ALL.to_vec()
    }

    fn missing(&self, _end_face_pending: bool) -> Option<ConvertInput> {
        missing(self)
    }

    fn hint(&self, input: ConvertInput) -> Cow<'static, str> {
        input.hint().into()
    }

    fn takes(input: ConvertInput) -> Takes {
        match input {
            ConvertInput::Face => Takes::Other,
            ConvertInput::Edges => Takes::Edges,
        }
    }

    fn clear(&mut self, input: ConvertInput) {
        clear(self, input);
    }

    fn switch(&mut self, switch: NoSwitch) {
        match switch {}
    }

    fn held(&self, input: ConvertInput) -> &[TopoRef] {
        match input {
            ConvertInput::Edges => &self.bends,
            ConvertInput::Face => &[],
        }
    }

    fn take(&mut self, input: ConvertInput, refs: Vec<TopoRef>) {
        if input == ConvertInput::Edges {
            self.bends = refs;
        }
    }

    fn start(&mut self, from: &NewStep) {
        start(self, from.sheet);
    }

    fn size_to_first_pick(&mut self, pick: &FirstPick) {
        let face = self.face.as_ref();
        if let Some(sheet) = face.and_then(|face| pick.shown.hollow_sheet(face)) {
            size_to_walls(self, sheet.thickness(), pick.sheet, pick.rounding);
        }
    }
}

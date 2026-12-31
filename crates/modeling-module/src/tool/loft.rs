//! The inputs of the Loft dialog: its sections and its centerline, and how it meets its ends.

use super::inputs::words;
use super::kind::{Kind, Takes};
use crate::operation::extrude::ExtrudeMode;
use crate::operation::loft::{Loft, LoftEnd, LoftPoint};
use crate::topo::name::CapSide;
use std::borrow::Cow;
use uuid::Uuid;

/// An input of a Loft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoftInput {
    Sections,
    /// The curve the loft follows, which may stay empty.
    Centerline,
}

impl LoftInput {
    /// Every input, in the order the step asks for them.
    pub const ALL: [Self; 2] = [Self::Sections, Self::Centerline];

    /// The sentence asking for this input's picks in `loft`.
    #[must_use]
    pub fn hint(self, loft: &Loft) -> &'static str {
        match self {
            Self::Sections if loft.closes_too_few() => words::inputs_loft_closed_sections(),
            Self::Sections => words::inputs_loft_sections(),
            Self::Centerline => words::inputs_loft_centerline(),
        }
    }
}

/// The first input `loft` still needs before Accept.
#[must_use]
pub fn missing(loft: &Loft) -> Option<LoftInput> {
    let short = loft.sections.len() < 2 || loft.region_count() == 0 || loft.closes_too_few();
    short.then_some(LoftInput::Sections)
}

/// Lofts through a region of each sketch of `regions` and through `points`, at most one of both per
/// sketch. The sections the loft has keep their order, new ones follow in the order given.
pub fn take_sections(loft: &mut Loft, regions: &[Uuid], points: Vec<LoftPoint>) {
    let picked = || regions.iter().chain(points.iter().map(|p| &p.sketch));
    loft.sections.retain(|sketch| picked().any(|p| p == sketch));
    let new: Vec<Uuid> = picked()
        .filter(|sketch| !loft.sections.contains(sketch))
        .copied()
        .collect();
    loft.sections.extend(new);
    // A region between two points has one order that works, whatever was picked first.
    if let ([region], [_, _]) = (regions, &points[..]) {
        loft.sections.retain(|sketch| sketch != region);
        loft.sections.insert(1, *region);
    }
    loft.points = points;
}

/// Leaves the end at `side` smoothly from its section, or freely.
pub const fn set_tangent(loft: &mut Loft, side: CapSide, tangent: bool) {
    let end = match side {
        CapSide::Start => &mut loft.start,
        CapSide::End => &mut loft.end,
    };
    if end.is_free() != tangent {
        return;
    }
    *end = if tangent {
        LoftEnd::Tangent {
            weight: LoftEnd::WEIGHT,
        }
    } else {
        LoftEnd::Free
    };
}

/// Empties `input`.
pub fn clear(loft: &mut Loft, input: LoftInput) {
    match input {
        LoftInput::Sections => {
            loft.sections.clear();
            loft.points.clear();
        }
        LoftInput::Centerline => loft.centerline.curves.clear(),
    }
}

/// A switch of a Loft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoftSwitch {
    /// Runs from the last section back to the first.
    Closed(bool),
    /// Leaves the end smoothly from its section, or freely.
    Tangent(CapSide, bool),
}

impl Kind for Loft {
    type Input = LoftInput;
    type Switch = LoftSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<LoftInput> {
        LoftInput::ALL.to_vec()
    }

    fn missing(&self, _end_face_pending: bool) -> Option<LoftInput> {
        missing(self)
    }

    fn hint(&self, input: LoftInput) -> Cow<'static, str> {
        input.hint(self).into()
    }

    fn takes(input: LoftInput) -> Takes {
        match input {
            LoftInput::Sections | LoftInput::Centerline => Takes::Other,
        }
    }

    fn clear(&mut self, input: LoftInput) {
        clear(self, input);
    }

    fn switch(&mut self, switch: LoftSwitch) {
        match switch {
            LoftSwitch::Closed(closed) => self.closed = closed,
            LoftSwitch::Tangent(side, tangent) => set_tangent(self, side, tangent),
        }
    }

    fn set_mode(&mut self, mode: ExtrudeMode, owns_faces: bool) {
        self.mode = mode;
        self.owns_faces = owns_faces;
    }
}

//! The inputs of the Chamfer dialog: its edges, what sizes it, the faces its distance lies on and
//! how a new Chamfer starts from the part.

use super::inputs::words;
use super::kind::{FirstPick, Kind, NewStep, Only, Takes};
use super::last_sizes::StartSizes;
use super::sizes::{start_radius, Rounding};
use crate::built_model::BuiltModel;
use crate::operation::chamfer::{Chamfer, ChamferSide, ChamferTarget, SecondSize, Uneven};
use crate::topo::name::TopoRef;
use std::borrow::Cow;
use std::f64::consts::FRAC_PI_4;

/// What sizes a chamfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeKind {
    Equal,
    Two,
    Angle,
}

impl SizeKind {
    /// What sizes `chamfer`.
    #[must_use]
    pub const fn of(chamfer: &Chamfer) -> Self {
        match &chamfer.uneven {
            None => Self::Equal,
            Some(uneven) => match uneven.size {
                SecondSize::Distance(_) => Self::Two,
                SecondSize::Angle(_) => Self::Angle,
            },
        }
    }

    /// The second size a chamfer of `distance` starts with, so that a square edge keeps its shape.
    #[must_use]
    const fn start(self, distance: f64) -> Option<SecondSize> {
        match self {
            Self::Equal => None,
            Self::Two => Some(SecondSize::Distance(distance)),
            Self::Angle => Some(SecondSize::Angle(FRAC_PI_4)),
        }
    }
}

/// Starts a new Chamfer with the distance accepted last, else one that suits the part.
pub fn start(chamfer: &mut Chamfer, from: &StartSizes) {
    let distance = from.last.chamfer.or_else(|| from.fraction(0.1));
    chamfer.distance = distance.unwrap_or_else(|| from.rounding.radius());
}

/// The edges `chamfer` cuts.
#[must_use]
pub fn edges(chamfer: &Chamfer) -> &[TopoRef] {
    let ChamferTarget::Edges(edges) = &chamfer.target;
    edges
}

/// Cuts the edges `edges` in place of those it held.
pub fn take_edges(chamfer: &mut Chamfer, edges: Vec<TopoRef>) {
    chamfer.target = ChamferTarget::Edges(edges);
}

/// Sizes a new Chamfer to its first edges in `model`: the distance accepted `last` where it fits.
pub fn size_to_edges(
    chamfer: &mut Chamfer,
    model: &BuiltModel,
    last: Option<f64>,
    rounding: Rounding,
) {
    let ChamferTarget::Edges(edges) = &chamfer.target;
    chamfer.distance = start_radius(last, edges, model.chamfer_room(edges), rounding);
}

/// Sizes `chamfer`, whose distance is `distance` now, as `kind`. A second size it had `before` gives
/// it its faces and its flip back, but for the edges `clicked` names a face for.
pub fn set_size_kind(
    chamfer: &mut Chamfer,
    kind: SizeKind,
    distance: f64,
    before: Option<&Uneven>,
    clicked: &[ChamferSide],
) {
    chamfer.uneven = kind.start(distance).map(|size| {
        let (mut sides, flip) = before.map_or_else(Default::default, |uneven| {
            (uneven.sides.clone(), uneven.flip)
        });
        sides.retain(|side| clicked.iter().all(|c| c.edge != side.edge));
        Box::new(Uneven { size, sides, flip })
    });
}

/// Forgets the faces of the edges the chamfer no longer cuts.
pub fn drop_sides(chamfer: &mut Chamfer) {
    let ChamferTarget::Edges(edges) = &chamfer.target;
    if let Some(uneven) = &mut chamfer.uneven {
        uneven.sides.retain(|side| edges.contains(&side.edge));
    }
}

/// Forgets the face the distance lies on for each edge `clicked` names another one for.
pub fn forget_sides(chamfer: &mut Chamfer, clicked: &[ChamferSide]) {
    if let Some(uneven) = &mut chamfer.uneven {
        uneven
            .sides
            .retain(|side| clicked.iter().all(|c| c.edge != side.edge));
    }
}

/// Gives every edge of a chamfer with a second size the face its distance lies on, keeping those that have one.
/// An edge without one takes the face `clicked` for it, also with the flip on.
pub fn follow_sides(chamfer: &mut Chamfer, clicked: &[ChamferSide], model: &BuiltModel) {
    let ChamferTarget::Edges(edges) = &chamfer.target;
    if let Some(uneven) = &mut chamfer.uneven {
        let stored = |side: &&ChamferSide| uneven.sides.iter().any(|s| s.edge == side.edge);
        // The faces clicked last come first, so they decide for the chains they lie on.
        let mut known: Vec<ChamferSide> = clicked.iter().filter(|s| !stored(s)).cloned().collect();
        if uneven.flip && !known.is_empty() {
            known = model.chamfer_sides_across(&known);
        }
        known.extend(uneven.sides.iter().cloned());
        uneven.sides = model.chamfer_sides(edges, &known);
    }
}

/// Whether an edge of a chamfer with a second size has no face the distance lies on, as one
/// picked before its model was built.
#[must_use]
pub fn misses_sides(chamfer: &Chamfer) -> bool {
    let ChamferTarget::Edges(edges) = &chamfer.target;
    let has_side = |edge: &TopoRef| chamfer.sides().iter().any(|side| side.edge == *edge);
    chamfer.uneven.is_some() && !edges.iter().all(has_side)
}

/// A switch of a Chamfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChamferSwitch {
    /// Puts the distance on the other face of every edge of a chamfer with a second size.
    Flipped(bool),
}

impl Kind for Chamfer {
    type Input = Only;
    type Switch = ChamferSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<Only> {
        vec![Only]
    }

    fn missing(&self, _end_face_pending: bool) -> Option<Only> {
        edges(self).is_empty().then_some(Only)
    }

    fn hint(&self, Only: Only) -> Cow<'static, str> {
        words::inputs_chamfer_edges().into()
    }

    fn takes(Only: Only) -> Takes {
        Takes::Edges
    }

    fn clear(&mut self, Only: Only) {
        take_edges(self, Vec::new());
    }

    fn switch(&mut self, switch: ChamferSwitch) {
        match switch {
            ChamferSwitch::Flipped(flipped) => {
                if let Some(uneven) = &mut self.uneven {
                    uneven.flip = flipped;
                }
            }
        }
    }

    fn held(&self, Only: Only) -> &[TopoRef] {
        edges(self)
    }

    fn take(&mut self, Only: Only, refs: Vec<TopoRef>) {
        take_edges(self, refs);
    }

    fn start(&mut self, from: &NewStep) {
        start(self, &from.sizes);
    }

    fn size_to_first_pick(&mut self, pick: &FirstPick) {
        size_to_edges(self, pick.model, pick.last.chamfer, pick.rounding);
    }
}

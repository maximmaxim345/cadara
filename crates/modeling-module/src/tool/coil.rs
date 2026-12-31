//! The inputs of the Coil dialog: its axis, its section and its size, and how a new Coil starts.

use super::inputs::{repicked_axis, words};
use super::sizes::Rounding;
use crate::built_model::BuiltModel;
use crate::inputs::ProjectInputs;
use crate::operation::coil::{Coil, CoilProfile, CoilSection, CoilSize};
use crate::operation::extrude::RegionSelection;
use crate::operation::pattern::AxisRef;
use uuid::Uuid;

/// The number a coil is given besides its revolutions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeKind {
    Pitch,
    Height,
}

/// An input of a Coil.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoilInput {
    Axis,
    Profiles,
}

impl CoilInput {
    /// The sentence asking for this input's picks.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Axis => words::inputs_coil_axis(),
            Self::Profiles => words::inputs_coil_profiles(),
        }
    }
}

/// The inputs `coil` has, in the order it asks for them.
#[must_use]
pub const fn inputs(coil: &Coil) -> &'static [CoilInput] {
    match coil.section {
        CoilSection::Sketch => &[CoilInput::Axis, CoilInput::Profiles],
        CoilSection::Circle | CoilSection::Square => &[CoilInput::Axis],
    }
}

/// The first input `coil` still needs before Accept.
#[must_use]
pub fn missing(coil: &Coil) -> Option<CoilInput> {
    if coil.axis.is_none() {
        Some(CoilInput::Axis)
    } else if coil.section == CoilSection::Sketch && coil.profile.is_none() {
        Some(CoilInput::Profiles)
    } else {
        None
    }
}

/// Starts a new Coil an inch wide where inches are round.
pub fn start(coil: &mut Coil, rounding: Rounding) {
    if rounding == Rounding::Inches {
        coil.wrap(25.4);
    }
}

/// Winds around `reference`, picked in `model`, with Flip off when that is another axis.
pub fn take_axis(coil: &mut Coil, reference: AxisRef, model: &BuiltModel) {
    coil.axis = Some(repicked_axis(coil.axis.as_ref(), reference, model));
}

/// Winds the regions `regions` of the sketch `sketch_id`, none of them for no profile.
pub fn take_regions(coil: &mut Coil, sketch_id: Uuid, regions: RegionSelection) {
    coil.profile = (!regions.is_empty()).then_some(CoilProfile { sketch_id, regions });
}

/// Empties `input`.
pub fn clear(coil: &mut Coil, input: CoilInput) {
    match input {
        CoilInput::Axis => coil.axis = None,
        CoilInput::Profiles => coil.profile = None,
    }
}

/// Switches the number the coil keeps when its revolutions change.
pub fn set_size_kind(coil: &mut Coil, kind: SizeKind) {
    coil.size = match kind {
        SizeKind::Pitch => CoilSize::Pitch {
            pitch: coil.pitch(),
        },
        SizeKind::Height => CoilSize::Height {
            height: coil.height(),
        },
    };
}

/// Gives a new Coil whose numbers nobody typed the pitch it starts with, before its picks size it again.
pub fn reset_pitch(coil: &mut Coil, rounding: Rounding) {
    coil.set_pitch(rounding.size(Coil::default().pitch(), 0.25));
}

/// Sizes a new Coil to what was picked first.
///
/// That is twice the length of its profile apart, else around the
/// circular edge or cylindrical face its axis was picked on in `shown`, the model the view shows.
pub fn size_to_picks(
    coil: &mut Coil,
    model: &BuiltModel,
    shown: &BuiltModel,
    inputs: &dyn ProjectInputs,
) {
    if coil.section == CoilSection::Sketch {
        if let Some(length) = model.coil_profile_length(coil, inputs) {
            coil.set_pitch(length * 2.0);
        }
        return;
    }
    let axis = coil.axis.as_ref();
    if let Some(diameter) = axis.and_then(|axis| round_diameter(shown, &axis.reference)) {
        coil.wrap(diameter);
    }
}

/// The diameter of the circular edge or cylindrical face `axis` names in `model`.
fn round_diameter(model: &BuiltModel, axis: &AxisRef) -> Option<f64> {
    let radius = match axis {
        AxisRef::Edge(edge) => model.names.resolve_single(edge)?.as_edge()?.circle_radius(),
        AxisRef::Face(face) => {
            let faces = model.names.faces_around_axis(face);
            faces.first()?.cylinder_radius()
        }
        _ => None,
    }?;
    Some(radius * 2.0)
}

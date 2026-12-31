//! The inputs of the Revolve dialog: its profiles, its axis and its extent, and how a new Revolve
//! starts from the part.

use super::inputs::{repicked_axis, words};
use super::kind::{Kind, NewStep, Takes};
use super::newest_sketch;
use crate::built_model::BuiltModel;
use crate::operation::extrude::{ExtrudeMode, RegionSelection};
use crate::operation::pattern::AxisRef;
use crate::operation::revolve::{Revolve, RevolveExtent};
use crate::persistent_data::Step;
use std::borrow::Cow;
use std::f64::consts::TAU;
use uuid::Uuid;

/// The Extent choices of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtentKind {
    OneSide,
    Symmetric,
    TwoSides,
}

impl ExtentKind {
    /// The choice showing `extent`.
    #[must_use]
    pub const fn of(extent: RevolveExtent) -> Self {
        match extent {
            RevolveExtent::OneSide => Self::OneSide,
            RevolveExtent::Symmetric => Self::Symmetric,
            RevolveExtent::TwoSides { .. } => Self::TwoSides,
        }
    }
}

/// An input of a Revolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevolveInput {
    Profiles,
    Axis,
}

impl RevolveInput {
    /// Every input, in the order the step asks for them.
    pub const ALL: [Self; 2] = [Self::Profiles, Self::Axis];

    /// The sentence asking for this input's picks.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Profiles => words::inputs_revolve_profiles(),
            Self::Axis => words::inputs_revolve_axis(),
        }
    }
}

/// The first input `revolve` still needs before Accept.
#[must_use]
pub const fn missing(revolve: &Revolve) -> Option<RevolveInput> {
    if revolve.regions.is_empty() {
        Some(RevolveInput::Profiles)
    } else if revolve.axis.is_none() {
        Some(RevolveInput::Axis)
    } else {
        None
    }
}

/// Starts a new Revolve on the newest unsuppressed sketch of `steps`, the built ones
/// ([`StepTool::built_steps`](super::StepTool::built_steps)), with no profiles picked yet.
pub fn start(revolve: &mut Revolve, steps: &[Step]) {
    if let Some((sketch_id, _)) = newest_sketch(steps) {
        revolve.sketch_id = sketch_id;
    }
    revolve.regions = RegionSelection::Regions(vec![]);
}

/// Revolves the regions `regions` of the sketch `sketch_id`.
pub fn take_regions(revolve: &mut Revolve, sketch_id: Uuid, regions: RegionSelection) {
    revolve.sketch_id = sketch_id;
    revolve.regions = regions;
}

/// Revolves around `reference`, picked in `model`, with Flip off when that is another axis.
pub fn take_axis(revolve: &mut Revolve, reference: AxisRef, model: &BuiltModel) {
    revolve.axis = Some(repicked_axis(revolve.axis.as_ref(), reference, model));
}

/// Empties `input`.
pub fn clear(revolve: &mut Revolve, input: RevolveInput) {
    match input {
        RevolveInput::Profiles => revolve.regions = RegionSelection::Regions(vec![]),
        RevolveInput::Axis => revolve.axis = None,
    }
}

/// Combines with the part as `mode`.
pub const fn set_mode(revolve: &mut Revolve, mode: ExtrudeMode, owns_faces: bool) {
    revolve.mode = mode;
    revolve.owns_faces = owns_faces;
}

/// Switches the Extent, keeping the Angle. Two sides start with the same angle both ways, as far
/// as both fit in a full turn, and keep the second angle they have.
pub fn set_extent(revolve: &mut Revolve, kind: ExtentKind) {
    revolve.extent = match (kind, revolve.extent) {
        (ExtentKind::OneSide, _) => RevolveExtent::OneSide,
        (ExtentKind::Symmetric, _) => RevolveExtent::Symmetric,
        (ExtentKind::TwoSides, two @ RevolveExtent::TwoSides { .. }) => two,
        (ExtentKind::TwoSides, _) => RevolveExtent::TwoSides {
            second_angle: revolve.angle.signum()
                * revolve.angle.abs().min(TAU - revolve.angle.abs()),
        },
    };
}

/// A switch of a Revolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevolveSwitch {
    /// Turns the other way around the axis.
    Flipped(bool),
    /// Turns to one side of the profiles or to both, keeping the angle.
    Extent(ExtentKind),
}

impl Kind for Revolve {
    type Input = RevolveInput;
    type Switch = RevolveSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<RevolveInput> {
        RevolveInput::ALL.to_vec()
    }

    fn missing(&self, _end_face_pending: bool) -> Option<RevolveInput> {
        missing(self)
    }

    fn hint(&self, input: RevolveInput) -> Cow<'static, str> {
        input.hint().into()
    }

    fn takes(input: RevolveInput) -> Takes {
        match input {
            RevolveInput::Profiles => Takes::Other,
            RevolveInput::Axis => Takes::Axis,
        }
    }

    fn clear(&mut self, input: RevolveInput) {
        clear(self, input);
    }

    fn switch(&mut self, switch: RevolveSwitch) {
        match switch {
            RevolveSwitch::Flipped(flipped) => {
                if let Some(axis) = &mut self.axis {
                    axis.flip = flipped;
                }
            }
            RevolveSwitch::Extent(kind) => set_extent(self, kind),
        }
    }

    fn take_axis(&mut self, input: RevolveInput, reference: AxisRef, model: &BuiltModel) {
        if input == RevolveInput::Axis {
            take_axis(self, reference, model);
        }
    }

    fn set_mode(&mut self, mode: ExtrudeMode, owns_faces: bool) {
        set_mode(self, mode, owns_faces);
    }

    fn start(&mut self, from: &NewStep) {
        start(self, from.steps);
    }
}

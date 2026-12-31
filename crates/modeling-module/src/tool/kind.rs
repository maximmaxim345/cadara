//! What one kind of step says about itself: its inputs, its switches and how a new one starts.
//!
//! Each kind implements [`Kind`] in the file of its tool and has a line in the table of
//! [`inputs`](super::inputs), which answers for a step of any kind.

use super::contour_flange::Sheet;
use super::last_sizes::{Sizes, StartSizes};
use super::sizes::Rounding;
use crate::built_model::BuiltModel;
use crate::inputs::ProjectInputs;
use crate::operation::extrude::ExtrudeMode;
use crate::operation::pattern::AxisRef;
use crate::operation::sketch::SketchPlane;
use crate::persistent_data::Step;
use crate::topo::name::TopoRef;
use std::borrow::Cow;

/// The input of a step that has only one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Only;

/// The switches of a step that has none.
pub use std::convert::Infallible as NoSwitch;

/// What an input takes through the function all kinds share for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takes {
    /// A list of faces, through [`Kind::take`] and back through [`Kind::held`].
    Faces,
    /// A list of edges, like the faces.
    Edges,
    /// A plane, through [`Kind::take_plane`]. An End face takes only the one of a datum there.
    Plane,
    /// An axis, line or direction, through [`Kind::take_axis`].
    Axis,
    /// Something only the functions of its kind take.
    Other,
}

/// What a new step starts from, before anything is picked for it.
#[derive(Clone, Copy)]
pub struct NewStep<'a> {
    /// The steps it can build on ([`StepTool::built_steps`](super::StepTool::built_steps)).
    pub steps: &'a [Step],
    pub inputs: &'a dyn ProjectInputs,
    /// The model the caller shows.
    pub model: Option<&'a BuiltModel>,
    pub sizes: StartSizes<'a>,
    /// The sheet before it ([`StepTool::last_sheet`](super::StepTool::last_sheet)).
    pub sheet: Option<Sheet>,
}

/// What a new step whose numbers nobody typed sizes itself to, once it holds its first picks.
#[derive(Clone, Copy)]
pub struct FirstPick<'a> {
    /// The model the picks lie on.
    pub model: &'a BuiltModel,
    /// The model the caller shows, which may hold a preview of the step.
    pub shown: &'a BuiltModel,
    pub steps: &'a [Step],
    pub inputs: &'a dyn ProjectInputs,
    /// The sizes accepted last.
    pub last: &'a Sizes,
    /// The sheet before the step.
    pub sheet: Option<Sheet>,
    pub rounding: Rounding,
}

/// A kind of step.
///
/// What every kind has to say has no default, so a new one doesn't compile without it. The functions
/// with a default do nothing: a kind writes those [`Self::takes`] names for its inputs, and the ones
/// that apply to it. `tests/step_tools/every_input.rs` fills and clears every input of every kind.
pub trait Kind {
    /// Its inputs, [`Only`] for one.
    type Input: Copy;
    /// Its choices that take nothing but their value, [`NoSwitch`] for none.
    type Switch;

    /// The inputs the step has, in the order it asks for them, `end_face_pending` while To face waits
    /// for its pick.
    fn inputs(&self, end_face_pending: bool) -> Vec<Self::Input>;

    /// The first input the step still needs before Accept.
    fn missing(&self, end_face_pending: bool) -> Option<Self::Input>;

    /// The sentence asking for the picks of `input`.
    fn hint(&self, input: Self::Input) -> Cow<'static, str>;

    fn takes(input: Self::Input) -> Takes;

    /// Empties `input`. One that always holds something goes back to what a new step starts with.
    fn clear(&mut self, input: Self::Input);

    /// Sets a switch, which changes nothing where the step doesn't have it now.
    fn switch(&mut self, switch: Self::Switch);

    /// The faces or edges `input` holds, for one that takes a list of them.
    fn held(&self, _input: Self::Input) -> &[TopoRef] {
        &[]
    }

    /// Puts the faces or edges `refs` into `input` in place of those it held.
    fn take(&mut self, _input: Self::Input, _refs: Vec<TopoRef>) {}

    /// Puts `plane`, picked in `model`, into `input`.
    fn take_plane(&mut self, _input: Self::Input, _plane: SketchPlane, _model: &BuiltModel) {}

    /// Puts `reference`, picked in `model`, into `input`, with Flip off when that is another axis.
    fn take_axis(&mut self, _input: Self::Input, _reference: AxisRef, _model: &BuiltModel) {}

    /// Combines the step with the part as `mode`. `owns_faces` says whether a body it makes owns its
    /// faces.
    fn set_mode(&mut self, _mode: ExtrudeMode, _owns_faces: bool) {}

    /// Starts a new step, which is the default one of its kind.
    fn start(&mut self, _from: &NewStep) {}

    /// Sizes a new step to its first picks.
    fn size_to_first_pick(&mut self, _pick: &FirstPick) {}
}

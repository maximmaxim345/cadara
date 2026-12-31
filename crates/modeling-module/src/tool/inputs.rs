//! The inputs and switches of every kind of step in one type.
//!
//! A dialog asks one function what a step is made of, what Accept still waits for and how a pick
//! enters the step. The table at `kinds!` lists the kinds, and each says the rest in its [`Kind`].

use super::kind::{FirstPick, Kind, NewStep, Takes};
use super::StepDialog;
use crate::body::{Body, BodyId};
use crate::built_model::BuiltModel;
use crate::operation::chamfer::Chamfer;
use crate::operation::coil::Coil;
use crate::operation::combine::Combine;
use crate::operation::contour_flange::ContourFlange;
use crate::operation::convert_to_sheet::ConvertToSheet;
use crate::operation::datum::DatumPlane;
use crate::operation::delete_face::DeleteFace;
use crate::operation::draft::DraftFaces;
use crate::operation::extrude::Extrude;
use crate::operation::extrude::ExtrudeMode;
use crate::operation::fillet::Fillet;
use crate::operation::flange::Flange;
use crate::operation::gear::Gear;
use crate::operation::hole::Hole;
use crate::operation::lid::Lid;
use crate::operation::loft::Loft;
use crate::operation::move_body::MoveBody;
use crate::operation::move_face::MoveFace;
use crate::operation::offset_face::OffsetFace;
use crate::operation::pattern::Pattern;
use crate::operation::pattern::{Axis, AxisRef};
use crate::operation::reference_image::ReferenceImage;
use crate::operation::revolve::Revolve;
use crate::operation::rib::Rib;
use crate::operation::scale::Scale;
use crate::operation::shell::Shell;
use crate::operation::sketch::SketchPlane;
use crate::operation::split::Split;
use crate::operation::sweep::Sweep;
use crate::operation::thicken::Thicken;
use crate::operation::thread_step::ThreadStep;
use crate::operation::ModelingOperation;
use crate::topo::name::{SubshapeKind, TopoRef};
use std::borrow::Cow;

texts::area!(pub(super) words, "inputs");

/// Makes [`StepInput`], [`StepSwitch`] and what asks a step of any kind from the kinds in the table,
/// a variant of [`ModelingOperation`] with its type each. `without` lists those that have no inputs.
macro_rules! kinds {
    ($($kind:ident($step:ty)),+; without $($bare:ident),+) => {
        /// An input of a step, filled by picking.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum StepInput {
            $($kind(<$step as Kind>::Input),)+
        }

        /// A choice of a step that takes nothing but its value.
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub enum StepSwitch {
            $($kind(<$step as Kind>::Switch),)+
        }

        impl StepInput {
            /// The inputs `operation` has, in the order it asks for them, with the End face while
            /// `end_face_pending`, as To face waits for its pick.
            #[must_use]
            pub fn of(operation: &ModelingOperation, end_face_pending: bool) -> Vec<Self> {
                match operation {
                    $(ModelingOperation::$kind(step) => {
                        let inputs = Kind::inputs(step, end_face_pending).into_iter();
                        inputs.map(Self::$kind).collect()
                    })+
                    $(ModelingOperation::$bare(_))|+ => vec![],
                }
            }

            /// The sentence asking for this input's picks in `operation`, empty for a step of another
            /// kind.
            #[must_use]
            pub fn hint(self, operation: &ModelingOperation) -> Cow<'static, str> {
                match self {
                    $(Self::$kind(input) => match operation {
                        ModelingOperation::$kind(step) => Kind::hint(step, input),
                        _ => Cow::default(),
                    },)+
                }
            }

            /// What this input takes through [`Self::take`], [`Self::take_plane`] or [`Self::take_axis`].
            #[must_use]
            pub fn takes(self) -> Takes {
                match self {
                    $(Self::$kind(input) => <$step as Kind>::takes(input),)+
                }
            }

            /// Empties this input of `operation`. One that always holds something goes back to what a
            /// new step starts with.
            pub fn clear(self, operation: &mut ModelingOperation) {
                match self {
                    $(Self::$kind(input) => {
                        if let ModelingOperation::$kind(step) = operation {
                            Kind::clear(step, input);
                        }
                    })+
                }
            }

            /// The faces or edges `operation` holds in this input, none for one [`Self::lists`] has no
            /// kind for.
            #[must_use]
            pub fn held(self, operation: &ModelingOperation) -> &[TopoRef] {
                match self {
                    $(Self::$kind(input) => match operation {
                        ModelingOperation::$kind(step) => Kind::held(step, input),
                        _ => &[],
                    },)+
                }
            }

            /// Puts the faces or edges `refs` into this input of `operation` in place of those it held.
            pub fn take(self, operation: &mut ModelingOperation, refs: Vec<TopoRef>) {
                match self {
                    $(Self::$kind(input) => {
                        if let ModelingOperation::$kind(step) = operation {
                            Kind::take(step, input, refs);
                        }
                    })+
                }
            }

            /// Puts `plane`, picked in `model`, into this input of `operation`. An End face takes only
            /// the one of a datum here, and an input for something else none.
            pub fn take_plane(
                self,
                operation: &mut ModelingOperation,
                plane: SketchPlane,
                model: &BuiltModel,
            ) {
                match self {
                    $(Self::$kind(input) => {
                        if let ModelingOperation::$kind(step) = operation {
                            Kind::take_plane(step, input, plane, model);
                        }
                    })+
                }
            }

            /// Puts `reference`, picked in `model`, into this axis or direction of `operation`, with
            /// Flip off when that is another axis. An input for something else takes none.
            pub fn take_axis(
                self,
                operation: &mut ModelingOperation,
                reference: AxisRef,
                model: &BuiltModel,
            ) {
                match self {
                    $(Self::$kind(input) => {
                        if let ModelingOperation::$kind(step) = operation {
                            Kind::take_axis(step, input, reference, model);
                        }
                    })+
                }
            }
        }

        impl StepSwitch {
            /// Sets this switch of `operation`, which leaves a step of another kind as it is.
            #[expect(unreachable_code, reason = "some kinds have no switch")]
            pub fn set(self, operation: &mut ModelingOperation) {
                match self {
                    $(Self::$kind(switch) => {
                        if let ModelingOperation::$kind(step) = operation {
                            Kind::switch(step, switch);
                        }
                    })+
                }
            }
        }

        /// The first input `operation` still needs before Accept.
        #[must_use]
        pub fn missing(operation: &ModelingOperation, dialog: &StepDialog) -> Option<StepInput> {
            match operation {
                $(ModelingOperation::$kind(step) => {
                    Kind::missing(step, dialog.end_face_pending).map(StepInput::$kind)
                })+
                $(ModelingOperation::$bare(_))|+ => None,
            }
        }

        /// Combines `operation` with the part as `mode`, where it can. `owns_faces` says whether a body
        /// it makes owns its faces.
        pub fn set_mode(operation: &mut ModelingOperation, mode: ExtrudeMode, owns_faces: bool) {
            match operation {
                $(ModelingOperation::$kind(step) => Kind::set_mode(step, mode, owns_faces),)+
                $(ModelingOperation::$bare(_))|+ => {}
            }
        }

        /// Gives the new step `operation` the values it starts with, before anything is picked for it.
        pub fn start(operation: &mut ModelingOperation, from: &NewStep) {
            match operation {
                $(ModelingOperation::$kind(step) => Kind::start(step, from),)+
                $(ModelingOperation::$bare(_))|+ => {}
            }
        }

        /// Sizes the new step `operation` to its first picks, while nobody typed its numbers.
        pub fn size_to_first_pick(operation: &mut ModelingOperation, pick: &FirstPick) {
            match operation {
                $(ModelingOperation::$kind(step) => Kind::size_to_first_pick(step, pick),)+
                $(ModelingOperation::$bare(_))|+ => {}
            }
        }
    };
}

kinds! {
    Extrude(Extrude),
    Revolve(Revolve),
    Fillet(Fillet),
    Chamfer(Chamfer),
    Shell(Shell),
    Hole(Hole),
    Pattern(Pattern),
    Sweep(Sweep),
    Loft(Loft),
    Combine(Combine),
    Move(MoveBody),
    Scale(Scale),
    Split(Split),
    Draft(DraftFaces),
    Rib(Rib),
    Coil(Coil),
    Gear(Gear),
    Thread(ThreadStep),
    Lid(Lid),
    Thicken(Thicken),
    OffsetFace(OffsetFace),
    MoveFace(MoveFace),
    DeleteFace(DeleteFace),
    Flange(Flange),
    ContourFlange(ContourFlange),
    ConvertToSheet(ConvertToSheet),
    Datum(DatumPlane),
    ReferenceImage(ReferenceImage);
    without Sketch, Import
}

impl StepInput {
    /// What this input holds a list of, whole faces or edges of the part, `None` for one that holds
    /// something else or only one pick.
    #[must_use]
    pub fn lists(self) -> Option<SubshapeKind> {
        match self.takes() {
            Takes::Faces => Some(SubshapeKind::Face),
            Takes::Edges => Some(SubshapeKind::Edge),
            Takes::Plane | Takes::Axis | Takes::Other => None,
        }
    }
}

/// `picked` with those a list `held` first, in the order it had them, and the new ones after them.
#[must_use]
pub fn in_held_order(mut picked: Vec<TopoRef>, held: &[TopoRef]) -> Vec<TopoRef> {
    let place = |r: &TopoRef| held.iter().position(|h| h.name == r.name);
    picked.sort_by_key(|r| place(r).unwrap_or(usize::MAX));
    picked
}

/// The body of `model` when it has one, which a step on bodies starts with until a pick chooses others.
#[must_use]
pub fn only_body(model: Option<&BuiltModel>) -> Option<&Body> {
    match model?.bodies.as_slice() {
        [only] => Some(only),
        _ => None,
    }
}

/// The bodies a new step on a list of them starts with: the only one of `model`, else none.
#[must_use]
pub fn only_bodies(model: Option<&BuiltModel>) -> Vec<BodyId> {
    let only = only_body(model).map(|body| body.id.clone());
    only.into_iter().collect()
}

/// The axis `reference`, picked in `model` into an input holding `held`, with Flip off when that
/// is another axis.
#[must_use]
pub fn repicked_axis(held: Option<&Axis>, reference: AxisRef, model: &BuiltModel) -> Axis {
    match held {
        Some(held) => model.repicked_axis(held, reference),
        None => Axis::picked(reference),
    }
}

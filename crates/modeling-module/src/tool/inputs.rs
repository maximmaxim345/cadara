//! The inputs of every step kind in one type, so a dialog asks one function what a step is made of,
//! what Accept still waits for and how a pick enters the step.

use super::coil::CoilInput;
use super::combine::CombineInput;
use super::convert_to_sheet::ConvertInput;
use super::datum::DatumInput;
use super::draft::DraftInput;
use super::extrude::ExtrudeInput;
use super::fillet::FilletInput;
use super::hole::HoleInput;
use super::loft::LoftInput;
use super::move_body::MoveInput;
use super::move_face::MoveFaceInput;
use super::pattern::PatternInput;
use super::revolve::RevolveInput;
use super::scale::ScaleInput;
use super::split::SplitInput;
use super::sweep::SweepInput;
use super::{
    chamfer, coil, combine, convert_to_sheet, datum, draft, extrude, fillet, hole, loft, move_body,
    move_face, pattern, revolve, scale, split, sweep, StepDialog,
};
use crate::body::Body;
use crate::built_model::BuiltModel;
use crate::operation::gear::GearCenter;
use crate::operation::move_body::AlignTo;
use crate::operation::pattern::{Axis, AxisRef};
use crate::operation::sketch::SketchPlane;
use crate::operation::ModelingOperation;
use crate::topo::name::{SubshapeKind, TopoRef};
use std::borrow::Cow;

texts::area!(pub(super) words, "inputs");

/// An input of a step, filled by picking. A kind with only one input has no further name for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepInput {
    Extrude(ExtrudeInput),
    Revolve(RevolveInput),
    Fillet(FilletInput),
    Chamfer,
    Shell,
    Hole(HoleInput),
    Pattern(PatternInput),
    Sweep(SweepInput),
    Loft(LoftInput),
    Combine(CombineInput),
    Move(MoveInput),
    Scale(ScaleInput),
    Split(SplitInput),
    Draft(DraftInput),
    Rib,
    Coil(CoilInput),
    Gear,
    Thread,
    Lid,
    Thicken,
    OffsetFace,
    MoveFace(MoveFaceInput),
    DeleteFace,
    Flange,
    ContourFlange,
    ConvertToSheet(ConvertInput),
    Datum(DatumInput),
    ReferenceImage,
}

impl StepInput {
    /// The inputs `operation` has, in the order it asks for them, with the End face while
    /// `end_face_pending`, as To face waits for its pick.
    #[must_use]
    pub fn of(operation: &ModelingOperation, end_face_pending: bool) -> Vec<Self> {
        fn all<I: Copy>(inputs: &[I], wrap: fn(I) -> StepInput) -> Vec<StepInput> {
            inputs.iter().copied().map(wrap).collect()
        }
        match operation {
            ModelingOperation::Extrude(e) => {
                all(extrude::inputs(e, end_face_pending), Self::Extrude)
            }
            ModelingOperation::Revolve(_) => all(&RevolveInput::ALL, Self::Revolve),
            ModelingOperation::Fillet(f) => all(&fillet::inputs(f), Self::Fillet),
            ModelingOperation::Hole(h) => all(&hole::inputs(h, end_face_pending), Self::Hole),
            ModelingOperation::Pattern(p) => all(&pattern::inputs(p), Self::Pattern),
            ModelingOperation::Sweep(s) => all(sweep::inputs(s), Self::Sweep),
            ModelingOperation::Loft(_) => all(&LoftInput::ALL, Self::Loft),
            ModelingOperation::Combine(_) => all(&CombineInput::ALL, Self::Combine),
            ModelingOperation::Move(m) => all(move_body::inputs(m), Self::Move),
            ModelingOperation::Scale(s) => all(scale::inputs(s), Self::Scale),
            ModelingOperation::Split(_) => all(&SplitInput::ALL, Self::Split),
            ModelingOperation::Draft(_) => all(&DraftInput::ALL, Self::Draft),
            ModelingOperation::Coil(c) => all(coil::inputs(c), Self::Coil),
            ModelingOperation::MoveFace(_) => all(&MoveFaceInput::ALL, Self::MoveFace),
            ModelingOperation::ConvertToSheet(_) => all(&ConvertInput::ALL, Self::ConvertToSheet),
            ModelingOperation::Datum(d) => all(datum::inputs(&d.kind), Self::Datum),
            ModelingOperation::Chamfer(_) => vec![Self::Chamfer],
            ModelingOperation::Shell(_) => vec![Self::Shell],
            ModelingOperation::Rib(_) => vec![Self::Rib],
            ModelingOperation::Gear(_) => vec![Self::Gear],
            ModelingOperation::Thread(_) => vec![Self::Thread],
            ModelingOperation::Lid(_) => vec![Self::Lid],
            ModelingOperation::Thicken(_) => vec![Self::Thicken],
            ModelingOperation::OffsetFace(_) => vec![Self::OffsetFace],
            ModelingOperation::DeleteFace(_) => vec![Self::DeleteFace],
            ModelingOperation::Flange(_) => vec![Self::Flange],
            ModelingOperation::ContourFlange(_) => vec![Self::ContourFlange],
            ModelingOperation::ReferenceImage(_) => vec![Self::ReferenceImage],
            ModelingOperation::Sketch(_) | ModelingOperation::Import(_) => vec![],
        }
    }

    /// The sentence asking for this input's picks in `operation`.
    #[must_use]
    pub fn hint(self, operation: &ModelingOperation) -> Cow<'static, str> {
        let hint = match (self, operation) {
            (Self::Fillet(input), ModelingOperation::Fillet(f)) => return input.hint(f),
            (Self::Extrude(input), _) => input.hint(),
            (Self::Revolve(input), _) => input.hint(),
            (Self::Hole(input), _) => input.hint(),
            (Self::Pattern(input), _) => input.hint(),
            (Self::Sweep(input), _) => input.hint(),
            (Self::Loft(input), ModelingOperation::Loft(l)) => input.hint(l),
            (Self::Combine(input), _) => input.hint(),
            (Self::Move(input), _) => input.hint(),
            (Self::Scale(input), _) => input.hint(),
            (Self::Split(input), _) => input.hint(),
            (Self::Draft(input), _) => input.hint(),
            (Self::Coil(input), _) => input.hint(),
            (Self::MoveFace(input), ModelingOperation::MoveFace(m)) => input.hint(m),
            (Self::ConvertToSheet(input), _) => input.hint(),
            (Self::Datum(input), ModelingOperation::Datum(d)) => input.hint(&d.kind),
            (Self::Chamfer, _) => words::inputs_chamfer_edges(),
            (Self::Shell, _) => words::inputs_shell_faces(),
            (Self::Rib, _) => words::inputs_rib_curve(),
            (Self::Gear, _) => words::inputs_gear_center(),
            (Self::Thread, _) => words::inputs_thread_faces(),
            (Self::Lid, _) => words::inputs_lid_rim(),
            (Self::Thicken, _) => words::inputs_thicken_faces(),
            (Self::OffsetFace, _) => words::inputs_offset_face_faces(),
            (Self::DeleteFace, _) => words::inputs_delete_face_faces(),
            (Self::Flange, _) => words::inputs_flange_edges(),
            (Self::ContourFlange, _) => words::inputs_contour_flange_curve(),
            (Self::ReferenceImage, _) => words::inputs_plane(),
            (Self::Fillet(_) | Self::Loft(_) | Self::MoveFace(_) | Self::Datum(_), _) => "",
        };
        hint.into()
    }

    /// Empties this input of `operation`. One that always holds something goes back to what a new step
    /// starts with.
    pub fn clear(self, operation: &mut ModelingOperation) {
        match (self, operation) {
            (Self::Extrude(input), ModelingOperation::Extrude(e)) => {
                extrude::clear(e, input);
            }
            (Self::Revolve(input), ModelingOperation::Revolve(r)) => {
                revolve::clear(r, input);
            }
            (Self::Fillet(input), ModelingOperation::Fillet(f)) => {
                fillet::clear(f, input);
            }
            (Self::Hole(input), ModelingOperation::Hole(h)) => {
                hole::clear(h, input);
            }
            (Self::Pattern(input), ModelingOperation::Pattern(p)) => {
                pattern::clear(p, input);
            }
            (Self::Sweep(input), ModelingOperation::Sweep(s)) => {
                sweep::clear(s, input);
            }
            (Self::Loft(input), ModelingOperation::Loft(l)) => {
                loft::clear(l, input);
            }
            (Self::Combine(input), ModelingOperation::Combine(c)) => {
                combine::clear(c, input);
            }
            (Self::Move(input), ModelingOperation::Move(m)) => {
                move_body::clear(m, input);
            }
            (Self::Scale(input), ModelingOperation::Scale(s)) => {
                scale::clear(s, input);
            }
            (Self::Split(input), ModelingOperation::Split(s)) => {
                split::clear(s, input);
            }
            (Self::Draft(input), ModelingOperation::Draft(d)) => {
                draft::clear(d, input);
            }
            (Self::Coil(input), ModelingOperation::Coil(c)) => {
                coil::clear(c, input);
            }
            (Self::MoveFace(input), ModelingOperation::MoveFace(m)) => {
                move_face::clear(m, input);
            }
            (Self::ConvertToSheet(input), ModelingOperation::ConvertToSheet(c)) => {
                convert_to_sheet::clear(c, input);
            }
            (Self::Datum(input), ModelingOperation::Datum(d)) => {
                datum::clear(d, input);
            }
            (Self::Chamfer, ModelingOperation::Chamfer(c)) => {
                chamfer::take_edges(c, Vec::new());
            }
            (Self::Shell, ModelingOperation::Shell(s)) => s.faces.clear(),
            (Self::Rib, ModelingOperation::Rib(r)) => r.curve.curves.clear(),
            (Self::Gear, ModelingOperation::Gear(g)) => g.center = GearCenter::Origin,
            (Self::Thread, ModelingOperation::Thread(t)) => t.faces.clear(),
            (Self::Lid, ModelingOperation::Lid(l)) => l.rim = None,
            (Self::Thicken, ModelingOperation::Thicken(t)) => t.faces.clear(),
            (Self::OffsetFace, ModelingOperation::OffsetFace(f)) => f.faces.clear(),
            (Self::DeleteFace, ModelingOperation::DeleteFace(d)) => d.faces.clear(),
            (Self::Flange, ModelingOperation::Flange(f)) => f.edges.clear(),
            (Self::ContourFlange, ModelingOperation::ContourFlange(f)) => f.curve.curves.clear(),
            (Self::ReferenceImage, ModelingOperation::ReferenceImage(i)) => {
                i.plane = SketchPlane::default();
            }
            _ => {}
        }
    }

    /// What this input holds a list of, whole faces or edges of the part, `None` for one that holds
    /// something else or only one pick.
    #[must_use]
    pub const fn lists(self) -> Option<SubshapeKind> {
        match self {
            Self::Fillet(_)
            | Self::Chamfer
            | Self::Flange
            | Self::ConvertToSheet(ConvertInput::Edges) => Some(SubshapeKind::Edge),
            Self::Shell
            | Self::Draft(DraftInput::Faces)
            | Self::Thread
            | Self::Thicken
            | Self::OffsetFace
            | Self::MoveFace(MoveFaceInput::Faces)
            | Self::DeleteFace => Some(SubshapeKind::Face),
            _ => None,
        }
    }

    /// The faces or edges `operation` holds in this input, none for one [`Self::lists`] has no kind for.
    #[must_use]
    pub fn held(self, operation: &ModelingOperation) -> &[TopoRef] {
        match (self, operation) {
            (Self::Fillet(input), ModelingOperation::Fillet(f)) => fillet::edges(f, input),
            (Self::Chamfer, ModelingOperation::Chamfer(c)) => chamfer::edges(c),
            (Self::Shell, ModelingOperation::Shell(s)) => &s.faces,
            (Self::Draft(DraftInput::Faces), ModelingOperation::Draft(d)) => &d.faces,
            (Self::Thread, ModelingOperation::Thread(t)) => &t.faces,
            (Self::Thicken, ModelingOperation::Thicken(t)) => &t.faces,
            (Self::OffsetFace, ModelingOperation::OffsetFace(f)) => &f.faces,
            (Self::MoveFace(MoveFaceInput::Faces), ModelingOperation::MoveFace(m)) => &m.faces,
            (Self::DeleteFace, ModelingOperation::DeleteFace(d)) => &d.faces,
            (Self::Flange, ModelingOperation::Flange(f)) => &f.edges,
            (Self::ConvertToSheet(ConvertInput::Edges), ModelingOperation::ConvertToSheet(c)) => {
                &c.bends
            }
            _ => &[],
        }
    }

    /// Puts the faces or edges `refs` into this input of `operation` in place of those it held.
    pub fn take(self, operation: &mut ModelingOperation, refs: Vec<TopoRef>) {
        match (self, operation) {
            (Self::Fillet(input), ModelingOperation::Fillet(f)) => {
                fillet::take_edges(f, input, refs);
            }
            (Self::Chamfer, ModelingOperation::Chamfer(c)) => {
                chamfer::take_edges(c, refs);
            }
            (Self::Shell, ModelingOperation::Shell(s)) => s.faces = refs,
            (Self::Draft(DraftInput::Faces), ModelingOperation::Draft(d)) => d.faces = refs,
            (Self::Thread, ModelingOperation::Thread(t)) => t.faces = refs,
            (Self::Thicken, ModelingOperation::Thicken(t)) => t.faces = refs,
            (Self::OffsetFace, ModelingOperation::OffsetFace(f)) => f.faces = refs,
            (Self::MoveFace(MoveFaceInput::Faces), ModelingOperation::MoveFace(m)) => {
                m.faces = refs;
            }
            (Self::DeleteFace, ModelingOperation::DeleteFace(d)) => d.faces = refs,
            (Self::Flange, ModelingOperation::Flange(f)) => f.edges = refs,
            (Self::ConvertToSheet(ConvertInput::Edges), ModelingOperation::ConvertToSheet(c)) => {
                c.bends = refs;
            }
            _ => {}
        }
    }

    /// Puts `plane`, picked in `model`, into this input of `operation`. An End face takes only the one
    /// of a datum here, and an input for something else none.
    pub fn take_plane(
        self,
        operation: &mut ModelingOperation,
        plane: SketchPlane,
        model: &BuiltModel,
    ) {
        match (self, operation) {
            (Self::Extrude(ExtrudeInput::EndFace), ModelingOperation::Extrude(e)) => {
                if let SketchPlane::Datum(id) = plane {
                    extrude::end_on_datum(e, id);
                }
            }
            (Self::Hole(HoleInput::EndFace), ModelingOperation::Hole(h)) => {
                if let SketchPlane::Datum(id) = plane {
                    hole::end_on_datum(h, id);
                }
            }
            (Self::Pattern(PatternInput::Plane), ModelingOperation::Pattern(p)) => {
                pattern::take_plane(p, plane);
            }
            (Self::Move(MoveInput::To), ModelingOperation::Move(m)) => {
                move_body::take_to(m, AlignTo::Plane(plane), model);
            }
            (Self::Split(SplitInput::Splitter), ModelingOperation::Split(s)) => {
                split::take_plane(s, plane);
            }
            (Self::Draft(DraftInput::Neutral), ModelingOperation::Draft(d)) => {
                draft::take_neutral(d, plane);
            }
            (Self::Datum(input), ModelingOperation::Datum(d)) => {
                datum::take_plane(d, input, plane);
            }
            (Self::ReferenceImage, ModelingOperation::ReferenceImage(i)) => i.plane = plane,
            _ => {}
        }
    }

    /// Puts `reference`, picked in `model`, into this axis or direction of `operation`, with Flip off
    /// when that is another axis. An input for something else takes none.
    pub fn take_axis(
        self,
        operation: &mut ModelingOperation,
        reference: AxisRef,
        model: &BuiltModel,
    ) {
        match (self, operation) {
            (Self::Revolve(RevolveInput::Axis), ModelingOperation::Revolve(r)) => {
                revolve::take_axis(r, reference, model);
            }
            (Self::Pattern(input), ModelingOperation::Pattern(p)) => {
                pattern::take_axis(p, input, reference, model);
            }
            (Self::Coil(CoilInput::Axis), ModelingOperation::Coil(c)) => {
                coil::take_axis(c, reference, model);
            }
            (Self::MoveFace(MoveFaceInput::Axis), ModelingOperation::MoveFace(m)) => {
                move_face::take_axis(m, reference, model);
            }
            (Self::Datum(input), ModelingOperation::Datum(d)) => {
                datum::take_axis(d, input, reference, model);
            }
            _ => {}
        }
    }
}

/// The first input `operation` still needs before Accept.
#[must_use]
pub fn missing(operation: &ModelingOperation, dialog: &StepDialog) -> Option<StepInput> {
    match operation {
        ModelingOperation::Extrude(e) => {
            extrude::missing(e, dialog.end_face_pending).map(StepInput::Extrude)
        }
        ModelingOperation::Revolve(r) => revolve::missing(r).map(StepInput::Revolve),
        ModelingOperation::Fillet(f) => fillet::missing(f).map(StepInput::Fillet),
        ModelingOperation::Hole(h) => {
            hole::missing(h, dialog.end_face_pending).map(StepInput::Hole)
        }
        ModelingOperation::Pattern(p) => pattern::missing(p).map(StepInput::Pattern),
        ModelingOperation::Sweep(s) => sweep::missing(s).map(StepInput::Sweep),
        ModelingOperation::Loft(l) => loft::missing(l).map(StepInput::Loft),
        ModelingOperation::Combine(c) => combine::missing(c).map(StepInput::Combine),
        ModelingOperation::Move(m) => move_body::missing(m).map(StepInput::Move),
        ModelingOperation::Scale(s) => scale::missing(s).map(StepInput::Scale),
        ModelingOperation::Split(s) => split::missing(s).map(StepInput::Split),
        ModelingOperation::Draft(d) => draft::missing(d).map(StepInput::Draft),
        ModelingOperation::Coil(c) => coil::missing(c).map(StepInput::Coil),
        ModelingOperation::MoveFace(m) => move_face::missing(m).map(StepInput::MoveFace),
        ModelingOperation::ConvertToSheet(c) => {
            convert_to_sheet::missing(c).map(StepInput::ConvertToSheet)
        }
        ModelingOperation::Datum(d) => datum::missing(d).map(StepInput::Datum),
        ModelingOperation::Chamfer(c) => chamfer::edges(c).is_empty().then_some(StepInput::Chamfer),
        ModelingOperation::Shell(s) => s.faces.is_empty().then_some(StepInput::Shell),
        ModelingOperation::Rib(r) => r.curve.is_empty().then_some(StepInput::Rib),
        ModelingOperation::Thread(t) => t.faces.is_empty().then_some(StepInput::Thread),
        ModelingOperation::Lid(l) => l.rim.is_none().then_some(StepInput::Lid),
        ModelingOperation::Thicken(t) => t.faces.is_empty().then_some(StepInput::Thicken),
        ModelingOperation::OffsetFace(f) => f.faces.is_empty().then_some(StepInput::OffsetFace),
        ModelingOperation::DeleteFace(d) => d.faces.is_empty().then_some(StepInput::DeleteFace),
        ModelingOperation::Flange(f) => f.edges.is_empty().then_some(StepInput::Flange),
        ModelingOperation::ContourFlange(f) => {
            f.curve.is_empty().then_some(StepInput::ContourFlange)
        }
        ModelingOperation::Gear(_)
        | ModelingOperation::ReferenceImage(_)
        | ModelingOperation::Sketch(_)
        | ModelingOperation::Import(_) => None,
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

/// The axis `reference`, picked in `model` into an input holding `held`, with Flip off when that
/// is another axis.
#[must_use]
pub fn repicked_axis(held: Option<&Axis>, reference: AxisRef, model: &BuiltModel) -> Axis {
    match held {
        Some(held) => model.repicked_axis(held, reference),
        None => Axis::picked(reference),
    }
}

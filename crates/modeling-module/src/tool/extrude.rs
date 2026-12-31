//! The inputs of the Extrude dialog: its profiles, its extent with the End face, its mode and
//! Flip, and how a new Extrude starts from the part and the selection.

use super::inputs::words;
use super::kind::{FirstPick, Kind, NewStep, NoSwitch, Takes};
use super::sizes::{default_depth, default_face_depth, Rounding};
use super::{expressions, newest_sketch, StepDialog, StepTool, Writes};
use crate::built_model::BuiltModel;
use crate::built_model::{NextSide, Turned};
use crate::expression::{Expression, Parameter};
use crate::inputs::ProjectInputs;
use crate::number::{Input, Number};
use crate::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection, ADDS_NOTHING,
    CUTS_FLIPPED, REMOVES_NOTHING,
};
use crate::operation::sketch::Sketch;
use crate::operation::sketch::SketchPlane;
use crate::operation::{ModelingChange, ModelingOperation};
use crate::persistent_data::{ModelingTransaction, Step};
use crate::session_data::{Draft, DraftOrigin};
use crate::step_error::StepWarning;
use crate::topo::name::TopoRef;
use std::borrow::Cow;
use uuid::Uuid;

/// The Extent choices of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtentKind {
    /// Distance.
    Blind,
    Symmetric,
    ThroughAll,
    /// To face, ending on a picked face or datum plane.
    UpToFace,
    UpToNext,
}

impl ExtentKind {
    /// The choice showing `extent`, `None` for one the dialog does not offer.
    #[must_use]
    pub const fn of(extent: &ExtrudeExtent) -> Option<Self> {
        match extent {
            ExtrudeExtent::Blind { .. } => Some(Self::Blind),
            ExtrudeExtent::Symmetric { .. } => Some(Self::Symmetric),
            ExtrudeExtent::ThroughAll => Some(Self::ThroughAll),
            ExtrudeExtent::UpToFace(_) | ExtrudeExtent::UpToDatum(_) => Some(Self::UpToFace),
            ExtrudeExtent::UpToNext | ExtrudeExtent::UpToNextBackward => Some(Self::UpToNext),
            ExtrudeExtent::TwoSides { .. } => None,
        }
    }
}

/// An input Accept waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtrudeInput {
    Profiles,
    EndFace,
}

impl ExtrudeInput {
    /// The sentence asking for this input's picks.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Profiles => words::inputs_extrude_profiles(),
            Self::EndFace => words::inputs_extrude_end_face(),
        }
    }
}

/// The inputs `extrude` has, in the order it asks for them, `end_face_pending` while To face
/// waits for its pick.
#[must_use]
pub const fn inputs(extrude: &Extrude, end_face_pending: bool) -> &'static [ExtrudeInput] {
    if end_face_pending || extrude.extent.ends_on_face_or_datum() {
        &[ExtrudeInput::Profiles, ExtrudeInput::EndFace]
    } else {
        &[ExtrudeInput::Profiles]
    }
}

/// The first input `extrude` still needs before Accept, `end_face_pending` while To face
/// waits for its pick.
#[must_use]
pub const fn missing(extrude: &Extrude, end_face_pending: bool) -> Option<ExtrudeInput> {
    if extrude.faces.is_empty() && extrude.regions.is_empty() {
        Some(ExtrudeInput::Profiles)
    } else if end_face_pending && !extrude.extent.ends_on_face_or_datum() {
        Some(ExtrudeInput::EndFace)
    } else {
        None
    }
}

/// Starts a new Extrude on the newest unsuppressed sketch of `steps`, the built ones
/// ([`StepTool::built_steps`]), half as deep as the sketch is large, with no profiles picked yet.
pub fn start(
    extrude: &mut Extrude,
    steps: &[Step],
    inputs: &dyn ProjectInputs,
    rounding: Rounding,
) {
    if let Some((sketch_id, sketch)) = newest_sketch(steps) {
        extrude.sketch_id = sketch_id;
        extrude.extent = ExtrudeExtent::Blind {
            depth: default_depth(sketch, inputs, rounding),
        };
    }
    extrude.regions = RegionSelection::Regions(vec![]);
}

/// Ends `extrude` on the one selected datum plane `datums` holds, when the selection also has
/// profiles: regions or a flat face.
pub fn end_on_selected_datum(extrude: &mut Extrude, datums: &[Uuid], profiles: bool) {
    if let ([datum], true) = (datums, profiles) {
        extrude.set_extent(ExtrudeExtent::UpToDatum(*datum));
    }
}

/// Extrudes the flat faces `faces` along their normals in place of sketch regions.
pub fn take_faces(extrude: &mut Extrude, faces: Vec<TopoRef>) {
    // Every face of a step reads its normal out of the material once its faces change.
    extrude.faces_oriented |= faces != extrude.faces;
    extrude.faces = faces;
    extrude.regions = RegionSelection::Regions(vec![]);
}

/// Extrudes the regions `regions` of the sketch `sketch_id` in place of faces.
pub fn take_regions(extrude: &mut Extrude, sketch_id: Uuid, regions: RegionSelection) {
    extrude.faces.clear();
    extrude.sketch_id = sketch_id;
    extrude.regions = regions;
}

/// Ends `extrude` on the face `face`, which no longer is one of its profiles unless it is the
/// only one.
pub fn end_on_face(extrude: &mut Extrude, face: TopoRef) {
    let mut others = extrude.faces.clone();
    others.retain(|profile| profile.name != face.name);
    if !others.is_empty() {
        take_faces(extrude, others);
    }
    extrude.set_extent(ExtrudeExtent::UpToFace(Box::new(face)));
}

/// Ends `extrude` on the plane of the datum step `datum`.
pub fn end_on_datum(extrude: &mut Extrude, datum: Uuid) {
    extrude.set_extent(ExtrudeExtent::UpToDatum(datum));
}

/// Empties `input`. Without its End face an Extrude goes through all.
pub fn clear(extrude: &mut Extrude, input: ExtrudeInput) {
    match input {
        ExtrudeInput::Profiles => {
            extrude.regions = RegionSelection::Regions(vec![]);
            extrude.faces.clear();
        }
        ExtrudeInput::EndFace if extrude.extent.ends_on_face_or_datum() => {
            extrude.set_extent(ExtrudeExtent::ThroughAll);
        }
        ExtrudeInput::EndFace => {}
    }
}

/// Sizes a new Extrude's depth to its first profiles: half the first face, or half the sketch
/// `sketch` it extrudes.
pub fn size_to_profiles(
    extrude: &mut Extrude,
    sketch: Option<&Sketch>,
    inputs: &dyn ProjectInputs,
    rounding: Rounding,
) {
    if let ExtrudeExtent::Blind { depth } | ExtrudeExtent::Symmetric { depth } = &mut extrude.extent
    {
        if !extrude.faces.is_empty() {
            *depth = default_face_depth(&extrude.faces, rounding);
        } else if let Some(sketch) = sketch {
            *depth = default_depth(sketch, inputs, rounding);
        }
    }
}

/// What choosing an Extent does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtentChoice {
    /// The Extrude with the new extent.
    Set(Extrude),
    /// To face, which waits for its End face, `true` while the extent does not end on one yet.
    AwaitsEndFace(bool),
}

impl StepTool<'_> {
    /// The drafted Extrude.
    fn drafted_extrude(&self) -> Option<&Extrude> {
        match &self.draft()?.item.operation {
            ModelingOperation::Extrude(e) => Some(e),
            _ => None,
        }
    }

    /// What choosing `kind` as the drafted Extrude's Extent does: a Distance keeps the depth it
    /// has or starts from the profiles' size, To face waits for its End face.
    #[must_use]
    pub fn extent(&self, kind: ExtentKind, inputs: &dyn ProjectInputs) -> Option<ExtentChoice> {
        let extrude = self.drafted_extrude()?;
        let rounding = Rounding::of(self.units);
        let depth = Number::Depth
            .get(&ModelingOperation::Extrude(extrude.clone()))
            .or_else(|| {
                if !extrude.faces.is_empty() {
                    return Some(default_face_depth(&extrude.faces, rounding));
                }
                match self.step(extrude.sketch_id).map(|s| &s.operation) {
                    Some(ModelingOperation::Sketch(sketch)) => {
                        Some(default_depth(sketch, inputs, rounding))
                    }
                    _ => None,
                }
            })
            .unwrap_or_else(|| rounding.radius());
        let extent = match kind {
            ExtentKind::UpToFace => {
                return Some(ExtentChoice::AwaitsEndFace(
                    !extrude.extent.ends_on_face_or_datum(),
                ));
            }
            ExtentKind::Blind => ExtrudeExtent::Blind { depth },
            ExtentKind::Symmetric => ExtrudeExtent::Symmetric { depth },
            ExtentKind::ThroughAll => ExtrudeExtent::ThroughAll,
            ExtentKind::UpToNext if extrude.extent.ends_on_next() => extrude.extent.clone(),
            ExtentKind::UpToNext => ExtrudeExtent::UpToNext,
        };
        let mut extrude = extrude.clone();
        extrude.set_extent(extent);
        Some(ExtentChoice::Set(extrude))
    }

    /// Whether the drafted Extrude runs against the profile normal, which Flip shows: by the
    /// value its depth has now, or by the side a To next one `landed` on in the build of the
    /// draft. `None` for an extent Flip can't turn. `outer` holds the parameters of the assembly
    /// around the part.
    #[must_use]
    pub fn flip_pressed(&self, outer: &[Parameter], landed: Option<NextSide>) -> Option<bool> {
        match self.resolved(outer)? {
            ModelingOperation::Extrude(extrude) if extrude.extent.ends_on_next() => self
                .drafted_landing(landed)
                .map(|side| side.backward)
                .or_else(|| extrude.extent.flipped()),
            ModelingOperation::Extrude(extrude) => extrude.extent.flipped(),
            _ => None,
        }
    }

    /// `landed` when it is the side of the drafted To next extrude.
    fn drafted_landing(&self, landed: Option<NextSide>) -> Option<NextSide> {
        let to_next = self.drafted_extrude()?.extent.ends_on_next();
        landed.filter(|side| to_next && self.draft().is_some_and(|d| d.item.id == side.step))
    }

    /// The edit storing the side the drafted To next extrude `landed` on, `None` when its extent
    /// already looks there first.
    pub(super) fn landing_edit(&self, landed: Option<NextSide>) -> Option<ModelingTransaction> {
        let side = self.drafted_landing(landed)?;
        let extent = ExtrudeExtent::to_next(side.backward);
        (self.drafted_extrude()?.extent != extent).then_some(ModelingTransaction::Edit {
            step_id: side.step,
            change: ModelingChange::Extrude(ExtrudeChange::SetExtent(extent)),
        })
    }

    /// Whether the draft is still the Extrude the last Flip made.
    pub(super) fn flip_pressed_last(&self, dialog: &StepDialog) -> bool {
        let drafted = self.drafted_extrude();
        drafted.is_some() && drafted == dialog.flipped.as_ref()
    }

    /// Why the last Flip left a To next extrude on the side it `landed` on, `None` when it
    /// turned it or something else changed since.
    #[must_use]
    pub fn flip_note(&self, dialog: &StepDialog, landed: Option<NextSide>) -> Option<&'static str> {
        let side = self.drafted_landing(landed)?;
        let turned = side.turned.filter(|_| self.flip_pressed_last(dialog))?;
        Some(match turned {
            Turned::NoBody => words::inputs_extrude_flip_meets_no_body(),
            Turned::PartMisses => words::inputs_extrude_flip_misses_body(),
        })
    }

    /// Whether the draft is a new Subtract of a depth along the profile normal whose side the
    /// user has not picked, which turns around when its build says it [`Self::cuts_flipped`].
    #[must_use]
    pub fn may_turn_cut(&self, dialog: &StepDialog) -> bool {
        !dialog.side_picked
            && dialog.mode_turned.is_none()
            && self
                .draft()
                .is_some_and(|d| matches!(d.origin, DraftOrigin::New(_)))
            && self.drafted_extrude().is_some_and(|e| {
                e.picked_mode == Some(ExtrudeMode::Subtract)
                    && matches!(e.extent, ExtrudeExtent::Blind { depth } if depth > 0.0)
            })
    }

    /// Whether `warning` says that the draft removes nothing until it turns around.
    #[must_use]
    pub fn cuts_flipped(&self, warning: &StepWarning) -> bool {
        warning.message == CUTS_FLIPPED && self.draft().is_some_and(|d| d.item.id == warning.step)
    }

    /// Whether the dialog may change Add or Subtract for the draft: a new Distance extrude whose
    /// mode the user has not picked, once its depth was flipped, dragged or negative.
    #[must_use]
    pub fn may_turn_mode(&self, dialog: &StepDialog) -> bool {
        let new = |d: &Draft| matches!(d.origin, DraftOrigin::New(_));
        self.draft().is_some_and(new)
            && self.drafted_extrude().is_some_and(|e| {
                let ExtrudeExtent::Blind { depth } = e.extent else {
                    return false;
                };
                if e.picked_mode.is_none() {
                    dialog.aimed || depth < 0.0
                } else {
                    dialog.mode_turned.is_some()
                }
            })
    }

    /// Whether `warning` says that the draft changes nothing as an add or as a cut.
    #[must_use]
    pub fn changes_nothing(&self, warning: &StepWarning) -> bool {
        [ADDS_NOTHING, REMOVES_NOTHING]
            .iter()
            .any(|text| warning.message.starts_with(text))
            && self.draft().is_some_and(|d| d.item.id == warning.step)
    }

    /// The draft as an add where `warning` says it cuts nothing, and as a cut where it says it
    /// adds nothing. `None` when the dialog leaves its mode alone.
    #[must_use]
    pub fn mode_turned(
        &self,
        dialog: &StepDialog,
        warning: &StepWarning,
    ) -> Option<ModelingOperation> {
        if !self.may_turn_mode(dialog) || !self.changes_nothing(warning) {
            return None;
        }
        let mode = if warning.message.starts_with(REMOVES_NOTHING) {
            ExtrudeMode::Add
        } else {
            ExtrudeMode::Subtract
        };
        let now = self.drafted_extrude()?;
        // One that changes nothing either way would go to and fro.
        let went_back = dialog.mode_turned.as_ref().is_some_and(|before| {
            before.mode() == mode
                && (&before.extent, &before.regions, &before.faces)
                    == (&now.extent, &now.regions, &now.faces)
        });
        (now.mode() != mode && !went_back)
            .then(|| self.with_mode(mode))
            .flatten()
    }

    /// Whether Subtract turned the drafted Extrude around and still runs it that way.
    fn cut_turned(&self, dialog: &StepDialog) -> bool {
        dialog.cut_turned
            && !dialog.side_picked
            && self.drafted_extrude().is_some_and(|e| {
                e.picked_mode == Some(ExtrudeMode::Subtract) && e.extent.flipped() == Some(true)
            })
    }

    /// Whether `value` typed into `number` runs against the profile normal, into the body, as the
    /// cut Subtract turned around does.
    #[must_use]
    pub fn types_into_body(&self, dialog: &StepDialog, number: Number, value: f64) -> bool {
        number == Number::Depth && value > 0.0 && self.cut_turned(dialog)
    }

    /// Whether picking `mode` turns the drafted Extrude back out of the body Subtract turned it into.
    #[must_use]
    pub fn turns_back(&self, dialog: &StepDialog, mode: ExtrudeMode) -> bool {
        mode != ExtrudeMode::Subtract && self.cut_turned(dialog)
    }

    /// The drafted Extrude run the other way, and the expression its depth reads then, negated,
    /// when Flip turned the depth around. A To next one looks away from the side it `landed` on.
    /// An Extrude keeps adding while the part has no body.
    #[must_use]
    pub fn flipped(&self, landed: Option<NextSide>) -> Option<(Extrude, Option<Expression>)> {
        let before = self.drafted_extrude()?;
        let mut after = before.clone();
        match self.drafted_landing(landed) {
            Some(side) => after.extent = ExtrudeExtent::to_next(!side.backward),
            None => after.flip(),
        }
        after.settle_mode(self.body_before());
        let depth = |e: &Extrude| match e.extent {
            ExtrudeExtent::Blind { depth } => depth,
            _ => 0.0,
        };
        let input = Input::Number(Number::Depth);
        let negated = (depth(before) * depth(&after) < 0.0)
            .then(|| {
                self.draft()?
                    .item
                    .expressions
                    .iter()
                    .find(|(i, _)| *i == input)
            })
            .flatten()
            .map(|(_, expression)| expression.negated());
        Some((after, negated))
    }

    /// Runs the drafted Distance extrude the other way as part of the newest undo step.
    #[must_use]
    pub fn turned(&self) -> Writes {
        let Some((extrude, negated)) = self.flipped(None) else {
            return Writes::new();
        };
        let mut edits = self.edits(&ModelingOperation::Extrude(extrude));
        edits.extend(self.draft().zip(negated).map(|(draft, expression)| {
            expressions::set(
                draft.item.id,
                Input::Number(Number::Depth),
                Some(expression),
            )
        }));
        expressions::edits(self.persistent, true, edits)
    }
}

impl Kind for Extrude {
    type Input = ExtrudeInput;
    type Switch = NoSwitch;

    fn inputs(&self, end_face_pending: bool) -> Vec<ExtrudeInput> {
        inputs(self, end_face_pending).to_vec()
    }

    fn missing(&self, end_face_pending: bool) -> Option<ExtrudeInput> {
        missing(self, end_face_pending)
    }

    fn hint(&self, input: ExtrudeInput) -> Cow<'static, str> {
        input.hint().into()
    }

    fn takes(input: ExtrudeInput) -> Takes {
        match input {
            ExtrudeInput::Profiles => Takes::Other,
            ExtrudeInput::EndFace => Takes::Plane,
        }
    }

    fn clear(&mut self, input: ExtrudeInput) {
        clear(self, input);
    }

    fn switch(&mut self, switch: NoSwitch) {
        match switch {}
    }

    fn take_plane(&mut self, input: ExtrudeInput, plane: SketchPlane, _model: &BuiltModel) {
        if let (ExtrudeInput::EndFace, SketchPlane::Datum(datum)) = (input, plane) {
            end_on_datum(self, datum);
        }
    }

    fn set_mode(&mut self, mode: ExtrudeMode, owns_faces: bool) {
        self.pick_mode(mode);
        self.owns_faces = owns_faces;
    }

    fn start(&mut self, from: &NewStep) {
        start(self, from.steps, from.inputs, from.sizes.rounding);
    }

    fn size_to_first_pick(&mut self, pick: &FirstPick) {
        let sketch = pick.steps.iter().find(|step| step.id == self.sketch_id);
        let sketch = sketch.and_then(|step| match &step.operation {
            ModelingOperation::Sketch(sketch) => Some(sketch),
            _ => None,
        });
        size_to_profiles(self, sketch, pick.inputs, pick.rounding);
    }
}

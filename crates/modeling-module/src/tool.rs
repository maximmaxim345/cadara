//! The tools of a part without a UI: what a step dialog does with a draft, which the dialog, a
//! test and an outside program drive alike.
//!
//! A [`StepTool`] reads a part's committed steps and its session, with the open [`Draft`], and
//! returns the [`Writes`] each action makes: opening a step seeded from a selection, setting its
//! inputs, Accept, Cancel and Undo inside the draft. [`StepTool::evaluate`] refuses a typed value
//! with its reason and [`StepTool::refusal`] says what blocks Accept. Builds include the open
//! draft while its preview is on, and [`StepTool::status`] reads the errors, warnings and info
//! lines a build gave the draft's step. What the dialog keeps beside the draft between actions
//! lives in a [`StepDialog`] its caller holds. Every kind of step has its inputs in a module of its
//! own, like [`extrude`], and [`inputs`] brings them together.
//!
//! ```
//! use modeling_module::tool::{self, StepDialog, StepTool};
//! use modeling_module::operation::{extrude::Extrude, ModelingOperation};
//! use modeling_module::number::Number;
//! use modeling_module::persistent_data::PersistentData;
//! use modeling_module::session_data::SessionData;
//! use module::DataSection;
//!
//! let (persistent, mut session) = (PersistentData::default(), SessionData::default());
//! let mut dialog = StepDialog::default();
//! let operation = ModelingOperation::Extrude(Extrude::default());
//! let draft = StepTool::new_draft(uuid::Uuid::new_v4(), "Extrude 1".into(), operation, None, Some(1));
//! for write in StepTool::open(draft) {
//!     let module::tool::Write::Session(change) = write else { unreachable!() };
//!     session.apply(change);
//! }
//! let tool = StepTool::new(&persistent, &session);
//! assert_eq!(tool.evaluate(Number::Depth, "0", &[]), Err("Enter a length other than 0, like 10 or 5 mm.".into()));
//! let deeper = tool.with_number(Number::Depth, 5.0).expect("a draft is open");
//! let writes = StepTool::edit(&mut dialog.batch, None, tool.edits(&deeper), false);
//! assert!(!writes.is_empty());
//! ```

pub mod chamfer;
pub mod coil;
pub mod combine;
pub mod contour_flange;
pub mod convert_to_sheet;
pub mod datum;
pub mod draft;
pub mod extrude;
pub mod faces;
pub mod fillet;
pub mod flange;
pub mod gear;
pub mod hole;
pub mod inputs;
pub mod last_sizes;
pub mod lid;
pub mod loft;
pub mod move_body;
pub mod move_face;
pub mod offset_face;
pub mod pattern;
pub mod revolve;
pub mod rib;
pub mod scale;
pub mod shell;
pub mod sizes;
pub mod split;
pub mod sweep;
pub mod thicken;
pub mod thread;

use crate::body::{BodyId, PieceMark};
use crate::built_model::{BuiltModel, NextSide};
use crate::expression::{Expression, ExpressionError, Parameter, Units};
use crate::inputs::ProjectInputs;
use crate::number::{Input, Number};
use crate::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use crate::operation::hole::{Hole, HoleKind};
use crate::operation::hole_size::{HoleFit, HoleShape, HoleSize};
use crate::operation::pattern::Axis;
use crate::operation::sketch::Sketch;
use crate::operation::thread_step::ByHand;
use crate::operation::{ModelingChange, ModelingOperation, Operation};
use crate::persistent_data::{ModelingTransaction, PersistentData, Step};
use crate::profile::{shown_profile, RegionRef};
use crate::session_data::{Draft, DraftOrigin, SessionChange, SessionData, StepDraft};
use crate::step_error::{StepError, StepNote, StepWarning};
use crate::ModelingModule;
use module::tool::{Batches, Write};
use std::borrow::Cow;
use uuid::Uuid;

/// What a step tool writes: steps to the part's log, drafts and the rest to the session.
pub type Writes = module::tool::Writes<ModelingTransaction, SessionChange>;

/// Records `writes` on `cb`, in order, as changes of `data`.
pub fn record(
    writes: Writes,
    data: &project::DataView<'_, ModelingModule>,
    cb: &mut project::ChangeBuilder,
) {
    for write in writes {
        match write {
            Write::Persistent(tx) => data.apply_persistent(tx, cb),
            Write::Session(change) => data.apply_session(change, cb),
        }
    }
}

/// A run of draft edits that undo as one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Batch {
    /// Typing into one number.
    Number(Number),
    /// One drag of a placement manipulator.
    Placement,
}

/// The newest unsuppressed sketch of `steps`, which a new step takes its profiles from.
fn newest_sketch(steps: &[Step]) -> Option<(Uuid, &Sketch)> {
    let mut newest = steps.iter().rev().filter(|step| !step.suppressed);
    newest.find_map(|step| match &step.operation {
        ModelingOperation::Sketch(sketch) => Some((step.id, sketch)),
        _ => None,
    })
}

/// What a step dialog keeps beside its draft between actions.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepDialog {
    /// The batch the last edit ran in.
    pub batch: Batches<Batch>,
    /// The extent waits for its End face: To face was chosen and nothing picked yet, while
    /// builds keep the extent from before.
    pub end_face_pending: bool,
    /// The Extrude the last Flip made, whose status says when Flip changes nothing.
    pub flipped: Option<Extrude>,
    /// A click into the Faces field of a Delete face or Move face takes the clicked face alone, not
    /// the ones making up a feature with it.
    pub single_faces: bool,
    /// The axis the user chose, also when a Move face would have started with the same one.
    pub chosen_axis: Option<Axis>,
    /// The user picked the side a cut runs to, by Flip or by dragging its depth.
    pub side_picked: bool,
    /// Subtract turned the new Extrude around into the body, so a typed depth runs that way too.
    pub cut_turned: bool,
    /// The user pressed Flip or dragged the depth of the Extrude.
    pub aimed: bool,
    /// The new Extrude as it was when the dialog last changed Add or Subtract for it, `None` once
    /// the user picks one.
    pub mode_turned: Option<Extrude>,
    /// What the user chose for a new thread, which its first face leaves alone.
    pub thread_by_hand: ThreadByHand,
}

/// What the user chose for a new thread, each time with the undo steps the draft had then, so Undo
/// takes a choice back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadByHand(Vec<(usize, ByHand)>);

impl ThreadByHand {
    /// What is chosen while the draft has `depth` undo steps.
    #[must_use]
    pub fn at(&self, depth: usize) -> ByHand {
        let chosen = self.0.iter().rev().find(|(then, _)| *then <= depth);
        chosen.map_or_else(ByHand::default, |(_, by_hand)| *by_hand)
    }

    /// Holds `by_hand` for a draft with `depth` undo steps.
    pub fn choose(&mut self, depth: usize, by_hand: ByHand) {
        self.0.retain(|(then, _)| *then < depth);
        self.0.push((depth, by_hand));
    }

    /// Forgets what was undone, once an edit follows on a draft with `depth` undo steps.
    pub fn forget_undone(&mut self, depth: usize) {
        self.0.retain(|(then, _)| *then <= depth);
    }
}

/// The errors, warnings and info lines a build gave one step, in its dialog's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepStatus<'a> {
    pub errors: Vec<&'a StepError>,
    pub warnings: Vec<&'a StepWarning>,
    pub notes: Vec<&'a StepNote>,
}

/// The numbers a hole size fills, the diameter first, which alone follows another fit, and the
/// depth last, which only some sizes fill.
const FILLED_BY_SIZE: [Number; 8] = [
    Number::Diameter,
    Number::CounterboreDiameter,
    Number::CounterboreDepth,
    Number::CountersinkDiameter,
    Number::CountersinkAngle,
    Number::AcrossFlats,
    Number::AcrossFlat,
    Number::HoleDepth,
];

/// A state of the drafted hole with the expressions of its numbers.
type HoleState<'a> = (&'a Hole, &'a [(Input, Expression)]);

fn expression_in(expressions: &[(Input, Expression)], number: Number) -> Option<&Expression> {
    expressions
        .iter()
        .find(|(input, _)| *input == Input::Number(number))
        .map(|(_, expression)| expression)
}

/// What switching a drafted hole to another shape brings back.
struct HeldShapes<'a> {
    /// The hole as it was last sized, by picking a size or by hand, not by a switch.
    sized: &'a Hole,
    /// The newest state in each shape since.
    held: Vec<(HoleShape, HoleState<'a>)>,
}

impl<'a> HeldShapes<'a> {
    fn held(&self, shape: HoleShape) -> Option<HoleState<'a>> {
        let found = self.held.iter().find(|(held, _)| *held == shape)?;
        Some(found.1)
    }

    fn hold(&mut self, state: HoleState<'a>) {
        let shape = HoleShape::of(&state.0.kind);
        self.held.retain(|(held, _)| *held != shape);
        self.held.push((shape, state));
    }

    /// The size a switch to `shape` gives.
    fn size_in(&self, shape: HoleShape) -> Option<HoleSize> {
        self.held(shape)
            .map_or_else(|| self.sized.size_in(shape), |(hole, _)| hole.size.clone())
    }
}

/// The step dialog of a part, over its committed data and the session holding the draft.
#[derive(Debug, Clone, Copy)]
pub struct StepTool<'a> {
    persistent: &'a PersistentData,
    session: &'a SessionData,
    units: Units,
}

impl<'a> StepTool<'a> {
    #[must_use]
    pub const fn new(persistent: &'a PersistentData, session: &'a SessionData) -> Self {
        Self {
            persistent,
            session,
            units: persistent.units(),
        }
    }

    /// The dialog typing and rounding in `units`, those of the assembly around an inline part.
    #[must_use]
    pub const fn with_units(self, units: Units) -> Self {
        Self { units, ..self }
    }

    #[must_use]
    pub const fn of(data: &project::DataView<'a, ModelingModule>) -> Self {
        Self::new(data.persistent, data.session_data)
    }

    /// The step open in its dialog.
    #[must_use]
    pub const fn draft(&self) -> Option<&'a Draft> {
        self.session.draft.as_ref()
    }

    /// The newest value `read` takes from the open draft's earlier states, so a choice switched
    /// away and back keeps what was typed.
    #[must_use]
    pub fn drafted_before<T>(&self, read: impl Fn(&ModelingOperation) -> Option<T>) -> Option<T> {
        let earlier = self.draft()?.history.iter().rev();
        earlier
            .map(|state| &state.snapshot.operation)
            .find_map(read)
    }

    #[must_use]
    pub fn steps(&self) -> &'a [Step] {
        self.persistent.steps()
    }

    /// The steps before the rollback bar, the ones a new step can build on.
    #[must_use]
    pub fn built_steps(&self) -> &'a [Step] {
        let steps = self.steps();
        &steps[..self.session.built_count(steps)]
    }

    /// The step as the dialog sees it: the draft version while drafting.
    #[must_use]
    pub fn step(&self, id: Uuid) -> Option<&'a Step> {
        self.session.step(self.steps(), id)
    }

    /// Whether the step the open draft edits is no longer in the part, so Accept adds it again.
    #[must_use]
    pub fn deleted(&self) -> bool {
        self.draft().is_some_and(|draft| {
            matches!(draft.origin, DraftOrigin::Edit { .. })
                && self.steps().iter().all(|s| s.id != draft.item.id)
        })
    }

    /// Whether a step before the draft puts material into the own body.
    #[must_use]
    pub fn body_before(&self) -> bool {
        self.session
            .placed_draft()
            .is_some_and(|draft| draft.body_before(self.steps()))
    }

    /// A new step's draft, going before `before` or at the end.
    #[must_use]
    pub const fn new_draft(
        id: Uuid,
        name: String,
        operation: ModelingOperation,
        before: Option<Uuid>,
        part_number: Option<u32>,
    ) -> Draft {
        Draft {
            item: Step {
                id,
                name,
                operation,
                part_number,
                expressions: vec![],
                suppressed: false,
                merged: false,
                joins_touching: true,
                piece_marks: vec![],
            },
            origin: DraftOrigin::New(before),
            preview: true,
            history: vec![],
            redo: vec![],
        }
    }

    /// The draft editing the committed `step`.
    #[must_use]
    pub const fn edit_draft(step: Step) -> Draft {
        Draft {
            item: step,
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        }
    }

    /// Opens `draft` in its dialog.
    #[must_use]
    pub fn open(draft: Draft) -> Writes {
        let mut writes = Writes::new();
        writes.session(SessionChange::OpenDraft(draft));
        writes
    }

    /// The part number of a new step with `operation` at `before`, `None` for kinds that make
    /// no part: above `shown`, the parts the part shows, and above every part number of the
    /// steps after it or suppressed.
    #[must_use]
    pub fn part_number(
        &self,
        operation: &ModelingOperation,
        before: Option<Uuid>,
        shown: impl IntoIterator<Item = u32>,
    ) -> Option<u32> {
        if !matches!(
            operation,
            ModelingOperation::Extrude(_)
                | ModelingOperation::Revolve(_)
                | ModelingOperation::Sweep(_)
                | ModelingOperation::Loft(_)
                | ModelingOperation::Coil(_)
                | ModelingOperation::Gear(_)
                | ModelingOperation::Thicken(_)
                | ModelingOperation::Lid(_)
                | ModelingOperation::ContourFlange(_)
                | ModelingOperation::Pattern(_)
                | ModelingOperation::Split(_)
        ) {
            return None;
        }
        let steps = self.steps();
        let later = before
            .and_then(|b| steps.iter().position(|s| s.id == b))
            .map_or(&[][..], |i| &steps[i..]);
        Some(
            shown
                .into_iter()
                .chain(later.iter().filter_map(|s| s.part_number))
                .chain(
                    steps
                        .iter()
                        .filter(|s| s.suppressed)
                        .filter_map(|s| s.part_number),
                )
                .max()
                .unwrap_or(0)
                + 1,
        )
    }

    /// Gives an Extrude, Revolve or Sweep without profiles the single filled region of its
    /// sketch, while no step builds on that sketch. The pick is the region as drawn. The pieces
    /// projected edges cut it into in the sketch as walked, which `shown` gives, are accepted
    /// like with Looks right. Returns the pick when the sketch has projections, for
    /// [`Self::settle_only_region`].
    pub fn seed_only_region(
        &self,
        operation: &mut ModelingOperation,
        inputs: &dyn ProjectInputs,
        shown: impl FnOnce(Uuid, &Sketch) -> Sketch,
    ) -> Option<RegionRef> {
        let (sketch_id, regions) = match operation {
            ModelingOperation::Extrude(e) if e.faces.is_empty() => (e.sketch_id, &mut e.regions),
            ModelingOperation::Revolve(r) => (r.sketch_id, &mut r.regions),
            ModelingOperation::Sweep(s) => (s.profile_sketch, &mut s.regions),
            _ => return None,
        };
        if !matches!(regions, RegionSelection::Regions(list) if list.is_empty()) {
            return None;
        }
        let steps = self.steps();
        if steps
            .iter()
            .any(|s| !s.suppressed && s.operation.referenced_steps().contains(&sketch_id))
        {
            return None;
        }
        let (sketch, mut region) = steps.iter().find_map(|s| match &s.operation {
            ModelingOperation::Sketch(sketch) if s.id == sketch_id => {
                Some((sketch, sizes::only_region(sketch_id, sketch, inputs)?))
            }
            _ => None,
        })?;
        let projected = sketch.has_projections();
        if projected {
            region = with_pieces(region, &shown(sketch_id, sketch), inputs);
        }
        *regions = RegionSelection::Regions(vec![region.clone()]);
        projected.then_some(region)
    }

    /// Accepts the pieces `region`, which [`Self::seed_only_region`] picked before its sketch was
    /// walked, has in the sketch as `walked`, wherever the draft still holds the pick, without an
    /// undo step.
    #[must_use]
    pub fn settle_only_region(
        region: &RegionRef,
        walked: &Sketch,
        inputs: &dyn ProjectInputs,
    ) -> Writes {
        let mut writes = Writes::new();
        let settled = with_pieces(region.clone(), walked, inputs);
        if settled != *region {
            writes.session(SessionChange::SettleRegion {
                from: region.clone(),
                to: settled,
            });
        }
        writes
    }

    /// The draft edits that make the draft's operation `operation`, one per changed field,
    /// none when it already is.
    #[must_use]
    pub fn edits(&self, operation: &ModelingOperation) -> Vec<ModelingTransaction> {
        let Some(draft) = self.draft() else {
            return vec![];
        };
        let step_id = draft.item.id;
        draft
            .item
            .operation
            .changes_to(operation)
            .into_iter()
            .map(|change| ModelingTransaction::Edit { step_id, change })
            .collect()
    }

    /// [`Self::edits`], with the marks of the bodies `operation` holds in `model`. A body the draft
    /// newly holds or that is in `picked` is marked as it is now, the others keep their mark.
    #[must_use]
    pub fn marked_edits(
        &self,
        operation: &ModelingOperation,
        model: &BuiltModel,
        picked: &[BodyId],
    ) -> Vec<ModelingTransaction> {
        let mut edits = self.edits(operation);
        let Some(draft) = self.draft() else {
            return edits;
        };
        let held = draft.item.operation.bodies();
        if picked.is_empty() && operation.bodies() == held {
            return edits;
        }
        let marks: Vec<PieceMark> = operation
            .bodies()
            .into_iter()
            .filter_map(|id| {
                if picked.contains(id) || !held.contains(&id) {
                    model.piece_mark(id)
                } else {
                    draft
                        .item
                        .piece_marks
                        .iter()
                        .find(|m| m.body == *id)
                        .cloned()
                }
            })
            .collect();
        if marks != draft.item.piece_marks {
            edits.push(ModelingTransaction::MarkPieces {
                step_id: draft.item.id,
                marks,
            });
        }
        edits
    }

    /// The [`Self::marked_edits`] that a pick makes. A hole placed anew on a cylinder drops the
    /// expressions of its distance and angle, which would move it back.
    #[must_use]
    pub fn picked_edits(
        &self,
        operation: &ModelingOperation,
        model: &BuiltModel,
        picked: &[BodyId],
    ) -> Vec<ModelingTransaction> {
        let mut edits = self.marked_edits(operation, model, picked);
        let cylinder = |operation: &ModelingOperation| match operation {
            ModelingOperation::Hole(hole) => hole.on_cylinder().cloned(),
            _ => None,
        };
        let Some(draft) = self.draft() else {
            return edits;
        };
        let placed = cylinder(operation);
        if placed.is_some() && placed != cylinder(&draft.item.operation) {
            edits.extend(self.without_expressions(&[Number::FromEnd, Number::Around]));
        }
        edits
    }

    /// The edits that drop the expressions the draft's `numbers` have.
    fn without_expressions(&self, numbers: &[Number]) -> Vec<ModelingTransaction> {
        let Some(draft) = self.draft() else {
            return vec![];
        };
        let step_id = draft.item.id;
        numbers
            .iter()
            .map(|number| Input::Number(*number))
            .filter(|input| self.expression_of(step_id, *input).is_some())
            .map(|input| ModelingTransaction::SetExpression {
                step_id,
                input,
                expression: None,
                settled: None,
            })
            .collect()
    }

    /// Makes `edits` to the draft, as a new undo step unless `batch` continues the batch of the
    /// edit before, showing the preview again with `resume_preview`.
    #[must_use]
    pub fn edit(
        batches: &mut Batches<Batch>,
        batch: Option<Batch>,
        edits: Vec<ModelingTransaction>,
        resume_preview: bool,
    ) -> Writes {
        let mut writes = Writes::new();
        if edits.is_empty() {
            return writes;
        }
        if batches.starts(batch) {
            writes.session(SessionChange::CheckpointDraft);
        }
        if resume_preview {
            writes.session(SessionChange::SetDraftPreview(true));
        }
        for edit in edits {
            writes.session(SessionChange::EditDraft(edit));
        }
        writes
    }

    /// The draft's operation with `number` at `value`, an Extrude adding while the part has no
    /// body to cut.
    #[must_use]
    pub fn with_number(&self, number: Number, value: f64) -> Option<ModelingOperation> {
        let mut operation = self.draft()?.item.operation.clone();
        number.set(&mut operation, value);
        if let ModelingOperation::Extrude(e) = &mut operation {
            e.settle_mode(self.body_before());
        }
        Some(operation)
    }

    /// Whether the draft owns its faces once it combines as `mode`. An accepted New body step keeps
    /// what it stored, since picks elsewhere may know its body by a shared face.
    fn owns_faces_as(&self, mode: ExtrudeMode) -> bool {
        self.draft()
            .and_then(|draft| self.steps().iter().find(|step| step.id == draft.item.id))
            .and_then(|step| step.operation.new_body_owns_faces())
            .unwrap_or(mode == ExtrudeMode::NewBody)
    }

    /// The edits that size the drafted hole for `size`, or make it a custom one, replacing the
    /// expressions of the numbers the size fills. None for a nut or a shaft on a cylinder, where a
    /// pocket fits no round face.
    #[must_use]
    pub fn size_edits(&self, size: Option<HoleSize>) -> Vec<ModelingTransaction> {
        let Some(ModelingOperation::Hole(before)) = self.draft().map(|d| &d.item.operation) else {
            return vec![];
        };
        let mut hole = before.clone();
        let sizes = size.is_some();
        hole.pick_size(size);
        if sizes && !hole::fits(HoleShape::of(&hole.kind), before) {
            return vec![];
        }
        if hole.size.is_none() {
            return self.sizing_edits(hole, 0, |_| None);
        }
        let sized = hole.size_depth();
        let own = self.own_depth(before, &hole).filter(|_| sized.is_none());
        let (own, expression) = own.unzip();
        if let Some(depth) = sized.or(own).or_else(|| self.unchosen_depth()) {
            hole.seat_recess(depth);
        }
        let kept = usize::from(sized.is_none() && own.is_none());
        self.sizing_edits(hole, FILLED_BY_SIZE.len() - kept, |number| {
            expression.flatten().filter(|_| number == Number::HoleDepth)
        })
    }

    /// The drafted hole as a `shape`, with the size and numbers it last had in it, or those of
    /// the nut, shaft or screw nearest to what it was sized for since. `None` for a hole that
    /// has it.
    #[must_use]
    pub fn reshaped(&self, shape: HoleShape) -> Option<Hole> {
        let draft = self.draft()?;
        let ModelingOperation::Hole(before) = &draft.item.operation else {
            return None;
        };
        if HoleShape::of(&before.kind) == shape {
            return None;
        }
        let mut hole = before.clone();
        let shapes = self.held_shapes()?;
        if let Some((earlier, _)) = shapes.held(shape) {
            hole.kind = earlier.kind;
            hole.size.clone_from(&earlier.size);
            hole.thread.clone_from(&earlier.thread);
            if let (
                Some(turn),
                HoleKind::Hexagon { turn: t, .. } | HoleKind::DShaft { turn: t, .. },
            ) = (before.turn(), &mut hole.kind)
            {
                *t = turn;
            }
            if let (ExtrudeExtent::Blind { depth }, ExtrudeExtent::Blind { depth: was }) =
                (&mut hole.extent, &earlier.extent)
            {
                *depth = *was;
            }
            return Some(hole);
        }
        if let Some(size) = shapes.sized.size_in(shape) {
            hole.pick_size(Some(size));
        } else {
            hole.kind = HoleKind::Simple {
                diameter: hole.diameter(),
            };
            hole.size = None;
        }
        if hole.size_depth().is_none() {
            if let Some((depth, _)) = self.own_depth(before, &hole) {
                hole.seat_recess(depth);
            }
        }
        Some(hole)
    }

    /// The states of the drafted hole in this dialog with their expressions, the one now last.
    fn hole_states(&self) -> impl DoubleEndedIterator<Item = HoleState<'a>> {
        self.draft().into_iter().flat_map(|draft| {
            let earlier = draft.history.iter().map(|state| &state.snapshot);
            earlier
                .map(|state| (&state.operation, state.expressions.as_slice()))
                .chain([(&draft.item.operation, draft.item.expressions.as_slice())])
                .filter_map(|(operation, expressions)| match operation {
                    ModelingOperation::Hole(hole) => Some((hole, expressions)),
                    _ => None,
                })
        })
    }

    /// The depth, with its expression, for the drafted hole `before` once it is `after`, whose
    /// size fills none: the one from before a size filled it. `None` while `before` doesn't have
    /// the depth of its size.
    fn own_depth(&self, before: &Hole, after: &Hole) -> Option<(f64, Option<&'a Expression>)> {
        let mut filled = before.clone();
        filled.seat_recess(before.size_depth()?);
        if filled.extent != before.extent {
            return None;
        }
        let typed = self
            .hole_states()
            .rev()
            .filter(|(hole, _)| hole.size_depth().is_none())
            .find_map(|(hole, expressions)| match hole.extent {
                ExtrudeExtent::Blind { depth } => {
                    Some((depth, expression_in(expressions, Number::HoleDepth)))
                }
                _ => None,
            });
        let as_typed = typed.filter(|(_, expression)| expression.is_some());
        as_typed
            .or_else(|| self.unchosen_depth().map(|depth| (depth, None)))
            .or(typed)
            .or_else(|| Some((2.0 * after.diameter(), None)))
    }

    /// What switching the drafted hole to another shape brings back.
    fn held_shapes(&self) -> Option<HeldShapes<'a>> {
        let mut states = self.hole_states();
        let mut now = states.next()?;
        let mut shapes = HeldShapes {
            sized: now.0,
            held: Vec::new(),
        };
        for next in states {
            let shape = HoleShape::of(&next.0.kind);
            let given = if HoleShape::of(&now.0.kind) == shape {
                now.0.size.clone()
            } else {
                shapes.size_in(shape)
            };
            shapes.hold(now);
            let resized = next
                .0
                .size
                .as_ref()
                .is_some_and(|size| !given.is_some_and(|given| given.same_screw(size)));
            if resized {
                shapes.held.clear();
            }
            if resized || next.0.size.is_none() {
                shapes.sized = next.0;
            }
            now = next;
        }
        Some(shapes)
    }

    /// The edits that make the drafted hole `hole`, a round one from a pocket or the other way,
    /// replacing the expressions of the numbers a size fills where its value changes by those the
    /// numbers had in that shape.
    #[must_use]
    pub fn reshape_edits(&self, hole: Hole) -> Vec<ModelingTransaction> {
        let Some(ModelingOperation::Hole(before)) = self.draft().map(|d| &d.item.operation) else {
            return vec![];
        };
        let kept = usize::from(before.extent == hole.extent);
        let held = self
            .held_shapes()
            .and_then(|shapes| shapes.held(HoleShape::of(&hole.kind)));
        let after = ModelingOperation::Hole(hole.clone());
        self.sizing_edits(hole, FILLED_BY_SIZE.len() - kept, |number| {
            let (was, expressions) = held?;
            let was = number.get(&ModelingOperation::Hole(was.clone()))?;
            let same = number.get(&after)?.to_bits() == was.to_bits();
            expression_in(expressions, number).filter(|_| same)
        })
    }

    /// The edits that give the drafted hole another fit, replacing the expression of its diameter.
    #[must_use]
    pub fn fit_edits(&self, fit: HoleFit) -> Vec<ModelingTransaction> {
        let Some(ModelingOperation::Hole(before)) = self.draft().map(|d| &d.item.operation) else {
            return vec![];
        };
        let mut hole = before.clone();
        hole.pick_fit(fit);
        self.sizing_edits(hole, 1, |_| None)
    }

    /// The edits that give the drafted hole the thread of its screw, or take its thread away.
    #[must_use]
    pub fn thread_edits(&self, threaded: bool) -> Vec<ModelingTransaction> {
        let Some(ModelingOperation::Hole(before)) = self.draft().map(|d| &d.item.operation) else {
            return vec![];
        };
        let mut hole = before.clone();
        hole.set_threaded(threaded);
        let filled = usize::from(threaded && hole.size.is_some());
        self.sizing_edits(hole, filled, |_| None)
    }

    /// The depth its size gives the drafted hole, else the one it started with, while nobody
    /// chose one for it since.
    #[must_use]
    pub fn resting_depth(&self) -> Option<f64> {
        let first = self.unchosen_depth()?;
        match &self.draft()?.item.operation {
            ModelingOperation::Hole(hole) => hole.size_depth().or(Some(first)),
            _ => None,
        }
    }

    /// The depth the drafted hole started with, while nobody chose one for it since. One that
    /// started at the depth of its size starts twice as deep as wide without it.
    #[must_use]
    pub fn unchosen_depth(&self) -> Option<f64> {
        let draft = self.draft()?;
        if !matches!(draft.origin, DraftOrigin::New(_))
            || self
                .expression_of(draft.item.id, Input::Number(Number::HoleDepth))
                .is_some()
        {
            return None;
        }
        let holes: Vec<(f64, &Hole)> = self
            .hole_states()
            .filter_map(|(hole, _)| match hole.extent {
                ExtrudeExtent::Blind { depth } => Some((depth, hole)),
                _ => None,
            })
            .collect();
        // A size or type moves the depth together with the recess, a user only the depth.
        let chosen = holes.windows(2).any(|pair| {
            let [(before, old), (after, new)] = pair else {
                return false;
            };
            before.to_bits() != after.to_bits() && old.kind == new.kind && old.size == new.size
        });
        let (depth, first) = holes.first().filter(|_| !chosen)?;
        Some(match first.size_depth() {
            Some(_) => 2.0 * first.diameter(),
            None => *depth,
        })
    }

    /// The edits to `hole`, with `expression` in place of what the first `filled` numbers a size
    /// fills were typed as.
    fn sizing_edits(
        &self,
        hole: Hole,
        filled: usize,
        expression: impl Fn(Number) -> Option<&'a Expression>,
    ) -> Vec<ModelingTransaction> {
        let Some(draft) = self.draft() else {
            return vec![];
        };
        let step_id = draft.item.id;
        let mut edits = self.edits(&ModelingOperation::Hole(hole));
        edits.extend(FILLED_BY_SIZE[..filled].iter().filter_map(|number| {
            let input = Input::Number(*number);
            let expression = expression(*number);
            (expression != self.expression_of(step_id, input)).then(|| {
                ModelingTransaction::SetExpression {
                    step_id,
                    input,
                    expression: expression.cloned(),
                    settled: None,
                }
            })
        }));
        edits
    }

    /// The edits that drop the expressions of `numbers` in the draft.
    #[must_use]
    pub fn dropped_expressions(&self, numbers: &[Number]) -> Vec<ModelingTransaction> {
        let Some(draft) = self.draft() else {
            return vec![];
        };
        let step_id = draft.item.id;
        let inputs = numbers.iter().map(|number| Input::Number(*number));
        inputs
            .filter(|input| self.expression_of(step_id, *input).is_some())
            .map(|input| ModelingTransaction::SetExpression {
                step_id,
                input,
                expression: None,
                settled: None,
            })
            .collect()
    }

    /// The draft's operation combining with the part as `mode`.
    #[must_use]
    pub fn with_mode(&self, mode: ExtrudeMode) -> Option<ModelingOperation> {
        let mut operation = self.draft()?.item.operation.clone();
        match &mut operation {
            ModelingOperation::Extrude(e) => {
                e.pick_mode(mode);
                e.owns_faces = self.owns_faces_as(mode);
            }
            ModelingOperation::Revolve(r) => revolve::set_mode(r, mode, self.owns_faces_as(mode)),
            ModelingOperation::Sweep(s) => s.mode = mode,
            ModelingOperation::Loft(l) => {
                l.mode = mode;
                l.owns_faces = self.owns_faces_as(mode);
            }
            ModelingOperation::Coil(c) => c.mode = mode,
            // A hole in the shape of a gear is no ring gear, so a gear never subtracts.
            ModelingOperation::Gear(g) if mode != ExtrudeMode::Subtract => {
                g.new_body = mode == ExtrudeMode::NewBody;
            }
            ModelingOperation::Thicken(t) => t.mode = mode,
            ModelingOperation::ContourFlange(f) => f.mode = mode,
            _ => {}
        }
        Some(operation)
    }

    /// The expression of `input` of step `step_id`.
    fn expression_of(&self, step_id: Uuid, input: Input) -> Option<&'a Expression> {
        self.step(step_id).and_then(|step| {
            step.expressions
                .iter()
                .find(|(i, _)| *i == input)
                .map(|(_, e)| e)
        })
    }

    /// Types `input` of the drafted step as `expression`, or as a plain value for `None`, as a
    /// new undo step unless `batch` continues the batch of the edit before. Nothing when it
    /// already holds it.
    #[must_use]
    pub fn type_expression(
        &self,
        batches: &mut Batches<Batch>,
        batch: Option<Batch>,
        input: Input,
        expression: Option<Expression>,
    ) -> Writes {
        let mut writes = Writes::new();
        let Some(step_id) = self.draft().map(|d| d.item.id) else {
            return writes;
        };
        if self.expression_of(step_id, input) == expression.as_ref() {
            return writes;
        }
        if batches.starts(batch) {
            writes.session(SessionChange::CheckpointDraft);
        }
        writes.session(SessionChange::EditDraft(
            ModelingTransaction::SetExpression {
                step_id,
                input,
                expression,
                settled: None,
            },
        ));
        writes
    }

    /// The draft's operation with the values its expressions have now, reading `outer`, the
    /// parameters of the assembly around the part.
    #[must_use]
    pub fn resolved(&self, outer: &[Parameter]) -> Option<ModelingOperation> {
        let draft = self.draft()?;
        Some(
            self.persistent
                .resolved(&draft.item, outer)
                .0
                .operation
                .clone(),
        )
    }

    /// The value `text` stands for in `number` of the draft, in mm or degrees, or why the
    /// dialog refuses it. `outer` holds the parameters of the assembly around the part.
    ///
    /// # Errors
    /// Returns the line the dialog shows under the field: the text is no expression, names an
    /// unknown parameter, or gives a value `number` does not take, such as a length past
    /// [`LENGTH_LIMIT`](crate::number::LENGTH_LIMIT) the draft doesn't hold already.
    pub fn evaluate(&self, number: Number, text: &str, outer: &[Parameter]) -> Result<f64, String> {
        let scope = self.persistent.parameters().scoped(outer);
        let operation = self.resolved(outer);
        let hint = || {
            let operation = operation.as_ref();
            operation.map_or_else(|| number.hint(), |operation| number.hint_in(operation))
        };
        let value = Expression::new(text, self.units)
            .evaluate(number.unit(), &scope)
            .map_err(|e| match e {
                ExpressionError::Invalid => hint().to_string(),
                e => e.to_string(),
            })?;
        let held = operation.as_ref().and_then(|o| number.get(o)) == Some(value);
        let refusal = (!held)
            .then(|| number.unit().size_refusal(value))
            .flatten()
            .or_else(|| {
                operation.as_ref().map_or_else(
                    || (!number.accepts(value)).then(hint),
                    |operation| number.refusal(operation, value),
                )
            });
        refusal.map_or(Ok(value), |hint| Err(hint.to_string()))
    }

    /// What blocks Accept of the draft besides refused typed values, `None` when nothing does.
    #[must_use]
    pub fn refusal(&self, dialog: &StepDialog) -> Option<Cow<'static, str>> {
        let operation = &self.draft()?.item.operation;
        inputs::missing(operation, dialog).map(|input| input.hint(operation))
    }

    /// Whether `step` is the draft waiting for its End face, whose builds still have the extent
    /// from before, so its status says nothing yet.
    #[must_use]
    pub fn awaits_end_face(&self, step: &Step, dialog: &StepDialog) -> bool {
        if self.draft().is_none_or(|d| d.item.id != step.id) {
            return false;
        }
        match &step.operation {
            ModelingOperation::Extrude(e) => {
                extrude::missing(e, dialog.end_face_pending) == Some(extrude::ExtrudeInput::EndFace)
            }
            ModelingOperation::Hole(h) => {
                hole::missing(h, dialog.end_face_pending) == Some(hole::HoleInput::EndFace)
            }
            _ => false,
        }
    }

    /// Whether `warning` says that a To next extrude turned to its other side while the draft
    /// chooses that side anew: a new step, one with other inputs than the part's, or one whose
    /// Flip was pressed last. Accept then stores the side it lands on.
    #[must_use]
    pub fn chooses_side(&self, warning: &StepWarning, dialog: &StepDialog) -> bool {
        let turned = matches!(
            warning.accept.as_slice(),
            [ModelingTransaction::Edit {
                change: ModelingChange::Extrude(ExtrudeChange::SetExtent(extent)),
                ..
            }] if extent.ends_on_next()
        );
        let Some(draft) = self.draft().filter(|d| turned && d.item.id == warning.step) else {
            return false;
        };
        self.flip_pressed_last(dialog)
            || self
                .steps()
                .iter()
                .find(|s| s.id == draft.item.id)
                .is_none_or(|s| s.operation != draft.item.operation)
    }

    /// What a build said about `step`: the errors, warnings and info lines of it among `errors`,
    /// `warnings` and `notes`, none while it awaits its End face.
    #[must_use]
    pub fn status<'m>(
        &self,
        step: &Step,
        dialog: &StepDialog,
        errors: &'m [StepError],
        warnings: &'m [StepWarning],
        notes: &'m [StepNote],
    ) -> StepStatus<'m> {
        let stale = self.awaits_end_face(step, dialog);
        let of_step = |id: Uuid| id == step.id && !stale;
        StepStatus {
            errors: errors.iter().filter(|e| of_step(e.step)).collect(),
            warnings: warnings
                .iter()
                .filter(|w| of_step(w.step) && !self.chooses_side(w, dialog))
                .collect(),
            notes: notes.iter().filter(|n| of_step(n.step)).collect(),
        }
    }

    /// Accepts the draft into the part as one undo step and closes its dialog, leaving the
    /// draft's sketch. A step made in a rolled back tree keeps the bar right after it. A sketch
    /// that doesn't solve any more, since the step changed while its draft was open, stays open
    /// with that change. A To next extrude keeps its extent, [`Self::accept_landed`] stores the
    /// side a build says it takes.
    #[must_use]
    pub fn accept(&self) -> Writes {
        self.accept_landed(None)
    }

    /// Like [`Self::accept`], storing the side a To next extrude `landed` on in the build of the
    /// draft ([`crate::built_model::BuiltModel::next_side`]), so a wall that changes later
    /// doesn't move it to its other side.
    #[must_use]
    pub fn accept_landed(&self, landed: Option<NextSide>) -> Writes {
        let mut writes = Writes::new();
        let Some(mut draft) = self.draft().cloned() else {
            return writes;
        };
        if let Some(edit) = self.landing_edit(landed) {
            draft.edit(edit);
        }
        let committed = self.steps().iter().find(|s| s.id == draft.item.id);
        let draft = match committed.map(|step| draft.caught_up(step)) {
            Some((draft, true)) => {
                writes.session(SessionChange::OpenDraft(draft));
                return writes;
            }
            Some((draft, false)) => draft,
            None => draft,
        };
        let deleted = self.session.draft_deleted.as_ref();
        // A step deleted before anything followed its dialog is added as drafted, at the end.
        let lost =
            (self.deleted() && deleted.is_none()).then(|| draft.clone().rebased(self.steps()).0);
        let draft = lost.as_ref().unwrap_or(&draft);
        let (mut transactions, session) = draft.accept(committed, deleted, self.session.rollback);
        // A new step goes into the folder whose steps lie on both sides of the bar.
        if let Some(ModelingTransaction::Create(create)) = transactions.first_mut() {
            create.folder = create
                .before
                .and_then(|id| self.steps().iter().position(|s| s.id == id))
                .and_then(|at| self.persistent.folder_around(at, at))
                .map(|folder| folder.id);
        }
        for tx in self.persistent.settled(transactions) {
            writes.persistent(tx);
        }
        for change in session {
            writes.session(change);
        }
        if self.session.active_sketch == Some(draft.item.id) {
            writes.session(SessionChange::LeaveSketch);
        }
        writes
    }

    /// Closes the dialog without touching the part, leaving the draft's sketch.
    #[must_use]
    pub fn cancel(&self) -> Writes {
        let mut writes = Writes::new();
        let sketching = self
            .draft()
            .is_some_and(|d| self.session.active_sketch == Some(d.item.id));
        writes.session(SessionChange::CloseDraft);
        if sketching {
            writes.session(SessionChange::LeaveSketch);
        }
        writes
    }

    /// Undoes the draft's newest undo step, or redoes the newest undone one with `redo`.
    #[must_use]
    pub fn undo(dialog: &mut StepDialog, redo: bool) -> Writes {
        dialog.batch.end();
        // The Extrude it goes back to keeps the mode it had.
        dialog.aimed = false;
        let mut writes = Writes::new();
        writes.session(if redo {
            SessionChange::RedoDraft
        } else {
            SessionChange::UndoDraft
        });
        writes
    }
}

/// `region` with the regions it covers in `shown` accepted, none while it is there as it is. In the
/// one instance of a pattern it stops following the count once projected edges divide it, as no
/// copy of it could be found.
fn with_pieces(mut region: RegionRef, shown: &Sketch, inputs: &dyn ProjectInputs) -> RegionRef {
    region.accepted.clear();
    let Some(profile) = shown_profile(region.key.sketch, shown, inputs) else {
        return region;
    };
    if profile.picked_by(shown, &region).is_none() {
        region.pattern = None;
    }
    let picked = profile.picked_by(shown, &region).unwrap_or_default();
    if picked.iter().all(|piece| piece.key != region.key) {
        region.accepted = picked.into_iter().map(|piece| piece.key.clone()).collect();
    }
    region
}

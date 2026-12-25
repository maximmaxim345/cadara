use crate::expression::Expression;
use crate::fields::stored;
use crate::number::{Input, Number};
use crate::operation::extrude::RegionSelection;
use crate::operation::move_body::MoveBodyChange;
use crate::operation::reference_image::{MovedImage, ReferenceImageChange};
use crate::operation::sketch::SketchChange;
use crate::operation::sketch_solve::{solve_typed, typed_moves};
use crate::operation::{ModelingChange, ModelingOperation};
use crate::persistent_data::{Create, ModelingTransaction, Rename, Step};
use crate::placement::{differs, MovedNumbers};
use module::draft::Drafted;
use module::DataSection;
use serde::{Deserialize, Serialize};
use sketch_solver::SolveStatus;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// The active sketch-editing tool.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SketchTool {
    #[default]
    Select,
    Line,
    /// A rectangle from two opposite corners.
    Rectangle,
    /// A rectangle from its center and a corner.
    CenterRectangle,
    /// A rectangle from the ends of one side and its depth.
    ThreePointRectangle,
    /// A circle from its center and a point on its rim.
    Circle,
    /// A circle from the ends of a diameter.
    TwoPointCircle,
    /// A circle through three points.
    ThreePointCircle,
    /// An arc from its ends and a point on it.
    Arc,
    /// An arc from its center, its start and the angle of its end.
    CenterArc,
    /// An arc leaving the end of a line or arc along it.
    TangentArc,
    /// A center-to-center slot.
    Slot,
    /// A regular polygon from its center and a corner.
    Polygon,
    /// A regular polygon from its center and the middle of a side.
    CircumscribedPolygon,
    /// A smooth curve through every clicked point.
    Spline,
    /// A lone point at each click.
    Point,
    Trim,
    Extend,
    /// Projects clicked model edges and faces into the sketch.
    Project,
    /// A constraint armed for picking its entities.
    Constrain(ConstraintKind),
}

/// A toolbar constraint, which creates different constraint types depending on the picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ConstraintKind {
    Dimension,
    Coincident,
    Concentric,
    Horizontal,
    Vertical,
    Parallel,
    Collinear,
    Perpendicular,
    Tangent,
    Equal,
    Midpoint,
    Symmetric,
    /// Holds geometry where it lies, or lets go of it when all of it is fixed.
    Fix,
}

/// Where this session's design walk stops: the rollback bar of the tree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Rollback {
    /// Build every step.
    #[default]
    End,
    /// Build steps up to and including this one.
    After(Uuid),
    /// Build nothing.
    Start,
}

/// A step open in its dialog, previewed by the walk but not in the model until accepted.
///
/// Its preview is off while a pick field needs the model without it.
pub type Draft = module::draft::Draft<Step>;

/// Where a draft's step comes from: a new step inserted before a step or appended, or a committed step.
pub type DraftOrigin = module::draft::Origin<Step>;

pub type DraftCheckpoint = module::draft::Checkpoint<Step>;

/// What an undo step of a step draft restores: the step without its id, part and suppression.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StepSnapshot {
    pub operation: crate::operation::ModelingOperation,
    pub name: String,
    pub expressions: Vec<(crate::number::Input, crate::expression::Expression)>,
    pub piece_marks: Vec<crate::body::PieceMark>,
}

impl Drafted for Step {
    type Edit = ModelingTransaction;
    type Snapshot = StepSnapshot;
    /// The step a new step goes before, `None` appends it.
    type Place = Option<Uuid>;

    fn apply(&mut self, edit: &ModelingTransaction) {
        if edit.step_id() == Some(self.id) {
            self.apply_edit(edit.clone());
        }
    }

    fn supersedes(later: &ModelingTransaction, earlier: &ModelingTransaction) -> bool {
        later.supersedes(earlier)
    }

    fn snapshot(&self) -> StepSnapshot {
        StepSnapshot {
            operation: self.operation.clone(),
            name: self.name.clone(),
            expressions: self.expressions.clone(),
            piece_marks: self.piece_marks.clone(),
        }
    }

    fn restore(&mut self, snapshot: StepSnapshot) {
        self.operation = snapshot.operation;
        self.name = snapshot.name;
        self.expressions = snapshot.expressions;
        self.piece_marks = snapshot.piece_marks;
    }

    /// Keeps the name typed in the dialog.
    fn rebase(snapshot: &mut StepSnapshot, replayed: Self) {
        snapshot.operation = replayed.operation;
        snapshot.expressions = replayed.expressions;
        snapshot.piece_marks = replayed.piece_marks;
    }

    /// Moves a sketch to where its constraints solve, unless the walk solves it.
    fn settle(&self) -> Vec<ModelingTransaction> {
        let moves = self.own_sketch().map_or_else(Vec::new, typed_moves);
        let edit = |change| ModelingTransaction::Edit {
            step_id: self.id,
            change: ModelingChange::Sketch(change),
        };
        moves.into_iter().map(edit).collect()
    }
}

/// What the shown build reads of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownSession<'a> {
    pub draft: Option<ShownDraft<'a>>,
    pub rollback: Rollback,
    pub hidden_parts: &'a BTreeSet<crate::body::PartId>,
    pub handle_drag: bool,
}

impl<'a> ShownSession<'a> {
    /// What a build of the steps before the open draft reads, `None` without a draft.
    #[must_use]
    pub fn before_draft(self) -> Option<BeforeDraft<'a>> {
        self.draft.map(|draft| BeforeDraft {
            step: draft.step.id,
            splice: draft.splice,
            hidden_parts: self.hidden_parts,
        })
    }
}

/// What a build of the steps before an open draft reads of a session: where the draft goes, not what it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BeforeDraft<'a> {
    pub step: Uuid,
    pub splice: Splice,
    pub hidden_parts: &'a BTreeSet<crate::body::PartId>,
}

/// What the shown build reads of an open draft: its step as it stands, without its undo history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownDraft<'a> {
    pub step: &'a Step,
    pub splice: Splice,
    pub preview: bool,
}

/// Where a draft's step goes into the steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Splice {
    /// A new step, before `before` or appended.
    Insert { before: Option<Uuid> },
    /// An edited step, in place of its committed version.
    Replace,
}

impl ShownDraft<'_> {
    /// Puts the draft into `steps`: inserted when new, replacing its step when edited.
    pub fn splice_into(&self, steps: &mut Vec<Step>) {
        match self.splice {
            Splice::Insert { before } => {
                let pos = before
                    .and_then(|b| steps.iter().position(|s| s.id == b))
                    .unwrap_or(steps.len());
                steps.insert(pos, self.step.clone());
            }
            Splice::Replace => {
                if let Some(slot) = steps.iter_mut().find(|s| s.id == self.step.id) {
                    *slot = self.step.clone();
                }
            }
        }
    }
}

/// What a step draft does beyond every draft.
pub trait StepDraft: Sized {
    #[must_use]
    fn shown(&self) -> ShownDraft<'_>;

    /// Puts the draft into `steps`: inserted when new, replacing its step when edited.
    fn splice_into(&self, steps: &mut Vec<Step>);

    /// The draft's step and the steps after it once it goes into `steps`, which none of its inputs can name.
    #[must_use]
    fn steps_from(&self, steps: &[Step]) -> BTreeSet<Uuid>;

    /// Whether a step before the draft in `steps` puts material into the own
    /// body, leaving suppressed steps out for a new step.
    #[must_use]
    fn body_before(&self, steps: &[Step]) -> bool;

    /// The persistent and session changes that accept this draft as one batch.
    #[must_use]
    fn accept(
        &self,
        committed: Option<&Step>,
        rollback: Rollback,
    ) -> (Vec<ModelingTransaction>, Vec<SessionChange>);

    /// The draft on top of `steps` as they are now, and whether its step still fits them.
    ///
    /// An edit draft replays its recorded edits, and those of every undo
    /// step, onto the committed step. What they give there of a sketch is
    /// solved when it differs from what the draft shows, or marked as merged
    /// when it doesn't solve. Without that step it becomes a new step at the
    /// end. A new step whose insert position vanished appends.
    #[must_use]
    fn rebased(self, steps: &[Step]) -> (Self, bool);

    /// The edit draft on top of `committed` as Accept writes it, and whether its sketch doesn't
    /// solve with what changed there since. Only then it keeps its undo steps.
    #[must_use]
    fn caught_up(&self, committed: &Step) -> (Self, bool);
}

impl StepDraft for Draft {
    fn shown(&self) -> ShownDraft<'_> {
        ShownDraft {
            step: &self.item,
            splice: match &self.origin {
                DraftOrigin::New(before) => Splice::Insert { before: *before },
                DraftOrigin::Edit { .. } => Splice::Replace,
            },
            preview: self.preview,
        }
    }

    fn splice_into(&self, steps: &mut Vec<Step>) {
        self.shown().splice_into(steps);
    }

    fn steps_from(&self, steps: &[Step]) -> BTreeSet<Uuid> {
        let mut steps = steps.to_vec();
        self.splice_into(&mut steps);
        steps
            .iter()
            .skip_while(|s| s.id != self.item.id)
            .map(|s| s.id)
            .collect()
    }

    fn body_before(&self, steps: &[Step]) -> bool {
        let mut steps = steps.to_vec();
        self.splice_into(&mut steps);
        if matches!(self.origin, DraftOrigin::New(_)) {
            steps.retain(|s| !s.suppressed);
        }
        crate::dependencies::body_before(&steps, self.item.id)
    }

    fn accept(
        &self,
        committed: Option<&Step>,
        rollback: Rollback,
    ) -> (Vec<ModelingTransaction>, Vec<SessionChange>) {
        let mut session = vec![];
        let transactions = match &self.origin {
            DraftOrigin::New(before) => {
                // A step created in a rolled-back tree keeps the bar right after it.
                if rollback != Rollback::End {
                    session.push(SessionChange::SetRollback(Rollback::After(self.item.id)));
                }
                let create = ModelingTransaction::Create(Create {
                    id: self.item.id,
                    before: *before,
                    name: self.item.name.clone(),
                    operation: self.item.operation.clone(),
                    part_number: self.item.part_number,
                    folder: None,
                });
                std::iter::once(create)
                    .chain(self.item.expressions.iter().map(|(input, expression)| {
                        ModelingTransaction::SetExpression {
                            step_id: self.item.id,
                            input: *input,
                            expression: Some(expression.clone()),
                            settled: None,
                        }
                    }))
                    .chain((!self.item.piece_marks.is_empty()).then(|| {
                        ModelingTransaction::MarkPieces {
                            step_id: self.item.id,
                            marks: self.item.piece_marks.clone(),
                        }
                    }))
                    .collect()
            }
            DraftOrigin::Edit { edits } => committed.map_or_else(Vec::new, |step| {
                let mut txs = if step.operation == self.item.operation
                    && step.expressions == self.item.expressions
                    && step.piece_marks == self.item.piece_marks
                {
                    vec![]
                } else {
                    without_moves_back(edits, step, &self.item)
                };
                if step.name != self.item.name {
                    txs.push(ModelingTransaction::Rename(Rename {
                        id: self.item.id,
                        new_name: self.item.name.clone(),
                    }));
                }
                txs
            }),
        };
        session.push(SessionChange::CloseDraft);
        (transactions, session)
    }

    fn rebased(mut self, steps: &[Step]) -> (Self, bool) {
        if let DraftOrigin::New(Some(before)) = self.origin {
            if steps.iter().all(|s| s.id != before) {
                self.origin = DraftOrigin::New(None);
            }
        }
        let committed = steps.iter().find(|s| s.id == self.item.id);
        let shown = self.item.snapshot();
        let (mut draft, fits) = self.rebased_onto(committed);
        if let Some(committed) = committed.filter(|_| fits) {
            draft.item.merged = committed.merged || left_unsolved(&draft, &shown);
        }
        (draft, fits)
    }

    fn caught_up(&self, committed: &Step) -> (Self, bool) {
        // Every undo step costs a replay, and only a draft that stays open needs them.
        let without_undo = Self {
            history: Vec::new(),
            redo: Vec::new(),
            ..self.clone()
        };
        let steps = std::slice::from_ref(committed);
        let (draft, _) = without_undo.rebased(steps);
        if left_unsolved(&draft, &self.item.snapshot()) {
            return (self.clone().rebased(steps).0, true);
        }
        (draft, false)
    }
}

/// `edits`, which lead from `committed` to `item`, without what they did to where a Move step, an
/// image or a sketch lies that ends as it was, so they don't undo a move of it made apart.
fn without_moves_back(
    edits: &[ModelingTransaction],
    committed: &Step,
    item: &Step,
) -> Vec<ModelingTransaction> {
    const MOVED: [Number; 6] = [
        Number::X,
        Number::Y,
        Number::Z,
        Number::RotateX,
        Number::RotateY,
        Number::RotateZ,
    ];
    const IMAGE: [Number; 3] = [Number::X, Number::Y, Number::Rotation];
    let mut kept = edits.to_vec();
    // A draft an older build kept can hold a whole placement or plane, which sets all of it again.
    if kept.iter().any(sets_whole_place) {
        return kept;
    }
    let typed = |step: &Step, input: Input| -> Option<Expression> {
        let mut own = step.expressions.iter();
        let typed = own.find(|(typed, _)| *typed == input);
        typed.map(|(_, expression)| expression.clone())
    };
    let stays = |input: Input| {
        let was = stored(&committed.operation, input);
        let is = stored(&item.operation, input);
        typed(committed, input) == typed(item, input)
            && was.zip(is).is_some_and(|(was, is)| !differs(was, is))
    };
    let numbers: &[Number] = match (&committed.operation, &item.operation) {
        (_, ModelingOperation::Move(_)) => {
            let moves = kept.iter_mut().filter_map(moved_body);
            MovedNumbers::settle(moves, |i| stays(Input::Number(MOVED[i])));
            &MOVED
        }
        (_, ModelingOperation::ReferenceImage(_)) => {
            let moves = kept.iter_mut().filter_map(moved_image);
            MovedImage::settle(moves, |i| stays(Input::Number(IMAGE[i])));
            &IMAGE
        }
        (ModelingOperation::Sketch(was), ModelingOperation::Sketch(is)) => {
            let base_stays = was.plane.base() == is.plane.base();
            keep_last_plane(&mut kept, base_stays, stays(Input::SketchOffset));
            &[]
        }
        _ => return kept,
    };
    kept.retain_mut(|edit| match edit {
        ModelingTransaction::SetExpression { input, .. } => {
            let placed = match *input {
                Input::Number(number) => numbers.contains(&number),
                input => input == Input::SketchOffset,
            };
            !(placed && stays(*input))
        }
        edit => {
            moved_body(edit).is_none_or(|moved| !moved.is_empty())
                && moved_image(edit).is_none_or(|moved| !moved.is_empty())
        }
    });
    kept
}

const fn sets_whole_place(edit: &ModelingTransaction) -> bool {
    matches!(
        edit,
        ModelingTransaction::Edit {
            change: ModelingChange::Move(MoveBodyChange::SetPlacement(_))
                | ModelingChange::ReferenceImage(ReferenceImageChange::SetPlacement { .. })
                | ModelingChange::Sketch(SketchChange::SetPlane(_)),
            ..
        }
    )
}

/// Keeps of the edits of the plane and of the offset of a sketch the last one each, and none
/// where `base_stays` or `offset_stays`.
fn keep_last_plane(
    edits: &mut Vec<ModelingTransaction>,
    mut base_stays: bool,
    mut offset_stays: bool,
) {
    edits.reverse();
    edits.retain(|edit| match edit {
        ModelingTransaction::Edit {
            change: ModelingChange::Sketch(SketchChange::SetBase(_)),
            ..
        } => !std::mem::replace(&mut base_stays, true),
        ModelingTransaction::Edit {
            change: ModelingChange::Sketch(SketchChange::SetOffset(_)),
            ..
        } => !std::mem::replace(&mut offset_stays, true),
        _ => true,
    });
    edits.reverse();
}

/// The numbers `edit` moves a body by, `None` for any other edit.
const fn moved_body(edit: &mut ModelingTransaction) -> Option<&mut MovedNumbers> {
    match edit {
        ModelingTransaction::Edit {
            change: ModelingChange::Move(MoveBodyChange::MoveNumbers(moved)),
            ..
        } => Some(moved),
        _ => None,
    }
}

/// The numbers `edit` moves an image by, `None` for any other edit.
const fn moved_image(edit: &mut ModelingTransaction) -> Option<&mut MovedImage> {
    match edit {
        ModelingTransaction::Edit {
            change: ModelingChange::ReferenceImage(ReferenceImageChange::MoveNumbers(moved)),
            ..
        } => Some(moved),
        _ => None,
    }
}

/// Whether the edits of `draft`, which showed `shown` before a rebase, leave its sketch where its
/// constraints don't solve.
fn left_unsolved(draft: &Draft, shown: &StepSnapshot) -> bool {
    matches!(&draft.origin, DraftOrigin::Edit { edits } if !edits.is_empty())
        && draft.item.snapshot() != *shown
        && draft
            .item
            .own_sketch()
            .is_some_and(|sketch| solve_typed(sketch).status != SolveStatus::Converged)
}

/// Puts `to` in place of parameter `from` in the draft's expressions, undo steps and edits.
pub fn replace_parameter(draft: &mut Draft, from: &str, to: &str) {
    let replace = |expressions: &mut Vec<(crate::number::Input, crate::expression::Expression)>| {
        for (_, expression) in expressions {
            expression.text = crate::expression::replace_name(&expression.text, from, to);
        }
    };
    let replace_in_edits = |edits: &mut Vec<ModelingTransaction>| {
        for edit in edits {
            if let ModelingTransaction::SetExpression {
                expression: Some(expression),
                ..
            } = edit
            {
                expression.text = crate::expression::replace_name(&expression.text, from, to);
            }
        }
    };
    replace(&mut draft.item.expressions);
    draft.item.settle_plain_expressions();
    if let DraftOrigin::Edit { edits } = &mut draft.origin {
        replace_in_edits(edits);
    }
    for checkpoint in draft.history.iter_mut().chain(&mut draft.redo) {
        replace(&mut checkpoint.snapshot.expressions);
        replace_in_edits(&mut checkpoint.edits);
    }
}

/// Puts `to` in place of the picked region `from` in the draft and its undo steps.
fn settle_region(
    draft: &mut Draft,
    from: &crate::profile::RegionRef,
    to: &crate::profile::RegionRef,
) {
    let checkpoints = draft.history.iter_mut().chain(&mut draft.redo);
    let operations = checkpoints.map(|checkpoint| &mut checkpoint.snapshot.operation);
    for operation in operations.chain([&mut draft.item.operation]) {
        if let Some(RegionSelection::Regions(regions)) = operation.regions_mut() {
            for region in regions.iter_mut().filter(|region| *region == from) {
                region.clone_from(to);
            }
        }
    }
}

/// The polygon dialog open over the draft's sketch.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PolygonDraft {
    pub id: Uuid,
    pub polygon: crate::operation::sketch_polygon::SketchPolygon,
    /// The polygon as the dialog opened with it.
    pub opened: crate::operation::sketch_polygon::SketchPolygon,
    /// Text typed into the Sides field.
    pub sides_text: Option<String>,
    /// Draft undo steps when the dialog opened, Cancel undoes back to it.
    pub history: usize,
    /// Draft undo steps before the dialog's newest preview step, `None` while the draft shows no preview.
    pub preview_from: Option<usize>,
}

/// The sketch pattern dialog open over the draft's sketch.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PatternDraft {
    pub id: Uuid,
    pub pattern: crate::operation::sketch_pattern::SketchPattern,
    /// The pattern as the dialog opened with it.
    pub opened: crate::operation::sketch_pattern::SketchPattern,
    /// The dialog edits a stored pattern, whose type stays since its copies derive from it.
    pub existing: bool,
    /// Each type's layout (mirror, linear, circular), kept while the type changes.
    pub layouts: [crate::operation::sketch_pattern::PatternKind; 3],
    /// Text typed into the number fields.
    pub texts: BTreeMap<crate::operation::sketch_pattern::PatternValue, String>,
    /// Draft undo steps when the dialog opened, Cancel undoes back to it.
    pub history: usize,
    /// Draft undo steps before the dialog's newest preview step, `None` while the draft shows no preview.
    pub preview_from: Option<usize>,
}

/// What the sketch fillet dialog makes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FilletDialog {
    pub shape: crate::operation::sketch_fillet::CornerShape,
    /// Corners by their corner point, in pick order.
    pub corners: Vec<Uuid>,
    pub values: crate::operation::sketch_fillet::FilletValues,
    /// The chamfer's first value goes onto each corner's other curve.
    pub flip: bool,
}

/// The sketch fillet or chamfer dialog open over the draft's sketch.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FilletDraft {
    pub id: Uuid,
    pub dialog: FilletDialog,
    /// The dialog as it opened.
    pub opened: FilletDialog,
    /// The dialog edits a stored fillet.
    pub existing: bool,
    /// Text typed into the number fields.
    pub texts: BTreeMap<crate::operation::sketch_fillet::FilletValue, String>,
    /// Draft undo steps when the dialog opened, Cancel undoes back to it.
    pub history: usize,
    /// Draft undo steps before the dialog's newest preview step, `None` while the draft shows no preview.
    pub preview_from: Option<usize>,
}

/// What the sketch move dialog does.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TransformDialog {
    /// Picked curves and points, in pick order, a polygon by its circle.
    pub picks: Vec<Uuid>,
    pub center: crate::operation::sketch_transform::TransformCenter,
    pub values: crate::operation::sketch_transform::TransformValues,
    /// Leaves the original and adds a copy at the new place.
    pub copy: bool,
}

/// The sketch move dialog open over the draft's sketch.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TransformDraft {
    /// What the ids of the geometry it adds come from.
    pub id: Uuid,
    pub dialog: TransformDialog,
    /// The dialog as it opened.
    pub opened: TransformDialog,
    /// Text typed into the number fields.
    pub texts: BTreeMap<crate::operation::sketch_transform::TransformValue, String>,
    /// Draft undo steps when the dialog opened, which its preview starts from and Cancel undoes back to.
    pub history: usize,
}

/// Per-session editing context, not persisted and not undo-tracked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionData {
    /// Sketch step currently being edited, `None` in model mode.
    pub active_sketch: Option<Uuid>,
    pub active_tool: SketchTool,
    /// Steps (sketches, datum planes, images) the user showed or hid in the 3D view, `true` when shown.
    pub step_visibility: BTreeMap<Uuid, bool>,
    /// Parts hidden in the 3D view and left out of picking.
    pub hidden_parts: BTreeSet<crate::body::PartId>,
    /// Rollback bar position of this session's design tree.
    pub rollback: Rollback,
    /// Steps removed from the design while rolled back, which stay rolled back when undo restores them.
    pub removed_rolled_back: BTreeSet<Uuid>,
    /// Step open in its dialog, `None` when no dialog is open.
    #[serde(default, with = "crate::saved_draft::option")]
    pub draft: Option<Draft>,
    /// Why the open draft may not show what was drafted, shown in its dialog.
    pub draft_notice: Option<String>,
    /// Whether a handle is being dragged, which leaves the slow body difference out of the draft's preview.
    pub handle_drag: bool,
    /// The sketch pattern dialog open over the draft's sketch, which ends with the draft.
    pub sketch_pattern: Option<PatternDraft>,
    /// The polygon dialog open over the draft's sketch, which ends with the draft.
    pub sketch_polygon: Option<PolygonDraft>,
    /// The sketch fillet dialog open over the draft's sketch, which ends with the draft.
    pub sketch_fillet: Option<FilletDraft>,
    /// The sketch move dialog open over the draft's sketch, which ends with the draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sketch_transform: Option<TransformDraft>,
}

impl SessionData {
    #[must_use]
    pub fn shown(&self) -> ShownSession<'_> {
        ShownSession {
            draft: self.draft.as_ref().map(Draft::shown),
            rollback: self.rollback,
            hidden_parts: &self.hidden_parts,
            handle_drag: self.handle_drag,
        }
    }

    /// The step as this session sees it: the draft version while drafting.
    #[must_use]
    pub fn step<'a>(&'a self, steps: &'a [Step], id: Uuid) -> Option<&'a Step> {
        self.draft
            .as_ref()
            .map(|d| &d.item)
            .filter(|s| s.id == id)
            .or_else(|| steps.iter().find(|s| s.id == id))
    }

    /// How many of `steps` the rollback bar leaves built.
    pub(crate) fn built_count(&self, steps: &[Step]) -> usize {
        match self.rollback {
            Rollback::End => steps.len(),
            Rollback::Start => 0,
            Rollback::After(id) => steps
                .iter()
                .position(|s| s.id == id)
                .map_or(steps.len(), |i| i + 1),
        }
    }

    /// Whether the step's eye is closed: as the user chose, else when a
    /// built step builds from the sketch.
    #[must_use]
    pub fn step_hidden(&self, steps: &[Step], id: Uuid) -> bool {
        self.step_visibility.get(&id).map_or_else(
            || consumed(&steps[..self.built_count(steps)], id),
            |shown| !shown,
        )
    }

    /// The steps of `steps` the 3D view hides: closed eyes, except the
    /// sketches the open draft builds from.
    #[must_use]
    pub fn hidden_steps(&self, steps: &[Step]) -> BTreeSet<Uuid> {
        let drafted = self
            .draft
            .as_ref()
            .map_or_default(|d| d.item.operation.consumed_sketches());
        steps
            .iter()
            .map(|s| s.id)
            .filter(|id| !drafted.contains(id) && self.step_hidden(steps, *id))
            .collect()
    }

    /// The change that closes the step's eye, or opens it for `!hide`.
    #[must_use]
    pub fn set_step_hidden(&self, steps: &[Step], id: Uuid, hide: bool) -> SessionChange {
        let default = consumed(&steps[..self.built_count(steps)], id);
        SessionChange::SetStepVisibility(id, (hide != default).then_some(!hide))
    }

    /// The bar and removed rolled-back steps that keep the steps rolled back in `before` rolled back in `after`.
    #[must_use]
    pub fn carried_over(&self, before: &[Step], after: &[Step]) -> (Rollback, BTreeSet<Uuid>) {
        let cursor = self.built_count(before);
        let mut rolled_back: BTreeSet<Uuid> = before[cursor..].iter().map(|s| s.id).collect();
        rolled_back.extend(&self.removed_rolled_back);
        let built = after
            .iter()
            .take_while(|s| !rolled_back.contains(&s.id))
            .count();
        let rollback = if built == after.len() {
            Rollback::End
        } else if built == 0 {
            Rollback::Start
        } else {
            Rollback::After(after[built - 1].id)
        };
        rolled_back.retain(|id| !after.iter().any(|s| s.id == *id));
        (rollback, rolled_back)
    }
}

/// Whether a step of `built` builds from the sketch.
fn consumed(built: &[Step], sketch: Uuid) -> bool {
    built
        .iter()
        .any(|s| !s.suppressed && s.operation.consumed_sketches().contains(&sketch))
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SessionChange {
    EnterSketch(Uuid),
    LeaveSketch,
    SetTool(SketchTool),
    /// Shows (`Some(true)`) or hides a step in the 3D view, `None` follows the default.
    SetStepVisibility(Uuid, Option<bool>),
    TogglePartVisibility(crate::body::PartId),
    SetRollback(Rollback),
    SetRemovedRolledBack(BTreeSet<Uuid>),
    OpenDraft(#[serde(with = "crate::saved_draft")] Draft),
    EditDraft(ModelingTransaction),
    /// Starts an undoable edit batch: the following edits undo together.
    CheckpointDraft,
    /// Reverts the draft to its newest checkpoint.
    UndoDraft,
    /// Reapplies the newest undone batch.
    RedoDraft,
    /// Reverts the draft to its state after this many undo steps, leaving nothing to redo.
    RevertDraft(usize),
    RenameDraft(String),
    /// Puts `to` in place of parameter `from` in the draft's expressions, undo steps and edits.
    ReplaceParameter {
        from: String,
        to: String,
    },
    /// Puts `to` in place of the picked region `from` in the draft and its undo steps.
    SettleRegion {
        from: crate::profile::RegionRef,
        to: crate::profile::RegionRef,
    },
    SetDraftPreview(bool),
    SetHandleDrag(bool),
    /// Shows a notice in the open draft's dialog until the draft closes, `None` removes it.
    NoteDraft(Option<String>),
    /// Opens, changes or closes (`None`) the sketch pattern dialog of the open draft.
    SetSketchPattern(Option<PatternDraft>),
    SetSketchPolygon(Option<PolygonDraft>),
    /// Opens, changes or closes (`None`) the sketch fillet dialog of the open draft.
    SetSketchFillet(Option<FilletDraft>),
    /// Opens, changes or closes (`None`) the sketch move dialog of the open draft.
    SetSketchTransform(Option<TransformDraft>),
    CloseDraft,
}

impl DataSection for SessionData {
    type Args = SessionChange;

    fn apply(&mut self, args: Self::Args) {
        match args {
            SessionChange::EnterSketch(id) => self.active_sketch = Some(id),
            SessionChange::LeaveSketch => {
                self.active_sketch = None;
                self.active_tool = SketchTool::Select;
            }
            SessionChange::SetTool(tool) => self.active_tool = tool,
            SessionChange::SetStepVisibility(id, choice) => match choice {
                Some(shown) => {
                    self.step_visibility.insert(id, shown);
                }
                None => {
                    self.step_visibility.remove(&id);
                }
            },
            SessionChange::TogglePartVisibility(id) => {
                if !self.hidden_parts.remove(&id) {
                    self.hidden_parts.insert(id);
                }
            }
            SessionChange::SetRollback(rollback) => self.rollback = rollback,
            SessionChange::SetRemovedRolledBack(ids) => self.removed_rolled_back = ids,
            SessionChange::OpenDraft(draft) => {
                self.draft = Some(draft);
                self.draft_notice = None;
                self.sketch_pattern = None;
                self.sketch_polygon = None;
                self.sketch_fillet = None;
                self.sketch_transform = None;
            }
            SessionChange::EditDraft(edit) => {
                if let Some(draft) = &mut self.draft {
                    draft.edit(edit);
                }
            }
            SessionChange::CheckpointDraft => {
                if let Some(draft) = &mut self.draft {
                    draft.checkpoint();
                }
            }
            SessionChange::UndoDraft => {
                if let Some(draft) = &mut self.draft {
                    draft.undo();
                }
            }
            SessionChange::RedoDraft => {
                if let Some(draft) = &mut self.draft {
                    draft.redo();
                }
            }
            SessionChange::RevertDraft(steps) => {
                if let Some(draft) = &mut self.draft {
                    draft.revert(steps);
                }
            }
            SessionChange::RenameDraft(name) => {
                if let Some(draft) = &mut self.draft {
                    draft.item.name = name;
                }
            }
            SessionChange::ReplaceParameter { from, to } => {
                if let Some(draft) = &mut self.draft {
                    replace_parameter(draft, &from, &to);
                }
            }
            SessionChange::SettleRegion { from, to } => {
                if let Some(draft) = &mut self.draft {
                    settle_region(draft, &from, &to);
                }
            }
            SessionChange::SetDraftPreview(preview) => {
                if let Some(draft) = &mut self.draft {
                    draft.preview = preview;
                }
            }
            SessionChange::SetHandleDrag(dragging) => self.handle_drag = dragging,
            SessionChange::NoteDraft(notice) => self.draft_notice = notice,
            SessionChange::SetSketchPattern(pattern) => self.sketch_pattern = pattern,
            SessionChange::SetSketchPolygon(polygon) => self.sketch_polygon = polygon,
            SessionChange::SetSketchFillet(fillet) => self.sketch_fillet = fillet,
            SessionChange::SetSketchTransform(transform) => self.sketch_transform = transform,
            SessionChange::CloseDraft => {
                self.draft = None;
                self.draft_notice = None;
                self.sketch_pattern = None;
                self.sketch_polygon = None;
                self.sketch_fillet = None;
                self.sketch_transform = None;
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            SessionChange::EnterSketch(_) => "Enter sketch",
            SessionChange::LeaveSketch => "Leave sketch",
            SessionChange::SetTool(_) => "Set tool",
            SessionChange::SetStepVisibility(..) => "Set step visibility",
            SessionChange::TogglePartVisibility(_) => "Toggle part visibility",
            SessionChange::SetRollback(_) => "Move rollback bar",
            SessionChange::SetRemovedRolledBack(_) => "Remember removed rolled-back steps",
            SessionChange::OpenDraft(_) => "Open step dialog",
            SessionChange::EditDraft(_) => "Edit step dialog",
            SessionChange::CheckpointDraft => "Checkpoint step dialog",
            SessionChange::UndoDraft => "Undo in step dialog",
            SessionChange::RedoDraft => "Redo in step dialog",
            SessionChange::RevertDraft(_) => "Revert step dialog",
            SessionChange::RenameDraft(_) => "Rename step dialog",
            SessionChange::ReplaceParameter { .. } => "Rename parameter in step dialog",
            SessionChange::SettleRegion { .. } => "Settle region in step dialog",
            SessionChange::SetDraftPreview(_) => "Toggle step preview",
            SessionChange::SetHandleDrag(_) => "Drag handle",
            SessionChange::NoteDraft(_) => "Note in step dialog",
            SessionChange::SetSketchPattern(_) => "Change sketch pattern dialog",
            SessionChange::SetSketchPolygon(_) => "Change polygon dialog",
            SessionChange::SetSketchFillet(_) => "Change sketch fillet dialog",
            SessionChange::SetSketchTransform(_) => "Change sketch move dialog",
            SessionChange::CloseDraft => "Close step dialog",
        }
        .into()
    }
}

use crate::expression::{Expression, Parameter};
use crate::fields::stored;
use crate::number::{Input, Number};
use crate::operation::extrude::RegionSelection;
use crate::operation::move_body::MoveBodyChange;
use crate::operation::reference_image::{MovedImage, ReferenceImageChange};
use crate::operation::sketch::SketchChange;
use crate::operation::sketch_solve::{solve_typed, typed_moves};
use crate::operation::{ModelingChange, ModelingOperation};
use crate::parameters::Parameters;
use crate::persistent_data::{Create, ModelingTransaction, Rename, Step};
use crate::placement::{differs, MovedNumbers};
use crate::topo::name::TopoRef;
use module::draft::Drafted;
use module::DataSection;
use serde::{Deserialize, Serialize};
use sketch_solver::SolveStatus;
use std::borrow::Cow;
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
    /// An ellipse from its center, the end of an axis and how wide it is.
    Ellipse,
    /// A part of an ellipse, which takes its start and end after the ellipse.
    EllipticalArc,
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
    /// Letters on a line starting at the click.
    Text,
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
        if let ModelingTransaction::Rename(rename) = edit {
            if rename.id == self.id {
                self.name.clone_from(&rename.new_name);
            }
        } else if edit.step_id() == Some(self.id) {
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

    fn rebase(snapshot: &mut StepSnapshot, replayed: Self) {
        snapshot.name = replayed.name;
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

/// The step of an open dialog as the part last held it, to add it again once it was deleted.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DeletedStep {
    pub step: Step,
    /// The steps of the part then, in order, `step` among them.
    order: Vec<Uuid>,
    /// The step it goes before on accept, `None` appends it.
    before: Option<Uuid>,
}

impl DeletedStep {
    /// The step `id` as `steps` hold it now.
    #[must_use]
    pub fn of(steps: &[Step], id: Uuid) -> Option<Self> {
        let step = steps.iter().find(|s| s.id == id)?.clone();
        Some(Self {
            step,
            order: steps.iter().map(|s| s.id).collect(),
            before: None,
        })
    }

    /// Places the step into `steps`, which no longer hold it: before the next step of those
    /// that followed it, at the end when none is left, and in any case after the nearest step
    /// left of those before it.
    #[must_use]
    pub fn placed(mut self, steps: &[Step]) -> Self {
        let position = |id: &Uuid| steps.iter().position(|s| s.id == *id);
        let mut sides = self.order.split(|id| *id == self.step.id);
        let after = sides
            .next()
            .and_then(|ids| ids.iter().rev().find_map(position));
        let next = sides
            .next()
            .and_then(|ids| ids.iter().find_map(position))
            .unwrap_or(steps.len());
        let at = after.map_or(next, |after| next.max(after + 1));
        self.before = steps.get(at).map(|s| s.id);
        self
    }

    /// Puts `to` in place of parameter `from` in the step's expressions.
    pub fn replace_parameter(&mut self, from: &str, to: &str) {
        replace_in_step(&mut self.step, from, to);
    }

    /// The transactions that add the step as it was and then make `edits` to it, so they still
    /// change the step where its deletion was undone and the `Create` is ignored.
    fn accept(&self, edits: &[ModelingTransaction]) -> Vec<ModelingTransaction> {
        let mut transactions = create(&self.step, self.before);
        transactions.extend_from_slice(edits);
        transactions
    }
}

/// The transactions that add `step` before `before`, or at the end.
pub(crate) fn create(step: &Step, before: Option<Uuid>) -> Vec<ModelingTransaction> {
    let suppress = step.suppressed.then_some(ModelingTransaction::Suppress {
        step_id: step.id,
        suppressed: true,
    });
    let expressions =
        step.expressions
            .iter()
            .map(|(input, expression)| ModelingTransaction::SetExpression {
                step_id: step.id,
                input: *input,
                expression: Some(expression.clone()),
                settled: None,
            });
    let marks = (!step.piece_marks.is_empty()).then(|| ModelingTransaction::MarkPieces {
        step_id: step.id,
        marks: step.piece_marks.clone(),
    });
    std::iter::once(ModelingTransaction::Create(Create {
        id: step.id,
        before,
        name: step.name.clone(),
        operation: step.operation.clone(),
        part_number: step.part_number,
        joins_touching: step.joins_touching,
        folder: None,
    }))
    .chain(suppress)
    .chain(expressions)
    .chain(marks)
    .collect()
}

/// Whether `edits` give the step a name.
fn rename(edits: &[ModelingTransaction]) -> bool {
    edits
        .iter()
        .any(|edit| matches!(edit, ModelingTransaction::Rename(_)))
}

/// What a step draft does beyond every draft.
pub trait StepDraft: Sized {
    /// Whether the dialog of an edited step changed its name.
    #[must_use]
    fn renamed(&self) -> bool;

    #[must_use]
    fn shown(&self) -> ShownDraft<'_>;

    /// Puts the draft into `steps`: inserted when new, replacing its step when edited.
    fn splice_into(&self, steps: &mut Vec<Step>);

    /// The draft's step and the steps after it once it goes into `steps`, which none of its inputs can name.
    #[must_use]
    fn steps_from(&self, steps: &[Step]) -> BTreeSet<Uuid>;

    /// The edge references of the steps after this fillet or chamfer once it goes into `steps`,
    /// suppressed ones too, that name an edge it picks.
    #[must_use]
    fn later_picks(&self, steps: Vec<Step>) -> Vec<TopoRef>;

    /// Whether a step before the draft in `steps` puts material into the own
    /// body, leaving suppressed steps out for a new step.
    #[must_use]
    fn body_before(&self, steps: &[Step]) -> bool;

    /// The persistent and session changes that accept this draft as one batch, `deleted` being
    /// the step it edits where that is no longer `committed`.
    #[must_use]
    fn accept(
        &self,
        committed: Option<&Step>,
        deleted: Option<&DeletedStep>,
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
    fn renamed(&self) -> bool {
        matches!(&self.origin, DraftOrigin::Edit { edits } if rename(edits))
    }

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

    fn later_picks(&self, mut steps: Vec<Step>) -> Vec<TopoRef> {
        self.splice_into(&mut steps);
        crate::dependencies::later_picks(&steps)
            .remove(&self.item.id)
            .unwrap_or_default()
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
        deleted: Option<&DeletedStep>,
        rollback: Rollback,
    ) -> (Vec<ModelingTransaction>, Vec<SessionChange>) {
        let mut session = vec![];
        let transactions = match &self.origin {
            DraftOrigin::New(before) => {
                // A step created in a rolled-back tree keeps the bar right after it.
                if rollback != Rollback::End {
                    session.push(SessionChange::SetRollback(Rollback::After(self.item.id)));
                }
                create(&self.item, *before)
            }
            DraftOrigin::Edit { edits } => {
                let changes = |step: &Step| {
                    let unchanged = step.operation == self.item.operation
                        && step.expressions == self.item.expressions
                        && step.piece_marks == self.item.piece_marks
                        && (step.name == self.item.name || !self.renamed());
                    if unchanged {
                        vec![]
                    } else {
                        without_moves_back(edits, step, &self.item)
                    }
                };
                match (committed, deleted) {
                    (Some(step), _) => changes(step),
                    (None, Some(deleted)) => deleted.accept(&changes(&deleted.step)),
                    (None, None) => vec![],
                }
            }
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

/// Puts `to` in place of parameter `from` in the expressions of `step`.
fn replace_in_step(step: &mut Step, from: &str, to: &str) {
    for (_, expression) in &mut step.expressions {
        expression.text = crate::expression::replace_name(&expression.text, from, to);
    }
    step.settle_plain_expressions();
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
    replace_in_step(&mut draft.item, from, to);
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

/// The text dialog open over the draft's sketch.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextDraft {
    pub id: Uuid,
    pub text: crate::operation::sketch_text::SketchText,
    /// The text as the dialog opened with it.
    pub opened: crate::operation::sketch_text::SketchText,
    /// What the click that placed the text drew, empty for a text the sketch had.
    pub placed: Vec<crate::operation::sketch::SketchChange>,
    /// Text typed into the Height field.
    pub height_text: Option<String>,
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

/// The own parameters of a part and those of the assembly around it.
pub type ReadParameters = (Parameters, Vec<Parameter>);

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

/// Updates typed formulas that the open sketch dialog holds separately from the step.
pub fn replace_in_sketch_dialogs(
    pattern: Option<&mut PatternDraft>,
    fillet: Option<&mut FilletDraft>,
    transform: Option<&mut TransformDraft>,
    from: &str,
    to: &str,
) {
    let pattern = pattern.into_iter().flat_map(|edit| edit.texts.values_mut());
    let fillet = fillet.into_iter().flat_map(|edit| edit.texts.values_mut());
    let transform = transform
        .into_iter()
        .flat_map(|edit| edit.texts.values_mut());
    for text in pattern.chain(fillet).chain(transform) {
        *text = crate::expression::replace_name(text, from, to);
    }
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
    /// The step the open draft edits, once it was deleted under the dialog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_deleted: Option<DeletedStep>,
    /// The parameters the open draft read when its tab went to the background or closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_parameters: Option<ReadParameters>,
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
    /// The text dialog open over the draft's sketch, which ends with the draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sketch_text: Option<TextDraft>,
}

impl SessionData {
    #[must_use]
    pub fn shown(&self) -> ShownSession<'_> {
        ShownSession {
            draft: self.draft.as_ref().map(|draft| ShownDraft {
                splice: self.splice_of(draft),
                ..draft.shown()
            }),
            rollback: self.rollback,
            hidden_parts: &self.hidden_parts,
            handle_drag: self.handle_drag,
        }
    }

    /// Steps on the timeline, borrowed until a draft needs to be put in place.
    #[must_use]
    pub fn timeline_steps<'a>(&self, steps: &'a [Step]) -> Cow<'a, [Step]> {
        let mut shown = Cow::Borrowed(steps);
        if let Some(draft) = self.shown().draft {
            draft.splice_into(shown.to_mut());
        }
        shown
    }

    /// Where the open draft's step goes: in place of its own, or back where that was once deleted.
    fn splice_of(&self, draft: &Draft) -> Splice {
        match (draft.shown().splice, &self.draft_deleted) {
            (Splice::Replace, Some(deleted)) => Splice::Insert {
                before: deleted.before,
            },
            (splice, _) => splice,
        }
    }

    /// Puts `to` in place of parameter `from` in the open draft and its deleted step.
    fn replace_parameter(&mut self, from: &str, to: &str) {
        if let Some(draft) = &mut self.draft {
            replace_parameter(draft, from, to);
        }
        replace_in_sketch_dialogs(
            self.sketch_pattern.as_mut(),
            self.sketch_fillet.as_mut(),
            self.sketch_transform.as_mut(),
            from,
            to,
        );
        if let Some(text) = self
            .sketch_text
            .as_mut()
            .and_then(|edit| edit.height_text.as_mut())
        {
            *text = crate::expression::replace_name(text, from, to);
        }
        if let Some(deleted) = &mut self.draft_deleted {
            deleted.replace_parameter(from, to);
        }
    }

    /// The open draft with its step deleted under the dialog as a new one, where it was.
    #[must_use]
    pub fn placed_draft(&self) -> Option<Draft> {
        let mut draft = self.draft.clone()?;
        if let Splice::Insert { before } = self.splice_of(&draft) {
            draft.origin = DraftOrigin::New(before);
        }
        Some(draft)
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

    /// The step of `steps` a new step goes before, so it lands at the rollback bar.
    #[must_use]
    pub fn new_step_position(&self, steps: &[Step]) -> Option<Uuid> {
        steps.get(self.built_count(steps)).map(|step| step.id)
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

    /// The steps with closed eyes in Design, including temporary draft inputs.
    #[must_use]
    pub fn closed_eyes(&self, steps: &[Step]) -> BTreeSet<Uuid> {
        let consumed: BTreeSet<_> = steps[..self.built_count(steps)]
            .iter()
            .filter(|step| !step.suppressed)
            .flat_map(|step| step.operation.consumed_sketches())
            .collect();
        steps
            .iter()
            .map(|step| step.id)
            .filter(|id| {
                self.step_visibility
                    .get(id)
                    .map_or_else(|| consumed.contains(id), |shown| !shown)
            })
            .collect()
    }

    /// The steps of `steps` the 3D view hides: closed eyes, except the
    /// sketches the open draft builds from.
    #[must_use]
    pub fn hidden_steps(&self, steps: &[Step]) -> BTreeSet<Uuid> {
        let mut hidden = self.closed_eyes(steps);
        if let Some(draft) = &self.draft {
            for id in draft.item.operation.consumed_sketches() {
                hidden.remove(&id);
            }
        }
        hidden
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
    /// Gives the draft and its undo steps the name its step got outside the dialog, where the
    /// dialog gave none.
    TakeName(String),
    /// The step the open draft edits once it was deleted, `None` when it is back.
    SetDraftDeleted(Option<DeletedStep>),
    /// The parameters the open draft read when its tab went to the background or closed.
    SetDraftParameters(ReadParameters),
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
    SetSketchText(Option<TextDraft>),
    CloseDraft,
}

impl SessionData {
    fn close_draft(&mut self) {
        self.draft = None;
        self.draft_notice = None;
        self.draft_deleted = None;
        self.draft_parameters = None;
        self.sketch_pattern = None;
        self.sketch_polygon = None;
        self.sketch_fillet = None;
        self.sketch_transform = None;
        self.sketch_text = None;
    }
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
                self.close_draft();
                self.draft = Some(draft);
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
                    draft.edit(ModelingTransaction::Rename(Rename {
                        id: draft.item.id,
                        new_name: name,
                    }));
                }
            }
            SessionChange::TakeName(name) => {
                if let Some(draft) = &mut self.draft {
                    if !draft.renamed() {
                        draft.item.name.clone_from(&name);
                    }
                    for checkpoint in draft.history.iter_mut().chain(&mut draft.redo) {
                        if !rename(&checkpoint.edits) {
                            checkpoint.snapshot.name.clone_from(&name);
                        }
                    }
                }
            }
            SessionChange::SetDraftDeleted(deleted) => self.draft_deleted = deleted,
            SessionChange::SetDraftParameters(read) => self.draft_parameters = Some(read),
            SessionChange::ReplaceParameter { from, to } => self.replace_parameter(&from, &to),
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
            SessionChange::SetSketchText(text) => self.sketch_text = text,
            SessionChange::CloseDraft => self.close_draft(),
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        // No history lists the changes of a session, so nobody reads these.
        texts::untranslated(match args {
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
            SessionChange::TakeName(_) => "Take the step's name",
            SessionChange::SetDraftDeleted(_) => "Note the deleted step",
            SessionChange::SetDraftParameters(_) => "Note the parameters of the step dialog",
            SessionChange::ReplaceParameter { .. } => "Rename parameter in step dialog",
            SessionChange::SettleRegion { .. } => "Settle region in step dialog",
            SessionChange::SetDraftPreview(_) => "Toggle step preview",
            SessionChange::SetHandleDrag(_) => "Drag handle",
            SessionChange::NoteDraft(_) => "Note in step dialog",
            SessionChange::SetSketchPattern(_) => "Change sketch pattern dialog",
            SessionChange::SetSketchPolygon(_) => "Change polygon dialog",
            SessionChange::SetSketchFillet(_) => "Change sketch fillet dialog",
            SessionChange::SetSketchTransform(_) => "Change sketch move dialog",
            SessionChange::SetSketchText(_) => "Change text dialog",
            SessionChange::CloseDraft => "Close step dialog",
        })
        .into()
    }
}

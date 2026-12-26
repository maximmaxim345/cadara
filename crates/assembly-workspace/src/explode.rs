//! Exploded views: the Explode dialog with its arrows and part picks, the Exploded views panel
//! with its eyes, and putting the assembly together again for the tools that place parts.
//!
//! An exploded view only changes where parts show. What a tool stores reads
//! `BuiltAssembly::placement`, never the place of an occurrence (`docs/specs/assembly.md`).

use crate::boundary::{DraftMessage, Message, RowMessage};
use crate::dialogs::{axis_color, Batch, Number, UNITS};
use crate::panels::RowTarget;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use assembly_module::assembly::AssemblyTransaction;
use assembly_module::build::BuiltAssembly;
use assembly_module::explosion::{
    Along, ExplodeStep, Exploded, Explosion, ExplosionChange, Extent, StepProblem,
};
use assembly_module::session::{DraftItem, SessionChange};
use assembly_module::tool::explode::{new_step, parallel, part_direction, StepArrow, StepMove, UP};
use assembly_module::tool::{ItemTool, Writes};
use modeling_module::number::Unit;
use modeling_module::occurrence::Occurrence;
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::persistent_data::BuiltModel;
use modeling_workspace::viewport::axis_pick::AxisCandidate;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::state::{part_reference, ModelingViewportState, PickMode};
use modeling_workspace::viewport::value_handle::{
    HandleShape, HandleTarget, ValueDragged, ValueHandle,
};
use nalgebra::Vector3;
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;
use workspace::Read;

/// The tallest the dialog's step list grows before it scrolls.
const STEPS_HEIGHT: f32 = 150.0;
/// The axes of the assembly, X, Y and Z.
const AXES: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// An action of the open Explode dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplodeMessage {
    /// Opens a step, the view showing the steps up to it.
    Open(Uuid),
    /// Starts a step with nothing picked behind the others.
    NextStep,
    Move(Uuid, StepMove),
    Delete(Uuid),
    /// Takes every part out of the open step.
    ClearParts,
    /// Lets clicks in the view give the direction, or stops that.
    PickAlong,
    /// Along an axis of the assembly.
    Axis(usize),
    Flip,
    /// Moves the parts of the open step by one, two, three times its distance, or all by one.
    Evenly(bool),
    /// Fills an empty dialog with a guess at how the assembly comes apart.
    Suggest,
    /// Shows or leaves out the lines of the way each part took.
    Trails(bool),
}

/// What the Explode dialog keeps beside its draft.
#[derive(Debug, Default)]
pub struct ExplodeDialog {
    /// Clicks in the view give the open step its direction.
    pub(crate) along_picks: bool,
    /// The user gave the open step its direction, so its first part brings none.
    chosen: bool,
    pull: Option<Pull>,
    /// The parts the view was last told to show as picked, to tell a click from them.
    shown_parts: Vec<Uuid>,
    /// What the view showed apart when the dialog opened, which Cancel shows again.
    pub(crate) before: Option<Exploded>,
    /// What the view shows of the open step.
    pub(crate) step: Option<StepView>,
}

/// What the view shows of the open step, found again once the step or the built parts change.
#[derive(Debug)]
pub struct StepView {
    built: Arc<BuiltAssembly>,
    explosion: Explosion,
    open: Uuid,
    /// The parts of the step the assembly places.
    parts: Vec<Uuid>,
    arrows: Vec<StepArrow>,
    /// The step runs along the joint of the part its direction follows.
    along_joint: bool,
    /// The corners of the boxes around its parts where the view shows them.
    pub(crate) corners: Vec<glam::Vec3>,
}

impl StepView {
    /// The open step of `tool` in `built`.
    fn new(tool: &ItemTool<'_>, built: &Arc<BuiltAssembly>) -> Option<Self> {
        let (explosion, open) = (tool.explosion()?, tool.open_step()?);
        let moved: Vec<_> = built
            .model
            .occurrences
            .iter()
            .filter(|o| open.instances.contains(&o.id))
            .collect();
        let way_out = |part| tool.way_out(built, part);
        let places = built.places();
        let along_joint = open
            .along
            .of
            .and_then(way_out)
            .and_then(|way| way.direction(&places))
            .zip(open.along.direction(&places))
            .is_some_and(|(way, direction)| parallel(&way, &direction));
        Some(Self {
            built: Arc::clone(built),
            explosion: explosion.clone(),
            open: open.id,
            parts: moved.iter().map(|o| o.id).collect(),
            arrows: tool.arrows(built),
            along_joint,
            corners: moved
                .into_iter()
                .filter(|o| o.shown)
                .flat_map(|o| crate::joints::box_corners(o, BuiltModel::enclosing_box))
                .collect(),
        })
    }

    /// Whether this is still the open step of `tool` in `built`.
    fn is_of(&self, tool: &ItemTool<'_>, built: &Arc<BuiltAssembly>) -> bool {
        Arc::ptr_eq(&self.built, built)
            && tool.open_step().is_some_and(|open| open.id == self.open)
            && tool.explosion() == Some(&self.explosion)
    }
}

/// The steps from before an arrow was pulled, which Esc brings back, and the one that was open.
#[derive(Debug)]
struct Pull {
    steps: Vec<ExplodeStep>,
    open: Uuid,
}

/// The step that moves a pulled part along an arrow of the view.
fn handle(arrow: &StepArrow) -> ValueHandle {
    #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
    let vec3 = |v: Vector3<f64>| glam::DVec3::new(v.x, v.y, v.z).as_vec3();
    ValueHandle {
        target: HandleTarget::Explode(arrow.line),
        number: modeling_module::number::Number::Distance,
        value: arrow.value,
        shape: HandleShape::Arrow {
            zero: vec3(arrow.zero.coords),
            direction: vec3(arrow.direction),
        },
    }
}

/// `value` in millimeters as the dialog and its step list show it.
fn millimeters(value: f64) -> String {
    let text = workspace_kit::ui::numbers::value_text(UNITS, Unit::Millimeter, value);
    format!("{text} {}", UNITS.suffix(Unit::Millimeter))
}

/// The axis of the assembly `along` runs along, `None` for one that follows a part.
fn assembly_axis(along: &Along) -> Option<usize> {
    along.of.is_none().then_some(())?;
    AXES.iter()
        .position(|axis| parallel(&Vector3::from(along.direction), &Vector3::from(*axis)))
}

/// The axis of the assembly a click on an origin axis picks.
const fn world_axis(axis: WorldAxis) -> [f64; 3] {
    AXES[match axis {
        WorldAxis::X => 0,
        WorldAxis::Y => 1,
        WorldAxis::Z => 2,
    }]
}

impl AssemblyWorkspace {
    /// The exploded view of the open Explode dialog.
    pub(crate) fn draft_explosion<'v>(cx: &ViewCx<'v>) -> Option<&'v Explosion> {
        Self::draft(cx)?.draft.item.explosion()
    }

    /// The exploded view `id` names, as its open dialog has it, else as stored.
    fn explosion<'v>(cx: &ViewCx<'v>, id: Uuid) -> Option<&'v Explosion> {
        Self::draft_explosion(cx)
            .filter(|e| e.id == id)
            .or_else(|| Self::assembly(cx).explosion(id))
    }

    /// The exploded view the parts show apart in.
    pub(crate) fn shown_explosion<'v>(cx: &ViewCx<'v>) -> Option<&'v Explosion> {
        Self::explosion(cx, Self::session(cx).exploded?.explosion)
    }

    /// Whether the assembly places a part `id`, one that fails to build included.
    fn places_part(cx: &ViewCx<'_>, built: &BuiltAssembly, id: Uuid) -> bool {
        Self::assembly(cx).instance(id).is_some()
            || built.model.occurrences.iter().any(|o| o.id == id)
    }

    /// Why `step` moves nothing.
    fn step_problem(&self, cx: &ViewCx<'_>, step: &ExplodeStep) -> Option<StepProblem> {
        let built = self.built(cx)?;
        step.problem(|id| Self::places_part(cx, &built, id))
    }

    /// How many parts the assembly places.
    pub(crate) fn placed_parts(&self, cx: &ViewCx<'_>) -> usize {
        self.built(cx).map_or_else(
            || Self::assembly(cx).instances().len(),
            |built| built.model.occurrences.len(),
        )
    }

    /// Opens the Explode dialog on the exploded view `id`, or on a new one moving the selected parts.
    pub(crate) fn open_explode(&mut self, cx: &mut Cx<'_>, id: Option<Uuid>) {
        let read = cx.read();
        if Self::draft(&read).is_some() {
            return;
        }
        let explosion = if let Some(id) = id {
            Self::assembly(&read).explosion(id).cloned()
        } else if self.placed_parts(&read) < 2 {
            None
        } else {
            let mut parts = cx
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .map_or_default(|s| s.view.selected_parts.clone());
            if parts.is_empty() {
                parts.extend(Self::selected_instance(&read));
            }
            Some(Self::tool(&read).new_explosion(&parts, self.built(&read).as_deref()))
        };
        let Some(explosion) = explosion else {
            return;
        };
        let before = Self::session(&read).exploded;
        let shown = with_all_steps(&explosion);
        self.picker = None;
        self.close_analysis(&read);
        self.open_draft(cx, DraftItem::Explosion(explosion), id.is_none(), false);
        self.explode.before = before;
        Self::commit_session(cx, SessionChange::Explode(Some(shown)));
    }

    /// Before Accept: drops the steps that move nothing, and what the view then shows.
    pub(crate) fn finish_explosion(&mut self, cx: &mut Cx<'_>) -> Option<SessionChange> {
        let read = cx.read();
        let explosion = Self::draft_explosion(&read)?.id;
        let edits = Self::tool(&read).without_empty_steps();
        self.history_fit = self
            .built(&read)
            .map(|built| built.places().into_iter().collect());
        self.edit_draft(cx, None, edits);
        self.slides.forget(explosion);
        Some(SessionChange::Explode(Some(self.slides.shown(explosion))))
    }

    /// What Cancel of the Explode dialog shows again, `None` in another dialog.
    pub(crate) fn before_explosion(&self, cx: &ViewCx<'_>) -> Option<SessionChange> {
        Self::draft_explosion(cx)?;
        let before = self
            .explode
            .before
            .filter(|e| Self::assembly(cx).explosion(e.explosion).is_some());
        Some(SessionChange::Explode(before))
    }

    /// Ends the part and direction picks of the Explode dialog and takes its arrows out of the view.
    pub(crate) fn close_explode_state(&mut self, cx: &ViewCx<'_>) {
        self.explode = ExplodeDialog::default();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let picks = s.inbox.pick_mode == PickMode::Parts
                    || (s.inbox.pick_mode == PickMode::Axis && s.inbox.axis_on_parts);
                if picks {
                    s.inbox.pick_mode = PickMode::Normal;
                    s.view.selected_parts.clear();
                }
                s.inbox.axis_on_parts = false;
                s.inbox.arrows.clear();
            });
    }

    /// Opens the step `id` of the dialog.
    fn open_step(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        self.numbers.clear();
        self.typed_number = None;
        self.offset_box = None;
        self.batch.end();
        self.explode.along_picks = false;
        self.explode.chosen = false;
        let writes = Self::tool(&cx.read()).show_step(id);
        Self::commit_writes(cx, writes);
    }

    pub(crate) fn update_explode(&mut self, cx: &mut Cx<'_>, message: ExplodeMessage) {
        self.menu = None;
        if Self::draft_explosion(&cx.read()).is_none() {
            return;
        }
        match message {
            ExplodeMessage::Open(id) => self.open_step(cx, id),
            ExplodeMessage::NextStep => {
                if Self::next_step_blocker(&cx.read()).is_some() {
                    return;
                }
                let step = new_step(BTreeSet::new(), UP);
                let id = step.id;
                let edits = Self::tool(&cx.read()).add_step(step);
                self.edit_draft(cx, None, edits);
                self.open_step(cx, id);
            }
            ExplodeMessage::Move(id, to) => {
                let edits = Self::tool(&cx.read()).move_step(id, to);
                self.edit_draft(cx, None, edits);
            }
            ExplodeMessage::Delete(id) => {
                let edits = Self::tool(&cx.read()).delete_step(id);
                self.edit_draft(cx, None, edits);
                if let Some(open) = Self::tool(&cx.read()).open_step().map(|step| step.id) {
                    self.open_step(cx, open);
                }
            }
            ExplodeMessage::ClearParts => self.edit_step(cx, |step| step.instances.clear()),
            ExplodeMessage::PickAlong => self.explode.along_picks = !self.explode.along_picks,
            ExplodeMessage::Axis(axis) => {
                if let Some(axis) = AXES.get(axis) {
                    self.set_along(cx, Along::of_assembly(*axis));
                }
            }
            ExplodeMessage::Flip => {
                self.explode.chosen = true;
                self.edit_step(cx, |step| step.along = step.along.flipped());
            }
            ExplodeMessage::Evenly(evenly) => self.edit_step(cx, |step| step.evenly = evenly),
            ExplodeMessage::Suggest => self.suggest_steps(cx),
            ExplodeMessage::Trails(trails) => {
                let edits = Self::tool(&cx.read()).set_trails(trails);
                self.edit_draft(cx, None, edits);
            }
        }
    }

    fn suggest_steps(&mut self, cx: &mut Cx<'_>) {
        let read = cx.read();
        if !Self::steps_empty(&read) {
            return;
        }
        let Some(built) = self.built(&read) else {
            return;
        };
        let edits = Self::tool(&read).suggest(&built);
        self.edit_draft(cx, None, edits);
        let steps = Self::draft_explosion(&cx.read()).map(|e| e.steps.last().map(|s| s.id));
        if let Some(last) = steps.flatten() {
            self.open_step(cx, last);
        }
    }

    /// Whether no step of the open dialog has parts.
    fn steps_empty(cx: &ViewCx<'_>) -> bool {
        Self::draft_explosion(cx).is_some_and(|e| e.steps.iter().all(|s| s.instances.is_empty()))
    }

    fn edit_step(&mut self, cx: &mut Cx<'_>, change: impl FnOnce(&mut ExplodeStep)) {
        let edits = Self::tool(&cx.read()).edit_step(change);
        self.edit_draft(cx, None, edits);
    }

    fn set_along(&mut self, cx: &mut Cx<'_>, along: Along) {
        self.explode.along_picks = false;
        self.explode.chosen = true;
        self.edit_step(cx, |step| step.along = along);
    }

    /// Takes `parts` into the open step, or out of it when it holds them all.
    pub(crate) fn toggle_step_parts(&mut self, cx: &mut Cx<'_>, parts: &[Uuid]) {
        let read = cx.read();
        let built = self.built(&read);
        let edits =
            Self::tool(&read).toggle_step_parts(parts, built.as_deref(), self.explode.chosen);
        self.edit_draft(cx, None, edits);
    }

    /// Takes what the view did with the open step into the draft: pulled arrows, clicked parts
    /// and a picked direction.
    pub(crate) fn apply_explode(&mut self, cx: &mut Cx<'_>) {
        if Self::draft_explosion(&cx.read()).is_none() {
            return;
        }
        let (dropped, dragging, dragged, along, selected) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let dropped = s
                    .outbox
                    .iter()
                    .any(|r| matches!(r, ViewRequest::ValueDragDropped));
                let dragged = s
                    .outbox
                    .take(|request| match request {
                        ViewRequest::ValueDragged(
                            dragged @ ValueDragged {
                                target: HandleTarget::Explode(_),
                                ..
                            },
                        ) => Some(*dragged),
                        _ => None,
                    })
                    .pop();
                let along = s
                    .outbox
                    .take(|request| match request {
                        ViewRequest::AxisPicked(axis) => Some(axis.clone()),
                        _ => None,
                    })
                    .pop();
                let selected =
                    (s.inbox.pick_mode == PickMode::Parts).then(|| s.view.selected_parts.clone());
                (
                    dropped,
                    s.tools.value_drag.is_some(),
                    dragged,
                    along,
                    selected,
                )
            })
            .unwrap_or_default();
        if dropped && self.cancel_pull(cx) {
            return;
        }
        if let Some(dragged) = dragged {
            self.pull_arrow(cx, &dragged);
        }
        if !dragging && self.explode.pull.take().is_some() {
            self.batch.end();
        }
        if let Some(along) = along.filter(|_| self.explode.along_picks) {
            if let Some(along) = Self::picked_along(&cx.read(), &along) {
                self.set_along(cx, along);
            }
        }
        if let Some(selected) = selected {
            let clicked: Vec<Uuid> = selected
                .iter()
                .filter(|part| !self.explode.shown_parts.contains(part))
                .copied()
                .collect();
            let dropped: Vec<Uuid> = self
                .explode
                .shown_parts
                .iter()
                .filter(|part| !selected.contains(part))
                .copied()
                .collect();
            for parts in [clicked, dropped] {
                if !parts.is_empty() {
                    self.toggle_step_parts(cx, &parts);
                }
            }
        }
    }

    /// Sets the distance `dragged` pulled an arrow to, the first of a pull choosing the arrow's line.
    fn pull_arrow(&mut self, cx: &mut Cx<'_>, dragged: &ValueDragged) {
        let HandleTarget::Explode(line) = dragged.target else {
            return;
        };
        if self.explode.pull.is_none() {
            let read = cx.read();
            let tool = Self::tool(&read);
            let (Some(built), Some(explosion), Some(open)) =
                (self.built(&read), tool.explosion(), tool.open_step())
            else {
                return;
            };
            let arrows = self.explode.step.iter().flat_map(|step| &step.arrows);
            let Some(arrow) = arrows.copied().find(|a| a.line == line) else {
                return;
            };
            self.explode.pull = Some(Pull {
                steps: explosion.steps.clone(),
                open: open.id,
            });
            let (edits, step) = tool.pull(arrow.along, &built);
            self.batch.end();
            self.numbers.clear();
            self.offset_box = None;
            self.explode.chosen = true;
            self.edit_draft(cx, Some(Batch::Drag), edits);
            let writes = Self::tool(&cx.read()).show_step(step);
            Self::commit_writes(cx, writes);
        }
        // Adding 0 turns -0 into 0, which would show a sign.
        let distance = dragged.value + 0.0;
        let edits = Self::tool(&cx.read()).edit_step(|step| step.distance = distance);
        self.edit_draft(cx, Some(Batch::Drag), edits);
    }

    /// Esc or a lost finger while an arrow is pulled: puts the steps back as the pull found them.
    pub(crate) fn cancel_pull(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some(id) = Self::draft_explosion(&cx.read()).map(|e| e.id) else {
            return false;
        };
        let cancelled = cx
            .viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::cancel_value_drag)
            .unwrap_or(false);
        if let Some(pull) = self.explode.pull.take() {
            let change = ExplosionChange::SetSteps(pull.steps);
            let edits = vec![AssemblyTransaction::EditExplosion { id, change }];
            self.edit_draft(cx, Some(Batch::Drag), edits);
            self.batch.end();
            let writes = Self::tool(&cx.read()).show_step(pull.open);
            Self::commit_writes(cx, writes);
        }
        cancelled
    }

    /// The direction a click on an edge, a face or an axis of the view gives.
    fn picked_along(cx: &ViewCx<'_>, picked: &AxisCandidate) -> Option<Along> {
        let (pick, face) = match picked {
            AxisCandidate::World(axis) => return Some(Along::of_assembly(world_axis(*axis))),
            AxisCandidate::Edge(pick) => (pick, false),
            AxisCandidate::Face(pick) => (pick, true),
            AxisCandidate::Datum(_)
            | AxisCandidate::DatumAxis(_)
            | AxisCandidate::SketchLine { .. } => return None,
        };
        let model = Self::shown_model(cx)?;
        let (part, reference) = part_reference(pick, &model)?;
        let source = &model
            .occurrences
            .iter()
            .find(|o| Some(o.id) == part)?
            .source;
        Some(Along {
            of: part,
            direction: part_direction(source, reference, face)?.into(),
        })
    }

    /// Shows the parts together when the exploded view they show apart in is gone, whether it was.
    pub(crate) fn close_deleted_explosion(cx: &mut Cx<'_>) -> bool {
        let read = cx.read();
        let gone =
            Self::session(&read).exploded.is_some() && Self::shown_explosion(&read).is_none();
        if gone {
            Self::commit_session(cx, SessionChange::Explode(None));
        }
        gone
    }

    /// Shows the parts of the open step as picked in the view, with the arrows that move them,
    /// puts the assembly together once the exploded view it shows is gone, and closes
    /// Interference while it shows apart.
    pub(crate) fn sync_explode(&mut self, cx: &mut Cx<'_>) {
        if Self::close_deleted_explosion(cx) {
            cx.request(workspace::Request::Notice(
                "The exploded view was deleted, so the parts show together again.".into(),
            ));
            return;
        }
        let read = cx.read();
        if Self::session(&read).exploded.is_some() {
            // It compares where the parts really stand.
            self.analysis.close_interference(cx.viewport);
        }
        let tool = Self::tool(&read);
        if tool.open_step().is_none() {
            return;
        }
        let built = self.built(&read);
        if let Some(built) = &built {
            let shown = self.explode.step.as_ref();
            if !shown.is_some_and(|step| step.is_of(&tool, built)) {
                self.explode.step = StepView::new(&tool, built);
            }
        }
        let step = self.explode.step.as_ref().filter(|_| built.is_some());
        let picks_along = self.explode.along_picks;
        let parts = step.map(|step| step.parts.clone());
        let arrows: Option<Vec<ValueHandle>> = if picks_along {
            Some(Vec::new())
        } else {
            step.map(|step| step.arrows.iter().map(handle).collect())
        };
        if let Some(parts) = &parts {
            self.explode.shown_parts.clone_from(parts);
        }
        let written = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = if picks_along {
                    PickMode::Axis
                } else {
                    PickMode::Parts
                };
                s.inbox.axis_on_parts = picks_along;
                if !s.view.selected.is_empty() {
                    s.view.selected = Shared::default();
                }
                if let Some(parts) = parts {
                    s.view.selected_parts = parts;
                }
                if let Some(arrows) = arrows {
                    s.inbox.arrows = arrows;
                }
            });
        if written.is_none() {
            // The view shows nothing yet, so nothing in it can be clicked.
            self.explode.shown_parts.clear();
        }
    }

    /// Whether the view still draws the parts where an exploded view put them, which it does
    /// until the parts drawn together land.
    pub(crate) fn sync_drawn_apart(&mut self, cx: &ViewCx<'_>) -> bool {
        if Self::session(cx).exploded.is_some() {
            self.drawn_apart = true;
        } else if self.drawn_apart {
            self.drawn_apart =
                Self::shown_model(cx)
                    .zip(self.built(cx))
                    .is_some_and(|(drawn, built)| {
                        let places = built.places();
                        let stands = |o: &Occurrence| places.get(&o.id) == Some(&o.placement);
                        !drawn.occurrences.iter().all(stands)
                    });
        }
        self.drawn_apart
    }

    /// Shows the parts together for a tool that places them or measures between them, saying
    /// so once, `why` ending the sentence.
    pub(crate) fn put_together(cx: &mut Cx<'_>, why: &str) {
        let read = cx.read();
        let Some(exploded) = Self::session(&read)
            .exploded
            .filter(|_| Self::draft_explosion(&read).is_none())
        else {
            return;
        };
        Self::commit_session(cx, SessionChange::Explode(None));
        if exploded.extent == Extent::Amount(0) {
            return;
        }
        cx.request(workspace::Request::Notice(format!(
            "Shown together again to {why}."
        )));
    }

    /// Opens or closes the eye of the exploded view `id`, one at a time, bringing the parts it
    /// moves out of the view back into it.
    fn toggle_explosion(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        let read = cx.read();
        let shown = Self::session(&read).exploded.map(|e| e.explosion);
        let exploded = (shown != Some(id)).then(|| self.slides.shown(id));
        if exploded.is_some() {
            self.history_fit = self.shown_places(&read);
        }
        Self::commit_session(cx, SessionChange::Explode(exploded));
    }

    /// Actions of a row of the Exploded views panel.
    pub(crate) fn update_explosion_row(&mut self, cx: &mut Cx<'_>, id: Uuid, message: &RowMessage) {
        let read = cx.read();
        let Some(explosion) = Self::assembly(&read).explosion(id) else {
            return;
        };
        if Self::draft(&read).is_some() {
            return;
        }
        match message {
            RowMessage::ToggleExplosion(_) => self.toggle_explosion(cx, id),
            RowMessage::EditExplosion(_) => self.open_explode(cx, Some(id)),
            RowMessage::DuplicateExplosion(_) => {
                let name =
                    assembly_module::tool::explode::next_explosion_name(Self::assembly(&cx.read()));
                let copy = explosion.duplicate(name);
                Self::commit_tx(cx, AssemblyTransaction::AddExplosion(copy));
            }
            RowMessage::DeleteExplosion(_) => {
                let shown = Self::session(&read)
                    .exploded
                    .is_some_and(|e| e.explosion == id);
                Self::remember_names(cx);
                Self::commit(cx, |data, cb| {
                    data.apply_persistent(AssemblyTransaction::RemoveExplosion(id), cb);
                    if shown {
                        data.apply_session(SessionChange::Explode(None), cb);
                    }
                });
            }
            _ => {}
        }
    }

    /// Where each part shows.
    pub(crate) fn shown_places(
        &self,
        cx: &ViewCx<'_>,
    ) -> Option<Vec<(Uuid, nalgebra::Isometry3<f64>)>> {
        let built = self.built(cx)?;
        let occurrences = &built.model.occurrences;
        Some(occurrences.iter().map(|o| (o.id, o.placement)).collect())
    }

    /// The open step's distance, whose arrow carries the value box.
    pub(crate) fn step_distance(cx: &ViewCx<'_>) -> Option<Number> {
        Some(Number::Distance(Self::tool(cx).open_step()?.id))
    }

    /// Why no next step can start yet: an empty one is open or waits at the end.
    fn next_step_blocker(cx: &ViewCx<'_>) -> Option<&'static str> {
        let empty = |step: &ExplodeStep| !step.moves();
        Self::draft_explosion(cx)?
            .steps
            .iter()
            .any(empty)
            .then_some("Pick parts and move them first")
    }
}

/// The dialog and the panel.
impl AssemblyWorkspace {
    /// The parts of `step` in one line, in the order of the Parts panel, `None` without parts.
    fn parts_summary(&self, cx: &ViewCx<'_>, step: &ExplodeStep) -> Option<String> {
        let built = self.built(cx)?;
        let instances = Self::assembly(cx).instances().iter().map(|i| i.id);
        let occurrences = built.model.occurrences.iter().map(|o| o.id);
        let mut left = step.instances.clone();
        let placed: Vec<Uuid> = instances
            .chain(occurrences)
            .filter(|id| left.remove(id))
            .collect();
        let name = |id: &Uuid| Self::instance_name(cx, *id);
        match placed.as_slice() {
            [] => None,
            [part] => Some(name(part)),
            [first, second] => Some(format!("{}, {}", name(first), name(second))),
            [first, rest @ ..] => Some(format!("{} and {} more", name(first), rest.len())),
        }
    }

    /// What `along` follows, as the Along field names it.
    fn along_summary(&self, cx: &ViewCx<'_>, along: &Along) -> Option<String> {
        if let Some(axis) = assembly_axis(along) {
            return Some(format!("{} axis", ["X", "Y", "Z"][axis]));
        }
        let Some(part) = along.of else {
            return Some("Own direction".into());
        };
        self.built(cx)?.placement(part)?;
        let name = Self::instance_name(cx, part);
        Some(if self.explode.step.as_ref()?.along_joint {
            format!("Joint of {name}")
        } else {
            format!("On {name}")
        })
    }

    /// The steps of `explosion` in their order, those behind the `open` one greyed.
    fn step_list<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        explosion: &'a Explosion,
        open: &ExplodeStep,
    ) -> iced::Element<'a, Message> {
        let send = |message| Message::Draft(DraftMessage::Explode(message));
        let at = explosion.steps.iter().position(|s| s.id == open.id);
        let at = at.unwrap_or(usize::MAX);
        let rows = explosion
            .steps
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let id = step.id;
                let parts = self.parts_summary(cx, step);
                let problem = self.step_problem(cx, step).map(|p| p.to_string());
                let name = parts.unwrap_or_else(|| "No parts".into());
                let row = icara::tree_row(
                    icara::RowIcon::Icon(icara::Icon::Explode),
                    format!("{}. {name}", index + 1),
                )
                .state(if index > at {
                    icara::RowState::RolledBack
                } else {
                    icara::RowState::Normal
                })
                .selected(id == open.id)
                .warning(problem.is_some())
                .trailing(iced::Element::from(
                    iced::widget::text(millimeters(step.distance))
                        .size(icara::theme::TEXT_SMALL)
                        .color(icara::theme::DIMMED_INK),
                ))
                .on_press(send(ExplodeMessage::Open(id)))
                .on_right_press(move |at| Message::OpenMenu(RowTarget::Step(id), at));
                let mark = if index > at {
                    icara::timeline::RailMark::RolledBack
                } else {
                    icara::timeline::RailMark::Active
                };
                (crate::panels::with_tip(row, problem), mark)
            })
            .collect();
        let ids: Vec<Uuid> = explosion.steps.iter().map(|step| step.id).collect();
        icara::timeline(rows)
            .on_reorder(
                |_, _| icara::DropLine {
                    allowed: true,
                    indent: 0.0,
                },
                move |from, to| {
                    let to = ids
                        .get(to.rows_above)
                        .map_or(StepMove::Last, |id| StepMove::Before(*id));
                    ids.get(from)
                        .map_or(Message::Poll, |id| send(ExplodeMessage::Move(*id, to)))
                },
            )
            .on_pick_up(Message::CloseMenu)
            .into()
    }

    /// The fields of the Explode dialog: the step list and what the open step moves.
    pub(crate) fn explode_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        explosion: &'a Explosion,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, container, row, scrollable};
        let send = |message| Message::Draft(DraftMessage::Explode(message));
        let Some(open) = Self::tool(cx).open_step() else {
            return column![].into();
        };
        let next = icara::link_button(
            "+ Next step",
            Self::next_step_blocker(cx)
                .is_none()
                .then(|| send(ExplodeMessage::NextStep)),
        );
        let next: iced::Element<'_, Message> = match Self::next_step_blocker(cx) {
            Some(reason) => icara::tooltip(next, reason),
            None => next.into(),
        };
        let suggest = Self::steps_empty(cx).then(|| {
            let press = self.built(cx).map(|_| send(ExplodeMessage::Suggest));
            icara::tooltip(
                icara::link_button("Suggest steps", press),
                "Guess how the parts come apart, to change as you like",
            )
        });
        let next = row![next].push(suggest).spacing(12);
        let picks_along = self.explode.along_picks;
        let axis = |label, axis: usize| {
            icara::colored_segment_button(
                label,
                axis_color(axis),
                assembly_axis(&open.along) == Some(axis),
                Some(send(ExplodeMessage::Axis(axis))),
            )
        };
        column![
            container(scrollable(self.step_list(cx, explosion, open)).width(iced::Length::Fill))
                .max_height(STEPS_HEIGHT),
            next,
            icara::selection_field(
                "Parts",
                self.parts_summary(cx, open),
                "Pick the parts to move",
            )
            .active(!picks_along)
            .on_activate(if picks_along {
                send(ExplodeMessage::PickAlong)
            } else {
                Message::Poll
            })
            .on_clear(send(ExplodeMessage::ClearParts)),
            icara::selection_field(
                "Along",
                self.along_summary(cx, &open.along),
                "Pick an edge or face",
            )
            .active(picks_along)
            .on_activate(send(ExplodeMessage::PickAlong)),
            icara::caption(
                "Origin axis",
                row![
                    row![axis("X", 0), axis("Y", 1), axis("Z", 2)],
                    icara::segment_button("Flip", false, Some(send(ExplodeMessage::Flip))),
                ]
                .spacing(8),
            ),
            self.number_field(cx, Number::Distance(open.id)),
        ]
        .push((open.instances.len() > 1).then(|| {
            icara::tooltip(
                icara::checkbox("Space evenly", open.evenly, move |evenly| {
                    send(ExplodeMessage::Evenly(evenly))
                }),
                "Moves the next part along the line by twice the distance, the one after by three times",
            )
        }))
        .push(
            icara::checkbox("Trail lines", explosion.trails, move |trails| {
                send(ExplodeMessage::Trails(trails))
            }),
        )
        .spacing(6)
        .into()
    }

    /// What the open Explode dialog waits for in the view.
    pub(crate) fn explode_prompt(&self) -> Option<&'static str> {
        self.explode
            .along_picks
            .then_some("Click an edge or a face.")
    }

    /// Why the open step moves nothing, with a way out of a lost direction.
    pub(crate) fn explode_status(
        &self,
        cx: &ViewCx<'_>,
    ) -> Option<icara::StatusLine<'static, Message>> {
        let open = Self::tool(cx).open_step()?;
        let problem = self.step_problem(cx, open)?;
        let pick = (problem == StepProblem::DirectionGone && !self.explode.along_picks).then_some(
            Message::Draft(DraftMessage::Explode(ExplodeMessage::PickAlong)),
        );
        Some(icara::StatusLine::warning(problem.to_string()).action("Pick again", pick))
    }

    /// The Exploded views panel, once the assembly has one.
    pub(crate) fn explosions_panel<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        use iced::widget::{column, container, scrollable};
        let explosions = Self::assembly(cx).explosions();
        if explosions.is_empty() {
            return None;
        }
        let shown = Self::session(cx).exploded.map(|e| e.explosion);
        let drafted = Self::draft_explosion(cx).map(|e| e.id);
        let free = Self::draft(cx).is_none();
        let rows = explosions.iter().map(|explosion| {
            let id = explosion.id;
            let target = RowTarget::Explosion(id);
            let problems: Vec<String> = explosion
                .steps
                .iter()
                .zip(1..)
                .filter_map(|(step, n)| Some(format!("Step {n}: {}", self.step_problem(cx, step)?)))
                .collect();
            let row = icara::tree_row(
                icara::RowIcon::Icon(icara::Icon::Explode),
                self.name_cell(target, explosion.name.clone(), None),
            )
            .state(if drafted == Some(id) {
                icara::RowState::Draft
            } else {
                icara::RowState::Normal
            })
            .warning(!problems.is_empty())
            .trailing(icara::eye_toggle(
                shown != Some(id),
                free.then_some(Message::Row(RowMessage::ToggleExplosion(id))),
            ))
            .on_press(Message::CloseMenu)
            .on_double_click(Message::Row(RowMessage::EditExplosion(id)))
            .on_key(move |key| crate::panels::row_key(target, key))
            .on_right_press(move |at| Message::OpenMenu(target, at));
            crate::panels::with_tip(row, (!problems.is_empty()).then(|| problems.join("\n")))
        });
        let body = scrollable(container(column(rows)).padding(iced::Padding {
            left: icara::timeline::GUTTER,
            ..iced::Padding::ZERO
        }));
        Some(
            icara::collapsible_panel(
                "Exploded views",
                cx.shared.explosions_collapsed,
                Message::ToggleExplosionsPanel,
                None,
                body,
            )
            .style(icara::theme::panel_translucent_style)
            .width(iced::Length::Fill)
            .into(),
        )
    }

    /// The menu of a step's row, in the open dialog.
    pub(crate) fn step_menu(cx: &ViewCx<'_>, id: Uuid) -> Vec<icara::MenuItem<Message>> {
        let steps = Self::draft_explosion(cx).map_or_default(|e| e.steps.as_slice());
        let send = |message| Message::Draft(DraftMessage::Explode(message));
        let at = steps.iter().position(|step| step.id == id);
        let moves = |to, free: bool| free.then(|| send(ExplodeMessage::Move(id, to)));
        vec![
            icara::menu_item("Move up", moves(StepMove::Up, at.is_some_and(|i| i > 0))),
            icara::menu_item(
                "Move down",
                moves(StepMove::Down, at.is_some_and(|i| i + 1 < steps.len())),
            ),
            icara::menu_item("Delete", Some(send(ExplodeMessage::Delete(id)))),
        ]
    }

    /// The menu of an exploded view's row.
    pub(crate) fn explosion_menu(id: Uuid, free: bool) -> Vec<icara::MenuItem<Message>> {
        let when = |message| free.then_some(Message::Row(message));
        vec![
            icara::menu_item("Edit", when(RowMessage::EditExplosion(id))),
            icara::menu_item(
                "Rename",
                when(RowMessage::StartRename(RowTarget::Explosion(id))),
            ),
            icara::menu_item("Duplicate", when(RowMessage::DuplicateExplosion(id))),
            icara::menu_item("Delete", when(RowMessage::DeleteExplosion(id))),
        ]
    }
}

/// The edit setting the distance of the step `id` of `explosion`.
pub fn set_distance(explosion: &Explosion, id: Uuid, distance: f64) -> Vec<AssemblyTransaction> {
    let mut steps = explosion.steps.clone();
    for step in steps.iter_mut().filter(|step| step.id == id) {
        // Adding 0 turns -0 into 0, which would show a sign.
        step.distance = distance + 0.0;
    }
    vec![AssemblyTransaction::EditExplosion {
        id: explosion.id,
        change: ExplosionChange::SetSteps(steps),
    }]
}

/// What a draft Undo opens again shows: its own exploded view, else the parts together.
pub fn shown_with(item: &DraftItem) -> Option<Exploded> {
    item.explosion().map(with_all_steps)
}

/// `explosion` as its dialog shows it with the last step open.
fn with_all_steps(explosion: &Explosion) -> Exploded {
    let last = explosion.steps.last();
    Exploded {
        explosion: explosion.id,
        extent: last.map_or(Extent::APART, |step| Extent::UpTo(step.id)),
    }
}

/// `writes` followed by `change`.
pub fn and_then(mut writes: Writes, change: Option<SessionChange>) -> Writes {
    if let Some(change) = change {
        writes.session(change);
    }
    writes
}

//! The suggestion bar: the first actions of a fixed list per kind of selection that the selection fills.

use crate::part::constraint_tool::constraint_icon;
use crate::part::design_panel::StepMessage;
use crate::part::params::DraftMessage;
use crate::part::parts_panel::PanelMessage;
use crate::part::selection::{describe, pick_snapshot, PickSnapshot, Preselection};
use crate::part::step_kind::{step_icon, step_kind, StepKind};
use crate::part::tool_fit::ToolFit;
use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use icara::suggestion_bar::{PickChip, PickState};
use icara::Icon;
use modeling_module::body::{BodyId, PartId};
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::pattern::{Axis, AxisRef};
use modeling_module::operation::sketch::{
    Plane, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPlane,
};
use modeling_module::operation::sketch_solve::{self, solve_sketch};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::profile::RegionRef;
use modeling_module::session_data::ConstraintKind;
use modeling_module::session_data::SketchTool;
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::constrain::{self, Fit};
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::{ModelingViewportState, SelectedPick};
use occara::shape::Shape;
use sketch_solver::{ConstraintState, SolveStatus};
use std::sync::{Arc, Weak};
use uuid::Uuid;
use workspace::{Read, Suggestion, SuggestionBar};

/// Degrees from parallel or perpendicular within which two lines suggest that constraint first.
const NEAR_DEGREES: f64 = 10.0;

/// What a new step takes besides the selection, applied before the selection fills it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preset {
    /// A circular pattern, so a circular edge becomes its axis.
    Circular,
    /// A revolve of `sketch` about its `line`.
    RevolveAbout { sketch: Uuid, line: Uuid },
    /// An extrude of `regions` of `sketch`.
    Regions {
        sketch: Uuid,
        regions: Vec<RegionRef>,
    },
}

impl Preset {
    pub fn apply(&self, operation: &mut ModelingOperation) {
        match (self, operation) {
            (Self::Circular, ModelingOperation::Pattern(pattern)) => {
                *pattern = PartWorkspace::default_circular(pattern.source().clone());
            }
            (Self::RevolveAbout { sketch, line }, ModelingOperation::Revolve(revolve)) => {
                revolve.sketch_id = *sketch;
                revolve.axis = Some(Axis {
                    reference: AxisRef::SketchLine {
                        sketch: *sketch,
                        entity: *line,
                    },
                    flip: false,
                });
            }
            (Self::Regions { sketch, regions }, ModelingOperation::Extrude(extrude)) => {
                extrude.sketch_id = *sketch;
                extrude.regions = RegionSelection::Regions(regions.clone());
            }
            _ => {}
        }
    }
}

/// A suggestion that is more than an existing message.
#[derive(Debug, Clone)]
pub enum Suggest {
    /// A new sketch on an origin plane.
    SketchOn(Plane),
    /// A new step of the kind with the preset.
    Step(StepKind, Preset),
    /// Finishes the sketch and extrudes all its regions.
    FinishAndExtrude,
    /// Edits the step and picks its failed input again.
    Repair(Uuid),
    /// Measures the selected faces and edges.
    Measure,
    /// Ends the armed tool the way Esc does.
    Done,
}

/// One entry of a selection's list, shown when the selection fills it.
enum Candidate {
    Tool(StepKind, &'static str),
    Preset(StepKind, Preset, &'static str, Icon),
    Measure,
    Hide(BodyId),
    Edit(Uuid, &'static str, Icon),
    Repair(Uuid),
    SketchOn(Plane),
    Finish,
    FinishAndExtrude,
    Constraint(ConstraintKind, &'static str),
}

/// The bar of one document and selection, kept while neither changes.
#[derive(Debug, Default)]
pub struct SuggestionCache {
    view: Weak<project::ProjectView>,
    model: Option<Weak<BuiltModel>>,
    key: Option<SuggestionKey>,
    bar: Option<SuggestionBar<Message>>,
}

type SuggestionKey = (PickSnapshot, Vec<SketchPick>, Option<BodyId>, Option<Uuid>);

impl PartWorkspace {
    /// The selection's name and the actions the suggestion bar offers, no bar while a dialog or Measure is open.
    pub(crate) fn suggestion_bar(&self, cx: &ViewCx<'_>) -> Option<SuggestionBar<Message>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        if !self.bar_shown(cx) {
            return None;
        }
        let model = Self::shown_model(cx).map(|m| Arc::downgrade(&m));
        let key = (
            pick_snapshot(&state),
            state.sketch_selection.clone(),
            self.body_selected.clone(),
            self.tree_selected,
        );
        let mut cache = self.suggestion_cache.borrow_mut();
        let current = cache.view.ptr_eq(&Arc::downgrade(cx.view))
            && match (&cache.model, &model) {
                (Some(a), Some(b)) => a.ptr_eq(b),
                (None, None) => true,
                _ => false,
            }
            && cache.key.as_ref() == Some(&key);
        if !current {
            *cache = SuggestionCache {
                view: Arc::downgrade(cx.view),
                model,
                key: Some(key),
                bar: Some(self.bar(cx, &state)),
            };
        }
        let mut bar = cache.bar.clone()?;
        if let Some((label, detail, done, picks)) = self.armed(cx, &state) {
            bar.label = label;
            bar.detail = detail;
            bar.done = Some(done);
            bar.picks = picks;
            bar.suggestions.clear();
        }
        bar.busy = state.dragging
            || state.tool_drag
            || state.value_drag.is_some()
            || state.manipulator_drag.is_some()
            || state.point_drag.is_some()
            || state.curve_drag.is_some()
            || state.dimension_drag.is_some();
        Some(bar)
    }

    /// Whether the bar shows: no step dialog, sketch pattern dialog, Section or Measure is open.
    pub(crate) fn bar_shown(&self, cx: &ViewCx<'_>) -> bool {
        let dialog = if Self::session(cx).active_sketch.is_some() {
            Self::pattern_draft(cx).is_some()
        } else {
            Self::draft(cx)
                .is_some_and(|d| !matches!(d.step.operation, ModelingOperation::Sketch(_)))
        };
        !dialog && !self.analysis.measuring() && !self.analysis.section_shown()
    }

    /// The armed tool's name, its prompt, the message that ends it and its picks.
    fn armed(
        &self,
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
    ) -> Option<(String, Option<String>, Message, Vec<PickChip>)> {
        if self.plane_pick.is_some() {
            return Some((
                "Sketch".into(),
                Some(tap("Click a plane or a flat face")),
                Message::Suggest(Suggest::Done),
                Vec::new(),
            ));
        }
        let (_, sketch) = Self::active_sketch(cx)?;
        let done = Message::Suggest(Suggest::Done);
        match Self::session(cx).active_tool {
            SketchTool::Select => None,
            SketchTool::Constrain(kind) => {
                let sketch = Self::model_picks(cx).onto(&sketch);
                let picks = &state.constraint_picks;
                let prompt = constrain::prompt(kind, &sketch, picks);
                let prompt = prompt.split_once(": ").map_or(prompt.as_str(), |(_, p)| p);
                let picked = picks.iter().map(|pick| PickChip {
                    label: constrain::pick_noun(&sketch, *pick).into(),
                    state: PickState::Picked,
                });
                let next = constrain::next_picks(kind, &sketch, picks)
                    .iter()
                    .enumerate()
                    .map(|(i, noun)| PickChip {
                        label: (*noun).into(),
                        state: if i == 0 {
                            PickState::Next
                        } else {
                            PickState::Later
                        },
                    });
                Some((
                    constrain::name(kind).into(),
                    Some(tap(&capitalized(prompt))),
                    done,
                    picked.chain(next).collect(),
                ))
            }
            tool => Some((
                tool_name(tool).into(),
                modeling_workspace::viewport::sketch_mode::next_click(
                    tool,
                    state.tool_state.pending.len(),
                )
                .map(tap),
                done,
                Vec::new(),
            )),
        }
    }

    fn bar(&self, cx: &ViewCx<'_>, state: &ModelingViewportState) -> SuggestionBar<Message> {
        let (label, candidates) = self.candidates(cx, state).unwrap_or_else(|| {
            (
                describe(state, false).unwrap_or_else(|| "Nothing selected".into()),
                Vec::new(),
            )
        });
        let sketch = Self::draft(cx)
            .filter(|d| Some(d.step.id) == Self::session(cx).active_sketch)
            .filter(|_| state.sketch_selection.is_empty());
        let (label, detail) = match sketch {
            Some(draft) => (draft.step.name.clone(), Some(label)),
            None => (label, None),
        };
        let preselection = Preselection::of(state, self.body_selected.clone());
        let fits = self.tool_fits(cx);
        let suggestions: Vec<_> = candidates
            .into_iter()
            .filter_map(|candidate| Self::suggestion(cx, candidate, &preselection, &fits))
            .collect();
        SuggestionBar {
            label,
            detail,
            suggestions,
            done: None,
            picks: Vec::new(),
            busy: false,
        }
    }

    /// The selection's name and its list of candidates in order.
    fn candidates(
        &self,
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
    ) -> Option<(String, Vec<Candidate>)> {
        if let Some((id, sketch)) = Self::active_sketch(cx) {
            let used = Self::steps(cx).iter().any(|s| {
                (s.id == id && s.suppressed)
                    || (!s.suppressed && s.operation.referenced_steps().contains(&id))
            });
            let (label, candidates) = sketch_candidates(&sketch, &state.sketch_selection, used);
            return Some((label, candidates));
        }
        let picked = !state.selected.is_empty() || !state.picked_regions.is_empty();
        if !picked {
            if let Some(body) = &self.body_selected {
                let label = Self::part_title(cx, &PartId::Body(body.clone()));
                return Some((
                    label,
                    vec![
                        Candidate::Tool(StepKind::Move, "Move"),
                        Candidate::Tool(StepKind::Pattern, "Pattern"),
                        Candidate::Hide(body.clone()),
                    ],
                ));
            }
            if let Some(id) = self.tree_selected {
                return self.step_row_candidates(cx, state, id);
            }
            if Self::steps(cx).is_empty() {
                return Some((
                    "Empty part".into(),
                    [Plane::XY, Plane::XZ, Plane::YZ]
                        .into_iter()
                        .map(Candidate::SketchOn)
                        .collect(),
                ));
            }
            return None;
        }
        let label = describe(state, false)?;
        if !state.picked_regions.is_empty() {
            return Some((label, region_candidates(cx, state)));
        }
        let faces: Vec<&SelectedPick> = state
            .selected
            .iter()
            .filter(|p| p.kind == SubshapeKind::Face)
            .collect();
        let edges = state.selected.len() - faces.len();
        let measure = |n: usize| (n <= 2).then_some(Candidate::Measure);
        let candidates: Vec<Option<Candidate>> = match (faces.len(), edges) {
            (1, 0) if faces[0].planar => vec![
                Some(Candidate::Tool(StepKind::Extrude, "Extrude")),
                Some(Candidate::Tool(StepKind::Sketch, "Sketch on face")),
                Some(Candidate::Tool(StepKind::Shell, "Shell, face open")),
                Some(Candidate::Measure),
            ],
            (n, 0) if faces.iter().all(|f| f.planar) => vec![
                Some(Candidate::Tool(StepKind::Extrude, "Extrude")),
                Some(Candidate::Tool(StepKind::Shell, "Shell, faces open")),
                (n == 2).then_some(Candidate::Measure),
            ],
            (n, 0) => vec![
                Some(Candidate::Tool(StepKind::Fillet, "Fillet edges")),
                Some(Candidate::Tool(
                    StepKind::Shell,
                    if n == 1 {
                        "Shell, face open"
                    } else {
                        "Shell, faces open"
                    },
                )),
                measure(n),
            ],
            (0, 1) if Self::circular_edge(cx, state) => vec![
                Some(Candidate::Tool(StepKind::Fillet, "Fillet")),
                Some(Candidate::Preset(
                    StepKind::Pattern,
                    Preset::Circular,
                    "Circular pattern",
                    Icon::CircularPattern,
                )),
                Some(Candidate::Measure),
            ],
            (f, e) => vec![
                Some(Candidate::Tool(StepKind::Fillet, "Fillet")),
                Some(Candidate::Tool(StepKind::Chamfer, "Chamfer")),
                measure(f + e),
            ],
        };
        Some((label, candidates.into_iter().flatten().collect()))
    }

    /// A step row with an error offers its repair and editing the step.
    fn step_row_candidates(
        &self,
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
        id: Uuid,
    ) -> Option<(String, Vec<Candidate>)> {
        let step = Self::step(cx, id)?;
        let error = state.step_errors.iter().find(|e| e.step == id)?;
        let repair = self.failed_input(cx, &error.error, &step).is_some();
        let icon = step_icon(step_kind(&step.operation));
        Some((
            step.name,
            [
                repair.then_some(Candidate::Repair(id)),
                Some(Candidate::Edit(id, "Edit step", icon)),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ))
    }

    /// Whether the only selected pick is a circular edge.
    fn circular_edge(cx: &ViewCx<'_>, state: &ModelingViewportState) -> bool {
        let (Some(model), Some(pick), 1) = (
            Self::shown_model(cx),
            state.selected.first(),
            state.selected.len(),
        ) else {
            return false;
        };
        model
            .shape
            .edges()
            .find(|edge| {
                model.names.live_of(&Shape::from_edge(edge)) == Some((&pick.name, pick.fingerprint))
            })
            .is_some_and(|edge| edge.circle_radius().is_some())
    }

    fn suggestion(
        cx: &ViewCx<'_>,
        candidate: Candidate,
        preselection: &Preselection,
        fits: &[(StepKind, ToolFit)],
    ) -> Option<Suggestion<Message>> {
        let complete = |kind| {
            fits.iter()
                .any(|(k, fit)| *k == kind && matches!(fit, ToolFit::Complete { .. }))
        };
        let (label, icon, message) = match candidate {
            Candidate::Tool(kind, label) => {
                if !complete(kind) {
                    return None;
                }
                (
                    label.to_string(),
                    step_icon(kind),
                    Message::Draft(DraftMessage::AddStep(kind)),
                )
            }
            Candidate::Preset(kind, preset, label, icon) => {
                let fit = Self::judge_with(cx, kind, preselection, Some(&preset));
                // A preset that takes every pick opens with the rest of its inputs to pick.
                if !matches!(
                    fit,
                    ToolFit::Complete { .. } | ToolFit::Partial { dropped: None }
                ) {
                    return None;
                }
                (
                    label.to_string(),
                    icon,
                    Message::Suggest(Suggest::Step(kind, preset)),
                )
            }
            Candidate::Measure => (
                "Measure".into(),
                Icon::Measure,
                Message::Suggest(Suggest::Measure),
            ),
            Candidate::Hide(body) => {
                let part = PartId::Body(body);
                let hidden = Self::session(cx).hidden_parts.contains(&part);
                (
                    if hidden { "Show" } else { "Hide" }.into(),
                    if hidden { Icon::Eye } else { Icon::EyeHidden },
                    Message::Panel(PanelMessage::TogglePartVisibility(part)),
                )
            }
            Candidate::Edit(id, label, icon) => (
                label.to_string(),
                icon,
                Message::Step(StepMessage::EditStep(id)),
            ),
            Candidate::Repair(id) => (
                "Pick again".into(),
                Icon::Error,
                Message::Suggest(Suggest::Repair(id)),
            ),
            Candidate::SketchOn(plane) => (
                format!("Sketch on {}", plane_name(plane)),
                Icon::Sketch,
                Message::Suggest(Suggest::SketchOn(plane)),
            ),
            Candidate::Finish => (
                "Finish".into(),
                Icon::Check,
                Message::Step(StepMessage::AcceptStep),
            ),
            Candidate::FinishAndExtrude => (
                "Finish and extrude".into(),
                Icon::Extrude,
                Message::Suggest(Suggest::FinishAndExtrude),
            ),
            Candidate::Constraint(kind, label) => {
                let (_, sketch) = Self::active_sketch(cx)?;
                let (selection, _) = Self::sketch_picks(cx);
                let Fit::Complete(constraints) = constrain::evaluate(kind, &sketch, &selection)
                else {
                    return None;
                };
                if !constrains(&sketch, constraints) {
                    return None;
                }
                (
                    label.to_string(),
                    constraint_icon(kind),
                    Message::Constraint(
                        crate::part::constraint_tool::ConstraintMessage::ConstraintButton(kind),
                    ),
                )
            }
        };
        Some(Suggestion {
            label,
            icon,
            message,
        })
    }

    /// Runs a suggestion of the bar.
    pub(crate) fn suggest(&mut self, cx: &mut Cx<'_>, suggest: Suggest) -> iced::Task<Message> {
        match suggest {
            Suggest::SketchOn(plane) => {
                self.update_params(cx, &DraftMessage::AddStep(StepKind::Sketch));
                self.update_params(cx, &DraftMessage::SetPlane(SketchPlane::World(plane)));
            }
            Suggest::Step(kind, preset) => self.add_step(cx, kind, Some(&preset)),
            Suggest::Done => self.escape_key(cx),
            Suggest::Measure => {
                self.update_analysis(&cx.read(), crate::analysis::AnalysisMessage::ToggleMeasure);
            }
            Suggest::FinishAndExtrude => {
                let Some((sketch, shown)) = Self::active_sketch(&cx.read()) else {
                    return iced::Task::none();
                };
                let regions = closed_regions(sketch, &shown);
                let task = self.handle(cx, Message::Step(StepMessage::AcceptStep));
                if Self::session(&cx.read()).active_sketch.is_none() && !regions.is_empty() {
                    self.add_step(
                        cx,
                        StepKind::Extrude,
                        Some(&Preset::Regions { sketch, regions }),
                    );
                }
                return task;
            }
            Suggest::Repair(id) => {
                let task = self.update_tree(cx, &StepMessage::EditStep(id));
                let read = cx.read();
                let repair = Self::step(&read, id).and_then(|step| {
                    let state = read
                        .viewport
                        .state
                        .plugin_state::<ModelingViewportState>()?;
                    let error = state.step_errors.iter().find(|e| e.step == id)?;
                    self.failed_input(&read, &error.error, &step)?.1
                });
                if let Some(repair) = repair {
                    return iced::Task::batch([task, self.handle(cx, repair)]);
                }
                return task;
            }
        }
        iced::Task::none()
    }
}

/// Whether adding `constraints` takes freedom from `sketch` without contradicting it.
fn constrains(sketch: &Sketch, constraints: Vec<SketchConstraint>) -> bool {
    let changes: Vec<SketchChange> = constraints
        .into_iter()
        .filter(|c| !sketch.has_equivalent(c))
        .map(|constraint| SketchChange::AddConstraint {
            id: Uuid::nil(),
            constraint,
        })
        .collect();
    !changes.is_empty() && sketch_solve::constrains(sketch, &changes)
}

/// Extrude, Revolve about a line of the sketch and Edit sketch for picked sketch regions.
fn region_candidates(cx: &ViewCx<'_>, state: &ModelingViewportState) -> Vec<Candidate> {
    let sketch = state.picked_regions.last().map(|(sketch, _)| *sketch);
    let one_sketch = state
        .picked_regions
        .iter()
        .all(|(id, _)| Some(*id) == sketch);
    let mut candidates = vec![Candidate::Tool(StepKind::Extrude, "Extrude")];
    if let (Some(sketch), true) = (sketch, one_sketch) {
        let line = PartWorkspace::step(cx, sketch).and_then(|step| match &step.operation {
            ModelingOperation::Sketch(shown) => revolve_line(shown),
            _ => None,
        });
        if let Some(line) = line {
            candidates.push(Candidate::Preset(
                StepKind::Revolve,
                Preset::RevolveAbout { sketch, line },
                "Revolve",
                Icon::Revolve,
            ));
        }
        candidates.push(Candidate::Edit(sketch, "Edit sketch", Icon::Sketch));
    }
    candidates
}

/// The first construction line of `sketch`, else its first line with the whole sketch on one side.
fn revolve_line(sketch: &Sketch) -> Option<Uuid> {
    let lines: Vec<(Uuid, [f64; 2], [f64; 2])> = sketch
        .entities
        .iter()
        .filter_map(|(id, entity)| match entity {
            SketchEntity::Line { start, end } => {
                let at = |p| sketch.point_position(p).map(|p| [p.x, p.y]);
                Some((*id, at(*start)?, at(*end)?))
            }
            _ => None,
        })
        .collect();
    if let Some((id, ..)) = lines
        .iter()
        .find(|(id, ..)| sketch.construction.contains(id))
    {
        return Some(*id);
    }
    lines
        .iter()
        .find(|(_, a, b)| one_side(sketch, *a, *b))
        .map(|(id, ..)| *id)
}

/// Whether every point and circle of `sketch` lies on one side of the line through `a` and `b`.
fn one_side(sketch: &Sketch, a: [f64; 2], b: [f64; 2]) -> bool {
    let along = [b[0] - a[0], b[1] - a[1]];
    let length = along[0].hypot(along[1]);
    if length <= 1e-9 {
        return false;
    }
    let side = |p: [f64; 2]| along[0].mul_add(p[1] - a[1], -along[1] * (p[0] - a[0])) / length;
    let mut extents: Vec<(f64, f64)> = sketch
        .points
        .iter()
        .map(|(_, p)| {
            let s = side([p.pos.x, p.pos.y]);
            (s, s)
        })
        .collect();
    for (_, entity) in &sketch.entities {
        let (center, radius) = match entity {
            SketchEntity::Circle { center, radius } => (*center, *radius),
            SketchEntity::Arc { center, start, .. } => {
                let (Some(c), Some(s)) = (
                    sketch.point_position(*center),
                    sketch.point_position(*start),
                ) else {
                    continue;
                };
                (*center, (s.x - c.x).hypot(s.y - c.y))
            }
            _ => continue,
        };
        if let Some(c) = sketch.point_position(center) {
            let s = side([c.x, c.y]);
            extents.push((s - radius, s + radius));
        }
    }
    let tolerance = 1e-6 * length.max(1.0);
    extents.iter().all(|(low, _)| *low >= -tolerance)
        || extents.iter().all(|(_, high)| *high <= tolerance)
}

/// The filled regions of `sketch`, for an extrude of all of it that keeps its holes.
fn closed_regions(id: Uuid, sketch: &Sketch) -> Vec<RegionRef> {
    modeling_module::profile::build_profile(id, sketch)
        .filled_regions()
        .into_iter()
        .map(|region| RegionRef {
            key: region.key.clone(),
            probe: region.probe,
            boundary: region.key.boundary.clone(),
            pattern: None,
        })
        .collect()
}

/// `prompt` naming the touch word for a finger.
fn tap(prompt: &str) -> String {
    icara::pointer::tap_word(prompt).into_owned()
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The name of an armed sketch tool, as its button or variant reads.
fn tool_name(tool: SketchTool) -> &'static str {
    crate::part::draw_tools::FAMILIES
        .iter()
        .flatten()
        .find(|variant| variant.tool == tool)
        .map_or(
            match tool {
                SketchTool::Line => "Line",
                SketchTool::Slot => "Slot",
                SketchTool::Trim => "Trim",
                SketchTool::Extend => "Extend",
                SketchTool::Project => "Project",
                _ => "Select",
            },
            |variant| variant.name,
        )
}

const fn plane_name(plane: Plane) -> &'static str {
    match plane {
        Plane::XY => "XY",
        Plane::XZ => "XZ",
        Plane::YZ => "YZ",
    }
}

/// The name of a sketch's selection and its candidates, Finish and extrude only while no step is `used` to build from it.
#[allow(clippy::too_many_lines)]
fn sketch_candidates(
    sketch: &Sketch,
    selection: &[SketchPick],
    used: bool,
) -> (String, Vec<Candidate>) {
    use ConstraintKind as K;
    if selection.is_empty() {
        let solved = solve_sketch(sketch, None);
        let label = match (solved.status, solved.state) {
            _ if sketch.points.is_empty() && sketch.entities.is_empty() => "Empty sketch".into(),
            (SolveStatus::Converged, Some(ConstraintState::UnderConstrained { dof })) => {
                crate::part::sketch_dialog::not_fully_defined(dof)
            }
            (SolveStatus::Converged, Some(ConstraintState::FullyConstrained)) => {
                "Fully defined".into()
            }
            _ => "Over defined".into(),
        };
        let closed = !used
            && !modeling_module::profile::build_profile(Uuid::nil(), sketch)
                .regions
                .is_empty();
        let candidates = [
            closed.then_some(Candidate::FinishAndExtrude),
            Some(Candidate::Finish),
        ];
        return (label, candidates.into_iter().flatten().collect());
    }
    let mut lines = Vec::new();
    let (mut circles, mut arcs, mut points) = (0, 0, 0);
    for pick in selection {
        match pick {
            SketchPick::Point(_) => points += 1,
            SketchPick::Entity(id) => match sketch.entity(*id) {
                Some(SketchEntity::Line { start, end }) => lines.push((start, end)),
                Some(SketchEntity::Circle { .. }) => circles += 1,
                Some(SketchEntity::Arc { .. }) => arcs += 1,
                _ => {}
            },
        }
    }
    let count = |n: usize, one: &str, many: &str| {
        (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
    };
    let parts: Vec<String> = [
        count(points, "point", "points"),
        count(lines.len(), "line", "lines"),
        count(circles, "circle", "circles"),
        count(arcs, "arc", "arcs"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let label = match parts.as_slice() {
        [] => format!("{} selected", selection.len()),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    let candidates = match (points, lines.as_slice(), circles + arcs) {
        (0, [a, b], 0) => {
            let direction = |(start, end): &(Uuid, Uuid)| {
                let (p, q) = (sketch.point_position(*start)?, sketch.point_position(*end)?);
                Some((q.x - p.x, q.y - p.y))
            };
            let angle = direction(a).zip(direction(b)).map_or(45.0, |(u, v)| {
                let degrees =
                    u.0.mul_add(v.1, -u.1 * v.0)
                        .abs()
                        .atan2(u.0.mul_add(v.0, u.1 * v.1))
                        .to_degrees();
                degrees.min(180.0 - degrees)
            });
            let (first, last) = if angle >= 90.0 - NEAR_DEGREES {
                (
                    Candidate::Constraint(K::Perpendicular, "Perpendicular"),
                    K::Parallel,
                )
            } else if angle <= NEAR_DEGREES {
                (
                    Candidate::Constraint(K::Parallel, "Parallel"),
                    K::Perpendicular,
                )
            } else if angle >= 45.0 {
                (
                    Candidate::Constraint(K::Dimension, "Angle"),
                    K::Perpendicular,
                )
            } else {
                (Candidate::Constraint(K::Dimension, "Angle"), K::Parallel)
            };
            vec![
                first,
                Candidate::Constraint(K::Equal, "Equal"),
                Candidate::Constraint(last, constrain::name(last)),
            ]
        }
        (0, [], 2) => vec![
            Candidate::Constraint(K::Concentric, "Concentric"),
            Candidate::Constraint(K::Equal, "Equal"),
            Candidate::Constraint(K::Dimension, "Distance"),
        ],
        (1, [_], 0) => vec![
            Candidate::Constraint(K::Coincident, "Coincident"),
            Candidate::Constraint(K::Midpoint, "Midpoint"),
            Candidate::Constraint(K::Dimension, "Distance"),
        ],
        _ => Vec::new(),
    };
    (label, candidates)
}

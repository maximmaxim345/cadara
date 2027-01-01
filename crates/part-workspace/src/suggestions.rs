//! The suggestion bar: the first actions of a fixed list per kind of selection that the selection fills.

use crate::constraint_tool::constraint_icon;
use crate::design_panel::{has_eye, StepMessage};
use crate::export::ExportMessage;
use crate::flat_pattern::FlatMessage;
use crate::material_dialog::MaterialMessage;
use crate::params::DraftMessage;
use crate::parts_panel::PanelMessage;
use crate::row_selection::RowSelection;
use crate::selection::{describe, pick_snapshot, PickField, PickSnapshot, Preselection};
use crate::sketch::SketchMessage;
use crate::sketch_fillets::FilletMessage;
use crate::sketch_patterns::{pattern_symbol, PatternMessage};
use crate::sketch_polygons::PolygonMessage;
use crate::sketch_texts::TextMessage;
use crate::step_kind::{step_icon, step_kind, StepKind};
use crate::tool_fit::ToolFit;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use icara::suggestion_bar::{PickChip, PickState};
use icara::Icon;
use modeling_module::body::{BodyId, PartId};
use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::pattern::AxisRef;
use modeling_module::operation::sketch::{
    axis_line, Plane, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPlane, ORIGIN,
    X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_commit::{add_constraints, solve_edit, Adding};
use modeling_module::operation::sketch_fillet::CornerShape;
use modeling_module::operation::sketch_pattern::PatternKind;
use modeling_module::operation::sketch_polygon::PolygonPart;
use modeling_module::operation::sketch_solve;
use modeling_module::operation::sketch_spline::held_by_arms;
use modeling_module::operation::ModelingOperation;
use modeling_module::operation::Operation;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::profile::RegionRef;
use modeling_module::session_data::SketchTool;
use modeling_module::session_data::{ConstraintKind, Rollback, SessionChange};
use modeling_module::tool::datum::DatumType;
use modeling_module::tool::last_sizes::StartSizes;
use modeling_module::tool::sketch_names::element_name;
use modeling_module::tool::sketch_pattern::type_of;
use modeling_module::tool::{extrude, move_body, pattern, revolve, sweep};
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::constrain::{self, Fit};
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::sketch_mode::{entity_strokes, SketchPick};
use modeling_workspace::viewport::state::{ModelingViewportState, PointPick, SelectedPick};
use occara::shape::Shape;
use sketch_solver::{ConstraintState, SolveStatus};
use std::sync::{Arc, Weak};
use uuid::Uuid;
use workspace::{Read, Suggestion, SuggestionBar};

const FINISH_AND_EXTRUDE: &str = "Finish and extrude";
/// The bar's label in a part without steps.
const EMPTY_PART: &str = "Empty part";
const NOTHING_SELECTED: &str = "Nothing selected";

/// Degrees from parallel or perpendicular within which two lines suggest that constraint first.
const NEAR_DEGREES: f64 = 10.0;

/// Whether a step of `kind` adds or removes material a pattern copies.
const fn makes_features(kind: StepKind) -> bool {
    matches!(
        kind,
        StepKind::Extrude
            | StepKind::Revolve
            | StepKind::Sweep
            | StepKind::Loft
            | StepKind::Coil
            | StepKind::Hole
            | StepKind::Fillet
            | StepKind::Chamfer
            | StepKind::Pattern
    )
}

/// What a new step takes besides the selection, applied before the selection fills it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preset {
    /// A circular pattern, so a circular edge becomes its axis.
    Circular,
    /// A mirror pattern, so a plane becomes its mirror plane.
    Mirror,
    /// A sweep of a round profile, which needs only a path.
    Round,
    /// A revolve of `sketch` about its `line`.
    RevolveAbout { sketch: Uuid, line: Uuid },
    /// An extrude of `regions` of `sketch`.
    Regions {
        sketch: Uuid,
        regions: Vec<RegionRef>,
    },
    /// A datum of the type, which its picks don't change.
    Datum(DatumType),
    /// A move that aligns, so faces and round edges become its From and To.
    Align,
}

impl Preset {
    /// Gives the new step `operation` what it takes. `model` is the one in view.
    pub fn apply(&self, operation: &mut ModelingOperation, sizes: &StartSizes, model: &BuiltModel) {
        match (self, operation) {
            (Self::Circular, ModelingOperation::Pattern(p)) => {
                *p = pattern::circular(p.source().clone());
            }
            (Self::Mirror, ModelingOperation::Pattern(p)) => {
                *p = pattern::mirrored(p.source().clone());
            }
            (Self::Round, ModelingOperation::Sweep(sweep)) => {
                sweep::set_round(sweep, true, sweep::round_profile(sizes));
            }
            (Self::RevolveAbout { sketch, line }, ModelingOperation::Revolve(revolve)) => {
                revolve::take_regions(revolve, *sketch, revolve.regions.clone());
                let line = AxisRef::SketchLine {
                    sketch: *sketch,
                    entity: *line,
                };
                revolve::take_axis(revolve, line, model);
            }
            (Self::Regions { sketch, regions }, ModelingOperation::Extrude(extrude)) => {
                let regions = RegionSelection::Regions(regions.clone());
                extrude::take_regions(extrude, *sketch, regions);
            }
            (Self::Datum(kind), ModelingOperation::Datum(datum))
                if DatumType::of(&datum.kind) != *kind =>
            {
                datum.kind = kind.start();
            }
            (Self::Align, ModelingOperation::Move(m)) => {
                move_body::set_aligned(m, true);
            }
            _ => {}
        }
    }
}

/// A suggestion that is more than an existing message.
#[derive(Debug, Clone)]
pub enum Suggest {
    /// A new sketch on an origin plane or a datum.
    SketchOn(SketchPlane),
    /// A new step of the kind with the preset.
    Step(StepKind, Preset),
    /// Finishes the sketch and extrudes all its regions.
    FinishAndExtrude,
    /// Edits the step and picks its failed input again.
    Repair(Uuid),
    /// Drops the open draft and edits the sketch.
    EditSketch(Uuid),
    /// Measures the selected faces and edges.
    Measure,
    /// Ends the armed tool the way Esc does.
    Done,
    /// A new datum plane on an origin plane or a datum.
    DatumOn(SketchPlane),
    /// Applies the constraint to the sketch selection with one more pick.
    Constrain(ConstraintKind, SketchPick),
}

/// One entry of a selection's list, shown when the selection fills it.
enum Candidate {
    Tool(StepKind, &'static str),
    /// A tool that opens with its inputs to pick, shown unless the document lacks what it needs.
    Start(StepKind, &'static str),
    /// A plain action, always shown.
    Action(String, Icon, Message),
    /// An action the selection can't take now, greyed in its place, with why as its tip.
    Greyed(String, Icon, Option<&'static str>),
    /// A constraint on the selection and one more pick.
    ConstraintWith(ConstraintKind, &'static str, SketchPick),
    Preset(StepKind, Preset, &'static str, Icon),
    Measure,
    /// A comment on the picked face or edge.
    Comment,
    Hide(BodyId),
    Edit(Uuid, &'static str, Icon),
    Repair(Uuid),
    Finish,
    FinishAndExtrude,
    Constraint(ConstraintKind, String),
}

/// The suggestions for the current document, selection and input device.
#[derive(Debug, Default)]
pub struct SuggestionCache {
    view: Weak<project::ProjectView>,
    model: Option<Weak<BuiltModel>>,
    key: Option<SuggestionKey>,
    bar: Option<SuggestionBar<Message>>,
    /// The actions offered once nothing is selected, `None` until a lesson asks for them.
    deselected: Option<Vec<String>>,
}

type SuggestionKey = (
    PickSnapshot,
    Vec<SketchPick>,
    Option<BodyId>,
    RowSelection,
    bool,
    Option<PlaneCandidate>,
    bool,
    bool,
    Option<Uuid>,
    bool,
    texts::Language,
    bool,
);

impl PartWorkspace {
    /// What is kept for the document and selection on screen.
    fn cached(
        &self,
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
    ) -> std::cell::RefMut<'_, SuggestionCache> {
        let model = Self::shown_model(cx).map(|m| Arc::downgrade(&m));
        let key = (
            pick_snapshot(state),
            state.tools.sketch_selection.clone(),
            self.body_selected.clone(),
            self.rows.clone(),
            self.open_outline(cx).is_some(),
            state.inbox.held_plane.clone(),
            state.tools.show_free,
            self.dimension_unreadable(cx),
            state.outbox.closed_sketch,
            cx.layout.chip.is_some(),
            texts::language(),
            icara::pointer::words_for_finger(),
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
                bar: Some(self.bar(cx, state)),
                deselected: None,
            };
        }
        cache
    }

    /// The labels of the actions the bar offers once nothing is selected, empty while nothing is.
    pub(crate) fn deselected_actions(&self, cx: &ViewCx<'_>) -> Vec<String> {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return Vec::new();
        };
        if !self.bar_shown(cx) || self.armed(cx, &state).is_some() {
            return Vec::new();
        }
        let mut cache = self.cached(cx, &state);
        cache
            .deselected
            .get_or_insert_with(|| self.unselected_labels(cx, &state))
            .clone()
    }

    /// Whether anything is selected that the bar's candidates act on.
    fn selects(&self, cx: &ViewCx<'_>, state: &ModelingViewportState) -> bool {
        if Self::active_sketch(cx).is_some() {
            return !state.tools.sketch_selection.is_empty();
        }
        pick_snapshot(state) != PickSnapshot::default()
            || self.body_selected.is_some()
            || !self.rows.ids(&Self::steps(cx)).is_empty()
            || self.selected_plane(cx, state).is_some()
    }

    fn unselected_labels(&self, cx: &ViewCx<'_>, state: &ModelingViewportState) -> Vec<String> {
        if !self.selects(cx, state) {
            return Vec::new();
        }
        let candidates = Self::active_sketch(cx).map_or_else(
            || Self::idle_part(cx).1,
            |(id, sketch)| {
                let idle = IdleSketch {
                    draws: false,
                    ..Self::idle_sketch(cx, state, id)
                };
                sketch_candidates(&sketch, || self.definition(&sketch), &[], idle).1
            },
        );
        let fits = self.tool_fits(cx);
        let preselection = Preselection::of(state, self.body_selected.clone());
        candidates
            .into_iter()
            .filter_map(|candidate| Self::suggestion(cx, candidate, &preselection, &fits))
            .filter(|suggestion| suggestion.message.is_some())
            .map(|suggestion| suggestion.label)
            .collect()
    }

    fn idle_sketch(cx: &ViewCx<'_>, state: &ModelingViewportState, id: Uuid) -> IdleSketch {
        IdleSketch {
            closed: (!Self::sketch_used(cx, id)).then(|| state.outbox.closed_sketch == Some(id)),
            free_shown: state.tools.show_free,
            draws: cx.layout.chip.is_none(),
        }
    }

    /// Whether a step builds from the sketch `id`, or the sketch is suppressed.
    pub(crate) fn sketch_used(cx: &ViewCx<'_>, id: Uuid) -> bool {
        Self::steps(cx).iter().any(|s| {
            (s.id == id && s.suppressed)
                || (!s.suppressed && s.operation.referenced_steps().contains(&id))
        })
    }

    /// The selection's name and the actions the suggestion bar offers, no bar while a dialog, Measure or Export is open.
    pub(crate) fn suggestion_bar(&self, cx: &ViewCx<'_>) -> Option<SuggestionBar<Message>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        if !self.bar_shown(cx) {
            return None;
        }
        let mut bar = self.cached(cx, &state).bar.clone()?;
        if let Some((label, detail, done, picks)) = self.armed(cx, &state) {
            bar.label = label;
            bar.detail = detail;
            bar.done = Some(done);
            bar.picks = picks;
            bar.suggestions.clear();
            bar.suggestions.extend(self.whole_document_suggestion());
        }
        bar.busy = state.view.dragging
            || state.tools.tool_drag
            || state.tools.value_drag.is_some()
            || state.tools.manipulator_drag.is_some()
            || state.tools.point_drag.is_some()
            || state.tools.curve_drag.is_some()
            || state.tools.dimension_drag.is_some();
        Some(bar)
    }

    /// Whether the bar shows: no step dialog, sketch pattern dialog, Export, Section, Measure, Interference or comment sheet is open.
    pub(crate) fn bar_shown(&self, cx: &ViewCx<'_>) -> bool {
        let dialog = if Self::session(cx).active_sketch.is_some() {
            Self::pattern_draft(cx).is_some()
                || Self::polygon_draft(cx).is_some()
                || Self::fillet_draft(cx).is_some()
                || Self::transform_draft(cx).is_some()
                || Self::text_draft(cx).is_some()
                || self.open_drawing().is_some()
        } else {
            Self::draft(cx)
                .is_some_and(|d| !matches!(d.item.operation, ModelingOperation::Sketch(_)))
        };
        !dialog
            && self.export.is_none()
            && !self.analysis.measuring()
            && !self.side_dialog_open()
            && self.flat_pattern.is_none()
            && !self.comment_sheet_shown(cx)
            && !self.interfering(cx)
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
        if self.comments.waiting().is_some() {
            return Some((
                "Comment".into(),
                Some(tap("Click a face or an edge")),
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
                let picks = &state.tools.constraint_picks;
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
            tool if Self::line_needs_direction(cx) => Some((
                tool_name(tool).into(),
                Some(tap("Click where the line goes")),
                done,
                Vec::new(),
            )),
            tool => Some((
                tool_name(tool).into(),
                modeling_workspace::viewport::sketch_mode::next_click(
                    tool,
                    state.tools.tool_state.pending.len(),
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
                describe(state, false).unwrap_or_else(|| NOTHING_SELECTED.into()),
                Vec::new(),
            )
        });
        let sketch = Self::draft(cx)
            .filter(|d| Some(d.item.id) == Self::session(cx).active_sketch)
            .filter(|_| state.tools.sketch_selection.is_empty());
        let (label, detail) = match sketch {
            Some(draft) => {
                let detail = self.open_outline_detail(cx).map_or(label, Into::into);
                (draft.item.name.clone(), Some(detail))
            }
            None if label == EMPTY_PART => (label, Some(tap("Click a plane, then Sketch"))),
            None if label == NOTHING_SELECTED && !Self::parts(cx).is_empty() => {
                (label, Some(tap("Click a face or an edge")))
            }
            None => {
                let size = self.selected_hole_size(cx, &label);
                (label, size)
            }
        };
        let preselection = Preselection::of(state, self.body_selected.clone());
        let fits = self.tool_fits(cx);
        let unreadable = self.dimension_unreadable(cx);
        let suggestions: Vec<_> = candidates
            .into_iter()
            .filter_map(|candidate| {
                let finish = matches!(candidate, Candidate::Finish | Candidate::FinishAndExtrude);
                let mut suggestion = Self::suggestion(cx, candidate, &preselection, &fits)?;
                if finish && unreadable {
                    suggestion.message = None;
                }
                Some(suggestion)
            })
            .collect();
        SuggestionBar {
            label,
            detail,
            suggestions,
            selected: self.selects(cx, state),
            done: None,
            picks: Vec::new(),
            busy: false,
        }
    }

    /// The thread or the screw size of the hole whose selected Design tree row the bar's `label` names.
    fn selected_hole_size(&self, cx: &ViewCx<'_>, label: &str) -> Option<String> {
        let step = Self::step(cx, self.selected_row(cx)?)?;
        match &step.operation {
            ModelingOperation::Hole(hole) if step.name == label => hole
                .thread
                .as_ref()
                .map(|thread| format!("{thread} thread"))
                .or_else(|| hole.size.as_ref().map(ToString::to_string)),
            _ => None,
        }
    }

    /// The name and candidates while no face, edge or region is picked.
    fn unpicked_candidates(
        &self,
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
    ) -> (String, Vec<Candidate>) {
        if let Some(body) = &self.body_selected {
            let label = Self::part_title(cx, &PartId::Body(body.clone()));
            return (
                label,
                vec![
                    Candidate::Tool(StepKind::Move, "Move"),
                    Candidate::Tool(StepKind::Pattern, "Pattern"),
                    Candidate::Action(
                        "Material and color".into(),
                        Icon::Material,
                        Message::Material(MaterialMessage::Open(Some(PartId::Body(body.clone())))),
                    ),
                    Candidate::Hide(body.clone()),
                    Candidate::Action(
                        "Flat pattern".into(),
                        Icon::FlatPattern,
                        Message::FlatPattern(FlatMessage::Open(body.clone())),
                    ),
                ],
            );
        }
        if let Some(row) = self
            .selected_row(cx)
            .and_then(|id| self.step_row_candidates(cx, state, id))
        {
            return row;
        }
        let rows = self.rows.ids(&Self::steps(cx)).len();
        if rows > 1 {
            return (format!("{rows} steps selected"), Vec::new());
        }
        if let Some(plane) = self.selected_plane(cx, state) {
            return (
                format!("{} plane", plane_name(plane)),
                vec![
                    Candidate::Action(
                        "Sketch on it".into(),
                        Icon::Sketch,
                        Message::Suggest(Suggest::SketchOn(SketchPlane::World(plane))),
                    ),
                    Candidate::Action(
                        "Datum".into(),
                        Icon::Datum,
                        Message::Suggest(Suggest::DatumOn(SketchPlane::World(plane))),
                    ),
                ],
            );
        }
        Self::idle_part(cx)
    }

    /// The name and candidates while nothing at all is selected: what the part can take next.
    fn idle_part(cx: &ViewCx<'_>) -> (String, Vec<Candidate>) {
        let start = |kind| Candidate::Start(kind, crate::step_kind::label(kind));
        let mut candidates = vec![start(StepKind::Sketch)];
        if Self::steps(cx).is_empty() {
            candidates.push(start(StepKind::Import));
            return (EMPTY_PART.into(), candidates);
        }
        if Self::parts(cx).is_empty() {
            candidates.extend([start(StepKind::Extrude), start(StepKind::Revolve)]);
        } else {
            candidates.extend([
                Candidate::Measure,
                Candidate::Action(
                    "Export".into(),
                    Icon::Export,
                    Message::Export(ExportMessage::Open(None)),
                ),
            ]);
        }
        (NOTHING_SELECTED.into(), candidates)
    }

    /// The selection's name and its list of candidates in order.
    fn candidates(
        &self,
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
    ) -> Option<(String, Vec<Candidate>)> {
        if let Some((id, sketch)) = Self::active_sketch(cx) {
            let (label, candidates) = sketch_candidates(
                &sketch,
                || self.definition(&sketch),
                &state.tools.sketch_selection,
                Self::idle_sketch(cx, state, id),
            );
            return Some((label, candidates));
        }
        let sketch_picks =
            !state.view.picked_curves.is_empty() || !state.view.picked_points.is_empty();
        let picked = !state.view.selected.is_empty()
            || !state.view.picked_regions.is_empty()
            || sketch_picks;
        if !state.view.selected_datums.is_empty() {
            return Some(Self::datum_candidates(cx, state, picked));
        }
        if !picked {
            return Some(self.unpicked_candidates(cx, state));
        }
        let label = describe(state, false)?;
        if !state.view.picked_regions.is_empty() {
            return Some((label, region_candidates(cx, state)));
        }
        if state.view.selected.is_empty() {
            return Some((label, curve_candidates(state)));
        }
        let faces: Vec<&SelectedPick> = state
            .view
            .selected
            .iter()
            .filter(|p| p.kind == SubshapeKind::Face)
            .collect();
        if let ([face], 1) = (faces.as_slice(), state.view.selected.len()) {
            if let Some(label) = Self::thread_label(cx, face.thread) {
                let edit = face
                    .thread
                    .map(|step| Candidate::Edit(step, "Edit thread", Icon::Thread));
                let candidates = [edit, Some(Candidate::Measure)];
                return Some((label, candidates.into_iter().flatten().collect()));
            }
        }
        let edges = state.view.selected.len() - faces.len();
        let measure = |n: usize| (n <= 2).then_some(Candidate::Measure);
        let fillet = Self::has_sharp_edge(cx, &faces)
            .then_some(Candidate::Tool(StepKind::Fillet, "Fillet edges"));
        let candidates: Vec<Option<Candidate>> = match (faces.len(), edges) {
            (1, 0) if faces[0].planar => {
                let rim = Self::rim_picked(cx, state);
                vec![
                    rim.then_some(Candidate::Tool(StepKind::Lid, "Lid")),
                    Some(Candidate::Tool(StepKind::Sketch, "Sketch on face")),
                    Some(Candidate::Tool(StepKind::Extrude, "Extrude")),
                    Some(Candidate::Tool(StepKind::Hole, "Hole")),
                    (!rim).then_some(Candidate::Tool(StepKind::Shell, "Shell, face open")),
                    Some(Candidate::Tool(StepKind::DeleteFace, "Delete face")),
                    Some(Candidate::Measure),
                    Some(Candidate::Comment),
                    fillet,
                    Some(Candidate::Tool(StepKind::OffsetFace, "Offset face")),
                    Some(Candidate::Tool(StepKind::MoveFace, "Move face")),
                    Some(export_dxf()),
                ]
            }
            (n, 0) if faces.iter().all(|f| f.planar) => vec![
                (n == 2).then_some(Candidate::Measure),
                Some(Candidate::Tool(StepKind::Extrude, "Extrude")),
                Some(Candidate::Tool(StepKind::Shell, "Shell, faces open")),
                Some(Candidate::Tool(StepKind::DeleteFace, "Delete faces")),
                fillet,
            ],
            (n, 0) => round_face_candidates(n, fillet),
            (0, 1) if Self::circular_edge(cx, state) => vec![
                Some(Candidate::Tool(StepKind::Fillet, "Fillet")),
                Some(Candidate::Tool(StepKind::Chamfer, "Chamfer")),
                Some(Candidate::Preset(
                    StepKind::Pattern,
                    Preset::Circular,
                    "Circular pattern",
                    Icon::CircularPattern,
                )),
                Some(Candidate::Tool(StepKind::Hole, "Hole at center")),
                Some(Candidate::Measure),
                Some(Candidate::Comment),
            ],
            (f, e) => vec![
                Some(Candidate::Tool(StepKind::Fillet, "Fillet")),
                Some(Candidate::Tool(StepKind::Chamfer, "Chamfer")),
                (f + e == 1).then_some(Candidate::Comment),
                measure(f + e),
            ],
        };
        Some((label, candidates.into_iter().flatten().collect()))
    }

    /// One datum picked in the view offers what takes a plane, with faces Mirror and with one other pick Measure.
    fn datum_candidates(
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
        others: bool,
    ) -> (String, Vec<Candidate>) {
        let label = || describe(state, false).unwrap_or_default();
        let ([datum], false) = (state.view.selected_datums.as_slice(), others) else {
            // Measure and Mirror take no sketch regions, curves or points.
            let model_only = state.view.picked_regions.is_empty()
                && state.view.picked_curves.is_empty()
                && state.view.picked_points.is_empty();
            let pair =
                model_only && state.view.selected.len() + state.view.selected_datums.len() == 2;
            // Faces of features and one plane mirror those features about it.
            let mirror = model_only
                && state.view.selected_datums.len() == 1
                && !state.view.selected.is_empty()
                && state
                    .view
                    .selected
                    .iter()
                    .all(|p| p.kind == SubshapeKind::Face);
            let candidates = [
                mirror.then_some(Candidate::Preset(
                    StepKind::Pattern,
                    Preset::Mirror,
                    "Mirror",
                    Icon::Mirror,
                )),
                pair.then_some(Candidate::Measure),
            ];
            return (label(), candidates.into_iter().flatten().collect());
        };
        let Some(step) = Self::step(cx, *datum) else {
            return (label(), Vec::new());
        };
        let plane = SketchPlane::Datum(*datum);
        let action = |label: &str, icon, message| Candidate::Action(label.into(), icon, message);
        (
            step.name,
            vec![
                action(
                    "Sketch on it",
                    Icon::Sketch,
                    Message::Suggest(Suggest::SketchOn(plane.clone())),
                ),
                action(
                    "Datum",
                    Icon::Datum,
                    Message::Suggest(Suggest::DatumOn(plane)),
                ),
                action(
                    "Section at it",
                    Icon::Section,
                    Message::Analysis(workspace_kit::analysis::AnalysisMessage::Section(
                        workspace_kit::analysis::SectionMessage::Toggle,
                    )),
                ),
                Candidate::Measure,
                action(
                    "Hide",
                    Icon::EyeHidden,
                    Message::Panel(PanelMessage::ToggleStepVisibility(*datum)),
                ),
                Candidate::Edit(*datum, "Edit", Icon::Datum),
            ],
        )
    }

    /// A step with a lost input offers its repair before the usual row actions.
    fn step_row_candidates(
        &self,
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
        id: Uuid,
    ) -> Option<(String, Vec<Candidate>)> {
        let step = Self::step(cx, id)?;
        let repair = state
            .outbox
            .step_errors
            .iter()
            .find(|e| e.step == id)
            .is_some_and(|error| self.failed_input(cx, &error.error, &step).is_some());
        let kind = step_kind(&step.operation);
        let steps = Self::steps(cx);
        let rollback = Self::session(cx).rollback;
        let cursor_below = rollback == Rollback::After(id)
            || (rollback == Rollback::End && steps.last().is_some_and(|s| s.id == id));
        let hidden = Self::session(cx).step_hidden(Self::persistent(cx).steps(), id);
        let action =
            |label: &str, icon, message| Some(Candidate::Action(label.into(), icon, message));
        let eye = (
            if hidden { "Show" } else { "Hide" },
            if hidden { Icon::Eye } else { Icon::EyeHidden },
        );
        let sketch_on = self
            .selected_datum(cx)
            .filter(|datum| *datum == id)
            .map(|datum| {
                Candidate::Action(
                    "Sketch on it".into(),
                    Icon::Sketch,
                    Message::Suggest(Suggest::SketchOn(SketchPlane::Datum(datum))),
                )
            });
        let pattern = (makes_features(kind) && !repair).then(|| {
            let (label, icon) = ("Pattern".into(), step_icon(StepKind::Pattern));
            if Self::model_in_view(cx).face_of_step(id).is_some() {
                let message = Message::Draft(DraftMessage::AddStep(StepKind::Pattern));
                Candidate::Action(label, icon, message)
            } else {
                Candidate::Greyed(label, icon, None)
            }
        });
        Some((
            step.name,
            [
                repair.then_some(Candidate::Repair(id)),
                sketch_on,
                Some(Candidate::Edit(id, "Edit", step_icon(kind))),
                pattern,
                if !has_eye(kind) {
                    None
                } else if step.suppressed {
                    Some(Candidate::Greyed(eye.0.into(), eye.1, None))
                } else {
                    action(
                        eye.0,
                        eye.1,
                        Message::Panel(PanelMessage::ToggleStepVisibility(id)),
                    )
                },
                action(
                    if step.suppressed {
                        "Unsuppress"
                    } else {
                        "Suppress"
                    },
                    if step.suppressed {
                        Icon::Check
                    } else {
                        Icon::Close
                    },
                    Message::Step(StepMessage::Suppress(vec![id], !step.suppressed)),
                ),
                if !cursor_below {
                    action(
                        "Roll back to here",
                        Icon::Back,
                        Message::Step(StepMessage::SetRollback(Rollback::After(id))),
                    )
                } else if rollback == Rollback::End {
                    Some(Candidate::Greyed(
                        "Roll back to here".into(),
                        Icon::Back,
                        None,
                    ))
                } else {
                    action(
                        "Roll to end",
                        Icon::Forward,
                        Message::Step(StepMessage::SetRollback(Rollback::End)),
                    )
                },
                action(
                    "Delete",
                    Icon::Delete,
                    Message::Step(StepMessage::DeleteStep),
                ),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ))
    }

    /// The origin plane picked in the view of an empty part.
    pub(crate) fn selected_plane(
        &self,
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
    ) -> Option<Plane> {
        match &state.inbox.held_plane {
            Some(PlaneCandidate::World(plane))
                if self.origin_planes && self.plane_pick.is_none() && Self::draft(cx).is_none() =>
            {
                Some(*plane)
            }
            _ => None,
        }
    }

    /// Whether the only selected pick is a circular edge.
    fn circular_edge(cx: &ViewCx<'_>, state: &ModelingViewportState) -> bool {
        let (Some(model), Some(pick), 1) = (
            Self::shown_model(cx),
            state.view.selected.first(),
            state.view.selected.len(),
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

    /// Whether the first selected pick is a face around openings that cover most of its outline.
    fn rim_picked(cx: &ViewCx<'_>, state: &ModelingViewportState) -> bool {
        let (Some(model), Some(pick)) = (Self::shown_model(cx), state.view.selected.first()) else {
            return false;
        };
        let face = model.shape.faces().find(|face| {
            model.names.live_of(&Shape::from_face(face)) == Some((&pick.name, pick.fingerprint))
        });
        face.filter(occara::shape::Face::has_holes)
            .and_then(|face| {
                let outline = face.outer_wire()?.face().ok()?;
                Some(face.area()? < outline.area()? / 2.0)
            })
            .unwrap_or_default()
    }

    /// Whether one of `faces` has an edge with a corner to round.
    fn has_sharp_edge(cx: &ViewCx<'_>, faces: &[&SelectedPick]) -> bool {
        let Some(model) = Self::shown_model(cx) else {
            return false;
        };
        let faces: Vec<_> = faces.iter().map(|face| face.fingerprint).collect();
        model
            .face_boundary_edges(&faces)
            .iter()
            .flatten()
            .filter_map(|edge| model.names.resolve_single(edge)?.as_edge())
            .any(|edge| !model.shape.is_smooth_edge(&edge))
    }

    /// `Some` when `kind` on the sketch selection, with `extra` picked after it, takes freedom.
    fn takes_freedom(
        cx: &ViewCx<'_>,
        kind: ConstraintKind,
        extra: Option<SketchPick>,
    ) -> Option<()> {
        let (_, sketch) = Self::active_sketch(cx)?;
        let (mut selection, _) = Self::sketch_picks(cx);
        selection.extend(extra);
        takes_freedom(kind, &sketch, &selection).then_some(())
    }

    #[allow(clippy::too_many_lines, reason = "one arm for each kind of candidate")]
    fn suggestion(
        cx: &ViewCx<'_>,
        candidate: Candidate,
        preselection: &Preselection,
        fits: &[(StepKind, ToolFit)],
    ) -> Option<Suggestion<Message>> {
        let fit = |kind| fits.iter().find(|(k, _)| *k == kind).map(|(_, fit)| fit);
        let needs_complete = matches!(candidate, Candidate::Tool(..));
        let (label, icon, message) = match candidate {
            Candidate::Tool(kind, label) | Candidate::Start(kind, label) => {
                let fits = if needs_complete {
                    matches!(fit(kind), Some(ToolFit::Complete { .. }))
                } else {
                    !matches!(fit(kind), Some(ToolFit::Invalid(_)))
                };
                if !fits {
                    return None;
                }
                (
                    label.to_string(),
                    step_icon(kind),
                    Message::Draft(DraftMessage::AddStep(kind)),
                )
            }
            Candidate::Action(label, icon, message) => (label, icon, message),
            Candidate::Greyed(label, icon, reason) => {
                return Some(Suggestion {
                    label,
                    icon,
                    message: None,
                    reason: reason.map(Into::into),
                })
            }
            Candidate::ConstraintWith(kind, label, extra) => {
                Self::takes_freedom(cx, kind, Some(extra))?;
                (
                    label.to_string(),
                    constraint_icon(kind),
                    Message::Suggest(Suggest::Constrain(kind, extra)),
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
            Candidate::Comment => (
                "Comment".into(),
                Icon::Comment,
                Message::Comment(workspace_kit::comments::CommentMessage::Tool),
            ),
            Candidate::Hide(body) => {
                let part = PartId::Body(body);
                let hidden = Self::part_hidden(cx, &part);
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
            Candidate::Finish => (
                "Finish".into(),
                Icon::Check,
                Message::Step(StepMessage::AcceptStep),
            ),
            Candidate::FinishAndExtrude => (
                FINISH_AND_EXTRUDE.into(),
                Icon::Extrude,
                Message::Suggest(Suggest::FinishAndExtrude),
            ),
            Candidate::Constraint(kind, label) => {
                Self::takes_freedom(cx, kind, None)?;
                (
                    label,
                    constraint_icon(kind),
                    Message::Constraint(
                        crate::constraint_tool::ConstraintMessage::ConstraintButton(kind),
                    ),
                )
            }
        };
        Some(Suggestion {
            label,
            icon,
            message: Some(message),
            reason: None,
        })
    }

    /// Runs a suggestion of the bar.
    pub(crate) fn suggest(&mut self, cx: &mut Cx<'_>, suggest: Suggest) -> iced::Task<Message> {
        match suggest {
            Suggest::SketchOn(plane) => {
                self.update_params(cx, &DraftMessage::AddStep(StepKind::Sketch));
                self.update_params(cx, &DraftMessage::SetPlane(plane));
            }
            Suggest::Step(kind, preset) => self.add_step(cx, kind, Some(&preset)),
            Suggest::Done if Self::end_line_chain(&cx.read()) => {
                Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
            }
            Suggest::Done => {
                self.escape_key(cx);
            }
            Suggest::DatumOn(plane) => {
                self.update_params(cx, &DraftMessage::AddStep(StepKind::Datum));
                self.set_plane_field(cx, PickField::Plane, plane);
            }
            Suggest::Constrain(kind, extra) => {
                cx.viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.tools.sketch_selection.push(extra);
                    });
                self.press_constraint(cx, kind);
            }
            Suggest::Measure => {
                self.update_analysis(
                    &cx.read(),
                    workspace_kit::analysis::AnalysisMessage::ToggleMeasure,
                );
            }
            Suggest::FinishAndExtrude => {
                let Some((sketch, shown)) = Self::active_sketch(&cx.read()) else {
                    return iced::Task::none();
                };
                let regions = closed_regions(sketch, &shown, &**cx.view);
                if regions.is_empty() {
                    self.notify("The sketch encloses no region to extrude".into());
                    return iced::Task::none();
                }
                let task = self.handle(cx, Message::Step(StepMessage::AcceptStep));
                if Self::session(&cx.read()).active_sketch.is_none() {
                    self.add_step(
                        cx,
                        StepKind::Extrude,
                        Some(&Preset::Regions { sketch, regions }),
                    );
                }
                return task;
            }
            Suggest::EditSketch(id) => {
                self.cancel_keeping(cx);
                return self.update_tree(cx, &StepMessage::EditStep(id));
            }
            Suggest::Repair(id) => {
                let task = self.update_tree(cx, &StepMessage::EditStep(id));
                let read = cx.read();
                let repair = Self::step(&read, id).and_then(|step| {
                    let state = read
                        .viewport
                        .state
                        .plugin_state::<ModelingViewportState>()?;
                    let error = state.outbox.step_errors.iter().find(|e| e.step == id)?;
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

/// The angle between two lines, at most 90 degrees, 45 when one has no direction.
fn degrees_between(sketch: &Sketch, a: (Uuid, Uuid), b: (Uuid, Uuid)) -> f64 {
    let direction = |(start, end): (Uuid, Uuid)| {
        let (p, q) = (sketch.point_position(start)?, sketch.point_position(end)?);
        Some((q.x - p.x, q.y - p.y))
    };
    direction(a).zip(direction(b)).map_or(45.0, |(u, v)| {
        let degrees =
            u.0.mul_add(v.1, -u.1 * v.0)
                .abs()
                .atan2(u.0.mul_add(v.0, u.1 * v.1))
                .to_degrees();
        degrees.min(180.0 - degrees)
    })
}

/// Whether the middles of two nearly parallel lines lie about along them, not beside each other.
fn in_line(sketch: &Sketch, a: (Uuid, Uuid), b: (Uuid, Uuid)) -> bool {
    let ends = |(start, end)| Some((sketch.point_position(start)?, sketch.point_position(end)?));
    let Some(((a0, a1), (b0, b1))) = ends(a).zip(ends(b)) else {
        return false;
    };
    let (along_x, along_y) = (a1.x - a0.x, a1.y - a0.y);
    let across_x = f64::midpoint(b0.x, b1.x) - f64::midpoint(a0.x, a1.x);
    let across_y = f64::midpoint(b0.y, b1.y) - f64::midpoint(a0.y, a1.y);
    let beside = along_x.mul_add(across_y, -(along_y * across_x)).abs();
    let ahead = along_x.mul_add(across_x, along_y * across_y).abs();
    beside <= ahead * NEAR_DEGREES.to_radians().tan()
}

/// Whether Collinear fits the selected lines `a` and `b`: they lie about in line, and it takes freedom without collapsing what joins them.
fn takes_collinear(
    sketch: &Sketch,
    selection: &[SketchPick],
    a: (Uuid, Uuid),
    b: (Uuid, Uuid),
) -> bool {
    let kind = ConstraintKind::Collinear;
    let Fit::Complete(constraints) = constrain::evaluate(kind, sketch, selection) else {
        return false;
    };
    if degrees_between(sketch, a, b) > NEAR_DEGREES
        || !in_line(sketch, a, b)
        || !constrains(sketch, constraints.clone())
    {
        return false;
    }
    let changes = constraints
        .into_iter()
        .map(|constraint| SketchChange::AddConstraint {
            id: Uuid::nil(),
            constraint,
        })
        .collect();
    solve_edit(sketch, None, changes, true).is_ok()
}

/// Whether `kind` on `selection` takes freedom, or for a dimension can still take more picks.
fn takes_freedom(kind: ConstraintKind, sketch: &Sketch, selection: &[SketchPick]) -> bool {
    match constrain::evaluate(kind, sketch, selection) {
        Fit::Complete(constraints) => constrains(sketch, constraints),
        Fit::Prefix => kind == ConstraintKind::Dimension,
        Fit::Invalid(_) => false,
    }
}

/// Fix for a selection with something to hold, Unfix once each of it has its own Fix.
fn fix_candidate(sketch: &Sketch, selection: &[SketchPick]) -> Option<Candidate> {
    let kind = ConstraintKind::Fix;
    let Fit::Complete(fixes) = constrain::evaluate(kind, sketch, selection) else {
        return None;
    };
    let label = match add_constraints(sketch, kind, fixes, None, false).ok()? {
        Adding::Releases(_) => "Unfix",
        Adding::Constrains { .. } | Adding::Keeps(_) => constrain::name(kind),
    };
    Some(Candidate::Action(
        label.into(),
        constraint_icon(kind),
        Message::Constraint(crate::constraint_tool::ConstraintMessage::ConstraintButton(
            kind,
        )),
    ))
}

/// Whether adding `constraints` takes freedom from `sketch` without contradicting it.
fn constrains(sketch: &Sketch, constraints: Vec<SketchConstraint>) -> bool {
    let (arms, constraints) = held_by_arms(sketch, constraints);
    let changes: Vec<SketchChange> = constraints
        .into_iter()
        .filter(|c| !sketch.has_equivalent(c))
        .map(|constraint| SketchChange::AddConstraint {
            id: Uuid::nil(),
            constraint,
        })
        .collect();
    if arms.is_empty() || changes.is_empty() {
        return !changes.is_empty() && sketch_solve::constrains(sketch, &changes);
    }
    let mut armed = sketch.clone();
    for change in arms {
        Operation::apply_change(&mut armed, change);
    }
    sketch_solve::constrains(&armed, &changes)
}

/// What `n` picked faces that are not all flat offer.
fn round_face_candidates(n: usize, fillet: Option<Candidate>) -> Vec<Option<Candidate>> {
    let by_count = |one, many| if n == 1 { one } else { many };
    let tool = |kind, label| Some(Candidate::Tool(kind, label));
    vec![
        (n == 2).then_some(Candidate::Measure),
        tool(StepKind::Thread, "Thread"),
        fillet,
        tool(
            StepKind::OffsetFace,
            by_count("Offset face", "Offset faces"),
        ),
        tool(StepKind::MoveFace, by_count("Move face", "Move faces")),
        tool(StepKind::Thicken, "Thicken"),
        tool(
            StepKind::DeleteFace,
            by_count("Delete face", "Delete faces"),
        ),
        tool(
            StepKind::Shell,
            by_count("Shell, face open", "Shell, faces open"),
        ),
        (n == 1).then_some(Candidate::Comment),
        (n == 1).then_some(Candidate::Measure),
    ]
}

/// Extrude, Revolve about a line of the sketch and Edit sketch for picked sketch regions.
fn region_candidates(cx: &ViewCx<'_>, state: &ModelingViewportState) -> Vec<Candidate> {
    let sketch = state.view.picked_regions.last().map(|(sketch, _)| *sketch);
    let one_sketch = state
        .view
        .picked_regions
        .iter()
        .all(|(id, _)| Some(*id) == sketch);
    let mut candidates = vec![Candidate::Tool(StepKind::Extrude, "Extrude")];
    if let (Some(sketch), true) = (sketch, one_sketch) {
        let line = PartWorkspace::step(cx, sketch).and_then(|step| match &step.operation {
            ModelingOperation::Sketch(shown) => revolve_line(shown, &**cx.view),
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
        candidates.push(export_dxf());
    }
    candidates
}

/// Hole and Edit sketch for picked sketch curves and points.
fn curve_candidates(state: &ModelingViewportState) -> Vec<Candidate> {
    let mut sketches = state
        .view
        .picked_curves
        .iter()
        .map(|(sketch, _)| Some(*sketch))
        .chain(state.view.picked_points.iter().map(|p| match p {
            PointPick::Sketch { sketch, .. } => Some(*sketch),
            PointPick::Face { .. } | PointPick::Model { .. } => None,
        }));
    let first = sketches.next().flatten();
    let mut candidates = vec![Candidate::Tool(StepKind::Hole, "Hole")];
    if let Some(sketch) = first.filter(|first| sketches.all(|s| s == Some(*first))) {
        candidates.push(Candidate::Edit(sketch, "Edit sketch", Icon::Sketch));
        candidates.push(export_dxf());
    }
    candidates
}

/// Export of the selected face or sketch as an outline.
fn export_dxf() -> Candidate {
    Candidate::Action(
        "Export DXF".into(),
        Icon::Export,
        Message::Export(ExportMessage::OpenDxf(None)),
    )
}

/// The first construction line of `sketch`, else its first line with the whole sketch on one side.
fn revolve_line(sketch: &Sketch, inputs: &dyn ProjectInputs) -> Option<Uuid> {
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
        .find(|(_, a, b)| one_side(sketch, *a, *b, inputs))
        .map(|(id, ..)| *id)
}

/// Whether every point and circle of `sketch` lies on one side of the line through `a` and `b`.
fn one_side(sketch: &Sketch, a: [f64; 2], b: [f64; 2], inputs: &dyn ProjectInputs) -> bool {
    let along = [b[0] - a[0], b[1] - a[1]];
    let length = along[0].hypot(along[1]);
    if length <= 1e-9 {
        return false;
    }
    let side = |p: [f64; 2]| along[0].mul_add(p[1] - a[1], -along[1] * (p[0] - a[0])) / length;
    let mut extents: Vec<(f64, f64)> = sketch
        .drawn_points()
        .map(|(_, p)| {
            let s = side([p.pos.x, p.pos.y]);
            (s, s)
        })
        .collect();
    for (id, entity) in &sketch.entities {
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
            SketchEntity::Ellipse { .. }
            | SketchEntity::EllipticalArc { .. }
            | SketchEntity::Spline { .. }
            | SketchEntity::Curve(_)
            | SketchEntity::Text(_) => {
                let sides = entity_strokes(sketch, *id, &[], &[], inputs)
                    .into_iter()
                    .flatten();
                extents.extend(sides.map(|p| {
                    let s = side([p.x, p.y]);
                    (s, s)
                }));
                continue;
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
fn closed_regions(id: Uuid, sketch: &Sketch, inputs: &dyn ProjectInputs) -> Vec<RegionRef> {
    let Some(profile) = modeling_module::profile::shown_profile(id, sketch, inputs) else {
        return Vec::new();
    };
    let mut picks: Vec<RegionRef> = Vec::new();
    for region in profile.drawn_filled_regions(sketch) {
        // Every letter of a text picks the whole text.
        let pick = profile.pick(region, region.probe);
        if picks.iter().all(|p| p.key != pick.key) {
            picks.push(pick);
        }
    }
    sketch.region_picks(id, picks)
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
    workspace_kit::ui::draw_variants::FAMILIES
        .iter()
        .flat_map(|family| family.iter())
        .find(|variant| variant.tool == tool)
        .map_or(
            match tool {
                SketchTool::Line => "Line",
                SketchTool::Slot => "Slot",
                SketchTool::Spline => "Spline",
                SketchTool::Text => "Text",
                SketchTool::Point => "Point",
                SketchTool::Trim => "Trim",
                SketchTool::Extend => "Extend",
                SketchTool::Project => "Project",
                _ => "Select",
            },
            |variant| (variant.name)(),
        )
}

const fn plane_name(plane: Plane) -> &'static str {
    match plane {
        Plane::XY => "XY",
        Plane::XZ => "XZ",
        Plane::YZ => "YZ",
    }
}

/// What the bar of a sketch goes by while nothing is selected.
#[derive(Debug, Clone, Copy)]
struct IdleSketch {
    /// It encloses something, `None` once a step builds from it.
    closed: Option<bool>,
    free_shown: bool,
    /// The bar offers the drawing tools while the sketch is empty. The strip of a phone has them already.
    draws: bool,
}

/// The tiles of a sketch without a selection, `free` while something can still move. Each keeps
/// its place while the sketch grows: Finish and extrude greys until something is closed, Hide
/// free stands where Show free was, and only the end of the row goes.
fn idle_candidates(sketch: &Sketch, free: bool, idle: IdleSketch) -> Vec<Candidate> {
    if sketch.points.is_empty() && sketch.entities.is_empty() {
        let tool = |label: &str, icon, tool| {
            Candidate::Action(
                label.into(),
                icon,
                Message::Sketch(SketchMessage::ToolButton(tool)),
            )
        };
        let mut tiles = Vec::new();
        if idle.draws {
            tiles.extend([
                tool("Line", Icon::Line, SketchTool::Line),
                tool("Rect", Icon::Rectangle, SketchTool::Rectangle),
                tool("Circle", Icon::Circle, SketchTool::Circle),
            ]);
        }
        tiles.push(Candidate::Finish);
        return tiles;
    }
    let extrude = idle.closed.map(|closed| {
        if closed {
            Candidate::FinishAndExtrude
        } else {
            let why = "Draw a closed shape to extrude first.";
            Candidate::Greyed(FINISH_AND_EXTRUDE.into(), Icon::Extrude, Some(why))
        }
    });
    let show_free = free.then(|| {
        let (label, icon) = if idle.free_shown {
            ("Hide free", Icon::EyeHidden)
        } else {
            ("Show free", Icon::Eye)
        };
        let message = Message::Sketch(SketchMessage::ToggleShowFree);
        Candidate::Action(label.into(), icon, message)
    });
    [extrude, Some(Candidate::Finish), show_free]
        .into_iter()
        .flatten()
        .collect()
}

/// The name of a sketch's selection and its candidates, with its `definition` and the tiles of [`idle_candidates`] while nothing is selected.
#[allow(clippy::too_many_lines)]
fn sketch_candidates(
    sketch: &Sketch,
    definition: impl FnOnce() -> (SolveStatus, Option<ConstraintState>),
    selection: &[SketchPick],
    idle: IdleSketch,
) -> (String, Vec<Candidate>) {
    use ConstraintKind as K;
    if selection.is_empty() {
        let (status, state) = definition();
        let label = match (status, state) {
            _ if sketch.points.is_empty() && sketch.entities.is_empty() => {
                "Draw a shape with Line, Rect or Circle".into()
            }
            (SolveStatus::Converged, Some(ConstraintState::UnderConstrained { dof })) => {
                crate::sketch_dialog::not_fully_defined(dof)
            }
            (SolveStatus::Converged, Some(ConstraintState::FullyConstrained)) => {
                crate::sketch_dialog::FULLY_DEFINED.into()
            }
            (SolveStatus::Converged, None) => "Solved".into(),
            (SolveStatus::TooLarge, _) => "Too large to solve".into(),
            _ => crate::sketch_dialog::CONFLICTING.into(),
        };
        let free = status == SolveStatus::Converged
            && matches!(state, Some(ConstraintState::UnderConstrained { .. }));
        return (label, idle_candidates(sketch, free, idle));
    }
    let mut lines = Vec::new();
    let (mut circles, mut arcs, mut points, mut axes) = (0, 0, 0, 0);
    let (mut ellipses, mut elliptical_arcs) = (0, 0);
    let (mut splines, mut spline_arms, mut bent, mut texts) = (0, 0, 0, 0);
    for pick in selection {
        match *pick {
            SketchPick::Point(id) if sketch.arm_of(id).is_some() => spline_arms += 1,
            SketchPick::Point(_) => points += 1,
            SketchPick::Entity(id) => match sketch.entity(id) {
                Some(SketchEntity::Line { start, end }) => {
                    axes += usize::from(axis_line(id).is_some());
                    lines.push((start, end));
                }
                Some(SketchEntity::Circle { .. }) => circles += 1,
                Some(SketchEntity::Arc { .. }) => arcs += 1,
                Some(SketchEntity::Ellipse { .. }) => ellipses += 1,
                Some(SketchEntity::EllipticalArc { .. }) => elliptical_arcs += 1,
                Some(SketchEntity::Spline { .. }) => splines += 1,
                Some(SketchEntity::Curve(_)) => bent += 1,
                Some(SketchEntity::Text(_)) => texts += 1,
                _ => {}
            },
        }
    }
    let count = |n: usize, one: &str, many: &str| {
        (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
    };
    let parts: Vec<String> = [
        count(points, "point", "points"),
        count(lines.len() - axes, "line", "lines"),
        count(axes, "axis", "axes"),
        count(circles, "circle", "circles"),
        count(arcs, "arc", "arcs"),
        count(ellipses, "ellipse", "ellipses"),
        count(elliptical_arcs, "elliptical arc", "elliptical arcs"),
        count(splines, "spline", "splines"),
        count(bent, "curve", "curves"),
        count(texts, "text", "texts"),
        count(spline_arms, "arm", "arms"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let label = match parts.as_slice() {
        [] => format!("{} selected", selection.len()),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    let copy_of = |pick: &SketchPick| {
        let (SketchPick::Point(id) | SketchPick::Entity(id)) = *pick;
        sketch.pattern_copy(id).map(|copy| copy.pattern)
    };
    let curves = selection.iter().any(|pick| {
        matches!(pick, SketchPick::Entity(id) if axis_line(*id).is_none() && sketch.entity(*id).is_some())
            && copy_of(pick).is_none()
    });
    let construction = curves.then(|| {
        Candidate::Action(
            "Construction".into(),
            Icon::Construction,
            Message::Sketch(SketchMessage::ToggleConstruction),
        )
    });
    let deletable = selection.iter().any(|pick| {
        copy_of(pick).is_none()
            && match *pick {
                SketchPick::Point(id) => id != ORIGIN,
                SketchPick::Entity(id) => axis_line(id).is_none(),
            }
    });
    let delete = deletable.then(|| {
        Candidate::Action(
            "Delete".into(),
            Icon::Delete,
            Message::Sketch(SketchMessage::DeleteSelection),
        )
    });
    let constraint = |kind, label: &str| Some(Candidate::Constraint(kind, label.into()));
    let rounds = circles + arcs + ellipses + elliptical_arcs;
    // Where nothing but a spline of three points or more uses it, deleting a point takes just it out.
    let removes = matches!(selection, [SketchPick::Point(id)] if copy_of(&selection[0]).is_none()
    && !sketch.splines_through(*id).is_empty()
    && sketch.entities.iter().all(|(_, e)| match e {
        SketchEntity::Spline { through, .. } => through.len() > 2 || !e.points().contains(id),
        _ => !e.points().contains(id),
    }));
    // An arm end is worked with as the point it is, a constraint takes it as its arm.
    let ends = points + spline_arms;
    let candidates: Vec<Option<Candidate>> = match (ends, lines.len(), rounds) {
        (0, 0, 0) if texts == 1 && splines + bent == 0 => {
            let own = match selection {
                [pick @ SketchPick::Entity(id)] if copy_of(pick).is_none() => Some(*id),
                _ => None,
            };
            vec![
                own.map(|selection_id| {
                    Candidate::Action(
                        "Edit text".into(),
                        Icon::Text,
                        Message::SketchText(TextMessage::Edit(selection_id)),
                    )
                }),
                construction,
                delete,
            ]
        }
        (0, 0, 0) if splines == 1 && bent + texts == 0 => {
            let own = matches!(selection, [pick] if copy_of(pick).is_none());
            vec![
                own.then(|| {
                    Candidate::Action(
                        "Add point".into(),
                        Icon::Point,
                        Message::Sketch(SketchMessage::AddSplinePoint),
                    )
                }),
                construction,
                delete,
            ]
        }
        (0, _, _)
            if splines + bent > 0 && splines + bent + lines.len() + rounds == selection.len() =>
        {
            vec![constraint(K::Tangent, "Tangent"), construction, delete]
        }
        (1, 0, 0) if points == 1 && splines + bent == 1 && selection.len() == 2 => vec![
            constraint(K::Coincident, "Coincident"),
            construction,
            delete,
        ],
        _ if splines + bent + texts > 0 => vec![construction, delete],
        (0 | 1, _, _) | (2, 0, 0) if spline_arms > 0 => vec![
            constraint(K::Horizontal, "Horizontal"),
            constraint(K::Vertical, "Vertical"),
            constraint(K::Parallel, "Parallel"),
            constraint(K::Tangent, "Tangent"),
            constraint(K::Dimension, "Dimension"),
            delete,
        ],
        (0, 1, 0) => {
            // A line already held horizontal or vertical would only collapse under the other.
            let free = [K::Horizontal, K::Vertical]
                .into_iter()
                .all(|kind| takes_freedom(kind, sketch, selection));
            vec![
                constraint(K::Dimension, "Dimension"),
                free.then_some(Candidate::Constraint(K::Horizontal, "Horizontal".into())),
                free.then_some(Candidate::Constraint(K::Vertical, "Vertical".into())),
                construction,
                delete,
            ]
        }
        (0, 0, 1) => vec![constraint(K::Dimension, "Dimension"), construction, delete],
        (1, 0, 0) => vec![
            removes.then(|| {
                Candidate::Action(
                    "Remove point".into(),
                    Icon::Delete,
                    Message::Sketch(SketchMessage::DeleteSelection),
                )
            }),
            Some(Candidate::ConstraintWith(
                K::Coincident,
                "Coincident with origin",
                SketchPick::Point(ORIGIN),
            )),
            constraint(K::Dimension, "Dimension"),
            delete.filter(|_| !removes),
        ],
        (2, 0, 0) => vec![
            constraint(K::Coincident, "Coincident"),
            constraint(K::Horizontal, "Horizontal"),
            constraint(K::Vertical, "Vertical"),
            constraint(K::Dimension, "Distance"),
            Some(Candidate::ConstraintWith(
                K::Symmetric,
                "Symmetric about Y",
                SketchPick::Entity(Y_AXIS),
            )),
            Some(Candidate::ConstraintWith(
                K::Symmetric,
                "Symmetric about X",
                SketchPick::Entity(X_AXIS),
            )),
            delete,
        ],
        (3, 0, 0) => {
            let between = selection
                .last()
                .map_or_else(String::new, |pick| match *pick {
                    SketchPick::Point(id) if id == ORIGIN => "origin".into(),
                    pick => element_name(sketch, pick),
                });
            vec![
                constraint(K::Midpoint, &format!("Midpoint at {between}")),
                delete,
            ]
        }
        (2, 1, 0) => vec![constraint(K::Symmetric, "Symmetric"), construction, delete],
        // Delete before Construction, so three tiles still hold it once Parallel takes no freedom.
        (0, 2, 0) if takes_collinear(sketch, selection, lines[0], lines[1]) => vec![
            constraint(K::Collinear, "Collinear"),
            constraint(K::Equal, "Equal"),
            constraint(K::Parallel, "Parallel"),
            delete,
            construction,
        ],
        (0, 2, 0) => {
            let [a, b] = [lines[0], lines[1]];
            let angle = degrees_between(sketch, a, b);
            let (first, last) = if angle >= 90.0 - NEAR_DEGREES {
                (
                    Candidate::Constraint(K::Perpendicular, "Perpendicular".into()),
                    K::Parallel,
                )
            } else if angle <= NEAR_DEGREES {
                (
                    Candidate::Constraint(K::Parallel, "Parallel".into()),
                    K::Perpendicular,
                )
            } else if angle >= 45.0 {
                (
                    Candidate::Constraint(K::Dimension, "Angle".into()),
                    K::Perpendicular,
                )
            } else {
                (
                    Candidate::Constraint(K::Dimension, "Angle".into()),
                    K::Parallel,
                )
            };
            vec![
                Some(first),
                constraint(K::Equal, "Equal"),
                constraint(last, constrain::name(last)),
                construction,
                delete,
            ]
        }
        (0, n, 0) if n >= 3 => vec![
            (n == 3).then_some(Candidate::Constraint(K::Symmetric, "Symmetric".into())),
            constraint(K::Equal, "Equal"),
            construction,
            constraint(K::Dimension, "Dimension"),
            delete,
        ],
        (0, 1, 1) => vec![
            constraint(K::Tangent, "Tangent"),
            constraint(K::Dimension, "Distance"),
            construction,
            delete,
        ],
        (0, 0, 2) => vec![
            constraint(K::Concentric, "Concentric"),
            constraint(K::Equal, "Equal"),
            constraint(K::Dimension, "Distance"),
            construction,
            delete,
        ],
        (1, 1, 0) => vec![
            constraint(K::Coincident, "Coincident"),
            constraint(K::Midpoint, "Midpoint"),
            constraint(K::Dimension, "Distance"),
            construction,
            delete,
        ],
        _ => vec![construction, delete],
    };
    let mut polygons = selection.iter().filter_map(|pick| {
        let id = match *pick {
            SketchPick::Point(id) | SketchPick::Entity(id) => id,
        };
        match sketch.polygon_of(id)? {
            (_, PolygonPart::Center) => None,
            (polygon, _) => Some(polygon),
        }
    });
    let edit = polygons
        .next()
        .filter(|first| polygons.all(|p| p == *first))
        .map(|polygon| {
            Candidate::Action(
                "Edit polygon".into(),
                Icon::Polygon,
                Message::SketchPolygon(PolygonMessage::Edit(polygon)),
            )
        });
    let mut fillets = selection.iter().map(|pick| {
        let (SketchPick::Point(id) | SketchPick::Entity(id)) = *pick;
        sketch.fillet_owning(id).or_else(|| sketch.sharp_fillet(id))
    });
    let edit_fillet = fillets
        .next()
        .flatten()
        .filter(|first| fillets.all(|f| f == Some(*first)))
        .and_then(|id| {
            let (label, icon) = match sketch.fillet(id)?.shape {
                CornerShape::Fillet => ("Edit fillet", Icon::Fillet),
                CornerShape::Chamfer(_) => ("Edit chamfer", Icon::Chamfer),
            };
            Some(Candidate::Action(
                label.into(),
                icon,
                Message::SketchFillet(FilletMessage::Edit(id)),
            ))
        });
    let mut copies = selection.iter().map(|pick| {
        let (SketchPick::Point(id) | SketchPick::Entity(id)) = *pick;
        sketch.pattern_owning(id)
    });
    let edit_pattern = copies
        .next()
        .flatten()
        .filter(|first| copies.all(|p| p == Some(*first)))
        .and_then(|id| {
            let kind = &sketch.pattern(id)?.kind;
            let (icon, _) = pattern_symbol(type_of(kind));
            let label = if matches!(kind, PatternKind::Offset { .. }) {
                "Edit offset"
            } else {
                "Edit pattern"
            };
            Some(Candidate::Action(
                label.into(),
                icon,
                Message::SketchPattern(PatternMessage::Edit(id)),
            ))
        });
    let candidates = edit
        .into_iter()
        .chain(edit_fillet)
        .chain(edit_pattern)
        .chain(candidates.into_iter().flatten())
        .chain(fix_candidate(sketch, selection));
    (label, candidates.collect())
}

//! Parameter edits and pick sessions of the selected step.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::draft::{DraftBatch, Preselection};
use crate::part::numbers::{Input, Number};
use crate::part::selection::PickField;
use crate::part::step_kind::StepKind;
use modeling_module::operation::pattern::{AxisRef, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::{
    extrude::{Extrude, ExtrudeExtent, ExtrudeMode},
    fillet::Fillet,
    insert::Placement,
    move_body::{default_pivot, MoveBody},
    sketch::{Plane, Sketch, SketchChange, SketchPlane},
    ModelingChange, ModelingOperation,
};
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::session_data::{Rollback, SessionChange};
use modeling_module::topo::name::{NameTag, SubshapeKind, TopoRef};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::{ModelingViewportState, SelectedPick};
use uuid::Uuid;

/// Extent kinds the extrude dialog can switch to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtentKind {
    Blind,
    Symmetric,
    ThroughAll,
    UpToFace,
}

/// Pattern types the pattern dialog can switch to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternKind {
    Mirror,
    Linear,
    Circular,
}

/// What the pattern dialog can copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternObjects {
    Features,
    Bodies,
}

/// Draft messages, see `PartWorkspace::update_params`.
#[derive(Debug, Clone)]
pub enum DraftMessage {
    AddStep(StepKind),
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    ValueInput(String),
    /// Makes the field the pick target, or stops picking when it already is.
    ActivateField(PickField),
    ClearField(PickField),
    SetExtrudeExtent(ExtentKind),
    SetExtrudeMode(ExtrudeMode),
    SetRevolveAxis(modeling_module::operation::pattern::WorldAxis),
    SetDatumPlane(Plane),
    SetPatternKind(PatternKind),
    SetPatternObjects(PatternObjects),
    TogglePatternNewBody,
    SetPatternMirror(SketchPlane),
    FlipPatternDirection,
    SetPatternDirection(modeling_module::operation::pattern::WorldAxis),
    SetPatternAxis(modeling_module::operation::pattern::WorldAxis),
    SetSketchPlane(SketchPlane),
}

impl PartWorkspace {
    /// The step a new step goes before: a rolled-back tree inserts new steps
    /// at the bar, and the bar advances to include them.
    pub(crate) fn new_step_position(cx: &ViewCx<'_>) -> Option<Uuid> {
        let steps = Self::steps(cx);
        match Self::session(cx).rollback {
            Rollback::End => None,
            Rollback::Start => steps.first().map(|s| s.id),
            Rollback::After(after) => {
                let mut it = steps.iter().skip_while(|s| s.id != after);
                it.next();
                it.next().map(|s| s.id)
            }
        }
    }

    /// Parameter-panel message handling: add steps, edit values, pick flows.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn update_params(&mut self, cx: &mut Cx<'_>, message: &DraftMessage) {
        match message {
            // The toolbar disables adding while a dialog is open.
            DraftMessage::AddStep(_) if Self::draft(&cx.read()).is_some() => {}
            DraftMessage::AddStep(StepKind::Joint)
                if Self::session(&cx.read()).active_sketch.is_some()
                    || !Self::steps(&cx.read())
                        .iter()
                        .any(|s| matches!(s.operation, ModelingOperation::Insert(_))) => {}
            DraftMessage::AddStep(kind) => {
                self.insert_picker = None;
                // The value draft belongs to the previous step's panel.
                self.value_input.clear();
                let (operation, label) = match kind {
                    StepKind::Sketch => (ModelingOperation::Sketch(Sketch::default()), "Sketch"),
                    StepKind::Extrude => {
                        (ModelingOperation::Extrude(Extrude::default()), "Extrude")
                    }
                    StepKind::Fillet => (ModelingOperation::Fillet(Fillet::default()), "Fillet"),
                    StepKind::Chamfer => (
                        ModelingOperation::Chamfer(
                            modeling_module::operation::chamfer::Chamfer::default(),
                        ),
                        "Chamfer",
                    ),
                    StepKind::Hole => (
                        ModelingOperation::Hole(modeling_module::operation::hole::Hole::default()),
                        "Hole",
                    ),
                    StepKind::Datum => (
                        ModelingOperation::Datum(
                            modeling_module::operation::datum::DatumPlane::default(),
                        ),
                        "Datum",
                    ),
                    StepKind::Shell => (
                        ModelingOperation::Shell(
                            modeling_module::operation::shell::Shell::default(),
                        ),
                        "Shell",
                    ),
                    StepKind::Revolve => (
                        ModelingOperation::Revolve(
                            modeling_module::operation::revolve::Revolve::default(),
                        ),
                        "Revolve",
                    ),
                    StepKind::Sweep => (
                        ModelingOperation::Sweep(
                            modeling_module::operation::sweep::Sweep::default(),
                        ),
                        "Sweep",
                    ),
                    StepKind::Loft => (
                        ModelingOperation::Loft(modeling_module::operation::loft::Loft::default()),
                        "Loft",
                    ),
                    StepKind::Pattern => (
                        ModelingOperation::Pattern(Self::default_linear(
                            &cx.read(),
                            PatternSource::default(),
                        )),
                        "Pattern",
                    ),
                    StepKind::Move => (ModelingOperation::Move(Self::new_move(&cx.read())), "Move"),
                    StepKind::Joint => {
                        self.add_joint(cx);
                        return;
                    }
                    // An insert needs its source document before it exists.
                    StepKind::Insert => {
                        self.open_insert_picker(cx, None);
                        return;
                    }
                    // Images and imports start from their own file pickers.
                    StepKind::Image | StepKind::Import => return,
                };
                let name = Self::next_step_name(&cx.read(), label);
                let id = Uuid::new_v4();
                let rollback = Self::session(&cx.read()).rollback;
                let insert_before = Self::new_step_position(&cx.read());
                // A face picked before pressing Sketch becomes its plane.
                let face_plane = matches!(kind, StepKind::Sketch)
                    .then(|| Self::picked_face_sketch_plane(&cx.read()))
                    .flatten();
                let mut operation = operation;
                if let (ModelingOperation::Sketch(sketch), Some(plane)) =
                    (&mut operation, &face_plane)
                {
                    sketch.plane = plane.clone();
                }
                if crate::part::draft::uses_draft(&operation) {
                    let mut preselection = Self::preselection(&cx.read(), &operation);
                    if matches!(operation, ModelingOperation::Pattern(_))
                        && preselection.faces.is_empty()
                    {
                        preselection.body.clone_from(&self.body_selected);
                    }
                    self.add_draft_step(cx, operation, id, name, insert_before, &preselection);
                    if face_plane.is_some() {
                        cx.viewport
                            .state
                            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                                s.selected.clear();
                            });
                    }
                    return;
                }
                Self::commit(cx, |data, cb| {
                    data.apply_persistent(
                        ModelingTransaction::Create(Create {
                            id,
                            before: insert_before,
                            name: name.clone(),
                            operation,
                            part_number: None,
                        }),
                        cb,
                    );
                    if rollback != Rollback::End {
                        data.apply_session(SessionChange::SetRollback(Rollback::After(id)), cb);
                    }
                    if let Some(plane) = &face_plane {
                        data.apply_persistent(
                            ModelingTransaction::Edit {
                                step_id: id,
                                change: ModelingChange::Sketch(SketchChange::SetPlane(
                                    plane.clone(),
                                )),
                            },
                            cb,
                        );
                    }
                    if matches!(kind, StepKind::Sketch) {
                        data.apply_session(SessionChange::EnterSketch(id), cb);
                    }
                });
                if face_plane.is_some() {
                    cx.viewport
                        .state
                        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.selected.clear());
                }
                self.pending_step = (!matches!(kind, StepKind::Sketch)).then_some(id);
                self.selected_step = Some(id);
                self.rename_draft = name;
            }
            DraftMessage::ValueInput(text) => {
                self.params.typing = None;
                self.value_input.clone_from(text);
            }
            DraftMessage::ActivateField(field) => {
                if self.active_field == Some(*field) {
                    self.deactivate_field(cx);
                } else {
                    self.activate_field(cx, *field);
                }
            }
            DraftMessage::ClearField(field) => {
                if *field == PickField::EndFace {
                    self.end_face_pending = true;
                }
                self.clear_field(cx, *field);
            }
            DraftMessage::SetExtrudeExtent(kind) => self.set_extrude_extent(cx, *kind),
            DraftMessage::SetExtrudeMode(mode) => {
                self.edit_draft(cx, |op| match op {
                    ModelingOperation::Extrude(e) => e.picked_mode = Some(*mode),
                    ModelingOperation::Revolve(r) => r.mode = *mode,
                    ModelingOperation::Sweep(s) => s.mode = *mode,
                    ModelingOperation::Loft(l) => l.mode = *mode,
                    _ => {}
                });
            }
            DraftMessage::SetRevolveAxis(axis) => {
                self.edit_draft(cx, |op| {
                    if let ModelingOperation::Revolve(r) = op {
                        r.axis = Some(modeling_module::operation::pattern::AxisRef::World(*axis));
                    }
                });
                if self.active_field == Some(PickField::Axis) {
                    self.activate_field(cx, PickField::Axis);
                }
            }
            DraftMessage::SetDatumPlane(plane) => {
                self.edit_draft(cx, |op| {
                    if let ModelingOperation::Datum(d) = op {
                        d.base = SketchPlane::World(*plane);
                    }
                });
                if self.active_field == Some(PickField::BasePlane) {
                    self.activate_field(cx, PickField::BasePlane);
                }
            }
            DraftMessage::SetPatternKind(kind) => self.set_pattern_kind(cx, *kind),
            DraftMessage::SetPatternObjects(objects) => self.set_pattern_objects(cx, *objects),
            DraftMessage::TogglePatternNewBody => self.edit_draft(cx, |op| {
                if let ModelingOperation::Pattern(p) = op {
                    if let PatternSource::Bodies { new_body, .. } = p.source_mut() {
                        *new_body = !*new_body;
                    }
                }
            }),
            DraftMessage::SetPatternMirror(plane) => {
                self.edit_draft(cx, |op| {
                    if let ModelingOperation::Pattern(Pattern::Mirror { plane: p, .. }) = op {
                        p.clone_from(plane);
                    }
                });
                if self.active_field == Some(PickField::MirrorPlane) {
                    self.activate_field(cx, PickField::MirrorPlane);
                }
            }
            DraftMessage::FlipPatternDirection => self.edit_draft(cx, |op| {
                if let ModelingOperation::Pattern(Pattern::Linear {
                    direction,
                    along,
                    flip,
                    ..
                }) = op
                {
                    if along.is_some() {
                        *flip = !*flip;
                    } else {
                        *direction = direction.map(|c| -c);
                    }
                }
            }),
            DraftMessage::SetPatternDirection(axis) => {
                self.edit_draft(cx, |op| {
                    if let ModelingOperation::Pattern(Pattern::Linear {
                        direction, along, ..
                    }) = op
                    {
                        *along = None;
                        *direction = axis.direction().into();
                    }
                });
                if self.active_field == Some(PickField::PatternDirection) {
                    self.activate_field(cx, PickField::PatternDirection);
                }
            }
            DraftMessage::SetPatternAxis(world) => {
                self.edit_draft(cx, |op| {
                    if let ModelingOperation::Pattern(Pattern::Circular { axis, .. }) = op {
                        *axis = AxisRef::World(*world);
                    }
                });
                if self.active_field == Some(PickField::PatternAxis) {
                    self.activate_field(cx, PickField::PatternAxis);
                }
            }
            DraftMessage::SetSketchPlane(plane) if self.plane_pick.is_some() => {
                self.choose_sketch_plane(cx, plane.clone());
            }
            DraftMessage::SetSketchPlane(plane)
                if self.active_field == Some(PickField::ImagePlane) =>
            {
                self.set_image_plane(cx, plane.clone());
            }
            DraftMessage::SetSketchPlane(plane) => {
                if let Some(step_id) = self.selected_step {
                    Self::edit_sketch(cx, step_id, vec![SketchChange::SetPlane(plane.clone())]);
                }
            }
        }
    }
    /// Typing into a number of the step dialog: previews and applies the value once it parses.
    pub(crate) fn step_number_input(&mut self, cx: &mut Cx<'_>, number: Number, text: String) {
        let parsed = self.parse_field(&cx.read(), crate::part::numbers::Field::Step(number), &text);
        let expression = Self::typed_expression(&cx.read(), &text);
        self.numbers.insert(number, text);
        self.numbers_edited = true;
        let held = Self::preview_held(&cx.read());
        // Preview the typed value while the field keeps picking.
        let preview_typed = |app: &Self, cx: &ViewCx<'_>| {
            app.active_field.is_some_and(PickField::picks_model)
                && Self::draft(cx).is_some_and(|d| !d.preview)
        };
        if !held && preview_typed(self, &cx.read()) {
            Self::commit_session(cx, SessionChange::SetDraftPreview(true));
        }
        if let Some(value) = parsed {
            self.set_step_number(cx, number, value);
            if held && !Self::preview_held(&cx.read()) && preview_typed(self, &cx.read()) {
                Self::commit_session(cx, SessionChange::SetDraftPreview(true));
            }
            if let Some(step_id) = Self::draft(&cx.read()).map(|d| d.step.id) {
                self.type_draft_expression(
                    cx,
                    Some(DraftBatch::Number(number)),
                    step_id,
                    Input::Number(number),
                    expression,
                );
            }
        }
    }

    /// Writes `value` into the draft's `number`, one undo step while it keeps changing.
    fn set_step_number(&mut self, cx: &mut Cx<'_>, number: Number, value: f64) {
        let body_before = Self::draft(&cx.read())
            .is_some_and(|draft| draft.body_before(&Self::steps(&cx.read())));
        self.edit_draft_in(cx, Some(DraftBatch::Number(number)), |op| {
            number.set(op, value);
            if let ModelingOperation::Extrude(e) = op {
                e.settle_mode(body_before);
            }
        });
    }

    /// Writes the value a handle was dragged to into the draft, one draft undo step per drag.
    pub(crate) fn apply_value_drags(&mut self, cx: &mut Cx<'_>) {
        let dragging = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.value_drag.is_some());
        if Self::session(&cx.read()).handle_drag != dragging {
            Self::commit_session(cx, SessionChange::SetHandleDrag(dragging));
        }
        let Some(dragged) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.value_dragged.take())
            .flatten()
        else {
            return;
        };
        if Self::draft(&cx.read()).map(|d| d.step.id) != Some(dragged.step) {
            return;
        }
        if dragged.first {
            self.draft_batch = None;
            self.load_numbers();
        }
        self.set_step_number(cx, dragged.number, dragged.value);
        // The dragged value replaces the number's expression.
        Self::set_step_expression(cx, dragged.step, Input::Number(dragged.number), None);
    }

    /// A reference to the single selected face, when there is exactly one.
    pub(crate) fn picked_face_ref(cx: &ViewCx<'_>) -> Option<TopoRef> {
        let picks: Vec<_> = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| {
                s.selected
                    .iter()
                    .filter(|p| p.kind == modeling_module::topo::name::SubshapeKind::Face)
                    .filter(|p| p.name.tag != NameTag::Inserted)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        // Only a planar face can host a sketch plane.
        let [pick] = picks.try_into().ok()?;
        if !pick.planar {
            return None;
        }
        Some(pick.reference())
    }

    /// References to the selected faces, only planar ones when `flat_only`.
    pub(crate) fn selected_face_refs(cx: &ViewCx<'_>, flat_only: bool) -> Vec<TopoRef> {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| {
                s.selected
                    .iter()
                    .filter(|p| p.kind == modeling_module::topo::name::SubshapeKind::Face)
                    .filter(|p| p.name.tag != NameTag::Inserted)
                    .filter(|p| p.planar || !flat_only)
                    .map(SelectedPick::reference)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Picked edges plus the boundary edges of picked faces, as references.
    pub(crate) fn selected_edge_refs(cx: &ViewCx<'_>) -> Vec<TopoRef> {
        use modeling_module::topo::name::SubshapeKind;
        let mut selected = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.selected)
            .unwrap_or_default();
        selected.retain(|p| p.name.tag != NameTag::Inserted);
        let mut refs: Vec<TopoRef> = selected
            .iter()
            .filter(|p| p.kind == SubshapeKind::Edge)
            .map(SelectedPick::reference)
            .collect();
        let faces: Vec<modeling_module::topo::name::Fingerprint> = selected
            .iter()
            .filter(|p| p.kind == SubshapeKind::Face)
            .map(|p| p.fingerprint)
            .collect();
        if !faces.is_empty() {
            let boundary = cx
                .view
                .open_data_by_id::<ModelingModule>(cx.data)
                .unwrap()
                .persistent
                .build_with(&modeling_workspace::inserts::ViewInputs::of_view(
                    cx.view,
                    cx.document,
                ))
                .face_boundary_edges(&faces);
            for edge in boundary {
                if refs.iter().all(|r| r.fingerprint != edge.fingerprint) {
                    refs.push(edge);
                }
            }
        }
        refs
    }

    /// The sketch plane on the selected face, when exactly one is selected.
    pub(crate) fn picked_face_sketch_plane(cx: &ViewCx<'_>) -> Option<SketchPlane> {
        Some(crate::part::sketch_plane::for_sketch(
            crate::part::sketch_plane::face_plane(Self::picked_face_ref(cx)?),
        ))
    }

    /// A `SetSketchPlane(Face)` message when exactly one face is selected.
    pub(crate) fn picked_face_plane(cx: &ViewCx<'_>) -> Option<Message> {
        Some(Message::Draft(DraftMessage::SetSketchPlane(
            Self::picked_face_sketch_plane(cx)?,
        )))
    }

    /// A linear pattern of `source` before its features size it.
    fn default_linear(cx: &ViewCx<'_>, source: PatternSource) -> Pattern {
        // Twice the latest sketch's size leaves a gap between copies.
        let spacing = Self::steps(cx)
            .into_iter()
            .rev()
            .find_map(|s| match s.operation {
                ModelingOperation::Sketch(sketch) => {
                    Some(crate::part::draft::default_depth(&sketch))
                }
                _ => None,
            })
            .map_or(1.0, |half| half * 4.0);
        Pattern::Linear {
            source,
            direction: [1.0, 0.0, 0.0],
            along: None,
            flip: false,
            count: 3,
            spacing,
        }
    }

    /// Switches the drafted pattern's type, keeping its features.
    fn set_pattern_kind(&mut self, cx: &mut Cx<'_>, kind: PatternKind) {
        let source = match Self::draft(&cx.read()).map(|d| &d.step.operation) {
            Some(ModelingOperation::Pattern(pattern)) => pattern.source().clone(),
            _ => PatternSource::default(),
        };
        let linear = Self::default_linear(&cx.read(), source);
        self.edit_draft(cx, |op| {
            let ModelingOperation::Pattern(pattern) = op else {
                return;
            };
            let source = pattern.source().clone();
            *pattern = match (kind, &*pattern) {
                (PatternKind::Mirror, Pattern::Mirror { .. })
                | (PatternKind::Linear, Pattern::Linear { .. })
                | (PatternKind::Circular, Pattern::Circular { .. }) => return,
                (PatternKind::Mirror, _) => Pattern::Mirror {
                    source,
                    plane: SketchPlane::World(modeling_module::operation::sketch::Plane::YZ),
                },
                (PatternKind::Linear, _) => linear,
                (PatternKind::Circular, _) => Pattern::Circular {
                    source,
                    axis: AxisRef::World(WorldAxis::Z),
                    count: 4,
                    angle: std::f64::consts::TAU,
                },
            };
        });
        // Every type keeps the Features and Bodies fields, the other fields belong to the old type.
        if self
            .active_field
            .is_some_and(|field| !matches!(field, PickField::Features | PickField::Bodies))
        {
            self.deactivate_field(cx);
        }
        self.load_numbers();
    }

    /// Switches what the drafted pattern copies, emptying its picks and picking the new kind.
    fn set_pattern_objects(&mut self, cx: &mut Cx<'_>, objects: PatternObjects) {
        let source = match Self::draft(&cx.read()).map(|d| &d.step.operation) {
            Some(ModelingOperation::Pattern(pattern)) => pattern.source().clone(),
            _ => return,
        };
        let (source, field) = match (objects, source) {
            (PatternObjects::Features, PatternSource::Features(_))
            | (PatternObjects::Bodies, PatternSource::Bodies { .. }) => return,
            (PatternObjects::Features, _) => (PatternSource::default(), PickField::Features),
            (PatternObjects::Bodies, _) => (
                PatternSource::Bodies {
                    bodies: Vec::new(),
                    new_body: false,
                },
                PickField::Bodies,
            ),
        };
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Pattern(p) = op {
                *p.source_mut() = source;
            }
        });
        self.activate_field(cx, field);
    }

    /// Model picks that fill a new step of this kind.
    fn preselection(cx: &ViewCx<'_>, operation: &ModelingOperation) -> Preselection {
        match operation {
            ModelingOperation::Fillet(_) | ModelingOperation::Chamfer(_) => Preselection {
                edges: Self::selected_edge_refs(cx),
                ..Preselection::default()
            },
            ModelingOperation::Shell(_) | ModelingOperation::Pattern(_) => Preselection {
                faces: Self::selected_face_refs(cx, false),
                ..Preselection::default()
            },
            ModelingOperation::Extrude(_) => Preselection {
                faces: Self::selected_face_refs(cx, true),
                regions: cx
                    .viewport
                    .state
                    .plugin_state::<ModelingViewportState>()
                    .map(|s| s.picked_regions)
                    .unwrap_or_default(),
                ..Preselection::default()
            },
            ModelingOperation::Revolve(_)
            | ModelingOperation::Sweep(_)
            | ModelingOperation::Loft(_) => Preselection {
                regions: cx
                    .viewport
                    .state
                    .plugin_state::<ModelingViewportState>()
                    .map(|s| s.picked_regions)
                    .unwrap_or_default(),
                ..Preselection::default()
            },
            _ => Preselection::default(),
        }
    }

    /// A move of the body a picked face belongs to, else of the only body.
    fn new_move(cx: &ViewCx<'_>) -> MoveBody {
        let built = Self::build_session(cx);
        let picked = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| {
                s.selected
                    .iter()
                    .find(|p| p.kind == SubshapeKind::Face)
                    .and_then(|p| built.body_of_face(&p.name))
                    .cloned()
            });
        let body = picked.or_else(|| match built.bodies.as_slice() {
            [only] => Some(only.clone()),
            _ => None,
        });
        MoveBody {
            pivot: body
                .as_ref()
                .and_then(|b| default_pivot(&b.shape))
                .unwrap_or_default(),
            body: body.map(|b| b.id),
            placement: Placement::default(),
        }
    }

    /// Switches the drafted extrude's extent. `To face` waits for a face pick.
    fn set_extrude_extent(&mut self, cx: &mut Cx<'_>, kind: ExtentKind) {
        let Some(ModelingOperation::Extrude(extrude)) =
            Self::draft(&cx.read()).map(|d| d.step.operation.clone())
        else {
            return;
        };
        let depth = Number::Depth
            .get(&ModelingOperation::Extrude(extrude.clone()))
            .or_else(|| {
                if !extrude.faces.is_empty() {
                    return Some(crate::part::draft::default_face_depth(&extrude.faces));
                }
                match Self::step(&cx.read(), extrude.sketch_id).map(|s| s.operation) {
                    Some(ModelingOperation::Sketch(sketch)) => {
                        Some(crate::part::draft::default_depth(&sketch))
                    }
                    _ => None,
                }
            })
            .unwrap_or(1.0);
        let extent = match kind {
            ExtentKind::UpToFace => {
                if !matches!(extrude.extent, ExtrudeExtent::UpToFace(_)) {
                    self.end_face_pending = true;
                }
                self.activate_field(cx, PickField::EndFace);
                return;
            }
            ExtentKind::Blind => ExtrudeExtent::Blind { depth },
            ExtentKind::Symmetric => ExtrudeExtent::Symmetric { depth },
            ExtentKind::ThroughAll => ExtrudeExtent::ThroughAll,
        };
        self.end_face_pending = false;
        if self.active_field == Some(PickField::EndFace) {
            self.deactivate_field(cx);
        }
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Extrude(e) = op {
                e.set_extent(extent);
            }
        });
        self.load_numbers();
    }

    /// Mirrors the selected step into the viewport preview tint: red for
    /// material-removing steps, green otherwise, none for sketches/datums.
    pub(crate) fn sync_preview(&self, cx: &ViewCx<'_>) {
        let draft = Self::draft(cx);
        let preview = self.selected_step.and_then(|id| {
            // An open draft previews only while the walk includes it.
            if let Some(draft) = draft.as_ref().filter(|d| d.step.id == id) {
                if !draft.preview {
                    return None;
                }
            }
            let step = Self::step(cx, id)?;
            let subtractive = match &step.operation {
                ModelingOperation::Hole(_) | ModelingOperation::Shell(_) => true,
                ModelingOperation::Sketch(_) | ModelingOperation::Datum(_) => return None,
                operation => operation.mode() == Some(ExtrudeMode::Subtract),
            };
            Some((id, subtractive))
        });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.preview = preview);
    }
}

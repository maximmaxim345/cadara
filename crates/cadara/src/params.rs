//! Parameter edits and pick sessions of the selected step.

use crate::dialogs::parse_length;
use crate::{App, ExtentKind, Message, StepKind};
use modeling_module::operation::{
    extrude::{Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection},
    fillet::{Fillet, FilletChange, FilletTarget},
    sketch::{PlaneFrame, Sketch, SketchChange, SketchPlane},
    ModelingOperation,
};
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::session_data::{DraftOrigin, Rollback, SessionChange};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::state::PickMode;
use uuid::Uuid;

impl App {
    /// Parameter-panel message handling: add steps, edit values, pick flows.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn update_params(&mut self, message: &Message) {
        match message {
            // The toolbar disables adding while a dialog is open.
            Message::AddStep(_) if self.draft().is_some() => {}
            Message::AddStep(kind) => {
                self.finish_stale_pick();
                // The value draft belongs to the previous step's panel.
                self.value_input.clear();
                let steps = self.steps();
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
                        ModelingOperation::Pattern(
                            modeling_module::operation::pattern::Pattern::default(),
                        ),
                        "Pattern",
                    ),
                };
                let count = steps
                    .iter()
                    .filter(|s| {
                        std::mem::discriminant(&s.operation) == std::mem::discriminant(&operation)
                    })
                    .count();
                let id = Uuid::new_v4();
                // A rolled-back tree inserts new steps at the bar, and the
                // bar advances to include them.
                let rollback = self.session().rollback;
                let insert_before = match rollback {
                    Rollback::End => None,
                    Rollback::Start => steps.first().map(|s| s.id),
                    Rollback::After(after) => {
                        let mut it = steps.iter().skip_while(|s| s.id != after);
                        it.next();
                        it.next().map(|s| s.id)
                    }
                };
                // A selection made before pressing the tool is consumed as
                // the natural target: a face becomes a sketch plane, face
                // boundaries and picked edges become fillet/chamfer edges.
                let face_plane = matches!(kind, StepKind::Sketch)
                    .then(|| self.picked_face_sketch_plane())
                    .flatten();
                let edge_target = matches!(kind, StepKind::Fillet | StepKind::Chamfer)
                    .then(|| self.selected_edge_refs())
                    .filter(|refs| !refs.is_empty());
                let consumed = face_plane.is_some() || edge_target.is_some();
                if crate::draft::uses_draft(&operation) {
                    self.add_draft_step(
                        operation,
                        id,
                        format!("{label} {}", count + 1),
                        insert_before,
                        edge_target,
                    );
                    return;
                }
                self.commit(|data, cb| {
                    data.apply_persistent(
                        ModelingTransaction::Create(Create {
                            id,
                            before: insert_before,
                            name: format!("{label} {}", count + 1),
                            operation,
                        }),
                        cb,
                    );
                    if rollback != Rollback::End {
                        data.apply_session(SessionChange::SetRollback(Rollback::After(id)), cb);
                    }
                    if let Some(plane) = &face_plane {
                        data.apply_persistent(
                            ModelingTransaction::EditSketch {
                                step_id: id,
                                change: SketchChange::SetPlane(plane.clone()),
                            },
                            cb,
                        );
                    }
                    if let Some(refs) = &edge_target {
                        let tx = if matches!(kind, StepKind::Chamfer) {
                            ModelingTransaction::EditChamfer {
                                step_id: id,
                                change:
                                    modeling_module::operation::chamfer::ChamferChange::SetTarget(
                                        modeling_module::operation::chamfer::ChamferTarget::Edges(
                                            refs.clone(),
                                        ),
                                    ),
                            }
                        } else {
                            ModelingTransaction::EditFillet {
                                step_id: id,
                                change: FilletChange::SetTarget(FilletTarget::Edges(refs.clone())),
                            }
                        };
                        data.apply_persistent(tx, cb);
                    }
                    if matches!(kind, StepKind::Sketch) {
                        data.apply_session(SessionChange::EnterSketch(id), cb);
                    }
                });
                if consumed {
                    self.viewport
                        .state
                        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.selected.clear());
                }
                self.pending_step = (!matches!(kind, StepKind::Sketch)).then_some(id);
                self.selected_step = Some(id);
                self.rename_draft = format!("{label} {}", count + 1);
            }
            Message::ValueInput(text) => {
                self.value_input.clone_from(text);
                self.value_edited = true;
                if self.selected_step.is_some_and(|id| self.drafting(id)) {
                    self.apply_draft_value();
                }
            }
            Message::CommitValue if self.selected_step.is_some_and(|id| self.drafting(id)) => {
                self.apply_draft_value();
            }
            Message::CommitValue => {
                // Hole centers accept "x,y;x,y" in the same field.
                if let Some(step_id) = self.selected_step {
                    if self.value_input.contains(',') {
                        let centers: Vec<modeling_module::operation::sketch::Point2D> = self
                            .value_input
                            .split(';')
                            .filter_map(|pair| {
                                let (x, y) = pair.split_once(',')?;
                                Some(modeling_module::operation::sketch::Point2D::new(
                                    x.trim().parse().ok()?,
                                    y.trim().parse().ok()?,
                                ))
                            })
                            .collect();
                        if !centers.is_empty() {
                            self.commit_tx(ModelingTransaction::EditHole {
                                step_id,
                                change: modeling_module::operation::hole::HoleChange::SetCenters(
                                    centers,
                                ),
                            });
                            return;
                        }
                    }
                }
                let (Some(step_id), Some(value)) =
                    (self.selected_step, parse_length(&self.value_input))
                else {
                    return;
                };
                let Some(step) = self.steps().into_iter().find(|s| s.id == step_id) else {
                    return;
                };
                match step.operation {
                    ModelingOperation::Extrude(_) => {
                        self.commit_tx(ModelingTransaction::EditExtrude {
                            step_id,
                            change: ExtrudeChange::SetExtent(ExtrudeExtent::Blind { depth: value }),
                        });
                    }
                    ModelingOperation::Fillet(_) => {
                        self.commit_tx(ModelingTransaction::EditFillet {
                            step_id,
                            change: FilletChange::SetRadius(value),
                        });
                    }
                    ModelingOperation::Hole(_) => {
                        self.commit_tx(ModelingTransaction::EditHole {
                            step_id,
                            change: modeling_module::operation::hole::HoleChange::SetKind(
                                modeling_module::operation::hole::HoleKind::Simple {
                                    diameter: value,
                                },
                            ),
                        });
                    }
                    ModelingOperation::Chamfer(_) => {
                        self.commit_tx(ModelingTransaction::EditChamfer {
                            step_id,
                            change: modeling_module::operation::chamfer::ChamferChange::SetDistance(
                                value,
                            ),
                        });
                    }
                    ModelingOperation::Datum(_) => {
                        self.commit_tx(ModelingTransaction::EditDatum {
                            step_id,
                            change: modeling_module::operation::datum::DatumChange::SetOffset(
                                value,
                            ),
                        });
                    }
                    ModelingOperation::Shell(_) => {
                        self.commit_tx(ModelingTransaction::EditShell {
                            step_id,
                            change: modeling_module::operation::shell::ShellChange::SetThickness(
                                value,
                            ),
                        });
                    }
                    ModelingOperation::Revolve(_) => {
                        self.commit_tx(ModelingTransaction::EditRevolve {
                            step_id,
                            change: modeling_module::operation::revolve::RevolveChange::SetAngle(
                                value.to_radians(),
                            ),
                        });
                    }
                    ModelingOperation::Sweep(_)
                    | ModelingOperation::Loft(_)
                    | ModelingOperation::Pattern(_)
                    | ModelingOperation::Sketch(_) => {}
                }
            }
            Message::SetExtrudeSketch(sketch_id) => {
                if let Some(step_id) = self.selected_step {
                    self.edit_step(
                        step_id,
                        ModelingTransaction::EditExtrude {
                            step_id,
                            change: ExtrudeChange::SetSketchId(*sketch_id),
                        },
                    );
                }
            }
            Message::SetExtrudeExtent(kind) => {
                let Some(step_id) = self.selected_step else {
                    return;
                };
                let depth = parse_length(&self.value_input).unwrap_or_else(|| {
                    let sketch = self.step(step_id).and_then(|s| match s.operation {
                        ModelingOperation::Extrude(e) => self.step(e.sketch_id),
                        _ => None,
                    });
                    match sketch.map(|s| s.operation) {
                        Some(ModelingOperation::Sketch(sketch)) => {
                            crate::draft::default_depth(&sketch)
                        }
                        _ => 1.0,
                    }
                });
                if matches!(kind, ExtentKind::Blind | ExtentKind::Symmetric) {
                    self.value_input = crate::draft::format_length(depth);
                }
                let extent = match kind {
                    ExtentKind::Blind => Some(ExtrudeExtent::Blind { depth }),
                    ExtentKind::Symmetric => Some(ExtrudeExtent::Symmetric { depth }),
                    ExtentKind::ThroughAll => Some(ExtrudeExtent::ThroughAll),
                    ExtentKind::UpToPickedFace => self
                        .picked_face_ref()
                        .map(|r| ExtrudeExtent::UpToFace(Box::new(r))),
                };
                if let Some(extent) = extent {
                    self.edit_step(
                        step_id,
                        ModelingTransaction::EditExtrude {
                            step_id,
                            change: ExtrudeChange::SetExtent(extent),
                        },
                    );
                }
            }
            Message::SetExtrudeMode(mode) => {
                let Some(step_id) = self.selected_step else {
                    return;
                };
                let kind = self.step(step_id).map(|s| s.operation);
                if matches!(kind, Some(ModelingOperation::Revolve(_))) {
                    self.commit_tx(ModelingTransaction::EditRevolve {
                        step_id,
                        change: modeling_module::operation::revolve::RevolveChange::SetMode(*mode),
                    });
                } else if matches!(kind, Some(ModelingOperation::Sweep(_))) {
                    self.commit_tx(ModelingTransaction::EditSweep {
                        step_id,
                        change: modeling_module::operation::sweep::SweepChange::SetMode(*mode),
                    });
                } else if matches!(kind, Some(ModelingOperation::Loft(_))) {
                    self.commit_tx(ModelingTransaction::EditLoft {
                        step_id,
                        change: modeling_module::operation::loft::LoftChange::SetMode(*mode),
                    });
                } else {
                    self.edit_step(
                        step_id,
                        ModelingTransaction::EditExtrude {
                            step_id,
                            change: ExtrudeChange::SetMode(*mode),
                        },
                    );
                }
            }
            Message::UseWholeBody => {
                if let Some(step_id) = self.selected_step {
                    self.edit_step(
                        step_id,
                        ModelingTransaction::EditFillet {
                            step_id,
                            change: FilletChange::SetTarget(FilletTarget::WholeBody),
                        },
                    );
                }
            }
            Message::PickEdges => {
                if let Some(step_id) = self.selected_step {
                    self.start_edge_pick(step_id);
                }
            }
            Message::PickRegions => {
                let Some(step_id) = self.selected_step else {
                    return;
                };
                let Some(ModelingOperation::Extrude(extrude)) =
                    self.step(step_id).map(|s| s.operation)
                else {
                    return;
                };
                self.start_region_pick(step_id, extrude.sketch_id);
            }
            Message::FinishPick => self.finish_pick(),
            Message::SetRevolveSketch(sketch_id) => {
                if let Some(step_id) = self.selected_step {
                    self.commit_tx(ModelingTransaction::EditRevolve {
                        step_id,
                        change: modeling_module::operation::revolve::RevolveChange::SetSketchId(
                            *sketch_id,
                        ),
                    });
                }
            }
            Message::SetRevolveAxis(entity) => {
                if let Some(step_id) = self.selected_step {
                    self.commit_tx(ModelingTransaction::EditRevolve {
                        step_id,
                        change: modeling_module::operation::revolve::RevolveChange::SetAxisEntity(
                            *entity,
                        ),
                    });
                }
            }
            Message::SetSweepProfileSketch(sketch_id) => {
                if let Some(step_id) = self.selected_step {
                    self.commit_tx(ModelingTransaction::EditSweep {
                        step_id,
                        change: modeling_module::operation::sweep::SweepChange::SetProfileSketch(
                            *sketch_id,
                        ),
                    });
                }
            }
            Message::SetSweepPathSketch(sketch_id) => {
                if let Some(step_id) = self.selected_step {
                    self.commit_tx(ModelingTransaction::EditSweep {
                        step_id,
                        change: modeling_module::operation::sweep::SweepChange::SetPathSketch(
                            *sketch_id,
                        ),
                    });
                }
            }
            Message::SetSweepPathEntity(entity) => {
                if let Some(step_id) = self.selected_step {
                    self.commit_tx(ModelingTransaction::EditSweep {
                        step_id,
                        change: modeling_module::operation::sweep::SweepChange::SetPathEntity(
                            *entity,
                        ),
                    });
                }
            }
            Message::AddLoftSection(sketch_id) => {
                let Some(step_id) = self.selected_step else {
                    return;
                };
                let Some(ModelingOperation::Loft(loft)) = self
                    .steps()
                    .into_iter()
                    .find(|s| s.id == step_id)
                    .map(|s| s.operation)
                else {
                    return;
                };
                let mut sections = loft.sections;
                sections.push(*sketch_id);
                self.commit_tx(ModelingTransaction::EditLoft {
                    step_id,
                    change: modeling_module::operation::loft::LoftChange::SetSections(sections),
                });
            }
            Message::ClearLoftSections => {
                if let Some(step_id) = self.selected_step {
                    self.commit_tx(ModelingTransaction::EditLoft {
                        step_id,
                        change: modeling_module::operation::loft::LoftChange::SetSections(vec![]),
                    });
                }
            }
            Message::SetPatternSource(source) => {
                self.edit_pattern(|pattern| {
                    use modeling_module::operation::pattern::Pattern;
                    match pattern {
                        Pattern::Mirror { source_steps, .. }
                        | Pattern::Linear { source_steps, .. }
                        | Pattern::Circular { source_steps, .. } => {
                            *source_steps = vec![*source];
                        }
                    }
                });
            }
            Message::SetPatternMirror(plane) => {
                self.edit_pattern(|pattern| {
                    use modeling_module::operation::pattern::Pattern;
                    *pattern = Pattern::Mirror {
                        source_steps: pattern.source_steps().to_vec(),
                        plane: SketchPlane::World(*plane),
                    };
                });
            }
            Message::SetPatternLinear(direction) => {
                let (count, spacing) = self.parsed_count_value(3, 1.0);
                self.edit_pattern(|pattern| {
                    use modeling_module::operation::pattern::Pattern;
                    *pattern = Pattern::Linear {
                        source_steps: pattern.source_steps().to_vec(),
                        direction: *direction,
                        count,
                        spacing,
                    };
                });
            }
            Message::SetPatternCircular(datum) => {
                let (count, angle_deg) = self.parsed_count_value(4, 360.0);
                self.edit_pattern(|pattern| {
                    use modeling_module::operation::pattern::{AxisRef, Pattern};
                    *pattern = Pattern::Circular {
                        source_steps: pattern.source_steps().to_vec(),
                        axis: AxisRef::Datum(*datum),
                        count,
                        angle: angle_deg.to_radians(),
                    };
                });
            }
            Message::UseSelectedFaces => {
                let Some(step_id) = self.selected_step else {
                    return;
                };
                let refs = self.selected_face_refs();
                if !refs.is_empty() {
                    self.commit_tx(ModelingTransaction::EditShell {
                        step_id,
                        change: modeling_module::operation::shell::ShellChange::SetFaces(refs),
                    });
                }
            }
            Message::SetSketchPlane(plane) => {
                if let Some(step_id) = self.selected_step {
                    self.commit_tx(ModelingTransaction::EditSketch {
                        step_id,
                        change: SketchChange::SetPlane(plane.clone()),
                    });
                }
            }
            _ => {}
        }
    }

    /// A reference to the single selected face, when there is exactly one.
    pub(crate) fn picked_face_ref(&self) -> Option<TopoRef> {
        let picks: Vec<_> = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| {
                s.selected
                    .iter()
                    .filter(|p| p.kind == modeling_module::topo::name::SubshapeKind::Face)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        // Only a planar face can host a sketch plane.
        let [pick] = picks.try_into().ok()?;
        if !pick.planar {
            return None;
        }
        Some(TopoRef {
            name: pick.name,
            selector: RefSelector::Single,
            fingerprint: pick.fingerprint,
            adjacency: vec![],
        })
    }

    /// References to every selected face.
    pub(crate) fn selected_face_refs(&self) -> Vec<TopoRef> {
        self.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| {
                s.selected
                    .iter()
                    .filter(|p| p.kind == modeling_module::topo::name::SubshapeKind::Face)
                    .map(|p| TopoRef {
                        name: p.name.clone(),
                        selector: RefSelector::Single,
                        fingerprint: p.fingerprint,
                        adjacency: vec![],
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Picked edges plus the boundary edges of picked faces, as references.
    pub(crate) fn selected_edge_refs(&self) -> Vec<TopoRef> {
        use modeling_module::topo::name::SubshapeKind;
        let selected = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.selected)
            .unwrap_or_default();
        let mut refs: Vec<TopoRef> = selected
            .iter()
            .filter(|p| p.kind == SubshapeKind::Edge)
            .map(|p| TopoRef {
                name: p.name.clone(),
                selector: RefSelector::Single,
                fingerprint: p.fingerprint,
                adjacency: vec![],
            })
            .collect();
        let faces: Vec<modeling_module::topo::name::Fingerprint> = selected
            .iter()
            .filter(|p| p.kind == SubshapeKind::Face)
            .map(|p| p.fingerprint)
            .collect();
        if !faces.is_empty() {
            let boundary = self
                .project_view
                .open_data_by_id::<ModelingModule>(self.data_uuid)
                .unwrap()
                .persistent
                .build()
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
    pub(crate) fn picked_face_sketch_plane(&self) -> Option<SketchPlane> {
        let reference = self.picked_face_ref()?;
        let origin_hint = reference.fingerprint.centroid;
        Some(SketchPlane::Face {
            reference: Box::new(reference),
            frame_hint: PlaneFrame {
                origin_hint,
                x_hint: [1.0, 0.0, 0.0],
            },
        })
    }

    /// A `SetSketchPlane(Face)` message when exactly one face is selected.
    pub(crate) fn picked_face_plane(&self) -> Option<Message> {
        Some(Message::SetSketchPlane(self.picked_face_sketch_plane()?))
    }

    /// Commits an edit to the selected pattern step.
    pub(crate) fn edit_pattern(
        &mut self,
        edit: impl FnOnce(&mut modeling_module::operation::pattern::Pattern),
    ) {
        let Some(step_id) = self.selected_step else {
            return;
        };
        let Some(ModelingOperation::Pattern(mut pattern)) = self
            .steps()
            .into_iter()
            .find(|s| s.id == step_id)
            .map(|s| s.operation)
        else {
            return;
        };
        edit(&mut pattern);
        self.commit_tx(ModelingTransaction::EditPattern {
            step_id,
            change: modeling_module::operation::pattern::PatternChange::Set(pattern),
        });
    }

    /// Parses "count,value" from the value field, with defaults.
    pub(crate) fn parsed_count_value(&self, default_count: u32, default_value: f64) -> (u32, f64) {
        self.value_input
            .split_once(',')
            .and_then(|(c, v)| Some((c.trim().parse().ok()?, v.trim().parse().ok()?)))
            .unwrap_or((default_count, default_value))
    }

    /// Enters edge picking, hiding a drafted step's preview so picks reference upstream edges.
    pub(crate) fn start_edge_pick(&mut self, step_id: Uuid) {
        self.edge_pick_for = Some(step_id);
        if self.drafting(step_id) {
            self.commit_session(SessionChange::SetDraftPreview(false));
        }
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = PickMode::Edges;
                s.selected.clear();
            });
    }

    /// Enters region picking for an extrude in its sketch's display.
    pub(crate) fn start_region_pick(&mut self, step_id: Uuid, sketch_id: Uuid) {
        if !self.steps().iter().any(|s| s.id == sketch_id) {
            return;
        }
        self.region_pick_for = Some(step_id);
        self.commit(|data, cb| {
            data.apply_session(SessionChange::EnterSketch(sketch_id), cb);
        });
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = PickMode::Regions;
                s.picked_regions.clear();
                s.sketch_selection.clear();
            });
    }

    /// Finishes an in-progress pick when the user moves on to other work,
    /// so no stale pick banner outlives its step.
    pub(crate) fn finish_stale_pick(&mut self) {
        if self.region_pick_for.is_some() || self.edge_pick_for.is_some() {
            self.finish_pick();
        }
    }

    /// Drops an active pick session without applying it.
    pub(crate) fn cancel_pick(&mut self) {
        if self
            .edge_pick_for
            .take()
            .is_some_and(|id| self.drafting(id))
        {
            self.commit_session(SessionChange::SetDraftPreview(true));
        }
        if self.region_pick_for.take().is_some() {
            self.commit(|data, cb| {
                data.apply_session(SessionChange::LeaveSketch, cb);
            });
        }
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = PickMode::Normal;
                s.picked_regions.clear();
                s.selected.clear();
            });
    }

    /// Turns the accumulated pick into the step's target and leaves pick mode.
    pub(crate) fn finish_pick(&mut self) {
        if let Some(step_id) = self.edge_pick_for.take() {
            let refs: Vec<TopoRef> = self
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .map(|s| {
                    s.selected
                        .iter()
                        .filter(|p| p.kind == modeling_module::topo::name::SubshapeKind::Edge)
                        .map(|p| TopoRef {
                            name: p.name.clone(),
                            selector: RefSelector::Single,
                            fingerprint: p.fingerprint,
                            adjacency: vec![],
                        })
                        .collect()
                })
                .unwrap_or_default();
            let drafting = self.drafting(step_id);
            if !refs.is_empty() {
                match self.step(step_id).map(|s| s.operation) {
                    Some(ModelingOperation::Chamfer(_)) => {
                        self.commit_tx(ModelingTransaction::EditChamfer {
                            step_id,
                            change: modeling_module::operation::chamfer::ChamferChange::SetTarget(
                                modeling_module::operation::chamfer::ChamferTarget::Edges(refs),
                            ),
                        });
                    }
                    Some(ModelingOperation::Fillet(fillet)) => {
                        // The first pick of a new fillet sizes its default
                        // radius to the picked edges.
                        let new_draft = self.draft().is_some_and(|d| {
                            d.step.id == step_id && matches!(d.origin, DraftOrigin::New { .. })
                        });
                        let first_pick = new_draft
                            && !self.value_edited
                            && matches!(&fillet.target, FilletTarget::Edges(e) if e.is_empty());
                        if first_pick {
                            let radius = crate::draft::default_radius(&refs);
                            self.value_input = crate::draft::format_length(radius);
                            self.edit_step(
                                step_id,
                                ModelingTransaction::EditFillet {
                                    step_id,
                                    change: FilletChange::SetRadius(radius),
                                },
                            );
                        }
                        self.edit_step(
                            step_id,
                            ModelingTransaction::EditFillet {
                                step_id,
                                change: FilletChange::SetTarget(FilletTarget::Edges(refs)),
                            },
                        );
                    }
                    _ => {}
                }
            }
            if drafting {
                self.commit_session(SessionChange::SetDraftPreview(true));
            }
        }
        if let Some(step_id) = self.region_pick_for.take() {
            let picked: Vec<modeling_module::profile::RegionRef> = self
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .map(|s| s.picked_regions.into_iter().map(|(_, r)| r).collect())
                .unwrap_or_default();
            let selection = if picked.is_empty() {
                RegionSelection::All
            } else {
                RegionSelection::Regions(picked)
            };
            let to_draft = self.drafting(step_id);
            self.commit(|data, cb| {
                crate::draft::record_edit(
                    data,
                    cb,
                    to_draft,
                    ModelingTransaction::EditExtrude {
                        step_id,
                        change: ExtrudeChange::SetRegions(selection),
                    },
                );
                data.apply_session(SessionChange::LeaveSketch, cb);
            });
        }
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = PickMode::Normal;
                s.selected.clear();
                s.picked_regions.clear();
            });
    }

    /// Mirrors the selected step into the viewport preview tint: red for
    /// material-removing steps, green otherwise, none for sketches/datums.
    pub(crate) fn sync_preview(&self) {
        let draft = self.draft();
        let preview = self.selected_step.and_then(|id| {
            // An open draft previews only while the walk includes it.
            if let Some(draft) = draft.as_ref().filter(|d| d.step.id == id) {
                if !draft.preview {
                    return None;
                }
            }
            let step = self.step(id)?;
            let subtractive = match &step.operation {
                ModelingOperation::Extrude(e) => e.mode == ExtrudeMode::Subtract,
                ModelingOperation::Hole(_) | ModelingOperation::Shell(_) => true,
                ModelingOperation::Sketch(_) | ModelingOperation::Datum(_) => return None,
                _ => false,
            };
            Some((id, subtractive))
        });
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.preview = preview);
    }
}

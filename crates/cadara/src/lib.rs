#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

use assembly_module::AssemblyModule;
use iced::{time, Subscription};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::operation::Operation;
use modeling_module::operation::{
    extrude::{Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection},
    fillet::{Fillet, FilletChange, FilletTarget},
    sketch::{
        Plane, PlaneFrame, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPlane,
    },
    ModelingOperation,
};
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::session_data::{Rollback, SessionChange, SketchTool};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::state::PickMode;
use sketch_solver::{ConstraintState, SolveStatus};
use std::sync::Arc;
use uuid::Uuid;
use workspace::Workspace;

#[cfg(not(target_arch = "wasm32"))]
mod debug_driver;
mod home;
pub mod ui;

struct App {
    viewport: viewport::Viewport,
    project: project::Project,
    project_view: Arc<project::ProjectView>,
    reg: project::ModuleRegistry,
    data_uuid: project::DataId,
    /// Document holding the edited data, for the title box and tab.
    document_id: project::DocumentId,
    /// Draft in the document title's rename field, `None` while idle.
    doc_rename: Option<String>,
    /// Dimension value field contents.
    dimension_input: String,
    /// Dimensional constraint currently being edited.
    selected_dimension: Option<Uuid>,
    /// Constraint selected via its viewport glyph.
    selected_constraint: Option<Uuid>,
    /// Design tree collapsed to its heading.
    design_collapsed: bool,
    /// Step selected in the feature tree.
    selected_step: Option<Uuid>,
    /// Rename field contents for the selected step.
    rename_draft: String,
    /// Depth/radius field contents for the selected step's panel.
    value_input: String,
    /// Newly created step awaiting Accept or Cancel in its dialog.
    pending_step: Option<Uuid>,
    /// Fillet step waiting for `Done` on an edge pick.
    edge_pick_for: Option<Uuid>,
    /// Extrude step waiting for `Done` on a region pick.
    region_pick_for: Option<Uuid>,
    /// The rollback handle is being dragged along the tree.
    dragging_rollback: bool,
    /// Which top-level tab is showing.
    active_tab: home::ActiveTab,
    /// Page inside the Projects tab.
    home_view: home::HomeView,
    /// Search field contents of the Projects tab.
    home_search: String,
    /// Cached scan of the projects folder.
    home_listing: home::Listing,
    /// File the opened project was loaded from or saved to.
    project_path: Option<std::path::PathBuf>,
    /// Assembly data shown in the document tab, `None` when a part is open.
    /// `data_uuid` always stays a part's modeling data.
    assembly_data: Option<project::DataId>,
    /// X/Y/Z offset field drafts for the selected assembly instance.
    offset_draft: [String; 3],
    /// Axis a new distance mate applies to (0 = x, 1 = y, 2 = z).
    mate_axis: usize,
    /// Value field draft of a new distance mate.
    mate_value: String,
    /// File-driven UI automation, `None` outside debug sessions.
    #[cfg(not(target_arch = "wasm32"))]
    debug: Option<debug_driver::DebugDriver>,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    EnterSketch(Uuid),
    LeaveSketch,
    SetTool(SketchTool),
    /// Adds a constraint built from the current sketch selection, then
    /// re-solves and commits the moved points.
    AddConstraint(SketchConstraint),
    SelectDimension(Uuid),
    SelectConstraint(Uuid),
    DeleteConstraint,
    DeleteDimension,
    ToggleStepVisibility(Uuid),
    ToggleDesignPanel,
    DimensionInput(String),
    CommitDimension,
    SelectStep(Uuid),
    MoveStepUp,
    MoveStepDown,
    DeleteStep,
    RenameDraft(String),
    CommitRename,
    AddStep(StepKind),
    ValueInput(String),
    CommitValue,
    SetExtrudeSketch(Uuid),
    SetExtrudeExtent(ExtentKind),
    SetExtrudeMode(ExtrudeMode),
    UseWholeBody,
    PickEdges,
    PickRegions,
    FinishPick,
    UseSelectedFaces,
    AcceptStep,
    CancelStep,
    Escape,
    SetRevolveSketch(Uuid),
    SetRevolveAxis(Uuid),
    SetSweepProfileSketch(Uuid),
    SetSweepPathSketch(Uuid),
    SetSweepPathEntity(Uuid),
    AddLoftSection(Uuid),
    ClearLoftSections,
    ToggleConstruction,
    ProjectSelectedEdges,
    SetPatternSource(Uuid),
    SetPatternMirror(Plane),
    SetPatternLinear([f64; 3]),
    SetPatternCircular(Uuid),
    SetSketchPlane(SketchPlane),
    StartDocRename,
    DocRenameDraft(String),
    CommitDocRename,
    ShowProjects,
    ShowDocument,
    HomeBack,
    HomeSearch(String),
    OpenCollection(String),
    OpenProjectFile(std::path::PathBuf),
    NewProject(String),
    OpenDocument(project::DocumentId),
    NewPartDocument,
    NewAssemblyDocument,
    PlacePart(project::DocumentId),
    RemoveInstance(Uuid),
    SelectInstance(Uuid),
    OffsetDraft(usize, String),
    CommitOffset,
    AddFixedMate,
    FastenTo(Uuid),
    DistanceTo(Uuid),
    MateAxis(usize),
    MateValue(String),
    RemoveMate(Uuid),
    RollbackDragStart,
    RollbackHover(Rollback),
    RollbackDragEnd,
    SaveProject,
    OpenProject,
    ExportStep,
    Undo,
    Redo,
    #[cfg(not(target_arch = "wasm32"))]
    DebugWriteShot(iced::window::Screenshot, String),
}

/// Extent kinds the panel can switch to; blind depth comes from the value field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExtentKind {
    Blind,
    Symmetric,
    ThroughAll,
    UpToPickedFace,
}

/// Step kinds offered by the add buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepKind {
    Sketch,
    Extrude,
    Fillet,
    Chamfer,
    Datum,
    Hole,
    Shell,
    Revolve,
    Sweep,
    Loft,
    Pattern,
}

impl App {
    fn new() -> Self {
        let mut reg = project::ModuleRegistry::new();
        reg.register::<ModelingModule>();
        reg.register::<AssemblyModule>();
        let (project, project_view, data_uuid, document_id) = Self::blank_project(&reg);

        let mut viewport = viewport::Viewport::new(project_view.clone());
        let workspace = modeling_workspace::ModelingWorkspace { data_uuid };
        // TODO: this should dynamically select the first fitting plugin
        let plugin = workspace.viewport_plugins()[0].clone();
        viewport.pipeline.add_dynamic_plugin(plugin).unwrap();
        Self {
            viewport,
            project,
            project_view,
            reg,
            data_uuid,
            document_id,
            doc_rename: None,
            dimension_input: String::new(),
            selected_dimension: None,
            selected_step: None,
            rename_draft: String::new(),
            selected_constraint: None,
            design_collapsed: false,
            pending_step: None,
            value_input: String::new(),
            edge_pick_for: None,
            region_pick_for: None,
            dragging_rollback: false,
            active_tab: home::ActiveTab::default(),
            home_view: home::HomeView::default(),
            home_search: String::new(),
            home_listing: home::Listing::default(),
            project_path: None,
            assembly_data: None,
            offset_draft: [String::new(), String::new(), String::new()],
            mate_axis: 0,
            mate_value: String::new(),
            #[cfg(not(target_arch = "wasm32"))]
            debug: debug_driver::DebugDriver::from_env(),
        }
    }

    /// A fresh project holding one empty part document.
    fn blank_project(
        reg: &project::ModuleRegistry,
    ) -> (
        project::Project,
        Arc<project::ProjectView>,
        project::DataId,
        project::DocumentId,
    ) {
        let mut project = project::Project::new();
        let project_view = project.create_view(reg).unwrap();
        let mut cb = project::ChangeBuilder::from(&project_view);
        let mut doc = project_view.create_document(&mut cb, "/Part 1".try_into().unwrap());
        let document_id = doc.id;
        let data_uuid = *doc.create_data::<ModelingModule>();
        project.apply_changes(cb, reg).unwrap();
        let project_view = Arc::new(project.create_view(reg).unwrap());
        (project, project_view, data_uuid, document_id)
    }

    /// Drains pending viewport gestures into one committed batch, then
    /// requests a redraw.
    fn tick(&mut self) -> iced::Task<Message> {
        // Drain sketch transactions produced by viewport gestures and commit
        // them through the normal change pipeline (one tick of latency,
        // imperceptible). One batch = one ChangeBuilder = one undo step.
        let drained = self
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                std::mem::take(&mut s.pending_changes)
            })
            .unwrap_or_default();
        if !drained.is_empty() {
            // Re-solve each touched sketch on top of the drained changes so
            // solver adjustments (moved points, tangent radii) commit too.
            let mut resolves: Vec<(Uuid, SketchChange)> = Vec::new();
            let steps = self.steps();
            let mut touched: Vec<Uuid> = drained.iter().map(|(id, _)| *id).collect();
            touched.dedup();
            for sketch_id in touched {
                let Some(ModelingOperation::Sketch(sketch)) = steps
                    .iter()
                    .find(|s| s.id == sketch_id)
                    .map(|s| &s.operation)
                else {
                    continue;
                };
                let mut sketch = sketch.clone();
                for (id, change) in &drained {
                    if *id == sketch_id {
                        sketch.apply_change(change.clone());
                    }
                }
                resolves.extend(
                    converged_moves(&sketch)
                        .into_iter()
                        .map(|change| (sketch_id, change)),
                );
            }
            self.commit(|data, cb| {
                for (sketch_id, change) in drained.into_iter().chain(resolves) {
                    data.apply_persistent(
                        ModelingTransaction::EditSketch {
                            step_id: sketch_id,
                            change,
                        },
                        cb,
                    );
                }
            });
        }
        self.apply_region_reassign();
        // Ticks also drive redraws: Program::update mutates camera state
        // through a Mutex but does not request a redraw on its own, so
        // without them rotation, panning and resize never reach the screen.
        self.viewport.update(self.project_view.clone());
        self.sync_preview();
        self.run_debug_commands()
    }

    /// A region-mode click in another sketch rebinds the extrude being
    /// picked to that sketch, starting from the clicked region.
    fn apply_region_reassign(&mut self) {
        let Some((sketch_id, region)) = self
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.region_reassign.take())
            .flatten()
        else {
            return;
        };
        let Some(step_id) = self.region_pick_for else {
            return;
        };
        self.commit_tx(ModelingTransaction::EditExtrude {
            step_id,
            change: ExtrudeChange::SetSketchId(sketch_id),
        });
        self.commit(|data, cb| {
            data.apply_session(SessionChange::EnterSketch(sketch_id), cb);
        });
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.picked_regions = vec![region];
            });
    }

    /// Executes pending debug automation, returning its follow-up tasks.
    #[cfg(not(target_arch = "wasm32"))]
    fn run_debug_commands(&mut self) -> iced::Task<Message> {
        let Some(mut driver) = self.debug.take() else {
            return iced::Task::none();
        };
        let mut tasks = Vec::new();
        for line in driver.poll() {
            tasks.push(self.run_debug_line(&mut driver, &line));
        }
        self.debug = Some(driver);
        iced::Task::batch(tasks)
    }

    #[cfg(target_arch = "wasm32")]
    fn run_debug_commands(&mut self) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// One debug automation line: synthetic viewport input, a screenshot,
    /// or an application message by name.
    #[cfg(not(target_arch = "wasm32"))]
    fn run_debug_line(
        &mut self,
        driver: &mut debug_driver::DebugDriver,
        line: &str,
    ) -> iced::Task<Message> {
        use iced::mouse::{Button, Event as Mouse};
        let mut parts = line.split_whitespace();
        let inject = |app: &Self, event: Mouse, cursor: iced::Point| {
            app.viewport.inject_event(iced::Event::Mouse(event), cursor);
        };
        match parts.next() {
            Some("move") => {
                let (Some(x), Some(y)) = (
                    parts.next().and_then(|v| v.parse().ok()),
                    parts.next().and_then(|v| v.parse().ok()),
                ) else {
                    return iced::Task::none();
                };
                driver.cursor = iced::Point::new(x, y);
                inject(
                    self,
                    Mouse::CursorMoved {
                        position: driver.cursor,
                    },
                    driver.cursor,
                );
            }
            // `ui*` commands go into the widget tree instead of the
            // viewport, so real buttons and inputs are clickable.
            Some("uimove") => {
                let (Some(x), Some(y)) = (
                    parts.next().and_then(|v| v.parse().ok()),
                    parts.next().and_then(|v| v.parse().ok()),
                ) else {
                    return iced::Task::none();
                };
                *driver.ui.cursor.lock().unwrap() = iced::Point::new(x, y);
                driver.ui.push(iced::Event::Mouse(Mouse::CursorMoved {
                    position: iced::Point::new(x, y),
                }));
            }
            Some("uipress") => {
                driver
                    .ui
                    .push(iced::Event::Mouse(Mouse::ButtonPressed(Button::Left)));
            }
            Some("uirelease") => {
                driver
                    .ui
                    .push(iced::Event::Mouse(Mouse::ButtonReleased(Button::Left)));
            }
            Some("uiscroll") => {
                let y = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
                driver.ui.push(iced::Event::Mouse(Mouse::WheelScrolled {
                    delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y },
                }));
            }
            Some("press") => inject(self, Mouse::ButtonPressed(Button::Left), driver.cursor),
            Some("release") => inject(self, Mouse::ButtonReleased(Button::Left), driver.cursor),
            Some("rpress") => inject(self, Mouse::ButtonPressed(Button::Right), driver.cursor),
            Some("rrelease") => inject(self, Mouse::ButtonReleased(Button::Right), driver.cursor),
            Some("scroll") => {
                let y = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
                inject(
                    self,
                    Mouse::WheelScrolled {
                        delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y },
                    },
                    driver.cursor,
                );
            }
            Some("shot") => {
                if let Some(path) = parts.next() {
                    let path = path.to_string();
                    return iced::window::latest()
                        .and_then(iced::window::screenshot)
                        .map(move |shot| Message::DebugWriteShot(shot, path.clone()));
                }
            }
            Some("meshdump") => self.debug_meshdump(),
            Some("dump") => self.debug_dump(),
            Some("msg") => {
                if let Some(message) = parts.next().and_then(|name| self.debug_message(name)) {
                    return self.update(message);
                }
            }
            _ => {}
        }
        iced::Task::none()
    }

    /// Logs the pickable mesh of the current document: faces, edges, and
    /// their names, for debugging picking issues.
    #[cfg(not(target_arch = "wasm32"))]
    fn debug_meshdump(&self) {
        let built = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.data_uuid)
            .unwrap()
            .persistent
            .build();
        let mesh = modeling_workspace::viewport::scene_nodes::rich_mesh(&built);
        log::error!(
            "meshdump: faces={} edges={} unnamed={}",
            mesh.faces.len(),
            mesh.edges.len(),
            mesh.unnamed
        );
        for edge in &mesh.edges {
            let first = edge.polyline.first();
            let last = edge.polyline.last();
            log::error!(
                "meshdump edge: {:?} pts={} {first:?}..{last:?}",
                edge.name.tag,
                edge.polyline.len()
            );
        }
    }

    /// Logs pick and selection state, including hover and selected names.
    #[cfg(not(target_arch = "wasm32"))]
    fn debug_dump(&self) {
        let state = self.viewport.state.plugin_state::<ModelingViewportState>();
        log::error!(
            "debug dump: edge_pick_for={:?} region_pick_for={:?} state={:?}",
            self.edge_pick_for,
            self.region_pick_for,
            state.as_ref().map(|s| (
                s.pick_mode,
                s.selected.len(),
                s.hovered.is_some(),
                s.sketch_selection.clone(),
                s.picked_regions.len(),
                s.tool_state.pending.len(),
            ))
        );
        if let Some(s) = state {
            log::error!("debug dump hovered: {:?}", s.hovered);
            for pick in &s.selected {
                log::error!("debug dump selected: {:?} {:?}", pick.kind, pick.name);
            }
        }
    }

    /// Maps a debug command name to an application message.
    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::too_many_lines)]
    fn debug_message(&self, name: &str) -> Option<Message> {
        let (head, arg) = name.split_once(':').unwrap_or((name, ""));
        let nth_step = |n: &str| {
            let steps = self.steps();
            n.parse::<usize>()
                .ok()
                .and_then(|i| steps.get(i).map(|s| s.id))
        };
        Some(match head {
            "add" => Message::AddStep(match arg {
                "sketch" => StepKind::Sketch,
                "extrude" => StepKind::Extrude,
                "fillet" => StepKind::Fillet,
                "chamfer" => StepKind::Chamfer,
                "hole" => StepKind::Hole,
                "datum" => StepKind::Datum,
                "shell" => StepKind::Shell,
                "revolve" => StepKind::Revolve,
                "sweep" => StepKind::Sweep,
                "loft" => StepKind::Loft,
                "pattern" => StepKind::Pattern,
                _ => return None,
            }),
            "plane" => match arg {
                "face" => return self.picked_face_plane(),
                _ => Message::SetSketchPlane(SketchPlane::World(match arg {
                    "xy" => Plane::XY,
                    "yz" => Plane::YZ,
                    "xz" => Plane::XZ,
                    _ => return None,
                })),
            },
            "tool" => Message::SetTool(match arg {
                "select" => SketchTool::Select,
                "line" => SketchTool::Line,
                "rect" => SketchTool::Rectangle,
                "circle" => SketchTool::Circle,
                "arc" => SketchTool::Arc,
                "trim" => SketchTool::Trim,
                "extend" => SketchTool::Extend,
                _ => return None,
            }),
            "select" => Message::SelectStep(nth_step(arg)?),
            "opendoc" => {
                let mut docs: Vec<(String, project::DocumentId)> = self
                    .project_view
                    .documents()
                    .map(|d| (d.name().into_owned(), d.id))
                    .collect();
                docs.sort();
                Message::OpenDocument(docs.get(arg.parse::<usize>().ok()?)?.1)
            }
            "edit" => Message::EnterSketch(nth_step(arg)?),
            "esketch" => Message::SetExtrudeSketch(nth_step(arg)?),
            "value" => Message::ValueInput(arg.into()),
            "commit" => Message::CommitValue,
            "extent" => Message::SetExtrudeExtent(match arg {
                "blind" => ExtentKind::Blind,
                "symmetric" => ExtentKind::Symmetric,
                "through" => ExtentKind::ThroughAll,
                "topicked" => ExtentKind::UpToPickedFace,
                _ => return None,
            }),
            "emode" => Message::SetExtrudeMode(match arg {
                "add" => ExtrudeMode::Add,
                "subtract" => ExtrudeMode::Subtract,
                "newbody" => ExtrudeMode::NewBody,
                _ => return None,
            }),
            "constraint" => {
                let selection = self
                    .viewport
                    .state
                    .plugin_state::<ModelingViewportState>()
                    .map(|s| s.sketch_selection)
                    .unwrap_or_default();
                let (_, sketch) = self.active_sketch()?;
                let constraint = available_constraints(&sketch, &selection)
                    .into_iter()
                    .find(|(label, _)| label.eq_ignore_ascii_case(arg))?
                    .1?;
                Message::AddConstraint(constraint)
            }
            "pick_edges" => Message::PickEdges,
            "pick_regions" => Message::PickRegions,
            "done" => Message::FinishPick,
            "use_faces" => Message::UseSelectedFaces,
            "dim" => {
                let (_, sketch) = self.active_sketch()?;
                let dims: Vec<Uuid> = sketch
                    .constraints
                    .iter()
                    .filter(|(_, c)| {
                        matches!(
                            c,
                            SketchConstraint::Distance { .. }
                                | SketchConstraint::Radius { .. }
                                | SketchConstraint::Angle { .. }
                        )
                    })
                    .map(|(i, _)| *i)
                    .collect();
                Message::SelectDimension(*dims.get(arg.parse::<usize>().ok()?)?)
            }
            "selcon" => {
                let (_, sketch) = self.active_sketch()?;
                Message::SelectConstraint(sketch.constraints.get(arg.parse::<usize>().ok()?)?.0)
            }
            "delcon" => Message::DeleteConstraint,
            "dimval" => Message::DimensionInput(arg.into()),
            "save" => Message::SaveProject,
            "docname" => Message::DocRenameDraft(arg.into()),
            "doccommit" => Message::CommitDocRename,
            "home" => Message::ShowProjects,
            "doctab" => Message::ShowDocument,
            "newproject" => Message::NewProject(arg.into()),
            "newpart" => Message::NewPartDocument,
            "newassembly" => Message::NewAssemblyDocument,
            "offx" => Message::OffsetDraft(0, arg.into()),
            "offy" => Message::OffsetDraft(1, arg.into()),
            "offz" => Message::OffsetDraft(2, arg.into()),
            "offcommit" => Message::CommitOffset,
            "place" => {
                let n: usize = arg.parse().ok()?;
                let mut docs: Vec<(String, project::DocumentId)> = self
                    .project_view
                    .documents()
                    .filter(|d| d.open_data_by_type::<ModelingModule>().next().is_some())
                    .map(|d| (d.name().into_owned(), d.id))
                    .collect();
                docs.sort();
                Message::PlacePart(docs.get(n)?.1)
            }
            "inst" => {
                let n: usize = arg.parse().ok()?;
                Message::SelectInstance(self.assembly()?.instances.get(n)?.id)
            }
            "matefix" => Message::AddFixedMate,
            "fasten" => {
                let n: usize = arg.parse().ok()?;
                Message::FastenTo(self.assembly()?.instances.get(n)?.id)
            }
            "matedist" => {
                let n: usize = arg.parse().ok()?;
                Message::DistanceTo(self.assembly()?.instances.get(n)?.id)
            }
            "mateaxis" => Message::MateAxis(arg.parse().ok()?),
            "mateval" => Message::MateValue(arg.into()),
            "dimcommit" => Message::CommitDimension,
            "escape" => Message::Escape,
            "accept" => Message::AcceptStep,
            "cancel" => Message::CancelStep,
            "finish" => Message::LeaveSketch,
            "undo" => Message::Undo,
            "redo" => Message::Redo,
            "delete" => Message::DeleteStep,
            _ => return None,
        })
    }

    /// Commits one persistent transaction and refreshes the project view.
    fn commit_tx(&mut self, tx: ModelingTransaction) {
        self.commit(|data, cb| {
            data.apply_persistent(tx, cb);
        });
    }

    /// Commits one batch of recorded changes and refreshes the project view.
    fn commit(
        &mut self,
        record: impl FnOnce(&project::DataView<ModelingModule>, &mut project::ChangeBuilder),
    ) {
        let data = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.data_uuid)
            .unwrap();
        let mut cb = project::ChangeBuilder::from(&data);
        record(&data, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
        self.project_view = Arc::new(self.project.create_view(&self.reg).unwrap());
    }

    /// Steps the change log one entry back or forward.
    fn undo_redo(&mut self, undo: bool) {
        if undo {
            self.project.undo();
        } else {
            self.project.redo();
        }
        self.project_view = Arc::new(self.project.create_view(&self.reg).unwrap());
        // Undo can remove the sketch being edited: leave sketch mode
        // instead of editing a step that no longer exists.
        if let Some(active) = self.session().active_sketch {
            if !self.steps().iter().any(|s| s.id == active) {
                self.commit_session(SessionChange::LeaveSketch);
            }
        }
        // The selected step can vanish the same way, taking its dialog.
        if let Some(selected) = self.selected_step {
            if !self.steps().iter().any(|s| s.id == selected) {
                self.selected_step = None;
                self.pending_step = None;
            }
        }
    }

    /// Enters sketch edit mode, ending any pick aimed at another step.
    fn enter_sketch(&mut self, step_id: Uuid) {
        self.finish_stale_pick();
        self.commit_session(SessionChange::EnterSketch(step_id));
    }

    /// Commits one session change through the normal pipeline.
    fn commit_session(&mut self, change: SessionChange) {
        self.commit(|data, cb| {
            data.apply_session(change, cb);
        });
    }

    /// The session state as seen by the current project view.
    fn session(&self) -> modeling_module::session_data::SessionData {
        self.project_view
            .open_data_by_id::<ModelingModule>(self.data_uuid)
            .unwrap()
            .session_data
            .clone()
    }

    fn update(&mut self, message: Message) -> iced::Task<Message> {
        match message {
            Message::Tick => return self.tick(),
            Message::EnterSketch(step_id) => self.enter_sketch(step_id),
            Message::LeaveSketch => self.commit_session(SessionChange::LeaveSketch),
            Message::ToggleDesignPanel => self.design_collapsed = !self.design_collapsed,
            Message::ToggleStepVisibility(step_id) => {
                self.commit_session(SessionChange::ToggleStepVisibility(step_id));
            }
            Message::ToggleConstruction => self.toggle_construction(),
            Message::ProjectSelectedEdges => self.project_selected_edges(),
            Message::SetTool(tool) => self.commit_session(SessionChange::SetTool(tool)),
            Message::AddConstraint(_)
            | Message::SelectDimension(_)
            | Message::SelectConstraint(_)
            | Message::DeleteConstraint
            | Message::DeleteDimension
            | Message::DimensionInput(_) => self.update_constraints(message),
            Message::AcceptStep
            | Message::CancelStep
            | Message::Escape
            | Message::SelectStep(_)
            | Message::MoveStepUp
            | Message::MoveStepDown
            | Message::DeleteStep => self.update_tree(&message),
            Message::AddStep(_)
            | Message::ValueInput(_)
            | Message::CommitValue
            | Message::SetExtrudeSketch(_)
            | Message::SetExtrudeExtent(_)
            | Message::SetExtrudeMode(_)
            | Message::UseWholeBody
            | Message::PickEdges
            | Message::PickRegions
            | Message::FinishPick
            | Message::UseSelectedFaces
            | Message::SetRevolveSketch(_)
            | Message::SetRevolveAxis(_)
            | Message::SetSweepProfileSketch(_)
            | Message::SetSweepPathSketch(_)
            | Message::SetSweepPathEntity(_)
            | Message::AddLoftSection(_)
            | Message::ClearLoftSections
            | Message::SetPatternSource(_)
            | Message::SetPatternMirror(_)
            | Message::SetPatternLinear(_)
            | Message::SetPatternCircular(_)
            | Message::SetSketchPlane(_) => self.update_params(&message),
            Message::StartDocRename | Message::DocRenameDraft(_) | Message::CommitDocRename => {
                self.update_doc_rename(message);
            }
            Message::ShowProjects
            | Message::ShowDocument
            | Message::HomeBack
            | Message::HomeSearch(_)
            | Message::OpenCollection(_)
            | Message::OpenProjectFile(_)
            | Message::NewProject(_)
            | Message::OpenDocument(_)
            | Message::NewPartDocument
            | Message::NewAssemblyDocument
            | Message::SaveProject
            | Message::OpenProject
            | Message::ExportStep => self.update_files(message),
            Message::PlacePart(_)
            | Message::RemoveInstance(_)
            | Message::SelectInstance(_)
            | Message::OffsetDraft(_, _)
            | Message::CommitOffset => self.update_assembly(message),
            Message::AddFixedMate
            | Message::FastenTo(_)
            | Message::DistanceTo(_)
            | Message::MateAxis(_)
            | Message::MateValue(_)
            | Message::RemoveMate(_) => self.update_mates(message),
            Message::RollbackDragStart | Message::RollbackDragEnd | Message::RollbackHover(_) => {
                self.update_rollback(&message);
            }
            Message::Undo | Message::Redo => self.undo_redo(matches!(message, Message::Undo)),
            #[cfg(not(target_arch = "wasm32"))]
            Message::DebugWriteShot(shot, path) => {
                debug_driver::write_raw_screenshot(&shot, &path);
            }
            Message::RenameDraft(text) => self.rename_draft = text,
            Message::CommitRename => {
                if let Some(id) = self.selected_step {
                    if !self.rename_draft.is_empty() {
                        self.commit_tx(ModelingTransaction::Rename(
                            modeling_module::persistent_data::Rename {
                                id,
                                new_name: self.rename_draft.clone(),
                            },
                        ));
                    }
                }
            }
            Message::CommitDimension => self.commit_dimension(),
        }
        iced::Task::none()
    }

    /// Applies the edited dimension value to its constraint.
    fn commit_dimension(&mut self) {
        let (Some(id), Some(value)) =
            (self.selected_dimension, parse_length(&self.dimension_input))
        else {
            return;
        };
        self.commit_sketch_change_with_resolve(SketchChange::SetConstraintValue { id, value });
    }

    /// Saves the project through a blocking native dialog.
    // ponytail: blocking dialog, switch to rfd async + iced Task if it bothers
    fn save_project(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            // A project loaded from or already saved to a file writes back
            // in place, only unsaved projects ask where to go.
            let path = if let Some(path) = &self.project_path {
                path.clone()
            } else {
                let Some(path) = rfd::FileDialog::new()
                    .add_filter("CADara project", &["cadara"])
                    .save_file()
                else {
                    return;
                };
                self.project_path = Some(path.clone());
                path
            };
            match ui::files::serialize_project(&self.project) {
                Ok(bytes) => {
                    if let Err(e) = std::fs::write(&path, bytes) {
                        log::error!("saving failed: {e}");
                    }
                }
                Err(e) => log::error!("serialization failed: {e}"),
            }
        }
    }

    /// Opens a project through a blocking native dialog. Failures log and
    /// leave the current project untouched.
    fn open_project(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter("CADara project", &["cadara"])
                .pick_file()
            else {
                return;
            };
            match self.try_load(&path) {
                Ok(()) => {}
                Err(e) => log::error!("loading failed: {e}"),
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn try_load(&mut self, path: &std::path::Path) -> Result<(), ui::files::LoadError> {
        let bytes = std::fs::read(path)?;
        let mut project = ui::files::deserialize_project(&bytes, &self.reg)?;
        // Undo must not unwind the load itself.
        project.reset_session();
        let view = Arc::new(project.create_view(&self.reg).unwrap());
        // The first ModelingModule data becomes the edited model.
        let data_uuid = view
            .open_data_by_type::<ModelingModule>()
            .next()
            .map(|d| d.id)
            .expect("a CADara project holds one modeling data");
        self.project = project;
        self.document_id = view
            .documents()
            .find(|d| d.open_data_by_id::<ModelingModule>(data_uuid).is_some())
            .map_or(self.document_id, |d| d.id);
        self.project_view = view;
        self.data_uuid = data_uuid;
        self.selected_step = None;
        self.edge_pick_for = None;
        self.region_pick_for = None;
        self.project_path = Some(path.to_path_buf());
        self.assembly_data = None;
        // The viewport plugin binds one data id: rebind it to the loaded
        // project's data.
        self.rebuild_viewport();
        // Leave any sketch mode from the previous project.
        self.commit(|data, cb| {
            data.apply_session(SessionChange::LeaveSketch, cb);
        });
        Ok(())
    }

    /// Exports the current body as a STEP file (native only).
    fn export_step(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter("STEP", &["step", "stp"])
                .save_file()
            else {
                return;
            };
            let Some(data) = self
                .project_view
                .open_data_by_id::<ModelingModule>(self.data_uuid)
            else {
                return;
            };
            let shape = data.persistent.shape();
            match path.to_str().map(|p| shape.write_step(p)) {
                Some(Ok(())) => {}
                Some(Err(e)) => log::error!("STEP export failed: {e}"),
                None => log::error!("STEP export failed: invalid path"),
            }
        }
    }

    /// Parameter-panel message handling: add steps, edit values, pick flows.
    #[allow(clippy::too_many_lines)]
    fn update_params(&mut self, message: &Message) {
        match message {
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
                // boundaries become fillet/chamfer edges.
                let face_plane = matches!(kind, StepKind::Sketch)
                    .then(|| self.picked_face_sketch_plane())
                    .flatten();
                let edge_target = matches!(kind, StepKind::Fillet | StepKind::Chamfer)
                    .then(|| self.selected_face_edge_refs())
                    .filter(|refs| !refs.is_empty());
                let consumed = face_plane.is_some() || edge_target.is_some();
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
                // A new extrude binds to the latest sketch and goes straight
                // into region picking: the sketch's areas are the natural
                // first thing to choose.
                if matches!(kind, StepKind::Extrude) {
                    let last_sketch = self
                        .steps()
                        .iter()
                        .rev()
                        .find(|s| matches!(s.operation, ModelingOperation::Sketch(_)))
                        .map(|s| s.id);
                    if let Some(sketch_id) = last_sketch {
                        self.commit_tx(ModelingTransaction::EditExtrude {
                            step_id: id,
                            change: ExtrudeChange::SetSketchId(sketch_id),
                        });
                        self.start_region_pick(id, sketch_id);
                    }
                }
            }
            Message::ValueInput(text) => self.value_input.clone_from(text),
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
                    self.commit_tx(ModelingTransaction::EditExtrude {
                        step_id,
                        change: ExtrudeChange::SetSketchId(*sketch_id),
                    });
                }
            }
            Message::SetExtrudeExtent(kind) => {
                let Some(step_id) = self.selected_step else {
                    return;
                };
                let depth = parse_length(&self.value_input).unwrap_or(1.0);
                let extent = match kind {
                    ExtentKind::Blind => Some(ExtrudeExtent::Blind { depth }),
                    ExtentKind::Symmetric => Some(ExtrudeExtent::Symmetric { depth }),
                    ExtentKind::ThroughAll => Some(ExtrudeExtent::ThroughAll),
                    ExtentKind::UpToPickedFace => self
                        .picked_face_ref()
                        .map(|r| ExtrudeExtent::UpToFace(Box::new(r))),
                };
                if let Some(extent) = extent {
                    self.commit_tx(ModelingTransaction::EditExtrude {
                        step_id,
                        change: ExtrudeChange::SetExtent(extent),
                    });
                }
            }
            Message::SetExtrudeMode(mode) => {
                let Some(step_id) = self.selected_step else {
                    return;
                };
                let kind = self
                    .steps()
                    .into_iter()
                    .find(|s| s.id == step_id)
                    .map(|s| s.operation);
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
                    self.commit_tx(ModelingTransaction::EditExtrude {
                        step_id,
                        change: ExtrudeChange::SetMode(*mode),
                    });
                }
            }
            Message::UseWholeBody => {
                if let Some(step_id) = self.selected_step {
                    self.commit_tx(ModelingTransaction::EditFillet {
                        step_id,
                        change: FilletChange::SetTarget(FilletTarget::WholeBody),
                    });
                }
            }
            Message::PickEdges => {
                self.edge_pick_for = self.selected_step;
                self.viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.pick_mode = PickMode::Edges;
                        s.selected.clear();
                    });
            }
            Message::PickRegions => {
                let Some(step_id) = self.selected_step else {
                    return;
                };
                let Some(ModelingOperation::Extrude(extrude)) = self
                    .steps()
                    .into_iter()
                    .find(|s| s.id == step_id)
                    .map(|s| s.operation)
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
    fn picked_face_ref(&self) -> Option<TopoRef> {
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
    fn selected_face_refs(&self) -> Vec<TopoRef> {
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

    /// Constraint and dimension editing messages.
    fn update_constraints(&mut self, message: Message) {
        match message {
            Message::AddConstraint(constraint) => {
                self.commit_sketch_change_with_resolve(SketchChange::AddConstraint {
                    id: Uuid::new_v4(),
                    constraint,
                });
            }
            Message::SelectDimension(id) => {
                self.selected_dimension = Some(id);
                self.dimension_input = self
                    .active_sketch()
                    .and_then(|(_, sketch)| dimension_value(&sketch, id))
                    .map(|v| format!("{v}"))
                    .unwrap_or_default();
            }
            Message::SelectConstraint(id) => {
                self.selected_constraint = (self.selected_constraint != Some(id)).then_some(id);
            }
            Message::DeleteConstraint | Message::DeleteDimension => {
                let id = if matches!(message, Message::DeleteConstraint) {
                    self.selected_constraint.take()
                } else {
                    self.selected_dimension.take()
                };
                if let Some(id) = id {
                    self.commit_sketch_change_with_resolve(SketchChange::DeleteConstraint { id });
                }
                self.selected_dimension = None;
            }
            Message::DimensionInput(text) => self.dimension_input = text,
            _ => {}
        }
    }

    /// Escape backs out: leaves pick modes without applying, clears
    /// in-progress tool clicks, drops every selection.
    fn escape(&mut self) {
        self.cancel_pick();
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.sketch_selection.clear();
                s.tool_state = modeling_workspace::viewport::sketch_mode::ToolState::default();
            });
        self.pending_step = None;
        self.selected_step = None;
        self.selected_dimension = None;
        self.selected_constraint = None;
    }

    /// Enters region picking for an extrude in its sketch's display.
    fn start_region_pick(&mut self, step_id: Uuid, sketch_id: Uuid) {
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

    /// Screen-anchored dimension labels of the active sketch: id, text,
    /// and the projected anchor position.
    fn dimension_labels(&self) -> Vec<(Uuid, String, iced::Point)> {
        let Some((_, sketch)) = self.active_sketch() else {
            return vec![];
        };
        let Some(state) = self.viewport.state.plugin_state::<ModelingViewportState>() else {
            return vec![];
        };
        let Some(frame) = state.last_sketch_frame.clone() else {
            return vec![];
        };
        let bounds = self.viewport.bounds();
        let point = |id: &Uuid| {
            sketch
                .points
                .iter()
                .find(|(i, _)| i == id)
                .map(|(_, p)| p.pos)
        };
        let mut out = Vec::new();
        for (id, constraint) in &sketch.constraints {
            let (anchor, label) = match constraint {
                SketchConstraint::Distance { a, b, value } => {
                    let (Some(a), Some(b)) = (point(a), point(b)) else {
                        continue;
                    };
                    (
                        modeling_module::operation::sketch::Point2D::new(
                            f64::midpoint(a.x, b.x),
                            f64::midpoint(a.y, b.y),
                        ),
                        format!("{value:.3}"),
                    )
                }
                SketchConstraint::Radius { entity, value } => {
                    let center = sketch.entities.iter().find_map(|(i, e)| match e {
                        SketchEntity::Circle { center, radius } if i == entity => {
                            Some((point(center)?, *radius))
                        }
                        _ => None,
                    });
                    let Some((c, radius)) = center else {
                        continue;
                    };
                    let half = radius * std::f64::consts::FRAC_1_SQRT_2 / 2.0;
                    (
                        modeling_module::operation::sketch::Point2D::new(c.x + half, c.y + half),
                        format!("R{value:.3}"),
                    )
                }
                _ => continue,
            };
            let world = frame.lift(anchor);
            if let Some(pos) = state
                .camera
                .world_to_screen([world.x(), world.y(), world.z()], bounds)
            {
                out.push((*id, label, pos));
            }
        }
        out
    }

    /// Screen-anchored glyphs for the active sketch's geometric
    /// constraints (dimensional ones render as value pills instead).
    fn constraint_glyphs(&self) -> Vec<(Uuid, &'static str, iced::Point)> {
        let Some((_, sketch)) = self.active_sketch() else {
            return vec![];
        };
        let Some(state) = self.viewport.state.plugin_state::<ModelingViewportState>() else {
            return vec![];
        };
        let Some(frame) = state.last_sketch_frame.clone() else {
            return vec![];
        };
        let bounds = self.viewport.bounds();
        let point = |id: &Uuid| {
            sketch
                .points
                .iter()
                .find(|(i, _)| i == id)
                .map(|(_, p)| p.pos)
        };
        // Lines anchor at their midpoint, circles left of center.
        let entity_anchor = |id: &Uuid| {
            sketch.entities.iter().find_map(|(i, e)| {
                if i != id {
                    return None;
                }
                match e {
                    SketchEntity::Line { start, end } => {
                        let (a, b) = (point(start)?, point(end)?);
                        Some(modeling_module::operation::sketch::Point2D::new(
                            f64::midpoint(a.x, b.x),
                            f64::midpoint(a.y, b.y),
                        ))
                    }
                    SketchEntity::Circle { center, radius } => {
                        let c = point(center)?;
                        let half = radius * std::f64::consts::FRAC_1_SQRT_2 / 2.0;
                        Some(modeling_module::operation::sketch::Point2D::new(
                            c.x - half,
                            c.y + half,
                        ))
                    }
                    SketchEntity::Arc { center, .. } => point(center),
                    SketchEntity::ProjectedEdge { .. } => None,
                }
            })
        };
        let mut out = Vec::new();
        for (id, constraint) in &sketch.constraints {
            use SketchConstraint as C;
            let (glyph, anchors) = match constraint {
                C::Horizontal { line } => ("H", vec![entity_anchor(line)]),
                C::Vertical { line } => ("V", vec![entity_anchor(line)]),
                C::Parallel { a, b } => ("\u{2225}", vec![entity_anchor(a), entity_anchor(b)]),
                C::Perpendicular { a, b } => ("\u{22a5}", vec![entity_anchor(a), entity_anchor(b)]),
                C::EqualLength { a, b } => ("=", vec![entity_anchor(a), entity_anchor(b)]),
                C::Tangent { a, b } => ("\u{25e0}", vec![entity_anchor(a), entity_anchor(b)]),
                C::Coincident { a, .. } => ("\u{2299}", vec![point(a)]),
                C::PointOnEntity { point: p, .. } => ("\u{2295}", vec![point(p)]),
                C::Symmetric { a, .. } => ("S", vec![point(a)]),
                C::Midpoint { point: p, .. } => ("M", vec![point(p)]),
                C::Distance { .. } | C::Radius { .. } | C::Angle { .. } => continue,
            };
            for anchor in anchors.into_iter().flatten() {
                let world = frame.lift(anchor);
                if let Some(pos) = state
                    .camera
                    .world_to_screen([world.x(), world.y(), world.z()], bounds)
                {
                    out.push((*id, glyph, pos));
                }
            }
        }
        out
    }

    /// Mirrors the selected step into the viewport preview tint: red for
    /// material-removing steps, green otherwise, none for sketches/datums.
    fn sync_preview(&self) {
        let preview = self.selected_step.and_then(|id| {
            let steps = self.steps();
            let step = steps.iter().find(|s| s.id == id)?;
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

    /// Boundary edge references of every selected face, resolved on the
    /// freshly built model.
    fn selected_face_edge_refs(&self) -> Vec<TopoRef> {
        let faces: Vec<modeling_module::topo::name::Fingerprint> = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| {
                s.selected
                    .iter()
                    .filter(|p| p.kind == modeling_module::topo::name::SubshapeKind::Face)
                    .map(|p| p.fingerprint)
                    .collect()
            })
            .unwrap_or_default();
        if faces.is_empty() {
            return vec![];
        }
        self.project_view
            .open_data_by_id::<ModelingModule>(self.data_uuid)
            .unwrap()
            .persistent
            .build()
            .face_boundary_edges(&faces)
    }

    /// The sketch plane on the selected face, when exactly one is selected.
    fn picked_face_sketch_plane(&self) -> Option<SketchPlane> {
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
    fn picked_face_plane(&self) -> Option<Message> {
        Some(Message::SetSketchPlane(self.picked_face_sketch_plane()?))
    }

    /// Flips the construction flag of every selected sketch entity.
    fn toggle_construction(&mut self) {
        let Some((step_id, sketch)) = self.active_sketch() else {
            return;
        };
        let selection = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.sketch_selection)
            .unwrap_or_default();
        let changes: Vec<SketchChange> = selection
            .iter()
            .filter_map(|pick| match pick {
                SketchPick::Entity(id) => Some(SketchChange::SetConstruction {
                    id: *id,
                    construction: !sketch.construction.contains(id),
                }),
                SketchPick::Point(_) => None,
            })
            .collect();
        if changes.is_empty() {
            return;
        }
        self.commit(|data, cb| {
            for change in changes {
                data.apply_persistent(ModelingTransaction::EditSketch { step_id, change }, cb);
            }
        });
    }

    /// Adds projected-edge entities for the model edges picked before the
    /// sketch was opened.
    fn project_selected_edges(&mut self) {
        let Some((step_id, _)) = self.active_sketch() else {
            return;
        };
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
        if refs.is_empty() {
            return;
        }
        self.commit(|data, cb| {
            for reference in refs {
                data.apply_persistent(
                    ModelingTransaction::EditSketch {
                        step_id,
                        change: SketchChange::AddEntity {
                            id: Uuid::new_v4(),
                            entity: SketchEntity::ProjectedEdge {
                                reference: Box::new(reference),
                            },
                        },
                    },
                    cb,
                );
            }
        });
    }

    /// Commits an edit to the selected pattern step.
    fn edit_pattern(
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
    fn parsed_count_value(&self, default_count: u32, default_value: f64) -> (u32, f64) {
        self.value_input
            .split_once(',')
            .and_then(|(c, v)| Some((c.trim().parse().ok()?, v.trim().parse().ok()?)))
            .unwrap_or((default_count, default_value))
    }

    /// Finishes an in-progress pick when the user moves on to other work,
    /// so no stale pick banner outlives its step.
    fn finish_stale_pick(&mut self) {
        if self.region_pick_for.is_some() || self.edge_pick_for.is_some() {
            self.finish_pick();
        }
    }

    /// Drops an active pick session without applying it.
    fn cancel_pick(&mut self) {
        self.edge_pick_for = None;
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
    fn finish_pick(&mut self) {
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
            if !refs.is_empty() {
                let kind = self
                    .steps()
                    .into_iter()
                    .find(|s| s.id == step_id)
                    .map(|s| s.operation);
                match kind {
                    Some(ModelingOperation::Chamfer(_)) => {
                        self.commit_tx(ModelingTransaction::EditChamfer {
                            step_id,
                            change: modeling_module::operation::chamfer::ChamferChange::SetTarget(
                                modeling_module::operation::chamfer::ChamferTarget::Edges(refs),
                            ),
                        });
                    }
                    _ => {
                        self.commit_tx(ModelingTransaction::EditFillet {
                            step_id,
                            change: FilletChange::SetTarget(FilletTarget::Edges(refs)),
                        });
                    }
                }
            }
        }
        if let Some(step_id) = self.region_pick_for.take() {
            let picked = self
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .map(|s| s.picked_regions)
                .unwrap_or_default();
            let selection = if picked.is_empty() {
                RegionSelection::All
            } else {
                RegionSelection::Regions(picked)
            };
            self.commit(|data, cb| {
                data.apply_persistent(
                    ModelingTransaction::EditExtrude {
                        step_id,
                        change: ExtrudeChange::SetRegions(selection),
                    },
                    cb,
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

    /// Applies a sketch change plus the `MovePoint`s that keep the geometry
    /// satisfying its constraints, in one undo step.
    fn commit_sketch_change_with_resolve(&mut self, change: SketchChange) {
        if let Some((step_id, mut sketch)) = self.active_sketch() {
            sketch.apply_change(change.clone());
            let moves = converged_moves(&sketch);
            self.commit(|data, cb| {
                data.apply_persistent(ModelingTransaction::EditSketch { step_id, change }, cb);
                for change in moves {
                    data.apply_persistent(ModelingTransaction::EditSketch { step_id, change }, cb);
                }
            });
        }
    }

    /// Feature-tree message handling: select, reorder, delete.
    /// Document title rename lifecycle: press the title, edit the draft,
    /// submit to commit.
    fn update_doc_rename(&mut self, message: Message) {
        match message {
            Message::StartDocRename => self.doc_rename = Some(self.document_name()),
            Message::DocRenameDraft(draft) => self.doc_rename = Some(draft),
            Message::CommitDocRename => {
                let Some(name) = self.doc_rename.take() else {
                    return;
                };
                let trimmed = name.trim();
                if trimmed.is_empty() {
                    return;
                }
                let mut cb = project::ChangeBuilder::from(self.project_view.as_ref());
                if let Some(doc) = self.project_view.open_document(self.document_id) {
                    doc.rename(&mut cb, trimmed);
                }
                self.project.apply_changes(cb, &self.reg).unwrap();
                self.project_view = Arc::new(self.project.create_view(&self.reg).unwrap());
            }
            _ => {}
        }
    }

    /// File actions and Projects-tab navigation.
    fn update_files(&mut self, message: Message) {
        match message {
            Message::SaveProject => self.save_project(),
            Message::OpenProject => self.open_project(),
            Message::ExportStep => self.export_step(),
            other => self.update_home(other),
        }
    }

    /// Commits one change to the open assembly's data.
    fn commit_assembly(
        &mut self,
        record: impl FnOnce(&project::DataView<AssemblyModule>, &mut project::ChangeBuilder),
    ) {
        let Some(assembly_data) = self.assembly_data else {
            return;
        };
        let Some(data) = self
            .project_view
            .open_data_by_id::<AssemblyModule>(assembly_data)
        else {
            return;
        };
        let mut cb = project::ChangeBuilder::from(&data);
        record(&data, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
        self.project_view = Arc::new(self.project.create_view(&self.reg).unwrap());
    }

    /// The open assembly's saved state.
    fn assembly(&self) -> Option<assembly_module::persistent_data::PersistentData> {
        let data = self
            .project_view
            .open_data_by_id::<AssemblyModule>(self.assembly_data?)?;
        Some(data.persistent.clone())
    }

    /// The open assembly's session state.
    fn assembly_session(&self) -> assembly_module::session_data::SessionData {
        self.assembly_data
            .and_then(|id| self.project_view.open_data_by_id::<AssemblyModule>(id))
            .map(|d| d.session_data.clone())
            .unwrap_or_default()
    }

    /// Assembly editing: placing, removing, and moving part instances.
    fn update_assembly(&mut self, message: Message) {
        use assembly_module::persistent_data::AssemblyTransaction;
        use assembly_module::session_data::SessionChange as AsmSession;
        match message {
            Message::PlacePart(document) => {
                let id = Uuid::new_v4();
                self.offset_draft = std::array::from_fn(|_| "0".to_string());
                self.commit_assembly(|data, cb| {
                    data.apply_persistent(AssemblyTransaction::Place { id, document }, cb);
                    data.apply_session(AsmSession::Select(Some(id)), cb);
                });
            }
            Message::RemoveInstance(id) => {
                self.commit_assembly(|data, cb| {
                    data.apply_persistent(AssemblyTransaction::Remove { id }, cb);
                    data.apply_session(AsmSession::Select(None), cb);
                });
            }
            Message::SelectInstance(id) => {
                let offset = self
                    .assembly()
                    .and_then(|a| a.instances.iter().find(|i| i.id == id).map(|i| i.offset))
                    .unwrap_or_default();
                self.offset_draft = offset.map(|v| format!("{v}"));
                self.commit_assembly(|data, cb| {
                    data.apply_session(AsmSession::Select(Some(id)), cb);
                });
            }
            Message::OffsetDraft(axis, text) => {
                if axis < 3 {
                    self.offset_draft[axis] = text;
                }
            }
            Message::CommitOffset => {
                let Some(id) = self.assembly_session().selected else {
                    return;
                };
                let mut offset = [0.0; 3];
                for (slot, draft) in offset.iter_mut().zip(&self.offset_draft) {
                    if draft.trim().is_empty() {
                        continue;
                    }
                    let Some(value) = parse_length(draft) else {
                        return;
                    };
                    *slot = value;
                }
                self.commit_assembly(|data, cb| {
                    data.apply_persistent(AssemblyTransaction::SetOffset { id, offset }, cb);
                });
            }
            _ => {}
        }
    }

    /// Mate editing of the open assembly.
    fn update_mates(&mut self, message: Message) {
        use assembly_module::persistent_data::{AssemblyTransaction, Mate};
        let selected = self.assembly_session().selected;
        let solved_pos = |id: Uuid| {
            self.assembly()
                .map(|a| a.solve_positions())
                .and_then(|solved| solved.iter().find(|(i, _)| *i == id).map(|(_, p)| *p))
        };
        match message {
            Message::AddFixedMate => {
                let Some(instance) = selected else { return };
                self.commit_assembly(|data, cb| {
                    data.apply_persistent(
                        AssemblyTransaction::Constrain {
                            id: Uuid::new_v4(),
                            mate: Mate::Fixed { instance },
                        },
                        cb,
                    );
                });
            }
            Message::FastenTo(base) => {
                let Some(instance) = selected.filter(|i| *i != base) else {
                    return;
                };
                let (Some(pa), Some(pb)) = (solved_pos(base), solved_pos(instance)) else {
                    return;
                };
                let delta = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
                self.commit_assembly(|data, cb| {
                    data.apply_persistent(
                        AssemblyTransaction::Constrain {
                            id: Uuid::new_v4(),
                            mate: Mate::Fastened {
                                a: base,
                                b: instance,
                                delta,
                            },
                        },
                        cb,
                    );
                });
            }
            Message::DistanceTo(base) => {
                let Some(instance) = selected.filter(|i| *i != base) else {
                    return;
                };
                let axis = self.mate_axis.min(2);
                let value = parse_length(&self.mate_value).or_else(|| {
                    let (pa, pb) = (solved_pos(base)?, solved_pos(instance)?);
                    Some(pb[axis] - pa[axis])
                });
                let Some(value) = value else { return };
                self.commit_assembly(|data, cb| {
                    data.apply_persistent(
                        AssemblyTransaction::Constrain {
                            id: Uuid::new_v4(),
                            mate: Mate::Distance {
                                a: base,
                                b: instance,
                                axis,
                                value,
                            },
                        },
                        cb,
                    );
                });
            }
            Message::MateAxis(axis) => self.mate_axis = axis.min(2),
            Message::MateValue(text) => self.mate_value = text,
            Message::RemoveMate(id) => {
                self.commit_assembly(|data, cb| {
                    data.apply_persistent(AssemblyTransaction::Unconstrain { id }, cb);
                });
            }
            _ => {}
        }
    }

    /// Projects-tab navigation: pages, search, and opening projects,
    /// documents, and new parts.
    fn update_home(&mut self, message: Message) {
        match message {
            Message::ShowProjects => {
                self.active_tab = home::ActiveTab::Projects;
                self.home_listing = home::scan(&home::projects_root());
            }
            Message::ShowDocument => self.active_tab = home::ActiveTab::Document,
            Message::HomeBack => {
                self.home_view = match &self.home_view {
                    home::HomeView::ProjectOverview => {
                        let collection = self
                            .project_path
                            .as_deref()
                            .and_then(|p| self.home_listing.projects.iter().find(|c| c.path == p))
                            .map(|c| c.collection.clone());
                        collection.map_or(home::HomeView::Overview, home::HomeView::Collection)
                    }
                    _ => home::HomeView::Overview,
                };
            }
            Message::HomeSearch(text) => self.home_search = text,
            Message::OpenCollection(name) => self.home_view = home::HomeView::Collection(name),
            #[cfg(not(target_arch = "wasm32"))]
            Message::OpenProjectFile(path) => match self.try_load(&path) {
                Ok(()) => self.home_view = home::HomeView::ProjectOverview,
                Err(e) => log::error!("loading failed: {e}"),
            },
            Message::NewProject(collection) => self.new_project(&collection),
            Message::OpenDocument(document_id) => {
                let (assembly, part) = {
                    let Some(doc) = self.project_view.open_document(document_id) else {
                        return;
                    };
                    let ids = (
                        doc.open_data_by_type::<AssemblyModule>()
                            .next()
                            .map(|v| v.id),
                        doc.open_data_by_type::<ModelingModule>()
                            .next()
                            .map(|v| v.id),
                    );
                    ids
                };
                if let Some(assembly_data) = assembly {
                    self.assembly_data = Some(assembly_data);
                    self.document_id = document_id;
                } else if let Some(data_uuid) = part {
                    self.assembly_data = None;
                    self.document_id = document_id;
                    self.data_uuid = data_uuid;
                } else {
                    return;
                }
                self.selected_step = None;
                self.rebuild_viewport();
                self.active_tab = home::ActiveTab::Document;
            }
            Message::NewAssemblyDocument => {
                let count = self
                    .project_view
                    .documents()
                    .filter(|d| d.open_data_by_type::<AssemblyModule>().next().is_some())
                    .count();
                let mut cb = project::ChangeBuilder::from(self.project_view.as_ref());
                let path = format!("/Assembly {}", count + 1);
                let Ok(path) = project::Path::try_from(path) else {
                    return;
                };
                let mut doc = self.project_view.create_document(&mut cb, path);
                let document_id = doc.id;
                let assembly_data = *doc.create_data::<AssemblyModule>();
                self.project.apply_changes(cb, &self.reg).unwrap();
                self.project_view = Arc::new(self.project.create_view(&self.reg).unwrap());
                self.document_id = document_id;
                self.assembly_data = Some(assembly_data);
                self.selected_step = None;
                self.rebuild_viewport();
                self.active_tab = home::ActiveTab::Document;
            }
            Message::NewPartDocument => {
                let count = self.project_view.documents().count();
                let mut cb = project::ChangeBuilder::from(self.project_view.as_ref());
                let path = format!("/Part {}", count + 1);
                let Ok(path) = project::Path::try_from(path) else {
                    return;
                };
                let mut doc = self.project_view.create_document(&mut cb, path);
                let document_id = doc.id;
                let data_uuid = *doc.create_data::<ModelingModule>();
                self.project.apply_changes(cb, &self.reg).unwrap();
                self.project_view = Arc::new(self.project.create_view(&self.reg).unwrap());
                self.document_id = document_id;
                self.data_uuid = data_uuid;
                self.assembly_data = None;
                self.selected_step = None;
                self.rebuild_viewport();
                self.active_tab = home::ActiveTab::Document;
            }
            _ => {}
        }
    }

    /// Creates a blank project in the collection, saves it, and opens
    /// its overview.
    fn new_project(&mut self, collection: &str) {
        let root = home::projects_root();
        let path = home::new_project_path(&root, collection);
        let (project, view, data_uuid, document_id) = Self::blank_project(&self.reg);
        self.project = project;
        self.project_view = view;
        self.data_uuid = data_uuid;
        self.document_id = document_id;
        self.selected_step = None;
        self.rebuild_viewport();
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            match ui::files::serialize_project(&self.project) {
                Ok(bytes) => {
                    if let Err(e) = std::fs::write(&path, bytes) {
                        log::error!("saving new project failed: {e}");
                    }
                }
                Err(e) => log::error!("serializing new project failed: {e}"),
            }
            self.home_listing = home::scan(&root);
        }
        self.project_path = Some(path);
        self.home_view = home::HomeView::ProjectOverview;
    }

    /// Points the viewport pipeline at the current project and data id.
    /// Required after loading or switching documents: the plugin binds
    /// one data id at construction.
    fn rebuild_viewport(&mut self) {
        let mut viewport = viewport::Viewport::new(self.project_view.clone());
        if let Some(assembly_data) = self.assembly_data {
            let plugin = viewport::DynamicViewportPlugin::new(
                modeling_workspace::viewport::assembly::AssemblyViewportPlugin {
                    data_uuid: assembly_data,
                }
                .into(),
            )
            .unwrap();
            viewport.pipeline.add_dynamic_plugin(plugin).unwrap();
        } else {
            let workspace = modeling_workspace::ModelingWorkspace {
                data_uuid: self.data_uuid,
            };
            let plugin = workspace.viewport_plugins()[0].clone();
            viewport.pipeline.add_dynamic_plugin(plugin).unwrap();
        }
        self.viewport = viewport;
    }

    /// Rollback-bar drag lifecycle: press the handle, hover rows to move
    /// the bar live, release anywhere to drop it.
    fn update_rollback(&mut self, message: &Message) {
        match message {
            Message::RollbackDragStart => self.dragging_rollback = true,
            Message::RollbackDragEnd => self.dragging_rollback = false,
            Message::RollbackHover(rollback)
                if self.dragging_rollback && self.session().rollback != *rollback =>
            {
                let rollback = *rollback;
                self.commit(|data, cb| {
                    data.apply_session(SessionChange::SetRollback(rollback), cb);
                });
            }
            _ => {}
        }
    }

    fn update_tree(&mut self, message: &Message) {
        match message {
            Message::SelectStep(id) => {
                // Selecting another step ends a pick aimed at the old one.
                if self.edge_pick_for.is_some_and(|p| p != *id)
                    || self.region_pick_for.is_some_and(|p| p != *id)
                {
                    self.finish_pick();
                }
                if self.selected_step != Some(*id) {
                    self.value_input.clear();
                }
                self.selected_step = Some(*id);
                self.rename_draft = self
                    .steps()
                    .iter()
                    .find(|s| s.id == *id)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
            }
            Message::MoveStepUp | Message::MoveStepDown => {
                let steps = self.steps();
                let Some(index) = steps.iter().position(|s| Some(s.id) == self.selected_step)
                else {
                    return;
                };
                let target = if matches!(message, Message::MoveStepUp) {
                    ui::tree::reorder_up_target(&steps, index)
                } else {
                    ui::tree::reorder_down_target(&steps, index)
                };
                if let Some(before) = target {
                    self.commit_tx(ModelingTransaction::Reorder(
                        modeling_module::persistent_data::Reorder {
                            id: steps[index].id,
                            before,
                        },
                    ));
                }
            }
            Message::DeleteStep => {
                if let Some(id) = self.selected_step.take() {
                    // A pick aimed at the deleted step dies with it.
                    if self.edge_pick_for == Some(id) || self.region_pick_for == Some(id) {
                        self.cancel_pick();
                    }
                    // Deleting the sketch being edited also leaves sketch mode.
                    if self.session().active_sketch == Some(id) {
                        self.commit(|data, cb| {
                            data.apply_session(SessionChange::LeaveSketch, cb);
                        });
                    }
                    self.commit_tx(ModelingTransaction::Delete(
                        modeling_module::persistent_data::Delete { id },
                    ));
                }
            }
            Message::Escape => self.escape(),
            // Accept keeps the step and closes its dialog. Cancel deletes a
            // still-pending step, otherwise it just closes.
            Message::AcceptStep => {
                if self.region_pick_for.is_some() || self.edge_pick_for.is_some() {
                    self.finish_pick();
                }
                self.pending_step = None;
                self.selected_step = None;
            }
            Message::CancelStep => {
                self.cancel_pick();
                if self.pending_step.take() == self.selected_step {
                    if let Some(id) = self.selected_step.take() {
                        self.commit_tx(ModelingTransaction::Delete(
                            modeling_module::persistent_data::Delete { id },
                        ));
                    }
                }
                self.selected_step = None;
            }
            _ => {}
        }
    }

    /// Steps of the model, cloned from the project view.
    fn steps(&self) -> Vec<modeling_module::persistent_data::Step> {
        self.project_view
            .open_data_by_id::<ModelingModule>(self.data_uuid)
            .unwrap()
            .persistent
            .steps()
            .to_vec()
    }

    /// The sketch currently being edited, cloned from the project view.
    fn active_sketch(&self) -> Option<(Uuid, Sketch)> {
        let data = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.data_uuid)
            .unwrap();
        let step_id = data.session_data.active_sketch?;
        data.persistent
            .steps()
            .iter()
            .find(|s| s.id == step_id)
            .and_then(|s| match &s.operation {
                modeling_module::operation::ModelingOperation::Sketch(sk) => {
                    Some((step_id, sk.clone()))
                }
                _ => None,
            })
    }

    fn view(&self) -> iced::Element<'_, Message> {
        let content = match self.active_tab {
            home::ActiveTab::Projects => self.home_page(),
            home::ActiveTab::Document => self.document_page(),
        };
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(debug) = &self.debug {
            return debug_driver::inject(content, debug.ui.clone());
        }
        content
    }

    /// The Projects tab: tab strip over the projects browser.
    fn home_page(&self) -> iced::Element<'_, Message> {
        let documents: Vec<(project::DocumentId, String, bool)> = {
            let mut docs: Vec<(project::DocumentId, String, bool)> = self
                .project_view
                .documents()
                .map(|d| {
                    let assembly = d.open_data_by_type::<AssemblyModule>().next().is_some();
                    (d.id, d.name().into_owned(), assembly)
                })
                .collect();
            docs.sort_by(|a, b| a.1.cmp(&b.1));
            docs
        };
        let project_name = self.project_path.as_deref().map_or_else(
            || "Unsaved project".to_string(),
            |p| {
                p.file_stem()
                    .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
            },
        );
        iced::widget::column![
            icara::tab_strip(self.tab_bar()),
            home::page(
                &self.home_view,
                &self.home_listing,
                &self.home_search,
                &project_name,
                &documents,
            ),
        ]
        .into()
    }

    /// The document tab: the modeling workspace stack.
    fn document_page(&self) -> iced::Element<'_, Message> {
        use icara::shield;
        use iced::widget::{container, stack};
        use iced::Length::Fill;

        let viewport_shader = iced::widget::shader(&self.viewport)
            .width(Fill)
            .height(Fill);

        // The sketch header is taller (tools plus constraints), push the
        // floating panels below it.
        let panel_top = if self.session().active_sketch.is_some() {
            240.0
        } else {
            140.0
        };
        // Every floating layer is shielded: presses and wheel scrolls on
        // panels, headers, and disabled buttons never reach the viewport.
        let mut layers = stack![viewport_shader];
        if self.assembly_data.is_none() {
            for overlay in self.annotation_overlays() {
                layers = layers.push(overlay);
            }
        }
        layers = layers.push(shield(self.header()));
        let side_panel = if self.assembly_data.is_some() {
            self.assembly_panel()
        } else {
            self.design_panel()
        };
        layers = layers.push(
            container(shield(
                iced::widget::column![self.doc_title(), side_panel]
                    .spacing(8)
                    .width(260),
            ))
            .padding(iced::Padding {
                top: panel_top,
                left: 10.0,
                right: 0.0,
                bottom: 10.0,
            }),
        );
        if let Some(dialog) = self.param_dialog() {
            layers = layers.push(
                container(shield(dialog))
                    .width(Fill)
                    .align_x(iced::alignment::Horizontal::Right)
                    .padding(iced::Padding {
                        top: panel_top,
                        right: 10.0,
                        left: 0.0,
                        bottom: 10.0,
                    }),
            );
        }
        layers.into()
    }

    /// Sketch annotations: dimension pills and constraint glyphs, nudged
    /// apart so overlapping anchors stay readable.
    fn annotation_overlays(&self) -> Vec<iced::Element<'_, Message>> {
        use iced::widget::container;

        let mut annotations: Vec<(Uuid, String, iced::Point, bool)> = self
            .dimension_labels()
            .into_iter()
            .map(|(id, label, pos)| (id, label, pos, true))
            .collect();
        annotations.extend(
            self.constraint_glyphs()
                .into_iter()
                .map(|(id, glyph, pos)| (id, glyph.to_string(), pos, false)),
        );
        for i in 1..annotations.len() {
            let (before, after) = annotations.split_at_mut(i);
            let pos = &mut after[0].2;
            while before
                .iter()
                .any(|(_, _, p, _)| (p.x - pos.x).abs() < 34.0 && (p.y - pos.y).abs() < 14.0)
            {
                pos.y += 16.0;
            }
        }
        let mut overlays = Vec::new();
        for (id, label, pos, dimensional) in annotations {
            let editing = dimensional && self.selected_dimension == Some(id);
            let selected = !dimensional && self.selected_constraint == Some(id);
            let mut row = iced::widget::row![].spacing(2);
            if editing {
                row = row.push(
                    iced::widget::text_input("value", &self.dimension_input)
                        .on_input(Message::DimensionInput)
                        .on_submit(Message::CommitDimension)
                        .size(12)
                        .width(70),
                );
                row = row.push(icara::pill_button(
                    "\u{2715}",
                    Some(Message::DeleteDimension),
                ));
            } else if dimensional {
                row = row.push(icara::pill_button(
                    label,
                    Some(Message::SelectDimension(id)),
                ));
            } else {
                row = row.push(icara::glyph_button(
                    label,
                    selected,
                    Some(Message::SelectConstraint(id)),
                ));
                if selected {
                    row = row.push(icara::pill_button(
                        "\u{2715}",
                        Some(Message::DeleteConstraint),
                    ));
                }
            }
            overlays.push(
                container(row)
                    .padding(iced::Padding {
                        top: (pos.y - 12.0).max(0.0),
                        left: (pos.x + 6.0).max(0.0),
                        right: 0.0,
                        bottom: 0.0,
                    })
                    .into(),
            );
        }
        overlays
    }

    /// Tab bar plus the toolbar groups floating along the top edge.
    fn header(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, row};

        let session = self.session();
        let tabs = self.tab_bar();
        let doc = |glyph, label, message| icara::labeled_button(glyph, label, false, Some(message));
        let document = icara::captioned_group(
            "Document",
            row![
                doc("\u{2913}", "Save", Message::SaveProject),
                doc("\u{2912}", "Open", Message::OpenProject),
                doc("\u{21d7}", "Export", Message::ExportStep),
                doc("\u{21b6}", "Undo", Message::Undo),
                doc("\u{21b7}", "Redo", Message::Redo),
            ]
            .spacing(3),
        );
        let (second, constraints): (
            iced::Element<'_, Message>,
            Option<iced::Element<'_, Message>>,
        ) = if self.assembly_data.is_some() {
            (
                iced::widget::text("Assembly: place parts from the panel")
                    .size(13)
                    .into(),
                None,
            )
        } else if self.region_pick_for.is_some() {
            (self.region_pick_toolbar(), None)
        } else if let Some(active) = session.active_sketch {
            self.sketch_toolbar(active, session.active_tool)
        } else {
            (self.create_toolbar(), None)
        };
        let mut band = column![row![document, second]
            .spacing(14)
            .align_y(iced::Alignment::Start)]
        .spacing(6);
        if let Some(constraints) = constraints {
            band = band.push(constraints);
        }
        column![
            icara::tab_strip(tabs),
            iced::widget::container(band)
                .width(iced::Length::Fill)
                .padding(8)
                .style(icara::header_band_style),
        ]
        .into()
    }

    /// The two top-level tabs, active per the showing view.
    fn tab_bar(&self) -> iced::Element<'_, Message> {
        let on_projects = self.active_tab == home::ActiveTab::Projects;
        iced::widget::row![
            icara::tab("Projects", on_projects, Some(Message::ShowProjects)),
            icara::tab(
                format!("P  {}", self.document_name()),
                !on_projects,
                Some(Message::ShowDocument)
            ),
        ]
        .spacing(4)
        .into()
    }

    /// The step-creation toolbar shown in model mode. Steps that cannot
    /// apply yet (no sketch to extrude, no solid to fillet) render disabled.
    fn create_toolbar(&self) -> iced::Element<'_, Message> {
        use iced::widget::row;
        let steps = self.steps();
        let has_sketch = steps
            .iter()
            .any(|s| matches!(s.operation, ModelingOperation::Sketch(_)));
        let has_solid = steps.iter().any(|s| {
            matches!(
                s.operation,
                ModelingOperation::Extrude(_)
                    | ModelingOperation::Revolve(_)
                    | ModelingOperation::Sweep(_)
                    | ModelingOperation::Loft(_)
            )
        });
        let add = |label, kind, enabled: bool| {
            icara::labeled_button(
                step_glyph(kind),
                label,
                false,
                enabled.then_some(Message::AddStep(kind)),
            )
        };
        icara::captioned_group(
            "Create",
            row![
                add("Sketch", StepKind::Sketch, true),
                add("Extrude", StepKind::Extrude, has_sketch),
                add("Revolve", StepKind::Revolve, has_sketch),
                add("Sweep", StepKind::Sweep, has_sketch),
                add("Loft", StepKind::Loft, has_sketch),
                add("Fillet", StepKind::Fillet, has_solid),
                add("Chamfer", StepKind::Chamfer, has_solid),
                add("Hole", StepKind::Hole, has_solid),
                add("Shell", StepKind::Shell, has_solid),
                add("Pattern", StepKind::Pattern, has_solid),
                add("Datum", StepKind::Datum, true),
            ]
            .spacing(3),
        )
    }

    /// Minimal strip while picking extrude regions: hint, live count,
    /// and the accept/cancel pair.
    fn region_pick_toolbar(&self) -> iced::Element<'_, Message> {
        use iced::widget::{row, text};
        let picked = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or(0, |s| s.picked_regions.len());
        let count = if picked == 0 {
            "none picked yet (all regions extrude)".to_string()
        } else {
            format!("{picked} picked")
        };
        icara::toolbar_group(
            row![
                text(format!("Click the areas to extrude: {count}")).size(13),
                icara::pill_button("Cancel", Some(Message::CancelStep)),
                icara::pill_button("Accept", Some(Message::AcceptStep)),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        )
        .into()
    }

    /// The sketch tool strip plus constraint/status rows while sketching.
    fn sketch_toolbar(
        &self,
        active: Uuid,
        active_tool: SketchTool,
    ) -> (
        iced::Element<'_, Message>,
        Option<iced::Element<'_, Message>>,
    ) {
        use iced::widget::{row, text};

        let tool = |glyph, label, tool: SketchTool| {
            let message = (active_tool != tool).then_some(Message::SetTool(tool));
            icara::labeled_button(glyph, label, active_tool == tool, message)
        };
        let tools = icara::captioned_group(
            "Sketch",
            row![
                tool("\u{2196}", "Select", SketchTool::Select),
                tool("\u{2571}", "Line", SketchTool::Line),
                tool("\u{25ad}", "Rect", SketchTool::Rectangle),
                tool("\u{25ef}", "Circle", SketchTool::Circle),
                tool("\u{25e0}", "Arc", SketchTool::Arc),
                tool("\u{2702}", "Trim", SketchTool::Trim),
                tool("\u{21e2}", "Extend", SketchTool::Extend),
                icara::labeled_button(
                    "\u{254d}",
                    "Constr",
                    false,
                    Some(Message::ToggleConstruction)
                ),
                icara::labeled_button(
                    "\u{21e9}",
                    "Project",
                    false,
                    Some(Message::ProjectSelectedEdges)
                ),
            ]
            .spacing(3),
        );
        let name = self
            .steps()
            .iter()
            .find(|s| s.id == active)
            .map_or_else(|| "?".into(), |s| s.name.clone());
        let first = row![
            tools,
            icara::pill_button("Finish sketch", Some(Message::LeaveSketch)),
            text(name).size(14),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        let constraints = self
            .active_sketch()
            .map(|(_, sketch)| self.sketch_panel(&sketch));
        (first.into(), constraints)
    }

    /// Left floating panel: the feature tree with its inline controls.
    /// The document's name, shown on its tab and title box.
    fn document_name(&self) -> String {
        self.project_view
            .open_document(self.document_id)
            .map_or_else(|| "Untitled".into(), |d| d.name().into_owned())
    }

    /// Floating document title above the design tree. Pressing it opens
    /// the rename field in place.
    fn doc_title(&self) -> iced::Element<'_, Message> {
        self.doc_rename.as_ref().map_or_else(
            || {
                icara::tool_button(self.document_name(), false, Some(Message::StartDocRename))
                    .width(iced::Length::Fill)
                    .into()
            },
            |draft| {
                iced::widget::container(
                    iced::widget::text_input("document name", draft)
                        .on_input(Message::DocRenameDraft)
                        .on_submit(Message::CommitDocRename)
                        .size(13),
                )
                .style(icara::theme::toolbar_group_style)
                .padding(4)
                .width(iced::Length::Fill)
                .into()
            },
        )
    }

    /// Left floating panel of an open assembly: placed instances with
    /// offsets, and the parts available to place.
    fn assembly_panel(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, row, text, text_input};

        let assembly = self.assembly().unwrap_or_default();
        let selected = self.assembly_session().selected;
        let doc_name = |id: project::DocumentId| {
            self.project_view
                .open_document(id)
                .map_or_else(|| "missing".to_string(), |d| d.name().into_owned())
        };
        let mut list = column![].spacing(4);
        if assembly.instances.is_empty() {
            list = list.push(text("No parts placed yet").size(13));
        }
        for instance in &assembly.instances {
            let is_selected = selected == Some(instance.id);
            list = list.push(
                row![
                    icara::tool_button(
                        doc_name(instance.document),
                        is_selected,
                        Some(Message::SelectInstance(instance.id)),
                    )
                    .width(iced::Length::Fill),
                    icara::icon_button("\u{2715}", Some(Message::RemoveInstance(instance.id))),
                ]
                .spacing(2)
                .align_y(iced::Alignment::Center),
            );
            if is_selected {
                let field = |axis: usize, label| {
                    text_input(label, &self.offset_draft[axis])
                        .on_input(move |v| Message::OffsetDraft(axis, v))
                        .on_submit(Message::CommitOffset)
                        .size(13)
                        .width(56)
                };
                list = list.push(
                    row![
                        field(0, "x"),
                        field(1, "y"),
                        field(2, "z"),
                        icara::pill_button("Apply", Some(Message::CommitOffset)),
                    ]
                    .spacing(4)
                    .align_y(iced::Alignment::Center),
                );
                list = self.mates_section(list, &assembly, instance.id, &doc_name);
            }
        }
        list = list.push(text("Place part").size(12));
        for doc in self.project_view.documents() {
            if doc.open_data_by_type::<ModelingModule>().next().is_none() {
                continue;
            }
            let (id, name) = (doc.id, doc.name().into_owned());
            list = list.push(icara::pill_button(name, Some(Message::PlacePart(id))));
        }
        icara::panel("Assembly", list).width(260).into()
    }

    /// Mates of the selected instance plus the buttons creating new ones.
    fn mates_section<'a>(
        &'a self,
        mut list: iced::widget::Column<'a, Message>,
        assembly: &assembly_module::persistent_data::PersistentData,
        selected: Uuid,
        doc_name: &impl Fn(project::DocumentId) -> String,
    ) -> iced::widget::Column<'a, Message> {
        use assembly_module::persistent_data::Mate;
        use iced::widget::{row, text};

        let instance_name = |id: Uuid| {
            assembly
                .instances
                .iter()
                .find(|i| i.id == id)
                .map_or_else(|| "?".to_string(), |i| doc_name(i.document))
        };
        for entry in assembly
            .mates
            .iter()
            .filter(|entry| entry.mate.involves(selected))
        {
            let label = match &entry.mate {
                Mate::Fixed { .. } => "Fixed in place".to_string(),
                Mate::Fastened { a, .. } => format!("Fastened to {}", instance_name(*a)),
                Mate::Distance { a, axis, value, .. } => {
                    format!(
                        "{} {value:.3} from {}",
                        ["x", "y", "z"][(*axis).min(2)],
                        instance_name(*a)
                    )
                }
            };
            list = list.push(
                row![
                    text(label).size(12).width(iced::Length::Fill),
                    icara::icon_button("\u{2715}", Some(Message::RemoveMate(entry.id))),
                ]
                .spacing(2)
                .align_y(iced::Alignment::Center),
            );
        }
        list = list.push(text("Mate").size(12));
        list = list.push(icara::pill_button(
            "Fix in place",
            Some(Message::AddFixedMate),
        ));
        let axis_row = row![
            icara::segment_button("x", self.mate_axis == 0, Some(Message::MateAxis(0))),
            icara::segment_button("y", self.mate_axis == 1, Some(Message::MateAxis(1))),
            icara::segment_button("z", self.mate_axis == 2, Some(Message::MateAxis(2))),
            iced::widget::text_input("distance", &self.mate_value)
                .on_input(Message::MateValue)
                .size(13)
                .width(64),
        ]
        .spacing(2)
        .align_y(iced::Alignment::Center);
        list = list.push(axis_row);
        for other in assembly.instances.iter().filter(|i| i.id != selected) {
            list = list.push(
                row![
                    text(doc_name(other.document))
                        .size(12)
                        .width(iced::Length::Fill),
                    icara::pill_button("Fasten", Some(Message::FastenTo(other.id))),
                    icara::pill_button("Dist", Some(Message::DistanceTo(other.id))),
                ]
                .spacing(3)
                .align_y(iced::Alignment::Center),
            );
        }
        list
    }

    fn design_panel(&self) -> iced::Element<'_, Message> {
        use iced::widget::{row, scrollable};

        // Timeline rail beside the steps, per the mockups.
        let body = scrollable(
            iced::widget::mouse_area(
                row![
                    iced::widget::rule::vertical(2),
                    self.tree_rows().width(iced::Length::Fill)
                ]
                .spacing(6),
            )
            .on_release(Message::RollbackDragEnd),
        )
        .width(iced::Length::Fill);
        icara::collapsible_panel(
            "Design",
            self.design_collapsed,
            Message::ToggleDesignPanel,
            body,
        )
        .width(250)
        .into()
    }

    /// Step entries with the rollback bar woven between them. Steps past
    /// the bar are not built: their rows render inert and greyed.
    fn tree_rows(&self) -> iced::widget::Column<'_, Message> {
        use iced::widget::{column, text, text_input};

        let step_errors = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.step_errors)
            .unwrap_or_default();
        let rollback = self.session().rollback;
        let dragging = self.dragging_rollback;
        let mut list = column![].spacing(3);
        if self.steps().is_empty() {
            return list.push(text("No steps yet").size(13));
        }
        list = list.push(rollback_hover_target(
            dragging,
            text("\u{25cf}").size(9).into(),
            Rollback::Start,
        ));
        let mut past_bar = rollback == Rollback::Start;
        if past_bar {
            list = list.push(rollback_marker());
        }
        for step in self.steps() {
            let selected = Some(step.id) == self.selected_step;
            let warn = step_errors.iter().any(|e| e.step == step.id);
            list = list.push(rollback_hover_target(
                dragging,
                self.step_row(&step, selected, warn, past_bar),
                Rollback::After(step.id),
            ));
            if rollback == Rollback::After(step.id) {
                list = list.push(rollback_marker());
                past_bar = true;
            }
            if selected {
                list = list.push(Self::step_controls(&step));
                list = list.push(
                    text_input("name", &self.rename_draft)
                        .on_input(Message::RenameDraft)
                        .on_submit(Message::CommitRename)
                        .size(13),
                );
            }
        }
        if rollback == Rollback::End {
            list = list.push(rollback_marker());
        }
        list
    }

    /// One tree entry: glyph, name, error mark, and an eye for steps
    /// that can hide.
    fn step_row(
        &self,
        step: &modeling_module::persistent_data::Step,
        selected: bool,
        warn: bool,
        past_bar: bool,
    ) -> iced::Element<'_, Message> {
        use iced::widget::row;

        let kind = step_kind(&step.operation);
        let entry = icara::tool_button(
            format!(
                "{} {}{}",
                step_glyph(kind),
                step.name,
                if warn { " !" } else { "" }
            ),
            selected,
            (!past_bar).then_some(Message::SelectStep(step.id)),
        )
        .width(iced::Length::Fill);
        if matches!(kind, StepKind::Sketch | StepKind::Datum) {
            let hidden = self.session().hidden_steps.contains(&step.id);
            row![
                entry,
                icara::icon_button(
                    if hidden { "\u{2298}" } else { "\u{2299}" },
                    (!past_bar).then_some(Message::ToggleStepVisibility(step.id)),
                ),
            ]
            .spacing(2)
            .align_y(iced::Alignment::Center)
            .into()
        } else {
            entry.into()
        }
    }

    /// Reorder, delete, and edit controls under the selected entry.
    fn step_controls<'a>(
        step: &modeling_module::persistent_data::Step,
    ) -> iced::Element<'a, Message> {
        use iced::widget::row;

        let mut controls = row![
            icara::pill_button("up", Some(Message::MoveStepUp)),
            icara::pill_button("down", Some(Message::MoveStepDown)),
            icara::pill_button("x", Some(Message::DeleteStep)),
        ]
        .spacing(3);
        if matches!(
            step.operation,
            modeling_module::operation::ModelingOperation::Sketch(_)
        ) {
            controls = controls.push(icara::pill_button(
                "Edit sketch",
                Some(Message::EnterSketch(step.id)),
            ));
        }
        controls.into()
    }

    /// Right floating dialog with the selected step's parameters.
    fn param_dialog(&self) -> Option<iced::Element<'_, Message>> {
        let step = self
            .selected_step
            .and_then(|id| self.steps().into_iter().find(|s| s.id == id))?;
        Some(
            icara::dialog(
                match step.operation {
                    modeling_module::operation::ModelingOperation::Sketch(_) => "Sketch",
                    modeling_module::operation::ModelingOperation::Extrude(_) => "Extrude",
                    modeling_module::operation::ModelingOperation::Fillet(_) => "Fillet",
                    modeling_module::operation::ModelingOperation::Chamfer(_) => "Chamfer",
                    modeling_module::operation::ModelingOperation::Hole(_) => "Hole",
                    modeling_module::operation::ModelingOperation::Datum(_) => "Datum",
                    modeling_module::operation::ModelingOperation::Shell(_) => "Shell",
                    modeling_module::operation::ModelingOperation::Revolve(_) => "Revolve",
                    modeling_module::operation::ModelingOperation::Sweep(_) => "Sweep",
                    modeling_module::operation::ModelingOperation::Loft(_) => "Loft",
                    modeling_module::operation::ModelingOperation::Pattern(_) => "Pattern",
                },
                {
                    let actions = if self.pending_step.is_some()
                        && self.pending_step == self.selected_step
                    {
                        iced::widget::row![
                            icara::pill_button("Cancel", Some(Message::CancelStep)),
                            icara::pill_button("Accept", Some(Message::AcceptStep)),
                        ]
                    } else {
                        iced::widget::row![icara::pill_button("Close", Some(Message::AcceptStep))]
                    }
                    .spacing(4);
                    iced::widget::column![self.param_panel(), actions].spacing(8)
                },
            )
            .width(300)
            .into(),
        )
    }

    /// Parameters of the selected step.
    #[allow(clippy::too_many_lines)]
    fn param_panel(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, row, text, text_input};

        let Some(step) = self
            .selected_step
            .and_then(|id| self.steps().into_iter().find(|s| s.id == id))
        else {
            return column![].into();
        };
        let mut panel = column![].spacing(3);
        // Problems of the selected step, with a repair pick where possible.
        let problems = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.step_problems)
            .unwrap_or_default();
        for problem in &problems {
            use modeling_module::persistent_data::{RepairTransactionHint, StepProblem};
            match problem {
                StepProblem::Error(e) if e.step == step.id => {
                    panel = panel.push(text(format!("! {}", e.message)).size(11));
                }
                StepProblem::RepairableReference {
                    step: problem_step,
                    transaction_hint,
                    message,
                } if *problem_step == step.id => {
                    panel = panel.push(text(format!("! {message}")).size(11));
                    let repair: Option<(&str, Message)> = match transaction_hint {
                        RepairTransactionHint::FilletTarget
                        | RepairTransactionHint::ChamferTarget => {
                            Some(("Repair: pick edges", Message::PickEdges))
                        }
                        RepairTransactionHint::ShellFaces => {
                            Some(("Repair: use selected faces", Message::UseSelectedFaces))
                        }
                        RepairTransactionHint::ExtrudeUpToFace => Some((
                            "Repair: to picked face",
                            Message::SetExtrudeExtent(ExtentKind::UpToPickedFace),
                        )),
                        RepairTransactionHint::ExtrudeRegions => {
                            Some(("Repair: pick regions", Message::PickRegions))
                        }
                        RepairTransactionHint::SketchPlaneFace => self
                            .picked_face_plane()
                            .map(|m| ("Repair: use picked face", m)),
                        RepairTransactionHint::ProjectedEdge => None,
                    };
                    if let Some((label, message)) = repair {
                        panel = panel.push(icara::pill_button(label, None).on_press(message));
                    }
                }
                _ => {}
            }
        }
        match &step.operation {
            ModelingOperation::Sketch(sketch) => {
                let plane_label = match &sketch.plane {
                    SketchPlane::World(plane) => format!("Plane: World {plane:?}"),
                    SketchPlane::Offset { base, distance } => {
                        format!("Plane: {base:?} offset {distance}")
                    }
                    SketchPlane::Datum(_) => "Plane: Datum".into(),
                    SketchPlane::Face { .. } => "Plane: Picked face".into(),
                };
                panel = panel.push(text(plane_label).size(12));
                panel = panel.push(
                    row![
                        icara::pill_button("XY", None)
                            .on_press(Message::SetSketchPlane(SketchPlane::World(Plane::XY))),
                        icara::pill_button("YZ", None)
                            .on_press(Message::SetSketchPlane(SketchPlane::World(Plane::YZ))),
                        icara::pill_button("XZ", None)
                            .on_press(Message::SetSketchPlane(SketchPlane::World(Plane::XZ))),
                    ]
                    .spacing(2),
                );
                // Offset planes reuse the value field as the distance.
                if let Some(distance) = parse_length(&self.value_input) {
                    panel = panel.push(
                        row![
                            icara::pill_button("Offset XY", None).on_press(
                                Message::SetSketchPlane(SketchPlane::Offset {
                                    base: Plane::XY,
                                    distance,
                                })
                            ),
                            icara::pill_button("Use picked face", None)
                                .on_press_maybe(self.picked_face_plane()),
                        ]
                        .spacing(2),
                    );
                } else {
                    panel = panel.push(
                        row![icara::pill_button("Use picked face", None)
                            .on_press_maybe(self.picked_face_plane())]
                        .spacing(2),
                    );
                }
                panel = panel.push(
                    text_input("offset distance", &self.value_input)
                        .on_input(Message::ValueInput)
                        .size(12)
                        .width(100),
                );
                let mut datum_row = row![].spacing(2);
                for datum in self
                    .steps()
                    .iter()
                    .filter(|s| matches!(s.operation, ModelingOperation::Datum(_)))
                {
                    datum_row = datum_row.push(
                        icara::pill_button(datum.name.clone(), None)
                            .on_press(Message::SetSketchPlane(SketchPlane::Datum(datum.id))),
                    );
                }
                panel = panel.push(datum_row);
            }
            ModelingOperation::Chamfer(chamfer) => {
                panel = panel.push(
                    row![
                        text(format!("Distance: {:.3}", chamfer.distance)).size(12),
                        text_input("distance", &self.value_input)
                            .on_input(Message::ValueInput)
                            .on_submit(Message::CommitValue)
                            .size(12)
                            .width(70),
                    ]
                    .spacing(4),
                );
                let modeling_module::operation::chamfer::ChamferTarget::Edges(edges) =
                    &chamfer.target;
                panel = panel.push(text(format!("Target: {} edge(s)", edges.len())).size(12));
                panel = panel.push(
                    row![
                        icara::pill_button("Pick edges", None).on_press(Message::PickEdges),
                        icara::pill_button("Done", None).on_press(Message::FinishPick),
                    ]
                    .spacing(2),
                );
            }
            ModelingOperation::Hole(hole) => {
                panel = panel.push(text(format!("Kind: {:?}", hole.kind)).size(12));
                panel = panel.push(
                    text(format!(
                        "Centers: {} | Extent: {:?}",
                        hole.centers.len(),
                        hole.extent
                    ))
                    .size(12),
                );
                panel = panel.push(
                    text_input("diameter or x,y;x,y", &self.value_input)
                        .on_input(Message::ValueInput)
                        .on_submit(Message::CommitValue)
                        .size(12)
                        .width(140),
                );
            }
            ModelingOperation::Shell(shell) => {
                panel = panel.push(
                    row![
                        text(format!("Thickness: {:.3}", shell.thickness)).size(12),
                        text_input("thickness", &self.value_input)
                            .on_input(Message::ValueInput)
                            .on_submit(Message::CommitValue)
                            .size(12)
                            .width(70),
                    ]
                    .spacing(4),
                );
                panel =
                    panel.push(text(format!("Openings: {} face(s)", shell.faces.len())).size(12));
                panel = panel.push(
                    row![icara::pill_button("Use selected faces", None)
                        .on_press(Message::UseSelectedFaces)]
                    .spacing(2),
                );
            }
            ModelingOperation::Revolve(revolve) => {
                let sketch_name = self
                    .steps()
                    .iter()
                    .find(|s| s.id == revolve.sketch_id)
                    .map_or_else(|| "none".into(), |s| s.name.clone());
                panel = panel.push(text(format!("Sketch: {sketch_name}")).size(12));
                let mut sketch_buttons = row![].spacing(2);
                for candidate in self
                    .steps()
                    .iter()
                    .filter(|s| matches!(s.operation, ModelingOperation::Sketch(_)))
                {
                    sketch_buttons = sketch_buttons.push(
                        icara::pill_button(candidate.name.clone(), None)
                            .on_press(Message::SetRevolveSketch(candidate.id)),
                    );
                }
                panel = panel.push(sketch_buttons);
                panel = panel.push(
                    row![
                        text(format!("Angle: {:.1} deg", revolve.angle.to_degrees())).size(12),
                        text_input("angle deg", &self.value_input)
                            .on_input(Message::ValueInput)
                            .on_submit(Message::CommitValue)
                            .size(12)
                            .width(70),
                    ]
                    .spacing(4),
                );
                // Axis candidates: the sketch's line entities in order.
                if let Some(ModelingOperation::Sketch(sketch)) = self
                    .steps()
                    .into_iter()
                    .find(|s| s.id == revolve.sketch_id)
                    .map(|s| s.operation)
                {
                    let mut axis_row = row![].spacing(2);
                    for (i, (id, _)) in sketch
                        .entities
                        .iter()
                        .filter(|(_, e)| {
                            matches!(
                                e,
                                modeling_module::operation::sketch::SketchEntity::Line { .. }
                            )
                        })
                        .enumerate()
                    {
                        let marker = if *id == revolve.axis_entity { "*" } else { "" };
                        axis_row = axis_row.push(
                            icara::pill_button(format!("Axis L{}{marker}", i + 1), None)
                                .on_press(Message::SetRevolveAxis(*id)),
                        );
                    }
                    panel = panel.push(axis_row);
                }
                panel = panel.push(mode_row(revolve.mode));
            }
            ModelingOperation::Sweep(sweep) => {
                let name_of = |id: Uuid| {
                    self.steps()
                        .iter()
                        .find(|s| s.id == id)
                        .map_or_else(|| "none".into(), |s| s.name.clone())
                };
                panel = panel.push(
                    text(format!(
                        "Profile: {} | Path: {}",
                        name_of(sweep.profile_sketch),
                        name_of(sweep.path_sketch)
                    ))
                    .size(12),
                );
                let mut profile_row = row![text("Profile:").size(11)].spacing(2);
                let mut path_row = row![text("Path:").size(11)].spacing(2);
                for candidate in self
                    .steps()
                    .iter()
                    .filter(|s| matches!(s.operation, ModelingOperation::Sketch(_)))
                {
                    profile_row = profile_row.push(
                        icara::pill_button(candidate.name.clone(), None)
                            .on_press(Message::SetSweepProfileSketch(candidate.id)),
                    );
                    path_row = path_row.push(
                        icara::pill_button(candidate.name.clone(), None)
                            .on_press(Message::SetSweepPathSketch(candidate.id)),
                    );
                }
                panel = panel.push(profile_row);
                panel = panel.push(path_row);
                // Path entity candidates from the chosen path sketch.
                if let Some(ModelingOperation::Sketch(sketch)) = self
                    .steps()
                    .into_iter()
                    .find(|s| s.id == sweep.path_sketch)
                    .map(|s| s.operation)
                {
                    let mut entity_row = row![].spacing(2);
                    for (i, (id, _)) in sketch.entities.iter().enumerate() {
                        let marker = if *id == sweep.path_entity { "*" } else { "" };
                        entity_row = entity_row.push(
                            icara::pill_button(format!("Path E{}{marker}", i + 1), None)
                                .on_press(Message::SetSweepPathEntity(*id)),
                        );
                    }
                    panel = panel.push(entity_row);
                }
                panel = panel.push(mode_row(sweep.mode));
            }
            ModelingOperation::Loft(loft) => {
                let section_names: Vec<String> = loft
                    .sections
                    .iter()
                    .map(|id| {
                        self.steps()
                            .iter()
                            .find(|s| s.id == *id)
                            .map_or_else(|| "?".into(), |s| s.name.clone())
                    })
                    .collect();
                panel =
                    panel.push(text(format!("Sections: {}", section_names.join(" > "))).size(12));
                let mut add_row = row![text("Add:").size(11)].spacing(2);
                for candidate in self
                    .steps()
                    .iter()
                    .filter(|s| matches!(s.operation, ModelingOperation::Sketch(_)))
                {
                    add_row = add_row.push(
                        icara::pill_button(candidate.name.clone(), None)
                            .on_press(Message::AddLoftSection(candidate.id)),
                    );
                }
                panel = panel.push(add_row);
                panel = panel.push(
                    row![icara::pill_button("Clear", None).on_press(Message::ClearLoftSections)]
                        .spacing(2),
                );
                panel = panel.push(mode_row(loft.mode));
            }
            ModelingOperation::Pattern(pattern) => {
                panel = panel.push(text(format!("{pattern:?}")).size(11));
                let mut source_row = row![text("Source:").size(11)].spacing(2);
                for candidate in self.steps().iter().filter(|s| {
                    !matches!(
                        s.operation,
                        ModelingOperation::Pattern(_) | ModelingOperation::Datum(_)
                    ) && Some(s.id) != self.selected_step
                }) {
                    source_row = source_row.push(
                        icara::pill_button(candidate.name.clone(), None)
                            .on_press(Message::SetPatternSource(candidate.id)),
                    );
                }
                panel = panel.push(source_row);
                panel = panel.push(
                    row![
                        icara::pill_button("Mirror XY", None)
                            .on_press(Message::SetPatternMirror(Plane::XY)),
                        icara::pill_button("Mirror YZ", None)
                            .on_press(Message::SetPatternMirror(Plane::YZ)),
                        icara::pill_button("Mirror XZ", None)
                            .on_press(Message::SetPatternMirror(Plane::XZ)),
                    ]
                    .spacing(2),
                );
                panel = panel.push(
                    row![
                        icara::pill_button("Linear X", None)
                            .on_press(Message::SetPatternLinear([1.0, 0.0, 0.0])),
                        icara::pill_button("Linear Y", None)
                            .on_press(Message::SetPatternLinear([0.0, 1.0, 0.0])),
                        text_input("count,spacing", &self.value_input)
                            .on_input(Message::ValueInput)
                            .size(12)
                            .width(110),
                    ]
                    .spacing(2),
                );
                let mut circular_row = row![text("Circular:").size(11)].spacing(2);
                for datum in self
                    .steps()
                    .iter()
                    .filter(|s| matches!(s.operation, ModelingOperation::Datum(_)))
                {
                    circular_row = circular_row.push(
                        icara::pill_button(datum.name.clone(), None)
                            .on_press(Message::SetPatternCircular(datum.id)),
                    );
                }
                panel = panel.push(circular_row);
            }
            ModelingOperation::Datum(datum) => {
                panel = panel.push(text(format!("Base: {:?}", datum.base)).size(12));
                panel = panel.push(
                    row![
                        text(format!("Offset: {:.3}", datum.offset)).size(12),
                        text_input("offset", &self.value_input)
                            .on_input(Message::ValueInput)
                            .on_submit(Message::CommitValue)
                            .size(12)
                            .width(70),
                    ]
                    .spacing(4),
                );
            }
            ModelingOperation::Extrude(extrude) => {
                let sketch_name = self
                    .steps()
                    .iter()
                    .find(|s| s.id == extrude.sketch_id)
                    .map_or_else(|| "none".into(), |s| s.name.clone());
                panel = panel.push(text(format!("Sketch: {sketch_name}")).size(12));
                let mut sketch_buttons = row![].spacing(2);
                for candidate in self
                    .steps()
                    .iter()
                    .filter(|s| matches!(s.operation, ModelingOperation::Sketch(_)))
                {
                    sketch_buttons = sketch_buttons.push(
                        icara::pill_button(candidate.name.clone(), None)
                            .on_press(Message::SetExtrudeSketch(candidate.id)),
                    );
                }
                panel = panel.push(sketch_buttons);
                panel = panel.push(
                    row![
                        text(format!("Extent: {:?}", extrude.extent)).size(12),
                        text_input("depth", &self.value_input)
                            .on_input(Message::ValueInput)
                            .on_submit(Message::CommitValue)
                            .size(12)
                            .width(70),
                    ]
                    .spacing(4),
                );
                panel = panel.push(
                    row![
                        icara::pill_button("Blind", None)
                            .on_press(Message::SetExtrudeExtent(ExtentKind::Blind)),
                        icara::pill_button("Symmetric", None)
                            .on_press(Message::SetExtrudeExtent(ExtentKind::Symmetric)),
                        icara::pill_button("Through all", None)
                            .on_press(Message::SetExtrudeExtent(ExtentKind::ThroughAll)),
                        icara::pill_button("To picked face", None)
                            .on_press(Message::SetExtrudeExtent(ExtentKind::UpToPickedFace)),
                    ]
                    .spacing(2),
                );
                panel = panel.push(mode_row(extrude.mode));
                let regions = match &extrude.regions {
                    RegionSelection::All => "all regions".to_string(),
                    RegionSelection::Regions(list) => format!("{} region(s)", list.len()),
                };
                panel = panel.push(text(format!("Regions: {regions}")).size(12));
                if self.region_pick_for.is_none() {
                    panel = panel.push(
                        row![
                            icara::pill_button("Pick regions", None).on_press(Message::PickRegions)
                        ]
                        .spacing(2),
                    );
                }
            }
            ModelingOperation::Fillet(fillet) => {
                panel = panel.push(
                    row![
                        text(format!("Radius: {:.3}", fillet.radius)).size(12),
                        text_input("radius", &self.value_input)
                            .on_input(Message::ValueInput)
                            .on_submit(Message::CommitValue)
                            .size(12)
                            .width(70),
                    ]
                    .spacing(4),
                );
                let target = match &fillet.target {
                    FilletTarget::WholeBody => "whole body".to_string(),
                    FilletTarget::Face(_) => "1 face".to_string(),
                    FilletTarget::Edges(edges) => format!("{} edge(s)", edges.len()),
                };
                panel = panel.push(text(format!("Target: {target}")).size(12));
                panel = panel.push(
                    row![
                        icara::pill_button("Pick edges", None).on_press(Message::PickEdges),
                        icara::pill_button("Whole body", None).on_press(Message::UseWholeBody),
                        icara::pill_button("Done", None).on_press(Message::FinishPick),
                    ]
                    .spacing(2),
                );
            }
        }
        panel.into()
    }

    /// Constraint buttons, solver status, and dimension editing.
    fn sketch_panel(&self, sketch: &Sketch) -> iced::Element<'_, Message> {
        use iced::widget::{row, text};

        let selection = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.sketch_selection)
            .unwrap_or_default();
        let constraint_row = constraint_buttons(sketch, &selection);

        let solved = solve_sketch(sketch, None);
        let mut status = match (solved.status, solved.state) {
            (SolveStatus::Inconsistent, _) => "Conflicting constraints".to_string(),
            (_, Some(ConstraintState::UnderConstrained { dof })) => {
                format!("Under-constrained ({dof} degrees of freedom)")
            }
            (_, Some(ConstraintState::FullyConstrained)) => "Fully constrained".into(),
            (_, Some(ConstraintState::Redundant)) => "Redundant constraints".into(),
            (_, None) => String::new(),
        };
        if selection.is_empty() {
            status = format!("Select geometry to add constraints. {status}");
        }

        row![
            icara::captioned_group("Constraints", constraint_row),
            text(status).size(12),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center)
        .into()
    }

    #[expect(clippy::unused_self, reason = "iced subscription takes &self")]
    fn subscription(&self) -> Subscription<Message> {
        let ticks = time::every(time::Duration::from_millis(20)).map(|_| Message::Tick);
        let keys = iced::event::listen_with(|event, _status, _window| match event {
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
                Some(Message::RollbackDragEnd)
            }
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                let primary = modifiers.command() || modifiers.control();
                match key.as_ref() {
                    iced::keyboard::Key::Character("z") if primary && modifiers.shift() => {
                        Some(Message::Redo)
                    }
                    iced::keyboard::Key::Character("z") if primary => Some(Message::Undo),
                    iced::keyboard::Key::Character("y") if primary => Some(Message::Redo),
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape) => {
                        Some(Message::Escape)
                    }
                    _ => None,
                }
            }
            _ => None,
        });
        Subscription::batch([ticks, keys])
    }
}

/// Initializes and runs `CADara`.
///
/// Sets up logging and runs the application. This function must only be called once.
///
/// # Panics
///
/// Panics if `iced::application::run` fails.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen(start))]
pub fn run_cadara() {
    #[cfg(target_arch = "wasm32")]
    {
        console_log::init().expect("Initialize logger");
        std::panic::set_hook(Box::new(console_error_panic_hook::hook));
        wasm_libc::init();
    }

    #[cfg(not(target_arch = "wasm32"))]
    tracing_subscriber::fmt::init();

    iced::application(App::new, App::update, App::view)
        .title("CADara")
        .theme(|_app: &App| icara::theme())
        .subscription(App::subscription)
        .run()
        .unwrap();
}

/// Solves the sketch and returns `MovePoint`s for the converged positions.
fn converged_moves(sketch: &Sketch) -> Vec<SketchChange> {
    let solved = solve_sketch(sketch, None);
    if solved.status != SolveStatus::Converged {
        return Vec::new();
    }
    let moves = solved
        .positions
        .into_iter()
        .filter(|(id, pos)| {
            sketch
                .points
                .iter()
                .find(|(i, _)| i == id)
                .is_some_and(|(_, p)| (p.pos.x - pos.x).hypot(p.pos.y - pos.y) > 1e-12)
        })
        .map(|(id, pos)| SketchChange::MovePoint { id, pos });
    let radii = solved
        .radii
        .into_iter()
        .filter(|(id, radius)| {
            sketch.entities.iter().any(|(i, e)| {
                i == id
                    && matches!(e, SketchEntity::Circle { radius: r, .. } if (r - radius).abs() > 1e-12)
            })
        })
        .map(|(id, radius)| SketchChange::SetCircleRadius { id, radius });
    moves.chain(radii).collect()
}

/// Current value of a dimensional constraint.
fn dimension_value(sketch: &Sketch, id: Uuid) -> Option<f64> {
    sketch
        .constraints
        .iter()
        .find(|(i, _)| *i == id)
        .and_then(|(_, c)| match c {
            SketchConstraint::Distance { value, .. } | SketchConstraint::Radius { value, .. } => {
                Some(*value)
            }
            SketchConstraint::Angle { radians, .. } => Some(*radians),
            _ => None,
        })
}

/// Constraint buttons enabled by the current selection shape.
fn constraint_buttons<'a>(sketch: &Sketch, selection: &[SketchPick]) -> iced::Element<'a, Message> {
    use iced::widget::row;
    let glyph = |label| match label {
        "Coincident" => "\u{2299}",
        "Horizontal" => "H",
        "Vertical" => "V",
        "Parallel" => "\u{2225}",
        "Perpendicular" => "\u{22a5}",
        "Equal" => "=",
        "Tangent" => "\u{25e0}",
        "Angle" => "\u{2220}",
        "Distance" => "\u{2194}",
        "Radius" => "R",
        _ => "\u{2022}",
    };
    let items: Vec<iced::Element<'a, Message>> = available_constraints(sketch, selection)
        .into_iter()
        .map(|(label, constraint)| {
            icara::labeled_button(
                glyph(label),
                label,
                false,
                constraint.map(Message::AddConstraint),
            )
            .into()
        })
        .collect();
    row(items).spacing(3).into()
}

/// Add / Subtract / New body segment row highlighting the active mode.
fn mode_row<'a>(current: ExtrudeMode) -> iced::Element<'a, Message> {
    let seg = |label, mode| {
        icara::segment_button(label, current == mode, Some(Message::SetExtrudeMode(mode)))
    };
    iced::widget::row![
        seg("Add", ExtrudeMode::Add),
        seg("Subtract", ExtrudeMode::Subtract),
        seg("New body", ExtrudeMode::NewBody),
    ]
    .into()
}

/// Parses a length, accepting unit suffixes (model units are mm):
/// "0.5", "10mm", "1.2cm", "0.5in", "2m".
fn parse_length(input: &str) -> Option<f64> {
    let t = input.trim();
    for (suffix, factor) in [("mm", 1.0), ("cm", 10.0), ("in", 25.4), ("m", 1000.0)] {
        if let Some(v) = t.strip_suffix(suffix) {
            return v.trim().parse::<f64>().ok().map(|n| n * factor);
        }
    }
    t.parse::<f64>().ok()
}

/// Rollback marker row: the rail arrow plus the six-dot drag handle.
fn rollback_marker<'a>() -> iced::Element<'a, Message> {
    iced::widget::row![
        iced::widget::text("\u{21b3}").size(15),
        iced::widget::space().width(iced::Length::Fill),
        iced::widget::mouse_area(iced::widget::text("\u{283f}").size(15))
            .on_press(Message::RollbackDragStart)
            .on_release(Message::RollbackDragEnd)
            .interaction(iced::mouse::Interaction::Grab),
    ]
    .spacing(4)
    .align_y(iced::Alignment::Center)
    .into()
}

/// While the handle drags, tree rows become drop targets that move the
/// bar live.
fn rollback_hover_target(
    dragging: bool,
    element: iced::Element<'_, Message>,
    at: Rollback,
) -> iced::Element<'_, Message> {
    if dragging {
        iced::widget::mouse_area(element)
            .on_enter(Message::RollbackHover(at))
            .into()
    } else {
        element
    }
}

/// Step kind of an operation, for glyphs and per-kind tree controls.
const fn step_kind(operation: &ModelingOperation) -> StepKind {
    match operation {
        ModelingOperation::Sketch(_) => StepKind::Sketch,
        ModelingOperation::Extrude(_) => StepKind::Extrude,
        ModelingOperation::Fillet(_) => StepKind::Fillet,
        ModelingOperation::Chamfer(_) => StepKind::Chamfer,
        ModelingOperation::Hole(_) => StepKind::Hole,
        ModelingOperation::Datum(_) => StepKind::Datum,
        ModelingOperation::Shell(_) => StepKind::Shell,
        ModelingOperation::Revolve(_) => StepKind::Revolve,
        ModelingOperation::Sweep(_) => StepKind::Sweep,
        ModelingOperation::Loft(_) => StepKind::Loft,
        ModelingOperation::Pattern(_) => StepKind::Pattern,
    }
}

/// Placeholder glyph of a step kind, shown above toolbar labels and in
/// the design tree.
const fn step_glyph(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Sketch => "\u{270e}",
        StepKind::Extrude => "\u{21a5}",
        StepKind::Revolve => "\u{21bb}",
        StepKind::Sweep => "\u{21dd}",
        StepKind::Loft => "\u{224b}",
        StepKind::Fillet => "\u{25dc}",
        StepKind::Chamfer => "\u{25e3}",
        StepKind::Hole => "\u{25c9}",
        StepKind::Shell => "\u{25a3}",
        StepKind::Pattern => "\u{25a6}",
        StepKind::Datum => "\u{25b1}",
    }
}

/// True when an equivalent constraint (same kind on the same geometry,
/// ignoring dimension values) is already in the sketch.
fn constraint_exists(sketch: &Sketch, candidate: &SketchConstraint) -> bool {
    use SketchConstraint as C;
    let pair = |a1: &Uuid, b1: &Uuid, a2: &Uuid, b2: &Uuid| {
        (a1 == a2 && b1 == b2) || (a1 == b2 && b1 == a2)
    };
    sketch
        .constraints
        .iter()
        .any(|(_, e)| match (e, candidate) {
            (C::Coincident { a, b }, C::Coincident { a: a2, b: b2 })
            | (C::Distance { a, b, .. }, C::Distance { a: a2, b: b2, .. })
            | (C::Parallel { a, b }, C::Parallel { a: a2, b: b2 })
            | (C::Perpendicular { a, b }, C::Perpendicular { a: a2, b: b2 })
            | (C::Angle { a, b, .. }, C::Angle { a: a2, b: b2, .. })
            | (C::EqualLength { a, b }, C::EqualLength { a: a2, b: b2 })
            | (C::Tangent { a, b }, C::Tangent { a: a2, b: b2 }) => pair(a, b, a2, b2),
            (C::Horizontal { line }, C::Horizontal { line: l2 })
            | (C::Vertical { line }, C::Vertical { line: l2 }) => line == l2,
            (C::Radius { entity, .. }, C::Radius { entity: e2, .. }) => entity == e2,
            (
                C::PointOnEntity { point, entity },
                C::PointOnEntity {
                    point: p2,
                    entity: e2,
                },
            ) => point == p2 && entity == e2,
            (
                C::Midpoint { point, line },
                C::Midpoint {
                    point: p2,
                    line: l2,
                },
            ) => point == p2 && line == l2,
            _ => false,
        })
}

/// Every constraint kind with the instance the current selection would
/// create, `None` when the selection shape does not fit.
#[allow(clippy::too_many_lines)]
fn available_constraints(
    sketch: &Sketch,
    selection: &[SketchPick],
) -> Vec<(&'static str, Option<SketchConstraint>)> {
    let points: Vec<Uuid> = selection
        .iter()
        .filter_map(|p| match p {
            SketchPick::Point(id) => Some(*id),
            SketchPick::Entity(_) => None,
        })
        .collect();
    let entity_kind = |id: &Uuid| {
        sketch
            .entities
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, e)| e.clone())
    };
    let lines: Vec<Uuid> = selection
        .iter()
        .filter_map(|p| match p {
            SketchPick::Entity(id)
                if matches!(entity_kind(id), Some(SketchEntity::Line { .. })) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .collect();
    let rounds: Vec<Uuid> = selection
        .iter()
        .filter_map(|p| match p {
            SketchPick::Entity(id)
                if matches!(
                    entity_kind(id),
                    Some(SketchEntity::Circle { .. } | SketchEntity::Arc { .. })
                ) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .collect();
    let point_pos = |id: &Uuid| {
        sketch
            .points
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, p)| p.pos)
    };

    let mut items: Vec<(&'static str, Option<SketchConstraint>)> = Vec::new();
    let mut add = |label: &'static str, constraint: Option<SketchConstraint>| {
        items.push((label, constraint.filter(|c| !constraint_exists(sketch, c))));
    };

    add(
        "Coincident",
        (points.len() == 2).then(|| SketchConstraint::Coincident {
            a: points[0],
            b: points[1],
        }),
    );
    add(
        "Horizontal",
        (lines.len() == 1).then(|| SketchConstraint::Horizontal { line: lines[0] }),
    );
    add(
        "Vertical",
        (lines.len() == 1).then(|| SketchConstraint::Vertical { line: lines[0] }),
    );
    add(
        "Parallel",
        (lines.len() == 2).then(|| SketchConstraint::Parallel {
            a: lines[0],
            b: lines[1],
        }),
    );
    add(
        "Perpendicular",
        (lines.len() == 2).then(|| SketchConstraint::Perpendicular {
            a: lines[0],
            b: lines[1],
        }),
    );
    add(
        "Equal",
        (lines.len() == 2).then(|| SketchConstraint::EqualLength {
            a: lines[0],
            b: lines[1],
        }),
    );
    add(
        "Tangent",
        ((lines.len() == 1 && rounds.len() == 1) || rounds.len() == 2).then(|| {
            if rounds.len() == 2 {
                SketchConstraint::Tangent {
                    a: rounds[0],
                    b: rounds[1],
                }
            } else {
                SketchConstraint::Tangent {
                    a: lines[0],
                    b: rounds[0],
                }
            }
        }),
    );
    add(
        "Angle",
        (lines.len() == 2)
            .then(|| {
                let ends = |id: &Uuid| {
                    sketch.entities.iter().find_map(|(i, e)| match e {
                        SketchEntity::Line { start, end } if i == id => {
                            Some((point_pos(start)?, point_pos(end)?))
                        }
                        _ => None,
                    })
                };
                let (a1, a2) = ends(&lines[0])?;
                let (b1, b2) = ends(&lines[1])?;
                let da = (a2.x - a1.x, a2.y - a1.y);
                let db = (b2.x - b1.x, b2.y - b1.y);
                Some(SketchConstraint::Angle {
                    a: lines[0],
                    b: lines[1],
                    radians: f64::atan2(
                        da.0.mul_add(db.1, -(da.1 * db.0)),
                        da.0.mul_add(db.0, da.1 * db.1),
                    ),
                })
            })
            .flatten(),
    );
    add(
        "Distance",
        (points.len() == 2)
            .then(|| {
                let (a, b) = (point_pos(&points[0])?, point_pos(&points[1])?);
                Some(SketchConstraint::Distance {
                    a: points[0],
                    b: points[1],
                    value: (a.x - b.x).hypot(a.y - b.y),
                })
            })
            .flatten(),
    );
    add(
        "Radius",
        (rounds.len() == 1)
            .then(|| {
                let radius = match entity_kind(&rounds[0])? {
                    SketchEntity::Circle { radius, .. } => radius,
                    SketchEntity::Arc { center, start, .. } => {
                        let (c, s) = (point_pos(&center)?, point_pos(&start)?);
                        (c.x - s.x).hypot(c.y - s.y)
                    }
                    SketchEntity::Line { .. } | SketchEntity::ProjectedEdge { .. } => return None,
                };
                Some(SketchConstraint::Radius {
                    entity: rounds[0],
                    value: radius,
                })
            })
            .flatten(),
    );
    items
}

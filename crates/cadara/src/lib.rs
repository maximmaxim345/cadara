#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

use assembly_module::AssemblyModule;
use iced::{time, Subscription};
use modeling_module::operation::Operation;
use modeling_module::operation::{
    extrude::{ExtrudeChange, ExtrudeMode},
    sketch::{Plane, Sketch, SketchChange, SketchConstraint, SketchPlane},
    ModelingOperation,
};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::{Rollback, SessionChange, SketchTool};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::camera::StandardView;
use modeling_workspace::viewport::state::ModelingViewportState;
use sketch::converged_moves;
use std::sync::Arc;
use uuid::Uuid;
use workspace::Workspace;

mod assembly;
#[cfg(not(target_arch = "wasm32"))]
mod debug_commands;
#[cfg(not(target_arch = "wasm32"))]
mod debug_driver;
mod design_panel;
mod dialogs;
mod draft;
mod home;
mod params;
mod project_io;
mod sketch;
pub mod ui;
mod view_controls;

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
    /// The value field was typed into since the dialog opened.
    value_edited: bool,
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
    home_listing: ui::library::Listing,
    /// Writes the opened project back to its file.
    autosave: Option<ui::files::Autosave>,
    /// Last failed file operation and whether its banner was dismissed.
    file_error: Option<(String, bool)>,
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
    /// A tool's keyboard shortcut, ignored unless the sketch tools show.
    ToolKey(SketchTool),
    /// Deletes the sketch selection while sketching.
    DeleteSelection,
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
    FlushProject,
    DismissFileError,
    CloseRequested(iced::window::Id),
    ImportProject,
    ExportStep,
    Undo,
    Redo,
    FitView,
    SetView(StandardView),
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
        let mut app = Self {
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
            value_edited: false,
            value_input: String::new(),
            edge_pick_for: None,
            region_pick_for: None,
            dragging_rollback: false,
            active_tab: home::ActiveTab::Projects,
            home_view: home::HomeView::default(),
            home_search: String::new(),
            home_listing: ui::library::Listing::default(),
            autosave: None,
            file_error: None,
            assembly_data: None,
            offset_draft: [String::new(), String::new(), String::new()],
            mate_axis: 0,
            mate_value: String::new(),
            #[cfg(not(target_arch = "wasm32"))]
            debug: debug_driver::DebugDriver::from_env(),
        };
        app.rescan();
        app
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
        self.poll_autosave();
        // Drain sketch transactions produced by viewport gestures and commit
        // them through the normal change pipeline (one tick of latency,
        // imperceptible). One batch = one ChangeBuilder = one undo step.
        let (drained, tool_done) = self
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                (
                    std::mem::take(&mut s.pending_changes),
                    std::mem::take(&mut s.tool_done),
                )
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
        if tool_done {
            self.commit_session(SessionChange::SetTool(SketchTool::Select));
        }
        self.apply_region_reassign();
        // Ticks also drive redraws: Program::update mutates camera state
        // through a Mutex but does not request a redraw on its own, so
        // without them rotation, panning and resize never reach the screen.
        self.viewport.update(self.project_view.clone());
        self.sync_preview();
        self.sync_free_frame();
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
        self.edit_step(
            step_id,
            ModelingTransaction::EditExtrude {
                step_id,
                change: ExtrudeChange::SetSketchId(sketch_id),
            },
        );
        self.commit(|data, cb| {
            data.apply_session(SessionChange::EnterSketch(sketch_id), cb);
        });
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.picked_regions = vec![region];
            });
    }

    #[cfg(target_arch = "wasm32")]
    fn run_debug_commands(&mut self) -> iced::Task<Message> {
        iced::Task::none()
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
        if self.draft().is_some() {
            return;
        }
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

    #[allow(clippy::too_many_lines)]
    fn update(&mut self, message: Message) -> iced::Task<Message> {
        match message {
            Message::Tick => return self.tick(),
            Message::CloseRequested(window) => return self.close_window(window),
            Message::EnterSketch(step_id) => self.enter_sketch(step_id),
            Message::LeaveSketch => self.commit_session(SessionChange::LeaveSketch),
            Message::ToggleDesignPanel => self.design_collapsed = !self.design_collapsed,
            Message::ToggleStepVisibility(step_id) => {
                self.commit_session(SessionChange::ToggleStepVisibility(step_id));
            }
            Message::ToggleConstruction => self.toggle_construction(),
            Message::ProjectSelectedEdges => self.project_selected_edges(),
            Message::SetTool(tool) => self.commit_session(SessionChange::SetTool(tool)),
            // Tool keys and Delete act on the open part document only.
            Message::ToolKey(_) | Message::DeleteSelection
                if self.active_tab != home::ActiveTab::Document || self.assembly_data.is_some() => {
            }
            Message::ToolKey(tool) => {
                if self.region_pick_for.is_none() && self.session().active_sketch.is_some() {
                    self.commit_session(SessionChange::SetTool(tool));
                }
            }
            Message::DeleteSelection => self.delete_selection(),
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
            | Message::FlushProject
            | Message::DismissFileError
            | Message::ImportProject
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
            Message::FitView => self.fit_view(),
            Message::SetView(view) => self.set_view(view),
            #[cfg(not(target_arch = "wasm32"))]
            Message::DebugWriteShot(shot, path) => {
                debug_driver::write_raw_screenshot(&shot, &path);
            }
            Message::RenameDraft(text) => self.rename_draft = text,
            Message::CommitRename => self.commit_rename(),
            Message::CommitDimension => self.commit_dimension(),
        }
        iced::Task::none()
    }

    /// Escape backs out one level per press: a drawing tool ends, then pick
    /// modes and selections clear, then the open draft or dialog closes.
    fn escape(&mut self) {
        let session = self.session();
        if session.active_sketch.is_some()
            && self.region_pick_for.is_none()
            && session.active_tool != SketchTool::Select
        {
            self.commit_session(SessionChange::SetTool(SketchTool::Select));
            return;
        }
        let has_selection = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| !s.sketch_selection.is_empty() || !s.selected.is_empty());
        if has_selection
            || self.edge_pick_for.is_some()
            || self.region_pick_for.is_some()
            || self.selected_dimension.is_some()
            || self.selected_constraint.is_some()
        {
            self.cancel_pick();
            self.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.sketch_selection.clear();
                });
            self.selected_dimension = None;
            self.selected_constraint = None;
            return;
        }
        if session.draft.is_some() {
            self.cancel_draft();
        }
        self.pending_step = None;
        self.selected_step = None;
    }

    fn delete_selection(&mut self) {
        let Some((step_id, sketch)) = self.active_sketch() else {
            return;
        };
        let picks = self
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                std::mem::take(&mut s.sketch_selection)
            })
            .unwrap_or_default();
        let constraints = [
            self.selected_constraint.take(),
            self.selected_dimension.take(),
        ];
        let changes: Vec<SketchChange> = constraints
            .into_iter()
            .flatten()
            .map(|id| SketchChange::DeleteConstraint { id })
            .chain(modeling_workspace::viewport::sketch_mode::delete_changes(
                &sketch, &picks,
            ))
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
        // A dialog belongs to the document it was opened in.
        if matches!(
            message,
            Message::OpenDocument(_) | Message::NewPartDocument | Message::NewAssemblyDocument
        ) && self.draft().is_some()
        {
            self.cancel_draft();
        }
        match message {
            Message::FlushProject => {
                let _ = self.flush_autosave();
            }
            Message::DismissFileError => {
                if let Some((_, dismissed)) = &mut self.file_error {
                    *dismissed = true;
                }
            }
            Message::ImportProject => self.import_project(),
            Message::ExportStep => self.export_step(),
            other => self.update_home(other),
        }
    }

    /// Projects-tab navigation: pages, search, and opening projects,
    /// documents, and new parts.
    fn update_home(&mut self, message: Message) {
        match message {
            Message::ShowProjects => {
                self.active_tab = home::ActiveTab::Projects;
                self.rescan();
            }
            Message::ShowDocument => self.active_tab = home::ActiveTab::Document,
            Message::HomeBack => {
                self.home_view = match &self.home_view {
                    home::HomeView::ProjectOverview => {
                        let collection = self
                            .project_path()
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
            Message::OpenProjectFile(path) => self.open_project_file(&path),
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
        if self.flush_autosave().is_err() {
            return;
        }
        let root = ui::library::projects_root();
        let path = ui::library::free_project_path(
            &ui::library::collection_dir(&root, collection),
            "New Project",
        );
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
            if let Err(e) = ui::files::write_project(&path, &self.project) {
                log::error!("saving new project failed: {e}");
                self.report_file_error(format!("Creating the project failed. {e}"));
            }
            self.rescan();
        }
        self.autosave = Some(ui::files::Autosave::new(path.clone(), &self.project));
        self.note_opened(&path);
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
            return debug_driver::inject(content, debug.ui.clone(), shortcut);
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
        let project_name = self
            .project_path()
            .and_then(std::path::Path::file_stem)
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let page = iced::widget::column![
            icara::tab_strip(self.tab_bar()),
            home::page(
                &self.home_view,
                &self.home_listing,
                &self.home_search,
                &project_name,
                &documents,
            ),
        ];
        match self.file_error_banner() {
            Some(banner) => iced::widget::stack![page, banner].into(),
            None => page.into(),
        }
    }

    /// Top edge of the floating panels below the header. The sketch header
    /// is taller (tools plus constraints).
    fn panel_top(&self) -> f32 {
        if self.session().active_sketch.is_some() {
            240.0
        } else {
            140.0
        }
    }

    /// The document tab: the modeling workspace stack.
    fn document_page(&self) -> iced::Element<'_, Message> {
        use icara::shield;
        use iced::widget::{container, stack};
        use iced::Length::Fill;

        let viewport_shader = iced::widget::shader(&self.viewport)
            .width(Fill)
            .height(Fill);

        let panel_top = self.panel_top();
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
                    .width(icara::SIDE_PANEL_WIDTH),
            ))
            .padding(iced::Padding {
                top: panel_top,
                left: 10.0,
                right: 0.0,
                bottom: 10.0,
            }),
        );
        layers = layers.push(
            container(shield(self.view_controls()))
                .width(Fill)
                .height(Fill)
                .align_x(iced::alignment::Horizontal::Right)
                .align_y(iced::alignment::Vertical::Bottom)
                .padding(10),
        );
        if let Some(banner) = self.file_error_banner() {
            layers = layers.push(banner);
        }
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
        let history = |glyph, label, message| {
            icara::labeled_button(
                glyph,
                label,
                false,
                session.draft.is_none().then_some(message),
            )
        };
        let document = icara::captioned_group(
            "Document",
            row![
                doc("\u{21d7}", "Export", Message::ExportStep),
                history("\u{21b6}", "Undo", Message::Undo),
                history("\u{21b7}", "Redo", Message::Redo),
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

    /// The Projects tab, plus the document tab once a project is open.
    fn tab_bar(&self) -> iced::Element<'_, Message> {
        let on_projects = self.active_tab == home::ActiveTab::Projects;
        let mut tabs = iced::widget::row![icara::tab(
            "Projects",
            on_projects,
            Some(Message::ShowProjects)
        )]
        .spacing(4);
        if self.autosave.is_some() {
            tabs = tabs.push(icara::tab(
                format!("P  {}", self.document_name()),
                !on_projects,
                Some(Message::ShowDocument),
            ));
        }
        tabs.into()
    }

    /// Bottom-centered notice of the last failed file operation.
    fn file_error_banner(&self) -> Option<iced::Element<'_, Message>> {
        let Some((error, false)) = &self.file_error else {
            return None;
        };
        let banner = iced::widget::row![
            icara::error_banner(error.as_str()),
            icara::pill_button("\u{2715}", Some(Message::DismissFileError)),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center);
        Some(
            iced::widget::container(icara::shield(banner))
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Bottom)
                .padding(16)
                .into(),
        )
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
        let no_draft = self.draft().is_none();
        let add = |label, kind, enabled: bool| {
            icara::labeled_button(
                step_glyph(kind),
                label,
                false,
                (enabled && no_draft).then_some(Message::AddStep(kind)),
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

    #[expect(clippy::unused_self, reason = "iced subscription takes &self")]
    fn subscription(&self) -> Subscription<Message> {
        let ticks = time::every(time::Duration::from_millis(20)).map(|_| Message::Tick);
        let keys = iced::event::listen_with(|event, status, _window| match event {
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
                Some(Message::RollbackDragEnd)
            }
            _ => shortcut(&event, status),
        });
        let close = iced::window::close_requests().map(Message::CloseRequested);
        Subscription::batch([ticks, keys, close])
    }
}

/// The message bound to a key press, plain keys only when no widget captured it.
fn shortcut(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    use iced::keyboard::{key::Named, Key};
    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) = event
    else {
        return None;
    };
    let primary = modifiers.command() || modifiers.control();
    let uncaptured = status == iced::event::Status::Ignored;
    let plain = uncaptured && !primary && !modifiers.alt() && !modifiers.shift();
    match key.as_ref() {
        Key::Character("z") if primary && modifiers.shift() => Some(Message::Redo),
        Key::Character("z") if primary => Some(Message::Undo),
        Key::Character("y") if primary => Some(Message::Redo),
        Key::Character("s") if primary => Some(Message::FlushProject),
        Key::Named(Named::Escape) if uncaptured => Some(Message::Escape),
        Key::Named(Named::Delete | Named::Backspace) if plain => Some(Message::DeleteSelection),
        Key::Character(c) if plain => {
            let tool = match c.to_ascii_lowercase().as_str() {
                "l" => SketchTool::Line,
                "r" => SketchTool::Rectangle,
                "c" => SketchTool::Circle,
                "a" => SketchTool::Arc,
                "t" => SketchTool::Trim,
                _ => return None,
            };
            Some(Message::ToolKey(tool))
        }
        _ => None,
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
        .exit_on_close_request(false)
        .run()
        .unwrap();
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

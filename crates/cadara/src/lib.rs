#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

use iced::{time, Subscription};
use modeling_module::operation::{
    extrude::ExtrudeMode,
    sketch::{Plane, Sketch, SketchChange, SketchPlane},
    ModelingOperation,
};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::{Rollback, SessionChange, SketchTool};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::camera::StandardView;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
use std::sync::Arc;
use uuid::Uuid;
use workspace::Workspace;

mod constraint_tool;
#[cfg(not(target_arch = "wasm32"))]
mod debug_commands;
#[cfg(not(target_arch = "wasm32"))]
mod debug_driver;
mod design_panel;
mod dialogs;
mod dimension;
mod draft;
mod explorer;
mod export;
mod glyphs;
mod home;
mod inserts;
mod joints;
mod measure;
mod numbers;
mod parameters;
mod params;
mod parts_panel;
mod project_io;
mod recent;
mod search;
mod section;
mod selection;
mod sketch;
mod sketch_dialog;
mod sketch_plane;
mod tabs;
mod thumbnails;
mod title;
pub mod ui;
mod view_controls;

// Dialog and panel flags are independent of each other.
#[allow(clippy::struct_excessive_bools)]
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
    /// Constraint selected via its viewport glyph.
    selected_constraint: Option<Uuid>,
    /// Design tree collapsed to its heading.
    design_collapsed: bool,
    /// Parts panel collapsed to its heading.
    parts_collapsed: bool,
    /// Body row selected in the Parts panel, inserts select through the viewport.
    body_selected: Option<modeling_module::body::BodyId>,
    /// Parameters panel collapsed to its heading.
    params_collapsed: bool,
    params: parameters::ParamsUi,
    /// Step whose dialog is open.
    selected_step: Option<Uuid>,
    /// Row selected in the Design panel.
    tree_selected: Option<Uuid>,
    /// The Design panel takes the tree keys, set by a press inside it.
    tree_focused: bool,
    /// Inline rename in progress in the timeline.
    renaming: Option<design_panel::Renaming>,
    /// Open row or title menu and where it opens.
    menu: Option<(design_panel::MenuTarget, iced::Point)>,
    /// Entry of the open menu whose submenu shows.
    menu_submenu: Option<usize>,
    /// Measured height of the title box, to open its menu below it.
    title_height: f32,
    /// Height of the open parameter dialog, for the free part of the view.
    dialog_height: f32,
    /// Name of the open draft, shown as its dialog title.
    rename_draft: String,
    /// Offset field contents of the sketch dialog.
    value_input: String,
    /// Newly created step awaiting Accept or Cancel in its dialog.
    pending_step: Option<Uuid>,
    /// Draft input that viewport picks go to.
    active_field: Option<selection::PickField>,
    /// Viewport picks the active field last read.
    read_picks: Option<selection::PickSnapshot>,
    /// Text typed into the draft dialog's number fields.
    numbers: std::collections::BTreeMap<numbers::Number, String>,
    /// A number field was typed into since the dialog opened.
    numbers_edited: bool,
    /// What the newest draft undo step groups, extended while it continues.
    draft_batch: Option<draft::DraftBatch>,
    /// The draft's operation mode is the user's, not derived from the depth sign.
    mode_chosen: bool,
    /// `To face` is chosen for the extrude but no face is picked yet.
    end_face_pending: bool,
    /// Sketch draft waiting for a plane picked in the view.
    plane_pick: Option<sketch_plane::PlanePick>,
    /// Typed text of the sketch dialog's offset field.
    offset_input: String,
    /// The next drawn shape becomes construction geometry.
    construction_armed: bool,
    last_sizes: draft::LastSizes,
    /// Constraint message the sketch dialog shows for a while.
    sketch_notice: Option<constraint_tool::SketchNotice>,
    /// Ticks left of the prompt highlight after a rejected pick.
    prompt_blink: u32,
    /// Dimension whose value is being typed.
    dimension_edit: Option<dimension::DimensionEdit>,
    /// Constraint glyph under the cursor.
    hovered_glyph: Option<Uuid>,
    /// Every constraint glyph shows, kept in the library state for all documents.
    show_constraints: bool,
    /// The Joint dialog's first-use explanation was dismissed on this machine.
    joint_intro_dismissed: bool,
    /// Sketch clicks already seen, see `ModelingViewportState::sketch_clicks`.
    seen_sketch_clicks: u32,
    /// The document picker of a new insert is open.
    insert_picker: Option<inserts::InsertPicker>,
    source_bodies: inserts::SourceBodies,
    /// The Section Analysis panel is open.
    section: Option<section::SectionPanel>,
    /// Why the last reorder of the selected step was refused.
    reorder_notice: Option<String>,
    /// Step waiting for the confirmation to delete it.
    confirm_delete_step: Option<Uuid>,
    /// Which top-level tab is showing.
    active_tab: home::ActiveTab,
    /// Page inside the Projects tab.
    home_view: home::HomeView,
    /// History, drafts, menus and selection of the Projects tab.
    home: home::HomeState,
    /// Cached scan of the projects folder.
    home_listing: ui::library::Listing,
    /// Writes the project the App fields edit back to its file, `None`
    /// while no document tab shows.
    autosave: Option<ui::files::Autosave>,
    /// Other loaded projects, shown on the Projects tab or by background
    /// tabs.
    open_projects: Vec<project_io::OpenProject>,
    /// Open document tabs in strip order.
    tabs: Vec<tabs::Tab>,
    /// Tab whose state the App fields hold.
    active_doc: Option<usize>,
    /// Tab drag and close confirmation.
    tab_strip: tabs::TabStrip,
    /// Document previews for tabs and the Projects tab.
    thumbnails: thumbnails::Thumbnails,
    /// Last failed file operation and whether its banner was dismissed.
    file_error: Option<(String, bool)>,
    /// The open Export dialog.
    export: Option<export::ExportDialog>,
    /// The open Measure panel and what it measured.
    measure: Option<measure::MeasureTool>,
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
    SetTool(SketchTool),
    /// A tool's keyboard shortcut, ignored unless the sketch tools show.
    ToolKey(SketchTool),
    /// Enter outside text fields: converts the ruler, else accepts the sketch.
    Confirm,
    /// D: converts the ruler, else arms the Dimension constraint.
    DimensionKey,
    /// Opens the value field of the selection's ruler.
    ConvertRuler,
    HoverGlyph(Option<Uuid>),
    ShowConstraints(bool),
    /// Shift+C.
    ToggleShowConstraints,
    CommitRuler,
    /// Deletes the sketch selection while sketching.
    DeleteSelection,
    /// A Constrain toolbar button.
    ConstraintButton(modeling_module::session_data::ConstraintKind),
    SelectDimension(Uuid),
    SelectConstraint(Uuid),
    DeleteConstraint,
    DeleteDimension,
    ToggleStepVisibility(Uuid),
    ToggleDesignPanel,
    TogglePartsPanel,
    TogglePartVisibility(modeling_module::body::PartId),
    SelectPart(modeling_module::body::PartId),
    SelectRow(Uuid),
    ClearRowSelection,
    EditStep(Uuid),
    /// The timeline cursor was dragged to the gap after this many steps.
    CursorDrag(usize),
    /// A timeline row dragged from one gap to another, counted in steps.
    ReorderStep(usize, usize),
    DeleteStep,
    ConfirmDeleteStep,
    CancelDeleteStep,
    OpenMenu(design_panel::MenuTarget, iced::Point),
    CloseMenu,
    /// The pointer entered a row of the open menu.
    HoverMenu(Option<usize>),
    StartRename(design_panel::RenameTarget),
    RenameInput(String),
    CommitRename,
    SetRollback(Rollback),
    TreeKey(design_panel::TreeKey),
    /// A press outside the timeline, which takes the keys and selection from the Design panel.
    Blur,
    /// A press some widget captured.
    PointerPressed,
    AddStep(StepKind),
    PickInsertSource(
        project::DocumentId,
        modeling_module::operation::insert::InsertTarget,
    ),
    CloseInsertPicker,
    InsertPicker(inserts::PickerMessage),
    /// Opens the placement of the picked insert in its dialog.
    MoveInsert,
    ToggleInsertGrounded,
    Section(section::SectionMessage),
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    ValueInput(String),
    NumberText(numbers::Field, String),
    NumberFocused(numbers::Field),
    /// Makes the field the pick target, or stops picking when it already is.
    ActivateField(selection::PickField),
    ClearField(selection::PickField),
    SetExtrudeExtent(ExtentKind),
    SetExtrudeMode(ExtrudeMode),
    AcceptStep,
    CancelStep,
    Escape,
    SetRevolveAxis(modeling_module::operation::pattern::WorldAxis),
    SetDatumPlane(Plane),
    ToggleConstruction,
    SetPatternKind(PatternKind),
    SetPatternMirror(SketchPlane),
    FlipPatternDirection,
    SetPatternDirection(modeling_module::operation::pattern::WorldAxis),
    SetPatternAxis(modeling_module::operation::pattern::WorldAxis),
    SetSketchPlane(SketchPlane),
    /// Offers the planes in the view again for the drafted sketch.
    ChangeSketchPlane,
    CommitSketchOffset,
    Params(parameters::ParamMessage),
    ToggleParamsPanel,
    /// Takes a completion offered under a number field.
    Suggest(numbers::Field, numbers::Suggestion),
    /// Tab outside widgets that take it.
    TabKey,
    SetUnits(modeling_module::expression::Units),
    DismissJointIntro,
    SetJointKind(modeling_module::operation::joint::JointKind),
    ToggleJointFlip,
    StartDocRename,
    TitleResized(iced::Size),
    DialogResized(iced::Size),
    ShowInProject,
    DocRenameDraft(String),
    CommitDocRename,
    Home(home::HomeMessage),
    Tab(tabs::TabMessage),
    FlushProject,
    DismissFileError,
    CloseRequested(iced::window::Id),
    ImportProject,
    Export(export::ExportMessage),
    /// Opens or closes the Measure panel.
    ToggleMeasure,
    /// Name and bytes of the project file picked in the browser.
    #[cfg(target_arch = "wasm32")]
    ProjectPicked(Option<(String, Vec<u8>)>),
    Thumbnails(thumbnails::Event),
    Undo,
    Redo,
    FitView,
    SetView(StandardView),
    #[cfg(not(target_arch = "wasm32"))]
    DebugWriteShot(iced::window::Screenshot, String),
}

/// Extent kinds the extrude dialog can switch to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExtentKind {
    Blind,
    Symmetric,
    ThroughAll,
    UpToFace,
}

/// Pattern types the pattern dialog can switch to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PatternKind {
    Mirror,
    Linear,
    Circular,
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
    Insert,
    Joint,
}

impl App {
    fn new() -> Self {
        let mut reg = project::ModuleRegistry::new();
        reg.register::<ModelingModule>();
        let (project, project_view, data_uuid, document_id) = Self::blank_project(&reg);

        let mut viewport = viewport::Viewport::new(project_view.clone());
        let workspace = modeling_workspace::ModelingWorkspace {
            data_uuid,
            document: document_id,
        };
        // TODO: this should dynamically select the first fitting plugin
        let plugin = workspace.viewport_plugins()[0].clone();
        viewport.pipeline.add_dynamic_plugin(plugin).unwrap();
        let library_state = ui::library::load_state(&ui::library::projects_root());
        let mut app = Self {
            viewport,
            project,
            project_view,
            reg,
            data_uuid,
            document_id,
            doc_rename: None,
            selected_step: None,
            tree_selected: None,
            tree_focused: false,
            renaming: None,
            menu: None,
            menu_submenu: None,
            title_height: 40.0,
            dialog_height: 0.0,
            rename_draft: String::new(),
            selected_constraint: None,
            design_collapsed: false,
            parts_collapsed: false,
            body_selected: None,
            params_collapsed: false,
            params: parameters::ParamsUi::default(),
            pending_step: None,
            value_input: String::new(),
            active_field: None,
            read_picks: None,
            numbers: std::collections::BTreeMap::new(),
            numbers_edited: false,
            draft_batch: None,
            mode_chosen: false,
            end_face_pending: false,
            plane_pick: None,
            offset_input: String::new(),
            construction_armed: false,
            last_sizes: draft::LastSizes::default(),
            sketch_notice: None,
            prompt_blink: 0,
            dimension_edit: None,
            hovered_glyph: None,
            show_constraints: library_state.show_constraints,
            joint_intro_dismissed: library_state.joint_intro_dismissed,
            seen_sketch_clicks: 0,
            insert_picker: None,
            source_bodies: inserts::SourceBodies::default(),
            section: None,
            reorder_notice: None,
            confirm_delete_step: None,
            active_tab: home::ActiveTab::Projects,
            home_view: home::HomeView::default(),
            home: home::HomeState::default(),
            home_listing: ui::library::Listing::default(),
            autosave: None,
            open_projects: Vec::new(),
            tabs: Vec::new(),
            active_doc: None,
            tab_strip: tabs::TabStrip::default(),
            thumbnails: thumbnails::Thumbnails::default(),
            file_error: None,
            export: None,
            measure: None,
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
        self.poll_thumbnails();
        self.close_stale_submenu();
        self.expand_hovered_folder();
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
        let mut touched: Vec<Uuid> = drained.iter().map(|(id, _)| *id).collect();
        touched.dedup();
        for sketch_id in touched {
            let mut changes: Vec<SketchChange> = drained
                .iter()
                .filter(|(id, _)| *id == sketch_id)
                .map(|(_, change)| change.clone())
                .collect();
            let added: Vec<Uuid> = changes
                .iter()
                .filter_map(|change| match change {
                    SketchChange::AddEntity { id, .. } => Some(*id),
                    _ => None,
                })
                .collect();
            if self.construction_armed && !added.is_empty() {
                self.construction_armed = false;
                changes.extend(added.into_iter().map(|id| SketchChange::SetConstruction {
                    id,
                    construction: true,
                }));
            }
            self.edit_sketch(sketch_id, changes);
        }
        self.apply_constraint_picks();
        self.apply_projections();
        let clicks = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or(0, |s| s.sketch_clicks);
        let clicked = clicks != self.seen_sketch_clicks;
        if clicked {
            self.seen_sketch_clicks = clicks;
            self.selected_constraint = None;
        }
        self.sync_ruler_edit(clicked);
        let placement = self.apply_dimension_placement();
        if tool_done {
            self.commit_session(SessionChange::SetTool(SketchTool::Select));
        }
        self.sync_section();
        self.apply_plane_pick();
        self.apply_manipulator_moves();
        // Ticks also drive redraws: Program::update mutates camera state
        // through a Mutex but does not request a redraw on its own, so
        // without them rotation, panning and resize never reach the screen.
        self.viewport.update(self.project_view.clone());
        self.sync_field();
        self.sync_preview();
        self.sync_manipulator();
        self.sync_free_frame();
        self.sync_measure();
        iced::Task::batch([placement, self.run_debug_commands()])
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
        self.project
            .apply_changes_in(cb, self.document_id, &self.reg)
            .unwrap();
        self.project_view = Arc::new(self.project.create_view(&self.reg).unwrap());
    }

    /// Steps the change log one entry back or forward.
    fn undo_redo(&mut self, undo: bool) {
        if self.draft().is_some() {
            self.drop_ruler_edit();
            if self.armed_constraint().is_some() {
                self.commit_session(SessionChange::SetTool(SketchTool::Select));
            }
            self.commit_session(if undo {
                SessionChange::UndoDraft
            } else {
                SessionChange::RedoDraft
            });
            self.draft_batch = None;
            if let Some(name) = self.draft().map(|d| d.step.name.clone()) {
                self.rename_draft = name;
            }
            self.load_numbers();
            self.sync_offset_input();
            if let Some(field) = self.active_field {
                self.activate_field(field);
            }
            return;
        }
        let before = self.steps();
        if undo {
            self.project.undo_in(self.document_id);
        } else {
            self.project.redo_in(self.document_id);
        }
        self.project_view = Arc::new(self.project.create_view(&self.reg).unwrap());
        self.close_vanished_tabs();
        self.carry_rollback_over(&before);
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

    /// Keeps the steps the bar rolled back rolled back after the steps changed from `before`.
    fn carry_rollback_over(&mut self, before: &[modeling_module::persistent_data::Step]) {
        let (rollback, removed) = self.session().carried_over(before, &self.steps());
        if rollback != self.session().rollback {
            self.commit_session(SessionChange::SetRollback(rollback));
        }
        if removed != self.session().removed_rolled_back {
            self.commit_session(SessionChange::SetRemovedRolledBack(removed));
        }
    }

    /// Opens a committed sketch as a draft in sketch mode, ending any pick aimed at another step.
    fn enter_sketch(&mut self, step_id: Uuid) {
        if self.draft().is_some() {
            return;
        }
        let Some(step) = self.steps().into_iter().find(|s| s.id == step_id) else {
            return;
        };
        self.open_edit_draft(step);
        self.commit_session(SessionChange::EnterSketch(step_id));
    }

    /// Commits one session change through the normal pipeline.
    fn commit_session(&mut self, change: SessionChange) {
        self.commit(|data, cb| {
            data.apply_session(change, cb);
        });
    }

    /// The session state as seen by the current project view.
    fn session(&self) -> &modeling_module::session_data::SessionData {
        self.project_view
            .open_data_by_id::<ModelingModule>(self.data_uuid)
            .unwrap()
            .session_data
    }

    #[allow(clippy::too_many_lines)]
    fn update(&mut self, message: Message) -> iced::Task<Message> {
        let confirming_delete =
            self.confirm_delete_step.is_some() && self.active_tab == home::ActiveTab::Document;
        match message {
            Message::Tick => return self.tick(),
            Message::CloseRequested(window) => return self.close_window(window),
            // The delete confirm is modal: Enter confirms, Esc cancels, other keys wait.
            Message::Confirm if confirming_delete => {
                return self.update_tree(&Message::ConfirmDeleteStep);
            }
            Message::Escape if confirming_delete => {
                return self.update_tree(&Message::CancelDeleteStep);
            }
            Message::AddStep(_)
            | Message::MoveInsert
            | Message::ToggleMeasure
            | Message::ToolKey(_)
            | Message::DeleteSelection
            | Message::ToggleConstruction
            | Message::DimensionKey
            | Message::ToggleShowConstraints
            | Message::TreeKey(_)
            | Message::Undo
            | Message::Redo
            | Message::Section(_)
                if confirming_delete => {}
            // Sketch and step keys act on the document on screen only.
            Message::AddStep(_)
            | Message::Section(_)
            | Message::MoveInsert
            | Message::ToggleMeasure
            | Message::ToolKey(_)
            | Message::DeleteSelection
            | Message::ToggleConstruction
            | Message::Confirm
            | Message::DimensionKey
            | Message::ToggleShowConstraints
                if self.active_tab != home::ActiveTab::Document => {}
            Message::TreeKey(_)
                if !self.tree_focused
                    || self.renaming.is_some()
                    || self.doc_rename.is_some()
                    || self.active_tab != home::ActiveTab::Document => {}
            Message::HoverMenu(submenu) => self.menu_submenu = submenu,
            Message::Confirm | Message::DeleteSelection
                if self.tree_focused
                    && self.tree_selected.is_some()
                    && self.insert_picker.is_none()
                    && self.session().active_sketch.is_none()
                    && self.draft().is_none() =>
            {
                let key = if matches!(message, Message::Confirm) {
                    design_panel::TreeKey::Edit
                } else {
                    design_panel::TreeKey::Delete
                };
                return self.update_tree(&Message::TreeKey(key));
            }
            Message::EnterSketch(step_id) => self.enter_sketch(step_id),
            Message::ToggleDesignPanel => self.design_collapsed = !self.design_collapsed,
            Message::TogglePartsPanel => self.parts_collapsed = !self.parts_collapsed,
            Message::ToggleParamsPanel => self.params_collapsed = !self.params_collapsed,
            Message::Params(message) => return self.update_parameters(message),
            Message::Suggest(field, suggestion) => self.accept_suggestion(field, suggestion),
            Message::TabKey => {
                if let Some(task) = self.tab_in_parameter() {
                    return task;
                }
                self.complete_typing();
            }
            Message::SetUnits(units) => {
                self.menu = None;
                if units != self.units() {
                    self.set_units(units);
                }
            }
            Message::TreeKey(design_panel::TreeKey::Rename) if self.params.selected.is_some() => {
                let name = self.params.selected.clone().unwrap_or_default();
                return self.update_parameters(parameters::ParamMessage::Edit(name));
            }
            Message::TogglePartVisibility(part) => {
                self.menu = None;
                self.commit_session(SessionChange::TogglePartVisibility(part));
                self.remember_hidden();
            }
            Message::SelectPart(part) => {
                self.clear_parameter_selection();
                self.body_selected = match &part {
                    modeling_module::body::PartId::Body(body) => Some(body.clone()),
                    modeling_module::body::PartId::Insert(_) => None,
                };
                self.viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        if s.pick_mode != PickMode::Normal {
                            return;
                        }
                        s.selected_part = match part {
                            modeling_module::body::PartId::Insert(step) => {
                                s.selected.clear();
                                Some(step)
                            }
                            modeling_module::body::PartId::Body(_) => None,
                        };
                    });
            }
            Message::ToggleStepVisibility(step_id) => {
                self.commit_session(SessionChange::ToggleStepVisibility(step_id));
                self.remember_hidden();
            }
            Message::ToggleConstruction => self.toggle_construction(),
            Message::NumberText(field, text) => self.update_number_text(field, text),
            Message::NumberFocused(field) => {
                if self.params.typing != Some(field) {
                    self.params.typing = None;
                }
            }
            Message::CommitSketchOffset => self.commit_sketch_offset(),
            Message::ConvertRuler => return self.convert_ruler(),
            Message::HoverGlyph(id) => self.hover_glyph(id),
            Message::ShowConstraints(show) => self.set_show_constraints(show),
            Message::ToggleShowConstraints => {
                if self.session().active_sketch.is_some() {
                    self.set_show_constraints(!self.show_constraints);
                }
            }
            Message::CommitRuler => self.commit_ruler(),
            Message::Confirm if self.dimension_edit.is_some() => self.commit_ruler(),
            Message::DimensionKey if self.dimension_edit.is_some() => {}
            Message::DimensionKey | Message::Confirm if self.ruler().is_some() => {
                return self.convert_ruler();
            }
            Message::DimensionKey => {
                self.press_constraint(modeling_module::session_data::ConstraintKind::Dimension);
            }
            Message::Confirm if self.insert_picker.is_some() => {
                if let Some((source, target)) =
                    self.insert_picker.as_ref().and_then(|p| p.selected.clone())
                {
                    self.update_inserts(&Message::PickInsertSource(source, target));
                }
            }
            Message::Confirm => {
                let sketching = self
                    .session()
                    .active_sketch
                    .is_some_and(|id| self.drafting(id));
                if sketching && self.plane_pick.is_none() && self.offset_error().is_none() {
                    self.accept_draft();
                }
            }
            Message::ChangeSketchPlane => {
                if self.plane_pick.is_none() {
                    self.start_plane_pick(sketch_plane::PlanePick::Change);
                }
            }
            Message::SetTool(tool) => self.commit_session(SessionChange::SetTool(tool)),
            Message::ToolKey(tool) => {
                if self.session().active_sketch.is_some() {
                    self.commit_session(SessionChange::SetTool(tool));
                }
            }
            Message::DeleteSelection => self.delete_selection(),
            // The Projects tab handles its own Esc.
            Message::Escape if self.active_tab != home::ActiveTab::Document => {}
            Message::Escape if self.doc_rename.is_some() => self.doc_rename = None,
            Message::Escape if self.params.edit.is_some() => self.params.edit = None,
            Message::Escape if self.params.selected.is_some() => self.clear_parameter_selection(),
            Message::Escape if self.section.is_some() => self.close_section(),
            Message::Section(message) => self.update_section(message),
            Message::Undo | Message::Redo if self.active_tab != home::ActiveTab::Document => {
                if let Some(path) = self
                    .home_view
                    .project_path()
                    .map(std::path::Path::to_path_buf)
                {
                    self.undo_redo_project(&path, matches!(message, Message::Undo));
                }
            }
            // Undo belongs to the document title while it is being typed.
            Message::Undo | Message::Redo if self.doc_rename.is_some() => {}
            Message::ConstraintButton(_)
            | Message::SelectConstraint(_)
            | Message::DeleteConstraint
            | Message::DeleteDimension => self.update_constraints(&message),
            Message::SelectDimension(id) => return self.edit_dimension(id),
            Message::AcceptStep
            | Message::CancelStep
            | Message::Escape
            | Message::SelectRow(_)
            | Message::ClearRowSelection
            | Message::EditStep(_)
            | Message::CursorDrag(_)
            | Message::ReorderStep(..)
            | Message::DeleteStep
            | Message::ConfirmDeleteStep
            | Message::CancelDeleteStep
            | Message::OpenMenu(..)
            | Message::CloseMenu
            | Message::StartRename(_)
            | Message::RenameInput(_)
            | Message::CommitRename
            | Message::SetRollback(_)
            | Message::TreeKey(_) => return self.update_tree(&message),
            Message::Blur => {
                // A press anywhere can move focus off the number field being typed into.
                self.draft_batch = None;
                return self.update_tree(&message);
            }
            Message::PointerPressed => self.draft_batch = None,
            Message::AddStep(_)
            | Message::ValueInput(_)
            | Message::ActivateField(_)
            | Message::ClearField(_)
            | Message::SetExtrudeExtent(_)
            | Message::SetExtrudeMode(_)
            | Message::SetRevolveAxis(_)
            | Message::SetDatumPlane(_)
            | Message::SetPatternKind(_)
            | Message::SetPatternMirror(_)
            | Message::FlipPatternDirection
            | Message::SetPatternDirection(_)
            | Message::SetPatternAxis(_)
            | Message::SetSketchPlane(_) => self.update_params(&message),
            Message::InsertPicker(message) => self.update_insert_picker(message),
            Message::MoveInsert => self.move_picked_insert(),
            Message::PickInsertSource(..)
            | Message::CloseInsertPicker
            | Message::ToggleInsertGrounded => {
                self.update_inserts(&message);
            }
            Message::SetJointKind(_) | Message::ToggleJointFlip | Message::DismissJointIntro => {
                self.update_joints(&message);
            }
            Message::StartDocRename
            | Message::DocRenameDraft(_)
            | Message::CommitDocRename
            | Message::TitleResized(_)
            | Message::ShowInProject => return self.update_title(message),
            Message::Home(message) => return self.update_home(message),
            Message::Tab(message) => self.update_tabs(message),
            Message::ImportProject => return self.import_project(),
            #[cfg(target_arch = "wasm32")]
            Message::ProjectPicked(picked) => {
                if let Some((name, bytes)) = picked {
                    self.import_project_bytes(std::path::Path::new(&name), &bytes);
                }
            }
            Message::FlushProject | Message::DismissFileError => self.update_files(&message),
            Message::Export(message) => self.update_export(message),
            Message::ToggleMeasure => self.toggle_measure(),
            Message::Thumbnails(event) => self.update_thumbnails(event),
            Message::Undo | Message::Redo => self.undo_redo(matches!(message, Message::Undo)),
            Message::FitView => self.fit_view(),
            Message::DialogResized(size) => self.dialog_height = size.height,
            Message::SetView(view) => self.set_view(view),
            #[cfg(not(target_arch = "wasm32"))]
            Message::DebugWriteShot(shot, path) => {
                debug_driver::write_raw_screenshot(&shot, &path);
            }
        }
        iced::Task::none()
    }

    /// Escape backs out one level per press: the Export dialog or Measure
    /// panel closes (its picks first), a drawing tool ends, then an
    /// active pick field stops, then the open draft closes, then selections
    /// clear, then the open dialog closes.
    fn escape(&mut self) {
        if self.export.take().is_some() || self.insert_picker.take().is_some() {
            return;
        }
        if self.measure.is_some() {
            self.escape_measure();
            return;
        }
        if self.drop_ruler_edit() {
            return;
        }
        if self.plane_pick.is_some() {
            self.leave_plane_pick();
            return;
        }
        if self.clear_constraint_picks() {
            return;
        }
        let session = self.session();
        if session.active_sketch.is_some() && session.active_tool != SketchTool::Select {
            self.commit_session(SessionChange::SetTool(SketchTool::Select));
            return;
        }
        if session.draft.is_some() {
            // A sketch with edits in it survives Esc, only Cancel discards it.
            let keep = session.draft.as_ref().is_some_and(|d| {
                matches!(d.step.operation, ModelingOperation::Sketch(_)) && !d.history.is_empty()
            });
            if self.active_field.is_some() {
                self.deactivate_field();
            } else if !keep {
                self.cancel_draft();
            }
            return;
        }
        let has_selection = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| {
                !s.sketch_selection.is_empty()
                    || !s.selected.is_empty()
                    || s.selected_part.is_some()
                    || !s.picked_regions.is_empty()
            });
        if has_selection || self.selected_constraint.is_some() || self.body_selected.is_some() {
            self.release_fields();
            self.body_selected = None;
            self.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.sketch_selection.clear();
                });
            self.selected_constraint = None;
            return;
        }
        self.pending_step = None;
        self.selected_step = None;
    }

    fn delete_selection(&mut self) {
        self.hover_glyph(None);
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
        let changes: Vec<SketchChange> = self
            .selected_constraint
            .take()
            .into_iter()
            .map(|id| SketchChange::DeleteConstraint { id })
            .chain(modeling_workspace::viewport::sketch_mode::delete_changes(
                &sketch, &picks,
            ))
            .collect();
        self.edit_sketch(step_id, changes);
    }

    /// File actions and Projects-tab navigation.
    fn update_files(&mut self, message: &Message) {
        match message {
            Message::FlushProject => {
                let _ = self.flush_autosave();
            }
            Message::DismissFileError => {
                if let Some((_, dismissed)) = &mut self.file_error {
                    *dismissed = true;
                }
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

    /// `<label> N`, numbered past every step already named `<label> N` so a
    /// new step never repeats a live name.
    pub(crate) fn next_step_name(&self, label: &str) -> String {
        let last = self
            .steps()
            .iter()
            .filter_map(|s| {
                s.name
                    .strip_prefix(label)?
                    .strip_prefix(' ')?
                    .parse::<u32>()
                    .ok()
            })
            .max()
            .unwrap_or(0);
        format!("{label} {}", last + 1)
    }

    /// The sketch currently being edited, cloned from the project view, with
    /// projected edges resolved.
    fn active_sketch(&self) -> Option<(Uuid, Sketch)> {
        let data = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.data_uuid)
            .unwrap();
        let step_id = data.session_data.active_sketch?;
        let sketch = data
            .session_data
            .step(data.persistent.steps(), step_id)
            .and_then(|s| match &s.operation {
                modeling_module::operation::ModelingOperation::Sketch(sk) => Some(sk.clone()),
                _ => None,
            })?;
        Some((step_id, self.shown_sketch(step_id, sketch)))
    }

    fn view(&self) -> iced::Element<'_, Message> {
        let content = match self.active_tab {
            home::ActiveTab::Projects => self.home_page(),
            home::ActiveTab::Document => self.document_page(),
        };
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(debug) = &self.debug {
            return debug_driver::inject(
                content,
                debug.ui.clone(),
                &[app_event, home::event_message],
            );
        }
        content
    }

    /// The document tab: the modeling workspace stack.
    #[allow(clippy::too_many_lines)]
    fn document_page(&self) -> iced::Element<'_, Message> {
        use icara::shield;
        use iced::widget::{container, stack};
        use iced::Length::Fill;

        let viewport_shader = iced::widget::shader(&self.viewport)
            .width(Fill)
            .height(Fill);

        // Every floating layer is shielded: presses and wheel scrolls on
        // panels, headers, and disabled buttons never reach the viewport.
        let mut layers = stack![viewport_shader];
        for overlay in self.annotation_overlays() {
            layers = layers.push(overlay);
        }
        if self.steps().is_empty() && self.draft().is_none() && self.insert_picker.is_none() {
            layers = layers.push(
                iced::widget::container(icara::empty_prompt(
                    "Start with a sketch, or insert a part from this project",
                    [
                        ("Sketch", Message::AddStep(StepKind::Sketch)),
                        ("Insert", Message::AddStep(StepKind::Insert)),
                    ],
                ))
                .center(Fill),
            );
        }
        if let Some(overlay) = self.measure_overlay() {
            layers = layers.push(overlay);
        }
        layers = layers.push(shield(self.header()));
        layers = layers.push(
            container(shield(
                iced::widget::column![
                    self.doc_title(),
                    self.design_panel(),
                    self.parts_panel(),
                    self.parameters_panel()
                ]
                .spacing(10)
                .width(crate::design_panel::SIDE_PANEL_WIDTH),
            ))
            .padding(iced::Padding {
                top: PANEL_TOP,
                left: design_panel::COLUMN_MARGIN,
                right: 0.0,
                bottom: design_panel::COLUMN_MARGIN,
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
        if let Some(ruler) = self.ruler_overlay() {
            layers = layers.push(ruler);
        }
        if let Some(tip) = self.plane_tip() {
            layers = layers.push(tip);
        }
        if let Some(dialog) = self.param_dialog() {
            let dialog = iced::widget::sensor(shield(dialog))
                .key(self.selected_step)
                .on_show(Message::DialogResized)
                .on_resize(Message::DialogResized);
            layers = layers.push(container(dialog).padding(iced::Padding {
                top: PANEL_TOP,
                left: design_panel::DIALOG_LEFT,
                right: 0.0,
                bottom: design_panel::COLUMN_MARGIN,
            }));
        }
        if let Some(dialog) = self.section_dialog() {
            layers = layers.push(container(shield(dialog)).padding(iced::Padding {
                top: PANEL_TOP,
                left: design_panel::DIALOG_LEFT,
                right: 0.0,
                bottom: design_panel::COLUMN_MARGIN,
            }));
        }
        if let Some(panel) = self.measure_panel() {
            layers = layers.push(container(shield(panel)).padding(iced::Padding {
                top: PANEL_TOP,
                left: design_panel::DIALOG_LEFT,
                right: 0.0,
                bottom: design_panel::COLUMN_MARGIN,
            }));
        }
        if let Some(dialog) = self.insert_picker() {
            layers = layers.push(dialog);
        }
        if let Some(menu) = self.menu_layer() {
            layers = layers.push(menu);
        }
        if let Some(dialog) = self.export_dialog() {
            layers = layers.push(dialog);
        }
        if let Some(dialog) = self.delete_parameter_dialog() {
            layers = layers.push(dialog);
        }
        if let Some(dialog) = self.delete_step_dialog() {
            layers = layers.push(dialog);
        }
        if let Some(dialog) = self.close_tab_dialog() {
            layers = layers.push(dialog);
        }
        if let Some(label) = self.manipulator_label() {
            layers = layers.push(label);
        }
        layers.into()
    }

    /// Sketch annotations: dimension pills and constraint glyphs, nudged
    /// apart so overlapping anchors stay readable.
    fn annotation_overlays(&self) -> Vec<iced::Element<'_, Message>> {
        use iced::widget::container;

        enum Plate {
            Dimension(String),
            Glyph(glyphs::Glyph),
        }
        let mut annotations: Vec<(Uuid, iced::Point, Plate)> = self
            .dimension_labels()
            .into_iter()
            .map(|(id, label, pos)| (id, pos, Plate::Dimension(label)))
            .collect();
        annotations.extend(
            self.constraint_glyphs()
                .into_iter()
                .map(|g| (g.id, g.at, Plate::Glyph(g))),
        );
        for i in 1..annotations.len() {
            let (before, after) = annotations.split_at_mut(i);
            let pos = &mut after[0].1;
            while before
                .iter()
                .any(|(_, p, _)| (p.x - pos.x).abs() < 34.0 && (p.y - pos.y).abs() < 14.0)
            {
                pos.y += 16.0;
            }
        }
        let mut overlays = Vec::new();
        for (id, pos, plate) in annotations {
            let mut row = iced::widget::row![].spacing(2);
            let mut offset = glyphs::PLATE_OFFSET;
            match plate {
                Plate::Dimension(_)
                    if self.dimension_edit.as_ref().and_then(|e| e.existing) == Some(id) =>
                {
                    continue;
                }
                Plate::Dimension(label) => {
                    offset = dimension::VALUE_OFFSET;
                    row = row.push(icara::pill_button(
                        label,
                        Some(Message::SelectDimension(id)),
                    ));
                }
                Plate::Glyph(glyph) => {
                    let selected = self.selected_constraint == Some(id);
                    let plate = icara::glyph_button(
                        glyph.symbol,
                        selected || self.hovered_glyph == Some(id),
                        glyph.alert,
                        Some(Message::SelectConstraint(id)),
                    );
                    row = row.push(icara::with_tip(
                        iced::widget::mouse_area(plate)
                            .on_enter(Message::HoverGlyph(Some(id)))
                            .on_exit(Message::HoverGlyph(None)),
                        glyph.tip,
                    ));
                    if selected {
                        row = row.push(icara::pill_button(
                            "\u{2715}",
                            Some(Message::DeleteConstraint),
                        ));
                    }
                }
            }
            overlays.push(
                container(row)
                    .padding(iced::Padding {
                        top: (pos.y + offset.y).max(0.0),
                        left: (pos.x + offset.x).max(0.0),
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
        // A step dialog undoes and redoes only its own checkpoints.
        let history = |glyph, label, message, enabled: bool| -> iced::Element<'_, Message> {
            if enabled {
                doc(glyph, label, message).into()
            } else {
                icara::tooltip(
                    icara::labeled_button(glyph, label, false, None),
                    OPEN_STEP_TIP,
                )
            }
        };
        let undo = session.draft.as_ref().is_none_or(|d| !d.history.is_empty());
        let redo = session.draft.as_ref().is_none_or(|d| !d.redo.is_empty());
        let document = icara::captioned_group(
            "Document",
            row![
                doc(
                    "\u{21d7}",
                    "Export",
                    Message::Export(export::ExportMessage::Open(None))
                ),
                history("\u{21b6}", "Undo", Message::Undo, undo),
                history("\u{21b7}", "Redo", Message::Redo, redo),
            ]
            .spacing(3),
        );
        let band: iced::Element<'_, Message> = if session.active_sketch.is_some() {
            self.sketch_toolbar(session.active_tool)
        } else {
            row![document, self.create_toolbar()].spacing(14).into()
        };
        column![
            icara::tab_strip(tabs),
            iced::widget::container(band)
                .width(iced::Length::Fill)
                .padding(8)
                .style(icara::theme::header_band_style),
        ]
        .into()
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
        let has_insert = steps
            .iter()
            .any(|s| matches!(s.operation, ModelingOperation::Insert(_)));
        let no_draft = self.draft().is_none();
        let add = |label, kind, enabled: bool| -> iced::Element<'_, Message> {
            let button = icara::labeled_button(
                step_glyph(kind),
                label,
                false,
                (enabled && no_draft).then_some(Message::AddStep(kind)),
            );
            if no_draft {
                button.into()
            } else {
                icara::tooltip(button, OPEN_STEP_TIP)
            }
        };
        let create = icara::captioned_group(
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
        );
        let assemble = icara::captioned_group(
            "Assemble",
            row![
                add("Insert", StepKind::Insert, self.insert_picker.is_none()),
                add("Joint", StepKind::Joint, has_insert),
            ]
            .spacing(3),
        );
        let inspect = icara::captioned_group(
            "Inspect",
            row![
                icara::labeled_button(
                    "\u{25e9}",
                    "Section",
                    self.section.is_some(),
                    no_draft.then_some(Message::Section(section::SectionMessage::Toggle)),
                ),
                icara::labeled_button(
                    "\u{21a6}",
                    "Measure",
                    self.measure.is_some(),
                    no_draft.then_some(Message::ToggleMeasure),
                ),
            ]
            .spacing(3),
        );
        row![create, assemble, inspect].spacing(14).into()
    }

    /// Left floating panel: the feature tree with its inline controls.
    /// The document's name, shown on its tab and title box.
    fn document_name(&self) -> String {
        self.project_view
            .open_document(self.document_id)
            .map_or_else(|| "Untitled".into(), |d| d.name().into_owned())
    }

    #[expect(clippy::unused_self, reason = "iced subscription takes &self")]
    fn subscription(&self) -> Subscription<Message> {
        let ticks = time::every(time::Duration::from_millis(20)).map(|_| Message::Tick);
        let keys = iced::event::listen_with(|event, status, _window| app_event(&event, status));
        let close = iced::window::close_requests().map(Message::CloseRequested);
        Subscription::batch([
            ticks,
            keys,
            close,
            tabs::subscription(),
            home::subscription(),
            thumbnails::subscription(),
        ])
    }
}

/// Why the toolbar greys out while a step dialog is open.
const OPEN_STEP_TIP: &str = "Finish or cancel the open step first";

/// Top edge of the floating panels below the header.
const PANEL_TOP: f32 = 140.0;

/// The message the app handles for a window event, given whether a widget captured it.
fn app_event(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_)) => {
            Some(if status == iced::event::Status::Ignored {
                Message::Blur
            } else {
                Message::PointerPressed
            })
        }
        _ => shortcut(event, status),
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
    let plain = !primary && !modifiers.alt() && !modifiers.shift();
    match key.as_ref() {
        _ if !uncaptured => None,
        Key::Character("z") if primary && modifiers.shift() => Some(Message::Redo),
        Key::Character("z") if primary => Some(Message::Undo),
        Key::Character("y") if primary => Some(Message::Redo),
        Key::Character("s") if primary => Some(Message::FlushProject),
        Key::Named(Named::Escape) => Some(Message::Escape),
        Key::Named(Named::Enter) => Some(Message::Confirm),
        Key::Named(Named::Tab) if !modifiers.shift() => Some(Message::TabKey),
        Key::Character(c) if modifiers.shift() && !primary && c.eq_ignore_ascii_case("c") => {
            Some(Message::ToggleShowConstraints)
        }
        Key::Named(Named::Delete | Named::Backspace) if plain => Some(Message::DeleteSelection),
        _ if design_panel::tree_key(key, *modifiers).is_some() => {
            design_panel::tree_key(key, *modifiers).map(Message::TreeKey)
        }
        Key::Character("j") if plain => Some(Message::AddStep(StepKind::Joint)),
        Key::Character("i") if plain => Some(Message::AddStep(StepKind::Insert)),
        Key::Character("m") if plain => Some(Message::MoveInsert),
        Key::Character("v") if plain => Some(Message::Section(section::SectionMessage::Toggle)),
        Key::Character("u") if plain => Some(Message::ToggleMeasure),
        Key::Character(c) if plain => {
            let tool = match c.to_ascii_lowercase().as_str() {
                "l" => SketchTool::Line,
                "r" => SketchTool::Rectangle,
                "c" => SketchTool::Circle,
                "a" => SketchTool::Arc,
                "t" => SketchTool::Trim,
                "e" => SketchTool::Extend,
                "p" => SketchTool::Project,
                "x" => return Some(Message::ToggleConstruction),
                "d" => return Some(Message::DimensionKey),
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
        wasm_bindgen_futures::spawn_local(async {
            ui::storage::load().await;
            run_app();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        tracing_subscriber::fmt::init();
        run_app();
    }
}

fn run_app() {
    let app = iced::application(App::new, App::update, App::view);
    #[cfg(target_arch = "wasm32")]
    let app = icara::theme::SERIF_FONTS
        .into_iter()
        .chain(icara::theme::SANS_FONTS)
        .chain([icara::theme::SYMBOL_FONT])
        .fold(app, iced::Application::font);
    let background = std::env::var_os("CADARA_DEBUG_DRIVER").is_some()
        && std::env::var_os("CADARA_BACKGROUND").is_some();
    app.title("CADara")
        .window(iced::window::Settings {
            visible: !background,
            ..iced::window::Settings::default()
        })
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
        ModelingOperation::Insert(_) => StepKind::Insert,
        ModelingOperation::Joint(_) => StepKind::Joint,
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
        StepKind::Insert => "\u{2750}",
        StepKind::Joint => "\u{25ce}",
    }
}

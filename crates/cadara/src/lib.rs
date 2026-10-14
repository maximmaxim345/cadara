#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

use iced::{time, Subscription};
use modeling_module::operation::{
    extrude::ExtrudeMode,
    sketch::{Plane, SketchPlane},
};
use modeling_module::session_data::{Rollback, SketchTool};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::camera::StandardView;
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
mod document;
mod document_page;
mod draft;
mod explorer;
mod export;
mod glyphs;
mod history;
mod home;
mod inserts;
mod joints;
mod keys;
mod measure;
mod numbers;
mod parameters;
mod params;
mod parts_panel;
mod project_io;
mod recent;
mod reference_images;
mod refresh;
mod search;
mod section;
mod selection;
mod sketch;
mod sketch_dialog;
mod sketch_patterns;
mod sketch_plane;
mod step_import;
mod step_kind;
mod tabs;
mod thumbnails;
mod title;
mod toolbar;
pub mod ui;
mod view_controls;

use keys::app_event;
use params::{ExtentKind, PatternKind};
use step_kind::{step_glyph, step_kind, StepKind};

// Dialog and panel flags are independent of each other.
#[allow(clippy::struct_excessive_bools)]
struct App {
    viewport: viewport::Viewport,
    project: project::Project,
    project_view: Arc<project::ProjectView>,
    /// The built parts and assemblies of the project the App fields edit.
    model_cache: Arc<model_cache::ModelCache>,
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
    /// `To face` is chosen for the extrude but no face is picked yet.
    end_face_pending: bool,
    /// Typed distance of the drafted image's calibration, `None` while it is not calibrating.
    calibration: Option<reference_images::CalibrationInput>,
    /// Sketch draft waiting for a plane picked in the view.
    plane_pick: Option<sketch_plane::PlanePick>,
    /// Typed text of the sketch dialog's offset field.
    offset_input: String,
    /// The next drawn shape becomes construction geometry.
    construction_armed: bool,
    last_sizes: draft::LastSizes,
    /// Constraint message the sketch dialog shows for a while.
    sketch_notice: Option<constraint_tool::SketchNotice>,
    /// When the prompt highlight after a rejected pick ends.
    prompt_blink: Option<iced::time::Instant>,
    /// Dimension whose value is being typed.
    dimension_edit: Option<dimension::DimensionEdit>,
    /// The open sketch pattern dialog.
    sketch_pattern: Option<sketch_patterns::PatternEdit>,
    /// Constraint glyph under the cursor.
    hovered_glyph: Option<Uuid>,
    /// Every constraint glyph shows, kept in the library state for all documents.
    show_constraints: bool,
    /// Sketches cut away the model in front of their plane, for this session.
    sketch_slice: bool,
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
    /// Attachments requested from storage that have not arrived yet.
    loading_attachments: std::collections::BTreeSet<project::AttachmentId>,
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
    /// The saved camera and open draft of a newly shown document still wait to be shown.
    restore_pending: bool,
    /// Drafts whose preview crashed the app or still waits for its first drawn build.
    preview_guards: ui::recovery::PreviewGuards,
    /// A reopened sketch waits for its dialog's size to frame the view.
    reframe_pending: bool,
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
    /// Reads the debug driver's command file.
    #[cfg(not(target_arch = "wasm32"))]
    DebugTick,
    /// Time passed or a frame was drawn for work waiting on it.
    Poll,
    /// An event changed the viewport's plugin state.
    ViewportChanged,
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
    SketchSlice(bool),
    /// Shift+C.
    ToggleShowConstraints,
    CommitRuler,
    /// Deletes the sketch selection while sketching.
    DeleteSelection,
    /// A Constrain toolbar button.
    ConstraintButton(modeling_module::session_data::ConstraintKind),
    SelectDimension(Uuid),
    SelectConstraint(Uuid),
    SketchPattern(sketch_patterns::PatternMessage),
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
    /// An entry of a collapsed toolbar group's dropdown was chosen.
    ToolbarPick(Box<Self>),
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
    ReferenceImage(reference_images::ImageMessage),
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
    /// Keeps the repaired picks of the selected step as they resolve now.
    AcceptRepair,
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
    /// Saves the archive of the project at this path, or downloads it in the browser.
    ExportProject(std::path::PathBuf),
    /// Writes the archive of the project at the first path to the second without asking.
    #[cfg(not(target_arch = "wasm32"))]
    ExportProjectTo(std::path::PathBuf, std::path::PathBuf),
    Export(export::ExportMessage),
    /// Opens or closes the Measure panel.
    ToggleMeasure,
    /// Name and bytes of the `.cadara` archive picked in the browser.
    #[cfg(target_arch = "wasm32")]
    ProjectPicked(Option<(String, Vec<u8>)>),
    /// The archive of an export to download under this name, and how many attachments it lacks.
    #[cfg(target_arch = "wasm32")]
    ProjectArchived(String, Result<Vec<u8>, String>, usize),
    /// Name and bytes of the STEP file picked in the browser for a project folder.
    #[cfg(target_arch = "wasm32")]
    StepPicked(
        std::path::PathBuf,
        project::FolderPath,
        Option<(String, Vec<u8>)>,
    ),
    Thumbnails(thumbnails::Event),
    Undo,
    Redo,
    FitView,
    /// Looks straight onto the active sketch's plane.
    LookAt,
    SetView(StandardView),
    ToggleProjection,
    #[cfg(not(target_arch = "wasm32"))]
    DebugWriteShot(iced::window::Screenshot, String),
}

impl App {
    fn new() -> Self {
        let mut reg = project::ModuleRegistry::new();
        reg.register::<ModelingModule>();
        reg.register_references::<assembly_module::AssemblyModule>();
        let (project, project_view, data_uuid, document_id) = Self::blank_project(&reg);

        let mut viewport = viewport::Viewport::new(project_view.clone());
        let model_cache = Arc::new(model_cache::ModelCache::new());
        let workspace = modeling_workspace::ModelingWorkspace {
            data_uuid,
            cache: Arc::clone(&model_cache),
        };
        // TODO: this should dynamically select the first fitting plugin
        let plugin = workspace.viewport_plugins()[0].clone();
        viewport.pipeline.add_dynamic_plugin(plugin).unwrap();
        let library_state = ui::library::load_state(&ui::library::projects_root());
        let mut app = Self {
            viewport,
            project,
            project_view,
            model_cache,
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
            end_face_pending: false,
            calibration: None,
            plane_pick: None,
            offset_input: String::new(),
            construction_armed: false,
            last_sizes: draft::LastSizes::default(),
            sketch_notice: None,
            prompt_blink: None,
            dimension_edit: None,
            sketch_pattern: None,
            hovered_glyph: None,
            show_constraints: library_state.show_constraints,
            sketch_slice: true,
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
            loading_attachments: std::collections::BTreeSet::new(),
            tabs: Vec::new(),
            active_doc: None,
            tab_strip: tabs::TabStrip::default(),
            thumbnails: thumbnails::Thumbnails::default(),
            file_error: None,
            export: None,
            measure: None,
            restore_pending: false,
            preview_guards: ui::recovery::PreviewGuards::default(),
            reframe_pending: false,
            #[cfg(not(target_arch = "wasm32"))]
            debug: debug_driver::DebugDriver::from_env(),
        };
        #[cfg(target_os = "macos")]
        if app.debug.is_some() {
            debug_driver::keep_awake();
        }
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
        let doc =
            project_view.create_document::<ModelingModule>(&mut cb, "/Part 1".try_into().unwrap());
        let (document_id, data_uuid) = (doc.id, doc.primary);
        project.apply_changes(cb, reg).unwrap();
        let project_view = Arc::new(project.create_view(reg).unwrap());
        (project, project_view, data_uuid, document_id)
    }

    fn update(&mut self, message: Message) -> iced::Task<Message> {
        let task = self.handle(message);
        iced::Task::batch([task, self.refresh()])
    }

    #[allow(clippy::too_many_lines)]
    fn handle(&mut self, message: Message) -> iced::Task<Message> {
        if let Some(task) = self.gate(&message) {
            return task;
        }
        match message {
            #[cfg(not(target_arch = "wasm32"))]
            Message::DebugTick => return self.run_debug_commands(),
            Message::Poll | Message::ViewportChanged => {}
            Message::CloseRequested(window) => return self.close_window(window),
            Message::HoverMenu(submenu) => self.menu_submenu = submenu,
            Message::ToolbarPick(message) => {
                self.menu = None;
                return self.handle(*message);
            }
            Message::EnterSketch(_)
            | Message::ToggleConstruction
            | Message::CommitSketchOffset
            | Message::ConvertRuler
            | Message::HoverGlyph(_)
            | Message::ShowConstraints(_)
            | Message::SketchSlice(_)
            | Message::ToggleShowConstraints
            | Message::CommitRuler
            | Message::ChangeSketchPlane
            | Message::SetTool(_)
            | Message::ToolKey(_)
            | Message::DeleteSelection => return self.update_sketch(&message),
            Message::ToggleDesignPanel
            | Message::TogglePartsPanel
            | Message::ToggleParamsPanel
            | Message::TogglePartVisibility(_)
            | Message::SelectPart(_)
            | Message::ToggleStepVisibility(_) => self.update_panels(message),
            Message::Params(message) => return self.update_parameters(message),
            Message::Suggest(..)
            | Message::TabKey
            | Message::SetUnits(_)
            | Message::NumberText(..)
            | Message::NumberFocused(_) => return self.update_numbers(message),
            Message::Confirm => return self.confirm(),
            Message::DimensionKey => return self.dimension_key(),
            Message::Escape => return self.escape_key(),
            Message::Section(message) => self.update_section(message),
            Message::ConstraintButton(_)
            | Message::SelectConstraint(_)
            | Message::DeleteConstraint
            | Message::DeleteDimension => self.update_constraints(&message),
            Message::SelectDimension(id) => return self.edit_dimension(id),
            Message::SketchPattern(message) => self.update_sketch_pattern(message),
            Message::AcceptStep
            | Message::CancelStep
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
            Message::AddStep(StepKind::Image) => return self.pick_reference_image(),
            Message::ReferenceImage(message) => self.update_reference_image(&message),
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
            Message::AcceptRepair => self.accept_repair(),
            Message::StartDocRename
            | Message::DocRenameDraft(_)
            | Message::CommitDocRename
            | Message::TitleResized(_)
            | Message::ShowInProject => return self.update_title(message),
            Message::Home(message) => return self.update_home(message),
            Message::Tab(message) => self.update_tabs(message),
            Message::ImportProject => return self.import_project(),
            Message::ExportProject(path) => return self.export_project(&path),
            #[cfg(target_arch = "wasm32")]
            Message::ProjectArchived(file_name, archived, missing) => {
                if let Some(bytes) = self.finish_export(archived, missing) {
                    ui::download::offer(&file_name, &bytes);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            Message::ExportProjectTo(path, target) => self.export_project_to(&path, &target),
            #[cfg(target_arch = "wasm32")]
            Message::StepPicked(path, folder, Some((name, bytes))) => {
                self.import_step(&path, &folder, std::path::Path::new(&name), bytes);
            }
            #[cfg(target_arch = "wasm32")]
            Message::StepPicked(_, _, None) => {}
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
            Message::Undo | Message::Redo => self.route_undo_redo(matches!(message, Message::Undo)),
            Message::FitView => self.fit_view(),
            Message::LookAt => self.look_at(),
            Message::DialogResized(size) => self.dialog_height = size.height,
            Message::SetView(view) => self.set_view(view),
            Message::ToggleProjection => self.toggle_projection(),
            #[cfg(not(target_arch = "wasm32"))]
            Message::DebugWriteShot(shot, path) => {
                debug_driver::write_raw_screenshot(&shot, &path);
            }
        }
        iced::Task::none()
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

    fn subscription(&self) -> Subscription<Message> {
        let keys = iced::event::listen_with(|event, status, _window| app_event(&event, status));
        let close = iced::window::close_requests().map(Message::CloseRequested);
        let mut subscriptions = vec![
            keys,
            close,
            tabs::subscription(),
            home::subscription(),
            thumbnails::subscription(),
        ];
        if self.waits_on_time() {
            subscriptions.push(time::every(time::Duration::from_millis(20)).map(|_| Message::Poll));
        }
        if self.active_tab == home::ActiveTab::Document && self.animating() {
            subscriptions.push(iced::window::frames().map(|_| Message::Poll));
        }
        // The Projects page labels edit times relative to the clock it reads in `view`.
        if self.active_tab == home::ActiveTab::Projects {
            subscriptions.push(time::every(time::Duration::from_secs(30)).map(|_| Message::Poll));
        }
        if self.thumbnail_outdated() {
            subscriptions.push(time::every(time::Duration::from_secs(1)).map(|_| Message::Poll));
        }
        #[cfg(not(target_arch = "wasm32"))]
        subscriptions.extend(
            self.debug
                .as_ref()
                .map(debug_driver::DebugDriver::subscription),
        );
        Subscription::batch(subscriptions)
    }
}

/// Top edge of the floating panels below the header.
const PANEL_TOP: f32 = 140.0;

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

#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

use iced::{time, Subscription};
use std::sync::Arc;

mod arrivals;
#[cfg(not(target_arch = "wasm32"))]
mod assistants;
mod branch_dialog;
mod branch_switch;
mod browser_storage;
mod build_notice;
mod builds;
mod card_facts;
mod card_reads;
mod clipboard;
mod copy_to_project;
#[cfg(debug_driver)]
mod debug_commands;
#[cfg(debug_driver)]
mod debug_driver;
#[cfg(debug_driver)]
mod debug_materials;
#[cfg(debug_driver)]
mod debug_sessions;
mod document_page;
mod duplicate;
pub mod example;
mod explorer;
mod export_notice;
mod gallery;
mod goals;
#[cfg(debug_driver)]
#[doc(hidden)]
pub mod harness;
mod history_mode;
mod home;
mod in_place;
mod keys;
mod layout;
mod lessons;
mod motion;
#[cfg(target_os = "macos")]
mod native_pinch;
#[cfg(target_os = "macos")]
mod native_quit;
mod offline_copy;
mod others_drafts;
mod page_message;
mod page_undo;
mod place_drop;
mod project_import;
mod project_io;
#[cfg(target_os = "linux")]
mod reader;
mod recent;
mod refresh;
mod reopen;
mod replace_file;
mod search;
mod session_boxes;
mod sessions;
mod settings;
mod share;
mod step_dialog;
mod step_import;
mod sync_status;
mod tabs;
mod thumbnails;
mod title;
pub mod tool_places;
mod tool_search;
mod toolbar;
mod typed_text;
mod undo;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(all(target_arch = "wasm32", feature = "web-harness"))]
#[doc(hidden)]
pub mod web_harness;
#[cfg(target_arch = "wasm32")]
mod worker;
pub mod workspaces;

use keys::app_event;

#[allow(clippy::struct_excessive_bools, reason = "each stands for itself")]
struct App {
    project: project::Project,
    project_view: Arc<project::ProjectView>,
    /// The built parts and assemblies of the project the App fields edit.
    model_cache: Arc<model_cache::ModelCache>,
    /// Makes the model cache of each project opened.
    builds: builds::Builds,
    reg: project::ModuleRegistry,
    /// The user this install writes every project as.
    user: workspace_kit::ui::install_user::CurrentUser,
    /// What the tabs of each kind share, by the kind's module.
    shared: std::collections::HashMap<project::ModuleId, Box<dyn std::any::Any>>,
    /// Drafts whose preview crashed the app or still waits for its first drawn build, shared with the workspaces.
    preview_guards: workspace_kit::ui::recovery::PreviewGuards,
    /// Entry of the open title or toolbar menu whose submenu shows.
    menu_submenu: Option<usize>,
    /// What pixel scrolls come from, for every tab.
    scroll_input: modeling_workspace::viewport::gesture::ScrollInput,
    /// The length unit new documents start in.
    new_document_length: modeling_module::expression::LengthUnit,
    /// A plain pixel scroll moved along both axes in this session, so Automatic reads a touchpad.
    touchpad_seen: bool,
    /// Physical pixels per logical pixel of the window, once known.
    scale_factor: Option<f32>,
    /// How large the interface is drawn, as chosen in the settings.
    interface_size: workspace_kit::ui::library::InterfaceSize,
    /// How many times larger than the system asks for the page is drawn: the size chosen, or the
    /// largest the window has room for (`docs/specs/settings.md` section 5).
    interface_scale: f32,
    /// How long a drag along the timeline of History rests on a point before it builds.
    drag_rest: iced::time::Duration,
    /// How History reads what its timeline shows.
    history_manner: history_mode::Manner,
    /// The shell's own notice at the bottom of the document page, shown on the tab of this data until the time it goes.
    shell_notice: Option<(String, iced::time::Instant, Option<tabs::Shown>)>,
    /// The pointer or the ring is on a notice, which stays as long.
    notice_rested_on: bool,
    motion: motion::Motion,
    /// The last of these notices said why an action did nothing, so the next change ends it.
    shows_refusal: bool,
    /// The export that goes on without its dialog.
    export: export_notice::ExportState,
    /// Measured height of the title box, to open its menu below it.
    title_height: f32,
    /// Measured height of the toolbar header without tabs, on Compact.
    toolbar_height: f32,
    /// What the page shows around the card of a lesson or goal.
    around: lessons::around::Around,
    /// Which top-level tab is showing.
    active_tab: home::ActiveTab,
    /// Page inside the Projects tab.
    home_view: home::HomeView,
    /// History, drafts, menus and selection of the Projects tab.
    home: home::HomeState,
    /// What the page read from the logs of the open projects.
    card_facts: card_facts::CardFacts,
    /// Cached scan of the projects folder.
    home_listing: workspace_kit::ui::library::Listing,
    /// The user whose open branches the listing shows.
    home_listing_user: project::UserId,
    card_reads: card_reads::CardReads,
    /// Writes the project the App fields edit back to its file, `None`
    /// while no document tab shows.
    autosave: Option<storage::files::Autosave>,
    /// Other loaded projects, shown on the Projects tab or by background
    /// tabs.
    open_projects: Vec<project_io::OpenProject>,
    /// Local Undo and Redo of projects this window no longer has open.
    released: std::collections::HashMap<std::path::PathBuf, project_io::Released>,
    /// What others write into the open projects, by project folder.
    arrivals: std::collections::HashMap<std::path::PathBuf, arrivals::Arrivals>,
    sessions: sessions::Sessions,
    others_drafts: others_drafts::OthersDrafts,
    boxes: session_boxes::Boxes,
    typed_texts: typed_text::TypedTexts,
    /// The settings of the app while their box is open.
    settings: Option<settings::SettingsBox>,
    #[cfg(not(target_arch = "wasm32"))]
    assistants: assistants::Assistants,
    /// The menu of the button Share is open.
    share_open: bool,
    /// Attachments requested from storage that have not arrived yet.
    loading_attachments: std::collections::BTreeSet<project::AttachmentId>,
    /// Open document tabs in strip order.
    tabs: Vec<tabs::Tab>,
    /// Tabs a switch closed since their data was missing, by project folder and the branch
    /// they show again on.
    closed_by_switch: std::collections::HashMap<
        (std::path::PathBuf, project::BranchId),
        Vec<(project::DocumentId, project::DataId)>,
    >,
    /// The branch being started, whose project does not leave a deleted open branch before it.
    starting_branch: Option<String>,
    /// Tab on screen, or behind the Projects page.
    active_doc: Option<usize>,
    /// Tab drag and close confirmation.
    tab_strip: tabs::TabStrip,
    /// STEP files being read for their import, oldest first.
    step_reads: Vec<step_import::StepRead>,
    /// `.hinagata` archives being read for their import, oldest first.
    #[cfg(not(target_arch = "wasm32"))]
    archive_reads: Vec<project_import::ArchiveRead>,
    /// Files read for an Assembly that still builds.
    step_placings: Vec<step_import::StepPlacing>,
    /// Files read that wait for the user to say how to import them.
    step_imports: Vec<step_dialog::StepImport>,
    /// The one of `step_imports` its dialog asks about where it is imported.
    step_asked: Option<uuid::Uuid>,
    /// The project and data the workspace on screen asked a file for.
    file_wanted: Option<(std::path::PathBuf, project::DataId)>,
    /// The document a file was imported into, whose view frames the scene once it is built.
    import_fit: Option<project::DataId>,
    /// Document previews for tabs and the Projects tab.
    thumbnails: thumbnails::Thumbnails,
    /// Last failed file operation, whether its banner was dismissed and where it shows.
    file_error: Option<(String, bool, project_io::ErrorOn)>,
    /// The last save failed, also while another error took its banner.
    saving_fails: bool,
    /// A queued write failed after autosave handed it to the store.
    store_write_failed: bool,
    missing_worker: page_message::MissingWorker,
    /// Messages behind the later one in `file_error`, like it. The ones not dismissed show again
    /// as it ends.
    kept_messages: Vec<(String, bool, project_io::ErrorOn)>,
    /// The page `file_error` showed on first, `None` until it did.
    message_page: Option<page_message::MessagePage>,
    /// What closing kept the window open for after a failed save, so closing again closes.
    close_refused: Option<project_io::Unsaved>,
    /// The address asked for the lamp of the example project, which opens once the window has a size.
    #[cfg(target_arch = "wasm32")]
    lamp_wanted: bool,
    /// The window's whole size in pixels of the system, which don't grow with the interface.
    screen: iced::Size,
    /// The edges of `screen` the notch and the home indicator cover.
    screen_edges: iced::Padding,
    /// The window's size inside its safe area in pixels of the page, like every length below,
    /// zero until the window reports it.
    window: iced::Size,
    /// Height in the safe area before the on-screen keyboard covers part of it.
    layout_height: f32,
    /// The edges of the window the notch and the home indicator cover, which the pages keep clear.
    safe_area: iced::Padding,
    /// The side panels show, as the left column or an open drawer.
    panels_shown: bool,
    /// The height of the bottom sheet of the open dialog, kept for a dialog a modal one hides.
    sheet: layout::Sheet,
    /// The sheet of the modal dialog on screen.
    modal_sheet: layout::Sheet,
    /// The dialog on screen is modal.
    modal_shown: bool,
    /// The key of the dialog on screen that isn't modal.
    dialog_shown: Option<u64>,
    /// The key of the dialog a modal dialog hides, which shows again with its sheet as it was.
    dialog_hidden: Option<u64>,
    gallery: Option<layout::Gallery>,
    tool_search: Option<tool_search::ToolSearch>,
    /// What History asks before it starts, renames, switches to or deletes a branch.
    branch_dialog: Option<branch_dialog::BranchDialog>,
    /// The question into which project a document is copied.
    copy_dialog: Option<copy_to_project::CopyDialog>,
    /// The branch row History scrolled into view last.
    shown_row: Option<history_mode::ShownRow>,
    lessons: lessons::Lessons,
    browser_storage: browser_storage::BrowserStorage,
    /// What tells a screen reader the page.
    #[cfg(target_os = "linux")]
    reader: reader::Reader,
    goals: goals::Goals,
    /// File-driven UI automation, `None` outside debug sessions.
    #[cfg(debug_driver)]
    debug: Option<debug_driver::DebugDriver>,
}

impl Default for App {
    fn default() -> Self {
        Self::new(false)
    }
}

#[derive(Debug, Clone)]
enum Message {
    /// The window has this many physical pixels per logical pixel.
    ScaleFactor(f32),
    /// Other keys are held, which only the view on screen hears by itself.
    ModifiersChanged(iced::keyboard::Modifiers),
    /// A touchpad pinch on macOS changed the magnification by this much.
    #[cfg(target_os = "macos")]
    Pinch(f32),
    /// Quit in the app menu, Cmd+Q or the Dock asked the app to quit.
    #[cfg(target_os = "macos")]
    Quit,
    /// Reads the debug driver's command file.
    #[cfg(debug_driver)]
    DebugTick,
    /// Time passed or a frame was drawn for work waiting on it.
    Poll,
    /// A frame was drawn while each reads a project card, as in the browser.
    ReadCard,
    /// An event changed the viewport's plugin state.
    ViewportChanged,
    /// A model built in the background landed, so what stood in for it can go.
    ModelLanded,
    /// Stops the build of the tab on screen.
    StopBuild,
    /// Stops reading a STEP file, which is then not imported.
    StopStepRead(uuid::Uuid),
    BuildAgain,
    /// The pointer or the ring came onto the notices at the bottom, or left them.
    NoticeRestedOn(bool),
    /// Stops the export that runs without its dialog.
    StopExport,
    /// Closes the window though an export runs, or keeps it open.
    AnswerClosing(bool),
    #[cfg(not(target_arch = "wasm32"))]
    CancelArchiveRead(uuid::Uuid),
    StepImport(step_dialog::StepImportMessage),
    /// The header of the document tab on screen got this size.
    HeaderResized(iced::Size),
    /// The left column of the document tab on screen got this size.
    ColumnResized(iced::Size),
    /// A hint that shares the page with the card of a lesson or goal got its size.
    Around(lessons::around::AroundMessage),
    Workspace(workspace_kit::kinds::WorkspaceMessage),
    /// A key press no widget captured.
    Key(iced::keyboard::Key, iced::keyboard::Modifiers),
    OpenMenu(tabs::ShellMenu, iced::Point),
    CloseMenu,
    /// An entry of the title menu or a collapsed toolbar group's dropdown was chosen.
    MenuPick(Box<Self>),
    /// Opens the tool gallery, or closes it.
    Gallery(Option<layout::Gallery>),
    /// A tool of the gallery was chosen.
    GalleryPick(Box<Self>),
    /// A press beside the open gallery, at this window position.
    GalleryPressed(iced::Point),
    ToolSearch(tool_search::ToolSearchMessage),
    /// The pointer entered a row of the open menu.
    HoverMenu(Option<usize>),
    Escape,
    /// Tab no workspace takes: moves the keyboard's ring one stop on.
    StepRing(icara::focus::Direction),
    /// Moves the keyboard's ring to the next part of the page, or back and forth with a dialog.
    JumpRing(icara::focus::Direction),
    Title(title::TitleMessage),
    History(history_mode::HistoryMessage),
    Review(history_mode::ReviewMessage),
    Home(home::HomeMessage),
    Tab(tabs::TabMessage),
    File(project_io::FileMessage),
    CloseRequested(iced::window::Id),
    ImportProject,
    /// Saves the archive of the project at this path, or downloads it in the browser.
    ExportProject(std::path::PathBuf),
    /// Copies this project with its history to a new one beside it and opens that.
    SaveACopy(std::path::PathBuf),
    /// Writes the archive of the project at the first path to the second without asking.
    #[cfg(debug_driver)]
    ExportProjectTo(std::path::PathBuf, std::path::PathBuf),
    #[cfg(debug_driver)]
    ExportAllTo(std::path::PathBuf),
    /// Has the browser storage look as in a browser that did this to it.
    #[cfg(debug_driver)]
    BrowserStorage(browser_storage::Pretend),
    /// The file of every project, what it lacks and how many projects could not be read.
    #[cfg(target_arch = "wasm32")]
    AllArchived(Result<Vec<u8>, String>, browser_storage::Lacks),
    /// Name and bytes of the `.hinagata` archive picked in the browser.
    #[cfg(target_arch = "wasm32")]
    ProjectPicked(Option<(String, Vec<u8>)>),
    /// The archive of an export to download under this name, and the attachments it lacks.
    #[cfg(target_arch = "wasm32")]
    ProjectArchived(String, Result<Vec<u8>, String>, project_io::LeftOut),
    /// Name and bytes of the STEP file picked in the browser for a place in a project.
    #[cfg(target_arch = "wasm32")]
    StepPicked(
        std::path::PathBuf,
        step_import::Place,
        Option<(String, Vec<u8>)>,
    ),
    Thumbnails(thumbnails::Event),
    /// The first finger of the session lifted from the window.
    Touched,
    /// Shows or hides the side panels.
    TogglePanels,
    /// Ends editing a part in place, back to its Assembly.
    BackToHost,
    /// A press on the dimmed view closed the drawer.
    CloseDrawer,
    /// A dialog came on screen.
    DialogShown {
        key: u64,
        modal: bool,
        /// It shows as a bottom sheet.
        sheet: bool,
    },
    /// Two fingers tapped the page behind a modal dialog.
    TapUndo,
    /// The document page shows no dialog.
    NoDialog,
    /// A message of the sheet of the modal dialog.
    ModalSheet(layout::SheetMessage),
    Sheet(layout::SheetMessage),
    Lesson(lessons::LessonMessage),
    Goal(goals::GoalMessage),
    WindowResized(iced::Size),
    /// The window's size in pixels of the system, where the shell knew another.
    WindowMeasured(iced::Size),
    /// Keeps the pages clear of these edges as if a notch covered them, from the debug driver.
    #[cfg(debug_driver)]
    SafeArea(iced::Padding),
    /// The system keyboard edited a text field.
    #[cfg(target_arch = "wasm32")]
    KeyboardEdited,
    /// The browser hid the page or is about to end it.
    #[cfg(any(target_arch = "wasm32", debug_driver))]
    PageHidden,
    /// The page asks whether the app still runs.
    #[cfg(target_arch = "wasm32")]
    PageAsked,
    /// The link to the lamp, which the address holds on the web.
    #[cfg(debug_driver)]
    OpenLamp,
    /// The app drew a frame, sent until the page knows of one.
    #[cfg(target_arch = "wasm32")]
    FrameDrawn,
    /// Of a screen reader.
    #[cfg(target_os = "linux")]
    Reader(reader::ReaderMessage),
    Undo,
    Redo,
    #[cfg_attr(not(debug_driver), allow(dead_code))]
    Branch(branch_switch::BranchMessage),
    BranchDialog(branch_dialog::DialogMessage),
    CopyDocument(copy_to_project::CopyMessage),
    Session(sessions::SessionMessage),
    /// Hides the draft of somebody else in the tab on screen, or shows it again.
    ToggleOthersDraft(uuid::Uuid),
    SessionBox(session_boxes::BoxMessage),
    TypedText(typed_text::TypedMessage),
    Settings(settings::SettingsMessage),
    /// Opens the menu of the button Share, or closes it.
    ToggleShare,
    #[cfg(not(target_arch = "wasm32"))]
    Assistant(assistants::Action),
    /// The window a shot is taken of at its next frame.
    #[cfg(debug_driver)]
    DebugAimShot(iced::window::Id),
    /// The window draws the frame a shot is taken of.
    #[cfg(debug_driver)]
    DebugCapture(iced::window::Id),
    #[cfg(debug_driver)]
    DebugWriteShot(iced::window::Screenshot, shots::Info),
}

impl Message {
    /// Whether this comes between a press and its release without being what the press does.
    const fn comes_during_a_press(&self) -> bool {
        use home::HomeMessage as H;
        #[cfg(not(target_arch = "wasm32"))]
        if matches!(self, Self::Assistant(assistants::Action::Tick)) {
            return true;
        }
        #[cfg(debug_driver)]
        if matches!(self, Self::DebugTick) {
            return true;
        }
        matches!(
            self,
            Self::Poll
                | Self::ReadCard
                | Self::ModifiersChanged(_)
                | Self::WindowResized(_)
                | Self::WindowMeasured(_)
                | Self::HeaderResized(_)
                | Self::ColumnResized(_)
                | Self::ViewportChanged
                | Self::ModelLanded
                | Self::NoticeRestedOn(_)
                | Self::Touched
                | Self::Thumbnails(_)
                | Self::Home(
                    H::Press
                        | H::CursorMoved(_)
                        | H::HoverProject(..)
                        | H::HoverMenu(_)
                        | H::Resized(_)
                        | H::LeaveDraft
                        // A press on the empty space of a project page.
                        | H::Explorer(explorer::ExplorerMessage::ClearSelection)
                )
        )
    }
}

/// The modules of the app. In debug builds `CADARA_DEBUG_NEWER_VERSIONS` raises the version of
/// the Part and Assembly modules by one, so projects saved before load as upgraded.
fn registry() -> project::ModuleRegistry {
    #[allow(unused_mut)]
    let mut reg = modules::registry();
    #[cfg(debug_assertions)]
    if std::env::var_os("CADARA_DEBUG_NEWER_VERSIONS").is_some() {
        reg.pretend_newer_version(project::ModuleId::from_module::<
            modeling_module::ModelingModule,
        >());
        reg.pretend_newer_version(project::ModuleId::from_module::<
            assembly_module::AssemblyModule,
        >());
    }
    reg
}

impl App {
    /// The app on the projects folder, which offers a lesson on a first launch with `offer`.
    #[allow(clippy::too_many_lines)]
    fn new(offer: bool) -> Self {
        #[cfg(target_os = "macos")]
        native_pinch::install();
        #[cfg(target_os = "macos")]
        native_quit::install();
        texts::ask_for_finger(icara::pointer::words_for_finger);
        let reg = registry();
        let (project, project_view) = Self::blank_project(&reg);
        let root = storage::layout::projects_root();
        let builds = builds::Builds::new(&root);
        let model_cache = builds.model_cache();
        let example = crate::example::add_to_fresh(&root, &reg).unwrap_or_else(|e| {
            log::error!("adding the example project failed: {e}");
            None
        });
        let (library_state, state_reset) = workspace_kit::ui::library::open_state(&root);
        let preview_guards = workspace_kit::ui::recovery::PreviewGuards::default();
        icara::density::start(library_state.touch_density);
        icara::pointer::start();
        let mut app = Self {
            project,
            project_view,
            model_cache,
            builds,
            reg,
            user: workspace_kit::ui::install_user::CurrentUser::default(),
            shared: workspaces::kinds().shared(&library_state, &preview_guards),
            preview_guards,
            menu_submenu: None,
            scroll_input: library_state.scroll_input,
            new_document_length: library_state.new_document_length,
            touchpad_seen: false,
            scale_factor: None,
            interface_size: library_state.interface_size,
            interface_scale: 1.0,
            drag_rest: history_mode::REST,
            history_manner: history_mode::Manner::default(),
            shell_notice: None,
            notice_rested_on: false,
            motion: motion::Motion::default(),
            shows_refusal: false,
            export: export_notice::ExportState::default(),
            title_height: 40.0,
            toolbar_height: 0.0,
            around: lessons::around::Around::default(),
            active_tab: home::ActiveTab::Projects,
            home_view: home::HomeView::default(),
            home: home::HomeState::default(),
            card_facts: card_facts::CardFacts::default(),
            home_listing: workspace_kit::ui::library::Listing::default(),
            home_listing_user: project::UserId::local(),
            card_reads: card_reads::CardReads::default(),
            autosave: None,
            open_projects: Vec::new(),
            released: std::collections::HashMap::new(),
            arrivals: std::collections::HashMap::new(),
            sessions: sessions::Sessions::default(),
            others_drafts: others_drafts::OthersDrafts::default(),
            boxes: session_boxes::Boxes::default(),
            typed_texts: typed_text::TypedTexts::default(),
            settings: None,
            #[cfg(not(target_arch = "wasm32"))]
            assistants: assistants::Assistants::default(),
            share_open: false,
            loading_attachments: std::collections::BTreeSet::new(),
            tabs: Vec::new(),
            closed_by_switch: std::collections::HashMap::new(),
            starting_branch: None,
            active_doc: None,
            tab_strip: tabs::TabStrip::default(),
            step_reads: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            archive_reads: Vec::new(),
            step_placings: Vec::new(),
            step_imports: Vec::new(),
            step_asked: None,
            file_wanted: None,
            import_fit: None,
            thumbnails: thumbnails::Thumbnails::default(),
            file_error: None,
            saving_fails: false,
            store_write_failed: false,
            missing_worker: page_message::MissingWorker::default(),
            kept_messages: Vec::new(),
            message_page: None,
            close_refused: None,
            #[cfg(target_arch = "wasm32")]
            lamp_wanted: web::asks_for_lamp(),
            screen: iced::Size::ZERO,
            screen_edges: iced::Padding::ZERO,
            window: iced::Size::ZERO,
            layout_height: 0.0,
            safe_area: iced::Padding::ZERO,
            panels_shown: true,
            sheet: layout::Sheet::default(),
            modal_sheet: layout::Sheet::default(),
            modal_shown: false,
            dialog_shown: None,
            dialog_hidden: None,
            gallery: None,
            tool_search: None,
            branch_dialog: None,
            copy_dialog: None,
            shown_row: None,
            lessons: lessons::Lessons::new(library_state.lessons),
            browser_storage: browser_storage::BrowserStorage::new(library_state.backup_answered),
            #[cfg(target_os = "linux")]
            reader: reader::Reader::default(),
            goals: goals::Goals::default(),
            #[cfg(debug_driver)]
            debug: debug_driver::DebugDriver::from_env(),
        };
        if let Some(reset) = state_reset {
            app.report_error_on(reset.to_string(), project_io::ErrorOn::Reset);
        }
        app.poll_user();
        app.list_projects(workspace_kit::ui::library::Reads::Later);
        if let Some(path) = example {
            if offer {
                app.offer_lessons();
            }
            if app.ensure_open(&path) {
                app.refresh_missing_thumbnails_in(&path);
            }
        }
        app.resume_hosting();
        app
    }

    fn boot() -> (Self, iced::Task<Message>) {
        let scale_factor = iced::window::oldest()
            .and_then(iced::window::scale_factor)
            .map(Message::ScaleFactor);
        // A driven session gets the offer from `msg lesson:offer` alone.
        #[cfg(debug_driver)]
        let offer = std::env::var_os("CADARA_DEBUG_DRIVER").is_none();
        #[cfg(not(debug_driver))]
        let offer = true;
        (Self::new(offer), scale_factor)
    }

    /// An empty project for the App fields while no tab shows one.
    fn blank_project(
        reg: &project::ModuleRegistry,
    ) -> (project::Project, Arc<project::ProjectView>) {
        let project = project::Project::new();
        let project_view = Arc::new(
            project
                .create_view(reg)
                .expect("an empty project uses no modules"),
        );
        (project, project_view)
    }

    fn update(&mut self, message: Message) -> iced::Task<Message> {
        #[cfg(target_arch = "wasm32")]
        let _builds = model_cache::NoBuildsHere::enter();
        let (panels_shown, on_screen) = (self.panels_shown(), self.on_screen());
        self.end_message_of_left_page();
        if !message.comes_during_a_press() {
            self.settle_draft();
        }
        let task = self.handle(message);
        #[cfg(not(target_arch = "wasm32"))]
        self.prune_connections();
        self.end_message_of_left_page();
        if self.on_screen() != on_screen {
            self.close_drawer_over_another();
            self.share_open = false;
        }
        if panels_shown && !self.panels_shown() {
            if let Some(tab) = self.tab_mut() {
                tab.workspace.side_panels_hidden();
            }
        }
        // The frames drawn after this update show what it left on screen.
        #[cfg(debug_driver)]
        viewport::frame_timing::note_view(|| self.debug_timed_document());
        self.drop_stale_tool_search();
        self.drop_stale_branch_dialog();
        self.drop_stale_copy_dialog();
        #[cfg(target_arch = "wasm32")]
        web::forward_arrows(self.tool_search.is_some());
        let on_screen = self.on_screen();
        let refresh = self.refresh();
        // The part edited in place may have gone.
        if self.on_screen() != on_screen {
            self.close_drawer_over_another();
        }
        #[cfg(target_arch = "wasm32")]
        web::ask_before_leaving(workspace_kit::export::running());
        iced::Task::batch([task, refresh])
    }

    #[allow(clippy::too_many_lines)]
    fn handle(&mut self, message: Message) -> iced::Task<Message> {
        if self.asks_closing() && matches!(message, Message::Home(home::HomeMessage::Escape)) {
            return self.answer_closing(false);
        }
        if let Some(task) = self.session_box_takes(&message) {
            return task;
        }
        match message {
            #[cfg(debug_driver)]
            Message::DebugTick => return self.run_debug_commands(),
            Message::ReadCard => self.read_card_of_frame(),
            // The answer of an assistant's call wakes the app like a model does.
            #[cfg(not(target_arch = "wasm32"))]
            Message::ModelLanded if self.assistants.polling().is_some() => {
                return self.update_assistants(assistants::Action::Tick);
            }
            Message::Poll | Message::ViewportChanged | Message::ModelLanded => {}
            Message::StopBuild => self.stop_build(),
            Message::StopStepRead(id) => self.stop_step_read(id),
            Message::BuildAgain => self.build_again(),
            Message::NoticeRestedOn(rested_on) => self.rest_on_notice(rested_on),
            Message::StopExport => self.stop_export(),
            Message::AnswerClosing(close) => return self.answer_closing(close),
            #[cfg(not(target_arch = "wasm32"))]
            Message::CancelArchiveRead(id) => self.cancel_archive_read(id),
            Message::StepImport(message) => self.update_step_import(message),
            Message::Touched => icara::density::set_touched(true),
            Message::TogglePanels => self.show_panels(!self.panels_shown()),
            Message::BackToHost => self.back_to_host(),
            Message::CloseDrawer => self.show_panels(false),
            Message::Gallery(gallery) => {
                self.gallery = gallery;
                self.tool_search = self.gallery_tool_search();
            }
            Message::GalleryPressed(at) => return Self::gallery_pressed(at),
            Message::GalleryPick(message) => {
                self.gallery = None;
                return self.handle(*message);
            }
            Message::ToolSearch(message) => return self.update_tool_search(message),
            Message::DialogShown { key, modal, sheet } => {
                self.dialog_shown(key, modal);
                if sheet && !modal {
                    self.fold_lesson();
                    self.fold_goal();
                }
            }
            Message::NoDialog => {
                self.modal_shown = false;
                self.dialog_shown = None;
                self.dialog_hidden = None;
            }
            Message::Sheet(message) => self.sheet.update(self.page(), message),
            Message::Lesson(message) => self.update_lesson(&message),
            Message::Goal(message) => return self.update_goal(&message),
            Message::Around(message) => self.around.update(message),
            Message::ModalSheet(message) => self.modal_sheet.update(self.modal_page(), message),
            Message::WindowResized(size) => {
                self.resize_window(size);
                // Opened before, the lamp would be framed for a window of no size.
                #[cfg(target_arch = "wasm32")]
                if std::mem::take(&mut self.lamp_wanted) {
                    self.open_lamp();
                }
            }
            Message::WindowMeasured(screen) => self.fit_window(screen),
            #[cfg(debug_driver)]
            Message::SafeArea(safe_area) => self.set_safe_area(safe_area),
            #[cfg(target_arch = "wasm32")]
            Message::KeyboardEdited => {}
            #[cfg(any(target_arch = "wasm32", debug_driver))]
            Message::PageHidden => self.save_now(),
            #[cfg(target_arch = "wasm32")]
            Message::PageAsked => web::answer(),
            #[cfg(target_arch = "wasm32")]
            Message::FrameDrawn => return web::ready(),
            Message::HeaderResized(size) | Message::ColumnResized(size) => {
                use modeling_workspace::viewport::state::ModelingViewportState;
                let header = matches!(message, Message::HeaderResized(_));
                if header && !self.page().tabs() {
                    self.toolbar_height = size.height;
                }
                if let Some(tab) = self.tab() {
                    tab.viewport
                        .state
                        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                            if header {
                                s.inbox.header_height = size.height;
                            } else {
                                s.inbox.column_height = size.height;
                            }
                        });
                }
            }
            #[cfg(target_os = "macos")]
            Message::Pinch(magnification) => self.pinch(magnification),
            #[cfg(target_os = "macos")]
            Message::Quit => {
                return iced::window::latest()
                    .and_then(|id| iced::Task::done(Message::CloseRequested(id)));
            }
            #[cfg(debug_driver)]
            Message::OpenLamp => self.open_lamp(),
            Message::ModifiersChanged(held) => self.hold_modifiers(held),
            Message::ScaleFactor(scale_factor) => {
                self.scale_factor = Some(scale_factor);
                #[cfg(target_os = "linux")]
                self.reader.tell(self.page_scale());
            }
            #[cfg(target_os = "linux")]
            Message::Reader(message) => {
                let scale = self.page_scale();
                return self.reader.update(message, scale);
            }
            Message::CloseRequested(window) => return self.close_window(window),
            Message::HoverMenu(submenu) => self.menu_submenu = submenu,
            Message::MenuPick(message) => {
                if let Some(tab) = self.tab_mut() {
                    tab.menu = None;
                }
                return self.handle(*message);
            }
            Message::Workspace(message) => return self.update_workspace(message),
            Message::Key(key, modifiers) => return self.key(&key, modifiers),
            Message::Escape => return self.escape_key(),
            Message::StepRing(direction) => {
                self.leave_search();
                // The fields of the Projects page are stops themselves, except a name being typed.
                let leave =
                    self.active_tab == home::ActiveTab::Projects && self.home.draft.is_none();
                return icara::focus::step(direction, None, leave).discard();
            }
            Message::JumpRing(direction) => {
                self.leave_search();
                return icara::focus::jump(direction).discard();
            }
            Message::OpenMenu(target, position) => {
                if let Some(tab) = self.tab_mut() {
                    tab.menu = Some((target, position));
                }
                self.menu_submenu = None;
            }
            Message::CloseMenu => {
                if let Some(tab) = self.tab_mut() {
                    tab.menu = None;
                }
            }
            Message::Title(message) => return self.update_title(message),
            Message::History(message) => self.update_history(message),
            Message::Review(message) => self.update_review(message),
            Message::Home(message) if self.asks_closing() && message.is_input() => {}
            Message::Home(message) => return self.update_home(message),
            Message::Tab(
                tabs::TabMessage::CloseActive
                | tabs::TabMessage::Reopen
                | tabs::TabMessage::Cycle(_)
                | tabs::TabMessage::Jump(_),
            ) if self.tool_search.is_some() || self.asks_closing() => {}
            Message::Tab(message) => self.update_tabs(message),
            Message::ImportProject => return self.import_project(),
            Message::ExportProject(path) => return self.export_project(&path),
            Message::SaveACopy(path) => self.save_a_copy(&path),
            #[cfg(target_arch = "wasm32")]
            Message::ProjectArchived(file_name, archived, left_out) => {
                if let Some(bytes) = self.finish_export(archived, left_out) {
                    if let Err(e) = workspace_kit::ui::download::offer(&file_name, &bytes) {
                        self.report_file_error(format!("Export failed. {e}"));
                    }
                }
            }
            #[cfg(debug_driver)]
            Message::ExportProjectTo(path, target) => {
                let folder = self.project_folder(&path);
                self.export_project_to(&path, folder, &target);
            }
            #[cfg(debug_driver)]
            Message::ExportAllTo(target) => self.export_all_to(&target),
            #[cfg(debug_driver)]
            Message::BrowserStorage(pretend) => self.pretend_storage(pretend),
            #[cfg(target_arch = "wasm32")]
            Message::AllArchived(archived, lacks) => {
                let offer = |bytes: &[u8]| {
                    workspace_kit::ui::download::offer(&browser_storage::file_name(), bytes)
                };
                self.finish_export_all(archived, lacks, |bytes| {
                    offer(bytes).map(|()| true).map_err(|e| e.to_string())
                });
            }
            #[cfg(target_arch = "wasm32")]
            Message::StepPicked(path, place, Some((name, bytes))) => {
                self.read_step(&path, place, std::path::Path::new(&name), bytes);
            }
            #[cfg(target_arch = "wasm32")]
            Message::StepPicked(_, _, None) => {}
            #[cfg(target_arch = "wasm32")]
            Message::ProjectPicked(picked) => {
                if let Some((name, bytes)) = picked {
                    self.import_project_bytes(std::path::Path::new(&name), &bytes);
                }
            }
            Message::File(message) => self.update_files(&message),
            Message::Branch(message) => self.update_branches(&message),
            Message::BranchDialog(message) => return self.update_branch_dialog(message),
            Message::CopyDocument(message) => return self.update_copy_dialog(message),
            Message::Session(message) => return self.update_sessions(message),
            Message::ToggleOthersDraft(id) => self.toggle_others_draft(id),
            Message::SessionBox(message) => return self.update_session_boxes(message),
            Message::TypedText(message) => return self.update_typed_text(message),
            Message::Settings(message) => self.update_settings(message),
            Message::ToggleShare => self.toggle_share(),
            #[cfg(not(target_arch = "wasm32"))]
            Message::Assistant(action) => return self.update_assistants(action),
            Message::Thumbnails(event) => self.update_thumbnails(event),
            Message::Undo | Message::Redo => {
                self.route_undo_redo(matches!(message, Message::Undo));
            }
            Message::TapUndo => self.tap_undo(),
            #[cfg(debug_driver)]
            Message::DebugAimShot(window) => {
                if let Some(debug) = &self.debug {
                    *debug.ui.capture.lock().unwrap() = Some((window, iced::time::Instant::now()));
                }
            }
            #[cfg(debug_driver)]
            Message::DebugCapture(window) => {
                let info = self.debug_shot_info();
                return iced::window::screenshot(window)
                    .map(move |shot| Message::DebugWriteShot(shot, info.clone()));
            }
            #[cfg(debug_driver)]
            Message::DebugWriteShot(shot, info) => {
                if let Some(path) = self.debug.as_mut().and_then(|debug| debug.shot.take()) {
                    debug_driver::write_screenshot(&shot, &path, info);
                }
            }
        }
        iced::Task::none()
    }

    fn view(&self) -> iced::Element<'_, Message> {
        let _builds = model_cache::NoBuildsHere::enter();
        let page = match self.active_tab {
            home::ActiveTab::Projects => self.home_page(),
            home::ActiveTab::Document => self.with_ring(self.document_page()),
        };
        let page = icara::touch_hover(self.with_session_boxes(page));
        // The page keeps its place in the tree, so the question never resets it.
        let page = iced::widget::stack![icara::covered(
            page,
            self.asks_closing().then_some(Message::AnswerClosing(true))
        )]
        .push(self.closing_question());
        let page = icara::focus::root(page);
        #[cfg(target_os = "linux")]
        let page = page.on_seen_maybe(self.reader.on_seen());
        let page = icara::interface_size(page, self.interface_scale);
        let content =
            if self.interface_size == workspace_kit::ui::library::InterfaceSize::default() {
                page
            } else {
                page.on_window(self.screen, Message::WindowMeasured)
            }
            .into();
        #[cfg(debug_driver)]
        if let Some(debug) = &self.debug {
            return debug_driver::inject(
                content,
                debug.ui.clone(),
                Message::DebugCapture,
                &[
                    app_event,
                    home::event_message,
                    tabs::event_message,
                    workspaces::event,
                ],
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
        #[cfg(target_arch = "wasm32")]
        subscriptions.extend([web::keyboard_edits(), web::hides(), web::questions()]);
        // Before the window reports its size the pages have no layout worth showing.
        #[cfg(target_arch = "wasm32")]
        if self.window != iced::Size::ZERO {
            subscriptions.push(web::first_frame());
        }
        subscriptions.push(builds::subscription());
        subscriptions.extend(self.session_ticks());
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(period) = self.assistants.polling() {
            subscriptions
                .push(time::every(period).map(|_| Message::Assistant(assistants::Action::Tick)));
        }
        subscriptions
            .push(modeling_workspace::viewport::appearance::frames().map(|()| Message::Poll));
        if self.reads_cards_by_frame() {
            subscriptions.push(iced::window::frames().map(|_| Message::ReadCard));
        }
        let every = if self.waits_on_time() {
            Some(time::Duration::from_millis(20))
        } else {
            self.notice_poll()
        };
        if let Some(every) = every {
            subscriptions.push(time::every(every).map(|_| Message::Poll));
        } else if !self.model_cache.idle()
            || workspace_kit::picked_file::working()
            || self.tab().is_some_and(|tab| tab.viewport.state.pending())
            || workspace_kit::export::running()
        {
            // Counts the seconds of the build notice and of an export, and the percent of a read.
            subscriptions
                .push(time::every(time::Duration::from_millis(250)).map(|_| Message::Poll));
        }
        if let Some((workspace, show)) = self.shown_workspace() {
            subscriptions.push(workspace.subscription(show).map(Message::Workspace));
        }
        // The Projects page labels edit times relative to the clock it reads in `view`.
        if self.active_tab == home::ActiveTab::Projects {
            subscriptions.push(time::every(time::Duration::from_secs(30)).map(|_| Message::Poll));
        }
        if self.hides_scene() {
            subscriptions.push(time::every(time::Duration::from_secs(10)).map(|_| Message::Poll));
        }
        if self.thumbnail_outdated() {
            subscriptions.push(time::every(time::Duration::from_secs(1)).map(|_| Message::Poll));
        }
        #[cfg(target_os = "linux")]
        subscriptions.push(reader::subscription().map(Message::Reader));
        #[cfg(target_os = "macos")]
        subscriptions.push(native_pinch::subscription().map(Message::Pinch));
        #[cfg(target_os = "macos")]
        subscriptions.push(native_quit::subscription().map(|()| Message::Quit));
        #[cfg(debug_driver)]
        subscriptions.extend(
            self.debug
                .as_ref()
                .map(debug_driver::DebugDriver::subscription),
        );
        Subscription::batch(subscriptions)
    }
}

/// The crate version with the commit it was built from and that commit's date, when known.
const BUILD_ID: &str = env!("CADARA_BUILD_ID");

/// The line on the Projects page for the build id `build`, which begins with its version.
///
/// `main` carries a version like `0.0.0-dev`, only the Release workflow builds with one of its own.
#[must_use]
pub fn build_caption(build: &str) -> String {
    let (version, commit) = build.split_once(' ').unwrap_or((build, ""));
    if version.contains('-') {
        home::words::projects_development_build(commit)
            .trim_end()
            .to_owned()
    } else {
        format!("Hinagata {build}")
    }
}

/// Width of the left column: the title box and the panels under it.
const SIDE_PANEL_WIDTH: f32 = 300.0;
/// Width of the floating dialogs beside the left column.
const DIALOG_WIDTH: f32 = 360.0;
/// Left edge of the dialogs, right of the left column.
const DIALOG_LEFT: f32 = workspace_kit::view_frame::COLUMN_MARGIN + SIDE_PANEL_WIDTH + 12.0;

/// Initializes and runs `CADara`.
///
/// Sets up logging and runs the application. This function must only be called once.
///
/// # Panics
///
/// Panics when there is no display, and on the web if `iced::application::run` fails. Any other
/// native failure ends the process with exit code 1.
#[cfg_attr(
    all(target_arch = "wasm32", not(feature = "web-harness")),
    wasm_bindgen::prelude::wasm_bindgen(start)
)]
pub fn run_cadara() {
    #[cfg(target_arch = "wasm32")]
    {
        console_log::init().expect("Initialize logger");
        std::panic::set_hook(Box::new(console_error_panic_hook::hook));
        wasm_libc::init();
        // A worker runs this program without a window, only to build or to compare parts.
        if web_sys::window().is_none() {
            return;
        }
        web::install();
        worker::take_jobs();
        wasm_bindgen_futures::spawn_local(async {
            let store = storage::fs::platform();
            store.load().await;
            install_store(store);
            wasm_bindgen_futures::spawn_local(sweep_unused());
            run_app();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        init_log();
        install_store(storage::fs::platform());
        std::thread::spawn(sweep_unused);
        run_app();
        workspace_kit::background::exit();
    }
}

/// Logs what `RUST_LOG` asks for, and without it everything from info on.
///
/// Of `iced_winit` only warnings then, since it logs every pixel of the window's icon, 262,000 lines a start.
#[cfg(not(target_arch = "wasm32"))]
fn init_log() {
    use tracing_subscriber::filter::{LevelFilter, Targets};
    use tracing_subscriber::prelude::*;

    if std::env::var_os("RUST_LOG").is_some() {
        tracing_subscriber::fmt::init();
        return;
    }
    let levels = Targets::new()
        .with_default(LevelFilter::INFO)
        .with_target("iced_winit", LevelFilter::WARN);
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer())
        .with(levels)
        .init();
}

/// Makes `store` the one the projects root is read from and written to.
fn install_store(store: Box<dyn storage::fs::Store>) {
    if storage::fs::install(store).is_err() {
        log::error!("a store was in use before the app started, keeping it");
    }
}

/// Removes imported files no project names any more, once per start.
#[cfg(not(target_arch = "wasm32"))]
fn sweep_unused() {
    let root = storage::layout::projects_root();
    let now = storage::layout::now_secs();
    log_sweep(storage::unused::sweep(storage::fs::store(), &root, now));
    // The first project that asks what the others name then waits for less.
    if let Err(e) = storage::named::look_through(storage::fs::store(), &root) {
        log::warn!("{e}");
    }
}

/// Removes imported files no project names any more, once per start.
#[cfg(target_arch = "wasm32")]
async fn sweep_unused() {
    let root = storage::layout::projects_root();
    let now = storage::layout::now_secs();
    log_sweep(storage::fs::sweep_unused(&root, now).await);
}

fn log_sweep(swept: Result<storage::unused::Swept, storage::unused::SweepError>) {
    match swept {
        Ok(swept) if swept == storage::unused::Swept::default() => {}
        Ok(swept) => log::info!("swept unused imported files: {swept:?}"),
        Err(e) => log::warn!("{e}"),
    }
}

/// The id of the app on every system, the one its packages carry too.
#[cfg(any(target_os = "linux", windows))]
const APP_ID: &str = "app.hinagata.Hinagata";

/// Groups the windows on the taskbar under the Start menu entry with the same id.
#[cfg(windows)]
fn identify() {
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    let id: Vec<u16> = APP_ID.encode_utf16().chain([0]).collect();
    // SAFETY: id ends with a zero and lives through the call, which copies it.
    let result = unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) };
    if result < 0 {
        log::warn!("Windows did not take the app id: {result:#x}");
    }
}

/// The icon of the window on X11 and Windows. Wayland and macOS take it from the package.
#[cfg(any(target_os = "linux", windows))]
fn window_icon() -> Option<iced::window::Icon> {
    const ICON: &[u8] = include_bytes!("../../../packaging/icon/hinagata-256.png");
    let icon = image::load_from_memory_with_format(ICON, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = icon.dimensions();
    iced::window::icon::from_rgba(icon.into_raw(), width, height).ok()
}

fn run_app() {
    icara::fonts::load();
    #[cfg(windows)]
    identify();
    let app = iced::application(App::boot, App::update, App::view).default_font(icara::fonts::SANS);
    let background = cfg!(debug_driver)
        && std::env::var_os("CADARA_DEBUG_DRIVER").is_some()
        && std::env::var_os("CADARA_BACKGROUND").is_some();
    #[cfg(target_os = "linux")]
    workspace_kit::background::fail_without_display();
    let ended = app
        .title("Hinagata")
        .window(iced::window::Settings {
            visible: !background,
            #[cfg(any(target_os = "linux", windows))]
            icon: window_icon(),
            #[cfg(target_os = "linux")]
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: APP_ID.to_owned(),
                ..Default::default()
            },
            ..iced::window::Settings::default()
        })
        .theme(|_app: &App| icara::theme())
        .scale_factor(|app: &App| app.interface_scale)
        .subscription(App::subscription)
        .exit_on_close_request(false)
        .run();
    // A panic would also end the process through the C `exit`, which destroys the kernel's statics while builds still run in it.
    #[cfg(not(target_arch = "wasm32"))]
    if let Err(error) = &ended {
        log::error!("the window can't go on: {error}");
        workspace_kit::background::fail();
    }
    ended.unwrap();
}

//! A workspace without a window, for the tests in `crates/cadara/tests/`.
//!
//! [`WorkspaceHarness`] holds what the shell lends the workspace of a tab and runs
//! it through the shell's own dispatch: the debug driver's `msg` names and
//! `dump` lines, and pointer events through the view like `click sketch X Y`,
//! each at the time of a clock the caller steps. Only the view reads that
//! clock: the shell's own timers, like the box hold overlay and notices, read
//! real time. Its `ui_*` lines lay the workspace's layers and dialog out
//! headless and replay presses and keys into them like the window, and
//! [`ShellHarness`] holds the shell itself for its own state like touch
//! density.

mod drawn;

pub use crate::assistants::inspection;
use crate::layout::{Page, SizeClass};
pub use drawn::Drawn;
use modeling_module::expression::LengthUnit;
use modeling_module::operation::sketch::Point2D;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::camera::Camera;
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{DataId, DocumentId, ModuleId, ModuleRegistry, Project, ProjectView};
use std::any::Any;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use workspace_kit::kinds::{Kind, Lend, Show, WorkspaceMessage, WorkspaceState};
use workspace_kit::ui::install_user::CurrentUser;

/// The window the harness lays the document page out in until a test resizes it.
const WINDOW: iced::Size = iced::Size::new(1280.0, 800.0);

/// The size the open dialog measures, as a floating dialog of a few rows.
const DIALOG: iced::Size = iced::Size::new(crate::DIALOG_WIDTH, 300.0);

/// The size the closed chip of a dialog on a phone measures.
const CHIP: iced::Size = iced::Size::new(120.0, icara::floating::FLOATING_HEIGHT);

/// How the document page lays out in a window of `window`, its side panels in the left column
/// where the size has one.
fn page_in(window: iced::Size) -> Page {
    let page = Page {
        class: SizeClass::of(window),
        landscape: window.width > window.height,
        window,
        opened_card: None,
        panels: true,
        share: SizeClass::of(window) <= SizeClass::Compact,
        toolbar: 0.0,
        sheet_collapsed: false,
        sheet_full: false,
        under_chip: 0.0,
        safe_area: iced::Padding::ZERO,
        history: false,
        review: false,
        review_height: 0.0,
        branches: crate::history_mode::Shape::default(),
        card: None,
        card_at: None,
    };
    Page {
        panels: !page.small(),
        ..page
    }
}

/// How many frames the view gets to finish a camera move before an action returns.
const SETTLE_FRAMES: usize = 8;

/// The modules a harness's projects hold and the kinds of document it opens, on both sides.
pub struct Kinds {
    pub registry: ModuleRegistry,
    pub builds: model_cache::Kinds,
    pub workspaces: workspace_kit::kinds::Kinds,
    /// Runs the builds away from the page, which else waits for each.
    pub background: Option<Arc<dyn model_cache::Background>>,
}

impl Default for Kinds {
    /// The app's own.
    fn default() -> Self {
        Self {
            registry: modules::registry(),
            builds: modules::kinds(),
            workspaces: crate::workspaces::kinds(),
            background: None,
        }
    }
}

/// A tab the harness keeps open behind the one on screen.
struct Tab {
    document: DocumentId,
    data: DataId,
    workspace: WorkspaceState,
    viewport: viewport::Viewport,
}

/// A document of a new project, open as the tab on screen.
pub struct WorkspaceHarness {
    /// Projects root of this harness, removed when it drops.
    root: PathBuf,
    path: PathBuf,
    reg: ModuleRegistry,
    workspaces: workspace_kit::kinds::Kinds,
    project: Project,
    view: Arc<ProjectView>,
    document: DocumentId,
    data: DataId,
    cache: Arc<model_cache::ModelCache>,
    workspace: WorkspaceState,
    viewport: viewport::Viewport,
    /// The other open tabs.
    behind: Vec<Tab>,
    /// What the tabs of each kind share, by the kind's module.
    shared: HashMap<ModuleId, Box<dyn Any>>,
    thumbnails: HashMap<DataId, iced::widget::image::Handle>,
    window: iced::Size,
    layout: workspace::Layout,
    /// The key of the dialog last measured.
    measured: Option<u64>,
    /// The notices the workspace asked the shell to show, oldest first.
    notices: Vec<String>,
    /// When the next event happens, stepped by [`Self::wait`] and by frames that end a camera move.
    now: iced::time::Instant,
    ui: Ui,
    /// The mesh work held back for a frame, once [`Self::lag_meshes`] made meshes lag.
    held: Option<Arc<HeldWork>>,
    /// The builds held back until [`Self::land_builds`], once [`Self::hold_builds`] or
    /// [`Self::reopen_unbuilt`] asked.
    held_builds: Option<Arc<HeldWork>>,
    /// The page holds the side panels in the left column, once [`Self::show_side_panels`] asked.
    side_panels: bool,
}

/// Work for other threads, held until the harness lands it.
#[derive(Default)]
struct HeldWork {
    work: std::sync::Mutex<Vec<Box<dyn FnOnce() + Send>>>,
    /// Whether the first build of a data is held too, an empty model standing in.
    first_away: bool,
    /// Where the next landing of a build waits for the harness, once to say so and once to go on.
    landing: std::sync::Mutex<Option<Arc<std::sync::Barrier>>>,
}

impl std::fmt::Debug for HeldWork {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HeldWork")
    }
}

impl computegraph::Spawn for HeldWork {
    fn spawn(&self, work: Box<dyn FnOnce() + Send>) {
        self.work.lock().expect("no held work panics").push(work);
    }
}

impl model_cache::Background for HeldWork {
    fn spawn(&self, build: Box<dyn FnOnce() + Send>) {
        self.work.lock().expect("no held work panics").push(build);
    }

    fn landed(&self) {
        let landing = self.landing.lock().expect("no landing panics").take();
        if let Some(landing) = landing {
            landing.wait();
            landing.wait();
        }
    }

    fn first_away(&self) -> bool {
        self.first_away
    }
}

impl HeldWork {
    fn is_empty(&self) -> bool {
        self.work.lock().expect("no held work panics").is_empty()
    }

    /// Runs what was held first, `false` when nothing was.
    fn land_next(&self) -> bool {
        let mut held = self.work.lock().expect("no held work panics");
        let next = (!held.is_empty()).then(|| held.remove(0));
        drop(held);
        next.map(|work| work()).is_some()
    }

    /// Runs what is held, `false` when nothing was.
    fn land(&self) -> bool {
        let held = std::mem::take(&mut *self.work.lock().expect("no held work panics"));
        let any = !held.is_empty();
        for work in held {
            work();
        }
        any
    }
}

/// The widget tree of a page between events, empty while one runs on it.
#[derive(Default)]
struct Ui {
    cache: Option<iced_runtime::user_interface::Cache>,
    renderer: Option<iced::Renderer>,
    cursor: iced::Point,
    /// A widget lies under the cursor, so the view sees none.
    covers: bool,
}

impl Ui {
    fn new() -> Self {
        Self {
            cache: Some(iced_runtime::user_interface::Cache::default()),
            renderer: Some(headless_renderer()),
            cursor: iced::Point::ORIGIN,
            covers: false,
        }
    }

    /// Runs `with` on the widgets of `page` in a window of `size`, their state as the last call
    /// left it.
    fn on<'a, M: 'a, R>(
        &mut self,
        page: iced::Element<'a, M>,
        size: iced::Size,
        with: impl FnOnce(
            &mut iced_runtime::UserInterface<'a, M, iced::Theme, iced::Renderer>,
            &mut iced::Renderer,
        ) -> R,
    ) -> R {
        let mut renderer = self.renderer.take().expect("the renderer is back");
        let cache = self.cache.take().expect("the cache is back");
        let mut ui = iced_runtime::UserInterface::build(page, size, cache, &mut renderer);
        let result = with(&mut ui, &mut renderer);
        self.cache = Some(ui.into_cache());
        self.renderer = Some(renderer);
        result
    }

    /// Hands `events` to the widgets of `page` in one go. Returns the messages they sent and
    /// whether each event was left for the shortcuts.
    fn send<'a, M: 'a>(
        &mut self,
        page: iced::Element<'a, M>,
        size: iced::Size,
        events: &[iced::Event],
    ) -> (Vec<M>, Vec<iced::event::Status>) {
        let cursor = iced::mouse::Cursor::Available(self.cursor);
        self.on(page, size, |ui, renderer| {
            let mut messages = Vec::new();
            let (_, status) = ui.update(
                events,
                cursor,
                renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            (messages, status)
        })
    }
}

/// Runs `operation` and those it chains with `run`.
fn run_operation(
    mut operation: Box<dyn iced::advanced::widget::Operation>,
    mut run: impl FnMut(&mut dyn iced::advanced::widget::Operation),
) {
    loop {
        run(operation.as_mut());
        match operation.finish() {
            iced::advanced::widget::operation::Outcome::Chain(next) => operation = next,
            _ => return,
        }
    }
}

impl WorkspaceHarness {
    /// Opens an empty Part.
    #[must_use]
    pub fn part() -> Self {
        Self::open(Kinds::default(), |blank, cb| {
            let planned = blank.create_document::<ModelingModule>(
                cb,
                "/Untitled 1".try_into().expect("a valid document path"),
            );
            (planned.id, planned.primary)
        })
    }

    /// Opens an empty Assembly beside an empty Part named `Part`.
    #[must_use]
    pub fn assembly() -> Self {
        Self::open(Kinds::default(), |blank, cb| {
            let _ = blank.create_document::<ModelingModule>(
                cb,
                "/Part".try_into().expect("a valid document path"),
            );
            let planned = blank.create_document::<assembly_module::AssemblyModule>(
                cb,
                "/Assembly".try_into().expect("a valid document path"),
            );
            (planned.id, planned.primary)
        })
    }

    /// Opens a new document of `kind` at `path`, the harness opening documents of `kinds`.
    ///
    /// # Panics
    /// Panics when `path` is no valid document path.
    #[must_use]
    pub fn create(kinds: Kinds, kind: Kind, path: &str) -> Self {
        Self::open(kinds, |blank, cb| {
            kind.create(
                blank,
                cb,
                path.try_into().expect("a valid document path"),
                LengthUnit::default(),
            )
        })
    }

    /// Like [`Self::load`], with the drafts its recovery file kept, as the app opens a project.
    ///
    /// # Panics
    /// Panics when the project or a draft does not open.
    #[must_use]
    pub fn recover(folder: &std::path::Path, data: DataId) -> Self {
        Self::load_project(folder, data, |project, reg| {
            let kept = storage::recovery::read(folder, reg).expect("the recovery file reads");
            let mut guards = workspace_kit::ui::recovery::PreviewGuards::default();
            let kinds = Kinds::default().workspaces;
            workspace_kit::ui::recovery::reopen(folder, project, reg, &kinds, kept, &mut guards)
                .expect("the kept drafts open");
        })
    }

    /// Opens `data` of the project saved in the project folder `folder`, without its kept drafts.
    ///
    /// # Panics
    /// Panics when the project does not load or holds no such data.
    #[must_use]
    pub fn load(folder: &std::path::Path, data: DataId) -> Self {
        Self::load_project(folder, data, |_, _| ())
    }

    fn load_project(
        folder: &std::path::Path,
        data: DataId,
        loaded: impl FnOnce(&mut Project, &ModuleRegistry),
    ) -> Self {
        Self::open_project(Kinds::default(), |reg, user| {
            let log = std::fs::read(storage::layout::log_path(folder))
                .expect("the project folder holds a log");
            let mut project = storage::files::deserialize_project(&log, reg)
                .expect("the project folder holds a project");
            user.write_as(&mut project);
            loaded(&mut project, reg);
            let document = project
                .create_view(reg)
                .expect("modules are registered")
                .documents()
                .find(|d| d.data().contains(&data))
                .expect("the project holds the data")
                .id;
            (project, document, data)
        })
    }

    /// Opens `data` of the `.hinagata` archive `archive` with the attachments it holds, read with
    /// `unarchive_project` and `deserialize_project` as Import reads it, without storing the
    /// attachments in `.library/attachments`, writing a project folder or a new session.
    ///
    /// # Panics
    /// Panics when the archive does not read, an attachment is not the project's, or the
    /// project holds no such data.
    #[must_use]
    pub fn import(archive: &[u8], data: DataId) -> Self {
        Self::open_project(Kinds::default(), |reg, user| {
            let archive = storage::files::unarchive_project(archive).expect("the archive reads");
            let mut project = storage::files::deserialize_project(&archive.project_file, reg)
                .expect("the archive holds a project");
            user.write_as(&mut project);
            for (id, bytes) in archive.attachments {
                project
                    .insert_attachment(id, bytes)
                    .expect("the archive holds attachments of its project");
            }
            let document = project
                .create_view(reg)
                .expect("modules are registered")
                .owner_of(data)
                .expect("the project holds the data");
            (project, document, data)
        })
    }

    /// Opens `data` of the project saved in the project folder `folder` by [`Self::save`],
    /// with its kept drafts, as the app opens a project.
    ///
    /// # Panics
    /// Panics when the project or its kept drafts do not load, or it holds no such data.
    #[must_use]
    pub fn load_with(kinds: Kinds, folder: &std::path::Path, data: DataId) -> Self {
        let workspaces = kinds.workspaces.clone();
        Self::open_project(kinds, |reg, user| {
            let log = std::fs::read(storage::layout::log_path(folder))
                .expect("the project folder holds a log");
            let mut project = storage::files::deserialize_project(&log, reg)
                .expect("the project folder holds a project");
            // Opens on Main, unlike the shell's `ensure_open`, which opens the user's branch.
            user.write_as(&mut project);
            let kept = storage::recovery::read(folder, reg).expect("the kept drafts read");
            workspace_kit::ui::recovery::reopen(
                folder,
                &mut project,
                reg,
                &workspaces,
                kept,
                &mut workspace_kit::ui::recovery::PreviewGuards::default(),
            )
            .expect("the kept drafts reopen");
            let document = project
                .create_view(reg)
                .expect("modules are registered")
                .owner_of(data)
                .expect("the project holds the data");
            (project, document, data)
        })
    }

    /// Opens the document `create` adds to a new project.
    fn open(
        kinds: Kinds,
        create: impl FnOnce(&ProjectView, &mut project::ChangeBuilder) -> (DocumentId, DataId),
    ) -> Self {
        Self::open_project(kinds, |reg, user| {
            let mut project = Project::new();
            user.write_as(&mut project);
            let blank = project.create_view(reg).expect("modules are registered");
            let mut cb = project::ChangeBuilder::from(&blank);
            let (document, data) = create(&blank, &mut cb);
            project.apply_changes(cb, reg).expect("new documents apply");
            (project, document, data)
        })
    }

    /// Opens the document of the project `load` makes, pointing `CADARA_PROJECTS_DIR` at a
    /// fresh folder so saved settings stay in it.
    ///
    /// # Panics
    /// Panics when the temporary folder cannot be created.
    fn open_project(
        kinds: Kinds,
        load: impl FnOnce(&ModuleRegistry, &CurrentUser) -> (Project, DocumentId, DataId),
    ) -> Self {
        workspace_kit::export::slicer::stand_in(None);
        icara::pointer::start();
        let root = std::env::temp_dir().join(format!("cadara-harness-{}", uuid::Uuid::new_v4()));
        let path = root.join("Project");
        std::fs::create_dir_all(&path).expect("the temporary folder is writable");
        std::env::set_var("CADARA_PROJECTS_DIR", &root);
        let Kinds {
            registry: reg,
            builds,
            workspaces,
            background,
        } = kinds;
        let mut user = CurrentUser::default();
        user.store(&root, iced::time::Instant::now())
            .expect("the temporary folder is writable");
        let (project, document, data) = load(&reg, &user);
        let view = Arc::new(project.create_view(&reg).expect("modules are registered"));
        let cache = Arc::new(match background {
            Some(background) => model_cache::ModelCache::in_background(builds, background),
            None => model_cache::ModelCache::new(builds),
        });
        let workspace = workspaces
            .workspace(&view, &cache, data)
            .expect("the document's kind has a workspace");
        let viewport = workspace.viewport(&view);
        let shared = workspaces.shared(
            &workspace_kit::ui::library::LibraryState::default(),
            &workspace_kit::ui::recovery::PreviewGuards::default(),
        );
        let mut harness = Self {
            root,
            path,
            reg,
            workspaces,
            project,
            view,
            document,
            data,
            cache,
            workspace,
            viewport,
            behind: Vec::new(),
            shared,
            thumbnails: HashMap::new(),
            window: WINDOW,
            layout: page_in(WINDOW).layout(),
            measured: None,
            held: None,
            held_builds: None,
            side_panels: false,
            ui: Ui::new(),
            now: iced::time::Instant::now(),
            notices: Vec::new(),
        };
        harness.show_tab();
        harness
    }

    /// Closes the tab and opens the document again in a new one, while the project stays loaded.
    ///
    /// # Panics
    /// Panics when the document's kind has no workspace.
    pub fn reopen(&mut self) {
        self.with_workspace(WorkspaceState::leave);
        self.workspace = self
            .workspaces
            .workspace(&self.view, &self.cache, self.data)
            .expect("the document's kind has a workspace");
        self.viewport = self.workspace.viewport(&self.view);
        self.measured = None;
        self.show_tab();
    }

    /// Like [`Self::reopen`], but with nothing built yet and every build of the app's kinds held
    /// back until [`Self::land_builds`], an empty model standing in.
    ///
    /// # Panics
    /// Panics when the document's kind has no workspace.
    pub fn reopen_unbuilt(&mut self) {
        let held = Arc::new(HeldWork {
            first_away: true,
            ..HeldWork::default()
        });
        self.cache = Arc::new(model_cache::ModelCache::in_background(
            Kinds::default().builds,
            Arc::clone(&held) as Arc<dyn model_cache::Background>,
        ));
        self.held_builds = Some(held);
        self.reopen();
    }

    /// Lands the builds held back and those their models ask for, refreshing after each like the
    /// shell once a build lands.
    pub fn land_builds(&mut self) {
        let Some(held) = self.held_builds.clone() else {
            return;
        };
        while !held.is_empty() {
            held.land();
            self.refresh();
            self.settle();
        }
    }

    /// Adds a new document of `kind` at `path` and opens it in a tab on screen, before the
    /// others, returning its data.
    ///
    /// # Panics
    /// Panics when `path` is no valid document path or its kind has no workspace.
    pub fn create_tab(&mut self, kind: Kind, path: &str) -> DataId {
        let mut cb = project::ChangeBuilder::from(&*self.view);
        let (document, data) = kind.create(
            &self.view,
            &mut cb,
            path.try_into().expect("a valid document path"),
            LengthUnit::default(),
        );
        self.project
            .apply_changes(cb, &self.reg)
            .expect("a new document applies");
        self.view = Arc::new(
            self.project
                .create_view(&self.reg)
                .expect("modules are registered"),
        );
        self.open_tab_in(document, data);
        data
    }

    /// Opens the data `data` of the document on screen in a tab before the others, like the
    /// shell opens an inline part of the assembly on screen.
    ///
    /// # Panics
    /// Panics when the data's kind has no workspace.
    pub fn open_tab(&mut self, data: DataId) {
        self.open_tab_in(self.document, data);
    }

    fn open_tab_in(&mut self, document: DocumentId, data: DataId) {
        self.with_workspace(WorkspaceState::leave);
        let workspace = self
            .workspaces
            .workspace(&self.view, &self.cache, data)
            .expect("the document's kind has a workspace");
        let viewport = workspace.viewport(&self.view);
        self.behind.push(Tab {
            document: std::mem::replace(&mut self.document, document),
            data: std::mem::replace(&mut self.data, data),
            workspace: std::mem::replace(&mut self.workspace, workspace),
            viewport: std::mem::replace(&mut self.viewport, viewport),
        });
        self.measured = None;
        self.show_tab();
    }

    /// Brings the open tab of `data` to the screen, the one on screen going behind.
    ///
    /// # Panics
    /// Panics when no open tab shows `data`.
    pub fn show_tab_of(&mut self, data: DataId) {
        if data == self.data {
            return;
        }
        let index = self
            .behind
            .iter()
            .position(|tab| tab.data == data)
            .expect("a tab of the data is open");
        self.with_workspace(WorkspaceState::leave);
        let tab = &mut self.behind[index];
        std::mem::swap(&mut tab.document, &mut self.document);
        std::mem::swap(&mut tab.data, &mut self.data);
        std::mem::swap(&mut tab.workspace, &mut self.workspace);
        std::mem::swap(&mut tab.viewport, &mut self.viewport);
        self.measured = None;
        self.show_tab();
    }

    fn show_tab(&mut self) {
        self.with_workspace(WorkspaceState::enter);
        self.viewport.update(Arc::clone(&self.view));
        let center = iced::Point::new(self.window.width / 2.0, self.window.height / 2.0);
        self.pointer(iced::mouse::Event::CursorMoved { position: center }, center);
        self.settle();
    }

    /// Runs the debug driver message `msg NAME`, as the shell runs `undo`, `redo` and `escape`.
    ///
    /// # Panics
    /// Panics when the workspace has no message of that name.
    pub fn msg(&mut self, name: &str) {
        self.msg_notice(name);
    }

    /// Runs [`Self::msg`], returning the notice shown before the builds it starts, which may
    /// take longer than a notice stays.
    pub fn msg_notice(&mut self, name: &str) -> Option<String> {
        let notice = self.run_msg(name);
        self.settle();
        notice
    }

    /// Runs `msg name` like [`Self::msg`], then clicks the world point `at` before the view draws
    /// the mesh of the changed model, once [`Self::lag_meshes`] made meshes lag.
    ///
    /// # Panics
    /// Panics when no message has that name or the point lies behind the camera.
    pub fn msg_then_click(&mut self, name: &str, at: [f64; 3]) {
        self.run_msg(name);
        self.click_world(at);
    }

    /// Applies `change` to the open part outside its tab, as another person's change arrives.
    ///
    /// # Panics
    /// Panics when no part is open or the change does not apply.
    pub fn change_part(&mut self, change: modeling_module::persistent_data::ModelingTransaction) {
        let mut cb = project::ChangeBuilder::from(&*self.view);
        self.view
            .open_data_by_id::<ModelingModule>(self.data)
            .expect("a part is open")
            .apply_persistent(change, &mut cb);
        self.project
            .apply_changes(cb, &self.reg)
            .expect("the change applies");
        self.view = Arc::new(
            self.project
                .create_view(&self.reg)
                .expect("modules of an applied change are registered"),
        );
        self.refresh();
        self.settle();
    }

    fn run_msg(&mut self, name: &str) -> Option<String> {
        match name {
            "undo" | "redo" => {
                self.with_workspace(|workspace, lend| workspace.undo(lend, name == "redo"));
            }
            "escape" => {
                self.with_workspace(WorkspaceState::escape);
            }
            _ => {
                let (head, arg) = name.split_once(':').unwrap_or((name, ""));
                let ran = self
                    .with_workspace(|workspace, lend| workspace.debug_message(lend, head, arg))
                    .is_some();
                assert!(ran, "the workspace has no message `{name}`");
            }
        }
        let notice = self.notice();
        self.refresh();
        notice
    }

    /// Waits until the export that runs ended, then lets the dialog take its end.
    pub fn finish_export(&mut self) {
        while workspace_kit::export::running() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        self.refresh();
        self.settle();
    }

    /// Hands `message` to the workspace on screen, as the shell routes a workspace's message.
    pub fn send(&mut self, message: WorkspaceMessage) {
        let _ = self.with_workspace(|workspace, lend| workspace.update(lend, message));
        self.refresh();
        self.settle();
    }

    /// Applies `change` to the assembly on screen outside the workspace, as another person's
    /// change arrives.
    ///
    /// # Panics
    /// Panics when the data on screen is no assembly or the change does not apply.
    pub fn change_assembly(&mut self, change: assembly_module::assembly::AssemblyTransaction) {
        let assembly = self
            .view
            .open_data_by_id::<assembly_module::AssemblyModule>(self.data)
            .expect("the data on screen is an assembly");
        let mut cb = project::ChangeBuilder::from(&assembly);
        assembly.apply_persistent(change, &mut cb);
        self.project
            .apply_changes(cb, &self.reg)
            .expect("the change applies");
        self.view = Arc::new(
            self.project
                .create_view(&self.reg)
                .expect("modules are registered"),
        );
        self.refresh();
        self.settle();
    }

    /// Presses `key`, a character or a named key like `Enter`, that no widget takes, which runs the
    /// workspace's shortcut for it.
    pub fn key(&mut self, key: &str) {
        self.letter_key(key, iced::keyboard::Modifiers::empty());
    }

    /// Presses the letter `key` with Shift held where no widget takes it.
    pub fn shift_key(&mut self, key: &str) {
        self.letter_key(key, iced::keyboard::Modifiers::SHIFT);
    }

    fn letter_key(&mut self, key: &str, modifiers: iced::keyboard::Modifiers) {
        let key = crate::debug_driver::key_named(key);
        let message = self.workspace.shortcut(self.show(), &key, modifiers);
        if let Some(message) = message {
            self.send(message);
        }
    }

    /// Writes the project and its kept drafts to the project folder `folder`, as autosave does.
    ///
    /// # Panics
    /// Panics when writing fails.
    pub fn save(&self, folder: &std::path::Path) {
        storage::files::write_project(&storage::layout::log_path(folder), &self.project, &self.reg)
            .expect("the project folder is writable");
        let kept = workspace_kit::ui::recovery::kept_drafts(
            &self.workspaces,
            &self.view,
            self.project.current_branch(),
        )
        .expect("the open drafts serialize");
        storage::recovery::write(folder, &kept, &self.reg).expect("the project folder is writable");
    }

    /// The thumbnail pixels of the data on screen, `None` when it renders nothing.
    #[must_use]
    pub fn thumbnail(&self) -> Option<Vec<u8>> {
        match crate::thumbnails::render(&self.cache, &self.view, self.data) {
            crate::thumbnails::Rendered::Image(pixels) => Some(pixels),
            _ => None,
        }
    }

    /// Clicks the point `x`, `y` in millimeters of the sketch being edited, like `click sketch X Y`.
    ///
    /// # Panics
    /// Panics when no sketch is being edited or the point lies behind the camera.
    pub fn click_sketch(&mut self, x: f64, y: f64) {
        use iced::mouse::{Button, Event};
        let point = Point2D::new(x, y);
        let at = crate::debug_driver::sketch_world(&self.viewport, point)
            .and_then(|world| crate::debug_driver::on_screen(&self.viewport, world))
            .unwrap_or_else(|e| panic!("click sketch {x} {y}: {e}"));
        crate::debug_driver::aim(&self.viewport, at, Some(point));
        self.pointer(Event::CursorMoved { position: at }, at);
        self.pointer(Event::ButtonPressed(Button::Left), at);
        self.pointer(Event::ButtonReleased(Button::Left), at);
        self.settle();
    }

    /// Double clicks the world point `at` like two quick clicks of [`Self::click_world`].
    ///
    /// # Panics
    /// Panics when the point lies behind the camera.
    pub fn double_click_world(&mut self, at: [f64; 3]) {
        use iced::mouse::{Button, Event};
        let point = crate::debug_driver::on_screen(&self.viewport, at)
            .unwrap_or_else(|e| panic!("double click world {at:?}: {e}"));
        crate::debug_driver::aim(&self.viewport, point, None);
        self.pointer(Event::CursorMoved { position: point }, point);
        for _ in 0..2 {
            self.pointer(Event::ButtonPressed(Button::Left), point);
            self.pointer(Event::ButtonReleased(Button::Left), point);
        }
        self.settle();
    }

    /// Shows the data read only as History shows an earlier state, with the workspace refusing
    /// what writes, though on the project itself rather than a copy of it.
    ///
    /// # Panics
    /// Panics when no workspace edits the data.
    pub fn read_only(&mut self) {
        let stand_in = self
            .workspaces
            .workspace(&self.view, &self.cache, self.data)
            .expect("a workspace edits the data");
        let present = std::mem::replace(&mut self.workspace, stand_in);
        self.workspace = present;
        self.workspace
            .set_read_only(Some(workspace::ReadOnly::HISTORY));
        self.refresh();
        self.settle();
    }

    /// Taps the point `x`, `y` in millimeters of the sketch being edited with a finger, which is
    /// gone afterwards, like `touch 1 down` then `touch 1 up` there.
    ///
    /// # Panics
    /// Panics when no sketch is being edited or the point lies behind the camera.
    pub fn tap_sketch(&mut self, x: f64, y: f64) {
        use iced::touch::{Event, Finger};
        let position = self.sketch_on_screen(x, y);
        let id = Finger(1);
        for event in [
            Event::FingerPressed { id, position },
            Event::FingerLifted { id, position },
        ] {
            self.event(&iced::Event::Touch(event), position);
        }
        // Later than a double tap.
        self.wait(1_000);
        self.settle();
    }

    /// Clicks the world point `at` in millimeters where the camera on screen shows it.
    ///
    /// # Panics
    /// Panics when the point lies behind the camera.
    pub fn click_world(&mut self, at: [f64; 3]) {
        use iced::mouse::{Button, Event};
        let point = crate::debug_driver::on_screen(&self.viewport, at)
            .unwrap_or_else(|e| panic!("click world {at:?}: {e}"));
        crate::debug_driver::aim(&self.viewport, point, None);
        self.pointer(Event::CursorMoved { position: point }, point);
        self.pointer(Event::ButtonPressed(Button::Left), point);
        self.pointer(Event::ButtonReleased(Button::Left), point);
        self.settle();
    }

    /// Clicks the world point `at` like [`Self::click_world`] while `modifiers` are held.
    ///
    /// # Panics
    /// Panics when the point lies behind the camera.
    pub fn click_world_holding(&mut self, at: [f64; 3], modifiers: iced::keyboard::Modifiers) {
        use iced::keyboard::Event::ModifiersChanged;
        let point = self.on_screen(at);
        self.event(&iced::Event::Keyboard(ModifiersChanged(modifiers)), point);
        self.click_world(at);
        let none = iced::keyboard::Modifiers::empty();
        self.event(&iced::Event::Keyboard(ModifiersChanged(none)), point);
        self.settle();
    }

    /// Clicks the sketch region at the world point `at` like [`Self::click_world`], then keeps
    /// `probe`, in the sketch's coordinates, as the point inside it the pick holds. A click holds
    /// where its ray met the sketch plane, which differs between platforms in the last digits.
    ///
    /// # Panics
    /// Panics when the click picks no region.
    pub fn click_region(&mut self, at: [f64; 3], probe: Point2D) {
        self.click_world(at);
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let (_, region) = s
                    .view
                    .picked_regions
                    .last_mut()
                    .unwrap_or_else(|| panic!("the click at {at:?} picks no region"));
                region.probe = probe;
            });
        self.refresh();
        self.settle();
    }

    /// Where the camera on screen shows the world point `at` in millimeters, like `where X Y Z`.
    ///
    /// # Panics
    /// Panics when the point lies behind the camera.
    #[must_use]
    pub fn on_screen(&self, at: [f64; 3]) -> iced::Point {
        crate::debug_driver::on_screen(&self.viewport, at)
            .unwrap_or_else(|e| panic!("where {at:?}: {e}"))
    }

    /// Runs `msg NAME` like [`Self::msg`], then the focus and selection it asks of the widgets.
    ///
    /// # Panics
    /// Panics when the workspace has no message of that name.
    pub fn ui_msg(&mut self, name: &str) {
        let (head, arg) = name.split_once(':').unwrap_or((name, ""));
        let task = self
            .with_workspace(|workspace, lend| workspace.debug_message(lend, head, arg))
            .unwrap_or_else(|| panic!("the workspace has no message `{name}`"));
        self.refresh();
        self.run(task);
        self.settle();
    }

    /// Clicks the window point `at` through the workspace's layers and dialog, reaching the view
    /// where none of them takes the press, like `uimove` then `uipress` and `uirelease`.
    pub fn ui_click(&mut self, at: iced::Point) {
        use iced::mouse::{Button, Event};
        for event in [
            Event::CursorMoved { position: at },
            Event::ButtonPressed(Button::Left),
            Event::ButtonReleased(Button::Left),
        ] {
            self.ui_event(&iced::Event::Mouse(event));
        }
        self.settle();
    }

    /// [`Self::ui_click`] with `modifiers` held, like `hold` around it.
    pub fn ui_click_holding(&mut self, at: iced::Point, modifiers: iced::keyboard::Modifiers) {
        let held =
            |modifiers| iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers));
        self.ui_event(&held(modifiers));
        self.ui_click(at);
        self.ui_event(&held(iced::keyboard::Modifiers::empty()));
    }

    /// Right clicks the window point `at` through the page's widgets.
    pub fn ui_right_click(&mut self, at: iced::Point) {
        use iced::mouse::{Button, Event};
        for event in [
            Event::CursorMoved { position: at },
            Event::ButtonPressed(Button::Right),
            Event::ButtonReleased(Button::Right),
        ] {
            self.ui_event(&iced::Event::Mouse(event));
        }
        self.settle();
    }

    /// Taps the window point `at` with a finger, like `uitouch 1 down` then `uitouch 1 up`. The
    /// workspace's layers and dialog get the finger, the view does not, and the finger is noted
    /// as the last pointer like the shell's page notes it.
    pub fn ui_tap(&mut self, at: iced::Point) {
        use iced::touch::{Event, Finger};
        icara::pointer::note_kind(icara::pointer::Kind::Touch);
        self.ui.cursor = at;
        for event in [
            Event::FingerPressed {
                id: Finger(1),
                position: at,
            },
            Event::FingerLifted {
                id: Finger(1),
                position: at,
            },
        ] {
            self.ui_event(&iced::Event::Touch(event));
        }
        self.settle();
    }

    /// Turns the wheel by `pixels` with the pointer at the window point `at`, down when negative,
    /// like `uimove X Y` then `uiscroll`.
    pub fn ui_wheel(&mut self, at: iced::Point, pixels: f32) {
        use iced::mouse::{Event, ScrollDelta};
        self.ui_event(&iced::Event::Mouse(Event::CursorMoved { position: at }));
        self.ui_event(&iced::Event::Mouse(Event::WheelScrolled {
            delta: ScrollDelta::Pixels { x: 0.0, y: pixels },
        }));
        self.settle();
    }

    /// Puts a finger down at the window point `from` and lifts it at `to`, which scrolls the list
    /// under it, like the `uitouch` lines of [`Self::ui_tap`] with a move between them.
    pub fn ui_swipe(&mut self, from: iced::Point, to: iced::Point) {
        use iced::touch::{Event, Finger};
        icara::pointer::note_kind(icara::pointer::Kind::Touch);
        let id = Finger(1);
        for (at, event) in [
            (from, Event::FingerPressed { id, position: from }),
            (to, Event::FingerMoved { id, position: to }),
            (to, Event::FingerLifted { id, position: to }),
        ] {
            self.ui.cursor = at;
            self.ui_event(&iced::Event::Touch(event));
            self.settle();
        }
    }

    /// Holds a finger on the window point `from` for a long press, drags it to `to` in steps and
    /// lifts it, like `uitouch` lines split over frames.
    pub fn ui_finger_drag(&mut self, from: iced::Point, to: iced::Point) {
        use iced::touch::{Event, Finger};
        let id = Finger(1);
        icara::pointer::note_kind(icara::pointer::Kind::Touch);
        self.ui.cursor = from;
        let position = from;
        self.ui_event(&iced::Event::Touch(Event::FingerPressed { id, position }));
        let held = std::time::Instant::now() + icara::pointer::LONG_PRESS;
        self.ui_event(&iced::Event::Window(iced::window::Event::RedrawRequested(
            held,
        )));
        self.settle();
        for step in 1..=8 {
            #[allow(clippy::cast_precision_loss)]
            let position = from + (to - from) * (step as f32 / 8.0);
            self.ui.cursor = position;
            self.ui_event(&iced::Event::Touch(Event::FingerMoved { id, position }));
            self.settle();
        }
        let position = to;
        self.ui_event(&iced::Event::Touch(Event::FingerLifted { id, position }));
        self.settle();
    }

    /// Moves the pointer to the window point `at`, like `uimove X Y`.
    pub fn ui_move(&mut self, at: iced::Point) {
        self.ui_event(&iced::Event::Mouse(iced::mouse::Event::CursorMoved {
            position: at,
        }));
        self.settle();
    }

    /// Moves the pointer to the window point `at` and presses the left button there, like
    /// `uimove X Y` then `uipress`.
    pub fn ui_press(&mut self, at: iced::Point) {
        use iced::mouse::{Button, Event};
        self.ui_event(&iced::Event::Mouse(Event::CursorMoved { position: at }));
        self.ui_event(&iced::Event::Mouse(Event::ButtonPressed(Button::Left)));
        self.settle();
    }

    /// Turns the wheel by `dy` pixels where the pointer is, down when negative, like `uiscroll DY`.
    pub fn ui_scroll(&mut self, dy: f32) {
        self.ui_event(&iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
            delta: iced::mouse::ScrollDelta::Pixels { x: 0.0, y: dy },
        }));
        self.settle();
    }

    /// Lets go of the left button where the pointer is, like `uirelease`.
    pub fn ui_release(&mut self) {
        self.ui_event(&iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
            iced::mouse::Button::Left,
        )));
        self.settle();
    }

    /// Drags from the window point `from` to `to` through the workspace's layers and dialog in
    /// steps, like `uimove`, `uipress`, `uimove` lines and `uirelease` split over frames.
    pub fn ui_drag(&mut self, from: iced::Point, to: iced::Point) {
        use iced::mouse::{Button, Event};
        self.ui_event(&iced::Event::Mouse(Event::CursorMoved { position: from }));
        self.ui_event(&iced::Event::Mouse(Event::ButtonPressed(Button::Left)));
        self.settle();
        for step in 1..=8 {
            #[allow(clippy::cast_precision_loss)]
            let t = step as f32 / 8.0;
            let position = iced::Point::new(
                (to.x - from.x).mul_add(t, from.x),
                (to.y - from.y).mul_add(t, from.y),
            );
            self.ui_event(&iced::Event::Mouse(Event::CursorMoved { position }));
            self.settle();
        }
        self.ui_event(&iced::Event::Mouse(Event::ButtonReleased(Button::Left)));
        self.settle();
    }

    /// Presses the key `name` like the debug driver's `key NAME`: into the focused widget, else
    /// to the workspace's shortcuts and the shell's Esc and Undo.
    pub fn ui_key(&mut self, name: &str) {
        self.ui_key_with(name, &[]);
    }

    /// Presses the key `name` with `modifiers` held, like `key NAME shift`.
    pub fn ui_key_with(&mut self, name: &str, modifiers: &[&str]) {
        for event in crate::debug_driver::key_press(name, modifiers.iter().copied()) {
            self.ui_event(&event);
        }
        self.settle();
    }

    /// Presses the key `name` and keeps it down for `repeats` more key presses.
    pub fn ui_hold_key(&mut self, name: &str, repeats: usize) {
        self.ui_key(name);
        for _ in 0..repeats {
            self.ui_event(&key_repeat(name));
            self.settle();
        }
    }

    /// Presses the keys `names` within one frame: the widgets get them all before the workspace
    /// hears of any, and its tasks run once it handled them all, like the window under a fast typist.
    pub fn ui_keys_at_once(&mut self, names: &[&str]) {
        let events: Vec<iced::Event> = names
            .iter()
            .flat_map(|name| crate::debug_driver::key_press(name, std::iter::empty()))
            .collect();
        let mut ui = std::mem::take(&mut self.ui);
        let (messages, status) = ui.send(self.page(), self.window, &events);
        self.ui = ui;
        let mut tasks = Vec::new();
        for message in messages {
            tasks.push(self.with_workspace(|workspace, lend| workspace.update(lend, message)));
            self.refresh();
        }
        for (event, status) in events.iter().zip(status) {
            if let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key,
                modified_key,
                modifiers,
                ..
            }) = event
            {
                if status == iced::event::Status::Ignored {
                    let key = &icara::focus::typed_key(key, modified_key, *modifiers);
                    if let Some(message) = self.workspace.shortcut(self.show(), key, *modifiers) {
                        tasks.push(
                            self.with_workspace(|workspace, lend| workspace.update(lend, message)),
                        );
                        self.refresh();
                    }
                }
            }
        }
        for task in tasks {
            self.run(task);
        }
        self.settle();
    }

    /// The name of the control with the keyboard's ring.
    pub fn ui_ring(&mut self) -> Option<String> {
        self.operate(&mut icara::focus::Walk::default());
        icara::focus::shown().map(|ring| ring.name)
    }

    /// The controls of the open dialog that take a press or a value, by name and in order, each
    /// with its bounds. One the keyboard can't reach has an empty name.
    pub fn ui_controls(&mut self) -> Vec<(String, icara::focus::Role, iced::Rectangle)> {
        let mut walk = icara::focus::Walk::default();
        self.operate(&mut walk);
        walk.controls()
            .into_iter()
            .map(|(name, role, bounds)| (name.to_owned(), role, bounds))
            .collect()
    }

    /// Where the `?` of the rows of the open dialog lie.
    pub fn ui_help_marks(&mut self) -> Vec<iced::Rectangle> {
        #[derive(Default)]
        struct Marks(Vec<iced::Rectangle>);
        impl iced::advanced::widget::Operation for Marks {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }

            fn custom(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: iced::Rectangle,
                state: &mut dyn std::any::Any,
            ) {
                if state.is::<icara::HelpMark>() {
                    self.0.push(bounds);
                }
            }
        }
        let mut marks = Marks::default();
        self.operate(&mut marks);
        marks.0
    }

    /// How the controls of the open dialog show, the greyed ones too, in order.
    pub fn ui_shows_controls(&mut self) -> Vec<icara::focus::Shows> {
        let mut walk = icara::focus::Walk::default();
        self.operate(&mut walk);
        walk.shows()
    }

    /// Types `text` key by key.
    pub fn ui_type(&mut self, text: &str) {
        for key in text.chars() {
            self.ui_key(&key.to_string());
        }
    }

    /// Runs a frame of the page, in which its fields follow the system keyboard.
    pub fn ui_frame(&mut self) {
        self.ui_event(&iced::Event::Window(iced::window::Event::RedrawRequested(
            self.now,
        )));
        self.settle();
    }

    /// The bounds of the text field `id` on the page, while it shows.
    pub fn ui_field(&mut self, id: &str) -> Option<iced::Rectangle> {
        self.find_fields(Some(iced::widget::Id::from(id.to_owned())))
            .into_iter()
            .next()
    }

    /// The bounds of the first text on the page reading `text`, while it shows.
    pub fn ui_text(&mut self, text: &str) -> Option<iced::Rectangle> {
        let mut texts = self.ui_texts().into_iter();
        texts.find_map(|(shown, bounds)| (shown == text).then_some(bounds))
    }

    /// Every text on the page with its bounds, in the order the page holds them.
    pub fn ui_texts(&mut self) -> Vec<(String, iced::Rectangle)> {
        struct Read(Vec<(String, iced::Rectangle)>);
        impl iced::advanced::widget::Operation for Read {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }

            fn text(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: iced::Rectangle,
                text: &str,
            ) {
                self.0.push((text.to_owned(), bounds));
            }
        }
        let mut read = Read(Vec::new());
        self.operate(&mut read);
        read.0
    }

    /// The bounds of every element on the page whose hover tip reads `tip`, in the order the
    /// page holds them.
    pub fn ui_tip_anchors(&mut self, tip: &str) -> Vec<iced::Rectangle> {
        struct Find<'a> {
            tip: &'a str,
            found: Vec<iced::Rectangle>,
        }
        impl iced::advanced::widget::Operation for Find<'_> {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }

            fn custom(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: iced::Rectangle,
                state: &mut dyn std::any::Any,
            ) {
                if state
                    .downcast_ref::<icara::TipOf>()
                    .is_some_and(|tip| tip.0 == self.tip)
                {
                    self.found.push(bounds);
                }
            }
        }
        let mut find = Find {
            tip,
            found: Vec::new(),
        };
        self.operate(&mut find);
        find.found
    }

    /// Whether a list on the page shows all of a row reading `text`, scrolled to where it is.
    pub fn ui_shows(&mut self, text: &str) -> bool {
        struct Find<'a> {
            text: &'a str,
            list: Option<iced::Rectangle>,
            shown: bool,
        }
        impl iced::advanced::widget::Operation for Find<'_> {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }

            fn scrollable(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: iced::Rectangle,
                _content_bounds: iced::Rectangle,
                translation: iced::Vector,
                _state: &mut dyn iced::advanced::widget::operation::Scrollable,
            ) {
                self.list = Some(bounds + translation);
            }

            fn text(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: iced::Rectangle,
                text: &str,
            ) {
                self.shown |=
                    text == self.text && self.list.is_some_and(|list| bounds.is_within(&list));
            }
        }
        let mut find = Find {
            text,
            list: None,
            shown: false,
        };
        self.operate(&mut find);
        find.shown
    }

    /// The bounds of every text field on the page, in the order the page holds them.
    pub fn ui_fields(&mut self) -> Vec<iced::Rectangle> {
        self.find_fields(None)
    }

    /// The text of every text field on the page, in the order the page holds them.
    pub fn ui_field_texts(&mut self) -> Vec<String> {
        struct Read(Vec<String>);
        impl iced::advanced::widget::Operation for Read {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }

            fn text_input(
                &mut self,
                _id: Option<&iced::widget::Id>,
                _bounds: iced::Rectangle,
                state: &mut dyn iced::advanced::widget::operation::TextInput,
            ) {
                self.0.push(state.text().to_owned());
            }
        }
        let mut read = Read(Vec::new());
        self.operate(&mut read);
        read.0
    }

    /// Where the inputs of the open dialog or sheet show, and how far they are scrolled down.
    pub fn ui_inputs(&mut self) -> Option<(iced::Rectangle, f32)> {
        struct Find(Option<(iced::Rectangle, f32)>);
        impl iced::advanced::widget::Operation for Find {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }

            fn scrollable(
                &mut self,
                id: Option<&iced::widget::Id>,
                bounds: iced::Rectangle,
                _content_bounds: iced::Rectangle,
                translation: iced::Vector,
                _state: &mut dyn iced::advanced::widget::operation::Scrollable,
            ) {
                let inputs = [icara::DIALOG_INPUTS, icara::SHEET_INPUTS.into()];
                if id.is_some_and(|id| inputs.contains(id)) {
                    self.0 = Some((bounds, translation.y));
                }
            }
        }
        let mut find = Find(None);
        self.operate(&mut find);
        find.0
    }

    fn find_fields(&mut self, id: Option<iced::widget::Id>) -> Vec<iced::Rectangle> {
        let mut find = FindFields {
            id,
            found: Vec::new(),
        };
        self.operate(&mut find);
        find.found
    }

    /// The page the workspace shows on the viewport: its annotations, its dialog where the
    /// layout floats it, then its overlays.
    fn page(&self) -> iced::Element<'_, workspace_kit::kinds::WorkspaceMessage> {
        let panels = self.workspace.panels(self.show());
        let mut layers = panels.annotations;
        if let Some(column) = self.layout.column.filter(|_| self.side_panels) {
            layers.push(
                iced::widget::container(
                    iced::widget::column(panels.side.into_iter().map(|side| side.panel))
                        .spacing(workspace_kit::view_frame::COLUMN_MARGIN)
                        .width(column.width),
                )
                .padding(iced::Padding::ZERO.top(self.layout.top).left(column.left))
                .into(),
            );
        }
        if let Some(dialog) = panels.dialog {
            let (at, width) = match self.layout.dialog {
                workspace::DialogPlace::Float { at, width } => (at, width),
                _ => (iced::Point::ORIGIN, DIALOG.width),
            };
            layers.push(
                iced::widget::container(crate::document_page::dialog_area(
                    dialog.content.floating(width),
                    dialog.key,
                    dialog.modal,
                ))
                .padding(iced::Padding::ZERO.top(at.y).left(at.x))
                .into(),
            );
        }
        layers.extend(panels.overlays);
        icara::focus::root(
            iced::widget::stack(layers)
                .width(iced::Length::Fill)
                .height(iced::Length::Fill),
        )
        .into()
    }

    /// Replays `event` into the page, passes it on where no widget took it like the shell, and
    /// sends the workspace what the widgets sent.
    fn ui_event(&mut self, event: &iced::Event) {
        use iced::keyboard::key::Named;
        use iced::keyboard::{Event, Key};
        if let iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) = event {
            self.ui.cursor = *position;
        }
        let cursor = self.ui.cursor;
        let mut ui = std::mem::take(&mut self.ui);
        let (mut messages, status) = ui.send(self.page(), self.window, std::slice::from_ref(event));
        self.ui = ui;
        let ignored = status.first() == Some(&iced::event::Status::Ignored);
        match event {
            iced::Event::Mouse(_) if ignored => {
                self.ui.covers = self.covers(cursor);
                self.event(event, cursor);
            }
            iced::Event::Keyboard(Event::KeyPressed {
                key,
                modified_key,
                modifiers,
                ..
            }) if ignored => {
                let key = &icara::focus::typed_key(key, modified_key, *modifiers);
                let shortcut = self.workspace.shortcut(self.show(), key, *modifiers);
                let primary = icara::modifiers::primary_held(*modifiers);
                if let Some(message) = shortcut {
                    messages.push(message);
                } else if *key == Key::Named(Named::Escape) {
                    self.with_workspace(WorkspaceState::escape);
                    self.refresh();
                } else if primary && *key == Key::Character("z".into()) {
                    self.with_workspace(|workspace, lend| workspace.undo(lend, modifiers.shift()));
                    self.refresh();
                } else if *key == Key::Named(Named::Tab) {
                    if let Some(direction) = icara::modifiers::tab_direction(*modifiers) {
                        self.run(icara::focus::step(direction, None, false).discard());
                    }
                }
            }
            _ => {}
        }
        for message in messages {
            self.update(message);
        }
    }

    /// Sends the workspace `message`, then runs what its task asks at once.
    fn update(&mut self, message: workspace_kit::kinds::WorkspaceMessage) {
        let task = self.with_workspace(|workspace, lend| workspace.update(lend, message));
        self.refresh();
        self.run(task);
    }

    /// Runs the messages and widget operations of `task` that are ready without waiting.
    fn run(&mut self, task: iced::Task<workspace_kit::kinds::WorkspaceMessage>) {
        use iced::futures::{FutureExt, StreamExt};
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            return;
        };
        // What an operation found comes a poll or two after it ran.
        let mut late = 0;
        loop {
            let action = match stream.next().now_or_never() {
                Some(Some(action)) => action,
                None if late > 0 => {
                    late -= 1;
                    continue;
                }
                _ => return,
            };
            match action {
                iced_runtime::Action::Output(message) => self.update(message),
                iced_runtime::Action::Widget(operation) => {
                    run_operation(operation, |operation| self.operate(operation));
                    late = 4;
                }
                _ => {}
            }
        }
    }

    /// Lays the page out like the window after a frame, so widgets that went away lose their state.
    fn lay_out(&mut self) {
        let mut ui = std::mem::take(&mut self.ui);
        ui.on(self.page(), self.window, |_, _| ());
        self.ui = ui;
    }

    /// Whether a widget of the page takes a cursor at `at`, which the window then hides from the view.
    fn covers(&mut self, at: iced::Point) -> bool {
        let mut renderer = self.ui.renderer.take().expect("the renderer is back");
        let cache = self.ui.cache.take().expect("the cache is back");
        let (cache, state) = {
            let mut ui =
                iced_runtime::UserInterface::build(self.page(), self.window, cache, &mut renderer);
            let (state, _) = ui.update(
                &[],
                iced::mouse::Cursor::Available(at),
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut Vec::new(),
            );
            (ui.into_cache(), state)
        };
        self.ui.cache = Some(cache);
        self.ui.renderer = Some(renderer);
        matches!(
            state,
            iced_runtime::user_interface::State::Updated { mouse_interaction, .. }
                if mouse_interaction != iced::mouse::Interaction::None
        )
    }

    /// Applies `operation` to the widgets of the page.
    fn operate(&mut self, operation: &mut dyn iced::advanced::widget::Operation) {
        let mut ui = std::mem::take(&mut self.ui);
        ui.on(self.page(), self.window, |ui, renderer| {
            ui.operate(renderer, operation);
        });
        self.ui = ui;
    }

    /// The window the page lies in.
    #[must_use]
    pub fn window(&self) -> iced::Rectangle {
        iced::Rectangle::with_size(self.window)
    }

    /// Lays the page out in a window of `width` by `height`, with widgets and picks at touch
    /// density when `touch`, which every harness of the process then shares.
    pub fn resize(&mut self, width: f32, height: f32, touch: bool) {
        self.window = iced::Size::new(width, height);
        self.layout = page_in(self.window).layout();
        self.measured = None;
        icara::density::set_forced(touch);
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.touch_density = touch);
        self.refresh();
        self.settle();
    }

    /// Lays the side panels out in the left column of the page from now on, so the `ui_*`
    /// input reaches their rows.
    pub fn show_side_panels(&mut self) {
        self.side_panels = true;
        self.settle();
    }

    /// Makes every later mesh land a frame after its model, like a mesh made away from the drawing thread.
    pub fn lag_meshes(&mut self) {
        let held = Arc::new(HeldWork::default());
        self.viewport
            .state
            .set_spawner(Arc::clone(&held) as Arc<dyn computegraph::Spawn>);
        self.held = Some(held);
    }

    /// Opens the document again with every later build held back until [`Self::land_builds`],
    /// like a build that takes longer than a frame. The model built last stands in meanwhile.
    pub fn hold_builds(&mut self) {
        let held = Arc::new(HeldWork::default());
        self.cache = Arc::new(model_cache::ModelCache::in_background(
            self.cache.kinds().clone(),
            Arc::clone(&held) as Arc<dyn model_cache::Background>,
        ));
        self.held_builds = Some(held);
        self.reopen();
    }

    /// Lets no mesh and no sketch region the view asks for from now on ever land.
    pub fn stall_meshes(&mut self) {
        self.held = None;
        self.viewport
            .state
            .set_spawner(Arc::new(HeldWork::default()) as Arc<dyn computegraph::Spawn>);
    }

    /// Lets `ms` milliseconds pass before the next event.
    pub fn wait(&mut self, ms: u64) {
        self.now += std::time::Duration::from_millis(ms);
    }

    /// Where the point `x`, `y` in millimeters of the sketch being edited lies in the window.
    ///
    /// # Panics
    /// Panics when no sketch is being edited or the point lies behind the camera.
    #[must_use]
    pub fn sketch_on_screen(&self, x: f64, y: f64) -> iced::Point {
        crate::debug_driver::sketch_world(&self.viewport, Point2D::new(x, y))
            .and_then(|world| crate::debug_driver::on_screen(&self.viewport, world))
            .unwrap_or_else(|e| panic!("sketch point {x} {y}: {e}"))
    }

    /// Centers the sketch being edited on its point `center`, at `px_per_mm` window pixels per millimeter.
    ///
    /// # Panics
    /// Panics when no sketch is being edited.
    pub fn frame_sketch(&mut self, center: Point2D, px_per_mm: f64) {
        let middle = iced::Point::new(self.window.width / 2.0, self.window.height / 2.0);
        let world = crate::debug_driver::sketch_world(&self.viewport, center)
            .unwrap_or_else(|e| panic!("frame sketch: {e}"));
        #[allow(clippy::cast_possible_truncation)]
        let world = glam::Vec3::new(world[0] as f32, world[1] as f32, world[2] as f32);
        let at = self.sketch_on_screen(center.x, center.y);
        let scale = at.distance(self.sketch_on_screen(center.x + 1.0, center.y));
        #[allow(clippy::cast_possible_truncation)]
        let zoom = scale / px_per_mm as f32;
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.view
                    .camera
                    .pan((at.x - middle.x) / scale, (middle.y - at.y) / scale);
                s.view.camera.zoom_at(zoom, world);
            });
        self.settle();
    }

    /// Presses the left button where the pointer rests.
    pub fn press(&mut self) {
        let at = self.cursor();
        self.pointer(
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left),
            at,
        );
        self.settle();
    }

    /// Moves the pointer to the window point `at`.
    pub fn move_to(&mut self, at: iced::Point) {
        crate::debug_driver::aim(&self.viewport, at, None);
        self.pointer(iced::mouse::Event::CursorMoved { position: at }, at);
        self.settle();
    }

    /// Sends the finger `event` to the view.
    pub fn touch(&mut self, event: iced::touch::Event) {
        use iced::touch::Event;
        let (Event::FingerPressed { position, .. }
        | Event::FingerMoved { position, .. }
        | Event::FingerLifted { position, .. }
        | Event::FingerLost { position, .. }) = event;
        self.event(&iced::Event::Touch(event), position);
        self.settle();
    }

    /// Releases the left button where the pointer rests.
    pub fn release(&mut self) {
        let at = self.cursor();
        self.pointer(
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left),
            at,
        );
        self.settle();
    }

    /// Turns the mouse wheel by `lines` where the pointer rests, which zooms there.
    pub fn scroll(&mut self, lines: f32) {
        let at = self.cursor();
        let delta = iced::mouse::ScrollDelta::Lines { x: 0.0, y: lines };
        self.pointer(iced::mouse::Event::WheelScrolled { delta }, at);
        self.settle();
    }

    /// The state of the view, as the last event left it.
    ///
    /// # Panics
    /// Panics when the view has not drawn yet.
    #[must_use]
    pub fn view_state(&self) -> std::sync::Arc<ModelingViewportState> {
        self.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .expect("the view drew")
    }

    fn cursor(&self) -> iced::Point {
        self.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or(iced::Point::ORIGIN, |s| s.view.cursor_position)
    }

    /// Selects the instances `parts` as a box drawn around them in the view would.
    pub fn select_parts(&mut self, parts: &[uuid::Uuid]) {
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.view.selected_parts = parts.to_vec();
            });
        self.refresh();
        self.settle();
    }

    /// How many times the model cache checked whether a kept build holds on a view.
    #[must_use]
    pub fn build_checks(&self) -> u64 {
        self.cache.checks()
    }

    /// The model of the open tab built to its end, the same one until it is built again.
    ///
    /// # Panics
    /// Panics when no kind builds the data.
    #[must_use]
    pub fn built(&self) -> Arc<modeling_module::persistent_data::BuiltModel> {
        self.cache
            .built(&self.view, self.data)
            .expect("the kind of the tab builds its data")
    }

    /// The lines the debug driver's `dump` logs for the workspace.
    #[must_use]
    pub fn dump(&self) -> Vec<String> {
        self.workspace.debug_dump(self.show(), "dump")
    }

    /// The display choices of the open tab, even without a graphics device.
    #[must_use]
    pub fn appearance(&self) -> modeling_workspace::viewport::appearance::Appearance {
        self.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|state| state.view.appearance.clone())
    }

    /// Whether the workspace shows a dialog.
    #[must_use]
    pub fn has_dialog(&self) -> bool {
        self.workspace.panels(self.show()).dialog.is_some()
    }

    /// Why Export is greyed, `None` while it takes a press.
    #[must_use]
    pub fn export_tip(&self) -> Option<&'static str> {
        self.workspace.history(self.show()).export_tip
    }

    /// Why Print is greyed out in the toolbar, `None` while it runs.
    #[must_use]
    pub fn print_tip(&self) -> Option<&'static str> {
        self.workspace.history(self.show()).print_tip
    }

    /// The tools of the toolbar group `caption` with what each one's tip grows into.
    ///
    /// # Panics
    /// Panics when the toolbar has no such group.
    #[must_use]
    pub fn tool_help(&self, caption: &str) -> Vec<(String, Option<icara::ToolHelp>)> {
        self.workspace
            .toolbar(self.show())
            .into_iter()
            .find(|group| group.caption == caption)
            .unwrap_or_else(|| panic!("no group {caption}"))
            .tools
            .into_iter()
            .map(|tool| (tool.label, tool.help))
            .collect()
    }

    /// The labels of the toolbar's tools that can run now.
    #[must_use]
    pub fn tools_to_run(&self) -> Vec<String> {
        let groups = self.workspace.toolbar(self.show());
        let tools = groups.into_iter().flat_map(|group| group.tools);
        tools
            .filter(|tool| tool.on_press.is_some())
            .map(|tool| tool.label)
            .collect()
    }

    /// Presses the toolbar's tool `label`.
    ///
    /// # Panics
    /// Panics when the toolbar has no such tool or greys it.
    pub fn run_tool(&mut self, label: &str) {
        let groups = self.workspace.toolbar(self.show());
        let mut tools = groups.into_iter().flat_map(|group| group.tools);
        let tool = tools.find(|tool| tool.label == label);
        let press = tool.and_then(|tool| tool.on_press);
        self.send(press.unwrap_or_else(|| panic!("{label} can't run")));
    }

    /// Every tip on the page.
    pub fn ui_tips(&mut self) -> Vec<String> {
        struct Read(Vec<String>);
        impl iced::advanced::widget::Operation for Read {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }

            fn custom(
                &mut self,
                _id: Option<&iced::widget::Id>,
                _bounds: iced::Rectangle,
                state: &mut dyn std::any::Any,
            ) {
                if let Some(tip) = state.downcast_ref::<icara::TipOf>() {
                    self.0.push(tip.0.clone());
                }
            }
        }
        let mut read = Read(Vec::new());
        self.operate(&mut read);
        read.0
    }

    /// What the tips of Undo and Redo name.
    #[must_use]
    pub fn history_names(&self) -> (Option<String>, Option<String>) {
        let history = self.workspace.history(self.show());
        (history.undo_name, history.redo_name)
    }

    /// Whether the Undo button takes a press.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.workspace.history(self.show()).can_undo
    }

    /// Undoes, or redoes for `redo`, like `msg undo`, returning the notice naming what changed.
    pub fn undo_notice(&mut self, redo: bool) -> Option<String> {
        let notice = self.with_workspace(|workspace, lend| workspace.undo(lend, redo));
        self.refresh();
        self.settle();
        notice
    }

    /// Gives the project the bytes of an attachment its log names, as storage does while a project loads.
    ///
    /// # Panics
    /// Panics when the log names no such attachment.
    pub fn receive_attachment(&mut self, bytes: Vec<u8>) {
        self.project
            .insert_attachment(project::AttachmentId::of(&bytes), bytes)
            .expect("the log names the attachment");
        self.view = Arc::new(
            self.project
                .create_view(&self.reg)
                .expect("modules are registered"),
        );
        self.refresh();
        self.settle();
    }

    /// Takes the notices and file errors the workspace asked the shell to show since the last call.
    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// The notice the workspace shows at the bottom of the page.
    #[must_use]
    pub fn notice(&self) -> Option<String> {
        self.workspace
            .panels(self.show())
            .notice
            .map(|notice| notice.text)
    }

    /// The labels of the buttons in the workspace's notice.
    #[must_use]
    pub fn notice_buttons(&self) -> Vec<&'static str> {
        self.workspace
            .panels(self.show())
            .notice
            .map_or_else(Vec::new, |notice| {
                notice.buttons.iter().map(|(label, _)| *label).collect()
            })
    }

    /// Applies `changes` to the data `data` past the workspace, as another person's changes
    /// arrive while a dialog is open, then runs what follows them.
    ///
    /// # Panics
    /// Panics when the project holds no such data of the module `M`.
    pub fn change_elsewhere<M: module::Module>(
        &mut self,
        data: DataId,
        changes: impl IntoIterator<Item = <M::PersistentData as module::DataSection>::Args>,
    ) {
        let mut cb = project::ChangeBuilder::from(&*self.view);
        let of = self
            .view
            .open_data_by_id::<M>(data)
            .expect("the project holds the data");
        for change in changes {
            of.apply_persistent(change, &mut cb);
        }
        self.apply_elsewhere(cb);
    }

    /// Applies `changes` like [`Self::change_elsewhere`].
    ///
    /// # Panics
    /// Panics when the changes don't apply.
    pub fn apply_elsewhere(&mut self, changes: project::ChangeBuilder) {
        self.project
            .apply_changes(changes, &self.reg)
            .expect("the changes apply");
        self.show_project();
    }

    /// The tab in another window on this project, which learns of changes only by [`Self::take_in`].
    #[must_use]
    pub fn another_window(&self) -> Self {
        Self::open_project(Kinds::default(), |_, user| {
            let mut project = self.project.fork_replica(project::UserId::new());
            user.write_as(&mut project);
            (project, self.document, self.data)
        })
    }

    /// Takes in what the window `other` changed, as saving does once another window saved.
    ///
    /// # Panics
    /// Panics when `other` shows another project.
    pub fn take_in(&mut self, other: &Self) {
        self.project
            .merge_remote(&other.project, &self.reg)
            .expect("both windows show one project");
        self.show_project();
    }

    /// Runs what follows a change of the project past the workspace.
    fn show_project(&mut self) {
        self.view = Arc::new(
            self.project
                .create_view(&self.reg)
                .expect("modules are registered"),
        );
        self.refresh();
        self.settle();
    }

    #[must_use]
    pub const fn project(&self) -> &Project {
        &self.project
    }

    /// Lets the project take changes or stops it, as a host raises or lowers a guest, with what
    /// writes greyed like in the shell while it takes none.
    pub fn set_access(&mut self, access: project::Access) {
        self.project.set_access(access);
        let refused = self.project.write_refusal();
        self.workspace
            .set_read_only(refused.map(|why| workspace::ReadOnly {
                text: why.to_string().into(),
                short: "View only access",
            }));
        self.refresh();
    }

    /// The tools of the toolbar that take a press, their variants and what the tool search lists
    /// beside them, each by its name with what it sends.
    #[must_use]
    pub fn tools(&self) -> Vec<(String, WorkspaceMessage)> {
        let groups = self.workspace.toolbar(self.show());
        let mut found = Vec::new();
        for tool in groups.into_iter().flat_map(|group| group.tools) {
            let label = tool.label;
            let variants = tool.variants.iter().filter_map(|variant| {
                let message = variant.message()?.clone();
                Some((format!("{label}, {}", variant.label), message))
            });
            let entries = tool.search_entries.iter().filter_map(|entry| {
                let message = entry.on_press.clone()?;
                Some((format!("{label}, {}", entry.label), message))
            });
            found.extend(variants.chain(entries));
            found.extend(tool.on_press.map(|message| (label.clone(), message)));
        }
        found
    }

    #[must_use]
    pub const fn view(&self) -> &Arc<ProjectView> {
        &self.view
    }

    /// The open document's data.
    #[must_use]
    pub const fn data(&self) -> DataId {
        self.data
    }

    /// Feeds a pointer event at `at` through the view, then refreshes like the shell after it.
    fn pointer(&mut self, event: iced::mouse::Event, at: iced::Point) {
        self.ui.covers = false;
        self.event(&iced::Event::Mouse(event), at);
    }

    fn event(&mut self, event: &iced::Event, at: iced::Point) {
        let bounds = iced::Rectangle::new(iced::Point::ORIGIN, self.window);
        let cursor = iced::mouse::Cursor::Available(at);
        let cursor = if self.ui.covers {
            cursor.levitate()
        } else {
            cursor
        };
        let _ = self.viewport.update_at(event, bounds, cursor, self.now);
        self.refresh();
    }

    /// Draws a frame like the window after every message, then more until the camera stands
    /// still, each late enough to end any camera move.
    pub fn settle(&mut self) {
        while workspace_kit::export::laying() {
            std::thread::sleep(std::time::Duration::from_millis(1));
            self.refresh();
        }
        if part_workspace::laying_flat() {
            while part_workspace::laying_flat() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            self.refresh();
        }
        if let Some(held) = self.held.clone() {
            // The window lays the page out again after the frame drawn while the mesh lags.
            self.measure_dialog();
            let frame = iced::Event::Window(iced::window::Event::RedrawRequested(self.now));
            self.event(&frame, self.cursor());
            self.lay_out();
            held.land();
        }
        for _ in 0..SETTLE_FRAMES {
            self.measure_dialog();
            self.ui.covers = self.ui.covers && self.covers(self.ui.cursor);
            let frame = iced::Event::Window(iced::window::Event::RedrawRequested(self.now));
            self.event(&frame, self.cursor());
            let moving = self
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .is_some_and(|s| s.view.view_animation.is_some() || s.view.sketch_view_pending);
            if !moving {
                return;
            }
            self.wait(60_000);
        }
        panic!("the camera still moves after {SETTLE_FRAMES} frames");
    }

    /// Sends the open dialog its size once it shows, like the sensor around it on the page.
    fn measure_dialog(&mut self) {
        let shown = self.workspace.panels(self.show()).dialog.map(|dialog| {
            let chip = dialog.content.chip.is_some() && self.layout.chip.is_some();
            let resized = (self.measured != Some(dialog.key))
                .then_some(dialog.resized)
                .flatten()
                .map(|resized| resized(if chip { CHIP } else { DIALOG }));
            (dialog.key, resized)
        });
        self.measured = shown.as_ref().map(|(key, _)| *key);
        if let Some((_, Some(message))) = shown {
            let _ = self.with_workspace(|workspace, lend| workspace.update(lend, message));
            self.refresh();
        }
    }

    /// Refreshes the workspace like the shell after every message, running what its task asks.
    fn refresh(&mut self) {
        let task = self.with_workspace(WorkspaceState::refresh);
        self.run(task);
    }

    fn with_workspace<R>(&mut self, call: impl FnOnce(&mut WorkspaceState, Lend<'_>) -> R) -> R {
        let mut requests = Vec::new();
        let lend = Lend {
            path: &self.path,
            document: self.document,
            data: self.data,
            project: &mut self.project,
            view: &mut self.view,
            reg: &self.reg,
            viewport: &mut self.viewport,
            shared: &mut **self
                .shared
                .get_mut(&self.workspace.kind().module())
                .expect("every kind of an open tab has its shared state"),
            thumbnails: &self.thumbnails,
            loading: false,
            shown: true,
            layout: self.layout,
            in_place: None,
            requests: &mut requests,
            read_only: self.workspace.read_only().cloned(),
            export_stamp: None,
        };
        let result = call(&mut self.workspace, lend);
        self.notices
            .extend(requests.into_iter().filter_map(|request| match request {
                workspace::Request::Notice(says)
                | workspace::Request::Refusal(says)
                | workspace::Request::FileError(says) => Some(says),
                _ => None,
            }));
        result
    }

    fn show(&self) -> Show<'_> {
        Show {
            path: &self.path,
            document: self.document,
            data: self.data,
            project: &self.project,
            view: &self.view,
            reg: &self.reg,
            viewport: &self.viewport,
            shared: &**self
                .shared
                .get(&self.workspace.kind().module())
                .expect("every kind of an open tab has its shared state"),
            thumbnails: &self.thumbnails,
            loading: false,
            shown: true,
            layout: self.layout,
            in_place: None,
            read_only: self.workspace.read_only(),
        }
    }
}

impl Drop for WorkspaceHarness {
    fn drop(&mut self) {
        // The test may end the process next, which destroys the statics a running build uses.
        workspace_kit::background::finish();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A goal of the tool search and the controls its steps name.
#[derive(Debug)]
pub struct GoalText {
    pub title: String,
    /// The kind of document its first step starts in, `None` for either.
    pub kind: Option<Kind>,
    pub steps: usize,
    /// The names that are tools of the toolbar.
    pub tools: Vec<String>,
    /// The names listed as other controls.
    pub others: Vec<String>,
}

impl GoalText {
    fn of(goal: &crate::goals::Goal) -> Self {
        let names = goal.names().into_iter();
        let (tools, others): (Vec<_>, Vec<_>) = names.partition(|name| crate::goals::is_tool(name));
        Self {
            title: goal.title.clone(),
            kind: goal.start.kind(),
            steps: goal.step_count(),
            tools: tools.into_iter().map(String::from).collect(),
            others: others.into_iter().map(String::from).collect(),
        }
    }
}

/// The app, whose frames wait for the changes History reads, so a test finds them however busy the
/// machine is.
fn app_of_a_test(offer: bool) -> crate::App {
    let mut app = starting_app_of_a_test(offer);
    app.finish_card_reads();
    app
}

/// [`app_of_a_test`] whose projects without a current card are still to be read.
fn starting_app_of_a_test(offer: bool) -> crate::App {
    let mut app = crate::App::new(offer);
    let long = std::time::Duration::from_secs(60);
    app.history_manner.open = long;
    app.history_manner.changed = long;
    // Not what the system of whoever runs the tests asks for.
    app.motion.debug_set("full");
    app
}

/// The shell without a window, over a projects folder of its own.
///
/// Touch density is process wide, and starting a shell points `CADARA_PROJECTS_DIR` at its
/// folder, so tests that start one run one at a time: in a process each, as nextest runs them,
/// or holding a lock.
pub struct ShellHarness {
    root: PathBuf,
    app: crate::App,
    /// The model builds held back, once [`Self::hold_builds`] made them wait.
    held: Option<Arc<HeldWork>>,
    /// A message closed the window.
    closes: bool,
    /// The meshes held back, once [`Self::hold_meshes`] made them wait.
    held_meshes: Option<Arc<HeldWork>>,
    /// The window's widget tree between the events of the `ui_*` input and [`Self::page_event`].
    ui: Ui,
    /// The window's widget tree between the calls of [`Self::draw_window`].
    drawn: iced_runtime::user_interface::Cache,
}

/// What a frame of [`ShellHarness`] draws while it settles.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Draws {
    /// The view of the tab on screen gets the frame.
    Frame,
    /// It also computes what it draws.
    View,
    /// The widgets of the window get the frame too.
    Page,
}

impl ShellHarness {
    /// Clicks the window point `at` like [`Self::click_at`], in widgets that keep their state.
    pub fn ui_click(&mut self, at: iced::Point) {
        use iced::mouse::{Button, Event};
        self.ui.cursor = at;
        for event in [
            Event::CursorMoved { position: at },
            Event::ButtonPressed(Button::Left),
            Event::ButtonReleased(Button::Left),
        ] {
            self.ui_event(&iced::Event::Mouse(event));
        }
    }

    /// Presses the key `name` with `modifiers` held, like the debug driver's `key NAME shift`:
    /// into the widgets, else to the shortcuts.
    pub fn ui_key_with(&mut self, name: &str, modifiers: &[&str]) {
        for event in crate::debug_driver::key_press(name, modifiers.iter().copied()) {
            self.ui_event(&event);
        }
    }

    /// Presses the key `name` into the widgets, else to the shortcuts.
    pub fn ui_key(&mut self, name: &str) {
        self.ui_key_with(name, &[]);
    }

    /// Presses the key `name` and keeps it down for `repeats` more key presses.
    pub fn ui_hold_key(&mut self, name: &str, repeats: usize) {
        self.ui_key(name);
        for _ in 0..repeats {
            self.ui_event(&key_repeat(name));
        }
    }

    /// Draws the window once, in the widgets that keep their state, so those that react to a frame do.
    pub fn ui_frame(&mut self) {
        let now = iced::time::Instant::now();
        self.ui_event(&iced::Event::Window(iced::window::Event::RedrawRequested(
            now,
        )));
    }

    /// The controls of the window that take a press, by name and in order, each with its bounds.
    pub fn ui_pressable(&mut self) -> Vec<(String, iced::Rectangle)> {
        let mut walk = icara::focus::Walk::default();
        self.ui_operate(&mut walk);
        walk.pressable()
    }

    /// Moves the mouse to `at` over the widgets that keep their state and draws a frame there.
    pub fn ui_move(&mut self, at: iced::Point) {
        self.ui.cursor = at;
        self.ui_event(&iced::Event::Mouse(iced::mouse::Event::CursorMoved {
            position: at,
        }));
        self.ui_frame();
    }

    /// Whether a text of the window, one of an open tip too, reads `text`.
    pub fn ui_shows(&mut self, text: &str) -> bool {
        struct Find<'a>(&'a str, bool);
        impl iced::advanced::widget::Operation for Find<'_> {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }

            fn text(
                &mut self,
                _id: Option<&iced::widget::Id>,
                _bounds: iced::Rectangle,
                text: &str,
            ) {
                self.1 |= text == self.0;
            }
        }
        let mut find = Find(text, false);
        self.ui_operate(&mut find);
        find.1
    }

    /// The name of the control with the keyboard's ring.
    pub fn ui_ring(&mut self) -> Option<String> {
        self.ui_operate(&mut icara::focus::Walk::default());
        icara::focus::shown().map(|ring| ring.name)
    }

    /// Hands `event` to the widgets, then to the shell's listeners like the window.
    fn ui_event(&mut self, event: &iced::Event) {
        let mut ui = std::mem::take(&mut self.ui);
        let (messages, status) = ui.send(
            self.app.view(),
            self.app.window,
            std::slice::from_ref(event),
        );
        self.ui = ui;
        let status = status
            .first()
            .copied()
            .unwrap_or(iced::event::Status::Ignored);
        let heard = [
            crate::keys::app_event,
            crate::home::event_message,
            crate::tabs::event_message,
            crate::workspaces::event,
        ]
        .into_iter()
        .filter_map(|listener| listener(event, status));
        for message in messages.into_iter().chain(heard).collect::<Vec<_>>() {
            self.run(message);
        }
        self.frame();
    }

    fn ui_operate(&mut self, operation: &mut dyn iced::advanced::widget::Operation) {
        let mut ui = std::mem::take(&mut self.ui);
        ui.on(self.app.view(), self.app.window, |ui, renderer| {
            ui.operate(renderer, operation);
        });
        self.ui = ui;
    }

    /// Starts the shell on a fresh projects folder, like the app on its first launch.
    ///
    /// # Panics
    /// Panics when the temporary folder cannot be created.
    #[must_use]
    pub fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cadara-shell-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("the temporary folder is writable");
        std::env::set_var("CADARA_PROJECTS_DIR", &root);
        workspace_kit::export::slicer::stand_in(None);
        std::env::set_var("CADARA_SESSIONS_HERE", "1");
        Self {
            root,
            app: app_of_a_test(false),
            held: None,
            closes: false,
            held_meshes: None,
            ui: Ui::new(),
            drawn: iced_runtime::user_interface::Cache::default(),
        }
    }

    /// Starts the shell on a fresh projects folder outside a debug session, as a new user does,
    /// who is offered a lesson.
    ///
    /// # Panics
    /// Panics when the temporary folder cannot be created.
    #[must_use]
    pub fn first_launch() -> Self {
        let mut shell = Self::new();
        std::fs::remove_dir_all(&shell.root).expect("the shell's folder is there");
        std::fs::create_dir_all(&shell.root).expect("the temporary folder is writable");
        shell.app = app_of_a_test(true);
        shell
    }

    /// Starts the shell on a copy of the projects folder `projects`, as the app starts on a
    /// folder of projects saved before.
    ///
    /// # Panics
    /// Panics when the temporary folder cannot be created or `projects` cannot be copied.
    #[must_use]
    pub fn with_projects(projects: &std::path::Path) -> Self {
        let root = std::env::temp_dir().join(format!("cadara-shell-{}", uuid::Uuid::new_v4()));
        copy_folder(projects, &root);
        std::env::set_var("CADARA_PROJECTS_DIR", &root);
        workspace_kit::export::slicer::stand_in(None);
        std::env::set_var("CADARA_SESSIONS_HERE", "1");
        Self {
            root,
            app: app_of_a_test(false),
            held: None,
            closes: false,
            held_meshes: None,
            ui: Ui::new(),
            drawn: iced_runtime::user_interface::Cache::default(),
        }
    }

    /// Starts the shell on the projects folder `root` itself, which dropping it removes.
    #[must_use]
    pub fn on_projects(root: &std::path::Path) -> Self {
        std::env::set_var("CADARA_PROJECTS_DIR", root);
        workspace_kit::export::slicer::stand_in(None);
        Self {
            root: root.to_path_buf(),
            app: app_of_a_test(false),
            held: None,
            closes: false,
            held_meshes: None,
            ui: Ui::new(),
            drawn: iced_runtime::user_interface::Cache::default(),
        }
    }

    /// Makes and stores the thumbnails the shell asked for, as its worker does.
    pub fn make_thumbnails(&mut self) {
        while let Some(made) = self.app.run_thumbnail_job() {
            self.app.update_thumbnails(made);
        }
    }

    /// Whether the shell asked for a new thumbnail of `data` that is not made yet.
    #[must_use]
    pub fn renders_thumbnail(&self, data: DataId) -> bool {
        self.app.thumbnails.renders(data)
    }

    /// Lets the shell run until no build runs and the tab on screen draws what landed, like the
    /// debug driver's `wait`.
    ///
    /// # Panics
    /// Panics when something still runs after 30 s.
    pub fn settle(&mut self) {
        self.settle_but(|_| false, Draws::Frame);
    }

    /// Like [`Self::settle`], but every frame also computes what the view draws, as the window
    /// does before it renders. Only then does the view of a part edited in place run its host's
    /// chain, and with it the builds to the end the host starts with the draft.
    ///
    /// # Panics
    /// Panics when something still runs after 30 s or the view fails to compute.
    pub fn settle_drawn(&mut self) {
        self.settle_but(|_| false, Draws::View);
    }

    /// Like [`Self::settle_drawn`], but without waiting for the camera. A sketch's camera waits
    /// for the free area of the view, which only a window that lays out its panels reports.
    ///
    /// # Panics
    /// Panics when a build still runs after 30 s or the view fails to compute.
    pub fn settle_builds(&mut self) {
        self.settle_but(|running| running == "the camera animation", Draws::View);
    }

    /// Like [`Self::settle_drawn`], but every frame also goes through the window's widgets, so
    /// their sensors report what the shell lays out by. Every `page_*` call ends with it.
    ///
    /// # Panics
    /// Panics when something still runs after 30 s or the view fails to compute.
    pub fn settle_page(&mut self) {
        self.settle_but(|_| false, Draws::Page);
    }

    fn settle_but(&mut self, ignored: impl Fn(&str) -> bool, draws: Draws) {
        let start = std::time::Instant::now();
        let mut quiet = 0;
        while quiet < 3 {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(30),
                "the shell still runs {:?}",
                self.app.debug_busy()
            );
            self.run(crate::Message::ModelLanded);
            if draws == Draws::Page {
                self.page_event(&iced::Event::Window(iced::window::Event::RedrawRequested(
                    iced::time::Instant::now(),
                )));
            } else {
                self.frame();
            }
            if draws != Draws::Frame {
                if let Some(tab) = self.app.tab() {
                    tab.viewport
                        .compute_primitive()
                        .expect("the view of the tab on screen computes");
                }
            }
            // Without a GPU the Projects page draws no thumbnails, so nothing waits for them.
            let mut busy = self.app.debug_busy();
            busy.retain(|running| !running.starts_with("thumbnails") && !ignored(running));
            quiet = if busy.is_empty() {
                quiet + 1
            } else {
                std::thread::sleep(std::time::Duration::from_millis(5));
                0
            };
        }
    }

    /// Runs the debug driver's `msg NAME`: the shell's message of that name, else the
    /// workspace's on screen.
    ///
    /// # Panics
    /// Panics when neither has a message of that name.
    pub fn driver_msg(&mut self, name: &str) {
        if self.app.debug_message(name).is_some() {
            self.msg(name);
        } else {
            self.workspace_msg(name);
        }
    }

    /// Clicks the view of the tab on screen at `at`, the pointer moving 1 px between press and
    /// release as a touchpad's does, then runs what the view asks.
    ///
    /// # Panics
    /// Panics when no tab is on screen.
    pub fn click_view(&mut self, at: iced::Point) {
        self.drag_view(&[at, iced::Point::new(at.x + 1.0, at.y)]);
    }

    /// Presses the left button in the view of the tab on screen at the first of `points`, moves
    /// over the others and releases it at the last, running what the view asks.
    ///
    /// # Panics
    /// Panics when no tab is on screen or `points` is empty.
    pub fn drag_view(&mut self, points: &[iced::Point]) {
        use iced::mouse::{Button, Event};
        let moved = |position: iced::Point| (Event::CursorMoved { position }, position);
        let [first, rest @ ..] = points else {
            panic!("a drag starts somewhere");
        };
        let last = rest.last().unwrap_or(first);
        let events = [moved(*first), (Event::ButtonPressed(Button::Left), *first)]
            .into_iter()
            .chain(rest.iter().copied().map(moved))
            .chain([(Event::ButtonReleased(Button::Left), *last)]);
        for (event, cursor) in events {
            self.view_event(&iced::Event::Mouse(event), cursor);
        }
        self.frame();
    }

    /// Hands the view of the tab on screen `event` with the pointer at `cursor`, then runs what
    /// the view asks.
    ///
    /// # Panics
    /// Panics when no tab is on screen.
    pub fn view_event(&mut self, event: &iced::Event, cursor: iced::Point) {
        self.view_event_at(event, cursor, iced::time::Instant::now());
    }

    /// Hands the view `event` like [`Self::view_event`], as happened at `now`, so a gesture keeps
    /// its pace however long a debug build works on each event.
    ///
    /// # Panics
    /// Panics when no tab is on screen.
    pub fn view_event_at(
        &mut self,
        event: &iced::Event,
        cursor: iced::Point,
        now: iced::time::Instant,
    ) {
        let bounds = iced::Rectangle::with_size(self.app.window);
        let tab = self.app.tab().expect("a tab is on screen");
        let changed =
            tab.viewport
                .update_at(event, bounds, iced::mouse::Cursor::Available(cursor), now);
        if changed {
            self.run(crate::Message::ViewportChanged);
        }
    }

    /// Why the workspace on screen greys Undo and Redo, `None` where it gives no reason.
    ///
    /// # Panics
    /// Panics when no tab is on screen.
    #[must_use]
    pub fn undo_tips(&self) -> [Option<String>; 2] {
        let (workspace, show) = self.app.shown_workspace().expect("a tab is on screen");
        let history = workspace.history(show);
        [history.undo_tip, history.redo_tip].map(|tip| tip.map(Into::into))
    }

    /// Why Export of the tab on screen is off, `None` when it is on.
    ///
    /// # Panics
    /// Panics when no tab is on screen.
    #[must_use]
    pub fn export_tip(&self) -> Option<&'static str> {
        let (workspace, show) = self.app.shown_workspace().expect("a tab is on screen");
        workspace.history(show).export_tip
    }

    /// Pinches the view of the tab on screen by `magnification` on the touchpad, as macOS reports it.
    pub fn pinch(&mut self, magnification: f32) {
        self.app.pinch(magnification);
        self.run(crate::Message::ViewportChanged);
        self.frame();
    }

    /// Hands the view of the tab on screen the mouse `event` like [`Self::view_event`].
    ///
    /// # Panics
    /// Panics when no tab is on screen.
    pub fn view_pointer(&mut self, event: iced::mouse::Event, at: iced::Point) {
        self.view_event(&iced::Event::Mouse(event), at);
    }

    /// Where the point `x`, `y` in millimeters of the sketch being edited lies in the window.
    ///
    /// # Panics
    /// Panics when no sketch is being edited or the point lies behind the camera.
    #[must_use]
    pub fn sketch_on_screen(&self, x: f64, y: f64) -> iced::Point {
        let viewport = &self.app.tab().expect("a tab is on screen").viewport;
        crate::debug_driver::sketch_world(viewport, Point2D::new(x, y))
            .and_then(|world| crate::debug_driver::on_screen(viewport, world))
            .unwrap_or_else(|e| panic!("sketch point {x} {y}: {e}"))
    }

    /// Turns the wheel over the view of the tab on screen at `at` by `notches`, which zooms in
    /// for a positive number.
    ///
    /// # Panics
    /// Panics when no tab is on screen.
    pub fn wheel_view(&mut self, at: iced::Point, notches: f32) {
        use iced::mouse::{Event, ScrollDelta};
        let bounds = iced::Rectangle::with_size(self.app.window);
        let delta = ScrollDelta::Lines { x: 0.0, y: notches };
        for event in [
            Event::CursorMoved { position: at },
            Event::WheelScrolled { delta },
        ] {
            let changed = self
                .app
                .tab()
                .expect("a tab is on screen")
                .viewport
                .update_at(
                    &iced::Event::Mouse(event),
                    bounds,
                    iced::mouse::Cursor::Available(at),
                    iced::time::Instant::now(),
                );
            if changed {
                self.run(crate::Message::ViewportChanged);
            }
        }
        self.frame();
    }

    /// Where the camera of the tab on screen shows the world point `at` in millimeters.
    ///
    /// # Panics
    /// Panics when no tab is on screen or the point lies behind the camera.
    #[must_use]
    pub fn on_screen(&self, at: [f64; 3]) -> iced::Point {
        let tab = self.app.tab().expect("a tab is on screen");
        crate::debug_driver::on_screen(&tab.viewport, at)
            .unwrap_or_else(|e| panic!("where {at:?}: {e}"))
    }

    /// The height along Z of what the view of the tab on screen draws of its own model: its
    /// shape with what an open draft adds. `None` before the view has a model.
    #[must_use]
    pub fn drawn_height(&self) -> Option<f64> {
        let state = self
            .app
            .tab()?
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?;
        let model = &state.view.model.as_ref()?.0;
        let added = model.preview.iter().flat_map(|preview| &preview.added);
        let (low, high) = std::iter::once(&model.shape)
            .chain(added)
            .filter_map(occara::shape::Shape::bounding_box)
            .fold((f64::MAX, f64::MIN), |(low, high), (min, max)| {
                (low.min(min[2]), high.max(max[2]))
            });
        (low <= high).then_some(high - low)
    }

    /// The part of the window the scene of the tab on screen fills, `None` before the view has one.
    #[must_use]
    pub fn scene_on_screen(&self) -> Option<iced::Rectangle> {
        let state = self
            .app
            .tab()?
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?;
        let (min, max) = state.view.scene_bounds?;
        let corners: Vec<glam::Vec3> = (0..8)
            .map(|i| {
                glam::Vec3::select(
                    glam::BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0),
                    max,
                    min,
                )
            })
            .collect();
        let window = iced::Rectangle::with_size(self.app.window);
        state.view.camera.screen_box(&corners, window)
    }

    /// The mesh the view of the tab on screen draws. `None` without a tab.
    ///
    /// # Panics
    /// Panics when the view fails to compute.
    #[must_use]
    pub fn drawn_mesh(&self) -> Option<Arc<model_mesh::rich_mesh::RichMesh>> {
        let drawn = self
            .app
            .tab()?
            .viewport
            .compute_primitive()
            .expect("the view of the tab on screen computes");
        (drawn as Box<dyn Any>)
            .downcast::<modeling_workspace::viewport::RenderPrimitive>()
            .ok()
            .map(|drawn| drawn.overlays.mesh)
    }

    /// Lets `time` pass for the tabs off screen, without waiting for it.
    pub fn hidden_for(&mut self, time: std::time::Duration) {
        self.app
            .let_hidden_scenes_go(iced::time::Instant::now() + time);
    }

    /// The instance the tab on screen edits in place, with its assembly.
    #[must_use]
    pub fn in_place(&self) -> Option<workspace::InPlace> {
        self.app.tab()?.in_place()
    }

    /// The data the tab on screen edits, the part while it edits one in place.
    #[must_use]
    pub fn tab_data(&self) -> Option<DataId> {
        self.app.tab().map(|tab| tab.data)
    }

    /// The camera of the view of the tab on screen.
    #[must_use]
    pub fn camera(&self) -> Option<Camera> {
        self.app
            .tab()?
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|state| state.view.camera.clone())
    }

    /// The project the tab on screen shows, else the one on the Projects page, as it stands.
    #[must_use]
    pub fn project_view(&self) -> Option<std::sync::Arc<project::ProjectView>> {
        let tab = self.app.tab().map(|tab| tab.path.as_path());
        let path = tab.or_else(|| self.app.home_view.project_path())?;
        self.app.project_view_of(path).cloned()
    }

    /// The view the tab draws, including the preview of a revision or a merge.
    #[must_use]
    pub fn shown_view(&self) -> Option<std::sync::Weak<project::ProjectView>> {
        self.app
            .shown_workspace()
            .map(|(_, show)| Arc::downgrade(show.view))
    }

    /// The project as the view of the tab on screen shows it, in History an earlier state or that of
    /// a review.
    #[must_use]
    pub fn view_on_screen(&self) -> std::sync::Arc<project::ProjectView> {
        std::sync::Arc::clone(self.app.shown_view())
    }

    /// Imports the `.hinagata` archive `file` as a new project, without the picker.
    pub fn import_archive(&mut self, file: &std::path::Path) {
        self.app.read_archive(file.to_path_buf());
        self.frame();
    }

    /// Opens `data` of the project of the tab on screen in its own tab, or shows that tab.
    ///
    /// # Panics
    /// Panics when no tab is on screen or no document holds `data`.
    pub fn open_data(&mut self, data: DataId) {
        let path = self.app.tab().expect("a tab is on screen").path.clone();
        let document = self
            .app
            .project_view_of(&path)
            .and_then(|view| view.owner_of(data))
            .expect("a document holds the data");
        self.app.open_data(&path, document, data);
        self.frame();
    }

    /// Imports the STEP `file` into the document on screen, without the picker.
    pub fn import_into(&mut self, file: &std::path::Path) {
        self.app.debug_import_into(file);
        self.frame();
    }

    /// Reads the STEP `file` as the new file of the Assembly on screen, without the picker.
    pub fn replace_assembly(&mut self, file: &std::path::Path) {
        self.app.debug_replace_file(file);
        self.frame();
    }

    /// The shell's notice, as the tab on screen shows it.
    #[must_use]
    pub fn notice(&self) -> Option<String> {
        self.app
            .shell_notice
            .as_ref()
            .filter(|(_, _, tab)| *tab == self.app.tab().map(crate::tabs::Tab::shown))
            .map(|(text, _, _)| text.clone())
    }

    /// Why the tab on screen only reads, `None` while it may write.
    #[must_use]
    pub fn reads_only(&self) -> Option<String> {
        self.app.read_only().map(|why| why.text.to_string())
    }

    /// The text of the delete confirm on the Projects page, `None` while none is open.
    #[must_use]
    pub fn delete_question(&self) -> Option<String> {
        let mut texts = Vec::new();
        let dialog = self.app.delete_dialog()?;
        let mut renderer = headless_renderer();
        let mut ui = iced_runtime::UserInterface::build(
            dialog,
            self.app.window,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        ui.operate(&renderer, &mut Texts(&mut texts));
        texts.into_iter().find(|text| text.starts_with("Delete "))
    }

    /// Applies `change` to the assembly `assembly` of the project on screen outside its tab,
    /// as another person's change arrives, then runs what follows it.
    ///
    /// # Panics
    /// Panics when no tab is on screen or the change does not apply.
    pub fn change_assembly(
        &mut self,
        assembly: DataId,
        change: assembly_module::assembly::AssemblyTransaction,
    ) {
        self.change_project(|view, cb| {
            view.open_data_by_id::<assembly_module::AssemblyModule>(assembly)
                .expect("the project holds the assembly")
                .apply_persistent(change, cb);
        });
    }

    /// Applies what `change` adds to the project on screen outside its tab, as another person's
    /// change arrives, then runs what follows it.
    ///
    /// # Panics
    /// Panics when no tab is on screen or the change does not apply.
    pub fn change_project(
        &mut self,
        change: impl FnOnce(&project::ProjectView, &mut project::ChangeBuilder),
    ) {
        let path = self.app.tab().expect("a tab is on screen").path.clone();
        self.app
            .edit_project(&path, None, |view, cb| {
                change(view, cb);
                Ok::<(), std::convert::Infallible>(())
            })
            .expect("the change applies");
        self.run(crate::Message::Poll);
        self.frame();
    }

    /// Closes the window like its close button, writing pending changes and kept drafts.
    pub fn quit(&mut self) {
        let _ = self.app.close_window(iced::window::Id::unique());
    }

    /// Copies the project folder `folder` into Personal as `name`, starts the shell again and
    /// shows its project page.
    ///
    /// # Panics
    /// Panics when the folder can not be copied.
    pub fn add_project_folder(&mut self, folder: &std::path::Path, name: &str) {
        let to = storage::layout::collection_dir(&self.root, storage::layout::PERSONAL).join(name);
        copy_folder(folder, &to);
        self.restart();
        let index = self
            .app
            .home_listing
            .projects
            .iter()
            .position(|p| p.path == to)
            .expect("the shell lists the copied project");
        self.msg(&format!("openproject:{index}"));
    }

    /// Imports the STEP file `file` into the project the Projects page shows, like the debug
    /// driver's `msg importstep:FILE`, then draws a frame.
    pub fn import_step(&mut self, file: &std::path::Path) {
        self.app.debug_import_step(file);
        self.frame();
    }

    /// The project folder of the project `name` in Personal.
    #[must_use]
    pub fn personal_project_folder(&self, name: &str) -> PathBuf {
        storage::layout::collection_dir(&self.root, storage::layout::PERSONAL).join(name)
    }

    /// The line `dump` logs for the selected row of the Projects page or the document on screen.
    #[must_use]
    pub fn document_dump(&self) -> String {
        self.app.document_dump().unwrap_or_default()
    }

    /// What the dialog of Copy to project says, `None` while it is closed.
    #[must_use]
    pub fn copy_dialog(&self) -> Option<String> {
        self.app.copy_dialog_dump()
    }

    /// What the window says at the bottom: the error banner, else the notice of the page or of
    /// the tab on screen.
    #[must_use]
    pub fn shown_notice(&self) -> Option<String> {
        if let Some((error, false, _)) = &self.app.file_error {
            return Some(error.clone());
        }
        if self.app.active_tab == crate::home::ActiveTab::Projects {
            return self.app.page_notice_text().map(str::to_owned);
        }
        self.app
            .shell_notice
            .as_ref()
            .filter(|(_, _, tab)| *tab == self.app.tab().map(crate::tabs::Tab::shown))
            .map(|(text, _, _)| text.clone())
    }

    /// Deletes the `n`-th document of the shown project, counted as `msg opendoc:<n>` counts,
    /// the way a peer's deletion arrives: the page keeps its selection and open menu.
    pub fn delete_behind(&mut self, n: usize) {
        let document = self
            .app
            .debug_document(&n.to_string())
            .expect("the shown project has that many documents");
        let path = self
            .app
            .home_view
            .project_path()
            .expect("a project is shown")
            .to_path_buf();
        let _ = self.app.edit_project(&path, None, |view, cb| {
            if let Some(document) = view.open_document(document) {
                document.delete(cb);
            }
            Ok::<(), std::convert::Infallible>(())
        });
    }

    /// Lets autosave see the changes, waits until they settle and lets it write them, as the
    /// app does on its timer, then draws a frame.
    pub fn autosave(&mut self) {
        self.app.poll_autosave();
        std::thread::sleep(storage::files::Autosave::QUIET * 2);
        self.app.poll_autosave();
        self.frame();
    }

    /// Whether the document `name` of the project of the tab on screen, else of the Projects
    /// page, has a thumbnail to show.
    ///
    /// # Panics
    /// Panics when that project holds no document `name`.
    #[must_use]
    pub fn has_thumbnail(&self, name: &str) -> bool {
        let path = self
            .app
            .tab()
            .map(|tab| tab.path.clone())
            .or_else(|| self.app.home_view.project_path().map(PathBuf::from))
            .expect("a project is open");
        let view = self
            .app
            .project_view_of(&path)
            .expect("the project is open");
        let document = view
            .documents()
            .find(|d| d.name() == name)
            .unwrap_or_else(|| panic!("the project holds no document `{name}`"));
        (self.app.thumbnails.handle(&path, document.primary())).is_some()
    }

    /// The project the Projects page shows.
    ///
    /// # Panics
    /// Panics when the page shows no open project.
    #[must_use]
    pub fn page_view(&self) -> Arc<project::ProjectView> {
        let path = self.app.home_view.project_path();
        let path = path.expect("a project is shown");
        let view = self.app.project_view_of(path);
        Arc::clone(view.expect("the shown project is open"))
    }

    /// How many tabs the tab bar holds.
    #[must_use]
    pub const fn tab_count(&self) -> usize {
        self.app.tabs.len()
    }

    /// The names of the documents of the project the Projects page shows, sorted.
    ///
    /// # Panics
    /// Panics when the page shows no open project.
    #[must_use]
    pub fn document_names(&self) -> Vec<String> {
        let path = self
            .app
            .home_view
            .project_path()
            .expect("a project is shown");
        let (_, view) = self
            .app
            .project_of(path)
            .expect("the shown project is open");
        let mut names: Vec<String> = view.documents().map(|d| d.name().to_string()).collect();
        names.sort();
        names
    }

    /// Runs the next job of a render worker, `true` when it rendered a thumbnail and `false` when
    /// it prepared one.
    ///
    /// # Panics
    /// Panics when no job waits.
    pub fn run_thumbnail_job(&mut self) -> bool {
        let event = self.next_thumbnail_event().expect("a job waits");
        matches!(event, crate::thumbnails::Event::Rendered(..))
    }

    /// Runs the next job of a render worker and hands the shell what it reports, `None` when none
    /// waits.
    fn next_thumbnail_event(&mut self) -> Option<crate::thumbnails::Event> {
        self.app.renew_thumbnails();
        let event = self.app.run_thumbnail_job()?;
        let _ = self.app.update(crate::Message::Thumbnails(event.clone()));
        Some(event)
    }

    /// Renders the thumbnail that is next and returns the folder of its project and its data.
    fn render_next(&mut self) -> Option<(PathBuf, DataId)> {
        loop {
            if let crate::thumbnails::Event::Rendered(path, data, ..) =
                self.next_thumbnail_event()?
            {
                return Some((path, data));
            }
        }
    }

    /// Renders the thumbnail that is next, as [`Self::render_thumbnails`] does, and returns the
    /// folder of its project in the projects folder. `None` when none is left to render.
    pub fn render_next_thumbnail(&mut self) -> Option<PathBuf> {
        let (path, _) = self.render_next()?;
        Some(path.strip_prefix(&self.root).unwrap_or(&path).to_path_buf())
    }

    /// Renders the thumbnail that is next, as [`Self::render_next_thumbnail`] does, and returns
    /// the name of its document. `None` when none is left to render.
    pub fn render_next_document(&mut self) -> Option<String> {
        let (path, data) = self.render_next()?;
        let view = self.app.project_view_of(&path)?;
        let document = view.open_document(view.owner_of(data)?)?;
        Some(document.name().into_owned())
    }

    /// Orders thumbnails as the app in the browser does, the parts of an assembly before it.
    pub const fn build_parts_first(&mut self) {
        self.app.build_parts_first();
    }

    /// How many times the shell asked for a render of a thumbnail so far, also of one that waits.
    #[must_use]
    pub const fn thumbnails_asked_for(&self) -> usize {
        self.app.thumbnails.asked_for
    }

    /// Whether a render worker that is free takes the next thumbnail, or leaves the machine to
    /// what the user waits for.
    #[must_use]
    pub fn starts_thumbnails(&self) -> bool {
        !self.app.user_waits()
    }

    /// Shows the page of the folder `name` of the project on the Projects page.
    ///
    /// # Panics
    /// Panics when no project is shown there or `name` can't name a folder.
    pub fn show_folder(&mut self, name: &str) {
        let project = self.app.home_view.project_path();
        self.app.navigate(crate::home::HomeView::Project {
            path: project.expect("a project is shown").to_path_buf(),
            folder: Some(
                project::Path::try_from(format!("/{name}")).expect("the name fits a folder"),
            ),
        });
        self.frame();
    }

    /// Turns the mouse wheel by `lines` over the middle of the window, then draws what it shows
    /// and runs what its widgets report of that.
    pub fn draw_scrolled(&mut self, lines: f32) {
        use iced::mouse::{Event, ScrollDelta};
        let window = self.app.window;
        let middle = iced::Point::new(window.width / 2.0, window.height / 2.0);
        let mut renderer = headless_renderer();
        let mut messages = Vec::new();
        {
            let mut ui = iced_runtime::UserInterface::build(
                self.app.view(),
                window,
                iced_runtime::user_interface::Cache::default(),
                &mut renderer,
            );
            let _ = ui.update(
                &[
                    iced::Event::Mouse(Event::WheelScrolled {
                        delta: ScrollDelta::Lines { x: 0.0, y: lines },
                    }),
                    iced::Event::Window(iced::window::Event::RedrawRequested(
                        iced::time::Instant::now(),
                    )),
                ],
                iced::mouse::Cursor::Available(middle),
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
        }
        for message in messages {
            self.run(message);
        }
        self.frame();
    }

    /// The pixels of the thumbnail the shell holds for `document` of the project in the folder
    /// `project`.
    ///
    /// # Panics
    /// Panics when the projects folder holds no such project or document.
    #[must_use]
    pub fn project_thumbnail(&self, project: &str, document: &str) -> Option<Vec<u8>> {
        let path = self.root.join(project);
        let card = self.app.home_listing.project(&path).expect("it is listed");
        let document = card
            .documents
            .shown()
            .iter()
            .find(|entry| entry.name == document)
            .expect("the project holds the document");
        match self.app.thumbnails.handle(&path, document.primary)? {
            iced::widget::image::Handle::Rgba { pixels, .. } => Some(pixels.to_vec()),
            _ => None,
        }
    }

    /// Quits the shell and starts it again on the same projects folder.
    pub fn restart(&mut self) {
        self.restart_with(app_of_a_test(false));
    }

    fn restart_with(&mut self, app: crate::App) {
        self.app = app;
        self.ui = Ui::new();
        self.drawn = iced_runtime::user_interface::Cache::default();
    }

    /// Starts the shell again up to its first frame, when the projects without a current card are
    /// still to be read.
    pub fn restart_unread(&mut self) {
        self.restart_with(starting_app_of_a_test(false));
    }

    /// [`Self::restart_unread`] with one project read per frame ([`Self::card_frame`]), as in the
    /// browser.
    pub fn restart_unread_by_frame(&mut self) {
        self.restart_unread();
        self.app.card_reads.read_by_frame();
    }

    /// Draws the next frame while the projects without a current card are read by frames.
    pub fn card_frame(&mut self) {
        self.run(crate::Message::ReadCard);
    }

    /// The projects in the order of their list, each with how many documents its card shows and
    /// whether it is still to be read.
    #[must_use]
    pub fn listed_cards(&self) -> Vec<(String, usize, bool)> {
        let cards = self.app.home_listing.projects.iter();
        cards
            .map(|card| {
                (
                    card.name.clone(),
                    card.documents.shown().len(),
                    card.waits(),
                )
            })
            .collect()
    }

    /// Starts the shell again on the same projects folder outside a debug session, as the user
    /// starts the app.
    pub fn launch(&mut self) {
        self.app = app_of_a_test(true);
        self.ui = Ui::new();
        self.drawn = iced_runtime::user_interface::Cache::default();
    }

    /// Lets the shell open projects holding data of `M`, until it starts again.
    pub fn register<M: module::Module>(&mut self) {
        self.app.reg.register::<M>();
    }

    /// A second window of the app, started on the same projects folder.
    #[must_use]
    pub fn another_window(&self) -> Self {
        Self {
            root: self.root.clone(),
            app: app_of_a_test(false),
            held: None,
            closes: false,
            held_meshes: None,
            ui: Ui::new(),
            drawn: iced_runtime::user_interface::Cache::default(),
        }
    }

    /// Writes the project of the `.hinagata` archive `archive` into the project folder `name` of
    /// the projects folder and starts the shell again, so it lists it.
    ///
    /// # Panics
    /// Panics when the archive does not read or the folder is not writable.
    pub fn add_project(&mut self, name: &str, archive: &[u8]) {
        let archive = storage::files::unarchive_project(archive).expect("the archive reads");
        let folder = self.root.join(name);
        std::fs::create_dir_all(&folder).expect("the projects folder is writable");
        std::fs::write(storage::layout::log_path(&folder), archive.project_file)
            .expect("the project folder is writable");
        self.restart();
    }

    /// Presses the key `name` with Ctrl/Cmd and Shift where no widget takes it, for the shortcuts
    /// of the tab bar.
    pub fn tab_bar_key(&mut self, name: &str) {
        let command = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        for event in crate::debug_driver::key_press(name, [command, "shift"].into_iter()) {
            if let Some(message) = crate::tabs::event_message(&event, iced::event::Status::Ignored)
            {
                self.run(message);
            }
            self.event(&event);
        }
    }

    /// Starts dragging the zero-based tab and presses Esc before crossing another tab.
    pub fn cancel_drag_on_tab(&mut self, index: usize) {
        use crate::tabs::TabMessage;
        self.run(crate::Message::Tab(TabMessage::Press(index)));
        self.run(crate::Message::Tab(TabMessage::CancelDrag));
    }

    /// The names of the document tabs in their order.
    #[must_use]
    pub fn tab_names(&self) -> Vec<String> {
        let tabs = self.app.tabs.iter();
        tabs.map(|tab| self.app.tab_name(tab)).collect()
    }

    /// The name of the document tab on screen, `None` on the Projects page.
    #[must_use]
    pub fn shown_tab(&self) -> Option<String> {
        let shown = self.app.active_tab == crate::home::ActiveTab::Document;
        shown
            .then(|| self.app.tab())
            .flatten()
            .map(|tab| self.app.tab_name(tab))
    }

    /// Makes the model builds of the documents opened from now on in the project on screen,
    /// which needs one open already, wait for [`Self::land_builds`]. The first build of each
    /// data runs at once, as no other model can stand in.
    pub fn hold_builds(&mut self) {
        self.hold(HeldWork::default());
    }

    /// Like [`Self::hold_builds`], but the first build of each data waits too, as in the app
    /// when it takes longer than a moment.
    pub fn hold_first_builds(&mut self) {
        self.hold(HeldWork {
            first_away: true,
            ..HeldWork::default()
        });
    }

    fn hold(&mut self, held: HeldWork) {
        let held = Arc::new(held);
        self.app.model_cache = Arc::new(model_cache::ModelCache::in_background(
            modules::kinds(),
            held.clone(),
        ));
        self.held = Some(held);
    }

    /// Makes the meshes of the tab on screen wait from now on until [`Self::land_meshes`].
    ///
    /// # Panics
    /// Panics when no tab is on screen.
    pub fn hold_meshes(&mut self) {
        let held = Arc::new(HeldWork::default());
        let tab = self.app.tab().expect("a tab is on screen");
        tab.viewport.state.set_spawner(held.clone());
        self.held_meshes = Some(held);
    }

    /// Lets the shell run until no build runs, while the view waits for a mesh
    /// [`Self::hold_meshes`] holds back.
    ///
    /// # Panics
    /// Panics when a build still runs after 30 s.
    pub fn settle_undrawn(&mut self) {
        self.settle_but(
            |running| running == crate::debug_commands::VIEW_WAITS,
            Draws::Frame,
        );
    }

    /// Makes the meshes held back since [`Self::hold_meshes`] and draws them.
    pub fn land_meshes(&mut self) {
        while self.held_meshes.as_ref().is_some_and(|held| held.land()) {
            self.settle_undrawn();
        }
        self.settle();
    }

    /// Runs the builds held back since [`Self::hold_builds`] and those the view asks for once
    /// they landed, then draws until it shows what they made.
    pub fn land_builds(&mut self) {
        self.settle_view();
        while self.held.as_ref().is_some_and(|held| held.land()) {
            self.settle_view();
        }
    }

    /// Runs the build held back the longest since [`Self::hold_builds`], then draws like
    /// [`Self::settle_view`]. `false` when none was.
    pub fn land_next_build(&mut self) -> bool {
        let landed = self.held.as_ref().is_some_and(|held| held.land_next());
        self.run(crate::Message::ModelLanded);
        self.settle_view();
        landed
    }

    /// Draws frames until the view waits for no mesh, also while [`Self::hold_builds`] holds
    /// builds back, which [`Self::settle`] would wait for.
    ///
    /// # Panics
    /// Panics when a mesh takes longer than 30 s.
    pub fn settle_view(&mut self) {
        let start = std::time::Instant::now();
        loop {
            let _ = self.app.update(crate::Message::Poll);
            self.frame();
            let _ = self.app.update(crate::Message::Poll);
            let pending = self
                .app
                .tab()
                .is_some_and(|tab| tab.viewport.state.pending());
            if !pending {
                return;
            }
            assert!(start.elapsed().as_secs() < 30, "the view still waits");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The cache a call of an assistant builds on when `assistant`, else that of an opened project.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn new_cache(&self, assistant: bool) -> Arc<model_cache::ModelCache> {
        if assistant {
            self.app.builds.assistant_cache()
        } else {
            self.app.builds.model_cache()
        }
    }

    /// Closes the window as its close button does, writing what autosave holds first, `false`
    /// when it stays open.
    pub fn close_window(&mut self) -> bool {
        self.app.close_window(iced::window::Id::unique()).units() > 0
    }

    /// Closes the file banner as its button does.
    pub fn dismiss_file_banner(&mut self) {
        self.app
            .update_files(&crate::project_io::FileMessage::DismissFileError);
    }

    /// Runs the build held back, calling `between` once its first model landed and before it goes
    /// on with the newest state asked for meanwhile.
    ///
    /// # Panics
    /// Panics when no build is held back or it panics.
    pub fn land_first_build(&mut self, between: impl FnOnce(&mut Self)) {
        let held = Arc::clone(self.held.as_ref().expect("builds are held back"));
        let landing = Arc::new(std::sync::Barrier::new(2));
        *held.landing.lock().expect("no landing panics") = Some(Arc::clone(&landing));
        let build = std::thread::spawn(move || held.land());
        landing.wait();
        between(self);
        landing.wait();
        assert!(build.join().expect("the build lands"), "a build was held");
    }

    /// What an export of the document on screen carries in its file name, `None` in the present.
    #[must_use]
    pub fn export_stamp(&self) -> Option<String> {
        self.app.export_stamp()
    }

    /// How many builds are held back since [`Self::hold_builds`].
    #[must_use]
    pub fn builds_held(&self) -> usize {
        self.held.as_ref().map_or(0, |held| {
            held.work.lock().expect("no held work panics").len()
        })
    }

    /// Runs the builds held back and tells the shell they landed, without drawing a frame.
    pub fn land_undrawn(&mut self) {
        if let Some(held) = &self.held {
            held.land();
        }
        self.run(crate::Message::ModelLanded);
    }

    /// The folders of the project whose page shows, by path, and whether a document inside each
    /// keeps an open draft, which its collapsed row marks.
    #[must_use]
    pub fn folders(&self) -> Vec<(String, bool)> {
        let Some(path) = self.app.home_view.project_path() else {
            return Vec::new();
        };
        let view = self.app.project_view_of(path).expect("the page shows it");
        view.folders()
            .iter()
            .map(|f| (f.to_string(), self.app.folder_keeps_draft(path, f)))
            .collect()
    }

    /// Whether the side panels show, on Compact and Phone as the open drawer.
    #[must_use]
    pub fn panels_shown(&self) -> bool {
        self.app.panels_shown()
    }

    /// The text of the file banner while it shows.
    #[must_use]
    pub fn file_banner(&self) -> Option<&str> {
        self.app
            .file_error
            .as_ref()
            .filter(|(_, dismissed, _)| !dismissed)
            .map(|(text, _, _)| text.as_str())
    }

    /// Whether the last save failed, which the page reads when the web app stops.
    #[must_use]
    pub const fn saving_fails(&self) -> bool {
        self.app.saving_fails
    }

    /// Has a web worker of the page not start, as when the browser refuses it.
    pub fn refuse_worker(&mut self) {
        self.app.note_missing_worker();
        self.poll();
    }

    /// Closes the file banner as its close button does.
    pub fn close_banner(&mut self) {
        self.run(crate::Message::File(
            crate::project_io::FileMessage::DismissFileError,
        ));
    }

    /// The projects folder the shell started on.
    #[must_use]
    pub fn projects_dir(&self) -> &std::path::Path {
        &self.root
    }

    /// The documents of the shown project by name, each with whether its thumbnail is what it
    /// builds to.
    ///
    /// # Panics
    /// Panics when the shell shows no project.
    #[must_use]
    pub fn thumbnails(&self) -> std::collections::BTreeMap<String, bool> {
        use crate::thumbnails::{render, Rendered};
        use iced::widget::image::Handle;
        let path = self.app.home_view.project_path().expect("a project shows");
        let view = self.app.project_view_of(path).expect("the project is open");
        let cache = std::sync::Arc::new(model_cache::ModelCache::new(modules::kinds()));
        view.documents()
            .map(|document| {
                let shown = match self.app.thumbnails.handle(path, document.primary()) {
                    Some(Handle::Rgba { pixels, .. }) => Some(pixels.to_vec()),
                    _ => None,
                };
                let built = match render(&cache, view, document.primary()) {
                    Rendered::Image(pixels) => Some(pixels),
                    Rendered::Empty | Rendered::Failed => None,
                };
                (document.name().into_owned(), shown == built)
            })
            .collect()
    }

    /// The thumbnail pixels of the data of the tab on screen, drawn as the shell's worker does,
    /// `None` when it renders nothing.
    ///
    /// # Panics
    /// Panics when no tab is on screen.
    #[must_use]
    pub fn tab_thumbnail(&self) -> Option<Vec<u8>> {
        let tab = self.app.tab().expect("a tab is on screen");
        let view = self.app.project_view_of(&tab.path)?;
        let cache = self.app.model_cache_of(&tab.path)?;
        match crate::thumbnails::render(cache, view, tab.data) {
            crate::thumbnails::Rendered::Image(pixels) => Some(pixels),
            _ => None,
        }
    }

    /// Whether the shell has a thumbnail of `data`, rather than showing the icon of its kind.
    #[must_use]
    pub fn has_thumbnail_of(&self, data: DataId) -> bool {
        self.app
            .project_path()
            .is_some_and(|path| self.app.thumbnails.handle(path, data).is_some())
    }

    /// Draws every thumbnail the shell asked for, as its worker does in a window, and returns
    /// whose they are.
    pub fn draw_thumbnails(&mut self) -> Vec<DataId> {
        self.app.draw_waiting_thumbnails()
    }

    /// Hands the shell `event` as the window does when no widget takes it, to its shortcuts and
    /// the Projects tab's keys, then draws a frame.
    pub fn event(&mut self, event: &iced::Event) {
        for listener in [crate::keys::app_event, crate::home::event_message] {
            if let Some(message) = listener(event, iced::event::Status::Ignored) {
                let _ = self.app.update(message);
            }
        }
        self.frame();
    }

    /// A screen reader asks for the window.
    #[cfg(target_os = "linux")]
    pub fn ask_as_reader(&mut self) {
        self.run(crate::Message::Reader(crate::reader::ReaderMessage::Asked));
    }

    /// What a screen reader is told of the window after a frame, only the window itself until one
    /// asked.
    #[cfg(target_os = "linux")]
    pub fn told(&mut self) -> accesskit::TreeUpdate {
        // The second frame shows what the messages of the first changed.
        for _ in 0..2 {
            self.ui_event(&iced::Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            )));
        }
        self.app.reader.told()
    }

    /// Gives the control a screen reader knows as `id` the ring and with `press` presses it.
    #[cfg(target_os = "linux")]
    pub fn act(&mut self, id: accesskit::NodeId, press: bool) {
        let act = crate::reader::ReaderMessage::Act { id: id.0, press };
        self.run(crate::Message::Reader(act));
        self.ui_event(&iced::Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        )));
    }

    /// Draws a frame of the tab on screen, like the window after every message.
    fn frame(&self) {
        use iced::widget::shader::Program;
        let Some(tab) = self.app.tab() else {
            return;
        };
        let frame = iced::Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        ));
        tab.viewport.program(()).update(
            &mut (),
            &frame,
            iced::Rectangle::with_size(self.app.window),
            iced::mouse::Cursor::Unavailable,
        );
    }

    /// Draws the window without input until a frame sends no message, whether it gets there within
    /// 50 frames. They lie at least 16 ms apart, so a camera glide ends in them however fast they draw.
    pub fn comes_to_rest(&mut self) -> bool {
        self.draw_frames(
            self.app.window,
            50,
            iced_runtime::user_interface::Cache::default(),
        )
        .is_some()
    }

    /// Runs `msg NAME` between two waits as in [`Self::comes_to_rest`] in the same window, where
    /// the dialog on screen does not count as opened anew.
    pub fn msg_at_rest(&mut self, name: &str) -> bool {
        let Some(cache) = self.draw_frames(
            self.app.window,
            50,
            iced_runtime::user_interface::Cache::default(),
        ) else {
            return false;
        };
        self.msg(name);
        self.draw_frames(self.app.window, 50, cache).is_some()
    }

    /// Resizes the window to `width` by `height` in the order iced does: the widgets draw up to
    /// three frames in the new size before the shell hears of it. Then draws until the camera
    /// stands.
    pub fn turn(&mut self, width: f32, height: f32) {
        let size = iced::Size::new(width, height);
        self.draw_frames(size, 3, iced_runtime::user_interface::Cache::default());
        self.run(crate::Message::WindowResized(size));
        self.draw_frames(size, 50, iced_runtime::user_interface::Cache::default());
        self.settle();
    }

    /// Draws the window kept in `cache` at `size` without input until a frame sends no message,
    /// `None` when it does not get there within `most` frames.
    fn draw_frames(
        &mut self,
        size: iced::Size,
        most: usize,
        mut cache: iced_runtime::user_interface::Cache,
    ) -> Option<iced_runtime::user_interface::Cache> {
        let mut renderer = headless_renderer();
        let mut now = iced::time::Instant::now();
        for _ in 0..most {
            let mut messages = Vec::new();
            let mut ui =
                iced_runtime::UserInterface::build(self.app.view(), size, cache, &mut renderer);
            now = (now + std::time::Duration::from_millis(16)).max(iced::time::Instant::now());
            let frame = iced::window::Event::RedrawRequested(now);
            let _ = ui.update(
                &[iced::Event::Window(frame)],
                iced::mouse::Cursor::Unavailable,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            cache = ui.into_cache();
            if messages.is_empty() {
                return Some(cache);
            }
            for message in messages {
                self.run(message);
            }
        }
        None
    }

    /// Taps the window at `at` with two fingers, runs the messages that sends, then draws a frame.
    pub fn tap_with_two_fingers_at(&mut self, at: iced::Point) {
        use iced::touch::{Event, Finger};
        let fingers = [
            (Finger(1), at),
            (Finger(2), at + iced::Vector::new(80.0, 0.0)),
        ];
        let down = fingers.map(|(id, position)| Event::FingerPressed { id, position });
        let up = fingers.map(|(id, position)| Event::FingerLifted { id, position });
        let events: Vec<iced::Event> = down.into_iter().chain(up).map(iced::Event::Touch).collect();
        self.widget_events(&events, iced::mouse::Cursor::Available(at));
        self.frame();
    }

    /// Runs a tick of the debug driver, for a shell started with `CADARA_DEBUG_DRIVER` set.
    pub fn driver_tick(&mut self) {
        self.run(crate::Message::DebugTick);
    }

    /// Hands the widgets the event of a frame the window draws and runs the messages they send.
    pub fn draw(&mut self) {
        self.draw_during(|_| ());
    }

    /// Like [`Self::draw`] with a frame that takes as long as `meanwhile` runs, after which the
    /// window does what the messages of the frame ask of it.
    pub fn draw_during(&mut self, meanwhile: impl FnOnce(&mut Self)) {
        let frame = iced::Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        ));
        let mut renderer = headless_renderer();
        let mut messages = Vec::new();
        let _ = iced_runtime::UserInterface::build(
            self.app.view(),
            self.app.window,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        )
        .update(
            &[frame],
            iced::mouse::Cursor::Unavailable,
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        let tasks: Vec<_> = messages
            .into_iter()
            .map(|message| self.app.update(message))
            .collect();
        meanwhile(self);
        for task in tasks {
            self.run_task(task);
        }
    }

    /// Presses the mouse at `from`, drags to `to` and holds it there for `frames` frames 100 ms
    /// apart, then lets go, running the messages of each step.
    pub fn drag_and_hold(&mut self, from: iced::Point, to: iced::Point, frames: u32) {
        use iced::mouse::{Button, Event as Mouse};
        let mut renderer = headless_renderer();
        let mut cache = iced_runtime::user_interface::Cache::default();
        let start = iced::time::Instant::now();
        let mouse = |event| iced::Event::Mouse(event);
        let mut steps = vec![
            (from, mouse(Mouse::CursorMoved { position: from })),
            (from, mouse(Mouse::ButtonPressed(Button::Left))),
            (to, mouse(Mouse::CursorMoved { position: to })),
        ];
        steps.extend((1..=frames).map(|frame| {
            let now = start + iced::time::Duration::from_millis(100) * frame;
            let frame = iced::window::Event::RedrawRequested(now);
            (to, iced::Event::Window(frame))
        }));
        steps.push((to, mouse(Mouse::ButtonReleased(Button::Left))));
        for (at, event) in steps {
            let mut messages = Vec::new();
            let mut ui = iced_runtime::UserInterface::build(
                self.app.view(),
                self.app.window,
                cache,
                &mut renderer,
            );
            let _ = ui.update(
                &[event],
                iced::mouse::Cursor::Available(at),
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            cache = ui.into_cache();
            for message in messages {
                self.run(message);
            }
        }
        self.frame();
    }

    /// Puts a finger down at `from`, then moves it along `path` within one frame, running the
    /// messages of both.
    pub fn touch_along_in_a_frame(&mut self, from: iced::Point, path: &[iced::Point]) {
        let id = iced::touch::Finger(1);
        let down = iced::touch::Event::FingerPressed { id, position: from };
        let moves = path
            .iter()
            .map(|&position| iced::touch::Event::FingerMoved { id, position });
        let mut renderer = headless_renderer();
        let mut cache = iced_runtime::user_interface::Cache::default();
        for events in [vec![down], moves.collect()] {
            let events: Vec<_> = events.into_iter().map(iced::Event::Touch).collect();
            let mut messages = Vec::new();
            let mut ui = iced_runtime::UserInterface::build(
                self.app.view(),
                self.app.window,
                cache,
                &mut renderer,
            );
            let _ = ui.update(
                &events,
                iced::mouse::Cursor::Unavailable,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            cache = ui.into_cache();
            for message in messages {
                self.run(message);
            }
        }
        self.frame();
    }

    /// Reads the history `on_page`, as in the browser, or on a thread, and waits for it as long as
    /// the window does. A frame of a test waits until it is read otherwise.
    pub fn read_history_like_the_window(&mut self, on_page: bool) {
        self.app.history_manner = crate::history_mode::Manner {
            on_page,
            ..crate::history_mode::Manner::default()
        };
    }

    /// Reads the history on the page, a single part of it per frame.
    pub fn read_history_in_parts(&mut self) {
        self.app.history_manner = crate::history_mode::Manner {
            on_page: true,
            open: std::time::Duration::ZERO,
            slice: std::time::Duration::ZERO,
            ..crate::history_mode::Manner::default()
        };
    }

    /// From now on no reading of the history starts, or each fails at its end where `starts`.
    #[cfg(debug_driver)]
    pub const fn break_history_readings(&mut self, starts: bool) {
        self.app.history_manner.broken = Some(if starts {
            crate::history_mode::Broken::End
        } else {
            crate::history_mode::Broken::Start
        });
    }

    /// Lets a drag along the timeline of History rest on a point after `rest`, whatever time the
    /// test takes.
    pub const fn rest_drags_after(&mut self, rest: std::time::Duration) {
        self.app.drag_rest = rest;
    }

    /// Presses the key `name` like the debug driver's `key NAME` where no widget takes it.
    pub fn key(&mut self, name: &str) {
        for event in crate::debug_driver::key_press(name, std::iter::empty()) {
            self.event(&event);
        }
    }

    /// Presses the key `name` while the text field `field` has the focus, which takes it first.
    pub fn key_in_field(&mut self, field: &'static str, name: &str) {
        let mut renderer = headless_renderer();
        let mut messages = Vec::new();
        let events = crate::debug_driver::key_press(name, std::iter::empty());
        let statuses = {
            let mut ui = iced_runtime::UserInterface::build(
                self.app.view(),
                self.app.window,
                iced_runtime::user_interface::Cache::default(),
                &mut renderer,
            );
            let mut focus = iced::advanced::widget::operation::focusable::focus::<()>(field.into());
            ui.operate(&renderer, &mut focus);
            let (_, statuses) = ui.update(
                &events,
                iced::mouse::Cursor::Unavailable,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            statuses
        };
        let left = events.iter().zip(statuses);
        messages.extend(left.filter_map(|(event, status)| crate::keys::app_event(event, status)));
        for message in messages {
            self.run(message);
        }
        self.frame();
    }

    /// How far the rows of the branches scroll to show that of the selected point, from their
    /// first, `None` while they don't scroll.
    pub fn branch_rows_scroll(&mut self) -> Option<f32> {
        self.app.shown_row = None;
        let task = self.app.reveal_branch_row();
        self.row_offset_after(task)
    }

    /// Picks a branch through its menu and runs the resulting scroll on rows scrolled to the top.
    pub fn pick_branch_scroll(&mut self, name: &str) -> Option<f32> {
        let message = self.app.debug_message(&format!("branchpick:{name}"))?;
        let task = self.app.update(message);
        self.row_offset_after(task)
    }

    fn row_offset_after(&self, task: iced::Task<crate::Message>) -> Option<f32> {
        use iced::advanced::widget::{operation, Operation};
        use iced::futures::{FutureExt, StreamExt};

        #[derive(Default)]
        struct Offset(Option<f32>);
        impl Operation for Offset {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }

            fn scrollable(
                &mut self,
                id: Option<&iced::widget::Id>,
                _bounds: iced::Rectangle,
                _content: iced::Rectangle,
                translation: iced::Vector,
                _state: &mut dyn operation::Scrollable,
            ) {
                if id == Some(&crate::history_mode::BRANCH_ROWS.into()) {
                    self.0 = Some(translation.y);
                }
            }
        }

        let mut renderer = headless_renderer();
        let mut ui = iced_runtime::UserInterface::build(
            self.app.view(),
            self.app.window,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        if let Some(mut stream) = iced_runtime::task::into_stream(task) {
            while let Some(Some(action)) = stream.next().now_or_never() {
                if let iced_runtime::Action::Widget(mut reveal) = action {
                    ui.operate(&renderer, reveal.as_mut());
                }
            }
        }
        let mut offset = Offset::default();
        ui.operate(&renderer, &mut offset);
        offset.0
    }

    /// Presses the key `name` with Shift held where no widget takes it.
    pub fn shift_key(&mut self, name: &str) {
        for event in crate::debug_driver::key_press(name, std::iter::once("shift")) {
            self.event(&event);
        }
    }

    /// Presses the key `name` with Cmd on macOS and Ctrl elsewhere, as for `Ctrl/Cmd+Z`.
    pub fn command_key(&mut self, name: &str) {
        let command = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        for event in crate::debug_driver::key_press(name, std::iter::once(command)) {
            self.event(&event);
        }
    }

    /// Lays the shell out in a window of `width` by `height`.
    pub fn resize(&mut self, width: f32, height: f32) {
        // As iced tells it, in pixels of the page.
        let page = iced::Size::new(width, height) * (1.0 / self.app.interface_scale);
        self.event(&iced::Event::Window(iced::window::Event::Resized(page)));
    }

    /// The window in pixels of the page, and how many times larger than the system asks it is drawn.
    #[must_use]
    pub const fn page_size(&self) -> (iced::Size, f32) {
        (self.app.window, self.app.interface_scale)
    }

    /// Lays the page out in `size` as iced does before the shell hears of a resize, and runs what
    /// that sends.
    pub fn draw_in(&mut self, size: iced::Size) {
        self.draw_frames(size, 1, iced_runtime::user_interface::Cache::default());
    }

    /// Resizes the visible part of a browser window while the keyboard covers its bottom.
    pub fn resize_above_keyboard(&mut self, width: f32, height: f32, visible: f32) {
        self.app
            .resize_viewport(iced::Size::new(width, visible), height);
        self.frame();
    }

    /// Sends the finger event `event`, as to keep a finger down, then draws a frame.
    pub fn finger(&mut self, event: iced::touch::Event) {
        use iced::touch::Event;
        let (Event::FingerPressed { position, .. }
        | Event::FingerMoved { position, .. }
        | Event::FingerLifted { position, .. }
        | Event::FingerLost { position, .. }) = event;
        self.widget_events(
            &[iced::Event::Touch(event)],
            iced::mouse::Cursor::Available(position),
        );
        self.frame();
    }

    /// Presses Ctrl+F, which focuses the header search on the Projects tab.
    pub fn find(&mut self) {
        for event in crate::debug_driver::key_press("f", std::iter::once("ctrl")) {
            self.event(&event);
        }
    }

    /// Runs `msg density:on` or `msg density:off`.
    pub fn density(&mut self, on: bool) {
        self.app
            .update_settings(crate::settings::SettingsMessage::TouchSized(on));
        if !on {
            icara::density::set_touched(false);
        }
    }

    /// Whether the thumbnail of the data on screen waits to be rendered again.
    #[must_use]
    pub fn thumbnail_outdated(&self) -> bool {
        self.app.thumbnail_outdated()
    }

    /// Whether the shell builds its widgets at touch density.
    #[must_use]
    pub fn touch_density(&self) -> bool {
        icara::density::touch()
    }

    /// Runs the debug driver's `msg NAME`, dropping the tasks it returns, then draws a frame.
    ///
    /// # Panics
    /// Panics when the shell has no message of that name.
    pub fn msg(&mut self, name: &str) {
        let message = self
            .app
            .debug_message(name)
            .unwrap_or_else(|| panic!("the shell has no message `{name}`"));
        let _ = self.app.update(message);
        self.frame();
    }

    /// Runs the debug driver's `msg NAME` of the workspace on screen, as the shell runs a name
    /// it has no message of, then what its task sends at once, then draws a frame.
    ///
    /// # Panics
    /// Panics when the workspace on screen has no message of that name.
    pub fn workspace_msg(&mut self, name: &str) {
        let (head, arg) = name.split_once(':').unwrap_or((name, ""));
        let task = self
            .app
            .with_workspace(|workspace, lend| workspace.debug_message(lend, head, arg))
            .flatten()
            .unwrap_or_else(|| panic!("the workspace on screen has no message `{name}`"));
        let _ = self.app.refresh();
        self.run_task(task.map(crate::Message::Workspace));
        self.frame();
    }

    /// Runs the debug driver's `msg material:COMMAND`, which writes the material library without
    /// the Material dialog (`add:PLA`, `edit:PLA:density:1300`), then draws a frame.
    pub fn material_msg(&mut self, command: &str) {
        self.app.debug_material(command);
        let _ = self.app.refresh();
        self.frame();
    }

    /// Waits until the export that runs ended, then lets the dialog take its end.
    pub fn finish_export(&mut self) {
        while workspace_kit::export::running() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        self.run(crate::Message::ModelLanded);
        self.frame();
    }

    /// Lets time pass for the shell, as its timer does.
    pub fn poll(&mut self) {
        self.run(crate::Message::Poll);
    }

    /// Presses the close button of the window, giving whether the window closes.
    pub fn closes_window(&mut self) -> bool {
        let task = self.app.close_window(iced::window::Id::unique());
        self.run_task(task);
        std::mem::take(&mut self.closes)
    }

    /// Presses the key `name` with `held` down as in the window: the widgets get it first, then
    /// everything in the shell that listens to keys. Gives whether the window closes.
    pub fn window_key(&mut self, name: &str, held: Option<&'static str>) -> bool {
        for event in crate::debug_driver::key_press(name, held.into_iter()) {
            let mut messages = Vec::new();
            let mut renderer = headless_renderer();
            let mut ui = iced_runtime::UserInterface::build(
                self.app.view(),
                self.app.window,
                iced_runtime::user_interface::Cache::default(),
                &mut renderer,
            );
            let (_, statuses) = ui.update(
                std::slice::from_ref(&event),
                iced::mouse::Cursor::Unavailable,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            drop(ui);
            let listeners = [
                crate::keys::app_event,
                crate::home::event_message,
                crate::tabs::event_message,
            ];
            messages.extend(
                listeners
                    .iter()
                    .filter_map(|listen| listen(&event, statuses[0])),
            );
            for message in messages {
                self.run(message);
            }
        }
        self.frame();
        std::mem::take(&mut self.closes)
    }

    /// Runs the debug driver's `msg material:NAME`, then draws a frame.
    pub fn material(&mut self, name: &str) {
        // `assign` needs the model, which a slow build lands only later.
        while (self.app.tab()).is_some_and(|tab| self.app.model_cache.building(tab.data)) {
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.frame();
        }
        self.app.debug_material(name);
        let _ = self.app.refresh();
        self.frame();
    }

    /// Renders the thumbnails asked for so far, as the render worker does, and returns the names
    /// of the documents rendered.
    pub fn render_thumbnails(&mut self) -> std::collections::BTreeSet<String> {
        let mut rendered = std::collections::BTreeSet::new();
        for data in self.app.thumbnails.waiting_data() {
            rendered.extend(self.document_name(data));
        }
        while self.render_next_thumbnail().is_some() {}
        rendered
    }

    /// The stored thumbnail of the document `name` of the open project as RGBA pixels.
    #[must_use]
    pub fn thumbnail(&self, name: &str) -> Option<Vec<u8>> {
        let document = self
            .app
            .project_view
            .documents()
            .find(|document| self.document_name(document.primary()).as_deref() == Some(name))?;
        let folder = self.app.project_path()?;
        let branch = self.app.branch_showing(folder);
        let path = storage::layout::thumbnail_path(&self.root, folder, document.primary(), branch);
        Some(image::open(path).ok()?.into_rgba8().into_raw())
    }

    /// The name of the document of the tab on screen.
    #[must_use]
    pub fn shown_document(&self) -> Option<String> {
        self.document_name(self.app.tab()?.data)
    }

    fn document_name(&self, data: DataId) -> Option<String> {
        let view = &self.app.project_view;
        let document = view.open_document(view.owner_of(data)?)?;
        Some(document.name().to_string())
    }

    /// The name of the kind of the tab on screen, like `Part`, `None` on the Projects page.
    #[must_use]
    pub fn tab_kind(&self) -> Option<&'static str> {
        (self.app.active_tab == crate::home::ActiveTab::Document)
            .then(|| self.app.tab())
            .flatten()
            .map(|tab| tab.workspace.kind().label())
    }

    /// What the tips of Undo and Redo name.
    #[must_use]
    pub fn history_names(&self) -> (Option<String>, Option<String>) {
        let history = self.app.shown_workspace();
        let history = history.map(|(workspace, show)| workspace.history(show));
        history.map_or_default(|history| (history.undo_name, history.redo_name))
    }

    /// The lines the debug driver's `dump` logs for the workspace of the tab on screen.
    #[must_use]
    pub fn dump(&self) -> Vec<String> {
        self.app
            .shown_workspace()
            .map_or_default(|(workspace, show)| workspace.debug_dump(show, "dump"))
    }

    /// Hands `message` to the workspace of the tab on screen as a widget of the tab sends it.
    pub fn send(&mut self, message: workspace_kit::kinds::WorkspaceMessage) {
        self.run(crate::Message::Workspace(message));
        self.frame();
    }

    /// Clicks the middle of the text `label` where the window shows it, runs the messages the
    /// click sends and what their tasks send at once, then draws a frame.
    ///
    /// # Panics
    /// Panics when the window shows no text `label`.
    pub fn click_text(&mut self, label: &str) {
        self.press_at(self.text_center(label), iced::mouse::Button::Left, 1);
    }

    /// Double clicks the text `label` like [`Self::click_text`] clicks it.
    ///
    /// # Panics
    /// Panics when the window shows no text `label`.
    pub fn double_click_text(&mut self, label: &str) {
        self.press_at(self.text_center(label), iced::mouse::Button::Left, 2);
    }

    /// Clicks the text `label` of the topmost layer that shows it, like the button of a dialog
    /// over a page with the same word, as [`Self::click_text`] clicks the lowest one.
    ///
    /// # Panics
    /// Panics when the window shows no text `label`.
    pub fn click_top_text(&mut self, label: &str) {
        let at = self
            .top_text_bounds(label)
            .unwrap_or_else(|| panic!("the window shows no text `{label}`"))
            .center();
        self.press_at(at, iced::mouse::Button::Left, 1);
    }

    /// Where the topmost layer that shows the text `label` has it, as [`Self::text_bounds`] tells
    /// it of the lowest one.
    #[must_use]
    pub fn top_text_bounds(&self, label: &str) -> Option<iced::Rectangle> {
        let mut find = FindText {
            label,
            found: None,
            topmost: true,
        };
        self.operate(&mut find);
        find.found
    }

    fn text_center(&self, label: &str) -> iced::Point {
        self.text_bounds(label)
            .unwrap_or_else(|| panic!("the window shows no text `{label}`"))
            .center()
    }

    /// Where the window shows the text `label`, the first one in the order its layers stack them,
    /// also one scrolled out of sight.
    #[must_use]
    pub fn text_bounds(&self, label: &str) -> Option<iced::Rectangle> {
        let mut find = FindText {
            label,
            found: None,
            topmost: false,
        };
        self.operate(&mut find);
        find.found
    }

    /// Where the Projects page shows the mark of the wordmark.
    #[must_use]
    pub fn logo_mark(&self) -> Option<iced::Rectangle> {
        let mut find = crate::home::FindMark::default();
        self.operate(&mut iced::advanced::widget::operation::black_box(&mut find));
        find.0
    }

    /// Where the tips lie that a mouse resting at `at` opens.
    #[must_use]
    pub fn tips_at(&self, at: iced::Point) -> Vec<iced::Rectangle> {
        self.tips_after(&[(at, false)])
    }

    /// Where the tips lie after the mouse moved to each of `points` in turn and clicked there
    /// where `true` stands beside it, without running what the clicks send.
    #[must_use]
    pub fn tips_after(&self, points: &[(iced::Point, bool)]) -> Vec<iced::Rectangle> {
        use iced::mouse::{Button, Event as Mouse};
        let events: Vec<_> = points
            .iter()
            .flat_map(|(at, clicked)| {
                let click = [
                    Mouse::ButtonPressed(Button::Left),
                    Mouse::ButtonReleased(Button::Left),
                ];
                std::iter::once(Mouse::CursorMoved { position: *at })
                    .chain(click.into_iter().filter(|_| *clicked))
                    .map(|event| (*at, iced::Event::Mouse(event)))
            })
            .collect();
        self.tips_after_events(&events)
    }

    /// Where the tips lie after a finger tapped `at`, without running what the tap sends.
    #[must_use]
    pub fn tips_after_tap(&self, at: iced::Point) -> Vec<iced::Rectangle> {
        use iced::touch::{Event as Touch, Finger};
        let (id, position) = (Finger(1), at);
        self.tips_after_events(&[
            (
                at,
                iced::Event::Touch(Touch::FingerPressed { id, position }),
            ),
            (at, iced::Event::Touch(Touch::FingerLifted { id, position })),
        ])
    }

    fn tips_after_events(&self, events: &[(iced::Point, iced::Event)]) -> Vec<iced::Rectangle> {
        use iced::advanced::{layout, widget, Layout, Shell};
        fn collect(node: &layout::Node, window: iced::Size, tips: &mut Vec<iced::Rectangle>) {
            // Several overlays share a group over the whole window.
            if node.size() == window {
                for child in node.children() {
                    collect(child, window, tips);
                }
            } else {
                tips.push(node.bounds());
            }
        }
        let renderer = headless_renderer();
        let window = self.app.window;
        let viewport = iced::Rectangle::with_size(window);
        let mut root = self.app.view();
        let mut tree = widget::Tree::new(&root);
        let limits = layout::Limits::new(iced::Size::ZERO, window);
        let node = root.as_widget_mut().layout(&mut tree, &renderer, &limits);
        for (at, event) in events {
            root.as_widget_mut().update(
                &mut tree,
                event,
                Layout::new(&node),
                iced::mouse::Cursor::Available(*at),
                &renderer,
                &mut iced::advanced::clipboard::Null,
                &mut Shell::new(&mut Vec::new()),
                &viewport,
            );
            // A tool's tip opens with the frame after the pointer came.
            root.as_widget_mut().update(
                &mut tree,
                &iced::Event::Window(iced::window::Event::RedrawRequested(
                    iced::time::Instant::now(),
                )),
                Layout::new(&node),
                iced::mouse::Cursor::Available(*at),
                &renderer,
                &mut iced::advanced::clipboard::Null,
                &mut Shell::new(&mut Vec::new()),
                &viewport,
            );
        }
        let mut tips = Vec::new();
        let overlay = root.as_widget_mut().overlay(
            &mut tree,
            Layout::new(&node),
            &renderer,
            &viewport,
            iced::Vector::ZERO,
        );
        if let Some(mut overlay) = overlay {
            let node = overlay.as_overlay_mut().layout(&renderer, window);
            collect(&node, window, &mut tips);
        }
        tips
    }

    /// The window drawn with a pointer resting at `at`, without the model, as
    /// rows of RGBA pixels.
    #[must_use]
    pub fn picture(&self, at: iced::Point) -> Vec<Vec<[u8; 4]>> {
        use iced::advanced::renderer::Headless;
        let mut renderer = headless_renderer();
        let window = self.app.window;
        let mut ui = iced_runtime::UserInterface::build(
            self.app.view(),
            window,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        ui.draw(
            &mut renderer,
            &icara::theme(),
            &iced::advanced::renderer::Style {
                text_color: icara::theme::INK,
            },
            iced::mouse::Cursor::Available(at),
        );
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a window has whole positive sides"
        )]
        let size = iced::Size::new(window.width as u32, window.height as u32);
        let pixels = renderer.screenshot(size, 1.0, icara::theme::CANVAS);
        pixels
            .chunks_exact(size.width as usize * 4)
            .map(|row| row.as_chunks().0.to_vec())
            .collect()
    }

    /// Runs `operation` over the widgets the window shows.
    fn operate(&self, operation: &mut dyn iced::advanced::widget::Operation) {
        let mut renderer = headless_renderer();
        let mut ui = iced_runtime::UserInterface::build(
            self.app.view(),
            self.app.window,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        ui.operate(&renderer, operation);
    }

    /// The groups of the toolbar after the shell's own by their caption, each with its tools by their label.
    #[must_use]
    pub fn toolbar(&self) -> Vec<(String, Vec<String>)> {
        let groups = self.app.toolbar_groups(false).into_iter().skip(1);
        groups
            .map(|group| {
                let tools = group.tools.into_iter().map(|tool| tool.label);
                (group.caption, tools.collect())
            })
            .collect()
    }

    /// The tools of the toolbar group `caption` under the headings the gallery lists them under.
    #[must_use]
    pub fn tool_headings(&self, caption: &str) -> Vec<(Option<&'static str>, Vec<String>)> {
        let groups = self.app.toolbar_groups(true);
        let group = groups.iter().find(|group| group.caption == caption);
        let headings = group.map_or_else(Vec::new, icara::ToolGroup::headings);
        (headings.into_iter())
            .map(|(heading, tools)| (heading, tools.into_iter().map(String::from).collect()))
            .collect()
    }

    /// What the tip of each tool and variant the gallery shows explains, by its name, without Undo
    /// and Redo, whose tips name the change.
    #[must_use]
    pub fn tool_explanations(&self) -> Vec<(String, Option<icara::ToolHelp>)> {
        let groups = self.app.toolbar_groups(true);
        let tools = groups.iter().flat_map(icara::ToolGroup::explanations);
        tools
            .filter(|(name, _)| !["Undo", "Redo"].contains(&name.as_str()))
            .collect()
    }

    /// The tools the tool search lists for `text`, each with whether it takes a press.
    #[must_use]
    pub fn found_tools(&self, text: &str) -> Vec<(String, bool)> {
        let rows = self.app.found(text).into_iter();
        rows.filter_map(|row| match row {
            crate::tool_search::Found::Tool(tool) => Some((tool.label, tool.on_press.is_some())),
            crate::tool_search::Found::Goal(_) => None,
        })
        .collect()
    }

    /// The titles of the goals the tool search lists for `text`.
    #[must_use]
    pub fn found_goals(&self, text: &str) -> Vec<String> {
        let rows = self.app.found(text).into_iter();
        rows.filter_map(|row| match row {
            crate::tool_search::Found::Tool(_) => None,
            crate::tool_search::Found::Goal(goal) => Some(goal.title.clone()),
        })
        .collect()
    }

    /// The rows the tool search shows, each with whether it is a goal and highlighted.
    #[must_use]
    pub fn search_rows(&self) -> Vec<(String, bool, bool)> {
        let Some(search) = &self.app.tool_search else {
            return Vec::new();
        };
        let rows = self.app.rows(search).into_iter().enumerate();
        rows.map(|(row, found)| {
            let highlighted = row == search.highlight;
            match found {
                crate::tool_search::Found::Tool(tool) => (tool.label, false, highlighted),
                crate::tool_search::Found::Goal(goal) => (goal.title.clone(), true, highlighted),
            }
        })
        .collect()
    }

    /// The controls the lines before the first step of a goal name.
    #[must_use]
    pub fn first_names() -> Vec<String> {
        crate::goals::first_names().map(String::from).collect()
    }

    /// Every goal the tool search knows, in its order.
    #[must_use]
    pub fn goals() -> Vec<GoalText> {
        crate::goals::texts()
            .goals
            .iter()
            .map(GoalText::of)
            .collect()
    }

    /// The open goal, as the debug driver's `dump` logs it.
    #[must_use]
    pub fn goal(&self) -> String {
        self.app.debug_goal()
    }

    /// The control of the page the goal draws a ring around.
    #[must_use]
    pub fn goal_ring(&self) -> Option<iced::Rectangle> {
        self.app.goals.ringed()
    }

    /// The names of the tools the document on screen has and of their variants, those greyed now
    /// too.
    #[must_use]
    pub fn tool_names(&self) -> Vec<String> {
        let groups = self.app.listed_groups();
        let tools = groups.into_iter().flat_map(|group| group.tools);
        tools
            .flat_map(|tool| {
                let variants = tool.variants.into_iter().map(|variant| variant.label);
                std::iter::once(tool.label).chain(variants)
            })
            .collect()
    }

    /// Lets the time pass that the shell waits for, such as before an autosave, with no other event.
    ///
    /// # Panics
    /// Panics when the shell still waits after 30 s.
    pub fn pass_time(&mut self) {
        let start = std::time::Instant::now();
        while self.app.waits_on_time() {
            assert!(start.elapsed().as_secs() < 30, "the shell still waits");
            std::thread::sleep(std::time::Duration::from_millis(20));
            self.run(crate::Message::Poll);
        }
    }

    /// The tools the tool search lists for `text`, each with the key it shows.
    #[must_use]
    pub fn found_tool_keys(&self, text: &str) -> Vec<(String, Option<&'static str>)> {
        let rows = self.app.found(text).into_iter();
        rows.filter_map(|row| match row {
            crate::tool_search::Found::Tool(tool) => Some((tool.label, tool.key)),
            crate::tool_search::Found::Goal(_) => None,
        })
        .collect()
    }

    /// Saves as the browser does when the page hides.
    pub fn page_hidden(&mut self) {
        self.app.save_now();
        self.frame();
    }

    /// How many text fields the window shows.
    #[must_use]
    pub fn field_count(&self) -> usize {
        self.find_fields(None).len()
    }

    /// The bounds of the text field `id`, while the window shows it.
    #[must_use]
    pub fn field_bounds(&self, id: &'static str) -> Option<iced::Rectangle> {
        self.find_fields(Some(iced::widget::Id::new(id)))
            .into_iter()
            .next()
    }

    fn find_fields(&self, id: Option<iced::widget::Id>) -> Vec<iced::Rectangle> {
        let mut find = FindFields {
            id,
            found: Vec::new(),
        };
        self.operate(&mut find);
        find.found
    }

    /// The bounds of everything in the window that holds more than fits its height and scrolls.
    #[must_use]
    pub fn scrollers(&self) -> Vec<iced::Rectangle> {
        struct Find(Vec<iced::Rectangle>);
        impl iced::advanced::widget::Operation for Find {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }

            fn scrollable(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: iced::Rectangle,
                content: iced::Rectangle,
                _translation: iced::Vector,
                _state: &mut dyn iced::advanced::widget::operation::Scrollable,
            ) {
                if content.height > bounds.height {
                    self.0.push(bounds);
                }
            }
        }
        let mut find = Find(Vec::new());
        self.operate(&mut find);
        find.0
    }

    /// Clicks the window point `at`, runs the messages the click sends and what their tasks send
    /// at once, then draws a frame.
    pub fn click_at(&mut self, at: iced::Point) {
        self.press_at(at, iced::mouse::Button::Left, 1);
    }

    /// Clicks the middle of the text `label` with the right button, as to open its menu.
    ///
    /// # Panics
    /// Panics when the window shows no text `label`.
    pub fn right_click_text(&mut self, label: &str) {
        self.press_at(self.text_center(label), iced::mouse::Button::Right, 1);
    }

    /// Clicks the window point `at` with the right button, as to open its menu.
    pub fn right_click_at(&mut self, at: iced::Point) {
        self.press_at(at, iced::mouse::Button::Right, 1);
    }

    /// Taps the window point `at` with a finger like [`Self::click_at`] clicks it.
    pub fn tap_at(&mut self, at: iced::Point) {
        self.finger_at(at, None);
    }

    /// Holds a finger on the window point `at` for a long press, as to open its menu.
    pub fn hold_at(&mut self, at: iced::Point) {
        let held = iced::time::Instant::now() + 2 * icara::pointer::LONG_PRESS;
        let held = iced::window::Event::RedrawRequested(held);
        self.finger_at(at, Some(iced::Event::Window(held)));
    }

    /// Presses a finger at `from`, moves it to `to` in ten steps and lifts it there.
    pub fn swipe(&mut self, from: iced::Point, to: iced::Point) {
        use iced::touch::Event;
        let id = iced::touch::Finger(1);
        let mut events = vec![Event::FingerPressed { id, position: from }];
        events.extend((1..=10_u8).map(|step| Event::FingerMoved {
            id,
            position: from + (to - from) * (f32::from(step) / 10.0),
        }));
        events.push(Event::FingerLifted { id, position: to });
        let events: Vec<_> = events.into_iter().map(iced::Event::Touch).collect();
        self.input_at(from, &events);
    }

    /// Presses a finger at `at` and lifts it again after `held`.
    fn finger_at(&mut self, at: iced::Point, held: Option<iced::Event>) {
        use iced::touch::Event;
        let (id, position) = (iced::touch::Finger(1), at);
        let mut events = vec![iced::Event::Touch(Event::FingerPressed { id, position })];
        events.extend(held);
        events.push(iced::Event::Touch(Event::FingerLifted { id, position }));
        self.input_at(at, &events);
    }

    /// Presses and releases `button` at the window point `at` `times` times in one go.
    fn press_at(&mut self, at: iced::Point, button: iced::mouse::Button, times: usize) {
        use iced::mouse::Event;
        let events: Vec<iced::Event> = std::iter::once(Event::CursorMoved { position: at })
            .chain(
                std::iter::repeat_n(
                    [Event::ButtonPressed(button), Event::ButtonReleased(button)],
                    times,
                )
                .flatten(),
            )
            .map(iced::Event::Mouse)
            .collect();
        self.input_at(at, &events);
    }

    /// Sends the window `events` with the cursor at `at`, runs the messages they send, then draws a
    /// frame.
    fn input_at(&mut self, at: iced::Point, events: &[iced::Event]) {
        self.widget_events(events, iced::mouse::Cursor::Available(at));
        self.frame();
    }

    /// Taps the middle of the texts `first` and `second` with a finger each at once, runs the
    /// messages that sends and what their tasks send at once, then draws a frame.
    ///
    /// # Panics
    /// Panics when the window lacks one of the texts.
    pub fn tap_with_two_fingers(&mut self, first: &str, second: &str) {
        use iced::touch::{Event, Finger};
        let [a, b] = [first, second].map(|label| self.text_center(label));
        let (one, two) = (Finger(1), Finger(2));
        let events = [
            Event::FingerPressed {
                id: one,
                position: a,
            },
            Event::FingerPressed {
                id: two,
                position: b,
            },
            Event::FingerLifted {
                id: one,
                position: a,
            },
            Event::FingerLifted {
                id: two,
                position: b,
            },
        ]
        .map(iced::Event::Touch);
        self.widget_events(&events, iced::mouse::Cursor::Available(a));
        self.frame();
    }

    /// Redraws the widgets of the window until they settle, which gives a bottom sheet the
    /// height of its dialog.
    pub fn settle_widgets(&mut self) {
        for _ in 0..4 {
            let frame = iced::Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            ));
            self.widget_events(&[frame], iced::mouse::Cursor::Unavailable);
        }
    }

    /// Hands the widgets of the window `events` and runs the messages they send.
    fn widget_events(&mut self, events: &[iced::Event], cursor: iced::mouse::Cursor) {
        let mut renderer = headless_renderer();
        let mut messages = Vec::new();
        {
            let mut ui = iced_runtime::UserInterface::build(
                self.app.view(),
                self.app.window,
                iced_runtime::user_interface::Cache::default(),
                &mut renderer,
            );
            let _ = ui.update(
                events,
                cursor,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
        }
        for message in messages {
            self.run(message);
        }
    }

    /// Where the window draws its text fields.
    #[must_use]
    pub fn text_fields(&self) -> Vec<iced::Rectangle> {
        struct Find(Vec<iced::Rectangle>);
        impl iced::advanced::widget::Operation for Find {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }
            fn text_input(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: iced::Rectangle,
                _state: &mut dyn iced::advanced::widget::operation::TextInput,
            ) {
                self.0.push(bounds);
            }
        }
        let mut renderer = headless_renderer();
        let mut ui = iced_runtime::UserInterface::build(
            self.app.view(),
            self.app.window,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        let mut find = Find(Vec::new());
        ui.operate(&renderer, &mut find);
        find.0
    }

    /// Taps a finger every `step` px across `area` without changing anything and gives, for each
    /// message a tap sends, the box around the taps that send it.
    #[must_use]
    pub fn tap_regions(&self, area: iced::Rectangle, step: f32) -> Vec<(String, iced::Rectangle)> {
        self.tap_regions_after(None, area, step)
    }

    /// Like [`Self::tap_regions`], once a finger swiped from the first to the second point of
    /// `swipe`, which scrolls what lies under it.
    #[must_use]
    pub fn tap_regions_after(
        &self,
        swipe: Option<[iced::Point; 2]>,
        area: iced::Rectangle,
        step: f32,
    ) -> Vec<(String, iced::Rectangle)> {
        use iced::touch::{Event, Finger};
        let mut renderer = headless_renderer();
        let mut regions: std::collections::BTreeMap<String, iced::Rectangle> =
            std::collections::BTreeMap::new();
        let mut ui = iced_runtime::UserInterface::build(
            self.app.view(),
            self.app.window,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        if let Some([from, to]) = swipe {
            let id = Finger(7);
            for (position, event) in [
                (from, Event::FingerPressed { id, position: from }),
                (to, Event::FingerMoved { id, position: to }),
                (to, Event::FingerLifted { id, position: to }),
            ] {
                let _ = ui.update(
                    &[iced::Event::Touch(event)],
                    iced::mouse::Cursor::Available(position),
                    &mut renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut Vec::new(),
                );
            }
        }
        let taps = |from: f32, length: f32| {
            std::iter::successors(Some(from + step / 2.0), move |at| Some(at + step))
                .take_while(move |at| *at < from + length)
        };
        for y in taps(area.y, area.height) {
            for x in taps(area.x, area.width) {
                let at = iced::Point::new(x, y);
                let finger = Finger(7);
                let events = [
                    Event::FingerPressed {
                        id: finger,
                        position: at,
                    },
                    Event::FingerLifted {
                        id: finger,
                        position: at,
                    },
                ]
                .map(iced::Event::Touch);
                let mut messages = Vec::new();
                let _ = ui.update(
                    &events,
                    iced::mouse::Cursor::Available(at),
                    &mut renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut messages,
                );
                let tap = iced::Rectangle::new(
                    iced::Point::new(x - step / 2.0, y - step / 2.0),
                    iced::Size::new(step, step),
                );
                for message in messages {
                    regions
                        .entry(format!("{message:?}"))
                        .and_modify(|region| *region = region.union(&tap))
                        .or_insert(tap);
                }
            }
        }
        regions.into_iter().collect()
    }

    /// Presses `button` at the window point `at` and releases it a frame later, as a hand does:
    /// the press's messages run and lay the window out anew before the release reaches it.
    pub fn press_then_release_at(&mut self, at: iced::Point, button: iced::mouse::Button) {
        self.press_then_release_around(at, button, |_| ());
    }

    /// Like [`Self::press_then_release_at`], running `between` while the button is down.
    pub fn press_then_release_around(
        &mut self,
        at: iced::Point,
        button: iced::mouse::Button,
        between: impl FnOnce(&mut Self),
    ) {
        use iced::mouse::Event;
        let mut renderer = headless_renderer();
        let mut cache = iced_runtime::user_interface::Cache::default();
        let mut between = Some(between);
        for event in [
            Event::CursorMoved { position: at },
            Event::ButtonPressed(button),
            Event::ButtonReleased(button),
        ]
        .map(iced::Event::Mouse)
        {
            if matches!(event, iced::Event::Mouse(Event::ButtonReleased(_))) {
                if let Some(between) = between.take() {
                    between(self);
                }
            }
            let mut messages = Vec::new();
            let mut ui = iced_runtime::UserInterface::build(
                self.app.view(),
                self.app.window,
                cache,
                &mut renderer,
            );
            let _ = ui.update(
                std::slice::from_ref(&event),
                iced::mouse::Cursor::Available(at),
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            cache = ui.into_cache();
            for message in messages {
                self.run(message);
            }
            self.event(&event);
        }
    }

    /// What a press on each text, field and button the window shows sends that the tab on screen
    /// refuses, and the tools that take no press but look pressed: in History, the controls that
    /// write and are not grey. Runs nothing of what the presses send.
    #[must_use]
    pub fn active_refused(&self) -> Vec<String> {
        fn refused(app: &crate::App, message: &crate::Message) -> bool {
            match message {
                crate::Message::Workspace(message) => {
                    app.tab().is_some_and(|tab| !tab.workspace.allows(message))
                }
                crate::Message::MenuPick(message) | crate::Message::GalleryPick(message) => {
                    refused(app, message)
                }
                crate::Message::Title(message) => message.writes(),
                crate::Message::Undo | crate::Message::Redo => true,
                _ => false,
            }
        }
        assert!(
            self.app.shown_history().is_some(),
            "the tab on screen is not in History, which refuses nothing"
        );
        // Asked first, since the presses also reach the view and change its selection.
        let groups = self.app.toolbar_groups(false);
        let tools = groups.iter().flat_map(|group| &group.tools);
        let mut found: Vec<String> = tools
            .filter(|tool| tool.on_press.is_none() && (tool.pressed || tool.active))
            .map(|tool| format!("{} looks pressed", tool.label))
            .collect();
        let mut shown = Centers(Vec::new());
        self.operate(&mut shown);
        let window = iced::Rectangle::with_size(self.app.window);
        let mut points: Vec<iced::Point> = Vec::new();
        for at in shown.0.into_iter().filter(|at| window.contains(*at)) {
            if points.iter().all(|other| other.distance(at) > 6.0) {
                points.push(at);
            }
        }
        let sent = self.sent_by_presses(&points);
        let sent = sent.iter().filter(|message| refused(&self.app, message));
        found.extend(sent.map(|message| format!("{message:?}")));
        found
    }

    /// The messages clicks with the left button at each of `points` send, run by nothing.
    fn sent_by_presses(&self, points: &[iced::Point]) -> Vec<crate::Message> {
        use iced::mouse::{Button, Event};
        let mut renderer = headless_renderer();
        let mut messages = Vec::new();
        let mut ui = iced_runtime::UserInterface::build(
            self.app.view(),
            self.app.window,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        for &at in points {
            let events = [
                Event::CursorMoved { position: at },
                Event::ButtonPressed(Button::Left),
                Event::ButtonReleased(Button::Left),
            ]
            .map(iced::Event::Mouse);
            let _ = ui.update(
                &events,
                iced::mouse::Cursor::Available(at),
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
        }
        messages
    }

    /// Holds the left button on the middle of the text `label`, draws the window after each call
    /// of `goes_on` until that says no, and lets go.
    ///
    /// # Panics
    /// Panics when the window shows no text `label`.
    pub fn hold_text(&mut self, label: &str, mut goes_on: impl FnMut(&mut Self) -> bool) {
        use iced::mouse::{Button, Event};
        let at = self.text_center(label);
        let mut renderer = headless_renderer();
        let mut cache = iced_runtime::user_interface::Cache::default();
        let mut events = vec![
            Event::CursorMoved { position: at },
            Event::ButtonPressed(Button::Left),
        ];
        loop {
            let last = events == [Event::ButtonReleased(Button::Left)];
            let mut messages = Vec::new();
            let mut ui = iced_runtime::UserInterface::build(
                self.app.view(),
                self.app.window,
                cache,
                &mut renderer,
            );
            let batch = std::mem::take(&mut events).into_iter();
            let batch: Vec<_> = batch.map(iced::Event::Mouse).collect();
            let _ = ui.update(
                &batch,
                iced::mouse::Cursor::Available(at),
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            cache = ui.into_cache();
            for message in messages {
                self.run(message);
            }
            if last {
                break;
            }
            if !goes_on(self) {
                events.push(Event::ButtonReleased(Button::Left));
            }
        }
        self.frame();
    }

    /// Whether the window shows the text `label`.
    #[must_use]
    pub fn shows_text(&self, label: &str) -> bool {
        self.text_bounds(label).is_some()
    }

    /// Shows the notice `text` as a workspace's request does, then draws a frame.
    pub fn show_notice(&mut self, text: &str) {
        self.app.show_notice(text.to_owned());
        self.frame();
    }

    /// Ends the time of the notice on screen.
    pub fn end_notice(&mut self) {
        self.app.end_notice();
        self.frame();
    }

    /// How often the app looks whether the time of a notice of the shell ran out.
    #[must_use]
    pub fn notice_poll(&self) -> Option<std::time::Duration> {
        self.app.notice_poll()
    }

    /// Draws a frame with the pointer where it rests and handles the messages it sent, returning
    /// how many.
    pub fn redraw(&mut self) -> usize {
        let now = iced::time::Instant::now();
        let event = iced::Event::Window(iced::window::Event::RedrawRequested(now));
        let cursor = iced::mouse::Cursor::Available(self.ui.cursor);
        self.with_page(|ui, renderer, messages| {
            let clipboard = &mut iced::advanced::clipboard::Null;
            let _ = ui.update(&[event], cursor, renderer, clipboard, messages);
            messages.len()
        })
    }

    /// Whether the layout stays as it is within the three redraws the app tries before it draws,
    /// with the pointer where it rests.
    pub fn layout_rests(&mut self) -> bool {
        (0..3).any(|_| {
            let now = iced::time::Instant::now();
            let event = iced::Event::Window(iced::window::Event::RedrawRequested(now));
            let cursor = iced::mouse::Cursor::Available(self.ui.cursor);
            self.with_page(|ui, renderer, messages| {
                let clipboard = &mut iced::advanced::clipboard::Null;
                let (state, _) = ui.update(&[event], cursor, renderer, clipboard, messages);
                let changed = matches!(
                    state,
                    iced_runtime::user_interface::State::Updated {
                        has_layout_changed: true,
                        ..
                    }
                );
                !changed
            })
        })
    }

    /// Lets the time of the notices run out, unless something keeps them.
    pub fn pass_notice_time(&mut self) {
        self.app.pass_notice_time();
        self.poll();
    }

    /// Asks for less motion, or for all of it, as the user does in their system.
    pub fn reduce_motion(&mut self, reduced: bool) {
        self.app
            .motion
            .debug_set(if reduced { "reduced" } else { "full" });
        self.poll();
    }

    /// Whether the camera of the view on screen is on its way.
    #[must_use]
    pub fn camera_moves(&self) -> bool {
        self.app
            .tab()
            .and_then(|tab| tab.viewport.state.plugin_state::<ModelingViewportState>())
            .is_some_and(|state| state.view.view_animation.is_some())
    }

    /// Shows `message` in the banner of a failed file operation, then draws a frame.
    pub fn fail_file(&mut self, message: &str) {
        self.app.report_file_error(message.to_owned());
        self.frame();
    }

    /// Every text the window shows, in the order its layers stack them, bottom first.
    #[must_use]
    pub fn texts(&self) -> Vec<String> {
        struct Texts(Vec<String>);
        impl iced::advanced::widget::Operation for Texts {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }

            fn text(
                &mut self,
                _id: Option<&iced::widget::Id>,
                _bounds: iced::Rectangle,
                text: &str,
            ) {
                self.0.push(text.to_owned());
            }
        }
        let mut renderer = headless_renderer();
        let mut ui = iced_runtime::UserInterface::build(
            self.app.view(),
            self.app.window,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        let mut texts = Texts(Vec::new());
        ui.operate(&renderer, &mut texts);
        texts.0
    }

    /// Runs the debug driver's `msg NAME`, then the messages and widget operations its task
    /// sends at once on the window's widgets, which keep their state, then draws a frame.
    ///
    /// # Panics
    /// Panics when the shell has no message of that name.
    pub fn ui_msg(&mut self, name: &str) {
        let message = self
            .app
            .debug_message(name)
            .unwrap_or_else(|| panic!("the shell has no message `{name}`"));
        self.run(message);
        self.frame();
    }

    /// How far the Projects page is scrolled down since [`Self::ui_msg`] first ran, and whether
    /// its selected document row shows whole, `None` without a selected row.
    pub fn page_scroll(&mut self) -> Option<(f32, bool)> {
        let mut reveal = crate::duplicate::Reveal::default();
        self.with_page(|ui, renderer, _| ui.operate(renderer, &mut reveal));
        reveal.shown()
    }

    /// Every icon the window draws with its color, bottom layer first.
    #[must_use]
    pub fn icons(&self) -> Vec<(icara::Icon, iced::Color)> {
        self.icons_under(iced::mouse::Cursor::Unavailable)
    }

    /// [`Self::icons`] while the mouse is where `mouse` says.
    #[must_use]
    pub fn icons_under(&self, mouse: iced::mouse::Cursor) -> Vec<(icara::Icon, iced::Color)> {
        let icons = self.icons_and_bounds(mouse).into_iter();
        icons.map(|(icon, _)| icon).collect()
    }

    /// Where the window draws `icon`, bottom layer first.
    #[must_use]
    pub fn icon_bounds(&self, icon: icara::Icon) -> Vec<iced::Rectangle> {
        let icons = self.icons_and_bounds(iced::mouse::Cursor::Unavailable);
        icons
            .into_iter()
            .filter(|((drawn, _), _)| *drawn == icon)
            .map(|(_, bounds)| bounds)
            .collect()
    }

    fn icons_and_bounds(
        &self,
        mouse: iced::mouse::Cursor,
    ) -> Vec<((icara::Icon, iced::Color), iced::Rectangle)> {
        struct Icons(Vec<((icara::Icon, iced::Color), iced::Rectangle)>);
        impl iced::advanced::widget::Operation for Icons {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }

            fn custom(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: iced::Rectangle,
                state: &mut dyn std::any::Any,
            ) {
                let icon = state.downcast_ref::<(icara::Icon, iced::Color)>();
                self.0.extend(icon.map(|icon| (*icon, bounds)));
            }
        }
        let mut renderer = headless_renderer();
        let mut ui = iced_runtime::UserInterface::build(
            self.app.view(),
            self.app.window,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        // Buttons take up whether they are enabled with a redraw.
        let redraw = iced::window::Event::RedrawRequested(iced::time::Instant::now());
        let _ = ui.update(
            &[iced::Event::Window(redraw)],
            mouse,
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut Vec::new(),
        );
        let style = iced::advanced::renderer::Style {
            text_color: icara::theme::INK,
        };
        ui.draw(&mut renderer, &icara::theme::theme(), &style, mouse);
        let mut icons = Icons(Vec::new());
        ui.operate(&renderer, &mut icons);
        icons.0
    }

    /// Runs `message` and the messages its task sends without waiting.
    fn run(&mut self, message: crate::Message) {
        let task = self.app.update(message);
        self.run_task(task);
    }

    /// Runs the messages `task` sends without waiting, and what it asks of the widgets such as
    /// the focus of a field, and captures a blank window.
    fn run_task(&mut self, task: iced::Task<crate::Message>) {
        use iced::futures::{FutureExt, StreamExt};
        use iced_runtime::{window, Action};
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            return;
        };
        let mut next = stream.next().now_or_never();
        while let Some(Some(action)) = next {
            let answered = match action {
                Action::Output(message) => {
                    self.run(message);
                    false
                }
                Action::Window(window::Action::GetLatest(answer)) => {
                    answer.send(Some(iced::window::Id::unique())).is_ok()
                }
                Action::Window(window::Action::Screenshot(_, answer)) => {
                    let one_pixel = iced::Size::new(1, 1);
                    let blank = iced::window::Screenshot::new(vec![0; 4], one_pixel, 1.0);
                    answer.send(blank).is_ok()
                }
                Action::Window(window::Action::Close(_)) => {
                    self.closes = true;
                    false
                }
                Action::Widget(operation) => {
                    run_operation(operation, |operation| self.ui_operate(operation));
                    false
                }
                _ => false,
            };
            next = if answered {
                // An answer yields its message, though not always on the first poll.
                Some(iced::futures::executor::block_on(stream.next()))
            } else {
                stream.next().now_or_never()
            };
        }
    }

    /// Runs `call` on the window's widgets, which keep their state such as the focus for the
    /// next call, then runs the messages it collects.
    fn with_page<R>(
        &mut self,
        call: impl FnOnce(
            &mut iced_runtime::UserInterface<'_, crate::Message, iced::Theme, iced::Renderer>,
            &mut iced::Renderer,
            &mut Vec<crate::Message>,
        ) -> R,
    ) -> R {
        let mut ui = std::mem::take(&mut self.ui);
        let mut messages = Vec::new();
        let result = ui.on(self.app.view(), self.app.window, |ui, renderer| {
            call(ui, renderer, &mut messages)
        });
        self.ui = ui;
        for message in messages {
            self.run(message);
        }
        result
    }

    /// Replays `event` into the window's widgets and the view behind them, then into the
    /// shell's own listeners, like the running app.
    pub fn page_event(&mut self, event: &iced::Event) {
        use iced::mouse::Event::CursorMoved;
        use iced::touch::Event::{FingerLifted, FingerLost, FingerMoved, FingerPressed};
        if let iced::Event::Mouse(CursorMoved { position })
        | iced::Event::Touch(
            FingerPressed { position, .. }
            | FingerMoved { position, .. }
            | FingerLifted { position, .. }
            | FingerLost { position, .. },
        ) = event
        {
            self.ui.cursor = *position;
        }
        let cursor = iced::mouse::Cursor::Available(self.ui.cursor);
        let status = self.with_page(|ui, renderer, messages| {
            let (_, status) = ui.update(
                std::slice::from_ref(event),
                cursor,
                renderer,
                &mut iced::advanced::clipboard::Null,
                messages,
            );
            status.first().copied()
        });
        let status = status.unwrap_or(iced::event::Status::Ignored);
        for listener in [crate::keys::app_event, crate::workspaces::event] {
            if let Some(message) = listener(event, status) {
                self.run(message);
            }
        }
    }

    /// The part of the field with the caret that shows, `None` without one or when it is
    /// scrolled out of sight.
    pub fn typed_field(&mut self) -> Option<iced::Rectangle> {
        self.visible_bounds(None)
    }

    /// The visible part of the topmost text reading `label`, after scrolling.
    pub fn visible_text(&mut self, label: &str) -> Option<iced::Rectangle> {
        self.visible_bounds(Some(label))
    }

    fn visible_bounds(&mut self, label: Option<&str>) -> Option<iced::Rectangle> {
        #[derive(Default)]
        struct Visible<'a> {
            label: Option<&'a str>,
            /// Only ancestors of the field clip it. An inner list may bring a field
            /// into the outer one from beyond its unscrolled content bounds.
            lists: Vec<(iced::Rectangle, iced::Vector)>,
            next: Option<(iced::Rectangle, iced::Vector)>,
            shows: Option<iced::Rectangle>,
        }
        impl Visible<'_> {
            fn record(&mut self, bounds: iced::Rectangle) {
                self.shows = self
                    .lists
                    .iter()
                    .rev()
                    .try_fold(bounds, |shown, (list, scrolled)| {
                        (shown - *scrolled).intersection(list)
                    });
            }
        }
        impl iced::advanced::widget::Operation for Visible<'_> {
            fn text(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: iced::Rectangle,
                text: &str,
            ) {
                if self.label == Some(text) {
                    self.record(bounds);
                }
            }

            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                if let Some(list) = self.next.take() {
                    self.lists.push(list);
                    operate(self);
                    self.lists.pop();
                } else {
                    operate(self);
                }
            }

            fn scrollable(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: iced::Rectangle,
                _content: iced::Rectangle,
                translation: iced::Vector,
                _state: &mut dyn iced::advanced::widget::operation::Scrollable,
            ) {
                self.next = Some((bounds, translation));
            }

            fn focusable(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: iced::Rectangle,
                state: &mut dyn iced::advanced::widget::operation::Focusable,
            ) {
                if self.label.is_none() && state.is_focused() {
                    self.record(bounds);
                }
            }
        }
        let mut visible = Visible {
            label,
            ..Visible::default()
        };
        self.with_page(|ui, renderer, _| ui.operate(renderer, &mut visible));
        let window = iced::Rectangle::with_size(self.app.window);
        visible.shows.and_then(|shows| shows.intersection(&window))
    }

    /// The text in the field with the caret, `None` without one.
    pub fn typed_text(&mut self) -> Option<String> {
        #[derive(Default)]
        struct Typed {
            texts: Vec<(iced::Rectangle, String)>,
            focused: Option<iced::Rectangle>,
        }
        impl iced::advanced::widget::Operation for Typed {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }

            fn text_input(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: iced::Rectangle,
                state: &mut dyn iced::advanced::widget::operation::TextInput,
            ) {
                self.texts.push((bounds, state.text().to_owned()));
            }

            fn focusable(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: iced::Rectangle,
                state: &mut dyn iced::advanced::widget::operation::Focusable,
            ) {
                if state.is_focused() {
                    self.focused = Some(bounds);
                }
            }
        }
        let mut typed = Typed::default();
        self.with_page(|ui, renderer, _| ui.operate(renderer, &mut typed));
        let focused = typed.focused?;
        let mut texts = typed.texts.into_iter();
        texts.find_map(|(bounds, text)| (bounds == focused).then_some(text))
    }

    /// Whether the header search has the focus.
    pub fn focused_search(&mut self) -> bool {
        self.focused(crate::search::SEARCH_ID)
    }

    /// Whether the field of the tool search has the focus.
    pub fn focused_tool_search(&mut self) -> bool {
        self.focused(crate::tool_search::FIELD_ID)
    }

    /// Whether the widget `id` has the focus.
    fn focused(&mut self, id: &'static str) -> bool {
        struct Focused(Option<iced::widget::Id>);
        impl iced::advanced::widget::Operation for Focused {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }

            fn focusable(
                &mut self,
                id: Option<&iced::widget::Id>,
                _bounds: iced::Rectangle,
                state: &mut dyn iced::advanced::widget::operation::Focusable,
            ) {
                if state.is_focused() {
                    self.0 = id.cloned();
                }
            }
        }
        let mut focused = Focused(None);
        self.with_page(|ui, renderer, _| ui.operate(renderer, &mut focused));
        focused.0 == Some(iced::widget::Id::new(id))
    }

    /// The document whose picture the card of the project `name` shows, `None` while it shows the
    /// placeholder.
    #[must_use]
    pub fn card_picture(&self, name: &str) -> Option<String> {
        let cards = &self.app.home_listing.projects;
        let card = cards.iter().find(|card| card.name == name)?;
        let document = self.app.card_document(card)?;
        self.app.thumbnails.handle(&card.path, document.primary)?;
        Some(document.name.clone())
    }

    /// The project on screen.
    #[must_use]
    pub const fn project(&self) -> &Project {
        &self.app.project
    }

    /// The name being typed on the Projects page, `None` while none is.
    #[must_use]
    pub fn page_draft(&self) -> Option<String> {
        self.app.home.draft.as_ref().map(crate::home::Draft::text)
    }

    /// The log of the project of the tab on screen, else of the page.
    #[must_use]
    pub fn project_log(&self) -> &[project::LogEntry] {
        let shown = self.app.tab().map(|tab| tab.path.as_path());
        let path = shown.or_else(|| self.app.home_view.project_path());
        let project = path.and_then(|path| self.app.project_of(path));
        project.map_or(&[], |(project, _)| project.log())
    }

    /// Signals once the next replay of the shown project has sent its result to the window.
    #[must_use]
    pub fn next_replay_ready(&mut self) -> std::sync::mpsc::Receiver<()> {
        let path = self.project_folder().to_path_buf();
        let (ready, wait) = std::sync::mpsc::channel();
        self.app.arrivals.entry(path).or_default().ready = Some(ready);
        wait
    }

    /// Hands the project on screen the `entries` another person wrote, as a session does. They
    /// show once a replay on another thread landed.
    pub fn entries_arrive(&mut self, entries: &[project::LogEntry]) {
        let reg = self.app.reg.clone();
        let shown = self.app.tab().map(|tab| tab.path.clone());
        let path = shown.or_else(|| self.app.home_view.project_path().map(Into::into));
        let open = path.and_then(|path| self.app.open_project_mut(&path));
        let (project, ..) = open.expect("a project is on screen");
        project.defer_arrivals(true);
        project.receive(entries, &reg);
        self.run(crate::Message::Poll);
    }

    /// Writes the `entries` of an assistant into the project of the tab on screen.
    ///
    /// # Panics
    /// Panics without a tab on screen or when the project takes no change of an assistant.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn assistant_writes(&mut self, entries: &[project::LogEntry]) {
        let path = self.app.tab().expect("a tab is on screen").path.clone();
        let written = self.app.with_assistant_project(&path, |host, _, reg| {
            // As a delivery of an assistant is taken in.
            let deferred = host.defers_arrivals();
            host.defer_arrivals(false);
            let received = host.receive(entries, reg);
            host.defer_arrivals(deferred);
            assert_eq!(received.exposed, entries.len());
            Ok(())
        });
        assert!(written.is_ok(), "the project is open to assistants");
        self.run(crate::Message::Poll);
        self.frame();
    }

    /// Lets the window read what its assistants sent and answer them, as its timer does.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn poll_assistants(&mut self) {
        self.run(crate::Message::Assistant(crate::assistants::Action::Tick));
        self.frame();
    }

    /// The lines `dump` logs of the connected assistants and their cards.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn assistant_dump(&self) -> Vec<String> {
        self.app.debug_assistant_dump()
    }

    /// Keeps the buttons of a request to join, or of an assistant that asks for access, grey for
    /// `time` after it shows something new.
    pub fn settle_requests_for(&mut self, time: std::time::Duration) {
        self.app.boxes.settle_for(time);
    }

    /// Has the shell try again right away to keep the offline work of the project at `path`, giving
    /// how long it would have waited, `None` when it waits for nothing.
    #[cfg(debug_driver)]
    pub fn end_offline_copy_pause(
        &mut self,
        path: &std::path::Path,
    ) -> Option<std::time::Duration> {
        self.app.sessions.keeping.get_mut(path)?.end_pause()
    }

    /// Writes `change` into the undo history of the part `part` of the project on screen, as its
    /// tab does.
    ///
    /// # Panics
    /// Panics when the project holds no such part or refuses the change.
    pub fn change_part(
        &mut self,
        part: DataId,
        change: modeling_module::persistent_data::ModelingTransaction,
    ) {
        let app = &mut self.app;
        let mut cb = project::ChangeBuilder::from(app.project_view.as_ref());
        app.project_view
            .open_data_by_id::<ModelingModule>(part)
            .expect("the project holds the part")
            .apply_persistent(change, &mut cb);
        app.project
            .apply_changes_in(cb, part, &app.reg)
            .expect("the change applies");
        let view = app.project.create_view(&app.reg);
        app.project_view = Arc::new(view.expect("the change replays"));
        self.run(crate::Message::Poll);
    }

    /// Draws the window once as after a message: its widgets laid out by `renderer`, keeping the
    /// state of those drawn before, and what the view computes before it renders.
    ///
    /// # Panics
    /// Panics when the view fails to compute.
    pub fn draw_window(&mut self, renderer: &mut iced::Renderer) {
        let cache = std::mem::take(&mut self.drawn);
        let ui =
            iced_runtime::UserInterface::build(self.app.view(), self.app.window, cache, renderer);
        self.drawn = ui.into_cache();
        self.frame();
        if let Some(tab) = self.app.tab() {
            let computed = tab.viewport.compute_primitive();
            computed.expect("the view of the tab on screen computes");
        }
    }

    /// How many entries the log of the project on screen holds.
    #[must_use]
    pub const fn log_len(&self) -> usize {
        self.app.project.log_len()
    }

    /// Whether the view of the tab on screen offers the origin planes to pick.
    #[must_use]
    pub fn offers_planes(&self) -> bool {
        use modeling_workspace::viewport::state::PickMode;
        self.app
            .tab()
            .and_then(|tab| tab.viewport.state.plugin_state::<ModelingViewportState>())
            .is_some_and(|state| state.inbox.pick_mode == PickMode::Plane)
    }

    /// How many marks of the tab on screen in History name their change without having looked up
    /// what it did.
    #[must_use]
    pub fn marks_pending(&self) -> usize {
        self.app.history_marks_pending()
    }

    /// Whether History still reads its changes or looks up what those on the timeline did.
    #[must_use]
    pub fn reads_history(&self) -> bool {
        self.app.reads_history() || self.app.lacks_words()
    }

    /// The line the debug driver's `dump` logs of the settings of the app while their box is open.
    #[must_use]
    pub fn settings_dump(&self) -> Option<String> {
        self.app.debug_settings_dump()
    }

    /// The device the shell uses to look for local sessions.
    ///
    /// # Panics
    /// Panics if the device cannot start its network thread.
    pub fn session_device(&mut self) -> &mut session::Device {
        self.app.sessions.device().expect("the network starts")
    }

    /// The lines the debug driver's `dump` logs of the sessions of the shown project.
    #[must_use]
    pub fn session_dump(&self) -> Vec<String> {
        self.app.debug_session_dump()
    }

    /// Whether something a guest of the shown project sent was not read yet.
    pub fn session_has_message(&mut self) -> bool {
        self.app.debug_session_has_message()
    }

    /// Whether sessions have the shell run once a second.
    #[must_use]
    pub fn session_ticks(&self) -> bool {
        self.app.session_ticks().is_some()
    }

    /// Delays the last press on Copy in a lost text notice until the returned reply runs.
    pub fn delay_text_copy(&mut self) -> impl FnOnce(&mut Self, bool) {
        let request = self.app.typed_texts.copy.delay();
        move |shell, done| {
            let reply = crate::typed_text::TypedMessage::Copied(request, done);
            shell.run(crate::Message::TypedText(reply));
        }
    }

    /// Delays the last press on Copy code until the returned reply runs.
    pub fn delay_code_copy(&mut self) -> impl FnOnce(&mut Self, bool) {
        let request = self.app.boxes.copy.delay();
        move |shell, done| {
            let reply = crate::session_boxes::BoxMessage::Copied(request, done);
            shell.run(crate::Message::SessionBox(reply));
        }
    }

    /// What `Copy code` copies in the session box of the shown project.
    #[must_use]
    pub fn session_invitation(&self) -> Option<String> {
        self.app.debug_session_invitation()
    }

    /// What the Join box holds as the code and, where its field shows, as the signaling service
    /// of the host.
    #[must_use]
    pub fn join_fields(&self) -> (String, Option<String>) {
        self.app.debug_join_fields()
    }

    /// The code of the session the shown project hosts.
    #[must_use]
    pub fn session_code(&self) -> Option<String> {
        self.app.debug_session_code()
    }

    /// The lines the debug driver's `dump` logs for the tab on screen in History, none in the
    /// present.
    #[must_use]
    pub fn history_dump(&self) -> Vec<String> {
        self.app.debug_history_dump()
    }

    /// Presses the input of each item by its text, or chooses the text itself where the item has
    /// no such input, all before the review works the first one out.
    ///
    /// # Panics
    /// Panics when no review shows or it has no item of that number with inputs.
    pub fn press_in_review(&mut self, presses: &[(usize, &str)]) {
        for (item, text) in presses {
            let history = self.app.shown_history();
            let review = history.and_then(|history| history.review());
            let field = review.and_then(|review| review.field_of(*item));
            let field = field.expect("the review lists the item with inputs");
            let input = field.inputs.iter().find(|input| input.text == *text);
            let value = input.map_or_else(|| (*text).into(), |input| input.value.clone());
            let press = Box::new((field.item.clone(), value));
            self.app
                .update_review(crate::history_mode::ReviewMessage::Choose(press));
        }
    }

    /// Draws frames until the review of a merge on screen worked out and checked everything.
    ///
    /// # Panics
    /// Panics when that takes longer than 60 s.
    pub fn settle_review(&mut self) {
        let start = std::time::Instant::now();
        while self.catches_up_with_review() {
            assert!(start.elapsed().as_secs() < 60, "the review still works");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Draws a frame of the review of a merge on screen, `false` once nothing of it goes on.
    pub fn catches_up_with_review(&mut self) -> bool {
        let _ = self.app.update(crate::Message::Poll);
        self.frame();
        let _ = self.app.update(crate::Message::Poll);
        let review = self
            .app
            .shown_history()
            .and_then(|history| history.review());
        review.is_some_and(crate::history_mode::MergeReview::unsettled)
    }

    /// The tip of each mark of the timeline, oldest first, empty outside History.
    #[must_use]
    pub fn history_tips(&self) -> Vec<String> {
        self.app.debug_history_tips()
    }

    /// Clicks the window point `at` with the mouse, reaching the view where no widget lies.
    pub fn page_click(&mut self, at: iced::Point) {
        use iced::mouse::{Button, Event};
        for event in [
            Event::CursorMoved { position: at },
            Event::ButtonPressed(Button::Left),
            Event::ButtonReleased(Button::Left),
        ] {
            self.page_event(&iced::Event::Mouse(event));
        }
        self.settle_page();
    }

    /// Taps the window point `at` with a finger, reaching the view where no widget lies.
    pub fn page_tap(&mut self, at: iced::Point) {
        use iced::touch::{Event, Finger};
        let id = Finger(1);
        self.page_event(&iced::Event::Touch(Event::FingerPressed {
            id,
            position: at,
        }));
        self.page_event(&iced::Event::Touch(Event::FingerLifted {
            id,
            position: at,
        }));
        self.settle_page();
    }

    /// Swipes up through a list, keeping its scroll position for the next press.
    pub fn page_swipe_up(&mut self, list: iced::Rectangle) {
        use iced::touch::{Event, Finger};
        let id = Finger(1);
        let at = |fraction: f32| {
            iced::Point::new(list.center_x(), fraction.mul_add(list.height, list.y))
        };
        for event in [
            Event::FingerPressed {
                id,
                position: at(0.9),
            },
            Event::FingerMoved {
                id,
                position: at(0.8),
            },
            Event::FingerMoved {
                id,
                position: at(0.1),
            },
            Event::FingerLifted {
                id,
                position: at(0.1),
            },
        ] {
            self.page_event(&iced::Event::Touch(event));
        }
        self.settle_page();
    }

    /// Presses the key `name` into the focused widget, else to the shell's shortcuts.
    pub fn page_key(&mut self, name: &str) {
        for event in crate::debug_driver::key_press(name, std::iter::empty()) {
            self.page_event(&event);
        }
        self.settle_page();
    }

    /// Types `text` key by key.
    pub fn page_type(&mut self, text: &str) {
        for key in text.chars() {
            self.page_key(&key.to_string());
        }
    }

    /// Where the window shows the point `x`, `y` in millimeters of the sketch being edited.
    ///
    /// # Panics
    /// Panics when no sketch is being edited.
    #[must_use]
    pub fn sketch_point(&self, x: f64, y: f64) -> iced::Point {
        let viewport = &self.app.tab().expect("a tab is on screen").viewport;
        crate::debug_driver::sketch_world(viewport, Point2D::new(x, y))
            .and_then(|world| crate::debug_driver::on_screen(viewport, world))
            .unwrap_or_else(|e| panic!("sketch point {x} {y}: {e}"))
    }

    /// Where the window shows the world point `at` in millimeters.
    ///
    /// # Panics
    /// Panics when the point lies behind the camera.
    #[must_use]
    pub fn world_point(&self, at: [f64; 3]) -> iced::Point {
        let viewport = &self.app.tab().expect("a tab is on screen").viewport;
        crate::debug_driver::on_screen(viewport, at)
            .unwrap_or_else(|e| panic!("world point {at:?}: {e}"))
    }

    /// What the lesson card shows, as the debug driver's `dump` logs it.
    #[must_use]
    pub fn lesson(&self) -> String {
        self.app.debug_lesson()
    }

    /// The text the lesson card shows, with each control it names in brackets.
    #[must_use]
    pub fn lesson_text(&self) -> Option<String> {
        self.app.lesson_text()
    }

    /// What the suggestion bar offers once nothing is selected, as a lesson asks for it.
    ///
    /// # Panics
    /// Panics while no document is on screen.
    #[must_use]
    pub fn deselected_actions(&self) -> Vec<String> {
        let (workspace, show) = self.app.shown_workspace().expect("a document is open");
        workspace.facts(show).deselected
    }

    /// The control of the page the lesson draws a ring around.
    #[must_use]
    pub fn lesson_ring(&self) -> Option<iced::Rectangle> {
        self.app.lesson_ring()
    }

    /// The saved state of the lessons, as the library state on disk holds it.
    #[must_use]
    pub fn saved_lessons(&self) -> workspace_kit::ui::lessons::LessonsState {
        workspace_kit::ui::library::load_state(&self.root).lessons
    }

    /// Where the lesson card lies in the window, `None` while none shows.
    #[must_use]
    pub fn lesson_card(&self) -> Option<iced::Rectangle> {
        self.around_card().card
    }

    /// The texts of the window beside the lesson card with their bounds where they show, also in
    /// a scrolled sheet.
    pub fn texts_beside_card(&mut self) -> Vec<(String, iced::Rectangle)> {
        let mut around = AroundCard::default();
        self.with_page(|ui, renderer, _| ui.operate(renderer, &mut around));
        around.beside
    }

    fn around_card(&self) -> AroundCard {
        let mut renderer = headless_renderer();
        let mut ui = iced_runtime::UserInterface::build(
            self.app.view(),
            self.app.window,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        let mut around = AroundCard::default();
        ui.operate(&renderer, &mut around);
        around
    }

    /// The place of the project at `path`, below the projects folder, in the list
    /// `msg openproject:N` takes.
    ///
    /// # Panics
    /// Panics when no project lies there.
    #[must_use]
    pub fn project_index(&self, path: &str) -> usize {
        let projects = &self.app.home_listing.projects;
        projects
            .iter()
            .position(|project| project.path == self.root.join(path))
            .unwrap_or_else(|| panic!("no project {path}"))
    }

    /// Lays the window out once as drawing it does, which reports the free area of the view.
    pub fn lay_out(&self) {
        let mut renderer = headless_renderer();
        let _ = iced_runtime::UserInterface::build(
            self.app.view(),
            self.app.window,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
    }

    /// Moves the picture of the tab on screen by `x` and `y` of half the view, right and up,
    /// like the pan that keeps the model clear of a dialog.
    ///
    /// # Panics
    /// Panics without a tab on screen.
    pub fn shift_lens(&mut self, x: f32, y: f32) {
        self.app
            .tab()
            .expect("a tab is on screen")
            .viewport
            .state
            .with_plugin_state_mut(|state: &mut ModelingViewportState| {
                state.view.camera.lens_shift += glam::Vec2::new(x, y);
            });
    }

    /// Moves the camera of the tab on screen by `x` and `y` of half the view, right and up, so
    /// it looks at a point as far beside the one before.
    ///
    /// # Panics
    /// Panics without a tab on screen.
    pub fn pan_camera(&mut self, x: f32, y: f32) {
        self.app
            .tab()
            .expect("a tab is on screen")
            .viewport
            .state
            .with_plugin_state_mut(|state: &mut ModelingViewportState| {
                let camera = &mut state.view.camera;
                let half = camera.view_height() / 2.0;
                camera.pan(x * half * camera.aspect, y * half);
            });
    }

    /// The part of the view of the tab on screen its floating panels leave free, in window
    /// pixels, `None` before the window was laid out.
    #[must_use]
    pub fn free_area(&self) -> Option<iced::Rectangle> {
        let viewport = &self.app.tab()?.viewport;
        let bounds = viewport.bounds();
        let free = viewport
            .state
            .plugin_state::<ModelingViewportState>()?
            .inbox
            .free_frame?;
        Some(iced::Rectangle {
            x: free.x.mul_add(bounds.width, bounds.x),
            y: free.y.mul_add(bounds.height, bounds.y),
            width: free.width * bounds.width,
            height: free.height * bounds.height,
        })
    }

    /// Lets the shell catch up after the frame drawn last, as after the next message, then draws
    /// a frame.
    pub fn catch_up(&mut self) {
        let _ = self.app.refresh();
        self.frame();
    }

    /// Moves the project of the tab on screen into `collection`, like the project's menu.
    ///
    /// # Panics
    /// Panics when no tab is on screen.
    pub fn move_project(&mut self, collection: &str) {
        let path = self.project_folder().to_path_buf();
        let _ = self.app.update(crate::Message::Home(
            crate::home::HomeMessage::MoveToCollection(path, collection.to_string()),
        ));
        self.frame();
    }

    /// The folder of the project on screen.
    ///
    /// # Panics
    /// Panics when no tab is on screen.
    #[must_use]
    pub fn project_folder(&self) -> &std::path::Path {
        &self.app.tab().expect("a tab is on screen").path
    }

    /// The number of open document tabs.
    #[must_use]
    pub const fn tabs(&self) -> usize {
        self.app.tabs.len()
    }

    /// The names of the branches of the project on screen, in the order of its list.
    #[must_use]
    pub fn branches(&self) -> Vec<String> {
        self.branch_list().into_iter().map(|b| b.name).collect()
    }

    /// Lets the project on screen take changes or stops it, as a host raises or lowers a guest.
    pub fn set_access(&mut self, access: project::Access) {
        self.app.project.set_access(access);
    }

    /// The name of the open branch of the project on screen.
    ///
    /// # Panics
    /// Panics when the list lacks the open branch.
    #[must_use]
    pub fn open_branch(&self) -> String {
        let open = self.app.project.current_branch();
        self.branch_list()
            .into_iter()
            .find(|b| b.id == open)
            .expect("the open branch is in the list")
            .name
    }

    /// The branch the thumbnails of the project in `folder` show, open or closed.
    #[must_use]
    pub fn thumbnail_branch(&self, folder: &std::path::Path) -> project::BranchId {
        self.app.branch_showing(folder)
    }

    fn branch_list(&self) -> Vec<project::Branch> {
        self.app
            .project
            .branches(&self.app.reg)
            .expect("modules of an open project are registered")
    }

    /// Whether the document on screen has a draft open.
    #[must_use]
    pub fn has_draft(&self) -> bool {
        let branch = self.app.project.current_branch();
        crate::workspaces::shell_drafts(&self.app.project_view, branch)
            .is_ok_and(|kept| !kept.is_empty())
    }

    /// The error of the last failed file operation, `None` once dismissed or over.
    #[must_use]
    pub fn file_error(&self) -> Option<&str> {
        match &self.app.file_error {
            Some((error, false, _)) => Some(error),
            _ => None,
        }
    }

    /// The camera of the tab on screen as it would be saved, `None` before its view exists.
    #[must_use]
    pub fn saved_view(&self) -> Option<modeling_module::persistent_user_data::SavedView> {
        self.app
            .tab()?
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|state| state.saved_view())
    }

    /// Shows `view` on the tab on screen as if the user moved the camera there.
    ///
    /// # Panics
    /// Panics when no tab with a view is on screen.
    pub fn show_camera(&mut self, view: &modeling_module::persistent_user_data::SavedView) {
        self.app
            .tab()
            .expect("a tab is on screen")
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.restore_view(view, Vec::new()))
            .expect("the tab on screen drew a frame");
        self.frame();
    }

    /// Whether the view of the tab on screen picks and grabs at touch density, `None` without
    /// a tab.
    #[must_use]
    pub fn view_touch_density(&self) -> Option<bool> {
        self.app
            .tab()?
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|state| state.inbox.touch_density)
    }

    /// Whether the view of the tab on screen lights a face or edge under the pointer.
    #[must_use]
    pub fn view_lights(&self) -> bool {
        self.app
            .tab()
            .and_then(|tab| tab.viewport.state.plugin_state::<ModelingViewportState>())
            .is_some_and(|state| state.view.hovered.is_some())
    }
}

/// A renderer that lays widgets out without a window, texts in the font of the app, which every
/// platform has.
///
/// # Panics
/// Panics when it does not start.
#[must_use]
pub fn headless_renderer() -> iced::Renderer {
    static FONTS: std::sync::Once = std::sync::Once::new();
    FONTS.call_once(icara::fonts::load);
    iced::futures::executor::block_on(<iced::Renderer as iced::advanced::renderer::Headless>::new(
        icara::fonts::SANS,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless")
}

/// The label of the year, month and day `date` under the timeline of History on the day `today`.
#[must_use]
pub fn history_day(date: (i32, u32, u32), today: (i32, u32, u32)) -> String {
    let local = |(year, month, day)| workspace_kit::local_time::Local {
        year,
        month,
        day,
        hour: 0,
        minute: 30,
    };
    local(date).day(local(today))
}

/// Copies the folder `from` with everything in it to `to`.
fn copy_folder(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).expect("the temporary folder is writable");
    for entry in std::fs::read_dir(from).expect("the folder reads") {
        let entry = entry.expect("the folder reads");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("the folder reads").is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("the file copies");
        }
    }
}

/// Collects every text the widget tree shows.
struct Texts<'a>(&'a mut Vec<String>);

impl iced::advanced::widget::Operation for Texts<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn text(&mut self, _id: Option<&iced::widget::Id>, _bounds: iced::Rectangle, text: &str) {
        self.0.push(text.to_owned());
    }
}

/// Finds the lesson card and the texts outside of it.
#[derive(Default)]
struct AroundCard {
    card: Option<iced::Rectangle>,
    /// The next widgets are the content of the card.
    inside: bool,
    /// How far the next widgets, the content of a scrolling one, are scrolled.
    scrolled: iced::Vector,
    /// How far everything around the visited widgets is scrolled.
    offset: iced::Vector,
    beside: Vec<(String, iced::Rectangle)>,
}

impl iced::advanced::widget::Operation for AroundCard {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        let around = self.offset;
        self.offset = around + std::mem::take(&mut self.scrolled);
        if !std::mem::take(&mut self.inside) {
            operate(self);
        }
        self.offset = around;
    }

    fn scrollable(
        &mut self,
        _id: Option<&iced::widget::Id>,
        _bounds: iced::Rectangle,
        _content: iced::Rectangle,
        translation: iced::Vector,
        _state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        self.scrolled = translation;
    }

    fn container(&mut self, id: Option<&iced::widget::Id>, bounds: iced::Rectangle) {
        if id == Some(&iced::widget::Id::new(crate::lessons::CARD_ID)) {
            self.card = Some(bounds);
            self.inside = true;
        }
    }

    fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: iced::Rectangle, text: &str) {
        self.beside.push((text.to_owned(), bounds - self.offset));
    }
}

/// Finds the bounds of the text fields, only those with `id` when it is given.
struct FindFields {
    id: Option<iced::widget::Id>,
    found: Vec<iced::Rectangle>,
}

impl iced::advanced::widget::Operation for FindFields {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn text_input(
        &mut self,
        id: Option<&iced::widget::Id>,
        bounds: iced::Rectangle,
        _state: &mut dyn iced::advanced::widget::operation::TextInput,
    ) {
        if self.id.is_none() || id == self.id.as_ref() {
            self.found.push(bounds);
        }
    }
}

/// Finds the bounds of the first text reading `label`.
struct FindText<'a> {
    label: &'a str,
    found: Option<iced::Rectangle>,
    /// Finds the last text in the order the layers stack them, else the first one.
    topmost: bool,
}

/// Collects the middle of every text, field and button of the widget tree.
struct Centers(Vec<iced::Point>);

impl iced::advanced::widget::Operation for Centers {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn container(&mut self, _id: Option<&iced::widget::Id>, bounds: iced::Rectangle) {
        self.0.push(bounds.center());
    }

    fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: iced::Rectangle, _text: &str) {
        self.0.push(bounds.center());
    }

    fn text_input(
        &mut self,
        _id: Option<&iced::widget::Id>,
        bounds: iced::Rectangle,
        _state: &mut dyn iced::advanced::widget::operation::TextInput,
    ) {
        self.0.push(bounds.center());
    }
}

impl iced::advanced::widget::Operation for FindText<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: iced::Rectangle, text: &str) {
        if (self.topmost || self.found.is_none()) && text == self.label {
            self.found = Some(bounds);
        }
    }
}

impl Default for ShellHarness {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ShellHarness {
    fn drop(&mut self) {
        // The test may end the process next, which destroys the statics a running build uses.
        workspace_kit::background::finish();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The press the held key `name` sends again.
fn key_repeat(name: &str) -> iced::Event {
    let [_, mut event, _] = crate::debug_driver::key_press(name, std::iter::empty());
    if let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { repeat, .. }) = &mut event {
        *repeat = true;
    }
    event
}

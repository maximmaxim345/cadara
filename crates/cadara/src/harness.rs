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

use crate::layout::{Page, SizeClass};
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

/// The window the harness lays the document page out in.
const WINDOW: iced::Size = iced::Size::new(1280.0, 800.0);

/// The size the open dialog measures, as a floating dialog of a few rows.
const DIALOG: iced::Size = iced::Size::new(crate::DIALOG_WIDTH, 300.0);

/// How many frames the view gets to finish a camera move before an action returns.
const SETTLE_FRAMES: usize = 8;

/// The modules a harness's projects hold and the kinds of document it opens, on both sides.
pub struct Kinds {
    pub registry: ModuleRegistry,
    pub builds: model_cache::Kinds,
    pub workspaces: workspace_kit::kinds::Kinds,
}

impl Default for Kinds {
    /// The app's own.
    fn default() -> Self {
        Self {
            registry: modules::registry(),
            builds: modules::kinds(),
            workspaces: crate::workspaces::kinds(),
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
    /// The page holds the side panels in the left column, once [`Self::show_side_panels`] asked.
    side_panels: bool,
}

/// Work of the view's background outputs or of model builds, held until the harness lands it.
#[derive(Default)]
struct HeldWork {
    work: std::sync::Mutex<Vec<Box<dyn FnOnce() + Send>>>,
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
}

impl HeldWork {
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

/// The widget tree of the workspace's layers and dialog between events.
struct Ui {
    cache: Option<iced_runtime::user_interface::Cache>,
    renderer: Option<iced::Renderer>,
    cursor: iced::Point,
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
            kind.create(blank, cb, path.try_into().expect("a valid document path"))
        })
    }

    /// Opens `data` of the project saved in the project folder `folder`, without its kept drafts.
    ///
    /// # Panics
    /// Panics when the project does not load or holds no such data.
    #[must_use]
    pub fn load(folder: &std::path::Path, data: DataId) -> Self {
        Self::open_project(Kinds::default(), |reg, user| {
            let log = std::fs::read(storage::layout::log_path(folder))
                .expect("the project folder holds a log");
            let mut project = storage::files::deserialize_project(&log, reg)
                .expect("the project folder holds a project");
            user.write_as(&mut project);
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

    /// Opens `data` of the `.cadara` archive `archive` with the attachments it holds, read with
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
        let root = std::env::temp_dir().join(format!("cadara-harness-{}", uuid::Uuid::new_v4()));
        let path = root.join("Project");
        std::fs::create_dir_all(&path).expect("the temporary folder is writable");
        std::env::set_var("CADARA_PROJECTS_DIR", &root);
        let Kinds {
            registry: reg,
            builds,
            workspaces,
        } = kinds;
        let mut user = CurrentUser::default();
        user.store(&root, iced::time::Instant::now())
            .expect("the temporary folder is writable");
        let (project, document, data) = load(&reg, &user);
        let view = Arc::new(project.create_view(&reg).expect("modules are registered"));
        let cache = Arc::new(model_cache::ModelCache::new(builds));
        let workspace = workspaces
            .workspace(&view, &cache, data)
            .expect("the document's kind has a workspace");
        let viewport = workspace.viewport(&view);
        let layout = Page {
            class: SizeClass::of(WINDOW),
            landscape: true,
            window: WINDOW,
            panels: true,
            toolbar: 0.0,
            sheet_collapsed: false,
            sheet_full: false,
            safe_area: iced::Padding::ZERO,
            history: false,
            review: false,
            review_height: 0.0,
            branches: crate::history_mode::Shape::default(),
        }
        .layout();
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
            layout,
            measured: None,
            held: None,
            side_panels: false,
            ui: Ui {
                cache: Some(iced_runtime::user_interface::Cache::default()),
                renderer: Some(
                    iced::futures::executor::block_on(
                        <iced::Renderer as iced::advanced::renderer::Headless>::new(
                            iced::Font::DEFAULT,
                            iced::Pixels(16.0),
                            Some("tiny-skia"),
                        ),
                    )
                    .expect("tiny-skia renders headless"),
                ),
                cursor: iced::Point::ORIGIN,
            },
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
        let center = iced::Point::new(WINDOW.width / 2.0, WINDOW.height / 2.0);
        self.pointer(iced::mouse::Event::CursorMoved { position: center }, center);
        self.settle();
    }

    /// Runs the debug driver message `msg NAME`, as the shell runs `undo`, `redo` and `escape`.
    ///
    /// # Panics
    /// Panics when the workspace has no message of that name.
    pub fn msg(&mut self, name: &str) {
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
        self.refresh();
        self.settle();
    }

    /// Hands `message` to the workspace on screen, as the shell routes a workspace's message.
    pub fn send(&mut self, message: WorkspaceMessage) {
        let _ = self.with_workspace(|workspace, lend| workspace.update(lend, message));
        self.refresh();
        self.settle();
    }

    /// Presses the character `key` no widget takes, which runs the workspace's shortcut for it.
    pub fn key(&mut self, key: &str) {
        let key = iced::keyboard::Key::Character(key.into());
        let message =
            self.workspace
                .shortcut(self.show(), &key, iced::keyboard::Modifiers::empty());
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
        self.workspace = present.into_read_only();
        self.refresh();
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
        for event in crate::debug_driver::key_press(name, std::iter::empty()) {
            self.ui_event(&event);
        }
        self.settle();
    }

    /// Types `text` key by key.
    pub fn ui_type(&mut self, text: &str) {
        for key in text.chars() {
            self.ui_key(&key.to_string());
        }
    }

    /// The bounds of the text field `id` on the page, while it shows.
    pub fn ui_field(&mut self, id: &str) -> Option<iced::Rectangle> {
        self.find_fields(Some(iced::widget::Id::from(id.to_owned())))
            .into_iter()
            .next()
    }

    /// The bounds of the first text on the page reading `text`, while it shows.
    pub fn ui_text(&mut self, text: &str) -> Option<iced::Rectangle> {
        struct Find<'a> {
            text: &'a str,
            found: Option<iced::Rectangle>,
        }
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
                bounds: iced::Rectangle,
                text: &str,
            ) {
                if self.found.is_none() && text == self.text {
                    self.found = Some(bounds);
                }
            }
        }
        let mut find = Find { text, found: None };
        self.operate(&mut find);
        find.found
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

    fn find_fields(&mut self, id: Option<iced::widget::Id>) -> Vec<iced::Rectangle> {
        struct Find {
            id: Option<iced::widget::Id>,
            found: Vec<iced::Rectangle>,
        }
        impl iced::advanced::widget::Operation for Find {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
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
        let mut find = Find {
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
                    iced::widget::column(panels.side)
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
                iced::widget::container(dialog.content.floating(width))
                    .padding(iced::Padding::ZERO.top(at.y).left(at.x))
                    .into(),
            );
        }
        layers.extend(panels.overlays);
        iced::widget::stack(layers)
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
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
        let mut renderer = self.ui.renderer.take().expect("the renderer is back");
        let cache = self.ui.cache.take().expect("the cache is back");
        let mut messages = Vec::new();
        let (cache, status) = {
            let mut ui =
                iced_runtime::UserInterface::build(self.page(), WINDOW, cache, &mut renderer);
            let (_, status) = ui.update(
                std::slice::from_ref(event),
                iced::mouse::Cursor::Available(cursor),
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            (ui.into_cache(), status)
        };
        self.ui.cache = Some(cache);
        self.ui.renderer = Some(renderer);
        let ignored = status.first() == Some(&iced::event::Status::Ignored);
        match event {
            iced::Event::Mouse(_) if ignored => self.event(event, cursor),
            iced::Event::Keyboard(Event::KeyPressed { key, modifiers, .. }) if ignored => {
                let shortcut = self.workspace.shortcut(self.show(), key, *modifiers);
                let primary = workspace_kit::modifiers::primary_held(*modifiers);
                if let Some(message) = shortcut {
                    messages.push(message);
                } else if *key == Key::Named(Named::Escape) {
                    self.with_workspace(WorkspaceState::escape);
                    self.refresh();
                } else if primary && *key == Key::Character("z".into()) {
                    self.with_workspace(|workspace, lend| workspace.undo(lend, modifiers.shift()));
                    self.refresh();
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
        while let Some(Some(action)) = stream.next().now_or_never() {
            match action {
                iced_runtime::Action::Output(message) => self.update(message),
                iced_runtime::Action::Widget(mut operation) => loop {
                    self.operate(operation.as_mut());
                    match operation.finish() {
                        iced::advanced::widget::operation::Outcome::Chain(next) => {
                            operation = next;
                        }
                        _ => break,
                    }
                },
                _ => {}
            }
        }
    }

    /// Lays the page out like the window after a frame, so widgets that went away lose their state.
    fn lay_out(&mut self) {
        let mut renderer = self.ui.renderer.take().expect("the renderer is back");
        let cache = self.ui.cache.take().expect("the cache is back");
        let cache = iced_runtime::UserInterface::build(self.page(), WINDOW, cache, &mut renderer)
            .into_cache();
        self.ui.cache = Some(cache);
        self.ui.renderer = Some(renderer);
    }

    /// Applies `operation` to the widgets of the page.
    fn operate(&mut self, operation: &mut dyn iced::advanced::widget::Operation) {
        let mut renderer = self.ui.renderer.take().expect("the renderer is back");
        let cache = self.ui.cache.take().expect("the cache is back");
        let cache = {
            let mut ui =
                iced_runtime::UserInterface::build(self.page(), WINDOW, cache, &mut renderer);
            ui.operate(&renderer, operation);
            ui.into_cache()
        };
        self.ui.cache = Some(cache);
        self.ui.renderer = Some(renderer);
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
        let middle = iced::Point::new(WINDOW.width / 2.0, WINDOW.height / 2.0);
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

    /// Releases the left button where the pointer rests.
    pub fn release(&mut self) {
        let at = self.cursor();
        self.pointer(
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left),
            at,
        );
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

    /// What the tips of Undo and Redo name.
    #[must_use]
    pub fn history_names(&self) -> (Option<String>, Option<String>) {
        let history = self.workspace.history(self.show());
        (history.undo_name, history.redo_name)
    }

    /// Undoes, or redoes for `redo`, like `msg undo`, returning the notice naming what changed.
    pub fn undo_notice(&mut self, redo: bool) -> Option<String> {
        let notice = self.with_workspace(|workspace, lend| workspace.undo(lend, redo));
        self.refresh();
        self.settle();
        notice
    }

    /// Takes the notices the workspace asked the shell to show since the last call.
    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// The notice the workspace shows at the bottom of the page.
    #[must_use]
    pub fn notice(&self) -> Option<String> {
        self.workspace.panels(self.show()).notice
    }

    #[must_use]
    pub const fn project(&self) -> &Project {
        &self.project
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
        self.event(&iced::Event::Mouse(event), at);
    }

    fn event(&mut self, event: &iced::Event, at: iced::Point) {
        let bounds = iced::Rectangle::new(iced::Point::ORIGIN, WINDOW);
        let _ =
            self.viewport
                .update_at(event, bounds, iced::mouse::Cursor::Available(at), self.now);
        self.refresh();
    }

    /// Draws a frame like the window after every message, then more until the camera stands
    /// still, each late enough to end any camera move.
    fn settle(&mut self) {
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
            let resized = (self.measured != Some(dialog.key))
                .then_some(dialog.resized)
                .flatten()
                .map(|resized| resized(DIALOG));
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
            read_only: self.workspace.read_only(),
            export_stamp: None,
        };
        let result = call(&mut self.workspace, lend);
        self.notices
            .extend(requests.into_iter().filter_map(|request| match request {
                workspace::Request::Notice(notice) => Some(notice),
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
}

impl ShellHarness {
    /// Starts the shell on a fresh projects folder, like the app on its first launch.
    ///
    /// # Panics
    /// Panics when the temporary folder cannot be created.
    #[must_use]
    pub fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cadara-shell-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("the temporary folder is writable");
        std::env::set_var("CADARA_PROJECTS_DIR", &root);
        Self {
            root,
            app: crate::App::new(),
            held: None,
        }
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
        Self {
            root,
            app: crate::App::new(),
            held: None,
        }
    }

    /// Lets the shell run until no build runs and the tab on screen draws what landed, like the
    /// debug driver's `wait`.
    ///
    /// # Panics
    /// Panics when something still runs after 30 s.
    pub fn settle(&mut self) {
        self.settle_but(|_| false, false);
    }

    /// Like [`Self::settle`], but every frame also computes what the view draws, as the window
    /// does before it renders. Only then does the view of a part edited in place run its host's
    /// chain, and with it the builds to the end the host starts with the draft.
    ///
    /// # Panics
    /// Panics when something still runs after 30 s or the view fails to compute.
    pub fn settle_drawn(&mut self) {
        self.settle_but(|_| false, true);
    }

    /// Like [`Self::settle_drawn`], but without waiting for the camera. A sketch's camera waits
    /// for the free area of the view, which only a window that lays out its panels reports.
    ///
    /// # Panics
    /// Panics when a build still runs after 30 s or the view fails to compute.
    pub fn settle_builds(&mut self) {
        self.settle_but(|running| running == "the camera animation", true);
    }

    fn settle_but(&mut self, ignored: impl Fn(&str) -> bool, draw: bool) {
        let start = std::time::Instant::now();
        let mut quiet = 0;
        while quiet < 3 {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(30),
                "the shell still runs {:?}",
                self.app.debug_busy()
            );
            self.run(crate::Message::ModelLanded);
            self.frame();
            if draw {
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
        use iced::mouse::{Button, Event};
        let bounds = iced::Rectangle::with_size(self.app.window);
        let moved = iced::Point::new(at.x + 1.0, at.y);
        for (event, cursor) in [
            (Event::CursorMoved { position: at }, at),
            (Event::ButtonPressed(Button::Left), at),
            (Event::CursorMoved { position: moved }, moved),
            (Event::ButtonReleased(Button::Left), moved),
        ] {
            let changed = self
                .app
                .tab()
                .expect("a tab is on screen")
                .viewport
                .update_at(
                    &iced::Event::Mouse(event),
                    bounds,
                    iced::mouse::Cursor::Available(cursor),
                    iced::time::Instant::now(),
                );
            if changed {
                self.run(crate::Message::ViewportChanged);
            }
        }
        self.frame();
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

    /// How many document tabs are open.
    #[must_use]
    pub const fn tab_count(&self) -> usize {
        self.app.tabs.len()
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

    /// The project the tab on screen shows, as it stands.
    #[must_use]
    pub fn project_view(&self) -> Option<std::sync::Arc<project::ProjectView>> {
        self.app.project_view_of(&self.app.tab()?.path).cloned()
    }

    /// The shell's notice, as the tab on screen shows it.
    #[must_use]
    pub fn notice(&self) -> Option<String> {
        self.app
            .shell_notice
            .as_ref()
            .filter(|(_, _, tab)| *tab == self.app.tab().map(|tab| tab.data))
            .map(|(text, _, _)| text.clone())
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
        let path = self.app.tab().expect("a tab is on screen").path.clone();
        self.app
            .edit_project(&path, None, |view, cb| {
                view.open_data_by_id::<assembly_module::AssemblyModule>(assembly)
                    .expect("the project holds the assembly")
                    .apply_persistent(change, cb);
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

    /// Quits the shell and starts it again on the same projects folder.
    pub fn restart(&mut self) {
        self.app = crate::App::new();
    }

    /// A second window of the app, started on the same projects folder.
    #[must_use]
    pub fn another_window(&self) -> Self {
        Self {
            root: self.root.clone(),
            app: crate::App::new(),
            held: None,
        }
    }

    /// Writes the project of the `.cadara` archive `archive` into the project folder `name` of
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

    /// Makes the model builds of the documents opened from now on in the project on screen,
    /// which needs one open already, wait for [`Self::land_builds`]. The first build of each
    /// data runs at once, as no other model can stand in.
    pub fn hold_builds(&mut self) {
        let held = Arc::new(HeldWork::default());
        self.app.model_cache = Arc::new(model_cache::ModelCache::in_background(
            modules::kinds(),
            held.clone(),
        ));
        self.held = Some(held);
    }

    /// Runs the builds held back since [`Self::hold_builds`] and those the view asks for once
    /// they landed, then draws until it shows what they made.
    pub fn land_builds(&mut self) {
        self.settle_view();
        while self.held.as_ref().is_some_and(|held| held.land()) {
            self.settle_view();
        }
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

    /// The projects folder the shell started on.
    #[must_use]
    pub fn projects_dir(&self) -> &std::path::Path {
        &self.root
    }

    /// Hands the shell `event` as the window does when no widget takes it, then draws a frame.
    pub fn event(&mut self, event: &iced::Event) {
        if let Some(message) = crate::keys::app_event(event, iced::event::Status::Ignored) {
            let _ = self.app.update(message);
        }
        self.frame();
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
    /// 50 frames.
    pub fn comes_to_rest(&mut self) -> bool {
        let mut renderer = headless_renderer();
        let mut cache = iced_runtime::user_interface::Cache::default();
        for _ in 0..50 {
            let mut messages = Vec::new();
            let mut ui = iced_runtime::UserInterface::build(
                self.app.view(),
                self.app.window,
                cache,
                &mut renderer,
            );
            let frame = iced::window::Event::RedrawRequested(iced::time::Instant::now());
            let _ = ui.update(
                &[iced::Event::Window(frame)],
                iced::mouse::Cursor::Unavailable,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            cache = ui.into_cache();
            if messages.is_empty() {
                return true;
            }
            for message in messages {
                self.run(message);
            }
        }
        false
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

        self.app.shown_row = None;
        let task = self.app.reveal_branch_row();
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
        self.event(&iced::Event::Window(iced::window::Event::Resized(
            iced::Size::new(width, height),
        )));
    }

    /// Runs `msg density:on` or `msg density:off`.
    pub fn density(&mut self, on: bool) {
        self.app.force_touch_density(on);
        if !on {
            icara::density::set_touched(false);
        }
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

    /// The name of the kind of the tab on screen, like `Part`, `None` on the Projects page.
    #[must_use]
    pub fn tab_kind(&self) -> Option<&'static str> {
        (self.app.active_tab == crate::home::ActiveTab::Document)
            .then(|| self.app.tab())
            .flatten()
            .map(|tab| tab.workspace.kind().label())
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

    fn text_center(&self, label: &str) -> iced::Point {
        self.text_bounds(label)
            .unwrap_or_else(|| panic!("the window shows no text `{label}`"))
            .center()
    }

    /// Where the window shows the text `label`, the first one in the order its layers stack them,
    /// also one scrolled out of sight.
    #[must_use]
    pub fn text_bounds(&self, label: &str) -> Option<iced::Rectangle> {
        let mut find = FindText { label, found: None };
        self.operate(&mut find);
        find.found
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

    /// The tools the tool search lists for `text`, each with whether it takes a press.
    #[must_use]
    pub fn found_tools(&self, text: &str) -> Vec<(String, bool)> {
        self.app
            .found_tools(text)
            .into_iter()
            .map(|tool| (tool.label, tool.on_press.is_some()))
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
        struct Count(usize);
        impl iced::advanced::widget::Operation for Count {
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
                _state: &mut dyn iced::advanced::widget::operation::TextInput,
            ) {
                self.0 += 1;
            }
        }
        let mut count = Count(0);
        self.operate(&mut count);
        count.0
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

    /// Presses and releases `button` at the window point `at` `times` times in one go, runs the
    /// messages it sends and what their tasks send at once, then draws a frame.
    fn press_at(&mut self, at: iced::Point, button: iced::mouse::Button, times: usize) {
        use iced::mouse::Event;
        let mut renderer = headless_renderer();
        let mut messages = Vec::new();
        {
            let mut ui = iced_runtime::UserInterface::build(
                self.app.view(),
                self.app.window,
                iced_runtime::user_interface::Cache::default(),
                &mut renderer,
            );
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
            let _ = ui.update(
                &events,
                iced::mouse::Cursor::Available(at),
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

    /// Runs `message` and the messages its task sends without waiting.
    fn run(&mut self, message: crate::Message) {
        let task = self.app.update(message);
        self.run_task(task);
    }

    /// Runs the messages `task` sends without waiting.
    fn run_task(&mut self, task: iced::Task<crate::Message>) {
        use iced::futures::{FutureExt, StreamExt};
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            return;
        };
        while let Some(Some(action)) = stream.next().now_or_never() {
            if let iced_runtime::Action::Output(message) = action {
                self.run(message);
            }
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

    /// The branch a thumbnail of `data` is stored under, by the project that holds
    /// it, open or closed.
    #[must_use]
    pub fn thumbnail_branch(&self, data: DataId) -> project::BranchId {
        self.app.branch_showing(data)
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
}

fn headless_renderer() -> iced::Renderer {
    iced::futures::executor::block_on(<iced::Renderer as iced::advanced::renderer::Headless>::new(
        iced::Font::DEFAULT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renders headless")
}

/// The label of the year, month and day `date` under the timeline of History on the day `today`.
#[must_use]
pub fn history_day(date: (i32, u32, u32), today: (i32, u32, u32)) -> String {
    let local = |(year, month, day)| crate::history_mode::Local {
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

/// Finds the bounds of the first text reading `label`.
struct FindText<'a> {
    label: &'a str,
    found: Option<iced::Rectangle>,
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
        if self.found.is_none() && text == self.label {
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

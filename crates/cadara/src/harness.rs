//! A workspace without a window, for the tests in `crates/cadara/tests/`.
//!
//! [`WorkspaceHarness`] holds what the shell lends the workspace of a tab and runs
//! it through the shell's own dispatch: the debug driver's `msg` names and
//! `dump` lines, and pointer events through the view like `click sketch X Y`.

use crate::layout::{Page, SizeClass};
use crate::part::PartSession;
use crate::workspaces::{Lend, Show, WorkspaceState};
use modeling_module::operation::sketch::Point2D;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{DataId, DocumentId, ModuleRegistry, Project, ProjectView};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// The window the harness lays the document page out in.
const WINDOW: iced::Size = iced::Size::new(1280.0, 800.0);

/// The size the open dialog measures, as a floating dialog of a few rows.
const DIALOG: iced::Size = iced::Size::new(crate::DIALOG_WIDTH, 300.0);

/// How many frames the view gets to finish a camera move before an action returns.
const SETTLE_FRAMES: usize = 8;

/// A document of a new project, open as the tab on screen.
pub struct WorkspaceHarness {
    /// Projects root of this harness, removed when it drops.
    root: PathBuf,
    path: PathBuf,
    reg: ModuleRegistry,
    project: Project,
    view: Arc<ProjectView>,
    document: DocumentId,
    data: DataId,
    cache: Arc<model_cache::ModelCache>,
    workspace: WorkspaceState,
    viewport: viewport::Viewport,
    part: PartSession,
    assembly: crate::assembly::Shared,
    thumbnails: HashMap<DataId, iced::widget::image::Handle>,
    layout: workspace::Layout,
    /// The key of the dialog last measured.
    measured: Option<u64>,
}

impl WorkspaceHarness {
    /// Opens an empty Part.
    #[must_use]
    pub fn part() -> Self {
        Self::open(|blank, cb| {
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
        Self::open(|blank, cb| {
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

    /// Opens `data` of the project saved in the project folder `folder`, without its kept drafts.
    ///
    /// # Panics
    /// Panics when the project does not load or holds no such data.
    #[must_use]
    pub fn load(folder: &std::path::Path, data: DataId) -> Self {
        Self::open_project(|reg| {
            let log = std::fs::read(crate::ui::library::log_path(folder))
                .expect("the project folder holds a log");
            let project = crate::ui::files::deserialize_project(&log, reg)
                .expect("the project folder holds a project");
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

    /// Opens the document `create` adds to a new project.
    fn open(
        create: impl FnOnce(&ProjectView, &mut project::ChangeBuilder) -> (DocumentId, DataId),
    ) -> Self {
        Self::open_project(|reg| {
            let mut project = Project::new();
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
    fn open_project(load: impl FnOnce(&ModuleRegistry) -> (Project, DocumentId, DataId)) -> Self {
        let root = std::env::temp_dir().join(format!("cadara-harness-{}", uuid::Uuid::new_v4()));
        let path = root.join("Project");
        std::fs::create_dir_all(&path).expect("the temporary folder is writable");
        std::env::set_var("CADARA_PROJECTS_DIR", &root);
        let reg = modules::registry();
        let (project, document, data) = load(&reg);
        let view = Arc::new(project.create_view(&reg).expect("modules are registered"));
        let cache = Arc::new(model_cache::ModelCache::new());
        let workspace =
            WorkspaceState::new(&view, &cache, data).expect("the document's kind has a workspace");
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
        }
        .layout();
        let mut harness = Self {
            root,
            path,
            reg,
            project,
            view,
            document,
            data,
            cache,
            workspace,
            viewport,
            part: PartSession::new(
                &crate::ui::library::LibraryState::default(),
                crate::ui::recovery::PreviewGuards::default(),
            ),
            assembly: crate::assembly::Shared::default(),
            thumbnails: HashMap::new(),
            layout,
            measured: None,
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
        self.workspace = WorkspaceState::new(&self.view, &self.cache, self.data)
            .expect("the document's kind has a workspace");
        self.viewport = self.workspace.viewport(&self.view);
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
            "escape" => self.with_workspace(WorkspaceState::escape),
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
        use iced::widget::shader::Program;
        let bounds = iced::Rectangle::new(iced::Point::ORIGIN, WINDOW);
        self.viewport.program(()).update(
            &mut (),
            event,
            bounds,
            iced::mouse::Cursor::Available(at),
        );
        self.refresh();
    }

    /// Draws a frame like the window after every message, then more until the camera stands
    /// still, each late enough to end any camera move.
    fn settle(&mut self) {
        let mut at = iced::time::Instant::now();
        for _ in 0..SETTLE_FRAMES {
            self.measure_dialog();
            let cursor = self
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .map_or(iced::Point::ORIGIN, |s| s.view.cursor_position);
            let frame = iced::Event::Window(iced::window::Event::RedrawRequested(at));
            self.event(&frame, cursor);
            let moving = self
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .is_some_and(|s| s.view.view_animation.is_some() || s.view.sketch_view_pending);
            if !moving {
                return;
            }
            at += std::time::Duration::from_secs(60);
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

    fn refresh(&mut self) {
        let _ = self.with_workspace(WorkspaceState::refresh);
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
            part: &mut self.part,
            assembly: &mut self.assembly,
            thumbnails: &self.thumbnails,
            loading: false,
            shown: true,
            layout: self.layout,
            requests: &mut requests,
        };
        call(&mut self.workspace, lend)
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
            part: &self.part,
            assembly: &self.assembly,
            thumbnails: &self.thumbnails,
            loading: false,
            shown: true,
            layout: self.layout,
        }
    }
}

impl Drop for WorkspaceHarness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

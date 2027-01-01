//! Document tabs: several documents open at once, each keeping its own
//! viewport and workspace while another tab shows.

use crate::layout::{SizeClass, FINISH_WIDTH, PHONE_ROW};
use crate::project_io::ErrorOn;
use crate::{home, App, Message};
use iced::time::{Duration, Instant};
use model_mesh::mesh_cache::MeshCache;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use workspace_kit::kinds::{Kind, WorkspaceState};

/// One open tab: a data of a document and the workspace editing it.
pub struct Tab {
    /// Project folder holding the document.
    pub path: PathBuf,
    pub document: project::DocumentId,
    /// The data the tab edits, a part edited in place while `host` is set.
    pub data: project::DataId,
    pub workspace: WorkspaceState,
    /// The assembly whose tab this is while it edits one of its parts in place.
    pub host: Option<Box<Host>>,
    pub viewport: viewport::Viewport,
    /// Draft in the document title's rename field, `None` while idle.
    pub doc_rename: Option<String>,
    /// Open title or toolbar menu and where it opens.
    pub menu: Option<(ShellMenu, iced::Point)>,
    /// What the tab says once it is on screen again, as when editing in place ended off screen.
    pub notice: Option<String>,
    /// The earlier state the tab shows in History, `None` in the present.
    pub history: Option<Box<crate::history_mode::HistoryMode>>,
    /// Duplicate of the title menu opened it.
    pub duplicated: bool,
    /// The camera the tab had before a switch of branch, shown once its view exists.
    pub kept_view: Option<modeling_module::persistent_user_data::SavedView>,
    /// The instance or copy a tab of an assembly was opened for, selected once its view exists.
    pub selects: Option<uuid::Uuid>,
    pub scene: Scene,
}

/// How long a tab is off screen before it lets go of its scene.
const HIDDEN_FOR: Duration = Duration::from_secs(60);

/// What the view of a tab holds of its last frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scene {
    OnScreen,
    /// Off screen since then, still holding it.
    Hidden(Instant),
    /// Off screen for a while, which only the scene of a part outlives.
    Settled,
}

/// The assembly a tab's data is edited inside, kept as it was for returning to it.
pub struct Host {
    pub document: project::DocumentId,
    /// The assembly and the instance edited inside it.
    pub at: workspace::InPlace,
    pub workspace: WorkspaceState,
    /// The assembly's viewport with its camera and selection, as it was left.
    pub viewport: viewport::Viewport,
    /// Where the instance sat when the part's view was last moved to it.
    pub placement: nalgebra::Isometry3<f64>,
    /// The assembly's camera the part's view takes over once it has its state.
    pub camera: Option<HostCamera>,
    /// The names of the part and what leads to it, for the notice once one of them is gone.
    pub names: crate::in_place::Names,
    /// What each instance leading to the part placed when editing it began, the part last.
    pub sources: Vec<project::DataId>,
    /// The part had an open draft when last seen, which an undo of its deletion brings back.
    pub drafted: bool,
    /// The parts around it a notice already said are only shown.
    pub explained: std::collections::BTreeSet<Vec<uuid::Uuid>>,
}

/// The camera of an assembly, and whether it is orthographic.
pub type HostCamera = (modeling_workspace::viewport::camera::Camera, bool);

/// What a tab shows: the project folder and the data edited, since a copy of a project holds
/// the same data ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub path: PathBuf,
    pub data: project::DataId,
}

impl Tab {
    pub fn shown(&self) -> Shown {
        Shown {
            path: self.path.clone(),
            data: self.data,
        }
    }

    /// The tab survives editing in place, and imports can share its data id.
    pub fn home_key(&self) -> Shown {
        Shown {
            path: self.path.clone(),
            data: self.home().1,
        }
    }

    /// Checks the key without cloning the folder on every comparison.
    pub fn has_home(&self, key: &Shown) -> bool {
        self.path == key.path && self.home().1 == key.data
    }

    /// The document and data the tab belongs to: its assembly's while it edits a part in place,
    /// its own while it reviews a merge in another one.
    pub fn home(&self) -> (project::DocumentId, project::DataId) {
        let host = self
            .host
            .as_ref()
            .map(|host| (host.document, host.at.around));
        let history = self.history.as_ref();
        host.or_else(|| history.and_then(|history| history.home()))
            .unwrap_or((self.document, self.data))
    }

    /// The instance whose overrides the foreground model uses.
    pub fn placed(&self) -> Option<model_cache::Placed> {
        self.host.as_ref().map(|host| model_cache::Placed {
            host: host.at.host,
            instance: host.at.instance,
        })
    }

    /// Where the tab's part is edited in place, `None` in its own tab.
    pub fn in_place(&self) -> Option<workspace::InPlace> {
        self.host.as_ref().map(|host| host.at.clone())
    }
}

/// What a tab shows: its project, document, data and where that is edited in place.
pub type OnScreen = (
    PathBuf,
    project::DocumentId,
    project::DataId,
    Option<workspace::InPlace>,
);

/// What an open menu of the shell belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellMenu {
    Title,
    /// A dropdown of the toolbar.
    Toolbar(icara::Dropdown),
    /// The branches of the project, in History.
    Branches,
}

impl Tab {
    /// A tab of `data` in `document`, `None` when no workspace edits it.
    pub(crate) fn new(
        kinds: &workspace_kit::kinds::Kinds,
        path: &Path,
        view: &Arc<project::ProjectView>,
        cache: &Arc<model_cache::ModelCache>,
        document: project::DocumentId,
        data: project::DataId,
    ) -> Option<Self> {
        let workspace = kinds.workspace(view, cache, data)?;
        let viewport = workspace.viewport(view);
        #[cfg(not(target_arch = "wasm32"))]
        viewport
            .state
            .set_spawner(workspace_kit::background::spawner());
        Some(Self {
            path: path.to_path_buf(),
            document,
            data,
            workspace,
            host: None,
            viewport,
            doc_rename: None,
            menu: None,
            notice: None,
            history: None,
            duplicated: false,
            kept_view: None,
            selects: None,
            scene: Scene::OnScreen,
        })
    }
}

/// The inline part `data` of `view`: its assembly, its name and the assembly's name.
pub fn inline_in(
    view: &project::ProjectView,
    data: project::DataId,
) -> Option<(project::DataId, String, String)> {
    let (host, name) = workspace_kit::documents::inline_host(view, data)?;
    let host_name = view
        .open_document(view.owner_of(host)?)?
        .name()
        .into_owned();
    Some((host, name, host_name))
}

/// Width the Projects tab takes before the document tabs.
const PROJECTS_TAB_SPACE: f32 = 130.0;
/// Space between tabs.
const TAB_GAP: f32 = 4.0;

/// Height of the row of tabs, without the strip's top padding.
pub const STRIP_HEIGHT: f32 = icara::tab::TAB_HEIGHT;

/// Tab strip interactions.
#[derive(Debug, Clone, Copy)]
pub enum TabMessage {
    Press(usize),
    Enter(usize),
    Exit(usize),
    Release,
    Close(usize),
    CloseActive,
    /// Opens the document closed last again.
    Reopen,
    /// Opens the menu of the tab at this index, or of the bar beside the document tabs, at this
    /// window position.
    OpenMenu(Option<usize>, iced::Point),
    CloseMenu,
    Cycle(bool),
    Jump(usize),
    CancelDrag,
    /// Wheel over the strip, `true` scrolls toward later tabs.
    Scroll(bool),
    /// New width of the strip.
    Resized(f32),
    /// Opens or closes the document switcher's list.
    ToggleSwitcher,
    /// A sideways swipe on the document switcher, `true` toward later tabs.
    Swipe(bool),
}

/// Tab strip state beyond the tabs themselves.
#[derive(Debug, Default)]
pub struct TabStrip {
    /// Tab being dragged, and the order before the drag for Esc.
    pub drag: Option<(usize, Vec<Shown>)>,
    /// First tab shown when they do not all fit.
    pub first: usize,
    /// Width of the strip, as last laid out.
    width: f32,
    /// The document switcher's list is open.
    pub switcher: bool,
    /// Documents closed in this session, the last one at the end.
    pub closed: Vec<crate::reopen::ClosedTab>,
    pub menu: Option<crate::reopen::TabMenu>,
}

impl TabStrip {
    /// Width of each of `count` document tabs, and how many of them fit.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "tab counts and pixel widths are small positive numbers"
    )]
    fn layout(&self, count: usize) -> (f32, usize) {
        let available = self.width - PROJECTS_TAB_SPACE;
        let width = (available / count.max(1) as f32 - TAB_GAP)
            .clamp(icara::tab::min_width(), icara::tab::TAB_MAX_WIDTH);
        (width, ((available / (width + TAB_GAP)) as usize).max(1))
    }

    /// Moves the first shown tab just enough to show `active`.
    pub(crate) fn reveal(&mut self, active: Option<usize>, count: usize) {
        self.first = visible_start(self.first, active, self.layout(count).1, count);
    }
}

impl App {
    /// The tab on screen, `None` while no tab is open.
    pub(crate) fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active_doc?)
    }

    /// The document on screen, its data and where that is edited in place, `None` on the
    /// Projects page.
    pub(crate) fn on_screen(&self) -> Option<OnScreen> {
        let tab = self
            .tab()
            .filter(|_| self.active_tab == crate::home::ActiveTab::Document)?;
        Some((tab.path.clone(), tab.document, tab.data, tab.in_place()))
    }

    pub(crate) fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active_doc?)
    }

    /// Notes which tabs are off screen at `now`, and lets those hidden for a while go of their scene.
    pub(crate) fn let_hidden_scenes_go(&mut self, now: Instant) {
        let shown = self
            .active_doc
            .filter(|_| self.active_tab == home::ActiveTab::Document);
        for index in 0..self.tabs.len() {
            let scene = match self.tabs[index].scene {
                _ if shown == Some(index) => Scene::OnScreen,
                Scene::OnScreen => Scene::Hidden(now),
                Scene::Hidden(since)
                    if now.duration_since(since) >= HIDDEN_FOR
                        && self.let_scene_go(&self.tabs[index]) =>
                {
                    Scene::Settled
                }
                scene => scene,
            };
            self.tabs[index].scene = scene;
        }
    }

    /// Drops the scene of `tab` if it shows an assembly, whose mesh holds a copy of every placed
    /// part and is quick to make again. The mesh of a part takes longer than its size is worth.
    /// The view of a part edited in place draws its assembly too, so both go.
    /// `false` when it has to try again later.
    fn let_scene_go(&self, tab: &Tab) -> bool {
        let Some(cache) = self
            .model_cache_of(&tab.path)
            .filter(|cache| cache.places_others(tab.home().1))
        else {
            return true;
        };
        let host = tab.host.iter().map(|host| &host.viewport);
        for viewport in host.chain([&tab.viewport]) {
            viewport.state.drop_scene();
        }
        let dropped = cache.attached::<MeshCache>().drop_placed();
        if dropped {
            workspace_kit::background::return_freed_memory();
        }
        dropped
    }

    /// Whether a tab off screen may still let its scene go.
    pub(crate) fn hides_scene(&self) -> bool {
        self.tabs
            .iter()
            .any(|tab| matches!(tab.scene, Scene::Hidden(_)))
    }

    /// Opens the primary data of a document in a tab, or shows its tab when already open.
    pub(crate) fn open_tab(&mut self, path: &Path, document: project::DocumentId) {
        if !self.ensure_open(path) {
            return;
        }
        let Some(data) = self
            .project_view_of(path)
            .and_then(|view| Some(view.open_document(document)?.primary()))
        else {
            return;
        };
        self.open_data(path, document, data);
    }

    /// Opens `data` like [`Self::open_data`] with the comments of everyone listed.
    pub(crate) fn open_comments(&mut self, path: &Path, data: project::DataId) {
        let Some(view) = self.project_view_of(path) else {
            return;
        };
        let (document, kind) = (view.owner_of(data), view.module_of(data));
        if let Some(document) = document {
            self.open_data(path, document, data);
        }
        if let Some(kind) = kind.and_then(crate::workspaces::kind_of) {
            if let Some(shared) = self.shared.get_mut(&kind.module()) {
                kind.show_all_comments(&mut **shared);
            }
        }
    }

    /// Opens `data` of a document in a tab, or shows its tab when already open.
    pub(crate) fn open_data(
        &mut self,
        path: &Path,
        document: project::DocumentId,
        data: project::DataId,
    ) {
        self.open_data_at(path, document, data, self.tabs.len());
    }

    /// Opens `data` of a document in a tab at `index` of the tab bar, or at its end when it has
    /// fewer tabs, or shows its tab when already open.
    pub(crate) fn open_data_at(
        &mut self,
        path: &Path,
        document: project::DocumentId,
        data: project::DataId,
        index: usize,
    ) {
        self.close_drawer();
        if let Some(index) = self
            .tabs
            .iter()
            .position(|t| t.path == path && t.home().1 == data)
        {
            self.switch_tab(index);
            return;
        }
        if !self.ensure_open(path) {
            return;
        }
        let (Some(view), Some(cache)) = (
            self.project_view_of(path).cloned(),
            self.model_cache_of(path).cloned(),
        ) else {
            return;
        };
        cache.read_again(&view, data);
        let Some(tab) = Tab::new(
            &crate::workspaces::kinds(),
            path,
            &view,
            &cache,
            document,
            data,
        ) else {
            self.report_file_error("This document holds no design to open.".into());
            return;
        };
        self.forget_closed(path, data);
        let index = index.min(self.tabs.len());
        self.tabs.insert(index, tab);
        if let Some(active) = self.active_doc.as_mut().filter(|active| **active >= index) {
            *active += 1;
        }
        self.switch_tab(index);
    }

    /// Shows the tab at `index`, sending the one on screen to the background.
    pub(crate) fn switch_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let tab = &self.tabs[index];
        let (path, (document, data)) = (tab.path.clone(), tab.home());
        self.note_document_opened(&path, document, data);
        let from_projects = self.active_tab == home::ActiveTab::Projects;
        self.active_tab = home::ActiveTab::Document;
        self.home.menu = None;
        self.cancel_deletions();
        if self.active_doc == Some(index) {
            if from_projects {
                self.with_workspace(WorkspaceState::enter);
            }
            return;
        }
        self.leave_tab();
        self.refresh_shown_thumbnail();
        if !self.activate_project(&path) {
            return;
        }
        self.active_doc = Some(index);
        self.tab_strip.reveal(self.active_doc, self.tabs.len());
        self.with_workspace(WorkspaceState::enter);
        // A tab in History shows its copy, which its workspace hands its viewport.
        if self.tabs[index].history.is_none() {
            let view = self.project_view.clone();
            self.tabs[index].viewport.update(view);
        }
        self.sync_retained_images();
    }

    /// Sends the tab on screen to the background or lets it close. In History its own workspace
    /// saves its camera too, which nothing else would before the tab closes.
    fn leave_tab(&mut self) {
        self.with_workspace(WorkspaceState::leave);
        if self.tab().is_some_and(|tab| tab.history.is_some()) {
            self.in_present(|app| app.with_workspace(WorkspaceState::leave));
        }
    }

    /// Makes the open project at `path` the one the App fields edit, `false` when it is not open.
    fn activate_project(&mut self, path: &Path) -> bool {
        if self.project_path() == Some(path) {
            return true;
        }
        let Some(index) = self
            .open_projects
            .iter()
            .position(|p| p.autosave.path() == path)
        else {
            return false;
        };
        let incoming = self.open_projects.swap_remove(index);
        let project = std::mem::replace(&mut self.project, incoming.project);
        let view = std::mem::replace(&mut self.project_view, incoming.view);
        let cache = std::mem::replace(&mut self.model_cache, incoming.cache);
        if let Some(autosave) = self.autosave.replace(incoming.autosave) {
            self.open_projects.push(crate::project_io::OpenProject {
                project,
                view,
                cache,
                autosave,
                compared: false,
            });
        }
        true
    }

    /// Closes the tabs of the project at `path` and drops it without writing, since its folder is gone.
    pub(crate) fn drop_deleted_project(&mut self, path: &Path) {
        self.released.remove(path);
        self.end_deleted_session(path);
        if self.project_path() == Some(path) {
            self.leave_tab();
            self.show_no_document();
        }
        self.open_projects
            .retain(|open| open.autosave.path() != path);
        self.forget_thumbnails(path);
        for index in (0..self.tabs.len()).rev() {
            if self.tabs[index].path == path {
                self.keep_export(index, true);
                let closing = self.tabs.remove(index);
                self.drop_messages_of(&closing.shown());
                if let Some(active) = &mut self.active_doc {
                    if *active > index {
                        *active -= 1;
                    }
                }
            }
        }
        self.tab_strip.reveal(self.active_doc, self.tabs.len());
        self.end_messages_of_deleted_project();
    }

    /// Replaces the App fields with an empty project that no tab shows.
    pub(crate) fn show_no_document(&mut self) {
        let (project, view) = Self::blank_project(&self.reg);
        let cache = self.builds.model_cache();
        let project = std::mem::replace(&mut self.project, project);
        let old_view = std::mem::replace(&mut self.project_view, view);
        let old_cache = std::mem::replace(&mut self.model_cache, cache);
        if let Some(autosave) = self.autosave.take() {
            self.open_projects.push(crate::project_io::OpenProject {
                project,
                view: old_view,
                cache: old_cache,
                autosave,
                compared: false,
            });
        }
        self.active_doc = None;
        self.active_tab = home::ActiveTab::Projects;
        self.refresh_forgotten_thumbnails();
    }

    /// Closes the tab at `index`, showing its right neighbor, else its left
    /// one, else no document.
    pub(crate) fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        // The tab's own workspace saves its camera from before History.
        self.close_history(index);
        self.keep_export(index, true);
        self.close_workspace(index);
        let closing = &self.tabs[index];
        let (closing_path, closing_data) = (closing.path.clone(), closing.data);
        self.refresh_with_users(&closing_path, closing_data);
        if self.active_doc == Some(index) {
            self.leave_tab();
            let next = if index + 1 < self.tabs.len() {
                Some(index + 1)
            } else {
                index.checked_sub(1)
            };
            let was_showing = self.active_tab == home::ActiveTab::Document;
            match next {
                Some(next) => {
                    self.switch_tab(next);
                    if !was_showing {
                        self.show_projects_page();
                    }
                }
                None => self.show_no_document(),
            }
        }
        let closed = self.tabs.remove(index);
        if let (Some(host), Some(cache)) = (&closed.host, self.model_cache_of(&closing_path)) {
            cache.release_hosting(host.at.around, &host.at.way, host.at.host);
        }
        let home = closed.home();
        drop(closed);
        for data in [closing_data, home.1] {
            self.drop_messages_of(&Shown {
                path: closing_path.clone(),
                data,
            });
        }
        self.note_closed(closing_path, home, index);
        if let Some(active) = &mut self.active_doc {
            if *active > index {
                *active -= 1;
            }
        }
        self.tab_strip.reveal(self.active_doc, self.tabs.len());
        self.release_unused_projects();
    }

    /// Drops the error and the notice of the tab showing `closed`, so they don't show when it opens again.
    fn drop_messages_of(&mut self, closed: &Shown) {
        if matches!(&self.file_error, Some((_, _, ErrorOn::Tab(on))) if on == closed) {
            self.file_error = None;
        }
        if self
            .shell_notice
            .as_ref()
            .is_some_and(|(_, _, on)| on.as_ref() == Some(closed))
        {
            self.shell_notice = None;
        }
    }

    /// Follows tabs whose data moved into another document, and closes those whose document or data is gone.
    pub(crate) fn close_vanished_tabs(&mut self) {
        self.follow_closed_owners();
        let owners: Vec<_> = self
            .tabs
            .iter()
            .map(|tab| {
                let view = self.project_view_of(&tab.path);
                (
                    view.and_then(|view| view.owner_of(tab.data)),
                    view.zip(tab.host.as_ref())
                        .and_then(|(view, host)| view.owner_of(host.at.around)),
                )
            })
            .collect();
        for (tab, (owner, host_owner)) in self.tabs.iter_mut().zip(owners) {
            // A review can show another document than the tab's.
            let own = tab.host.is_some() || tab.home().1 == tab.data;
            if let Some(owner) = owner.filter(|_| own) {
                tab.document = owner;
                if let Some(history) = &mut tab.history {
                    history.set_home(owner);
                }
            }
            if let (Some(host), Some(owner)) = (&mut tab.host, host_owner) {
                host.document = owner;
            }
        }
        let vanished: Vec<bool> = self
            .tabs
            .iter()
            .map(|tab| {
                let (document, data) = tab.home();
                self.project_view_of(&tab.path).is_none_or(|view| {
                    view.open_document(document).is_none() || view.module_of(data).is_none()
                })
            })
            .collect();
        // The workspace of a vanished tab can't read its data to leave, and has nothing to save.
        let shown = self.active_doc.filter(|&active| vanished[active]);
        if let Some(shown) = shown {
            // Closes what History shows over the page while its tab still counts as shown.
            self.close_history(shown);
            self.active_doc = None;
        }
        for index in (0..vanished.len()).rev().filter(|&i| vanished[i]) {
            self.close_tab(index);
        }
        let Some(shown) = shown else {
            return;
        };
        let before = vanished[..shown].iter().filter(|gone| !**gone).count();
        let next = if before < self.tabs.len() {
            Some(before)
        } else {
            before.checked_sub(1)
        };
        let was_showing = self.active_tab == home::ActiveTab::Document;
        match next {
            Some(next) => {
                self.switch_tab(next);
                if !was_showing {
                    self.show_projects_page();
                }
            }
            None => self.show_no_document(),
        }
    }

    pub(crate) fn update_tabs(&mut self, message: TabMessage) {
        // Esc reaches the menu after the drag it cancels.
        if !matches!(
            message,
            TabMessage::Enter(_)
                | TabMessage::Exit(_)
                | TabMessage::Release
                | TabMessage::CancelDrag
                | TabMessage::Resized(_)
        ) {
            self.tab_strip.menu = None;
        }
        match message {
            TabMessage::Press(index) => {
                self.switch_tab(index);
                self.tab_strip.drag = Some((index, self.tab_order()));
            }
            TabMessage::Exit(index) => self.row_over_tab(index, false),
            TabMessage::Enter(index) => {
                self.row_over_tab(index, true);
                let Some((dragged, _)) = &mut self.tab_strip.drag else {
                    return;
                };
                if *dragged == index || index >= self.tabs.len() {
                    return;
                }
                let from = *dragged;
                let tab = self.tabs.remove(from);
                self.tabs.insert(index, tab);
                *dragged = index;
                self.active_doc = self.active_doc.map(|a| moved_index(a, from, index));
                self.tab_strip.reveal(self.active_doc, self.tabs.len());
            }
            TabMessage::Release => self.tab_strip.drag = None,
            TabMessage::ToggleSwitcher => self.tab_strip.switcher = !self.tab_strip.switcher,
            TabMessage::Swipe(later) => {
                let count = self.tabs.len() + 1;
                let current = match self.active_tab {
                    home::ActiveTab::Projects => 0,
                    home::ActiveTab::Document => self.active_doc.map_or(0, |a| a + 1),
                };
                let next = if later {
                    (current + 1).min(count - 1)
                } else {
                    current.saturating_sub(1)
                };
                self.show_tab_slot(next);
            }
            TabMessage::Close(index) => {
                self.close_tab(index);
                if self.tabs.is_empty() {
                    self.tab_strip.switcher = false;
                }
            }
            TabMessage::CloseActive => {
                if self.active_tab == home::ActiveTab::Document {
                    if let Some(index) = self.active_doc {
                        self.close_tab(index);
                    }
                }
            }
            TabMessage::Reopen => {
                self.tab_strip.switcher = false;
                self.reopen_closed();
            }
            TabMessage::OpenMenu(index, at) => self.open_tab_menu(index, at),
            TabMessage::CloseMenu => {}
            TabMessage::Cycle(forward) => {
                let count = self.tabs.len() + 1;
                let current = match self.active_tab {
                    home::ActiveTab::Projects => 0,
                    home::ActiveTab::Document => self.active_doc.map_or(0, |a| a + 1),
                };
                let next = if forward {
                    (current + 1) % count
                } else {
                    (current + count - 1) % count
                };
                self.show_tab_slot(next);
            }
            TabMessage::Jump(slot) => {
                self.tab_strip.switcher = false;
                self.show_tab_slot(slot);
            }
            TabMessage::CancelDrag => self.cancel_tab_drag(),
            TabMessage::Resized(width) => {
                self.tab_strip.width = width;
                self.tab_strip.reveal(self.active_doc, self.tabs.len());
            }
            TabMessage::Scroll(later) => {
                let strip = &mut self.tab_strip;
                let last_start = self
                    .tabs
                    .len()
                    .saturating_sub(strip.layout(self.tabs.len()).1);
                strip.first = if later {
                    (strip.first + 1).min(last_start)
                } else {
                    strip.first.saturating_sub(1)
                };
            }
        }
    }

    /// Puts the Projects page on screen, sending the shown document tab to the background.
    pub(crate) fn show_projects_page(&mut self) {
        if self.active_tab == home::ActiveTab::Document {
            self.leave_tab();
            self.refresh_shown_thumbnail();
        }
        self.active_tab = home::ActiveTab::Projects;
        self.refresh_forgotten_thumbnails();
        self.look_at_library();
    }

    /// Shows the Projects tab for slot 0, otherwise document tab `slot - 1`.
    fn show_tab_slot(&mut self, slot: usize) {
        if slot == 0 {
            self.show_projects_page();
            self.rescan();
        } else {
            self.switch_tab(slot - 1);
        }
    }

    fn tab_order(&self) -> Vec<Shown> {
        self.tabs.iter().map(Tab::home_key).collect()
    }

    /// Esc during a tab drag puts the tabs back in their old order.
    pub(crate) fn cancel_tab_drag(&mut self) {
        let Some((_, order)) = self.tab_strip.drag.take() else {
            return;
        };
        let active = self.active_doc.map(|a| self.tabs[a].home_key());
        self.tabs
            .sort_by_key(|tab| order.iter().position(|key| tab.has_home(key)));
        self.active_doc =
            active.and_then(|key| self.tabs.iter().position(|tab| tab.has_home(&key)));
    }

    /// Tells the view which image files the open documents show, so switching tabs keeps them decoded.
    pub(crate) fn sync_retained_images(&self) {
        use modeling_module::operation::ModelingOperation;
        let retained: std::collections::BTreeSet<project::AttachmentId> = self
            .tabs
            .iter()
            .filter_map(|tab| {
                let (_, view) = self.project_of(&tab.path)?;
                Some(
                    view.open_data_by_id::<modeling_module::ModelingModule>(tab.data)?
                        .persistent,
                )
            })
            .flat_map(modeling_module::persistent_data::PersistentData::steps)
            .filter_map(|step| match &step.operation {
                ModelingOperation::ReferenceImage(image) => Some(image.image),
                _ => None,
            })
            .collect();
        let Some(tab) = self.tab() else {
            return;
        };
        tab.viewport.state.with_plugin_state_mut(
            |s: &mut modeling_workspace::viewport::state::ModelingViewportState| {
                if s.inbox.retained_images != retained {
                    s.inbox.retained_images = retained;
                }
            },
        );
    }

    /// The thumbnail of a tab's data, or the icon of its kind.
    fn tab_preview(&self, tab: &Tab) -> iced::Element<'static, Message> {
        let data = tab.home().1;
        let kind = self
            .project_view_of(&tab.path)
            .and_then(|view| view.module_of(data))
            .and_then(crate::workspaces::kind_of);
        self.preview(&tab.path, Some(data), kind, 26.0, 16.0)
    }

    /// The inline part a tab edits: its assembly, its name and the assembly's name.
    pub(crate) fn inline_of(&self, tab: &Tab) -> Option<(project::DataId, String, String)> {
        inline_in(self.project_view_of(&tab.path)?, tab.data)
    }

    /// Name of a tab: its document's, or `Leg (in Table)` for an inline part, its assembly's
    /// while it edits a part in place.
    pub(crate) fn tab_name(&self, tab: &Tab) -> String {
        let (document, data) = tab.home();
        let view = self.project_view_of(&tab.path);
        if let Some((_, name, host)) = view.and_then(|view| inline_in(view, data)) {
            return format!("{name} (in {host})");
        }
        view.and_then(|v| v.open_document(document).map(|d| d.name().into_owned()))
            .unwrap_or_default()
    }

    fn tab_kept(&self, tab: &Tab) -> bool {
        self.project_view_of(&tab.path)
            .is_some_and(|view| crate::workspaces::kinds().has_draft(view, tab.home().1))
    }

    /// `Project / Folder` path of a tab.
    fn tab_location(&self, tab: &Tab) -> String {
        let project = workspace_kit::ui::library::project_name(&tab.path);
        let folder = self.project_view_of(&tab.path).and_then(|v| {
            v.open_document(tab.home().0)?
                .path()
                .map(project::Path::parent)
        });
        std::iter::once(project)
            .chain(
                folder
                    .iter()
                    .flat_map(workspace_kit::ui::library::folder_names),
            )
            .collect::<Vec<_>>()
            .join(" / ")
    }

    /// `Collection / Project / Folder` path of a tab, for its tooltip.
    fn tab_place(&self, tab: &Tab) -> String {
        let location = self.tab_location(tab);
        match self.home_listing.project(&tab.path) {
            Some(card) => format!("{} / {location}", card.collection),
            None => location,
        }
    }

    /// The Projects tab followed by every document tab.
    pub(crate) fn tab_bar(&self) -> iced::Element<'_, Message> {
        let strip = self.tab_strip();
        #[cfg(not(target_arch = "wasm32"))]
        if self.assistants.enabled() {
            let open = Message::Assistant(crate::assistants::Action::Open);
            return iced::widget::row![
                strip,
                icara::link_button(self.assistants.indicator(), Some(open))
            ]
            .align_y(iced::Center)
            .into();
        }
        strip
    }

    /// The sensor measures only the space available for tabs.
    fn tab_strip(&self) -> iced::Element<'_, Message> {
        let on_projects = self.active_tab == home::ActiveTab::Projects;
        let target = match self.landing() {
            Some((crate::place_drop::Landing::Tab(index), Ok(_))) => Some(index),
            _ => None,
        };
        let entries: Vec<(String, bool, String, bool, iced::Element<'_, Message>)> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                (
                    self.tab_name(tab),
                    self.tab_kept(tab),
                    [Some(self.tab_name(tab)), Some(self.tab_place(tab))]
                        .into_iter()
                        .flatten()
                        .chain(
                            self.open_branch_name(&tab.path)
                                .map(|b| format!("Branch {b}")),
                        )
                        .collect::<Vec<_>>()
                        .join("\n"),
                    !on_projects && self.active_doc == Some(index),
                    self.tab_preview(tab),
                )
            })
            .collect();
        let (width, fitting) = self.tab_strip.layout(entries.len());
        let start = self
            .tab_strip
            .first
            .min(entries.len().saturating_sub(fitting));
        // The ring on the outermost tab in view brings the one beyond it in, with room for a tab
        // in between so it doesn't scroll back and forth.
        let count = entries.len();
        let beyond = |index: usize| {
            let end = start + fitting;
            if fitting < 3 {
                None
            } else if index == start && start > 0 {
                Some(false)
            } else {
                (index + 1 == end && end < count).then_some(true)
            }
        };
        let names: Vec<String> = entries.iter().map(|entry| entry.0.clone()).collect();
        let alike = |index: usize| {
            let before = names[..index].iter();
            before.filter(|name| **name == names[index]).count()
        };
        let mut tabs = iced::widget::row![].spacing(TAB_GAP);
        let row_dragged = self.home.drag.as_ref().is_some_and(|d| d.moved);
        for (index, (name, kept, tip, active, preview)) in
            entries.into_iter().enumerate().skip(start).take(fitting)
        {
            let tab = icara::document_tab(
                name.as_str(),
                Message::Tab(TabMessage::Press(index)),
                Message::Tab(TabMessage::Close(index)),
            )
            .lead(preview)
            .kept(kept)
            .active(active)
            .width(width)
            .drop_target(target == Some(index))
            .on_enter(Message::Tab(TabMessage::Enter(index)))
            .on_exit(Message::Tab(TabMessage::Exit(index)))
            .on_key_press(Message::Tab(TabMessage::Jump(index + 1)))
            .alike(alike(index))
            .on_ring_maybe(beyond(index).map(|later| Message::Tab(TabMessage::Scroll(later))))
            .on_menu(move |at| Message::Tab(TabMessage::OpenMenu(Some(index), at)));
            // Tips would cover the dragged row and the reason a tab refuses it.
            tabs = tabs.push(if row_dragged {
                tab.into()
            } else {
                icara::tooltip(tab, tip)
            });
        }
        let strip = iced::widget::row![
            // Lets a long press through to the menu of the bar.
            icara::finger_tap(icara::tab(
                "Projects",
                on_projects,
                Some(Message::Home(home::HomeMessage::Show))
            )),
            iced::widget::mouse_area(iced::widget::container(tabs).id(icara::NO_CONTROL))
                .on_scroll(|delta| {
                    let lines = match delta {
                        iced::mouse::ScrollDelta::Lines { x, y } => x + y,
                        iced::mouse::ScrollDelta::Pixels { x, y } => (x + y) / 40.0,
                    };
                    Message::Tab(TabMessage::Scroll(lines < 0.0))
                }),
        ]
        .spacing(TAB_GAP)
        .width(iced::Length::Fill);
        let strip =
            icara::tap_area(strip).on_menu(|at| Message::Tab(TabMessage::OpenMenu(None, at)));
        iced::widget::sensor(strip)
            .on_show(|size| Message::Tab(TabMessage::Resized(size.width)))
            .on_resize(|size| Message::Tab(TabMessage::Resized(size.width)))
            .into()
    }

    /// The floating button naming the document on screen, or Projects, which opens the switcher,
    /// its name clipped on a phone held upright to leave room for the `finish` button of a sketch.
    /// While a part is edited in place the button back to its assembly takes that room.
    pub(crate) fn switcher_button(&self, finish: bool) -> iced::Element<'_, Message> {
        let page = self.page();
        let upright = page.class == SizeClass::Phone && !page.landscape;
        let (glyph, name) = match (self.active_tab, self.tab()) {
            (home::ActiveTab::Document, Some(tab)) => (
                Kind::placeholder(
                    self.project_view_of(&tab.path)
                        .and_then(|view| view.module_of(tab.data))
                        .and_then(crate::workspaces::kind_of),
                ),
                if tab.host.is_some() {
                    // The button back to the assembly takes the room of the name there.
                    if upright {
                        String::new()
                    } else {
                        self.document_name()
                    }
                } else {
                    self.tab_name(tab)
                },
            ),
            _ => (icara::Icon::Folder, "Projects".to_string()),
        };
        let max_label = if upright {
            let finish = if finish { FINISH_WIDTH } else { 0.0 };
            (page.window.width - PHONE_ROW - finish).clamp(0.0, 90.0)
        } else {
            150.0
        };
        #[cfg(not(target_arch = "wasm32"))]
        let name = if self.assistants.enabled() {
            format!("{} · {name}", self.assistants.indicator())
        } else {
            name
        };
        let button = icara::floating_menu_button(
            "Open documents",
            glyph,
            name,
            max_label,
            Message::Tab(TabMessage::ToggleSwitcher),
        );
        icara::swipe(
            iced::widget::container(button).id(icara::NO_CONTROL),
            |later| Message::Tab(TabMessage::Swipe(later)),
        )
    }

    /// Where the switcher says `tab` named `name` lies, when another tab shares the name: its project and folder, after its collection when another project shares those too.
    fn switcher_place(&self, tab: &Tab, name: &str) -> Option<String> {
        let mut shared = self
            .tabs
            .iter()
            .filter(|other| self.tab_name(other) == name);
        shared.clone().nth(1)?;
        let location = self.tab_location(tab);
        let twin =
            shared.any(|other| other.path != tab.path && self.tab_location(other) == location);
        Some(
            match self.home_listing.project(&tab.path).filter(|_| twin) {
                Some(card) => format!("{} / {location}", card.collection),
                None => location,
            },
        )
    }

    /// The floating `buttons` with the switcher among them, its list open above them.
    pub(crate) fn with_switcher_list<'a>(
        &'a self,
        buttons: iced::widget::Row<'a, Message>,
    ) -> iced::Element<'a, Message> {
        let margin = workspace_kit::view_frame::FLOAT_MARGIN;
        let safe = self.safe_area;
        icara::open_above(
            buttons,
            self.switcher_list(),
            self.window,
            iced::Padding {
                top: safe.top + margin,
                right: safe.right + margin,
                bottom: safe.bottom + margin,
                left: safe.left + margin,
            },
            Message::Tab(TabMessage::ToggleSwitcher),
        )
    }

    /// The open documents with Projects first, while the switcher is open.
    fn switcher_list(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{container, row, text};
        use iced::Length::Fill;
        if !self.tab_strip.switcher {
            return None;
        }
        let entry = |lead: iced::Element<'static, Message>,
                     name: String,
                     place: Option<String>,
                     kept: bool,
                     active: bool,
                     slot: usize,
                     close: Option<usize>| {
            let label_name = name.clone();
            let names = iced::widget::column![text(name).size(icara::theme::TEXT_ROW)]
                .push(place.map(|place| {
                    container(icara::ellipsized_middle(place, icara::theme::TEXT_SMALL)).style(
                        |_| container::Style {
                            text_color: Some(icara::theme::DIMMED_INK),
                            ..container::Style::default()
                        },
                    )
                }))
                .width(Fill);
            let label = row![lead, names]
                .push(kept.then(|| icara::inline_icon(icara::Icon::Draft, 14.0)))
                .spacing(8)
                .align_y(iced::Alignment::Center);
            let pick = icara::button(label)
                .style(move |_theme, status| {
                    icara::theme::button_style(status, active, 0.0, icara::theme::RADIUS_SM)
                })
                .padding([icara::density::padding(6.0, 18.0), 8.0])
                .width(Fill)
                .name(label_name)
                .on_press(Message::Tab(TabMessage::Jump(slot)));
            row![icara::finger_tap(pick)]
                .push(close.map(|index| {
                    icara::hit_area(icara::icon_button(
                        icara::Icon::Close,
                        Some(Message::Tab(TabMessage::Close(index))),
                    ))
                }))
                .spacing(4)
                .align_y(iced::Alignment::Center)
                .into()
        };
        let on_projects = self.active_tab == home::ActiveTab::Projects;
        let rows = std::iter::once(entry(
            icara::inline_icon(icara::Icon::Folder, 18.0),
            "Projects".into(),
            None,
            false,
            on_projects,
            0,
            None,
        ))
        .chain(self.tabs.iter().enumerate().map(|(index, tab)| {
            let name = self.tab_name(tab);
            let place = self.switcher_place(tab, &name);
            entry(
                self.tab_preview(tab),
                name,
                place,
                self.tab_kept(tab),
                !on_projects && self.active_doc == Some(index),
                index + 1,
                Some(index),
            )
        }));
        let list = container(icara::scrollable(
            iced::widget::column(rows.collect::<Vec<_>>())
                .push(self.reopen_row())
                .spacing(2),
        ))
        .style(icara::theme::panel_style)
        .padding(6)
        .width(280)
        .max_height(420);
        Some(icara::shield(icara::focus::dropdown(
            list,
            0,
            Message::Tab(TabMessage::ToggleSwitcher),
        )))
    }
}

/// Tab shortcuts that no focused field took, and the release ending a tab drag.
pub fn subscription() -> iced::Subscription<Message> {
    iced::event::listen_with(|event, status, _window| event_message(&event, status))
}

/// The tab message bound to an event.
pub fn event_message(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    use iced::keyboard::{key::Named, Event as Key, Key as K};
    use iced::touch::Event::{FingerLifted, FingerLost};
    let message = match event {
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))
        | iced::Event::Touch(FingerLifted { .. } | FingerLost { .. }) => TabMessage::Release,
        iced::Event::Keyboard(Key::KeyPressed { key, modifiers, .. })
            if status == iced::event::Status::Ignored =>
        {
            let primary = icara::modifiers::primary_held(*modifiers);
            match key.as_ref() {
                K::Named(Named::Escape) => TabMessage::CancelDrag,
                K::Named(Named::Tab) if modifiers.control() => {
                    TabMessage::Cycle(!modifiers.shift())
                }
                K::Character("w") if primary => TabMessage::CloseActive,
                K::Character(c) if primary && modifiers.shift() && c.eq_ignore_ascii_case("t") => {
                    TabMessage::Reopen
                }
                K::Character(digit) if primary => {
                    TabMessage::Jump(digit.parse::<usize>().ok().filter(|d| *d > 0)?)
                }
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(Message::Tab(message))
}

/// First tab shown when `fitting` of `count` tabs fit: `first`, moved just
/// enough to keep the active tab in view.
fn visible_start(first: usize, active: Option<usize>, fitting: usize, count: usize) -> usize {
    let mut start = first.min(count.saturating_sub(fitting));
    if let Some(active) = active {
        if active < start {
            start = active;
        } else if active >= start + fitting {
            start = active + 1 - fitting;
        }
    }
    start
}

/// Where the tab at `index` lands after the tab at `from` moved to `to`.
const fn moved_index(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < index && index <= to {
        index - 1
    } else if to <= index && index < from {
        index + 1
    } else {
        index
    }
}

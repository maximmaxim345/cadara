//! The Projects tab: home with recent projects and collections,
//! collection pages, and project pages, per
//! `docs/mockups/projects.png`, `collection.png` and `project.png`.

mod delete;

use crate::copy_to_project::{self, CopyMessage};
use crate::explorer::Item;
use crate::layout::{Page, SizeClass};
use crate::settings::words::settings_open;
use crate::{App, Message};
use icara::focus::Part;
use icara::theme::TEXT_LARGE;
#[cfg(any(target_arch = "wasm32", debug_driver))]
use iced::advanced::widget::operation::{Operation, Outcome};
use iced::keyboard::{key::Named, Key as ShellKey};
use std::path::{Path, PathBuf};
use workspace_kit::ui::library::{self, project_name, Collection, Known, ProjectCard};

texts::area!(pub(crate) words, "projects");

/// Which top-level tab is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveTab {
    /// The modeling workspace of the opened document.
    #[default]
    Document,
    /// The projects browser.
    Projects,
}

/// Page shown inside the Projects tab.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum HomeView {
    /// Recent projects and collections.
    #[default]
    Overview,
    /// Projects of one collection.
    Collection(String),
    /// Documents of a project, optionally inside one of its folders.
    Project {
        path: PathBuf,
        folder: Option<project::Path>,
    },
}

impl HomeView {
    /// Project folder this page shows.
    pub fn project_path(&self) -> Option<&Path> {
        match self {
            Self::Project { path, .. } => Some(path),
            _ => None,
        }
    }
}

/// The most tags a card shows, then how many more there are.
const CARD_TAGS: usize = 3;

/// What a description is written for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Described {
    Project(PathBuf),
    Collection(String),
}

/// A name or description being typed in place.
#[derive(Debug, Clone)]
pub enum Draft {
    NewCollection(String),
    NewProject {
        collection: String,
        name: String,
    },
    NewFolder {
        parent: project::FolderPath,
        name: String,
    },
    Rename {
        item: Item,
        name: String,
    },
    RenameProject {
        path: PathBuf,
        name: String,
    },
    RenameCollection {
        from: String,
        name: String,
    },
    Description {
        of: Described,
        /// The description the field started with or stored last, to tell a text left as it was.
        from: String,
        text: icara::Paragraph,
    },
    /// Tags for the project, separated by commas.
    Tag {
        project: PathBuf,
        name: String,
    },
}

impl Draft {
    /// Creating the named item opens its own page, consuming the tap.
    fn opens_page(&self) -> bool {
        matches!(self, Self::NewProject { .. } | Self::NewCollection(_)) && self.usable()
    }

    /// Whether it is a text of the project or collection, not a name.
    pub(crate) const fn is_text(&self) -> bool {
        matches!(self, Self::Description { .. } | Self::Tag { .. })
    }

    fn set_text(&mut self, typed: String) {
        match self {
            Self::NewCollection(name)
            | Self::NewProject { name, .. }
            | Self::NewFolder { name, .. }
            | Self::Rename { name, .. }
            | Self::RenameProject { name, .. }
            | Self::RenameCollection { name, .. }
            | Self::Tag { name, .. } => *name = typed,
            Self::Description { text, .. } => *text = icara::Paragraph::new(&typed),
        }
    }

    pub(crate) fn text(&self) -> String {
        match self {
            Self::NewCollection(name)
            | Self::NewProject { name, .. }
            | Self::NewFolder { name, .. }
            | Self::Rename { name, .. }
            | Self::RenameProject { name, .. }
            | Self::RenameCollection { name, .. }
            | Self::Tag { name, .. } => name.clone(),
            Self::Description { text, .. } => text.text(),
        }
    }

    /// Whether a press outside the field keeps what was typed, else it drops the draft.
    fn usable(&self) -> bool {
        match self {
            Self::NewCollection(name)
            | Self::NewProject { name, .. }
            | Self::RenameCollection { name, .. } => storage::layout::valid_name(name.trim()),
            Self::NewFolder { name, .. }
            | Self::Rename { name, .. }
            | Self::RenameProject { name, .. }
            | Self::Tag { name, .. } => !name.trim().is_empty(),
            Self::Description { .. } => true,
        }
    }
}

/// What a context menu acts on.
#[derive(Debug, Clone)]
pub enum MenuTarget {
    Item(Item),
    /// Empty space of the project page.
    Page,
    Project(PathBuf),
    Collection(String),
    /// The kinds `+ New document` creates in this folder.
    NewDocument(project::FolderPath),
}

/// The actual result of settling a name before another command runs.
/// Only a successful rename may change the paths carried by that command.
pub enum Rename {
    Unchanged,
    Refused,
    Project {
        from: PathBuf,
        to: PathBuf,
    },
    Collection {
        from: String,
        to: String,
    },
    Folder {
        from: project::Path,
        to: project::Path,
    },
}

impl Message {
    /// The project a card command or a control in the Project panel acts on.
    const fn project_operand(&mut self) -> Option<&mut PathBuf> {
        use HomeMessage as H;
        match self {
            Self::Home(
                H::OpenProject(path)
                | H::OpenMenuAt(MenuTarget::Project(path), _)
                | H::StartRenameProject(path)
                | H::MoveToCollection(path, _)
                | H::ForgetRecent(path)
                | H::AskDeleteProject(path)
                | H::StartDescription(Described::Project(path))
                | H::StartTag(path)
                | H::RemoveTag(path, _),
            )
            | Self::ExportProject(path)
            | Self::SaveACopy(path)
            | Self::SessionBox(crate::session_boxes::BoxMessage::Invite(path)) => Some(path),
            _ => None,
        }
    }
}

impl Rename {
    /// Follows both the item and the destination chosen before the rename.
    fn follow(self, command: &mut Message) -> bool {
        use crate::explorer::ExplorerMessage as E;
        use HomeMessage as H;
        match self {
            Self::Refused => return false,
            Self::Unchanged => {}
            Self::Project { from, to } => {
                if let Some(path) = command.project_operand().filter(|path| **path == from) {
                    *path = to;
                }
            }
            Self::Collection { from, to } => {
                if let Some(path) = command.project_operand() {
                    let root = storage::layout::projects_root();
                    if let Ok(inside) = path.strip_prefix(root.join(&from)) {
                        *path = root.join(&to).join(inside);
                    }
                }
                if let Message::Home(
                    H::Navigate(HomeView::Collection(name))
                    | H::OpenMenuAt(MenuTarget::Collection(name), _)
                    | H::StartRenameCollection(name)
                    | H::AskDeleteCollection(name)
                    | H::MoveToCollection(_, name),
                ) = command
                {
                    if *name == from {
                        *name = to;
                    }
                }
            }
            Self::Folder { from, to } => {
                if let Message::Home(
                    H::OpenMenuAt(
                        MenuTarget::Item(Item::Folder(folder))
                        | MenuTarget::NewDocument(project::FolderPath::Path(folder)),
                        _,
                    )
                    | H::Explorer(
                        E::OpenFolder(folder)
                        | E::StartRename(Item::Folder(folder))
                        | E::AskDelete(Item::Folder(folder))
                        | E::NewDocument(project::FolderPath::Path(folder), _)
                        | E::ImportStep(project::FolderPath::Path(folder))
                        | E::StartNewFolder(project::FolderPath::Path(folder))
                        | E::MoveTo(_, project::FolderPath::Path(folder)),
                    ),
                ) = command
                {
                    if let Some(moved) = folder.rebased(&from, &to) {
                        *folder = moved;
                    }
                }
            }
        }
        true
    }
}

/// An open context menu.
#[derive(Debug, Clone)]
pub struct Menu {
    pub position: iced::Point,
    pub target: MenuTarget,
    /// The folder of a project as the menu opened.
    pub folder: Option<storage::fs::FolderId>,
    pub submenu: Option<usize>,
    /// When the open submenu closes, delayed so a diagonal path into it keeps it open.
    pub submenu_closes: Option<iced::time::Instant>,
}

/// How long an open submenu waits before closing, as on Windows.
const SUBMENU_CLOSE_DELAY: iced::time::Duration = iced::time::Duration::from_millis(400);

/// A press on a project card that becomes a drag once the cursor travels.
#[derive(Debug, Clone)]
pub struct ProjectDrag {
    pub path: PathBuf,
    /// Its folder as the drag began.
    pub folder: Option<storage::fs::FolderId>,
    pub from: iced::Point,
    pub moved: bool,
    /// Collection card under the cursor.
    pub over: Option<String>,
    /// A finger's long press picked the card up, so its menu closes once it moves.
    pub touch: bool,
}

/// State of the Projects tab besides the page itself.
#[allow(
    clippy::struct_excessive_bools,
    reason = "what is open and what is under way are independent flags"
)]
#[derive(Debug, Default)]
pub struct HomeState {
    /// Pages visited, for back and forward.
    pub history: Vec<HomeView>,
    /// Index of the current page in `history`.
    position: usize,
    /// Contents of the page's filter field.
    pub filter: String,
    /// Tags in lower case, all of which a project shown on the collection page has.
    pub tag_filter: std::collections::BTreeSet<String>,
    pub draft: Option<Draft>,
    /// A press beside the field of a description or tag, which `App::settle_draft` ends once it hit
    /// its target.
    pub leaving: bool,
    pub menu: Option<Menu>,
    /// Item waiting for its delete confirmation.
    pub confirm_delete: Option<Item>,
    /// Project waiting for its delete confirmation.
    pub confirm_delete_project: Option<delete::Project>,
    /// Collection waiting for its delete confirmation.
    pub confirm_delete_collection: Option<delete::Collection>,
    pub selected: Option<Item>,
    /// Expanded folders per project.
    pub expanded: std::collections::BTreeSet<(PathBuf, project::Path)>,
    /// Assemblies per project whose inline parts show under them.
    pub open_assemblies: std::collections::BTreeSet<(PathBuf, project::DocumentId)>,
    /// Cursor position over the Projects tab, where context menus open.
    pub cursor: iced::Point,
    pub search: crate::search::HeaderSearch,
    /// The recent documents dropdown is open.
    pub recent_open: bool,
    /// The search field shows above the floating buttons on Phone.
    pub search_open: bool,
    pub drag: Option<crate::explorer::ItemDrag>,
    /// Project card under the cursor, where a press starts a [`ProjectDrag`].
    pub hovered_project: Option<PathBuf>,
    pub project_drag: Option<ProjectDrag>,
    /// Size of the window, for keeping context menus inside it.
    pub window: iced::Size,
    /// The store is still reading what other windows changed in the library state.
    pub looking: bool,
    pub notice: Option<crate::page_undo::PageNotice>,
    pub deleted_names: crate::page_undo::DeletedNames,
    /// The drafts open in what an Undo on the page brought back, as they were then.
    pub returned_drafts: std::collections::HashMap<project::DataId, String>,
}

/// Interactions of the Projects tab.
#[derive(Debug, Clone)]
pub enum HomeMessage {
    Show,
    Back,
    Forward,
    Navigate(HomeView),
    /// A link to the current page follows a rename completed by the same tap.
    ReopenPage,
    OpenProject(PathBuf),
    /// A card in the collection the same tap may have renamed.
    OpenAfterRename {
        path: PathBuf,
        collection: String,
    },
    Filter(String),
    StartNewCollection,
    StartNewProject,
    /// Creates `New project` in the collection right away.
    #[cfg_attr(not(debug_driver), allow(dead_code))]
    CreateProject(String),
    DraftInput(String),
    SubmitDraft,
    CancelDraft,
    /// A press outside the field: keeps what was typed unless it is a name that can't name the item.
    LeaveDraft,
    CursorMoved(iced::Point),
    Resized(iced::Size),
    OpenMenu(MenuTarget),
    /// Opens the menu with its top left corner at the point.
    OpenMenuAt(MenuTarget, iced::Point),
    HoverMenu(Option<usize>),
    DismissMenu,
    /// A menu command or drawer button above the field of a name.
    AfterNaming(Box<Message>),
    /// A control beside a project heading being renamed by the same tap.
    ProjectPanel(Box<Message>),
    StartRenameProject(PathBuf),
    MoveToCollection(PathBuf, String),
    ForgetRecent(PathBuf),
    AskDeleteProject(PathBuf),
    CancelDeleteProject,
    DeleteProject,
    StartRenameCollection(String),
    /// Starts writing the description in place.
    StartDescription(Described),
    EditDescription(icara::ParagraphEdit),
    /// Opens the field that adds tags to a project.
    StartTag(PathBuf),
    RemoveTag(PathBuf, String),
    /// Filters the collection page by a tag, or no longer.
    FilterByTag(String),
    AskDeleteCollection(String),
    CancelDeleteCollection,
    DeleteCollection,
    Explorer(crate::explorer::ExplorerMessage),
    Search(crate::search::SearchMessage),
    ToggleRecent,
    /// Shows or hides the search field of Phone.
    ToggleSearch,
    /// A drag entered an explorer row that drops into the folder.
    DragEnter(Item, project::FolderPath),
    DragExit(Item),
    DragOverPage(bool),
    /// A dragged row entered or left the free view of the document on screen.
    DragOverView(bool),
    DragRelease,
    /// The platform took away the finger of a drag.
    DragCancel,
    /// A finger's long press on a row or card: opens its menu and picks it up to move.
    LongPress(MenuTarget),
    /// The left mouse button went down.
    Press,
    /// Another mouse button came up, which only ends a press beside an open field.
    Released,
    /// The cursor entered or left a project card.
    HoverProject(PathBuf, bool),
    /// A dragged project entered or left a collection card.
    DragOverCollection(String, bool),
    OpenDocument(PathBuf, project::DocumentId),
    /// Opens a data of a document, such as an inline part.
    OpenData(PathBuf, project::DocumentId, project::DataId),
    Key(Key),
    Escape,
    /// An entry of the project page's menu undoes, or redoes.
    Step {
        undo: bool,
    },
    /// Two fingers tapped the project page.
    TapUndo,
    /// The button of the notice on the project page.
    PressNotice,
    /// Puts the projects of every collection into one file.
    ExportAll,
    /// Closes the note that the browser may delete the projects.
    DismissBackupNote,
}

impl HomeMessage {
    /// Whether [`event_message`] sends it for a key besides Esc or a press, wherever that lands.
    pub(crate) const fn is_input(&self) -> bool {
        use crate::search::SearchMessage as Search;
        matches!(
            self,
            Self::Back
                | Self::Forward
                | Self::Press
                | Self::Key(_)
                | Self::Search(Search::Move(_) | Search::Focus)
        )
    }
}

/// Keys the Projects tab reacts to when no field takes them.
#[derive(Debug, Clone, Copy)]
pub enum Key {
    Enter,
    Rename,
    Delete,
}

/// Height of the navigation header of the Projects tab.
pub const HEADER_HEIGHT: f32 = 64.0;
/// Padding of the navigation header, sideways as width and up and down as height.
pub const HEADER_PADDING: iced::Size = iced::Size::new(16.0, 10.0);
/// Gap between the controls of the navigation header.
pub const HEADER_SPACING: f32 = 10.0;
/// Side of the mark of the wordmark, which opens the first Projects page.
const MARK_SIZE: f32 = 32.0;
/// Id of the mark of the wordmark.
const MARK_ID: &str = "wordmark-mark";
/// Between the mark and the name of the wordmark.
const MARK_GAP: f32 = 8.0;
/// Width of the name in the wordmark.
const NAME_WIDTH: f32 = 121.0;

/// Width of the navigation header on `page` without the names of its path and the search field,
/// with the first `pills` of Import and Join and the app's name beside its mark when `named`.
pub fn header_controls(page: Page, pills: usize, named: bool) -> f32 {
    let icon = 2.0f32.mul_add(icara::density::padding(6.0, 18.0), 18.0);
    let pill =
        |label| icara::density::width(icara::text_width(label, icara::theme::TEXT_BODY) + 20.0);
    let settings = if page.class == SizeClass::Compact {
        icon
    } else {
        pill(settings_open())
    };
    let pills = [words::projects_import(), JOIN].into_iter().take(pills);
    let pills: f32 = pills.map(|label| pill(label) + HEADER_SPACING).sum();
    let pills = pills + settings;
    let gaps = 2.0f32.mul_add(HEADER_PADDING.width, 5.0 * HEADER_SPACING);
    let name = if named { MARK_GAP + NAME_WIDTH } else { 0.0 };
    // The logo is a button with 4 px on both sides.
    let logo = 8.0 + MARK_SIZE + name;
    3.0f32.mul_add(icon, pills + logo + gaps)
}

/// Between a collection page's title and the count after it.
const COUNT_GAP: f32 = 12.0;

/// Where dropdowns under the navigation header start, below the tab strip on Wide and Medium.
pub fn header_bottom(page: Page) -> f32 {
    let strip = if page.tabs() {
        icara::tab::STRIP_TOP_PADDING + crate::tabs::STRIP_HEIGHT
    } else {
        0.0
    };
    strip + HEADER_HEIGHT - HEADER_PADDING.height
}

/// The panel of a collection or project, as a part of the page for the keyboard.
const SIDE: Part = Part::Panel(0);
/// The heading of a page with its buttons and filter.
pub const ACTIONS: Part = Part::Panel(1);
/// The cards or rows of a page.
pub const LIST: Part = Part::Panel(2);
/// The collections under the recent projects.
const SECOND_LIST: Part = Part::Panel(3);
/// The lessons below the projects. While they are offered they stand on top as [`SIDE`].
const LESSONS: Part = Part::Panel(4);

/// Id of the in-place name field, focused when a draft starts.
pub const DRAFT_ID: &str = "home-draft";

/// The name a new project starts with.
pub const NEW_PROJECT: &str = texts::untranslated("New project");

/// Projects the first page lists as recent, which fill two rows of a wide page with the card for a
/// new one.
const RECENT_PROJECTS: usize = 5;

/// What makes the new collection, project or folder being named, without its keys for a finger.
pub fn draft_hint() -> &'static str {
    words::projects_create_hint()
}

impl App {
    /// Shows `view` on the Projects tab and records it in the history.
    pub(crate) fn navigate(&mut self, view: HomeView) {
        if self.home.history.is_empty() {
            self.home.history.push(self.home_view.clone());
        }
        let history = &mut self.home.history;
        if history.get(self.home.position) != Some(&view) {
            history.truncate(self.home.position + 1);
            history.push(view.clone());
            self.home.position = history.len() - 1;
        }
        self.show_page(view);
    }

    fn show_page(&mut self, view: HomeView) {
        self.submit_typed_text();
        if let HomeView::Project { path, .. } = &view {
            if !self.ensure_open(path) {
                return;
            }
        }
        self.cancel_deletions();
        self.home_view = view;
        self.forget_rows_in_view();
        self.refresh_missing_thumbnails();
        self.home.filter.clear();
        self.home.tag_filter.clear();
        self.home.draft = None;
        self.home.menu = None;
        self.home.selected = None;
        self.home.search = crate::search::HeaderSearch::default();
        self.home.recent_open = false;
        self.home.drag = None;
        self.home.project_drag = None;
        self.home.hovered_project = None;
        self.show_projects_page();
        self.release_unused_projects();
    }

    fn step_history(&mut self, forward: bool) {
        if self.active_tab != ActiveTab::Projects || self.page_asks() {
            return;
        }
        let target = if forward {
            self.home.position + 1
        } else {
            let Some(target) = self.home.position.checked_sub(1) else {
                return;
            };
            target
        };
        if let Some(view) = self.home.history.get(target).cloned() {
            self.home.position = target;
            self.show_page(view);
        }
    }

    /// Opens the field of `draft`, keeping what is typed in the field it takes the place of.
    pub(crate) fn start_draft(&mut self, draft: Draft) -> iced::Task<Message> {
        self.submit_typed_text();
        self.home.draft = Some(draft);
        icara::system_keyboard::focus(DRAFT_ID).chain(iced::widget::operation::select_all(DRAFT_ID))
    }

    /// Keeps what is typed in the field a press beside it left, or closes the field when it
    /// can't be kept.
    pub(crate) fn settle_draft(&mut self) -> Rename {
        if !std::mem::take(&mut self.home.leaving) {
            return Rename::Unchanged;
        }
        if self.home.draft.as_ref().is_some_and(Draft::usable) {
            self.submit_draft()
        } else {
            self.home.draft = None;
            Rename::Unchanged
        }
    }

    /// Stores the text being typed, which is content and no name of an item yet to come, and
    /// closes its field.
    pub(crate) fn submit_typed_text(&mut self) {
        if self.home.draft.as_ref().is_some_and(Draft::is_text) {
            self.submit_draft();
        }
    }

    /// Stores the text being typed with its field left open, as a page that hides may come back.
    #[cfg(any(target_arch = "wasm32", debug_driver))]
    pub(crate) fn store_typed_text(&mut self) {
        self.home.draft = match self.home.draft.take() {
            Some(Draft::Description { of, from, text }) => {
                let typed = text.text();
                let stored = self.describe(&of, &from, &typed);
                let from = if stored { typed } else { from };
                Some(Draft::Description { of, from, text })
            }
            // Like Enter, so typing on starts the next tag.
            Some(Draft::Tag { project, name }) => {
                let added = self.add_tags(&project, &name);
                let name = if added { String::new() } else { name };
                Some(Draft::Tag { project, name })
            }
            other => other,
        };
    }

    /// The editor never sees a tap on a menu command or the floating drawer button.
    /// Settle its name here, leaving opening and dismissing the menu alone.
    fn after_naming(&mut self, mut command: Message) -> iced::Task<Message> {
        self.home.menu = None;
        let opens_page = self.home.draft.as_ref().is_some_and(Draft::opens_page);
        self.home.leaving = true;
        let rename = self.settle_draft();
        if opens_page || !rename.follow(&mut command) {
            return iced::Task::none();
        }
        self.handle(command)
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn update_home(&mut self, message: HomeMessage) -> iced::Task<Message> {
        match message {
            HomeMessage::Show => {
                self.show_projects_page();
                self.rescan();
            }
            HomeMessage::Back => self.step_history(false),
            HomeMessage::Forward => self.step_history(true),
            HomeMessage::Navigate(view) => self.navigate(view),
            HomeMessage::ReopenPage => self.show_page(self.home_view.clone()),
            HomeMessage::OpenProject(path) => {
                self.home.menu = None;
                self.open_project_file(&path);
            }
            HomeMessage::OpenAfterRename { path, collection } => {
                // A failed rename leaves the original card in the listing.
                let path = if self.home_listing.project(&path).is_some() {
                    path
                } else {
                    storage::layout::projects_root()
                        .join(collection)
                        .join(project_name(&path))
                };
                self.home.menu = None;
                self.open_project_file(&path);
            }
            HomeMessage::Filter(text) => self.home.filter = text,
            HomeMessage::StartNewCollection => {
                return self.start_draft(Draft::NewCollection(String::new()));
            }
            HomeMessage::StartNewProject => {
                // The tap may just have renamed the collection this card belongs to.
                let collection = match &self.home_view {
                    HomeView::Collection(name) => name.clone(),
                    _ => storage::layout::PERSONAL.to_owned(),
                };
                return self.start_draft(Draft::NewProject {
                    collection,
                    name: NEW_PROJECT.into(),
                });
            }
            HomeMessage::CreateProject(collection) => self.new_project(&collection, NEW_PROJECT),
            HomeMessage::DraftInput(text) => {
                if let Some(draft) = &mut self.home.draft {
                    draft.set_text(text);
                }
            }
            HomeMessage::SubmitDraft => {
                // Enter finishes the name independently of any menu opened by a hold.
                self.home.menu = None;
                let next = match &self.home.draft {
                    Some(Draft::Tag { project, name }) if !name.trim().is_empty() => {
                        Some(Draft::Tag {
                            project: project.clone(),
                            name: String::new(),
                        })
                    }
                    _ => None,
                };
                self.submit_draft();
                if let Some(next) = next {
                    return self.start_draft(next);
                }
            }
            HomeMessage::CancelDraft => self.home.draft = None,
            HomeMessage::LeaveDraft => {
                self.home.leaving = true;
                // Closing its field moves what is below it from under the pointer, and a new tag
                // the crosses of the others.
                if !self.home.draft.as_ref().is_some_and(Draft::is_text) {
                    if let Some(menu) = self.home.menu.take() {
                        // A right press opened a menu and left the field together.
                        // Its target follows the same rename as a command chosen by touch.
                        return self.after_naming(Message::Home(HomeMessage::OpenMenuAt(
                            menu.target,
                            menu.position,
                        )));
                    }
                    self.settle_draft();
                }
            }
            HomeMessage::CursorMoved(position) => {
                self.home.cursor = position;
                self.drag_to(position);
                if let Some(mut drag) = self.home.project_drag.take() {
                    let threshold = if drag.touch {
                        icara::pointer::TAP_SLOP
                    } else {
                        crate::explorer::DRAG_THRESHOLD
                    };
                    if !drag.moved && drag.from.distance(position) > threshold {
                        drag.moved = true;
                        drag.folder = self.project_folder(&drag.path);
                        if drag.touch {
                            self.home.menu = None;
                        }
                    }
                    self.home.project_drag = Some(drag);
                }
            }
            HomeMessage::Resized(size) => self.home.window = size,
            HomeMessage::OpenMenu(target) => {
                return self.update_home(HomeMessage::OpenMenuAt(target, self.home.cursor));
            }
            HomeMessage::OpenMenuAt(target, position) => {
                if let MenuTarget::Item(item) = &target {
                    self.home.selected = Some(item.clone());
                }
                let folder = match &target {
                    MenuTarget::Project(path) => self.project_folder(path),
                    _ => None,
                };
                self.home.menu = Some(Menu {
                    position,
                    target,
                    folder,
                    submenu: None,
                    submenu_closes: None,
                });
            }
            HomeMessage::HoverMenu(index) => {
                if let Some(menu) = &mut self.home.menu {
                    if index.is_none() && menu.submenu.is_some() {
                        menu.submenu_closes.get_or_insert_with(|| {
                            iced::time::Instant::now() + SUBMENU_CLOSE_DELAY
                        });
                    } else {
                        menu.submenu = index;
                        menu.submenu_closes = None;
                    }
                }
            }
            HomeMessage::DismissMenu => self.home.menu = None,
            HomeMessage::AfterNaming(command) => return self.after_naming(*command),
            HomeMessage::ProjectPanel(mut command) => {
                if let Some(path) = command.project_operand() {
                    let Some(current) = self.home_view.project_path() else {
                        return iced::Task::none();
                    };
                    current.clone_into(path);
                }
                return self.handle(*command);
            }
            HomeMessage::StartRenameProject(path) => {
                self.home.menu = None;
                let name = project_name(&path);
                return self.start_draft(Draft::RenameProject { path, name });
            }
            HomeMessage::MoveToCollection(path, collection) => {
                let menu = self.home.menu.take();
                let folder = menu.map_or_else(|| self.project_folder(&path), |menu| menu.folder);
                self.move_to_collection(&path, folder, &collection);
            }
            HomeMessage::ForgetRecent(path) => {
                self.home.menu = None;
                if let Err(e) = library::forget_opened(&storage::layout::projects_root(), &path) {
                    self.report_file_error(words::projects_recent_failed(e));
                }
                self.rescan();
            }
            HomeMessage::AskDeleteProject(path) => {
                self.home.menu = None;
                self.wait_for_saves();
                self.home.confirm_delete_project = self.project_question(&path);
                if self.home.confirm_delete_project.is_none() {
                    self.delete_expired();
                }
            }
            HomeMessage::CancelDeleteProject => self.home.confirm_delete_project = None,
            HomeMessage::DeleteProject => {
                if let Some(question) = self.home.confirm_delete_project.take() {
                    self.delete_project(&question);
                }
            }
            HomeMessage::StartRenameCollection(from) => {
                self.home.menu = None;
                let name = from.clone();
                return self.start_draft(Draft::RenameCollection { from, name });
            }
            HomeMessage::StartDescription(Described::Project(path))
            | HomeMessage::StartTag(path)
            | HomeMessage::RemoveTag(path, _)
                if self.refuses_on_page(&path) => {}
            HomeMessage::StartDescription(of) => {
                self.home.menu = None;
                // The same tap can finish renaming the collection in the heading.
                let of = match (&self.home_view, of) {
                    (HomeView::Collection(name), Described::Collection(_)) => {
                        Described::Collection(name.clone())
                    }
                    (_, of) => of,
                };
                let from = self.description_of(&of);
                let text = icara::Paragraph::new(&from);
                return self.start_draft(Draft::Description { of, from, text });
            }
            HomeMessage::EditDescription(edit) => {
                if let Some(Draft::Description { text, .. }) = &mut self.home.draft {
                    text.edit(edit);
                }
            }
            HomeMessage::StartTag(project) => {
                let name = String::new();
                return self.start_draft(Draft::Tag { project, name });
            }
            HomeMessage::RemoveTag(project, tag) => {
                self.edit_tags(&project, |project, reg| {
                    project_info::remove_tag(project, reg, &tag)
                });
            }
            HomeMessage::FilterByTag(tag) => {
                let tag = tag.to_lowercase();
                if !self.home.tag_filter.remove(&tag) {
                    self.home.tag_filter.insert(tag);
                }
            }
            HomeMessage::AskDeleteCollection(name) => {
                self.home.menu = None;
                self.wait_for_saves();
                self.home.confirm_delete_collection = Self::collection_question(&name);
                if self.home.confirm_delete_collection.is_none() {
                    self.delete_expired();
                }
            }
            HomeMessage::CancelDeleteCollection => self.home.confirm_delete_collection = None,
            HomeMessage::DeleteCollection => {
                if let Some(question) = self.home.confirm_delete_collection.take() {
                    self.delete_collection(&question);
                }
            }
            HomeMessage::Explorer(message) => {
                self.home.menu = None;
                return self.update_explorer(message);
            }
            HomeMessage::Search(message) => return self.update_search(message),
            HomeMessage::ToggleSearch => {
                self.home.search_open = !self.home.search_open;
                if self.home.search_open {
                    return icara::system_keyboard::focus(crate::search::SEARCH_ID);
                }
                self.home.search = crate::search::HeaderSearch::default();
            }
            HomeMessage::ToggleRecent => {
                self.home.recent_open = !self.home.recent_open;
                if self.home.recent_open {
                    let recent = self.home_listing.recent_documents.clone();
                    self.load_dropdown_thumbnails(recent);
                }
            }
            HomeMessage::DragEnter(item, folder) => {
                if let Some(drag) = &mut self.home.drag {
                    drag.over = Some((item, folder));
                    drag.over_since = iced::time::Instant::now();
                }
            }
            HomeMessage::DragExit(item) => {
                if let Some(drag) = &mut self.home.drag {
                    if drag.over.as_ref().is_some_and(|(over, _)| *over == item) {
                        drag.over = None;
                    }
                }
            }
            HomeMessage::DragOverPage(over) => {
                if let Some(drag) = &mut self.home.drag {
                    drag.over_page = over;
                }
            }
            HomeMessage::DragOverView(over) => {
                if let Some(drag) = &mut self.home.drag {
                    drag.over_view = over;
                }
            }
            HomeMessage::DragRelease => {
                let placed = self.drop_on_assembly();
                if placed.is_none() {
                    self.drop_item();
                }
                self.drop_project();
                return placed.unwrap_or_else(iced::Task::none);
            }
            // `App::update` has settled the field before.
            HomeMessage::Released => {}
            HomeMessage::DragCancel => {
                self.home.drag = None;
                self.home.project_drag = None;
            }
            HomeMessage::LongPress(target) => {
                let from = self.home.cursor;
                match &target {
                    MenuTarget::Item(item) => self.pick_up(item.clone(), from),
                    MenuTarget::Project(path) => {
                        self.home.project_drag = Some(ProjectDrag {
                            path: path.clone(),
                            folder: None,
                            from,
                            moved: false,
                            over: None,
                            touch: true,
                        });
                    }
                    MenuTarget::Page | MenuTarget::Collection(_) | MenuTarget::NewDocument(_) => {}
                }
                return self.update_home(HomeMessage::OpenMenuAt(target, from));
            }
            HomeMessage::Press => {
                let on_cards = self.active_tab == ActiveTab::Projects
                    && !matches!(self.home_view, HomeView::Project { .. });
                let renaming = |p: &PathBuf| matches!(&self.home.draft, Some(Draft::RenameProject { path, .. }) if path == p);
                self.home.project_drag = self
                    .home
                    .hovered_project
                    .clone()
                    .filter(|p| on_cards && !renaming(p))
                    .map(|path| ProjectDrag {
                        path,
                        folder: None,
                        from: self.home.cursor,
                        moved: false,
                        over: None,
                        touch: false,
                    });
            }
            HomeMessage::HoverProject(path, entered) => {
                if entered {
                    self.home.hovered_project = Some(path);
                } else if self.home.hovered_project.as_ref() == Some(&path) {
                    self.home.hovered_project = None;
                }
            }
            HomeMessage::DragOverCollection(name, entered) => {
                if let Some(drag) = &mut self.home.project_drag {
                    if entered {
                        drag.over = Some(name);
                    } else if drag.over.as_ref() == Some(&name) {
                        drag.over = None;
                    }
                }
            }
            HomeMessage::OpenDocument(path, document) => {
                self.home.recent_open = false;
                self.open_tab(&path, document);
            }
            HomeMessage::OpenData(path, document, data) => self.open_data(&path, document, data),
            HomeMessage::Key(key) => return self.home_key(key),
            HomeMessage::Escape if icara::focus::took_esc() => {}
            HomeMessage::Escape => self.home_escape(),
            HomeMessage::Step { undo } => {
                self.home.menu = None;
                self.step_page(undo);
            }
            HomeMessage::TapUndo => self.undo_for_page_tap(),
            HomeMessage::PressNotice => self.press_page_notice(),
            HomeMessage::ExportAll => return self.export_all(),
            HomeMessage::DismissBackupNote => self.note_backup_answered(),
        }
        iced::Task::none()
    }

    /// Closes a submenu whose close delay ran out.
    pub(crate) fn close_stale_submenu(&mut self) {
        if let Some(menu) = &mut self.home.menu {
            if menu
                .submenu_closes
                .is_some_and(|at| iced::time::Instant::now() >= at)
            {
                menu.submenu = None;
                menu.submenu_closes = None;
            }
        }
    }

    /// Esc closes the menu, recents, search results, dialog or name field, else clears the filter.
    fn home_escape(&mut self) {
        if self.active_tab == ActiveTab::Projects
            && (std::mem::take(&mut self.tab_strip.switcher)
                || self.tab_strip.menu.take().is_some())
        {
            return;
        }
        // It is written in the drawer, which Esc closes next.
        if self.active_tab == ActiveTab::Projects
            && self.home.draft.as_ref().is_some_and(Draft::is_text)
        {
            self.home.draft = None;
            return;
        }
        if self.active_tab == ActiveTab::Projects && self.page().dims() {
            self.panels_shown = false;
            return;
        }
        if self.active_tab == ActiveTab::Projects
            && self.home.drag.take().is_none_or(|d| !d.moved)
            && self.home.project_drag.take().is_none_or(|d| !d.moved)
            && self.home.menu.take().is_none()
            && !std::mem::take(&mut self.home.recent_open)
            && !self.escape_search()
            && !self.cancel_shown_step_import()
            && self.copy_dialog.take().is_none()
            && self.home.confirm_delete.take().is_none()
            && self.home.confirm_delete_project.take().is_none()
            && self.home.confirm_delete_collection.take().is_none()
            && self.home.draft.take().is_none()
            && !self.cancel_last_archive_read()
        {
            self.home.filter.clear();
            self.home.tag_filter.clear();
        }
    }

    fn home_key(&mut self, key: Key) -> iced::Task<Message> {
        use crate::explorer::ExplorerMessage as E;

        if self.active_tab == ActiveTab::Projects && self.shown_step_import().is_some() {
            if matches!(key, Key::Enter) {
                self.update_step_import(crate::step_dialog::StepImportMessage::Accept);
            }
            return iced::Task::none();
        }
        // Also over a document. Were Enter taken there, it would then open the copy this page
        // selects.
        if self.copy_dialog.is_some() {
            return match key {
                Key::Enter => self.update_copy_dialog(CopyMessage::Accept),
                Key::Rename | Key::Delete => iced::Task::none(),
            };
        }
        if self.active_tab != ActiveTab::Projects {
            return iced::Task::none();
        }
        if let Some(delete) = self.delete_answer() {
            return match key {
                Key::Enter => self.update_home(delete),
                Key::Rename | Key::Delete => iced::Task::none(),
            };
        }
        // The selected row lies under the drawer.
        if self.drawer_open() {
            return iced::Task::none();
        }
        if let (
            Key::Enter,
            Some(Menu {
                target: MenuTarget::NewDocument(folder),
                ..
            }),
        ) = (key, &self.home.menu)
        {
            let folder = folder.clone();
            if let Some(first) = crate::workspaces::kinds().iter().next() {
                return self.update_home(HomeMessage::Explorer(E::NewDocument(folder, first)));
            }
        }
        if self.home.draft.is_some() || self.home.menu.is_some() {
            return iced::Task::none();
        }
        let Some(item) = self.home.selected.clone() else {
            return iced::Task::none();
        };
        self.update_explorer(match key {
            Key::Enter => E::Activate(item),
            Key::Rename => E::StartRename(item),
            Key::Delete => E::AskDelete(item),
        })
    }

    /// The Collection or Project panel is open as a drawer over the dimmed page.
    fn drawer_open(&self) -> bool {
        self.page().dims() && !matches!(self.home_view, HomeView::Overview)
    }

    /// What Delete sends in the Delete question on screen, `None` without one.
    pub(crate) fn delete_answer(&self) -> Option<HomeMessage> {
        if self.delete_dialog().is_some() {
            Some(HomeMessage::Explorer(
                crate::explorer::ExplorerMessage::ConfirmDelete,
            ))
        } else if self.delete_project_dialog().is_some() {
            Some(HomeMessage::DeleteProject)
        } else {
            self.delete_collection_dialog()
                .map(|_| HomeMessage::DeleteCollection)
        }
    }

    fn submit_draft(&mut self) -> Rename {
        let Some(draft) = self.home.draft.take() else {
            return Rename::Unchanged;
        };
        let root = storage::layout::projects_root();
        match draft {
            Draft::NewCollection(name) => match library::create_collection(&root, &name) {
                Ok(name) => {
                    self.rescan();
                    self.navigate(HomeView::Collection(name));
                }
                Err(e) => self.report_file_error(words::projects_create_collection_failed(e)),
            },
            Draft::NewProject { collection, name } => {
                let name = name.trim();
                if !name.is_empty() {
                    self.new_project(&collection, name);
                }
            }
            Draft::RenameProject { path, name } => return self.rename_project(&path, name.trim()),
            Draft::RenameCollection { from, name } => {
                return self.rename_collection(&from, name.trim())
            }
            Draft::Description { of, from, text } => {
                self.describe(&of, &from, &text.text());
            }
            Draft::Tag { project, name } => {
                self.add_tags(&project, &name);
            }
            Draft::NewFolder { parent, name } => self.create_folder(&parent, name.trim()),
            Draft::Rename { item, name } => return self.rename_item(&item, name.trim()),
        }
        Rename::Unchanged
    }

    /// The description a project or collection shows, empty for none.
    fn description_of(&self, of: &Described) -> String {
        match of {
            Described::Project(path) => self
                .home_listing
                .project(path)
                .map_or_default(|p| p.description.shown().clone()),
            Described::Collection(name) => self
                .home_listing
                .collections
                .iter()
                .find(|c| c.name == *name)
                .map_or_default(|c| c.description.clone()),
        }
    }

    /// Stores `text` as the description of a project, in its log, or of a collection, `false`
    /// when that failed. A text left as it was in `from` stores nothing, since somebody else may
    /// have written a newer one meanwhile.
    fn describe(&mut self, of: &Described, from: &str, text: &str) -> bool {
        let typed = project_info::paragraph(text);
        if typed == project_info::paragraph(from) || typed == self.description_of(of) {
            return true;
        }
        let failed = match of {
            Described::Project(path) => self
                .write_project(path, |project, _, reg| {
                    project_info::set_description(project, reg, text)
                })
                .err()
                .map(|e| e.to_string()),
            Described::Collection(name) => {
                let root = storage::layout::projects_root();
                let written = library::describe_collection(&root, name, text);
                self.rescan();
                written.err().map(|e| e.to_string())
            }
        };
        if let Some(e) = &failed {
            self.report_file_error(words::projects_description_failed(e));
        }
        failed.is_none()
    }

    /// Adds the tags typed for a project, spelled like the same tag of another project, `false`
    /// when that failed.
    fn add_tags(&mut self, path: &Path, typed: &str) -> bool {
        // One still to be read may have the tag.
        self.finish_card_reads();
        let known: Vec<String> = (self.home_listing.projects.iter())
            .flat_map(|p| p.tags.shown().iter().cloned())
            .collect();
        let tags = project_info::split_tags(typed).into_iter().map(|tag| {
            let same = known
                .iter()
                .find(|other| project_info::same_tag(other, &tag));
            same.cloned().unwrap_or(tag)
        });
        self.edit_tags(path, |project, reg| {
            project_info::add_tags(project, reg, tags)
        })
    }

    fn edit_tags(
        &mut self,
        path: &Path,
        edit: impl FnOnce(
            &mut project::Project,
            &project::ModuleRegistry,
        ) -> Result<(), project_info::WriteError>,
    ) -> bool {
        let edited = self.write_project(path, |project, _, reg| edit(project, reg));
        if let Err(e) = &edited {
            self.report_file_error(words::projects_tags_failed(e));
        }
        edited.is_ok()
    }

    /// Creates an empty project in the collection and shows its page.
    fn new_project(&mut self, collection: &str, name: &str) {
        if !storage::layout::valid_name(name) {
            self.report_file_error(words::projects_invalid_name().to_string());
            return;
        }
        if let Some((path, _)) = self.create_project(collection, name) {
            self.open_project_file(&path);
        }
    }

    /// Writes an empty project into the collection, with a suffix when `name` is taken, and
    /// returns its folder and its id.
    pub(crate) fn create_project(
        &mut self,
        collection: &str,
        name: &str,
    ) -> Option<(PathBuf, uuid::Uuid)> {
        let root = storage::layout::projects_root();
        let dir = storage::layout::collection_dir(&root, collection);
        if storage::fs::store().exists(&storage::layout::log_path(&dir)) {
            self.collection_gone(collection);
            return None;
        }
        let project = project::Project::new();
        match storage::files::create_project_folder(&dir.join(name), &project, &self.reg) {
            Ok(path) => Some((path, project.root())),
            Err(e) => {
                log::error!("saving new project failed: {e}");
                self.report_file_error(words::projects_create_failed(e));
                None
            }
        }
    }

    /// Renames a project folder, moving open tabs and recents along.
    fn rename_project(&mut self, from: &Path, name: &str) -> Rename {
        if !storage::layout::valid_name(name) {
            self.report_file_error(words::projects_invalid_name().to_string());
            return Rename::Refused;
        }
        let Some(dir) = from.parent() else {
            return Rename::Refused;
        };
        let to = dir.join(name);
        if to == from {
            return Rename::Unchanged;
        }
        // A case-only rename finds the project itself on case-insensitive file systems, listed in its old spelling.
        let case_only =
            to.to_string_lossy().to_lowercase() == from.to_string_lossy().to_lowercase();
        let spelled_exactly = storage::fs::store()
            .list(dir)
            .is_ok_and(|entries| entries.iter().any(|entry| entry.path == to));
        if storage::fs::store().exists(&to) && (!case_only || spelled_exactly) {
            self.report_file_error(words::projects_name_taken(name));
            return Rename::Refused;
        }
        if self.flush_autosave().is_err() {
            return Rename::Refused;
        }
        if let Err(e) = storage::fs::store().rename(from, &to) {
            // Another window took the name since.
            let taken = !case_only && storage::fs::store().exists(&to);
            self.report_file_error(if taken {
                words::projects_name_taken(name)
            } else {
                words::projects_rename_failed(e)
            });
            return Rename::Refused;
        }
        let _ = library::rename_opened(&storage::layout::projects_root(), from, &to);
        self.follow_project_move(from, &to);
        Rename::Project {
            from: from.to_owned(),
            to,
        }
    }

    /// Ends the questions before a deletion, whose page goes.
    pub(crate) fn cancel_deletions(&mut self) {
        self.home.confirm_delete = None;
        self.home.confirm_delete_project = None;
        self.home.confirm_delete_collection = None;
    }

    /// Moves a project folder to the Trash, or removes it where there is none, then closes its tabs and drops it from the recents and the page history.
    fn delete_project(&mut self, question: &delete::Project) {
        self.wait_for_saves();
        if self.project_question(&question.path).as_ref() != Some(question) {
            self.delete_expired();
            return;
        }
        let path = &question.path;
        if let Err(e) = storage::fs::store().discard_dir(path) {
            self.report_file_error(words::projects_delete_failed(e));
            return;
        }
        self.forget_project(path);
    }

    /// Removes the project `id` just made at `path` for something it then didn't get, unless
    /// another window has put something else there.
    pub(crate) fn remove_new_project(&mut self, path: &Path, id: uuid::Uuid) {
        self.wait_for_saves();
        let log = storage::fs::store().read(&storage::layout::log_path(path));
        if log.ok().and_then(|log| project::format::project_id(&log)) != Some(id) {
            self.rescan();
            return;
        }
        if let Err(e) = storage::fs::store().remove_dir_all(path) {
            log::error!("removing the project made for a failed copy failed: {e}");
        }
        self.forget_project(path);
    }

    /// Closes the tabs of the project at `path`, which is gone, and drops it from the recents and
    /// the page history.
    pub(crate) fn forget_project(&mut self, path: &Path) {
        self.stop_step_reads_into(path);
        self.drop_deleted_project(path);
        self.home.hovered_project = None;
        self.forget_project_pages(path);
        let root = storage::layout::projects_root();
        let documents: Vec<project::DocumentId> = self
            .home_listing
            .project(path)
            .map_or_default(|p| p.documents.shown().iter().map(|d| d.id).collect());
        let forgotten = library::forget_opened(&root, path)
            .and_then(|()| library::forget_documents(&root, path, &documents))
            .and_then(|()| library::forget_lessons_project(&root, path));
        if let Err(e) = forgotten {
            self.report_file_error(words::projects_recent_failed(e));
        }
        self.rescan();
    }

    /// Drops the pages of the project at `path` from the back and forward history.
    fn forget_project_pages(&mut self, path: &Path) {
        self.forget_pages(|view| matches!(view, HomeView::Project { path: p, .. } if p == path));
    }

    /// Drops the `gone` pages from the back and forward history, leaving a shown one for the page before it.
    fn forget_pages(&mut self, gone: impl Fn(&HomeView) -> bool) {
        let position = self.home.position;
        let mut kept: Vec<HomeView> = Vec::new();
        for (index, view) in std::mem::take(&mut self.home.history)
            .into_iter()
            .enumerate()
        {
            if !gone(&view) && kept.last() != Some(&view) {
                kept.push(view);
            }
            if index == position {
                self.home.position = kept.len().saturating_sub(1);
            }
        }
        self.home.history = kept;
        if gone(&self.home_view) {
            let shown = self.home.history.get(self.home.position).cloned();
            self.show_page(shown.unwrap_or_default());
        }
    }

    /// The Delete confirm of a project, naming how many documents go with it.
    fn delete_project_dialog(&self) -> Option<iced::Element<'_, Message>> {
        let pending = self.home.confirm_delete_project.as_ref()?;
        let name = project_name(&pending.path);
        let documents = pending.documents;
        let question = if cfg!(target_arch = "wasm32") {
            words::projects_delete_project_for_good(name, documents)
        } else {
            words::projects_delete_project(name, documents)
        };
        Some(crate::explorer::delete_confirm(
            question,
            Message::Home(HomeMessage::CancelDeleteProject),
            Message::Home(HomeMessage::DeleteProject),
        ))
    }

    /// Projects of the collection `name`.
    fn collection_projects(&self, name: &str) -> Vec<PathBuf> {
        self.home_listing
            .projects
            .iter()
            .filter(|p| p.collection == name)
            .map(|p| p.path.clone())
            .collect()
    }

    /// Renames a collection folder, moving open tabs, recents and pages of its projects along.
    fn rename_collection(&mut self, from: &str, name: &str) -> Rename {
        if name == from {
            return Rename::Unchanged;
        }
        if self.flush_autosave().is_err() {
            return Rename::Refused;
        }
        let root = storage::layout::projects_root();
        if let Err(e) = library::rename_collection(&root, from, name) {
            self.report_file_error(words::projects_rename_collection_failed(e));
            return Rename::Refused;
        }
        self.follow_collection(from, name);
        Rename::Collection {
            from: from.to_owned(),
            to: name.to_owned(),
        }
    }

    /// Moves the open tabs, autosaves and pages of the collection `from` along to `name`.
    pub(crate) fn follow_collection(&mut self, from: &str, name: &str) {
        let root = storage::layout::projects_root();
        for path in self.collection_projects(from) {
            let to = root.join(name).join(project_name(&path));
            self.follow_project_paths(&path, &to);
        }
        let views = self
            .home
            .history
            .iter_mut()
            .chain(std::iter::once(&mut self.home_view));
        for view in views {
            if matches!(view, HomeView::Collection(shown) if shown == from) {
                *view = HomeView::Collection(name.to_string());
            }
        }
        self.rescan();
        self.end_answered_error();
    }

    /// Moves a collection folder with its projects to the Trash, or removes it where there is none, closing the tabs of its projects.
    fn delete_collection(&mut self, question: &delete::Collection) {
        self.wait_for_saves();
        if Self::collection_question(&question.name).as_ref() != Some(question) {
            self.delete_expired();
            return;
        }
        let name = question.name.as_str();
        let projects = self.collection_projects(name);
        if let Err(e) = library::delete_collection(&storage::layout::projects_root(), name) {
            self.report_file_error(words::projects_delete_collection_failed(e));
            return;
        }
        for path in &projects {
            self.drop_deleted_project(path);
        }
        self.home.hovered_project = None;
        self.forget_pages(|view| match view {
            HomeView::Collection(shown) => shown == name,
            HomeView::Project { path, .. } => projects.contains(path),
            HomeView::Overview => false,
        });
        self.rescan();
        self.end_answered_error();
    }

    /// The Delete confirm of a collection, naming how many projects go with it.
    fn delete_collection_dialog(&self) -> Option<iced::Element<'_, Message>> {
        let pending = self.home.confirm_delete_collection.as_ref()?;
        let name = &pending.name;
        let projects = pending.projects.len();
        let question = if cfg!(target_arch = "wasm32") {
            words::projects_delete_collection_for_good(name, projects)
        } else {
            words::projects_delete_collection(name, projects)
        };
        Some(crate::explorer::delete_confirm(
            question,
            Message::Home(HomeMessage::CancelDeleteCollection),
            Message::Home(HomeMessage::DeleteCollection),
        ))
    }

    /// Collection a dragged project would move into, never the one it is in.
    fn collection_drop_target(&self) -> Option<&str> {
        let drag = self.home.project_drag.as_ref().filter(|d| d.moved)?;
        let over = drag.over.as_deref()?;
        let current = self.home_listing.project(&drag.path)?;
        (current.collection != over).then_some(over)
    }

    /// Moves a dragged project into the collection under the cursor.
    fn drop_project(&mut self) {
        let target = self.collection_drop_target().map(str::to_string);
        if let (Some(drag), Some(collection)) = (self.home.project_drag.take(), target) {
            self.move_to_collection(&drag.path, drag.folder, &collection);
        }
    }

    /// Moves the project at `from`, which had the folder `folder` when it was picked.
    fn move_to_collection(
        &mut self,
        from: &Path,
        folder: Option<storage::fs::FolderId>,
        collection: &str,
    ) {
        if self.flush_autosave().is_err() {
            return;
        }
        if folder.is_none() || self.project_folder(from) != folder {
            self.rescan();
            self.report_file_error(words::projects_move_changed().to_string());
            return;
        }
        let root = storage::layout::projects_root();
        let dir = storage::layout::collection_dir(&root, collection);
        match library::move_project(&root, from, collection) {
            Ok(to) => self.follow_project_move(from, &to),
            Err(_) if storage::layout::check_collection(&root, &dir).is_err() => {
                self.collection_gone(collection);
            }
            Err(e) => self.report_file_error(words::projects_move_failed(e)),
        }
    }

    fn collection_gone(&mut self, collection: &str) {
        self.rescan();
        if matches!(&self.home_view, HomeView::Collection(name) if name == collection) {
            self.navigate(HomeView::Overview);
        }
        self.report_file_error(words::projects_collection_gone(collection));
    }

    /// Moves open tabs, autosaves and pages of the project at `from` along to `to`.
    fn follow_project_move(&mut self, from: &Path, to: &Path) {
        self.follow_project_paths(from, to);
        self.rescan();
        self.end_answered_error();
    }

    pub(crate) fn follow_project_paths(&mut self, from: &Path, to: &Path) {
        let to = to.to_path_buf();
        self.home.hovered_project = None;
        if let Some(autosave) = self.autosave.as_mut().filter(|a| a.path() == from) {
            autosave.move_to(to.clone());
        }
        for open in &mut self.open_projects {
            if open.autosave.path() == from {
                open.autosave.move_to(to.clone());
            }
        }
        if let Some(history) = self.released.remove(from) {
            self.released.insert(to.clone(), history);
        }
        self.sessions.move_to(from, &to);
        self.move_step_reads(from, &to);
        self.follow_tabs(from, &to);
    }

    /// Follows the open project at `from` to the copy of it just written at `to`, leaving `from`
    /// to the log another window saved there.
    pub(crate) fn follow_project_copy(&mut self, from: &Path, to: &Path) {
        let to = to.to_path_buf();
        // The files of a session stay with the log they belong to.
        self.sessions.leave(from);
        let reg = &self.reg;
        if let Some(autosave) = self.autosave.as_mut().filter(|a| a.path() == from) {
            *autosave = autosave.copy_at(to.clone(), &self.project);
            if let Err(e) = autosave.flush(&self.project, &self.project_view, reg) {
                log::error!("keeping the drafts of the copy failed: {e}");
            }
        }
        for open in &mut self.open_projects {
            if open.autosave.path() == from {
                open.autosave = open.autosave.copy_at(to.clone(), &open.project);
                if let Err(e) = open.autosave.flush(&open.project, &open.view, reg) {
                    log::error!("keeping the drafts of the copy failed: {e}");
                }
            }
        }
        self.move_step_reads(from, &to);
        self.follow_tabs(from, &to);
        self.rescan();
    }

    /// Points the tabs, preview guards and pages showing the project at `from` to `to`.
    fn follow_tabs(&mut self, from: &Path, to: &Path) {
        self.follow_closed(from, to);
        let to = to.to_path_buf();
        self.closed_by_switch = std::mem::take(&mut self.closed_by_switch)
            .into_iter()
            .map(|((path, branch), tabs)| {
                let path = if path == from { to.clone() } else { path };
                ((path, branch), tabs)
            })
            .collect();
        for tab in &mut self.tabs {
            if tab.path == from {
                tab.path.clone_from(&to);
            }
        }
        let on_error = match &mut self.file_error {
            Some((_, _, crate::project_io::ErrorOn::Tab(on))) => Some(on),
            _ => None,
        };
        let on_notice = self
            .shell_notice
            .as_mut()
            .and_then(|notice| notice.2.as_mut());
        for shown in on_error.into_iter().chain(on_notice) {
            if shown.path == from {
                shown.path.clone_from(&to);
            }
        }
        self.preview_guards.rename(from, &to);
        self.move_thumbnails(from, &to);
        self.home.expanded = std::mem::take(&mut self.home.expanded)
            .into_iter()
            .map(|(path, folder)| (if path == from { to.clone() } else { path }, folder))
            .collect();
        let views = self
            .home
            .history
            .iter_mut()
            .chain(std::iter::once(&mut self.home_view));
        for view in views {
            if let HomeView::Project { path, .. } = view {
                if path == from {
                    path.clone_from(&to);
                }
            }
        }
    }

    /// The project card that follows the cursor while it is dragged.
    fn project_ghost(&self) -> Option<iced::Element<'_, Message>> {
        let drag = self.home.project_drag.as_ref().filter(|d| d.moved)?;
        Some(icara::explorer::drag_ghost(
            self.home.cursor,
            icara::Icon::Part,
            project_name(&drag.path),
            None,
        ))
    }

    /// The Projects tab: tab strip, navigation header, and the page.
    pub(crate) fn home_page(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, row};

        let page = self.page();
        let phone = page.class == SizeClass::Phone;
        let (side, body): (
            Option<iced::Element<'_, Message>>,
            iced::Element<'_, Message>,
        ) = match &self.home_view {
            HomeView::Overview => (None, self.overview()),
            HomeView::Collection(name) => {
                let (side, body) = self.collection_page(name);
                (Some(self.home_part(SIDE, side)), body)
            }
            HomeView::Project { path, folder } => {
                let (side, body) = self.project_page(path, folder.as_ref());
                (Some(self.home_part(SIDE, side)), body)
            }
        };
        let (side, body) = match side {
            Some(side) if !page.small() => (None, row![side, body].spacing(28).into()),
            side => (side, body),
        };
        let body = column![]
            .push(phone.then(|| self.parent_link()).flatten())
            .push(body)
            .spacing(8);
        let page_column = self.home_column(page, body.into());
        let framed = self.in_safe_area(if page.tabs() {
            icara::tab_strip(
                self.tabs_with_share(|part, content| self.home_part(part, content)),
                column![icara::hairline(icara::theme::OUTLINE), page_column],
            )
        } else {
            page_column.into()
        });
        let content = iced::widget::sensor(
            iced::widget::mouse_area(framed)
                .on_move(|p| Message::Home(HomeMessage::CursorMoved(p))),
        )
        .on_show(|size| Message::Home(HomeMessage::Resized(size)))
        .on_resize(|size| Message::Home(HomeMessage::Resized(size)));
        let content: iced::Element<'_, Message> = if self.drawer_open() {
            icara::focus::unreachable(content)
        } else {
            content.into()
        };
        let mut layers = iced::widget::stack![content];
        if page.small() {
            layers = layers.push(self.in_safe_area(self.home_floating(page, side)));
        }
        let error = self.notice_and_file_error(None, 0.0).is_some();
        let said = self.page_says(page);
        // Always a layer, so an open menu keeps its state when the notice goes. An error lies over
        // the menus and questions.
        let (notice, banner) = if error { (None, said) } else { (said, None) };
        layers = layers.push(notice.unwrap_or_else(|| iced::widget::space().into()));
        if let Some(dropdown) = self.search_dropdown() {
            layers = layers.push(self.in_safe_area(dropdown));
        }
        if let Some(dropdown) = self.recent_dropdown() {
            layers = layers.push(self.in_safe_area(dropdown));
        }
        if let Some(ghost) = self.drag_ghost() {
            layers = layers.push(ghost);
        }
        if let Some(ghost) = self.project_ghost() {
            layers = layers.push(ghost);
        }
        if let Some(menu) = self.home_menu() {
            layers = layers.push(menu);
        }
        if let Some(dialog) = self.delete_dialog() {
            layers = layers.push(self.in_safe_area(dialog));
        }
        if let Some(dialog) = self
            .delete_project_dialog()
            .or_else(|| self.delete_collection_dialog())
        {
            layers = layers.push(dialog);
        }
        if let Some(dialog) = self.step_dialog().or_else(|| self.copy_dialog()) {
            layers = layers.push(self.in_safe_area(dialog));
        }
        if let Some(banner) = banner {
            layers = layers.push(banner);
        }
        if let Some(menu) = self.tab_menu() {
            layers = layers.push(menu);
        }
        if let Some(draft) = &self.home.draft {
            return icara::two_finger_tap::commit_before_tap(
                layers,
                |m| matches!(m, Message::Home(HomeMessage::LeaveDraft)),
                draft.opens_page(),
                Some(|m| matches!(m, Message::Home(HomeMessage::OpenMenu(_)))),
            );
        }
        icara::two_finger_tap(
            layers,
            self.page_takes_tap()
                .then_some(Message::Home(HomeMessage::TapUndo)),
        )
    }

    /// The notices and the file banner at the bottom of the page.
    fn page_says(&self, page: Page) -> Option<iced::Element<'_, Message>> {
        let notice = crate::undo::above_each_other(self.page_notice(), self.running_page_notice());
        let notice = crate::undo::above_each_other(self.lost_text(true), notice);
        let said = self.notice_and_file_error(notice, 0.0)?;
        let said = crate::document_page::at_bottom(said, self.floating_clearance(page).max(16.0));
        Some(self.in_safe_area(self.home_part(Part::View, said)))
    }

    /// The notices of the export and the file reads that run, on the pages without a model.
    pub(crate) fn running_page_notice(&self) -> Option<iced::Element<'_, Message>> {
        crate::undo::above_each_other(self.export_notice(true, true), self.read_notice(true))
    }

    /// How much room to leave for the floating buttons and search field of a small window.
    fn floating_clearance(&self, page: Page) -> f32 {
        let row = icara::floating::FLOATING_HEIGHT + 8.0;
        if page.small() {
            let search = page.class == SizeClass::Phone && self.home.search_open;
            workspace_kit::view_frame::FLOAT_MARGIN + if search { 2.0 * row } else { row }
        } else {
            0.0
        }
    }

    /// `content` as the `part` of the page on screen the keyboard's ring stays in.
    pub(crate) fn home_part<'a>(
        &self,
        part: Part,
        content: impl Into<iced::Element<'a, Message>>,
    ) -> iced::Element<'a, Message> {
        let page = icara::dialog::key_of(&format!("{:?}", self.home_view));
        icara::focus::part(content, part, page)
    }

    /// The navigation header, but on Phone, over the scrolling `body`.
    fn home_column<'a>(
        &'a self,
        page: Page,
        body: iced::Element<'a, Message>,
    ) -> iced::widget::Container<'a, Message> {
        use iced::widget::{column, container};

        let phone = page.class == SizeClass::Phone;
        let sides = if page.small() { 16.0 } else { 32.0 };
        container(
            column![]
                .push((!phone).then(|| {
                    column![
                        self.home_part(Part::Toolbar, self.home_header()),
                        icara::hairline(icara::theme::OUTLINE)
                    ]
                }))
                .push(
                    // Around the list for the room under a short page.
                    self.page_area(
                        icara::scrollable(icara::scroll_lock(
                            self.page_area(
                                container(body)
                                    .padding(iced::Padding {
                                        top: if phone { 12.0 } else { 18.0 },
                                        left: sides,
                                        right: sides,
                                        bottom: if page.small() { 96.0 } else { 24.0 },
                                    })
                                    .width(iced::Length::Fill),
                            ),
                            self.home.drag.as_ref().is_some_and(|d| d.touch)
                                || self.home.project_drag.as_ref().is_some_and(|d| d.touch),
                        ))
                        .id(crate::duplicate::PAGE_SCROLL_ID)
                        .covered_bottom(self.floating_clearance(page))
                        .height(iced::Length::Fill),
                    ),
                ),
        )
        .style(|_theme| container::Style {
            background: Some(iced::Background::Color(icara::theme::PANEL)),
            text_color: Some(icara::theme::INK),
            ..container::Style::default()
        })
        .width(iced::Length::Fill)
        .height(iced::Length::Fill)
    }

    /// On Phone the page above this one, heading the content in place of the breadcrumb.
    fn parent_link(&self) -> Option<iced::Element<'_, Message>> {
        let mut segments = self.breadcrumb();
        segments.pop()?;
        let (name, open) = segments.pop()?;
        let link = icara::link_button(format!("\u{2039} {name}"), Some(open));
        Some(self.home_part(Part::Toolbar, link))
    }

    /// The panel button, the document switcher and on Phone the search
    /// button floating at the bottom, over the drawer of `side` while it is open.
    fn home_floating<'a>(
        &'a self,
        page: Page,
        side: Option<iced::Element<'a, Message>>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, container, row, space};
        use iced::Length::Fill;

        let phone = page.class == SizeClass::Phone;
        let open = page.panels && side.is_some();
        let upright_drawer = open && phone && !page.landscape;
        let left = row![]
            .push(side.is_some().then(|| {
                let toggle = if !open && self.naming() {
                    Message::Home(HomeMessage::AfterNaming(Box::new(Message::TogglePanels)))
                } else {
                    Message::TogglePanels
                };
                icara::shield(icara::panel_button(
                    page.panels,
                    icara::PanelButton::Round,
                    toggle,
                ))
            }))
            .push((!upright_drawer).then(|| icara::shield(self.switcher_button(false))))
            .spacing(8);
        let left = self.with_switcher_list(left);
        let search = (phone && !upright_drawer).then(|| {
            icara::tooltip(
                icara::shield(
                    icara::floating_button(
                        icara::icon(icara::Icon::Search, 20.0, icara::theme::INK),
                        self.home.search_open,
                        Some(Message::Home(HomeMessage::ToggleSearch)),
                    )
                    .name(words::projects_search()),
                ),
                words::projects_search(),
            )
        });
        let share = (page.share && !upright_drawer)
            .then(|| self.round_share_button())
            .flatten();
        let field =
            (phone && self.home.search_open && !open).then(|| icara::shield(self.search_field()));
        let buttons: iced::Element<'a, Message> = container(
            column![]
                .push(field)
                .push(
                    row![left, space().width(Fill)]
                        .push(share)
                        .push(search)
                        .spacing(8),
                )
                .spacing(8),
        )
        .align_bottom(Fill)
        .padding(workspace_kit::view_frame::FLOAT_MARGIN)
        .into();
        let buttons = self.home_part(Part::View, buttons);
        match side.filter(|_| open) {
            Some(side) => {
                let top = if phone { 0.0 } else { HEADER_HEIGHT + 1.0 };
                crate::document_page::drawer(page, top, side, buttons, None)
            }
            None => buttons,
        }
    }

    fn collection_link(&self, name: &str) -> Message {
        Message::Home(
            if matches!(&self.home_view, HomeView::Collection(shown) if shown == name) {
                HomeMessage::ReopenPage
            } else {
                HomeMessage::Navigate(HomeView::Collection(name.to_owned()))
            },
        )
    }

    /// Breadcrumb segments of the current page.
    pub(crate) fn breadcrumb(&self) -> Vec<(String, Message)> {
        let nav = |view: HomeView| Message::Home(HomeMessage::Navigate(view));
        let mut segments = vec![("Hinagata".to_string(), nav(HomeView::Overview))];
        let collection = match &self.home_view {
            HomeView::Overview => None,
            HomeView::Collection(name) => Some(name.clone()),
            HomeView::Project { path, .. } => self
                .home_listing
                .project(path)
                .map(|p| p.collection.clone()),
        };
        if let Some(collection) = collection {
            let open = self.collection_link(&collection);
            segments.push((collection, open));
        }
        if let HomeView::Project { path, folder } = &self.home_view {
            segments.push((
                project_name(path),
                nav(HomeView::Project {
                    path: path.clone(),
                    folder: None,
                }),
            ));
            if let Some(folder) = folder {
                let mut current = project::FolderPath::Root;
                for name in library::folder_names(&project::FolderPath::Path(folder.clone())) {
                    let Ok(next) = project::Path::in_folder(&current, &name) else {
                        break;
                    };
                    segments.push((
                        name,
                        nav(HomeView::Project {
                            path: path.clone(),
                            folder: Some(next.clone()),
                        }),
                    ));
                    current = project::FolderPath::Path(next);
                }
            }
        }
        segments
    }

    /// Back and forward, the breadcrumb, and Import.
    fn home_header(&self) -> iced::Element<'_, Message> {
        use iced::widget::row;

        let back = self.home.position > 0;
        let forward = self.home.position + 1 < self.home.history.len();
        let mut segments = self.breadcrumb();
        let (_, home) = segments.remove(0);
        let menu = match &self.home_view {
            HomeView::Collection(name) => Some((
                0,
                Message::Home(HomeMessage::OpenMenu(MenuTarget::Collection(name.clone()))),
            )),
            HomeView::Project { path, .. } => Some((
                usize::from(self.home_listing.project(path).is_some()),
                Message::Home(HomeMessage::OpenMenu(MenuTarget::Project(path.clone()))),
            )),
            HomeView::Overview => None,
        };
        let pills = self.header_pills();
        let settings: iced::Element<'_, Message> = if self.page().class == SizeClass::Compact {
            // The word would leave the search field no room.
            let button = icara::icon_button(icara::Icon::Settings, Some(open_settings()));
            icara::tooltip(button.name(settings_open()), settings_open())
        } else {
            settings_button().into()
        };
        row![
            icara::icon_button(
                icara::Icon::Back,
                back.then_some(Message::Home(HomeMessage::Back))
            )
            .name(words::projects_back()),
            icara::icon_button(
                icara::Icon::Forward,
                forward.then_some(Message::Home(HomeMessage::Forward))
            )
            .name(words::projects_forward()),
            icara::breadcrumb(
                (
                    words::projects_all(),
                    icara::focus::unreachable(wordmark(self.header_names_app())),
                    home
                ),
                segments,
                menu
            ),
        ]
        .push((pills > 1).then(join_button))
        .push(
            (pills > 0).then(|| {
                icara::pill_button(words::projects_import(), Some(Message::ImportProject))
            }),
        )
        .push(settings)
        .push(self.recent_button())
        .push(self.search_field().width(self.search_width()))
        .spacing(HEADER_SPACING)
        .padding([HEADER_PADDING.height, HEADER_PADDING.width])
        .height(HEADER_HEIGHT)
        .align_y(iced::Alignment::Center)
        .into()
    }

    /// The projects with a card on the page on screen, in its order.
    pub(crate) fn shown_cards(&self) -> Vec<&ProjectCard> {
        let projects = self.home_listing.projects.iter();
        match &self.home_view {
            HomeView::Overview => projects.take(RECENT_PROJECTS).collect(),
            HomeView::Collection(name) => {
                let filter = self.home.filter.to_lowercase();
                projects
                    .filter(|p| p.collection == *name)
                    .filter(|p| {
                        [&p.name, p.description.shown()]
                            .into_iter()
                            .chain(p.tags.shown())
                            .any(|text| text.to_lowercase().contains(&filter))
                    })
                    .filter(|p| {
                        let has: Vec<String> =
                            p.tags.shown().iter().map(|t| t.to_lowercase()).collect();
                        self.home.tag_filter.iter().all(|tag| has.contains(tag))
                    })
                    .collect()
            }
            HomeView::Project { .. } => Vec::new(),
        }
    }

    /// Recent projects, collections and the lessons, those first while a new user is offered one.
    fn overview(&self) -> iced::Element<'_, Message> {
        use iced::widget::column;

        let columns = self.page().card_columns();
        let mut recent: Vec<iced::Element<'_, Message>> = self
            .shown_cards()
            .into_iter()
            .map(|p| self.project_card(p))
            .collect();
        recent.push(self.new_project_card(
            storage::layout::PERSONAL,
            words::projects_new_project_holds(),
        ));
        let mut collections: Vec<iced::Element<'_, Message>> = self
            .home_listing
            .collections
            .iter()
            .map(|c| self.collection_drop_card(c))
            .collect();
        collections.push(self.new_card(
            words::projects_new_collection(),
            words::projects_new_collection_hint(),
            matches!(self.home.draft, Some(Draft::NewCollection(_))),
            HomeMessage::StartNewCollection,
        ));
        let phone = self.page().class == SizeClass::Phone;
        // Both pills beside the heading are wider than a phone.
        let in_header = if phone { 0 } else { self.header_pills() };
        let pills = (in_header < 2).then(|| {
            iced::widget::row![join_button()]
                .push((in_header < 1).then(|| {
                    icara::pill_button(words::projects_import(), Some(Message::ImportProject))
                }))
                .push(phone.then(settings_button))
                .spacing(8)
        });
        let note = (self.backup_note())
            .map(|note| iced::widget::container(note).padding(iced::padding::bottom(12)));
        let heading = column![]
            .push(note)
            .push(icara::display_heading(words::projects_recent()))
            .push(pills)
            .spacing(8);
        // Tab goes through the parts by their number, and no side panel shows on this page.
        let lessons_part = if self.lessons.state.offer {
            SIDE
        } else {
            LESSONS
        };
        let mut lessons = Some(self.home_part(lessons_part, self.learning_center(columns)));
        // Phone has no header to show it in.
        let sections = column![]
            .push(phone.then(|| icara::focus::unreachable(wordmark(true))))
            .push(lessons.take_if(|_| self.lessons.state.offer))
            .push(self.home_part(ACTIONS, heading))
            .push(self.home_part(LIST, card_grid(recent, columns)))
            .spacing(16);
        sections
            .push(icara::display_heading(words::projects_collections()))
            .push(self.home_part(SECOND_LIST, card_grid(collections, columns)))
            .push(lessons)
            .push(
                iced::widget::text(crate::build_caption(crate::BUILD_ID))
                    .size(icara::theme::TEXT_CAPTION)
                    .color(icara::theme::DIMMED_INK),
            )
            .into()
    }

    /// The button that writes the description of `of` in place, or its field while it is written.
    pub(crate) fn description_editor(
        &self,
        of: Described,
        described: bool,
        reads_only: Option<&workspace::ReadOnly>,
    ) -> iced::Element<'_, Message> {
        let hint = match &of {
            Described::Project(_) => words::projects_project_description(),
            Described::Collection(_) => words::projects_collection_description(),
        };
        match &self.home.draft {
            Some(Draft::Description {
                of: written, text, ..
            }) if *written == of => {
                let field = icara::paragraph_field(
                    DRAFT_ID,
                    hint,
                    text,
                    |edit| Message::Home(HomeMessage::EditDescription(edit)),
                    Message::Home(HomeMessage::SubmitDraft),
                );
                icara::commit_outside(
                    iced::widget::column![
                        field,
                        field_hint(
                            words::projects_description_hint,
                            words::projects_description_hint_done
                        )
                    ]
                    .spacing(4),
                    Message::Home(HomeMessage::LeaveDraft),
                    Message::Home(HomeMessage::DismissMenu),
                )
            }
            _ => {
                let label = if described {
                    words::projects_edit_description()
                } else {
                    words::projects_add_description()
                };
                let edit = Message::Home(HomeMessage::StartDescription(of));
                let edit = reads_only.is_none().then_some(edit);
                let button = icara::icon_link_button(icara::Icon::Draft, label, edit);
                with_reason(button, reads_only)
            }
        }
    }

    /// The project's tags with a cross each, over the button that adds one or its field.
    pub(crate) fn tag_editor(
        &self,
        path: &Path,
        tags: Vec<String>,
        reads_only: Option<&workspace::ReadOnly>,
    ) -> iced::Element<'_, Message> {
        let shown: iced::Element<'_, Message> = if tags.is_empty() {
            iced::widget::space().into()
        } else if reads_only.is_some() {
            let tags: Vec<_> = tags.iter().collect();
            icara::tag_labels(&tags, tags.len())
        } else {
            icara::tag_row(tags.into_iter().map(|tag| {
                let remove = HomeMessage::RemoveTag(path.to_path_buf(), tag.clone());
                icara::removable_tag(tag, Message::Home(remove))
            }))
        };
        let adding: iced::Element<'_, Message> = match &self.home.draft {
            Some(Draft::Tag { project, name }) if project == path => {
                let field = icara::system_keyboard(
                    icara::inline_text_hint(
                        words::projects_tag_example(),
                        icara::MAX_NAME,
                        DRAFT_ID,
                        name,
                        draft_input,
                        Message::Home(HomeMessage::SubmitDraft),
                    ),
                    name,
                );
                icara::commit_outside(
                    iced::widget::column![
                        field,
                        field_hint(words::projects_tag_hint, words::projects_tag_hint_done)
                    ]
                    .spacing(4),
                    Message::Home(HomeMessage::LeaveDraft),
                    Message::Home(HomeMessage::DismissMenu),
                )
            }
            _ => {
                let add = Message::Home(HomeMessage::StartTag(path.to_path_buf()));
                let add = reads_only.is_none().then_some(add);
                with_reason(
                    icara::link_button(words::projects_add_tag(), add),
                    reads_only,
                )
            }
        };
        iced::widget::column![shown, adding].spacing(4).into()
    }

    /// Takes the pressed tags no project of the shown collection has from the filter, as the
    /// panel shows none of them to press again.
    pub(crate) fn drop_stale_tag_filter(&mut self) {
        let HomeView::Collection(name) = &self.home_view else {
            return;
        };
        if self.reads_cards() {
            return;
        }
        let has: std::collections::BTreeSet<String> = (self.home_listing.projects.iter())
            .filter(|p| p.collection == *name)
            .flat_map(|p| p.tags.shown().iter().map(|tag| tag.to_lowercase()))
            .collect();
        self.home.tag_filter.retain(|tag| has.contains(tag));
    }

    /// The panel that filters the collection page by the tags of its projects, `None` without any.
    fn tag_filter_panel<'a>(
        &self,
        projects: impl Iterator<Item = &'a ProjectCard>,
    ) -> Option<iced::Element<'a, Message>> {
        let tags: std::collections::BTreeMap<String, &str> = projects
            .flat_map(|p| {
                p.tags
                    .shown()
                    .iter()
                    .map(|tag| (tag.to_lowercase(), tag.as_str()))
            })
            .collect();
        if tags.is_empty() {
            return None;
        }
        let pills = tags.into_iter().map(|(key, tag)| {
            let active = self.home.tag_filter.contains(&key);
            let toggle = Message::Home(HomeMessage::FilterByTag(key));
            icara::tag_pill(tag, active, toggle).into()
        });
        let content = iced::widget::column![
            iced::widget::text(words::projects_filter_tags()).size(icara::theme::TEXT_BODY),
            icara::tag_row(pills),
        ]
        .spacing(6);
        Some(
            icara::panel(words::projects_filter(), content)
                .width(280)
                .into(),
        )
    }

    /// Whether the description of `of` is being written in place.
    pub(crate) fn describing(&self, of: &Described) -> bool {
        matches!(&self.home.draft, Some(Draft::Description { of: written, .. }) if written == of)
    }

    /// A collection card with its menu, its name field while `renames` and it is being renamed.
    fn collection_card<'a>(&self, c: Collection, renames: bool) -> iced::Element<'a, Message> {
        let glyph = if c.name == storage::layout::PERSONAL {
            icara::Icon::Person
        } else {
            icara::Icon::Collection
        };
        let icon = icara::icon(glyph, 64.0, icara::theme::INK);
        // The panel, which never renames, shows the whole description.
        let (described, body) = if renames {
            (c.description, String::new())
        } else {
            (String::new(), c.description)
        };
        match &self.home.draft {
            Some(Draft::RenameCollection { from, name }) if renames && *from == c.name => {
                icara::card(
                    described_title(card_name_field(name, icara::theme::TEXT_TITLE), described),
                    body,
                    iced::widget::space(),
                    icon,
                    None,
                )
                .into()
            }
            _ => {
                let menu = MenuTarget::Collection(c.name.clone());
                let open = self.collection_link(&c.name);
                let card = icara::card(
                    described_title(icara::card_title(c.name.clone()), described),
                    body,
                    iced::widget::space(),
                    icon,
                    Some(open.clone()),
                )
                .on_right_press(Message::Home(HomeMessage::OpenMenu(menu.clone())))
                .on_long_press(Message::Home(HomeMessage::LongPress(menu.clone())));
                card_control(card, c.name, open, Some(menu))
            }
        }
    }

    /// A collection card that takes dragged projects, outlined while one would drop into it.
    fn collection_drop_card<'a>(&self, c: &'a Collection) -> iced::Element<'a, Message> {
        let mut card =
            iced::widget::stack![self.collection_card(c.clone(), true)].width(iced::Length::Fill);
        if self.collection_drop_target() == Some(c.name.as_str()) {
            card = card.push(
                iced::widget::container(iced::widget::space())
                    .width(iced::Length::Fill)
                    .height(iced::Length::Fill)
                    .style(icara::theme::drop_card_style),
            );
        }
        iced::widget::mouse_area(card)
            .on_enter(Message::Home(HomeMessage::DragOverCollection(
                c.name.clone(),
                true,
            )))
            .on_exit(Message::Home(HomeMessage::DragOverCollection(
                c.name.clone(),
                false,
            )))
            .into()
    }

    /// A trailing "+ New" card, or its name field while typing.
    fn new_card(
        &self,
        title: &'static str,
        body: &'static str,
        editing: bool,
        start: HomeMessage,
    ) -> iced::Element<'_, Message> {
        if editing {
            let name = self.home.draft.as_ref().map_or_default(Draft::text);
            return icara::card(
                icara::commit_outside(
                    icara::name_field(
                        icara::inline_text(
                            DRAFT_ID,
                            &name,
                            draft_input,
                            Message::Home(HomeMessage::SubmitDraft),
                        )
                        .size(icara::theme::TEXT_TITLE),
                        &name,
                    ),
                    Message::Home(HomeMessage::LeaveDraft),
                    Message::Home(HomeMessage::DismissMenu),
                ),
                draft_hint(),
                iced::widget::space(),
                iced::widget::space(),
                None,
            )
            .into();
        }
        let start = Message::Home(start);
        let card = icara::card(
            icara::card_title(title),
            body,
            iced::widget::space(),
            iced::widget::space(),
            Some(start.clone()),
        );
        card_control(card, title.to_string(), start, None)
    }

    /// The card after the projects that makes one in `collection`, with `body` under its title.
    fn new_project_card(&self, collection: &str, body: &'static str) -> iced::Element<'_, Message> {
        let naming = matches!(
            &self.home.draft,
            Some(Draft::NewProject { collection: into, .. }) if into == collection
        );
        self.new_card(
            words::projects_new_project(),
            body,
            naming,
            HomeMessage::StartNewProject,
        )
    }

    /// One project card: name, description, document count, tags, collection, and the
    /// thumbnail of [`Self::card_document`], with a pencil while a document keeps a draft.
    pub(crate) fn project_card<'a>(&'a self, p: &'a ProjectCard) -> iced::Element<'a, Message> {
        let renaming = match &self.home.draft {
            Some(Draft::RenameProject { path, name }) if *path == p.path => Some(name.as_str()),
            _ => None,
        };
        let body = card_contents(p);
        let open_view = self.project_view_of(&p.path);
        let aside = self.card_document(p).map_or_else(
            || icara::thumbnail(None, icara::Icon::Part, 72.0, 48.0),
            |entry| {
                let live = open_view.and_then(|view| view.open_document(entry.id));
                let (primary, kind) = live.map_or((entry.primary, entry.kind), |doc| {
                    (doc.primary(), doc.kind())
                });
                self.preview(
                    &p.path,
                    Some(primary),
                    kind.and_then(crate::workspaces::kind_of),
                    72.0,
                    48.0,
                )
            },
        );
        // The ones the page is filtered by come first, so the card shows why it is there.
        let mut tags: Vec<&String> = p.tags.shown().iter().collect();
        tags.sort_by_key(|tag| !self.home.tag_filter.contains(&tag.to_lowercase()));
        let sync = self.sync_status(&p.path).map(|status| {
            let text = iced::widget::text(status.text()).size(icara::theme::TEXT_SMALL);
            icara::tooltip(text, status.tip().to_owned())
        });
        let place = iced::widget::row![
            iced::widget::container(icara::tag_labels(&tags, CARD_TAGS)).width(iced::Length::Fill),
            iced::widget::text(words::projects_in_collection(&p.collection))
                .size(icara::theme::TEXT_SMALL),
        ]
        .spacing(8)
        .align_y(iced::Alignment::End);
        let footer = iced::widget::column![].push(sync).push(place).spacing(4);
        let open = Message::Home(match &self.home.draft {
            Some(Draft::RenameCollection { from, name })
                if *from == p.collection && storage::layout::valid_name(name.trim()) =>
            {
                HomeMessage::OpenAfterRename {
                    path: p.path.clone(),
                    collection: name.trim().to_owned(),
                }
            }
            _ => HomeMessage::OpenProject(p.path.clone()),
        });
        let card = if let Some(name) = renaming {
            icara::card(
                described_title(
                    card_name_field(name, icara::theme::TEXT_TITLE),
                    p.description.shown().clone(),
                ),
                body,
                footer,
                aside,
                None,
            )
        } else {
            let live = open_view.map(|_| self.card_drafts(&p.path));
            let drafts = live.as_deref().unwrap_or(&p.kept);
            icara::card(
                described_title(
                    iced::widget::row![]
                        .push(crate::explorer::kept_mark(drafts, |_| true))
                        .push(icara::card_title(p.name.clone()))
                        .spacing(8)
                        .align_y(iced::Alignment::Center),
                    p.description.shown().clone(),
                ),
                body,
                footer,
                aside,
                Some(open.clone()),
            )
        };
        let menu = MenuTarget::Project(p.path.clone());
        let card = card
            .on_right_press(Message::Home(HomeMessage::OpenMenu(menu.clone())))
            .on_long_press(Message::Home(HomeMessage::LongPress(menu.clone())));
        let card = if renaming.is_some() {
            card.into()
        } else {
            card_control(card, p.name.clone(), open, Some(menu))
        };
        iced::widget::mouse_area(card)
            .on_enter(Message::Home(HomeMessage::HoverProject(
                p.path.clone(),
                true,
            )))
            .on_exit(Message::Home(HomeMessage::HoverProject(
                p.path.clone(),
                false,
            )))
            .into()
    }

    /// The projects of one collection plus a new-project card.
    /// The collection's panel and its project cards, the filter field in the panel on Compact and Phone.
    fn collection_page(
        &self,
        name: &str,
    ) -> (iced::Element<'_, Message>, iced::Element<'_, Message>) {
        use iced::widget::{column, row};

        let page = self.page();
        let in_collection = || {
            self.home_listing
                .projects
                .iter()
                .filter(move |p| p.collection == name)
        };
        let mut cards: Vec<iced::Element<'_, Message>> = self
            .shown_cards()
            .into_iter()
            .map(|p| self.project_card(p))
            .collect();
        let count = in_collection().count();
        cards.push(self.new_project_card(name, words::projects_new_in_collection()));
        let mut collection = self
            .home_listing
            .collections
            .iter()
            .find(|c| c.name == name)
            .cloned()
            .unwrap_or_else(|| Collection {
                name: name.to_string(),
                description: String::new(),
            });
        let of = Described::Collection(name.to_string());
        let described = !collection.description.is_empty();
        if self.describing(&of) {
            collection.description.clear();
        }
        let side = icara::panel(
            words::projects_collection(),
            column![
                self.collection_card(collection, false),
                self.description_editor(of, described, None),
            ]
            .spacing(6),
        )
        .width(280);
        let side = column![side]
            .push(self.tag_filter_panel(in_collection()))
            .spacing(10);
        let filter = filter_field(words::projects_filter_projects(), &self.home.filter);
        let (side, filter) = if page.small() {
            (side.push(filter), None)
        } else {
            (side, Some(filter))
        };
        let heading = row![self.collection_heading(name, words::projects_collection_count(count),)]
            .push(filter)
            .spacing(12)
            .align_y(iced::Alignment::Center);
        (
            side.into(),
            column![
                self.home_part(ACTIONS, heading),
                self.home_part(LIST, card_grid(cards, page.card_columns()))
            ]
            .spacing(18)
            .width(iced::Length::Fill)
            .into(),
        )
    }

    /// The collection page's title with `count` after it: the name being renamed, or the name that renames on a click, but Personal's.
    fn collection_heading<'a>(&self, name: &str, count: String) -> iced::Element<'a, Message> {
        let counted = |name: iced::Element<'a, Message>, count: String| {
            iced::widget::row![name, iced::widget::text(count).size(TEXT_LARGE)]
                .spacing(COUNT_GAP)
                .align_y(iced::Alignment::Center)
                .into()
        };
        if let Some(Draft::RenameCollection { from, name: typed }) = &self.home.draft {
            if from == name {
                return iced::widget::container(counted(
                    card_name_field(typed, icara::theme::TEXT_DISPLAY),
                    count,
                ))
                .width(iced::Length::Fill)
                .into();
            }
        }
        let name = name.to_string();
        let count_width = icara::text_width(&count, TEXT_LARGE) + COUNT_GAP;
        iced::widget::responsive(move |room| {
            let menu = MenuTarget::Collection(name.clone());
            let heading = icara::tap_area(icara::cut_heading(
                &name,
                (room.width - count_width).max(0.0),
            ))
            .on_right_press(Message::Home(HomeMessage::OpenMenu(menu.clone())))
            .on_long_press(Message::Home(HomeMessage::LongPress(menu.clone())));
            let heading = if name == storage::layout::PERSONAL {
                heading.into()
            } else {
                let rename = Message::Home(HomeMessage::StartRenameCollection(name.clone()));
                let heading = heading.on_click(rename.clone());
                card_control(
                    heading,
                    words::projects_collection_name().into(),
                    rename,
                    Some(menu),
                )
            };
            counted(heading, count.clone())
        })
        .height(iced::Length::Shrink)
        .into()
    }

    /// The heading `name` of a page with whatever `with` puts around it, wrapped on Phone where it has a line of its own, else on one line and cut where it doesn't fit.
    pub(crate) fn page_heading<'a>(
        &self,
        name: String,
        with: impl Fn(iced::Element<'a, Message>) -> iced::Element<'a, Message> + 'a,
    ) -> iced::Element<'a, Message> {
        if self.page().class == SizeClass::Phone {
            return with(icara::display_heading(name).into());
        }
        iced::widget::responsive(move |room| with(icara::cut_heading(&name, room.width)))
            .height(iced::Length::Shrink)
            .into()
    }

    /// Entries moving the project at `path` into each collection it is not in.
    fn collection_targets(&self, path: &Path) -> Vec<icara::MenuItem<Message>> {
        let current = self
            .home_listing
            .project(path)
            .map(|p| p.collection.as_str());
        self.home_listing
            .collections
            .iter()
            .filter(|c| Some(c.name.as_str()) != current)
            .map(|c| {
                icara::menu_item(
                    c.name.clone(),
                    Some(Message::Home(HomeMessage::MoveToCollection(
                        path.to_path_buf(),
                        c.name.clone(),
                    ))),
                )
            })
            .collect()
    }

    /// The folder the page shows, the root on every other page.
    fn folder_on_page(&self) -> project::FolderPath {
        match &self.home_view {
            HomeView::Project {
                folder: Some(folder),
                ..
            } => project::FolderPath::Path(folder.clone()),
            _ => project::FolderPath::Root,
        }
    }

    /// The entries of a menu, those that write greyed on the page of a project the user only
    /// reads.
    fn greyed_for_a_reader(
        &self,
        items: Vec<icara::MenuItem<Message>>,
    ) -> Vec<icara::MenuItem<Message>> {
        let page = self.home_view.project_path();
        let Some(why) = page.and_then(|path| self.reads_only(path)) else {
            return items;
        };
        let keep = |message: &Message| match message {
            Message::Home(HomeMessage::Explorer(message)) => message.reads(),
            Message::Home(HomeMessage::Step { .. }) => false,
            _ => true,
        };
        let items = items.into_iter();
        items
            .map(|item| item.greyed_unless(&keep, why.short))
            .collect()
    }

    /// The menu of the project in the folder `path`.
    fn project_menu(&self, path: &Path) -> Vec<icara::MenuItem<Message>> {
        use icara::menu_item;

        let home = |m: HomeMessage| Some(Message::Home(m));
        vec![
            menu_item(
                words::projects_open(),
                home(HomeMessage::OpenProject(path.to_path_buf())),
            ),
            menu_item(
                texts::common::common_rename(),
                home(HomeMessage::StartRenameProject(path.to_path_buf())),
            )
            .shortcut("F2"),
            menu_item(words::projects_move_collection(), None)
                .submenu(self.collection_targets(path)),
            self.session_entry(path),
            menu_item(
                words::projects_export(),
                Some(Message::ExportProject(path.to_path_buf())),
            ),
            menu_item(
                words::projects_save_copy(),
                Some(Message::SaveACopy(path.to_path_buf())),
            ),
            menu_item(
                words::projects_remove_recent(),
                home(HomeMessage::ForgetRecent(path.to_path_buf())),
            ),
            menu_item(
                texts::common::common_delete(),
                home(HomeMessage::AskDeleteProject(path.to_path_buf())),
            )
            .shortcut("Del"),
        ]
    }

    /// The project whose page shows.
    fn page_view(&self) -> Option<&project::ProjectView> {
        self.home_view
            .project_path()
            .and_then(|path| self.project_view_of(path))
            .map(AsRef::as_ref)
    }

    fn naming(&self) -> bool {
        self.home
            .draft
            .as_ref()
            .is_some_and(|draft| !draft.is_text())
    }

    /// The context menu of the Projects tab, when open.
    fn home_menu(&self) -> Option<iced::Element<'_, Message>> {
        use crate::explorer::ExplorerMessage as E;
        use icara::menu_item;

        let menu = self.home.menu.as_ref()?;
        let explorer = |m: E| Some(Message::Home(HomeMessage::Explorer(m)));
        let copy_to = |document| Some(Message::CopyDocument(CopyMessage::FromPage(document)));
        let new_folder = words::projects_new_folder_here();
        let delete = texts::common::common_delete();
        let rename = texts::common::common_rename();
        let open = words::projects_open();
        let items = match &menu.target {
            MenuTarget::Project(path) => self.project_menu(path),
            MenuTarget::Collection(name) => collection_menu(name),
            MenuTarget::NewDocument(folder) => {
                new_document_menu(&crate::workspaces::kinds(), folder, self.page_view())
            }
            MenuTarget::Page => {
                let here = self.folder_on_page();
                let mut items =
                    new_document_items(&crate::workspaces::kinds(), &here, true, self.page_view());
                items.extend([
                    menu_item(new_folder, explorer(E::StartNewFolder(here.clone()))),
                    import_item(here),
                    icara::menu_separator(),
                ]);
                items.extend(self.step_entries());
                items
            }
            MenuTarget::Item(Item::Folder(folder)) => {
                let here = project::FolderPath::Path(folder.clone());
                let item = Item::Folder(folder.clone());
                let mut items =
                    new_document_items(&crate::workspaces::kinds(), &here, true, self.page_view());
                items.extend([
                    menu_item(new_folder, explorer(E::StartNewFolder(here.clone()))),
                    import_item(here),
                    menu_item(
                        words::projects_open_folder(),
                        explorer(E::OpenFolder(folder.clone())),
                    ),
                    menu_item(rename, explorer(E::StartRename(item.clone()))).shortcut("F2"),
                    menu_item(delete, explorer(E::AskDelete(item))).shortcut("Del"),
                ]);
                items
            }
            MenuTarget::Item(item @ Item::Part(part)) => vec![
                menu_item(open, explorer(E::Activate(item.clone()))).shortcut("Enter"),
                menu_item(rename, explorer(E::StartRename(item.clone()))).shortcut("F2"),
                menu_item(
                    words::projects_own_document(),
                    explorer(E::OwnDocument(*part)),
                ),
                menu_item(delete, explorer(E::AskDelete(item.clone()))).shortcut("Del"),
            ],
            MenuTarget::Item(item @ Item::Document(document)) if self.lost_content(*document) => {
                vec![menu_item(delete, explorer(E::AskDelete(item.clone()))).shortcut("Del")]
            }
            MenuTarget::Item(item @ Item::Document(document)) => {
                let targets = self
                    .move_targets(*document)
                    .into_iter()
                    .map(|(label, folder)| menu_item(label, explorer(E::MoveTo(*document, folder))))
                    .collect();
                vec![
                    menu_item(open, explorer(E::Activate(item.clone()))).shortcut("Enter"),
                    menu_item(rename, explorer(E::StartRename(item.clone()))).shortcut("F2"),
                    menu_item(
                        words::projects_duplicate(),
                        explorer(E::Duplicate(*document)),
                    ),
                    menu_item(copy_to_project::words::copying_menu(), copy_to(*document)),
                    menu_item(words::projects_move_to(), None).submenu(targets),
                    menu_item(delete, explorer(E::AskDelete(item.clone()))).shortcut("Del"),
                ]
            }
        };
        let mut items = self.greyed_for_a_reader(items);
        if self.naming() {
            let choose = |command| Message::Home(HomeMessage::AfterNaming(Box::new(command)));
            items = items.into_iter().map(|item| item.map(&choose)).collect();
        }
        let height = icara::menu::menu_height(&items);
        // Before the first frame the page sensor has not reported its size yet.
        let window = if self.home.window == iced::Size::ZERO {
            self.window
        } else {
            self.home.window
        };
        let right = (window.width - icara::menu::MENU_WIDTH - icara::menu::MENU_WIDTH).max(0.0);
        let bottom = (window.height - height - icara::menu::EDGE).max(0.0);
        let position = menu.position;
        let position =
            iced::Point::new(position.x.clamp(0.0, right), position.y.clamp(0.0, bottom));
        Some(icara::bounded_context_menu(
            position,
            window,
            &items,
            menu.submenu,
            |index| Message::Home(HomeMessage::HoverMenu(index)),
            Message::Home(HomeMessage::DismissMenu),
        ))
    }
}

/// The menu of a collection, greying what Personal, the projects folder itself, can't do.
fn collection_menu(name: &str) -> Vec<icara::MenuItem<Message>> {
    let home = |m: HomeMessage| Some(Message::Home(m));
    let personal = (name == storage::layout::PERSONAL).then_some(words::projects_personal());
    let entry = |label: &str, message: HomeMessage| {
        personal.map_or_else(
            || icara::menu_item(label, home(message.clone())),
            |reason| icara::menu_item(label, None).detail(reason),
        )
    };
    vec![
        icara::menu_item(
            words::projects_open(),
            home(HomeMessage::Navigate(HomeView::Collection(
                name.to_string(),
            ))),
        ),
        entry(
            texts::common::common_rename(),
            HomeMessage::StartRenameCollection(name.to_string()),
        ),
        entry(
            texts::common::common_delete(),
            HomeMessage::AskDeleteCollection(name.to_string()),
        ),
    ]
}

/// Why the project of `view` has no use for a new document of `kind`: a drawing before there is
/// anything to draw.
pub fn too_early(
    view: &project::ProjectView,
    kind: workspace_kit::kinds::Kind,
) -> Option<&'static str> {
    let drawn = || {
        let mut kinds = (view.documents())
            .filter_map(|document| document.kind().and_then(crate::workspaces::kind_of));
        kinds.any(|kind| kind != crate::workspaces::DRAWING)
    };
    (kind == crate::workspaces::DRAWING && !drawn()).then(words::projects_nothing_to_draw)
}

/// The New menu of `folder`: an entry creating a document of each of `kinds`, saying what it
/// is, the first highlighted.
fn new_document_menu(
    kinds: &workspace_kit::kinds::Kinds,
    folder: &project::FolderPath,
    view: Option<&project::ProjectView>,
) -> Vec<icara::MenuItem<Message>> {
    new_document_items(kinds, folder, false, view)
        .into_iter()
        .zip(kinds.iter())
        .enumerate()
        .map(|(index, (item, kind))| {
            let early = view.and_then(|view| too_early(view, kind));
            let item = item.detail(early.unwrap_or_else(|| kind.detail()));
            if index == 0 {
                item.highlighted()
            } else {
                item
            }
        })
        .collect()
}

fn import_item(here: project::FolderPath) -> icara::MenuItem<Message> {
    let import = crate::explorer::ExplorerMessage::ImportStep(here);
    icara::menu_item(
        words::projects_import_here(),
        Some(Message::Home(HomeMessage::Explorer(import))),
    )
}

/// Entries creating a document of each of `kinds` in `folder` of the project of `view`, labelled
/// `New part here` while `here`.
fn new_document_items(
    kinds: &workspace_kit::kinds::Kinds,
    folder: &project::FolderPath,
    here: bool,
    view: Option<&project::ProjectView>,
) -> Vec<icara::MenuItem<Message>> {
    kinds
        .iter()
        .map(|kind| {
            let label = if here {
                format!("New {} here", kind.label().to_lowercase())
            } else {
                kind.label().to_string()
            };
            if let Some(reason) = view.and_then(|view| too_early(view, kind)) {
                return icara::menu_item(label, None).detail(reason);
            }
            icara::menu_item(
                label,
                Some(Message::Home(HomeMessage::Explorer(
                    crate::explorer::ExplorerMessage::NewDocument(folder.clone(), kind),
                ))),
            )
        })
        .collect()
}

/// What ends the field above it: the keys, or the one a keyboard on screen has and `Cancel` after
/// a touch, as a finger has no Esc.
fn field_hint<'a>(keys: texts::Text, done: texts::Text) -> iced::Element<'a, Message> {
    let caption = |hint: &'static str| {
        iced::widget::text(hint)
            .size(icara::theme::TEXT_CAPTION)
            .color(icara::theme::DIMMED_INK)
    };
    if !icara::density::touch() {
        return caption(keys()).into();
    }
    iced::widget::row![
        caption(done()),
        icara::link_button(
            texts::common::common_cancel(),
            Some(Message::Home(HomeMessage::CancelDraft))
        ),
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center)
    .into()
}

const fn draft_input(text: String) -> Message {
    Message::Home(HomeMessage::DraftInput(text))
}

/// `card` as a control of the keyboard, which knows it by `name`: Enter sends `open`, Space opens
/// the menu of its `target` or without one does as Enter, and F2 and Delete act on the target.
pub fn card_control<'a>(
    card: impl Into<iced::Element<'a, Message>>,
    name: String,
    open: Message,
    target: Option<MenuTarget>,
) -> iced::Element<'a, Message> {
    let menu = target
        .clone()
        .map(|target| move |at| Message::Home(HomeMessage::OpenMenuAt(target.clone(), at)));
    icara::focus::stop(card, name, icara::focus::Role::Row)
        .on_press_maybe(Some(move || open.clone()))
        .on_menu_maybe(menu)
        .on_key(move |key| {
            let renames = *key == ShellKey::Named(Named::F2);
            let deletes = matches!(key, ShellKey::Named(Named::Delete | Named::Backspace));
            let message = match target.as_ref()? {
                MenuTarget::Project(path) if renames => {
                    HomeMessage::StartRenameProject(path.clone())
                }
                MenuTarget::Project(path) if deletes => HomeMessage::AskDeleteProject(path.clone()),
                MenuTarget::Collection(name) if name == storage::layout::PERSONAL => return None,
                MenuTarget::Collection(name) if renames => {
                    HomeMessage::StartRenameCollection(name.clone())
                }
                MenuTarget::Collection(name) if deletes => {
                    HomeMessage::AskDeleteCollection(name.clone())
                }
                _ => return None,
            };
            Some(Message::Home(message))
        })
        .radius(|_theme| icara::theme::RADIUS_LG.into())
        .into()
}

/// A page filter field: magnifier and inline text, Esc clears it.
pub fn filter_field<'a>(placeholder: &'a str, value: &'a str) -> iced::Element<'a, Message> {
    iced::widget::container(
        icara::search_field(placeholder, value)
            .id("home-filter")
            .on_input(|t| Message::Home(HomeMessage::Filter(t)))
            .on_submit(Message::Home(HomeMessage::Filter(value.to_string()))),
    )
    .width(240)
    .into()
}

/// Lays cards out in rows of `columns`, keeping column widths for a short
/// last row.
pub fn card_grid(
    mut cards: Vec<iced::Element<'_, Message>>,
    columns: usize,
) -> iced::Element<'_, Message> {
    let mut rows = iced::widget::column![].spacing(18);
    while !cards.is_empty() {
        let take = cards.len().min(columns);
        let chunk: Vec<_> = cards.drain(..take).collect();
        rows = rows.push(icara::card_row(chunk, columns));
    }
    rows.into()
}

/// What the card of `project` says of its contents.
fn card_contents(project: &ProjectCard) -> String {
    match (&project.error, &project.documents) {
        (Some(error), _) => words::projects_card_error(error),
        (None, Known::Waiting(said)) if said.is_empty() => {
            words::projects_card_reading().to_string()
        }
        (None, documents) => words::projects_documents(documents.shown().len()),
    }
}

/// `title` over the first two lines of `description`, for a card.
fn described_title<'a>(
    title: impl Into<iced::Element<'a, Message>>,
    description: String,
) -> iced::Element<'a, Message> {
    iced::widget::column![title.into()]
        .push(
            (!description.is_empty())
                .then(|| icara::ellipsized_lines(description, icara::theme::TEXT_BODY, 2)),
        )
        .spacing(6)
        .into()
}

/// The inline field renaming a project or collection, sized `size`.
pub fn card_name_field<'a>(name: &str, size: f32) -> iced::Element<'a, Message> {
    icara::commit_outside(
        icara::name_field(
            icara::inline_text(
                DRAFT_ID,
                name,
                draft_input,
                Message::Home(HomeMessage::SubmitDraft),
            )
            .size(size),
            name,
        ),
        Message::Home(HomeMessage::LeaveDraft),
        Message::Home(HomeMessage::DismissMenu),
    )
}

/// Keys of the Projects tab, the mouse back and forward buttons, and the
/// presses, moves and releases that drive its drags.
pub fn subscription() -> iced::Subscription<Message> {
    iced::event::listen_with(|event, status, _window| event_message(&event, status))
}

/// The Projects tab message bound to an event, also for captured keys.
pub fn event_message(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    use crate::search::SearchMessage;
    use iced::keyboard::{key::Named, Event as KeyEvent, Key as K};
    let message = match event {
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Back)) => {
            HomeMessage::Back
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Forward)) => {
            HomeMessage::Forward
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
            HomeMessage::DragRelease
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(_)) => HomeMessage::Released,
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)) => {
            HomeMessage::Press
        }
        iced::Event::Touch(
            iced::touch::Event::FingerPressed { position, .. }
            | iced::touch::Event::FingerMoved { position, .. },
        ) => HomeMessage::CursorMoved(*position),
        iced::Event::Touch(iced::touch::Event::FingerLifted { .. }) => HomeMessage::DragRelease,
        iced::Event::Touch(iced::touch::Event::FingerLost { .. }) => HomeMessage::DragCancel,
        iced::Event::Keyboard(KeyEvent::KeyPressed { key, modifiers, .. }) => match key.as_ref() {
            K::Named(Named::Escape) => HomeMessage::Escape,
            K::Named(Named::ArrowDown) => HomeMessage::Search(SearchMessage::Move(1)),
            K::Named(Named::ArrowUp) => HomeMessage::Search(SearchMessage::Move(-1)),
            K::Character("f") if icara::modifiers::primary_held(*modifiers) => {
                HomeMessage::Search(SearchMessage::Focus)
            }
            _ if status == iced::event::Status::Captured => return None,
            K::Named(Named::ArrowLeft) if modifiers.alt() => HomeMessage::Back,
            K::Named(Named::ArrowRight) if modifiers.alt() => HomeMessage::Forward,
            K::Named(Named::Enter) => HomeMessage::Key(Key::Enter),
            K::Named(Named::F2) => HomeMessage::Key(Key::Rename),
            K::Named(Named::Delete | Named::Backspace) => HomeMessage::Key(Key::Delete),
            _ => return None,
        },
        _ => return None,
    };
    Some(Message::Home(message))
}

/// `button`, greyed when `reads_only`, whose tip then says why.
pub fn with_reason<'a>(
    button: icara::Button<'a, Message>,
    reads_only: Option<&workspace::ReadOnly>,
) -> iced::Element<'a, Message> {
    match reads_only {
        Some(why) => icara::tooltip(button, why.text.clone()),
        None => button.into(),
    }
}

const JOIN: &str = "Join with a code";

fn join_button<'a>() -> icara::Button<'a, Message> {
    let join = Message::SessionBox(crate::session_boxes::BoxMessage::Join);
    icara::pill_button(JOIN, Some(join))
}

const fn open_settings() -> Message {
    Message::Settings(crate::settings::SettingsMessage::Open)
}

fn settings_button<'a>() -> icara::Button<'a, Message> {
    icara::pill_button(settings_open(), Some(open_settings()))
}

/// The wordmark: the mark, followed by the app's name in serif when `named`.
fn wordmark<'a>(named: bool) -> iced::Element<'a, Message> {
    let mark = icara::mark(icara::marks::HINAGATA, MARK_SIZE);
    let name = named.then(|| iced::widget::text("Hinagata"));
    iced::widget::row![iced::widget::container(mark).id(MARK_ID)]
        .push(name.map(|name| name.size(30).font(icara::fonts::SERIF)))
        .spacing(MARK_GAP)
        .align_y(iced::Alignment::Center)
        .into()
}

/// Finds where the window shows the mark of the wordmark.
#[cfg(any(target_arch = "wasm32", debug_driver))]
#[derive(Default)]
pub struct FindMark(pub Option<iced::Rectangle>);

#[cfg(any(target_arch = "wasm32", debug_driver))]
impl Operation<Option<iced::Rectangle>> for FindMark {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Option<iced::Rectangle>>)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&iced::widget::Id>, bounds: iced::Rectangle) {
        if id == Some(&iced::widget::Id::new(MARK_ID)) {
            self.0 = Some(bounds);
        }
    }

    fn finish(&self) -> Outcome<Option<iced::Rectangle>> {
        Outcome::Some(self.0)
    }
}

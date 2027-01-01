//! The project page: a file explorer tree of folders and documents.

use crate::home::{
    card_control, words, Described, Draft, HomeMessage, HomeView, MenuTarget, Rename, ACTIONS,
    DRAFT_ID, LIST,
};
use crate::page_undo::place;
use crate::step_import::Place;
use crate::workspaces::PART;
use crate::{App, Message};
use assembly_module::assembly::InlinePart;
use assembly_module::tool::ItemTool;
use assembly_module::AssemblyModule;
use modeling_module::expression::LengthUnit;
use project::{FolderPath, Path as DocPath};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use workspace_kit::document_order::{document_order, Group};
use workspace_kit::kinds::Kind;
use workspace_kit::ui::library::name_order;

/// A row of the explorer tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Folder(DocPath),
    Document(project::DocumentId),
    /// An inline part, listed under its assembly.
    Part(project::DataId),
}

impl Item {
    /// Whether `view` still holds it.
    pub fn is_in(&self, view: &project::ProjectView) -> bool {
        match self {
            Self::Document(document) => view.open_document(*document).is_some(),
            Self::Part(part) => view.owner_of(*part).is_some(),
            Self::Folder(folder) => view.folders().contains(folder),
        }
    }
}

/// Interactions with the explorer tree.
#[derive(Debug, Clone)]
pub enum ExplorerMessage {
    Select(Item),
    /// Opens a document or toggles a folder.
    Activate(Item),
    /// Opens the tab of a document or an inline part with all its comments.
    OpenComments(project::DataId),
    ToggleFolder(DocPath),
    /// Shows or hides the inline parts under an assembly.
    ToggleParts(project::DocumentId),
    NewDocument(FolderPath, Kind),
    ImportStep(FolderPath),
    StartNewFolder(FolderPath),
    #[cfg_attr(not(debug_driver), allow(dead_code))]
    CreateFolder(FolderPath, String),
    OpenFolder(DocPath),
    StartRename(Item),
    MoveTo(project::DocumentId, FolderPath),
    /// Copies a document beside it and selects the copy.
    Duplicate(project::DocumentId),
    /// Moves an inline part into a Part document of its own.
    OwnDocument(project::DataId),
    AskDelete(Item),
    ConfirmDelete,
    CancelDelete,
    ClearSelection,
    /// A finger tapped a row: selects it without picking it up.
    Tap(Item),
}

impl ExplorerMessage {
    /// Whether it changes nothing in the project, so a viewer may do it.
    pub const fn reads(&self) -> bool {
        matches!(
            self,
            Self::Select(_)
                | Self::Activate(_)
                | Self::OpenComments(_)
                | Self::ToggleFolder(_)
                | Self::ToggleParts(_)
                | Self::OpenFolder(_)
                | Self::CancelDelete
                | Self::ClearSelection
                | Self::Tap(_)
        )
    }
}

/// A press on an explorer row that becomes a drag once the cursor travels.
#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "where the cursor is and how the drag started are independent flags"
)]
pub struct ItemDrag {
    pub item: Item,
    pub from: iced::Point,
    pub moved: bool,
    /// Row under the cursor, with the folder a drop on it moves into.
    pub over: Option<(Item, FolderPath)>,
    /// When the cursor entered the row under it.
    pub over_since: iced::time::Instant,
    /// The cursor is over the listing of the page.
    pub over_page: bool,
    /// Data of the document tab under the cursor, and when the cursor entered it.
    pub over_tab: Option<(crate::tabs::Shown, iced::time::Instant)>,
    /// The cursor is over the free view of the document on screen.
    pub over_view: bool,
    /// A finger's long press picked the row up, so its menu closes once it moves.
    pub touch: bool,
}

/// Cursor travel in logical pixels that turns a press into a drag.
pub const DRAG_THRESHOLD: f32 = 4.0;

/// How long a drag hovers over a collapsed folder before it expands.
const HOVER_EXPAND_DELAY: iced::time::Duration = iced::time::Duration::from_millis(500);

/// Error renaming a document.
#[derive(Debug, thiserror::Error)]
pub enum RenameDocumentError {
    #[error("The document no longer exists.")]
    Gone,
    #[error("Document names can't be empty.")]
    Empty,
    #[error("A document or folder with this name already exists here.")]
    NameTaken,
}

/// Id of the document title field, focused when a new document opens.
pub const DOC_TITLE_ID: &str = "doc-title";

const fn explorer(message: ExplorerMessage) -> Message {
    Message::Home(HomeMessage::Explorer(message))
}

/// "edited 5 min ago" style label of an edit time in epoch seconds.
fn edited_label(edited: Option<u64>, now: u64) -> String {
    let Some(edited) = edited else {
        return String::new();
    };
    let ago = now.saturating_sub(edited);
    let when = match ago {
        0..60 => "just now".to_string(),
        60..3600 => format!("{} min ago", ago / 60),
        3600..86_400 => format!("{} h ago", ago / 3600),
        86_400..172_800 => "yesterday".to_string(),
        _ => format!("{} days ago", ago / 86_400),
    };
    format!("edited {when}")
}

impl App {
    fn page_project(&self) -> Option<&Path> {
        self.home_view.project_path()
    }

    /// Folder a dragged item would be dropped in, never the one it is in, a dragged folder or one inside it.
    pub(crate) fn drop_target(&self) -> Option<FolderPath> {
        let drag = self.home.drag.as_ref().filter(|d| d.moved)?;
        if self.reads_only(self.page_project()?).is_some() {
            return None;
        }
        let target = drag.over.as_ref().map(|(_, f)| f.clone()).or_else(|| {
            let HomeView::Project { folder, .. } = &self.home_view else {
                return None;
            };
            drag.over_page
                .then(|| folder.clone().map_or(FolderPath::Root, FolderPath::Path))
        })?;
        let current = match &drag.item {
            Item::Folder(dragged) => {
                if let FolderPath::Path(folder) = &target {
                    if folder == dragged || folder.is_inside(dragged) {
                        return None;
                    }
                }
                dragged.parent()
            }
            Item::Document(document) => self
                .page_project()
                .and_then(|p| self.project_view_of(p))?
                .open_document(*document)?
                .path()
                .map_or(FolderPath::Root, DocPath::parent),
            Item::Part(_) => return None,
        };
        (target != current).then_some(target)
    }

    /// The faded copy of the dragged row beside the cursor.
    pub(crate) fn drag_ghost(&self) -> Option<iced::Element<'_, Message>> {
        let drag = self.home.drag.as_ref().filter(|d| d.moved)?;
        let view = self.page_project().and_then(|p| self.project_view_of(p))?;
        let (glyph, name) = match &drag.item {
            Item::Folder(folder) => (icara::Icon::Folder, folder.get_name().into_owned()),
            Item::Document(id) => {
                let document = view.open_document(*id)?;
                let kind = document
                    .kind()
                    .and_then(crate::workspaces::kind_of)
                    .unwrap_or(PART);
                (kind.icon(), document.name().into_owned())
            }
            Item::Part(data) => (
                PART.icon(),
                workspace_kit::documents::inline_host(view, *data)?.1,
            ),
        };
        let refusal = self.landing().and_then(|(_, source)| source.err());
        Some(icara::explorer::drag_ghost(
            self.home.cursor,
            glyph,
            name,
            refusal,
        ))
    }

    /// Follows the cursor with a pressed explorer row.
    pub(crate) fn drag_to(&mut self, position: iced::Point) {
        if let Some(drag) = &mut self.home.drag {
            let threshold = if drag.touch {
                icara::pointer::TAP_SLOP
            } else {
                DRAG_THRESHOLD
            };
            if !drag.moved && drag.from.distance(position) > threshold {
                drag.moved = true;
                if drag.touch {
                    self.home.menu = None;
                }
            }
        }
    }

    /// Picks up `item` for a finger drag starting at `from`, after a long press selected it.
    pub(crate) fn pick_up(&mut self, item: Item, from: iced::Point) {
        self.home.drag = Some(ItemDrag {
            item: item.clone(),
            from,
            moved: false,
            over: None,
            over_since: iced::time::Instant::now(),
            over_page: true,
            over_tab: None,
            over_view: false,
            touch: true,
        });
        self.home.selected = Some(item);
    }

    /// Expands the collapsed folder a drag has hovered over long enough.
    pub(crate) fn expand_hovered_folder(&mut self) {
        let Some(drag) = self.home.drag.as_ref().filter(|d| d.moved) else {
            return;
        };
        let Some((Item::Folder(folder), _)) = drag
            .over
            .clone()
            .filter(|_| drag.over_since.elapsed() >= HOVER_EXPAND_DELAY)
        else {
            return;
        };
        if self.drop_target() != Some(FolderPath::Path(folder.clone())) {
            return;
        }
        if let Some(path) = self.page_project().map(Path::to_path_buf) {
            self.home.expanded.insert((path, folder));
        }
    }

    /// Moves a dragged item into the folder under the cursor.
    pub(crate) fn drop_item(&mut self) {
        let target = self.drop_target();
        let Some(drag) = self.home.drag.take() else {
            return;
        };
        if let (Some(folder), Some(path)) = (target, self.page_project().map(Path::to_path_buf)) {
            match drag.item {
                Item::Document(document) => self.move_document(&path, document, folder),
                Item::Folder(dragged) => self.move_folder(&path, &dragged, folder),
                Item::Part(_) => {}
            }
        }
    }

    /// Says so when the user only reads the project at `path`.
    pub(crate) fn refuses_on_page(&mut self, path: &Path) -> bool {
        let Some(why) = self.reads_only(path) else {
            return false;
        };
        self.home.confirm_delete = None;
        // It says so again after a dismissed one.
        self.file_error.take_if(|(_, dismissed, _)| *dismissed);
        self.tell(why.text.into_owned());
        true
    }

    pub(crate) fn update_explorer(&mut self, message: ExplorerMessage) -> iced::Task<Message> {
        use ExplorerMessage as E;
        let Some(path) = self.page_project().map(Path::to_path_buf) else {
            return iced::Task::none();
        };
        if !message.reads() && self.refuses_on_page(&path) {
            return iced::Task::none();
        }
        match message {
            E::Select(item) => {
                self.home.drag = Some(ItemDrag {
                    item: item.clone(),
                    from: self.home.cursor,
                    moved: false,
                    over: None,
                    over_since: iced::time::Instant::now(),
                    over_page: true,
                    over_tab: None,
                    over_view: false,
                    touch: false,
                });
                self.home.selected = Some(item);
            }
            E::Tap(item) => self.home.selected = Some(item),
            E::ClearSelection => self.home.selected = None,
            E::Activate(Item::Document(id)) => self.open_tab(&path, id),
            E::Activate(Item::Part(data)) => {
                if let Some(document) = self.project_view_of(&path).and_then(|v| v.owner_of(data)) {
                    self.open_data(&path, document, data);
                }
            }
            E::OpenComments(data) => self.open_comments(&path, data),
            E::ToggleParts(document) => {
                let key = (path, document);
                if !self.home.open_assemblies.remove(&key) {
                    self.home.open_assemblies.insert(key);
                }
            }
            E::OwnDocument(part) => self.move_out_inline_part(&path, part),
            E::Activate(Item::Folder(folder)) | E::ToggleFolder(folder) => {
                let key = (path, folder);
                if !self.home.expanded.remove(&key) {
                    self.home.expanded.insert(key);
                }
            }
            E::NewDocument(folder, kind) => return self.new_document(&path, &folder, kind),
            E::ImportStep(folder) => return self.pick_step(&path, Place::Folder(folder)),
            E::StartNewFolder(parent) => {
                let taken = |name: &str| {
                    self.project_view_of(&path).is_some_and(|view| {
                        DocPath::in_folder(&parent, name).is_ok_and(|p| view.path_taken(&p))
                    })
                };
                let mut name = "New folder".to_string();
                for n in 2.. {
                    if !taken(&name) {
                        break;
                    }
                    name = format!("New folder ({n})");
                }
                if let FolderPath::Path(parent) = &parent {
                    self.home.expanded.insert((path, parent.clone()));
                }
                return self.start_draft(Draft::NewFolder { parent, name });
            }
            E::CreateFolder(parent, name) => self.create_folder(&parent, &name),
            E::OpenFolder(folder) => self.navigate(HomeView::Project {
                path,
                folder: Some(folder),
            }),
            E::StartRename(item) => {
                let name = match &item {
                    Item::Folder(folder) => folder.get_name().into_owned(),
                    Item::Document(id) => self
                        .project_view_of(&path)
                        .and_then(|v| v.open_document(*id).map(|d| d.name().into_owned()))
                        .unwrap_or_default(),
                    Item::Part(data) => self
                        .project_view_of(&path)
                        .and_then(|v| workspace_kit::documents::inline_host(v, *data))
                        .map_or_default(|(_, name)| name),
                };
                return self.start_draft(Draft::Rename { item, name });
            }
            E::MoveTo(document, folder) => self.move_document(&path, document, folder),
            E::Duplicate(document) => return self.duplicate(&path, document, false),
            E::AskDelete(item) => self.ask_delete(&path, item),
            E::CancelDelete => self.home.confirm_delete = None,
            E::ConfirmDelete => {
                if let Some(item) = self.home.confirm_delete.take() {
                    self.delete_item(&path, &item);
                }
            }
        }
        iced::Task::none()
    }

    /// The name of the open project at `path` for its first part, `None` once it has documents or
    /// while nobody named it.
    fn first_part_name(&self, path: &Path) -> Option<String> {
        let view = self.project_view_of(path)?;
        let name = path.file_name()?.to_str()?;
        let number = name.strip_prefix(crate::home::NEW_PROJECT);
        let named = number.is_none_or(|n| !n.is_empty() && !n.starts_with(" ("));
        (named && view.documents().next().is_none()).then(|| name.to_owned())
    }

    /// Creates the document `Untitled N` of `kind` in `folder` and opens it, the first part of a
    /// project under the project's name.
    fn new_document(
        &mut self,
        path: &Path,
        folder: &FolderPath,
        kind: Kind,
    ) -> iced::Task<Message> {
        let length = self.new_document_length;
        let first = (kind == crate::workspaces::PART)
            .then(|| self.first_part_name(path))
            .flatten();
        let created = self.create_document(path, folder, kind, length, |n| {
            let first = first.clone().filter(|_| n == 1);
            first.unwrap_or_else(|| format!("Untitled {n}"))
        });
        if let FolderPath::Path(folder) = folder {
            self.home
                .expanded
                .insert((path.to_path_buf(), folder.clone()));
        }
        if let Some(id) = created {
            self.open_tab(path, id);
        }
        iced::Task::none()
    }

    /// Adds a document of `kind` that shows lengths in `length` to `folder` of the open project at
    /// `path`, with the first free name of those `name` gives for 1, 2 and so on.
    pub(crate) fn create_document(
        &mut self,
        path: &Path,
        folder: &FolderPath,
        kind: Kind,
        length: LengthUnit,
        name: impl Fn(usize) -> String,
    ) -> Option<project::DocumentId> {
        let mut created = None;
        let result = self.edit_project(path, None, |view, cb| {
            created = Some(add_document(view, cb, folder, kind, length, name)?);
            Ok::<(), project::PathCreationError>(())
        });
        if let Err(e) = result {
            self.report_file_error(format!("Creating the document failed. {e}"));
        }
        created
    }

    pub(crate) fn create_folder(&mut self, parent: &FolderPath, name: &str) {
        let Some(path) = self.page_project().map(Path::to_path_buf) else {
            return;
        };
        if name.is_empty() {
            return;
        }
        let result = self.edit_project(&path, None, |view, cb| {
            let mut folder = DocPath::in_folder(parent, name)?;
            let mut n = 2;
            while view.path_taken(&folder) {
                folder = DocPath::in_folder(parent, &format!("{name} ({n})"))?;
                n += 1;
            }
            view.create_folder(cb, folder)
                .expect("the loop above ends on a free path");
            Ok::<(), project::PathCreationError>(())
        });
        if let Err(e) = result {
            self.report_file_error(format!("Creating the folder failed. {e}"));
        }
    }

    pub(crate) fn rename_item(&mut self, item: &Item, name: &str) -> Rename {
        let Some(path) = self.page_project().map(Path::to_path_buf) else {
            return Rename::Refused;
        };
        if name.is_empty() {
            return Rename::Refused;
        }
        match item {
            Item::Document(id) => return self.rename_document(&path, *id, name, None),
            Item::Part(data) => {
                let host = self
                    .project_view_of(&path)
                    .and_then(|v| workspace_kit::documents::inline_host(v, *data));
                if let Some((host, _)) = host {
                    self.rename_inline_part(&path, host, *data, name, None);
                }
            }
            Item::Folder(folder) => {
                let target = folder.with_name(name);
                if *folder == target {
                    return Rename::Unchanged;
                }
                let result = self.edit_project(&path, None, |view, cb| {
                    view.move_folder(cb, folder, target.clone())
                });
                if let Err(e) = result {
                    self.report_file_error(format!("Renaming failed. {e}"));
                    return Rename::Refused;
                }
                self.follow_folder_move(&path, folder, &target);
                return Rename::Folder {
                    from: folder.clone(),
                    to: target,
                };
            }
        }
        Rename::Unchanged
    }

    /// Renames a document of the open project at `path`, refusing a name
    /// another document or folder in its folder has, into the undo history of
    /// `scope`, or the project's own for `None`.
    pub(crate) fn rename_document(
        &mut self,
        path: &Path,
        document: project::DocumentId,
        name: &str,
        scope: Option<project::DataId>,
    ) -> Rename {
        let result = self.edit_project(path, scope, |view, cb| {
            let doc = view
                .open_document(document)
                .ok_or(RenameDocumentError::Gone)?;
            let folder = doc.path().map_or(FolderPath::Root, DocPath::parent);
            let target =
                DocPath::in_folder(&folder, name).map_err(|_| RenameDocumentError::Empty)?;
            if doc.path() != Some(&target) {
                if view.path_taken(&target) {
                    return Err(RenameDocumentError::NameTaken);
                }
                doc.rename(cb, name);
            }
            Ok(())
        });
        if let Err(e) = result {
            self.report_file_error(format!("Renaming failed. {e}"));
            return Rename::Refused;
        }
        // Commands refer to a document by ID, which survives the rename.
        Rename::Unchanged
    }

    /// Renames the inline part `part` of `assembly` like its Parts panel, into the undo history of `scope`, or the project's own for `None`.
    pub(crate) fn rename_inline_part(
        &mut self,
        path: &Path,
        assembly: project::DataId,
        part: project::DataId,
        name: &str,
        scope: Option<project::DataId>,
    ) {
        let _ = self.edit_project(path, scope, |view, cb| {
            if let Some(host) = view.open_data_by_id::<AssemblyModule>(assembly) {
                let renamed = ItemTool::of(&host).rename_part(part, name);
                assembly_module::tool::record(renamed, &host, cb);
            }
            Ok::<(), std::convert::Infallible>(())
        });
    }

    /// Moves the inline part `part` of `assembly` into a Part document of its
    /// own, into the undo history of `scope`, or the project's own for `None`.
    pub(crate) fn move_to_own_document(
        &mut self,
        path: &Path,
        assembly: project::DataId,
        part: project::DataId,
        scope: Option<project::DataId>,
    ) {
        let result = self.edit_project(path, scope, |view, cb| {
            assembly_module::move_to_own_document(view, cb, assembly, part).map(|_| ())
        });
        if let Err(e) = result {
            self.report_file_error(format!("Moving the part to its own document failed. {e}"));
        }
        self.close_vanished_tabs();
    }

    /// Keeps expanded folders and folder pages on a moved folder.
    pub(crate) fn follow_folder_move(&mut self, path: &Path, from: &DocPath, to: &DocPath) {
        self.home.expanded = std::mem::take(&mut self.home.expanded)
            .into_iter()
            .map(|(p, f)| {
                let moved = (p == path).then(|| f.rebased(from, to)).flatten();
                (p, moved.unwrap_or(f))
            })
            .collect();
        let views = self
            .home
            .history
            .iter_mut()
            .chain(std::iter::once(&mut self.home_view));
        for view in views {
            if let HomeView::Project {
                path: p,
                folder: Some(open),
            } = view
            {
                if p == path {
                    if let Some(moved) = open.rebased(from, to) {
                        open.clone_from(&moved);
                    }
                }
            }
        }
        self.move_step_folder(path, from, to);
        self.home.selected = Some(Item::Folder(to.clone()));
    }

    fn move_document(&mut self, path: &Path, document: project::DocumentId, target: FolderPath) {
        let result = self.edit_project(path, None, |view, cb| {
            view.open_document(document)
                .map_or(Ok(()), |doc| doc.move_to_folder(cb, target.clone()))
        });
        if let Err(e) = result {
            self.report_file_error(format!("Moving failed. {e}"));
            return;
        }
        let name = self
            .project_view_of(path)
            .and_then(|view| Some(view.open_document(document)?.name().into_owned()));
        if let Some(name) = name {
            self.offer_undo(path, format!("Moved {name} to {}.", place(&target)));
        }
        if let FolderPath::Path(folder) = target {
            self.home.expanded.insert((path.to_path_buf(), folder));
        }
    }

    fn move_folder(&mut self, path: &Path, folder: &DocPath, target: FolderPath) {
        let Ok(to) = DocPath::in_folder(&target, &folder.get_name()) else {
            return;
        };
        let result = self.edit_project(path, None, |view, cb| {
            view.move_folder(cb, folder, to.clone())
        });
        if let Err(e) = result {
            self.report_file_error(format!("Moving failed. {e}"));
            return;
        }
        self.follow_folder_move(path, folder, &to);
        self.offer_undo(
            path,
            format!("Moved {} to {}.", folder.get_name(), place(&target)),
        );
        if let FolderPath::Path(target) = target {
            self.home.expanded.insert((path.to_path_buf(), target));
        }
    }

    /// Moves the inline part `part` out of its assembly into a document of its own.
    fn move_out_inline_part(&mut self, path: &Path, part: project::DataId) {
        let host_of = |app: &Self| {
            app.project_view_of(path)
                .and_then(|view| workspace_kit::documents::inline_host(view, part))
        };
        let Some((host, name)) = host_of(self) else {
            return;
        };
        self.move_to_own_document(path, host, part, None);
        if host_of(self).is_none() {
            self.offer_undo(path, format!("Moved {name} to its own document."));
        }
    }

    /// Opens the delete confirm for `item`.
    fn ask_delete(&mut self, path: &Path, item: Item) {
        if let Item::Part(part) = item {
            // The build the delete reads runs while the question is read.
            let _ = self.host_as_built(path, part);
        }
        self.home.confirm_delete = Some(item);
    }

    /// The assembly holding the inline part `part` as built without its session, the build of an
    /// older version or an empty one standing in while it still runs.
    fn host_as_built(
        &self,
        path: &Path,
        part: project::DataId,
    ) -> Option<Arc<assembly_module::build::BuiltAssembly>> {
        let view = self.project_view_of(path)?;
        let (host, _) = workspace_kit::documents::inline_host(view, part)?;
        self.model_cache_of(path)?
            .committed_ready(view, host)?
            .output()
    }

    /// Deletes the inline part `part` with its instances and the joints on them, keeping the parts
    /// these held in place, into the project's undo history.
    fn delete_inline_part(&mut self, path: &Path, part: project::DataId) {
        while let Some(index) = self
            .tabs
            .iter()
            .position(|t| t.path == path && t.home().1 == part)
        {
            self.close_tab(index);
        }
        self.preview_guards.forget(path, part);
        let host = self
            .project_view_of(path)
            .and_then(|view| workspace_kit::documents::inline_host(view, part));
        let Some((host, name)) = host else {
            return;
        };
        let built = self.host_as_built(path, part);
        let result = self.edit_project(path, None, |view, cb| {
            assembly_module::delete_inline_part(view, cb, host, part, built.as_deref())
        });
        if let Err(e) = result {
            self.report_file_error(format!("Deleting the part failed. {e}"));
        } else {
            self.refresh_with_users(path, host);
            self.refresh_with_users(path, part);
            self.offer_undo(path, format!("Deleted {name}."));
            self.home.deleted_names.insert(part.uuid(), name);
        }
        self.home.selected = None;
    }

    fn delete_item(&mut self, path: &Path, item: &Item) {
        let Some(view) = self.project_view_of(path).cloned() else {
            return;
        };
        let name = match item {
            Item::Folder(folder) => Some(folder.get_name().into_owned()),
            Item::Document(id) => view.open_document(*id).map(|d| d.name().into_owned()),
            Item::Part(_) => None,
        };
        let doomed: Vec<project::DocumentId> = match item {
            Item::Part(part) => return self.delete_inline_part(path, *part),
            Item::Document(id) => vec![*id],
            Item::Folder(folder) => view
                .documents()
                .filter(|d| d.path().is_some_and(|p| p.is_inside(folder)))
                .map(|d| d.id)
                .collect(),
        };
        self.leave_documents(path, &view, &doomed);
        let _ = self.edit_project(path, None, |view, cb| {
            match item {
                Item::Document(id) => {
                    if let Some(doc) = view.open_document(*id) {
                        doc.delete(cb);
                    }
                }
                Item::Folder(folder) => view.delete_folder(cb, folder),
                Item::Part(_) => {}
            }
            Ok::<(), std::convert::Infallible>(())
        });
        self.refresh_outdated(path, &view);
        self.end_lessons_in(path, &doomed);
        if let Some(name) = name {
            self.offer_undo(path, format!("Deleted {name}."));
            if let Item::Document(id) = item {
                self.home.deleted_names.insert(id.uuid(), name);
            }
        }
        self.home.selected = None;
    }

    /// Whether a document in `folder` of the open project at `path`, or below it, keeps an open
    /// draft.
    #[cfg(debug_driver)]
    pub(crate) fn folder_keeps_draft(&self, path: &Path, folder: &DocPath) -> bool {
        self.project_view_of(path).is_some_and(|view| {
            self.card_drafts(path)
                .iter()
                .any(|draft| lies_inside(view, draft.document, folder))
        })
    }

    /// Closes the tabs of the documents `doomed` of the project at `path`, which `view` still shows.
    pub(crate) fn leave_documents(
        &mut self,
        path: &Path,
        view: &project::ProjectView,
        doomed: &[project::DocumentId],
    ) {
        while let Some(index) = self
            .tabs
            .iter()
            .position(|t| t.path == path && doomed.contains(&t.home().0))
        {
            self.close_tab(index);
        }
        for id in doomed {
            let Some(document) = view.open_document(*id) else {
                continue;
            };
            for data in document.open_data_by_type::<modeling_module::ModelingModule>() {
                self.preview_guards.forget(path, data.id);
            }
        }
    }

    /// Ends the lessons in the deleted documents `doomed`, which stay among the recent ones for when Undo brings them back.
    pub(crate) fn end_lessons_in(&mut self, path: &Path, doomed: &[project::DocumentId]) {
        let root = storage::layout::projects_root();
        if let Err(e) = workspace_kit::ui::library::forget_lessons(&root, path, doomed) {
            self.report_file_error(format!("Ending the lesson failed. {e}"));
        }
        self.reload_lessons();
    }

    /// Whether `document` of the shown project no longer holds its primary data.
    pub(crate) fn lost_content(&self, document: project::DocumentId) -> bool {
        self.page_project()
            .and_then(|p| self.project_view_of(p))
            .and_then(|view| view.open_document(document))
            .is_some_and(|d| d.kind().and_then(crate::workspaces::kind_of).is_none())
    }

    /// Folders a document can move to, labelled by their path.
    pub(crate) fn move_targets(&self, document: project::DocumentId) -> Vec<(String, FolderPath)> {
        let Some((path, view)) = self
            .page_project()
            .and_then(|p| Some((p, self.project_view_of(p)?)))
        else {
            return Vec::new();
        };
        let current = view
            .open_document(document)
            .and_then(|d| d.path().map(DocPath::parent));
        let root = format!(
            "{} (top level)",
            workspace_kit::ui::library::project_name(path)
        );
        std::iter::once((root, FolderPath::Root))
            .chain(view.folders().into_iter().map(|f| {
                let folder = FolderPath::Path(f);
                (
                    workspace_kit::ui::library::folder_names(&folder).join(" / "),
                    folder,
                )
            }))
            .filter(|(_, folder)| Some(folder) != current.as_ref())
            .collect()
    }

    /// The delete confirmation, naming what else goes with it.
    pub(crate) fn delete_dialog(&self) -> Option<iced::Element<'_, Message>> {
        let item = self.home.confirm_delete.as_ref()?;
        let view = self.page_project().and_then(|p| self.project_view_of(p))?;
        let question = match item {
            Item::Document(id) => {
                let document = view.open_document(*id)?;
                let name = document.name().into_owned();
                let question = match users_outside(view, &[*id]).as_slice() {
                    [] => format!("Delete {name}?"),
                    [user] => format!("Delete {name}? {user} uses it."),
                    users => format!(
                        "Delete {name}? {} use it.",
                        workspace_kit::documents::and_list(users)
                    ),
                };
                let question =
                    workspace_kit::documents::with_draft_note(view, document.data(), question);
                workspace_kit::documents::with_comments_note(view, &[*id], question)
            }
            Item::Part(part) => {
                let (host, _) = workspace_kit::documents::inline_host(view, *part)?;
                workspace_kit::documents::delete_part_question(view, host, *part, None)
            }
            Item::Folder(folder) => {
                let inside: Vec<project::DocumentId> = view
                    .documents()
                    .filter(|d| d.path().is_some_and(|p| p.is_inside(folder)))
                    .map(|d| d.id)
                    .collect();
                let question = match inside.len() {
                    0 => format!("Delete {}?", folder.get_name()),
                    1 => format!("Delete {} and the document inside it?", folder.get_name()),
                    n => format!(
                        "Delete {} and the {n} documents inside it?",
                        folder.get_name()
                    ),
                };
                let question = match users_outside(view, &inside).as_slice() {
                    [] => question,
                    [user] => format!("{question} {user} uses documents in it."),
                    users => format!(
                        "{question} {} use documents in it.",
                        workspace_kit::documents::and_list(users)
                    ),
                };
                workspace_kit::documents::with_comments_note(view, &inside, question)
            }
        };
        Some(delete_confirm(
            question,
            explorer(ExplorerMessage::CancelDelete),
            explorer(ExplorerMessage::ConfirmDelete),
        ))
    }

    /// The project page's title: the folder shown, the project name being renamed, or the project name that renames on a click.
    fn project_heading<'a>(
        &'a self,
        path: &Path,
        folder: Option<&DocPath>,
        name: String,
    ) -> iced::Element<'a, Message> {
        match (folder, &self.home.draft) {
            (Some(f), _) => self.page_heading(f.get_name().into_owned(), |heading| heading),
            (None, Some(Draft::RenameProject { path: p, name })) if p == path => {
                crate::home::card_name_field(name, icara::theme::TEXT_DISPLAY)
            }
            (None, _) => {
                let path = path.to_path_buf();
                self.page_heading(name, move |heading| {
                    let menu = MenuTarget::Project(path.clone());
                    let rename = Message::Home(HomeMessage::StartRenameProject(path.clone()));
                    let heading = icara::touch_target(
                        icara::tap_area(heading)
                            .on_click(rename.clone())
                            .on_right_press(Message::Home(HomeMessage::OpenMenu(menu.clone())))
                            .on_long_press(Message::Home(HomeMessage::LongPress(menu.clone()))),
                    );
                    card_control(
                        heading,
                        words::projects_project_name().into(),
                        rename,
                        Some(menu),
                    )
                })
            }
        }
    }

    /// The project's panel: its name, what `info` says of it, `count` of documents, and what
    /// brings documents in, a STEP file into `root`, and out.
    fn project_panel<'a>(
        &'a self,
        path: &Path,
        info: project_info::ProjectInfo,
        count: usize,
        root: &FolderPath,
        reads_only: Option<&workspace::ReadOnly>,
    ) -> iced::widget::Container<'a, Message> {
        use iced::widget::{column, text};

        let of = Described::Project(path.to_path_buf());
        let tags = info.shown_tags();
        let description = info.description;
        let described = !description.is_empty();
        let shown = (described && !self.describing(&of)).then(|| {
            let shown = icara::tap_area(text(description).size(icara::theme::TEXT_BODY));
            if reads_only.is_some() {
                return shown;
            }
            shown.on_click(Message::Home(HomeMessage::StartDescription(of.clone())))
        });
        icara::panel(
            words::projects_project(),
            column![icara::heading(workspace_kit::ui::library::project_name(
                path
            ))]
            .push(shown)
            .push(self.description_editor(of, described, reads_only))
            .push(self.tag_editor(path, tags, reads_only))
            .push(text(words::projects_documents(count)).size(icara::theme::TEXT_BODY))
            .push(icara::pill_button(
                words::projects_export(),
                Some(Message::ExportProject(path.to_path_buf())),
            ))
            .push(icara::pill_button(
                words::projects_save_copy(),
                Some(Message::SaveACopy(path.to_path_buf())),
            ))
            .push(writing_pill(
                words::projects_import_model(),
                explorer(ExplorerMessage::ImportStep(root.clone())),
                reads_only,
            ))
            .spacing(6),
        )
        .width(280)
    }

    /// The project page: project panel and the explorer tree.
    pub(crate) fn project_page(
        &self,
        path: &Path,
        folder: Option<&DocPath>,
    ) -> (iced::Element<'_, Message>, iced::Element<'_, Message>) {
        use iced::widget::{column, text};

        let Some((project, view)) = self.project_of(path) else {
            return (
                iced::widget::space().into(),
                text(words::projects_unavailable()).into(),
            );
        };
        let reads_only = &self.reads_only(path);
        let small = self.page().small();
        let now = storage::layout::now_secs();
        let edited = self.edit_times(path);
        let name = workspace_kit::ui::library::project_name(path);
        let folders = view.folders();
        let (by_parent, count) = Children::group(view, &folders);
        let root = folder.map_or(FolderPath::Root, |f| FolderPath::Path(f.clone()));
        let info = project_info::info(view, project_info::info_id(project));
        let side: iced::Element<'_, Message> = self
            .project_panel(path, info, count, &root, reads_only.as_ref())
            .into();
        let side = if matches!(&self.home.draft, Some(Draft::RenameProject { path: p, .. }) if p == path)
        {
            side.map(|command| Message::Home(HomeMessage::ProjectPanel(Box::new(command))))
        } else {
            side
        };
        let filter =
            crate::home::filter_field(words::projects_filter_documents(), &self.home.filter);
        let (side, filter): (iced::Element<'_, Message>, _) = if small {
            (column![side, filter].spacing(10).into(), None)
        } else {
            (side, Some(filter))
        };
        let heading = self.project_heading(path, folder, name);
        let actions = self.project_actions(heading, &root, filter, reads_only.as_ref());
        let mut rows: Vec<iced::Element<'_, Message>> = Vec::new();
        let mut tree = Tree {
            by_parent,
            app: self,
            path,
            view,
            edited: &edited,
            groups: self.document_groups(path),
            comments: annotations::open_counts(view),
            now,
            drafts: self.card_drafts(path),
        };
        if self.home.filter.is_empty() {
            tree.children(&root, 0, &mut rows);
        } else {
            tree.matches(&root, &folders, &self.home.filter.to_lowercase(), &mut rows);
        }
        let names_folder = matches!(self.home.draft, Some(Draft::NewFolder { .. }));
        let listing: iced::Element<'_, Message> =
            if count == 0 && folders.is_empty() && !names_folder {
                iced::widget::container(icara::empty_state_with(
                    words::projects_empty(),
                    crate::workspaces::kinds().iter().map(|kind| {
                        let label = format!("New {}", kind.label().to_lowercase());
                        if let Some(reason) = crate::home::too_early(view, kind) {
                            return icara::tooltip(icara::pill_button(label, None), reason);
                        }
                        writing_pill(
                            label,
                            explorer(ExplorerMessage::NewDocument(root.clone(), kind)),
                            reads_only.as_ref(),
                        )
                    }),
                ))
                .padding([60, 0])
                .center_x(iced::Length::Fill)
                .into()
            } else {
                column(rows).into()
            };
        let mut body = iced::widget::container(
            column![listing, iced::widget::space().height(240)].width(iced::Length::Fill),
        );
        if self.drop_target() == Some(root) {
            body = body.style(icara::theme::drop_zone_style);
        }
        let area = iced::widget::mouse_area(body)
            .on_enter(Message::Home(HomeMessage::DragOverPage(true)))
            .on_exit(Message::Home(HomeMessage::DragOverPage(false)));
        (
            side,
            column![self.home_part(ACTIONS, actions), self.home_part(LIST, area)]
                .spacing(16)
                .width(iced::Length::Fill)
                .into(),
        )
    }

    /// `content` of the page, whose empty space clears the selection and opens the page's menu on a
    /// project page.
    pub(crate) fn page_area<'a>(
        &self,
        content: impl Into<iced::Element<'a, Message>>,
    ) -> iced::Element<'a, Message> {
        let project = self.page_project().and_then(|path| self.project_of(path));
        if project.is_none() {
            return content.into();
        }
        icara::tap_area(content)
            .on_press(explorer(ExplorerMessage::ClearSelection))
            .on_right_press(Message::Home(HomeMessage::OpenMenu(MenuTarget::Page)))
            .into()
    }

    /// The page's heading with New document, New folder and `filter`, the buttons under it on Phone.
    fn project_actions<'a>(
        &self,
        heading: iced::Element<'a, Message>,
        root: &FolderPath,
        filter: Option<iced::Element<'a, Message>>,
        reads_only: Option<&workspace::ReadOnly>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row};

        let buttons = row![
            new_document_button(root, reads_only),
            writing_pill(
                words::projects_new_folder(),
                explorer(ExplorerMessage::StartNewFolder(root.clone())),
                reads_only
            ),
        ]
        .push(filter)
        .spacing(10)
        .align_y(iced::Alignment::Center);
        if self.page().class == crate::layout::SizeClass::Phone {
            column![heading, buttons].spacing(10).into()
        } else {
            row![
                iced::widget::container(heading).width(iced::Length::Fill),
                buttons,
            ]
            .spacing(10)
            .align_y(iced::Alignment::Center)
            .into()
        }
    }
}

/// Immediate children, sorted only when their parent is expanded.
#[derive(Default)]
struct Children<'a> {
    folders: Vec<&'a DocPath>,
    documents: Vec<project::DocumentView<'a>>,
}

impl<'a> Children<'a> {
    /// Each folder's immediate children and the total document count for the side panel.
    fn group(
        view: &'a project::ProjectView,
        folders: &'a BTreeSet<DocPath>,
    ) -> (BTreeMap<FolderPath, Self>, usize) {
        let mut by_parent = BTreeMap::<FolderPath, Self>::new();
        for folder in folders {
            by_parent
                .entry(folder.parent())
                .or_default()
                .folders
                .push(folder);
        }
        let mut count = 0;
        for document in view.documents() {
            let parent = document.path().map_or(FolderPath::Root, DocPath::parent);
            by_parent
                .entry(parent)
                .or_default()
                .documents
                .push(document);
            count += 1;
        }
        (by_parent, count)
    }
}

/// Builds the explorer rows of one project.
struct Tree<'a> {
    by_parent: BTreeMap<FolderPath, Children<'a>>,
    app: &'a App,
    path: &'a Path,
    view: &'a project::ProjectView,
    edited: &'a std::collections::HashMap<project::DocumentId, u64>,
    groups: Arc<std::collections::HashMap<project::DocumentId, Group>>,
    /// The open comments on each data.
    comments: std::collections::HashMap<project::DataId, usize>,
    now: u64,
    drafts: std::sync::Arc<[workspace_kit::ui::library::CardDraft]>,
}

impl Tree<'_> {
    fn group(&self, document: project::DocumentId) -> Group {
        self.groups.get(&document).copied().unwrap_or(Group::Other)
    }

    /// Rows of the folders and documents directly in `parent`, and of
    /// every expanded folder below it.
    fn children(
        &mut self,
        parent: &FolderPath,
        depth: usize,
        rows: &mut Vec<iced::Element<'static, Message>>,
    ) {
        if let Some(Draft::NewFolder { parent: p, name }) = &self.app.home.draft {
            if p == parent {
                rows.push(Self::draft_folder_row(name, depth));
            }
        }
        let Children {
            mut folders,
            documents,
        } = self.by_parent.remove(parent).unwrap_or_default();
        folders.sort_by(|a, b| name_order(&a.get_name(), &b.get_name()));
        for folder in folders {
            let expanded = self
                .app
                .home
                .expanded
                .contains(&(self.path.to_path_buf(), folder.clone()));
            rows.push(self.folder_row(folder, depth, expanded));
            if expanded {
                self.children(&FolderPath::Path(folder.clone()), depth + 1, rows);
            }
        }
        let mut docs: Vec<_> = documents
            .into_iter()
            .map(|d| (d.id, d.name().into_owned()))
            .collect();
        docs.sort_by(|a, b| document_order((self.group(a.0), &a.1), (self.group(b.0), &b.1)));
        let landing = self.landing(parent).map(|(group, dragged)| {
            docs.iter()
                .position(|(id, name)| {
                    document_order((self.group(*id), name), (group, &dragged)).is_gt()
                })
                .unwrap_or(docs.len())
        });
        for (i, (id, name)) in docs.iter().enumerate() {
            let parts = if self.parts_open(*id) {
                self.inline_parts(*id)
            } else {
                Vec::new()
            };
            let lands_after = landing == Some(docs.len()) && i + 1 == docs.len();
            let line = if landing == Some(i) {
                Some(icara::Landing::Above(depth))
            } else {
                (lands_after && parts.is_empty()).then_some(icara::Landing::Below(depth))
            };
            rows.push(self.document_row(*id, name, depth, None, line));
            for (j, part) in parts.iter().enumerate() {
                let line =
                    (lands_after && j + 1 == parts.len()).then_some(icara::Landing::Below(depth));
                rows.push(self.part_row(part, depth + 1, None, line));
            }
        }
    }

    /// Group and name of the document being dragged into `parent`, which lands among its documents
    /// by them.
    fn landing(&self, parent: &FolderPath) -> Option<(Group, String)> {
        let Item::Document(id) = &self.app.home.drag.as_ref()?.item else {
            return None;
        };
        if self.app.drop_target().as_ref() != Some(parent) {
            return None;
        }
        let name = self.view.open_document(*id)?.name().into_owned();
        Some((self.group(*id), name))
    }

    /// The parts the assembly of `document` holds, by name.
    fn inline_parts(&self, document: project::DocumentId) -> Vec<InlinePart> {
        let Some(primary) = self.view.open_document(document).map(|d| d.primary()) else {
            return Vec::new();
        };
        let mut parts = self
            .view
            .open_data_by_id::<AssemblyModule>(primary)
            .map_or_default(|a| a.persistent.parts().to_vec());
        parts.sort_by(|a, b| name_order(&a.name, &b.name));
        parts
    }

    fn parts_open(&self, document: project::DocumentId) -> bool {
        self.app
            .home
            .open_assemblies
            .contains(&(self.path.to_path_buf(), document))
    }

    /// Flat rows of every folder and document below `root` whose name
    /// contains `filter`.
    fn matches(
        &self,
        root: &FolderPath,
        folders: &BTreeSet<DocPath>,
        filter: &str,
        rows: &mut Vec<iced::Element<'static, Message>>,
    ) {
        let inside = |p: &DocPath| match root {
            FolderPath::Root => true,
            FolderPath::Path(root) => p.is_inside(root),
        };
        let mut folders: Vec<_> = folders
            .iter()
            .filter(|f| inside(f) && f.get_name().to_lowercase().contains(filter))
            .collect();
        folders.sort_by(|a, b| name_order(&a.get_name(), &b.get_name()));
        for folder in folders {
            rows.push(self.folder_row(folder, 0, false));
        }
        let mut docs: Vec<_> = self
            .view
            .documents()
            .filter(|d| d.path().is_none_or(inside) && d.name().to_lowercase().contains(filter))
            .map(|d| {
                let folder = d.path().map_or(FolderPath::Root, DocPath::parent);
                (d.id, d.name().into_owned(), folder)
            })
            .collect();
        docs.sort_by(|a, b| document_order((self.group(a.0), &a.1), (self.group(b.0), &b.1)));
        for (id, name, folder) in docs {
            let location = workspace_kit::ui::library::folder_names(&folder).join(" / ");
            rows.push(self.document_row(id, &name, 0, Some(location), None));
        }
        let mut parts: Vec<_> = self
            .view
            .documents()
            .filter(|d| d.path().is_none_or(inside))
            .flat_map(|d| {
                let location = workspace_kit::ui::library::folder_names(
                    &d.path().map_or(FolderPath::Root, DocPath::parent),
                )
                .join(" / ");
                let host = d.name().into_owned();
                self.inline_parts(d.id).into_iter().map(move |p| {
                    (
                        words::projects_in_assembly(&p.name, &host),
                        p,
                        location.clone(),
                    )
                })
            })
            .filter(|(label, _, _)| label.to_lowercase().contains(filter))
            .collect();
        parts.sort_by(|a, b| name_order(&a.0, &b.0));
        for (label, part, location) in parts {
            rows.push(self.part_row(
                &InlinePart {
                    name: label,
                    ..part
                },
                0,
                Some(location),
                None,
            ));
        }
    }

    /// How many open comments the document holds, those on its inline `parts` too. A press opens
    /// the tab that shows them, its own first.
    fn comments_mark(
        &self,
        document: project::DocumentId,
        name: &str,
        parts: &[InlinePart],
    ) -> Option<iced::Element<'static, Message>> {
        let count = |data| self.comments.get(&data).copied().unwrap_or_default();
        let primary = self.view.open_document(document)?.primary();
        let own = count(primary);
        let parts: Vec<_> = parts.iter().filter(|part| count(part.data) > 0).collect();
        let on_parts: usize = parts.iter().map(|part| count(part.data)).sum();
        let (on, open) = match parts.as_slice() {
            [] => (name.to_string(), primary),
            _ if own > 0 => (format!("{name} and its parts"), primary),
            [part] => (words::projects_in_assembly(&part.name, name), part.data),
            [first, ..] => (format!("the parts of {name}"), first.data),
        };
        let open = explorer(ExplorerMessage::OpenComments(open));
        workspace_kit::comments::count_mark(own + on_parts, &on, open)
    }

    /// The row of an inline part, indented under its assembly or listed by a search.
    fn part_row(
        &self,
        part: &InlinePart,
        depth: usize,
        location: Option<String>,
        landing: Option<icara::Landing>,
    ) -> iced::Element<'static, Message> {
        let item = Item::Part(part.data);
        let name = iced::widget::row![icara::icon(PART.icon(), KIND_GLYPH_SIZE, icara::theme::INK)]
            .push(kept_mark(&self.drafts, |draft| draft.data == part.data))
            .push(beside_count(
                self.name_or_editor(&item, part.name.clone(), icara::theme::INK),
                workspace_kit::comments::count_mark(
                    self.comments.get(&part.data).copied().unwrap_or_default(),
                    &part.name,
                    explorer(ExplorerMessage::OpenComments(part.data)),
                ),
            ))
            .spacing(8)
            .align_y(iced::Alignment::Center);
        let preview = icara::thumbnail(
            self.app.thumbnails.handle(self.path, part.data).as_ref(),
            PART.icon(),
            64.0,
            40.0,
        );
        let row = icara::file_row(icara::FileRow {
            depth,
            lead: icara::RowLead::Document(self.app.watched_row(self.path, part.data, preview)),
            name: name.into(),
            meta: location
                .filter(|l| !l.is_empty())
                .map_or_default(|l| format!("in {l}")),
            selected: self.app.home.selected.as_ref() == Some(&item),
            highlighted: false,
            drop_target: false,
            landing,
            on_press: explorer(ExplorerMessage::Select(item.clone())),
            on_double_click: explorer(ExplorerMessage::Activate(item.clone())),
            on_right_press: Message::Home(HomeMessage::OpenMenu(MenuTarget::Item(item.clone()))),
            on_tap: Some(explorer(ExplorerMessage::Tap(item.clone()))),
            on_long_press: Some(Message::Home(HomeMessage::LongPress(MenuTarget::Item(
                item.clone(),
            )))),
            keys: self.row_keys(&item, part.name.clone()),
        });
        let folder = self
            .view
            .owner_of(part.data)
            .and_then(|d| self.view.open_document(d))
            .and_then(|d| d.path().map(DocPath::parent))
            .unwrap_or(FolderPath::Root);
        drop_area(row, item, folder)
    }

    fn name_or_editor(
        &self,
        item: &Item,
        name: String,
        color: iced::Color,
    ) -> iced::Element<'static, Message> {
        match &self.app.home.draft {
            Some(Draft::Rename {
                item: renaming,
                name: draft,
            }) if renaming == item => icara::name_field(
                icara::inline_text(
                    DRAFT_ID,
                    draft,
                    |t| Message::Home(HomeMessage::DraftInput(t)),
                    Message::Home(HomeMessage::SubmitDraft),
                )
                .width(280),
                draft,
            ),
            _ => iced::widget::container(icara::ellipsized(
                name,
                icara::theme::TEXT_ROW,
                f32::INFINITY,
            ))
            .style(move |_| iced::widget::container::Style {
                text_color: Some(color),
                ..iced::widget::container::Style::default()
            })
            .into(),
        }
    }

    fn folder_row(
        &self,
        folder: &DocPath,
        depth: usize,
        expanded: bool,
    ) -> iced::Element<'static, Message> {
        let item = Item::Folder(folder.clone());
        let as_parent = FolderPath::Path(folder.clone());
        let count = self.by_parent.get(&as_parent).map_or(0, |children| {
            children.folders.len() + children.documents.len()
        });
        let row = icara::file_row(icara::FileRow {
            depth,
            lead: icara::RowLead::Folder {
                expanded,
                on_toggle: explorer(ExplorerMessage::ToggleFolder(folder.clone())),
            },
            name: iced::widget::row![]
                .push(kept_mark(&self.drafts, |draft| {
                    !expanded && lies_inside(self.view, draft.document, folder)
                }))
                .push(self.name_or_editor(&item, folder.get_name().into_owned(), icara::theme::INK))
                .spacing(8)
                .align_y(iced::Alignment::Center)
                .into(),
            meta: match count {
                1 => "1 item".to_string(),
                n => format!("{n} items"),
            },
            selected: self.app.home.selected.as_ref() == Some(&item),
            highlighted: false,
            drop_target: self.app.drop_target() == Some(as_parent.clone()),
            landing: None,
            on_press: explorer(ExplorerMessage::Select(item.clone())),
            on_double_click: explorer(ExplorerMessage::Activate(item.clone())),
            on_right_press: Message::Home(HomeMessage::OpenMenu(MenuTarget::Item(item.clone()))),
            on_tap: Some(explorer(ExplorerMessage::Tap(item.clone()))),
            on_long_press: Some(Message::Home(HomeMessage::LongPress(MenuTarget::Item(
                item.clone(),
            )))),
            keys: self.row_keys(&item, folder.get_name().into_owned()),
        });
        drop_area(row, item, as_parent)
    }

    fn draft_folder_row(name: &str, depth: usize) -> iced::Element<'static, Message> {
        icara::file_row(icara::FileRow {
            depth,
            lead: icara::RowLead::Folder {
                expanded: false,
                on_toggle: Message::Home(HomeMessage::CancelDraft),
            },
            name: icara::commit_outside(
                icara::name_field(
                    icara::inline_text(
                        DRAFT_ID,
                        name,
                        |t| Message::Home(HomeMessage::DraftInput(t)),
                        Message::Home(HomeMessage::SubmitDraft),
                    )
                    .width(280),
                    name,
                ),
                Message::Home(HomeMessage::LeaveDraft),
                Message::Home(HomeMessage::DismissMenu),
            ),
            meta: crate::home::draft_hint().to_string(),
            selected: false,
            highlighted: true,
            drop_target: false,
            landing: None,
            on_press: Message::Home(HomeMessage::DismissMenu),
            on_double_click: Message::Home(HomeMessage::DismissMenu),
            on_right_press: Message::Home(HomeMessage::DismissMenu),
            on_tap: None,
            on_long_press: None,
            keys: None,
        })
    }

    /// What the keyboard does with the row of `item`, which it can't reach while renaming it.
    fn row_keys(&self, item: &Item, name: String) -> Option<icara::RowKeys<'static, Message>> {
        if matches!(&self.app.home.draft, Some(Draft::Rename { item: renaming, .. }) if renaming == item)
        {
            return None;
        }
        let menu = item.clone();
        Some(icara::RowKeys {
            name,
            select: Some(explorer(ExplorerMessage::Tap(item.clone()))),
            open: explorer(ExplorerMessage::Activate(item.clone())),
            on_menu: Some(Box::new(move |at| {
                Message::Home(HomeMessage::OpenMenuAt(MenuTarget::Item(menu.clone()), at))
            })),
            leaves_keys: true,
        })
    }

    fn document_row(
        &self,
        id: project::DocumentId,
        name: &str,
        depth: usize,
        location: Option<String>,
        landing: Option<icara::Landing>,
    ) -> iced::Element<'static, Message> {
        let item = Item::Document(id);
        let kind = self
            .view
            .open_document(id)
            .and_then(|d| d.kind())
            .and_then(crate::workspaces::kind_of);
        let edited = edited_label(self.edited.get(&id).copied(), self.now);
        let edited = if self.app.window.width < crate::document_page::NARROW {
            // The name needs the room more.
            edited.trim_start_matches("edited ").to_owned()
        } else {
            edited
        };
        let listed = location.is_some();
        // The rows of its inline parts mark their own drafts while they show.
        let hides_parts = listed || !self.parts_open(id);
        let meta = match location {
            _ if kind.is_none() => LOST_CONTENT.to_string(),
            Some(location) if !location.is_empty() => format!("in {location}  \u{b7}  {edited}"),
            _ => edited,
        };
        let primary = self.view.open_document(id).map(|d| d.primary());
        let kept = kept_mark(&self.drafts, |draft| {
            Some(draft.data) == primary || hides_parts && draft.document == id
        });
        let parts = self.inline_parts(id);
        let commented = self.comments_mark(id, name, &parts);
        let label = name.to_string();
        let name = label.clone();
        let name = match kind {
            Some(kind) => {
                iced::widget::row![icara::icon(kind.icon(), KIND_GLYPH_SIZE, icara::theme::INK)]
                    .push(kept)
                    .push(beside_count(
                        self.name_or_editor(&item, name, icara::theme::INK),
                        commented,
                    ))
                    .spacing(8)
                    .align_y(iced::Alignment::Center)
                    .into()
            }
            None => iced::widget::row![]
                .push(kept)
                .push(self.name_or_editor(&item, name, icara::theme::DIMMED_INK))
                .spacing(8)
                .align_y(iced::Alignment::Center)
                .into(),
        };
        let mut preview = self.app.document_preview(self.path, id, 64.0, 40.0);
        if let Some(document) = self.view.open_document(id) {
            preview = self.app.watched_row(self.path, document.primary(), preview);
        }
        let lead = if listed || parts.is_empty() {
            icara::RowLead::Document(preview)
        } else {
            icara::RowLead::Expandable {
                preview,
                expanded: self.parts_open(id),
                on_toggle: explorer(ExplorerMessage::ToggleParts(id)),
            }
        };
        let row = icara::file_row(icara::FileRow {
            depth,
            lead,
            name,
            meta,
            selected: self.app.home.selected.as_ref() == Some(&item),
            highlighted: false,
            drop_target: false,
            landing,
            on_press: explorer(ExplorerMessage::Select(item.clone())),
            on_double_click: explorer(ExplorerMessage::Activate(item.clone())),
            on_right_press: Message::Home(HomeMessage::OpenMenu(MenuTarget::Item(item.clone()))),
            on_tap: Some(explorer(ExplorerMessage::Tap(item.clone()))),
            on_long_press: Some(Message::Home(HomeMessage::LongPress(MenuTarget::Item(
                item.clone(),
            )))),
            keys: self.row_keys(&item, label),
        });
        let folder = self
            .view
            .open_document(id)
            .and_then(|d| d.path().map(DocPath::parent))
            .unwrap_or(FolderPath::Root);
        let row = if self.app.home.selected.as_ref() == Some(&item) {
            iced::widget::container(row)
                .id(crate::duplicate::SELECTED_ROW_ID)
                .into()
        } else {
            row
        };
        drop_area(row, item, folder)
    }
}

/// Adds an empty document of `kind` that shows lengths in `length` to `folder` with the first
/// `name`, counted from 1, that is free.
pub fn add_document(
    view: &project::ProjectView,
    cb: &mut project::ChangeBuilder,
    folder: &FolderPath,
    kind: Kind,
    length: LengthUnit,
    name: impl Fn(usize) -> String,
) -> Result<project::DocumentId, project::PathCreationError> {
    let taken: Vec<String> = view.documents().map(|d| d.name().into_owned()).collect();
    let name = (1..=taken.len() + 1)
        .map(name)
        .find(|n| !taken.contains(n))
        .expect("one more name than documents leaves one free");
    let at = DocPath::in_folder(folder, &name)?;
    Ok(kind.create(view, cb, at, length).0)
}

/// Names of the documents outside `doomed` that use one of them, by name.
fn users_outside(view: &project::ProjectView, doomed: &[project::DocumentId]) -> Vec<String> {
    let mut names: Vec<String> = doomed
        .iter()
        .filter_map(|id| view.open_document(*id))
        .flat_map(|d| d.data().to_vec())
        .flat_map(|data| view.users(data))
        .filter_map(|user| view.owner_of(user))
        .filter(|owner| !doomed.contains(owner))
        .filter_map(|owner| Some(view.open_document(owner)?.name().into_owned()))
        .collect();
    names.sort_by(|a, b| name_order(a, b));
    names.dedup();
    names
}

/// Reports a drag entering and leaving `row`, which drops into `folder`.
fn drop_area(
    row: iced::Element<'static, Message>,
    item: Item,
    folder: FolderPath,
) -> iced::Element<'static, Message> {
    iced::widget::mouse_area(row)
        .on_enter(Message::Home(HomeMessage::DragEnter(item.clone(), folder)))
        .on_exit(Message::Home(HomeMessage::DragExit(item)))
        .into()
}

/// Meta text of a document row whose primary data is gone.
const LOST_CONTENT: &str = "This document lost its content";

/// Size of the kind glyph before a document's name.
const KIND_GLYPH_SIZE: f32 = 16.0;

/// Whether `document` lies in `folder` or below it.
fn lies_inside(
    view: &project::ProjectView,
    document: project::DocumentId,
    folder: &DocPath,
) -> bool {
    view.documents()
        .any(|d| d.id == document && d.path().is_some_and(|p| p.is_inside(folder)))
}

/// The pencil before the name of what keeps or hides an open draft `of` accepts, with a tip naming the
/// other branches holding one while the open branch has none.
pub fn kept_mark(
    drafts: &[workspace_kit::ui::library::CardDraft],
    of: impl Fn(&workspace_kit::ui::library::CardDraft) -> bool,
) -> Option<iced::Element<'static, Message>> {
    let mut branches: Vec<Option<&str>> = drafts
        .iter()
        .filter(|draft| of(draft))
        .map(|draft| draft.branch.as_deref())
        .collect();
    branches.sort_unstable();
    branches.dedup();
    let icon = icara::icon(icara::Icon::Draft, 14.0, icara::theme::INK);
    match branches[..] {
        [] => None,
        [None, ..] => Some(icon),
        [Some(branch)] => Some(icara::tooltip(icon, format!("Open draft on {branch}"))),
        _ => {
            let names: Vec<&str> = branches.into_iter().flatten().collect();
            Some(icara::tooltip(
                icon,
                format!("Open drafts on {}", names.join(", ")),
            ))
        }
    }
}

/// A button that changes the project, grey with the reason on hover while it `reads_only`.
fn writing_pill(
    label: impl iced::widget::text::IntoFragment<'static>,
    message: Message,
    reads_only: Option<&workspace::ReadOnly>,
) -> iced::Element<'static, Message> {
    let pill = icara::pill_button(label, reads_only.is_none().then_some(message));
    crate::home::with_reason(pill, reads_only)
}

/// `name` in what `count` leaves of a row, so a long name never pushes the count out.
fn beside_count<'a>(
    name: iced::Element<'a, Message>,
    count: Option<iced::Element<'a, Message>>,
) -> iced::Element<'a, Message> {
    let Some(count) = count else {
        return name;
    };
    iced::widget::row![
        iced::widget::container(name).width(iced::Length::Fill),
        count
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center)
    .into()
}

/// `+ New document`, opening the menu of document kinds below it.
fn new_document_button(
    folder: &FolderPath,
    reads_only: Option<&workspace::ReadOnly>,
) -> iced::Element<'static, Message> {
    let open = {
        let folder = folder.clone();
        move |at| {
            Message::Home(HomeMessage::OpenMenuAt(
                MenuTarget::NewDocument(folder.clone()),
                at,
            ))
        }
    };
    let name = words::projects_new_document();
    if reads_only.is_some() {
        return writing_pill(name, open(iced::Point::ORIGIN), reads_only);
    }
    let below_ring = {
        let open = open.clone();
        move || {
            let at = icara::focus::shown().map_or(iced::Point::ORIGIN, |ring| {
                iced::Point::new(ring.bounds.x, ring.bounds.y + ring.bounds.height)
            });
            open(at)
        }
    };
    let button = icara::pill_button(name, Some(open(iced::Point::ORIGIN)));
    let button = icara::focus::unreachable(icara::anchored(button, open));
    icara::focus::stop(button, name, icara::focus::Role::Button)
        .on_press_maybe(Some(below_ring))
        .radius(|_theme| icara::theme::RADIUS_MD.into())
        .into()
}

/// The Delete panel centered over the page, asking `question`.
pub fn delete_confirm<'a>(
    question: String,
    cancel: Message,
    delete: Message,
) -> iced::Element<'a, Message> {
    let body =
        icara::scrollable(iced::widget::text(question).size(icara::theme::TEXT_BODY)).spacing(8.0);
    let footer = icara::dialog_footer(
        (texts::common::common_cancel(), Some(cancel)),
        (crate::home::words::projects_delete(), Some(delete)),
    );
    iced::widget::container(icara::shield(icara::dialog::modal(
        icara::footed_panel(crate::home::words::projects_delete_heading(), body, footer).width(420),
    )))
    .center(iced::Length::Fill)
    .into()
}

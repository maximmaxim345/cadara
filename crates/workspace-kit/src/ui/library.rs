//! The projects root on disk: collections as folders, projects as folders
//! holding a `project.log`, and app state in a hidden `.library` folder.

use crate::document_order::{Group, Placed};
use crate::ui::lessons::LessonsState;
use crate::words;
use project_info::ProjectInfo;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use storage::fs::Revision;
use storage::layout::{
    card_cache_path, card_key_path, collection_dir, epoch_secs, free_project_path, library_dir,
    log_path, unnumbered, valid_name, PERSONAL, PROJECT_LOG, RECOVERY,
};
use storage::shared_json::{self, DatedList};

/// Line icon older builds drew on a collection card, still read and written with the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CollectionIcon {
    #[default]
    Person,
    Bulb,
    Graduate,
}

/// One document of a project, as listed by the explorer and search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentEntry {
    pub id: project::DocumentId,
    /// The data whose module is the document's kind, shown by its thumbnail.
    pub primary: project::DataId,
    /// Module of the primary data, `None` while the document does not hold it.
    pub kind: Option<project::ModuleId>,
    /// What lists show it among.
    pub group: Group,
    pub name: String,
    /// Folder holding the document.
    pub folder: project::FolderPath,
    /// Seconds since the epoch of the latest edit.
    pub edited: Option<u64>,
    /// The parts an assembly holds itself, empty for other kinds.
    pub parts: Vec<assembly_module::assembly::InlinePart>,
    /// One of its parts holds a finished sketch.
    pub sketched: bool,
}

/// A kept draft as the Projects page marks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardDraft {
    pub document: project::DocumentId,
    pub data: project::DataId,
    /// The name of the branch it waits on, `None` for the open one.
    pub branch: Option<String>,
}

/// Every branch of `project` with its name.
#[must_use]
pub fn branch_names(
    project: &project::Project,
    reg: &project::ModuleRegistry,
) -> Vec<(project::BranchId, String)> {
    let branches = project.branches(reg).unwrap_or_default();
    branches.into_iter().map(|b| (b.id, b.name)).collect()
}

/// The draft of `data` kept on `branch` as a card showing `open` marks it, `None` when `branches`
/// lack that branch, since it was deleted.
#[must_use]
pub fn card_draft(
    (branch, document, data): (project::BranchId, project::DocumentId, project::DataId),
    open: project::BranchId,
    branches: &[(project::BranchId, String)],
) -> Option<CardDraft> {
    let (id, name) = branches.iter().find(|(id, _)| *id == branch)?;
    Some(CardDraft {
        document,
        data,
        branch: (*id != open).then(|| name.clone()),
    })
}

/// Something a card says that is in the log of its project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Known<T> {
    /// What the log says.
    Read(T),
    /// The log is still to be read ([`Reads::Later`]). Until then this is what an outdated
    /// `card.cache` says, or empty.
    Waiting(T),
}

impl<T> Known<T> {
    /// What to draw. It can lack or misstate what the project holds.
    pub const fn shown(&self) -> &T {
        match self {
            Self::Read(said) | Self::Waiting(said) => said,
        }
    }

    /// What to decide by, `None` until the log was read.
    pub const fn read(&self) -> Option<&T> {
        match self {
            Self::Read(said) => Some(said),
            Self::Waiting(_) => None,
        }
    }
}

/// One project folder found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectCard {
    pub name: String,
    pub path: PathBuf,
    pub collection: String,
    /// One paragraph saying what the project is, empty for none.
    pub description: Known<String>,
    /// Its tags, sorted ignoring case.
    pub tags: Known<Vec<String>>,
    /// Seconds since the epoch of the last write of its log or recovery file.
    pub modified: u64,
    /// Seconds since the epoch of the last time the project was opened.
    pub opened: Option<u64>,
    pub documents: Known<Vec<DocumentEntry>>,
    pub folders: Vec<project::Path>,
    /// The drafts kept in the recovery file.
    pub kept: Vec<CardDraft>,
    /// The branch the documents, folders and thumbnails show.
    pub branch: project::BranchId,
    /// What each data with a thumbnail is built from, to tell an outdated thumbnail.
    pub contents: BuiltFrom,
    /// Why the log can't be read, `None` when it can.
    pub error: Option<String>,
}

impl ProjectCard {
    /// Whether its log is still to be read.
    #[must_use]
    pub const fn waits(&self) -> bool {
        matches!(self.documents, Known::Waiting(_))
    }

    /// The assembly the project is about, which its page lists first.
    #[must_use]
    pub fn main_assembly(&self) -> Option<&DocumentEntry> {
        let mut documents = self.documents.shown().iter();
        documents.find(|d| d.group == Group::MainAssembly)
    }

    /// The document that stands for the project: its main assembly, without one the part edited
    /// last, and a drawing only when it holds nothing else.
    #[must_use]
    pub fn main_document(&self) -> Option<&DocumentEntry> {
        let last_edited = || {
            self.documents
                .shown()
                .iter()
                .min_by(|a, b| stands_first(a, b))
        };
        self.main_assembly().or_else(last_edited)
    }

    /// Every document, the main one first and then those that stand for the project when the ones
    /// before have no thumbnail.
    #[must_use]
    pub fn by_standing(&self) -> Vec<&DocumentEntry> {
        let main = self.main_document().map(|d| d.id);
        let mut documents: Vec<_> = self.documents.shown().iter().collect();
        documents.sort_by(|a, b| {
            let later = |d: &DocumentEntry| Some(d.id) != main;
            later(a).cmp(&later(b)).then_with(|| stands_first(a, b))
        });
        documents
    }
}

fn last_edited_first(a: &DocumentEntry, b: &DocumentEntry) -> std::cmp::Ordering {
    (b.edited.cmp(&a.edited))
        .then_with(|| name_order(&a.name, &b.name))
        .then(a.id.cmp(&b.id))
}

/// Models from the one edited last on, then drawings.
fn stands_first(a: &DocumentEntry, b: &DocumentEntry) -> std::cmp::Ordering {
    let drawing = |d: &DocumentEntry| d.group == Group::Other;
    (drawing(a).cmp(&drawing(b))).then_with(|| last_edited_first(a, b))
}

/// A collection card: a folder of the projects root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub name: String,
    pub description: String,
}

/// Cached directory scan backing the Projects tab.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Listing {
    /// Most recently opened first, then most recently written.
    pub projects: Vec<ProjectCard>,
    /// Personal first, the rest alphabetical.
    pub collections: Vec<Collection>,
    /// Documents of listed projects and the data opened in them, most recently opened first.
    pub recent_documents: Vec<(PathBuf, project::DocumentId, Option<project::DataId>)>,
}

impl Listing {
    #[must_use]
    pub fn project(&self, path: &Path) -> Option<&ProjectCard> {
        self.projects.iter().find(|p| p.path == path)
    }

    /// Puts each card of `read`, by its path, in the place of the one that waits for it. Drops those
    /// whose card is gone or was listed anew meanwhile.
    pub fn take_cards(&mut self, mut read: BTreeMap<PathBuf, ProjectCard>) {
        for card in self.projects.iter_mut().filter(|card| card.waits()) {
            let Some(read) = read.remove(&card.path) else {
                continue;
            };
            if card.modified == read.modified && card.collection == read.collection {
                *card = ProjectCard {
                    opened: card.opened,
                    ..read
                };
            }
        }
    }
}

/// When a listing reads the logs no current `card.cache` holds the card of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reads {
    /// Before it returns.
    Now,
    /// Not at all, so its caller gives the card of each project that waits from [`read_waiting`] to
    /// [`Listing::take_cards`].
    Later,
}

/// When a project was last opened, by path relative to the projects root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentEntry {
    pub path: String,
    pub opened: u64,
}

/// When a document was last opened, by its project's path relative to the projects root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentDocument {
    pub path: String,
    pub document: project::DocumentId,
    /// The data opened in the document, such as an inline part. `None` is its primary data.
    #[serde(default)]
    pub data: Option<project::DataId>,
    pub opened: u64,
}

/// Documents the recents show.
pub const RECENT_DOCUMENTS: usize = 10;

/// Stored details of one collection.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CollectionMeta {
    #[serde(default)]
    pub icon: CollectionIcon,
    #[serde(default)]
    pub description: String,
}

/// How large the interface is drawn beside the size the system asks for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum InterfaceSize {
    #[default]
    #[serde(rename = "100")]
    Usual,
    #[serde(rename = "125")]
    Large,
    #[serde(rename = "150")]
    Larger,
    #[serde(rename = "200")]
    Double,
}

impl InterfaceSize {
    /// From the smallest up.
    pub const ALL: [Self; 4] = [Self::Usual, Self::Large, Self::Larger, Self::Double];

    #[must_use]
    pub const fn percent(self) -> u16 {
        match self {
            Self::Usual => 100,
            Self::Large => 125,
            Self::Larger => 150,
            Self::Double => 200,
        }
    }

    #[must_use]
    pub fn scale(self) -> f32 {
        f32::from(self.percent()) / 100.0
    }

    /// The next larger size, or the next smaller one, itself at either end.
    #[must_use]
    pub fn next(self, larger: bool) -> Self {
        let mut sizes = Self::ALL.into_iter();
        let next = if larger {
            sizes.find(|size| size.percent() > self.percent())
        } else {
            sizes.rfind(|size| size.percent() < self.percent())
        };
        next.unwrap_or(self)
    }
}

/// The user's printer and slicer, in the Print dialog of every document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrintSettings {
    /// What the printer has room for, in millimetres.
    pub width: f64,
    pub depth: f64,
    pub height: f64,
    /// The program that opens the file, `None` for the one the system has for it.
    pub slicer: Option<PathBuf>,
}

impl Default for PrintSettings {
    fn default() -> Self {
        Self {
            width: 220.0,
            depth: 220.0,
            height: 250.0,
            slicer: None,
        }
    }
}

/// App state kept in `.library/state.json` of the projects root.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LibraryState {
    #[serde(default)]
    pub recent: Vec<RecentEntry>,
    #[serde(default)]
    pub recent_documents: Vec<RecentDocument>,
    #[serde(default)]
    pub collections: BTreeMap<String, CollectionMeta>,
    /// Constraint glyphs show on all sketch geometry, not only hovered or selected geometry.
    #[serde(default)]
    pub show_constraints: bool,
    /// The variant each Draw button of the sketch toolbar runs.
    #[serde(default)]
    pub draw_variants: crate::ui::draw_variants::DrawVariants,
    /// The side count of the last polygon placed, which the next one takes, `None` before any.
    #[serde(default)]
    pub polygon_sides: Option<u32>,
    /// The Joint dialog's first-use explanation was dismissed.
    #[serde(default)]
    pub joint_intro_dismissed: bool,
    /// What pixel scrolls come from.
    #[serde(default)]
    pub scroll_input: modeling_workspace::viewport::gesture::ScrollInput,
    /// Controls show at touch size even without a touch.
    #[serde(default)]
    pub touch_density: bool,
    #[serde(default)]
    pub interface_size: InterfaceSize,
    /// The length unit a new document starts in.
    #[serde(default)]
    pub new_document_length: modeling_module::expression::LengthUnit,
    #[serde(default)]
    pub print: PrintSettings,
    /// The format the last export was given, which the next Export dialog opens on.
    #[serde(default)]
    pub export_format: crate::export::Format,
    #[serde(default)]
    pub lessons: LessonsState,
    /// Seconds since the epoch when the user last dismissed the note that the browser may delete
    /// the projects, or exported all of them.
    #[serde(default)]
    pub backup_answered: Option<u64>,
    /// Fields this build does not know, kept so a newer build finds them again.
    #[serde(flatten)]
    pub unknown: serde_json::Map<String, serde_json::Value>,
}

/// Settings and recents the library state file held that could not be read.
#[derive(Debug, thiserror::Error)]
pub enum StateReset {
    #[error("{}", words::kit_state_reset_kept(.0))]
    Kept(String),
    /// Kept where the user can't open it, in the browser's storage.
    #[error("{}", words::kit_state_reset())]
    KeptUnseen,
    #[error("{}", words::kit_state_reset_lost(.0))]
    NotKept(std::io::Error),
}

/// Error writing the library state.
#[derive(Debug, thiserror::Error)]
pub enum SaveStateError {
    #[error("{}", words::kit_state_not_saved(.0))]
    Io(#[from] std::io::Error),
    #[error("{}", words::kit_state_not_saved(.0))]
    Format(#[from] serde_json::Error),
}

/// Error moving a project into another collection.
#[derive(Debug, thiserror::Error)]
pub enum MoveProjectError {
    #[error("{}", words::kit_project_not_moved(.0))]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    State(#[from] SaveStateError),
}

/// Error creating a collection folder.
#[derive(Debug, thiserror::Error)]
pub enum CreateCollectionError {
    #[error("{}", words::kit_collection_exists())]
    Exists,
    #[error("{}", words::kit_collection_bad_name())]
    InvalidName,
    #[error("{}", words::kit_collection_not_created(.0))]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    State(#[from] SaveStateError),
}

/// Error renaming a collection.
#[derive(Debug, thiserror::Error)]
pub enum RenameCollectionError {
    #[error("{}", words::kit_personal_keeps_name())]
    Personal,
    #[error("{}", words::kit_collection_exists())]
    Exists,
    #[error("{}", words::kit_collection_bad_name())]
    InvalidName,
    #[error("{}", words::kit_collection_not_renamed(.0))]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    State(#[from] SaveStateError),
}

/// Error deleting a collection.
#[derive(Debug, thiserror::Error)]
pub enum DeleteCollectionError {
    #[error("{}", words::kit_personal_stays())]
    Personal,
    #[error("{}", words::kit_collection_not_deleted(.0))]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    State(#[from] SaveStateError),
}

/// The order listings show names in: ignoring case, then case-sensitively so equal names stay apart.
#[must_use]
pub fn name_order(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

/// Folder name of a project path.
pub fn project_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}

/// Reads the library state like [`open_state`], dropping what it says about a reset.
#[must_use]
pub fn load_state(root: &Path) -> LibraryState {
    open_state(root).0
}

/// A free path in `.library` to keep the unreadable `NAME.json` at.
pub(crate) fn free_unreadable(root: &Path, name: &str) -> PathBuf {
    let mut n = 1;
    loop {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let candidate = library_dir(root).join(format!("{name}.unreadable{suffix}.json"));
        if !storage::fs::store().exists(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// Reads the library state, defaulting each field that is missing or unreadable.
///
/// A file that does not decode whole is renamed to a free `state.unreadable*.json`
/// beside it before what could be read is written back.
#[must_use]
pub fn open_state(root: &Path) -> (LibraryState, Option<StateReset>) {
    let path = state_path(root);
    let (state, lossy) = match storage::fs::store().read(&path) {
        Ok(bytes) => decode_state(&bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (LibraryState::default(), None)
        }
        Err(_) => (LibraryState::default(), true),
    };
    if !lossy {
        return (state, None);
    }
    let kept = free_unreadable(root, "state");
    let reset = match storage::fs::store().rename(&path, &kept) {
        Ok(()) => {
            if let Err(e) = write_change(root, &LibraryState::default(), &state) {
                log::warn!("Writing the readable library state failed: {e}");
            }
            if cfg!(target_arch = "wasm32") {
                StateReset::KeptUnseen
            } else {
                StateReset::Kept(relative(root, &kept))
            }
        }
        Err(e) => StateReset::NotKept(e),
    };
    (state, Some(reset))
}

/// Decodes the library state field by field, returning whether anything was dropped.
fn decode_state(bytes: &[u8]) -> (LibraryState, bool) {
    if let Ok(state) = serde_json::from_slice(bytes) {
        return (state, false);
    }
    let Ok(mut fields) = serde_json::from_slice::<serde_json::Map<_, _>>(bytes) else {
        return (LibraryState::default(), true);
    };
    let mut lossy = false;
    let collections: serde_json::Map<_, _> = field(&mut fields, "collections", &mut lossy);
    let state = LibraryState {
        recent: entries(&mut fields, "recent", &mut lossy),
        recent_documents: entries(&mut fields, "recent_documents", &mut lossy),
        collections: collections
            .into_iter()
            .filter_map(|(name, meta)| {
                let serde_json::Value::Object(mut meta) = meta else {
                    lossy = true;
                    return None;
                };
                let meta = CollectionMeta {
                    icon: field(&mut meta, "icon", &mut lossy),
                    description: field(&mut meta, "description", &mut lossy),
                };
                Some((name, meta))
            })
            .collect(),
        show_constraints: field(&mut fields, "show_constraints", &mut lossy),
        draw_variants: field(&mut fields, "draw_variants", &mut lossy),
        polygon_sides: field(&mut fields, "polygon_sides", &mut lossy),
        joint_intro_dismissed: field(&mut fields, "joint_intro_dismissed", &mut lossy),
        scroll_input: field(&mut fields, "scroll_input", &mut lossy),
        touch_density: field(&mut fields, "touch_density", &mut lossy),
        interface_size: field(&mut fields, "interface_size", &mut lossy),
        print: field(&mut fields, "print", &mut lossy),
        export_format: field(&mut fields, "export_format", &mut lossy),
        new_document_length: field(&mut fields, "new_document_length", &mut lossy),
        lessons: field(&mut fields, "lessons", &mut lossy),
        backup_answered: field(&mut fields, "backup_answered", &mut lossy),
        unknown: fields,
    };
    (state, lossy)
}

/// Takes `key` out of `fields`, defaulting and noting the loss when it does not decode.
fn field<T: serde::de::DeserializeOwned + Default>(
    fields: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
    lossy: &mut bool,
) -> T {
    let Some(value) = fields.remove(key) else {
        return T::default();
    };
    serde_json::from_value(value).unwrap_or_else(|_| {
        *lossy = true;
        T::default()
    })
}

/// Takes the list at `key` out of `fields`, dropping the entries that do not decode.
fn entries<T: serde::de::DeserializeOwned>(
    fields: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
    lossy: &mut bool,
) -> Vec<T> {
    let values: Vec<serde_json::Value> = field(fields, key, lossy);
    values
        .into_iter()
        .filter_map(|value| {
            serde_json::from_value(value)
                .map_err(|_| *lossy = true)
                .ok()
        })
        .collect()
}

/// Lists of the library state whose entries two windows change one by one.
const RECENTS: &[DatedList] = &[
    DatedList {
        field: "recent",
        id: &["path"],
        time: "opened",
    },
    DatedList {
        field: "recent_documents",
        id: &["path", "document", "data"],
        time: "opened",
    },
];

/// Changes the library state, keeping what other windows changed in it meanwhile.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn change_state(
    root: &Path,
    change: impl FnOnce(&mut LibraryState),
) -> Result<(), SaveStateError> {
    let before = load_state(root);
    let mut after = before.clone();
    change(&mut after);
    write_change(root, &before, &after)
}

fn write_change(
    root: &Path,
    before: &LibraryState,
    after: &LibraryState,
) -> Result<(), SaveStateError> {
    let path = state_path(root);
    shared_json::change(&path, fields(before)?, fields(after)?, RECENTS)?;
    Ok(())
}

fn fields(state: &LibraryState) -> Result<shared_json::Fields, serde_json::Error> {
    match serde_json::to_value(state)? {
        serde_json::Value::Object(fields) => Ok(fields),
        _ => unreachable!("a struct serializes to an object"),
    }
}

/// Looks at what other windows wrote to the library state, `true` when [`load_state`] gives that
/// only once the store is no longer busy.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be read.
pub fn look_at_state(root: &Path) -> Result<bool, SaveStateError> {
    Ok(shared_json::look(&state_path(root), RECENTS)?)
}

fn state_path(root: &Path) -> PathBuf {
    library_dir(root).join("state.json")
}

/// How the library state names `path`: relative to the projects root.
#[must_use]
pub fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

/// Notes that the project at `path` was opened at `now`.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn record_opened(root: &Path, path: &Path, now: u64) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        let key = relative(root, path);
        state.recent.retain(|r| r.path != key);
        state.recent.insert(
            0,
            RecentEntry {
                path: key,
                opened: now,
            },
        );
    })
}

/// Notes that `document` of the project at `path` was opened at `now`.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn record_document_opened(
    root: &Path,
    path: &Path,
    document: project::DocumentId,
    data: Option<project::DataId>,
    now: u64,
) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        let key = relative(root, path);
        state
            .recent_documents
            .retain(|r| r.path != key || (r.document, r.data) != (document, data));
        state.recent_documents.insert(
            0,
            RecentDocument {
                path: key,
                document,
                data,
                opened: now,
            },
        );
    })
}

/// Drops `documents` of the project at `path` from the recents and ends the lessons in them.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn forget_documents(
    root: &Path,
    path: &Path,
    documents: &[project::DocumentId],
) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        let key = relative(root, path);
        state
            .recent_documents
            .retain(|r| r.path != key || !documents.contains(&r.document));
        state.lessons.forget(&key, documents);
    })
}

/// Ends the lessons in `documents` of the project at `path`.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn forget_lessons(
    root: &Path,
    path: &Path,
    documents: &[project::DocumentId],
) -> Result<(), SaveStateError> {
    let key = relative(root, path);
    change_lessons(root, |lessons| lessons.forget(&key, documents)).map(|_| ())
}

/// Forgets that new lessons go into the project at `path`.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn forget_lessons_project(root: &Path, path: &Path) -> Result<(), SaveStateError> {
    let key = relative(root, path);
    change_lessons(root, |lessons| {
        lessons.project.take_if(|project| *project == key);
    })
    .map(|_| ())
}

/// Drops the project at `path` from the recents.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn forget_opened(root: &Path, path: &Path) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        let key = relative(root, path);
        state.recent.retain(|r| r.path != key);
    })
}

/// Moves the recents entry and the lessons of a renamed or moved project along with it.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn rename_opened(root: &Path, from: &Path, to: &Path) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        let (from, to) = (relative(root, from), relative(root, to));
        for entry in &mut state.recent {
            if entry.path == from {
                entry.path.clone_from(&to);
            }
        }
        for entry in &mut state.recent_documents {
            if entry.path == from {
                entry.path.clone_from(&to);
            }
        }
        let lessons = &mut state.lessons;
        let paths = lessons.open.iter_mut().map(|lesson| &mut lesson.path);
        for path in paths.chain(&mut lessons.project) {
            if *path == from {
                path.clone_from(&to);
            }
        }
    })
}

/// Remembers whether every constraint glyph shows.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn set_show_constraints(root: &Path, show: bool) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        state.show_constraints = show;
    })
}

/// Remembers the variant each Draw button runs.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn set_draw_variants(
    root: &Path,
    variants: crate::ui::draw_variants::DrawVariants,
) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        state.draw_variants = variants;
    })
}

/// Remembers the side count of the next polygon drawn.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn set_polygon_sides(root: &Path, sides: u32) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        state.polygon_sides = Some(sides);
    })
}

/// Remembers the Scroll input setting.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn set_scroll_input(
    root: &Path,
    input: modeling_workspace::viewport::gesture::ScrollInput,
) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        state.scroll_input = input;
    })
}

/// Applies `change` to the saved lessons, returning them as saved.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn change_lessons(
    root: &Path,
    change: impl FnOnce(&mut LessonsState),
) -> Result<LessonsState, SaveStateError> {
    let mut lessons = LessonsState::default();
    change_state(root, |state| {
        change(&mut state.lessons);
        lessons.clone_from(&state.lessons);
    })?;
    Ok(lessons)
}

/// Remembers whether controls show at touch size even without a touch.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn set_touch_density(root: &Path, forced: bool) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        state.touch_density = forced;
    })
}

/// Remembers how large the interface is drawn.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn set_interface_size(root: &Path, size: InterfaceSize) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        state.interface_size = size;
    })
}

/// Remembers the user's printer and slicer.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn set_print(root: &Path, print: PrintSettings) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        state.print = print;
    })
}

/// Remembers the length unit new documents start in.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn set_new_document_length(
    root: &Path,
    length: modeling_module::expression::LengthUnit,
) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        state.new_document_length = length;
    })
}

/// Remembers the format of an export.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn set_export_format(root: &Path, format: crate::export::Format) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        state.export_format = format;
    })
}

/// Remembers that the Joint dialog's first-use explanation was dismissed.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn dismiss_joint_intro(root: &Path) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        state.joint_intro_dismissed = true;
    })
}

/// Makes `text` the description of the collection `name`, as one paragraph. Personal gets its
/// first one back for an empty text.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn describe_collection(root: &Path, name: &str, text: &str) -> Result<(), SaveStateError> {
    let mut text = project_info::paragraph(text);
    if name == PERSONAL && text == words::kit_personal_description() {
        text.clear();
    }
    let state = load_state(root);
    let kept = state
        .collections
        .get(name)
        .map_or("", |c| c.description.as_str());
    if kept == text {
        return Ok(());
    }
    change_state(root, |state| {
        state
            .collections
            .entry(name.to_string())
            .or_default()
            .description = text;
    })
}

/// Creates the folder of a new collection, stores its details and returns its name, which has a
/// number when another window took the name in the same moment.
///
/// # Errors
/// Returns [`CreateCollectionError`] for taken or invalid names and
/// failed writes.
pub fn create_collection(root: &Path, name: &str) -> Result<String, CreateCollectionError> {
    let name = name.trim();
    if !valid_name(name) {
        return Err(CreateCollectionError::InvalidName);
    }
    let dir = root.join(name);
    if name == PERSONAL || storage::fs::store().exists(&dir) {
        return Err(CreateCollectionError::Exists);
    }
    let name = project_name(&storage::fs::store().create_folder(&dir, &[])?);
    change_state(root, |state| {
        state
            .collections
            .insert(name.clone(), CollectionMeta::default());
    })?;
    Ok(name)
}

/// Moves the project folder at `from` into `collection` under its name
/// without a numeric suffix, adding one only when that name is taken there,
/// and takes its recents along.
///
/// # Errors
/// Returns [`MoveProjectError`] when the folder can not be moved or the
/// recents can not be written.
pub fn move_project(
    root: &Path,
    from: &Path,
    collection: &str,
) -> Result<PathBuf, MoveProjectError> {
    let name = from
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let dir = collection_dir(root, collection);
    storage::layout::check_collection(root, &dir)?;
    let to = loop {
        let to = free_project_path(&dir, unnumbered(&name));
        match storage::fs::store().rename(from, &to) {
            Ok(()) => break to,
            // Another window took the name since.
            Err(_) if storage::fs::store().exists(&to) => {}
            Err(e) => return Err(e.into()),
        }
    };
    rename_opened(root, from, &to)?;
    Ok(to)
}

/// Renames the folder of a collection, taking its icon, description and
/// the recents of its projects along.
///
/// # Errors
/// Returns [`RenameCollectionError`] for Personal, taken or invalid names
/// and failed writes.
pub fn rename_collection(root: &Path, from: &str, to: &str) -> Result<(), RenameCollectionError> {
    let to = to.trim();
    if from == PERSONAL {
        return Err(RenameCollectionError::Personal);
    }
    if !valid_name(to) {
        return Err(RenameCollectionError::InvalidName);
    }
    if to == from {
        return Ok(());
    }
    let (old, new) = (root.join(from), root.join(to));
    let case_only = from.to_lowercase() == to.to_lowercase();
    let spelled_exactly = storage::fs::store()
        .list(root)
        .is_ok_and(|entries| entries.iter().any(|entry| entry.path == new));
    if to == PERSONAL || (storage::fs::store().exists(&new) && (!case_only || spelled_exactly)) {
        return Err(RenameCollectionError::Exists);
    }
    if let Err(e) = storage::fs::store().rename(&old, &new) {
        // Another window took the name since.
        let taken = !case_only && storage::fs::store().exists(&new);
        return Err(if taken {
            RenameCollectionError::Exists
        } else {
            e.into()
        });
    }
    follow_collection(root, from, to)?;
    Ok(())
}

/// Takes the icon, description and recents of the collection `from` along to its new name `to`.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn follow_collection(root: &Path, from: &str, to: &str) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        if let Some(meta) = state.collections.remove(from) {
            state.collections.insert(to.to_string(), meta);
        }
        let moved = |path: &mut String| {
            if let Ok(rest) = Path::new(path.as_str()).strip_prefix(from) {
                *path = Path::new(to).join(rest).to_string_lossy().into_owned();
            }
        };
        state.recent.iter_mut().for_each(|r| moved(&mut r.path));
        state
            .recent_documents
            .iter_mut()
            .for_each(|r| moved(&mut r.path));
        let lessons = &mut state.lessons;
        let paths = lessons.open.iter_mut().map(|lesson| &mut lesson.path);
        paths.chain(&mut lessons.project).for_each(moved);
    })
}

/// Moves the folder of a collection with its projects to the Trash, or
/// removes it where there is none, and forgets its details and the recents
/// of its projects.
///
/// # Errors
/// Returns [`DeleteCollectionError`] for Personal and failed writes.
pub fn delete_collection(root: &Path, name: &str) -> Result<(), DeleteCollectionError> {
    if name == PERSONAL {
        return Err(DeleteCollectionError::Personal);
    }
    storage::fs::store().discard_dir(&root.join(name))?;
    change_state(root, |state| {
        state.collections.remove(name);
        let inside = |path: &str| Path::new(path).starts_with(name);
        state.recent.retain(|r| !inside(&r.path));
        state.recent_documents.retain(|r| !inside(&r.path));
        state.lessons.open.retain(|lesson| !inside(&lesson.path));
        state.lessons.project.take_if(|path| inside(path));
    })?;
    Ok(())
}

/// Documents and folders of a project, for listing without keeping it
/// open.
#[must_use]
pub fn summarize(
    project: &project::Project,
    view: &project::ProjectView,
    reg: &project::ModuleRegistry,
) -> (Vec<DocumentEntry>, Vec<project::Path>) {
    let edited = project.document_edit_times(view, reg);
    let placed = Placed::of(view);
    let mut documents: Vec<DocumentEntry> = view
        .documents()
        .map(|d| DocumentEntry {
            id: d.id,
            primary: d.primary(),
            kind: d.kind(),
            group: placed.group(d.kind(), d.primary()),
            name: d.name().into_owned(),
            folder: d
                .path()
                .map_or(project::FolderPath::Root, project::Path::parent),
            edited: edited.get(&d.id).copied().map(epoch_secs),
            parts: view
                .open_data_by_id::<assembly_module::AssemblyModule>(d.primary())
                .map_or_default(|a| a.persistent.parts().to_vec()),
            sketched: d
                .open_data_by_type::<modeling_module::ModelingModule>()
                .any(|part| {
                    part.persistent.steps().iter().any(|step| {
                        matches!(
                            step.operation,
                            modeling_module::operation::ModelingOperation::Sketch(_)
                        )
                    })
                }),
        })
        .collect();
    documents.sort_by_key(|d| d.id);
    (documents, view.folders().into_iter().collect())
}

/// What the primary data and the inline parts of `documents` are built from.
fn built_from(view: &project::ProjectView, documents: &[DocumentEntry]) -> BuiltFrom {
    let mut contents = model_cache::Contents::new(view);
    documents
        .iter()
        .flat_map(|d| std::iter::once(d.primary).chain(d.parts.iter().map(|part| part.data)))
        .filter_map(|data| Some((data, contents.of(data)?)))
        .collect()
}

/// Folder names from the project root down to and including `folder`.
#[must_use]
pub fn folder_names(folder: &project::FolderPath) -> Vec<String> {
    match folder {
        project::FolderPath::Root => Vec::new(),
        project::FolderPath::Path(path) => path
            .ancestors()
            .map(std::borrow::Cow::into_owned)
            .chain(std::iter::once(path.get_name().into_owned()))
            .collect(),
    }
}

/// What each data with a thumbnail is built from.
type BuiltFrom = BTreeMap<project::DataId, model_cache::Content>;

/// What a card shows of a project on its open branch.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Contents {
    documents: Vec<DocumentEntry>,
    folders: Vec<project::Path>,
    info: ProjectInfo,
    built_from: BuiltFrom,
    branch: project::BranchId,
    /// The branches of the project with their names, for the drafts kept on them.
    branches: Vec<(project::BranchId, String)>,
}

impl Contents {
    fn of(
        project: &project::Project,
        view: &project::ProjectView,
        reg: &project::ModuleRegistry,
    ) -> Self {
        let (documents, folders) = summarize(project, view, reg);
        Self {
            built_from: built_from(view, &documents),
            documents,
            folders,
            info: project_info::info(view, project_info::info_id(project)),
            branch: project.current_branch(),
            branches: branch_names(project, reg),
        }
    }
}

/// Version of the layout of `card.cache`. Raise it whenever what the file holds or how a card
/// is read from a log changes, [`DocumentEntry`] included, so no build takes a card another
/// build read differently.
const CARD_LAYOUT: u32 = 6;

/// What the card of a project shows, read from the log whose hash it names: the `card.cache`
/// of its folder.
#[derive(Debug, Serialize, Deserialize)]
struct CachedCard {
    layout: u32,
    /// BLAKE3 of the `project.log` bytes it was read from, keyed with the card key of the
    /// projects root, as hex.
    log: String,
    /// The format version and the module versions of the build that read it.
    format: u16,
    modules: project::ModuleVersions,
    /// The user whose open branch it shows.
    user: project::UserId,
    #[serde(flatten)]
    contents: Contents,
}

thread_local! {
    static REPLAYS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many projects the scans of this thread replayed, since no `card.cache` held their card.
#[must_use]
pub fn replays() -> usize {
    REPLAYS.get()
}

/// The key of the projects root `root` that its cards hash their logs with, `None` while it
/// has none.
fn card_key(root: &Path) -> Option<[u8; 32]> {
    let bytes = storage::fs::store().read(&card_key_path(root)).ok()?;
    bytes.try_into().ok()
}

/// The key of the projects root `root`, made at random when it has none. `None` when no key
/// can be kept, so no card is.
fn kept_card_key(root: &Path) -> Option<[u8; 32]> {
    if let Some(key) = card_key(root) {
        return Some(key);
    }
    let mut key = [0; 32];
    key[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    key[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    let written = storage::fs::store()
        .create_dir_all(&library_dir(root))
        .and_then(|()| storage::fs::store().write_atomic(&card_key_path(root), &key));
    if let Err(e) = written {
        log::warn!("keeping the card key of {} failed: {e}", root.display());
        return None;
    }
    // Of two windows making a key at once, each goes on with the one stored last.
    card_key(root)
}

/// The contents the `card.cache` of the project folder `path` holds for the log
/// `log` and `user`. `None` when the file is missing, unreadable, of another layout, read by a
/// build of other versions, for another user, from another log or hashed with another key than
/// `key`.
fn cached_card(
    path: &Path,
    log: Revision,
    key: &[u8; 32],
    reg: &project::ModuleRegistry,
    user: project::UserId,
) -> Option<Contents> {
    let bytes = storage::fs::store().read(&card_cache_path(path)).ok()?;
    let cached: CachedCard = serde_json::from_slice(&bytes).ok()?;
    let current = cached.layout == CARD_LAYOUT
        && cached.log == log.keyed_hex(key)
        && cached.format == project::format::FORMAT_VERSION
        && cached.modules == reg.versions()
        && cached.user == user;
    current.then_some(cached.contents)
}

/// What the `card.cache` of another build's layout or versions still says of the log `log`, for
/// `user`, to show until that is read. It may differ from what this build reads.
fn outdated_card(
    path: &Path,
    log: Revision,
    key: &[u8; 32],
    user: project::UserId,
) -> Option<Contents> {
    let bytes = storage::fs::store().read(&card_cache_path(path)).ok()?;
    let mut cached: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let of_user = serde_json::from_value(cached.get_mut("user")?.take())
        .is_ok_and(|of: project::UserId| of == user);
    if cached["log"] != log.keyed_hex(key) || !of_user {
        return None;
    }
    let info = serde_json::from_value(cached["info"].clone()).unwrap_or_default();
    let contents = serde_json::from_value(cached).unwrap_or_else(|_| Contents {
        info,
        ..Contents::default()
    });
    Some(Contents {
        // No thumbnail is rendered for it.
        built_from: BuiltFrom::default(),
        ..contents
    })
}

/// Keeps the contents read for `user` from the log `log` in the `card.cache` of the project
/// folder `path` of the projects root `root`. A failure is only logged, since the next listing
/// reads the log again.
fn write_card_cache(
    root: &Path,
    path: &Path,
    log: Revision,
    contents: &Contents,
    reg: &project::ModuleRegistry,
    user: project::UserId,
) {
    let Some(key) = kept_card_key(root) else {
        return;
    };
    let cached = CachedCard {
        layout: CARD_LAYOUT,
        log: log.keyed_hex(&key),
        format: project::format::FORMAT_VERSION,
        modules: reg.versions(),
        user,
        contents: contents.clone(),
    };
    let written = serde_json::to_vec(&cached)
        .map_err(std::io::Error::from)
        .and_then(|bytes| storage::fs::store().write_atomic(&card_cache_path(path), &bytes));
    if let Err(e) = written {
        log::warn!("keeping the card of {} failed: {e}", path.display());
    }
}

/// Keeps the card of the open project in the folder `path` of the projects root `root`, whose
/// log `log` was just written from `project`, so the next listing reads it without a replay.
///
/// Keeps none while that log names another open branch of the user than `project` shows, as when
/// another window switched or user state is held back, since the next listing shows that one.
pub fn keep_card(
    root: &Path,
    path: &Path,
    log: Revision,
    project: &project::Project,
    view: &project::ProjectView,
    reg: &project::ModuleRegistry,
) {
    let listed = project.open_branch_of_user(reg);
    if project.user_state_held() || !listed.is_ok_and(|open| open == project.current_branch()) {
        return;
    }
    let contents = Contents::of(project, view, reg);
    write_card_cache(root, path, log, &contents, reg, project.user());
}

/// What a listing reads the cards of a projects root with.
struct Reader<'a> {
    root: &'a Path,
    /// The card key of the root.
    key: Option<[u8; 32]>,
    reg: &'a project::ModuleRegistry,
    /// The user whose open branches the cards show.
    user: project::UserId,
    reads: Reads,
}

/// The contents of the project folder at `path` on the open branch, from its `card.cache` when
/// that was read from the stored log and hashed with the card key, else by replaying the log,
/// which writes the cache anew. `true` beside those that wait for that replay.
fn read_contents(
    reader: &Reader,
    path: &Path,
) -> Result<(Contents, bool), storage::files::LoadError> {
    let Reader {
        root,
        ref key,
        reg,
        user,
        reads,
    } = *reader;
    let bytes = storage::fs::store().read(&log_path(path))?;
    let log = Revision::of(&bytes);
    if let Some(cached) = key
        .as_ref()
        .and_then(|key| cached_card(path, log, key, reg, user))
    {
        return Ok((cached, false));
    }
    if reads == Reads::Later {
        let outdated = (key.as_ref()).and_then(|key| outdated_card(path, log, key, user));
        return Ok((outdated.unwrap_or_default(), true));
    }
    REPLAYS.set(REPLAYS.get() + 1);
    let mut project = storage::files::deserialize_project(&bytes, reg)?;
    project.set_user(user, None);
    project.switch_branch(project.open_branch_of_user(reg)?);
    let view = project.create_view(reg)?;
    let contents = Contents::of(&project, &view, reg);
    write_card_cache(root, path, log, &contents, reg, user);
    Ok((contents, false))
}

/// Reads one project folder into a card, noting why when it can't be read,
/// its contents taken from `open` when the project is loaded.
fn read_card(
    reader: &Reader,
    path: PathBuf,
    collection: &str,
    modified: u64,
    open: Option<(&project::Project, &project::ProjectView)>,
) -> ProjectCard {
    let kept = storage::recovery::read(&path, reader.reg).unwrap_or_default();
    let contents = open.map_or_else(
        || read_contents(reader, &path),
        |(project, view)| Ok((Contents::of(project, view, reader.reg), false)),
    );
    let ((contents, waiting), error) = match contents {
        Ok(read) => (read, None),
        Err(e) => (Default::default(), Some(e.to_string())),
    };
    let tags = contents.info.shown_tags();
    ProjectCard {
        name: path
            .file_name()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned()),
        path,
        collection: collection.to_string(),
        tags: known(waiting, tags),
        description: known(waiting, contents.info.description),
        modified,
        opened: None,
        documents: known(waiting, contents.documents),
        folders: contents.folders,
        kept: kept
            .iter()
            .filter_map(|kept| {
                let place = (kept.branch, kept.document, kept.data);
                card_draft(place, contents.branch, &contents.branches)
            })
            .collect(),
        branch: contents.branch,
        contents: contents.built_from,
        error,
    }
}

const fn known<T>(waiting: bool, said: T) -> Known<T> {
    if waiting {
        Known::Waiting(said)
    } else {
        Known::Read(said)
    }
}

/// The card of the project of `waiting`, read from its log as [`scan`] with [`Reads::Now`] does.
#[must_use]
pub fn read_waiting(
    root: &Path,
    reg: &project::ModuleRegistry,
    user: project::UserId,
    waiting: &ProjectCard,
) -> ProjectCard {
    let reader = Reader {
        root,
        key: card_key(root),
        reg,
        user,
        reads: Reads::Now,
    };
    let path = waiting.path.clone();
    read_card(&reader, path, &waiting.collection, waiting.modified, None)
}

/// Scans the projects root for project folders and collections.
///
/// Folders holding a `project.log` in the root belong to the Personal
/// collection, every other visible folder is a collection of the project
/// folders inside it. Projects whose log is unchanged since `previous` are
/// not read again, and the loaded projects in `open` are listed from memory. The others list as
/// on the branch `user` has open. A card that waits in `previous` goes on waiting.
#[must_use]
pub fn scan(
    root: &Path,
    reg: &project::ModuleRegistry,
    user: project::UserId,
    previous: &Listing,
    open: &[(&Path, &project::Project, &project::ProjectView)],
    reads: Reads,
) -> Listing {
    let state = load_state(root);
    let reader = Reader {
        root,
        key: card_key(root),
        reg,
        user,
        reads,
    };
    let mut projects: Vec<ProjectCard> = Vec::new();
    let mut collections = vec![Collection {
        name: PERSONAL.to_string(),
        description: state
            .collections
            .get(PERSONAL)
            .map(|meta| meta.description.clone())
            .filter(|description| !description.is_empty())
            .unwrap_or_else(|| words::kit_personal_description().to_string()),
    }];
    let card = |path: PathBuf, modified: u64, collection: &str| {
        let loaded = open
            .iter()
            .find(|(loaded, _, _)| *loaded == path)
            .map(|(_, project, view)| (*project, *view));
        previous
            .project(&path)
            .filter(|p| loaded.is_none() && p.modified == modified && p.collection == collection)
            .cloned()
            .unwrap_or_else(|| read_card(&reader, path, collection, modified, loaded))
    };
    for (path, log) in visible_folders(root) {
        if let Some(modified) = log {
            projects.push(card(path, modified, PERSONAL));
            continue;
        }
        let name = path
            .file_name()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        for (project, log) in visible_folders(&path) {
            if let Some(modified) = log {
                projects.push(card(project, modified, &name));
            }
        }
        let meta = state.collections.get(&name).cloned().unwrap_or_default();
        collections.push(Collection {
            name,
            description: meta.description,
        });
    }
    for project in &mut projects {
        let key = relative(root, &project.path);
        project.opened = state
            .recent
            .iter()
            .find(|r| r.path == key)
            .map(|r| r.opened);
    }
    let recency = |project: &ProjectCard| {
        let key = relative(root, &project.path);
        state.recent.iter().position(|r| r.path == key)
    };
    projects.sort_by(|a, b| {
        b.opened
            .cmp(&a.opened)
            .then_with(|| recency(a).cmp(&recency(b)))
            .then(b.modified.cmp(&a.modified))
            .then_with(|| name_order(&a.name, &b.name))
    });
    collections[1..].sort_by(|a, b| name_order(&a.name, &b.name));
    let recent_documents = state
        .recent_documents
        .iter()
        .map(|r| (root.join(&r.path), r.document, r.data))
        .filter(|(path, _, _)| projects.iter().any(|p| p.path == *path))
        .collect();
    Listing {
        projects,
        collections,
        recent_documents,
    }
}

/// Visible folders inside `dir`, each with the latest write of its `project.log` or recovery file when it holds a log.
fn visible_folders(dir: &Path) -> Vec<(PathBuf, Option<u64>)> {
    let Ok(entries) = storage::fs::store().list(dir) else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter(|e| e.is_dir && !is_hidden(&e.path))
        .map(|e| {
            let inner = storage::fs::store().list(&e.path).unwrap_or_default();
            let modified = |name: &str| {
                inner
                    .iter()
                    .find(|f| !f.is_dir && f.path.file_name() == Some(name.as_ref()))
                    .map(|f| f.modified)
            };
            let written = modified(PROJECT_LOG).map(|log| log.max(modified(RECOVERY).unwrap_or(0)));
            (e.path, written)
        })
        .collect()
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with('.'))
}

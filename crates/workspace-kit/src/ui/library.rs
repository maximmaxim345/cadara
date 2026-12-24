//! The projects root on disk: collections as folders, projects as folders
//! holding a `project.log`, and app state in a hidden `.library` folder.

use crate::ui::lessons::LessonsState;
use project_info::ProjectInfo;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use storage::fs::Revision;
use storage::layout::{
    card_cache_path, card_key_path, collection_dir, epoch_secs, free_project_path, library_dir,
    log_path, valid_name, PERSONAL, PROJECT_LOG, RECOVERY,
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

/// One project folder found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectCard {
    pub name: String,
    pub path: PathBuf,
    pub collection: String,
    /// One paragraph saying what the project is, empty for none.
    pub description: String,
    /// Its tags, sorted ignoring case.
    pub tags: Vec<String>,
    /// Seconds since the epoch of the last write of its log or recovery file.
    pub modified: u64,
    /// Seconds since the epoch of the last time the project was opened.
    pub opened: Option<u64>,
    pub documents: Vec<DocumentEntry>,
    pub folders: Vec<project::Path>,
    /// Documents with a draft kept in the recovery file.
    pub kept: BTreeSet<project::DocumentId>,
    /// Why the log can't be read, `None` when it can.
    pub error: Option<String>,
}

impl ProjectCard {
    /// The most recently edited document.
    #[must_use]
    pub fn last_edited(&self) -> Option<&DocumentEntry> {
        self.documents.iter().max_by_key(|d| d.edited)
    }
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

/// App state kept in `.library/state.json` of the projects root.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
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
    pub lessons: LessonsState,
    /// Fields this build does not know, kept so a newer build finds them again.
    #[serde(flatten)]
    pub unknown: serde_json::Map<String, serde_json::Value>,
}

/// Settings and recents the library state file held that could not be read.
#[derive(Debug, thiserror::Error)]
pub enum StateReset {
    #[error(
        "Some settings and recents could not be read and were reset. The file is kept as {0}."
    )]
    Kept(String),
    /// Kept where the user can't open it, in the browser's storage.
    #[error("Some settings and recents could not be read and were reset.")]
    KeptUnseen,
    #[error(
        "Some settings and recents could not be read and were reset. Keeping the file failed: {0}."
    )]
    NotKept(std::io::Error),
}

/// Error writing the library state.
#[derive(Debug, thiserror::Error)]
pub enum SaveStateError {
    #[error("Your recent projects, collections and settings could not be saved: {0}.")]
    Io(#[from] std::io::Error),
    #[error("Your recent projects, collections and settings could not be saved: {0}.")]
    Format(#[from] serde_json::Error),
}

/// Error moving a project into another collection.
#[derive(Debug, thiserror::Error)]
pub enum MoveProjectError {
    #[error("The project folder could not be moved: {0}.")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    State(#[from] SaveStateError),
}

/// Error creating a collection folder.
#[derive(Debug, thiserror::Error)]
pub enum CreateCollectionError {
    #[error("A collection with this name already exists.")]
    Exists,
    #[error("Collection names can't be empty, start with a dot or contain slashes.")]
    InvalidName,
    #[error("The collection could not be created: {0}.")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    State(#[from] SaveStateError),
}

/// Error renaming a collection.
#[derive(Debug, thiserror::Error)]
pub enum RenameCollectionError {
    #[error("Personal holds the projects of the projects folder itself, so it keeps its name.")]
    Personal,
    #[error("A collection with this name already exists.")]
    Exists,
    #[error("Collection names can't be empty, start with a dot or contain slashes.")]
    InvalidName,
    #[error("The collection folder could not be renamed: {0}.")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    State(#[from] SaveStateError),
}

/// Error deleting a collection.
#[derive(Debug, thiserror::Error)]
pub enum DeleteCollectionError {
    #[error("Personal holds the projects of the projects folder itself, so it can't be deleted.")]
    Personal,
    #[error("The collection folder could not be deleted: {0}.")]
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
        lessons: field(&mut fields, "lessons", &mut lossy),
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

/// Remembers that the Joint dialog's first-use explanation was dismissed.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn dismiss_joint_intro(root: &Path) -> Result<(), SaveStateError> {
    change_state(root, |state| {
        state.joint_intro_dismissed = true;
    })
}

/// The description of Personal until the user writes another.
const PERSONAL_DESCRIPTION: &str = "Your private project space.";

/// Makes `text` the description of the collection `name`, as one paragraph. Personal gets its
/// first one back for an empty text.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn describe_collection(root: &Path, name: &str, text: &str) -> Result<(), SaveStateError> {
    let mut text = project_info::paragraph(text);
    if name == PERSONAL && text == PERSONAL_DESCRIPTION {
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

/// Creates the folder of a new collection and stores its details.
///
/// # Errors
/// Returns [`CreateCollectionError`] for taken or invalid names and
/// failed writes.
pub fn create_collection(root: &Path, name: &str) -> Result<(), CreateCollectionError> {
    let name = name.trim();
    if !valid_name(name) {
        return Err(CreateCollectionError::InvalidName);
    }
    let dir = root.join(name);
    if name == PERSONAL || storage::fs::store().exists(&dir) {
        return Err(CreateCollectionError::Exists);
    }
    storage::fs::store().create_dir_all(&dir)?;
    change_state(root, |state| {
        state
            .collections
            .insert(name.to_string(), CollectionMeta::default());
    })?;
    Ok(())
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
    let base = name
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once(" ("))
        .filter(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        .map_or(name.as_str(), |(base, _)| base);
    let to = free_project_path(&collection_dir(root, collection), base);
    storage::fs::store().rename(from, &to)?;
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
    storage::fs::store().rename(&old, &new)?;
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
) -> (Vec<DocumentEntry>, Vec<project::Path>) {
    let edited = project.document_edit_times(view);
    let mut documents: Vec<DocumentEntry> = view
        .documents()
        .map(|d| DocumentEntry {
            id: d.id,
            primary: d.primary(),
            kind: d.kind(),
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

/// Documents and folders of a project and what it says about itself.
type Contents = (Vec<DocumentEntry>, Vec<project::Path>, ProjectInfo);

/// What the card of `project` shows.
fn contents(project: &project::Project, view: &project::ProjectView) -> Contents {
    let (documents, folders) = summarize(project, view);
    let info = project_info::info(view, project_info::info_id(project));
    (documents, folders, info)
}

/// Version of the layout of `card.cache`. Raise it whenever what the file holds or how a card
/// is read from a log changes, [`DocumentEntry`] included, so no build takes a card another
/// build read differently.
const CARD_LAYOUT: u32 = 3;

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
    documents: Vec<DocumentEntry>,
    folders: Vec<project::Path>,
    info: ProjectInfo,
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
/// `log`. `None` when the file is missing, unreadable, of another layout, read by a build of
/// other versions, from another log or hashed with another key than `key`.
fn cached_card(
    path: &Path,
    log: Revision,
    key: &[u8; 32],
    reg: &project::ModuleRegistry,
) -> Option<Contents> {
    let bytes = storage::fs::store().read(&card_cache_path(path)).ok()?;
    let cached: CachedCard = serde_json::from_slice(&bytes).ok()?;
    let current = cached.layout == CARD_LAYOUT
        && cached.log == log.keyed_hex(key)
        && cached.format == project::format::FORMAT_VERSION
        && cached.modules == reg.versions();
    current.then_some((cached.documents, cached.folders, cached.info))
}

/// Keeps the contents read from the log `log` in the `card.cache` of the project
/// folder `path` of the projects root `root`. A failure is only logged, since the next listing
/// reads the log again.
fn write_card_cache(
    root: &Path,
    path: &Path,
    log: Revision,
    contents: &Contents,
    reg: &project::ModuleRegistry,
) {
    let Some(key) = kept_card_key(root) else {
        return;
    };
    let cached = CachedCard {
        layout: CARD_LAYOUT,
        log: log.keyed_hex(&key),
        format: project::format::FORMAT_VERSION,
        modules: reg.versions(),
        documents: contents.0.clone(),
        folders: contents.1.clone(),
        info: contents.2.clone(),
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
pub fn keep_card(
    root: &Path,
    path: &Path,
    log: Revision,
    project: &project::Project,
    view: &project::ProjectView,
    reg: &project::ModuleRegistry,
) {
    write_card_cache(root, path, log, &contents(project, view), reg);
}

/// The contents of the project folder at `path` of the projects root `root`, from
/// its `card.cache` when that was read from the stored log and hashed with `key`, else by
/// replaying the log, which writes the cache anew.
fn read_contents(
    root: &Path,
    path: &Path,
    key: Option<&[u8; 32]>,
    reg: &project::ModuleRegistry,
) -> Result<Contents, storage::files::LoadError> {
    let bytes = storage::fs::store().read(&log_path(path))?;
    let log = Revision::of(&bytes);
    if let Some(cached) = key.and_then(|key| cached_card(path, log, key, reg)) {
        return Ok(cached);
    }
    REPLAYS.set(REPLAYS.get() + 1);
    let project = storage::files::deserialize_project(&bytes, reg)?;
    let view = project.create_view(reg)?;
    let contents = contents(&project, &view);
    write_card_cache(root, path, log, &contents, reg);
    Ok(contents)
}

/// Reads one project folder into a card, noting why when it can't be read,
/// its contents taken from `open` when the project is loaded.
fn read_card(
    root: &Path,
    path: PathBuf,
    collection: &str,
    modified: u64,
    key: Option<&[u8; 32]>,
    reg: &project::ModuleRegistry,
    open: Option<(&project::Project, &project::ProjectView)>,
) -> ProjectCard {
    let contents = open.map_or_else(
        || read_contents(root, &path, key, reg),
        |(project, view)| Ok(contents(project, view)),
    );
    let (contents, error) = match contents {
        Ok(contents) => (contents, None),
        Err(e) => (Default::default(), Some(e.to_string())),
    };
    let kept = storage::recovery::read(&path, reg)
        .unwrap_or_default()
        .into_iter()
        .map(|k| k.document)
        .collect();
    ProjectCard {
        name: path
            .file_name()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned()),
        path,
        collection: collection.to_string(),
        tags: contents.2.shown_tags(),
        description: contents.2.description,
        modified,
        opened: None,
        documents: contents.0,
        folders: contents.1,
        kept,
        error,
    }
}

/// Scans the projects root for project folders and collections.
///
/// Folders holding a `project.log` in the root belong to the Personal
/// collection, every other visible folder is a collection of the project
/// folders inside it. Projects whose log is unchanged since `previous` are
/// not read again, and the loaded projects in `open` are listed from memory.
#[must_use]
pub fn scan(
    root: &Path,
    reg: &project::ModuleRegistry,
    previous: &Listing,
    open: &[(&Path, &project::Project, &project::ProjectView)],
) -> Listing {
    let state = load_state(root);
    let key = card_key(root);
    let mut projects: Vec<ProjectCard> = Vec::new();
    let mut collections = vec![Collection {
        name: PERSONAL.to_string(),
        description: state
            .collections
            .get(PERSONAL)
            .map(|meta| meta.description.clone())
            .filter(|description| !description.is_empty())
            .unwrap_or_else(|| PERSONAL_DESCRIPTION.to_string()),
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
            .unwrap_or_else(|| {
                read_card(root, path, collection, modified, key.as_ref(), reg, loaded)
            })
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

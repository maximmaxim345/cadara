//! The projects root on disk: collections as folders, projects as folders
//! holding a `project.log`, and app state in a hidden `.library` folder.

use crate::ui::storage;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Collection holding the project folders directly in the projects root.
pub const PERSONAL: &str = "Personal";

/// Name of the file holding a project's log inside its folder.
pub const PROJECT_LOG: &str = "project.log";

/// Name of the file holding a project's open drafts inside its folder.
pub const RECOVERY: &str = "draft.recovery";

/// Name of the file inside a project folder naming the drafts whose preview is guarded.
pub const OPENING: &str = "draft.opening";

/// Line icon drawn on a collection card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CollectionIcon {
    #[default]
    Person,
    Bulb,
    Graduate,
}

/// One document of a project, as listed by the explorer and search.
#[derive(Debug, Clone, PartialEq, Eq)]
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
}

/// One project folder found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectCard {
    pub name: String,
    pub path: PathBuf,
    pub collection: String,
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
    pub icon: CollectionIcon,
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
    pub draw_variants: crate::part::draw_tools::DrawVariants,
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

/// Root folder holding all projects, `$CADARA_PROJECTS_DIR` or
/// `~/CADara`.
#[must_use]
pub fn projects_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("CADARA_PROJECTS_DIR") {
        return dir.into();
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    home.join("CADara")
}

/// Hidden folder of the projects root holding app state, thumbnails and attachments.
#[must_use]
pub fn library_dir(root: &Path) -> PathBuf {
    root.join(".library")
}

#[must_use]
pub fn thumbnails_dir(root: &Path) -> PathBuf {
    library_dir(root).join("thumbnails")
}

/// Store of the attachments of every project in the root, named by the hash of their bytes.
#[must_use]
pub fn attachments_dir(root: &Path) -> PathBuf {
    library_dir(root).join("attachments")
}

#[must_use]
pub fn attachment_path(root: &Path, id: project::AttachmentId) -> PathBuf {
    attachments_dir(root).join(id.to_string())
}

/// Writes the bytes of an attachment to the store, deflated.
///
/// # Errors
/// Returns the [`std::io::Error`] of the failed write.
pub fn store_attachment(
    root: &Path,
    id: project::AttachmentId,
    bytes: &[u8],
) -> std::io::Result<()> {
    storage::write_blob(&attachment_path(root, id), &project::format::deflate(bytes))
}

/// The bytes of an attachment from its deflated form in the store.
///
/// # Errors
/// Returns the [`std::io::Error`] of a damaged stored attachment.
pub fn stored_attachment(stored: &[u8]) -> std::io::Result<Vec<u8>> {
    project::format::inflate(stored)
}

/// Cached thumbnail of a data.
#[must_use]
pub fn thumbnail_path(root: &Path, data: project::DataId) -> PathBuf {
    thumbnails_dir(root).join(format!("{}.png", data.uuid()))
}

/// Reads the library state like [`open_state`], dropping what it says about a reset.
#[must_use]
pub fn load_state(root: &Path) -> LibraryState {
    open_state(root).0
}

/// Reads the library state, defaulting each field that is missing or unreadable.
///
/// A file that does not decode whole is renamed to a free `state.unreadable*.json`
/// beside it before what could be read is written back.
#[must_use]
pub fn open_state(root: &Path) -> (LibraryState, Option<StateReset>) {
    let path = library_dir(root).join("state.json");
    let (state, lossy) = match storage::read(&path) {
        Ok(bytes) => decode_state(&bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (LibraryState::default(), None)
        }
        Err(_) => (LibraryState::default(), true),
    };
    if !lossy {
        return (state, None);
    }
    let mut n = 1;
    let kept = loop {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let candidate = library_dir(root).join(format!("state.unreadable{suffix}.json"));
        if !storage::exists(&candidate) {
            break candidate;
        }
        n += 1;
    };
    let reset = match storage::rename(&path, &kept) {
        Ok(()) => {
            if let Err(e) = save_state(root, &state) {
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

/// Writes the library state so a crash never leaves a torn file.
///
/// # Errors
/// Returns [`SaveStateError`] when serializing or writing fails.
pub fn save_state(root: &Path, state: &LibraryState) -> Result<(), SaveStateError> {
    let dir = library_dir(root);
    storage::create_dir_all(&dir)?;
    storage::write_atomic(&dir.join("state.json"), &serde_json::to_vec_pretty(state)?)?;
    Ok(())
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

/// Seconds since the epoch.
#[must_use]
pub fn epoch_secs(time: std::time::SystemTime) -> u64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[must_use]
pub fn now_secs() -> u64 {
    iced::time::SystemTime::now()
        .duration_since(iced::time::SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Notes that the project at `path` was opened at `now`.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn record_opened(root: &Path, path: &Path, now: u64) -> Result<(), SaveStateError> {
    let mut state = load_state(root);
    let key = relative(root, path);
    state.recent.retain(|r| r.path != key);
    state.recent.insert(
        0,
        RecentEntry {
            path: key,
            opened: now,
        },
    );
    save_state(root, &state)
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
    let mut state = load_state(root);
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
    save_state(root, &state)
}

/// Drops `documents` of the project at `path` from the recents.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn forget_documents(
    root: &Path,
    path: &Path,
    documents: &[project::DocumentId],
) -> Result<(), SaveStateError> {
    let mut state = load_state(root);
    let key = relative(root, path);
    state
        .recent_documents
        .retain(|r| r.path != key || !documents.contains(&r.document));
    save_state(root, &state)
}

/// Drops the project at `path` from the recents.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn forget_opened(root: &Path, path: &Path) -> Result<(), SaveStateError> {
    let mut state = load_state(root);
    let key = relative(root, path);
    state.recent.retain(|r| r.path != key);
    save_state(root, &state)
}

/// Moves the recents entry of a renamed or moved project along with it.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn rename_opened(root: &Path, from: &Path, to: &Path) -> Result<(), SaveStateError> {
    let mut state = load_state(root);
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
    save_state(root, &state)
}

/// Remembers whether every constraint glyph shows.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn set_show_constraints(root: &Path, show: bool) -> Result<(), SaveStateError> {
    let mut state = load_state(root);
    state.show_constraints = show;
    save_state(root, &state)
}

/// Remembers the variant each Draw button runs.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn set_draw_variants(
    root: &Path,
    variants: crate::part::draw_tools::DrawVariants,
) -> Result<(), SaveStateError> {
    let mut state = load_state(root);
    state.draw_variants = variants;
    save_state(root, &state)
}

/// Remembers the side count of the next polygon drawn.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn set_polygon_sides(root: &Path, sides: u32) -> Result<(), SaveStateError> {
    let mut state = load_state(root);
    state.polygon_sides = Some(sides);
    save_state(root, &state)
}

/// Remembers the Scroll input setting.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn set_scroll_input(
    root: &Path,
    input: modeling_workspace::viewport::gesture::ScrollInput,
) -> Result<(), SaveStateError> {
    let mut state = load_state(root);
    state.scroll_input = input;
    save_state(root, &state)
}

/// Remembers whether controls show at touch size even without a touch.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn set_touch_density(root: &Path, forced: bool) -> Result<(), SaveStateError> {
    let mut state = load_state(root);
    state.touch_density = forced;
    save_state(root, &state)
}

/// Remembers that the Joint dialog's first-use explanation was dismissed.
///
/// # Errors
/// Returns [`SaveStateError`] when the state can not be written.
pub fn dismiss_joint_intro(root: &Path) -> Result<(), SaveStateError> {
    let mut state = load_state(root);
    state.joint_intro_dismissed = true;
    save_state(root, &state)
}

/// Whether `name` is non-empty, not hidden, and free of path separators.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\'])
}

/// Creates the folder of a new collection and stores its icon.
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
    if name == PERSONAL || storage::exists(&dir) {
        return Err(CreateCollectionError::Exists);
    }
    storage::create_dir_all(&dir)?;
    let mut state = load_state(root);
    let icons = [
        CollectionIcon::Bulb,
        CollectionIcon::Graduate,
        CollectionIcon::Person,
    ];
    let icon = icons[state.collections.len() % icons.len()];
    state.collections.insert(
        name.to_string(),
        CollectionMeta {
            icon,
            description: String::new(),
        },
    );
    save_state(root, &state)?;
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
    storage::rename(from, &to)?;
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
    let spelled_exactly =
        storage::list(root).is_ok_and(|entries| entries.iter().any(|entry| entry.path == new));
    if to == PERSONAL || (storage::exists(&new) && (!case_only || spelled_exactly)) {
        return Err(RenameCollectionError::Exists);
    }
    storage::rename(&old, &new)?;
    let mut state = load_state(root);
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
    save_state(root, &state)?;
    Ok(())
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
    storage::discard_dir(&root.join(name))?;
    let mut state = load_state(root);
    state.collections.remove(name);
    let inside = |path: &str| Path::new(path).starts_with(name);
    state.recent.retain(|r| !inside(&r.path));
    state.recent_documents.retain(|r| !inside(&r.path));
    save_state(root, &state)?;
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
    let documents = view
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
        })
        .collect();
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

#[must_use]
pub fn log_path(project: &Path) -> PathBuf {
    project.join(PROJECT_LOG)
}

#[must_use]
pub fn recovery_path(project: &Path) -> PathBuf {
    project.join(RECOVERY)
}

#[must_use]
pub fn opening_path(project: &Path) -> PathBuf {
    project.join(OPENING)
}

/// Documents and folders of the project folder at `path`.
fn read_contents(
    path: &Path,
    reg: &project::ModuleRegistry,
) -> Result<(Vec<DocumentEntry>, Vec<project::Path>), crate::ui::files::LoadError> {
    let bytes = storage::read(&log_path(path))?;
    let project = crate::ui::files::deserialize_project(&bytes, reg)?;
    let view = project.create_view(reg)?;
    Ok(summarize(&project, &view))
}

/// Reads one project folder into a card, noting why when it can't be read,
/// its documents and folders taken from `open` when the project is loaded.
fn read_card(
    path: PathBuf,
    collection: &str,
    modified: u64,
    reg: &project::ModuleRegistry,
    open: Option<(&project::Project, &project::ProjectView)>,
) -> ProjectCard {
    let contents = open.map_or_else(
        || read_contents(&path, reg),
        |(project, view)| Ok(summarize(project, view)),
    );
    let (contents, error) = match contents {
        Ok(contents) => (contents, None),
        Err(e) => (Default::default(), Some(e.to_string())),
    };
    let kept = crate::ui::recovery::read(&path, reg)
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
    let mut projects: Vec<ProjectCard> = Vec::new();
    let mut collections = vec![Collection {
        name: PERSONAL.to_string(),
        icon: CollectionIcon::Person,
        description: "Your private project space.".to_string(),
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
            .unwrap_or_else(|| read_card(path, collection, modified, reg, loaded))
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
            icon: meta.icon,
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
    let Ok(entries) = storage::list(dir) else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter(|e| e.is_dir && !is_hidden(&e.path))
        .map(|e| {
            let inner = storage::list(&e.path).unwrap_or_default();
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

/// Folder of a collection inside the projects root.
#[must_use]
pub fn collection_dir(root: &Path, collection: &str) -> PathBuf {
    if collection == PERSONAL {
        root.to_path_buf()
    } else {
        root.join(collection)
    }
}

/// `<dir>/<name>`, with a numeric suffix when taken.
#[must_use]
pub fn free_project_path(dir: &Path, name: &str) -> PathBuf {
    let mut candidate = dir.join(name);
    let mut n = 2;
    while storage::exists(&candidate) {
        candidate = dir.join(format!("{name} ({n})"));
        n += 1;
    }
    candidate
}

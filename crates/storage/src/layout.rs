//! The layout of the projects root: collections as folders, projects as
//! folders holding a `project.log`, and the hidden `.library` folder.

use crate::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Collection holding the project folders directly in the projects root.
pub const PERSONAL: &str = "Personal";

/// Name of the project folder of the example a fresh projects root starts with.
pub const EXAMPLE: &str = "Examples";

/// Name of the file holding a project's log inside its folder.
pub const PROJECT_LOG: &str = "project.log";

/// Name of the file holding a project's open drafts inside its folder.
pub const RECOVERY: &str = "draft.recovery";

/// Name of the file inside a project folder naming the drafts whose preview is guarded.
pub const OPENING: &str = "draft.opening";

/// Name of the file inside a project folder holding the entries waiting for their history.
pub const WAITING: &str = "waiting.entries";

/// Name of the file inside a project folder holding a guest's session key, access and user state.
pub const VIEWER: &str = "viewer.state";

/// Name of the file inside a project folder holding the secrets of the session this device hosts
/// for it. It is in no export and no copy of the project.
pub const HOST_STATE: &str = "host.state";

/// Extension of a project's last session end, separate from the hosting lock.
pub const END_MARKER: &str = "end.bin";

/// Name of the file inside a project folder holding what brings a guest back to the session the
/// project is from. It is in no export and no copy of the project.
pub const JOIN_STATE: &str = "join.state";

/// Name of the file inside a project folder naming the attachments of this device the project was
/// given ([`project::GivenFiles`]). Only those leave the device with it.
pub const GIVEN: &str = "given.state";

/// Name of the file inside a project folder keeping a [`GIVEN`] this build could not read.
pub const GIVEN_UNREAD: &str = "given.unread.state";

/// Name of the empty file the desktop keeps beside a [`GIVEN`] and locks to write it. It tells that
/// there was a list once that is lost.
pub const GIVEN_LOCK: &str = "given.lock";

/// Name of the file in the hidden folder of the projects root holding how sessions connect, with
/// the password of a relay only on the desktop.
pub const CONNECTION: &str = "connection.json";

/// Whether the file at `path` holds secrets, so other accounts of the computer may not read it.
#[must_use]
pub fn is_secret(path: &Path) -> bool {
    let name = path.file_name();
    [
        HOST_STATE,
        JOIN_STATE,
        VIEWER,
        GIVEN,
        GIVEN_UNREAD,
        CONNECTION,
    ]
    .iter()
    .any(|secret| name == Some(secret.as_ref()))
}

/// Name of the folder inside a project folder holding its logs from before each upgrade.
pub const BACKUPS: &str = "backups";

/// Name of the file inside a project folder holding what its card on the Projects page shows,
/// read from its log, so a listing needs no replay.
pub const CARD_CACHE: &str = "card.cache";

/// Name of the file inside the library folder holding the random key every `card.cache` of
/// the projects root hashes its log with.
pub const CARD_KEY: &str = "card.key";

/// Name the projects root had before the app was called Hinagata. The browser keeps it, since its
/// files are stored under their whole path.
const FORMER_ROOT: &str = "CADara";

/// What [`projects_root_in`] found when it was asked first.
static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Root folder holding all projects, `$CADARA_PROJECTS_DIR` or the one of the home folder
/// ([`projects_root_in`]), which stays the same while the app runs.
#[must_use]
pub fn projects_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("CADARA_PROJECTS_DIR") {
        return dir.into();
    }
    if cfg!(target_arch = "wasm32") {
        return Path::new(".").join(FORMER_ROOT);
    }
    ROOT.get_or_init(|| {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map_or_else(|| PathBuf::from("."), PathBuf::from);
        projects_root_in(&home)
    })
    .clone()
}

/// The projects root in the home folder `home`: `Hinagata`, or `CADara` while the projects of
/// before the app's rename are there.
///
/// Where a user has projects of their own decides, so a folder made by chance hides none:
/// `Hinagata` can be the clone of a repository, or what a sandboxed app made that sees no
/// `CADara`.
#[must_use]
pub fn projects_root_in(home: &Path) -> PathBuf {
    let (root, former) = (home.join("Hinagata"), home.join(FORMER_ROOT));
    let in_root = holds_projects(&root);
    // The drive of a linked folder can be away for now.
    let may_hide_projects = || former.is_symlink() || holds_projects(&former) != Some(false);
    let only_former_has_library = || {
        let root_has_none = in_root == Some(false) && !root.is_symlink();
        root_has_none && library_dir(&former).is_dir() && !library_dir(&root).is_dir()
    };
    if in_root != Some(true) && (may_hide_projects() || only_former_has_library()) {
        former
    } else {
        root
    }
}

/// Whether a project beside the example lies in `root` or a collection in it, `None` for a folder
/// that can't be read.
fn holds_projects(root: &Path) -> Option<bool> {
    let is_project =
        |path: &Path| log_path(path).is_file() && path.file_name() != Some(EXAMPLE.as_ref());
    let inside = |dir: &Path| {
        let entries = std::fs::read_dir(dir)?;
        Ok::<_, std::io::Error>(entries.filter_map(|entry| Some(entry.ok()?.path())))
    };
    match inside(root) {
        Ok(mut entries) => Some(entries.any(|entry| {
            is_project(&entry)
                || inside(&entry).is_ok_and(|mut inner| inner.any(|e| is_project(&e)))
        })),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Some(false),
        Err(_) => None,
    }
}

/// Hidden folder of the projects root holding app state, thumbnails and attachments.
#[must_use]
pub fn library_dir(root: &Path) -> PathBuf {
    root.join(".library")
}

#[must_use]
pub fn card_key_path(root: &Path) -> PathBuf {
    library_dir(root).join(CARD_KEY)
}

#[must_use]
pub fn thumbnails_dir(root: &Path) -> PathBuf {
    library_dir(root).join("thumbnails")
}

/// See [`CONNECTION`].
#[must_use]
pub fn connection_path(root: &Path) -> PathBuf {
    library_dir(root).join(CONNECTION)
}

/// What the window hosting the session of the project `project` holds ([`fs::Store::hold`]).
///
/// It lies outside of the project folder, since Windows moves no folder with an open file.
#[must_use]
pub fn hosting_path(root: &Path, project: uuid::Uuid) -> PathBuf {
    library_dir(root)
        .join("hosting")
        .join(format!("{project}.lock"))
}

/// Notes of the steps each running window builds.
#[must_use]
pub fn building_dir(root: &Path) -> PathBuf {
    library_dir(root).join("building")
}

/// Store of the attachments of every project in the root, named by the hash of their bytes.
#[must_use]
pub fn attachments_dir(root: &Path) -> PathBuf {
    library_dir(root).join("attachments")
}

/// Attachments no saved file names any more, on their way out ([`crate::unused`]).
#[must_use]
pub fn unused_dir(root: &Path) -> PathBuf {
    library_dir(root).join("unused")
}

#[must_use]
pub fn attachment_path(root: &Path, id: project::AttachmentId) -> PathBuf {
    attachments_dir(root).join(id.to_string())
}

/// What modules made of the attachments, each named like the attachment. The app makes them anew
/// when they are gone.
#[must_use]
pub fn reads_dir(root: &Path) -> PathBuf {
    library_dir(root).join("reads")
}

/// Writes `read`, the bytes of [`project::Attachment::keep_read`], beside the attachment `id` with
/// [`fs::Store::write_cached`], so a failure loses them and nothing waits.
pub fn store_read(root: &Path, id: project::AttachmentId, read: &[u8]) {
    fs::store().write_cached(&reads_dir(root).join(id.to_string()), read);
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
    store_deflated(root, id, &project::format::deflate(bytes))
}

/// Like [`store_attachment`], for one a peer sent ([`fs::Store::write_sent_blob`]).
///
/// # Errors
/// Returns the [`std::io::Error`] of the failed write.
pub fn store_sent_attachment(
    root: &Path,
    id: project::AttachmentId,
    bytes: &[u8],
) -> std::io::Result<()> {
    let deflated = project::format::deflate(bytes);
    fs::store().write_sent_blob(&attachment_path(root, id), &deflated)
}

/// Writes the bytes [`project::format::deflate`] made of an attachment to the store.
///
/// # Errors
/// Returns the [`std::io::Error`] of the failed write.
pub fn store_deflated(
    root: &Path,
    id: project::AttachmentId,
    deflated: &[u8],
) -> std::io::Result<()> {
    fs::store().write_blob(&attachment_path(root, id), deflated)
}

/// Whether the attachment `id` is on this device, also when it was set aside as unused.
#[must_use]
pub fn has_attachment(root: &Path, id: project::AttachmentId) -> bool {
    let aside = unused_dir(root).join(id.to_string());
    fs::store().exists(&attachment_path(root, id)) || fs::store().exists(&aside)
}

/// Starts reading the attachment `id` and what [`store_read`] wrote for it, which a later
/// [`fs::Store::take_blobs`] returns, taking the attachment back first when it was set aside as unused.
pub fn request_attachment(root: &Path, id: project::AttachmentId) {
    take_back_unused(root, id);
    let read = reads_dir(root).join(id.to_string());
    fs::store().request_blob(&attachment_path(root, id), &read);
}

/// Reads the deflated bytes of the attachment `id`, taking it back first when it was set aside as
/// unused.
///
/// # Errors
/// Returns the [`std::io::Error`] of the failed read.
#[allow(
    clippy::future_not_send,
    reason = "the browser's stores are bound to its thread"
)]
pub async fn read_attachment(root: &Path, id: project::AttachmentId) -> std::io::Result<Vec<u8>> {
    take_back_unused(root, id);
    fs::store().read_blob(&attachment_path(root, id)).await
}

fn take_back_unused(root: &Path, id: project::AttachmentId) {
    if let Err(e) = crate::unused::take_back(fs::store(), root, id) {
        log::error!("taking back the unused attachment {id} failed: {e}");
    }
}

/// The bytes of an attachment from its deflated form in the store.
///
/// # Errors
/// Returns the [`std::io::Error`] of a damaged stored attachment.
pub fn stored_attachment(stored: &[u8]) -> std::io::Result<Vec<u8>> {
    project::format::inflate(stored)
}

/// Folder of the cached thumbnails of the project folder `project`, at its place in the root.
///
/// A copy of a project and an import keep the ids of its data, so only the folder tells their
/// thumbnails apart.
#[must_use]
pub fn project_thumbnails_dir(root: &Path, project: &Path) -> PathBuf {
    let place = project.strip_prefix(root).unwrap_or(project);
    let mut dir = thumbnails_dir(root);
    dir.extend(
        place
            .components()
            .filter(|part| matches!(part, std::path::Component::Normal(_))),
    );
    dir
}

/// Cached thumbnail of a data on `branch` of the project folder `project`.
#[must_use]
pub fn thumbnail_path(
    root: &Path,
    project: &Path,
    data: project::DataId,
    branch: project::BranchId,
) -> PathBuf {
    project_thumbnails_dir(root, project).join(branch_name(data, branch, "png"))
}

/// Where older versions cached the thumbnail of a data, for every project holding its id.
#[must_use]
pub fn shared_thumbnail_path(root: &Path, data: project::DataId) -> PathBuf {
    thumbnails_dir(root).join(thumbnail_name(data))
}

/// What the cached thumbnail of a data on `branch` of the project folder `project` shows.
#[must_use]
pub fn thumbnail_note_path(
    root: &Path,
    project: &Path,
    data: project::DataId,
    branch: project::BranchId,
) -> PathBuf {
    project_thumbnails_dir(root, project).join(branch_name(data, branch, "json"))
}

/// The name of a file about `data` on `branch`, without the branch on Main.
fn branch_name(data: project::DataId, branch: project::BranchId, extension: &str) -> String {
    if branch == project::BranchId::main() {
        format!("{}.{extension}", data.uuid())
    } else {
        format!("{}-{}.{extension}", data.uuid(), branch.uuid())
    }
}

fn thumbnail_name(data: project::DataId) -> String {
    format!("{}.png", data.uuid())
}

/// Seconds since the epoch.
#[must_use]
pub fn epoch_secs(time: std::time::SystemTime) -> u64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[must_use]
pub fn now_secs() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Whether `name` is non-empty, not hidden, and free of path separators.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\'])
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

#[must_use]
pub fn card_cache_path(project: &Path) -> PathBuf {
    project.join(CARD_CACHE)
}

#[must_use]
pub fn waiting_path(project: &Path) -> PathBuf {
    project.join(WAITING)
}

#[must_use]
pub fn viewer_path(project: &Path) -> PathBuf {
    project.join(VIEWER)
}

#[must_use]
pub fn host_state_path(project: &Path) -> PathBuf {
    project.join(HOST_STATE)
}

#[must_use]
pub fn join_state_path(project: &Path) -> PathBuf {
    project.join(JOIN_STATE)
}

#[must_use]
pub fn given_path(project: &Path) -> PathBuf {
    project.join(GIVEN)
}

#[must_use]
pub fn backups_dir(project: &Path) -> PathBuf {
    project.join(BACKUPS)
}

/// `backups/<date>.log` of the project folder `project`, with a numeric suffix when taken.
#[must_use]
pub fn free_backup_path(project: &Path, date: &str) -> PathBuf {
    let dir = backups_dir(project);
    let mut candidate = dir.join(format!("{date}.log"));
    let mut n = 2;
    while fs::store().exists(&candidate) {
        candidate = dir.join(format!("{date} ({n}).log"));
        n += 1;
    }
    candidate
}

/// The date and time of `secs` since the epoch in UTC, as `2026-12-20` and `01-23`.
#[must_use]
pub fn utc_date_time(secs: u64) -> (String, String) {
    let days = secs / 86_400;
    let minutes = secs % 86_400 / 60;
    // Days to a civil date, after Howard Hinnant's `civil_from_days`.
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (
        format!("{year:04}-{month:02}-{day:02}"),
        format!("{:02}-{:02}", minutes / 60, minutes % 60),
    )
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

/// Checks that `dir` is still a collection, which another window may have moved or replaced.
///
/// # Errors
/// Returns an error if the folder is missing, unreadable or now a project.
pub fn check_collection(root: &Path, dir: &Path) -> std::io::Result<()> {
    if dir == root {
        return Ok(());
    }
    let log = log_path(dir);
    if dir.parent() != Some(root)
        || fs::store()
            .list_whole(dir)?
            .iter()
            .any(|entry| entry.path == log)
    {
        return Err(std::io::ErrorKind::NotADirectory.into());
    }
    Ok(())
}

/// `<dir>/<name>`, with a numeric suffix when taken.
#[must_use]
pub fn free_project_path(dir: &Path, name: &str) -> PathBuf {
    free_folder(&dir.join(name), |path| fs::store().exists(path))
}

/// `path`, with the first numeric suffix that is not `taken`.
pub(crate) fn free_folder(path: &Path, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let mut candidate = path.to_path_buf();
    let mut n = 2;
    while taken(&candidate) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        candidate = path.with_file_name(format!("{name} ({n})"));
        n += 1;
    }
    candidate
}

/// `path` with the numeric suffix after the one it has, `Lamp (3)` for `Lamp (2)`, or the first
/// after that is not `taken`.
#[cfg(target_arch = "wasm32")]
pub(crate) fn next_folder(path: &Path, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let base = unnumbered(&name);
    let suffix = name[base.len()..].trim_matches([' ', '(', ')']);
    let mut n: u64 = suffix.parse().unwrap_or(1);
    loop {
        n = n.saturating_add(1);
        let candidate = path.with_file_name(format!("{base} ({n})"));
        if !taken(&candidate) {
            return candidate;
        }
    }
}

/// The name of a project folder without its numeric suffix.
#[must_use]
pub fn unnumbered(name: &str) -> &str {
    name.strip_suffix(')')
        .and_then(|rest| rest.rsplit_once(" ("))
        .filter(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        .map_or(name, |(base, _)| base)
}

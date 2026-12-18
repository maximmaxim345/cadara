//! The recovery file of a project: the drafts still open in its documents,
//! kept across quitting and closing tabs until Accept (Finish for a sketch)
//! or Cancel ends them.

use crate::workspaces::Kinds;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Undo steps each draft keeps in the recovery file.
pub const KEPT_CHECKPOINTS: usize = 50;

/// Notice in the dialog of a kept draft whose preview was being built when the app last quit unexpectedly.
pub const PREVIEW_HELD: &str =
    "The preview did not finish last time, so it starts off. Change a value to turn it back on.";

/// A draft open in one data of a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptDraft {
    pub document: project::DocumentId,
    pub data: project::DataId,
    /// The module of the data, whose workspace reads `draft`.
    pub module: project::ModuleId,
    pub draft: serde_json::Value,
}

#[derive(Serialize)]
struct BodyRef<'a> {
    modules: project::ModuleVersions,
    drafts: &'a [KeptDraft],
}

#[derive(Deserialize)]
struct Header {
    modules: project::ModuleVersions,
}

#[derive(Deserialize)]
struct Body {
    drafts: Vec<KeptDraft>,
}

/// Error reading a recovery file.
#[derive(Debug, thiserror::Error)]
pub enum ReadRecoveryError {
    #[error("The kept drafts could not be read: {0}.")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Decode(#[from] project::format::DecodeError),
    #[error(transparent)]
    Version(#[from] project::VersionError),
    #[error("The kept drafts are damaged: {0}.")]
    Json(#[from] serde_json::Error),
}

/// The drafts open in `view`, as the workspaces of `kinds` keep them.
///
/// # Errors
/// Returns the [`serde_json::Error`] of a draft that fails to serialize.
pub fn kept_drafts(
    kinds: &Kinds,
    view: &project::ProjectView,
) -> Result<Vec<KeptDraft>, serde_json::Error> {
    let mut kept = Vec::new();
    for document in view.documents() {
        for &data in document.data() {
            let Some(module) = view.module_of(data) else {
                continue;
            };
            if let Some(draft) = kinds.kept_draft(module, view, data)? {
                kept.push(KeptDraft {
                    document: document.id,
                    data,
                    module,
                    draft,
                });
            }
        }
    }
    Ok(kept)
}

/// `drafts` in the saved format.
///
/// # Errors
/// Returns the [`serde_json::Error`] of a draft that fails to serialize.
pub fn encode(
    drafts: &[KeptDraft],
    registry: &project::ModuleRegistry,
) -> Result<Vec<u8>, serde_json::Error> {
    let modules = drafts
        .iter()
        .filter_map(|kept| Some((kept.module, registry.version(kept.module)?)))
        .collect();
    Ok(project::format::encode(&serde_json::to_vec(&BodyRef {
        modules,
        drafts,
    })?))
}

/// The drafts of a recovery file written by [`encode`].
///
/// # Errors
/// Returns [`ReadRecoveryError`] for newer or damaged files.
pub fn decode(
    bytes: &[u8],
    registry: &project::ModuleRegistry,
) -> Result<Vec<KeptDraft>, ReadRecoveryError> {
    let json = project::format::decode(bytes)?;
    let header: Header = serde_json::from_slice(&json)?;
    registry.check_versions(&header.modules)?;
    let mut drafts = serde_json::from_slice::<Body>(&json)?.drafts;
    for kept in &mut drafts {
        if let Some(&from) = header.modules.get(&kept.module) {
            registry.migrate_draft(kept.module, from, &mut kept.draft);
        }
    }
    Ok(drafts)
}

/// Writes the recovery file of the project folder `project`, removing it when no draft is open.
///
/// # Errors
/// Returns [`crate::ui::files::SaveError`] when serializing or writing fails.
pub fn write(
    project: &Path,
    drafts: &[KeptDraft],
    registry: &project::ModuleRegistry,
) -> Result<(), crate::ui::files::SaveError> {
    let path = crate::ui::library::recovery_path(project);
    if drafts.is_empty() {
        if crate::ui::storage::exists(&path) {
            crate::ui::storage::remove_file(&path)?;
        }
        return Ok(());
    }
    crate::ui::storage::write_atomic(&path, &encode(drafts, registry)?)?;
    Ok(())
}

/// The drafts kept in the project folder `project`, none without a recovery file.
///
/// # Errors
/// Returns [`ReadRecoveryError`] for unreadable, newer or damaged files.
pub fn read(
    project: &Path,
    registry: &project::ModuleRegistry,
) -> Result<Vec<KeptDraft>, ReadRecoveryError> {
    let path = crate::ui::library::recovery_path(project);
    if !crate::ui::storage::exists(&path) {
        return Ok(Vec::new());
    }
    decode(&crate::ui::storage::read(&path)?, registry)
}

/// Error reopening the kept drafts.
#[derive(Debug, thiserror::Error)]
pub enum ReopenError {
    #[error(
        "A step dialog kept from last time could not reopen because its document was deleted."
    )]
    DocumentGone,
    #[error("The kept drafts are damaged: {0}.")]
    Damaged(serde_json::Error),
}

/// Reopens `drafts` of the project folder `folder` through the workspaces of `kinds`, holding
/// back the previews of those its marker names, without building any of them.
///
/// # Errors
/// Returns [`ReopenError`] when the data of a draft is gone or a draft is damaged, after reopening the others.
///
/// # Panics
/// Panics when `project` uses a module missing from `registry`.
pub fn reopen(
    folder: &Path,
    project: &mut project::Project,
    registry: &project::ModuleRegistry,
    kinds: &Kinds,
    drafts: Vec<KeptDraft>,
    guards: &mut PreviewGuards,
) -> Result<(), ReopenError> {
    let crashed = read_marker(folder);
    guards.forget_folder(folder);
    if drafts.is_empty() {
        guards.change(folder, |_| true);
        return Ok(());
    }
    let (held, restored) = restore(project, registry, kinds, drafts, &crashed);
    guards.change(folder, |map| {
        for data in held {
            map.insert((folder.to_path_buf(), data), Guard::Held);
        }
        true
    });
    restored
}

fn read_marker(folder: &Path) -> Vec<project::DataId> {
    let path = crate::ui::library::opening_path(folder);
    if !crate::ui::storage::exists(&path) {
        return Vec::new();
    }
    crate::ui::storage::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// The dialog notice of a draft once its hold ended, `notice` without the hold's part.
#[must_use]
pub fn notice_without_hold(notice: Option<&str>) -> Option<String> {
    let notice = notice?;
    match notice.strip_suffix(PREVIEW_HELD) {
        Some(rest) if rest.trim().is_empty() => None,
        Some(rest) => Some(rest.trim_end().to_string()),
        None => Some(notice.to_string()),
    }
}

#[derive(Debug, Clone)]
enum Guard {
    /// Its preview crashed the app and stays off until the draft changes.
    Held,
    /// Its preview is safe once a model newer than this one is drawn.
    Armed(Option<std::sync::Arc<modeling_module::persistent_data::BuiltModel>>),
}

type GuardMap = std::collections::BTreeMap<(std::path::PathBuf, project::DataId), Guard>;

/// Drafts named in the `draft.opening` markers of their project folders,
/// so a crash while previewing them holds that preview back on the next open.
///
/// Clones share their guards, so the drafts of every workspace write one marker.
#[derive(Debug, Default, Clone)]
pub struct PreviewGuards {
    guards: std::sync::Arc<std::sync::Mutex<GuardMap>>,
}

impl PreviewGuards {
    fn lock(&self) -> std::sync::MutexGuard<'_, GuardMap> {
        self.guards
            .lock()
            .expect("no guard update panics while holding the lock")
    }

    /// Applies `update`, then rewrites the marker of `folder` when `update` says it changed it.
    fn change(&self, folder: &Path, update: impl FnOnce(&mut GuardMap) -> bool) {
        let named = {
            let mut guards = self.lock();
            update(&mut guards).then(|| named_in(&guards, folder))
        };
        if let Some(named) = named {
            write_marker(folder, &named);
        }
    }

    #[must_use]
    pub fn is_held(&self, folder: &Path, data: project::DataId) -> bool {
        matches!(
            self.lock().get(&(folder.to_path_buf(), data)),
            Some(Guard::Held)
        )
    }

    #[must_use]
    pub fn is_guarded(&self, folder: &Path, data: project::DataId) -> bool {
        self.lock().contains_key(&(folder.to_path_buf(), data))
    }

    /// Guards the preview of `data` until a model newer than `shown` is drawn, unless it is guarded already.
    pub fn arm(
        &mut self,
        folder: &Path,
        data: project::DataId,
        shown: Option<&std::sync::Arc<modeling_module::persistent_data::BuiltModel>>,
    ) {
        self.change(folder, |guards| {
            let key = (folder.to_path_buf(), data);
            let vacant = !guards.contains_key(&key);
            if vacant {
                guards.insert(key, Guard::Armed(shown.cloned()));
            }
            vacant
        });
    }

    /// Ends the hold of `data`, guarding it until a model newer than `shown` is drawn, `true` when it was held.
    pub fn release(
        &mut self,
        folder: &Path,
        data: project::DataId,
        shown: Option<&std::sync::Arc<modeling_module::persistent_data::BuiltModel>>,
    ) -> bool {
        match self.lock().get_mut(&(folder.to_path_buf(), data)) {
            Some(guard @ Guard::Held) => {
                *guard = Guard::Armed(shown.cloned());
                true
            }
            _ => false,
        }
    }

    /// Ends the guard of `data` once `shown` is newer than when it was armed
    /// and was built with the draft's preview, or without any draft.
    pub fn drawn(
        &mut self,
        folder: &Path,
        data: project::DataId,
        shown: Option<&std::sync::Arc<modeling_module::persistent_data::BuiltModel>>,
        draft_open: bool,
    ) {
        self.change(folder, |guards| {
            let key = (folder.to_path_buf(), data);
            let (Some(Guard::Armed(armed)), Some(shown)) = (guards.get(&key), shown) else {
                return false;
            };
            let newer = armed
                .as_ref()
                .is_none_or(|armed| !std::sync::Arc::ptr_eq(armed, shown));
            let ended = newer && (shown.preview.is_some() || !draft_open);
            if ended {
                guards.remove(&key);
            }
            ended
        });
    }

    /// Drops the guard of `data` unless it is held, since a draft no longer shown is not being built.
    pub fn disarm(&mut self, folder: &Path, data: project::DataId) {
        self.change(folder, |guards| {
            let key = (folder.to_path_buf(), data);
            let armed = matches!(guards.get(&key), Some(Guard::Armed(_)));
            if armed {
                guards.remove(&key);
            }
            armed
        });
    }

    /// Drops the guard of `data`, whose draft or document is gone.
    pub fn forget(&mut self, folder: &Path, data: project::DataId) {
        self.change(folder, |guards| {
            guards.remove(&(folder.to_path_buf(), data)).is_some()
        });
    }

    /// Drops every guard of the project folder `folder`, leaving its marker as is.
    pub fn forget_folder(&mut self, folder: &Path) {
        self.lock().retain(|(f, _), _| f != folder);
    }

    /// Follows the project folder `from` that moved to `to` with its marker.
    pub fn rename(&mut self, from: &Path, to: &Path) {
        let mut guards = self.lock();
        *guards = std::mem::take(&mut *guards)
            .into_iter()
            .map(|((folder, data), guard)| {
                let folder = if folder == from {
                    to.to_path_buf()
                } else {
                    folder
                };
                ((folder, data), guard)
            })
            .collect();
    }
}

/// The drafts of `folder` that `guards` names.
fn named_in(guards: &GuardMap, folder: &Path) -> Vec<project::DataId> {
    guards
        .keys()
        .filter(|(f, _)| f == folder)
        .map(|(_, data)| *data)
        .collect()
}

/// Writes the marker of `folder` naming `named`, removing it when there is none.
fn write_marker(folder: &Path, named: &[project::DataId]) {
    let path = crate::ui::library::opening_path(folder);
    let written = if named.is_empty() {
        if crate::ui::storage::exists(&path) {
            crate::ui::storage::remove_file(&path)
        } else {
            Ok(())
        }
    } else {
        serde_json::to_vec(named)
            .map_err(std::io::Error::other)
            .and_then(|bytes| crate::ui::storage::write_atomic(&path, &bytes))
    };
    if let Err(e) = written {
        log::error!("writing the draft opening marker failed: {e}");
    }
}

/// Reopens `drafts` in the session of `project` through their workspaces, with the previews of `crashed` off, returning those.
fn restore(
    project: &mut project::Project,
    registry: &project::ModuleRegistry,
    kinds: &Kinds,
    drafts: Vec<KeptDraft>,
    crashed: &[project::DataId],
) -> (Vec<project::DataId>, Result<(), ReopenError>) {
    let view = project
        .create_view(registry)
        .expect("modules of a loaded project are registered");
    let mut cb = project::ChangeBuilder::from(&view);
    let mut failed = None;
    let mut held = Vec::new();
    for kept in drafts {
        if view.module_of(kept.data).is_none() {
            failed.get_or_insert(ReopenError::DocumentGone);
            continue;
        }
        let was_crashed = crashed.contains(&kept.data);
        if was_crashed {
            held.push(kept.data);
        }
        let restored = kinds.restore_draft(
            kept.module,
            &view,
            kept.data,
            kept.draft,
            was_crashed,
            &mut cb,
        );
        match restored {
            Ok(()) => {}
            Err(workspace::RestoreError::Gone) => {
                failed.get_or_insert(ReopenError::DocumentGone);
            }
            Err(workspace::RestoreError::Damaged(e)) => failed = Some(ReopenError::Damaged(e)),
        }
    }
    project
        .apply_changes(cb, registry)
        .expect("session changes planned against the current view apply");
    (held, failed.map_or(Ok(()), Err))
}

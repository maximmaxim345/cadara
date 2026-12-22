//! The recovery file of a project: the drafts still open in its documents,
//! kept across quitting and closing tabs until Accept (Finish for a sketch)
//! or Cancel ends them.

use crate::kinds::Kinds;
use std::path::Path;
use storage::recovery::KeptDraft;

/// Notice in the dialog of a kept draft whose preview was being built when the app last quit unexpectedly.
pub const PREVIEW_HELD: &str =
    "The preview did not finish last time, so it starts off. Change a value to turn it back on.";

/// The drafts open in `view` of `branch`, as the workspaces of `kinds` keep them.
///
/// # Errors
/// Returns the [`serde_json::Error`] of a draft that fails to serialize.
pub fn kept_drafts(
    kinds: &Kinds,
    view: &project::ProjectView,
    branch: project::BranchId,
) -> Result<Vec<KeptDraft>, serde_json::Error> {
    let mut kept = Vec::new();
    for document in view.documents() {
        for &data in document.data() {
            let Some(module) = view.module_of(data) else {
                continue;
            };
            if let Some(draft) = kinds.kept_draft(module, view, data)? {
                kept.push(KeptDraft {
                    branch,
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
    let path = storage::layout::opening_path(folder);
    if !storage::fs::store().exists(&path) {
        return Vec::new();
    }
    storage::fs::store()
        .read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<Marked>>(&bytes).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|marked| match marked {
            Marked::OnBranch(_, data) | Marked::OnMain(data) => data,
        })
        .collect()
}

/// A draft named in `draft.opening`: a `[branch, data]` pair, or a bare data id on Main as
/// format version 1 wrote it.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum Marked {
    OnBranch(project::BranchId, project::DataId),
    OnMain(project::DataId),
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
    let path = storage::layout::opening_path(folder);
    let written = if named.is_empty() {
        if storage::fs::store().exists(&path) {
            storage::fs::store().remove_file(&path)
        } else {
            Ok(())
        }
    } else {
        // The app opens only Main until it shows branches.
        let named: Vec<_> = named
            .iter()
            .map(|&data| Marked::OnBranch(project::BranchId::main(), data))
            .collect();
        serde_json::to_vec(&named)
            .map_err(std::io::Error::other)
            .and_then(|bytes| storage::fs::store().write_atomic(&path, &bytes))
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

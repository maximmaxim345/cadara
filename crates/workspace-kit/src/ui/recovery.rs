//! The recovery file of a project: the drafts still open in its documents,
//! kept across quitting and closing tabs until Accept (Finish for a sketch)
//! or Cancel ends them.

use crate::kinds::Kinds;
use std::path::Path;
use storage::recovery::{KeptDraft, OpenDraft};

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
) -> Result<Vec<OpenDraft>, serde_json::Error> {
    let mut kept = Vec::new();
    for document in view.documents() {
        for &data in document.data() {
            let Some(module) = view.module_of(data) else {
                continue;
            };
            if let Some(draft) = kinds.kept_draft(module, view, data)? {
                kept.push(OpenDraft {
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
#[error("{reason}")]
pub struct ReopenError {
    pub reason: ReopenFailure,
    /// The branch and data of every draft that did not reopen.
    pub dropped: Vec<(project::BranchId, project::DataId)>,
}

/// Why a kept draft did not reopen.
#[derive(Debug, thiserror::Error)]
pub enum ReopenFailure {
    #[error(
        "A step dialog kept from last time could not reopen because its document was deleted."
    )]
    DocumentGone,
    #[error("A step dialog kept from last time could not reopen because its branch was deleted.")]
    BranchGone,
    #[error("The kept drafts are damaged: {0}.")]
    Damaged(serde_json::Error),
}

/// Reopens `drafts` of the project folder `folder` through the workspaces of `kinds`, holding
/// back the previews of those its marker names, without building any of them.
///
/// The drafts of the open branch go into its session, those of another branch into that
/// branch's parked session data, and `project` stays on the branch it had open.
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
    guards.open_branch(folder, project.current_branch());
    if drafts.is_empty() {
        guards.change(folder, |_| true);
        return Ok(());
    }
    let open = project.current_branch();
    let mut by_branch = std::collections::BTreeMap::<_, Vec<_>>::new();
    for kept in drafts {
        by_branch.entry(kept.branch).or_default().push(kept);
    }
    let mut held = Vec::new();
    let mut dropped = Vec::new();
    let mut reasons = Vec::new();
    let listed = project
        .branches(registry)
        .expect("modules of a loaded project are registered");
    for (branch, drafts) in by_branch {
        if !listed.iter().any(|b| b.id == branch) {
            for kept in drafts {
                dropped.push((branch, kept.data));
                reasons.push(ReopenFailure::BranchGone);
            }
            continue;
        }
        project.switch_branch(branch);
        let (branch_held, failed) = restore(project, registry, kinds, drafts, &crashed);
        held.extend(branch_held.into_iter().map(|data| (branch, data)));
        for (data, reason) in failed {
            dropped.push((branch, data));
            reasons.push(reason);
        }
    }
    project.switch_branch(open);
    guards.change(folder, |state| {
        for (branch, data) in held {
            state
                .map
                .insert((folder.to_path_buf(), branch, data), Guard::Held);
        }
        true
    });
    if reasons.is_empty() {
        return Ok(());
    }
    let told = reasons
        .iter()
        .rposition(|reason| matches!(reason, ReopenFailure::Damaged(_)))
        .unwrap_or(0);
    Err(ReopenError {
        reason: reasons.swap_remove(told),
        dropped,
    })
}

fn read_marker(folder: &Path) -> Vec<(project::BranchId, project::DataId)> {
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
            Marked::OnBranch(branch, data) => (branch, data),
            Marked::OnMain(data) => (project::BranchId::main(), data),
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

type GuardMap =
    std::collections::BTreeMap<(std::path::PathBuf, project::BranchId, project::DataId), Guard>;

#[derive(Debug, Default)]
struct GuardState {
    map: GuardMap,
    /// The branch open in each project folder, Main when it has none.
    open: std::collections::BTreeMap<std::path::PathBuf, project::BranchId>,
}

impl GuardState {
    /// The key of `data` on the branch open in `folder`.
    fn key(
        &self,
        folder: &Path,
        data: project::DataId,
    ) -> (std::path::PathBuf, project::BranchId, project::DataId) {
        let branch = self
            .open
            .get(folder)
            .copied()
            .unwrap_or(project::BranchId::main());
        (folder.to_path_buf(), branch, data)
    }
}

/// Drafts named in the `draft.opening` markers of their project folders,
/// so a crash while previewing them holds that preview back on the next open.
///
/// A guard belongs to the branch its draft was made on: the calls below take the branch open in
/// the folder, which [`PreviewGuards::open_branch`] sets.
///
/// Clones share their guards, so the drafts of every workspace write one marker.
#[derive(Debug, Default, Clone)]
pub struct PreviewGuards {
    guards: std::sync::Arc<std::sync::Mutex<GuardState>>,
}

impl PreviewGuards {
    fn lock(&self) -> std::sync::MutexGuard<'_, GuardState> {
        self.guards
            .lock()
            .expect("no guard update panics while holding the lock")
    }

    /// Applies `update`, then rewrites the marker of `folder` when `update` says it changed it.
    fn change(&self, folder: &Path, update: impl FnOnce(&mut GuardState) -> bool) {
        let named = {
            let mut guards = self.lock();
            update(&mut guards).then(|| named_in(&guards.map, folder))
        };
        if let Some(named) = named {
            write_marker(folder, &named);
        }
    }

    /// Notes that `folder` shows `branch` now. The guards of the branch it left stay and name
    /// their drafts in the marker until those end.
    pub fn open_branch(&mut self, folder: &Path, branch: project::BranchId) {
        self.lock().open.insert(folder.to_path_buf(), branch);
    }

    /// Forgets the guards of `folder` on the branches `keep` refuses, after they were deleted.
    pub fn keep_branches(&mut self, folder: &Path, keep: impl Fn(project::BranchId) -> bool) {
        self.change(folder, |state| {
            let before = state.map.len();
            state
                .map
                .retain(|(f, branch, _), _| f != folder || keep(*branch));
            state.map.len() != before
        });
    }

    #[must_use]
    pub fn is_held(&self, folder: &Path, data: project::DataId) -> bool {
        let guards = self.lock();
        matches!(guards.map.get(&guards.key(folder, data)), Some(Guard::Held))
    }

    #[must_use]
    pub fn is_guarded(&self, folder: &Path, data: project::DataId) -> bool {
        let guards = self.lock();
        guards.map.contains_key(&guards.key(folder, data))
    }

    /// Guards the preview of `data` until a model newer than `shown` is drawn, unless it is guarded already.
    pub fn arm(
        &mut self,
        folder: &Path,
        data: project::DataId,
        shown: Option<&std::sync::Arc<modeling_module::persistent_data::BuiltModel>>,
    ) {
        self.change(folder, |guards| {
            let key = guards.key(folder, data);
            let vacant = !guards.map.contains_key(&key);
            if vacant {
                guards.map.insert(key, Guard::Armed(shown.cloned()));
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
        let mut guards = self.lock();
        let key = guards.key(folder, data);
        match guards.map.get_mut(&key) {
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
            let key = guards.key(folder, data);
            let (Some(Guard::Armed(armed)), Some(shown)) = (guards.map.get(&key), shown) else {
                return false;
            };
            let newer = armed
                .as_ref()
                .is_none_or(|armed| !std::sync::Arc::ptr_eq(armed, shown));
            let ended = newer && (shown.preview.is_some() || !draft_open);
            if ended {
                guards.map.remove(&key);
            }
            ended
        });
    }

    /// Drops the guard of `data` unless it is held, since a draft no longer shown is not being built.
    pub fn disarm(&mut self, folder: &Path, data: project::DataId) {
        self.change(folder, |guards| {
            let key = guards.key(folder, data);
            let armed = matches!(guards.map.get(&key), Some(Guard::Armed(_)));
            if armed {
                guards.map.remove(&key);
            }
            armed
        });
    }

    /// Drops the guard of `data`, whose draft or document is gone.
    pub fn forget(&mut self, folder: &Path, data: project::DataId) {
        self.change(folder, |guards| {
            let key = guards.key(folder, data);
            guards.map.remove(&key).is_some()
        });
    }

    /// Drops every guard of the project folder `folder`, leaving its marker as is.
    pub fn forget_folder(&mut self, folder: &Path) {
        let mut guards = self.lock();
        guards.map.retain(|(f, _, _), _| f != folder);
        guards.open.remove(folder);
    }

    /// Follows the project folder `from` that moved to `to` with its marker.
    pub fn rename(&mut self, from: &Path, to: &Path) {
        let moved = |folder: std::path::PathBuf| {
            if folder == from {
                to.to_path_buf()
            } else {
                folder
            }
        };
        let mut guards = self.lock();
        guards.map = std::mem::take(&mut guards.map)
            .into_iter()
            .map(|((folder, branch, data), guard)| ((moved(folder), branch, data), guard))
            .collect();
        guards.open = std::mem::take(&mut guards.open)
            .into_iter()
            .map(|(folder, branch)| (moved(folder), branch))
            .collect();
    }
}

/// The drafts of `folder` that `guards` names.
fn named_in(guards: &GuardMap, folder: &Path) -> Vec<(project::BranchId, project::DataId)> {
    guards
        .keys()
        .filter(|(f, _, _)| f == folder)
        .map(|(_, branch, data)| (*branch, *data))
        .collect()
}

/// Writes the marker of `folder` naming `named`, removing it when there is none.
fn write_marker(folder: &Path, named: &[(project::BranchId, project::DataId)]) {
    let path = storage::layout::opening_path(folder);
    let written = if named.is_empty() {
        if storage::fs::store().exists(&path) {
            storage::fs::store().remove_file(&path)
        } else {
            Ok(())
        }
    } else {
        let named: Vec<_> = named
            .iter()
            .map(|&(branch, data)| Marked::OnBranch(branch, data))
            .collect();
        serde_json::to_vec(&named)
            .map_err(std::io::Error::other)
            .and_then(|bytes| storage::fs::store().write_atomic(&path, &bytes))
    };
    if let Err(e) = written {
        log::error!("writing the draft opening marker failed: {e}");
    }
}

/// Reopens `drafts`, made on the open branch, in the session of `project` through their
/// workspaces, with the previews of `crashed` off, returning those and why any did not reopen.
fn restore(
    project: &mut project::Project,
    registry: &project::ModuleRegistry,
    kinds: &Kinds,
    drafts: Vec<KeptDraft>,
    crashed: &[(project::BranchId, project::DataId)],
) -> (Vec<project::DataId>, Vec<(project::DataId, ReopenFailure)>) {
    let view = project
        .create_view(registry)
        .expect("modules of a loaded project are registered");
    let mut cb = project::ChangeBuilder::from(&view);
    let mut failed = Vec::new();
    let mut held = Vec::new();
    for kept in drafts {
        if view.module_of(kept.data).is_none() {
            failed.push((kept.data, ReopenFailure::DocumentGone));
            continue;
        }
        let was_crashed = crashed.contains(&(kept.branch, kept.data));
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
                failed.push((kept.data, ReopenFailure::DocumentGone));
            }
            Err(workspace::RestoreError::Damaged(e)) => {
                failed.push((kept.data, ReopenFailure::Damaged(e)));
            }
        }
    }
    project
        .apply_changes(cb, registry)
        .expect("session changes planned against the current view apply");
    (held, failed)
}

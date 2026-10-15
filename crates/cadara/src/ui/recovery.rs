//! The recovery file of a project: the drafts still open in its documents,
//! kept across quitting and closing tabs until Finish or Cancel ends them.

use modeling_module::operation::ModelingOperation;
use modeling_module::session_data::{Draft, SessionChange};
use modeling_module::ModelingModule;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Undo steps each draft keeps in the recovery file.
pub const KEPT_CHECKPOINTS: usize = 50;

/// Notice in the dialog of a kept draft whose edited step was deleted.
const STEP_GONE: &str =
    "The step this dialog edited was deleted since. Finish adds it again as a new step.";

/// Notice in the dialog of a kept draft whose preview was being built when the app last quit unexpectedly.
pub const PREVIEW_HELD: &str =
    "The preview stopped CADara last time, so it started off. Changing a value turns it back on.";

/// A draft open in one document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptDraft {
    pub document: project::DocumentId,
    pub data: project::DataId,
    pub draft: Draft,
    /// The draft's sketch was being edited in sketch mode.
    pub sketching: bool,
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

/// The drafts open in `view`, with their undo steps capped to [`KEPT_CHECKPOINTS`].
#[must_use]
pub fn kept_drafts(view: &project::ProjectView) -> Vec<KeptDraft> {
    let mut kept = Vec::new();
    for document in view.documents() {
        for data in document.open_data_by_type::<ModelingModule>() {
            let Some(draft) = &data.session_data.draft else {
                continue;
            };
            let mut draft = draft.clone();
            for steps in [&mut draft.history, &mut draft.redo] {
                steps.drain(..steps.len().saturating_sub(KEPT_CHECKPOINTS));
            }
            kept.push(KeptDraft {
                document: document.id,
                data: data.id,
                sketching: data.session_data.active_sketch == Some(draft.step.id),
                draft,
            });
        }
    }
    kept
}

/// `drafts` in the saved format.
///
/// # Errors
/// Returns the [`serde_json::Error`] of a draft that fails to serialize.
pub fn encode(
    drafts: &[KeptDraft],
    registry: &project::ModuleRegistry,
) -> Result<Vec<u8>, serde_json::Error> {
    let module = project::ModuleId::from_module::<ModelingModule>();
    let modules = registry
        .version(module)
        .map(|version| (module, version))
        .into_iter()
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
    Ok(serde_json::from_slice::<Body>(&json)?.drafts)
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

/// Error reopening a kept draft.
#[derive(Debug, thiserror::Error)]
#[error("A kept step dialog could not be reopened, its document was deleted.")]
pub struct DocumentGone;

/// Reopens `drafts` of the project folder `folder`, holding back the
/// previews of those its marker names, without building any of them.
///
/// # Errors
/// Returns [`DocumentGone`] when the data of a draft is gone, after reopening the others.
///
/// # Panics
/// Panics when `project` uses a module missing from `registry`.
pub fn reopen(
    folder: &Path,
    project: &mut project::Project,
    registry: &project::ModuleRegistry,
    drafts: Vec<KeptDraft>,
    guards: &mut PreviewGuards,
) -> Result<(), DocumentGone> {
    let crashed = read_marker(folder);
    guards.forget_folder(folder);
    if drafts.is_empty() {
        guards.write(folder);
        return Ok(());
    }
    let (held, restored) = restore(project, registry, drafts, &crashed);
    for data in held {
        guards
            .guards
            .insert((folder.to_path_buf(), data), Guard::Held);
    }
    guards.write(folder);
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

/// Drafts named in the `draft.opening` markers of their project folders,
/// so a crash while previewing them holds that preview back on the next open.
#[derive(Debug, Default)]
pub struct PreviewGuards {
    guards: std::collections::BTreeMap<(std::path::PathBuf, project::DataId), Guard>,
}

impl PreviewGuards {
    #[must_use]
    pub fn is_held(&self, folder: &Path, data: project::DataId) -> bool {
        matches!(
            self.guards.get(&(folder.to_path_buf(), data)),
            Some(Guard::Held)
        )
    }

    #[must_use]
    pub fn is_guarded(&self, folder: &Path, data: project::DataId) -> bool {
        self.guards.contains_key(&(folder.to_path_buf(), data))
    }

    /// Guards the preview of `data` until a model newer than `shown` is drawn, unless it is guarded already.
    pub fn arm(
        &mut self,
        folder: &Path,
        data: project::DataId,
        shown: Option<&std::sync::Arc<modeling_module::persistent_data::BuiltModel>>,
    ) {
        let key = (folder.to_path_buf(), data);
        if let std::collections::btree_map::Entry::Vacant(entry) = self.guards.entry(key) {
            entry.insert(Guard::Armed(shown.cloned()));
            self.write(folder);
        }
    }

    /// Ends the hold of `data`, guarding it until a model newer than `shown` is drawn, `true` when it was held.
    pub fn release(
        &mut self,
        folder: &Path,
        data: project::DataId,
        shown: Option<&std::sync::Arc<modeling_module::persistent_data::BuiltModel>>,
    ) -> bool {
        match self.guards.get_mut(&(folder.to_path_buf(), data)) {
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
        let key = (folder.to_path_buf(), data);
        let Some(Guard::Armed(armed)) = self.guards.get(&key) else {
            return;
        };
        let Some(shown) = shown else {
            return;
        };
        let newer = armed
            .as_ref()
            .is_none_or(|armed| !std::sync::Arc::ptr_eq(armed, shown));
        if newer && (shown.preview.is_some() || !draft_open) {
            self.guards.remove(&key);
            self.write(folder);
        }
    }

    /// Drops the guard of `data` unless it is held, since a draft no longer shown is not being built.
    pub fn disarm(&mut self, folder: &Path, data: project::DataId) {
        let key = (folder.to_path_buf(), data);
        if matches!(self.guards.get(&key), Some(Guard::Armed(_))) {
            self.guards.remove(&key);
            self.write(folder);
        }
    }

    /// Drops the guard of `data`, whose draft or document is gone.
    pub fn forget(&mut self, folder: &Path, data: project::DataId) {
        if self.guards.remove(&(folder.to_path_buf(), data)).is_some() {
            self.write(folder);
        }
    }

    /// Drops every guard of the project folder `folder`, leaving its marker as is.
    pub fn forget_folder(&mut self, folder: &Path) {
        self.guards.retain(|(f, _), _| f != folder);
    }

    /// Follows the project folder `from` that moved to `to` with its marker.
    pub fn rename(&mut self, from: &Path, to: &Path) {
        self.guards = std::mem::take(&mut self.guards)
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

    /// Writes the marker of `folder` naming its guarded drafts, removing it when there is none.
    fn write(&self, folder: &Path) {
        let path = crate::ui::library::opening_path(folder);
        let named: Vec<project::DataId> = self
            .guards
            .keys()
            .filter(|(f, _)| f == folder)
            .map(|(_, data)| *data)
            .collect();
        let written = if named.is_empty() {
            if crate::ui::storage::exists(&path) {
                crate::ui::storage::remove_file(&path)
            } else {
                Ok(())
            }
        } else {
            serde_json::to_vec(&named)
                .map_err(std::io::Error::other)
                .and_then(|bytes| crate::ui::storage::write_atomic(&path, &bytes))
        };
        if let Err(e) = written {
            log::error!("writing the draft opening marker failed: {e}");
        }
    }
}

/// Reopens `drafts` in the session of `project` rebased onto its steps, with the previews of `crashed` off, returning those.
fn restore(
    project: &mut project::Project,
    registry: &project::ModuleRegistry,
    drafts: Vec<KeptDraft>,
    crashed: &[project::DataId],
) -> (Vec<project::DataId>, Result<(), DocumentGone>) {
    let view = project
        .create_view(registry)
        .expect("modules of a loaded project are registered");
    let mut cb = project::ChangeBuilder::from(&view);
    let mut gone = false;
    let mut held = Vec::new();
    for kept in drafts {
        let Some(data) = view.open_data_by_id::<ModelingModule>(kept.data) else {
            gone = true;
            continue;
        };
        let was_crashed = crashed.contains(&kept.data);
        if was_crashed {
            held.push(kept.data);
        }
        let (mut draft, fits) = kept.draft.rebased(data.persistent.steps());
        draft.preview = !was_crashed;
        let sketch =
            matches!(draft.step.operation, ModelingOperation::Sketch(_)).then_some(draft.step.id);
        data.apply_session(SessionChange::OpenDraft(draft), &mut cb);
        let notice = match (fits, was_crashed) {
            (true, false) => None,
            (false, false) => Some(STEP_GONE.to_string()),
            (true, true) => Some(PREVIEW_HELD.to_string()),
            (false, true) => Some(format!("{STEP_GONE} {PREVIEW_HELD}")),
        };
        if notice.is_some() {
            data.apply_session(SessionChange::NoteDraft(notice), &mut cb);
        }
        if let Some(id) = sketch.filter(|_| kept.sketching && !was_crashed) {
            data.apply_session(SessionChange::EnterSketch(id), &mut cb);
        }
    }
    project
        .apply_changes(cb, registry)
        .expect("session changes planned against the current view apply");
    (held, if gone { Err(DocumentGone) } else { Ok(()) })
}

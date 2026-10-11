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

/// Reopens `drafts` in the session of `project`, rebased onto its steps as they are now.
///
/// # Errors
/// Returns [`DocumentGone`] when the data of a draft is gone, after reopening the others.
///
/// # Panics
/// Panics when `project` uses a module missing from `registry`.
pub fn restore(
    project: &mut project::Project,
    registry: &project::ModuleRegistry,
    drafts: Vec<KeptDraft>,
) -> Result<(), DocumentGone> {
    let view = project
        .create_view(registry)
        .expect("modules of a loaded project are registered");
    let mut cb = project::ChangeBuilder::from(&view);
    let mut gone = false;
    for kept in drafts {
        let Some(data) = view.open_data_by_id::<ModelingModule>(kept.data) else {
            gone = true;
            continue;
        };
        let (draft, fits) = kept.draft.rebased(data.persistent.steps());
        let sketch =
            matches!(draft.step.operation, ModelingOperation::Sketch(_)).then_some(draft.step.id);
        data.apply_session(SessionChange::OpenDraft(draft), &mut cb);
        if !fits {
            data.apply_session(SessionChange::NoteDraft(STEP_GONE.into()), &mut cb);
        }
        if let Some(id) = sketch.filter(|_| kept.sketching) {
            data.apply_session(SessionChange::EnterSketch(id), &mut cb);
        }
    }
    project
        .apply_changes(cb, registry)
        .expect("session changes planned against the current view apply");
    if gone {
        Err(DocumentGone)
    } else {
        Ok(())
    }
}

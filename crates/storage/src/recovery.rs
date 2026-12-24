//! The recovery file of a project folder: the drafts still open in its
//! documents, in the saved format of `project.log`.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Undo steps each draft keeps in the recovery file.
pub const KEPT_CHECKPOINTS: usize = 50;

/// A draft open in one data of a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptDraft {
    /// The branch the draft was made on, Main in a recovery file of format version 1.
    #[serde(default = "project::BranchId::main")]
    pub branch: project::BranchId,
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

/// Replaces the recovery file of the project folder `project` with `file`, or removes it when
/// `empty`, as no draft is open.
pub(crate) fn replace(project: &Path, file: &[u8], empty: bool) -> std::io::Result<()> {
    let path = crate::layout::recovery_path(project);
    if !empty {
        return crate::fs::store().write_atomic(&path, file);
    }
    if crate::fs::store().exists(&path) {
        crate::fs::store().remove_file(&path)?;
    }
    Ok(())
}

/// Writes the recovery file of the project folder `project`, removing it when no draft is open.
///
/// # Errors
/// Returns [`crate::files::SaveError`] when serializing or writing fails.
pub fn write(
    project: &Path,
    drafts: &[KeptDraft],
    registry: &project::ModuleRegistry,
) -> Result<(), crate::files::SaveError> {
    replace(project, &encode(drafts, registry)?, drafts.is_empty())?;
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
    let path = crate::layout::recovery_path(project);
    if !crate::fs::store().exists(&path) {
        return Ok(Vec::new());
    }
    decode(&crate::fs::store().read(&path)?, registry)
}

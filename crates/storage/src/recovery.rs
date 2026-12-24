//! The recovery file of a project folder: the drafts still open in its
//! documents, in the saved format of `project.log`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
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

/// A [`KeptDraft`] to write, its draft in the text [`crate::sorted_json`] makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenDraft {
    pub branch: project::BranchId,
    pub document: project::DocumentId,
    pub data: project::DataId,
    pub module: project::ModuleId,
    pub draft: String,
}

impl From<&KeptDraft> for OpenDraft {
    fn from(kept: &KeptDraft) -> Self {
        Self {
            branch: kept.branch,
            document: kept.document,
            data: kept.data,
            module: kept.module,
            draft: kept.draft.to_string(),
        }
    }
}

/// The fields of a [`KeptDraft`] before its draft.
#[derive(Serialize)]
struct Place {
    branch: project::BranchId,
    document: project::DocumentId,
    data: project::DataId,
    module: project::ModuleId,
}

/// Which drafts a recovery file holds, by the hash of its JSON body, `None` for no file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DraftsMark(Option<crate::fs::Revision>);

/// A draft by its place.
type Key = (project::BranchId, project::DataId);

const fn key(draft: &OpenDraft) -> Key {
    (draft.branch, draft.data)
}

fn holds(drafts: &[OpenDraft], own: Key) -> bool {
    drafts.iter().any(|draft| key(draft) == own)
}

/// Which drafts of a recovery file a window answers for.
#[derive(Debug, Clone, Default)]
pub struct DraftsShare {
    /// The drafts of the recovery file this window wrote or ended, which it may take out of it.
    /// It leaves the others, since another window may have them open.
    own: BTreeSet<Key>,
    /// The drafts read from the recovery file and not ended here since. Showing one changes it,
    /// so it can be in `own` too.
    read: BTreeSet<Key>,
}

impl DraftsShare {
    /// Notes that the drafts `kept` were read from the recovery file, which loses those `dropped`.
    pub(crate) fn note_read(&mut self, kept: &[OpenDraft], dropped: &[Key]) {
        self.own.extend(dropped);
        self.read = kept.iter().map(key).collect();
    }

    /// Leaves the drafts read of the branches `keep` refuses to the windows that have them open.
    pub(crate) fn keep_on(&mut self, keep: impl Fn(project::BranchId) -> bool) {
        let (read, left) = std::mem::take(&mut self.read)
            .into_iter()
            .partition(|(branch, _)| keep(*branch));
        self.read = read;
        self.own = self.own.difference(&left).copied().collect();
    }

    /// Notes what this window changed and ended since it had the drafts `before`.
    pub(crate) fn note_changes(&mut self, before: &[OpenDraft], kept: &[OpenDraft]) {
        self.own
            .extend(kept.iter().filter(|d| !before.contains(d)).map(key));
        for ended in before.iter().map(key).filter(|k| !holds(kept, *k)) {
            self.own.insert(ended);
            self.read.remove(&ended);
        }
    }

    /// Writes `kept` to the recovery file of the project folder `project`, beside the drafts in
    /// it that this window neither wrote nor ended.
    pub(crate) fn write(
        &mut self,
        project: &Path,
        kept: &[OpenDraft],
        registry: &project::ModuleRegistry,
    ) -> Result<(), crate::files::SaveError> {
        let stored: Vec<OpenDraft> = read(project, registry)
            .unwrap_or_default()
            .iter()
            .map(Into::into)
            .collect();
        self.own
            .extend(kept.iter().map(key).filter(|k| !holds(&stored, *k)));
        let written: Vec<_> = kept
            .iter()
            .filter(|d| self.own.contains(&key(d)))
            .chain(stored.iter().filter(|d| !self.own.contains(&key(d))))
            .cloned()
            .collect();
        write(project, &written, registry)?;
        self.own.retain(|own| holds(kept, *own));
        Ok(())
    }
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

/// The JSON body of a recovery file holding `drafts`, `None` when there are none, with its mark.
pub(crate) fn body(
    drafts: &[OpenDraft],
    registry: &project::ModuleRegistry,
) -> Result<(Option<Vec<u8>>, DraftsMark), serde_json::Error> {
    if drafts.is_empty() {
        return Ok((None, DraftsMark::default()));
    }
    let json = json(drafts, registry)?;
    let mark = DraftsMark(Some(crate::fs::Revision::of(&json)));
    Ok((Some(json), mark))
}

fn json(
    drafts: &[OpenDraft],
    registry: &project::ModuleRegistry,
) -> Result<Vec<u8>, serde_json::Error> {
    let modules: project::ModuleVersions = drafts
        .iter()
        .filter_map(|open| Some((open.module, registry.version(open.module)?)))
        .collect();
    let mut json = br#"{"modules":"#.to_vec();
    json.reserve(drafts.iter().map(|open| open.draft.len() + 256).sum());
    serde_json::to_writer(&mut json, &modules)?;
    json.extend_from_slice(br#","drafts":["#);
    for (i, open) in drafts.iter().enumerate() {
        if i > 0 {
            json.push(b',');
        }
        serde_json::to_writer(
            &mut json,
            &Place {
                branch: open.branch,
                document: open.document,
                data: open.data,
                module: open.module,
            },
        )?;
        json.pop();
        json.extend_from_slice(br#","draft":"#);
        json.extend_from_slice(open.draft.as_bytes());
        json.push(b'}');
    }
    json.extend_from_slice(b"]}");
    Ok(json)
}

/// `drafts` in the saved format.
///
/// # Errors
/// Returns the [`serde_json::Error`] of a draft that fails to serialize.
pub fn encode(
    drafts: &[OpenDraft],
    registry: &project::ModuleRegistry,
) -> Result<Vec<u8>, serde_json::Error> {
    Ok(project::format::encode(&json(drafts, registry)?))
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

/// Replaces the recovery file of the project folder `project` with one of this [`body`], or
/// removes it without one.
pub(crate) fn replace(project: &Path, body: Option<&[u8]>) -> std::io::Result<()> {
    let path = crate::layout::recovery_path(project);
    if let Some(body) = body {
        return crate::fs::store().write_atomic(&path, &project::format::encode(body));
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
    drafts: &[OpenDraft],
    registry: &project::ModuleRegistry,
) -> Result<(), crate::files::SaveError> {
    replace(project, body(drafts, registry)?.0.as_deref())?;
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

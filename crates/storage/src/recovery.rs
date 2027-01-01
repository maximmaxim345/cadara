//! The recovery file of a project folder: the drafts still open in its
//! documents, in the saved format of `project.log`.

use crate::fs::{Revision, Rewritten};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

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
    #[error("The kept drafts are damaged: their data is nested too deeply.")]
    TooDeep(#[from] project::deep::TooDeep),
}

/// The JSON body of a recovery file holding `drafts`.
fn json(
    drafts: &[&OpenDraft],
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
    Ok(project::deep::unfold(json))
}

/// `drafts` in the saved format.
///
/// # Errors
/// Returns the [`serde_json::Error`] of a draft that fails to serialize.
pub fn encode(
    drafts: &[OpenDraft],
    registry: &project::ModuleRegistry,
) -> Result<Vec<u8>, serde_json::Error> {
    encode_all(&drafts.iter().collect::<Vec<_>>(), registry)
}

fn encode_all(
    drafts: &[&OpenDraft],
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
    let json = project::deep::fold(&json)?;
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

/// Writes the recovery file of the project folder `project` whole, also over the drafts of other
/// windows, removing it when `drafts` is empty. An open window writes through `OpenDrafts`.
///
/// # Errors
/// Returns [`crate::files::SaveError`] when serializing or writing fails.
pub fn write(
    project: &Path,
    drafts: &[OpenDraft],
    registry: &project::ModuleRegistry,
) -> Result<(), crate::files::SaveError> {
    let path = crate::layout::recovery_path(project);
    let store = crate::fs::store();
    if !drafts.is_empty() {
        store.write_atomic(&path, &encode(drafts, registry)?)?;
    } else if store.exists(&path) {
        store.remove_file(&path)?;
    }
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

/// The drafts of a recovery file that a window reopens: the last one of each data on each branch.
///
/// Two windows may each have kept a draft of one data. A dialog shows one of them, so the other
/// stays in the file and opens once this one ended.
#[must_use]
pub fn last_of_each_data(mut drafts: Vec<KeptDraft>) -> Vec<KeptDraft> {
    let mut seen = std::collections::HashSet::new();
    drafts.reverse();
    drafts.retain(|kept| seen.insert((kept.branch, kept.data)));
    drafts.reverse();
    drafts
}

/// The drafts one window has open in a project, which it keeps in the recovery file beside
/// those of other windows. They are those of every branch.
///
/// The file names no window, so a window knows its own drafts by their content: it replaces
/// what it wrote or read back itself and leaves every other draft in place.
#[derive(Debug, Clone, Default)]
pub(crate) struct OpenDrafts {
    /// The drafts as this window last wrote or read them.
    kept: Arc<[OpenDraft]>,
    /// Those read back and unchanged since. One that left the file was ended by another window,
    /// so it is not put back.
    read_back: Arc<[OpenDraft]>,
    /// What this window may still have in the file, more than `kept` while writes are in flight.
    written: Vec<Arc<[OpenDraft]>>,
    /// The file as this window last wrote it, if it then held no other window's drafts.
    alone: Option<Revision>,
    /// Where those read back and not ended here since are, also ones shown and so changed.
    read: BTreeSet<(project::BranchId, project::DataId)>,
}

impl OpenDrafts {
    /// The drafts `kept`, reopened from the recovery file.
    pub(crate) fn read_back(kept: Vec<OpenDraft>) -> Self {
        let kept: Arc<[OpenDraft]> = kept.into();
        Self {
            read: kept
                .iter()
                .map(|draft| (draft.branch, draft.data))
                .collect(),
            read_back: kept.clone(),
            // The first write may find the log still on its way to storage.
            written: vec![kept.clone()],
            kept,
            ..Self::default()
        }
    }

    pub(crate) fn changed(&self, open: &[OpenDraft]) -> bool {
        *self.kept != *open
    }

    /// Whether this window last wrote or read back `draft` as it is.
    pub(crate) fn holds(&self, draft: &OpenDraft) -> bool {
        self.kept.contains(draft)
    }

    /// Leaves the drafts read back of the branches `keep` refuses to the windows that have them
    /// open.
    pub(crate) fn keep_on(&mut self, keep: impl Fn(project::BranchId) -> bool) {
        let left = |draft: &OpenDraft| {
            !keep(draft.branch) && self.read.contains(&(draft.branch, draft.data))
        };
        let without = |drafts: &Arc<[OpenDraft]>| -> Arc<[OpenDraft]> {
            drafts
                .iter()
                .filter(|draft| !left(draft))
                .cloned()
                .collect()
        };
        self.kept = without(&self.kept);
        self.read_back = without(&self.read_back);
        self.written = self.written.iter().map(without).collect();
        self.read.retain(|(branch, _)| keep(*branch));
    }

    /// Has the next write put back every draft open here, also one another window ended.
    pub(crate) fn put_back(&mut self) {
        self.read_back = Arc::default();
    }

    /// Makes the recovery file of the project folder `project` hold `open` in place of the
    /// drafts this window had in it, also putting back one another window dropped.
    pub(crate) fn write(
        &mut self,
        project: &Path,
        open: Vec<OpenDraft>,
        registry: &project::ModuleRegistry,
    ) -> Result<(), crate::files::SaveError> {
        let store = crate::fs::store();
        if !store.busy() {
            self.written = vec![self.kept.clone()];
        }
        let open: Arc<[OpenDraft]> = open.into();
        let bytes = encode(&open, registry)?;
        let alone = Revision::of(&bytes);
        let merge = Merge {
            open: open.clone(),
            bytes,
            kept: self.kept.clone(),
            read_back: self.read_back.clone(),
            written: self.written.clone(),
            alone: self.alone,
            registry: registry.clone(),
        };
        store.rewrite(
            &crate::layout::recovery_path(project),
            Box::new(move |stored| merge.apply(stored)),
        )?;
        self.alone = Some(alone);
        self.written.push(open.clone());
        self.read_back = self
            .read_back
            .iter()
            .filter(|kept| open.contains(kept))
            .cloned()
            .collect();
        self.read
            .retain(|read| open.iter().any(|draft| *read == (draft.branch, draft.data)));
        self.kept = open;
        Ok(())
    }
}

/// One write of [`OpenDrafts`].
struct Merge {
    open: Arc<[OpenDraft]>,
    /// The file holding `open` alone.
    bytes: Vec<u8>,
    kept: Arc<[OpenDraft]>,
    read_back: Arc<[OpenDraft]>,
    written: Vec<Arc<[OpenDraft]>>,
    alone: Option<Revision>,
    registry: project::ModuleRegistry,
}

impl Merge {
    /// The file made of the versions `stored` of it, whose last one it replaces.
    fn apply(&self, stored: &[Vec<u8>]) -> std::io::Result<Rewritten> {
        let versions: Vec<Option<Arc<[OpenDraft]>>> =
            stored.iter().map(|bytes| self.drafts_of(bytes)).collect();
        let mut found: Vec<&OpenDraft> = Vec::new();
        for kept in versions.iter().flatten().flat_map(|drafts| drafts.iter()) {
            if !found.contains(&kept) {
                found.push(kept);
            }
        }
        let ended = |kept: &OpenDraft| self.read_back.contains(kept) && !found.contains(&kept);
        let mine: Vec<&OpenDraft> = self.open.iter().filter(|kept| !ended(kept)).collect();
        let mut all: Vec<&OpenDraft> = found
            .iter()
            .copied()
            .filter(|kept| !self.written.iter().any(|written| written.contains(kept)))
            .collect();
        let only_mine = all.is_empty() && mine.len() == self.open.len();
        all.extend(mine);
        let same = match versions.last() {
            // Nothing to write over a file this build can't read.
            None | Some(None) => all.is_empty(),
            Some(Some(last)) => {
                last.len() == all.len() && last.iter().all(|kept| all.contains(&kept))
            }
        };
        Ok(if same {
            Rewritten::Same
        } else if all.is_empty() {
            Rewritten::Removed
        } else if only_mine {
            Rewritten::Bytes(self.bytes.clone())
        } else {
            Rewritten::Bytes(encode_all(&all, &self.registry).map_err(std::io::Error::other)?)
        })
    }

    /// The drafts in the version `bytes` of the file, `None` when this build can't read it.
    fn drafts_of(&self, bytes: &[u8]) -> Option<Arc<[OpenDraft]>> {
        if self.alone == Some(Revision::of(bytes)) {
            return Some(self.kept.clone());
        }
        decode(bytes, &self.registry)
            .inspect_err(|e| log::warn!("the kept drafts of another window do not read: {e}"))
            .ok()
            .map(|drafts| drafts.iter().map(OpenDraft::from).collect())
    }
}

//! Keeping a copy of a project view up to date in another instance of the program, such as a Web Worker.

use crate::attachment::{Attachment, AttachmentId};
use crate::document::{Document, DocumentId};
use crate::module_data::ErasedData;
use crate::saved::with_registry;
use crate::user::UserId;
use crate::{DataId, ModuleRegistry, Path, ProjectView, ViewReport};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::hash::Hash;
use std::sync::Arc;

/// What turns one view of a project into a later one, for a replica holding the earlier one.
#[derive(Debug)]
pub struct ViewChanges {
    head: Head,
    attachments: Vec<(AttachmentId, Arc<Attachment>)>,
}

/// The owner and purpose of data with a fixed id.
type Purpose = (Option<DocumentId>, String);

#[derive(Debug, Serialize, Deserialize)]
struct Head {
    uuid: uuid::Uuid,
    copy_of: Option<uuid::Uuid>,
    user: UserId,
    /// Every data some section of which changed, whole.
    data: Vec<(DataId, Arc<ErasedData>)>,
    removed: Vec<DataId>,
    documents: Option<HashMap<DocumentId, Document>>,
    folders: Option<BTreeSet<Path>>,
    /// Each data with a fixed id.
    fixed: Option<Vec<(DataId, Purpose)>>,
    /// The kept versions added, which never change.
    kept_data: Vec<(DataId, ErasedData)>,
    kept_documents: Vec<(DocumentId, Document)>,
    kept_removed: (Vec<DataId>, Vec<DocumentId>),
    behind: Option<BTreeSet<DataId>>,
    reports: Option<Vec<ViewReport>>,
    /// The length of each attachment's bytes, which follow the JSON in this order.
    attachments: Vec<(AttachmentId, usize)>,
}

/// Error of [`ViewChanges::from_bytes`].
#[derive(Debug, thiserror::Error)]
pub enum ReadChangesError {
    #[error("The changes are cut short.")]
    Short,
    #[error("The changes are not valid: {0}.")]
    Json(#[from] serde_json::Error),
}

impl ProjectView {
    /// What turns `old`, or no view at all, into this view.
    #[must_use]
    pub fn changes_since(&self, old: Option<&Self>) -> ViewChanges {
        let data = self
            .data
            .iter()
            .filter(|(id, data)| {
                old.and_then(|old| old.data.get(id)).is_none_or(|old| {
                    if Arc::ptr_eq(old, data) {
                        return false;
                    }
                    old.module != data.module
                        || !old.data.persistent_eq(data.data.as_ref())
                        || !old.data.persistent_user_eq(data.data.as_ref())
                        || !old.data.session_eq(data.data.as_ref())
                        || !old.data.shared_eq(data.data.as_ref())
                })
            })
            .map(|(id, data)| (*id, Arc::clone(data)))
            .collect();
        let removed = old.map_or_default(|old| gone(&old.data, &self.data));
        let kept_data = added(&self.kept.data, old.map(|old| &old.kept.data));
        let kept_documents = added(&self.kept.documents, old.map(|old| &old.kept.documents));
        let kept_removed = old.map_or_default(|old| {
            (
                gone(&old.kept.data, &self.kept.data),
                gone(&old.kept.documents, &self.kept.documents),
            )
        });
        let attachments: Vec<_> = self
            .attachments
            .iter()
            .filter(|(id, _)| old.is_none_or(|old| !old.attachments.contains_key(id)))
            .map(|(id, attachment)| (*id, Arc::clone(attachment)))
            .collect();
        ViewChanges {
            head: Head {
                uuid: self.uuid,
                copy_of: self.copy_of,
                user: self.user,
                data,
                removed,
                documents: old
                    .is_none_or(|old| old.documents != self.documents)
                    .then(|| self.documents.clone()),
                folders: old
                    .is_none_or(|old| old.folders != self.folders)
                    .then(|| self.folders.clone()),
                fixed: old.is_none_or(|old| old.fixed != self.fixed).then(|| {
                    let fixed = self.fixed.iter();
                    fixed.map(|(id, of)| (*id, of.clone())).collect()
                }),
                kept_data: kept_data
                    .map(|(id, data)| (*id, data.as_ref().clone()))
                    .collect(),
                kept_documents: kept_documents.map(|(id, d)| (*id, d.clone())).collect(),
                kept_removed,
                behind: old
                    .is_none_or(|old| old.kept.behind != self.kept.behind)
                    .then(|| self.kept.behind.clone()),
                reports: old
                    .is_none_or(|old| old.reports != self.reports)
                    .then(|| self.reports.clone()),
                attachments: attachments.iter().map(|(id, a)| (*id, a.len())).collect(),
            },
            attachments,
        }
    }
}

/// The entries of `new` under keys `old` does not hold.
fn added<'a, K: Eq + Hash, V>(
    new: &'a HashMap<K, V>,
    old: Option<&'a HashMap<K, V>>,
) -> impl Iterator<Item = (&'a K, &'a V)> {
    new.iter()
        .filter(move |(id, _)| old.is_none_or(|old| !old.contains_key(id)))
}

/// The keys of `old` that `new` does not hold.
fn gone<K: Copy + Eq + Hash, V>(old: &HashMap<K, V>, new: &HashMap<K, V>) -> Vec<K> {
    old.keys()
        .filter(|id| !new.contains_key(id))
        .copied()
        .collect()
}

impl ViewChanges {
    /// The changes as bytes for [`Self::from_bytes`].
    ///
    /// # Panics
    /// When a module's data has no JSON form, which the saved format rules out.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let json = serde_json::to_vec(&self.head).expect("module data serializes to JSON");
        let mut bytes = Vec::with_capacity(8 + json.len());
        bytes.extend_from_slice(&(json.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&json);
        for (_, attachment) in &self.attachments {
            bytes.extend_from_slice(attachment);
        }
        bytes
    }

    /// Reads what [`Self::to_bytes`] wrote, every module of the data registered in `reg`.
    ///
    /// # Errors
    /// Returns [`ReadChangesError`] when the bytes are cut short or hold data of an unknown module.
    pub fn from_bytes(bytes: &[u8], reg: &ModuleRegistry) -> Result<Self, ReadChangesError> {
        let (length, rest) = bytes
            .split_first_chunk::<8>()
            .ok_or(ReadChangesError::Short)?;
        let length =
            usize::try_from(u64::from_le_bytes(*length)).map_err(|_| ReadChangesError::Short)?;
        let (json, mut rest) = rest
            .split_at_checked(length)
            .ok_or(ReadChangesError::Short)?;
        let head: Head = with_registry(reg, || serde_json::from_slice(json))?;
        let mut attachments = Vec::with_capacity(head.attachments.len());
        for (id, length) in &head.attachments {
            let (bytes, after) = rest
                .split_at_checked(*length)
                .ok_or(ReadChangesError::Short)?;
            attachments.push((*id, Arc::new(Attachment::new(bytes.to_vec()))));
            rest = after;
        }
        Ok(Self { head, attachments })
    }

    /// `base`, the view these changes were taken against, or none, with the changes applied.
    #[must_use]
    pub fn apply(self, base: Option<ProjectView>, reg: &ModuleRegistry) -> ProjectView {
        let head = self.head;
        let mut view = base.unwrap_or_else(|| ProjectView {
            user: head.user,
            data: HashMap::new(),
            documents: HashMap::new(),
            folders: BTreeSet::new(),
            attachments: Arc::default(),
            references: reg.reference_fns(),
            uuid: head.uuid,
            copy_of: head.copy_of,
            reports: Vec::new(),
            fixed: HashMap::new(),
            kept: crate::kept::Kept::default(),
        });
        view.user = head.user;
        view.uuid = head.uuid;
        view.copy_of = head.copy_of;
        for id in &head.removed {
            view.data.remove(id);
        }
        view.data.extend(head.data);
        if let Some(documents) = head.documents {
            view.documents = documents;
        }
        if let Some(folders) = head.folders {
            view.folders = folders;
        }
        if let Some(fixed) = head.fixed {
            view.fixed = fixed.into_iter().collect();
        }
        let (data, documents) = &head.kept_removed;
        view.kept.data.retain(|id, _| !data.contains(id));
        view.kept.documents.retain(|id, _| !documents.contains(id));
        let kept = head.kept_data.into_iter();
        view.kept
            .data
            .extend(kept.map(|(id, data)| (id, Arc::new(data))));
        view.kept.documents.extend(head.kept_documents);
        if let Some(behind) = head.behind {
            view.kept.behind = behind;
        }
        if let Some(reports) = head.reports {
            view.reports = reports;
        }
        if !self.attachments.is_empty() {
            Arc::make_mut(&mut view.attachments).extend(self.attachments);
        }
        view
    }
}

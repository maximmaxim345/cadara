//! Keeping a copy of a project view up to date in another instance of the program, such as a Web Worker.

use crate::attachment::{Attachment, AttachmentId, KeptRead};
use crate::document::{Document, DocumentId};
use crate::module_data::ErasedData;
use crate::saved::with_registry;
use crate::user::UserId;
use crate::{DataId, ModuleRegistry, Path, ProjectView, ViewReport};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// What turns one view of a project into a later one, for a replica holding the earlier one.
#[derive(Debug)]
pub struct ViewChanges {
    head: Head,
    attachments: Vec<(AttachmentId, Arc<Attachment>)>,
    /// The kept read of each attachment.
    reads: Vec<Option<Arc<KeptRead>>>,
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
    reports: Option<Vec<ViewReport>>,
    /// The length of each attachment's bytes, which follow the JSON in this order.
    attachments: Vec<(AttachmentId, usize)>,
    /// The length of the kept read of each attachment, which follows its bytes, 0 without one.
    reads: Vec<usize>,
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
        let removed = old.map_or_default(|old| {
            old.data
                .keys()
                .filter(|id| !self.data.contains_key(id))
                .copied()
                .collect()
        });
        let attachments: Vec<_> = self
            .attachments
            .iter()
            .filter(|(id, _)| old.is_none_or(|old| !old.attachments.contains_key(id)))
            .map(|(id, attachment)| (*id, Arc::clone(attachment)))
            .collect();
        let kept = attachments.iter();
        let reads: Vec<_> = kept.map(|(_, attachment)| attachment.kept_read()).collect();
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
                reports: old
                    .is_none_or(|old| old.reports != self.reports)
                    .then(|| self.reports.clone()),
                attachments: attachments.iter().map(|(id, a)| (*id, a.len())).collect(),
                reads: reads
                    .iter()
                    .map(|read| read.as_ref().map_or(0, |read| read.len()))
                    .collect(),
            },
            attachments,
            reads,
        }
    }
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
        for ((_, attachment), read) in self.attachments.iter().zip(&self.reads) {
            bytes.extend_from_slice(attachment);
            if let Some(read) = read {
                bytes.extend_from_slice(read);
            }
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
        let mut take = |length: usize| {
            let (bytes, after) = rest
                .split_at_checked(length)
                .ok_or(ReadChangesError::Short)?;
            rest = after;
            Ok::<_, ReadChangesError>(bytes.to_vec())
        };
        for ((id, length), read) in head.attachments.iter().zip(&head.reads) {
            let attachment = Attachment::new(take(*length)?);
            if *read > 0 {
                attachment.keep_read(take(*read)?);
            }
            attachments.push((*id, Arc::new(attachment)));
        }
        let reads = attachments.iter().map(|(_, a)| a.kept_read()).collect();
        Ok(Self {
            head,
            attachments,
            reads,
        })
    }

    /// Adds `held` in place of an attachment of the same bytes, keeping the values computed from
    /// it, and whether these changes add one.
    pub fn share_attachment(&mut self, held: &Arc<Attachment>) -> bool {
        let added = self.attachments.iter_mut().find(|(id, _)| *id == held.id());
        added.is_some_and(|(_, attachment)| {
            *attachment = Arc::clone(held);
            true
        })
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
            branch: None,
            reports: Vec::new(),
            fixed: HashMap::new(),
        });
        view.user = head.user;
        view.uuid = head.uuid;
        view.copy_of = head.copy_of;
        view.branch = None;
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
        if let Some(reports) = head.reports {
            view.reports = reports;
        }
        if !self.attachments.is_empty() {
            Arc::make_mut(&mut view.attachments).extend(self.attachments);
        }
        view
    }
}

use crate::{
    attachment::{Attachment, AttachmentId, AttachmentStore},
    data::{DataId, DataView},
    document::{Document, DocumentId, DocumentView, PlannedDocument},
    module_data::{ErasedData, ModuleId},
    user::UserId,
    Change, ChangeBuilder, Path, PendingChange, ProjectSource,
};
use module::Module;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Debug;

/// A read-only snapshot of a [`crate::Project`] at a specific point in time.
///
/// [`ProjectView`] provides a consistent and immutable view of the project's state, including all documents and data sections.
///
/// Use [`crate::Project::create_view`] create a [`ProjectView`].
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ProjectView {
    /// The user currently interacting with the project.
    pub(crate) user: UserId,
    /// A map containing all [`crate::module_data::Data`]
    pub(crate) data: HashMap<DataId, ErasedData>,
    /// A map of all documents found in this project
    pub(crate) documents: HashMap<DocumentId, Document>,
    /// Folders created explicitly, also when empty.
    pub(crate) folders: BTreeSet<Path>,
    #[serde(skip)]
    pub(crate) attachments: AttachmentStore,
    /// Reference functions of the registry this view was created with.
    #[serde(skip)]
    pub(crate) references: crate::references::ReferenceFns,
    /// Unique identifier to associate a project with its views and [`ChangeBuilder`]s
    #[serde(skip)]
    pub(crate) uuid: uuid::Uuid,
    /// Whether it is a view of a copy made by [`crate::Project::read_only_at`].
    #[serde(skip)]
    pub(crate) read_only_copy: bool,
}

impl ProjectSource for ProjectView {
    fn uuid(&self) -> uuid::Uuid {
        self.uuid
    }
}

impl ProjectSource for std::sync::Arc<ProjectView> {
    fn uuid(&self) -> uuid::Uuid {
        self.uuid
    }
}

impl ProjectView {
    /// Whether this is a view of a copy made by [`crate::Project::read_only_at`].
    #[must_use]
    pub const fn is_read_only_copy(&self) -> bool {
        self.read_only_copy
    }

    /// Opens a read only [`DocumentView`].
    ///
    /// # Arguments
    /// * `document_id` - The unique identifier of the document to open
    ///
    /// # Returns
    /// An `Option` containing a [`DocumentView`] if the document was found, or `None` otherwise.
    #[must_use]
    pub fn open_document(&self, document_id: DocumentId) -> Option<DocumentView<'_>> {
        Some(DocumentView {
            id: document_id,
            project: self,
            document: self.documents.get(&document_id)?,
            uuid: self.uuid,
        })
    }

    /// Iterates read only views of every document in the project.
    pub fn documents(&self) -> impl Iterator<Item = DocumentView<'_>> + '_ {
        self.documents.iter().map(|(id, document)| DocumentView {
            id: *id,
            project: self,
            document,
            uuid: self.uuid,
        })
    }

    /// Plans the creation of a new document with an empty primary data of module `M`,
    /// which sets the document's kind.
    ///
    /// This will not modify the [`crate::Project`], just record this change to `cb`.
    ///
    /// # Returns
    /// The planned document, holding the ids of the document and its primary data.
    ///
    /// # Panics
    /// If a [`ChangeBuilder`] of a different [`crate::Project`] was passed.
    #[must_use]
    pub fn create_document<'a, 'b, M: Module>(
        &'a self,
        cb: &'b mut ChangeBuilder,
        path: Path,
    ) -> PlannedDocument<'a, 'b> {
        assert!(
            cb.is_same_source_as(self),
            "ChangeBuilder must stem from the same project"
        );
        let id = DocumentId::new_v4();
        let primary = DataId::new_v4();
        let module = ModuleId::from_module::<M>();
        cb.changes
            .push(PendingChange::Change(Change::CreateDocument {
                id,
                path,
                primary,
            }));
        cb.changes.push(PendingChange::Change(Change::CreateData {
            id: primary,
            module,
            owner: Some(id),
        }));
        PlannedDocument {
            id,
            primary,
            primary_module: module,
            project: self,
            cb,
        }
    }

    /// The module of the data `data`, `None` when the view has no such data.
    #[must_use]
    pub fn module_of(&self, data: DataId) -> Option<ModuleId> {
        self.data.get(&data).map(|d| d.module)
    }

    /// BLAKE3 of the module and the persistent section of `data`, equal for equal data also after
    /// a reload. `None` when the view has no such data.
    #[must_use]
    pub fn persistent_hash(&self, data: DataId) -> Option<[u8; 32]> {
        let erased = self.data.get(&data)?;
        let mut hasher = blake3::Hasher::new();
        hasher.update(erased.module.to_string().as_bytes());
        erased.data.hash_persistent(&mut hasher);
        Some(*hasher.finalize().as_bytes())
    }

    /// The document holding the data `data`, `None` when no document does.
    #[must_use]
    pub fn owner_of(&self, data: DataId) -> Option<DocumentId> {
        self.documents
            .iter()
            .find(|(_, document)| document.data.contains(&data))
            .map(|(id, _)| *id)
    }

    /// Plans the creation of a new empty data section with type `M`.
    ///
    /// This will not modify the [`crate::Project`], just record this change to `cb`.
    ///
    /// # Returns
    ///
    /// The unique identifier of the data recorded to `cb`.
    ///
    /// # Panics
    /// If a [`ChangeBuilder`] of a different [`crate::Project`] was passed.
    pub fn create_data<M: Module>(&self, cb: &mut ChangeBuilder) -> DataId {
        assert!(
            cb.is_same_source_as(self),
            "ChangeBuilder must stem from the same project"
        );
        let id = DataId::new_v4();
        cb.changes.push(PendingChange::Change(Change::CreateData {
            module: ModuleId::from_module::<M>(),
            id,
            owner: None,
        }));
        id
    }

    #[must_use]
    pub fn attachment(&self, id: AttachmentId) -> Option<&std::sync::Arc<Attachment>> {
        self.attachments.get(&id)
    }

    /// Opens a read only [`DataView`].
    ///
    /// # Arguments
    /// * `data_id` - The unique identifier of the document to open
    ///
    /// # Type Parameters
    /// * `M` - The [`Module`] expected to describe the data
    ///
    /// # Returns
    /// An `Option` containing a [`DataView`] if the document was found and is of type `M`, or `None` otherwise.
    #[must_use]
    pub fn open_data_by_id<M: Module>(&self, data_id: DataId) -> Option<DataView<'_, M>> {
        // TODO: Option -> Result
        let data = &self.data.get(&data_id)?.downcast_ref::<M>()?;

        Some(DataView {
            project: self,
            id: data_id,
            persistent: &data.persistent,
            persistent_user: &data.persistent_user,
            session_data: &data.session,
            shared_data: &data.shared,
            uuid: self.uuid,
        })
    }

    /// Opens read only [`DataView`]s to all data with the type `M`.
    ///
    /// # Type Parameters
    /// * `M` - The [`Module`] to filter by
    ///
    /// # Returns
    /// An iterator yielding [`DataView`]s of type `M` found in this document.
    pub fn open_data_by_type<M: Module>(&self) -> impl Iterator<Item = DataView<'_, M>> + '_ {
        self.data.keys().filter_map(|id| self.open_data_by_id(*id))
    }
}

//! What a copy of documents holds and the new ids it gets, for Duplicate and for a copy in
//! another project (`docs/specs/copy-to-project.md`).

use crate::document::Document;
use crate::hooks::StateHooks;
use crate::module_data::{ErasedData, ErasedDataTransactionArgs, ModuleRegistry};
use crate::oplog::{Change, LogEntry, LogPayload};
use crate::{
    Attachment, AttachmentId, ChangeBuilder, DataId, DocumentId, FolderPath, LogKey, Path, Project,
    ProjectSource, ProjectView, SessionId,
};
use module::Module;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use uuid::Uuid;

texts::area!(words, "copying");

/// Most bytes of JSON a copy in another project takes, half of what a peer reads of one message.
pub const MAX_COPY: usize = 16 << 20;

/// The owner and purpose of each data with a fixed id.
type Fixed = HashMap<DataId, (Option<DocumentId>, String)>;

/// Fresh ids for the copies of the data of `document` whose id is not fixed by a purpose.
pub fn fresh_ids(document: &Document, fixed: &Fixed) -> Vec<(DataId, DataId)> {
    let random = document.data.iter().filter(|id| !fixed.contains_key(id));
    random.map(|id| (*id, DataId::new_v4())).collect()
}

/// The id each data of `document`, the document `source`, has in `copy`: the one `named` gives, or
/// the one fixed for the copy under `root` where a purpose fixes it. `None` when a data has none.
pub fn ids_in_copy(
    (source, document): (DocumentId, &Document),
    copy: DocumentId,
    named: &HashMap<DataId, DataId>,
    fixed: &Fixed,
    root: Option<Uuid>,
) -> Option<HashMap<DataId, DataId>> {
    let new = |id: &DataId| match fixed.get(id) {
        Some((owner, purpose)) => (*owner == Some(source) && !named.contains_key(id))
            .then_some(root)
            .flatten()
            .map(|root| crate::fixed::fixed_id(root, Some(copy), purpose)),
        None => named.get(id).copied(),
    };
    document
        .data
        .iter()
        .map(|id| Some((*id, new(id)?)))
        .collect()
}

/// `data` as a copy holds it: without user state, its references to data of `ids` at their copies.
pub fn copied(
    data: &ErasedData,
    ids: &HashMap<DataId, DataId>,
    reg: &ModuleRegistry,
) -> ErasedData {
    let mut data = data.clone();
    if let Some(entry) = reg.0.get(&data.module) {
        (entry.reset_user)(&mut data);
        if let Some(remap) = entry.hooks.remap {
            remap(&mut data, ids);
        }
    }
    data
}

/// Error of [`ProjectView::take_documents`].
#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum TakeDocumentsError {
    #[error("{}", words::copying_gone())]
    Gone,
    /// A document lost its primary data, or no module can write it.
    #[error("{}", words::copying_lost_content(document))]
    LostContent { document: String },
    #[error("{}", words::copying_missing_file(document))]
    MissingFile { document: String },
    /// Edits made apart left a step that doesn't solve, which no change can write.
    #[error("{}", words::copying_unsettled(step, document))]
    Unsettled { document: String, step: String },
}

/// Error of [`Project::plan_documents`].
#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum PlanDocumentsError {
    /// The changes of a module don't give the state taken, as with data of a damaged project.
    #[error("{}", words::copying_not_the_same(document))]
    NotTheSame { document: String },
    #[error("{}", words::copying_too_large())]
    TooLarge,
    /// The changes hold something no other device takes.
    #[error("{}", words::copying_damaged())]
    Damaged,
}

#[derive(Debug, Clone)]
struct TakenDocument {
    id: DocumentId,
    document: Document,
    name: String,
    /// The state of each data the copy gets, in the order of the document.
    data: Vec<(DataId, ErasedData)>,
}

/// A document with every document it reads, as one view shows them, ready to be written into
/// another project.
#[derive(Debug, Clone)]
pub struct TakenDocuments {
    /// The document asked for, then those it reads.
    documents: Vec<TakenDocument>,
    fixed: Fixed,
    files: BTreeMap<AttachmentId, Arc<Attachment>>,
    /// Every id of the view they are of.
    ids: HashSet<Uuid>,
}

impl TakenDocuments {
    /// How many documents they are.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.documents.len()
    }

    /// The files they name, each once with its bytes.
    pub fn files(&self) -> impl Iterator<Item = (AttachmentId, usize)> + '_ {
        self.files.iter().map(|(id, file)| (*id, file.len()))
    }

    /// The data of module `M`, to read or to change before the copy is planned.
    pub fn states_mut<M: Module>(&mut self) -> impl Iterator<Item = &mut M::PersistentData> {
        let data = self
            .documents
            .iter_mut()
            .flat_map(|document| &mut document.data);
        data.filter_map(|(_, data)| Some(&mut data.downcast_mut::<M>()?.persistent))
    }
}

/// The changes writing a [`TakenDocuments`] into a project, checked against it.
#[derive(Debug)]
pub struct PlannedCopy {
    pub changes: ChangeBuilder,
    /// The copy of the document asked for.
    pub document: DocumentId,
    /// The data copied, each with its copy.
    pub data: Vec<(DataId, DataId)>,
}

impl ProjectView {
    /// `document` and every document it reads, directly or through others, each once. A
    /// drawing can also read data that is not the main one, as a part modeled in an assembly.
    #[must_use]
    pub fn documents_read_by(&self, document: DocumentId) -> Vec<DocumentId> {
        let owners: HashMap<DataId, DocumentId> = (self.documents.iter())
            .flat_map(|(id, document)| document.data.iter().map(|data| (*data, *id)))
            .collect();
        let mut found = Vec::new();
        let mut seen = HashSet::from([document]);
        let mut open = VecDeque::from([document]);
        while let Some(id) = open.pop_front() {
            let Some(document) = self.documents.get(&id) else {
                continue;
            };
            found.push(id);
            let read = document.data.iter().flat_map(|data| self.references(*data));
            let read = read.filter_map(|data| owners.get(&data).copied());
            open.extend(read.filter(|id| seen.insert(*id)));
        }
        found
    }

    /// Takes `document` and every document it reads out of this view, with the files they name.
    /// Comments and user state stay, and so does data of a module that can't write a copy.
    ///
    /// # Errors
    /// Returns [`TakeDocumentsError`] when a document or a file of one is missing, or a document
    /// holds what no change can write.
    pub fn take_documents(
        &self,
        document: DocumentId,
        reg: &ModuleRegistry,
    ) -> Result<TakenDocuments, TakeDocumentsError> {
        let mut taken = TakenDocuments {
            documents: Vec::new(),
            fixed: self.fixed.clone(),
            files: BTreeMap::new(),
            ids: self.ids().collect(),
        };
        for id in self.documents_read_by(document) {
            let document = &self.documents[&id];
            let name = document.path.as_ref().map_or_else(
                || texts::untranslated("Untitled").to_owned(),
                |path| path.get_name().into_owned(),
            );
            let mut data = Vec::new();
            let held = document.data.iter().filter_map(|id| {
                let state = self.data.get(id)?;
                Some((*id, state, state_hooks(state, reg)?))
            });
            let held: Vec<_> = held.collect();
            let own: Vec<DataId> = held.iter().map(|(id, ..)| *id).collect();
            for (id, state, hooks) in held {
                let mut state = copied(state, &HashMap::new(), reg);
                (hooks.settle)(&mut state, &own).map_err(|step| TakeDocumentsError::Unsettled {
                    document: name.clone(),
                    step,
                })?;
                for file in (hooks.files)(&state) {
                    let held = self.attachments.get(&file);
                    let held = held.ok_or_else(|| TakeDocumentsError::MissingFile {
                        document: name.clone(),
                    })?;
                    taken.files.insert(file, Arc::clone(held));
                }
                data.push((id, state));
            }
            if data.iter().all(|(id, _)| *id != document.primary) {
                return Err(TakeDocumentsError::LostContent { document: name });
            }
            taken.documents.push(TakenDocument {
                id,
                document: Document {
                    data: data.iter().map(|(id, _)| *id).collect(),
                    ..document.clone()
                },
                name,
                data,
            });
        }
        if taken.documents.is_empty() {
            return Err(TakeDocumentsError::Gone);
        }
        Ok(taken)
    }
}

impl ProjectView {
    /// The ids of its documents and data.
    fn ids(&self) -> impl Iterator<Item = Uuid> + '_ {
        let documents = self.documents.keys().map(|id| id.uuid());
        documents.chain(self.data.keys().map(|id| id.uuid()))
    }
}

fn state_hooks(data: &ErasedData, reg: &ModuleRegistry) -> Option<StateHooks> {
    reg.hooks(data.module).state
}

/// The places a copy may not take: those of `view`, and of the copies planned before.
struct Places {
    documents: BTreeSet<Path>,
    folders: BTreeSet<Path>,
}

impl Places {
    /// Where a document that was at `path` goes: into the same folder, or to the top level when a
    /// document has the name of that folder, under the first free name.
    fn take(&mut self, path: Option<&Path>) -> Path {
        let untitled = || {
            Path::in_folder(&FolderPath::Root, texts::untranslated("Untitled"))
                .expect("a word is a valid name")
        };
        let mut path = path.cloned().unwrap_or_else(untitled);
        if around(&path)
            .iter()
            .any(|folder| self.documents.contains(folder))
        {
            path = Path::in_folder(&FolderPath::Root, &path.get_name())
                .expect("the name of a path is a valid name");
        }
        while self.documents.contains(&path) || self.folders.contains(&path) {
            path = path.increment_name_suffix();
        }
        self.documents.insert(path.clone());
        self.folders.extend(around(&path));
        path
    }
}

/// The folders around `path`.
fn around(path: &Path) -> Vec<Path> {
    let mut folders = Vec::new();
    let mut parent = path.parent();
    while let FolderPath::Path(folder) = parent {
        parent = folder.parent();
        folders.push(folder);
    }
    folders
}

impl Project {
    /// Plans copies of `taken` in this project, which `view` shows: under new ids, in the folders
    /// they had, with the first free name. What they read that was not taken stays missing.
    ///
    /// The changes are played on empty data first and must give exactly the state taken, so a
    /// copy is whole or not made at all. They name no document or data of either project.
    ///
    /// `is_given` tells which files the source was given ([`Project::is_given`]). Any other one
    /// is only shown here too.
    ///
    /// # Errors
    /// Returns [`PlanDocumentsError`] when they don't, or no other device would take them.
    ///
    /// # Panics
    /// If `view` is of another project.
    pub fn plan_documents(
        &self,
        view: &ProjectView,
        taken: &TakenDocuments,
        is_given: impl Fn(AttachmentId) -> bool,
        reg: &ModuleRegistry,
    ) -> Result<PlannedCopy, PlanDocumentsError> {
        let mut cb = ChangeBuilder::from(self);
        assert!(
            cb.is_same_source_as(view),
            "the view must be of the project the copy goes to"
        );
        let root = self.root();
        let mut ids: HashMap<DataId, DataId> = HashMap::new();
        let mut copies = Vec::new();
        for original in &taken.documents {
            let copy = DocumentId::new_v4();
            let named = fresh_ids(&original.document, &taken.fixed)
                .into_iter()
                .collect();
            let document = (original.id, &original.document);
            let own = ids_in_copy(document, copy, &named, &taken.fixed, Some(root));
            ids.extend(own.ok_or_else(|| PlanDocumentsError::NotTheSame {
                document: original.name.clone(),
            })?);
            copies.push(copy);
        }
        // An id the source lost could name something here, where the copy would then show it.
        for (_, data) in taken.documents.iter().flat_map(|document| &document.data) {
            let read = reg.0.get(&data.module).and_then(|entry| entry.references);
            let read = read.map_or_else(Vec::new, |read| read(data));
            let named = state_hooks(data, reg).map(|hooks| (hooks.left_behind)(data));
            for lost in read.into_iter().chain(named.into_iter().flatten()) {
                ids.entry(lost).or_insert_with(DataId::new_v4);
            }
        }

        if !crate::files_fit_an_entry(taken.files().map(|(_, size)| size as u64)) {
            return Err(PlanDocumentsError::TooLarge);
        }
        for (id, file) in &taken.files {
            cb.changes.push(crate::PendingChange::AddAttachment {
                attachment: Arc::clone(file),
                given: is_given(*id),
            });
        }
        let mut places = Places {
            documents: (view.documents.values())
                .filter_map(|document| document.path.clone())
                .collect(),
            folders: view.folders(),
        };
        let mut data = Vec::new();
        for (original, copy) in taken.documents.iter().zip(&copies) {
            cb.push(Change::CreateDocument {
                id: *copy,
                path: places.take(original.document.path.as_ref()),
                primary: ids[&original.document.primary],
            });
            for (id, state) in &original.data {
                let state = copied(state, &ids, reg);
                let written =
                    written(&state, reg).ok_or_else(|| PlanDocumentsError::NotTheSame {
                        document: original.name.clone(),
                    })?;
                let new = ids[id];
                cb.push(match taken.fixed.get(id) {
                    Some((_, purpose)) => Change::EnsureData {
                        id: new,
                        module: state.module,
                        owner: Some(*copy),
                        purpose: purpose.clone(),
                    },
                    None => Change::CreateData {
                        id: new,
                        module: state.module,
                        owner: Some(*copy),
                    },
                });
                for args in written {
                    cb.push(Change::Transaction { id: new, args });
                }
                data.push((*id, new));
            }
        }
        let mut known = taken.ids.clone();
        known.extend(view.ids());
        known.extend(self.log().iter().flat_map(created));
        check(&cb, reg, &known)?;
        Ok(PlannedCopy {
            changes: cb,
            document: copies[0],
            data,
        })
    }
}

/// The transactions writing `state` into empty data, `None` when they don't give it exactly.
fn written(state: &ErasedData, reg: &ModuleRegistry) -> Option<Vec<ErasedDataTransactionArgs>> {
    let entry = reg.0.get(&state.module)?;
    let written = (state_hooks(state, reg)?.writes)(state);
    let mut made = (entry.init_data)();
    for args in &written {
        (entry.apply_data_transaction)(&mut made, args).ok()?;
    }
    made.data
        .persistent_eq(state.data.as_ref())
        .then_some(written)
}

/// The ids of the documents and data `entry` creates, on whichever branch.
fn created(entry: &LogEntry) -> Vec<Uuid> {
    let of = |change: &Change| match change {
        Change::CreateDocument { id, .. } => vec![id.uuid()],
        Change::CreateData { id, .. } | Change::EnsureData { id, .. } => vec![id.uuid()],
        Change::DuplicateDocument { document, data, .. } => std::iter::once(document.uuid())
            .chain(data.iter().map(|(_, copy)| copy.uuid()))
            .collect(),
        _ => Vec::new(),
    };
    match &entry.payload {
        LogPayload::Changes(changes) => changes.iter().flat_map(of).collect(),
        _ => Vec::new(),
    }
}

/// Checks that another device would take the changes of `cb` as one entry, and that they name none
/// of the ids `known`, wherever a module keeps them: in the copy such an id would show or delete
/// what is not its own.
fn check(
    cb: &ChangeBuilder,
    reg: &ModuleRegistry,
    known: &HashSet<Uuid>,
) -> Result<(), PlanDocumentsError> {
    let changes = cb.changes.iter().filter_map(|change| match change {
        crate::PendingChange::Change(change) => Some(change.clone()),
        crate::PendingChange::AddAttachment { attachment, .. } => {
            Some(Change::AddAttachment(attachment.id()))
        }
        crate::PendingChange::SessionTransaction { .. }
        | crate::PendingChange::SharedTransaction { .. } => None,
    });
    let key = LogKey {
        lamport: 0,
        session: SessionId::new(),
    };
    let payload = LogPayload::Changes(changes.collect());
    let entry = LogEntry::new(key, 0, None, Some(Vec::new()), payload);
    if entry.invalid().is_some() || entry.past_bounds(reg).is_some() {
        return Err(PlanDocumentsError::Damaged);
    }
    let mut json = Json(Vec::new());
    serde_json::to_writer(&mut json, &entry).map_err(|e| {
        if e.is_io() {
            PlanDocumentsError::TooLarge
        } else {
            PlanDocumentsError::Damaged
        }
    })?;
    let json = crate::deep::unfold(json.0);
    let mut texts = json.split(|byte| *byte == b'"');
    if texts.any(|text| Uuid::try_parse_ascii(text).is_ok_and(|id| known.contains(&id))) {
        return Err(PlanDocumentsError::Damaged);
    }
    Ok(())
}

/// The bytes written, failing past [`MAX_COPY`].
struct Json(Vec<u8>);

impl std::io::Write for Json {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.extend_from_slice(bytes);
        if self.0.len() > MAX_COPY {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

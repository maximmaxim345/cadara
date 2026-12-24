//! Versions of data that other data keeps, such as a part an assembly places as it was.
//!
//! A view holds every version its data keeps beside the live data: the kept data with
//! everything it reads, as its branch showed it at the history it was taken at, under ids derived
//! from the live ones ([`kept_id`]). What reads the view finds a version by its id like any other
//! data, so both are there at once. The derived ids are never saved.

use crate::branch::BranchId;
use crate::document::Document;
use crate::hooks::TakenHistory;
use crate::module_data::{ErasedData, ModuleRegistry};
use crate::replay::{self, Registered, State};
use crate::rules::Rules;
use crate::snapshots::Line;
use crate::{DataId, DocumentId, Project, ProjectView, ProjectViewError};
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, PoisonError};
use uuid::Uuid;

/// The namespace of the ids of kept versions.
const NAMESPACE: Uuid = Uuid::from_u128(0x2f0c_9a51_5f7e_4e0b_9d36_61c4_0b8e_a7d3);

/// Versions kept in memory before those the last view does not show go.
const CACHED: usize = 64;

/// The id under which a view holds `data` as it was at `taken`.
#[must_use]
pub fn kept_id(data: DataId, taken: &TakenHistory) -> DataId {
    DataId::from_uuid(derived(data.uuid(), taken))
}

fn derived(id: Uuid, taken: &TakenHistory) -> Uuid {
    let mut name = Vec::with_capacity(32 + 24 * taken.taken.len());
    name.extend_from_slice(id.as_bytes());
    name.extend_from_slice(taken.branch.uuid().as_bytes());
    for key in &taken.taken {
        name.extend_from_slice(&key.lamport.to_le_bytes());
        name.extend_from_slice(key.session.uuid().as_bytes());
    }
    Uuid::new_v5(&NAMESPACE, &name)
}

/// The versions a view holds beside its live data.
#[derive(Clone, Debug, Default)]
pub struct Kept {
    pub data: HashMap<DataId, Arc<ErasedData>>,
    pub documents: HashMap<DocumentId, Document>,
    /// The versions whose data, or data it reads, is not the same in the live data.
    pub behind: BTreeSet<DataId>,
}

/// Data with everything it reads, as it was at a history.
#[derive(Debug)]
struct Version {
    /// Under the derived ids, without user state.
    data: Vec<(DataId, Arc<ErasedData>)>,
    documents: Vec<(DocumentId, Document)>,
    /// As taken, under the live ids.
    live_data: Vec<(DataId, Arc<ErasedData>)>,
    live_documents: Vec<(DocumentId, Document)>,
    /// The versions its data keeps in turn.
    keeps: Vec<(DataId, TakenHistory)>,
}

/// The versions the last views held, by the id of the kept data.
#[derive(Debug, Default)]
pub struct Versions {
    registered: Registered,
    versions: HashMap<DataId, Arc<Version>>,
}

impl Version {
    /// `source` at `taken`, where its branch showed `state`, `None` when it did not hold it.
    fn new(
        reg: &ModuleRegistry,
        state: &State,
        source: DataId,
        taken: &TakenHistory,
    ) -> Option<Self> {
        state.data.get(&source)?;
        let mut ids: HashMap<DataId, DataId> = HashMap::new();
        let mut live_data = Vec::new();
        let mut live_documents: Vec<(DocumentId, Document)> = Vec::new();
        let mut keeps = Vec::new();
        let mut pending = vec![source];
        while let Some(id) = pending.pop() {
            // What is missing at the history stays missing instead of naming live data.
            if ids.insert(id, kept_id(id, taken)).is_some() {
                continue;
            }
            let Some(data) = state.data.get(&id) else {
                continue;
            };
            if let Some(entry) = reg.0.get(&data.module) {
                pending.extend(entry.references.map_or_else(Vec::new, |read| read(data)));
                keeps.extend(entry.hooks.kept.map_or_else(Vec::new, |kept| kept(data)));
            }
            live_data.push((id, Arc::clone(data)));
            let owner = state.documents.iter().find(|(_, d)| d.data.contains(&id));
            if let Some((owner, document)) = owner {
                if live_documents.iter().all(|(held, _)| held != owner) {
                    pending.extend(&document.data);
                    live_documents.push((*owner, document.clone()));
                }
            }
        }
        let data = live_data
            .iter()
            .map(|(id, data)| {
                let mut data = data.as_ref().clone();
                if let Some(entry) = reg.0.get(&data.module) {
                    (entry.reset_user)(&mut data);
                    if let Some(remap) = entry.hooks.remap {
                        remap(&mut data, &ids);
                    }
                }
                (ids[id], Arc::new(data))
            })
            .collect();
        let documents = live_documents
            .iter()
            .map(|(id, document)| {
                let kept = Document {
                    primary: kept_id(document.primary, taken),
                    data: document.data.iter().map(|d| kept_id(*d, taken)).collect(),
                    path: document.path.clone(),
                };
                (DocumentId::from_uuid(derived(id.uuid(), taken)), kept)
            })
            .collect();
        Some(Self {
            data,
            documents,
            live_data,
            live_documents,
            keeps,
        })
    }

    /// Whether `view` shows other live data than this version holds. A name is no part of it.
    fn is_behind(&self, view: &ProjectView) -> bool {
        self.live_data.iter().any(|(id, kept)| {
            view.data
                .get(id)
                .is_none_or(|live| !live.data.persistent_eq(kept.data.as_ref()))
        }) || self.live_documents.iter().any(|(id, kept)| {
            view.documents
                .get(id)
                .is_none_or(|live| (live.primary, &live.data) != (kept.primary, &kept.data))
        })
    }
}

/// Replays the histories versions were taken at, each from the snapshots of the one before.
struct Histories<'a> {
    project: &'a Project,
    reg: &'a ModuleRegistry,
    rules: Rules<'a>,
    lines: HashMap<BranchId, Line>,
    states: HashMap<TakenHistory, Option<State>>,
}

impl Histories<'_> {
    /// What the branch of `taken` shows there, `None` for a history this project can not hold,
    /// which only a damaged file names.
    fn state(&mut self, taken: &TakenHistory) -> Result<Option<&State>, ProjectViewError> {
        if !self.states.contains_key(taken) {
            let state = self.replay(taken)?;
            self.states.insert(taken.clone(), state);
        }
        Ok(self.states[taken].as_ref())
    }

    fn replay(&mut self, taken: &TakenHistory) -> Result<Option<State>, ProjectViewError> {
        let index = &self.rules.index;
        let history = self.rules.reached(&taken.taken);
        if !taken.taken.iter().all(|key| history.contains(key))
            || !index.created_among(taken.branch, &history.keys)
        {
            return Ok(None);
        }
        let project = self.project;
        let line = self.lines.entry(taken.branch).or_insert_with(|| {
            project
                .snapshots
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .copy(taken.branch, project.user, self.reg)
        });
        let (rules, user, branch) = (&self.rules, project.user, taken.branch);
        replay::state_from(rules, self.reg, user, branch, &history, line).map(Some)
    }
}

impl Project {
    /// Adds every version the data of `view` keeps, also those the kept data keeps in turn.
    pub(crate) fn add_kept(
        &self,
        reg: &ModuleRegistry,
        view: &mut ProjectView,
    ) -> Result<(), ProjectViewError> {
        let kept = |data: &Arc<ErasedData>| {
            let kept = reg.hooks(data.module).kept;
            kept.map_or_else(Vec::new, |kept| kept(data))
        };
        let mut pending: Vec<_> = view.data.values().flat_map(kept).collect();
        if pending.is_empty() {
            return Ok(());
        }
        let mut cached = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let registered = replay::registered(reg);
        if cached.registered != registered {
            *cached = Versions {
                registered,
                versions: HashMap::new(),
            };
        }
        let mut histories: Option<Histories> = None;
        let mut added = HashSet::new();
        while !pending.is_empty() {
            pending.sort_unstable_by(|(_, a), (_, b)| a.taken.last().cmp(&b.taken.last()));
            for (source, taken) in std::mem::take(&mut pending) {
                let id = kept_id(source, &taken);
                if !added.insert(id) {
                    continue;
                }
                let version = match cached.versions.entry(id) {
                    Entry::Occupied(held) => Arc::clone(held.get()),
                    Entry::Vacant(free) => {
                        let histories = histories.get_or_insert_with(|| Histories {
                            project: self,
                            reg,
                            rules: Rules::new(&self.log, reg),
                            lines: HashMap::new(),
                            states: HashMap::new(),
                        });
                        let version = histories
                            .state(&taken)?
                            .and_then(|state| Version::new(reg, state, source, &taken));
                        let Some(version) = version else {
                            continue;
                        };
                        Arc::clone(free.insert(Arc::new(version)))
                    }
                };
                if version.is_behind(view) {
                    view.kept.behind.insert(id);
                }
                view.kept.data.extend(version.data.iter().cloned());
                view.kept
                    .documents
                    .extend(version.documents.iter().cloned());
                pending.extend(version.keeps.iter().cloned());
            }
        }
        if cached.versions.len() > CACHED {
            cached.versions.retain(|id, _| added.contains(id));
        }
        drop(cached);
        Ok(())
    }
}

impl ProjectView {
    /// The data `id`, live or a kept version.
    pub(crate) fn erased(&self, id: DataId) -> Option<&ErasedData> {
        self.data
            .get(&id)
            .or_else(|| self.kept.data.get(&id))
            .map(Arc::as_ref)
    }

    /// The document `id`, live or of a kept version.
    pub(crate) fn document(&self, id: DocumentId) -> Option<&Document> {
        self.documents
            .get(&id)
            .or_else(|| self.kept.documents.get(&id))
    }

    /// Whether the live data of the version `kept`, a [`kept_id`], or data it reads changed since,
    /// or is gone. A new name is no change.
    #[must_use]
    pub fn changed_since_kept(&self, kept: DataId) -> bool {
        self.kept.behind.contains(&kept)
    }
}

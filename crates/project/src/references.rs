//! Which data of a project reads which other data, such as the parts an assembly places.

use crate::module_data::{ErasedData, ModuleId, ModuleRegistry};
use crate::{DataId, ProjectView};
use module::Module;
use std::collections::{BTreeSet, HashMap};

/// Modules whose persistent data reads other data of the project.
pub trait DataReferences: Module {
    fn references(data: &Self::PersistentData) -> Vec<DataId>;
}

pub type ReferencesFn = fn(&ErasedData) -> Vec<DataId>;

/// The reference functions of every module registered with them.
pub type ReferenceFns = HashMap<ModuleId, ReferencesFn>;

impl ModuleRegistry {
    /// Registers `M` together with the data its persistent data reads.
    pub fn register_references<M: DataReferences>(&mut self) {
        self.register::<M>();
        if let Some(entry) = self.0.get_mut(&ModuleId::from_module::<M>()) {
            entry.references = Some(|data| {
                data.downcast_ref::<M>()
                    .map_or_else(Vec::new, |data| M::references(&data.persistent))
            });
        }
    }

    pub(crate) fn reference_fns(&self) -> ReferenceFns {
        self.0
            .iter()
            .filter_map(|(id, entry)| Some((*id, entry.references?)))
            .collect()
    }
}

impl ProjectView {
    /// The data `data` reads directly.
    #[must_use]
    pub fn references(&self, data: DataId) -> Vec<DataId> {
        self.data
            .get(&data)
            .and_then(|erased| Some(self.references.get(&erased.module)?(erased)))
            .unwrap_or_default()
    }

    /// Whether `to` is `from` or read by it, directly or through others.
    #[must_use]
    pub fn reaches(&self, from: DataId, to: DataId) -> bool {
        reaches(from, to, |data| self.references(data))
    }

    /// Data that read `data`, directly or through others.
    #[must_use]
    pub fn users(&self, data: DataId) -> BTreeSet<DataId> {
        let mut users = self.readers(vec![data]);
        users.remove(&data);
        users
    }

    /// The data of this view that may build differently than in `old`: whose persistent data
    /// changed or is new, and all that reads such data or data gone since, directly or through others.
    #[must_use]
    pub fn outdated_since(&self, old: &Self) -> BTreeSet<DataId> {
        let changed = self.data.iter().filter(|(id, data)| {
            old.data.get(id).is_none_or(|old| {
                old.module != data.module || !old.data.persistent_eq(data.data.as_ref())
            })
        });
        let gone = old.data.keys().filter(|id| !self.data.contains_key(id));
        let changed: Vec<DataId> = changed.map(|(id, _)| id).chain(gone).copied().collect();
        let mut outdated = self.readers(changed.clone());
        outdated.extend(changed);
        outdated.retain(|id| self.data.contains_key(id));
        outdated
    }

    /// Data that read one of `pending`, directly or through others.
    #[must_use]
    pub fn readers(&self, mut pending: Vec<DataId>) -> BTreeSet<DataId> {
        let mut readers: HashMap<DataId, Vec<DataId>> = HashMap::new();
        for user in self.data.keys() {
            for read in self.references(*user) {
                readers.entry(read).or_default().push(*user);
            }
        }
        let mut users = BTreeSet::new();
        while let Some(read) = pending.pop() {
            for user in readers.get(&read).into_iter().flatten() {
                if users.insert(*user) {
                    pending.push(*user);
                }
            }
        }
        users
    }
}

pub fn reaches(from: DataId, to: DataId, references: impl Fn(DataId) -> Vec<DataId>) -> bool {
    let mut seen = BTreeSet::new();
    let mut pending = vec![from];
    while let Some(data) = pending.pop() {
        if data == to {
            return true;
        }
        if seen.insert(data) {
            pending.extend(references(data));
        }
    }
    false
}

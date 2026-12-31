//! The material library of a branch, the one data a command may write that belongs to no document.
//!
//! Every document of the project shares it, so it has no owner a grant, a Revert or a list of
//! touched documents could go by. They all ask [`BranchLibrary`] instead, which fits the library
//! under the ID the project fixes for it, and no other data without a document.
use materials::{Library, LibraryChange, MaterialsModule};
use modeling_module::ModelingModule;
use module::DataSection;
use project::{fixed, Change, DataId, Project, ProjectView};
use std::collections::BTreeSet;
use uuid::Uuid;

/// The material library of one branch, whether or not it exists yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BranchLibrary(DataId);

/// What one change does to the library.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LibraryWrite<'a> {
    /// Makes it, before its first material.
    Create,
    Change(&'a LibraryChange),
}

impl BranchLibrary {
    /// The library of the branch `project` is open on.
    #[must_use]
    pub fn of(project: &Project) -> Self {
        Self(materials::library_id(project))
    }

    /// The library, when `data` is what `view` keeps it in.
    #[must_use]
    pub fn at(view: &ProjectView, data: DataId) -> Option<Self> {
        let is = view.owner_of(data).is_none() && materials::library_in(view) == Some(data);
        is.then_some(Self(data))
    }

    #[must_use]
    pub const fn id(self) -> DataId {
        self.0
    }

    /// Whether `view` has the library already.
    #[must_use]
    pub fn exists(self, view: &ProjectView) -> bool {
        Self::at(view, self.0).is_some()
    }

    /// The library as `view` holds it, empty before the first material. `None` when something else
    /// stands at its ID.
    #[must_use]
    pub fn read(self, view: &ProjectView) -> Option<Library> {
        if self.exists(view) {
            return materials::library(view, self.0).cloned();
        }
        view.module_of(self.0).is_none().then(Library::default)
    }

    /// What `change` does to the library, `None` for every other change.
    #[must_use]
    pub fn write(self, change: &Change) -> Option<LibraryWrite<'_>> {
        match change {
            Change::EnsureData {
                id,
                module,
                owner: None,
                purpose,
            } if *id == self.0
                && *module == fixed::MATERIALS_MODULE
                && purpose == fixed::MATERIAL_LIBRARY =>
            {
                Some(LibraryWrite::Create)
            }
            Change::Transaction { .. } => change
                .transaction::<MaterialsModule>()
                .filter(|(id, _)| *id == self.0)
                .map(|(_, change)| LibraryWrite::Change(change)),
            _ => None,
        }
    }

    /// The library `held` with what `changes` write in it.
    #[must_use]
    pub fn after(self, held: &Library, changes: &[Change]) -> Library {
        let mut after = held.clone();
        for change in changes {
            if let Some(LibraryWrite::Change(change)) = self.write(change) {
                after.apply(change.clone());
            }
        }
        after
    }

    /// The Parts of any document in which a body has one of `materials`.
    #[must_use]
    pub fn named_in(self, view: &ProjectView, materials: &BTreeSet<Uuid>) -> BTreeSet<DataId> {
        view.open_data_by_type::<ModelingModule>()
            .filter(|part| {
                let mut given = part.persistent.body_materials().iter();
                given.any(|(_, material)| material.is_some_and(|id| materials.contains(&id)))
            })
            .map(|part| part.id)
            .collect()
    }

    /// The Parts whose bodies have a material that differs between the views, and everything that
    /// shows such a Part.
    #[must_use]
    pub fn users(self, before: &ProjectView, after: &ProjectView) -> BTreeSet<DataId> {
        let [old, new] = [before, after].map(|view| self.read(view).unwrap_or_default());
        let known = old.materials().iter().chain(new.materials());
        let changed: BTreeSet<Uuid> = known
            .map(|material| material.id)
            .filter(|id| old.get(*id) != new.get(*id))
            .collect();
        let mut parts = self.named_in(after, &changed);
        parts.extend(after.readers(parts.iter().copied().collect()));
        parts
    }

    /// What takes back everything that `after` changed on the materials `before` had. A material
    /// added since stays, as in the Material dialog, since a body may have it by now.
    #[must_use]
    pub fn undo(self, before: &ProjectView, after: &ProjectView) -> Option<Vec<LibraryChange>> {
        Some(self.read(after)?.changes_back_to(&self.read(before)?))
    }
}

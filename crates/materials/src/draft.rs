//! What the open Material dialog changed and nobody else sees yet: the material chosen for its
//! bodies and the materials it added, edited and deleted (`docs/specs/materials.md` section 1).

use crate::bodies::Preview;
use crate::{
    built_in, plan_add, plan_delete, plan_edit, plan_keep, plan_use, AddError, DeleteError,
    EditError, InvalidValue, Library, LibraryChange, Material, MaterialChange, UseError, BUILT_IN,
};
use modeling_module::body::BodyId;
use modeling_module::fields::plan_clear_material;
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::ModelingModule;
use module::DataSection;
use project::{ChangeBuilder, DataId, Project, ProjectView};
use uuid::Uuid;

/// Error of [`MaterialDraft::plan_library`] and [`MaterialDraft::plan_part`].
#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum DraftError {
    #[error(transparent)]
    Use(#[from] UseError),
    #[error(transparent)]
    Add(#[from] AddError),
    #[error(transparent)]
    Edit(#[from] EditError),
    #[error(transparent)]
    Delete(#[from] DeleteError),
}

/// The material chosen in a Material dialog for its bodies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    /// None yet, so the bodies keep what they have.
    #[default]
    Kept,
    NoMaterial,
    Material(Uuid),
}

/// The bodies of a Material dialog and what it changed so far.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MaterialDraft {
    /// The bodies a chosen material goes to.
    pub bodies: Vec<BodyId>,
    chosen: Choice,
    /// Materials under fresh ids, with the values they are added with.
    added: Vec<Material>,
    /// The fields changed on other materials, each at most once.
    edits: Vec<(Uuid, MaterialChange)>,
    deleted: Vec<Uuid>,
}

impl MaterialDraft {
    #[must_use]
    pub fn of(bodies: Vec<BodyId>) -> Self {
        Self {
            bodies,
            ..Self::default()
        }
    }

    /// Adds `body` to the bodies, or takes it away when they hold it.
    pub fn toggle_body(&mut self, body: BodyId) {
        match self.bodies.iter().position(|b| *b == body) {
            Some(index) => drop(self.bodies.remove(index)),
            None => self.bodies.push(body),
        }
    }

    #[must_use]
    pub const fn chosen(&self) -> Choice {
        self.chosen
    }

    /// Chooses for every body. A material deleted in this dialog comes back with its choice.
    pub fn choose(&mut self, choice: Choice) {
        self.deleted.retain(|id| Choice::Material(*id) != choice);
        self.chosen = choice;
    }

    /// Adds a new material with no density and the default look, chosen for the bodies.
    pub fn add_new(&mut self, stored: Option<&Library>) -> Uuid {
        self.add_new_as(stored, Uuid::new_v4())
    }

    /// [`Self::add_new`] under the id `id`, which nothing has yet.
    pub fn add_new_as(&mut self, stored: Option<&Library>, id: Uuid) -> Uuid {
        let name = self.named(stored).new_name();
        self.add(Material::new(id, name))
    }

    /// Adds a copy of `material` as it is in the dialog, chosen for the bodies. `None` for a
    /// material neither the library nor the built in list has.
    pub fn duplicate(&mut self, stored: Option<&Library>, material: Uuid) -> Option<Uuid> {
        let library = self.named(stored);
        let copied = library
            .get(material)
            .cloned()
            .or_else(|| Some(built_in(material)?.material()))?;
        let first = format!("{} copy", copied.name);
        let mut name = first.clone();
        let mut n = 2;
        while library.name_taken(&name, None) {
            name = format!("{first} {n}");
            n += 1;
        }
        Some(self.add(Material {
            id: Uuid::new_v4(),
            name,
            deleted: false,
            ..copied
        }))
    }

    fn add(&mut self, material: Material) -> Uuid {
        let id = material.id;
        self.added.push(material);
        self.chosen = Choice::Material(id);
        id
    }

    /// Changes one field of `material`.
    ///
    /// # Errors
    /// Returns the [`InvalidValue`] that refuses the change, which leaves the field as it was.
    pub fn edit(
        &mut self,
        stored: Option<&Library>,
        material: Uuid,
        change: MaterialChange,
    ) -> Result<(), InvalidValue> {
        let change = match change {
            MaterialChange::SetName(name) => MaterialChange::SetName(name.trim().to_string()),
            change => change,
        };
        change.check()?;
        if let MaterialChange::SetName(name) = &change {
            let others = |library: &Library| library.name_taken(name, Some(material));
            // The add is written before this dialog's renames and deletes, so both libraries count.
            let named = self.named(stored);
            // A built in material the project lacks is listed under its own name.
            let built_in = BUILT_IN.iter().any(|m| {
                m.name == name
                    && m.id != material
                    && named.get(m.id).is_none_or(|held| held.deleted)
            });
            if built_in || stored.is_some_and(others) || others(&named) {
                return Err(InvalidValue::NameTaken(name.clone()));
            }
        }
        if let Some(added) = self.added.iter_mut().find(|m| m.id == material) {
            change.apply(added);
            return Ok(());
        }
        self.edits
            .retain(|(id, held)| *id != material || held.field() != change.field());
        self.edits.push((material, change));
        Ok(())
    }

    /// Deletes `material`, which leaves no trace of one added in this dialog.
    pub fn delete(&mut self, stored: Option<&Library>, material: Uuid) {
        self.edits.retain(|(id, _)| *id != material);
        if self.chosen == Choice::Material(material) {
            self.chosen = Choice::Kept;
        }
        self.added.retain(|m| m.id != material);
        let listed = stored.is_some_and(|l| l.listed().any(|m| m.id == material));
        if listed && !self.deleted.contains(&material) {
            self.deleted.push(material);
        }
    }

    /// The materials added in the dialog, the newest last.
    #[must_use]
    pub fn added(&self) -> &[Material] {
        &self.added
    }

    /// Whether the dialog changed a field of `material`.
    #[must_use]
    pub fn edits(&self, material: Uuid) -> bool {
        self.edits.iter().any(|(id, _)| *id == material)
    }

    /// Whether the dialog deleted `material`.
    #[must_use]
    pub fn deletes(&self, material: Uuid) -> bool {
        self.deleted.contains(&material)
    }

    /// The library as Accept leaves it, with the chosen and the edited materials in it.
    #[must_use]
    pub fn library(&self, stored: Option<&Library>) -> Library {
        let mut library = self.named(stored);
        for id in &self.deleted {
            library.apply(LibraryChange::Delete(*id));
        }
        library
    }

    /// The library as Accept leaves it but for the deletes.
    fn named(&self, stored: Option<&Library>) -> Library {
        let mut library = stored.cloned().unwrap_or_default();
        for material in self.used(stored) {
            library.apply(LibraryChange::Add(material));
        }
        for material in &self.added {
            library.apply(LibraryChange::Add(material.clone()));
        }
        for (id, change) in &self.edits {
            library.apply(LibraryChange::Edit {
                id: *id,
                change: change.clone(),
            });
        }
        library
    }

    /// The materials the choice or an edit brings into the library.
    fn used(&self, stored: Option<&Library>) -> Vec<Material> {
        let held = |id| stored.and_then(|l| l.get(id));
        let chosen = match self.chosen {
            Choice::Material(id) if held(id).is_none_or(|m| m.deleted) => Some(id),
            _ => None,
        };
        let edited = self.edits.iter().map(|(id, _)| *id);
        let mut used: Vec<Uuid> = edited.filter(|id| held(*id).is_none()).collect();
        used.extend(chosen);
        used.sort_unstable();
        used.dedup();
        used.into_iter()
            .filter_map(|id| {
                let built_in = built_in(id).map(crate::BuiltIn::material);
                built_in.or_else(|| held(id).cloned())
            })
            .collect()
    }

    /// The edits that change the material as `library` holds it.
    fn effective_edits(&self, library: &Library) -> Vec<(Uuid, MaterialChange)> {
        self.edits
            .iter()
            .filter(|(id, change)| {
                library.get(*id).is_some_and(|held| {
                    let mut edited = held.clone();
                    change.clone().apply(&mut edited);
                    edited != *held
                })
            })
            .cloned()
            .collect()
    }

    /// The assignments of the choice that change what a body of `part` has.
    fn assignments(&self, part: &PersistentData, model: &BuiltModel) -> Vec<ModelingTransaction> {
        let material = match self.chosen {
            Choice::Kept => return Vec::new(),
            Choice::NoMaterial => None,
            Choice::Material(id) => Some(id),
        };
        crate::write::assign(part, model, &self.bodies, material)
    }

    /// Whether Accept would write anything for `part`, built as `model`.
    #[must_use]
    pub fn changes(
        &self,
        stored: Option<&Library>,
        part: &PersistentData,
        model: &BuiltModel,
    ) -> bool {
        let mut library = stored.cloned().unwrap_or_default();
        for material in self.used(stored) {
            library.apply(LibraryChange::Add(material));
        }
        !self.added.is_empty()
            || !self.deleted.is_empty()
            || !self.effective_edits(&library).is_empty()
            || !self.assignments(part, model).is_empty()
    }

    /// The part `data`, built as `model`, and the library as Accept leaves them, for drawing.
    #[must_use]
    pub fn preview(
        &self,
        stored: Option<&Library>,
        data: DataId,
        part: &PersistentData,
        model: &BuiltModel,
    ) -> Preview {
        let mut after = part.clone();
        for material in &self.deleted {
            for change in after.clear_material(*material) {
                after.apply(change);
            }
        }
        for change in self.assignments(&after, model) {
            after.apply(change);
        }
        Preview::new(data, after, self.library(stored))
    }

    /// Plans what Accept writes in the scope of the library `id`: the materials added and those
    /// used for the first time, again after a Delete or while only a merge brought them. `part` is
    /// the data of the bodies.
    ///
    /// # Errors
    /// Returns the [`DraftError`] of the change the library refuses.
    pub fn plan_library(
        &self,
        project: &Project,
        view: &ProjectView,
        id: DataId,
        part: DataId,
        model: &BuiltModel,
        cb: &mut ChangeBuilder,
    ) -> Result<(), DraftError> {
        let stored = crate::library(view, id);
        let assigns = view
            .open_data_by_id::<ModelingModule>(part)
            .is_some_and(|data| !self.assignments(data.persistent, model).is_empty());
        for material in self.used(stored) {
            let edited = self.edits.iter().any(|(id, _)| *id == material.id);
            if assigns || edited {
                plan_use(view, id, material.id, cb)?;
            }
        }
        if let (Choice::Material(material), true) = (self.chosen, assigns) {
            plan_keep(project, view, id, material, cb);
        }
        self.plan_added(view, id, cb)
    }

    /// Plans the materials added, the last of what [`Self::plan_library`] writes.
    ///
    /// # Errors
    /// Returns the [`DraftError`] of the material the library refuses.
    pub fn plan_added(
        &self,
        view: &ProjectView,
        id: DataId,
        cb: &mut ChangeBuilder,
    ) -> Result<(), DraftError> {
        for material in &self.added {
            plan_add(view, id, material.clone(), cb)?;
        }
        Ok(())
    }

    /// Plans what Accept writes in the scope of `part` once [`Self::plan_library`] is written:
    /// the edits, the deletes with the assignments they clear, and the choice.
    ///
    /// # Errors
    /// Returns the [`DraftError`] of the change the library refuses.
    pub fn plan_part(
        &self,
        view: &ProjectView,
        id: DataId,
        part: DataId,
        model: &BuiltModel,
        cb: &mut ChangeBuilder,
    ) -> Result<(), DraftError> {
        self.plan_changed(view, id, cb)?;
        if let Some(data) = view.open_data_by_id::<ModelingModule>(part) {
            for change in self.assignments(data.persistent, model) {
                data.apply_persistent(change, cb);
            }
        }
        Ok(())
    }

    /// Plans the edits and the deletes with the assignments they clear in every Part, the first of
    /// what [`Self::plan_part`] writes.
    ///
    /// # Errors
    /// Returns the [`DraftError`] of the change the library refuses.
    pub fn plan_changed(
        &self,
        view: &ProjectView,
        id: DataId,
        cb: &mut ChangeBuilder,
    ) -> Result<(), DraftError> {
        let library = crate::library(view, id).cloned().unwrap_or_default();
        for (material, change) in self.effective_edits(&library) {
            plan_edit(view, id, material, change, cb)?;
        }
        for material in &self.deleted {
            plan_delete(view, id, *material, cb)?;
            plan_clear_material(view, *material, cb);
        }
        Ok(())
    }
}

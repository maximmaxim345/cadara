//! The material library of a project and the changes that write it (`docs/specs/materials.md`
//! section 2).

use crate::look::Look;
use module::DataSection;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// The highest density a material may store, in kg/m³.
pub const MAX_DENSITY: f64 = 50_000.0;

/// Every material of the project, in the order they were added.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Library {
    materials: Vec<Material>,
}

/// One material of the library: its name, its density and its look.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Material {
    /// A built in material's own id when copied from the built in list, else a fresh one.
    pub id: Uuid,
    pub name: String,
    /// kg/m³, `None` while unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<f64>,
    #[serde(default)]
    pub look: Look,
    /// Hidden from the lists, its values kept for anything still using it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
}

impl Hash for Material {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.name.hash(state);
        self.density.map(f64::to_bits).hash(state);
        self.look.hash(state);
        self.deleted.hash(state);
    }
}

impl Material {
    /// A material named `name` with no density and the default look.
    #[must_use]
    pub fn new(id: Uuid, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            density: None,
            look: Look::default(),
            deleted: false,
        }
    }

    /// What sets each field as this material has it.
    pub(crate) fn fields(&self) -> [MaterialChange; 5] {
        [
            MaterialChange::SetName(self.name.clone()),
            MaterialChange::SetDensity(self.density),
            MaterialChange::SetBaseColor(self.look.base_color),
            MaterialChange::SetBaseMetalness(self.look.base_metalness),
            MaterialChange::SetSpecularRoughness(self.look.specular_roughness),
        ]
    }

    /// The density to weigh with, `None` when unknown or when the stored value is not finite and
    /// above 0, as a damaged or hand edited file may hold.
    #[must_use]
    pub fn valid_density(&self) -> Option<f64> {
        self.density.filter(|d| d.is_finite() && *d > 0.0)
    }
}

/// Version 1 of the persistent args of the library.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LibraryChange {
    /// Adds the material. When the library has one with this id, clears its `deleted` and keeps
    /// its values.
    Add(Material),
    /// Changes one field of the material with `id`, also a deleted one. Nothing for a missing id.
    Edit { id: Uuid, change: MaterialChange },
    /// Sets `deleted` on the material with this id and keeps its values. Nothing for a missing id.
    Delete(Uuid),
}

impl Hash for LibraryChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Add(material) => material.hash(state),
            Self::Edit { id, change } => {
                id.hash(state);
                change.hash(state);
            }
            Self::Delete(id) => id.hash(state),
        }
    }
}

/// One field of a material set to a value, so edits of different fields merge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MaterialChange {
    SetName(String),
    /// kg/m³, `None` for unknown.
    SetDensity(Option<f64>),
    /// Linear Rec.709.
    SetBaseColor([f64; 3]),
    SetBaseMetalness(f64),
    SetSpecularRoughness(f64),
}

impl Hash for MaterialChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetName(name) => name.hash(state),
            Self::SetDensity(density) => density.map(f64::to_bits).hash(state),
            Self::SetBaseColor(color) => color.iter().for_each(|c| c.to_bits().hash(state)),
            Self::SetBaseMetalness(value) | Self::SetSpecularRoughness(value) => {
                value.to_bits().hash(state);
            }
        }
    }
}

impl MaterialChange {
    /// The name of the field it sets, as the stored material names it.
    #[must_use]
    pub const fn field(&self) -> &'static str {
        match self {
            Self::SetName(_) => "name",
            Self::SetDensity(_) => "density",
            Self::SetBaseColor(_) => "base_color",
            Self::SetBaseMetalness(_) => "base_metalness",
            Self::SetSpecularRoughness(_) => "specular_roughness",
        }
    }

    pub(crate) fn apply(self, material: &mut Material) {
        match self {
            Self::SetName(name) => material.name = name,
            Self::SetDensity(density) => material.density = density,
            Self::SetBaseColor(color) => material.look.base_color = color,
            Self::SetBaseMetalness(value) => material.look.base_metalness = value,
            Self::SetSpecularRoughness(value) => material.look.specular_roughness = value,
        }
    }
}

impl LibraryChange {
    /// Whether the two write the same thing, so that taking back one also takes back the other: a
    /// field of a material, or whether the material is deleted.
    #[must_use]
    pub fn competes_with(&self, other: &Self) -> bool {
        self.target() == other.target()
    }

    const fn target(&self) -> (Uuid, Option<&'static str>) {
        match self {
            Self::Add(material) => (material.id, None),
            Self::Edit { id, change } => (*id, Some(change.field())),
            Self::Delete(id) => (*id, None),
        }
    }
}

impl DataSection for Library {
    type Args = LibraryChange;

    fn apply(&mut self, args: Self::Args) {
        match args {
            LibraryChange::Add(material) => match self.get_mut(material.id) {
                Some(held) => held.deleted = false,
                None => self.materials.push(material),
            },
            LibraryChange::Edit { id, change } => {
                if let Some(material) = self.get_mut(id) {
                    change.apply(material);
                }
            }
            LibraryChange::Delete(id) => {
                if let Some(material) = self.get_mut(id) {
                    material.deleted = true;
                }
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            LibraryChange::Add(material) => format!("Add {}", material.name),
            LibraryChange::Edit {
                change: MaterialChange::SetName(name),
                ..
            } => format!("Rename material to {name}"),
            LibraryChange::Edit { .. } => "Edit material".to_string(),
            LibraryChange::Delete(_) => "Delete material".to_string(),
        }
    }
}

impl Library {
    /// Every material, deleted ones too, in the order they were added.
    #[must_use]
    pub fn materials(&self) -> &[Material] {
        &self.materials
    }

    /// The materials the lists show: those not deleted, in the order they were added.
    pub fn listed(&self) -> impl Iterator<Item = &Material> {
        self.materials.iter().filter(|m| !m.deleted)
    }

    /// The material with `id`, also a deleted one, which still resolves for anything naming it.
    /// `None` when the library lacks it: an assignment naming it resolves as no material, never
    /// as the built in material of that id.
    #[must_use]
    pub fn get(&self, id: Uuid) -> Option<&Material> {
        self.materials.iter().find(|m| m.id == id)
    }

    /// What gives every material of `old`, an earlier state of this library, the values it had and
    /// lists it again when it was deleted since. A material added or listed again since stays.
    #[must_use]
    pub fn changes_back_to(&self, old: &Self) -> Vec<LibraryChange> {
        let mut changes = Vec::new();
        for (was, now) in old
            .materials
            .iter()
            .filter_map(|m| Some((m, self.get(m.id)?)))
        {
            if now.deleted && !was.deleted {
                changes.push(LibraryChange::Add(was.clone()));
            }
            let fields = was.fields().into_iter().zip(now.fields());
            changes.extend(
                fields
                    .filter(|(was, now)| was != now)
                    .map(|(change, _)| LibraryChange::Edit { id: was.id, change }),
            );
        }
        changes
    }

    fn get_mut(&mut self, id: Uuid) -> Option<&mut Material> {
        self.materials.iter_mut().find(|m| m.id == id)
    }

    /// Whether a material other than `except` that is not deleted is named `name`.
    #[must_use]
    pub fn name_taken(&self, name: &str, except: Option<Uuid>) -> bool {
        self.listed()
            .any(|m| m.name == name && Some(m.id) != except)
    }

    /// The name a list shows for `id`: the stored name, with " (2)" and on for a material that is
    /// not deleted and shares its name with one added before it, and " (deleted)" for a deleted
    /// one.
    #[must_use]
    pub fn shown_name(&self, id: Uuid) -> Option<String> {
        let material = self.get(id)?;
        if material.deleted {
            return Some(format!("{} (deleted)", material.name));
        }
        let earlier = self
            .listed()
            .take_while(|m| m.id != id)
            .filter(|m| m.name == material.name)
            .count();
        Some(if earlier == 0 {
            material.name.clone()
        } else {
            format!("{} ({})", material.name, earlier + 1)
        })
    }

    /// The name of a new material: "Material 1", then the lowest number no listed material takes.
    #[must_use]
    pub fn new_name(&self) -> String {
        let free = |n: &usize| !self.name_taken(&format!("Material {n}"), None);
        let n = (1..=self.materials.len() + 1)
            .find(free)
            .unwrap_or(self.materials.len() + 1);
        format!("Material {n}")
    }
}

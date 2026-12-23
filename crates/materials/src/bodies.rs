//! The material of each body of a built model, resolved by the rules of
//! `docs/specs/materials.md` section 3 from the parts that own the bodies and the library.

use crate::{Library, Look, Material, MaterialsModule};
use modeling_module::body::{BodyId, FileColor};
use modeling_module::occurrence::Occurrence;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BodyMaterial, BuiltModel, PersistentData};
use modeling_module::ModelingModule;
use occara::shape::Shape;
use project::{fixed, DataId, ProjectView, TrackedProjectView};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

/// Where the materials of bodies are read, so a tracked view records what they depend on.
pub trait Source {
    /// The persistent data of the part `data`, `None` for other data.
    fn part(&self, data: DataId) -> Option<&PersistentData>;

    /// The library of the project, `None` before it used a material.
    fn library(&self) -> Option<&Library>;
}

impl Source for ProjectView {
    fn part(&self, data: DataId) -> Option<&PersistentData> {
        Some(self.open_data_by_id::<ModelingModule>(data)?.persistent)
    }

    fn library(&self) -> Option<&Library> {
        let id = library_in(self)?;
        Some(self.open_data_by_id::<MaterialsModule>(id)?.persistent)
    }
}

/// The tracked view records each read, and what it reads comes from the view it wraps.
impl Source for TrackedProjectView {
    fn part(&self, data: DataId) -> Option<&PersistentData> {
        let _ = self.open_data_by_id::<ModelingModule>(data)?.persistent();
        self.untracked().part(data)
    }

    fn library(&self) -> Option<&Library> {
        // Records that the library may still be created.
        let _ = self.open_data_by_type::<MaterialsModule>();
        let id = library_in(self.untracked())?;
        let _ = self.open_data_by_id::<MaterialsModule>(id)?.persistent();
        self.untracked().library()
    }
}

/// A part and the library as an open Material dialog would leave them.
#[derive(Clone, Debug)]
pub struct Preview(Arc<(DataId, PersistentData, Library)>);

impl Preview {
    #[must_use]
    pub fn new(data: DataId, part: PersistentData, library: Library) -> Self {
        Self(Arc::new((data, part, library)))
    }

    #[must_use]
    pub fn library(&self) -> &Library {
        &self.0 .2
    }
}

/// Two previews are the same when they come from the same change.
impl PartialEq for Preview {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// `source` as it is after `preview`.
pub struct Previewed<'a, S> {
    pub source: &'a S,
    pub preview: Option<&'a Preview>,
}

impl<S: Source> Source for Previewed<'_, S> {
    fn part(&self, data: DataId) -> Option<&PersistentData> {
        let stored = self.source.part(data);
        self.preview
            .filter(|preview| preview.0 .0 == data)
            .map(|preview| &preview.0 .1)
            .or(stored)
    }

    fn library(&self) -> Option<&Library> {
        let stored = self.source.library();
        self.preview.map(Preview::library).or(stored)
    }
}

/// Why the mass of bodies is not known.
#[derive(Clone, Debug, PartialEq)]
pub enum Unweighed {
    /// A body has no material. The part to set one in.
    NoMaterial(DataId),
    /// The material of a body has no density.
    NoDensity(Arc<Material>),
    /// No part of the project owns a solid, or there is none.
    Unowned,
}

/// The density in kg/m³ of each of `bodies`.
///
/// # Errors
/// Returns why the first body without one has none.
pub fn densities(bodies: &[Option<Arc<Resolved>>]) -> Result<Vec<f64>, Unweighed> {
    if bodies.is_empty() {
        return Err(Unweighed::Unowned);
    }
    let density = |body: &Option<Arc<Resolved>>| {
        let body = body.as_ref().ok_or(Unweighed::Unowned)?;
        let material = body
            .material
            .as_ref()
            .ok_or(Unweighed::NoMaterial(body.part))?;
        material
            .valid_density()
            .ok_or_else(|| Unweighed::NoDensity(Arc::clone(material)))
    };
    bodies.iter().map(density).collect()
}

/// The id of the library `view` holds, `None` before the project used a material.
#[must_use]
pub fn library_in(view: &ProjectView) -> Option<DataId> {
    view.open_data_by_type::<MaterialsModule>()
        .map(|data| data.id)
        .filter(|id| view.purpose_of(*id) == Some(fixed::MATERIAL_LIBRARY))
        .min()
}

/// One body of a built model with the material it has.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    /// The part the body is of, whose data holds its assignment.
    pub part: DataId,
    pub body: BodyId,
    /// The entry the material comes from.
    pub from: BodyMaterial,
    /// The material, also a deleted one. `None` for no material and for one the library lacks.
    pub material: Option<Arc<Material>>,
    /// The color an imported file gives the body, which shows while it has no material.
    pub file_color: Option<FileColor>,
    /// Name of the file the body, or the one it came from, was imported from.
    file: Option<Arc<str>>,
}

impl Resolved {
    /// How the body looks: as its material, else in the color of its file. `None` for neither.
    #[must_use]
    pub fn look(&self) -> Option<Look> {
        self.material
            .as_ref()
            .map(|material| material.look)
            .or_else(|| Some(Look::of_file(self.file_color.as_ref()?.color)))
    }

    /// The color of the file, while the body shows it.
    #[must_use]
    pub fn shown_file_color(&self) -> Option<&FileColor> {
        self.file_color.as_ref().filter(|_| self.material.is_none())
    }

    /// Whether the body names a material the library does not hold.
    #[must_use]
    pub const fn missing(&self) -> bool {
        self.material.is_none() && self.from.material().is_some()
    }
}

/// The bodies of `model`, the built or shown model of `data`, in the order its mesh numbers
/// them, hidden ones included. `None` for a solid no part of the project owns.
#[must_use]
pub fn of_bodies(
    source: &impl Source,
    data: DataId,
    model: &BuiltModel,
) -> Vec<Option<Arc<Resolved>>> {
    let mut resolver = Resolver::of(source);
    if model.occurrences.is_empty() {
        return resolver.part(data, model);
    }
    model
        .occurrences
        .iter()
        .flat_map(|o| in_color(&resolver.placed(o.data, &o.source), o.file_color.as_ref()))
        .collect()
}

/// The bodies of `model`, the built or shown model of `data`, in the order of the solids of its
/// shape. `None` for a solid no part of the project owns.
#[must_use]
pub fn of_solids(
    source: &impl Source,
    data: DataId,
    model: &Arc<BuiltModel>,
) -> Vec<Option<Arc<Resolved>>> {
    Resolver::of(source).by_shape(data, model)
}

/// The materials of the solids `occurrence` places, in the color an imported file gives it.
#[must_use]
pub fn of_occurrence(source: &impl Source, occurrence: &Occurrence) -> Vec<Option<Arc<Resolved>>> {
    let bodies = Resolver::of(source).by_shape(occurrence.data, &occurrence.source);
    in_color(&bodies, occurrence.file_color.as_ref())
}

/// The parts of `new` whose bodies may draw in other colors than in `old`, an earlier view of
/// the same project: another assignment, or another color of a material they name.
#[must_use]
pub fn recolored(old: &ProjectView, new: &ProjectView) -> Vec<DataId> {
    let color = |view: &ProjectView, id| Some(view.library()?.get(id)?.look.base_color);
    new.open_data_by_type::<ModelingModule>()
        .filter(|part| {
            let now = part.persistent.body_materials();
            old.part(part.id).is_some_and(|before| {
                before.body_materials() != now
                    || now
                        .iter()
                        .filter_map(|(_, material)| *material)
                        .any(|id| color(old, id) != color(new, id))
            })
        })
        .map(|part| part.id)
        .collect()
}

/// The bodies of a model, `None` for a solid no part of the project owns.
type Bodies = Vec<Option<Arc<Resolved>>>;

/// `bodies` as a placement shows them that an imported file gives `color`, which bodies modeled
/// in the placed part don't take.
fn in_color(bodies: &[Option<Arc<Resolved>>], color: Option<&FileColor>) -> Bodies {
    let Some(color) = color else {
        return bodies.to_vec();
    };
    bodies
        .iter()
        .map(|body| {
            let body = body.as_ref()?;
            if body.file.as_deref() != Some(&*color.file) {
                return Some(Arc::clone(body));
            }
            Some(Arc::new(Resolved {
                file_color: Some(color.clone()),
                ..(**body).clone()
            }))
        })
        .collect()
}

/// The steps of a part that import a file, with its name.
fn imports(part: &PersistentData) -> HashMap<Uuid, Arc<str>> {
    part.steps()
        .iter()
        .filter_map(|step| match &step.operation {
            ModelingOperation::Import(import) => Some((step.id, import.file_name.as_str().into())),
            _ => None,
        })
        .collect()
}

struct Resolver<'a, S> {
    source: &'a S,
    library: HashMap<Uuid, Arc<Material>>,
    /// The bodies of each placed model by its data and address, in the order a mesh numbers them.
    sources: HashMap<(DataId, usize), Arc<Bodies>>,
}

impl<'a, S: Source> Resolver<'a, S> {
    fn of(source: &'a S) -> Self {
        let materials = source.library().map_or(&[][..], Library::materials);
        Self {
            source,
            library: materials
                .iter()
                .map(|m| (m.id, Arc::new(m.clone())))
                .collect(),
            sources: HashMap::new(),
        }
    }

    /// The bodies of a part's `model`.
    fn part(&self, data: DataId, model: &BuiltModel) -> Bodies {
        let Some(part) = self.source.part(data) else {
            return vec![None; model.shape_bodies().len()];
        };
        let imports = imports(part);
        model
            .shape_bodies()
            .iter()
            .map(|body| {
                let from = part.body_material(model, &body.id);
                let material = from
                    .material()
                    .and_then(|id| self.library.get(&id))
                    .cloned();
                Some(Arc::new(Resolved {
                    part: data,
                    body: body.id.clone(),
                    from,
                    material,
                    file_color: body.file_color.clone(),
                    file: imports.get(&model.first_of(&body.id).step).cloned(),
                }))
            })
            .collect()
    }

    /// The bodies of `model` as a mesh placing it numbers them: a part's in its own order, an
    /// assembly's solids in the order of its shape.
    fn placed(&mut self, data: DataId, model: &Arc<BuiltModel>) -> Arc<Bodies> {
        let key = (data, Arc::as_ptr(model).addr());
        if let Some(bodies) = self.sources.get(&key) {
            return Arc::clone(bodies);
        }
        let bodies = Arc::new(if model.occurrences.is_empty() {
            self.part(data, model)
        } else {
            let mut at = HashMap::new();
            let shown = model.occurrences.iter().filter(|o| o.shown);
            for (occurrence, shape) in shown.zip(model.shape.children()) {
                let bodies = self.by_shape(occurrence.data, &occurrence.source);
                let bodies = in_color(&bodies, occurrence.file_color.as_ref());
                for (solid, body) in shape.solids().iter().zip(bodies) {
                    at.insert(solid.identity_hash(), body);
                }
            }
            model
                .shape
                .solids()
                .iter()
                .map(|solid| at.get(&solid.identity_hash())?.clone())
                .collect()
        });
        self.sources.insert(key, Arc::clone(&bodies));
        bodies
    }

    /// The bodies of `model` in the order of the solids of its shape, which placing it keeps.
    fn by_shape(&mut self, data: DataId, model: &Arc<BuiltModel>) -> Bodies {
        let bodies = self.placed(data, model);
        if !model.occurrences.is_empty() {
            return bodies.to_vec();
        }
        let at: HashMap<u64, usize> = model
            .shape_bodies()
            .iter()
            .enumerate()
            .map(|(index, body)| (body.shape.identity_hash(), index))
            .collect();
        model
            .shape
            .solids()
            .iter()
            .map(Shape::identity_hash)
            .map(|solid| bodies.get(*at.get(&solid)?)?.clone())
            .collect()
    }
}

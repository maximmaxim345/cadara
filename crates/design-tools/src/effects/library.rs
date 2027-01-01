//! What the commands on materials may write in the library, and in the Parts a deleted one leaves.
use super::{id, Allowed, DataEffects, Effects, Field, Item, Target, Value};
use design_commands::part_edit::Edit;
use materials::{built_in, library_in, Library};
use modeling_module::ModelingModule;
use project::ProjectView;
use uuid::Uuid;

pub(super) fn effects(
    view: &ProjectView,
    document: Uuid,
    edit: &Edit,
    seed: Uuid,
) -> Option<Effects> {
    let held = library_in(view).and_then(|data| materials::library(view, data));
    let named = |name: &str| Value::Text(name.to_owned());
    let mut cleared = Vec::new();
    let library = match edit {
        Edit::AddMaterial { name, .. } => {
            vec![Allowed::create(Item::Material, Target::Id(seed)).value(named(name.trim()))]
        }
        Edit::UseMaterial { material } => {
            let name = built_in(*material).map(|material| material.name);
            let name = name.or_else(|| Some(&*held?.get(*material)?.name))?;
            vec![Allowed::create(Item::Material, Target::Id(*material)).value(named(name))]
        }
        Edit::EditMaterial { material, .. } => {
            let material = listed(held?, id(material)?)?;
            let values = edit.material_values()?;
            let edit = |field| Allowed::edit(Item::Material, field, Target::Id(material));
            let fields = [
                values.color.map(|_| Field::Color),
                values.metalness.map(|_| Field::Metalness),
                values.roughness.map(|_| Field::Roughness),
                values.density_kg_m3.map(|_| Field::Density),
            ];
            let name = values
                .name
                .map(|name| edit(Field::Name).value(named(name.trim())));
            name.into_iter()
                .chain(fields.into_iter().flatten().map(edit))
                .collect()
        }
        Edit::DeleteMaterial { material } => {
            let material = listed(held?, id(material)?)?;
            cleared = clears(view, material);
            vec![Allowed::remove(Item::Material, Target::Id(material))]
        }
        _ => return None,
    };
    Some(Effects {
        document,
        data: Vec::new(),
        library: library.into_iter().map(Allowed::once).collect(),
        created: None,
        kept: None,
        cleared,
    })
}

fn listed(library: &Library, material: Uuid) -> Option<Uuid> {
    library.get(material).filter(|held| !held.deleted)?;
    Some(material)
}

fn clears(view: &ProjectView, material: Uuid) -> Vec<DataEffects> {
    let parts = view.open_data_by_type::<ModelingModule>();
    parts
        .filter_map(|part| {
            let given = part.persistent.body_materials().iter();
            let bodies = given.filter(|(_, held)| *held == Some(material));
            let bodies: Vec<_> = bodies.map(|(body, _)| body.step).collect();
            let write = Allowed::edit(
                Item::Body,
                Field::Material,
                Target::OneOf(bodies.iter().copied().collect()),
            );
            let write = write.value(Value::Material(None)).most(bodies.len());
            (!bodies.is_empty()).then(|| DataEffects::new::<ModelingModule>(part.id, vec![write]))
        })
        .collect()
}

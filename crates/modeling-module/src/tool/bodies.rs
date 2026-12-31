//! Edits of the bodies a part shows: their names and how they are laid flat. Both write under the
//! id a body had when it was changed first, so it never has two entries.

use super::Writes;
use crate::body::{Body, BodyId};
use crate::built_model::BuiltModel;
use crate::flat_pattern::FlatPattern;
use crate::persistent_data::{ModelingTransaction, PersistentData, RenameBody};
use crate::topo::name::TopoRef;
use occara::shape::{Face, Shape};

/// The name the body `id` of `model` shows: the one given to it, else its default name.
#[must_use]
pub fn title(data: &PersistentData, model: Option<&BuiltModel>, id: &BodyId) -> String {
    let name = model.map_or_else(|| data.body_name(id), |model| data.body_name_in(model, id));
    name.map(str::to_owned)
        .or_else(|| {
            let body = model?.bodies.iter().find(|b| b.id == *id)?;
            Some(Body::default_name(body))
        })
        .unwrap_or_default()
}

/// Names the body `id` of `model` `name`, nothing when it shows that name.
#[must_use]
pub fn rename(
    data: &PersistentData,
    model: Option<&BuiltModel>,
    id: &BodyId,
    name: &str,
) -> Writes {
    let mut writes = Writes::new();
    if title(data, model, id) != name {
        let named = model.and_then(|model| data.named_as(model, id));
        writes.persistent(ModelingTransaction::RenameBody(RenameBody {
            id: named.map_or(id, |(named, _)| named).clone(),
            new_name: name.to_owned(),
        }));
    }
    writes
}

/// The face of the body `shape` of `model` that the base face `base` of a flat pattern stands for,
/// also one that took its place. `None` when it is gone or on another body.
#[must_use]
pub fn base_face(model: &BuiltModel, shape: &Shape, base: &TopoRef) -> Option<Face> {
    let found = model.names.resolve_single(base)?;
    let mut faces = shape.faces();
    let held = faces.any(|face| Shape::from_face(&face).is_same(found));
    held.then(|| found.as_face()).flatten()
}

/// What found the base face `base` of a flat pattern in `model`, its neighbors or its position, when
/// its name is gone. `None` for a face that still has its name.
#[must_use]
pub fn base_repaired_by(model: &BuiltModel, base: &TopoRef) -> Option<&'static str> {
    let names = &model.names;
    if names.repaired_by_neighbors(base) {
        Some("neighbors")
    } else {
        names.found_by_fingerprint(base).then_some("position")
    }
}

/// Lays the body `id` of `model` flat as `pattern` from now on, nothing when it already is.
#[must_use]
pub fn lay_flat(
    data: &PersistentData,
    model: &BuiltModel,
    id: &BodyId,
    pattern: &FlatPattern,
) -> Writes {
    let default = FlatPattern::default();
    let saved = data.flat_pattern_in(model, id);
    let mut writes = Writes::new();
    if saved.map_or(&default, |(_, saved)| saved) != pattern {
        writes.persistent(ModelingTransaction::SetFlatPattern {
            body: saved.map_or(id, |(body, _)| body).clone(),
            pattern: (*pattern != default).then(|| Box::new(pattern.clone())),
        });
    }
    writes
}

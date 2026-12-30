//! Edits of the bodies a part shows: their names and how they are laid flat. Both write under the
//! id a body had when it was changed first, so it never has two entries.

use super::Writes;
use crate::body::{Body, BodyId};
use crate::built_model::BuiltModel;
use crate::flat_pattern::FlatPattern;
use crate::persistent_data::{ModelingTransaction, PersistentData, RenameBody};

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

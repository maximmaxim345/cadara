//! Resolve the desktop's evidence against the Part as it stands at this
//! operation in the batch, before constructing the same draft as a manual pick.
use super::super::inspection::{GeometryKey, Inspection, Source};
use super::{create_feature, Edit, Error, ModelingOperation, Tx};
use model_cache::ModelCache;
use modeling_module::{
    operation::{
        chamfer::{Chamfer, ChamferTarget},
        fillet::{Fillet, FilletTarget},
        shell::Shell,
    },
    topo::name::SubshapeKind,
    ModelingModule,
};
use project::{DocumentId, ProjectView};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

/// Prepare a new feature from handles bound to this grant by the host.
///
/// # Errors
/// Reject missing, stale, ambiguous or repeated picks, including a change
/// to the same Part earlier in the batch.
pub fn plan_selected(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    edit: &Edit,
    seed: Uuid,
    keys: &BTreeMap<Uuid, GeometryKey>,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    if seed.is_nil() || !edit.valid() {
        return Err(Error::Invalid);
    }
    let kind = match edit {
        Edit::Fillet { .. } | Edit::Chamfer { .. } => SubshapeKind::Edge,
        Edit::Shell { .. } => SubshapeKind::Face,
        _ => return Err(Error::Invalid),
    };
    let root = DocumentId::from_uuid(document);
    let data = view.open_document(root).ok_or(Error::Stale)?.primary();
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .ok_or(Error::Invalid)?
        .persistent;
    let inspection =
        Inspection::open(view, cache, root, Source::Definition(data)).map_err(|_| Error::Stale)?;
    let mut picks = Vec::new();
    for selection in edit.selections() {
        if selection.document != document {
            return Err(Error::Stale);
        }
        let key = keys.get(&selection.id).ok_or(Error::Stale)?;
        let placed = inspection
            .placed_subshape(key, kind)
            .map_err(|_| Error::Stale)?;
        if picks.contains(&placed) {
            return Err(Error::Invalid);
        }
        picks.push(placed);
    }
    let (name, operation) = match edit {
        Edit::Fillet {
            name, radius_mm, ..
        } => (
            name,
            ModelingOperation::Fillet(Fillet::new(*radius_mm, FilletTarget::Edges(picks))),
        ),
        Edit::Chamfer {
            name, distance_mm, ..
        } => (
            name,
            ModelingOperation::Chamfer(Chamfer::new(*distance_mm, ChamferTarget::Edges(picks))),
        ),
        Edit::Shell {
            name, thickness_mm, ..
        } => (
            name,
            ModelingOperation::Shell(Shell {
                thickness: -*thickness_mm,
                faces: picks,
            }),
        ),
        _ => return Err(Error::Invalid),
    };
    let writes = create_feature(part, seed, name, operation)?;
    Ok((writes, seed, json!({"object":seed})))
}

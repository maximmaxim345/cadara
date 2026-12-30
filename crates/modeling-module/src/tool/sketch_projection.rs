//! What the Project tool of a sketch decides: which edges of the model it draws into the sketch,
//! where they stay projections that follow the model.

use crate::built_model::BuiltModel;
use crate::operation::sketch::{Sketch, SketchChange, SketchEntity};
use crate::topo::name::{SubshapeKind, TopoName, TopoRef};
use std::sync::Arc;
use uuid::Uuid;

/// What projects the edges `picks` name and those around the faces they name into `sketch` of step
/// `step`, an edge it holds already only once. Then why some of `picks` can't be projected.
pub fn project(
    sketch: &Sketch,
    step: Uuid,
    built: &BuiltModel,
    picks: impl IntoIterator<Item = (SubshapeKind, TopoRef)>,
    mut new_id: impl FnMut() -> Uuid,
) -> (Vec<SketchChange>, Vec<String>) {
    let held = sketch.entities.iter().filter_map(|(_, e)| match e {
        SketchEntity::Projected { reference } => Some(reference.name.clone()),
        _ => None,
    });
    let mut names: Vec<TopoName> = held.collect();
    let (mut changes, mut refusals) = (Vec::new(), Vec::new());
    for (kind, reference) in picks {
        let edges = match kind {
            SubshapeKind::Face => built.face_edge_refs(&reference),
            _ => vec![reference],
        };
        let refusal = edges
            .iter()
            .find_map(|edge| built.projection_error(edge, step));
        if let Some(refusal) = refusal {
            refusals.push(refusal.to_string());
            continue;
        }
        for edge in edges {
            if !names.contains(&edge.name) {
                names.push(edge.name.clone());
                changes.push(SketchChange::AddEntity {
                    id: new_id(),
                    entity: SketchEntity::Projected {
                        reference: Arc::new(edge),
                    },
                });
            }
        }
    }
    (changes, refusals)
}

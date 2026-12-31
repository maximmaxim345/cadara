//! Edits of a sketch that History cannot check afterwards. It only has the writes of a batch and
//! the state before it, so the host refuses what those alone do not prove. Say why instead.
use super::{problem, Error};
use desktop_mcp::policy::sketch_edit::Edit;
use modeling_module::{
    operation::{
        sketch::{Sketch, SketchChange, SketchEntity},
        sketch_spline::SplinePoint,
        ModelingChange, ModelingOperation,
    },
    persistent_data::{ModelingTransaction, PersistentData},
};
use texts::untranslated;
use uuid::Uuid;

/// Refuses the `writes` that `edit`, which moves geometry of `part`, may not make. `original` is
/// the Part before the batch.
pub fn check(
    original: Option<&PersistentData>,
    part: &PersistentData,
    edit: &Edit,
    writes: &[ModelingTransaction],
) -> Result<(), Error> {
    if !matches!(edit, Edit::Transform { .. }) {
        return Ok(());
    }
    let reason = writes.iter().find_map(|write| {
        let ModelingTransaction::Edit {
            step_id,
            change: ModelingChange::Sketch(change),
        } = write
        else {
            return None;
        };
        let before = original.and_then(|part| sketch(part, *step_id));
        refusal(before, sketch(part, *step_id)?, change)
    });
    reason.map_or(Ok(()), |reason| Err(problem(reason)))
}

fn sketch(part: &PersistentData, id: Uuid) -> Option<&Sketch> {
    let step = part.steps().iter().find(|step| step.id == id)?;
    match &step.operation {
        ModelingOperation::Sketch(sketch) => Some(sketch),
        _ => None,
    }
}

fn refusal(
    original: Option<&Sketch>,
    sketch: &Sketch,
    change: &SketchChange,
) -> Option<&'static str> {
    match change {
        SketchChange::SetPolygon { id, polygon } if sketch.polygon(*id).is_none() => {
            let mut before = original.iter().flat_map(|sketch| &sketch.polygons);
            let had = before.any(|(_, p)| p.sides == polygon.sides && p.fit == polygon.fit);
            (!had).then(|| {
                untranslated("Copy a polygon in a batch after the one that made it.")
            })
        }
        SketchChange::SetPolygon { .. } => Some(untranslated(
            "This takes a polygon over to another center, which only the window of the app can do. Move everything on that point together.",
        )),
        SketchChange::AddEntity {
            entity: SketchEntity::Spline { through, .. },
            ..
        } => {
            let plain = through.iter().all(|p| *p == SplinePoint::new(p.point));
            (!plain || !(3..=16).contains(&through.len())).then(|| {
                untranslated(
                    "Only a spline through 3 to 16 points without tangent arms can be copied here. Copy this one in the window of the app.",
                )
            })
        }
        _ => None,
    }
}

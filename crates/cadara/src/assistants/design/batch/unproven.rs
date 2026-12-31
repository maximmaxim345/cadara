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

/// Refuses the `writes` that `edit`, which deletes or moves geometry of `part`, may not make yet.
pub fn check(
    part: &PersistentData,
    edit: &Edit,
    writes: &[ModelingTransaction],
) -> Result<(), Error> {
    if !matches!(edit, Edit::Delete { .. } | Edit::Transform { .. }) {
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
        let step = part.steps().iter().find(|step| step.id == *step_id)?;
        let ModelingOperation::Sketch(sketch) = &step.operation else {
            return None;
        };
        refusal(sketch, change)
    });
    reason.map_or(Ok(()), |reason| Err(problem(reason)))
}

fn refusal(sketch: &Sketch, change: &SketchChange) -> Option<&'static str> {
    match change {
        SketchChange::DeletePolygon { id } => {
            let polygon = sketch.polygon(*id)?;
            sketch.point_position(polygon.center).map(|_| {
                untranslated("A polygon can only be deleted in the window of the app so far.")
            })
        }
        SketchChange::SetPolygon { id, .. } if sketch.polygon(*id).is_none() => {
            Some(untranslated(
                "A polygon can only be copied in the window of the app so far. Draw another one with regular_polygon instead.",
            ))
        }
        SketchChange::SetPolygon { .. } => Some(RECENTERED),
        SketchChange::SetPattern { id, pattern } => {
            let same = sketch.pattern(*id).is_some_and(|stored| {
                stored.sources == pattern.sources
                    && stored.kind.references() == pattern.kind.references()
            });
            (!same).then(|| {
                untranslated(
                    "This takes the curves of a pattern off a point its copies hold to, which only the window of the app can do so far. Move everything on that point together.",
                )
            })
        }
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

const RECENTERED: &str = untranslated(
    "This takes a polygon over to another center, which only the window of the app can do. Move everything on that point together.",
);

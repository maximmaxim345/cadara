//! What an edit did to its Part, in the words of the model: why a step fails, and whether a new
//! step left the Part as it was.
use super::{
    names::{named, Names},
    pattern_changes::active,
    BuiltModel, Error, ModelingOperation,
};
use crate::inspection::build;
use model_cache::ModelCache;
use modeling_module::ModelingModule;
use occara::shape::Shape;
use project::{DataId, ProjectView};
use std::{collections::BTreeSet, sync::Arc};
use texts::untranslated;
use uuid::Uuid;

/// Sizes in millimeters closer than this are the same.
const SAME_MM: f64 = 1e-5;
/// Areas and volumes closer than this part of them are the same.
const SAME_PART: f64 = 1e-8;

/// What the model says against the step `id`, or why another step of the Part fails.
#[must_use]
pub fn complaint(view: &ProjectView, data: DataId, model: &BuiltModel, id: Uuid) -> Option<String> {
    let part = view.open_data_by_id::<ModelingModule>(data)?.persistent;
    let names = Names::of(view, data);
    let of = |step: &Uuid| *step == id;
    if let Some(error) = model.errors.iter().find(|error| of(&error.step)) {
        return Some(names.says(&error.to_string()));
    }
    if let Some(error) = model.errors.first() {
        let says = names.says(&error.to_string());
        return Some(named(part, error.step, &says));
    }
    said(model, id).map(|message| names.says(&message))
}

/// The first warning about the step `id`, else the first note.
fn said(model: &BuiltModel, id: Uuid) -> Option<String> {
    let warning = model.warnings.iter().find(|warning| warning.step == id);
    let note = || model.notes.iter().find(|note| note.step == id);
    warning
        .map(|warning| warning.message.clone())
        .or_else(|| note().map(|note| note.message.clone()))
}

/// Whether a step of `operation` is there to change bodies, not only to help other steps.
const fn shapes_bodies(operation: &ModelingOperation) -> bool {
    use ModelingOperation as O;
    match operation {
        O::Sketch(_) | O::Datum(_) | O::ReferenceImage(_) => false,
        O::Extrude(_)
        | O::Fillet(_)
        | O::Chamfer(_)
        | O::Hole(_)
        | O::Shell(_)
        | O::Revolve(_)
        | O::Sweep(_)
        | O::Loft(_)
        | O::Pattern(_)
        | O::Move(_)
        | O::Import(_)
        | O::Combine(_)
        | O::Coil(_)
        | O::Split(_)
        | O::Gear(_)
        | O::Rib(_)
        | O::Draft(_)
        | O::DeleteFace(_)
        | O::OffsetFace(_)
        | O::MoveFace(_)
        | O::Thicken(_)
        | O::Lid(_)
        | O::ContourFlange(_)
        | O::Flange(_)
        | O::ConvertToSheet(_)
        | O::Scale(_)
        | O::Thread(_) => true,
    }
}

/// The steps of `made` that leave the Part `data` as it stands in `view` the way it was before
/// them, with what to report about each. One that is suppressed or gone is none of them.
///
/// # Errors
/// Fails when the Part cannot be built.
pub fn without_effect(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    data: DataId,
    made: &BTreeSet<Uuid>,
) -> Result<Vec<(Uuid, String)>, Error> {
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .ok_or(Error::Stale)?
        .persistent;
    let mut found = Vec::new();
    // The Part before the step that follows the one to check, the whole Part after the last one.
    let mut next = None;
    let mut before_next = None;
    for step in active(part).rev() {
        if made.contains(&step.id) && shapes_bodies(&step.operation) {
            let after = match (before_next.take(), next) {
                (Some(model), _) => model,
                (None, Some(next)) => Arc::new(boundary(cache, view, data, next)?),
                (None, None) => build(cache, view, data)?,
            };
            let before = Arc::new(boundary(cache, view, data, step.id)?);
            let message = unchanged(&before, &after, step.id);
            found.extend(message.map(|message| (step.id, message)));
            before_next = Some(before);
        } else {
            before_next = None;
        }
        next = Some(step.id);
    }
    if !found.is_empty() {
        let names = Names::of(view, data);
        for (_, message) in &mut found {
            *message = names.says(message);
        }
    }
    Ok(found)
}

fn boundary(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    data: DataId,
    step: Uuid,
) -> Result<BuiltModel, Error> {
    // The walk of the whole Part is what each boundary takes its steps from.
    build(cache, view, data)?;
    cache.before_step(view, data, step).ok_or(Error::Stale)
}

/// What the model says of the new step `id` when `after` has the same bodies as `before`, `None`
/// when they differ or the step fails, which has a report of its own.
fn unchanged(before: &BuiltModel, after: &BuiltModel, id: Uuid) -> Option<String> {
    if after.errors.iter().any(|error| error.step == id) || !same_bodies(before, after) {
        return None;
    }
    Some(
        said(after, id)
            .unwrap_or_else(|| untranslated("This step changes nothing in the Part.").to_owned()),
    )
}

fn same_bodies(before: &BuiltModel, after: &BuiltModel) -> bool {
    if before.body_count() != after.body_count() || before.threads.len() != after.threads.len() {
        return false;
    }
    if before.shape.is_null() || after.shape.is_null() {
        return before.shape.is_null() == after.shape.is_null();
    }
    let (Some(old), Some(new)) = (before.bounds(), after.bounds()) else {
        return false;
    };
    if !near(&old.0, &new.0) || !near(&old.1, &new.1) {
        return false;
    }
    let (Some(old), Some(new)) = (before.shape.measures(), after.shape.measures()) else {
        return false;
    };
    close(old.area, new.area)
        && close(old.volume, new.volume)
        && near(&old.center, &new.center)
        && same_faces(&before.shape, &after.shape)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= SAME_PART * (a.abs() + b.abs()).max(1.0)
}

fn near(a: &[f64; 3], b: &[f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= SAME_MM)
}

/// Whether each face lies where one of the other shape does. A body turned onto itself or mirrored
/// can keep every total. A step that only cuts faces apart changes their number, not the bodies.
fn same_faces(before: &Shape, after: &Shape) -> bool {
    let faces = |shape: &Shape| {
        let faces = shape.faces().map(|face| face.centroid_and_area());
        faces.collect::<Option<Vec<_>>>()
    };
    let (Some(old), Some(mut new)) = (faces(before), faces(after)) else {
        return false;
    };
    old.len() != new.len()
        || old.iter().all(|(center, area)| {
            let same = |other: &([f64; 3], f64)| near(center, &other.0) && close(*area, other.1);
            let found = new.iter().position(same);
            found.map(|index| new.swap_remove(index)).is_some()
        })
}

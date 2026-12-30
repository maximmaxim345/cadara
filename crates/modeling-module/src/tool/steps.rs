//! Edits of the steps in the Design tree: renaming, suppressing and deleting them.

use super::Writes;
use crate::persistent_data::{Delete, ModelingTransaction, PersistentData, Rename};
use crate::session_data::{SessionChange, SessionData};
use uuid::Uuid;

/// Why a step was not renamed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", texts::untranslated("The part does not hold the step."))]
pub struct StepGone;

/// Names the step `id` `name`, nothing when it has that name.
///
/// # Errors
/// When the part holds no such step.
pub fn rename(data: &PersistentData, id: Uuid, name: &str) -> Result<Writes, StepGone> {
    let step = data.steps().iter().find(|s| s.id == id).ok_or(StepGone)?;
    let mut writes = Writes::new();
    if step.name != name {
        writes.persistent(ModelingTransaction::Rename(Rename {
            id,
            new_name: name.to_owned(),
        }));
    }
    Ok(writes)
}

/// Suppresses the steps `ids` or builds them again, leaving out those that are so already. A
/// folder is written whole once one of its steps changes, so its undo entry can name it.
#[must_use]
pub fn suppress(data: &PersistentData, ids: &[Uuid], suppressed: bool) -> Writes {
    let steps = data.steps().iter();
    let mut changed: Vec<Uuid> = steps
        .filter(|s| ids.contains(&s.id) && s.suppressed != suppressed)
        .map(|s| s.id)
        .collect();
    if !changed.is_empty() && data.folders().iter().any(|f| f.steps == *ids) {
        changed = ids.to_vec();
    }
    let mut writes = Writes::new();
    for step_id in changed {
        writes.persistent(ModelingTransaction::Suppress {
            step_id,
            suppressed,
        });
    }
    writes
}

/// Deletes the steps `ids`, first leaving the sketch being edited when it is one of them. Asking
/// about the steps that use them ([`PersistentData::dependents`]) is up to the caller.
#[must_use]
pub fn delete(data: &PersistentData, session: &SessionData, ids: &[Uuid]) -> Writes {
    let mut writes = Writes::new();
    if session.active_sketch.is_some_and(|id| ids.contains(&id)) {
        writes.session(SessionChange::LeaveSketch);
    }
    for step in data.steps().iter().filter(|s| ids.contains(&s.id)) {
        writes.persistent(ModelingTransaction::Delete(Delete {
            id: step.id,
            name: step.name.clone(),
        }));
    }
    writes
}

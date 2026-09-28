//! Feature tree helpers: reorder target computation.

use modeling_module::persistent_data::Step;
use uuid::Uuid;

/// `before` id for moving the step at `index` one slot up.
/// `None` when the move is a no-op (already at the top or out of range).
#[must_use]
pub const fn reorder_up_target(steps: &[Step], index: usize) -> Option<Option<Uuid>> {
    if index == 0 || index >= steps.len() {
        return None;
    }
    Some(Some(steps[index - 1].id))
}

/// `before` id for moving the step at `index` one slot down.
/// `None` when the move is a no-op (already at the end or out of range).
#[must_use]
pub fn reorder_down_target(steps: &[Step], index: usize) -> Option<Option<Uuid>> {
    if index + 1 >= steps.len() {
        return None;
    }
    Some(steps.get(index + 2).map(|s| s.id))
}

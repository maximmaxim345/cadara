//! The rows selected in the Design tree.

use modeling_module::persistent_data::Step;
use std::collections::BTreeSet;
use uuid::Uuid;

/// The steps whose Design tree rows are selected.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowSelection {
    rows: BTreeSet<Uuid>,
    /// The row a range starts from, the last one clicked.
    anchor: Option<Uuid>,
    /// The end of the range Shift+Up and Shift+Down move.
    lead: Option<Uuid>,
    /// `Select more` is on: a plain press adds a row or takes it out.
    more: bool,
}

impl RowSelection {
    /// Only `id` selected.
    pub fn only(id: Uuid) -> Self {
        Self::of([id])
    }

    pub fn of(ids: impl IntoIterator<Item = Uuid>) -> Self {
        let mut rows = Self::default();
        for id in ids {
            rows.add(id);
        }
        rows
    }

    pub fn contains(&self, id: Uuid) -> bool {
        self.rows.contains(&id)
    }

    /// Selects `id` beside the others, keeping the end of the range at it.
    pub fn add(&mut self, id: Uuid) {
        self.rows.insert(id);
        self.anchor = Some(id);
        self.lead = Some(id);
    }

    /// Adds `id` or takes it out.
    pub fn toggle(&mut self, id: Uuid) {
        let held = self.contains(id);
        self.add(id);
        if held {
            self.rows.remove(&id);
        }
    }

    /// Takes out the rows of steps that are not among `steps`, and ends the selection with the
    /// last one.
    pub fn keep(&mut self, steps: &[Step]) {
        self.rows.retain(|id| steps.iter().any(|s| s.id == *id));
        if self.rows.is_empty() {
            *self = Self::default();
        }
    }

    /// Selects the rows of `steps` from the last one clicked to `to`, only `to` when none was.
    pub fn extend(&mut self, steps: &[Step], to: Uuid) {
        let place = |id: Uuid| steps.iter().position(|s| s.id == id);
        let Some(end) = place(to) else {
            return;
        };
        let (anchor, start) = self
            .anchor
            .and_then(|id| Some((id, place(id)?)))
            .unwrap_or((to, end));
        self.rows = steps[start.min(end)..=start.max(end)]
            .iter()
            .map(|s| s.id)
            .collect();
        self.anchor = Some(anchor);
        self.lead = Some(to);
    }

    pub const fn lead(&self) -> Option<Uuid> {
        self.lead
    }

    pub const fn more(&self) -> bool {
        self.more
    }

    pub const fn set_more(&mut self, more: bool) {
        self.more = more;
    }

    /// The selected ones of `steps` in their order.
    pub fn ids(&self, steps: &[Step]) -> Vec<Uuid> {
        steps
            .iter()
            .map(|s| s.id)
            .filter(|id| self.contains(*id))
            .collect()
    }

    /// The selected one of `steps`, `None` while several or none are.
    pub fn one(&self, steps: &[Step]) -> Option<Uuid> {
        match self.ids(steps)[..] {
            [id] => Some(id),
            _ => None,
        }
    }
}

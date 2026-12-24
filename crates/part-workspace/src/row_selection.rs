//! The rows selected in the Design tree.

use modeling_module::persistent_data::Step;
use std::collections::BTreeSet;
use std::ops::Range;
use uuid::Uuid;

/// The steps whose Design tree rows are selected. A folder row selects all its steps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowSelection {
    rows: BTreeSet<Uuid>,
    /// The step or folder of the row a range starts from, the last one clicked.
    anchor: Option<Uuid>,
    /// The end of the range Shift+Up and Shift+Down move.
    lead: Option<Uuid>,
    /// `Select more` is on: a plain press adds a row or takes it out.
    more: bool,
    /// Collapsed folders that stay open while a row in them is selected.
    held: Vec<Uuid>,
}

impl RowSelection {
    /// Only the step `id` selected.
    pub fn only(id: Uuid) -> Self {
        Self::row(id, &[id])
    }

    /// Only the row of the step or folder `id` selected, which stands for `steps`.
    pub fn row(id: Uuid, steps: &[Uuid]) -> Self {
        let mut rows = Self::default();
        rows.add(id, steps);
        rows
    }

    pub fn of(ids: impl IntoIterator<Item = Uuid>) -> Self {
        let mut rows = Self::default();
        for id in ids {
            rows.add(id, &[id]);
        }
        rows
    }

    pub fn contains(&self, id: Uuid) -> bool {
        self.rows.contains(&id)
    }

    pub fn contains_all(&self, steps: &[Uuid]) -> bool {
        steps.iter().all(|id| self.contains(*id))
    }

    /// Selects the row `id` of `steps` beside the others, keeping the end of the range at it.
    pub fn add(&mut self, id: Uuid, steps: &[Uuid]) {
        self.rows.extend(steps);
        self.anchor = Some(id);
        self.lead = Some(id);
    }

    /// Adds the row `id` of `steps` or takes it out.
    pub fn toggle(&mut self, id: Uuid, steps: &[Uuid]) {
        let held = self.contains_all(steps);
        self.add(id, steps);
        if held {
            self.drop_steps(steps);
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

    /// Takes `steps` out.
    pub fn drop_steps(&mut self, steps: &[Uuid]) {
        self.rows.retain(|id| !steps.contains(id));
    }

    /// Selects the rows from the last one clicked to `to`, only `to` when none was. `places`
    /// gives those of the `steps` a row stands for.
    pub fn extend(
        &mut self,
        steps: &[Step],
        places: impl Fn(Uuid) -> Option<Range<usize>>,
        to: Uuid,
    ) {
        let Some(end) = places(to) else {
            return;
        };
        let (anchor, start) = self
            .anchor
            .and_then(|id| Some((id, places(id)?)))
            .unwrap_or_else(|| (to, end.clone()));
        self.rows = steps[start.start.min(end.start)..start.end.max(end.end)]
            .iter()
            .map(|s| s.id)
            .collect();
        self.anchor = Some(anchor);
        self.lead = Some(to);
    }

    /// Keeps the collapsed `folders` open around the rows selected in them.
    pub fn hold(&mut self, folders: Vec<Uuid>) {
        self.held = folders;
    }

    pub fn holds(&self, folder: Uuid) -> bool {
        self.held.contains(&folder)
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

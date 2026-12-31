//! The one check every plan passes: each transaction has to be a write its
//! command declares. The planner has no say in the declaration, and what
//! nothing declares is refused, also when it is new to this file.
use design_tools::{
    commands::Operation,
    effects::{self, Action, Allowed, DataEffects, State, Target, Write},
};
use project::{Change, DocumentId, ProjectView};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// A group of which every write is declared. Only [`declared`] makes one.
pub struct Declared<'a>(&'a [Change]);

impl Declared<'_> {
    pub const fn changes(&self) -> &[Change] {
        self.0
    }
}

/// The IDs of this group so far, to tell what it added from what was there.
struct Ids {
    before: State,
    now: State,
    added: BTreeSet<Uuid>,
    /// As many as a group of this size can use, with some left out.
    derived: BTreeSet<Uuid>,
}

impl Ids {
    fn new(before: State, seed: Uuid, group: usize) -> Self {
        let count = u32::try_from(group * 2 + 16).unwrap_or(u32::MAX);
        let derived = (1..=count).map(|n| Uuid::new_v5(&seed, &n.to_be_bytes()));
        Self {
            now: before.clone(),
            before,
            added: BTreeSet::new(),
            derived: derived.collect(),
        }
    }

    /// Deleting one item can take others along before their own write comes.
    fn there(&self, write: &Write) -> bool {
        self.now.holds(write) || self.before.holds(write) || self.added.contains(&write.id)
    }

    fn fresh(&self, write: &Write) -> bool {
        !write.id.is_nil()
            && !self.added.contains(&write.id)
            && !self.before.taken(write)
            && !self.now.taken(write)
    }

    /// A new item gets the ID of a pattern's copy only where a command names it.
    fn no_copy(&self, write: &Write) -> bool {
        write.action != Action::Create
            || !(self.before.copied(write.id) || self.now.copied(write.id))
    }

    fn covers(&self, allowed: &Allowed, write: &Write) -> bool {
        allowed.action == write.action
            && allowed.item == write.item
            && allowed.within == write.within
            && (allowed.value.is_none() || allowed.value == write.value)
            && match &allowed.target {
                Target::Id(id) => *id == write.id,
                Target::OneOf(ids) => ids.contains(&write.id),
                Target::Derived => self.derived.contains(&write.id) && self.no_copy(write),
                Target::Added => self.added.contains(&write.id),
                Target::Any => self.no_copy(write),
            }
    }
}

/// Hands `group` on when it writes only what `op` declares, in the data of its
/// document the declaration lists. Order and content beyond the declared
/// values are for the checks that plan again.
pub fn declared<'a>(
    view: &ProjectView,
    op: &Operation,
    seed: Uuid,
    group: &'a [Change],
) -> Option<Declared<'a>> {
    let effects = effects::of(view, op, seed)?;
    let document = DocumentId::from_uuid(effects.document);
    let mut open = BTreeMap::new();
    for data in &effects.data {
        if view.owner_of(data.data) != Some(document)
            || view.module_of(data.data) != Some(data.module)
        {
            return None;
        }
        let checked = Checked {
            effects: data,
            ids: Ids::new(State::open(view, data.data)?, seed, group.len()),
            used: vec![0; data.allowed.len()],
        };
        if open.insert(data.data, checked).is_some() {
            return None;
        }
    }
    let covered = !group.is_empty()
        && group.iter().all(|change| {
            let Change::Transaction { id, .. } = change else {
                return false;
            };
            open.get_mut(id).is_some_and(|data| data.takes(change))
        });
    covered.then_some(Declared(group))
}

/// One data the command may write, with what the group wrote in it so far.
struct Checked<'a> {
    effects: &'a DataEffects,
    ids: Ids,
    used: Vec<usize>,
}

impl Checked<'_> {
    fn takes(&mut self, change: &Change) -> bool {
        if change.module() != Some(self.effects.module) {
            return false;
        }
        let ids = &mut self.ids;
        let Some(write) = ids.now.read(change) else {
            return false;
        };
        let known = match write.action {
            Action::Create => ids.fresh(&write),
            Action::Edit(_) | Action::Remove | Action::Reorder => ids.there(&write),
        };
        let allowed = self.effects.allowed.iter();
        let covering = allowed.zip(&mut self.used).find(|(allowed, used)| {
            allowed.most.is_none_or(|most| **used < most) && ids.covers(allowed, &write)
        });
        let (true, Some((_, used))) = (known, covering) else {
            return false;
        };
        *used += 1;
        if write.action == Action::Create {
            ids.added.insert(write.id);
        }
        ids.now.apply(change);
        true
    }
}

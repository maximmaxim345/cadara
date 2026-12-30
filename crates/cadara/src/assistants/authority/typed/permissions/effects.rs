//! The one check every plan passes: each transaction has to be a write its
//! command declares. The planner has no say in the declaration, and what
//! nothing declares is refused, also when it is new to this file.
use design_tools::{
    commands::{Exposure, Operation},
    effects::{self, Action, Allowed, State, Target, Write},
};
use project::{Change, DocumentId, ProjectView};
use std::collections::BTreeSet;
use uuid::Uuid;

/// The reason a command is kept for the windows of the app, if it is.
pub const fn reserved(exposure: Exposure) -> Option<&'static str> {
    match exposure {
        Exposure::Open => None,
        Exposure::Reserved(reason) => Some(reason),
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

    fn covers(&self, allowed: &Allowed, write: &Write, seed: Uuid) -> bool {
        allowed.action == write.action
            && allowed.item == write.item
            && allowed.within == write.within
            && (allowed.value.is_none() || allowed.value == write.value)
            && match &allowed.target {
                Target::Id(id) => *id == write.id,
                Target::OneOf(ids) => ids.contains(&write.id),
                Target::Derived(from) => *from == seed && self.derived.contains(&write.id),
                Target::Added => self.added.contains(&write.id),
                Target::Any => true,
            }
    }
}

/// Whether `group` writes only what `op` declares, in the primary data of its
/// document. Order and content beyond the declared values are for the checks
/// that plan again.
pub fn declared(view: &ProjectView, op: &Operation, seed: Uuid, group: &[Change]) -> bool {
    let Some(effects) = effects::of(view, op, seed) else {
        return false;
    };
    if view.owner_of(effects.data) != Some(DocumentId::from_uuid(effects.document))
        || view.module_of(effects.data) != Some(effects.module)
    {
        return false;
    }
    let Some(state) = State::open(view, effects.data) else {
        return false;
    };
    let mut ids = Ids::new(state, seed, group.len());
    let mut used = vec![0; effects.allowed.len()];
    !group.is_empty()
        && group.iter().all(|change| {
            if !matches!(change, Change::Transaction { id, .. } if *id == effects.data)
                || change.module() != Some(effects.module)
            {
                return false;
            }
            let Some(write) = ids.now.read(change) else {
                return false;
            };
            let known = match write.action {
                Action::Create => ids.fresh(&write),
                Action::Edit(_) | Action::Remove | Action::Reorder => ids.there(&write),
            };
            let covering = effects
                .allowed
                .iter()
                .zip(&mut used)
                .find(|(allowed, used)| {
                    allowed.most.is_none_or(|most| **used < most)
                        && ids.covers(allowed, &write, seed)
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
        })
}

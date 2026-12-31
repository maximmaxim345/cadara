//! A later Part parameter can feed the same formula as a restored one.
//! Undo and Redo must still be able to expose each complete parameter edit.
use super::super::super::permissions::needs_budget;
use super::{
    AssemblyModule, Change, DataId, Error, ModelingModule, ParameterOverrides, PersistentData,
    PlacedSource, ProjectView, Stack, Uuid, P,
};
use design_tools::part_edit::{check_budget_with_host, needs_placement_check};
use modeling_module::expression::names;
use module::DataSection;
use std::collections::{BTreeMap, BTreeSet, HashSet};

pub(super) fn sources(
    ids: &BTreeSet<DataId>,
    before: &ProjectView,
    after: &ProjectView,
    current: &ProjectView,
) -> BTreeSet<DataId> {
    let mut affected = ids.clone();
    // Restoring an override can also restore a formula on a Part that
    // the batch itself did not write.
    for &id in ids {
        let Some(old) = before.open_data_by_id::<AssemblyModule>(id) else {
            continue;
        };
        let written = after.open_data_by_id::<AssemblyModule>(id);
        for item in old.persistent.instances() {
            let placed = written
                .as_ref()
                .and_then(|a| a.persistent.instance(item.id));
            if placed.is_none_or(|p| p.source != item.source || p.overrides != item.overrides) {
                affected.insert(item.source);
            }
        }
    }
    affected.retain(|&id| {
        [before, current].into_iter().any(|view| {
            view.open_data_by_id::<ModelingModule>(id)
                .is_some_and(|p| needs_budget(p.persistent))
        })
    });
    affected
}

struct Group {
    stack: Stack,
    writes: Vec<P>,
}

#[derive(Default)]
pub(super) struct History(BTreeMap<DataId, Vec<Group>>);

impl History {
    pub(super) fn record(
        &mut self,
        stack: Stack,
        group: &[&Change],
        sources: &BTreeSet<DataId>,
        remaining: &mut usize,
    ) -> Result<(), Error> {
        let mut writes = BTreeMap::<_, Vec<_>>::new();
        for (id, tx) in group
            .iter()
            .filter_map(|c| c.transaction::<ModelingModule>())
        {
            if sources.contains(&id) && matches!(tx, P::SetParameter(_) | P::SetExpression { .. }) {
                *remaining = remaining.checked_sub(1).ok_or(Error::TooLarge)?;
                writes.entry(id).or_default().push(tx.clone());
            }
        }
        for (id, writes) in writes {
            self.0.entry(id).or_default().push(Group { stack, writes });
        }
        Ok(())
    }

    pub(super) fn check(
        self,
        before: &ProjectView,
        after: &ProjectView,
        pending: &[(PlacedSource, ParameterOverrides)],
        remaining: &mut usize,
    ) -> Result<(), Error> {
        for (id, groups) in self.0 {
            let original = before
                .open_data_by_id::<ModelingModule>(id)
                .ok_or(Error::Stale)?
                .persistent;
            let tracked = budget_steps(original);
            if tracked.is_empty() {
                continue;
            }
            let empty = ParameterOverrides::default();
            let tables = tables(before, after, id, pending, &empty, *remaining)?;
            let host = model_cache::outer_parameters(before, id);
            let mut projected = original.clone();
            let mut written = after
                .open_data_by_id::<ModelingModule>(id)
                .ok_or(Error::Stale)?
                .persistent
                .clone();
            let mut stacks = BTreeSet::new();
            let mut changed = BTreeSet::new();
            let mut formulas = HashSet::new();
            let inputs = inputs(original, &tracked, &groups, &tables);
            for group in groups {
                let mut relevant = false;
                for tx in group.writes {
                    // The formula reading a parameter can itself have been
                    // written after the batch, including in an earlier Redo.
                    match &tx {
                        P::SetParameter(p) if inputs.contains(&p.name) => {
                            relevant = true;
                            changed.insert(p.name.clone());
                        }
                        P::SetExpression { step_id, input, .. } => {
                            if !tracked.contains(step_id) {
                                continue;
                            }
                            relevant = true;
                            formulas.insert((*step_id, *input));
                        }
                        _ => {}
                    }
                    written.apply(tx.clone());
                    projected.apply(tx);
                }
                if !relevant {
                    continue;
                }
                stacks.insert(group.stack);
                // One stack exposes prefixes. For a single input, its last
                // writer supplies the entire value even across stacks.
                // Independent stacks changing several inputs can expose
                // arbitrary subsets, which cannot be bounded by that replay.
                if stacks.len() > 1 && formulas.len() + changed.len() > 1 {
                    return Err(Error::Stale);
                }
                if projected == *original {
                    continue;
                }
                *remaining = remaining.checked_sub(tables.len()).ok_or(Error::TooLarge)?;
                // Compare the same Redo on both sides of Revert. A newly
                // combined pattern can grow past the limit even when the
                // original desktop pattern had still more copies.
                check_budget_with_host(&written, &projected, &host)?;
                for &(previous, restored) in &tables {
                    let next = projected.overridden(restored);
                    if next != original.overridden(restored) {
                        check_budget_with_host(&written.overridden(previous), &next, &host)?;
                    }
                }
            }
        }
        Ok(())
    }
}

// A profile or path can read numbers from earlier steps. Walk backwards
// once through the timeline, leaving unrelated step formulas alone.
fn budget_steps(part: &PersistentData) -> BTreeSet<Uuid> {
    let mut tracked = BTreeSet::new();
    for step in part.steps().iter().rev().filter(|s| !s.suppressed) {
        if needs_placement_check(&step.operation) || tracked.contains(&step.id) {
            tracked.insert(step.id);
            tracked.extend(step.operation.referenced_steps());
        }
    }
    tracked
}

// Each placement writes a complete table. Consider its original table as
// well as every replacement, even if a different session hid the placement.
fn tables<'a>(
    before: &'a ProjectView,
    after: &'a ProjectView,
    id: DataId,
    pending: &'a [(PlacedSource, ParameterOverrides)],
    empty: &'a ParameterOverrides,
    limit: usize,
) -> Result<Vec<(&'a ParameterOverrides, &'a ParameterOverrides)>, Error> {
    let mut seen = HashSet::new();
    let mut values = Vec::new();
    let mut add = |pair| {
        if seen.insert(pair) {
            if values.len() >= limit {
                return Err(Error::TooLarge);
            }
            values.push(pair);
        }
        Ok(())
    };
    for user in before.users(id) {
        let Some(a) = before.open_data_by_id::<AssemblyModule>(user) else {
            continue;
        };
        for i in a.persistent.instances().iter().filter(|i| i.source == id) {
            let item = PlacedSource {
                assembly: user,
                instance: i.id,
                source: id,
            };
            let previous = item.overrides(after).unwrap_or(empty);
            if !previous.is_empty() || !i.overrides.is_empty() {
                add((previous, &i.overrides))?;
            }
        }
    }
    for (item, table) in pending {
        if item.source == id {
            add((table, table))?;
        }
    }
    Ok(values)
}

// Include transitive reads and formulas that only a later write can expose.
// A change to an unused number need not tie two independent stacks together.
fn inputs(
    part: &PersistentData,
    tracked: &BTreeSet<Uuid>,
    groups: &[Group],
    tables: &[(&ParameterOverrides, &ParameterOverrides)],
) -> BTreeSet<String> {
    part.steps()
        .iter()
        .filter(|s| tracked.contains(&s.id))
        .flat_map(|s| s.live_expressions().map(|(_, e)| e))
        .chain(part.parameters().iter().map(|p| &p.expression))
        .chain(
            groups
                .iter()
                .flat_map(|g| &g.writes)
                .filter_map(|tx| match tx {
                    P::SetParameter(p) => Some(&p.expression),
                    P::SetExpression {
                        step_id,
                        expression,
                        ..
                    } if tracked.contains(step_id) => expression.as_ref(),
                    _ => None,
                }),
        )
        .chain(tables.iter().flat_map(|(_, t)| t.values()))
        .flat_map(|e| names(&e.text))
        .collect()
}

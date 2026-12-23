//! Competing writes to one field and the review items every peer derives from the log alone
//! (`docs/specs/history-semantics.md` section 6).

use crate::branch::BranchId;
use crate::history::LogKey;
use crate::module_data::{ErasedDataTransactionArgs, ModuleRegistry};
use crate::names::ChangeKey;
use crate::oplog::{Change, LogEntry, LogPayload, FIELD};
use crate::repairs::{Repaired, Repairs};
use crate::replay::{self, State};
use crate::rules::{History, Rules};
use crate::{DataId, Project, ProjectViewError};
use serde_json::Value;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

/// An open review item: one field with competing writes no explicit choice settled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewItem {
    pub branch: BranchId,
    pub data: DataId,
    /// The field, as the module's field hook names it.
    pub target: Value,
    /// The competing writes, in key order. With the target and the kind they identify the item.
    pub keys: Vec<LogKey>,
    /// The value each competing write stores.
    pub alternatives: Vec<(LogKey, Value)>,
    /// The value the field holds now.
    pub current: Option<Value>,
}

/// A choice for a review item that no longer matches what the open branch shows: the branch,
/// the competing writes or the current value changed since the review showed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("The item changed since the review showed it.")]
pub struct StaleChoice;

/// One write to a field: a transaction setting it, or the value of a choice.
struct Write {
    key: LogKey,
    value: Value,
    /// The competing writes a choice settles.
    settles: Option<Vec<LogKey>>,
}

/// The writes of each field among the effective entries of `branch` at `history`, which shows
/// `state`, leaving out entries of format version 1 and writes whose object is gone. Each names
/// its field as it is named now. Within one entry the last write of a field counts.
fn writes(
    rules: &Rules,
    reg: &ModuleRegistry,
    branch: BranchId,
    history: &Rc<History>,
    state: &State,
) -> BTreeMap<(DataId, String), (Value, Vec<Write>)> {
    let mut out: BTreeMap<(DataId, String), (Value, Vec<Write>)> = BTreeMap::new();
    let effective = rules.effective(branch, history);
    let by = Repairs {
        reg,
        rules,
        branch,
        history,
        effective: &effective,
    };
    // The transaction as the state names what it writes, one for each name of it, none when that
    // is gone.
    let named = |at: ChangeKey, id: DataId, args: &ErasedDataTransactionArgs| {
        let Some(hooks) = reg.hooks(args.module).objects else {
            return vec![args.clone()];
        };
        match by.named(state, &hooks, at, None, id, args) {
            Repaired::Applies(args) | Repaired::Around(args, ..) => vec![args.into_owned()],
            Repaired::Several(all) => all,
            Repaired::Nothing | Repaired::Gone(..) => Vec::new(),
        }
    };
    for key in effective.iter() {
        let entry: &LogEntry = rules.entry(key);
        let (Some(_), LogPayload::Changes(changes)) = (&entry.seen, &entry.payload) else {
            continue;
        };
        let mut last: BTreeMap<(DataId, String), (Value, Write)> = BTreeMap::new();
        for (i, change) in changes.iter().enumerate() {
            let at = (*key, i);
            match change {
                Change::Transaction { id, args } => {
                    let Some(fields) = reg.hooks(args.module).fields else {
                        continue;
                    };
                    for write in named(at, *id, args).iter().flat_map(fields.writes) {
                        let field = (*id, write.target.to_string());
                        if write.value.is_null() && last.contains_key(&field) {
                            continue;
                        }
                        last.insert(
                            field,
                            (
                                write.target,
                                Write {
                                    key: *key,
                                    value: write.value,
                                    settles: None,
                                },
                            ),
                        );
                    }
                }
                Change::Resolve {
                    kind,
                    id: Some(id),
                    target: Some(target),
                    settles,
                    args: Some(args),
                } if kind == FIELD => {
                    let Some(fields) = reg.hooks(args.module).fields else {
                        continue;
                    };
                    let chosen = (fields.writes)(args)
                        .iter()
                        .position(|w| w.target == *target);
                    let Some(chosen) = chosen else {
                        continue;
                    };
                    for args in named(at, *id, args) {
                        let write = (fields.writes)(&args).swap_remove(chosen);
                        last.insert(
                            (*id, write.target.to_string()),
                            (
                                write.target,
                                Write {
                                    key: *key,
                                    value: write.value,
                                    settles: Some(settles.clone()),
                                },
                            ),
                        );
                    }
                }
                _ => {}
            }
        }
        for (field, (target, write)) in last {
            out.entry(field)
                .or_insert_with(|| (target, Vec::new()))
                .1
                .push(write);
        }
    }
    out
}

/// The open review items of `branch` at `history`, which shows `state`, sorted by data and
/// field. Fields of what no longer exists and project wide data get none.
fn items(
    rules: &Rules,
    reg: &ModuleRegistry,
    branch: BranchId,
    history: &Rc<History>,
    state: &State,
) -> Vec<ReviewItem> {
    let wide = rules.wide_ids(history);
    let mut items = Vec::new();
    for ((data, _), (target, writes)) in writes(rules, reg, branch, history, state) {
        let Some(current_data) = state.data.get(&data) else {
            continue;
        };
        let hooks = reg.hooks(current_data.module);
        let exists = hooks
            .objects
            .is_none_or(|objects| (objects.exists)(current_data, &target));
        if wide.contains(&data) || !exists {
            continue;
        }
        let n = writes.len();
        let before = |i: usize, j: usize| rules.used(&writes[i].key, &writes[j].key);
        let apart = |i: usize, j: usize| i != j && !before(i, j) && !before(j, i);
        // The newest write of each line of edits that competes with `i`.
        let rivals = |i: usize| -> Vec<usize> {
            let concurrent: Vec<usize> = (0..n).filter(|&j| apart(i, j)).collect();
            concurrent
                .iter()
                .copied()
                .filter(|&j| !concurrent.iter().any(|&k| k != j && before(j, k)))
                .collect()
        };
        let same = |a: &Value, b: &Value| {
            hooks.fields.map_or_else(
                || a == b,
                |fields| (fields.same)(current_data, &target, a, b),
            )
        };
        let rivals: Vec<Vec<usize>> = (0..n).map(rivals).collect();
        let mut keys: Vec<LogKey> = Vec::new();
        for i in 0..n {
            for &j in &rivals[i] {
                if j <= i || !rivals[j].contains(&i) || same(&writes[i].value, &writes[j].value) {
                    continue;
                }
                let settled = writes.iter().any(|w| {
                    w.settles
                        .as_ref()
                        .is_some_and(|s| s.contains(&writes[i].key) && s.contains(&writes[j].key))
                });
                if !settled {
                    keys.push(writes[i].key);
                    keys.push(writes[j].key);
                }
            }
        }
        if keys.is_empty() {
            continue;
        }
        keys.sort();
        keys.dedup();
        let alternatives = keys
            .iter()
            .filter_map(|k| {
                let write = writes.iter().find(|w| w.key == *k)?;
                Some((*k, write.value.clone()))
            })
            .collect();
        let current = hooks
            .fields
            .and_then(|fields| (fields.value)(current_data, &target, &writes.last()?.value));
        items.push(ReviewItem {
            branch,
            data,
            target,
            keys,
            alternatives,
            current,
        });
    }
    items
}

impl Project {
    /// The open review items of `branch`: fields that writers who had not seen each other's
    /// edits set to different values, and no choice settled.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub fn review_items(
        &self,
        reg: &ModuleRegistry,
        branch: BranchId,
    ) -> Result<Vec<ReviewItem>, ProjectViewError> {
        self.review(reg, branch).map(|(items, _)| items)
    }

    /// The open review items of `branch` with the state it shows.
    fn review(
        &self,
        reg: &ModuleRegistry,
        branch: BranchId,
    ) -> Result<(Vec<ReviewItem>, State), ProjectViewError> {
        let rules = Rules::new(&self.log, reg);
        let history = rules.up_to(replay::Upto::Tip);
        let state = replay::state_at(&rules, reg, self.user, branch, &history)?;
        Ok((items(&rules, reg, branch, &history, &state), state))
    }

    /// Settles `item` of the open branch with `value`, in one undoable entry of the scope of its
    /// data, once the open branch still shows the item as it is.
    ///
    /// # Errors
    /// Returns [`StaleChoice`] when the branch, the competing writes or the current value
    /// changed since the review showed the item, or the module can not write the value.
    pub fn choose(
        &mut self,
        reg: &ModuleRegistry,
        item: &ReviewItem,
        value: &Value,
    ) -> Result<LogKey, StaleChoice> {
        let mut settled = self.choose_all(reg, &[(item.clone(), value.clone())]);
        settled.pop().unwrap_or(Err(StaleChoice))
    }

    /// Settles each item with its value like [`Project::choose`], reading the review once.
    pub fn choose_all(
        &mut self,
        reg: &ModuleRegistry,
        choices: &[(ReviewItem, Value)],
    ) -> Vec<Result<LogKey, StaleChoice>> {
        let shown = match self.write_refusal() {
            None if !choices.is_empty() => self.review(reg, self.branch).ok(),
            _ => None,
        };
        let Some((items, state)) = shown else {
            return vec![Err(StaleChoice); choices.len()];
        };
        let mut data = state.data;
        let settled = choices.iter().map(|(item, value)| {
            if !items.contains(item) {
                return Err(StaleChoice);
            }
            let held = data.get_mut(&item.data).ok_or(StaleChoice)?;
            let entry = reg.0.get(&held.module).ok_or(StaleChoice)?;
            let fields = entry.hooks.fields.ok_or(StaleChoice)?;
            let args = (fields.write)(held, &item.target, value).ok_or(StaleChoice)?;
            // The next choice in this data is written on top of this one.
            (entry.apply_data_transaction)(Arc::make_mut(held), &args).map_err(|_| StaleChoice)?;
            Ok(self.write_entry(
                Some(item.data),
                LogPayload::Changes(vec![Change::Resolve {
                    kind: FIELD.to_string(),
                    id: Some(item.data),
                    target: Some(item.target.clone()),
                    settles: item.keys.clone(),
                    args: Some(args),
                }]),
            ))
        });
        settled.collect()
    }
}

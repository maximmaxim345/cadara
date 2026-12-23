//! Competing writes to one field and the review items every peer derives from the log alone
//! (`docs/specs/history-semantics.md` section 6).

use crate::branch::BranchId;
use crate::history::LogKey;
use crate::module_data::{ErasedDataTransactionArgs, ModuleRegistry};
use crate::names::ChangeKey;
use crate::oplog::{Change, LogEntry, LogPayload, FIELD};
use crate::repairs::{Repaired, Repairs};
use crate::replay::{self, State, Upto};
use crate::rules::{History, Rules};
use crate::user::UserId;
use crate::{DataId, Project, ProjectViewError};
use serde_json::Value;
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};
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
    /// Those of `keys` whose writer left the field alone and put back what another one set, such
    /// as a part dragged along Y whose placement was stored with the X its writer saw.
    pub put_back: Vec<LogKey>,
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
    /// Whether it came with others its writer may have left alone, see
    /// [`crate::FieldWrites::writes_whole`].
    whole: bool,
}

/// Whether `held`, an expression, stays where a transaction writes `number` along with others.
fn stays(held: &Value, number: &Value) -> bool {
    number.is_number() && !held.is_number() && !held.is_null()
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
                    let whole = (fields.whole)(args);
                    for write in named(at, *id, args).iter().flat_map(fields.writes) {
                        let field = (*id, write.target.to_string());
                        let earlier = last.get_mut(&field).map(|(_, earlier)| earlier);
                        // Dropping its expression moves the number, so its writer set it.
                        let dropped = write.value.is_null()
                            || earlier.as_ref().is_some_and(|w| w.value.is_null());
                        if let Some(earlier) = earlier {
                            if write.value.is_null() {
                                earlier.whole = false;
                                continue;
                            }
                            if whole && stays(&earlier.value, &write.value) {
                                continue;
                            }
                        }
                        let stored = Write {
                            key: *key,
                            value: write.value,
                            settles: None,
                            whole: whole && !dropped,
                        };
                        last.insert(field, (write.target, stored));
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
                        let field = (*id, write.target.to_string());
                        let stored = Write {
                            key: *key,
                            value: write.value,
                            settles: Some(settles.clone()),
                            whole: false,
                        };
                        last.insert(field, (write.target, stored));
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

/// The entries that made the objects of each data, or copied it.
type Makers<'a> = HashMap<DataId, Vec<(Value, &'a ErasedDataTransactionArgs)>>;

/// The values fields had before any write set them.
struct Origins<'a> {
    rules: &'a Rules<'a>,
    reg: &'a ModuleRegistry,
    viewer: UserId,
    branch: BranchId,
    history: &'a Rc<History>,
    makers: OnceCell<Makers<'a>>,
    copies: OnceCell<HashMap<DataId, Rc<State>>>,
}

impl<'a> Origins<'a> {
    fn changes(&self) -> Vec<(LogKey, &'a Change)> {
        let effective = self.rules.effective(self.branch, self.history);
        let changes = effective.iter().flat_map(|key| {
            let changes = match &self.rules.entry(key).payload {
                LogPayload::Changes(changes) => changes.as_slice(),
                _ => &[],
            };
            changes.iter().map(move |change| (*key, change))
        });
        changes.collect()
    }

    fn makers(&self) -> Makers<'a> {
        let mut makers = Makers::new();
        for (_, change) in self.changes() {
            let Change::Transaction { id, args } = change else {
                continue;
            };
            let Some(objects) = self.reg.hooks(args.module).objects else {
                continue;
            };
            let made = (objects.adds)(args).into_iter().map(|made| (made, args));
            makers.entry(*id).or_default().extend(made);
        }
        makers
    }

    /// What the branch showed right after the entry that copied each copied data.
    fn copies(&self) -> HashMap<DataId, Rc<State>> {
        let mut copies = HashMap::new();
        for (key, change) in self.changes() {
            let Change::DuplicateDocument { data, .. } = change else {
                continue;
            };
            let upto = self.rules.up_to(Upto::Key((key.lamport, key.session)));
            let shown = replay::state_at(self.rules, self.reg, self.viewer, self.branch, &upto);
            if let Ok(shown) = shown.map(Rc::new) {
                copies.extend(data.iter().map(|(_, copy)| (*copy, Rc::clone(&shown))));
            }
        }
        copies
    }

    /// The value the field `target` of `data` had when what holds it was made, `None` when that
    /// is unknown. `written` is a value some write of the field stores.
    fn of(&self, data: DataId, target: &Value, written: &Value) -> Option<Value> {
        let makers = self.makers.get_or_init(|| self.makers());
        let holds = |object: &Value| {
            let mut parts = object.as_object()?.iter();
            Some(parts.all(|(name, part)| target.get(name) == Some(part)))
        };
        let mut makers = makers.get(&data).into_iter().flatten();
        let made = makers.find_map(|(object, args)| {
            holds(object).filter(|holds| *holds)?;
            let module = self.reg.0.get(&args.module)?;
            let mut made = (module.init_data)();
            (module.apply_data_transaction)(&mut made, args).ok()?;
            (module.hooks.fields?.value)(&made, target, written)
        });
        made.or_else(|| {
            let copies = self.copies.get_or_init(|| self.copies());
            let copy = copies.get(&data)?.data.get(&data)?;
            (self.reg.hooks(copy.module).fields?.value)(copy, target, written)
        })
    }
}

/// The writes of one field, in key order.
struct Field<'a> {
    rules: &'a Rules<'a>,
    writes: &'a [Write],
    same: &'a dyn Fn(&Value, &Value) -> bool,
}

impl Field<'_> {
    /// Whether the writer of the write `j` had the write `i`.
    fn before(&self, i: usize, j: usize) -> bool {
        self.rules.used(&self.writes[i].key, &self.writes[j].key)
    }

    fn apart(&self, i: usize, j: usize) -> bool {
        i != j && !self.before(i, j) && !self.before(j, i)
    }

    /// The writes that compete, with whether each only put a value back. A write that came with
    /// others and stores what its writer had is none, unless it went over a change its writer
    /// had not seen and `current` is still what it put back.
    fn competing(
        &self,
        origin: impl Fn(&Value) -> Option<Value>,
        current: Option<&Value>,
    ) -> Vec<(usize, bool)> {
        let mut set: Vec<usize> = Vec::new();
        // Written over an expression, which stays.
        let mut without_effect: Vec<usize> = Vec::new();
        let mut competing = Vec::new();
        for (i, write) in self.writes.iter().enumerate() {
            let had = (0..i)
                .rev()
                .find(|j| !without_effect.contains(j) && self.before(*j, i));
            let had = || {
                had.map_or_else(
                    || origin(&write.value),
                    |j| Some(self.writes[j].value.clone()),
                )
            };
            let had = write.whole.then(had).flatten();
            let kept = had.as_ref().is_some_and(|had| stays(had, &write.value));
            if kept {
                without_effect.push(i);
            }
            if !kept && !had.is_some_and(|had| (self.same)(&had, &write.value)) {
                set.push(i);
                competing.push((i, false));
                continue;
            }
            // The change its writer kept competes for itself.
            let own = set.iter().copied().rev().find(|j| self.before(*j, i));
            let undoes = |&j: &usize| {
                let over = &self.writes[j].value;
                self.apart(i, j)
                    && own.is_none_or(|own| !self.apart(own, j))
                    && !over.is_null()
                    && !(self.same)(over, &write.value)
            };
            if current.is_some_and(|now| (self.same)(now, &write.value)) && set.iter().any(undoes) {
                competing.push((i, true));
            }
        }
        competing
    }

    /// The writes of the pairs of `competing` that differ and no choice settled.
    fn unsettled(&self, competing: &[(usize, bool)]) -> Vec<usize> {
        // The newest write of each line of edits that competes with `i`.
        let rivals = |i: usize| -> Vec<usize> {
            let all = competing.iter().map(|(j, _)| *j);
            let concurrent: Vec<usize> = all.filter(|&j| self.apart(i, j)).collect();
            concurrent
                .iter()
                .copied()
                .filter(|&j| !concurrent.iter().any(|&k| k != j && self.before(j, k)))
                .collect()
        };
        let rivals: BTreeMap<usize, Vec<usize>> =
            competing.iter().map(|(i, _)| (*i, rivals(*i))).collect();
        let mut pairs = Vec::new();
        for (&i, of) in &rivals {
            let (key, value) = (&self.writes[i].key, &self.writes[i].value);
            for &j in of {
                let rival = &self.writes[j];
                if j <= i || !rivals[&j].contains(&i) || (self.same)(value, &rival.value) {
                    continue;
                }
                let settled = self.writes.iter().any(|w| {
                    w.settles
                        .as_ref()
                        .is_some_and(|s| s.contains(key) && s.contains(&rival.key))
                });
                if !settled {
                    pairs.extend([i, j]);
                }
            }
        }
        pairs
    }
}

/// The open review items of `branch` at `history`, which shows `state` to `viewer`, sorted by
/// data and field. Fields of what no longer exists and project wide data get none.
fn items(
    rules: &Rules,
    reg: &ModuleRegistry,
    viewer: UserId,
    branch: BranchId,
    history: &Rc<History>,
    state: &State,
) -> Vec<ReviewItem> {
    let wide = rules.wide_ids(history);
    let origins = Origins {
        rules,
        reg,
        viewer,
        branch,
        history,
        makers: OnceCell::new(),
        copies: OnceCell::new(),
    };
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
        let same = |a: &Value, b: &Value| {
            hooks.fields.map_or_else(
                || a == b,
                |fields| (fields.same)(current_data, &target, a, b),
            )
        };
        let current = hooks
            .fields
            .and_then(|fields| (fields.value)(current_data, &target, &writes.last()?.value));
        let field = Field {
            rules,
            writes: &writes,
            same: &same,
        };
        let origin = |written: &Value| origins.of(data, &target, written);
        let competing = field.competing(origin, current.as_ref());
        let pairs = field.unsettled(&competing);
        let mut keys: Vec<LogKey> = pairs.iter().map(|i| writes[*i].key).collect();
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
        let put_back = competing.iter().filter(|(_, put_back)| *put_back);
        let mut put_back: Vec<LogKey> = put_back.map(|(i, _)| writes[*i].key).collect();
        put_back.retain(|key| keys.contains(key));
        items.push(ReviewItem {
            branch,
            data,
            target,
            keys,
            alternatives,
            put_back,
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
        let history = rules.up_to(Upto::Tip);
        let state = replay::state_at(&rules, reg, self.user, branch, &history)?;
        let items = items(&rules, reg, self.user, branch, &history, &state);
        Ok((items, state))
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

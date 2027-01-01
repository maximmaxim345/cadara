//! Competing writes to one field and the review items every peer derives from the log alone
//! (`docs/specs/history-semantics.md` section 6).
// Whoever pauses the work polls it on one thread.
#![allow(clippy::future_not_send)]

use crate::branch::BranchId;
use crate::deep;
use crate::history::LogKey;
use crate::hooks::FieldHooks;
use crate::module_data::{ErasedDataTransactionArgs, ModuleRegistry};
use crate::names::ChangeKey;
use crate::oplog::{Change, LogEntry, LogPayload, FIELD};
use crate::parts::whole;
use crate::project::home_of;
use crate::repairs::{Repaired, Repairs};
use crate::replay::{self, State, Upto};
use crate::rules::{Between, History, Rules};
use crate::user::UserId;
use crate::{DataId, FieldWrite, Project, ProjectViewError, WriteRefusal};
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
    /// What a choice of each of the alternatives writes with it, see
    /// [`crate::FieldWrites::goes_along`].
    along: Vec<Along>,
}

/// What a choice reads to write more with its value.
#[derive(Clone, Debug)]
struct Along {
    /// The transactions that went along with it.
    args: Vec<ErasedDataTransactionArgs>,
    /// The fields of its data chosen before. They change no item, so they do not compare.
    chosen: Vec<FieldWrite>,
}

impl PartialEq for Along {
    fn eq(&self, other: &Self) -> bool {
        let read = |along: &Self| serde_json::to_value(&along.args).ok();
        read(self) == read(other)
    }
}

impl Eq for Along {}

impl ReviewItem {
    /// Whether `other` is this item, whatever value its field holds in either.
    #[must_use]
    pub fn is_same_as(&self, other: &Self) -> bool {
        (self.data, &self.target, &self.keys) == (other.data, &other.target, &other.keys)
    }

    /// The item once `choices` are written, which changes only what a choice of it reads.
    fn after(&self, choices: &[Choice]) -> Self {
        let mut item = self.clone();
        for (chosen, value) in choices.iter().filter(|(of, _)| of.data == self.data) {
            for along in &mut item.along {
                along.chosen.push(FieldWrite {
                    target: chosen.target.clone(),
                    value: value.clone(),
                });
            }
        }
        item
    }
}

/// Why a choice for a review item was not written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ChooseError {
    /// The branch, the competing writes or the current value changed.
    #[error("The item changed since the review showed it.")]
    Stale,
    #[error("The field can't hold this value.")]
    Value,
    #[error(transparent)]
    Refused(#[from] WriteRefusal),
    /// A module the log uses is not registered.
    #[error(transparent)]
    View(#[from] ProjectViewError),
}

/// An item with the value chosen for it.
pub type Choice = (ReviewItem, Value);

/// The open items of a branch with the state it shows.
pub type Reviewed = (Vec<ReviewItem>, State);

/// What [`Project::settle`] did.
pub struct Settled {
    /// The choices written, each with its item as it was right before.
    pub kept: Vec<Choice>,
    pub dropped: Vec<(ReviewItem, ChooseError)>,
    /// The items open after it, `None` when nobody read them since the last choice.
    pub open: Option<Vec<ReviewItem>>,
}

/// One write to a field: a transaction setting it, or the value of a choice.
#[derive(Clone)]
struct Write {
    key: LogKey,
    value: Value,
    /// The competing writes a choice settles.
    settles: Option<Vec<LogKey>>,
    /// Whether it came with others its writer may have left alone, see
    /// [`crate::FieldWrites::writes_whole`].
    whole: bool,
    /// The place of its change in the entry.
    place: usize,
    /// It changed a part of the value, which it does not name, see
    /// [`crate::FieldWrites::touches`].
    part: bool,
}

impl Write {
    /// What a transaction writes as the change `at`.
    const fn new((key, place): ChangeKey, value: Value, whole: bool) -> Self {
        Self {
            key,
            value,
            settles: None,
            whole,
            place,
            part: false,
        }
    }
}

/// Whether `held`, an expression, stays where a transaction writes `number` along with others.
fn stays(held: &Value, number: &Value) -> bool {
    number.is_number() && !held.is_number() && !held.is_null()
}

/// Whether `target` is a field of what `object` names.
fn holds(object: &Value, target: &Value) -> bool {
    let parts = object.as_object();
    parts.is_some_and(|parts| {
        let mut parts = parts.iter();
        parts.all(|(name, part)| target.get(name) == Some(part))
    })
}

/// The transaction as `state` names what it writes, one for each name of it, none when that is
/// gone.
fn named(
    by: &Repairs,
    state: &State,
    at: ChangeKey,
    id: DataId,
    args: &ErasedDataTransactionArgs,
) -> Vec<ErasedDataTransactionArgs> {
    let Some(hooks) = by.reg.hooks(args.module).objects else {
        return vec![args.clone()];
    };
    match by.named(state, &hooks, at, None, id, args) {
        Repaired::Applies(args) | Repaired::Around(args, ..) => vec![args.into_owned()],
        Repaired::Several(all) => all,
        Repaired::Nothing | Repaired::Gone(..) => Vec::new(),
    }
}

/// The fields written, each with its writes in key order.
type Written = BTreeMap<(DataId, String), (Value, Vec<Write>)>;

/// Adds each write of `cleared` to the fields of its object in `out` that its entry does not set
/// later or by name.
fn clear(out: &mut Written, cleared: Vec<(DataId, Value, Write)>) {
    for (data, object, write) in cleared {
        let fields = out.iter_mut().filter(|((id, _), _)| *id == data);
        for (_, (_, writes)) in fields.filter(|(_, (target, _))| holds(&object, target)) {
            let at = writes.partition_point(|earlier| earlier.key < write.key);
            match writes.get_mut(at).filter(|own| own.key == write.key) {
                Some(own) if own.place >= write.place => {}
                Some(own) => *own = write.clone(),
                None => writes.insert(at, write.clone()),
            }
        }
    }
}

/// The writes of a choice stored as `args`, whose write `chosen` names the field it is of, with what
/// it clears. One that names none is an older choice, of all the fields `args` writes as one.
fn of_choice(
    fields: &FieldHooks,
    args: &ErasedDataTransactionArgs,
    chosen: Option<usize>,
) -> (Vec<FieldWrite>, Option<FieldWrite>) {
    let mut all = (fields.writes)(args);
    if let Some(chosen) = chosen {
        return (vec![all.swap_remove(chosen)], None);
    }
    let cleared = (fields.clears)(args);
    if cleared.is_none() {
        all.clear();
    }
    (all, cleared)
}

/// The writes of each field among the entries `by` applies, which show `state`, leaving out entries
/// of format version 1 and writes whose object is gone. Each names its field as it is named now.
/// Within one entry the last write of a field counts.
async fn writes(by: &Repairs<'_>, state: &State, pause: &mut impl AsyncFnMut()) -> Written {
    let mut out = Written::new();
    let mut cleared: Vec<(DataId, Value, Write)> = Vec::new();
    let reg = by.reg;
    for key in by.effective {
        pause().await;
        let entry: &LogEntry = by.rules.entry(key);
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
                    let args = named(by, state, at, *id, args);
                    for write in args.iter().flat_map(fields.writes) {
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
                        let stored = Write::new(at, write.value, whole && !dropped);
                        last.insert(field, (write.target, stored));
                    }
                    let clears = args.iter().filter_map(fields.clears);
                    cleared.extend(
                        clears.map(|write| (*id, write.target, Write::new(at, write.value, whole))),
                    );
                    for target in args.iter().flat_map(fields.touches) {
                        let field = (*id, target.to_string());
                        let touched = Write {
                            part: true,
                            ..Write::new(at, Value::Null, false)
                        };
                        let (_, write) = last.entry(field).or_insert((target, touched));
                        write.whole = false;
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
                        .position(|w| deep::is_same(&w.target, target));
                    let stored = |value| {
                        let settles = Some(settles.clone());
                        let whole = chosen.is_none();
                        Write {
                            settles,
                            ..Write::new(at, value, whole)
                        }
                    };
                    for args in named(by, state, at, *id, args) {
                        let (all, clears) = of_choice(&fields, &args, chosen);
                        let clears = clears.map(|write| (*id, write.target, stored(write.value)));
                        cleared.extend(clears);
                        for write in all {
                            let field = (*id, write.target.to_string());
                            last.insert(field, (write.target, stored(write.value)));
                        }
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
    clear(&mut out, cleared);
    out
}

/// The fields of each data whose last write is a choice, with what it chose.
fn chosen(all: &Written) -> HashMap<DataId, Vec<FieldWrite>> {
    let mut chosen: HashMap<DataId, Vec<FieldWrite>> = HashMap::new();
    for ((data, _), (target, writes)) in all {
        let last = writes.last().filter(|write| write.settles.is_some());
        if let Some(Write { value, .. }) = last {
            let (target, value) = (target.clone(), value.clone());
            let of_data = chosen.entry(*data).or_default();
            of_data.push(FieldWrite { target, value });
        }
    }
    chosen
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
    /// What the branch showed after its last entry of format version 1, which count as no writes.
    first: OnceCell<Option<State>>,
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

    fn first(&self) -> Option<State> {
        let effective = self.rules.effective(self.branch, self.history);
        let mut keys = effective.iter().rev();
        let last = keys.find(|key| self.rules.entry(key).seen.is_none())?;
        let upto = self.rules.up_to(Upto::Key((last.lamport, last.session)));
        replay::state_at(self.rules, self.reg, self.viewer, self.branch, &upto).ok()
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

    /// The value the field `target` of `data` had before any write, `None` when that is unknown.
    /// `written` is a value some write of the field stores.
    fn of(&self, data: DataId, target: &Value, written: &Value) -> Option<Value> {
        let held = |state: &State| {
            let data = state.data.get(&data)?;
            (self.reg.hooks(data.module).fields?.value)(data, target, written)
        };
        let first = self.first.get_or_init(|| self.first()).as_ref();
        if let Some(value) = first.and_then(held) {
            return Some(value);
        }
        let makers = self.makers.get_or_init(|| self.makers());
        let mut makers = makers.get(&data).into_iter().flatten();
        let made = makers.find_map(|(object, args)| {
            holds(object, target).then_some(())?;
            let module = self.reg.0.get(&args.module)?;
            let mut made = (module.init_data)();
            (module.apply_data_transaction)(&mut made, args).ok()?;
            (module.hooks.fields?.value)(&made, target, written)
        });
        made.or_else(|| {
            let copies = self.copies.get_or_init(|| self.copies());
            held(copies.get(&data)?)
        })
    }
}

/// The writes of one field, in key order.
struct Field<'a> {
    writes: &'a [Write],
    between: Between<'a>,
    /// Those another write can compete with.
    contested: Vec<bool>,
    same: &'a dyn Fn(&Value, &Value) -> bool,
}

impl Field<'_> {
    /// Whether the writer of the write `j` had the write `i`.
    fn before(&self, i: usize, j: usize) -> bool {
        self.between.used(i, j)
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
                .filter(|j| !without_effect.contains(j) && !self.writes[*j].part)
                .find(|j| self.before(*j, i));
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
            if self.contested[i]
                && current.is_some_and(|now| (self.same)(now, &write.value))
                && set.iter().any(undoes)
            {
                competing.push((i, true));
            }
        }
        competing
    }

    /// The writes of the pairs of `competing` that differ and no choice settled.
    fn unsettled(&self, competing: &[(usize, bool)]) -> Vec<usize> {
        let contested = competing.iter().map(|(i, _)| *i);
        let competing: Vec<usize> = contested.filter(|i| self.contested[*i]).collect();
        // The newest write of each line of edits that competes with `i`.
        let rivals = |i: usize| -> Vec<usize> {
            let all = competing.iter().copied();
            let concurrent: Vec<usize> = all.filter(|&j| self.apart(i, j)).collect();
            // The next write of a line stands right after, and one is only before higher keys.
            let newest = |(at, &j): (usize, &usize)| {
                // One that changed a part leaves the rest to the write before it.
                let over =
                    |&k: &usize| self.before(j, k) && (self.writes[j].part || !self.writes[k].part);
                (!concurrent[at + 1..].iter().any(over)).then_some(j)
            };
            concurrent.iter().enumerate().filter_map(newest).collect()
        };
        let rivals: BTreeMap<usize, Vec<usize>> =
            competing.iter().map(|i| (*i, rivals(*i))).collect();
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

    /// The value a choice of the write `i` stores, and what goes along with it among `changes`,
    /// all of one data in the order they apply. `origin` is the value the field had first.
    fn alternative(
        &self,
        i: usize,
        changes: &[(ChangeKey, ErasedDataTransactionArgs)],
        used: impl Fn(&LogKey, &LogKey) -> bool,
        origin: impl Fn(&Value) -> Option<Value>,
    ) -> (Value, Vec<ErasedDataTransactionArgs>) {
        let write = &self.writes[i];
        let mut earlier = (0..=i).rev();
        let set = earlier.find(|&j| !self.writes[j].part && (j == i || self.before(j, i)));
        let value = set.map_or_else(
            || origin(&write.value).unwrap_or(Value::Null),
            |set| self.writes[set].value.clone(),
        );
        let after = |(key, place): &ChangeKey, set: &Write| {
            (*key == set.key && *place > set.place) || (*key != set.key && used(&set.key, key))
        };
        let along = changes.iter().filter(|((key, place), _)| {
            let at = &(*key, *place);
            let of_line = *key == write.key || used(key, &write.key) || used(&write.key, key);
            let mut sets = (0..self.writes.len()).filter(|j| !self.writes[*j].part);
            let over = |j: usize| {
                Some(j) != set
                    && set.is_none_or(|set| self.before(set, j))
                    && after(at, &self.writes[j])
            };
            of_line && set.is_none_or(|set| after(at, &self.writes[set])) && !sets.any(over)
        });
        (value, along.map(|(_, args)| args.clone()).collect())
    }
}

/// The transactions of each data in the order they apply.
type Transactions<'a> = HashMap<DataId, Vec<(ChangeKey, &'a ErasedDataTransactionArgs)>>;

/// The transactions among the entries `by` applies, also those of choices.
fn transactions_of<'a>(by: &Repairs<'a>) -> Transactions<'a> {
    let mut transactions = Transactions::new();
    for key in by.effective {
        let LogPayload::Changes(changes) = &by.rules.entry(key).payload else {
            continue;
        };
        for (i, change) in changes.iter().enumerate() {
            if let Some((id, args)) = change.applied() {
                transactions.entry(id).or_default().push(((*key, i), args));
            }
        }
    }
    transactions
}

/// The changes of `data`, all of whose transactions are `of_data`, that go along with a write of
/// its field `target`, as `state` names what they write.
fn along(
    by: &Repairs,
    state: &State,
    data: DataId,
    of_data: &[(ChangeKey, &ErasedDataTransactionArgs)],
    target: &Value,
) -> Vec<(ChangeKey, ErasedDataTransactionArgs)> {
    let mut along = Vec::new();
    for (at, args) in of_data {
        let fields = by.reg.hooks(args.module).fields;
        if fields.is_some_and(|fields| (fields.goes_along)(target, args)) {
            let args = named(by, state, *at, data, args).into_iter();
            along.extend(args.map(|args| (*at, args)));
        }
    }
    along
}

/// The open review items of `branch` at `history`, which shows `state` to `viewer`, sorted by
/// data and field. Fields of what no longer exists and project wide data get none.
async fn items(
    rules: &Rules<'_>,
    reg: &ModuleRegistry,
    viewer: UserId,
    branch: BranchId,
    history: &Rc<History>,
    state: &State,
    pause: &mut impl AsyncFnMut(),
) -> Vec<ReviewItem> {
    let wide = rules.wide_ids(history);
    let origins = Origins {
        rules,
        reg,
        viewer,
        branch,
        history,
        first: OnceCell::new(),
        makers: OnceCell::new(),
        copies: OnceCell::new(),
    };
    let effective = rules.effective(branch, history);
    let by = Repairs {
        reg,
        rules,
        branch,
        history,
        effective: &effective,
    };
    let transactions = OnceCell::new();
    let mut items = Vec::new();
    let all = writes(&by, state, pause).await;
    let chosen = chosen(&all);
    for ((data, _), (target, writes)) in all {
        pause().await;
        let Some(current_data) = state.data.get(&data) else {
            continue;
        };
        let hooks = reg.hooks(current_data.module);
        let current = hooks
            .fields
            .and_then(|fields| (fields.value)(current_data, &target, &writes.last()?.value));
        // A module without objects has no value for a field of what is gone.
        let exists = hooks.objects.map_or_else(
            || current.is_some(),
            |objects| (objects.exists)(current_data, &target),
        );
        if wide.contains(&data) || !exists {
            continue;
        }
        let same = |a: &Value, b: &Value| {
            hooks.fields.map_or_else(
                || a == b,
                |fields| (fields.same)(current_data, &target, a, b),
            )
        };
        let between = rules.between(writes.iter().map(|write| write.key).collect());
        let field = Field {
            writes: &writes,
            contested: between.apart(),
            between,
            same: &same,
        };
        let origin = |written: &Value| origins.of(data, &target, written);
        let competing = field.competing(origin, current.as_ref());
        let pairs = field.unsettled(&competing);
        let mut keys: Vec<LogKey> = pairs.iter().map(|i| writes[*i].key).collect();
        let worked_out = |fields: FieldHooks| (fields.worked_out)(current_data, &target);
        if keys.is_empty() || hooks.fields.is_some_and(worked_out) {
            continue;
        }
        keys.sort();
        keys.dedup();
        let of_data = transactions.get_or_init(|| transactions_of(&by)).get(&data);
        let changes = along(
            &by,
            state,
            data,
            of_data.map_or(&[], Vec::as_slice),
            &target,
        );
        let used = |earlier: &LogKey, later: &LogKey| rules.used(earlier, later);
        let (mut alternatives, mut along) = (Vec::new(), Vec::new());
        for key in &keys {
            let of_key = |write: &Write| write.key == *key;
            let Some(i) = writes.iter().position(of_key) else {
                continue;
            };
            let (value, with_it) = field.alternative(i, &changes, used, origin);
            alternatives.push((*key, value));
            along.push(Along {
                args: with_it,
                chosen: chosen.get(&data).cloned().unwrap_or_default(),
            });
        }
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
            along,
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

    /// [`Project::review_items`] in parts like [`Project::history_in_parts`].
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub async fn review_items_in_parts(
        &self,
        reg: &ModuleRegistry,
        branch: BranchId,
        mut pause: impl AsyncFnMut(),
    ) -> Result<Vec<ReviewItem>, ProjectViewError> {
        let reviewed = self.review_in_parts(reg, branch, &mut pause).await;
        reviewed.map(|(items, _)| items)
    }

    /// The open review items of `branch` with the state it shows.
    pub(crate) fn review(
        &self,
        reg: &ModuleRegistry,
        branch: BranchId,
    ) -> Result<Reviewed, ProjectViewError> {
        whole(self.review_in_parts(reg, branch, &mut async || {}))
    }

    async fn review_in_parts(
        &self,
        reg: &ModuleRegistry,
        branch: BranchId,
        pause: &mut impl AsyncFnMut(),
    ) -> Result<Reviewed, ProjectViewError> {
        let rules = Rc::new(Rules::new(&self.log, reg));
        let history = rules.up_to(Upto::Tip);
        pause().await;
        let kept = self.replayed(reg, branch, u64::MAX)?;
        let state = kept.state_by_rules().cloned();
        self.keep_replay(kept);
        let state = state.map_or_else(
            || replay::state_at(&rules, reg, self.user, branch, &history),
            Ok,
        )?;
        pause().await;
        let items = items(&rules, reg, self.user, branch, &history, &state, pause).await;
        Ok((items, state))
    }

    /// Settles `item` of the open branch with `value`, in one undoable entry of the scope a change of
    /// its data goes into ([`crate::ProjectView::home_of`]), once the open branch still shows the item as it is.
    ///
    /// # Errors
    /// [`ChooseError::Stale`] when the branch, the competing writes or the current value changed
    /// since the review showed the item, and the others when the choice can't be written.
    pub fn choose(
        &mut self,
        reg: &ModuleRegistry,
        item: &ReviewItem,
        value: &Value,
    ) -> Result<LogKey, ChooseError> {
        self.choose_scoped(reg, item, value, None)
    }

    /// Like [`Project::choose`], but in an entry of `scope`, whose [`Project::undo_in`] takes it
    /// back, for data no tab edits.
    ///
    /// # Errors
    /// Returns an error like [`Project::choose`].
    pub fn choose_in(
        &mut self,
        reg: &ModuleRegistry,
        item: &ReviewItem,
        value: &Value,
        scope: DataId,
    ) -> Result<LogKey, ChooseError> {
        self.choose_scoped(reg, item, value, Some(scope))
    }

    fn choose_scoped(
        &mut self,
        reg: &ModuleRegistry,
        item: &ReviewItem,
        value: &Value,
        scope: Option<DataId>,
    ) -> Result<LogKey, ChooseError> {
        if let Some(refusal) = self.write_refusal() {
            return Err(refusal.into());
        }
        let (items, mut state) = self.review(reg, self.branch)?;
        if !items.contains(item) {
            return Err(ChooseError::Stale);
        }
        self.write_choice(reg, &mut state, item, value, scope)
    }

    /// Settles those of `choices` whose item the open branch shows in `shown`, then those whose
    /// item the choices before them opened.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub(crate) fn settle(
        &mut self,
        reg: &ModuleRegistry,
        shown: Reviewed,
        mut choices: Vec<Choice>,
    ) -> Result<Settled, ProjectViewError> {
        let (mut items, mut state) = shown;
        let mut settled = Settled {
            kept: Vec::new(),
            dropped: Vec::new(),
            open: None,
        };
        loop {
            let written = settled.kept.len();
            let mut later = Vec::new();
            for (item, value) in choices {
                let now = items.iter().find(|now| now.is_same_as(&item));
                let now = now.map(|now| now.after(&settled.kept));
                let Some(now) = &now else {
                    later.push((item, value));
                    continue;
                };
                match self.write_choice(reg, &mut state, now, &value, None) {
                    Ok(_) => settled.kept.push((now.clone(), value)),
                    Err(error) => settled.dropped.push((item, error)),
                }
            }
            if settled.kept.len() == written {
                let gone = later.into_iter();
                let gone = gone.map(|(item, _)| (item, ChooseError::Stale));
                settled.dropped.extend(gone);
                settled.open = Some(items);
                return Ok(settled);
            }
            if later.is_empty() {
                return Ok(settled);
            }
            choices = later;
            (items, state) = self.review(reg, self.branch)?;
        }
    }

    /// Writes the choice of `value` for `item` on top of `state`, which shows it from then on, in
    /// `scope`, by default that a change of its data goes into.
    fn write_choice(
        &mut self,
        reg: &ModuleRegistry,
        state: &mut State,
        item: &ReviewItem,
        value: &Value,
        scope: Option<DataId>,
    ) -> Result<LogKey, ChooseError> {
        let held = state.data.get_mut(&item.data).ok_or(ChooseError::Stale)?;
        let entry = reg.0.get(&held.module).ok_or(ChooseError::Stale)?;
        let fields = entry.hooks.fields.ok_or(ChooseError::Stale)?;
        // An earlier choice can take the field away.
        (fields.value)(held, &item.target, value).ok_or(ChooseError::Stale)?;
        let args = (fields.write)(held, &item.target, value).ok_or(ChooseError::Value)?;
        let written = Change::Transaction {
            id: item.data,
            args: args.clone(),
        };
        if let Some(refusal) = self.shared_refusal([&written], reg) {
            return Err(refusal.into());
        }
        let of_value = |(_, alternative): &(LogKey, Value)| alternative == value;
        let along = item.alternatives.iter().position(of_value);
        let (along, chosen) = along.map_or((&[][..], &[][..]), |at| {
            let Along { args, chosen } = &item.along[at];
            (args, chosen)
        });
        let rest = (fields.rest)(held, &item.target, value, along, chosen);
        for args in std::iter::once(&args).chain(&rest) {
            (entry.apply_data_transaction)(Arc::make_mut(held), args)
                .map_err(|_| ChooseError::Value)?;
        }
        let mut changes = vec![Change::Resolve {
            kind: FIELD.to_string(),
            id: Some(item.data),
            target: Some(item.target.clone()),
            settles: item.keys.clone(),
            args: Some(args),
        }];
        changes.extend(rest.into_iter().map(|args| Change::Transaction {
            id: item.data,
            args,
        }));
        let scope = scope.unwrap_or_else(|| home_of(&state.fixed, &state.documents, item.data));
        Ok(self.write_entry(Some(scope), LogPayload::Changes(changes)))
    }
}

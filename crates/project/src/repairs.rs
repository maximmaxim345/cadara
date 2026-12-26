//! What becomes of edits written apart from an entry that removed or renamed what they edit
//! (`docs/specs/history-semantics.md` section 16): the transaction a replay applies instead,
//! and the edits that have no effect on a branch.

use crate::branch::BranchId;
use crate::history::LogKey;
use crate::hooks::{Around, Followed, Naming, ObjectHooks, Put, SolveHooks, StandIn, StandIns};
use crate::module_data::{ErasedDataTransactionArgs, ModuleRegistry};
use crate::names::{self, ChangeKey, Named, Names, Objects};
use crate::oplog::{Change, LogPayload};
use crate::replay::{self, Observed, State, Upto};
use crate::rules::{History, Rules, Touch};
use crate::{DataId, Project, ProjectViewError};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

/// An object inside data that an entry of format version 2 removed, or a place it moved.
#[derive(Debug, Clone)]
pub struct Taken {
    pub object: Value,
    /// The place that stands in for it, `None` for an object that is gone.
    pub now: Option<Value>,
    /// For an object gone alone, which left what it held, what puts it back around that.
    pub back: Option<Vec<ErasedDataTransactionArgs>>,
    pub entry: LogKey,
    pub by: TakenBy,
}

/// How a place went, which tells whose entries still mean it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TakenBy {
    /// By the entry: every writer who had not seen it.
    Entry,
    /// By a move in vain of what was gone by the entry: a writer who had the move.
    Vain(LogKey),
    /// By another object put where it stood in: only what followed a place here.
    Shift,
}

impl Taken {
    /// Whether the change at `at` can mean the object as it was: its writer had not seen what
    /// took it, nor put it elsewhere.
    fn concerns(&self, by: &Repairs, data: DataId, at: ChangeKey) -> bool {
        let (rules, key) = (by.rules, &at.0);
        if !apart(rules, &self.entry, key) {
            return false;
        }
        match self.by {
            TakenBy::Shift => false,
            TakenBy::Vain(given) => given == *key || rules.used(&given, key),
            TakenBy::Entry => {
                let touches = rules.touches(by.reg, data, &self.object);
                !touches.iter().any(|(k, touch)| {
                    matches!(touch, Touch::Adds | Touch::Moves)
                        && k.0 > self.entry
                        && apart(rules, &k.0, &self.entry)
                        && had(rules, *k, at)
                })
            }
        }
    }
}

/// What a replay applies for a transaction.
pub enum Repaired<'a> {
    Applies(Cow<'a, ErasedDataTransactionArgs>),
    /// These instead, since what it names has several names or has to be parted from another
    /// object of that name.
    Several(Vec<ErasedDataTransactionArgs>),
    /// It applies with others around it, since the object it sets or removes went alone by the
    /// entry.
    Around(
        Cow<'a, ErasedDataTransactionArgs>,
        Value,
        LogKey,
        Around<ErasedDataTransactionArgs>,
    ),
    /// Another writer's entry leaves it nothing to do.
    Nothing,
    /// It edits this object, which is gone, by the entry when it is known. A rename without
    /// effect edits the object too. The transactions remove again what it puts there.
    Gone(Value, Option<LogKey>, Vec<ErasedDataTransactionArgs>),
}

/// Whether the writer of `key` had not seen the entry at `earlier`, another one.
fn apart(rules: &Rules, earlier: &LogKey, key: &LogKey) -> bool {
    earlier != key && !rules.used(earlier, key)
}

/// Whether the writer of the change at `at` had the one at `earlier`, which can be of the same
/// entry.
fn had(rules: &Rules, earlier: ChangeKey, at: ChangeKey) -> bool {
    earlier < at && (earlier.0 == at.0 || rules.used(&earlier.0, &at.0))
}

/// What the repairs of a branch read besides the state of its replay.
#[derive(Clone, Copy)]
pub struct Repairs<'a> {
    pub reg: &'a ModuleRegistry,
    pub rules: &'a Rules<'a>,
    pub branch: BranchId,
    pub history: &'a Rc<History>,
    /// The entries the branch applies.
    pub effective: &'a BTreeSet<LogKey>,
}

impl Repairs<'_> {
    /// The transaction `args` of the change at `at` on `data`, as the entries its writer had not
    /// seen leave it: it means the objects and places its writer knew, and has no effect on one
    /// that is gone.
    pub fn repair<'t>(
        &self,
        state: &State,
        hooks: &ObjectHooks,
        at: ChangeKey,
        data: DataId,
        args: &'t ErasedDataTransactionArgs,
    ) -> Repaired<'t> {
        let mut args = match self.named(state, hooks, at, Some(at), data, args) {
            Repaired::Applies(args) => args,
            other => return other,
        };
        let all = state.taken.get(&data).map_or(&[][..], Vec::as_slice);
        let mut followed: Vec<&Value> = Vec::new();
        let mut stays = false;
        for taken in all {
            // What followed a place goes on from there with everything after it.
            let goes_on = !stays || taken.by != TakenBy::Shift;
            let unseen =
                |object| (goes_on && followed.contains(&object)) || taken.concerns(self, data, at);
            let Some(now) = &taken.now else {
                continue;
            };
            match (hooks.follow)(&args, &taken.object, now) {
                Followed::As(next) if unseen(&taken.object) => {
                    args = Cow::Owned(next);
                    followed.push(now);
                    stays = false;
                }
                // Unless it was moved since, which a later one tells.
                Followed::Stays(next) if unseen(&taken.object) => {
                    args = Cow::Owned(next);
                    followed.push(now);
                    stays = true;
                }
                _ => {}
            }
        }
        if stays {
            return Repaired::Nothing;
        }
        let took = |object: &Value| {
            let mut taken = all.iter().rev();
            taken.find(|t| t.now.is_none() && t.object == *object && t.concerns(self, data, at))
        };
        let current = state.data.get(&data);
        let sets = (hooks.sets)(&args);
        for object in &sets {
            let Some(taken) = took(object) else {
                continue;
            };
            let Some(back) = &taken.back else {
                let removal = (hooks.removal)(&args);
                return Repaired::Gone(object.clone(), Some(taken.entry), removal);
            };
            let around = current.and_then(|current| (hooks.put_back)(current, &args, back));
            let Some(around) = around else {
                return Repaired::Gone(object.clone(), Some(taken.entry), Vec::new());
            };
            return Repaired::Around(args, object.clone(), taken.entry, around);
        }
        for object in (hooks.drops)(&args) {
            let taken = took(&object).and_then(|taken| Some((taken.entry, taken.back.as_ref()?)));
            let around = taken
                .and_then(|(entry, back)| Some((entry, (hooks.put_back)(current?, &args, back)?)));
            if let Some((entry, around)) = around {
                return Repaired::Around(args, object, entry, around);
            }
            // Parts of it that went before.
            let gone = |part: &&Taken| {
                part.object != object
                    && part.back.is_some()
                    && is_part(&part.object, &object)
                    && current.is_some_and(|current| !(hooks.exists)(current, &part.object))
                    && part.concerns(self, data, at)
            };
            let parts: Vec<&Taken> = all.iter().filter(gone).collect();
            let Some(last) = parts.last() else {
                continue;
            };
            let back: Vec<_> = parts
                .iter()
                .flat_map(|part| &part.back)
                .flatten()
                .cloned()
                .collect();
            let around = current.and_then(|current| (hooks.put_back)(current, &args, &back));
            if let Some(around) = around {
                return Repaired::Around(args, last.object.clone(), last.entry, around);
            }
        }
        let undone = sets.into_iter().find(|object| {
            current.is_some_and(|current| !(hooks.exists)(current, object))
                && self.undone_maker(state, at, data, object).is_some()
        });
        match undone {
            Some(object) => {
                let removal = (hooks.removal)(&args);
                Repaired::Gone(object, None, removal)
            }
            None => Repaired::Applies(args),
        }
    }

    pub fn names(&self, state: &State, data: DataId) -> Rc<Names> {
        self.rules.names(self.reg, data, state.copied.get(&data))
    }

    /// The transaction `args` of the change at `at` with the names its writer meant as they are
    /// before the change at `until`, or after every entry the branch applies.
    pub fn named<'t>(
        &self,
        state: &State,
        hooks: &ObjectHooks,
        at: ChangeKey,
        until: Option<ChangeKey>,
        data: DataId,
        args: &'t ErasedDataTransactionArgs,
    ) -> Repaired<'t> {
        let mentions = (hooks.names)(args);
        if mentions.is_empty() {
            return Repaired::Applies(Cow::Borrowed(args));
        }
        let names = self.names(state, data);
        let now = names.now(hooks, until, |entry| self.effective.contains(entry));
        let had = names.had(self.rules, hooks, at);
        let mut stand_ins = {
            let means = |objects: &Objects| names.seen_by(self.rules, hooks, at, objects);
            names.stand_ins(self.rules, hooks, &mentions, (&had, &means), &now)
        };
        let follow = |stand_ins: &StandIns| {
            if stand_ins.is_empty() {
                Cow::Borrowed(args)
            } else {
                Cow::Owned((hooks.follow_names)(args, stand_ins))
            }
        };
        let Some(naming) = (hooks.naming)(args) else {
            return Repaired::Applies(follow(&stand_ins));
        };
        let gone = || Repaired::Gone((hooks.object_named)(naming.name()), None, Vec::new());
        let objects = names.meant(self.rules, hooks, at, naming.name());
        if objects.is_empty() {
            return Repaired::Nothing;
        }
        let after = match until {
            Some(_) => names.applied(hooks, &now, at),
            None => Rc::clone(&now),
        };
        if let Naming::Sets(name) = &naming {
            let mut all = after.names(&objects).into_iter().map(|now| {
                meaning(&mut stand_ins, name, now);
                follow(&stand_ins)
            });
            return match (all.next(), all.next()) {
                (None, _) => gone(),
                (Some(only), None) => Repaired::Applies(only),
                (Some(first), Some(second)) => {
                    let first = [first, second].into_iter();
                    Repaired::Several(first.chain(all).map(Cow::into_owned).collect())
                }
            };
        }
        if until.is_none() {
            return Repaired::Applies(Cow::Borrowed(args));
        }
        let shown = now.names(&objects);
        if now.parted(&after).is_empty() {
            return match &naming {
                Naming::Renames { to, .. } if !shown.iter().any(|now| now == to) => gone(),
                _ => Repaired::Nothing,
            };
        }
        let whole = shown.len() == 1 && shown.iter().all(|name| after.holders(name).is_none());
        let as_one = whole
            && match &naming {
                Naming::Renames { to, .. } => now.holders(to).is_none(),
                Naming::Drops { left, .. } => left.is_some(),
                Naming::Sets(_) => false,
            };
        if let Some(now) = shown.first().filter(|_| as_one) {
            meaning(&mut stand_ins, naming.name(), now);
            return Repaired::Applies(follow(&stand_ins));
        }
        let parting = Parting {
            by: *self,
            hooks,
            names: &names,
            at,
            data,
            now: &now,
            after: &after,
        };
        Repaired::Several(parting.transactions(state))
    }

    /// The name the parameter the change at `at` adds got instead of its own, both as the module
    /// names the object.
    pub fn numbered(
        &self,
        state: &State,
        hooks: &ObjectHooks,
        at: ChangeKey,
        data: DataId,
        args: &ErasedDataTransactionArgs,
    ) -> Option<(Value, Value)> {
        let Some(Naming::Sets(name)) = (hooks.naming)(args) else {
            return None;
        };
        let names = self.names(state, data);
        let now = names.now(hooks, Some(at), |entry| self.effective.contains(entry));
        let after = names.applied(hooks, &now, at);
        let got = after.name(&at).filter(|got| *got != name)?;
        Some(((hooks.object_named)(&name), (hooks.object_named)(got)))
    }

    /// The entry that made `object` for the writer of the change at `at` and no longer applies,
    /// `None` when the writer had no such object or its maker still applies.
    fn undone_maker(
        &self,
        state: &State,
        at: ChangeKey,
        data: DataId,
        object: &Value,
    ) -> Option<LogKey> {
        let touches = self.rules.touches(self.reg, data, object);
        let mut touches = touches
            .iter()
            .rev()
            .filter(|(_, touch)| *touch != Touch::Moves);
        loop {
            let (maker, touch) = touches.find(|(k, _)| had(self.rules, *k, at))?;
            if *touch == Touch::Drops {
                return None;
            }
            let maker = &maker.0;
            if !self.effective.contains(maker) {
                return Some(*maker);
            }
            // A set without effect made nothing, what its own writer had counts.
            let unset = (data, object.clone(), *maker);
            if !state.unset.contains(&unset) {
                return None;
            }
        }
    }

    /// The entry that removed `object` without the writer of the change at `at` having seen it.
    pub fn removed_by(&self, at: ChangeKey, data: DataId, object: &Value) -> Option<LogKey> {
        let touches = self.rules.touches(self.reg, data, object);
        let mut touches = touches.iter().rev();
        let removal = touches.find(|((key, _), touch)| {
            *touch == Touch::Drops
                && *key < at.0
                && self.effective.contains(key)
                && apart(self.rules, key, &at.0)
        });
        removal.map(|((key, _), _)| *key)
    }

    /// Whether the missing `object` can be gone by an entry the writer of the change at `at` had
    /// not seen, and was not missing for them too.
    pub fn is_gone(&self, state: &State, at: ChangeKey, data: DataId, object: &Value) -> bool {
        let removals = self.rules.removals(self.reg, data);
        let before = removals.partition_point(|key| *key < at.0);
        let mut before = removals[..before].iter();
        before.any(|key| self.effective.contains(key) && apart(self.rules, key, &at.0))
            || self.undone_maker(state, at, data, object).is_some()
    }

    /// The parts of `data` that `args`, written at `key`, changes while their solve is another one
    /// than its writer had: an entry the branch applies was unseen, or one they had is undone.
    /// `rewritten` tells that they wrote other `args`.
    pub fn solved_apart(
        &self,
        state: &State,
        hooks: &SolveHooks,
        key: &LogKey,
        data: DataId,
        args: &ErasedDataTransactionArgs,
        rewritten: bool,
    ) -> Vec<Value> {
        let Some(current) = state.data.get(&data) else {
            return Vec::new();
        };
        let apart = |object: &Value| {
            let shows = (self.branch, self.history);
            self.rules
                .solved_other(self.reg, (data, object), key, shows)
        };
        let solved = (hooks.solved)(current, args, rewritten).into_iter();
        solved
            .filter(|(part, _)| !(hooks.solves_again)(current, part))
            .filter(|(_, objects)| objects.iter().any(apart))
            .map(|(part, _)| part)
            .collect()
    }

    /// Where the entry at `key`, whose `args` move an object that is gone, would have put it:
    /// entries of its writer that name its place mean that one.
    pub fn moved_in_vain(
        &self,
        state: &State,
        hooks: &ObjectHooks,
        key: &LogKey,
        data: DataId,
        args: &ErasedDataTransactionArgs,
        put: &Put,
    ) -> Option<Taken> {
        let current = state.data.get(&data)?;
        if !(hooks.moves)(args).contains(&put.object) || (hooks.exists)(current, &put.object) {
            return None;
        }
        let concerns =
            |taken: &&Taken| taken.object == put.object && apart(self.rules, &taken.entry, key);
        let entry = state.taken.get(&data)?.iter().rev().find(concerns)?.entry;
        Some(Taken {
            object: put.object.clone(),
            now: Some(put.at.clone()),
            back: None,
            entry,
            by: TakenBy::Vain(*key),
        })
    }
}

/// Makes `name` mean `now` in `stand_ins`.
fn meaning(stand_ins: &mut StandIns, name: &str, now: &str) {
    if name == now {
        stand_ins.remove(name);
    } else {
        stand_ins.insert(name.to_string(), StandIn::Name(now.to_string()));
    }
}

/// A rename or deletion that reaches some of the objects that have one name, so each side goes on
/// with its own value and the uses that mean it.
struct Parting<'a> {
    by: Repairs<'a>,
    hooks: &'a ObjectHooks,
    names: &'a Names,
    at: ChangeKey,
    data: DataId,
    now: &'a Named,
    after: &'a Named,
}

impl Parting<'_> {
    fn transactions(&self, state: &State) -> Vec<ErasedDataTransactionArgs> {
        let Some(data) = state.data.get(&self.data) else {
            return Vec::new();
        };
        let parted = self.now.parted(self.after);
        let is_parted = |name: &String| parted.contains(name.as_str());
        let mut all = Vec::new();
        for text in (self.hooks.texts)(data) {
            let own = match (self.hooks.naming)(&text) {
                Some(Naming::Sets(name)) => Some(name),
                _ => None,
            };
            let mentions = (self.hooks.names)(&text);
            if own.as_ref().is_some_and(is_parted) || !mentions.iter().any(is_parted) {
                continue;
            }
            let next = self.text(&text, own.as_deref());
            if (self.hooks.text)(&next) != (self.hooks.text)(&text) {
                all.push(next);
            }
        }
        let mut sets = Vec::new();
        for name in &parted {
            let [old, new] = [self.now, self.after].map(|named| named.holders(name));
            let first = new.and_then(Objects::first);
            // The one added first gives the parameter its id.
            let again = old.is_some() && old.and_then(Objects::first) != first;
            if again {
                all.extend((self.hooks.unname)(name));
            }
            let Some((first, new)) = first.zip(new) else {
                continue;
            };
            if again || old.is_none() {
                sets.extend(self.set(*first, name));
            }
            sets.extend(self.last_set(new).and_then(|at| self.set(at, name)));
        }
        all.extend(sets);
        all
    }

    fn last_set(&self, objects: &Objects) -> Option<ChangeKey> {
        let applies = |entry: &LogKey| self.by.effective.contains(entry);
        let (rules, hooks) = (self.by.rules, self.hooks);
        self.names.last_set(rules, hooks, self.at, applies, objects)
    }

    /// The change at `at`, which sets an object, for the one of the name `name`.
    fn set(&self, at: ChangeKey, name: &str) -> Option<ErasedDataTransactionArgs> {
        let args = names::args_at(self.by.rules, at)?;
        let mut stand_ins = self.meant_by(at, args, self.after);
        meaning(&mut stand_ins, (self.hooks.naming)(args)?.name(), name);
        Some((self.hooks.follow_names)(args, &stand_ins))
    }

    /// What stands in `named` for the names in `args`, the change at `at`.
    fn meant_by(&self, at: ChangeKey, args: &ErasedDataTransactionArgs, named: &Named) -> StandIns {
        if self.by.rules.entry(&at.0).seen.is_none() {
            return StandIns::new();
        }
        let had = self.names.had(self.by.rules, self.hooks, at);
        let mentions = (self.hooks.names)(args);
        let (all, rules) = (self.names, self.by.rules);
        let means = |objects: &Objects| all.seen_by(rules, self.hooks, at, objects);
        all.stand_ins(rules, self.hooks, &mentions, (&had, &means), named)
    }

    /// The transaction that writes `text`, as the data shows it, with its names as they are after
    /// the parting. `own` is the name of the object it is the text of.
    fn text(
        &self,
        text: &ErasedDataTransactionArgs,
        own: Option<&str>,
    ) -> ErasedDataTransactionArgs {
        let hooks = self.hooks;
        let written = own.map_or_else(
            || self.last_text(&(hooks.text)(text)?.0),
            |own| self.last_set(self.now.holders(own)?),
        );
        let args = written.and_then(|at| Some((at, names::args_at(self.by.rules, at)?)));
        if let Some((at, args)) = args {
            let named = |named: &Named| {
                let mut stand_ins = self.meant_by(at, args, named);
                if let (Some(naming), Some(own)) = ((hooks.naming)(args), own) {
                    meaning(&mut stand_ins, naming.name(), own);
                }
                stand_ins
            };
            let before = named(self.now);
            // The text can be from another place, or its names from who took them since.
            if (hooks.text)(&(hooks.follow_names)(args, &before)) == (hooks.text)(text) {
                let mut after = leaves(&before, named(self.after));
                if at.0 == self.at.0 || self.by.rules.used(&at.0, &self.at.0) {
                    after.retain(|_, stand_in| *stand_in != StandIn::Nothing);
                }
                return (hooks.follow_names)(args, &after);
            }
        }
        let mentions = (hooks.names)(text);
        let (names, rules) = (self.names, self.by.rules);
        let applies = |entry: &LogKey| self.by.effective.contains(entry);
        let means = |objects: &Objects| names.shown_of(rules, hooks, self.at, applies, objects);
        let after = names.stand_ins(rules, hooks, &mentions, (self.now, &means), self.after);
        let mut after = leaves(&StandIns::new(), after);
        after.retain(|_, stand_in| *stand_in != StandIn::Nothing);
        (hooks.follow_names)(text, &after)
    }

    /// The last change that wrote the text at `place`.
    fn last_text(&self, place: &Value) -> Option<ChangeKey> {
        let mut entries = self.by.effective.range(..=self.at.0).rev();
        entries.find_map(|key| {
            let LogPayload::Changes(changes) = &self.by.rules.entry(key).payload else {
                return None;
            };
            let writes = |(i, change): &(usize, &Change)| {
                (*key, *i) < self.at
                    && change.applied().is_some_and(|(id, args)| {
                        id == self.data
                            && (self.hooks.text)(args).is_some_and(|(at, _)| at == *place)
                    })
            };
            let last = changes.iter().enumerate().rev().find(writes)?.0;
            Some((*key, last))
        })
    }
}

/// `after` with what a parting leaves told from what was left `before`.
fn leaves(before: &StandIns, mut after: StandIns) -> StandIns {
    for (name, stand_in) in &mut after {
        if let (StandIn::Left(left), None | Some(StandIn::Name(_))) =
            (&mut *stand_in, before.get(name))
        {
            *stand_in = StandIn::Leaves(std::mem::take(left));
        }
    }
    after
}

/// An edit of an entry written with what its writer had seen, which has no effect on a branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostEdit {
    pub branch: BranchId,
    pub data: DataId,
    /// The entry holding the edit.
    pub entry: LogKey,
    /// What it edits, as the module names it, `Null` for the data itself.
    pub object: Value,
    /// The entry that removed it without having seen the edit, `None` when it was missing as
    /// the edit applied.
    pub removed_by: Option<LogKey>,
    /// The undone entry that had made it, when it was missing for that as the edit applied.
    pub undone: Option<LogKey>,
}

/// Whether `part` is `whole` or a part of it: its name holds every field of the other's.
fn is_part(part: &Value, whole: &Value) -> bool {
    match (part, whole) {
        (_, Value::Null) => true,
        (Value::Object(part), Value::Object(whole)) => whole
            .iter()
            .all(|(key, value)| part.get(key) == Some(value)),
        _ => part == whole,
    }
}

/// An edit of an object by its name.
struct NamedEdit {
    data: DataId,
    entry: LogKey,
    objects: Objects,
    /// The object as the entry names it.
    named: Value,
    removed_by: Option<LogKey>,
}

/// How `object` of `data` went last.
fn last_taken<'s>(state: &'s State, data: DataId, object: &Value) -> Option<&'s Taken> {
    let mut taken = state.taken.get(&data)?.iter().rev();
    taken.find(|taken| taken.now.is_none() && taken.object == *object)
}

/// Collects the lost edits of a branch while a replay shows its changes.
struct Losses<'a> {
    by: Repairs<'a>,
    branch: BranchId,
    /// The entries of the edits in effect so far, by what they edit as it is named now.
    alive: HashMap<DataId, HashMap<Value, Vec<LogKey>>>,
    lost: Vec<LostEdit>,
    alive_named: Vec<NamedEdit>,
    lost_named: Vec<NamedEdit>,
    /// The objects the change about to apply sets, which exist once it applied.
    sets: Vec<Value>,
    /// The number of objects taken from its data before the change.
    taken: usize,
    /// Nothing can go with the change about to apply.
    keeps: bool,
    /// Those of `lost` by their data, entry and object whose object went alone.
    alone: BTreeSet<(DataId, LogKey, String)>,
    /// The places that went with the ones that stand in for them, in key order.
    followed: Vec<(DataId, Value, Value)>,
    /// Edits of what is missing while an entry has something that went alone back, by the entry.
    /// What takes it again puts back what else went.
    waiting: Vec<(DataId, LogKey, Value, LogKey)>,
    /// Whether to look for what is gone after every change, also one said to remove nothing.
    in_full: bool,
}

impl Losses<'_> {
    fn exists(&self, state: &State, data: DataId, object: &Value) -> bool {
        let Some(d) = state.data.get(&data) else {
            return false;
        };
        let Some(hooks) = self.by.reg.hooks(d.module).objects else {
            return true;
        };
        // What an edit gave an object that went alone is still there without it.
        let held = || {
            let back = last_taken(state, data, object)?.back.as_ref()?;
            let on = (hooks.edits)(back.last()?);
            Some(on.iter().all(|object| (hooks.exists)(d, object)))
        };
        object.is_null() || (hooks.exists)(d, object) || held() == Some(true)
    }

    /// Keeps the edit of `object` by the entry at `key` as one in effect.
    fn live(&mut self, data: DataId, object: Value, key: LogKey) {
        let edits = self.alive.entry(data).or_default();
        edits.entry(object).or_default().push(key);
    }

    /// Lists the edits of `objects` by the change at `at`, which are missing as it applies.
    fn miss(&mut self, state: &State, at: ChangeKey, data: DataId, objects: Vec<Value>) {
        let mut wholes: Vec<(Value, bool)> = Vec::new();
        for object in objects {
            let known = wholes
                .iter()
                .find(|(whole, _)| is_part(&object, whole))
                .map(|(_, lost)| *lost);
            let lost = known.unwrap_or_else(|| {
                let lost = self.is_lost(state, at, data, &object);
                wholes.push((object.clone(), lost));
                lost
            });
            if lost {
                self.lose(state, data, at, object, None);
            }
        }
    }

    /// Whether the edit at `at` of the missing `object` was lost to another writer, instead of
    /// taken back by its own or left without effect as its writer saw it.
    fn is_lost(&self, state: &State, at: ChangeKey, data: DataId, object: &Value) -> bool {
        let key = &at.0;
        let maker = self.by.undone_maker(state, at, data, object);
        maker.map_or_else(
            || self.written_apart(key),
            |maker| !self.taken_back(&maker, key),
        )
    }

    /// Whether the entry at `maker` was undone in the session of the edit at `key`, or by the
    /// same user after seeing the edit on the branch they undid it on.
    fn taken_back(&self, maker: &LogKey, key: &LogKey) -> bool {
        if maker.session == key.session {
            return true;
        }
        let rules = self.by.rules;
        let one_branch = rules.branch_of(maker.session) == rules.branch_of(key.session);
        // Who holds an edit of another branch and has not merged it does not see it.
        let seen = |undo: &LogKey| {
            (one_branch && rules.history_of(undo).contains(key)) || rules.used(key, undo)
        };
        rules.user_of(maker.session) == rules.user_of(key.session)
            && rules.index.entries.iter().any(|(undo, entry)| {
                undo.session == maker.session
                    && undo > key
                    && matches!(entry.payload, LogPayload::Undo)
                    && seen(undo)
            })
    }

    /// Whether the branch shows something else below the entry at `key` than its writer had, by
    /// another writer's doing.
    fn written_apart(&self, key: &LogKey) -> bool {
        let Some(branch) = self.by.rules.branch_of(key.session) else {
            return false;
        };
        let had = self
            .by
            .rules
            .effective(branch, &self.by.rules.history_of(key));
        let changes =
            |k: &&LogKey| matches!(self.by.rules.entry(k).payload, LogPayload::Changes(_));
        let unseen = |k: &LogKey| !had.contains(k);
        let undone = |k: &LogKey| !self.by.effective.contains(k) && !self.taken_back(k, key);
        self.by.effective.range(..key).filter(changes).any(unseen)
            || had.iter().filter(changes).any(undone)
    }

    fn before(&mut self, at: ChangeKey, change: &Change, state: &State) {
        if self.waiting.first().is_some_and(|(.., by)| *by != at.0) {
            self.stop_waiting(state);
        }
        self.taken = 0;
        self.keeps = false;
        self.sets.clear();
        let Some((id, args)) = change.applied() else {
            return;
        };
        self.taken = state.taken.get(&id).map_or(0, Vec::len);
        let key = &at.0;
        let hooks = self.by.reg.hooks(args.module);
        if self.by.rules.entry(key).seen.is_none() || hooks.project_wide {
            return;
        }
        let mut objects = vec![Value::Null];
        if let Some(hooks) = hooks.objects.filter(|_| !state.data.contains_key(&id)) {
            objects.extend((hooks.edits)(args));
        } else if let Some(hooks) = hooks.objects {
            let repaired = self.by.repair(state, &hooks, at, id, args);
            if let Some(naming) = (hooks.naming)(args) {
                self.name(state, &hooks, at, id, &naming, &repaired);
            }
            match repaired {
                Repaired::Several(_) => objects.extend((hooks.edits)(args)),
                Repaired::Applies(args) => {
                    let current = &state.data[&id];
                    self.keeps = !self.in_full && !(hooks.removes)(current, &args);
                    objects.extend((hooks.edits)(&args));
                    self.sets = (hooks.sets)(&args);
                }
                Repaired::Around(args, ..) => {
                    objects.extend((hooks.edits)(&args));
                    self.sets = (hooks.sets)(&args);
                }
                Repaired::Nothing => {
                    let followed = |object: &Value| {
                        let mut taken = state.taken.get(&id).into_iter().flatten();
                        taken.any(|t| t.object == *object && t.now.is_some())
                    };
                    let edits = (hooks.edits)(args).into_iter();
                    objects.extend(edits.filter(|object| !followed(object)));
                }
                Repaired::Gone(object, ..) => {
                    if (hooks.naming)(args).is_none() {
                        self.miss(state, at, id, vec![object]);
                    }
                    objects.extend((hooks.edits)(args));
                }
            }
        }
        let (there, missing): (Vec<Value>, Vec<Value>) = objects
            .into_iter()
            .partition(|object| self.exists(state, id, object));
        for object in there {
            self.live(id, object, *key);
        }
        self.miss(state, at, id, missing);
    }

    /// Follows the change at `at`, which names an object and which the branch applies as
    /// `repaired`.
    fn name(
        &mut self,
        state: &State,
        hooks: &ObjectHooks,
        at: ChangeKey,
        data: DataId,
        naming: &Naming,
        repaired: &Repaired,
    ) {
        let names = self.by.names(state, data);
        let objects = names.meant(self.by.rules, hooks, at, naming.name());
        if objects.is_empty() {
            return;
        }
        let now = names.now(hooks, Some(at), |entry| self.by.effective.contains(entry));
        if matches!(naming, Naming::Drops { .. }) {
            let rules = self.by.rules;
            self.lost_named.retain(|edit| {
                edit.data != data
                    || edit.objects.is_disjoint(&objects)
                    || apart(rules, &edit.entry, &at.0)
            });
            let after = names.applied(hooks, &now, at);
            let gone = |edit: &NamedEdit| {
                edit.data == data
                    && !edit.objects.is_disjoint(&objects)
                    && after.names(&edit.objects).is_empty()
            };
            let alive = std::mem::take(&mut self.alive_named);
            let (gone, alive): (Vec<_>, Vec<_>) = alive.into_iter().partition(gone);
            self.alive_named = alive;
            self.lose_named(gone, at.0);
            return;
        }
        let known = objects
            .iter()
            .any(|object| now.knows(object) || !self.taken_back(&object.0, &at.0));
        let edit = NamedEdit {
            data,
            entry: at.0,
            objects,
            named: (hooks.object_named)(naming.name()),
            removed_by: None,
        };
        match repaired {
            Repaired::Gone(..) if known => self.lost_named.push(edit),
            Repaired::Gone(..) => {}
            // `Nothing` when the other writer gave the object the same name.
            _ => self.alive_named.push(edit),
        }
    }

    /// Lists those of `edits` whose writer the entry at `key`, which removed what they edit, had
    /// not seen.
    fn lose_named(&mut self, edits: Vec<NamedEdit>, key: LogKey) {
        let apart = edits
            .into_iter()
            .filter(|edit| apart(self.by.rules, &edit.entry, &key));
        self.lost_named.extend(apart.map(|edit| NamedEdit {
            removed_by: Some(key),
            ..edit
        }));
    }

    fn after(&mut self, key: &LogKey, change: &Change, state: &State) {
        if let Some((id, _)) = change.applied() {
            let taken = state.taken.get(&id).into_iter().flatten().skip(self.taken);
            self.followed
                .extend(taken.filter_map(|t| Some((id, t.object.clone(), t.now.clone()?))));
        }
        let touched: Vec<DataId> = match change {
            Change::Transaction { id, .. }
            | Change::Resolve { id: Some(id), .. }
            | Change::DeleteData(id) => vec![*id],
            Change::DeleteDocument(_) | Change::DeleteFolder(_) => {
                self.alive.keys().copied().collect()
            }
            _ => return,
        };
        for data in touched {
            for object in std::mem::take(&mut self.sets) {
                if self.exists(state, data, &object) {
                    self.live(data, object, *key);
                }
            }
            let taken = state.taken.get(&data).map_or(&[][..], Vec::as_slice);
            if self.keeps && taken.len() <= self.taken {
                continue;
            }
            for taken in taken
                .iter()
                .skip(self.taken)
                .filter(|t| t.by == TakenBy::Entry)
            {
                let now = taken.now.as_ref();
                let Some(now) = now.filter(|now| self.exists(state, data, now)) else {
                    continue;
                };
                let edits = self.alive.entry(data).or_default();
                if let Some(moved) = edits.remove(&taken.object) {
                    edits.entry(now.clone()).or_default().extend(moved);
                }
            }
            self.settle(state, data, *key);
        }
    }

    /// Lists the edits of `data` which went with `object`, which was gone as the entry at `key`
    /// set it or built on it.
    fn removed(&mut self, state: &State, data: DataId, key: LogKey, object: &Value) {
        for (data, edit, object, by) in std::mem::take(&mut self.waiting) {
            if self.exists(state, data, &object) {
                self.live(data, object, edit);
            } else {
                self.waiting.push((data, edit, object, by));
            }
        }
        let at = (key, usize::MAX);
        if let Some(by) = self.by.removed_by(at, data, object) {
            self.settle(state, data, by);
            return;
        }
        let lost = self.is_lost(state, at, data, object);
        for (object, edits) in self.take_gone(state, data) {
            for edit in edits.into_iter().filter(|_| lost) {
                self.lose(state, data, (edit, usize::MAX), object.clone(), None);
            }
        }
    }

    /// Takes the edits of `data` whose object is gone out of those in effect.
    fn take_gone(&mut self, state: &State, data: DataId) -> Vec<(Value, Vec<LogKey>)> {
        let Some(mut edits) = self.alive.remove(&data) else {
            return Vec::new();
        };
        let gone = edits.extract_if(|object, _| !self.exists(state, data, object));
        let gone = gone.collect();
        self.alive.insert(data, edits);
        gone
    }

    /// Lists the edits of `data` whose object the entry at `key` removed without having seen
    /// them.
    fn settle(&mut self, state: &State, data: DataId, key: LogKey) {
        if !state.data.contains_key(&data) {
            let alive = std::mem::take(&mut self.alive_named);
            let (gone, alive): (Vec<_>, Vec<_>) =
                alive.into_iter().partition(|edit| edit.data == data);
            self.alive_named = alive;
            self.lose_named(gone, key);
        }
        for (object, edits) in self.take_gone(state, data) {
            for edit in edits {
                if state.has_back(data) {
                    self.waiting.push((data, edit, object.clone(), key));
                } else if apart(self.by.rules, &edit, &key) {
                    self.lose(state, data, (edit, usize::MAX), object.clone(), Some(key));
                }
            }
        }
    }

    /// Lists the edits of `waiting`, whose objects are still missing after the entry.
    fn stop_waiting(&mut self, state: &State) {
        for (data, edit, object, by) in std::mem::take(&mut self.waiting) {
            if apart(self.by.rules, &edit, &by) {
                self.lose(state, data, (edit, usize::MAX), object, Some(by));
            }
        }
    }

    /// Whether the entry of the edit, or one whose writer had seen it, removed what it edits.
    fn removed_after(&self, lost: &LostEdit) -> bool {
        let applied = |key: &LogKey| {
            let changes = match &self.by.rules.entry(key).payload {
                LogPayload::Changes(changes) => changes.as_slice(),
                _ => &[],
            };
            let applied = changes.iter().filter_map(Change::applied);
            applied.filter(|(id, _)| *id == lost.data)
        };
        let objects = |args: &ErasedDataTransactionArgs| self.by.reg.hooks(args.module).objects;
        let mut names = vec![lost.object.clone()];
        for (_, args) in applied(&lost.entry) {
            let Some(hooks) = objects(args) else {
                continue;
            };
            let asked = (hooks.sets)(args).into_iter().chain((hooks.edits)(args));
            names.extend(asked.filter(|asked| self.stands_in(lost.data, &lost.object, asked)));
        }
        let has = |objects: Vec<Value>, whole: bool| {
            objects.iter().any(|object| {
                let mut names = names.iter();
                names.any(|name| object == name || (whole && is_part(name, object)))
            })
        };
        let went_alone = (lost.data, lost.entry, lost.object.to_string());
        let went_alone = self.alone.contains(&went_alone);
        let drops = |args| {
            objects(args).is_some_and(|hooks| {
                let mut drops = (hooks.drops)(args);
                // Who takes an object alone keeps what the edit gave it, for others to remove.
                let released = (hooks.releases)(args);
                drops.retain(|object| went_alone || !released.contains(object));
                has(drops, true)
            })
        };
        let mut gone = false;
        for (_, args) in applied(&lost.entry) {
            let edits = objects(args).is_some_and(|hooks| {
                has((hooks.edits)(args), false) || has((hooks.sets)(args), false)
            });
            gone = drops(args) || (gone && !edits);
        }
        let mut later = self.by.effective.range(lost.entry..);
        gone || later.any(|key| {
            self.by.rules.used(&lost.entry, key) && applied(key).any(|(_, args)| drops(args))
        })
    }

    /// Whether `object` is what the place `asked` came to mean.
    fn stands_in(&self, data: DataId, object: &Value, asked: &Value) -> bool {
        let mut name = asked;
        self.followed.iter().any(|(d, from, to)| {
            if *d == data && from == name {
                name = to;
            }
            name == object
        })
    }

    fn lose(
        &mut self,
        state: &State,
        data: DataId,
        at: ChangeKey,
        object: Value,
        removed_by: Option<LogKey>,
    ) {
        let entry = at.0;
        let undone = || self.by.undone_maker(state, at, data, &object);
        let undone = removed_by.map_or_else(undone, |_| None);
        if last_taken(state, data, &object).is_some_and(|taken| taken.back.is_some()) {
            self.alone.insert((data, entry, object.to_string()));
        }
        self.lost.push(LostEdit {
            branch: self.branch,
            data,
            entry,
            object,
            removed_by,
            undone,
        });
    }
}

impl Project {
    /// The edits that have no effect on `branch`, in key order.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub fn lost_edits(
        &self,
        reg: &ModuleRegistry,
        branch: BranchId,
    ) -> Result<Vec<LostEdit>, ProjectViewError> {
        self.find_lost_edits(reg, branch, false)
    }

    /// [`Project::lost_edits`] looking for all that is gone after every change, slow on a long
    /// log. For tests that both find the same.
    #[doc(hidden)]
    pub fn lost_edits_in_full(
        &self,
        reg: &ModuleRegistry,
        branch: BranchId,
    ) -> Result<Vec<LostEdit>, ProjectViewError> {
        self.find_lost_edits(reg, branch, true)
    }

    fn find_lost_edits(
        &self,
        reg: &ModuleRegistry,
        branch: BranchId,
        in_full: bool,
    ) -> Result<Vec<LostEdit>, ProjectViewError> {
        let rules = Rules::new(&self.log, reg);
        let history = rules.up_to(Upto::Tip);
        let effective = rules.effective(branch, &history);
        let mut losses = Losses {
            by: Repairs {
                reg,
                rules: &rules,
                branch,
                history: &history,
                effective: &effective,
            },
            branch,
            alive: HashMap::new(),
            lost: Vec::new(),
            alive_named: Vec::new(),
            lost_named: Vec::new(),
            sets: Vec::new(),
            taken: 0,
            keeps: false,
            alone: BTreeSet::new(),
            followed: Vec::new(),
            waiting: Vec::new(),
            in_full,
        };
        let state = replay::observe(
            &rules,
            reg,
            self.user,
            branch,
            &history,
            &mut |state, seen| match seen {
                Observed::Before(at, change) => losses.before(at, change, state),
                Observed::After(at, change) => losses.after(&at.0, change, state),
                Observed::Removed(data, key, object) => losses.removed(state, data, key, object),
            },
        )?;
        losses.stop_waiting(&state);
        let mut lost = std::mem::take(&mut losses.lost);
        lost.retain(|lost| !losses.removed_after(lost));
        let undone = |edit: &NamedEdit| {
            let mut makers = edit.objects.iter().map(|object| object.0);
            let undone = makers.find(|maker| !effective.contains(maker));
            undone.filter(|_| edit.removed_by.is_none())
        };
        lost.extend(losses.lost_named.into_iter().map(|edit| LostEdit {
            branch,
            data: edit.data,
            entry: edit.entry,
            undone: undone(&edit),
            object: edit.named,
            removed_by: edit.removed_by,
        }));
        lost.sort_by_cached_key(|lost| (lost.entry, lost.data, lost.object.to_string()));
        lost.dedup();
        Ok(lost)
    }
}

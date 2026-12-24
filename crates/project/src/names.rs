//! Which object each writer meant by a name another one can get later, such as that of a
//! parameter (`docs/specs/history-semantics.md` section 16, Names of parameters).
//!
//! An object is told by the change that made it. What a writer meant follows from the entries
//! they had alone, so it is the same in every replay. Several objects made apart under one name
//! have it together, and show as one, until a rename or a deletion parts them.

use crate::history::LogKey;
use crate::hooks::{Naming, ObjectHooks, StandIn, StandIns};
use crate::module_data::{ErasedDataTransactionArgs, ModuleRegistry};
use crate::oplog::LogPayload;
use crate::reach::{Marked, Seen};
use crate::rules::Rules;
use crate::DataId;
use serde_json::Value;
use std::borrow::Borrow;
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// A change, by its entry and its place in it.
pub type ChangeKey = (LogKey, usize);

/// Objects, each by the change that made it.
pub type Objects = BTreeSet<ChangeKey>;

/// What became of an object.
#[derive(Clone, Debug)]
enum Stands {
    Named(Rc<str>),
    /// The op at this place dropped it.
    Gone(usize),
}

#[derive(Clone, Debug)]
struct Object {
    made_as: Rc<str>,
    stands: Stands,
    /// The op that last renamed it.
    renamed: Option<usize>,
}

/// Which of the ops something counts, one bit each without zeros at the end.
type Bits = Vec<u64>;

fn has_bit(bits: &[u64], i: usize) -> bool {
    bits.get(i / 64)
        .is_some_and(|word| word >> (i % 64) & 1 == 1)
}

fn trimmed(mut bits: Bits) -> Bits {
    while bits.last() == Some(&0) {
        bits.pop();
    }
    bits
}

/// A map in parts, which a copy shares until it changes them.
#[derive(Clone, Debug)]
struct Shared<K, V>([Rc<BTreeMap<K, V>>; 64]);

impl<K, V> Default for Shared<K, V> {
    fn default() -> Self {
        Self(std::array::from_fn(|_| Rc::default()))
    }
}

impl<K: Ord + Clone, V: Clone> Shared<K, V> {
    fn part<Q: Hash + ?Sized>(key: &Q) -> usize {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        usize::try_from(hasher.finish() % 64).expect("it is below 64")
    }

    fn get<Q: Hash + Ord + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.0[Self::part(key)].get(key)
    }

    /// The part of the map with `key`, to change it.
    fn part_mut<Q: Hash + ?Sized>(&mut self, key: &Q) -> &mut BTreeMap<K, V> {
        Rc::make_mut(&mut self.0[Self::part(key)])
    }
}

/// The objects some of the ops made and the names they have after them.
#[derive(Clone, Debug, Default)]
pub struct Named {
    ops: Bits,
    objects: Shared<ChangeKey, Object>,
    now: Shared<Rc<str>, Objects>,
}

impl Named {
    /// The name `object` has now.
    pub fn name(&self, object: &ChangeKey) -> Option<&str> {
        match &self.objects.get(object)?.stands {
            Stands::Named(name) => Some(name),
            Stands::Gone(_) => None,
        }
    }

    /// The names `objects` have now.
    pub fn names(&self, objects: &Objects) -> BTreeSet<&str> {
        objects.iter().filter_map(|o| self.name(o)).collect()
    }

    /// The objects that have `name` now.
    pub fn holders(&self, name: &str) -> Option<&Objects> {
        self.now.get(name)
    }

    /// Whether an op made `object`, which can be gone.
    pub fn knows(&self, object: &ChangeKey) -> bool {
        self.objects.get(object).is_some()
    }

    /// The names whose objects are others in `after`.
    pub fn parted(&self, after: &Self) -> BTreeSet<Rc<str>> {
        let parts = self.now.0.iter().zip(&after.now.0);
        let parts = parts.filter(|(now, after)| !Rc::ptr_eq(now, after));
        let names = parts.flat_map(|(now, after)| {
            let names = now.keys().chain(after.keys());
            names.filter(|name| now.get(*name) != after.get(*name))
        });
        names.cloned().collect()
    }

    fn make(&mut self, object: ChangeKey, made_as: &str, name: &str) {
        let name: Rc<str> = name.into();
        let holders = self.now.part_mut(&*name);
        holders.entry(Rc::clone(&name)).or_default().insert(object);
        self.objects.part_mut(&object).insert(
            object,
            Object {
                made_as: made_as.into(),
                stands: Stands::Named(name),
                renamed: None,
            },
        );
    }

    fn end(&mut self, object: &ChangeKey, stands: Stands) {
        let Some(it) = self.objects.part_mut(object).get_mut(object) else {
            return;
        };
        if let Stands::Named(name) = std::mem::replace(&mut it.stands, stands) {
            let names = self.now.part_mut(&*name);
            if let Some(holders) = names.get_mut(&name) {
                holders.remove(object);
                if holders.is_empty() {
                    names.remove(&name);
                }
            }
        }
    }

    fn rename(&mut self, objects: &[ChangeKey], to: &str, op: usize) {
        let to: Rc<str> = to.into();
        for object in objects {
            self.end(object, Stands::Named(Rc::clone(&to)));
            if let Some(it) = self.objects.part_mut(object).get_mut(object) {
                it.renamed = Some(op);
            }
            let holders = self.now.part_mut(&*to);
            holders.entry(Rc::clone(&to)).or_default().insert(*object);
        }
    }
}

#[derive(Debug)]
enum Does {
    Makes(String),
    Renames {
        objects: Objects,
        from: String,
        to: String,
    },
    Drops {
        objects: Objects,
        left: Option<Value>,
    },
    /// What an entry of format version 1 does, which means the names as the replay has them.
    AsWritten(Naming),
}

/// A change that makes, renames or drops an object.
#[derive(Debug)]
struct Op {
    at: ChangeKey,
    does: Does,
    /// What its writer had.
    had: Rc<Named>,
    /// The names in what it leaves where the name was used.
    mentions: Vec<String>,
}

/// The changes to the names in one data of a log.
#[derive(Debug)]
pub struct Names {
    /// The changes that make, rename or drop an object, in key order.
    ops: Vec<Op>,
    /// The changes that only set an object, in key order.
    sets: Vec<ChangeKey>,
    /// The names after the ops of each set of them asked for, the empty one those of a copy.
    after: RefCell<HashMap<Bits, Rc<Named>>>,
    /// The entries of `ops`.
    marked: Marked,
    /// The names of who had seen something of `marked`.
    seen: RefCell<HashMap<Seen, Rc<Named>>>,
}

impl Names {
    /// The names in `data`, which `copied` lists with the entry that made it for a copy.
    pub fn new(
        rules: &Rules,
        reg: &ModuleRegistry,
        data: DataId,
        copied: Option<&(LogKey, Vec<String>)>,
    ) -> Self {
        let mut base = Named::default();
        if let Some((entry, all)) = copied {
            for (i, name) in all.iter().enumerate() {
                base.make((*entry, usize::MAX - i), name, name);
            }
        }
        let mut names = Self {
            ops: Vec::new(),
            sets: Vec::new(),
            after: RefCell::new(HashMap::from([(Bits::new(), Rc::new(base))])),
            marked: Marked::default(),
            seen: RefCell::default(),
        };
        for (key, entry) in &rules.index.entries {
            let LogPayload::Changes(changes) = &entry.payload else {
                continue;
            };
            for (i, change) in changes.iter().enumerate() {
                let Some((_, args)) = change.applied().filter(|(id, _)| *id == data) else {
                    continue;
                };
                let Some(hooks) = reg.hooks(args.module).objects else {
                    continue;
                };
                let Some(naming) = (hooks.naming)(args) else {
                    continue;
                };
                let at = (*key, i);
                let (does, had) = if entry.seen.is_none() {
                    if matches!(naming, Naming::Sets(_)) {
                        names.sets.push(at);
                    }
                    (Does::AsWritten(naming), Rc::default())
                } else {
                    let had = names.had(rules, &hooks, at);
                    let objects = had.holders(naming.name()).cloned();
                    let does = match (naming, objects) {
                        (Naming::Sets(name), None) => Does::Makes(name),
                        (Naming::Renames { from, to }, Some(objects)) => {
                            Does::Renames { objects, from, to }
                        }
                        (Naming::Drops { left, .. }, Some(objects)) => {
                            Does::Drops { objects, left }
                        }
                        (Naming::Sets(_), Some(_)) => {
                            names.sets.push(at);
                            continue;
                        }
                        (_, None) => continue,
                    };
                    (does, had)
                };
                let mentions = match &does {
                    Does::Drops { .. } => (hooks.names)(args),
                    _ => Vec::new(),
                };
                rules.mark(&mut names.marked, key);
                names.ops.push(Op {
                    at,
                    does,
                    had,
                    mentions,
                });
            }
        }
        names
    }

    /// The names after the ops in `bits`.
    fn after(&self, hooks: &ObjectHooks, bits: Bits) -> Rc<Named> {
        let mut bits = trimmed(bits);
        let mut left = Vec::new();
        let mut named = loop {
            if let Some(named) = self.after.borrow().get(&bits) {
                break Rc::clone(named);
            }
            let word = bits.len() - 1;
            let bit = 63 - bits[word].leading_zeros() as usize;
            left.push(word * 64 + bit);
            bits[word] &= !(1 << bit);
            bits = trimmed(bits);
        };
        if left.is_empty() {
            return named;
        }
        let mut next = (*named).clone();
        for op in left.into_iter().rev() {
            self.apply(hooks, &mut next, op);
        }
        named = Rc::new(next);
        self.after
            .borrow_mut()
            .insert(named.ops.clone(), Rc::clone(&named));
        named
    }

    /// The ops `applies` accepts, of the changes before `before` when given.
    fn bits(&self, before: Option<ChangeKey>, applies: impl Fn(&ChangeKey) -> bool) -> Bits {
        let count = self
            .ops
            .partition_point(|op| before.is_none_or(|before| op.at < before));
        let mut bits = vec![0; count.div_ceil(64)];
        for (i, op) in self.ops[..count].iter().enumerate() {
            if applies(&op.at) {
                bits[i / 64] |= 1 << (i % 64);
            }
        }
        bits
    }

    /// The names as the writer of the change at `at` had them.
    pub fn had(&self, rules: &Rules, hooks: &ObjectHooks, at: ChangeKey) -> Rc<Named> {
        let seen = rules.seen(&self.marked, &at.0);
        let known = seen
            .as_ref()
            .and_then(|seen| self.seen.borrow().get(seen).cloned());
        let mut named = known.unwrap_or_else(|| {
            let named = self.after(
                hooks,
                self.bits(Some((at.0, 0)), |op| rules.used(&op.0, &at.0)),
            );
            if let Some(seen) = seen {
                self.seen.borrow_mut().insert(seen, Rc::clone(&named));
            }
            named
        });
        // What the entry itself did before.
        let own = self.ops.partition_point(|op| op.at < (at.0, 0));
        for op in self.ops[own..].iter().take_while(|op| op.at < at) {
            named = self.applied(hooks, &named, op.at);
        }
        named
    }

    /// The names after those of the changes before `at` whose entry `applies`, or after all of
    /// them.
    pub fn now(
        &self,
        hooks: &ObjectHooks,
        at: Option<ChangeKey>,
        applies: impl Fn(&LogKey) -> bool,
    ) -> Rc<Named> {
        let bits = self.bits(at, |op| applies(&op.0));
        self.after(hooks, bits)
    }

    /// The names once the change at `at` applied to `named`.
    pub fn applied(&self, hooks: &ObjectHooks, named: &Rc<Named>, at: ChangeKey) -> Rc<Named> {
        let Some(op) = self.op(at) else {
            return Rc::clone(named);
        };
        let mut bits = named.ops.clone();
        bits.resize(bits.len().max(op / 64 + 1), 0);
        bits[op / 64] |= 1 << (op % 64);
        self.after(hooks, bits)
    }

    fn op(&self, at: ChangeKey) -> Option<usize> {
        self.ops.binary_search_by_key(&at, |op| op.at).ok()
    }

    /// The objects the change at `at`, whose writer knew them as `name`, sets, renames or drops.
    /// Empty when its writer knew none.
    pub fn meant(&self, rules: &Rules, hooks: &ObjectHooks, at: ChangeKey, name: &str) -> Objects {
        match self.op(at).map(|op| &self.ops[op].does) {
            Some(Does::Makes(_)) => Objects::from([at]),
            Some(Does::Renames { objects, .. } | Does::Drops { objects, .. }) => objects.clone(),
            Some(Does::AsWritten(_)) => Objects::new(),
            None => {
                let had = self.had(rules, hooks, at);
                had.holders(name).cloned().unwrap_or_default()
            }
        }
    }

    /// The last change before `until` whose entry `applies` that gave one of `objects` its value.
    pub fn last_set(
        &self,
        rules: &Rules,
        hooks: &ObjectHooks,
        until: ChangeKey,
        applies: impl Fn(&LogKey) -> bool,
        objects: &Objects,
    ) -> Option<ChangeKey> {
        self.shown(rules, hooks, until, applies, objects)
            .map(|(set, _)| set)
    }

    /// [`Names::last_set`] with those of `objects` that got the value.
    fn shown(
        &self,
        rules: &Rules,
        hooks: &ObjectHooks,
        until: ChangeKey,
        applies: impl Fn(&LogKey) -> bool,
        objects: &Objects,
    ) -> Option<(ChangeKey, Objects)> {
        let made = *objects.last()?;
        let sets = &self.sets[..self.sets.partition_point(|at| *at < until)];
        let sets = sets.iter().rev().take_while(|at| **at > made);
        let mut sets = sets.filter(|at| applies(&at.0));
        let set = sets.find_map(|at| {
            let naming = args_at(rules, *at).and_then(hooks.naming)?;
            let meant = if rules.entry(&at.0).seen.is_some() {
                self.meant(rules, hooks, *at, naming.name())
            } else {
                let now = self.now(hooks, Some(*at), &applies);
                now.holders(naming.name()).cloned().unwrap_or_default()
            };
            let got = &meant & objects;
            (!got.is_empty()).then_some((*at, got))
        });
        Some(set.unwrap_or_else(|| (made, Objects::from([made]))))
    }

    /// Those of `objects` whose value the writer of the change at `at` saw under a name they had
    /// together, the ones set last.
    pub fn seen_by(
        &self,
        rules: &Rules,
        hooks: &ObjectHooks,
        at: ChangeKey,
        objects: &Objects,
    ) -> Objects {
        if objects.len() < 2 {
            return objects.clone();
        }
        let applies = |entry: &LogKey| *entry == at.0 || rules.used(entry, &at.0);
        self.shown_of(rules, hooks, at, applies, objects)
    }

    /// Those of `objects` that got the last value before `until` by an entry that `applies`.
    pub fn shown_of(
        &self,
        rules: &Rules,
        hooks: &ObjectHooks,
        until: ChangeKey,
        applies: impl Fn(&LogKey) -> bool,
        objects: &Objects,
    ) -> Objects {
        self.shown(rules, hooks, until, applies, objects)
            .map_or_else(Objects::new, |(_, shown)| shown)
    }

    /// What stands in `now` for each of the names `mentions` that means something else there to a
    /// writer who had `had`. `means` picks the ones a name in a text means of the objects that
    /// had it together.
    pub fn stand_ins(
        &self,
        rules: &Rules,
        hooks: &ObjectHooks,
        mentions: &[String],
        (had, means): (&Named, &dyn Fn(&Objects) -> Objects),
        now: &Named,
    ) -> StandIns {
        self.stand_ins_in(rules, hooks, mentions, (had, means), now, &mut Vec::new())
    }

    /// [`Names::stand_ins`] inside what the ops `inside` left.
    fn stand_ins_in(
        &self,
        rules: &Rules,
        hooks: &ObjectHooks,
        mentions: &[String],
        (had, means): (&Named, &dyn Fn(&Objects) -> Objects),
        now: &Named,
        inside: &mut Vec<usize>,
    ) -> StandIns {
        let mut stand_in = |name: &String| {
            let objects = means(had.holders(name)?);
            let mut names = objects.iter().rev().filter_map(|o| now.name(o));
            if let Some(first) = names.next() {
                let stays = first == name || names.any(|now| now == name);
                return (!stays).then(|| StandIn::Name(first.to_string()));
            }
            let left = objects.iter().rev().find_map(|object| {
                let Stands::Gone(op) = now.objects.get(object)?.stands else {
                    return None;
                };
                let (Does::Drops { left, .. } | Does::AsWritten(Naming::Drops { left, .. })) =
                    &self.ops[op].does
                else {
                    return None;
                };
                Some((op, left.as_ref()?))
            });
            let Some((op, left)) = left.filter(|(op, _)| !inside.contains(op)) else {
                return Some(StandIn::Nothing);
            };
            inside.push(op);
            let Op {
                at, mentions, had, ..
            } = &self.ops[op];
            let means = |objects: &Objects| self.seen_by(rules, hooks, *at, objects);
            let names = self.stand_ins_in(rules, hooks, mentions, (had, &means), now, inside);
            inside.pop();
            Some(StandIn::Left((hooks.follow_left)(left, &names)))
        };
        mentions
            .iter()
            .filter_map(|name| Some((name.clone(), stand_in(name)?)))
            .collect()
    }

    /// Whether `one` and `other` are one while both have `name`: made under it by writers who did
    /// not know the other one.
    fn are_one(&self, named: &Named, one: &ChangeKey, other: &ChangeKey, name: &str) -> bool {
        let (first, second) = (one.min(other), one.max(other));
        let made_as = |object| named.objects.get(object).map(|o| &*o.made_as);
        let made = |object| made_as(object) == Some(name);
        let maker = self.op(*second).map(|op| &self.ops[op]);
        made(first) && made(second) && maker.is_some_and(|maker| !maker.had.knows(first))
    }

    fn apply(&self, hooks: &ObjectHooks, named: &mut Named, index: usize) {
        let words = index / 64 + 1;
        named.ops.resize(named.ops.len().max(words), 0);
        named.ops[index / 64] |= 1 << (index % 64);
        let op = &self.ops[index];
        match &op.does {
            Does::Makes(name) => {
                let one = |holder: &ChangeKey, free: &str| {
                    let is_one = |holder: &Object| {
                        *holder.made_as == **name && (free == name || holder.renamed.is_none())
                    };
                    named.objects.get(holder).is_some_and(is_one) && !op.had.knows(holder)
                };
                let mut free = name.clone();
                while let Some(holders) = named.holders(&free) {
                    if holders.iter().all(|holder| one(holder, &free)) {
                        break;
                    }
                    free = (hooks.next_name)(&free);
                }
                named.make(op.at, name, &free);
            }
            Does::Renames { objects, from, to } => {
                let knew = |by: usize| has_bit(&op.had.ops, by);
                let has_it = |object: &&ChangeKey| {
                    let name = named.name(object);
                    let last = named.objects.get(object).and_then(|o| o.renamed);
                    name == Some(from) || (name.is_some() && last.is_none_or(knew))
                };
                let moved: Vec<ChangeKey> = objects.iter().filter(has_it).copied().collect();
                let one = |holder: &ChangeKey| {
                    let mut others = moved.iter().filter(|object| *object != holder);
                    others.all(|object| self.are_one(named, holder, object, to))
                };
                if named.holders(to).is_none_or(|h| h.iter().all(one)) {
                    named.rename(&moved, to, index);
                }
            }
            Does::Drops { objects, .. } => {
                for object in objects {
                    if named.name(object).is_some() {
                        named.end(object, Stands::Gone(index));
                    }
                }
            }
            Does::AsWritten(naming) => {
                let held = |name: &String| -> Vec<ChangeKey> {
                    named.holders(name).into_iter().flatten().copied().collect()
                };
                match naming {
                    Naming::Sets(name) if named.holders(name).is_none() => {
                        named.make(op.at, name, name);
                    }
                    Naming::Sets(_) => {}
                    Naming::Renames { from, to } => {
                        if named.holders(to).is_none() {
                            named.rename(&held(from), to, index);
                        }
                    }
                    Naming::Drops { name, .. } => {
                        for object in held(name) {
                            named.end(&object, Stands::Gone(index));
                        }
                    }
                }
            }
        }
    }
}

/// The transaction the change at `at` applies.
pub fn args_at<'a>(rules: &Rules<'a>, at: ChangeKey) -> Option<&'a ErasedDataTransactionArgs> {
    let LogPayload::Changes(changes) = &rules.entry(&at.0).payload else {
        return None;
    };
    Some(changes.get(at.1)?.applied()?.1)
}

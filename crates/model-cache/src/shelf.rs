//! What several short lived caches of one project keep together, and what caches take from each
//! other, so a state one of them built is not built again.
//!
//! The window's cache takes whatever a shelf holds, since its user may see every branch. The other
//! way there is only [`ModelCache::begun_of`]: the models the window built of the state its user
//! allows a caller to read, taken once, never the walks that built them. Every shelf of that caller
//! begins with it, or with an earlier shelf of the same caller ([`ModelCache::shelf_after`]).
//! Nothing else is ever looked up in the window's cache, so neither a result nor the time it takes
//! tells whether another branch holds what the caller made up. The walks its edits go on from the
//! caller makes itself ([`Ahead`]).

use crate::ahead::Ahead;
use crate::notes::{halted_steps, unread_steps};
use crate::{
    own_last, placed, same, valid, Background, Build, Entries, Entry, Kinds, ModelCache, PartStep,
};
use modeling_module::inputs::Halt;
use modeling_module::persistent_data::WalkCache;
use project::{BranchId, DataId, ProjectView};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub type Walks = HashMap<DataId, Arc<WalkCache>>;

/// From how many of the shelves retired last the window's cache still takes builds, besides those
/// in use, which their owners keep alive anyway.
const RETIRED: usize = 3;

/// What building took so far in a cache and in those on its shelves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Work {
    /// The builds of parts and assemblies, also those that took every step from another walk.
    pub builds: u64,
    /// The steps of parts the kernel applied.
    pub steps: u64,
    /// The models triangulated.
    pub meshes: u64,
    /// The steps walked ahead of the first edits of a caller.
    pub ahead: u64,
}

#[derive(Debug, Default)]
pub struct Counts {
    pub builds: AtomicU64,
    pub steps: AtomicU64,
    pub meshes: AtomicU64,
    pub ahead: AtomicU64,
}

impl Counts {
    pub fn add(count: &AtomicU64) {
        count.fetch_add(1, Ordering::Relaxed);
    }

    pub fn work(&self) -> Work {
        Work {
            builds: self.builds.load(Ordering::Relaxed),
            steps: self.steps.load(Ordering::Relaxed),
            meshes: self.meshes.load(Ordering::Relaxed),
            ahead: self.ahead.load(Ordering::Relaxed),
        }
    }
}

/// The builds and walks a cache keeps, held together with others.
#[derive(Debug, Clone)]
pub struct Kept {
    pub entries: Arc<Mutex<Entries>>,
    /// The walk state after each step of every part's last walk.
    pub walks: Arc<Mutex<Walks>>,
}

impl Kept {
    pub fn lock(&self) -> MutexGuard<'_, Entries> {
        self.entries
            .lock()
            .expect("no build panics while holding the lock")
    }

    pub fn walks(&self) -> MutexGuard<'_, Walks> {
        self.walks
            .lock()
            .expect("no build panics while holding the lock")
    }
}

/// The builds the caches of one caller keep together, such as those of an assistant's calls. Each
/// cache still runs, stops and leaves out steps on its own.
#[derive(Debug)]
pub struct Shelf {
    kept: Kept,
    counts: Arc<Counts>,
    /// The walks it began with, those of the shelf before it.
    begun: Mutex<Walks>,
    /// The walks its caller makes of the state it was allowed to read, `None` for one that never
    /// edits and once it retired.
    ahead: Mutex<Option<Arc<Ahead>>>,
    /// The steps the caches on it leave out. Builds made leaving out others are not shared.
    halts: HashMap<PartStep, Halt>,
    /// Whether nobody builds on it any more.
    retired: Mutex<bool>,
}

impl Shelf {
    /// Whether the steps it leaves out are those in `halts`.
    fn leaves_out(&self, halts: &HashMap<PartStep, Halt>) -> bool {
        self.halts == *halts
    }

    fn retired(&self) -> MutexGuard<'_, bool> {
        self.retired.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begun(&self) -> MutexGuard<'_, Walks> {
        self.begun.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ahead(&self) -> MutexGuard<'_, Option<Arc<Ahead>>> {
        self.ahead.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has the part `data` walked ahead of the first edit of it.
    pub(crate) fn look(&self, data: DataId) {
        let ahead = self.ahead().clone();
        if let Some(ahead) = ahead {
            ahead.look(data);
        }
    }

    /// The walks of the part `data` it began with and the one made ahead, for a caller waiting for
    /// them until it has `given_up`.
    pub(crate) fn begun_walks(
        &self,
        data: DataId,
        given_up: impl Fn() -> bool,
    ) -> Vec<Arc<WalkCache>> {
        let begun = self.begun().get(&data).cloned();
        let ahead = self.ahead().clone();
        let ahead = ahead.and_then(|ahead| ahead.walk(data, given_up));
        begun.into_iter().chain(ahead).collect()
    }

    /// Ends the walks made ahead of the parts `view` no longer holds.
    pub fn retain(&self, view: &ProjectView) {
        let ahead = self.ahead().clone();
        if let Some(ahead) = ahead {
            ahead.retain(view);
        }
    }

    /// Lets go of all but the build of each data used last and of those with overrides nothing
    /// kept places, returning the rest.
    fn trim(&self) -> Vec<Entry> {
        let mut dropped = Vec::new();
        let mut entries = self.kept.lock();
        entries.retain(|key, kept| {
            let last = own_last(kept).filter(|_| key.1 != Build::Between);
            let mut indices = 0..;
            dropped.extend(kept.extract_if(.., |_| indices.next() != last));
            !kept.is_empty()
        });
        let placed = placed(&entries);
        let overridden = |key: &(DataId, Build), _: &mut Vec<Entry>| {
            matches!(key.1, Build::Overridden(_)) && !placed.contains(key)
        };
        dropped.extend(entries.extract_if(overridden).flat_map(|(_, kept)| kept));
        dropped
    }
}

/// What the window built of one state and showed on one branch, for the shelves of one caller.
///
/// It stays as [`ModelCache::begun_of`] took it, whatever the window builds later, so a shelf made
/// later tells nothing of that.
#[derive(Debug)]
pub struct Begun {
    built: Vec<((DataId, Build), Entry)>,
    ahead: Option<Arc<Ahead>>,
    /// The steps the cache left out.
    halts: HashMap<PartStep, Halt>,
    background: Option<Arc<dyn Background>>,
}

impl Drop for Begun {
    fn drop(&mut self) {
        let left = std::mem::take(&mut self.built);
        // The last of a model can take long to free.
        if let Some(background) = &self.background {
            background.discard(Box::new(left));
        }
    }
}

/// The entry of `entries` at `key` that holds on `view`, with those of the sources it placed, the
/// innermost first. `None` when one of them leaves out a step.
fn lend(
    kinds: &Kinds,
    entries: &Entries,
    key: (DataId, Build),
    view: &ProjectView,
) -> Option<Vec<((DataId, Build), Entry)>> {
    let (index, _) = valid(kinds, entries, key, view, &mut HashMap::new())?;
    let entry = &entries[&key][index];
    let mut lent = Vec::new();
    take(entries, key, entry, &mut lent).then_some(lent)
}

/// The finished builds in `entries` of the committed data of `state` that are `wanted`, after those
/// of the sources they placed.
fn holding(
    kinds: &Kinds,
    entries: &Entries,
    state: &ProjectView,
    wanted: impl Fn(&Entry) -> bool,
) -> Vec<((DataId, Build), Entry)> {
    let mut built = Vec::new();
    for key in entries.keys().filter(|key| key.1 == Build::Built) {
        let lent = lend(kinds, entries, *key, state).unwrap_or_default();
        if lent.last().is_some_and(|(_, entry)| wanted(entry)) {
            built.extend(lent);
        }
    }
    built
}

/// Adds `entry` after the entries it placed to `lent`, `false` when one leaves out a step or is gone.
/// One that could not read a file counts too, as [`ModelCache::read_again`] marks it in its own
/// cache alone.
fn take(
    entries: &Entries,
    key: (DataId, Build),
    entry: &Entry,
    lent: &mut Vec<((DataId, Build), Entry)>,
) -> bool {
    let value = &entry.value;
    if !halted_steps(value, |_| true).is_empty() || !unread_steps(value).is_empty() {
        return false;
    }
    for (source, value) in &entry.sources {
        let met =
            |(key, entry): &((DataId, Build), Entry)| key == source && same(&entry.value, value);
        if lent.iter().any(met) {
            continue;
        }
        let kept = entries.get(source).into_iter().flatten();
        let Some(placed) = kept.into_iter().find(|kept| same(&kept.value, value)) else {
            return false;
        };
        if !take(entries, *source, placed, lent) {
            return false;
        }
    }
    lent.push((key, entry.clone()));
    true
}

impl ModelCache {
    /// A new shelf for caches of this project, whose builds this cache takes when it lacks them.
    ///
    /// It begins with `begun`, unless this cache leaves out other steps by now. No cache on a shelf
    /// ever gets anything else from this one.
    #[must_use]
    pub fn shelf(&self, begun: Option<&Begun>) -> Arc<Shelf> {
        let made = Arc::new(Shelf {
            kept: Kept {
                entries: self.copies.join(),
                walks: Arc::default(),
            },
            counts: Arc::clone(&self.counts),
            begun: Mutex::default(),
            ahead: Mutex::default(),
            halts: self.shared_halts(),
            retired: Mutex::new(false),
        });
        if let Some(begun) = begun.filter(|begun| made.leaves_out(&begun.halts)) {
            made.ahead().clone_from(&begun.ahead);
            keep(&mut made.kept.lock(), begun.built.clone());
        }
        self.shelves().push(Arc::clone(&made));
        made
    }

    /// A new shelf like [`Self::shelf`] for the caller who built on `before`, to begin with what
    /// is there of `state` instead of anything this cache built. It begins with nothing once this
    /// cache leaves out other steps.
    #[must_use]
    pub fn shelf_after(&self, before: &Shelf, state: &ProjectView) -> Arc<Shelf> {
        let made = self.shelf(None);
        if made.leaves_out(&before.halts) {
            let built = holding(&self.kinds, &before.kept.lock(), state, |_| true);
            made.begun().clone_from(&before.kept.walks());
            made.ahead().clone_from(&before.ahead());
            keep(&mut made.kept.lock(), built);
        }
        made
    }

    /// What this cache built of `state`, which the callers on a shelf may read, and showed on
    /// `branch`: the finished builds of committed data that hold there, with the parts they
    /// placed. One another branch left here holds only by comparing, so it stays here.
    #[must_use]
    pub fn begun_of(&self, state: &ProjectView, branch: BranchId) -> Begun {
        // First, so a step left out meanwhile makes the rest useless rather than wrong.
        let halts = self.shared_halts();
        let shown = |entry: &Entry| entry.used_on.contains(&branch);
        let built = holding(&self.kinds, &self.lock(), state, shown);
        Begun {
            built,
            ahead: None,
            halts,
            background: self.background.clone(),
        }
    }

    /// Like [`Self::begun_of`], for a caller who may also edit: each part it looks at is walked
    /// ahead in `state` from nothing, away from the threads that build, so its first edit costs
    /// little once that is done.
    #[must_use]
    pub fn begun_for_edits(&self, state: Arc<ProjectView>, branch: BranchId) -> Begun {
        let mut begun = self.begun_of(&state, branch);
        begun.ahead = Some(Arc::new(Ahead::new(self, state, begun.halts.clone())));
        begun
    }

    /// Drops `left`, which can take long, away from this thread.
    fn let_go_of(&self, left: Box<dyn Send>) {
        match &self.background {
            Some(background) => background.discard(left),
            None => drop(left),
        }
    }

    /// Notes that nobody builds on `left` any more. This cache still takes the build of each data
    /// used last from there, and goes on from its walks until the next shelf retires.
    pub fn retire(&self, left: &Arc<Shelf>) {
        let mut dropped: Vec<Box<dyn Send>> = vec![Box::new(left.trim())];
        for other in self.shelves().iter() {
            if *other.retired() {
                dropped.push(Box::new(std::mem::take(&mut *other.kept.walks())));
            }
        }
        dropped.push(Box::new(std::mem::take(&mut *left.begun())));
        drop(left.ahead().take());
        *left.retired() = true;
        let mut known = self.shelves();
        // The one retired last comes last.
        if let Some(at) = known.iter().position(|shelf| Arc::ptr_eq(shelf, left)) {
            known[at..].rotate_left(1);
        }
        let retired: Vec<_> = (0..known.len()).filter(|i| *known[*i].retired()).collect();
        if retired.len() > RETIRED {
            dropped.push(Box::new(known.remove(retired[0])));
        }
        drop(known);
        self.let_go_of(Box::new(dropped));
    }

    /// Keeps the builds of this still empty cache on `place`, with those of the other caches on it.
    /// One that leaves out other steps than those there keeps to itself, as a walk of it would
    /// pass on a step without its result.
    pub fn build_on(&mut self, place: &Arc<Shelf>) {
        self.counts = Arc::clone(&place.counts);
        let alike = place.leaves_out(&self.halts());
        if alike {
            self.kept = place.kept.clone();
            self.on = Some(Arc::clone(place));
        }
    }

    /// What building took so far here and in the caches on the shelves of this cache.
    #[must_use]
    pub fn work(&self) -> Work {
        self.counts.work()
    }

    /// The builds a shelf holds for `key` on `view`, after those of the sources it placed. A cache
    /// on a shelf is lent none.
    pub(crate) fn lent(
        &self,
        view: &ProjectView,
        key: (DataId, Build),
    ) -> Option<Vec<((DataId, Build), Entry)>> {
        if self.on.is_some() || !matches!(key.1, Build::Built | Build::Overridden(_)) {
            return None;
        }
        let halts = self.shared_halts();
        let known = self.shelves().clone();
        known
            .iter()
            .rev()
            .filter(|shelf| shelf.leaves_out(&halts))
            .find_map(|shelf| lend(&self.kinds, &shelf.kept.lock(), key, view))
            // The steps stopped here are built there.
            .filter(|lent| !lent.iter().any(|((data, _), _)| self.stopped_in(*data)))
    }

    /// The walks a walk of the part `data` may go on from besides the one kept here: on a shelf the
    /// last trial and those the shelf began with, else those kept on the shelves.
    pub(crate) fn lent_walks(&self, data: DataId) -> Vec<Arc<WalkCache>> {
        if let Some(shelf) = &self.on {
            let trial = self.trial_walks().get(&data).cloned();
            let begun = shelf.begun_walks(data, || self.building.ended());
            return trial.into_iter().chain(begun).collect();
        }
        if self.stopped_in(data) {
            return Vec::new();
        }
        let halts = self.shared_halts();
        let known = self.shelves().clone();
        known
            .iter()
            .rev()
            .filter(|shelf| shelf.leaves_out(&halts))
            .filter_map(|shelf| shelf.kept.walks().get(&data).cloned())
            .collect()
    }

    /// Keeps the builds `lent`, readied for showing.
    pub(crate) fn keep_lent(&self, lent: Vec<((DataId, Build), Entry)>) {
        for (_, entry) in &lent {
            if let (Some(background), Ok(shown)) = (&self.background, &entry.value) {
                background.prepare(shown.model());
            }
        }
        keep(&mut self.lock(), lent);
    }

    /// Notes on a shelf that its caller looks at `data`.
    pub(crate) fn look(&self, data: DataId) {
        if let Some(shelf) = &self.on {
            shelf.look(data);
        }
    }

    pub(crate) fn shelves(&self) -> MutexGuard<'_, Vec<Arc<Shelf>>> {
        self.shelves.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Puts the builds `lent` first in `entries`, but those that are there.
fn keep(entries: &mut Entries, lent: Vec<((DataId, Build), Entry)>) {
    for (key, mut entry) in lent {
        // What another cache used it for says nothing about this one.
        entry.used_on.clear();
        let kept = entries.entry(key).or_default();
        if !kept.iter().any(|kept| same(&kept.value, &entry.value)) {
            kept.insert(0, entry);
        }
    }
}

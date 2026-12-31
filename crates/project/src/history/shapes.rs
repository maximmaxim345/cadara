//! Which documents exist, which data they hold and which data reads which on each branch after
//! each entry, in one pass over the log.
//!
//! An entry changes the shape of few branches: its own, the one it merges into, or every branch
//! when it writes project wide data. The pass replays it on those alone, so its cost follows the
//! entries and not the entries of every branch again. A branch goes on from what the one it starts
//! from showed at the point it starts at.
// Whoever pauses the work polls it on one thread.
#![allow(clippy::future_not_send)]

use super::Shape;
use crate::branch::BranchId;
use crate::module_data::ModuleRegistry;
use crate::oplog::{Change, LogEntry, LogPayload};
use crate::references::ReferenceFns;
use crate::replay::{by_rules, names_ahead, Replay, Upto};
use crate::rules::{target, wide_created};
use crate::snapshots::Line;
use crate::user::{SessionId, UserId};
use crate::{DataId, ProjectViewError};
use std::collections::{HashMap, HashSet};
use std::ops::Index;
use std::sync::Arc;

/// The shape of one branch after each position of the log, kept where it can differ from the one
/// before.
#[derive(Debug, Clone, Default)]
pub(super) struct Shapes {
    from: Vec<usize>,
    shapes: Vec<Arc<Shape>>,
}

impl Shapes {
    fn push(&mut self, position: usize, shape: Arc<Shape>) {
        self.from.push(position);
        self.shapes.push(shape);
    }
}

impl Index<usize> for Shapes {
    type Output = Arc<Shape>;

    fn index(&self, position: usize) -> &Arc<Shape> {
        &self.shapes[self.from.partition_point(|from| *from <= position) - 1]
    }
}

/// The replay of one branch, with only the transactions of modules with references applied, and a
/// snapshot line of its own: the light registry keeps the module ids a snapshot's fingerprint
/// checks, so a view must never start from one of its snapshots. The only code here that reads
/// [`Replay`].
#[derive(Debug, Clone, Default)]
struct Lane {
    /// It can lack the newest entries, those that change nothing the shape reads.
    replay: Option<Replay>,
    line: Line,
    shapes: Shapes,
    /// Whether the branch can show more than project wide data.
    started: bool,
}

/// What an entry does to the shapes.
enum Effect {
    Nothing,
    /// The branch goes on with it, also with an Undo or a Redo of one of its changes.
    Adds(BranchId),
    AddsToAll,
    /// The branch can show other entries than before.
    Turns(BranchId),
    TurnsAll,
}

struct Pass<'a> {
    /// In key order.
    log: &'a [LogEntry],
    /// The registry applying only the transactions of modules with references.
    light: &'a ModuleRegistry,
    fns: &'a ReferenceFns,
    /// The position each Undo and Redo reached.
    reached: &'a HashMap<usize, usize>,
    viewer: UserId,
    branch_of: HashMap<SessionId, BranchId>,
    /// The first entry of version 2, from which on every entry replays by its rules.
    rules_from: usize,
    /// The project wide data.
    wide: HashSet<DataId>,
    /// By the position of the newest entry it took, the position, source and target of the first
    /// merge into each branch.
    taken_at: HashMap<usize, Vec<(usize, BranchId, BranchId)>>,
    /// Whether only its own entries, the merges into it and project wide data change what a
    /// branch shows. Not so with a merge of version 1 or entries no writer leaves.
    apart: bool,
    /// Whether a branch goes on from what it showed before an entry. If not, every branch replays
    /// at every entry, as it has to when an entry names a later one, which can then change what the
    /// earlier one did.
    go_on: bool,
}

/// The shapes of each of `branches` after the entries of `log`, sorted, replayed for `viewer`.
/// Without `go_on` every branch replays from a snapshot at each of them. Awaits `pause` before
/// each.
pub(super) async fn branch_shapes(
    log: &[LogEntry],
    reg: &ModuleRegistry,
    reached: &HashMap<usize, usize>,
    viewer: UserId,
    branches: impl Iterator<Item = BranchId>,
    go_on: bool,
    pause: &mut impl AsyncFnMut(),
) -> Result<HashMap<BranchId, Shapes>, ProjectViewError> {
    let fns = reg.reference_fns();
    let mut light = reg.clone();
    for (module, entry) in &mut light.0 {
        if !fns.contains_key(module) {
            entry.apply_data_transaction = |_, _| Ok(());
            entry.hooks.objects = None;
            entry.hooks.solves = None;
        }
        entry.apply_user_data_transaction = |_, _| Ok(());
    }
    let pass = Pass::new(log, &light, &fns, reached, viewer, go_on);
    // What every branch shows before the first entry that names it.
    let mut unnamed = Lane::default();
    unnamed.shapes.push(0, Arc::default());
    let nobodys = BranchId::new();
    let mut lanes: HashMap<BranchId, Lane> = HashMap::new();
    // What each merge that starts a branch took.
    let mut bases: HashMap<usize, (Replay, Line)> = HashMap::new();
    for (position, entry) in log.iter().enumerate() {
        pause().await;
        for branch in pass.names(entry) {
            lanes.entry(branch).or_insert_with(|| unnamed.on(branch));
        }
        match pass.effect(position) {
            Effect::Nothing => {}
            Effect::Adds(branch) => {
                let lane = lanes.get_mut(&branch).expect("its entry names it");
                lane.add(&pass, position, branch)?;
            }
            Effect::Turns(branch) => {
                let base = bases.remove(&position);
                let lane = lanes.get_mut(&branch).expect("its entry names it");
                let started = match base.filter(|_| !lane.started) {
                    Some(base) => lane.start(base, &pass, position, branch)?,
                    None => false,
                };
                if !started {
                    lane.turn(&pass, position, branch)?;
                }
                lane.started = true;
            }
            effect @ (Effect::AddsToAll | Effect::TurnsAll) => {
                let named = lanes.iter_mut().map(|(branch, lane)| (*branch, lane));
                for (branch, lane) in named.chain([(nobodys, &mut unnamed)]) {
                    if matches!(effect, Effect::AddsToAll) {
                        lane.add(&pass, position, branch)?;
                    } else {
                        lane.turn(&pass, position, branch)?;
                    }
                }
            }
        }
        let own = pass.branch_of.get(&entry.session);
        if let Some(lane) = own.and_then(|own| lanes.get_mut(own)) {
            lane.started |= !matches!(entry.payload, LogPayload::NewSession { .. });
        }
        for &(merge, from, into) in pass.taken_at.get(&position).into_iter().flatten() {
            let from = lanes.get_mut(&from).unwrap_or(&mut unnamed);
            from.catch_up(&pass, position + 1)?;
            if let Some(replay) = &from.replay {
                bases.insert(merge, (replay.on(into), from.line.clone()));
            }
        }
    }
    let shapes = branches.map(|branch| {
        let lane = lanes.get(&branch).unwrap_or(&unnamed);
        (branch, lane.shapes.clone())
    });
    Ok(shapes.collect())
}

impl<'a> Pass<'a> {
    fn new(
        log: &'a [LogEntry],
        light: &'a ModuleRegistry,
        fns: &'a ReferenceFns,
        reached: &'a HashMap<usize, usize>,
        viewer: UserId,
        mut go_on: bool,
    ) -> Self {
        let mut branch_of = HashMap::new();
        let mut wide = HashSet::new();
        let mut apart = true;
        let mut taken_at: HashMap<usize, Vec<_>> = HashMap::new();
        let mut merged = HashSet::new();
        for (position, entry) in log.iter().enumerate() {
            match &entry.payload {
                LogPayload::NewSession { branch, .. } => {
                    apart &= branch_of.insert(entry.session, *branch).is_none();
                }
                LogPayload::MergeBranch { from, into, taken } => {
                    let newest = taken.iter().flatten().max();
                    let newest = newest.map(|key| log.binary_search_by_key(key, LogEntry::key));
                    if let (true, Some(Ok(newest))) = (merged.insert(*into), newest) {
                        let merge = (position, *from, *into);
                        taken_at.entry(newest).or_default().push(merge);
                    }
                    apart &= taken.is_some() && entry.seen.is_some();
                }
                LogPayload::Changes(changes) => wide.extend(wide_created(changes, light)),
                _ => {}
            }
            apart &= branch_of.contains_key(&entry.session);
            go_on &= !names_ahead(entry);
        }
        let rules_from = log.iter().position(|e| by_rules(std::slice::from_ref(e)));
        Self {
            log,
            light,
            fns,
            reached,
            viewer,
            branch_of,
            rules_from: rules_from.unwrap_or(log.len()),
            wide,
            taken_at: if apart { taken_at } else { HashMap::new() },
            apart,
            go_on,
        }
    }

    /// The branches `entry` names, its own among them.
    fn names(&self, entry: &LogEntry) -> impl Iterator<Item = BranchId> {
        let named = match entry.payload {
            LogPayload::MergeBranch { into, .. } => Some(into),
            LogPayload::NewSession { branch, .. } => Some(branch),
            _ => None,
        };
        let own = self.branch_of.get(&entry.session).copied();
        named.into_iter().chain(own)
    }

    fn effect(&self, position: usize) -> Effect {
        if position == self.rules_from || !self.go_on {
            return Effect::TurnsAll;
        }
        let entry = &self.log[position];
        let to_wide = |changes: &[Change]| {
            let mut ids = changes.iter().filter_map(target);
            position > self.rules_from && ids.any(|id| self.wide.contains(&id))
        };
        let own = self.branch_of.get(&entry.session).filter(|_| self.apart);
        match &entry.payload {
            LogPayload::Changes(changes) if reshapes(entry, self.fns) => match own {
                Some(own) if !to_wide(changes) => Effect::Adds(*own),
                _ => Effect::AddsToAll,
            },
            LogPayload::NewSession { .. } if !self.apart => Effect::AddsToAll,
            LogPayload::MergeBranch { into, .. } if self.apart => Effect::Turns(*into),
            LogPayload::MergeBranch { .. } => Effect::TurnsAll,
            LogPayload::Undo | LogPayload::Redo => {
                let Some(stepped) = self.reached.get(&position).map(|p| &self.log[*p]) else {
                    return Effect::Nothing;
                };
                match (&stepped.payload, own) {
                    (LogPayload::Changes(_), _) if !reshapes(stepped, self.fns) => Effect::Nothing,
                    (LogPayload::Changes(changes), Some(own)) if !to_wide(changes) => {
                        Effect::Adds(*own)
                    }
                    (LogPayload::Changes(_), _) => Effect::AddsToAll,
                    // The session's own branch can have taken a merge it wrote into another one.
                    (LogPayload::MergeBranch { into, .. }, Some(own)) if into == own => {
                        Effect::Turns(*into)
                    }
                    _ => Effect::TurnsAll,
                }
            }
            LogPayload::Changes(_)
            | LogPayload::UserState(_)
            | LogPayload::NewSession { .. }
            | LogPayload::Checkpoint(_) => Effect::Nothing,
        }
    }
}

impl Lane {
    /// The same for `branch`, which shows what this one does so far.
    fn on(&self, branch: BranchId) -> Self {
        Self {
            replay: self.replay.as_ref().map(|replay| replay.on(branch)),
            ..self.clone()
        }
    }

    /// Replays the entries before `position` the replay lacks.
    fn catch_up(&mut self, pass: &Pass, position: usize) -> Result<(), ProjectViewError> {
        if let Some(replay) = self.replay.as_mut().filter(|r| r.len() < position) {
            let before = &pass.log[..position];
            replay.pass(before, pass.light);
            replay.extend(before, pass.light, pass.viewer, &mut self.line)?;
        }
        Ok(())
    }

    /// Goes on with the entry at `position`, by a replay from a snapshot when it can change what
    /// more than one entry before it did.
    fn add(
        &mut self,
        pass: &Pass,
        position: usize,
        branch: BranchId,
    ) -> Result<(), ProjectViewError> {
        self.catch_up(pass, position)?;
        let upto = &pass.log[..=position];
        let replay = self.replay.as_mut();
        let followed = replay.and_then(|r| r.follow(upto, branch, pass.light).then_some(r));
        let Some(replay) = followed else {
            return self.turn(pass, position, branch);
        };
        replay.extend(upto, pass.light, pass.viewer, &mut self.line)?;
        if !matches!(pass.log[position].payload, LogPayload::NewSession { .. }) {
            self.shapes.push(position, shape(replay, pass.fns));
        }
        Ok(())
    }

    /// Replays the entries up to `position` from the newest snapshot that still holds.
    fn turn(
        &mut self,
        pass: &Pass,
        position: usize,
        branch: BranchId,
    ) -> Result<(), ProjectViewError> {
        let upto = &pass.log[..=position];
        let (reg, viewer) = (pass.light, pass.viewer);
        let replay = Replay::full(upto, reg, viewer, branch, Upto::Tip, &mut self.line)?;
        self.shapes.push(position, shape(&replay, pass.fns));
        self.replay = Some(replay);
        Ok(())
    }

    /// Starts `branch` with the merge at `position` from what its source showed at the newest
    /// entry the merge took. `false` when the merge did not take all of that or `branch` shows
    /// more.
    fn start(
        &mut self,
        (mut replay, mut line): (Replay, Line),
        pass: &Pass,
        position: usize,
        branch: BranchId,
    ) -> Result<bool, ProjectViewError> {
        let taken = match &pass.log[position].payload {
            LogPayload::MergeBranch { taken, .. } => taken.as_ref(),
            _ => None,
        };
        let upto = &pass.log[..=position];
        if !(taken.is_some_and(|taken| replay.is_all_of(taken))
            && replay.follow(&pass.log[..position], branch, pass.light))
        {
            return Ok(false);
        }
        replay.pass(upto, pass.light);
        replay.extend(upto, pass.light, pass.viewer, &mut line)?;
        self.shapes.push(position, shape(&replay, pass.fns));
        self.replay = Some(replay);
        self.line = line;
        Ok(true)
    }
}

fn shape(replay: &Replay, fns: &ReferenceFns) -> Arc<Shape> {
    let data = replay.state.data.iter();
    Arc::new(Shape {
        references: data
            .filter_map(|(id, data)| Some((*id, fns.get(&data.module)?(data))))
            .collect(),
        documents: replay.state.documents.clone(),
    })
}

/// Whether `entry` can change which documents exist, which data they hold or which data reads
/// which.
fn reshapes(entry: &LogEntry, fns: &ReferenceFns) -> bool {
    let LogPayload::Changes(changes) = &entry.payload else {
        return false;
    };
    changes.iter().any(|change| match change {
        Change::Transaction { args, .. } => fns.contains_key(&args.module),
        Change::UserTransaction { .. } | Change::AddAttachment(_) => false,
        _ => true,
    })
}

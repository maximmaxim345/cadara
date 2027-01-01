//! The steps builds are on, told to the app so its next start knows what a crash interrupted,
//! and the steps left out since the app closed while it built them.

use crate::{valid, Built, Entry, ModelCache, PartStep};
use modeling_module::inputs::Halt;
use modeling_module::operation::import::try_again;
use modeling_module::step_error::WalkError;
use modeling_module::ModelingModule;
use project::{DataId, ProjectView, TrackedProjectView};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, PoisonError};
use uuid::Uuid;

/// Keeps the steps the builds of a cache are on where a crash of the process leaves them.
pub trait Notes: Send + Sync + std::fmt::Debug {
    /// Hears the steps being built and since when, before each one starts and once one ended.
    fn building(&self, steps: &[(PartStep, web_time::Instant)]);
    /// Hears that a step of a part builds again, so the next start no longer leaves it out.
    fn build_again(&self, part: DataId, step: Uuid);
    /// Those of one more cache, whose steps come on top of the ones this one hears.
    fn beside(&self) -> Option<Arc<dyn Notes>> {
        None
    }
}

impl ModelCache {
    /// Tells `notes` the steps being built, and leaves out `closed`, the steps the app closed on.
    #[must_use]
    pub fn with_notes(
        self,
        notes: Arc<dyn Notes>,
        closed: impl IntoIterator<Item = PartStep>,
    ) -> Self {
        self.halts()
            .extend(closed.into_iter().map(|step| (step, Halt::Closed)));
        Self {
            notes: Some(notes),
            ..self
        }
    }

    /// Steps that this project currently skips, including steps stopped
    /// since the window opened. A disposable build can compare its snapshot
    /// before publishing its result, since a stop does not edit the project.
    #[must_use]
    pub fn halt_snapshot(&self) -> HashMap<PartStep, Halt> {
        self.halts().clone()
    }

    /// The steps of [`Self::halt_snapshot`] that other caches of this project leave out too: those
    /// that crashed or that the app closed on. What the person at this window stopped stays here.
    /// It would tell what the design held then, also on a branch another caller may not read.
    #[must_use]
    pub fn shared_halts(&self) -> HashMap<PartStep, Halt> {
        let mut halts = self.halts().clone();
        halts.retain(|_, halt| *halt != Halt::Stopped);
        halts
    }

    /// Whether a step of the part `data` was stopped here.
    pub(crate) fn stopped_in(&self, data: DataId) -> bool {
        let stopped =
            |(step, halt): (&PartStep, &Halt)| step.part == data && *halt == Halt::Stopped;
        self.halts().iter().any(stopped)
    }

    /// Before the first build of a fresh cache, add the steps another cache
    /// skips. Keep the new cache's own crash notes as well.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn inherit_halts(
        &mut self,
        snapshot: &HashMap<PartStep, Halt, impl std::hash::BuildHasher>,
    ) {
        self.halts().extend(snapshot);
    }

    /// Lets go of every build of this cache for good, for a cache whose answers nobody takes
    /// anymore. A build that runs ends before its next step, the kernel finishes the one it is on.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn stop_builds(&self) {
        self.building.end();
    }

    /// Whether [`Self::stop_builds`] was called, so other work for an answer can end as well.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn stopped_builds(&self) -> bool {
        self.building.ended()
    }

    /// Notes that the build in `claim` starts `step`, or with `None` that it ended.
    pub(crate) fn note(&self, claim: Option<u64>, step: Option<PartStep>) {
        let (Some(hears), Some(claim)) = (&self.notes, claim) else {
            return;
        };
        let mut noted = self.noted.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = match step {
            Some(step) => {
                noted.insert(claim, (step, web_time::Instant::now()));
                true
            }
            None => noted.remove(&claim).is_some(),
        };
        if changed {
            hears.building(&noted.values().copied().collect::<Vec<_>>());
        }
    }

    /// Drops the notes of the builds a stop let go of.
    pub(crate) fn drop_notes_let_go(&self) {
        let Some(hears) = &self.notes else {
            return;
        };
        let mut noted = self.noted.lock().unwrap_or_else(PoisonError::into_inner);
        let before = noted.len();
        noted.retain(|claim, _| self.building.holds(*claim));
        if noted.len() < before {
            hears.building(&noted.values().copied().collect::<Vec<_>>());
        }
    }

    /// Has `view` ask again each time while steps are left out, since [`Self::build_again`]
    /// changes the models without changing the project.
    pub(crate) fn track_left_out(&self, view: &TrackedProjectView) {
        if self.halts().values().any(|halt| *halt == Halt::Closed) {
            view.mark_unsettled();
        }
    }

    /// Whether `built` leaves out a step that builds again since its build asked.
    pub(crate) fn builds_again(&self, built: &Built) -> bool {
        let left_out = closed_steps(built);
        if left_out.is_empty() {
            return false;
        }
        let halts = self.halts();
        left_out.into_iter().any(|step| {
            !halts
                .iter()
                .any(|(halted, halt)| *halt == Halt::Closed && halted.step.step == step)
        })
    }

    /// The parts of `view` with a step to leave out since the app closed while it built it.
    #[must_use]
    pub fn parts_left_out(&self, view: &ProjectView) -> BTreeSet<DataId> {
        self.halts()
            .iter()
            .filter(|(_, halt)| **halt == Halt::Closed)
            .map(|(step, _)| *step)
            .filter(|closed| {
                view.open_data_by_id::<ModelingModule>(closed.part)
                    .is_some_and(|part| {
                        let mut steps = part.persistent.steps().iter();
                        steps.any(|step| step.id == closed.step.step && !step.suppressed)
                    })
            })
            .map(|closed| closed.part)
            .collect()
    }

    /// The steps the model of `data` on `view` leaves out since the app closed while it built
    /// them, each with its part. Empty while the model builds. Starts no build.
    #[must_use]
    pub fn left_out(&self, view: &ProjectView, data: DataId) -> BTreeSet<(DataId, Uuid)> {
        self.halted(view, data, |halt| halt == Halt::Closed)
    }

    /// Whether the model of `data` on `view` leaves out a step, also of a part it places, since
    /// the app closed while it built it, it crashed or it was stopped, or since reading its file
    /// failed in a way that may pass.
    #[must_use]
    pub fn is_partial(&self, view: &ProjectView, data: DataId) -> bool {
        !self.halted(view, data, |_| true).is_empty()
            || !self.found(view, data, unread_steps).is_empty()
    }

    /// Reads the files again whose read failed in a way that may pass, once the model of `data` on
    /// `view` or of a part it places is next asked for.
    pub fn read_again(&self, view: &ProjectView, data: DataId) {
        try_again();
        let unread = self.found(view, data, unread_steps);
        if unread.is_empty() {
            return;
        }
        for ((data, _), kept) in self.lock().iter_mut() {
            for entry in kept {
                let mut steps = unread_steps(&entry.value).into_iter();
                entry.spent |= steps.any(|step| unread.contains(&(*data, step)));
            }
        }
        // What was answered before counts no more, so the next look finds them spent.
        self.changed();
    }

    /// The steps the model of `data` on `view` leaves out for a reason in `of`, each with its part.
    fn halted(
        &self,
        view: &ProjectView,
        data: DataId,
        of: fn(Halt) -> bool,
    ) -> BTreeSet<(DataId, Uuid)> {
        if !self.halts().values().any(|halt| of(*halt)) {
            return BTreeSet::new();
        }
        self.found(view, data, |built| halted_steps(built, of))
    }

    /// The steps `of` finds in the model of `data` on `view` and in those of the parts it places,
    /// each with its part.
    fn found(
        &self,
        view: &ProjectView,
        data: DataId,
        of: impl Fn(&Built) -> Vec<Uuid>,
    ) -> BTreeSet<(DataId, Uuid)> {
        let mut found = BTreeSet::new();
        let entries = self.lock();
        let mut reached: Vec<_> = entries
            .keys()
            .filter(|(of, _)| *of == data)
            .filter_map(|key| {
                let (index, _) = valid(&self.kinds, &entries, *key, view, &mut HashMap::new())?;
                Some((*key, &entries[key][index]))
            })
            .collect();
        let mut seen: HashSet<_> = reached.iter().map(|(key, _)| *key).collect();
        while let Some(((part, _), entry)) = reached.pop() {
            found.extend(of(&entry.value).into_iter().map(|step| (part, step)));
            for (key, used) in &entry.sources {
                let kept = entries.get(key).into_iter().flatten();
                let placed: Option<&Entry> =
                    kept.into_iter().find(|kept| crate::same(&kept.value, used));
                if let Some(placed) = placed.filter(|_| seen.insert(*key)) {
                    reached.push((*key, placed));
                }
            }
        }
        drop(entries);
        found
    }

    /// Builds `steps` of [`Self::left_out`] again, while the models without them stand in.
    pub fn build_again(&self, steps: &BTreeSet<(DataId, Uuid)>) {
        self.halts().retain(|step, halt| {
            *halt != Halt::Closed || !steps.contains(&(step.part, step.step.step))
        });
        self.walks()
            .retain(|part, _| steps.iter().all(|(of, _)| of != part));
        for ((data, _), kept) in self.lock().iter_mut() {
            for entry in kept {
                let mut left_out = closed_steps(&entry.value).into_iter();
                entry.spent |= left_out.any(|step| steps.contains(&(*data, step)));
            }
        }
        if let Some(notes) = &self.notes {
            for (part, step) in steps {
                notes.build_again(*part, *step);
            }
        }
        self.notify_landed();
    }
}

/// The steps of its own `built` leaves out since the app closed while it built them.
fn closed_steps(built: &Built) -> Vec<Uuid> {
    halted_steps(built, |halt| halt == Halt::Closed)
}

/// The steps of its own `built` leaves out for a reason in `of`.
pub fn halted_steps(built: &Built, of: fn(Halt) -> bool) -> Vec<Uuid> {
    failed_steps(
        built,
        |error| matches!(error, WalkError::Halted(halt) if of(*halt)),
    )
}

/// The steps of its own `built` leaves out since reading their file failed in a way that may pass.
pub fn unread_steps(built: &Built) -> Vec<Uuid> {
    failed_steps(
        built,
        |error| matches!(error, WalkError::Import(error) if error.may_pass()),
    )
}

/// The steps of its own `built` leaves out for an error `of` accepts.
fn failed_steps(built: &Built, of: impl Fn(&WalkError) -> bool) -> Vec<Uuid> {
    built.as_ref().map_or_default(|shown| {
        let errors = shown.model().errors.iter();
        errors.filter(|e| of(&e.error)).map(|e| e.step).collect()
    })
}

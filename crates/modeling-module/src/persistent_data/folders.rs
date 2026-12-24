//! Folders of the Design tree, whose steps stay beside each other
//! (`docs/specs/saved-format.md` section 18).

use super::{PersistentData, Step};
use serde::{Deserialize, Serialize};
use std::ops::Range;
use uuid::Uuid;

/// A named run of steps. One that lost its last step stays, so a step put into it meanwhile finds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub id: Uuid,
    pub name: String,
    /// The steps in it, in the order of the timeline.
    pub steps: Vec<Uuid>,
}

impl PersistentData {
    /// The folders, also those without steps, which show nowhere.
    #[must_use]
    pub fn folders(&self) -> &[Folder] {
        &self.folders
    }

    #[must_use]
    pub fn folder(&self, id: Uuid) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }

    /// The folder the step `id` is in.
    #[must_use]
    pub fn folder_of(&self, id: Uuid) -> Option<&Folder> {
        self.folders.iter().find(|f| f.steps.contains(&id))
    }

    /// The folder holding both the step right before the place `start` and the one at `end`.
    #[must_use]
    pub fn folder_around(&self, start: usize, end: usize) -> Option<&Folder> {
        let before = self.steps.get(start.checked_sub(1)?)?.id;
        let after = self.steps.get(end)?.id;
        self.folder_of(before).filter(|f| f.steps.contains(&after))
    }

    /// The places of the steps in the folder `id`, `None` for one that shows nowhere.
    #[must_use]
    pub fn folder_places(&self, id: Uuid) -> Option<Range<usize>> {
        let folder = self.folder(id)?;
        let start = self.position(*folder.steps.first()?)?;
        Some(start..start + folder.steps.len())
    }

    /// Puts `step` before the step `before`, or at the end of `folder` when that step is not in it.
    pub(super) fn place(&mut self, step: Step, before: Option<Uuid>, folder: Option<Uuid>) {
        let held = folder.and_then(|id| self.folder(id));
        let last = held
            .filter(|f| !before.is_some_and(|id| f.steps.contains(&id)))
            .and_then(|f| f.steps.last());
        let at = last
            .map_or_else(
                || before.and_then(|id| self.position(id)),
                |last| self.position(*last).map(|at| at + 1),
            )
            .unwrap_or(self.steps.len());
        let named = held.map(|f| f.id);
        let id = step.id;
        self.steps.insert(at, step);
        let around = self.folder_around(at, at + 1).map(|f| f.id);
        if let Some(folder) = around.or(named) {
            self.put_into(folder, &[id]);
        }
    }

    /// Takes the step `id` out of its folder.
    pub(super) fn leave_folder(&mut self, id: Uuid) {
        for folder in &mut self.folders {
            folder.steps.retain(|step| *step != id);
        }
    }

    /// Makes the folder `id` of the stretch of steps that holds most of `listed` and least else.
    pub(super) fn group(&mut self, id: Uuid, name: String, listed: &[Uuid]) {
        if self.folder(id).is_some() {
            return;
        }
        let stretch = self
            .stretch(listed)
            .filter(|(start, end)| self.folder_around(*start, *end).is_none());
        let steps: Vec<Uuid> = stretch.map_or_else(Vec::new, |(start, end)| {
            self.steps[start..end].iter().map(|s| s.id).collect()
        });
        for step in &steps {
            self.leave_folder(*step);
        }
        self.folders.push(Folder { id, name, steps });
    }

    /// Moves the steps of the folder `id` before the step `before`, with those of `stored`, the
    /// steps it held for the writer, that are in another folder by now. All of `stored` when the
    /// folder is gone.
    pub(super) fn move_folder(&mut self, id: Uuid, before: Option<Uuid>, stored: &[Uuid]) {
        let own = self.folder(id).map(|f| f.steps.clone());
        let taken = |step: &Uuid| {
            let grouped = own.is_none() || self.folder_of(*step).is_some();
            own.iter().any(|own| own.contains(step)) || (grouped && stored.contains(step))
        };
        let ids: Vec<Uuid> = self.steps.iter().map(|s| s.id).filter(taken).collect();
        if ids.is_empty() || before.is_some_and(|id| ids.contains(&id)) {
            return;
        }
        let (moved, rest): (Vec<Step>, Vec<Step>) = std::mem::take(&mut self.steps)
            .into_iter()
            .partition(|s| ids.contains(&s.id));
        self.steps = rest;
        let at = before
            .and_then(|id| self.position(id))
            .unwrap_or(self.steps.len());
        self.steps.splice(at..at, moved);
        let around = self.folder_around(at, at + ids.len()).map(|f| f.id);
        if let Some(folder) = around.or_else(|| own.map(|_| id)) {
            for step in &ids {
                self.leave_folder(*step);
            }
            self.put_into(folder, &ids);
        } else {
            for folder in &mut self.folders {
                if folder.steps.iter().any(|step| !ids.contains(step)) {
                    folder.steps.retain(|step| !ids.contains(step));
                }
            }
        }
    }

    fn position(&self, id: Uuid) -> Option<usize> {
        self.steps.iter().position(|s| s.id == id)
    }

    /// Adds `steps` to the folder `id`, keeping its steps in the order of the timeline.
    fn put_into(&mut self, id: Uuid, steps: &[Uuid]) {
        let order = &self.steps;
        if let Some(folder) = self.folders.iter_mut().find(|f| f.id == id) {
            folder.steps.extend(steps);
            folder
                .steps
                .sort_by_key(|id| order.iter().position(|s| s.id == *id));
        }
    }

    /// The first and the end place of the stretch between two `listed` steps that holds the most
    /// of them after taking off the others.
    fn stretch(&self, listed: &[Uuid]) -> Option<(usize, usize)> {
        let places: Vec<usize> = (0..self.steps.len())
            .filter(|i| listed.contains(&self.steps[*i].id))
            .collect();
        let mut best: Option<((usize, usize), (usize, usize))> = None;
        for (i, start) in places.iter().enumerate() {
            for (j, last) in places.iter().enumerate().skip(i) {
                let count = j - i + 1;
                let others = last + 1 - start - count;
                // Shifted by the length of the timeline, so many others keep it above zero.
                let worth = (count + self.steps.len() - others, count);
                if best.is_none_or(|(least, _)| worth > least) {
                    best = Some((worth, (*start, last + 1)));
                }
            }
        }
        best.map(|(_, stretch)| stretch)
    }
}

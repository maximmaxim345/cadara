//! An item open in its dialog: changed apart from the committed data until
//! Accept, with an undo history of its own.

use serde::{Deserialize, Serialize};
use std::fmt::Debug;
use std::hash::Hash;

/// What a [`Draft`] holds, such as a step of a part or an instance of an assembly.
pub trait Drafted: Clone + Debug + Eq + Hash + Send + Sync {
    /// A change of the item, recorded while the draft edits a committed one.
    type Edit: Clone + Debug + Eq + Hash + Send + Sync;
    /// What one undo step of the draft restores of the item.
    type Snapshot: Clone + Debug + Eq + Hash + Send + Sync;
    /// Where a new item goes on accept.
    type Place: Clone + Debug + Default + Eq + Hash + Send + Sync;

    /// Applies `edit` when it changes this item, ignoring any other.
    fn apply(&mut self, edit: &Self::Edit);

    /// Whether `later` makes `earlier` redundant, as both set the same field.
    fn supersedes(later: &Self::Edit, earlier: &Self::Edit) -> bool;

    fn snapshot(&self) -> Self::Snapshot;

    fn restore(&mut self, snapshot: Self::Snapshot);

    /// Takes into `snapshot` what edits change, from `replayed`, the committed item with the edits applied.
    fn rebase(snapshot: &mut Self::Snapshot, replayed: Self);

    /// The edits that make the item whole again once a draft's edits were replayed onto another
    /// item than they were made on.
    fn settle(&self) -> Vec<Self::Edit> {
        Vec::new()
    }
}

/// An item open in its dialog, previewed by builds but not in the data until accepted.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(bound(
    serialize = "I: Serialize, I::Edit: Serialize, I::Snapshot: Serialize, I::Place: Serialize",
    deserialize = "I: Deserialize<'de>, I::Edit: Deserialize<'de>, I::Snapshot: Deserialize<'de>, I::Place: Deserialize<'de>"
))]
pub struct Draft<I: Drafted> {
    pub item: I,
    pub origin: Origin<I>,
    /// Whether builds include the draft.
    pub preview: bool,
    /// States before each undoable edit batch, newest last.
    pub history: Vec<Checkpoint<I>>,
    /// States undone since the last edit, newest last.
    pub redo: Vec<Checkpoint<I>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(bound(
    serialize = "I::Edit: Serialize, I::Place: Serialize",
    deserialize = "I::Edit: Deserialize<'de>, I::Place: Deserialize<'de>"
))]
pub enum Origin<I: Drafted> {
    /// A new item, put at its place on accept.
    New(I::Place),
    /// A committed item, with the edits to commit on accept.
    Edit { edits: Vec<I::Edit> },
}

/// The draft as it was at one undo step.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(bound(
    serialize = "I::Edit: Serialize, I::Snapshot: Serialize",
    deserialize = "I::Edit: Deserialize<'de>, I::Snapshot: Deserialize<'de>"
))]
pub struct Checkpoint<I: Drafted> {
    pub snapshot: I::Snapshot,
    /// The recorded edits of an edited item at that point.
    pub edits: Vec<I::Edit>,
}

impl<I: Drafted> Draft<I> {
    /// Copies the draft with at most the newest `limit` checkpoints on each stack.
    #[must_use]
    pub fn clone_with_recent_checkpoints(&self, limit: usize) -> Self {
        let recent = |steps: &[Checkpoint<I>]| steps[steps.len().saturating_sub(limit)..].to_vec();
        Self {
            item: self.item.clone(),
            origin: self.origin.clone(),
            preview: self.preview,
            history: recent(&self.history),
            redo: recent(&self.redo),
        }
    }

    /// Whether the draft was edited since it opened, counting edits that were undone.
    #[must_use]
    pub const fn has_changes(&self) -> bool {
        !self.history.is_empty() || !self.redo.is_empty()
    }

    /// Whether Cancel keeps the draft for Undo: it has an undo step and changed since `reopened`, the draft Undo opened again.
    #[must_use]
    pub fn kept_on_cancel(&self, reopened: Option<&Self>) -> bool {
        !self.history.is_empty()
            && reopened.is_none_or(|r| r.item != self.item || r.history != self.history)
    }

    /// The draft on top of `committed`, its item as committed now, and whether that is still there.
    ///
    /// An edit draft replays its recorded edits, and those of every undo
    /// step, onto the committed item, and settles what then differs from what it showed. Without
    /// it the draft becomes a new item.
    #[must_use]
    pub fn rebased_onto(mut self, committed: Option<&I>) -> (Self, bool) {
        let Origin::Edit { edits } = &mut self.origin else {
            return (self, true);
        };
        let Some(committed) = committed else {
            self.origin = Origin::New(I::Place::default());
            return (self, false);
        };
        let replay = |snapshot: &mut I::Snapshot, edits: &mut Vec<I::Edit>| {
            let mut item = committed.clone();
            for edit in &*edits {
                item.apply(edit);
            }
            let shown = snapshot.clone();
            I::rebase(snapshot, item.clone());
            if *snapshot == shown || edits.is_empty() {
                return;
            }
            let settled = item.settle();
            for edit in &settled {
                item.apply(edit);
            }
            edits.extend(settled);
            I::rebase(snapshot, item);
        };
        let mut snapshot = self.item.snapshot();
        replay(&mut snapshot, edits);
        self.item.restore(snapshot);
        for checkpoint in self.history.iter_mut().chain(&mut self.redo) {
            replay(&mut checkpoint.snapshot, &mut checkpoint.edits);
        }
        (self, true)
    }

    /// Applies `edit` to the item, recording it when the draft edits a committed item.
    pub fn edit(&mut self, edit: I::Edit) {
        self.redo.clear();
        self.item.apply(&edit);
        if let Origin::Edit { edits } = &mut self.origin {
            edits.retain(|earlier| !I::supersedes(&edit, earlier));
            edits.push(edit);
        }
    }

    /// Starts an undoable edit batch: the following edits undo together.
    pub fn checkpoint(&mut self) {
        let checkpoint = self.current();
        self.history.push(checkpoint);
    }

    /// Reverts the draft to its newest checkpoint and forgets the batch, which Redo can't bring back.
    pub fn drop_batch(&mut self) {
        if let Some(checkpoint) = self.history.pop() {
            self.restore(checkpoint);
        }
    }

    /// Reverts the draft to its newest checkpoint.
    pub fn undo(&mut self) {
        if let Some(checkpoint) = self.history.pop() {
            let undone = self.current();
            self.redo.push(undone);
            self.restore(checkpoint);
        }
    }

    /// Reapplies the newest undone batch.
    pub fn redo(&mut self) {
        if let Some(checkpoint) = self.redo.pop() {
            let current = self.current();
            self.history.push(current);
            self.restore(checkpoint);
        }
    }

    /// Reverts the draft to its state after `steps` undo steps, leaving nothing to redo.
    pub fn revert(&mut self, steps: usize) {
        if let Some(checkpoint) = self.history.get(steps).cloned() {
            self.history.truncate(steps);
            self.redo.clear();
            self.restore(checkpoint);
        }
    }

    fn current(&self) -> Checkpoint<I> {
        Checkpoint {
            snapshot: self.item.snapshot(),
            edits: match &self.origin {
                Origin::New(_) => vec![],
                Origin::Edit { edits } => edits.clone(),
            },
        }
    }

    fn restore(&mut self, checkpoint: Checkpoint<I>) {
        self.item.restore(checkpoint.snapshot);
        if let Origin::Edit { edits } = &mut self.origin {
            *edits = checkpoint.edits;
        }
    }
}

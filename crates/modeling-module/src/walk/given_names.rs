//! The names a walk puts into its messages. It notes which it read, so what it built holds while
//! those stay as they are.

use super::WalkState;
use crate::body::{Body, BodyId};
use crate::persistent_data::{PersistentData, Step};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use uuid::Uuid;

/// The names the steps and bodies of a part have.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct GivenNames {
    steps: HashMap<Uuid, String>,
    bodies: Vec<(BodyId, String)>,
}

/// The names the messages of a walk so far depend on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct NamesRead {
    steps: BTreeSet<Uuid>,
    /// Whether they depend on how the bodies are called, which also a body without a name does.
    bodies: bool,
}

impl NamesRead {
    pub(super) fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl GivenNames {
    pub(super) fn of(part: &PersistentData, steps: &[Step]) -> Self {
        Self {
            steps: steps.iter().map(|s| (s.id, s.name.clone())).collect(),
            bodies: part.body_names().to_vec(),
        }
    }

    /// Whether everything in `read` is called the same in `other`.
    pub(super) fn agree(&self, other: &Self, read: &NamesRead) -> bool {
        let same = |id| self.steps.get(id) == other.steps.get(id);
        read.steps.iter().all(same) && (!read.bodies || self.bodies == other.bodies)
    }
}

/// The names of the part a walk builds, with those it read.
#[derive(Clone, Default)]
pub(super) struct Names {
    given: Arc<GivenNames>,
    read: RefCell<NamesRead>,
}

impl Names {
    pub(super) fn new(given: GivenNames) -> Self {
        Self {
            given: Arc::new(given),
            read: RefCell::default(),
        }
    }

    pub(super) const fn given(&self) -> &Arc<GivenNames> {
        &self.given
    }

    pub(super) fn read(&self) -> NamesRead {
        self.read.borrow().clone()
    }

    /// Goes on with the messages that depend on `read`.
    pub(super) fn go_on_from(&mut self, read: &NamesRead) {
        *self.read.get_mut() = read.clone();
    }

    /// The name of `step` for a message.
    pub(super) fn step(&self, step: Uuid) -> String {
        self.read.borrow_mut().steps.insert(step);
        self.given.steps.get(&step).cloned().unwrap_or_default()
    }

    /// The name given to the first body `is` fits, for a message.
    fn body(&self, is: impl Fn(&BodyId) -> bool) -> Option<&str> {
        self.read.borrow_mut().bodies = true;
        let (_, name) = self.given.bodies.iter().find(|(id, _)| is(id))?;
        Some(name)
    }

    /// Notes the steps `message` names, also when its text took their names without [`Self::step`].
    /// Taking a word for a name costs a walk too many, an unnoted name would stay after a rename.
    fn note_in(&self, message: &str) {
        let message = message.to_lowercase();
        let named = |name: &str| !name.is_empty() && message.contains(&name.to_lowercase());
        let mut read = self.read.borrow_mut();
        for (step, name) in &self.given.steps {
            if named(name) {
                read.steps.insert(*step);
            }
        }
    }
}

impl WalkState<'_> {
    /// The name the Parts panel shows for `body`.
    pub(super) fn part_name(&self, body: &Body) -> String {
        let listed = |id: &BodyId| self.bodies.listed(id).is_some_and(|b| b.id == body.id);
        (self.called.body(|id| *id == body.id))
            .or_else(|| self.called.body(listed))
            .map_or_else(|| body.default_name(), ToOwned::to_owned)
    }

    /// How many errors, warnings and notes there are.
    pub(super) const fn message_counts(&self) -> [usize; 3] {
        [self.errors.len(), self.warnings.len(), self.notes.len()]
    }

    /// Notes the names in the messages about `step` and in those added since there were `before`.
    pub(super) fn note_names(&self, step: Uuid, before: [usize; 3]) {
        let [errors, warnings, notes] = before;
        for (i, error) in self.errors.iter().enumerate() {
            if i >= errors || error.step == step {
                self.called.note_in(&error.to_string());
                // Behind the name of a suppressed step.
                self.called.note_in(&error.error.to_string());
            }
        }
        for (i, warning) in self.warnings.iter().enumerate() {
            if i >= warnings || warning.step == step {
                self.called.note_in(&warning.message);
                if let Some(again) = &warning.pick_again {
                    self.called.note_in(&again.to_string());
                }
            }
        }
        for (i, note) in self.notes.iter().enumerate() {
            if i >= notes || note.step == step {
                self.called.note_in(&note.message);
            }
        }
    }
}

//! What a part shows of the other people in its live session (`docs/specs/sessions.md` section 4).

use crate::persistent_data::Step;
use crate::session_data::{Draft, DraftOrigin, ShownDraft, Splice};
use module::DataSection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// The step dialogs other people have open in the part, which only draw. Whoever takes them from
/// a session writes them, and nothing but the view reads them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedData {
    #[serde(default)]
    pub drafts: BTreeMap<Uuid, OthersDraft>,
}

/// A step dialog somebody else has open, without its undo steps.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OthersDraft {
    step: Step,
    place: Place,
}

/// Where the draft goes in the steps of whoever shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Place {
    New { before: Option<Uuid> },
    Edit,
}

impl From<&Draft> for OthersDraft {
    fn from(draft: &Draft) -> Self {
        Self {
            step: draft.item.clone(),
            place: match draft.origin {
                DraftOrigin::New(before) => Place::New { before },
                DraftOrigin::Edit { .. } => Place::Edit,
            },
        }
    }
}

impl OthersDraft {
    #[must_use]
    pub const fn step(&self) -> &Step {
        &self.step
    }

    #[must_use]
    pub const fn is_new(&self) -> bool {
        matches!(self.place, Place::New { .. })
    }

    /// Whether `steps` hold what it goes to and not the step it adds, which is there once the
    /// change that accepted it arrived.
    #[must_use]
    pub fn fits(&self, steps: &[Step]) -> bool {
        let is_there = |id: Uuid| steps.iter().any(|step| step.id == id);
        match self.place {
            Place::New { before } => !is_there(self.step.id) && before.is_none_or(is_there),
            Place::Edit => is_there(self.step.id),
        }
    }

    /// The draft as a build takes it.
    #[must_use]
    pub const fn shown(&self) -> ShownDraft<'_> {
        ShownDraft {
            step: &self.step,
            splice: match self.place {
                Place::New { before } => Splice::Insert { before },
                Place::Edit => Splice::Replace,
            },
            preview: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SharedChange {
    /// Shows these drafts of others in place of the ones before.
    ShowDrafts(BTreeMap<Uuid, OthersDraft>),
}

impl DataSection for SharedData {
    type Args = SharedChange;

    fn apply(&mut self, args: Self::Args) {
        match args {
            SharedChange::ShowDrafts(drafts) => self.drafts = drafts,
        }
    }

    fn undo_history_name(_args: &Self::Args) -> String {
        // No history lists what is shared, so nobody reads this.
        texts::untranslated("Show drafts of others").into()
    }
}

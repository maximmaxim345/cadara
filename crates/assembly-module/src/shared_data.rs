//! What an assembly shows of the other people in its live session (`docs/specs/sessions.md` section 4).

use crate::assembly::Assembly;
use crate::session::{AssemblySession, DraftItem, DraftOrigin, ShownSession};
use module::DataSection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// The drafts other people have open in the assembly, which only draw. Whoever takes them from a
/// session writes them, and nothing but the view reads them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedData {
    #[serde(default)]
    pub drafts: BTreeMap<Uuid, OthersDraft>,
}

/// What somebody else has open in a dialog or drags in the view, without undo steps.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OthersDraft {
    open: Option<Open>,
    #[serde(default)]
    drag: Vec<DraftItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct Open {
    item: DraftItem,
    is_new: bool,
}

impl OthersDraft {
    /// What `session` shows apart from the stored assembly, `None` when that moves no part.
    #[must_use]
    pub fn of(session: &AssemblySession) -> Option<Self> {
        let open = session.draft.as_ref().map(|draft| &draft.draft);
        let open = open.filter(|draft| draft.preview && draft.item.explosion().is_none());
        let open = open.map(|draft| Open {
            item: draft.item.clone(),
            is_new: matches!(draft.origin, DraftOrigin::New(())),
        });
        let drag = session.drag.clone();
        (open.is_some() || !drag.is_empty()).then_some(Self { open, drag })
    }

    /// The item to name it by and whether it is new, `None` for one that changes nothing.
    #[must_use]
    pub fn item(&self) -> Option<(&DraftItem, bool)> {
        let open = self.open.as_ref().map(|open| (&open.item, open.is_new));
        open.or_else(|| self.drag.first().map(|item| (item, false)))
    }

    /// Whether `assembly` holds what it changes and not the item it adds, which is there once the
    /// change that accepted it arrived.
    #[must_use]
    pub fn fits(&self, assembly: &Assembly) -> bool {
        let open = self.open.as_ref();
        let is_open = |id| open.is_some_and(|open| open.item.id() == id);
        self.item().is_some()
            && open.is_none_or(|open| open.item.is_in(assembly) != open.is_new)
            && self
                .drag
                .iter()
                .all(|item| is_open(item.id()) || item.is_in(assembly))
    }

    /// The draft as a build takes it.
    #[must_use]
    pub fn shown(&self) -> ShownSession<'_> {
        const NONE: &BTreeSet<Uuid> = &BTreeSet::new();
        const NONE_INSIDE: &BTreeSet<Vec<Uuid>> = &BTreeSet::new();
        ShownSession {
            draft: self.open.as_ref().map(|open| &open.item),
            drag: &self.drag,
            positions: &[],
            animated: &[],
            hidden: NONE,
            hidden_inside: NONE_INSIDE,
            exploded: None,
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
        "Show drafts of others".into()
    }
}

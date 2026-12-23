//! Per-session state of an assembly: the open draft and hidden instances.

use crate::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use crate::joint::{Joint, JointChange};
use crate::number::Numbered;
use modeling_module::expression::ParameterOverrides;
use modeling_module::parameters::Parameters;
use module::draft::Drafted;
use module::DataSection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

/// Per-session editing context, not persisted and not undo-tracked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssemblySession {
    /// Instance or joint open in its dialog, `None` when no dialog is open.
    pub draft: Option<AssemblyDraft>,
    /// Instances hidden in the 3D view and left out of picking.
    pub hidden: BTreeSet<Uuid>,
    /// Why the open draft may not show what was drafted, shown in its dialog.
    pub draft_notice: Option<String>,
    /// The item the open draft edits as the assembly last held it, once it was deleted under the dialog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_deleted: Option<DraftItem>,
    /// The parameters the open draft read when its tab went to the background or closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_parameters: Option<Parameters>,
    /// The instance or joint a part drag in the view changes, as the drag leaves it so far.
    pub drag: Option<DraftItem>,
    /// The joints an animation plays, at the values it shows now.
    pub animated: Vec<Joint>,
}

impl AssemblySession {
    #[must_use]
    pub fn shown(&self) -> ShownSession<'_> {
        ShownSession {
            draft: self
                .draft
                .as_ref()
                .filter(|d| d.draft.preview)
                .map(|d| &d.draft.item),
            drag: self.drag.as_ref(),
            animated: &self.animated,
            hidden: &self.hidden,
        }
    }
}

/// What the build reads of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownSession<'a> {
    /// The draft's item while the build includes it, without the draft's undo history.
    pub draft: Option<&'a DraftItem>,
    pub drag: Option<&'a DraftItem>,
    pub animated: &'a [Joint],
    pub hidden: &'a BTreeSet<Uuid>,
}

/// An instance or joint open in its dialog, previewed by the build but not in the assembly until accepted.
///
/// Serialized in the shape recovery files keep (`saved_draft.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssemblyDraft {
    pub draft: ItemDraft,
    /// The dialog shows only the placed part's parameters, not the placement.
    pub parameters_only: bool,
}

pub type ItemDraft = module::draft::Draft<DraftItem>;

/// Where a draft's item comes from: a new item, appended on accept, or a committed item.
pub type DraftOrigin = module::draft::Origin<DraftItem>;

pub type DraftCheckpoint = module::draft::Checkpoint<DraftItem>;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DraftItem {
    Instance(Instance),
    Joint(Joint),
}

impl Drafted for DraftItem {
    type Edit = AssemblyTransaction;
    type Snapshot = Self;
    type Place = ();

    fn apply(&mut self, edit: &AssemblyTransaction) {
        self.apply_edit(edit.clone());
    }

    fn supersedes(later: &AssemblyTransaction, earlier: &AssemblyTransaction) -> bool {
        later.supersedes(earlier)
    }

    fn snapshot(&self) -> Self {
        self.clone()
    }

    fn restore(&mut self, snapshot: Self) {
        *self = snapshot;
    }

    fn rebase(snapshot: &mut Self, replayed: Self) {
        *snapshot = replayed;
    }
}

impl DraftItem {
    #[must_use]
    pub const fn id(&self) -> Uuid {
        match self {
            Self::Instance(instance) => instance.id,
            Self::Joint(joint) => joint.id,
        }
    }

    /// Puts the item into the lists, replacing the item with its id or appended.
    pub fn splice_into(&self, instances: &mut Vec<Instance>, joints: &mut Vec<Joint>) {
        match self {
            Self::Instance(instance) => splice(instances, instance, |i| i.id),
            Self::Joint(joint) => splice(joints, joint, |j| j.id),
        }
    }

    /// The committed item with this item's id in `assembly`.
    #[must_use]
    pub fn committed(&self, assembly: &Assembly) -> Option<Self> {
        match self {
            Self::Instance(instance) => assembly.instance(instance.id).cloned().map(Self::Instance),
            Self::Joint(joint) => assembly.joint(joint.id).cloned().map(Self::Joint),
        }
    }

    /// Applies `edit` when it edits this item, ignoring every other transaction.
    pub fn apply_edit(&mut self, edit: AssemblyTransaction) {
        match (self, edit) {
            (Self::Instance(instance), AssemblyTransaction::EditInstance { id, change })
                if id == instance.id =>
            {
                instance.apply_change(change);
            }
            (Self::Joint(joint), AssemblyTransaction::EditJoint { id, change })
                if id == joint.id =>
            {
                joint.apply_change(change);
            }
            _ => {}
        }
    }

    /// Puts `to` in place of parameter `from` in the item's expressions, with `overrides` also in
    /// the parameter overrides of a placed part.
    pub fn replace_parameter(&mut self, from: &str, to: &str, overrides: bool) {
        match self {
            Self::Instance(instance) => {
                instance.expressions.replace_name(from, to);
                if overrides {
                    replace_in_overrides(&mut instance.overrides, from, to);
                }
                instance.settle();
            }
            Self::Joint(joint) => {
                joint.expressions.replace_name(from, to);
                joint.settle();
            }
        }
    }
}

impl AssemblyDraft {
    /// Puts the draft into the lists as the build sees them: appended when new, replacing its item when edited.
    pub fn splice_into(&self, instances: &mut Vec<Instance>, joints: &mut Vec<Joint>) {
        if !self.draft.preview {
            return;
        }
        self.draft.item.splice_into(instances, joints);
    }

    /// The transactions that accept this draft into `assembly` as one entry, `deleted` being the
    /// item it edits where that is no longer in the assembly.
    ///
    /// A deleted item is added as it was and then edited, so the edits still change it where its
    /// deletion was undone and the added one is ignored.
    #[must_use]
    pub fn accept(
        &self,
        assembly: &Assembly,
        deleted: Option<&DraftItem>,
    ) -> Vec<AssemblyTransaction> {
        let add = |item: &DraftItem| match item {
            DraftItem::Instance(instance) => assembly.add_instance(instance.clone()),
            DraftItem::Joint(joint) => AssemblyTransaction::AddJoint(joint.clone()),
        };
        let item = &self.draft.item;
        let DraftOrigin::Edit { edits } = &self.draft.origin else {
            return vec![add(item)];
        };
        let committed = item.committed(assembly);
        let (added, last) = match (&committed, deleted) {
            (Some(committed), _) => (None, committed),
            (None, Some(deleted)) => (Some(add(deleted)), deleted),
            // Deleted before anything followed the dialog.
            (None, None) => (Some(add(item)), item),
        };
        let edits = if last == item { &[][..] } else { edits };
        added.into_iter().chain(edits.iter().cloned()).collect()
    }

    /// Whether Cancel keeps the draft for Undo: it has an undo step and changed since `reopened`, the draft Undo opened again.
    #[must_use]
    pub fn kept_on_cancel(&self, reopened: Option<&Self>) -> bool {
        self.draft.kept_on_cancel(reopened.map(|r| &r.draft))
    }

    /// The draft on top of `assembly` as it is now, and whether its item is still in it or is
    /// `deleted`, the item as the assembly last held it.
    ///
    /// An edit draft replays its recorded edits, and those of every undo
    /// step, onto that item. Without one it becomes a new one.
    #[must_use]
    pub fn rebased(self, assembly: &Assembly, deleted: Option<&DraftItem>) -> (Self, bool) {
        let committed = self
            .draft
            .item
            .committed(assembly)
            .or_else(|| deleted.cloned());
        let (draft, fits) = self.draft.rebased_onto(committed.as_ref());
        (
            Self {
                draft,
                parameters_only: self.parameters_only,
            },
            fits,
        )
    }

    /// Puts `to` in place of parameter `from` in the item, its undo steps and its recorded edits.
    fn replace_parameter(&mut self, from: &str, to: &str, overrides: bool) {
        let draft = &mut self.draft;
        draft.item.replace_parameter(from, to, overrides);
        let edits = match &mut draft.origin {
            DraftOrigin::New(()) => None,
            DraftOrigin::Edit { edits } => Some(edits),
        };
        let checkpoints = draft.history.iter_mut().chain(&mut draft.redo);
        for edit in checkpoints
            .flat_map(|c| {
                c.snapshot.replace_parameter(from, to, overrides);
                c.edits.iter_mut()
            })
            .chain(edits.into_iter().flatten())
        {
            if let AssemblyTransaction::EditInstance {
                change: InstanceChange::SetOverrides(set),
                ..
            } = edit
            {
                if overrides {
                    replace_in_overrides(set, from, to);
                }
                continue;
            }
            let (AssemblyTransaction::EditInstance {
                change: InstanceChange::SetExpression(_, Some(expression)),
                ..
            }
            | AssemblyTransaction::EditJoint {
                change: JointChange::SetExpression(_, Some(expression)),
                ..
            }) = edit
            else {
                continue;
            };
            expression.text = modeling_module::expression::replace_name(&expression.text, from, to);
        }
    }
}

pub(crate) fn splice<T: Clone>(items: &mut Vec<T>, item: &T, id: impl Fn(&T) -> Uuid) {
    match items.iter_mut().find(|i| id(i) == id(item)) {
        Some(slot) => *slot = item.clone(),
        None => items.push(item.clone()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SessionChange {
    OpenDraft(AssemblyDraft),
    EditDraft(AssemblyTransaction),
    /// Starts an undoable edit batch: the following edits undo together.
    CheckpointDraft,
    /// Reverts the draft to its newest checkpoint.
    UndoDraft,
    /// Reapplies the newest undone batch.
    RedoDraft,
    SetDraftPreview(bool),
    /// Shows a notice in the open draft's dialog until the draft closes, `None` removes it.
    NoteDraft(Option<String>),
    /// The item the open draft edits once it was deleted, `None` when it is back.
    SetDraftDeleted(Option<DraftItem>),
    /// The parameters the open draft read when its tab went to the background or closed.
    SetDraftParameters(Parameters),
    CloseDraft,
    ToggleHidden(Uuid),
    /// Shows the item a part drag changes as dragged, `None` when the drag ends.
    Drag(Option<DraftItem>),
    /// Shows the joints an animation plays at these values, empty when it stops.
    Animate(Vec<Joint>),
    /// Puts `to` in place of parameter `from` in the open draft, also in its overrides when `overrides` is set.
    ReplaceParameter {
        from: String,
        to: String,
        overrides: bool,
    },
}

impl DataSection for AssemblySession {
    type Args = SessionChange;

    fn apply(&mut self, args: Self::Args) {
        match args {
            SessionChange::OpenDraft(draft) => {
                self.draft = Some(draft);
                self.draft_notice = None;
                self.draft_deleted = None;
                self.draft_parameters = None;
            }
            SessionChange::EditDraft(edit) => {
                if let Some(draft) = &mut self.draft {
                    draft.draft.edit(edit);
                }
            }
            SessionChange::CheckpointDraft => {
                if let Some(draft) = &mut self.draft {
                    draft.draft.checkpoint();
                }
            }
            SessionChange::UndoDraft => {
                if let Some(draft) = &mut self.draft {
                    draft.draft.undo();
                }
            }
            SessionChange::RedoDraft => {
                if let Some(draft) = &mut self.draft {
                    draft.draft.redo();
                }
            }
            SessionChange::SetDraftPreview(preview) => {
                if let Some(draft) = &mut self.draft {
                    draft.draft.preview = preview;
                }
            }
            SessionChange::NoteDraft(notice) => self.draft_notice = notice,
            SessionChange::SetDraftDeleted(deleted) => self.draft_deleted = deleted,
            SessionChange::SetDraftParameters(read) => self.draft_parameters = Some(read),
            SessionChange::CloseDraft => {
                self.draft = None;
                self.draft_notice = None;
                self.draft_deleted = None;
                self.draft_parameters = None;
            }
            SessionChange::ToggleHidden(id) => {
                if !self.hidden.remove(&id) {
                    self.hidden.insert(id);
                }
            }
            SessionChange::Drag(item) => self.drag = item,
            SessionChange::Animate(joints) => self.animated = joints,
            SessionChange::ReplaceParameter {
                from,
                to,
                overrides,
            } => {
                if let Some(draft) = &mut self.draft {
                    draft.replace_parameter(&from, &to, overrides);
                }
                if let Some(deleted) = &mut self.draft_deleted {
                    deleted.replace_parameter(&from, &to, overrides);
                }
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            SessionChange::OpenDraft(_) => "Open dialog",
            SessionChange::EditDraft(_) => "Edit dialog",
            SessionChange::CheckpointDraft => "Checkpoint dialog",
            SessionChange::UndoDraft => "Undo in dialog",
            SessionChange::RedoDraft => "Redo in dialog",
            SessionChange::SetDraftPreview(_) => "Toggle preview",
            SessionChange::NoteDraft(_) => "Note in dialog",
            SessionChange::SetDraftDeleted(_) => "Note the deleted item",
            SessionChange::SetDraftParameters(_) => "Note the parameters of the dialog",
            SessionChange::CloseDraft => "Close dialog",
            SessionChange::ToggleHidden(_) => "Toggle part visibility",
            SessionChange::Drag(_) => "Drag part",
            SessionChange::Animate(_) => "Animate joints",
            SessionChange::ReplaceParameter { .. } => "Replace parameter",
        }
        .into()
    }
}

fn replace_in_overrides(overrides: &mut ParameterOverrides, from: &str, to: &str) {
    for expression in overrides.values_mut() {
        expression.text = modeling_module::expression::replace_name(&expression.text, from, to);
    }
}

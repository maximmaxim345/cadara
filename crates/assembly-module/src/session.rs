//! Per-session state of an assembly: the open draft and hidden instances.

use crate::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use crate::joint::{Joint, JointChange};
use crate::number::Numbered;
use modeling_module::expression::ParameterOverrides;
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
    /// The instance or joint a part drag in the view changes, as the drag leaves it so far.
    pub drag: Option<DraftItem>,
    /// The joints an animation plays, at the values it shows now.
    pub animated: Vec<Joint>,
}

impl AssemblySession {
    #[must_use]
    pub fn shown(&self) -> ShownSession<'_> {
        ShownSession {
            draft: self.draft.as_ref().filter(|d| d.preview).map(|d| &d.item),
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
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AssemblyDraft {
    pub item: DraftItem,
    pub origin: DraftOrigin,
    /// Whether the build includes the draft.
    pub preview: bool,
    /// States before each undoable edit batch, newest last.
    pub history: Vec<DraftCheckpoint>,
    /// States undone since the last edit, newest last.
    pub redo: Vec<DraftCheckpoint>,
    /// The dialog shows only the placed part's parameters, not the placement.
    #[serde(default)]
    pub parameters_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DraftItem {
    Instance(Instance),
    Joint(Joint),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DraftOrigin {
    /// A new item, appended on accept.
    New,
    /// A committed item, with the edits to commit on accept.
    Edit { edits: Vec<AssemblyTransaction> },
}

/// The draft as it was at one undo step.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DraftCheckpoint {
    pub item: DraftItem,
    /// The recorded edits of an edited item at that point.
    pub edits: Vec<AssemblyTransaction>,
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
    fn committed(&self, assembly: &Assembly) -> Option<Self> {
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

    fn replace_parameter(&mut self, from: &str, to: &str, overrides: bool) {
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

    fn replayed(mut self, edits: &[AssemblyTransaction]) -> Self {
        for edit in edits {
            self.apply_edit(edit.clone());
        }
        self
    }
}

impl AssemblyDraft {
    /// Puts the draft into the lists as the build sees them: appended when new, replacing its item when edited.
    pub fn splice_into(&self, instances: &mut Vec<Instance>, joints: &mut Vec<Joint>) {
        if !self.preview {
            return;
        }
        self.item.splice_into(instances, joints);
    }

    /// Whether the draft was edited since it opened, counting edits that were undone.
    #[must_use]
    pub const fn has_changes(&self) -> bool {
        !self.history.is_empty() || !self.redo.is_empty()
    }

    /// The transactions that accept this draft into `assembly` as one entry.
    #[must_use]
    pub fn accept(&self, assembly: &Assembly) -> Vec<AssemblyTransaction> {
        match (&self.origin, &self.item) {
            (DraftOrigin::New, DraftItem::Instance(instance)) => {
                vec![assembly.add_instance(instance.clone())]
            }
            (DraftOrigin::New, DraftItem::Joint(joint)) => {
                vec![AssemblyTransaction::AddJoint(joint.clone())]
            }
            (DraftOrigin::Edit { edits }, item) => match item.committed(assembly) {
                Some(committed) if committed != *item => edits.clone(),
                _ => vec![],
            },
        }
    }

    /// Whether Cancel keeps the draft for Undo: it has an undo step and changed since `reopened`, the draft Undo opened again.
    #[must_use]
    pub fn kept_on_cancel(&self, reopened: Option<&Self>) -> bool {
        !self.history.is_empty()
            && reopened.is_none_or(|r| r.item != self.item || r.history != self.history)
    }

    /// The draft on top of `assembly` as it is now, and whether its item is still in it.
    ///
    /// An edit draft replays its recorded edits, and those of every undo
    /// step, onto the committed item. Without that item it becomes a new one.
    #[must_use]
    pub fn rebased(mut self, assembly: &Assembly) -> (Self, bool) {
        let DraftOrigin::Edit { edits } = &self.origin else {
            return (self, true);
        };
        let Some(committed) = self.item.committed(assembly) else {
            self.origin = DraftOrigin::New;
            return (self, false);
        };
        self.item = committed.clone().replayed(edits);
        for checkpoint in self.history.iter_mut().chain(&mut self.redo) {
            checkpoint.item = committed.clone().replayed(&checkpoint.edits);
        }
        (self, true)
    }

    /// Applies `edit` to the item, recording it when the draft edits a committed item.
    fn edit(&mut self, edit: AssemblyTransaction) {
        self.redo.clear();
        self.item.apply_edit(edit.clone());
        if let DraftOrigin::Edit { edits } = &mut self.origin {
            edits.retain(|earlier| !edit.supersedes(earlier));
            edits.push(edit);
        }
    }

    /// Puts `to` in place of parameter `from` in the item, its undo steps and its recorded edits.
    fn replace_parameter(&mut self, from: &str, to: &str, overrides: bool) {
        self.item.replace_parameter(from, to, overrides);
        let edits = match &mut self.origin {
            DraftOrigin::New => None,
            DraftOrigin::Edit { edits } => Some(edits),
        };
        let checkpoints = self.history.iter_mut().chain(&mut self.redo);
        for edit in checkpoints
            .flat_map(|c| {
                c.item.replace_parameter(from, to, overrides);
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

    fn checkpoint(&self) -> DraftCheckpoint {
        DraftCheckpoint {
            item: self.item.clone(),
            edits: match &self.origin {
                DraftOrigin::New => vec![],
                DraftOrigin::Edit { edits } => edits.clone(),
            },
        }
    }

    fn restore(&mut self, checkpoint: DraftCheckpoint) {
        self.item = checkpoint.item;
        if let DraftOrigin::Edit { edits } = &mut self.origin {
            *edits = checkpoint.edits;
        }
    }

    fn undo(&mut self) {
        if let Some(checkpoint) = self.history.pop() {
            let undone = self.checkpoint();
            self.redo.push(undone);
            self.restore(checkpoint);
        }
    }

    fn redo(&mut self) {
        if let Some(checkpoint) = self.redo.pop() {
            let current = self.checkpoint();
            self.history.push(current);
            self.restore(checkpoint);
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
            }
            SessionChange::EditDraft(edit) => {
                if let Some(draft) = &mut self.draft {
                    draft.edit(edit);
                }
            }
            SessionChange::CheckpointDraft => {
                if let Some(draft) = &mut self.draft {
                    let checkpoint = draft.checkpoint();
                    draft.history.push(checkpoint);
                }
            }
            SessionChange::UndoDraft => {
                if let Some(draft) = &mut self.draft {
                    draft.undo();
                }
            }
            SessionChange::RedoDraft => {
                if let Some(draft) = &mut self.draft {
                    draft.redo();
                }
            }
            SessionChange::SetDraftPreview(preview) => {
                if let Some(draft) = &mut self.draft {
                    draft.preview = preview;
                }
            }
            SessionChange::NoteDraft(notice) => self.draft_notice = notice,
            SessionChange::CloseDraft => {
                self.draft = None;
                self.draft_notice = None;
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

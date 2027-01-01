//! Per-session state of an assembly: the open draft, hidden instances and the exploded view shown.

use crate::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use crate::explosion::{Exploded, Explosion};
use crate::joint::{Joint, JointChange};
use crate::motion_link::MotionLink;
use crate::number::{Expressions, Number, Numbered};
use crate::pattern::{InstancePattern, InstancePatternChange};
use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Values};
use modeling_module::parameters::Parameters;
use modeling_module::placement::{differs, MovedNumbers};
use module::draft::Drafted;
use module::DataSection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Per-session editing context, not persisted and not undo-tracked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssemblySession {
    /// The item open in its dialog, `None` when no dialog is open.
    pub draft: Option<AssemblyDraft>,
    /// Instances hidden in the 3D view and left out of picking.
    pub hidden: BTreeSet<Uuid>,
    /// Parts and assemblies hidden like that inside placed assemblies, each as the instances from
    /// this assembly down to it.
    pub hidden_inside: BTreeSet<Vec<Uuid>>,
    /// Why the open draft may not show what was drafted, shown in its dialog.
    pub draft_notice: Option<String>,
    /// The item the open draft edits as the assembly last held it, once it was deleted under the dialog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_deleted: Option<DraftItem>,
    /// The parameters the open draft read when its tab went to the background or closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_parameters: Option<Parameters>,
    /// The instance, joints or pattern a drag in the view changes, as the drag leaves them so far.
    pub drag: Vec<DraftItem>,
    /// The joints an animation plays, at the values it shows now.
    pub animated: Vec<Joint>,
    /// The exploded view the parts show apart in, `None` while they show together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exploded: Option<Exploded>,
}

impl AssemblySession {
    #[must_use]
    pub fn shown(&self) -> ShownSession<'_> {
        let draft = self.draft.as_ref().filter(|d| d.draft.preview);
        ShownSession {
            draft: draft.map(|d| &d.draft.item),
            positions: draft.map_or(&[], AssemblyDraft::positions),
            drag: &self.drag,
            animated: &self.animated,
            hidden: &self.hidden,
            exploded: self.exploded,
            hidden_inside: &self.hidden_inside,
        }
    }
}

/// What the build reads of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownSession<'a> {
    /// The draft's item while the build includes it, without the draft's undo history.
    pub draft: Option<&'a DraftItem>,
    /// What the draft sets of a flexible instance, also a value that it had.
    pub positions: &'a [AssemblyTransaction],
    pub drag: &'a [DraftItem],
    pub animated: &'a [Joint],
    pub hidden: &'a BTreeSet<Uuid>,
    pub exploded: Option<Exploded>,
    pub hidden_inside: &'a BTreeSet<Vec<Uuid>>,
}

/// An item open in its dialog, previewed by the build but not in the assembly until accepted.
///
/// Serialized in the shape recovery files keep (`saved_draft.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssemblyDraft {
    pub draft: ItemDraft,
    /// The dialog shows only what the instance sets in its source, not the placement: a part's
    /// parameters or the positions of a flexible assembly.
    pub parameters_only: bool,
}

pub type ItemDraft = module::draft::Draft<DraftItem>;

/// Where a draft's item comes from: a new item, appended on accept, or a committed item.
pub type DraftOrigin = module::draft::Origin<DraftItem>;

pub type DraftCheckpoint = module::draft::Checkpoint<DraftItem>;

/// What an assembly builds from, with the items of a session in place of its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Items {
    pub instances: Vec<Instance>,
    pub joints: Vec<Joint>,
    pub patterns: Vec<InstancePattern>,
    pub motion_links: Vec<MotionLink>,
}

impl Items {
    #[must_use]
    pub fn of(assembly: &Assembly) -> Self {
        Self {
            instances: assembly.instances().to_vec(),
            joints: assembly.joints().to_vec(),
            patterns: assembly.patterns().to_vec(),
            motion_links: assembly.motion_links().to_vec(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DraftItem {
    Instance(Instance),
    Joint(Joint),
    Pattern(InstancePattern),
    Explosion(Explosion),
    MotionLink(MotionLink),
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
            Self::Pattern(pattern) => pattern.id,
            Self::Explosion(explosion) => explosion.id,
            Self::MotionLink(link) => link.id,
        }
    }

    /// The expressions typed into its numbers, `None` for an item without such numbers.
    #[must_use]
    pub const fn expressions(&self) -> Option<&Expressions> {
        match self {
            Self::Instance(instance) => Some(&instance.expressions),
            Self::Joint(joint) => Some(&joint.expressions),
            Self::Pattern(pattern) => Some(&pattern.expressions),
            Self::MotionLink(_) | Self::Explosion(_) => None,
        }
    }

    #[must_use]
    pub const fn explosion(&self) -> Option<&Explosion> {
        match self {
            Self::Explosion(explosion) => Some(explosion),
            _ => None,
        }
    }

    /// Puts an instance, joint, motion link or pattern into its list, replacing the item with its id
    /// or appended.
    pub fn splice_into(&self, into: &mut Items) {
        match self {
            Self::Instance(instance) => splice(&mut into.instances, instance, |i| i.id),
            Self::Joint(joint) => splice(&mut into.joints, joint, |j| j.id),
            Self::MotionLink(link) => splice(&mut into.motion_links, link, |l| l.id),
            Self::Pattern(pattern) => splice(&mut into.patterns, pattern, |p| p.id),
            Self::Explosion(_) => {}
        }
    }

    /// The committed item with this item's id in `assembly`.
    #[must_use]
    pub fn committed(&self, assembly: &Assembly) -> Option<Self> {
        match self {
            Self::Instance(instance) => assembly.instance(instance.id).cloned().map(Self::Instance),
            Self::Joint(joint) => assembly.joint(joint.id).cloned().map(Self::Joint),
            Self::Pattern(pattern) => assembly.pattern(pattern.id).cloned().map(Self::Pattern),
            Self::Explosion(explosion) => assembly
                .explosion(explosion.id)
                .cloned()
                .map(Self::Explosion),
            Self::MotionLink(link) => assembly.motion_link(link.id).cloned().map(Self::MotionLink),
        }
    }

    /// Whether `assembly` holds an item of this kind with this item's id.
    #[must_use]
    pub fn is_in(&self, assembly: &Assembly) -> bool {
        match self {
            Self::Instance(instance) => assembly.instance(instance.id).is_some(),
            Self::Joint(joint) => assembly.joint(joint.id).is_some(),
            Self::Pattern(pattern) => assembly.pattern(pattern.id).is_some(),
            Self::Explosion(explosion) => assembly.explosion(explosion.id).is_some(),
            Self::MotionLink(link) => assembly.motion_link(link.id).is_some(),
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
            (Self::Pattern(pattern), AssemblyTransaction::EditPattern { id, change })
                if id == pattern.id =>
            {
                pattern.apply_change(change);
            }
            (Self::Explosion(explosion), AssemblyTransaction::EditExplosion { id, change })
                if id == explosion.id =>
            {
                explosion.apply_change(change);
            }
            (Self::MotionLink(link), AssemblyTransaction::EditMotionLink { id, change })
                if id == link.id =>
            {
                link.apply_change(change);
            }
            _ => {}
        }
    }

    /// The expressions of the item's numbers and overrides as typed.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        let (instance, joint, pattern) = match self {
            Self::Instance(instance) => (Some(instance), None, None),
            Self::Joint(joint) => (None, Some(joint), None),
            Self::Pattern(pattern) => (None, None, Some(pattern)),
            Self::MotionLink(_) | Self::Explosion(_) => (None, None, None),
        };
        let placed = instance.into_iter().flat_map(|instance| {
            let numbers = instance.expressions.iter().map(|(_, e)| e);
            numbers.chain(instance.overrides.values())
        });
        let joined = joint
            .into_iter()
            .flat_map(|joint| joint.expressions.iter().map(|(_, e)| e));
        let copied = pattern
            .into_iter()
            .flat_map(|pattern| pattern.expressions.iter().map(|(_, e)| e));
        placed.chain(joined).chain(copied).map(|e| e.text.as_str())
    }

    /// Stores the values the item's expressions have in `parameters`.
    pub fn sync(&mut self, parameters: &Values<'_>) {
        match self {
            Self::Instance(instance) => instance.sync(parameters),
            Self::Joint(joint) => joint.sync(parameters),
            Self::Pattern(pattern) => pattern.sync(parameters),
            Self::MotionLink(_) | Self::Explosion(_) => {}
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
            Self::Pattern(pattern) => {
                pattern.expressions.replace_name(from, to);
                pattern.settle();
            }
            Self::MotionLink(_) | Self::Explosion(_) => {}
        }
    }

    /// Puts `to` in place of parameter `from` in the parameter overrides of a placed part.
    pub fn replace_in_overrides(&mut self, from: &str, to: &str) {
        if let Self::Instance(instance) = self {
            replace_in_overrides(&mut instance.overrides, from, to);
        }
    }
}

/// `edits`, which lead from `committed` to `item`, without what they did to a number of a placement
/// or a parameter that ends as it was, so they don't undo a change of it made apart.
fn without_changes_back(
    edits: &[AssemblyTransaction],
    committed: &DraftItem,
    item: &DraftItem,
) -> Vec<AssemblyTransaction> {
    let mut kept = edits.to_vec();
    let (DraftItem::Instance(was), DraftItem::Instance(is)) = (committed, item) else {
        return kept;
    };
    // A draft an older build kept can hold whole placements, which set every number again.
    let whole = kept.iter().any(|edit| {
        matches!(
            edit,
            AssemblyTransaction::EditInstance {
                change: InstanceChange::SetPlacement(_),
                ..
            }
        )
    });
    let stays = |number: Number| {
        let values = was.value(number).zip(is.value(number));
        !whole
            && was.expressions.get(number) == is.expressions.get(number)
            && values.is_some_and(|(was, is)| !differs(was, is))
    };
    let moves = kept.iter_mut().filter_map(moved_numbers);
    MovedNumbers::settle(moves, |i| stays(Number::PLACEMENT[i]));
    // Likewise a whole table. Of several values for a parameter the last one stays.
    let whole = |edit: &AssemblyTransaction| {
        let AssemblyTransaction::EditInstance { change, .. } = edit else {
            return false;
        };
        matches!(change, InstanceChange::SetOverrides(_))
    };
    if !kept.iter().any(whole) {
        let mut set = BTreeSet::new();
        for changed in kept.iter_mut().rev().filter_map(changed_overrides) {
            changed.retain(|parameter, _| {
                was.overrides.get(parameter) != is.overrides.get(parameter)
                    && set.insert(*parameter)
            });
        }
        kept.retain_mut(|edit| changed_overrides(edit).is_none_or(|changed| !changed.is_empty()));
    }
    kept.retain_mut(|edit| match edit {
        AssemblyTransaction::EditInstance {
            change: InstanceChange::SetExpression(number, _),
            ..
        } => !stays(*number),
        edit => moved_numbers(edit).is_none_or(|moved| !moved.is_empty()),
    });
    kept
}

/// The numbers `edit` moves a part by, `None` for any other edit.
const fn moved_numbers(edit: &mut AssemblyTransaction) -> Option<&mut MovedNumbers> {
    match edit {
        AssemblyTransaction::EditInstance {
            change: InstanceChange::MoveNumbers(moved),
            ..
        } => Some(moved),
        _ => None,
    }
}

/// The parameters `edit` changes for a part, `None` for any other edit.
const fn changed_overrides(
    edit: &mut AssemblyTransaction,
) -> Option<&mut BTreeMap<Uuid, Option<Expression>>> {
    match edit {
        AssemblyTransaction::EditInstance {
            change: InstanceChange::ChangeOverrides(changed),
            ..
        } => Some(changed),
        _ => None,
    }
}

impl AssemblyDraft {
    /// Puts the draft into the lists as the build sees them: appended when new, replacing its item when edited.
    pub fn splice_into(&self, into: &mut Items) {
        if !self.draft.preview {
            return;
        }
        self.draft.item.splice_into(into);
    }

    /// The edits of a flexible instance, which move joints inside it, also back to where they are
    /// stored, empty for any other item.
    #[must_use]
    pub fn positions(&self) -> &[AssemblyTransaction] {
        match (&self.draft.origin, &self.draft.item) {
            (DraftOrigin::Edit { edits }, DraftItem::Instance(instance))
                if instance.flexible.is_some() =>
            {
                edits
            }
            _ => &[],
        }
    }

    /// The transactions that accept this draft into `assembly` as one entry, `deleted` being the
    /// item it edits where that is no longer in the assembly.
    /// Whether a new joint is solved with all others is up to those in `assembly` now.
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
            DraftItem::Joint(joint) => AssemblyTransaction::AddJoint(Joint {
                together: assembly.solves_together(),
                ..joint.clone()
            }),
            DraftItem::Explosion(explosion) => AssemblyTransaction::AddExplosion(explosion.clone()),
            DraftItem::Pattern(pattern) => AssemblyTransaction::AddPattern(pattern.clone()),
            DraftItem::MotionLink(link) => AssemblyTransaction::AddMotionLink(link.clone()),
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
        let edits = if last == item {
            vec![]
        } else {
            without_changes_back(edits, last, item)
        };
        added.into_iter().chain(edits).collect()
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

    /// Puts `to` in place of parameter `from` in the overrides of a placed part, its undo steps and
    /// its recorded edits.
    pub fn replace_in_overrides(&mut self, from: &str, to: &str) {
        let draft = &mut self.draft;
        draft.item.replace_in_overrides(from, to);
        for checkpoint in draft.history.iter_mut().chain(&mut draft.redo) {
            checkpoint.snapshot.replace_in_overrides(from, to);
            replace_in_override_edits(&mut checkpoint.edits, from, to);
        }
        if let DraftOrigin::Edit { edits } = &mut draft.origin {
            replace_in_override_edits(edits, from, to);
        }
    }

    /// Puts `to` in place of parameter `from` in the item, its undo steps and its recorded edits.
    pub fn replace_parameter(&mut self, from: &str, to: &str, overrides: bool) {
        if overrides {
            self.replace_in_overrides(from, to);
        }
        let draft = &mut self.draft;
        draft.item.replace_parameter(from, to, false);
        let edits = match &mut draft.origin {
            DraftOrigin::New(()) => None,
            DraftOrigin::Edit { edits } => Some(edits),
        };
        let checkpoints = draft.history.iter_mut().chain(&mut draft.redo);
        for edit in checkpoints
            .flat_map(|c| {
                c.snapshot.replace_parameter(from, to, false);
                c.edits.iter_mut()
            })
            .chain(edits.into_iter().flatten())
        {
            let (AssemblyTransaction::EditInstance {
                change: InstanceChange::SetExpression(_, Some(expression)),
                ..
            }
            | AssemblyTransaction::EditJoint {
                change: JointChange::SetExpression(_, Some(expression)),
                ..
            }
            | AssemblyTransaction::EditPattern {
                change: InstancePatternChange::SetExpression(_, Some(expression)),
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
    /// Reverts the draft to its newest checkpoint and forgets the batch.
    DropDraftBatch,
    SetDraftPreview(bool),
    /// Shows a notice in the open draft's dialog until the draft closes, `None` removes it.
    NoteDraft(Option<String>),
    /// The item the open draft edits once it was deleted, `None` when it is back.
    SetDraftDeleted(Option<DraftItem>),
    /// The parameters the open draft read when its tab went to the background or closed.
    SetDraftParameters(Parameters),
    CloseDraft,
    ToggleHidden(Uuid),
    /// Hides what these instances down from the assembly place inside a placed one, or shows it.
    ToggleHiddenInside(Vec<Uuid>),
    /// Shows the items a part drag changes as dragged, empty when the drag ends.
    Drag(Vec<DraftItem>),
    /// Shows the joints an animation plays at these values, empty when it stops.
    Animate(Vec<Joint>),
    /// Shows the parts apart in an exploded view, `None` puts them together.
    Explode(Option<Exploded>),
    /// Puts `to` in place of parameter `from` in the open draft, also in its overrides when `overrides` is set.
    ReplaceParameter {
        from: String,
        to: String,
        overrides: bool,
    },
    /// Puts `to` in place of parameter `from` of the placed part in the overrides of the open draft.
    ReplaceInOverrides {
        from: String,
        to: String,
    },
    /// Gives the open draft's numbers the values their expressions have in these parameters.
    SyncDraft(Vec<Parameter>),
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
            SessionChange::DropDraftBatch => {
                if let Some(draft) = &mut self.draft {
                    draft.draft.drop_batch();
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
            SessionChange::ToggleHiddenInside(path) => {
                if !self.hidden_inside.remove(&path) {
                    self.hidden_inside.insert(path);
                }
            }
            SessionChange::Drag(items) => self.drag = items,
            SessionChange::Animate(joints) => self.animated = joints,
            SessionChange::Explode(exploded) => self.exploded = exploded,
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
            SessionChange::ReplaceInOverrides { from, to } => {
                if let Some(draft) = &mut self.draft {
                    draft.replace_in_overrides(&from, &to);
                }
                if let Some(deleted) = &mut self.draft_deleted {
                    deleted.replace_in_overrides(&from, &to);
                }
            }
            SessionChange::SyncDraft(parameters) => {
                if let Some(draft) = &mut self.draft {
                    draft.draft.item.sync(&Values::new(&parameters));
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
            SessionChange::DropDraftBatch => "Put back in dialog",
            SessionChange::SetDraftPreview(_) => "Toggle preview",
            SessionChange::NoteDraft(_) => "Note in dialog",
            SessionChange::SetDraftDeleted(_) => "Note the deleted item",
            SessionChange::SetDraftParameters(_) => "Note the parameters of the dialog",
            SessionChange::CloseDraft => "Close dialog",
            SessionChange::ToggleHidden(_) | SessionChange::ToggleHiddenInside(_) => {
                "Toggle part visibility"
            }
            SessionChange::Drag(_) => "Drag part",
            SessionChange::Animate(_) => "Animate joints",
            SessionChange::Explode(_) => "Show exploded view",
            SessionChange::ReplaceParameter { .. } | SessionChange::ReplaceInOverrides { .. } => {
                "Replace parameter"
            }
            SessionChange::SyncDraft(_) => "Update dialog",
        }
        .into()
    }
}

fn replace_in_override_edits(edits: &mut [AssemblyTransaction], from: &str, to: &str) {
    for edit in edits {
        if let AssemblyTransaction::EditInstance {
            change: InstanceChange::SetOverrides(set),
            ..
        } = edit
        {
            replace_in_overrides(set, from, to);
        }
        let changed = changed_overrides(edit).into_iter();
        replace_in(changed.flat_map(BTreeMap::values_mut).flatten(), from, to);
    }
}

fn replace_in_overrides(overrides: &mut ParameterOverrides, from: &str, to: &str) {
    replace_in(overrides.values_mut(), from, to);
}

fn replace_in<'a>(texts: impl Iterator<Item = &'a mut Expression>, from: &str, to: &str) {
    for expression in texts {
        expression.text = modeling_module::expression::replace_name(&expression.text, from, to);
    }
}

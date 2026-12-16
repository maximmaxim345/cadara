//! The edited assembly: its instances and joints as built, their names, and
//! committing changes and drafts to it.

use crate::assembly::boundary::KeptDraft;
use crate::assembly::dialogs::Number;
use crate::assembly::joints::SnapField;
use crate::assembly::{AssemblyWorkspace, Cx, ViewCx};
use crate::history::Cancelled;
use workspace::Read;

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use assembly_module::build::BuiltAssembly;
use assembly_module::joint::{Joint, JointChange, JointKind};
use assembly_module::session::{
    AssemblyDraft, AssemblySession, DraftItem, ItemDraft, SessionChange,
};
use assembly_module::user_data::UserChange;
use assembly_module::AssemblyModule;
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{DataId, ProjectView};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

pub const fn kind_label(kind: JointKind) -> &'static str {
    match kind {
        JointKind::Rigid => "Rigid",
        JointKind::Revolute => "Revolute",
        JointKind::Slider => "Slider",
        JointKind::Cylindrical => "Cylindrical",
    }
}

/// The `N` of a joint named `<Kind> N`.
pub fn joint_number(name: &str, kind: JointKind) -> Option<u32> {
    name.strip_prefix(kind_label(kind))?
        .strip_prefix(' ')?
        .parse()
        .ok()
}

impl AssemblyWorkspace {
    pub(crate) fn assembly<'v>(cx: &ViewCx<'v>) -> &'v Assembly {
        cx.view
            .open_data_by_id::<AssemblyModule>(cx.data)
            .expect("the assembly workspace edits assembly data")
            .persistent
    }

    pub(crate) fn session<'v>(cx: &ViewCx<'v>) -> &'v AssemblySession {
        cx.view
            .open_data_by_id::<AssemblyModule>(cx.data)
            .expect("the assembly workspace edits assembly data")
            .session_data
    }

    /// What this user saved of the assembly: camera, sections and hidden instances.
    pub(crate) fn user<'v>(cx: &ViewCx<'v>) -> &'v assembly_module::user_data::AssemblyUserData {
        cx.view
            .open_data_by_id::<AssemblyModule>(cx.data)
            .expect("the assembly workspace edits assembly data")
            .persistent_user
    }

    pub(crate) fn draft<'v>(cx: &ViewCx<'v>) -> Option<&'v AssemblyDraft> {
        Self::session(cx).draft.as_ref()
    }

    /// The drafted joint, `None` while no joint dialog is open.
    pub(crate) fn draft_joint<'v>(cx: &ViewCx<'v>) -> Option<&'v Joint> {
        match &Self::draft(cx)?.draft.item {
            DraftItem::Joint(joint) => Some(joint),
            DraftItem::Instance(_) => None,
        }
    }

    /// The drafted instance, `None` while no Insert or Move dialog is open.
    pub(crate) fn draft_instance<'v>(cx: &ViewCx<'v>) -> Option<&'v Instance> {
        match &Self::draft(cx)?.draft.item {
            DraftItem::Instance(instance) => Some(instance),
            DraftItem::Joint(_) => None,
        }
    }

    /// The instances as the view shows them, the drafted one in its place.
    pub(crate) fn instances(cx: &ViewCx<'_>) -> Vec<Instance> {
        let mut instances = Self::assembly(cx).instances().to_vec();
        let mut joints = Vec::new();
        if let Some(draft) = Self::draft(cx) {
            draft.splice_into(&mut instances, &mut joints);
        }
        instances
    }

    /// The joints as the view shows them, the drafted one in its place.
    pub(crate) fn joints(cx: &ViewCx<'_>) -> Vec<Joint> {
        let mut joints = Self::assembly(cx).joints().to_vec();
        let mut instances = Vec::new();
        if let Some(draft) = Self::draft(cx) {
            draft.splice_into(&mut instances, &mut joints);
        }
        joints
    }

    /// The assembly as this session shows it, with its errors and which parts its joints moved.
    pub(crate) fn built(&self, cx: &ViewCx<'_>) -> Option<Arc<BuiltAssembly>> {
        match self.cache.shown_ready(cx.view, self.data)? {
            model_cache::Shown::Assembly(built) => Some(built),
            model_cache::Shown::Part(_) => None,
        }
    }

    /// The name of `source`: its document's, or the inline part's.
    pub(crate) fn source_name(cx: &ViewCx<'_>, source: DataId) -> String {
        source_name(cx.view, source)
    }

    /// The name an instance shows: its own, else its source's, numbered when placed several times.
    pub(crate) fn instance_name(cx: &ViewCx<'_>, id: Uuid) -> String {
        instance_name(cx.view, &Self::instances(cx), id)
    }

    /// `<Kind> N`, numbered past every joint already named `<Kind> N`.
    pub(crate) fn next_joint_name(cx: &ViewCx<'_>, kind: JointKind) -> String {
        let label = kind_label(kind);
        let last = Self::assembly(cx)
            .joints()
            .iter()
            .filter_map(|j| joint_number(&j.name, kind))
            .max()
            .unwrap_or(0);
        format!("{label} {}", last + 1)
    }

    /// Commits one batch of recorded changes and refreshes the project view.
    pub(crate) fn commit(
        cx: &mut Cx<'_>,
        record: impl FnOnce(&project::DataView<AssemblyModule>, &mut project::ChangeBuilder),
    ) {
        let data = cx
            .view
            .open_data_by_id::<AssemblyModule>(cx.data)
            .expect("the assembly workspace edits assembly data");
        let mut cb = project::ChangeBuilder::from(&data);
        record(&data, &mut cb);
        cx.commit(cb);
    }

    pub(crate) fn commit_tx(cx: &mut Cx<'_>, tx: AssemblyTransaction) {
        Self::commit(cx, |data, cb| data.apply_persistent(tx, cb));
    }

    /// Keeps the names of the assembly's parts and joints for the Undo tip once they are deleted.
    pub(crate) fn remember_names(cx: &mut Cx<'_>) {
        let read = cx.read();
        let assembly = Self::assembly(&read);
        let names: Vec<(Uuid, String)> = assembly
            .instances()
            .iter()
            .map(|i| (i.id, instance_name(read.view, assembly.instances(), i.id)))
            .chain(assembly.joints().iter().map(|j| (j.id, j.name.clone())))
            .chain(
                assembly
                    .parts()
                    .iter()
                    .map(|p| (p.data.uuid(), p.name.clone())),
            )
            .collect();
        cx.shared.deleted_names.extend(names);
    }

    /// Deletes a part or joint with `tx`, keeping its name for the Undo tip.
    pub(crate) fn commit_delete(cx: &mut Cx<'_>, tx: AssemblyTransaction) {
        Self::remember_names(cx);
        Self::commit_tx(cx, tx);
    }

    pub(crate) fn commit_session(cx: &mut Cx<'_>, change: SessionChange) {
        Self::commit(cx, |data, cb| data.apply_session(change, cb));
    }

    /// Shows or hides an instance, saving the choice for this user outside undo, like the camera.
    pub(crate) fn toggle_hidden(cx: &mut Cx<'_>, id: Uuid) {
        let hidden = !Self::session(&cx.read()).hidden.contains(&id);
        let data = cx
            .view
            .open_data_by_id::<AssemblyModule>(cx.data)
            .expect("the assembly workspace edits assembly data");
        let mut cb = project::ChangeBuilder::from(&data);
        data.apply_session(SessionChange::ToggleHidden(id), &mut cb);
        data.apply_persistent_user(UserChange::SetHidden(id, hidden), &mut cb);
        cx.commit_user_state(cb);
    }

    /// Hides the instances this user hid when the assembly was last open.
    pub(crate) fn restore_hidden(cx: &mut Cx<'_>) {
        let read = cx.read();
        let hidden = &Self::session(&read).hidden;
        let assembly = Self::assembly(&read);
        let changes: Vec<SessionChange> = Self::user(&read)
            .hidden
            .iter()
            .filter(|id| assembly.instance(**id).is_some() && !hidden.contains(id))
            .map(|id| SessionChange::ToggleHidden(*id))
            .collect();
        if !changes.is_empty() {
            Self::commit(cx, |data, cb| {
                for change in changes {
                    data.apply_session(change, cb);
                }
            });
        }
    }

    /// Opens a dialog on `item`, a new one or an edit of the committed item with its id.
    pub(crate) fn open_draft(
        &mut self,
        cx: &mut Cx<'_>,
        item: DraftItem,
        new: bool,
        parameters_only: bool,
    ) {
        self.cancelled = None;
        self.reopened = None;
        self.close_dialog_state(cx);
        self.export = None;
        crate::box_select::end_box_next(cx.viewport);
        Self::select_instance(&cx.read(), None);
        let origin = if new {
            assembly_module::session::DraftOrigin::New(())
        } else {
            assembly_module::session::DraftOrigin::Edit { edits: Vec::new() }
        };
        Self::commit_session(
            cx,
            SessionChange::OpenDraft(AssemblyDraft {
                draft: ItemDraft {
                    item,
                    origin,
                    preview: true,
                    history: Vec::new(),
                    redo: Vec::new(),
                },
                parameters_only,
            }),
        );
    }

    /// Edits the draft, starting a new undo step unless `batch` continues the newest one.
    pub(crate) fn edit_draft(
        &mut self,
        cx: &mut Cx<'_>,
        batch: Option<crate::assembly::dialogs::Batch>,
        edits: Vec<AssemblyTransaction>,
    ) {
        if Self::draft(&cx.read()).is_none() || edits.is_empty() {
            return;
        }
        let continues = batch.is_some() && batch == self.batch;
        self.batch = batch;
        Self::commit(cx, |data, cb| {
            if !continues {
                data.apply_session(SessionChange::CheckpointDraft, cb);
            }
            for edit in edits {
                data.apply_session(SessionChange::EditDraft(edit), cb);
            }
        });
        self.end_preview_hold(cx);
    }

    /// The model the viewport drew last.
    pub(crate) fn shown_model(
        cx: &ViewCx<'_>,
    ) -> Option<Arc<modeling_module::persistent_data::BuiltModel>> {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| s.view.model.as_ref().map(|m| m.0.clone()))
    }

    /// Whether the draft's preview crashed the app and stays off until the draft changes.
    pub(crate) fn preview_held(cx: &ViewCx<'_>) -> bool {
        cx.shared.preview_guards.is_held(cx.path, cx.data)
    }

    /// Guards the preview of the shown draft until a build of it is drawn.
    pub(crate) fn arm_preview_guard(cx: &mut Cx<'_>) {
        let shown = Self::shown_model(&cx.read());
        cx.shared
            .preview_guards
            .arm(cx.path, cx.data, shown.as_ref());
    }

    /// Ends the guard of the shown draft once the viewport drew a build newer than when it was armed.
    pub(crate) fn sync_preview_guard(cx: &mut Cx<'_>) {
        if cx.loading {
            return;
        }
        let shown = Self::shown_model(&cx.read());
        // A previewed draft is in every build since its guard was armed.
        cx.shared
            .preview_guards
            .drawn(cx.path, cx.data, shown.as_ref(), false);
    }

    /// Ends the hold of a draft whose preview crashed the app, once it changed, and shows its preview again.
    fn end_preview_hold(&self, cx: &mut Cx<'_>) {
        let shown = Self::shown_model(&cx.read());
        if !cx
            .shared
            .preview_guards
            .release(cx.path, cx.data, shown.as_ref())
        {
            return;
        }
        let notice = Self::session(&cx.read()).draft_notice.clone();
        let kept = crate::ui::recovery::notice_without_hold(notice.as_deref());
        Self::commit(cx, |data, cb| {
            if kept != notice {
                data.apply_session(SessionChange::NoteDraft(kept), cb);
            }
            if self.field.is_none() {
                data.apply_session(SessionChange::SetDraftPreview(true), cb);
            }
        });
    }

    /// Why the draft can't be accepted yet, `None` when Accept works.
    pub(crate) fn accept_blocker(&self, cx: &ViewCx<'_>) -> Option<String> {
        if self.has_invalid_number(cx) || self.has_invalid_override(cx) {
            return Some(String::new());
        }
        match &Self::draft(cx)?.draft.item {
            DraftItem::Instance(_) => None,
            DraftItem::Joint(joint) => self.joint_blocker(cx, joint),
        }
    }

    /// Commits the draft as one undo step and closes its dialog.
    pub(crate) fn accept_draft(&mut self, cx: &mut Cx<'_>) {
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        if self.accept_blocker(&cx.read()).is_some() {
            return;
        }
        let transactions = draft.accept(Self::assembly(&cx.read()));
        let id = draft.draft.item.id();
        self.close_dialog_state(cx);
        cx.shared.preview_guards.forget(cx.path, cx.data);
        Self::commit(cx, |data, cb| {
            for tx in transactions {
                data.apply_persistent(tx, cb);
            }
            data.apply_session(SessionChange::CloseDraft, cb);
        });
        if matches!(draft.draft.item, DraftItem::Instance(_)) {
            Self::select_instance(&cx.read(), Some(id));
        }
    }

    /// Closes the dialog, leaving the assembly as it was.
    pub(crate) fn cancel_draft(&mut self, cx: &mut Cx<'_>) {
        if Self::draft(&cx.read()).is_none() {
            return;
        }
        self.close_dialog_state(cx);
        cx.shared.preview_guards.forget(cx.path, cx.data);
        Self::commit_session(cx, SessionChange::CloseDraft);
    }

    /// Closes the dialog like [`Self::cancel_draft`], keeping its draft for Undo.
    pub(crate) fn cancel_keeping(&mut self, cx: &mut Cx<'_>) {
        self.cancelled = self.keep_cancelled(&cx.read());
        self.cancel_draft(cx);
    }

    /// The open draft as Undo after Cancel opens it again, when Cancel keeps it.
    fn keep_cancelled(
        &self,
        cx: &ViewCx<'_>,
    ) -> Option<Cancelled<KeptDraft, BTreeMap<Number, String>>> {
        let data = cx.view.open_data_by_id::<AssemblyModule>(cx.data)?;
        let kept = KeptDraft::of(&data)
            .filter(|kept| kept.draft.kept_on_cancel(self.reopened.as_ref()))?;
        Some(Cancelled::new(cx.project, kept, self.numbers.clone()))
    }

    /// The draft Cancel closed, while Undo opens it again.
    pub(crate) fn reopenable(&self, cx: &ViewCx<'_>) -> Option<&AssemblyDraft> {
        let cancelled = self.cancelled.as_ref()?;
        let moved_on = Self::draft(cx).is_some()
            || self.analysis.armed()
            || self.picker.is_some()
            || self.export.is_some();
        (!moved_on && cancelled.holds(cx.project)).then_some(&cancelled.draft.draft)
    }

    /// Opens the draft Cancel closed again, naming it for a notice.
    fn reopen_cancelled(&mut self, cx: &mut Cx<'_>) -> Option<String> {
        self.reopenable(&cx.read())?;
        let Cancelled {
            draft: kept,
            numbers,
            ..
        } = self.cancelled.take()?;
        let name = draft_name(cx.view, &kept.draft);
        Self::commit(cx, |data, cb| kept.reopen(data, false, cb));
        self.reopened = Self::draft(&cx.read()).cloned();
        self.numbers = numbers;
        let empty = Self::draft_joint(&cx.read()).and_then(|joint| {
            [SnapField::First, SnapField::Second]
                .into_iter()
                .find(|field| field.snap(joint).is_none())
        });
        if let Some(field) = empty {
            self.activate_field(&cx.read(), field);
        }
        Some(crate::history::reached_notice(
            true,
            &crate::history::cancelling(&name),
        ))
    }

    /// Forgets the dialog's typed numbers and stops its pick field.
    pub(crate) fn close_dialog_state(&mut self, cx: &Cx<'_>) {
        self.numbers.clear();
        self.number_target = None;
        self.focused_number = None;
        self.typed_number = None;
        self.offset_box = None;
        self.typed_overrides.clear();
        self.batch = None;
        self.axis_chosen = false;
        self.deactivate_field(&cx.read());
    }

    /// Undo or redo of the open draft, else of the assembly's history, naming what changed.
    pub(crate) fn undo_redo(&mut self, cx: &mut Cx<'_>, redo: bool) -> Option<String> {
        if let Some(before) = Self::draft(&cx.read()).cloned() {
            Self::commit_session(
                cx,
                if redo {
                    SessionChange::RedoDraft
                } else {
                    SessionChange::UndoDraft
                },
            );
            self.numbers.clear();
            self.offset_box = None;
            self.typed_overrides.clear();
            self.batch = None;
            self.end_preview_hold(cx);
            if let Some(field) = self.field {
                self.activate_field(&cx.read(), field);
            }
            let after = Self::draft(&cx.read())?;
            let name = draft_name(cx.view, after);
            return (*after != before).then(|| crate::history::draft_notice(!redo, &name));
        }
        if !redo {
            if let Some(notice) = self.reopen_cancelled(cx) {
                return Some(notice);
            }
        }
        let before = Self::assembly(&cx.read()).clone();
        let view_before = cx.view.clone();
        let placed = self.built(&cx.read()).map(|built| {
            built
                .model
                .occurrences
                .iter()
                .map(|o| (o.id, o.placement))
                .collect()
        });
        cx.step_history(redo);
        let after = Self::assembly(&cx.read());
        if *after != before {
            self.history_fit = placed;
            let brings_parts = self.history_fit.is_some() && !after.instances().is_empty();
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.inbox.body_from_history = brings_parts;
                });
        }
        let instances = |view: &ProjectView, assembly: &Assembly| -> Vec<_> {
            let all = assembly.instances();
            all.iter()
                .map(|i| (i.id, instance_name(view, all, i.id), i.clone()))
                .collect()
        };
        let joints = |assembly: &Assembly| -> Vec<_> {
            assembly
                .joints()
                .iter()
                .map(|j| (j.id, j.name.clone(), j.clone()))
                .collect()
        };
        let undo = !redo;
        crate::history::change_notice(
            undo,
            &instances(&view_before, &before),
            &instances(cx.view, after),
        )
        .or_else(|| crate::history::change_notice(undo, &joints(&before), &joints(after)))
        .or_else(|| crate::history::rename_notice(undo, &view_before, cx.view, cx.data))
        .or_else(|| (*after != before).then(|| crate::history::last_change_notice(undo)))
    }

    /// The part, joint or change Undo, or Redo for `redo`, would reach, as its tip names it.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn history_name(cx: &ViewCx<'_>, redo: bool) -> Option<String> {
        use AssemblyTransaction as T;
        let changes = cx.project.history_changes_in(cx.data, redo);
        let assembly = Self::assembly(cx);
        let instances = assembly.instances();
        let transactions: Vec<&T> = changes
            .iter()
            .filter_map(|c| c.transaction::<AssemblyModule>())
            .filter(|(data, _)| *data == cx.data)
            .map(|(_, transaction)| transaction)
            .collect();
        let deleted = |id: Uuid, fallback: &str| {
            cx.shared
                .deleted_names
                .get(&id)
                .map_or_else(|| fallback.into(), Clone::clone)
        };
        let part = |id: Uuid| {
            assembly.instance(id).map_or_else(
                || deleted(id, "a part"),
                |_| instance_name(cx.view, instances, id),
            )
        };
        let joint = |id: Uuid| {
            assembly
                .joint(id)
                .map_or_else(|| deleted(id, "a joint"), |j| j.name.clone())
        };
        let moved_out = |data: DataId| {
            changes.iter().any(
                |c| matches!(c, project::Change::CreateDocument { primary, .. } if *primary == data),
            )
        };
        let named =
            |found: &dyn Fn(&T) -> Option<String>| transactions.iter().find_map(|t| found(t));
        named(&|t| match t {
            T::EditInstance {
                change: InstanceChange::Rename(name),
                ..
            }
            | T::EditJoint {
                change: JointChange::Rename(name),
                ..
            }
            | T::RenameInlinePart { name, .. } => Some(crate::history::renaming(name)),
            _ => None,
        })
        .or_else(|| {
            named(&|t| match t {
                T::AddInlinePart(added) => Some(added.name.clone()),
                T::RemoveInlinePart(data) if moved_out(*data) => Some(format!(
                    "moving {} to its own document",
                    source_name(cx.view, *data)
                )),
                T::RemoveInlinePart(data) => Some(crate::history::deleting(
                    &assembly
                        .parts()
                        .iter()
                        .find(|p| p.data == *data)
                        .map_or_else(|| deleted(data.uuid(), "a part"), |p| p.name.clone()),
                )),
                _ => None,
            })
        })
        .or_else(|| {
            named(&|t| match t {
                T::AddInstance(instance) => Some(format!(
                    "inserting {}",
                    instance_name(cx.view, std::slice::from_ref(instance), instance.id)
                )),
                T::RemoveInstance(id) => Some(crate::history::deleting(&part(*id))),
                _ => None,
            })
        })
        .or_else(|| {
            named(&|t| match t {
                T::AddJoint(added) => Some(added.name.clone()),
                T::RemoveJoint(id) => Some(crate::history::deleting(&joint(*id))),
                _ => None,
            })
        })
        .or_else(|| {
            named(&|t| match t {
                T::EditInstance {
                    id,
                    change: InstanceChange::SetGrounded(grounded),
                } => Some(format!(
                    "{} {}",
                    if *grounded {
                        "grounding"
                    } else {
                        "ungrounding"
                    },
                    part(*id)
                )),
                _ => None,
            })
        })
        .or_else(|| {
            named(&|t| match t {
                T::EditInstance {
                    id,
                    change: InstanceChange::SetPlacement(_),
                } => Some(crate::history::moving(&part(*id))),
                _ => None,
            })
        })
        .or_else(|| {
            let id = transactions.iter().find_map(|t| match t {
                T::EditJoint { id, .. } => Some(*id),
                _ => None,
            })?;
            let edits: Vec<&JointChange> = transactions
                .iter()
                .filter_map(|t| match t {
                    T::EditJoint { id: edited, change } if *edited == id => Some(change),
                    _ => None,
                })
                .filter(|c| !matches!(c, JointChange::SetExpression(..)))
                .collect();
            let turns = edits.iter().any(|c| matches!(c, JointChange::SetAngle(_)));
            let slides = edits.iter().any(|c| matches!(c, JointChange::SetOffset(_)));
            let only_motion = edits
                .iter()
                .all(|c| matches!(c, JointChange::SetAngle(_) | JointChange::SetOffset(_)));
            let verb = match (only_motion, turns, slides) {
                (true, true, false) => "turning",
                (true, false, true) => "sliding",
                (true, true, true) => "turning and sliding",
                _ => "editing",
            };
            Some(format!("{verb} {}", joint(id)))
        })
        .or_else(|| {
            transactions.first().map(|t| {
                crate::history::change_name(&<Assembly as module::DataSection>::undo_history_name(
                    t,
                ))
            })
        })
        .or_else(|| crate::history::rename_name(changes, cx.data))
    }
}

/// The name of `source`: its document's, or the inline part's.
pub fn source_name(view: &ProjectView, source: DataId) -> String {
    let Some(document) = view.owner_of(source).and_then(|d| view.open_document(d)) else {
        return "Missing part".into();
    };
    crate::assembly::inline_host(view, source)
        .map_or_else(|| document.name().into_owned(), |(_, name)| name)
}

/// The name the instance `id` of `instances` shows: its own, else its
/// source's, numbered past the source's first placement.
pub fn instance_name(view: &ProjectView, instances: &[Instance], id: Uuid) -> String {
    let Some(instance) = instances.iter().find(|i| i.id == id) else {
        return "Missing part".into();
    };
    if !instance.name.is_empty() {
        return instance.name.clone();
    }
    let name = source_name(view, instance.source);
    match instance.number {
        0 | 1 => name,
        n if name.ends_with(|c: char| c.is_ascii_digit()) => format!("{name} ({n})"),
        n => format!("{name} {n}"),
    }
}

/// `a`, `a and b`, `a, b and c`.
pub fn and_list(names: &[String]) -> String {
    match names {
        [rest @ .., last] if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.join(""),
    }
}

/// The confirm before the inline part `part` of `assembly` goes, naming the instances and joints that go with it.
pub fn delete_part_question(view: &ProjectView, assembly: DataId, part: DataId) -> String {
    let name = crate::assembly::inline_host(view, part).map_or_else(String::new, |(_, n)| n);
    let Some(host) = view.open_data_by_id::<AssemblyModule>(assembly) else {
        return format!("Delete {name}?");
    };
    let instances = host.persistent.instances();
    let placed: Vec<Uuid> = instances
        .iter()
        .filter(|i| i.source == part)
        .map(|i| i.id)
        .collect();
    let going: Vec<String> = placed
        .iter()
        .map(|id| instance_name(view, instances, *id))
        .chain(
            host.persistent
                .joints()
                .iter()
                .filter(|j| placed.iter().any(|id| j.uses(*id)))
                .map(|j| j.name.clone()),
        )
        .collect();
    if going.is_empty() {
        format!("Delete {name}?")
    } else {
        let verb = if going.len() == 1 { "goes" } else { "go" };
        format!("Delete {name}? {} {verb} with it.", and_list(&going))
    }
}

/// The name the user sees for the item `draft` adds or edits.
pub fn draft_name(view: &ProjectView, draft: &AssemblyDraft) -> String {
    match &draft.draft.item {
        DraftItem::Joint(joint) => joint.name.clone(),
        DraftItem::Instance(instance) => {
            instance_name(view, std::slice::from_ref(instance), instance.id)
        }
    }
}

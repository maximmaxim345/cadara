//! The edited assembly: its instances and joints as built, their names, and
//! committing changes and drafts to it.

use crate::boundary::KeptDraft;
use crate::dialogs::Number;
use crate::joints::SnapField;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;
use workspace_kit::documents::{instance_name, source_name};
use workspace_kit::history::Cancelled;

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use assembly_module::build::BuiltAssembly;
use assembly_module::joint::{Joint, JointChange};
use assembly_module::motion_link::{MotionLink, MotionLinkChange};
use assembly_module::session::{AssemblyDraft, AssemblySession, DraftItem, Items, SessionChange};
use assembly_module::tool::joint::JointDialog;
use assembly_module::tool::ItemTool;
use assembly_module::user_data::UserChange;
use assembly_module::AssemblyModule;
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{DataId, ProjectView};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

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
            DraftItem::Instance(_) | DraftItem::MotionLink(_) => None,
        }
    }

    /// The drafted motion link, `None` while no Motion link dialog is open.
    pub(crate) fn draft_link<'v>(cx: &ViewCx<'v>) -> Option<&'v MotionLink> {
        match &Self::draft(cx)?.draft.item {
            DraftItem::MotionLink(link) => Some(link),
            DraftItem::Instance(_) | DraftItem::Joint(_) => None,
        }
    }

    /// The drafted instance, `None` while no Insert or Move dialog is open.
    pub(crate) fn draft_instance<'v>(cx: &ViewCx<'v>) -> Option<&'v Instance> {
        match &Self::draft(cx)?.draft.item {
            DraftItem::Instance(instance) => Some(instance),
            DraftItem::Joint(_) | DraftItem::MotionLink(_) => None,
        }
    }

    /// The instances as the view shows them, the drafted one in its place.
    pub(crate) fn instances(cx: &ViewCx<'_>) -> Vec<Instance> {
        Self::items(cx).instances
    }

    /// The joints as the view shows them, the drafted one in its place.
    pub(crate) fn joints(cx: &ViewCx<'_>) -> Vec<Joint> {
        Self::items(cx).joints
    }

    /// The motion links as the view shows them, the drafted one in its place.
    pub(crate) fn motion_links(cx: &ViewCx<'_>) -> Vec<MotionLink> {
        Self::items(cx).motion_links
    }

    fn items(cx: &ViewCx<'_>) -> Items {
        let mut items = Items::of(Self::assembly(cx));
        if let Some(draft) = Self::draft(cx) {
            draft.splice_into(&mut items);
        }
        items
    }

    /// The assembly as this session shows it, with its errors and which parts its joints moved.
    pub(crate) fn built(&self, cx: &ViewCx<'_>) -> Option<Arc<BuiltAssembly>> {
        self.cache.shown_ready(cx.view, self.data)?.output()
    }

    /// The name of `source`: its document's, or the inline part's.
    pub(crate) fn source_name(cx: &ViewCx<'_>, source: DataId) -> String {
        source_name(cx.view, source)
    }

    /// The name an instance shows: its own, else its source's, numbered when placed several times.
    pub(crate) fn instance_name(cx: &ViewCx<'_>, id: Uuid) -> String {
        instance_name(cx.view, &Self::instances(cx), id)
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

    pub(crate) fn tool<'v>(cx: &ViewCx<'v>) -> ItemTool<'v> {
        ItemTool::new(Self::assembly(cx), Self::session(cx))
    }

    /// Commits what the dialog's tool writes as one change batch.
    pub(crate) fn commit_writes(cx: &mut Cx<'_>, writes: assembly_module::tool::Writes) {
        if !writes.is_empty() {
            Self::commit(cx, |data, cb| {
                assembly_module::tool::record(writes, data, cb);
            });
        }
    }

    pub(crate) fn commit_tx(cx: &mut Cx<'_>, tx: AssemblyTransaction) {
        Self::commit(cx, |data, cb| data.apply_persistent(tx, cb));
    }

    /// Keeps the names of the assembly's parts, joints and motion links for the Undo tip once they are deleted.
    pub(crate) fn remember_names(cx: &mut Cx<'_>) {
        let read = cx.read();
        let assembly = Self::assembly(&read);
        let names: Vec<(Uuid, String)> = assembly
            .instances()
            .iter()
            .map(|i| (i.id, instance_name(read.view, assembly.instances(), i.id)))
            .chain(assembly.joints().iter().map(|j| (j.id, j.name.clone())))
            .chain((assembly.motion_links().iter()).map(|l| (l.id, l.name.clone())))
            .chain(
                assembly
                    .parts()
                    .iter()
                    .map(|p| (p.data.uuid(), p.name.clone())),
            )
            .collect();
        cx.shared.deleted_names.extend(names);
    }

    /// Deletes a part, joint or motion link with `tx`, keeping its name for the Undo tip.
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
        // History refuses its messages first, this catches what the view starts.
        if cx.refuses(false) {
            return;
        }
        self.cancelled = None;
        self.reopened = None;
        self.close_dialog_state(cx);
        self.export = None;
        workspace_kit::box_select::end_box_next(cx.viewport);
        Self::select_instance(&cx.read(), None);
        Self::commit_writes(cx, ItemTool::open(item, new, parameters_only));
    }

    /// Edits the draft, starting a new undo step unless `batch` continues the newest one.
    pub(crate) fn edit_draft(
        &mut self,
        cx: &mut Cx<'_>,
        batch: Option<crate::dialogs::Batch>,
        edits: Vec<AssemblyTransaction>,
    ) {
        if Self::draft(&cx.read()).is_none() || edits.is_empty() {
            return;
        }
        let read = cx.read();
        let built = self.built(&read);
        let writes = Self::tool(&read).edit(&mut self.batch, batch, edits, built.as_deref());
        Self::commit_writes(cx, writes);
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
        let kept = workspace_kit::ui::recovery::notice_without_hold(notice.as_deref());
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
        if self.has_invalid_number(cx)
            || self.has_invalid_override(cx)
            || self.has_invalid_position(cx)
        {
            return Some(String::new());
        }
        match &Self::draft(cx)?.draft.item {
            DraftItem::Instance(_) => None,
            DraftItem::Joint(_) => self.joint_blocker(cx),
            DraftItem::MotionLink(_) => self.link_blocker(cx),
        }
    }

    /// The build of the assembly as it is now, `None` while it is not built yet. Stops an
    /// animation, whose parts do not stand where their joints hold them.
    pub(crate) fn standing(&mut self, cx: &mut Cx<'_>) -> Option<Arc<BuiltAssembly>> {
        self.stop_animation(cx);
        let landed = self.cache.shown_landed(cx.view, self.data);
        self.built(&cx.read()).filter(|_| landed)
    }

    /// Commits the draft as one undo step and closes its dialog.
    pub(crate) fn accept_draft(&mut self, cx: &mut Cx<'_>) {
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        if self.accept_blocker(&cx.read()).is_some() {
            return;
        }
        let built = self.standing(cx);
        let writes = Self::tool(&cx.read()).accept(built.as_deref());
        let id = draft.draft.item.id();
        self.close_dialog_state(cx);
        cx.shared.preview_guards.forget(cx.path, cx.data);
        Self::commit_writes(cx, writes);
        if matches!(draft.draft.item, DraftItem::Instance(_)) {
            Self::select_instance(&cx.read(), Some(id));
        }
    }

    /// Closes the dialog, leaving the assembly as it was.
    pub(crate) fn cancel_draft(&mut self, cx: &mut Cx<'_>) {
        if Self::draft(&cx.read()).is_none() {
            return;
        }
        let writes = Self::tool(&cx.read()).cancel();
        self.close_dialog_state(cx);
        cx.shared.preview_guards.forget(cx.path, cx.data);
        Self::commit_writes(cx, writes);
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
        let empty = [SnapField::First, SnapField::Second]
            .into_iter()
            .find(|field| {
                let read = cx.read();
                let snap = Self::draft_joint(&read).is_some_and(|j| field.snap(j).is_none());
                snap || Self::draft_link(&read)
                    .is_some_and(|l| l.motion.sides[field.index()].is_none())
            });
        if let Some(field) = empty {
            self.activate_field(&cx.read(), field);
        }
        Some(workspace_kit::history::reached_notice(
            true,
            &workspace_kit::history::cancelling(&name),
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
        self.typed_override = None;
        self.typed_positions.clear();
        self.typed_position = None;
        self.batch.end();
        self.joint_dialog = JointDialog::default();
        self.deactivate_field(&cx.read());
    }

    /// Undo or redo of the open draft, else of the assembly's history, naming what changed.
    pub(crate) fn undo_redo(&mut self, cx: &mut Cx<'_>, redo: bool) -> Option<String> {
        if let Some(before) = Self::draft(&cx.read()).cloned() {
            Self::commit_writes(cx, ItemTool::undo(&mut self.batch, redo));
            self.numbers.clear();
            self.offset_box = None;
            self.typed_overrides.clear();
            self.typed_positions.clear();
            self.end_preview_hold(cx);
            if let Some(field) = self.field {
                self.activate_field(&cx.read(), field);
            }
            let after = Self::draft(&cx.read())?;
            let name = draft_name(cx.view, after);
            return (*after != before).then(|| workspace_kit::history::draft_notice(!redo, &name));
        }
        if !redo {
            if let Some(notice) = self.reopen_cancelled(cx) {
                return Some(notice);
            }
        }
        let before = Self::assembly(&cx.read()).clone();
        let view_before = cx.view.clone();
        let reached = Self::history_name(&cx.read(), redo);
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
        let links = |assembly: &Assembly| -> Vec<_> {
            let links = assembly.motion_links().iter();
            links.map(|l| (l.id, l.name.clone(), l.clone())).collect()
        };
        let undo = !redo;
        let parts = || {
            workspace_kit::history::change_notice(
                undo,
                &instances(&view_before, &before),
                &instances(cx.view, after),
            )
        };
        let joints =
            || workspace_kit::history::change_notice(undo, &joints(&before), &joints(after));
        let links = || workspace_kit::history::change_notice(undo, &links(&before), &links(after));
        // A new or edited joint also stores where it puts the parts, and a motion link where it
        // puts both, so they name the change first only when one came or went.
        let part_ids = |assembly: &Assembly| -> Vec<Uuid> {
            assembly.instances().iter().map(|i| i.id).collect()
        };
        let joint_ids =
            |assembly: &Assembly| -> Vec<Uuid> { assembly.joints().iter().map(|j| j.id).collect() };
        let notice = if part_ids(&before) != part_ids(after) {
            parts()
        } else if joint_ids(&before) == joint_ids(after) {
            links().or_else(joints).or_else(parts)
        } else {
            joints()
        };
        notice
            .or_else(|| workspace_kit::history::rename_notice(undo, &view_before, cx.view, cx.data))
            .or_else(|| {
                reached
                    .filter(|_| after.parameters() != before.parameters())
                    .map(|name| workspace_kit::history::reached_notice(undo, &name))
            })
            .or_else(|| {
                (*after != before).then(|| workspace_kit::history::last_change_notice(undo))
            })
    }

    /// The part, joint or change Undo, or Redo for `redo`, would reach, as its tip names it.
    pub(crate) fn history_name(cx: &ViewCx<'_>, redo: bool) -> Option<String> {
        Self::changes_name(cx, cx.project.history_changes_in(cx.data, redo))
    }

    /// What `changes` did to the assembly, as the tip of Undo names it.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn changes_name(cx: &ViewCx<'_>, changes: &[project::Change]) -> Option<String> {
        use AssemblyTransaction as T;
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
        let link = |id: Uuid| {
            assembly
                .motion_link(id)
                .map_or_else(|| deleted(id, "a motion link"), |l| l.name.clone())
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
            | T::EditMotionLink {
                change: MotionLinkChange::Rename(name),
                ..
            }
            | T::RenameInlinePart { name, .. } => Some(workspace_kit::history::renaming(name)),
            _ => None,
        })
        .or_else(|| {
            named(&|t| match t {
                T::AddInlinePart(added) => Some(added.name.clone()),
                T::RemoveInlinePart(data) if moved_out(*data) => Some(format!(
                    "moving {} to its own document",
                    source_name(cx.view, *data)
                )),
                T::RemoveInlinePart(data) => Some(workspace_kit::history::deleting(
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
                T::RemoveInstance(id) => Some(workspace_kit::history::deleting(&part(*id))),
                _ => None,
            })
        })
        .or_else(|| {
            named(&|t| match t {
                T::AddJoint(added) => Some(added.name.clone()),
                T::RemoveJoint(id) => Some(workspace_kit::history::deleting(&joint(*id))),
                _ => None,
            })
        })
        .or_else(|| {
            named(&|t| match t {
                T::AddMotionLink(added) => Some(added.name.clone()),
                T::EditMotionLink { id, .. } => Some(format!("editing {}", link(*id))),
                T::RemoveMotionLink(id) => Some(workspace_kit::history::deleting(&link(*id))),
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
                T::EditJoint {
                    change: JointChange::SetTogether(_),
                    ..
                } => Some("solving joints together".into()),
                _ => None,
            })
        })
        .or_else(|| {
            named(&|t| match t {
                T::EditInstance {
                    id,
                    change: InstanceChange::SetFlexible(flexible),
                } => Some(format!(
                    "making {} {}",
                    part(*id),
                    if *flexible { "flexible" } else { "rigid" }
                )),
                _ => None,
            })
        })
        .or_else(|| {
            // A joint of this assembly moves those inside with it.
            let own = |t: &&&T| matches!(t, T::EditJoint { .. });
            let moved = (transactions.iter().take_while(|t| !own(t))).filter_map(|t| match t {
                T::EditInstance {
                    id,
                    change: InstanceChange::SetPosition(to),
                } => Some((*id, to)),
                _ => None,
            });
            let (id, _) = moved.clone().next()?;
            let (set, reset): (Vec<_>, Vec<_>) =
                moved.map(|(_, to)| to).partition(|to| to.value.is_some());
            // The rest of a loop may stand elsewhere once one of its joints is back.
            let one = (reset.first()).filter(|first| {
                (reset.iter()).all(|to| (&to.path, to.joint) == (&first.path, first.joint))
            });
            if one.is_none() && !set.is_empty() {
                return Some(format!("moving parts of {}", part(id)));
            }
            let reset = one
                .and_then(|to| Self::joint_inside(cx, assembly.instance(id)?, &to.path, to.joint))
                .unwrap_or_else(|| "joints".into());
            Some(format!("resetting {reset} of {}", part(id)))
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
            named(&|t| match t {
                T::EditInstance {
                    id,
                    change: InstanceChange::SetPlacement(_),
                } => Some(workspace_kit::history::moving(&part(*id))),
                _ => None,
            })
        })
        .or_else(|| {
            named(&|t| match t {
                T::SetParameter(parameter) => {
                    let uses = workspace_kit::documents::parameter_units(
                        cx.view,
                        assembly,
                        &parameter.name,
                    );
                    let row = workspace_kit::parameters::Row::new(
                        parameter,
                        assembly.parameters(),
                        &uses,
                        crate::dialogs::UNITS,
                    );
                    Some(workspace_kit::history::setting(
                        &parameter.name,
                        &row.expression,
                    ))
                }
                T::RenameParameter { to, .. } => Some(workspace_kit::history::renaming(to)),
                T::DeleteParameter { name, .. } => Some(workspace_kit::history::deleting(name)),
                _ => None,
            })
        })
        .or_else(|| {
            transactions.first().map(|t| {
                workspace_kit::history::change_name(
                    &<Assembly as module::DataSection>::undo_history_name(t),
                )
            })
        })
        .or_else(|| workspace_kit::history::rename_name(changes, cx.data))
    }
}

/// The name the user sees for the item `draft` adds or edits.
pub fn draft_name(view: &ProjectView, draft: &AssemblyDraft) -> String {
    match &draft.draft.item {
        DraftItem::Joint(joint) => joint.name.clone(),
        DraftItem::MotionLink(link) => link.name.clone(),
        DraftItem::Instance(instance) => {
            instance_name(view, std::slice::from_ref(instance), instance.id)
        }
    }
}

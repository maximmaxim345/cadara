//! The edited assembly: its instances and joints as built, their names, and
//! committing changes and drafts to it.

use crate::boundary::KeptDraft;
use crate::dialogs::Number;
use crate::joints::SnapField;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace::{ChangeName, ItemChange, Read};
use workspace_kit::documents::{instance_name, occurrence_name, source_name};
use workspace_kit::history::Cancelled;
use workspace_kit::look_up::LookUp;

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use assembly_module::build::BuiltAssembly;
use assembly_module::explosion::ExplosionChange;
use assembly_module::interference::PieceId;
use assembly_module::joint::{Joint, JointChange};
use assembly_module::motion_link::{MotionLink, MotionLinkChange};
use assembly_module::pattern::{InstancePatternChange, InstancePatternKind};
use assembly_module::position_failure::joint_inside;
use assembly_module::session::{
    AssemblyDraft, AssemblySession, DraftItem, DraftOrigin, Items, SessionChange,
};
use assembly_module::tool::joint::JointDialog;
use assembly_module::tool::pattern::{PatternDialog, PatternField};
use assembly_module::tool::ItemTool;
use assembly_module::user_data::UserChange;
use assembly_module::AssemblyModule;
use modeling_module::expression::Units;
use modeling_module::expression::Values;
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{DataId, ProjectView};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

/// What a dialog closed with Cancel showed beside its draft.
#[derive(Debug)]
pub struct KeptFields {
    numbers: BTreeMap<Number, String>,
    pattern: Option<PatternDialog>,
}

/// The notice of an undo or redo that changed one of the named items, given before and after it.
fn changed<T: PartialEq>(
    undo: bool,
    [before, after]: &[Vec<(Uuid, String, T)>; 2],
) -> Option<String> {
    workspace_kit::history::change_notice(undo, before, after)
}

/// The notice of an undo or redo that brought or took one of the named items, given before and
/// after it.
fn came_or_went<T>(undo: bool, [before, after]: &[Vec<(Uuid, String, T)>; 2]) -> Option<String> {
    let names = |items: &[(Uuid, String, T)]| -> Vec<(Uuid, String, ())> {
        let names = items.iter().map(|(id, name, _)| (*id, name.clone(), ()));
        names.collect()
    };
    workspace_kit::history::change_notice(undo, &names(before), &names(after))
}

impl AssemblyWorkspace {
    pub(crate) fn assembly<'v>(cx: &ViewCx<'v>) -> &'v Assembly {
        cx.view
            .open_data_by_id::<AssemblyModule>(cx.data)
            .expect("the assembly workspace edits assembly data")
            .persistent
    }

    pub(crate) fn units(cx: &ViewCx<'_>) -> Units {
        Self::assembly(cx).units()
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
            DraftItem::Instance(_)
            | DraftItem::Pattern(_)
            | DraftItem::MotionLink(_)
            | DraftItem::Explosion(_) => None,
        }
    }

    /// The drafted motion link, `None` while no Motion link dialog is open.
    pub(crate) fn draft_link<'v>(cx: &ViewCx<'v>) -> Option<&'v MotionLink> {
        match &Self::draft(cx)?.draft.item {
            DraftItem::MotionLink(link) => Some(link),
            DraftItem::Instance(_)
            | DraftItem::Joint(_)
            | DraftItem::Pattern(_)
            | DraftItem::Explosion(_) => None,
        }
    }

    /// The drafted instance, `None` while no Insert or Move dialog is open.
    pub(crate) fn draft_instance<'v>(cx: &ViewCx<'v>) -> Option<&'v Instance> {
        match &Self::draft(cx)?.draft.item {
            DraftItem::Instance(instance) => Some(instance),
            DraftItem::Joint(_)
            | DraftItem::Pattern(_)
            | DraftItem::MotionLink(_)
            | DraftItem::Explosion(_) => None,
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

    pub(crate) fn items(cx: &ViewCx<'_>) -> Items {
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

    /// Whether the view still draws another model than the assembly's, which builds or just landed.
    pub(crate) fn view_waits(&self, cx: &ViewCx<'_>) -> bool {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        let drawn = state.is_some_and(|s| s.view.model.as_ref().is_some_and(|model| model.1));
        self.cache.building(cx.data) || (!drawn && self.cache.shown_landed(cx.view, cx.data))
    }

    /// The name of `source`: its document's, or the inline part's.
    pub(crate) fn source_name(cx: &ViewCx<'_>, source: DataId) -> String {
        source_name(cx.view, source)
    }

    /// The name an instance shows: its own, else its source's, numbered when placed several times.
    /// A copy of a pattern shows that of its original with its number.
    pub(crate) fn instance_name(cx: &ViewCx<'_>, id: Uuid) -> String {
        let drafted;
        let instances: &[Instance] = if Self::draft(cx).is_some() {
            drafted = Self::instances(cx);
            &drafted
        } else {
            Self::assembly(cx).instances()
        };
        if instances.iter().all(|i| i.id != id) {
            let model = Self::shown_model(cx);
            let placed = model
                .iter()
                .flat_map(|m| m.occurrences.iter())
                .find(|o| o.id == id);
            if let Some(copy) = placed.filter(|o| o.copy.is_some()) {
                return occurrence_name(cx.view, instances, copy);
            }
        }
        instance_name(cx.view, instances, id)
    }

    /// The name of what an Interference check compares, which in an Assembly are its instances.
    pub(crate) fn piece_name(cx: &ViewCx<'_>, piece: &PieceId) -> String {
        match piece {
            PieceId::Instance(id) => Self::instance_name(cx, *id),
            PieceId::Body(_) => "Part".into(),
        }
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

    /// Keeps the names of the assembly's parts, joints, patterns, motion links and exploded views for the
    /// Undo tip once they are deleted.
    pub(crate) fn remember_names(cx: &mut Cx<'_>) {
        let read = cx.read();
        let assembly = Self::assembly(&read);
        let names: Vec<(Uuid, String)> = assembly
            .instances()
            .iter()
            .map(|i| (i.id, instance_name(read.view, assembly.instances(), i.id)))
            .chain(assembly.joints().iter().map(|j| (j.id, j.name.clone())))
            .chain(assembly.patterns().iter().map(|p| (p.id, p.name.clone())))
            .chain(assembly.explosions().iter().map(|e| (e.id, e.name.clone())))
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

    /// Deletes parts, joints or patterns or leaves copies out with `removed`, keeping the names for
    /// the Undo tip and, in the same undo step, the parts this frees or loosens where the view
    /// shows them.
    pub(crate) fn commit_delete(&self, cx: &mut Cx<'_>, mut removed: Vec<AssemblyTransaction>) {
        let read = cx.read();
        if let Some(built) = self.built(&read) {
            removed.extend(Self::assembly(&read).kept_without(&removed, &built));
        }
        Self::commit_copies(cx, removed);
    }

    pub(crate) fn commit_session(cx: &mut Cx<'_>, change: SessionChange) {
        Self::commit(cx, |data, cb| data.apply_session(change, cb));
    }

    /// Gives the open draft's numbers the values the parameters have now, as the assembly does to its own.
    pub(crate) fn sync_draft_numbers(cx: &mut Cx<'_>) {
        let read = cx.read();
        let Some(draft) = Self::draft(&read) else {
            return;
        };
        let parameters = Self::assembly(&read).parameters();
        let mut synced = draft.draft.item.clone();
        synced.sync(&Values::new(parameters));
        if synced != draft.draft.item {
            let parameters = parameters.to_vec();
            Self::commit_session(cx, SessionChange::SyncDraft(parameters));
        }
    }

    /// Shows or hides an instance, saving the choice for this user outside undo, like the camera.
    pub(crate) fn toggle_hidden(cx: &mut Cx<'_>, id: Uuid) {
        let hidden = !Self::session(&cx.read()).hidden.contains(&id);
        Self::set_hidden(cx, &[id], hidden);
    }

    /// Hides or shows `parts` like [`Self::toggle_hidden`] one of them.
    pub(crate) fn set_hidden(cx: &mut Cx<'_>, parts: &[Uuid], hidden: bool) {
        let before = Self::session(&cx.read()).hidden.clone();
        let data = cx
            .view
            .open_data_by_id::<AssemblyModule>(cx.data)
            .expect("the assembly workspace edits assembly data");
        let mut cb = project::ChangeBuilder::from(&data);
        for id in parts.iter().filter(|id| before.contains(id) != hidden) {
            data.apply_session(SessionChange::ToggleHidden(*id), &mut cb);
            data.apply_persistent_user(UserChange::SetHidden(*id, hidden), &mut cb);
        }
        cx.commit_user_state(cb);
    }

    /// Shows or hides what the instances of `path` place inside a placed assembly, saved like
    /// [`Self::toggle_hidden`].
    pub(crate) fn toggle_hidden_inside(cx: &mut Cx<'_>, path: Vec<Uuid>) {
        let hidden = !Self::session(&cx.read()).hidden_inside.contains(&path);
        let data = cx
            .view
            .open_data_by_id::<AssemblyModule>(cx.data)
            .expect("the assembly workspace edits assembly data");
        let mut cb = project::ChangeBuilder::from(&data);
        data.apply_session(SessionChange::ToggleHiddenInside(path.clone()), &mut cb);
        data.apply_persistent_user(UserChange::SetHiddenInside(path, hidden), &mut cb);
        cx.commit_user_state(cb);
    }

    /// Hides the instances and the parts inside them this user hid when the assembly was last open.
    pub(crate) fn restore_hidden(cx: &mut Cx<'_>) {
        let read = cx.read();
        let hidden = &Self::session(&read).hidden;
        let assembly = Self::assembly(&read);
        // Which copies there are takes a build, and the id of one that is gone hides nothing.
        let copies = !assembly.patterns().is_empty();
        let placed = |id| copies || assembly.instance(id).is_some();
        let instances = Self::user(&read)
            .hidden
            .iter()
            .filter(|id| placed(**id) && !hidden.contains(id))
            .map(|id| SessionChange::ToggleHidden(*id));
        let inside = &Self::session(&read).hidden_inside;
        let changes: Vec<SessionChange> = Self::user(&read)
            .hidden_inside
            .iter()
            .filter(|path| path.first().is_some_and(|id| placed(*id)) && !inside.contains(*path))
            .map(|path| SessionChange::ToggleHiddenInside(path.clone()))
            .chain(instances)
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
        let places = !parameters_only && !matches!(item, DraftItem::Explosion(_));
        self.open_dialog(cx, places, ItemTool::open(item, new, parameters_only));
    }

    /// Opens the dialog of the draft `writes` open, which puts an exploded view together when it
    /// `places` parts.
    pub(crate) fn open_dialog(
        &mut self,
        cx: &mut Cx<'_>,
        places: bool,
        writes: assembly_module::tool::Writes,
    ) {
        // History refuses its messages first, this catches what the view starts.
        if cx.refuses(false) {
            return;
        }
        self.cancelled = None;
        self.reopened = None;
        self.close_dialog_state(cx);
        self.export = None;
        self.pattern_dialog = Some(PatternDialog::default());
        workspace_kit::box_select::end_box_next(cx.viewport);
        Self::select_instance(&cx.read(), None);
        if places {
            Self::put_together(cx, "place parts");
        }
        Self::commit_writes(cx, writes);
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
    pub(crate) fn end_preview_hold(&self, cx: &mut Cx<'_>) {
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
            // Nothing shows a part deleted with its instances, as the status says.
            DraftItem::Instance(instance) => (Self::tool(cx).deleted()
                && cx.view.owner_of(instance.source).is_none())
            .then(String::new),
            DraftItem::Joint(_) => self.joint_blocker(cx),
            DraftItem::Pattern(_) => Self::tool(cx)
                .pattern_blocker(self.built(cx).as_deref())
                .map(|blocker| icara::pointer::tap_word(blocker.message()).into()),
            DraftItem::Explosion(_) => Self::tool(cx)
                .explode_blocker()
                .map(|blocker| icara::pointer::tap_word(blocker.message()).into()),
            DraftItem::MotionLink(_) => self.link_blocker(cx),
        }
    }

    /// Follows a deletion outside the dialog of the item it edits, which leaves the dialog open
    /// to add the item again as it was, with the dialog's edits.
    pub(crate) fn follow_edited_item(&mut self, cx: &mut Cx<'_>) {
        // An earlier state in History may not hold the item.
        if cx.read_only.is_some() {
            return;
        }
        let read = cx.read();
        let Some(draft) =
            Self::draft(&read).filter(|d| matches!(d.draft.origin, DraftOrigin::Edit { .. }))
        else {
            self.edited = None;
            self.looked_up = None;
            return;
        };
        let item = &draft.draft.item;
        let was_deleted = Self::session(&read).draft_deleted.as_ref();
        let deleted = if let Some(committed) = item.committed(Self::assembly(&read)) {
            self.edited = Some((committed, cx.project.heads()));
            self.looked_up = None;
            None
        } else if was_deleted.is_none() && self.looked_up != Some(item.id()) {
            self.looked_up = Some(item.id());
            let (seen, heads) = self
                .edited
                .take()
                .filter(|(seen, _)| seen.id() == item.id())
                .unzip();
            Self::item_before_deletion(&read, item, &heads.unwrap_or_default()).or(seen)
        } else {
            was_deleted.cloned()
        };
        if deleted.as_ref() != was_deleted {
            Self::commit_session(cx, SessionChange::SetDraftDeleted(deleted));
        }
    }

    /// The item with the id of `item`, which the assembly no longer holds, as it was right before
    /// it was deleted, with all this window had at the heads `seen` and the names its parameters
    /// have now.
    fn item_before_deletion(
        cx: &ViewCx<'_>,
        item: &DraftItem,
        seen: &[project::LogKey],
    ) -> Option<DraftItem> {
        let before = cx.view_before(seen, |change| {
            match change.transaction::<AssemblyModule>() {
                Some((data, _)) if data != cx.data => false,
                Some((
                    _,
                    AssemblyTransaction::RemoveExplosion(id)
                    | AssemblyTransaction::RemoveMotionLink(id),
                )) => *id == item.id(),
                Some((_, AssemblyTransaction::RemoveJoint(id))) => match item {
                    DraftItem::MotionLink(link) => link.uses(*id),
                    _ => *id == item.id(),
                },
                Some((_, AssemblyTransaction::RemoveInstance(id))) => match item {
                    DraftItem::Instance(instance) => instance.id == *id,
                    DraftItem::Joint(joint) => joint.uses(*id),
                    DraftItem::Pattern(pattern) => pattern.parts.contains(id),
                    DraftItem::Explosion(_) => false,
                    // It goes with a joint of the part, which the link does not tell.
                    DraftItem::MotionLink(_) => true,
                },
                Some((_, AssemblyTransaction::RemovePattern(id))) => match item {
                    DraftItem::Pattern(pattern) => pattern.id == *id || pattern.parts.contains(id),
                    _ => false,
                },
                _ => false,
            }
        })?;
        let assembly = before
            .open_data_by_id::<AssemblyModule>(cx.data)?
            .persistent;
        let mut deleted = item.committed(assembly)?;
        let was = assembly.parameters();
        let now = Self::assembly(cx).parameters();
        for (from, to) in workspace_kit::parameters::replaced(was, now, was) {
            Self::replace_in_item(cx, &mut deleted, &from, &to);
        }
        Some(deleted)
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
        if self.accept_blocker(&cx.read()).is_some() || cx.refuses(false) {
            return;
        }
        let built = self.standing(cx);
        let apart = self.finish_explosion(cx);
        if apart.is_some() {
            cx.shared.look_ups.open(LookUp::Views);
        }
        let accepted = Self::tool(&cx.read()).accept(built.as_deref());
        let mut writes = crate::explode::and_then(accepted, apart);
        let id = draft.draft.item.id();
        let built = self.built(&cx.read());
        if let Some(built) = &built {
            for tx in Self::assembly(&cx.read()).kept_accepting(&draft.draft.item, built) {
                writes.persistent(tx);
            }
        }
        self.close_dialog_state(cx);
        cx.shared.preview_guards.forget(cx.path, cx.data);
        Self::commit_writes(cx, writes.clone());
        if matches!(draft.draft.item, DraftItem::Instance(_)) {
            self.note_accepted(cx, id, writes);
            Self::select_instance(&cx.read(), Some(id));
            self.inserted = matches!(draft.draft.origin, DraftOrigin::New(())).then_some(id);
        }
        if let (DraftItem::Joint(joint), DraftOrigin::New(()), Some(built)) =
            (&draft.draft.item, &draft.draft.origin, built)
        {
            Self::offer_filling(&cx.read(), joint, &built);
        }
    }

    /// Closes the dialog, leaving the assembly as it was.
    pub(crate) fn cancel_draft(&mut self, cx: &mut Cx<'_>) {
        if Self::draft(&cx.read()).is_none() {
            return;
        }
        let before = self.before_explosion(&cx.read());
        let writes = crate::explode::and_then(Self::tool(&cx.read()).cancel(), before);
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
    fn keep_cancelled(&self, cx: &ViewCx<'_>) -> Option<Cancelled<KeptDraft, KeptFields>> {
        let data = cx.view.open_data_by_id::<AssemblyModule>(cx.data)?;
        let mut kept = KeptDraft::of(&data)
            .filter(|kept| kept.draft.kept_on_cancel(self.reopened.as_ref()))?;
        kept.before = self.explode.before;
        let fields = KeptFields {
            numbers: self.numbers.clone(),
            pattern: self.pattern_dialog.clone(),
        };
        Some(Cancelled::new(cx.project, kept, fields))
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
            numbers: fields,
            ..
        } = self.cancelled.take()?;
        let name = draft_name(cx.view, &kept.draft);
        self.explode.before = kept.before;
        Self::commit(cx, |data, cb| kept.reopen(data, false, cb));
        self.reopened = Self::draft(&cx.read()).cloned();
        self.numbers = fields.numbers;
        self.pattern_dialog = fields.pattern;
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
        if Self::draft_pattern(&cx.read()).is_some_and(|p| p.parts.is_empty()) {
            self.activate_pattern_field(&cx.read(), PatternField::Parts);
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
        self.override_target = None;
        self.focused_override = None;
        self.focused_number = None;
        self.typed_number = None;
        self.typed_box = None;
        self.typed_overrides.clear();
        self.typed_override = None;
        self.typed_positions.clear();
        self.typed_position = None;
        self.batch.end();
        self.joint_dialog = JointDialog::default();
        self.pattern_dialog = None;
        self.close_explode_state(&cx.read());
        self.deactivate_field(&cx.read());
        self.deactivate_pattern_field(&cx.read());
    }

    /// Undo or redo of the open draft, else of the assembly's history, naming what changed.
    #[allow(clippy::too_many_lines, reason = "one notice after the other")]
    pub(crate) fn undo_redo(&mut self, cx: &mut Cx<'_>, redo: bool) -> Option<String> {
        if let Some(before) = Self::draft(&cx.read()).cloned() {
            Self::commit_writes(cx, ItemTool::undo(&mut self.batch, redo));
            if Self::draft_pattern(&cx.read())
                .is_some_and(|p| matches!(p.kind, InstancePatternKind::Linear { .. }))
            {
                self.pattern_dialog = None;
            }
            self.numbers.clear();
            self.typed_box = None;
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
        let reached = self.history_name(&cx.read(), redo);
        let setup_before = Self::views_setup(&cx.read()).cloned();
        let placed = self.shown_places(&cx.read());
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
        let undo = !redo;
        items_notice(undo, (&view_before, &before), (cx.view, after))
            .or_else(|| workspace_kit::history::rename_notice(undo, &view_before, cx.view, cx.data))
            .or_else(|| {
                workspace_kit::views::Views::undo_notice(
                    undo,
                    reached.as_deref(),
                    setup_before.as_ref(),
                    Self::views_setup(&cx.read()),
                )
            })
            .or_else(|| {
                reached
                    .filter(|_| {
                        after.parameters() != before.parameters() || after.units() != before.units()
                    })
                    .map(|name| workspace_kit::history::reached_notice(undo, &name))
            })
            .or_else(|| {
                (*after != before).then(|| workspace_kit::history::last_change_notice(undo))
            })
    }

    /// The part, joint, exploded view or change Undo, or Redo for `redo`, would reach, as its tip names it.
    pub(crate) fn history_name(&self, cx: &ViewCx<'_>, redo: bool) -> Option<String> {
        self.changes_name(cx, &[], cx.project.history_changes_in(cx.data, redo))
            .map(|change| change.name)
    }

    /// What `changes` did to the assembly or its views, as the tip of Undo names it, with each part and joint
    /// by its name in the view of `cx`, else in the first of `others` holding it.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn changes_name(
        &self,
        cx: &ViewCx<'_>,
        others: &[&ProjectView],
        changes: &[project::Change],
    ) -> Option<ChangeName> {
        use AssemblyTransaction as T;
        let assembly = Self::assembly(cx);
        let states = || {
            std::iter::once(&**cx.view)
                .chain(others.iter().copied())
                .filter_map(|view| {
                    let data = view.open_data_by_id::<AssemblyModule>(cx.data)?;
                    Some((view, data.persistent))
                })
        };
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
            states()
                .find(|(_, assembly)| assembly.instance(id).is_some())
                .map_or_else(
                    || deleted(id, "a part"),
                    |(view, assembly)| instance_name(view, assembly.instances(), id),
                )
        };
        let joint = |id: Uuid| {
            states()
                .find_map(|(_, assembly)| assembly.joint(id))
                .map_or_else(|| deleted(id, "a joint"), |j| j.name.clone())
        };
        let pattern = |id: Uuid| {
            states()
                .find_map(|(_, assembly)| assembly.pattern(id))
                .map_or_else(|| deleted(id, "a pattern"), |p| p.name.clone())
        };
        let inline_part = |data: DataId| {
            states()
                .find_map(|(_, assembly)| assembly.parts().iter().find(|p| p.data == data))
                .map_or_else(|| deleted(data.uuid(), "a part"), |p| p.name.clone())
        };
        let explosion = |id: Uuid| {
            states()
                .find_map(|(_, assembly)| assembly.explosion(id))
                .map_or_else(|| deleted(id, "an exploded view"), |e| e.name.clone())
        };
        let link = |id: Uuid| {
            states()
                .find_map(|(_, assembly)| assembly.motion_link(id))
                .map_or_else(|| deleted(id, "a motion link"), |l| l.name.clone())
        };
        let moved_out = |data: DataId| {
            changes.iter().any(
                |c| matches!(c, project::Change::CreateDocument { primary, .. } if *primary == data),
            )
        };
        let named =
            |found: &dyn Fn(&T) -> Option<String>| transactions.iter().find_map(|t| found(t));
        let added = |found: &dyn Fn(&T) -> Option<String>| {
            named(found).map(|name| ChangeName {
                name,
                item: Some(ItemChange::Added),
            })
        };
        let words = |found: &dyn Fn(&T) -> Option<String>| named(found).map(ChangeName::from);
        words(&|t| match t {
            T::EditInstance {
                change: InstanceChange::Rename(name),
                ..
            }
            | T::EditJoint {
                change: JointChange::Rename(name),
                ..
            }
            | T::EditExplosion {
                change: ExplosionChange::Rename(name),
                ..
            }
            | T::EditPattern {
                change: InstancePatternChange::Rename(name),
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
            // Copies becoming parts of their own.
            let own = named(&|t| match t {
                T::AddInstance(instance) => Some(part(instance.id)),
                _ => None,
            })?;
            words(&|t| match t {
                T::RemovePattern(id) => Some(format!("breaking up {}", pattern(*id))),
                T::EditPattern {
                    change: InstancePatternChange::SetSkipped(..),
                    ..
                } => Some(format!("taking out {own}")),
                _ => None,
            })
        })
        .or_else(|| {
            added(&|t| match t {
                T::AddInlinePart(part) => Some(part.name.clone()),
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
                T::RemoveInlinePart(data) if moved_out(*data) => Some(format!(
                    "moving {} to its own document",
                    source_name(cx.view, *data)
                )),
                T::RemoveInlinePart(data) => {
                    Some(workspace_kit::history::deleting(&inline_part(*data)))
                }
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
                T::AddInstance(instance) => Some(format!(
                    "inserting {}",
                    instance_name(cx.view, std::slice::from_ref(instance), instance.id)
                )),
                T::RemoveInstance(id) => Some(workspace_kit::history::deleting(&part(*id))),
                _ => None,
            })
        })
        .or_else(|| {
            added(&|t| match t {
                T::AddJoint(joint) => Some(joint.name.clone()),
                T::AddPattern(pattern) => Some(pattern.name.clone()),
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
                T::RemoveJoint(id) => Some(workspace_kit::history::deleting(&joint(*id))),
                T::AddExplosion(added) => Some(added.name.clone()),
                T::RemoveExplosion(id) => Some(workspace_kit::history::deleting(&explosion(*id))),
                T::EditExplosion { id, .. } => Some(format!("editing {}", explosion(*id))),
                T::AddMotionLink(added) => Some(added.name.clone()),
                T::EditMotionLink { id, .. } => Some(format!("editing {}", link(*id))),
                T::RemoveMotionLink(id) => Some(workspace_kit::history::deleting(&link(*id))),
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
                T::RemovePattern(id) => Some(workspace_kit::history::deleting(&pattern(*id))),
                T::EditPattern { id, .. } => Some(format!("editing {}", pattern(*id))),
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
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
            words(&|t| match t {
                T::EditJoint {
                    change: JointChange::SetTogether(_),
                    ..
                } => Some("solving joints together".into()),
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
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
                return Some(format!("moving parts of {}", part(id)).into());
            }
            let reset = one
                .and_then(|to| joint_inside(cx.view, assembly.instance(id)?, &to.path, to.joint))
                .unwrap_or_else(|| "joints".into());
            Some(format!("resetting {reset} of {}", part(id)).into())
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
            Some(format!("{verb} {}", joint(id)).into())
        })
        .or_else(|| {
            words(&|t| match t {
                T::EditInstance {
                    id,
                    change: InstanceChange::SetPlacement(_) | InstanceChange::MoveNumbers(_),
                } => Some(workspace_kit::history::moving(&part(*id))),
                _ => None,
            })
        })
        .or_else(|| {
            words(&|t| match t {
                T::SetParameter(parameter) => {
                    let reads = self.parameter_reads(cx);
                    let shown = workspace_kit::parameters::shown_expression(&reads, parameter);
                    Some(workspace_kit::history::setting(&parameter.name, &shown))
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
                .into()
            })
        })
        .or_else(|| workspace_kit::history::rename_name(changes, cx.data).map(ChangeName::from))
        .or_else(|| {
            self.views
                .history_name(changes, Self::views_setup(cx))
                .map(ChangeName::from)
        })
    }
}

/// What Undo, or Redo without `undo`, did to a part, joint, motion link, exploded view or pattern
/// between two states of an assembly, `None` when it changed none.
fn items_notice(
    undo: bool,
    (view_before, before): (&ProjectView, &Assembly),
    (view, after): (&ProjectView, &Assembly),
) -> Option<String> {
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
    let patterns = |assembly: &Assembly| -> Vec<_> {
        assembly
            .patterns()
            .iter()
            .map(|p| (p.id, p.name.clone(), p.clone()))
            .collect()
    };
    let links = |assembly: &Assembly| -> Vec<_> {
        let links = assembly.motion_links().iter();
        links.map(|l| (l.id, l.name.clone(), l.clone())).collect()
    };
    let explosions = |assembly: &Assembly| -> Vec<_> {
        let explosions = assembly.explosions().iter();
        explosions
            .map(|e| (e.id, e.name.clone(), e.clone()))
            .collect()
    };
    let parts = [instances(view_before, before), instances(view, after)];
    let joints = [joints(before), joints(after)];
    let links = [links(before), links(after)];
    let patterns = [patterns(before), patterns(after)];
    let explosions = [explosions(before), explosions(after)];
    // What came or went before what changed, and joints and motion links before parts, as a new or
    // edited one, a deletion and a pattern without a copy also store where they leave the parts.
    came_or_went(undo, &parts)
        .or_else(|| came_or_went(undo, &joints))
        .or_else(|| came_or_went(undo, &links))
        .or_else(|| came_or_went(undo, &patterns))
        .or_else(|| changed(undo, &patterns))
        .or_else(|| changed(undo, &links))
        .or_else(|| changed(undo, &joints))
        .or_else(|| changed(undo, &parts))
        .or_else(|| changed(undo, &explosions))
}

/// The name the user sees for the item `draft` adds or edits.
pub fn draft_name(view: &ProjectView, draft: &AssemblyDraft) -> String {
    match &draft.draft.item {
        DraftItem::Joint(joint) => joint.name.clone(),
        DraftItem::Pattern(pattern) => pattern.name.clone(),
        DraftItem::Explosion(explosion) => explosion.name.clone(),
        DraftItem::MotionLink(link) => link.name.clone(),
        DraftItem::Instance(instance) => {
            instance_name(view, std::slice::from_ref(instance), instance.id)
        }
    }
}

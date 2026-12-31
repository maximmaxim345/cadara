//! Patterns of placed parts: the Pattern dialog and its picks, and the rows of patterns and their
//! copies in the Parts panel.

use crate::boundary::{DraftMessage, Message, RowMessage};
use crate::dialogs::{axis_color, Number};
use crate::panels::{with_tip, RowTarget};
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;
use workspace_kit::documents::{and_list, occurrence_name};
use workspace_kit::kinds::Kind;

use assembly_module::assembly::{AssemblyTransaction, Instance};
use assembly_module::build::BuiltAssembly;
use assembly_module::joint::Joint;
use assembly_module::pattern::{
    CopyKey, InstancePattern, InstancePatternKind, PatternAxis, PatternError, PlacedCopy,
};
use assembly_module::removal::Removal;
use assembly_module::session::DraftItem;
use assembly_module::tool::pattern::{
    emptied_pattern, hole_sets, selected_pattern, HoleJoint, PatternDialog, PatternField,
    PatternRefusal, PatternType,
};
use iced::keyboard::{key::Named, Key};
use modeling_module::operation::pattern::{AxisRef, WorldAxis};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode, ShownAxis};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

/// How far the rows below another one sit in from it.
pub const ROW_INDENT: f32 = 14.0;

const fn icon(ty: PatternType) -> icara::Icon {
    match ty {
        PatternType::Linear => icara::Icon::LinearPattern,
        PatternType::Circular => icara::Icon::CircularPattern,
        PatternType::Holes => icara::Icon::Hole,
    }
}

/// The joints `parts` can fill holes by in `built`, and of the drafted pattern of them how many
/// places it leaves out that can be filled again and the parts taken out that keep theirs.
pub struct SeenHoles {
    parts: Vec<Uuid>,
    built: Arc<BuiltAssembly>,
    joints: Vec<HoleJoint>,
    left_out: usize,
    taken_out: Vec<Uuid>,
}

/// The dialog's button of an origin axis.
const fn axis_name(axis: WorldAxis) -> &'static str {
    match axis {
        WorldAxis::X => "X",
        WorldAxis::Y => "Y",
        WorldAxis::Z => "Z",
    }
}

impl AssemblyWorkspace {
    /// The drafted pattern, `None` while no Pattern dialog is open.
    pub(crate) fn draft_pattern<'v>(cx: &ViewCx<'v>) -> Option<&'v InstancePattern> {
        match &Self::draft(cx)?.draft.item {
            DraftItem::Pattern(pattern) => Some(pattern),
            DraftItem::Instance(_)
            | DraftItem::Joint(_)
            | DraftItem::MotionLink(_)
            | DraftItem::Explosion(_) => None,
        }
    }

    /// The patterns as the view shows them, the drafted one in its place.
    pub(crate) fn patterns(cx: &ViewCx<'_>) -> Vec<InstancePattern> {
        Self::items(cx).patterns
    }

    /// The copy selected alone as a whole part or by one of its faces.
    pub(crate) fn selected_copy(&self, cx: &ViewCx<'_>) -> Option<PlacedCopy> {
        let part = Self::selected_part(cx)?;
        let built = self.built(cx)?;
        built.copies.iter().find(|c| c.id == part).cloned()
    }

    /// The pattern whose copies are selected, all of them and nothing else.
    pub(crate) fn selected_pattern(&self, cx: &ViewCx<'_>) -> Option<Uuid> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let pattern = selected_pattern(&state.view.selected_parts, &*self.built(cx)?)?;
        Self::assembly(cx).pattern(pattern).map(|p| p.id)
    }

    /// The first pattern copying the instance `id` itself.
    pub(crate) fn pattern_of(cx: &ViewCx<'_>, id: Uuid) -> Option<Uuid> {
        let patterns = Self::assembly(cx).patterns();
        patterns
            .iter()
            .find(|p| p.parts.contains(&id))
            .map(|p| p.id)
    }

    /// The name of the pattern `id`, empty while there is none.
    pub(crate) fn pattern_name(cx: &ViewCx<'_>, id: Uuid) -> String {
        let named = Self::draft_pattern(cx).filter(|p| p.id == id);
        named
            .or_else(|| Self::assembly(cx).pattern(id))
            .map_or_default(|p| p.name.clone())
    }

    /// Selects every copy of the pattern `id`, also those of a model that still builds.
    pub(crate) fn select_copies(&self, cx: &ViewCx<'_>, id: Uuid) {
        let counted = Self::assembly(cx).copies_of(id);
        let copies = counted.unwrap_or_else(|| self.copies_of(cx, id));
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.pick_mode == PickMode::Normal {
                    s.view.selected = Shared::default();
                    s.view.clear_parts();
                    s.view.selected_parts = copies;
                }
            });
    }

    /// The copies the pattern `id` places now.
    pub(crate) fn copies_of(&self, cx: &ViewCx<'_>, id: Uuid) -> Vec<Uuid> {
        self.built(cx).map_or_default(|built| {
            let copies = built.copies.iter().filter(|c| c.pattern == id);
            copies.map(|c| c.id).collect()
        })
    }

    /// What goes with the instance or pattern `id`.
    pub(crate) fn removal(&self, cx: &ViewCx<'_>, id: Uuid) -> Removal {
        Self::assembly(cx).removal(&[id], self.built(cx).as_deref())
    }

    /// Whether every copy the pattern `id` places is hidden.
    pub(crate) fn copies_hidden(&self, cx: &ViewCx<'_>, id: Uuid) -> bool {
        let hidden = &Self::session(cx).hidden;
        let copies = self.copies_of(cx, id);
        !copies.is_empty() && copies.iter().all(|c| hidden.contains(c))
    }

    /// Forgets selected parts the newest build no longer places, as copies go without an edit of
    /// their own.
    pub(crate) fn drop_gone_selection(&self, cx: &ViewCx<'_>) {
        let Some(built) = self.built(cx) else {
            return;
        };
        let assembly = Self::assembly(cx);
        let inside = |path: &Vec<Uuid>| built.model.placed_at(path).is_some();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.pick_mode != PickMode::Normal {
                    return;
                }
                if !s.view.selected_parts.is_empty() {
                    let occurrences: HashSet<Uuid> =
                        built.model.occurrences.iter().map(|o| o.id).collect();
                    (s.view.selected_parts)
                        .retain(|id| occurrences.contains(id) || assembly.instance(*id).is_some());
                }
                s.view.selected_inside.retain(inside);
            });
    }

    /// Opens a new pattern of the selected parts, waiting for the parts while none is selected and
    /// else for its direction.
    pub(crate) fn add_pattern(&mut self, cx: &mut Cx<'_>) {
        let read = cx.read();
        let selected = Self::selected_parts(&read);
        let Some(pattern) = self
            .built(&read)
            .and_then(|built| Self::tool(&read).new_pattern(&selected, &built))
        else {
            return;
        };
        self.picker = None;
        self.close_analysis(&read);
        let field = if pattern.parts.is_empty() {
            Some(PatternField::Parts)
        } else {
            pattern.kind.axis().map(|_| PatternField::Axis)
        };
        self.open_draft(cx, DraftItem::Pattern(pattern), true, false);
        if let Some(field) = field {
            self.activate_pattern_field(&cx.read(), field);
        }
    }

    /// Looks up which holes the parts of the open Pattern dialog or the selected part can fill,
    /// once per build and not while a part is dragged.
    pub(crate) fn sync_holes(&mut self, cx: &ViewCx<'_>) {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        if state.tools.part_drag.is_some() || state.tools.manipulator_drag.is_some() {
            return;
        }
        let pattern = Self::draft_pattern(cx);
        let parts = match pattern {
            Some(pattern) => pattern.parts.clone(),
            None if self.bar_shown(cx) => Self::selected_part(cx)
                .filter(|id| Self::assembly(cx).instance(*id).is_some())
                .filter(|id| Self::pattern_of(cx, *id).is_none())
                .into_iter()
                .collect(),
            None => Vec::new(),
        };
        let Some(built) = self.built(cx).filter(|_| !parts.is_empty()) else {
            self.holes = None;
            return;
        };
        let known = |seen: &SeenHoles| seen.parts == parts && Arc::ptr_eq(&seen.built, &built);
        if self.holes.as_ref().is_some_and(known) {
            return;
        }
        let tool = Self::tool(cx);
        let fills = pattern.is_none_or(|p| matches!(p.kind, InstancePatternKind::Holes { .. }));
        self.holes = Some(SeenHoles {
            joints: if fills {
                tool.hole_joints(&parts, &built)
            } else {
                Vec::new()
            },
            left_out: pattern
                .filter(|p| !p.skipped.is_empty())
                .map_or(0, |p| tool.left_out(p, &built).len()),
            taken_out: pattern.map_or_default(|p| tool.taken_out(p, &built)),
            parts,
            built,
        });
    }

    /// The joints the open Pattern dialog or the selected part can fill holes by.
    pub(crate) fn seen_holes(&self) -> &[HoleJoint] {
        self.holes.as_ref().map_or(&[], |seen| &seen.joints)
    }

    /// How many holes one click fills with copies of the selected `part`.
    pub(crate) fn free_holes(&self, part: Uuid) -> usize {
        self.holes
            .as_ref()
            .filter(|seen| seen.parts == [part])
            .and_then(|seen| seen.joints.iter().map(HoleJoint::free).find(|n| *n > 0))
            .unwrap_or(0)
    }

    /// Puts copies of the selected part into the free holes like the one it is joined in, as one
    /// undo step.
    pub(crate) fn fill_holes(&self, cx: &mut Cx<'_>) {
        let read = cx.read();
        if Self::draft(&read).is_some() || cx.refuses(false) {
            return;
        }
        let read = cx.read();
        let pattern = Self::selected_part(&read)
            .zip(self.built(&read))
            .and_then(|(part, built)| Self::tool(&read).fill_pattern(&[part], &built));
        if let Some(pattern) = pattern {
            Self::commit_tx(cx, AssemblyTransaction::AddPattern(pattern));
        }
    }

    /// Selects the part the new `joint` holds in a hole with free ones like it, so the suggestion
    /// bar offers to fill them, else the part it joins to a copy. `built` is a build with the joint.
    pub(crate) fn offer_filling(cx: &ViewCx<'_>, joint: &Joint, built: &BuiltAssembly) {
        let tool = Self::tool(cx);
        let ends = [&joint.first, &joint.second].into_iter().flatten();
        let ends: Vec<Uuid> = ends.map(|snap| snap.instance).collect();
        let own = |part: &Uuid| Self::assembly(cx).instance(*part).is_some();
        let filling = ends.iter().copied().find(|part| {
            own(part)
                && Self::pattern_of(cx, *part).is_none()
                && tool
                    .hole_joints(&[*part], built)
                    .iter()
                    .any(|by| by.joint == joint.id && by.free() > 0)
        });
        let on_copy = || {
            let part = ends.iter().copied().find(own)?;
            (!ends.iter().all(own)).then_some(part)
        };
        let selected = filling.or_else(on_copy);
        if selected.is_some() {
            Self::select_instance(cx, selected);
        }
    }

    pub(crate) fn set_pattern_joint(&mut self, cx: &mut Cx<'_>, joint: Uuid) {
        let Some(by) = self.seen_holes().iter().find(|j| j.joint == joint) else {
            return;
        };
        let edits = Self::tool(&cx.read()).with_pattern_joint(by);
        self.edit_draft(cx, None, edits);
    }

    /// Cancels the drafted pattern, which Undo opens again, and opens a joint of its first part.
    pub(crate) fn join_pattern_part(&mut self, cx: &mut Cx<'_>) {
        let part = Self::draft_pattern(&cx.read()).and_then(|p| p.parts.first().copied());
        self.cancel_keeping(cx);
        let read = cx.read();
        Self::select_instance(
            &read,
            part.filter(|id| Self::assembly(&read).instance(*id).is_some()),
        );
        self.add_joint(cx);
    }

    /// The status line of an error of the drafted pattern.
    pub(crate) fn pattern_status(
        &self,
        cx: &ViewCx<'_>,
        error: PatternError,
    ) -> icara::StatusLine<'static, Message> {
        let join = (Self::assembly(cx).instances().len() >= 2)
            .then_some(Message::Draft(DraftMessage::JoinPatternPart));
        match error {
            PatternError::NoJoint => {
                let names = Self::draft_pattern(cx).map_or_default(|p| Self::copied_names(cx, p));
                let part = match names.as_slice() {
                    [name] => name,
                    _ => "one of the parts",
                };
                icara::StatusLine::warning(format!("Join {part} to one of the holes first."))
                    .action("Joint", join)
            }
            PatternError::JointGone if self.seen_holes().is_empty() => {
                icara::StatusLine::error(error.to_string()).action("Joint", join)
            }
            _ => icara::StatusLine::error(error.to_string()),
        }
    }

    /// Opens the dialog of a committed pattern.
    pub(crate) fn edit_pattern(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        let Some(pattern) = Self::tool(&cx.read()).pattern_to_edit(id) else {
            return;
        };
        self.picker = None;
        self.close_analysis(&cx.read());
        self.open_draft(cx, DraftItem::Pattern(pattern), false, false);
    }

    /// The copied parts as the view marks them, a copied pattern by all it places.
    fn pattern_marks(pattern: &InstancePattern, built: &BuiltAssembly) -> Vec<Uuid> {
        let mut marks = Vec::new();
        for part in &pattern.parts {
            let copies: Vec<Uuid> = built
                .copies
                .iter()
                .filter(|c| c.pattern == *part)
                .map(|c| c.id)
                .collect();
            if copies.is_empty() {
                marks.push(*part);
            } else {
                marks.extend(copies);
            }
        }
        marks
    }

    /// What the dialog keeps beside its draft, read off a draft that came back from the recovery
    /// file or in a reopened tab.
    pub(crate) fn kept_pattern_dialog(
        &mut self,
        cx: &ViewCx<'_>,
        built: &BuiltAssembly,
    ) -> &PatternDialog {
        self.pattern_dialog
            .get_or_insert_with(|| Self::tool(cx).kept_pattern_dialog(built))
    }

    /// Sends clicks in the view to `field` of the Pattern dialog.
    pub(crate) fn activate_pattern_field(&mut self, cx: &ViewCx<'_>, field: PatternField) {
        let Some(pattern) = Self::draft_pattern(cx) else {
            return;
        };
        self.pattern_field = Some(field);
        self.shown_parts = match self.built(cx) {
            Some(built) if field == PatternField::Parts => Self::pattern_marks(pattern, &built),
            _ => Vec::new(),
        };
        let marks = self.shown_parts.clone();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.view.selected = Shared::default();
                s.view.clear_parts();
                s.view.selected_parts = marks;
                s.inbox.pick_mode = match field {
                    PatternField::Parts => PickMode::Parts,
                    PatternField::Axis => PickMode::Axis,
                };
                s.inbox.axis_on_parts = field == PatternField::Axis;
                s.view.axis_hover = None;
                s.outbox
                    .withdraw(|r| matches!(r, ViewRequest::AxisPicked(_)));
            });
    }

    pub(crate) fn deactivate_pattern_field(&mut self, cx: &ViewCx<'_>) {
        if self.pattern_field.take().is_none() {
            return;
        }
        self.shown_parts.clear();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = PickMode::Normal;
                s.inbox.axis_on_parts = false;
                s.view.clear_parts();
                s.view.axis_hover = None;
                s.view.hovered = None;
                s.view.hovered_piece = None;
            });
    }

    /// Turns `field` on, or off while it is on.
    pub(crate) fn toggle_pattern_field(&mut self, cx: &ViewCx<'_>, field: PatternField) {
        if self.pattern_field == Some(field) {
            self.deactivate_pattern_field(cx);
        } else {
            self.activate_pattern_field(cx, field);
        }
    }

    /// Takes what was clicked in the view into the active field of the Pattern dialog.
    pub(crate) fn sync_pattern_field(&mut self, cx: &mut Cx<'_>) {
        let Some(field) = self.pattern_field else {
            self.sync_left_out(cx);
            return;
        };
        if Self::draft_pattern(&cx.read()).is_none() {
            self.deactivate_pattern_field(&cx.read());
            return;
        }
        match field {
            PatternField::Parts => self.sync_pattern_parts(cx),
            PatternField::Axis => self.sync_pattern_axis(cx),
        }
    }

    /// Leaves out the copy of the drafted pattern clicked while no field picks.
    fn sync_left_out(&mut self, cx: &mut Cx<'_>) {
        let read = cx.read();
        let Some((pattern, built)) = Self::draft_pattern(&read).zip(self.built(&read)) else {
            return;
        };
        let Some(part) = Self::selected_part(&read) else {
            return;
        };
        let own = built
            .copies
            .iter()
            .any(|c| c.id == part && c.pattern == pattern.id);
        let edits = if own {
            Self::tool(&read).leave_out(&[part], &built)
        } else {
            Vec::new()
        };
        Self::select_instance(&read, None);
        self.edit_draft(cx, None, edits);
    }

    /// Fills the places the drafted pattern leaves out again.
    pub(crate) fn restore_places(&mut self, cx: &mut Cx<'_>) {
        let read = cx.read();
        let edits = Self::draft_pattern(&read)
            .zip(self.built(&read))
            .map_or_default(|(pattern, built)| Self::tool(&read).restore_places(pattern, &built));
        self.edit_draft(cx, None, edits);
    }

    /// The pattern of the selected copies, when leaving them out would leave it none.
    pub(crate) fn emptied_pattern(&self, cx: &ViewCx<'_>) -> Option<Uuid> {
        emptied_pattern(&Self::selected_parts(cx), &*self.built(cx)?)
    }

    /// Whether the pattern of `copy` keeps other copies when it is left out. Its last one goes with
    /// the pattern instead.
    pub(crate) fn can_leave_out(&self, cx: &ViewCx<'_>, copy: Uuid) -> bool {
        self.built(cx)
            .is_some_and(|built| emptied_pattern(&[copy], &built).is_none())
    }

    /// Whether copies are selected and nothing else.
    pub(crate) fn only_copies_selected(&self, cx: &ViewCx<'_>) -> bool {
        let selected = Self::selected_parts(cx);
        self.built(cx).is_some_and(|built| {
            let copy = |id: &Uuid| built.copies.iter().any(|c| c.id == *id);
            !selected.is_empty() && selected.iter().all(copy)
        })
    }

    /// The parts selected as a whole, or the one part a face or edge is selected on.
    fn selected_parts(cx: &ViewCx<'_>) -> Vec<Uuid> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        let selected = state.map_or_default(|s| s.view.selected_parts.clone());
        if selected.is_empty() {
            Self::selected_part(cx).into_iter().collect()
        } else {
            selected
        }
    }

    /// Records `edits` as one undo step, keeping the names of what they delete.
    pub(crate) fn commit_copies(cx: &mut Cx<'_>, edits: Vec<AssemblyTransaction>) {
        if edits.is_empty() {
            return;
        }
        Self::remember_names(cx);
        Self::commit(cx, |data, cb| {
            for edit in edits {
                data.apply_persistent(edit, cb);
            }
        });
    }

    /// Makes copies parts of their own by `edits`, saying of `name`, the copy or the pattern, when
    /// no joint holds them to the parts there were.
    fn commit_own_parts(&self, cx: &mut Cx<'_>, name: &str, edits: Vec<AssemblyTransaction>) {
        let read = cx.read();
        let Some(built) = self.built(&read) else {
            return;
        };
        let own = edits.iter().filter_map(|edit| match edit {
            AssemblyTransaction::AddInstance(instance) => Some(instance.id),
            _ => None,
        });
        let own: Vec<Uuid> = own.collect();
        let hanging = Self::tool(&read).joined_to(&own, &built);
        let letting_go = Self::tool(&read).letting_go(&edits, &built);
        let new = edits.iter().filter_map(|edit| match edit {
            AssemblyTransaction::AddJoint(joint) => Some(joint),
            _ => None,
        });
        let works = |j: &&Joint| built.joint_errors.iter().all(|(id, _)| *id != j.id);
        let joints = Self::assembly(&read).joints().iter().filter(works);
        let joints: Vec<[Uuid; 2]> = joints
            .chain(new)
            .filter_map(|j| Some([j.first.as_ref()?.instance, j.second.as_ref()?.instance]))
            .collect();
        let mut free: HashSet<Uuid> = own.iter().chain(&hanging).copied().collect();
        let mut held = true;
        while held {
            held = false;
            for [first, second] in &joints {
                if free.contains(first) != free.contains(second) {
                    held |= free.remove(first) || free.remove(second);
                }
            }
        }
        let taken = hanging.iter().any(|part| free.contains(part));
        let mut notice = match own.iter().filter(|part| free.contains(part)).count() {
            0 => None,
            1 if taken => Some(format!(
                "{name} is a part of its own now. What is joined to it moves with it."
            )),
            1 => Some(format!(
                "{name} is a part of its own now. No joint holds it."
            )),
            n if taken => Some(format!(
                "{name}: {n} parts of their own now. What is joined to them moves with them."
            )),
            n => Some(format!(
                "{name}: {n} parts of their own now. No joint holds them to other parts."
            )),
        };
        if !letting_go.is_empty() {
            let names: Vec<String> = letting_go.into_iter().map(|joint| joint.name).collect();
            let (verb, its) = if names.len() == 1 {
                ("holds", "its")
            } else {
                ("hold", "their")
            };
            let moves = format!(
                "{} {verb} {its} parts at another angle or offset now, set by an expression or a limit.",
                and_list(&names)
            );
            notice =
                Some(notice.map_or_else(|| moves.clone(), |notice| format!("{notice} {moves}")));
        }
        Self::commit_copies(cx, edits);
        if let Some(notice) = notice {
            cx.request(workspace::Request::Notice(notice));
        }
    }

    fn sync_pattern_parts(&mut self, cx: &mut Cx<'_>) {
        let read = cx.read();
        let Some(picks) = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.view.selected_parts.clone())
        else {
            return;
        };
        let (Some(built), Some(pattern)) = (self.built(&read), Self::draft_pattern(&read)) else {
            return;
        };
        let shown = &self.shown_parts;
        let clicked: Vec<Uuid> = picks
            .iter()
            .filter(|p| !shown.contains(p))
            .chain(shown.iter().filter(|p| !picks.contains(p)))
            .copied()
            .collect();
        if clicked.is_empty() {
            // Undo in the dialog or a build that landed changed what the parts mark.
            if Self::pattern_marks(pattern, &built) != *shown {
                self.activate_pattern_field(&read, PatternField::Parts);
            }
            return;
        }
        let dialog = self.kept_pattern_dialog(&read, &built);
        let edits = Self::tool(&read).toggle_parts(dialog, &clicked, &built);
        self.take_pattern_pick(cx, edits);
        self.activate_pattern_field(&cx.read(), PatternField::Parts);
    }

    fn sync_pattern_axis(&mut self, cx: &mut Cx<'_>) {
        let picked = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .take(|request| match request {
                        ViewRequest::AxisPicked(axis) => Some(axis.clone()),
                        _ => None,
                    })
                    .pop()
            })
            .flatten();
        let read = cx.read();
        let Some(axis) = picked
            .zip(Self::shown_model(&read))
            .and_then(|(candidate, model)| candidate.pattern_axis(&model))
        else {
            return;
        };
        self.set_pattern_axis(cx, axis);
    }

    /// Runs the drafted pattern along or about `axis`, which ends picking it.
    fn set_pattern_axis(&mut self, cx: &mut Cx<'_>, axis: PatternAxis) {
        let read = cx.read();
        let Some(built) = self.built(&read) else {
            return;
        };
        let dialog = self.kept_pattern_dialog(&read, &built);
        let edits = Self::tool(&read).with_pattern_axis(dialog, axis, &built);
        if self.take_pattern_pick(cx, edits) && self.pattern_field == Some(PatternField::Axis) {
            self.deactivate_pattern_field(&cx.read());
        }
    }

    /// Commits the edits of a pick, or says why the dialog refuses it. Whether it was taken.
    fn take_pattern_pick(
        &mut self,
        cx: &mut Cx<'_>,
        edits: Result<Vec<AssemblyTransaction>, PatternRefusal>,
    ) -> bool {
        match edits {
            Ok(edits) => {
                self.edit_draft(cx, None, edits);
                true
            }
            Err(refusal) => {
                let message = icara::pointer::tap_word(refusal.message());
                cx.request(workspace::Request::Notice(message.into()));
                false
            }
        }
    }

    pub(crate) fn set_pattern_world_axis(&mut self, cx: &mut Cx<'_>, axis: WorldAxis) {
        self.set_pattern_axis(cx, PatternAxis::world(axis));
    }

    /// Empties `field` and picks into it.
    pub(crate) fn clear_pattern_field(&mut self, cx: &mut Cx<'_>, field: PatternField) {
        let read = cx.read();
        let edits = match (field, self.built(&read)) {
            (PatternField::Parts, _) => Self::tool(&read).clear_parts(),
            (PatternField::Axis, Some(built)) => {
                let dialog = self.kept_pattern_dialog(&read, &built);
                Self::tool(&read).clear_pattern_axis(dialog, &built)
            }
            (PatternField::Axis, None) => return,
        };
        self.edit_draft(cx, None, edits);
        self.activate_pattern_field(&cx.read(), field);
    }

    /// Switches the drafted pattern to `ty`, picking its axis while that is an origin axis.
    pub(crate) fn set_pattern_type(&mut self, cx: &mut Cx<'_>, ty: PatternType) {
        let read = cx.read();
        let Some(built) = self.built(&read) else {
            return;
        };
        let dialog = self.kept_pattern_dialog(&read, &built);
        let edits = Self::tool(&read).with_pattern_type(dialog, ty, &built);
        self.numbers.clear();
        self.number_target = None;
        self.edit_draft(cx, None, edits);
        let read = cx.read();
        let waits = Self::draft_pattern(&read)
            .filter(|p| !p.parts.is_empty())
            .map(|p| p.kind.axis().map(|axis| axis.on.is_none()));
        match waits {
            Some(Some(true)) => self.activate_pattern_field(&read, PatternField::Axis),
            Some(None) => self.deactivate_pattern_field(&read),
            _ => {}
        }
    }

    pub(crate) fn toggle_pattern_flip(&mut self, cx: &mut Cx<'_>) {
        let edits = Self::tool(&cx.read()).flipped_pattern();
        self.edit_draft(cx, None, edits);
    }

    /// Shows the axis of the drafted pattern in the view, and outlines the parts it copies while
    /// clicks go elsewhere.
    pub(crate) fn sync_pattern_view(&self, cx: &ViewCx<'_>) {
        #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
        let vector = |v: [f64; 3]| glam::Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32);
        let shown: Vec<ShownAxis> = Self::draft_pattern(cx)
            .zip(self.built(cx))
            .and_then(|(pattern, built)| {
                let axis = pattern.kind.axis()?;
                axis.line(&built.model.occurrences).ok()
            })
            .map(|(origin, direction)| ShownAxis {
                origin: vector(origin.coords.into()),
                direction: vector(direction.into_inner().into()),
            })
            .into_iter()
            .collect();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.shown_axes != shown {
                    s.inbox.shown_axes = shown;
                }
            });
    }

    /// The parts outlined for the open Pattern dialog, `None` while none is open.
    pub(crate) fn pattern_outlined(&self, cx: &ViewCx<'_>) -> Option<Vec<Uuid>> {
        let pattern = Self::draft_pattern(cx)?;
        let marks = self.pattern_field != Some(PatternField::Parts);
        Some(
            self.built(cx)
                .filter(|_| marks)
                .map_or_default(|built| Self::pattern_marks(pattern, &built)),
        )
    }

    /// The names of what `pattern` copies: instances, and patterns by their own name.
    pub(crate) fn copied_names(cx: &ViewCx<'_>, pattern: &InstancePattern) -> Vec<String> {
        let assembly = Self::assembly(cx);
        pattern
            .parts
            .iter()
            .map(|part| {
                assembly.pattern(*part).map_or_else(
                    || Self::instance_name(cx, *part),
                    |copied| copied.name.clone(),
                )
            })
            .collect()
    }

    /// What the axis field shows: an origin axis, or the part holding the edge or face.
    fn axis_summary(cx: &ViewCx<'_>, axis: &PatternAxis) -> String {
        let what = match &axis.reference {
            AxisRef::World(axis) => return format!("{} axis", axis_name(*axis)),
            AxisRef::Edge(_) => "edge",
            AxisRef::Face(_) => "face",
            AxisRef::Datum(_) | AxisRef::DatumAxis(_) => "datum",
            AxisRef::SketchLine { .. } => "line",
        };
        axis.on.map_or_else(
            || what.to_owned(),
            |on| format!("{}, {what}", Self::instance_name(cx, on)),
        )
    }

    /// The line under the dialog naming what the active field waits for.
    pub(crate) fn pattern_prompt(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let pattern = Self::draft_pattern(cx)?;
        let Some(field) = self.pattern_field else {
            return (!self.copies_of(cx, pattern.id).is_empty())
                .then_some("Click a copy to leave it out.");
        };
        match (field, PatternType::of(&pattern.kind)) {
            (PatternField::Parts, _) => Some("Click the parts to copy."),
            (PatternField::Axis, PatternType::Linear) => {
                Some("Click a straight edge, a flat face or an origin axis.")
            }
            (PatternField::Axis, PatternType::Circular) => {
                Some("Click a round edge, a round face or an origin axis.")
            }
            (PatternField::Axis, PatternType::Holes) => None,
        }
    }

    pub(crate) fn pattern_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        pattern: &InstancePattern,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row};
        let current = PatternType::of(&pattern.kind);
        let mut types = row![];
        for ty in PatternType::ALL {
            types = types.push(icara::segment_button(
                ty.label(),
                current == ty,
                Some(Message::Draft(DraftMessage::SetPatternType(ty))),
            ));
        }
        let field = |field, label, summary, placeholder| {
            icara::selection_field(label, summary, placeholder)
                .active(self.pattern_field == Some(field))
                .on_activate(Message::Draft(DraftMessage::ActivatePattern(field)))
                .on_clear(Message::Draft(DraftMessage::ClearPattern(field)))
        };
        let parts = (!pattern.parts.is_empty()).then(|| Self::copied_names(cx, pattern).join(", "));
        let mut fields = column![
            icara::caption("Type", types),
            field(PatternField::Parts, "Parts", parts, "Pick a part"),
        ]
        .spacing(6);
        if let Some((axis, label)) = pattern.kind.axis().zip(current.axis_label()) {
            let mut origin = row![];
            for (at, world) in [WorldAxis::X, WorldAxis::Y, WorldAxis::Z]
                .into_iter()
                .enumerate()
            {
                origin = origin.push(icara::colored_segment_button(
                    axis_name(world),
                    axis_color(at),
                    axis.reference == AxisRef::World(world),
                    Some(Message::Draft(DraftMessage::SetPatternAxis(world))),
                ));
            }
            fields = fields.push(
                column![
                    field(
                        PatternField::Axis,
                        label,
                        Some(Self::axis_summary(cx, axis)),
                        "Pick an edge or face",
                    ),
                    icara::caption(
                        "Origin axis",
                        row![
                            origin,
                            icara::segment_button(
                                "Flip",
                                axis.flip,
                                Some(Message::Draft(DraftMessage::ToggleFlip)),
                            ),
                        ]
                        .spacing(8),
                    ),
                ]
                .spacing(3),
            );
        }
        if let InstancePatternKind::Holes { joint } = pattern.kind {
            fields = self
                .hole_fields(cx, pattern, joint)
                .fold(fields, iced::widget::Column::push);
        }
        for number in pattern.kind.numbers().iter().copied().map(Number::from) {
            let input = self.number_field(cx, number);
            fields = fields.push(if number == Number::Count {
                icara::short_end(input)
            } else {
                input
            });
        }
        if let Some(line) = self.taken_out_line(cx) {
            fields = fields.push(iced::widget::text(line).size(icara::theme::TEXT_SMALL));
        }
        fields.into()
    }

    /// Which parts taken out of the drafted pattern keep a place it would fill.
    fn taken_out_line(&self, cx: &ViewCx<'_>) -> Option<String> {
        let parts = &self.holes.as_ref()?.taken_out;
        let names = || parts.iter().map(|part| Self::instance_name(cx, *part));
        match parts.len() {
            0 => None,
            1 => names()
                .next()
                .map(|name| format!("{name} was taken out and keeps its place.")),
            2 | 3 => {
                let names = and_list(&names().collect::<Vec<_>>());
                Some(format!("{names} were taken out and keep their places."))
            }
            n => Some(format!("{n} parts were taken out and keep their places.")),
        }
    }

    /// How many places `pattern` leaves out, with a button filling them again.
    pub(crate) fn left_out_line(
        &self,
        pattern: &InstancePattern,
    ) -> Option<icara::StatusLine<'static, Message>> {
        let left_out = self.holes.as_ref()?.left_out;
        (left_out > 0 && !pattern.skipped.is_empty()).then(|| {
            icara::StatusLine::info(format!("{left_out} left out"))
                .action("Restore", Some(Message::Draft(DraftMessage::RestorePlaces)))
        })
    }

    /// The part whose holes the drafted pattern fills by `joint`, to choose from where its parts sit
    /// in several, and how many holes and copies there are.
    fn hole_fields<'a>(
        &self,
        cx: &ViewCx<'a>,
        pattern: &InstancePattern,
        joint: Option<Uuid>,
    ) -> impl Iterator<Item = iced::Element<'a, Message>> {
        use iced::widget::{row, text};
        let count = |n: usize, one: &str, many: &str| match n {
            1 => format!("1 {one}"),
            n => format!("{n} {many}"),
        };
        let sets = hole_sets(self.seen_holes(), joint);
        let holder = |by: &HoleJoint| {
            let name = Self::instance_name(cx, by.holder);
            let of_same = |set: &&&HoleJoint| set.holder == by.holder;
            if sets.iter().filter(of_same).count() > 1 {
                format!("{name}, {}", count(by.others.len() + 1, "hole", "holes"))
            } else {
                name
            }
        };
        let holders = match sets.as_slice() {
            [] => None,
            [by] if joint == Some(by.joint) => Some(
                text(format!("Holes in: {}", holder(by)))
                    .size(icara::theme::TEXT_SMALL)
                    .into(),
            ),
            _ => {
                let mut choices = row![].spacing(3);
                for by in &sets {
                    choices = choices.push(icara::segment_button(
                        holder(by),
                        joint == Some(by.joint),
                        Some(Message::Draft(DraftMessage::SetPatternJoint(by.joint))),
                    ));
                }
                Some(icara::caption(
                    "Holes in",
                    choices.wrap().vertical_spacing(3),
                ))
            }
        };
        let summary = self
            .seen_holes()
            .iter()
            .find(|by| joint == Some(by.joint))
            .map(|by| {
                let skipped =
                    |key: &&CopyKey| pattern.skipped.contains(key) || by.held.contains(key);
                let left = by.others.iter().filter(skipped).count();
                let mut line = count(by.others.len() + 1, "hole", "holes");
                if by.fits() {
                    let copies = by.others.len() - left;
                    line = format!("{line}, {}", count(copies, "copy", "copies"));
                }
                let left_out = self.holes.as_ref().map_or(0, |h| h.left_out);
                let filled = left.saturating_sub(left_out);
                if by.fits() && filled > 0 {
                    line = format!("{line}, {filled} filled already");
                }
                text(line).size(icara::theme::TEXT_SMALL).into()
            });
        holders.into_iter().chain(summary)
    }

    /// Why the pattern `id` places no copies or which of its expressions does not evaluate.
    pub(crate) fn pattern_error(&self, cx: &ViewCx<'_>, id: Uuid) -> Option<String> {
        let built = self.built(cx)?;
        let placing = built.pattern_errors.iter().filter(|(p, _)| *p == id);
        let typed = built.input_errors.iter().filter(|(p, _)| *p == id);
        let lines: Vec<String> = placing
            .map(|(_, e)| e.to_string())
            .chain(typed.map(|(_, e)| e.to_string()))
            .collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// That the axis of `pattern` was found by its position, `None` while it was not.
    pub(crate) fn pattern_warning(
        &self,
        cx: &ViewCx<'_>,
        pattern: &InstancePattern,
    ) -> Option<String> {
        self.built(cx)?
            .pattern_warnings
            .contains(&pattern.id)
            .then(|| PatternType::of(&pattern.kind).found_by_position())
    }

    /// What the row of `pattern` notes beside its name, "6 x Leg", `None` without parts.
    pub(crate) fn pattern_note(
        &self,
        cx: &ViewCx<'_>,
        pattern: &InstancePattern,
    ) -> Option<String> {
        let built = self.built(cx);
        let copies = built.iter().flat_map(|b| b.copies.iter());
        let mut places: Vec<&CopyKey> = Vec::new();
        for copy in copies.filter(|c| c.pattern == pattern.id) {
            if places.last() != Some(&&copy.key) {
                places.push(&copy.key);
            }
        }
        let places = places.len() + 1;
        let names = and_list(&Self::copied_names(cx, pattern));
        (!pattern.parts.is_empty()).then(|| match places {
            1 => format!("{names}, no copies"),
            places => format!("{places} x {names}"),
        })
    }

    /// The patterns whose rows go below the row of `part`, an instance or a pattern: those whose
    /// first part still there it is.
    fn patterns_below<'p>(
        patterns: &'p [InstancePattern],
        instances: &[Instance],
        part: Uuid,
    ) -> Vec<&'p InstancePattern> {
        let there = |id: &Uuid| {
            instances.iter().any(|i| i.id == *id) || patterns.iter().any(|p| p.id == *id)
        };
        patterns
            .iter()
            .filter(|p| p.id != part && p.parts.iter().find(|id| there(id)) == Some(&part))
            .collect()
    }

    /// The patterns of `patterns` in the order of their rows, each with the instance whose row
    /// they follow, `None` for one without a part.
    pub(crate) fn pattern_places(
        patterns: &[InstancePattern],
        instances: &[Instance],
    ) -> Vec<(Option<Uuid>, Uuid)> {
        let mut rows = Vec::new();
        for instance in instances {
            let mut below: Vec<Uuid> = Self::patterns_below(patterns, instances, instance.id)
                .iter()
                .map(|p| p.id)
                .rev()
                .collect();
            while let Some(id) = below.pop() {
                if rows.iter().any(|(_, row)| *row == id) {
                    continue;
                }
                rows.push((Some(instance.id), id));
                let nested = Self::patterns_below(patterns, instances, id);
                below.extend(nested.iter().map(|p| p.id).rev());
            }
        }
        for pattern in patterns {
            if rows.iter().all(|(_, row)| *row != pattern.id) {
                rows.push((None, pattern.id));
            }
        }
        rows
    }

    /// The row of `pattern`, with those of its copies while it is open.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn pattern_rows<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        pattern: &InstancePattern,
        instances: &[Instance],
        selected: &HashSet<Uuid>,
    ) -> Vec<iced::Element<'a, Message>> {
        use iced::widget::{container, row, text};
        let id = pattern.id;
        let exporting = self.export.is_some();
        let target = RowTarget::Pattern(id);
        let keyed = target.clone();
        let open = self.open_patterns.contains(&id);
        let built = self.built(cx);
        let copies: Vec<&PlacedCopy> = built
            .iter()
            .flat_map(|b| b.copies.iter())
            .filter(|c| c.pattern == id)
            .collect();
        let whole = !copies.is_empty() && copies.iter().all(|c| selected.contains(&c.id));
        let note = self.pattern_note(cx, pattern);
        let name = self.name_cell(&target, pattern.name.clone(), note);
        let eye = icara::eye_toggle(
            self.copies_hidden(cx, id),
            (!copies.is_empty()).then_some(Message::Row(RowMessage::ToggleCopies(id))),
        );
        let error = self.pattern_error(cx, id);
        let warning = self.pattern_warning(cx, pattern);
        let line = icara::tree_row(
            icara::RowIcon::Icon(icon(PatternType::of(&pattern.kind))),
            name,
        )
        .trailing(eye)
        .error(error.is_some())
        .warning(error.is_none() && warning.is_some())
        .state(if Self::draft_pattern(cx).is_some_and(|p| p.id == id) {
            icara::RowState::Draft
        } else {
            icara::RowState::Normal
        })
        .selected(whole || (!exporting && self.params.shown_uses.contains(&id)))
        .on_press(Message::Row(RowMessage::SelectPattern(id)))
        .toggles(exporting)
        .on_double_click(Message::Row(RowMessage::EditPattern(id)))
        .on_key(move |key| crate::panels::row_key(&keyed, key))
        .on_right_press(move |at| Message::OpenMenu(target.clone(), at));
        let mut rows: Vec<iced::Element<'a, Message>> = vec![row![
            icara::gutter_chevron(open, Message::Row(RowMessage::TogglePattern(id))),
            with_tip(line, error.or(warning)),
        ]
        .align_y(iced::Alignment::Center)
        .into()];
        if !open {
            return rows;
        }
        let Some(built) = &built else {
            return rows;
        };
        let hidden = &Self::session(cx).hidden;
        let placed: HashMap<Uuid, _> = (built.model.occurrences.iter())
            .map(|o| (o.id, o))
            .collect();
        for copy in copies {
            let Some(occurrence) = placed.get(&copy.id) else {
                continue;
            };
            let glyph = instances
                .iter()
                .find(|i| i.id == copy.of)
                .and_then(|i| cx.shared.kinds.of(cx.view.module_of(i.source)?));
            let of = copy.of;
            let target = RowTarget::Copy(copy.id);
            let keyed = target.clone();
            // The last copy left goes with its pattern.
            let delete = if self.can_leave_out(cx, copy.id) {
                RowMessage::LeaveOut(copy.id)
            } else {
                RowMessage::DeletePattern(id)
            };
            let eye = icara::eye_toggle(
                hidden.contains(&copy.id),
                Some(Message::Row(RowMessage::ToggleHidden(copy.id))),
            );
            let line = icara::tree_row(
                icara::RowIcon::Icon(Kind::placeholder(glyph)),
                icara::NameCell::Label(occurrence_name(cx.view, instances, occurrence)),
            )
            .trailing(eye)
            .selected(selected.contains(&copy.id))
            .on_press(Message::Row(RowMessage::Select(copy.id)))
            .toggles(exporting)
            .on_double_click(Message::Row(RowMessage::Open(of)))
            .on_key(move |key| match key {
                Key::Named(Named::Delete | Named::Backspace) => Some(Message::Row(delete.clone())),
                _ => crate::panels::row_key(&keyed, key),
            })
            .on_right_press(move |at| Message::OpenMenu(target.clone(), at));
            rows.extend(self.row_with_inside(cx, copy.id, ROW_INDENT, line.into()));
        }
        if rows.len() == 1 && self.pattern_error(cx, id).is_none() {
            rows.push(
                container(
                    text("No copies")
                        .size(icara::theme::TEXT_SMALL)
                        .color(icara::theme::DISABLED_INK),
                )
                .padding(iced::Padding {
                    left: icara::timeline::GUTTER + ROW_INDENT + 6.0,
                    ..iced::Padding::ZERO
                })
                .into(),
            );
        }
        rows
    }

    /// "Pattern 1 copies it and will be deleted with its 7 copies.", one sentence per pattern of
    /// `going`.
    pub(crate) fn going_sentences(&self, cx: &ViewCx<'_>, going: &[Uuid]) -> Vec<String> {
        going
            .iter()
            .map(|pattern| {
                let name = Self::pattern_name(cx, *pattern);
                let with = match self.copies_of(cx, *pattern).len() {
                    0 => "with it".to_owned(),
                    1 => "with its copy".to_owned(),
                    n => format!("with its {n} copies"),
                };
                format!("{name} copies it and will be deleted {with}.")
            })
            .collect()
    }

    /// Row actions of patterns.
    pub(crate) fn update_pattern_row(&mut self, cx: &mut Cx<'_>, message: &RowMessage) {
        let editable = Self::draft(&cx.read()).is_none();
        match *message {
            RowMessage::SelectPattern(id) if self.pattern_field == Some(PatternField::Parts) => {
                Self::click_part_row(cx, self.copies_of(&cx.read(), id).first().copied());
            }
            RowMessage::SelectPattern(id) if !self.analysis.measuring() => {
                self.selected_joint = None;
                self.select_copies(&cx.read(), id);
            }
            RowMessage::TogglePattern(id) => {
                if !self.open_patterns.remove(&id) {
                    self.open_patterns.insert(id);
                }
            }
            RowMessage::ToggleCopies(id) => {
                let hidden = !self.copies_hidden(&cx.read(), id);
                let copies = self.copies_of(&cx.read(), id);
                Self::set_hidden(cx, &copies, hidden);
            }
            RowMessage::EditPattern(id) => self.edit_pattern(cx, id),
            RowMessage::LeaveOut(_) | RowMessage::LeaveOutSelected if editable => {
                let read = cx.read();
                let copies = match *message {
                    RowMessage::LeaveOut(id) => vec![id],
                    _ => Self::selected_parts(&read),
                };
                let edits = self.built(&read);
                let edits =
                    edits.map_or_default(|built| Self::tool(&read).leave_out(&copies, &built));
                self.commit_delete(cx, edits);
            }
            RowMessage::TakeOut(id) if editable => {
                let read = cx.read();
                let edits = self.built(&read);
                let edits = edits.map_or_default(|built| Self::tool(&read).take_out(&[id], &built));
                let name = Self::instance_name(&read, id);
                self.commit_own_parts(cx, &name, edits);
            }
            RowMessage::BreakUp(id) if editable => {
                let read = cx.read();
                let edits = self.built(&read);
                let edits = edits.map_or_default(|built| Self::tool(&read).break_up(id, &built));
                let name = Self::pattern_name(&read, id);
                self.commit_own_parts(cx, &name, edits);
            }
            RowMessage::DeletePattern(id) if editable => {
                if self.removal(&cx.read(), id).is_alone() {
                    self.commit_delete(cx, vec![AssemblyTransaction::RemovePattern(id)]);
                } else {
                    self.confirm_delete = Some(RowTarget::Pattern(id));
                    cx.request(workspace::Request::ShowView);
                }
            }
            _ => {}
        }
    }

    /// A press on the row of a part while the Parts field picks, taken like a click on the part.
    pub(crate) fn click_part_row(cx: &Cx<'_>, part: Option<Uuid>) {
        let Some(part) = part else {
            return;
        };
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let parts = &mut s.view.selected_parts;
                if let Some(index) = parts.iter().position(|p| *p == part) {
                    parts.remove(index);
                } else {
                    parts.push(part);
                }
            });
    }

    /// Entries of the menu of a pattern's row.
    pub(crate) fn pattern_menu(&self, cx: &ViewCx<'_>, id: Uuid) -> Vec<icara::MenuItem<Message>> {
        use icara::menu_item;
        let free = Self::draft(cx).is_none();
        let when = |message| free.then_some(Message::Row(message));
        let hidden = self.copies_hidden(cx, id);
        vec![
            menu_item(
                "Rename",
                when(RowMessage::StartRename(RowTarget::Pattern(id))),
            ),
            menu_item("Edit", when(RowMessage::EditPattern(id))),
            menu_item(
                if hidden { "Show copies" } else { "Hide copies" },
                (!self.copies_of(cx, id).is_empty())
                    .then_some(Message::Row(RowMessage::ToggleCopies(id))),
            ),
            menu_item(
                "Break up",
                (!self.copies_of(cx, id).is_empty())
                    .then(|| when(RowMessage::BreakUp(id)))
                    .flatten(),
            ),
            menu_item("Delete", when(RowMessage::DeletePattern(id))).shortcut("Del"),
        ]
    }

    /// Entries of the menu of a copy's row.
    pub(crate) fn copy_menu(
        &self,
        cx: &ViewCx<'_>,
        id: Uuid,
        in_view: bool,
    ) -> Vec<icara::MenuItem<Message>> {
        use icara::menu_item;
        let Some(copy) = self
            .built(cx)
            .and_then(|b| b.copies.iter().find(|c| c.id == id).cloned())
        else {
            return Vec::new();
        };
        let free = Self::draft(cx).is_none();
        let when = |message| free.then_some(Message::Row(message));
        let hidden = Self::session(cx).hidden.contains(&id);
        let edit = Self::edit_item(cx, &[id]);
        let open = Self::open_item(copy.of);
        let (mut items, last) = if in_view {
            (vec![edit, open], Vec::new())
        } else {
            (Vec::new(), vec![open, edit])
        };
        items.push(menu_item(
            if hidden { "Show" } else { "Hide" },
            Some(Message::Row(RowMessage::ToggleHidden(id))),
        ));
        if self.can_leave_out(cx, id) {
            items.push(menu_item("Leave out", when(RowMessage::LeaveOut(id))).shortcut("Del"));
        }
        items.extend([
            menu_item("Take out of pattern", when(RowMessage::TakeOut(id))),
            menu_item("Edit pattern", when(RowMessage::EditPattern(copy.pattern))),
        ]);
        items.extend(last);
        items
    }
}

//! The Design panel: the step timeline with its cursor, row menu, and
//! inline rename.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::session_data::StepDraft;
use workspace::Read;

use crate::parts_panel::PanelMessage;
use crate::row_selection::RowSelection;
use crate::step_kind::StepKind;
use crate::step_kind::{step_icon, step_kind};
use icara::{menu_item, menu_separator, RailMark, RowState};
use modeling_module::body::PartId;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{ModelingTransaction, Step};
use modeling_module::session_data::{Rollback, SessionChange};
use modeling_module::topo::name::NameTag;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
use uuid::Uuid;

/// Widget id of the inline rename field, focused when a rename starts.
pub const RENAME_FIELD: &str = "inline-rename";

/// What an inline rename edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameTarget {
    Step(Uuid),
    Part(PartId),
}

/// An inline rename in progress.
#[derive(Debug, Clone)]
pub struct Renaming {
    pub target: RenameTarget,
    pub text: String,
}

/// What an open popup menu belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuTarget {
    Step(Uuid),
    Part(PartId),
    Parameter(String),
    /// A material in the list of the Material dialog.
    Material(Uuid),
}

/// Keys the Design panel handles while it has focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeKey {
    Up,
    Down,
    /// Shift+Up and Shift+Down grow or shrink the selection.
    GrowUp,
    GrowDown,
    Edit,
    Rename,
    Delete,
    ToggleVisibility,
}

/// Steps shown with an eye: reference geometry rather than bodies.
pub const fn has_eye(kind: StepKind) -> bool {
    matches!(kind, StepKind::Sketch | StepKind::Datum | StepKind::Image)
}

const DESIGN_SCROLL: iced::widget::Id = iced::widget::Id::new("design-scroll");

/// Step messages, see `PartWorkspace::update_tree`.
#[derive(Debug, Clone)]
pub enum StepMessage {
    SelectRow(Uuid),
    /// Adds a row to the selection or takes it out.
    ToggleRow(Uuid),
    /// Selects the rows from the last one clicked to this one.
    SelectRowsTo(Uuid),
    /// Keeps the selection with this row while the next presses add rows or take them out.
    SelectMore(Uuid),
    /// Ends `SelectMore` with the rows selected.
    DoneSelecting,
    ClearRowSelection,
    /// A press outside the timeline, at this window position.
    PressOutside(iced::Point),
    /// A tap outside the Design panel while `SelectMore` is on.
    TapOutside,
    EditStep(Uuid),
    /// The timeline cursor was dragged to the gap after this many steps.
    CursorDrag(usize),
    /// The timeline cursor drag let go.
    CursorDropped,
    /// A timeline row dragged from one gap to another, counted in steps.
    ReorderStep(usize, usize),
    /// Sets whether the walk skips these steps.
    Suppress(Vec<Uuid>, bool),
    /// Closes the eyes of these steps, or opens them for `false`.
    HideSteps(Vec<Uuid>, bool),
    /// Deletes the steps of the selected rows.
    DeleteStep,
    ConfirmDeleteStep,
    CancelDeleteStep,
    StartRename(RenameTarget),
    RenameInput(String),
    CommitRename,
    SetRollback(Rollback),
    TreeKey(TreeKey),
    /// The pointer entered or left the timeline.
    HoverTimeline(bool),
    /// The pointer entered or left the row of a step.
    HoverRow(Uuid, bool),
    /// A drag near the edge of the visible steps scrolls them by this many pixels.
    EdgeScroll(f32),
    /// The steps came on screen, as with the opened drawer.
    TreeShown,
    AcceptStep,
    CancelStep,
}

/// The steps the Design tree last scrolled to, so it does so once for each.
#[derive(Default)]
pub struct ShownRows {
    draft: Option<Uuid>,
    picked: Vec<Uuid>,
}

impl PartWorkspace {
    /// Opens a row menu, except a step's while a dialog keeps the tree fixed.
    pub(crate) fn open_menu(
        &mut self,
        cx: &ViewCx<'_>,
        target: &MenuTarget,
        position: iced::Point,
    ) {
        if let MenuTarget::Step(id) = target {
            if Self::draft(cx).is_some() {
                return;
            }
            if self.rows.contains(*id) {
                self.tree_focused = true;
                self.clear_parameter_selection();
            } else {
                if self.rows.more() {
                    self.rows.add(*id);
                } else {
                    self.rows = RowSelection::only(*id);
                }
                self.take_selection(cx);
            }
        }
        self.menu = Some((target.clone(), position));
        self.menu_submenu = None;
    }

    /// The step of the selected row, `None` while several or none are selected.
    pub(crate) fn selected_row(&self, cx: &ViewCx<'_>) -> Option<Uuid> {
        self.rows.one(Self::persistent(cx).steps())
    }

    /// A press outside the timeline takes the keys and selection from the Design panel.
    pub(crate) fn blur_tree(&mut self) {
        self.tree_focused = false;
        self.rows = RowSelection::default();
        self.params.typing = None;
        self.clear_parameter_selection();
    }

    /// Makes the rows just selected the only selection: the picks in the view, the Parts row and
    /// the parameter end theirs.
    fn take_selection(&mut self, cx: &ViewCx<'_>) {
        self.tree_focused = true;
        self.body_selected = None;
        self.clear_parameter_selection();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                // Outside Normal the picks are Measure's or an armed tool's.
                if s.inbox.pick_mode == PickMode::Normal {
                    crate::selection::clear_picks(s);
                }
            });
        self.select_row_sketch(cx);
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn update_tree(
        &mut self,
        cx: &mut Cx<'_>,
        message: &StepMessage,
    ) -> iced::Task<Message> {
        if let StepMessage::EdgeScroll(dy) = message {
            return iced::widget::operation::scroll_by(
                DESIGN_SCROLL,
                iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: *dy },
            );
        }
        let confirmed = match message {
            StepMessage::ConfirmDeleteStep => self.confirm_delete_steps.take(),
            StepMessage::CancelDeleteStep => {
                self.confirm_delete_steps = None;
                return iced::Task::none();
            }
            _ => None,
        };
        let ask = confirmed.is_none();
        let message = if let Some(ids) = confirmed {
            self.rows = RowSelection::of(ids);
            &StepMessage::DeleteStep
        } else {
            message
        };
        if let StepMessage::SelectRow(id) = message {
            if let Some(step) = Self::steps(&cx.read()).iter().find(|s| s.id == *id) {
                if self.picks_feature_row(&cx.read(), step) {
                    self.pick_feature_row(cx, *id);
                    return iced::Task::none();
                }
                if self.picks_datum_row(&cx.read(), step.id) {
                    self.pick_datum_row(cx, *id);
                    return iced::Task::none();
                }
            }
        }
        let drafting = Self::draft(&cx.read()).is_some();
        let restructure = matches!(
            message,
            StepMessage::ReorderStep(..) | StepMessage::DeleteStep
        );
        // The open dialog keeps the tree fixed until accepted or cancelled.
        if drafting
            && (restructure
                || matches!(
                    message,
                    StepMessage::SelectRow(_)
                        | StepMessage::ToggleRow(_)
                        | StepMessage::SelectRowsTo(_)
                        | StepMessage::SelectMore(_)
                        | StepMessage::DoneSelecting
                        | StepMessage::ClearRowSelection
                        | StepMessage::EditStep(_)
                        | StepMessage::CursorDrag(_)
                        | StepMessage::CursorDropped
                        | StepMessage::SetRollback(_)
                        | StepMessage::Suppress(..)
                        | StepMessage::HideSteps(..)
                        | StepMessage::StartRename(_)
                        | StepMessage::TreeKey(_)
                ))
        {
            return iced::Task::none();
        }
        if matches!(
            message,
            StepMessage::Suppress(..)
                | StepMessage::HideSteps(..)
                | StepMessage::DeleteStep
                | StepMessage::StartRename(_)
                | StepMessage::SetRollback(_)
        ) {
            self.rows.set_more(false);
        }
        if ask && self.refuses_restructure(cx, message) {
            if self.confirm_delete_steps.is_some() {
                cx.request(workspace::Request::ShowView);
            }
            return iced::Task::none();
        }
        match message {
            StepMessage::SelectRow(id)
            | StepMessage::ToggleRow(id)
            | StepMessage::SelectRowsTo(id)
            | StepMessage::SelectMore(id) => {
                match message {
                    StepMessage::SelectRowsTo(_) => {
                        self.rows.extend(&Self::steps(&cx.read()), *id);
                    }
                    StepMessage::SelectMore(_) => {
                        self.menu = None;
                        if !self.rows.contains(*id) {
                            self.rows.add(*id);
                        }
                        self.rows.set_more(true);
                    }
                    StepMessage::SelectRow(_) if !self.rows.more() => {
                        self.rows = RowSelection::only(*id);
                    }
                    _ => self.rows.toggle(*id),
                }
                self.take_selection(&cx.read());
            }
            StepMessage::DoneSelecting => self.rows.set_more(false),
            StepMessage::ClearRowSelection => {
                self.rows = RowSelection::default();
                self.tree_focused = true;
                self.clear_parameter_selection();
                self.select_row_sketch(&cx.read());
            }
            StepMessage::PressOutside(at) => {
                // A press on the toolbar keeps the rows selected for the tool it opens, one on the
                // dimmed view beside the drawer only closes the drawer.
                let rows = std::mem::take(&mut self.rows);
                self.blur_tree();
                if at.y < cx.layout.top || cx.layout.beside_drawer(*at) {
                    self.rows = rows;
                }
            }
            StepMessage::TapOutside => self.blur_tree(),
            StepMessage::StartRename(target) => {
                self.menu = None;
                return self.start_rename(&cx.read(), target.clone());
            }
            StepMessage::RenameInput(text) => {
                self.params.typing = None;
                if let Some(renaming) = &mut self.renaming {
                    renaming.text.clone_from(text);
                }
            }
            StepMessage::CommitRename => self.commit_rename(cx),
            StepMessage::SetRollback(rollback) => {
                self.menu = None;
                Self::commit_session(cx, SessionChange::SetRollback(*rollback));
            }
            StepMessage::Suppress(ids, suppressed) => {
                self.menu = None;
                let changed: Vec<Uuid> = Self::steps(&cx.read())
                    .iter()
                    .filter(|s| ids.contains(&s.id) && s.suppressed != *suppressed)
                    .map(|s| s.id)
                    .collect();
                if !changed.is_empty() {
                    Self::commit(cx, |data, cb| {
                        for step_id in changed {
                            data.apply_persistent(
                                ModelingTransaction::Suppress {
                                    step_id,
                                    suppressed: *suppressed,
                                },
                                cb,
                            );
                        }
                    });
                }
            }
            StepMessage::HideSteps(ids, hide) => {
                self.menu = None;
                Self::hide_steps(cx, ids, *hide);
            }
            StepMessage::TreeKey(key) => return self.tree_key(cx, *key),
            StepMessage::EditStep(id) => self.edit_step_from_tree(cx, *id),
            StepMessage::TreeShown => self.shown_rows = ShownRows::default(),
            StepMessage::HoverTimeline(hovered) => {
                self.timeline_hovered = *hovered;
                self.finish_tip_held &= *hovered;
            }
            StepMessage::HoverRow(id, true) => {
                self.hovered_row = Self::row_place(&cx.read(), *id).map(|at| (*id, at));
            }
            StepMessage::HoverRow(id, false) => {
                self.hovered_row.take_if(|(hovered, _)| hovered == id);
            }
            StepMessage::CursorDrag(gap) => {
                let steps = Self::steps(&cx.read());
                let rollback = match *gap {
                    0 => Rollback::Start,
                    n if n >= steps.len() => Rollback::End,
                    n => Rollback::After(steps[n - 1].id),
                };
                if Self::session(&cx.read()).rollback != rollback {
                    Self::commit_session(cx, SessionChange::SetRollback(rollback));
                }
            }
            StepMessage::ReorderStep(from, to) => {
                let steps = Self::steps(&cx.read());
                let Some(id) = steps.get(*from).map(|s| s.id) else {
                    return iced::Task::none();
                };
                if *to != *from && *to != from + 1 {
                    let reorder =
                        ModelingTransaction::Reorder(modeling_module::persistent_data::Reorder {
                            id,
                            before: steps.get(*to).map(|s| s.id),
                        });
                    // The cursor stays in its gap when the step it follows moves away.
                    let rollback = (Self::session(&cx.read()).rollback == Rollback::After(id))
                        .then(|| {
                            from.checked_sub(1)
                                .map_or(Rollback::Start, |i| Rollback::After(steps[i].id))
                        });
                    Self::commit(cx, |data, cb| {
                        data.apply_persistent(reorder, cb);
                        if let Some(rollback) = rollback {
                            data.apply_session(SessionChange::SetRollback(rollback), cb);
                        }
                    });
                }
            }
            StepMessage::DeleteStep => {
                self.menu = None;
                let before = Self::steps(&cx.read());
                let rows = std::mem::take(&mut self.rows).ids(&before);
                if !rows.is_empty() {
                    let sketch = Self::session(&cx.read()).active_sketch;
                    Self::commit(cx, |data, cb| {
                        // Deleting the sketch being edited also leaves sketch mode.
                        if sketch.is_some_and(|id| rows.contains(&id)) {
                            data.apply_session(SessionChange::LeaveSketch, cb);
                        }
                        for step in before.iter().filter(|s| rows.contains(&s.id)) {
                            data.apply_persistent(
                                ModelingTransaction::Delete(
                                    modeling_module::persistent_data::Delete {
                                        id: step.id,
                                        name: step.name.clone(),
                                    },
                                ),
                                cb,
                            );
                        }
                    });
                    Self::carry_rollback_over(cx, &before);
                }
            }
            StepMessage::AcceptStep if drafting => self.accept_draft(cx),
            StepMessage::CancelStep if drafting => self.cancel_keeping(cx),
            StepMessage::AcceptStep | StepMessage::CancelStep => self.selected_step = None,
            _ => {}
        }
        if restructure
            || matches!(
                message,
                StepMessage::SetRollback(_)
                    | StepMessage::CursorDropped
                    | StepMessage::Suppress(..)
            )
        {
            self.drop_vanished_picks(&cx.read());
        }
        iced::Task::none()
    }

    /// Opens a step for editing: a sketch in sketch mode, other kinds in their draft dialog.
    fn edit_step_from_tree(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        let Some(step) = Self::steps(&cx.read()).into_iter().find(|s| s.id == id) else {
            return;
        };
        self.menu = None;
        self.rows = RowSelection::only(id);
        self.forget_hovered_rows();
        self.value_input.clear();
        self.finish_tip_held = self.timeline_hovered;
        if matches!(step.operation, ModelingOperation::Sketch(_)) {
            self.enter_sketch(cx, id);
        } else {
            self.open_edit_draft(cx, step);
        }
    }

    /// Refuses a reorder that breaks a reference and asks before deleting a step others use.
    fn refuses_restructure(&mut self, cx: &mut Cx<'_>, message: &StepMessage) -> bool {
        let steps = Self::steps(&cx.read());
        if let StepMessage::ReorderStep(from, to) = message {
            let blocker = Self::persistent(&cx.read()).order_blocker(*from, *to);
            let Some((later, earlier)) = blocker else {
                return false;
            };
            cx.request(workspace::Request::Notice(format!(
                "{} uses {}, so it must stay after it.",
                steps[later].name, steps[earlier].name
            )));
            return true;
        }
        let rows = self.rows.ids(&steps);
        let asks = matches!(message, StepMessage::DeleteStep)
            && !Self::persistent(&cx.read()).dependents(&rows).is_empty();
        if asks {
            self.menu = None;
            self.confirm_delete_steps = Some(rows);
        }
        asks
    }

    fn start_rename(&mut self, cx: &ViewCx<'_>, target: RenameTarget) -> iced::Task<Message> {
        let text = match &target {
            RenameTarget::Step(id) => {
                let Some(step) = Self::steps(cx).into_iter().find(|s| s.id == *id) else {
                    return iced::Task::none();
                };
                step.name
            }
            RenameTarget::Part(part) => Self::part_title(cx, part),
        };
        self.renaming = Some(Renaming { target, text });
        icara::system_keyboard::focus(RENAME_FIELD)
            .chain(iced::widget::operation::select_all(RENAME_FIELD))
    }

    /// Commits the inline rename. Empty and unchanged names revert.
    fn commit_rename(&mut self, cx: &mut Cx<'_>) {
        let Some(Renaming { target, text }) = self.renaming.take() else {
            return;
        };
        let name = text.trim();
        if name.is_empty() {
            return;
        }
        match target {
            RenameTarget::Step(id) => {
                if Self::steps(&cx.read())
                    .iter()
                    .any(|s| s.id == id && s.name != name)
                {
                    Self::commit_tx(
                        cx,
                        ModelingTransaction::Rename(modeling_module::persistent_data::Rename {
                            id,
                            new_name: name.to_string(),
                        }),
                    );
                }
            }
            RenameTarget::Part(part) if name != Self::part_title(&cx.read(), &part) => match part {
                PartId::Body(id) => {
                    let read = cx.read();
                    let named = Self::shown_model(&read).and_then(|model| {
                        Self::persistent(&read)
                            .named_as(&model, &id)
                            .map(|(named, _)| named.clone())
                    });
                    Self::commit_tx(
                        cx,
                        ModelingTransaction::RenameBody(
                            modeling_module::persistent_data::RenameBody {
                                id: named.unwrap_or(id),
                                new_name: name.to_string(),
                            },
                        ),
                    );
                }
            },
            RenameTarget::Part(_) => {}
        }
    }

    fn tree_key(&mut self, cx: &mut Cx<'_>, key: TreeKey) -> iced::Task<Message> {
        let steps = Self::steps(&cx.read());
        let selected = self.rows.one(&steps);
        match key {
            TreeKey::Up | TreeKey::Down | TreeKey::GrowUp | TreeKey::GrowDown => {
                let up = matches!(key, TreeKey::Up | TreeKey::GrowUp);
                let grow = matches!(key, TreeKey::GrowUp | TreeKey::GrowDown);
                let index = self
                    .rows
                    .lead()
                    .and_then(|id| steps.iter().position(|s| s.id == id));
                let next = match (index, up) {
                    (None, true) => steps.len().checked_sub(1),
                    (None, false) => (!steps.is_empty()).then_some(0),
                    (Some(i), true) => Some(i.saturating_sub(1)),
                    (Some(i), false) => Some((i + 1).min(steps.len() - 1)),
                };
                match next.map(|i| steps[i].id) {
                    Some(id) if grow => self.rows.extend(&steps, id),
                    Some(id) => self.rows = RowSelection::only(id),
                    None => self.rows = RowSelection::default(),
                }
                self.take_selection(&cx.read());
                if let Some(id) = self.rows.lead() {
                    return icara::show_row(DESIGN_SCROLL, row_id(id));
                }
            }
            TreeKey::Edit => {
                if let Some(id) = selected {
                    self.edit_step_from_tree(cx, id);
                }
            }
            TreeKey::Rename => {
                if let Some(id) = selected {
                    return self.start_rename(&cx.read(), RenameTarget::Step(id));
                }
                if self.views.selected() {
                    return self
                        .update_views(cx, workspace_kit::views::ViewsMessage::RenameSelected);
                }
            }
            TreeKey::Delete => return self.update_tree(cx, &StepMessage::DeleteStep),
            TreeKey::ToggleVisibility => {
                if let Some((ids, hide)) = self.eyes_to_set(&cx.read()) {
                    return self.update_tree(cx, &StepMessage::HideSteps(ids, hide));
                }
            }
        }
        iced::Task::none()
    }

    /// The selected steps whose eye can change and whether it closes, as it does while one of
    /// them shows, `None` when no selected step has an eye.
    fn eyes_to_set(&self, cx: &ViewCx<'_>) -> Option<(Vec<Uuid>, bool)> {
        let steps = Self::persistent(cx).steps();
        let eyes: Vec<Uuid> = steps
            .iter()
            .filter(|s| {
                self.rows.contains(s.id) && has_eye(step_kind(&s.operation)) && !s.suppressed
            })
            .map(|s| s.id)
            .collect();
        let session = Self::session(cx);
        let hide = eyes.iter().any(|id| !session.step_hidden(steps, *id));
        (!eyes.is_empty()).then_some((eyes, hide))
    }

    /// Forgets the rows under the pointer once they leave the screen, which sends them no exit.
    pub(crate) fn forget_hovered_rows(&mut self) {
        self.hovered_row = None;
        self.hovered_part = None;
    }

    /// The place of the row of the step `id` in the timeline without a draft, counting the
    /// cursor's row, `None` when no step has that id.
    fn row_place(cx: &ViewCx<'_>, id: Uuid) -> Option<usize> {
        let steps = Self::persistent(cx).steps();
        let at = steps.iter().position(|s| s.id == id)?;
        let cursor = match Self::session(cx).rollback {
            Rollback::Start => 0,
            Rollback::After(after) => steps
                .iter()
                .position(|s| s.id == after)
                .map_or(steps.len(), |i| i + 1),
            Rollback::End => steps.len(),
        };
        Some(at + usize::from(cursor <= at))
    }

    /// Highlights in the view what the step of the hovered row made, else the selected rows',
    /// while no draft is open. An open draft forgets the hovered row, since opening it can take
    /// the rows away under the pointer (the drawer closes). So does a row whose step went away
    /// or moved under the pointer: its widget then sends no exit, or the exit of another step.
    pub(crate) fn sync_step_highlight(&mut self, cx: &ViewCx<'_>) {
        let drafting = Self::draft(cx).is_some();
        if drafting {
            self.forget_hovered_rows();
        }
        self.hovered_row
            .take_if(|(id, at)| Self::row_place(cx, *id) != Some(*at));
        if drafting {
            self.rows.set_more(false);
        }
        let highlight: std::collections::BTreeSet<Uuid> = match self.hovered_row {
            _ if drafting => std::collections::BTreeSet::new(),
            Some((id, _)) => [id].into(),
            None => self
                .rows
                .ids(Self::persistent(cx).steps())
                .into_iter()
                .collect(),
        };
        if cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.inbox.step_highlight != highlight)
        {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.inbox.step_highlight = highlight;
                });
        }
    }

    /// Scrolls the tree to a step once its dialog opens or once something it made is selected in
    /// the view.
    pub(crate) fn show_new_row(&mut self, cx: &ViewCx<'_>) -> iced::Task<Message> {
        let now = ShownRows {
            draft: Self::draft(cx).map(|d| d.item.id),
            picked: cx
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .map_or_default(|s| picked_steps(&s)),
        };
        let before = std::mem::replace(&mut self.shown_rows, now);
        let row = match self.shown_rows.draft {
            Some(draft) => (before.draft != Some(draft)).then_some(draft),
            None => (self.shown_rows.picked.iter().rev().copied())
                .find(|step| !before.picked.contains(step)),
        };
        row.map_or_else(iced::Task::none, |step| {
            icara::show_row(DESIGN_SCROLL, row_id(step))
        })
    }

    /// Selects the sketch of the row selected alone in the view, which draws it
    /// through the model until the view's selection changes.
    fn select_row_sketch(&self, cx: &ViewCx<'_>) {
        let sketch = self.selected_row(cx).filter(|id| {
            Self::persistent(cx)
                .steps()
                .iter()
                .any(|s| s.id == *id && matches!(s.operation, ModelingOperation::Sketch(_)))
        });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.view.selected_sketch = sketch);
    }

    /// The parameters of the assembly this part sits inline in, as its numbers read them.
    pub(crate) fn outer_parameters(cx: &ViewCx<'_>) -> Vec<modeling_module::expression::Parameter> {
        model_cache::outer_parameters(cx.view, cx.data)
    }

    /// The own parameters, then those of the assembly around the part they leave visible.
    pub(crate) fn scope_parameters(cx: &ViewCx<'_>) -> Vec<modeling_module::expression::Parameter> {
        Self::persistent(cx)
            .parameters()
            .scoped(&Self::outer_parameters(cx))
            .into_owned()
    }

    pub(crate) fn persistent<'v>(
        cx: &ViewCx<'v>,
    ) -> &'v modeling_module::persistent_data::PersistentData {
        cx.view
            .open_data_by_id::<modeling_module::ModelingModule>(cx.data)
            .unwrap()
            .persistent
    }

    /// The question before deleting steps others use, whose users stay and show errors.
    pub(crate) fn delete_step_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let ids = self.confirm_delete_steps.as_deref()?;
        let steps = Self::persistent(cx).steps();
        let deleted: Vec<&Step> = steps.iter().filter(|s| ids.contains(&s.id)).collect();
        let (what, them) = match deleted[..] {
            [] => return None,
            [step] => (step.name.clone(), "it"),
            _ => (format!("{} steps", deleted.len()), "them"),
        };
        let names = |ids: Vec<Uuid>| -> Option<String> {
            let names: Vec<String> = ids
                .into_iter()
                .filter_map(|id| Some(Self::step(cx, id)?.name))
                .collect();
            match names.as_slice() {
                [] => None,
                [one] => Some(format!("{one} uses")),
                [rest @ .., last] => Some(format!("{} and {last} use", rest.join(", "))),
            }
        };
        let mut question = vec![format!("Delete {what}?")];
        question.extend(
            names(Self::persistent(cx).dependents(ids))
                .map(|users| format!("{users} {them} and will show errors.")),
        );
        let body = iced::widget::text(question.join(" ")).size(icara::theme::TEXT_BODY);
        let footer = icara::dialog_footer(
            ("Cancel", Some(Message::Step(StepMessage::CancelDeleteStep))),
            (
                "Delete",
                Some(Message::Step(StepMessage::ConfirmDeleteStep)),
            ),
        );
        Some(iced::widget::opaque(
            iced::widget::container(icara::dialog::modal(
                icara::footed_panel("Delete", body, footer)
                    .style(icara::theme::panel_style)
                    .width(420),
            ))
            .center(iced::Length::Fill),
        ))
    }

    /// The open popup menu as a full-window layer.
    pub(crate) fn menu_layer<'a>(&'a self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let (target, position) = self.menu.clone()?;
        let id = match target {
            MenuTarget::Step(id) => id,
            MenuTarget::Part(part) => {
                return Some(self.context_menu(cx, position, &Self::part_menu_items(cx, part)));
            }
            MenuTarget::Material(id) => {
                let items = self.material_menu_items(id);
                return (!items.is_empty()).then(|| self.context_menu(cx, position, &items));
            }
            MenuTarget::Parameter(name) => {
                return Some(self.context_menu(cx, position, &Self::parameter_menu_items(&name)));
            }
        };
        let steps = Self::steps(cx);
        steps.iter().find(|s| s.id == id)?;
        let rollback = Self::session(cx).rollback;
        let cursor_below = rollback == Rollback::After(id)
            || (rollback == Rollback::End && steps.last().is_some_and(|s| s.id == id));
        let rows = self.rows.ids(&steps);
        let one = rows.len() < 2;
        let mut items = Vec::new();
        if one {
            items.extend([
                menu_item("Edit", Some(Message::Step(StepMessage::EditStep(id)))).shortcut("Enter"),
                menu_item(
                    "Rename",
                    Some(Message::Step(StepMessage::StartRename(RenameTarget::Step(
                        id,
                    )))),
                )
                .shortcut("F2"),
            ]);
        }
        if let Some((eyes, hide)) = self.eyes_to_set(cx) {
            items.push(
                menu_item(
                    if hide { "Hide" } else { "Show" },
                    Some(Message::Step(StepMessage::HideSteps(eyes, hide))),
                )
                .shortcut("H"),
            );
        }
        if one {
            items.push(menu_item(
                "Roll back to here",
                (!cursor_below)
                    .then_some(Message::Step(StepMessage::SetRollback(Rollback::After(id)))),
            ));
            if rollback != Rollback::End {
                items.push(menu_item(
                    "Roll to end",
                    Some(Message::Step(StepMessage::SetRollback(Rollback::End))),
                ));
            }
        }
        if icara::density::touch() && !self.rows.more() {
            items.push(menu_item(
                "Select more",
                Some(Message::Step(StepMessage::SelectMore(id))),
            ));
        }
        if !items.is_empty() {
            items.push(menu_separator());
        }
        let suppress = steps.iter().any(|s| rows.contains(&s.id) && !s.suppressed);
        items.push(menu_item(
            if suppress { "Suppress" } else { "Unsuppress" },
            Some(Message::Step(StepMessage::Suppress(rows, suppress))),
        ));
        items.push(
            menu_item("Delete", Some(Message::Step(StepMessage::DeleteStep))).shortcut("Del"),
        );
        Some(self.context_menu(cx, position, &items))
    }

    /// A context menu of `items` at `position`, kept inside the window.
    fn context_menu(
        &self,
        cx: &ViewCx<'_>,
        position: iced::Point,
        items: &[icara::MenuItem<Message>],
    ) -> iced::Element<'_, Message> {
        let items = cx.guard_menu(items.to_vec(), Self::reads);
        let window = cx.viewport.bounds();
        let height = icara::menu::menu_height(&items);
        let position = iced::Point::new(
            position
                .x
                .clamp(0.0, (window.width - icara::menu::MENU_WIDTH).max(0.0)),
            position.y.clamp(0.0, (window.height - height).max(0.0)),
        );
        icara::context_menu(
            position,
            &items,
            self.menu_submenu,
            Message::HoverMenu,
            Message::CloseMenu,
        )
    }

    pub(crate) fn design_panel<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        use iced::widget::{container, scrollable};

        let body = scrollable(self.timeline(cx))
            .id(DESIGN_SCROLL)
            .width(iced::Length::Fill);
        let body = iced::widget::sensor(body).on_show(|_| Message::Step(StepMessage::TreeShown));
        let body = container(body).max_height(Self::design_max_height(cx));
        let panel = if self.rows.more() {
            let rows = self.rows.ids(Self::persistent(cx).steps());
            let actions = icara::menu_button("Actions", rows.first().map(|_| Message::CloseMenu));
            let actions = match rows.first() {
                Some(&id) => icara::anchored(actions, move |at| {
                    Message::OpenMenu(MenuTarget::Step(id), at)
                }),
                None => actions.into(),
            };
            let done = icara::link_button("Done", Some(Message::Step(StepMessage::DoneSelecting)));
            icara::controls_panel(
                format!("{} selected", rows.len()),
                iced::widget::row![actions, done],
                body,
            )
        } else {
            icara::collapsible_panel(
                "Design",
                cx.shared.design_collapsed,
                Message::Panel(PanelMessage::ToggleDesignPanel),
                None,
                body,
            )
        };
        icara::tap_outside(
            panel
                .style(icara::theme::panel_translucent_style)
                .width(iced::Length::Fill),
            self.rows
                .more()
                .then_some(Message::Step(StepMessage::TapOutside)),
        )
    }

    /// Design grows with its content up to 55% of the left column.
    fn design_max_height(cx: &ViewCx<'_>) -> f32 {
        let safe = cx.layout.safe_area;
        let column = cx.viewport.bounds().height
            - safe.top
            - safe.bottom
            - cx.layout.top
            - workspace_kit::view_frame::COLUMN_MARGIN;
        (column * 0.55).max(120.0)
    }

    /// The steps on the rail, with the cursor between them or the open
    /// draft in its place.
    #[allow(clippy::too_many_lines)]
    fn timeline<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        use iced::widget::{row, space, text};

        let session = Self::session(cx);
        let draft = session.draft.clone();
        let (step_errors, step_warnings, picked) = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| {
                let picked = picked_steps(&s);
                (
                    s.outbox.step_errors.clone(),
                    s.outbox.step_warnings.clone(),
                    picked,
                )
            });
        let mut steps = Self::steps(cx);
        if let Some(draft) = &draft {
            draft.splice_into(&mut steps);
        }
        let draft_index = draft
            .as_ref()
            .and_then(|d| steps.iter().position(|s| s.id == d.item.id));
        let cursor = match session.rollback {
            Rollback::Start => 0,
            Rollback::After(id) => steps
                .iter()
                .position(|s| s.id == id)
                .map_or(steps.len(), |i| i + 1),
            Rollback::End => steps.len(),
        };
        let cursor_row = || -> (iced::Element<'_, Message>, RailMark) {
            (
                row![
                    space().width(iced::Length::Fill),
                    icara::icon(icara::Icon::DragHandle, 18.0, icara::theme::INK)
                ]
                .height(24)
                .padding(iced::Padding {
                    right: 8.0,
                    ..iced::Padding::ZERO
                })
                .align_y(iced::Alignment::Center)
                .into(),
                RailMark::Cursor,
            )
        };
        // Rows drop their own tips while the timeline tips how to leave the draft.
        let finish_first = draft.is_some()
            && self.plane_pick.is_none()
            && !matches!(
                self.active_field,
                Some(
                    crate::selection::PickField::Features
                        | crate::selection::PickField::Plane
                        | crate::selection::PickField::SecondPlane
                        | crate::selection::PickField::Axis
                        | crate::selection::PickField::SecondAxis
                        | crate::selection::PickField::Points
                        | crate::selection::PickField::Point
                )
            );
        let tip = match &draft {
            Some(draft) if finish_first && !self.finish_tip_held => {
                let name = &draft.item.name;
                RowTip::Finish(
                    if matches!(draft.item.operation, ModelingOperation::Sketch(_)) {
                        format!("Finish or cancel {name} first")
                    } else {
                        format!("Press Accept or Cancel in {name} first")
                    },
                )
            }
            Some(_) if finish_first => RowTip::None,
            _ => RowTip::Own,
        };
        let mut rows = Vec::with_capacity(steps.len() + 1);
        for (i, step) in steps.iter().enumerate() {
            if draft_index.is_none() && i == cursor {
                rows.push(cursor_row());
            }
            let mark = match draft_index {
                Some(d) if i == d => RailMark::Draft,
                Some(d) if i < d => RailMark::Active,
                None if i < cursor => RailMark::Active,
                _ => RailMark::RolledBack,
            };
            let stale = self.awaits_end_face(cx, step);
            let error = step_errors
                .iter()
                .find(|e| e.step == step.id && !stale)
                .map(|e| {
                    self.builds_with_own_values(cx, step.id)
                        .map_or_else(|| e.to_string(), |note| format!("{e} {note}"))
                });
            let warning = step_warnings
                .iter()
                .find(|w| w.step == step.id && !stale && !self.hides_warning(cx, w))
                .map(|w| w.message.clone());
            rows.push((
                self.step_row(
                    cx,
                    step,
                    mark,
                    draft.is_some(),
                    (error, warning),
                    picked.contains(&step.id),
                    tip.clone(),
                ),
                mark,
            ));
        }
        if steps.is_empty() {
            rows.push(cursor_row());
            rows.push((
                iced::widget::container(
                    text(icara::pointer::tap_word("Click a plane, then Sketch").into_owned())
                        .size(icara::theme::TEXT_ROW)
                        .color(icara::theme::DISABLED_INK),
                )
                .padding([6, 6])
                .into(),
                RailMark::RolledBack,
            ));
        } else if draft_index.is_none() && cursor == steps.len() {
            rows.push(cursor_row());
        }
        let mut timeline = icara::timeline(rows);
        if !self.rows.more() {
            timeline = timeline.on_press_outside(|at| Message::Step(StepMessage::PressOutside(at)));
        }
        if draft.is_none() && !steps.is_empty() {
            let design = Self::persistent(cx).clone();
            timeline = timeline
                .on_cursor_drag(|gap| Message::Step(StepMessage::CursorDrag(gap)))
                .on_cursor_drop(Message::Step(StepMessage::CursorDropped))
                .on_reorder(
                    move |from, to| design.order_blocker(from, to).is_none(),
                    |from, to| Message::Step(StepMessage::ReorderStep(from, to)),
                )
                .on_pick_up(Message::CloseMenu)
                .on_edge_scroll(|dy| Message::Step(StepMessage::EdgeScroll(dy)));
        }
        let body =
            icara::tap_area(timeline).on_press(Message::Step(StepMessage::ClearRowSelection));
        iced::widget::mouse_area(body)
            .on_enter(Message::Step(StepMessage::HoverTimeline(true)))
            .on_exit(Message::Step(StepMessage::HoverTimeline(false)))
            .into()
    }

    /// One timeline row: glyph, name, and an eye for reference geometry.
    /// `picked` marks the step that made a face, edge or region selected in the view.
    #[allow(clippy::too_many_arguments)]
    fn step_row(
        &self,
        cx: &ViewCx<'_>,
        step: &Step,
        mark: RailMark,
        drafting: bool,
        (error, warning): (Option<String>, Option<String>),
        picked: bool,
        tip: RowTip,
    ) -> iced::Element<'_, Message> {
        let kind = step_kind(&step.operation);
        let feature_pick = mark == RailMark::Active && self.picks_feature_row(cx, step);
        let datum_pick = mark == RailMark::Active && self.picks_datum_row(cx, step.id);
        let state = match mark {
            RailMark::Draft => RowState::Draft,
            RailMark::RolledBack | RailMark::Cursor => RowState::RolledBack,
            RailMark::Active if drafting && !feature_pick && !datum_pick => RowState::Disabled,
            RailMark::Active => RowState::Normal,
        };
        let eye = (has_eye(kind) && mark != RailMark::Draft && !step.suppressed).then(|| {
            let hidden = Self::session(cx).step_hidden(Self::persistent(cx).steps(), step.id);
            icara::eye_toggle(
                hidden,
                (mark == RailMark::Active)
                    .then_some(Message::Panel(PanelMessage::ToggleStepVisibility(step.id))),
            )
        });
        let name: icara::NameCell<'_, Message> = match &self.renaming {
            Some(renaming) if renaming.target == RenameTarget::Step(step.id) => {
                icara::NameCell::Editor(icara::commit_outside(
                    icara::system_keyboard(
                        icara::inline_text(
                            RENAME_FIELD,
                            &renaming.text,
                            |text| Message::Step(StepMessage::RenameInput(text)),
                            Message::Step(StepMessage::CommitRename),
                        ),
                        &renaming.text,
                    ),
                    Message::Step(StepMessage::CommitRename),
                    Message::Escape,
                ))
            }
            _ if step.suppressed && mark != RailMark::Draft => {
                icara::NameCell::Struck(step.name.clone())
            }
            _ => step.name.clone().into(),
        };
        let mut row = icara::tree_row(icara::RowIcon::Icon(step_icon(kind)), name)
            .trailing(eye)
            .state(state)
            .error(error.is_some())
            .warning(warning.is_some())
            .selected(if feature_pick {
                Self::draft(cx).is_some_and(|d| match &d.item.operation {
                    ModelingOperation::Pattern(p) => p.source_steps().contains(&step.id),
                    _ => false,
                })
            } else if datum_pick {
                self.holds_datum_row(cx, step.id)
            } else {
                !drafting
                    && (self.rows.contains(step.id)
                        || self.params.shown_uses.contains(&step.id)
                        || picked)
            });
        if feature_pick || datum_pick {
            row = row.on_press(Message::Step(StepMessage::SelectRow(step.id)));
        } else if !drafting {
            let id = step.id;
            row = row
                .on_press(Message::Step(StepMessage::SelectRow(id)))
                .on_held_press(move |modifiers| {
                    if modifiers.shift() {
                        Some(Message::Step(StepMessage::SelectRowsTo(id)))
                    } else {
                        workspace_kit::modifiers::primary_held(modifiers)
                            .then_some(Message::Step(StepMessage::ToggleRow(id)))
                    }
                })
                .on_right_press(move |at| Message::OpenMenu(MenuTarget::Step(id), at));
            if !self.rows.more() {
                row = row.on_double_click(Message::Step(StepMessage::EditStep(id)));
            }
        }
        let row = iced::widget::mouse_area(iced::widget::container(row).id(row_id(step.id)))
            .on_enter(Message::Step(StepMessage::HoverRow(step.id, true)))
            .on_exit(Message::Step(StepMessage::HoverRow(step.id, false)));
        match tip {
            RowTip::Own => match error.or(warning) {
                Some(notice) => icara::tooltip(row, notice),
                None => row.into(),
            },
            RowTip::Finish(tip) => icara::tooltip(row, tip),
            RowTip::None => row.into(),
        }
    }
}

/// The tip a hovered Design row shows.
#[derive(Debug, Clone)]
enum RowTip {
    /// Its error or warning.
    Own,
    /// Leaving the open dialog first, which the timeline asks instead of the row's own tip.
    Finish(String),
    None,
}

/// The widget id of the row of a step.
fn row_id(step: Uuid) -> iced::widget::Id {
    iced::widget::Id::from(format!("design-row-{step}"))
}

/// The steps that made the faces, edges, regions, curves and datums selected in the view.
fn picked_steps(state: &ModelingViewportState) -> Vec<Uuid> {
    if state.inbox.pick_mode != PickMode::Normal {
        return Vec::new();
    }
    let own = state
        .view
        .selected
        .iter()
        .filter(|p| p.name.tag != NameTag::Inserted)
        .map(|p| p.name.step);
    let sketches = state
        .view
        .picked_regions
        .iter()
        .map(|(sketch, _)| *sketch)
        .chain(state.view.picked_curves.iter().map(|(sketch, _)| *sketch));
    own.chain(sketches)
        .chain(state.view.selected_datums.iter().copied())
        .collect()
}

/// The tree key a key press stands for, if any.
pub fn tree_key(
    key: &iced::keyboard::Key,
    modifiers: iced::keyboard::Modifiers,
) -> Option<TreeKey> {
    use iced::keyboard::{key::Named, Key};
    if workspace_kit::modifiers::primary_held(modifiers) || modifiers.alt() {
        return None;
    }
    if modifiers.shift() {
        return match key.as_ref() {
            Key::Named(Named::ArrowUp) => Some(TreeKey::GrowUp),
            Key::Named(Named::ArrowDown) => Some(TreeKey::GrowDown),
            _ => None,
        };
    }
    Some(match key.as_ref() {
        Key::Named(Named::ArrowUp) => TreeKey::Up,
        Key::Named(Named::ArrowDown) => TreeKey::Down,
        Key::Named(Named::Enter) => TreeKey::Edit,
        Key::Named(Named::F2) => TreeKey::Rename,
        Key::Named(Named::Delete | Named::Backspace) => TreeKey::Delete,
        Key::Character("h") => TreeKey::ToggleVisibility,
        _ => return None,
    })
}

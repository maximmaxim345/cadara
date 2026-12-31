//! The Design panel: the step timeline with its cursor, row menu, and
//! inline rename.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::export::ExportMessage;
use crate::folders::folder_signs;
use crate::parts_panel::PanelMessage;
use crate::replace_file::FileMessage;
use crate::row_selection::RowSelection;
use crate::step_kind::StepKind;
use crate::step_kind::{step_icon, step_kind};
use crate::tree_rows::{RowMove, TreeRow};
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
    Folder(Uuid),
    Part(PartId),
}

impl RenameTarget {
    /// Whether `part` still has it: the step, the folder, or the step that makes the body.
    pub(crate) fn is_in(&self, part: &modeling_module::persistent_data::PersistentData) -> bool {
        let step = |id| part.steps().iter().any(|step| step.id == id);
        match self {
            Self::Step(id) => step(*id),
            Self::Folder(id) => part.folder(*id).is_some(),
            Self::Part(PartId::Body(body)) => step(body.step),
        }
    }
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
    Folder(Uuid),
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
    /// Left collapses the selected folder, or goes from a step to its folder.
    Collapse,
    Open,
    Group,
    Ungroup,
}

/// Steps shown with an eye: reference geometry rather than bodies.
pub const fn has_eye(kind: StepKind) -> bool {
    matches!(kind, StepKind::Sketch | StepKind::Datum | StepKind::Image)
}

const DESIGN_SCROLL: iced::widget::Id = iced::widget::Id::new("design-scroll");

/// Step messages, see `PartWorkspace::update_tree`.
#[derive(Debug, Clone)]
pub enum StepMessage {
    /// Selects the row of a step or folder, as the next three do.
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
    /// A row dragged to another place.
    MoveRow(RowMove),
    /// Puts the selected steps into a folder.
    Group,
    /// Removes a folder and keeps its steps.
    Ungroup(Uuid),
    /// Collapses a folder or opens it.
    ToggleFolder(Uuid),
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
        // The keys the menu names act on the selected row.
        match target {
            MenuTarget::Step(id) | MenuTarget::Folder(id) => {
                if Self::draft(cx).is_some() {
                    return;
                }
                let steps = Self::row_steps(cx, *id);
                let alone = self.rows.ids(Self::persistent(cx).steps()).len() == steps.len();
                self.select_rows(cx, |panel| {
                    let held = panel.rows.contains_all(&steps);
                    if panel.rows.more() {
                        if !held {
                            panel.rows.add(*id, &steps);
                        }
                    } else if !held || alone {
                        panel.rows = RowSelection::row(*id, &steps);
                    }
                });
            }
            MenuTarget::Part(PartId::Body(body)) => {
                self.blur_tree();
                self.body_selected = Some(body.clone());
            }
            MenuTarget::Parameter(_) | MenuTarget::Material(_) => {}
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

    /// Selects rows through `change` as the only selection: the picks in the view, the Parts row
    /// and the parameter end theirs. A collapsed folder such a pick held open stays open around
    /// the rows selected in it.
    fn select_rows(&mut self, cx: &ViewCx<'_>, change: impl FnOnce(&mut Self)) {
        let collapsed = &Self::user(cx).collapsed_folders;
        let mut held = self.held_folders(cx);
        held.retain(|id| collapsed.contains(id));
        change(self);
        self.rows.hold(held);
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
        let restructure = matches!(message, StepMessage::MoveRow(_) | StepMessage::DeleteStep);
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
                        | StepMessage::Group
                        | StepMessage::Ungroup(_)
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
                | StepMessage::Group
                | StepMessage::Ungroup(_)
                | StepMessage::StartRename(_)
                | StepMessage::SetRollback(_)
        ) {
            self.rows.set_more(false);
        }
        if !matches!(
            message,
            StepMessage::CursorDrag(_) | StepMessage::HoverRow(..) | StepMessage::HoverTimeline(_)
        ) {
            self.kept_open = None;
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
                let read = cx.read();
                let steps = Self::row_steps(&read, *id);
                self.select_rows(&read, |panel| match message {
                    StepMessage::SelectRowsTo(_) => panel.select_rows_to(&read, *id),
                    StepMessage::SelectMore(_) => {
                        panel.menu = None;
                        if !panel.rows.contains_all(&steps) {
                            panel.rows.add(*id, &steps);
                        }
                        panel.rows.set_more(true);
                    }
                    StepMessage::SelectRow(_) if !panel.rows.more() => {
                        panel.rows = RowSelection::row(*id, &steps);
                    }
                    _ => panel.rows.toggle(*id, &steps),
                });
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
                // A hold opens the other row's menu without finishing the current name.
                self.commit_rename(cx);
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
                let read = cx.read();
                let data = Self::persistent(&read);
                let differs = |s: &&Step| ids.contains(&s.id) && s.suppressed != *suppressed;
                let mut changed: Vec<Uuid> =
                    data.steps().iter().filter(differs).map(|s| s.id).collect();
                // A folder is written whole, so its undo entry can name it.
                if !changed.is_empty() && data.folders().iter().any(|f| f.steps == *ids) {
                    changed.clone_from(ids);
                }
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
            StepMessage::Group => {
                // A new folder will take over the inline name field.
                self.commit_rename(cx);
                return self.group_selected(cx);
            }
            StepMessage::Ungroup(id) => self.ungroup(cx, *id),
            StepMessage::ToggleFolder(id) => self.toggle_folder(cx, *id),
            StepMessage::MoveRow(moved) => Self::move_row(cx, *moved),
            StepMessage::TreeKey(key) => return self.tree_key(cx, *key),
            StepMessage::EditStep(id) => self.edit_step_from_tree(cx, *id),
            StepMessage::TreeShown => self.shown_rows = ShownRows::default(),
            StepMessage::HoverTimeline(hovered) => {
                self.timeline_hovered = *hovered;
                self.finish_tip_held &= *hovered;
            }
            StepMessage::HoverRow(id, true) => {
                self.hovered_row = self.row_place(&cx.read(), *id).map(|at| (*id, at));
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
                    if self.kept_open.is_none() {
                        self.kept_open = Some(self.held_folders(&cx.read()));
                    }
                    Self::commit_session(cx, SessionChange::SetRollback(rollback));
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
    pub(crate) fn edit_step_from_tree(&mut self, cx: &mut Cx<'_>, id: Uuid) {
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
        if let StepMessage::MoveRow(moved) = message {
            let refusal = Self::move_refusal(Self::persistent(&cx.read()), *moved);
            let refused = refusal.is_some();
            if let Some(notice) = refusal {
                cx.request(workspace::Request::Notice(notice));
            }
            return refused;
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

    pub(crate) fn start_rename(
        &mut self,
        cx: &ViewCx<'_>,
        target: RenameTarget,
    ) -> iced::Task<Message> {
        let Some(text) = Self::name_of(cx, &target) else {
            return iced::Task::none();
        };
        self.renaming = Some(Renaming { target, text });
        icara::system_keyboard::focus(RENAME_FIELD)
            .chain(iced::widget::operation::select_all(RENAME_FIELD))
            .chain(icara::show_field(DESIGN_SCROLL, RENAME_FIELD))
    }

    /// What `target` is called now, `None` once its step or folder is gone.
    fn name_of(cx: &ViewCx<'_>, target: &RenameTarget) -> Option<String> {
        let persistent = Self::persistent(cx);
        match target {
            RenameTarget::Step(id) => {
                let step = persistent.steps().iter().find(|step| step.id == *id)?;
                Some(step.name.clone())
            }
            RenameTarget::Folder(id) => Some(persistent.folder(*id)?.name.clone()),
            RenameTarget::Part(part) => Some(Self::part_title(cx, part)),
        }
    }

    /// Ends an inline rename of something the part has no more, or of a body without a row in the
    /// Parts panel. Its field is gone, and would keep the keys of the tree.
    pub(crate) fn drop_stale_rename(&mut self, cx: &ViewCx<'_>) {
        let part = Self::persistent(cx);
        let built = !self.cache.building(cx.data);
        self.renaming.take_if(|renaming| match &renaming.target {
            RenameTarget::Part(body) if built => {
                !Self::parts(cx).iter().any(|(listed, _)| listed == body)
            }
            target => !target.is_in(part),
        });
    }

    /// The name being typed for a step, a folder or a body.
    pub(crate) fn typed_name(&self, cx: &ViewCx<'_>) -> Option<workspace::Typed> {
        let Renaming { target, text } = self.renaming.clone()?;
        let (name, data) = (Self::name_of(cx, &target)?, cx.data);
        workspace::Typed::name(name, &text, move |_, view| {
            view.open_data_by_id::<modeling_module::ModelingModule>(data)
                .is_some_and(|part| target.is_in(part.persistent))
        })
    }

    /// Commits the inline rename. Empty and unchanged names revert.
    pub(crate) fn commit_rename(&mut self, cx: &mut Cx<'_>) {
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
            RenameTarget::Folder(id) => {
                if Self::persistent(&cx.read())
                    .folder(id)
                    .is_some_and(|f| f.name != name)
                {
                    let new_name = name.to_string();
                    Self::commit_tx(cx, ModelingTransaction::RenameFolder { id, new_name });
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
        let selected = self.rows.one(Self::persistent(&cx.read()).steps());
        if let Some(folder) = self.selected_folder(&cx.read()) {
            match key {
                TreeKey::Edit => return iced::Task::none(),
                TreeKey::Rename => {
                    return self.start_rename(&cx.read(), RenameTarget::Folder(folder));
                }
                TreeKey::Ungroup => return self.update_tree(cx, &StepMessage::Ungroup(folder)),
                TreeKey::Collapse | TreeKey::Open => {
                    let open = matches!(key, TreeKey::Open);
                    let rows = self.tree_rows(&cx.read());
                    if rows
                        .folder(folder)
                        .is_some_and(|f| !f.held && f.open != open)
                    {
                        self.toggle_folder(cx, folder);
                    }
                    return iced::Task::none();
                }
                _ => {}
            }
        }
        match key {
            TreeKey::Up | TreeKey::Down | TreeKey::GrowUp | TreeKey::GrowDown => {
                let up = matches!(key, TreeKey::Up | TreeKey::GrowUp);
                let grow = matches!(key, TreeKey::GrowUp | TreeKey::GrowDown);
                let read = cx.read();
                self.select_rows(&read, |panel| panel.move_selection(&read, up, grow));
                if let Some(id) = self.rows.lead() {
                    return icara::show_row(DESIGN_SCROLL, row_id(id));
                }
            }
            TreeKey::Collapse => {
                let folder = selected.and_then(|id| {
                    Self::persistent(&cx.read())
                        .folder_of(id)
                        .map(|f| (f.id, f.steps.clone()))
                });
                if let Some((id, steps)) = folder {
                    self.select_rows(&cx.read(), |panel| {
                        panel.rows = RowSelection::row(id, &steps);
                    });
                }
            }
            TreeKey::Open | TreeKey::Ungroup => {}
            TreeKey::Group => return self.update_tree(cx, &StepMessage::Group),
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
    /// cursor's row, `None` when no row shows that step.
    fn row_place(&self, cx: &ViewCx<'_>, id: Uuid) -> Option<usize> {
        let steps = Self::persistent(cx).steps();
        let place = steps.iter().position(|s| s.id == id)?;
        let rows = self.tree_rows(cx);
        let at = rows
            .rows()
            .iter()
            .position(|row| *row == TreeRow::Step(place))?;
        Some(at + usize::from(Self::cursor(cx, steps) <= place))
    }

    /// How many of `steps` lie above the rollback marker.
    pub(crate) fn cursor(cx: &ViewCx<'_>, steps: &[Step]) -> usize {
        match Self::session(cx).rollback {
            Rollback::Start => 0,
            Rollback::After(id) => steps
                .iter()
                .position(|s| s.id == id)
                .map_or(steps.len(), |i| i + 1),
            Rollback::End => steps.len(),
        }
    }

    /// Highlights in the view what the step of the hovered row made, else the selected rows',
    /// while no draft is open. In the Loft dialog the rows of its section list do the same. An open draft forgets the hovered row, since opening it can take
    /// the rows away under the pointer (the drawer closes). So does a row whose step went away
    /// or moved under the pointer: its widget then sends no exit, or the exit of another step.
    pub(crate) fn sync_step_highlight(&mut self, cx: &ViewCx<'_>) {
        let drafting = Self::draft(cx).is_some();
        if drafting {
            self.forget_hovered_rows();
        }
        if let Some((id, at)) = self.hovered_row {
            if self.row_place(cx, id) != Some(at) {
                self.hovered_row = None;
            }
        }
        self.drop_hidden_rows(cx);
        if drafting {
            self.rows.set_more(false);
        }
        let highlight: std::collections::BTreeSet<Uuid> = match self.hovered_row {
            _ if drafting => self.pointed_section(cx).into_iter().collect(),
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

    /// Selects the row of the step or parameter `object` names, or of nothing, `false` when the
    /// part has none.
    pub(crate) fn select_named(
        &mut self,
        cx: &ViewCx<'_>,
        object: Option<&serde_json::Value>,
    ) -> bool {
        self.blur_tree();
        let part = Self::persistent(cx);
        let named = |key| object.and_then(|object| object.get(key)?.as_str());
        let mut exists = true;
        if let Some(name) = named("parameter") {
            exists = part.parameters().iter().any(|row| row.name == name);
            self.params.selected = exists.then(|| name.to_owned());
        } else if let Some(id) = named("step").or_else(|| named("before")) {
            let step = part.steps().iter().find(|step| step.id.to_string() == id);
            exists = step.is_some();
            if let Some(step) = step {
                self.rows = RowSelection::only(step.id);
                let around = part.folder_of(step.id).map(|f| f.id);
                self.rows.hold(around.into_iter().collect());
            }
        }
        self.select_row_sketch(cx);
        exists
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
    pub(crate) fn select_row_sketch(&self, cx: &ViewCx<'_>) {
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

    /// The menu entry replacing the file of the step `id`, `None` for one that imports none.
    fn replace_item(cx: &ViewCx<'_>, id: Uuid) -> Option<icara::MenuItem<Message>> {
        let steps = Self::steps(cx);
        let step = steps.iter().find(|step| step.id == id)?;
        matches!(step.operation, ModelingOperation::Import(_)).then(|| {
            menu_item(
                "Replace file\u{2026}",
                Some(Message::File(FileMessage::Replace(id))),
            )
        })
    }

    /// The open popup menu as a full-window layer.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn menu_layer<'a>(&'a self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let (target, position) = self.menu.clone()?;
        let id = match target {
            MenuTarget::Step(id) | MenuTarget::Folder(id) => id,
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
        let last = *Self::row_steps(cx, id).last()?;
        let folder = self.selected_folder(cx).filter(|f| *f == id);
        let rollback = Self::session(cx).rollback;
        let cursor_below = rollback == Rollback::After(last)
            || (rollback == Rollback::End && steps.last().is_some_and(|s| s.id == last));
        let rows = self.rows.ids(&steps);
        let one = rows.len() < 2 || folder.is_some();
        let mut items = Vec::new();
        if let Some(folder) = folder {
            items.extend(self.folder_menu_items(cx, folder));
        } else if one {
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
        items.extend(Self::replace_item(cx, id).filter(|_| one && folder.is_none()));
        if let Some((eyes, hide)) = self.eyes_to_set(cx) {
            items.push(
                menu_item(
                    if hide { "Hide" } else { "Show" },
                    Some(Message::Step(StepMessage::HideSteps(eyes, hide))),
                )
                .shortcut("H"),
            );
        }
        let sketch = (steps.iter())
            .find(|s| s.id == id && step_kind(&s.operation) == StepKind::Sketch)
            .filter(|_| one && folder.is_none());
        if let Some(step) = sketch {
            items.push(menu_item(
                "Export DXF…",
                (!step.suppressed).then_some(Message::Export(ExportMessage::OpenDxf(Some(id)))),
            ));
        }
        if one {
            items.push(
                menu_item(
                    "Roll back to here",
                    (!cursor_below).then_some(Message::Step(StepMessage::SetRollback(
                        Rollback::After(last),
                    ))),
                )
                .detail(if cursor_below {
                    "Already built only up to here"
                } else {
                    "Builds only up to this step"
                }),
            );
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
        if folder.is_none() {
            items.push(
                menu_item(
                    "Group into folder",
                    self.can_group(cx)
                        .then_some(Message::Step(StepMessage::Group)),
                )
                .shortcut(format!("{}+G", icara::modifiers::primary_name())),
            );
        }
        let suppress = steps.iter().any(|s| rows.contains(&s.id) && !s.suppressed);
        let detail = if one && folder.is_none() {
            "Leaves it out without deleting it"
        } else {
            "Leaves them out without deleting them"
        };
        let toggle = menu_item(
            if suppress { "Suppress" } else { "Unsuppress" },
            Some(Message::Step(StepMessage::Suppress(rows, suppress))),
        );
        items.push(if suppress {
            toggle.detail(detail)
        } else {
            toggle
        });
        if let Some(folder) = folder {
            items.push(
                menu_item("Ungroup", Some(Message::Step(StepMessage::Ungroup(folder))))
                    .shortcut(format!("{}+Shift+G", icara::modifiers::primary_name())),
            );
        }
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
        use iced::widget::container;

        let body = icara::scrollable(self.timeline(cx))
            .id(DESIGN_SCROLL)
            .width(iced::Length::Fill);
        let body = iced::widget::sensor(body).on_show(|_| Message::Step(StepMessage::TreeShown));
        let body = container(body).max_height(Self::design_max_height(cx));
        let panel = if self.rows.more() {
            let rows = self.rows.ids(Self::persistent(cx).steps());
            let actions = icara::menu_button("Actions", rows.first().map(|_| Message::CloseMenu));
            let actions: iced::Element<'_, Message> = match rows.first() {
                Some(&id) => icara::anchored(actions, move |at| {
                    Message::OpenMenu(MenuTarget::Step(id), at)
                })
                .into(),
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
        let picked = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| picked_steps(&s));
        let mut steps = Self::steps(cx);
        if let Some(draft) = session.shown().draft {
            draft.splice_into(&mut steps);
        }
        let draft_index = draft
            .as_ref()
            .and_then(|d| steps.iter().position(|s| s.id == d.item.id));
        let cursor = Self::cursor(cx, &steps);
        let tree = self.tree_rows(cx);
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
                        | crate::selection::PickField::Splitter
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
        let mark_of = |place: usize| match draft_index {
            Some(d) if place == d => RailMark::Draft,
            Some(d) if place < d => RailMark::Active,
            None if place < cursor => RailMark::Active,
            _ => RailMark::RolledBack,
        };
        let signs = |step: &Step| self.step_signs(cx, step);
        let mut rows = Vec::with_capacity(tree.rows().len() + 1);
        let mut cursor_shown = draft_index.is_some();
        for row in tree.rows() {
            let place = tree.places(*row).start;
            if !cursor_shown && place == cursor {
                rows.push(cursor_row());
                cursor_shown = true;
            }
            match *row {
                TreeRow::Folder(index) => {
                    let folder = &tree.folders()[index];
                    let mark = match mark_of(place) {
                        RailMark::Draft => RailMark::Active,
                        mark => mark,
                    };
                    let held = &steps[folder.places.clone()];
                    let signs = folder_signs(held, folder.open, signs);
                    rows.push((
                        self.folder_row(folder, held, mark, draft.is_some(), signs, tip.clone()),
                        mark,
                    ));
                }
                TreeRow::Step(place) => {
                    let (step, mark) = (&steps[place], mark_of(place));
                    let inset = tree
                        .folder_at(place)
                        .map_or(0.0, |_| icara::tree_row::FOLDER_INDENT);
                    rows.push((
                        self.step_row(
                            cx,
                            step,
                            mark,
                            draft.is_some(),
                            inset,
                            signs(step),
                            picked.contains(&step.id),
                            tip.clone(),
                        ),
                        mark,
                    ));
                }
            }
        }
        if steps.is_empty() {
            rows.push(cursor_row());
            if cx.read_only.is_none() {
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
            }
        } else if !cursor_shown {
            rows.push(cursor_row());
        }
        let mut timeline = icara::timeline(rows);
        if !self.rows.more() {
            timeline = timeline.on_press_outside(|at| Message::Step(StepMessage::PressOutside(at)));
        }
        if draft.is_none() && !steps.is_empty() && cx.read_only.is_none() {
            let design = Self::persistent(cx).clone();
            let tree = std::rc::Rc::new(tree);
            let dropped = std::rc::Rc::clone(&tree);
            let dragged = std::rc::Rc::clone(&tree);
            timeline = timeline
                .on_cursor_drag(move |gap| {
                    Message::Step(StepMessage::CursorDrag(dragged.steps_above(gap)))
                })
                .on_cursor_drop(Message::Step(StepMessage::CursorDropped))
                .on_reorder(
                    move |from, gap| Self::drop_line(&design, tree.moved(from, gap)),
                    move |from, gap| {
                        dropped
                            .moved(from, gap)
                            .map_or(Message::CloseMenu, |moved| {
                                Message::Step(StepMessage::MoveRow(moved))
                            })
                    },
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

    /// The error and the warning the row of `step` shows.
    pub(crate) fn step_signs(
        &self,
        cx: &ViewCx<'_>,
        step: &Step,
    ) -> (Option<String>, Option<String>) {
        if self.awaits_end_face(cx, step) {
            return (None, None);
        }
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return (None, None);
        };
        let error = state
            .outbox
            .step_errors
            .iter()
            .find(|e| e.step == step.id)
            .map(|e| {
                let units = Self::units(cx);
                let text = Self::ungrown_tool(cx, e).unwrap_or_else(|| e.text(units));
                match self.builds_with_own_values(cx, step.id) {
                    Some(note) => format!("{text} {note}"),
                    None => text,
                }
            });
        let warning = state
            .outbox
            .step_warnings
            .iter()
            .find(|w| w.step == step.id && !self.hides_warning(cx, w))
            .map(|w| w.message.clone());
        (error, warning)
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
        inset: f32,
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
                name_editor(renaming)
            }
            _ if step.suppressed && mark != RailMark::Draft => {
                icara::NameCell::Struck(step.name.clone())
            }
            _ => step.name.clone().into(),
        };
        let mut row = icara::tree_row(icara::RowIcon::Icon(step_icon(kind)), name)
            .inset(inset)
            .trailing(eye)
            .state(state)
            .error(error.is_some())
            .warning(warning.is_some())
            .says((step.suppressed && mark != RailMark::Draft).then_some("suppressed"))
            .says((mark == RailMark::RolledBack).then_some("rolled back"))
            .mark_tip(error.clone().or_else(|| warning.clone()))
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
            row = row
                .picks(true)
                .on_press(Message::Step(StepMessage::SelectRow(step.id)));
        } else if !drafting {
            let id = step.id;
            row = row
                .on_press(Message::Step(StepMessage::SelectRow(id)))
                .on_held_press(move |modifiers| held_press(modifiers, id))
                .on_right_press(move |at| Message::OpenMenu(MenuTarget::Step(id), at))
                .menu_button()
                .picks(self.rows.more())
                .leaves_keys();
            if !self.rows.more() {
                row = row.on_double_click(Message::Step(StepMessage::EditStep(id)));
            }
        }
        let row = iced::widget::mouse_area(iced::widget::container(row).id(row_id(step.id)))
            .on_enter(Message::Step(StepMessage::HoverRow(step.id, true)))
            .on_exit(Message::Step(StepMessage::HoverRow(step.id, false)));
        match tip {
            RowTip::Own => match error.or(warning).or_else(|| Self::seat_note(cx, step)) {
                Some(notice) => icara::row_tooltip(row, notice),
                None => row.into(),
            },
            RowTip::Finish(tip) => icara::row_tooltip(row, tip),
            RowTip::None => row.into(),
        }
    }
}

/// The tip a hovered Design row shows.
#[derive(Debug, Clone)]
pub enum RowTip {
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

/// What a press on the row of the step or folder `id` with `modifiers` held does.
pub fn held_press(modifiers: iced::keyboard::Modifiers, id: Uuid) -> Option<Message> {
    if modifiers.shift() {
        Some(Message::Step(StepMessage::SelectRowsTo(id)))
    } else {
        icara::modifiers::primary_held(modifiers)
            .then_some(Message::Step(StepMessage::ToggleRow(id)))
    }
}

/// The field a row shows in place of its name while that is typed.
pub fn name_editor(renaming: &Renaming) -> icara::NameCell<'_, Message> {
    icara::NameCell::Editor(icara::commit_outside(
        icara::name_field(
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

/// The steps that made the faces, edges, regions, curves and datums selected in the view.
pub fn picked_steps(state: &ModelingViewportState) -> Vec<Uuid> {
    if state.inbox.pick_mode != PickMode::Normal {
        return Vec::new();
    }
    let own = state
        .view
        .selected
        .iter()
        .filter(|p| p.name.tag != NameTag::Inserted)
        .map(modeling_workspace::viewport::state::SelectedPick::made_by);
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
    if modifiers.alt() {
        return None;
    }
    if icara::modifiers::primary_held(modifiers) {
        return match key.as_ref() {
            Key::Character(c) if c.eq_ignore_ascii_case("g") => Some(if modifiers.shift() {
                TreeKey::Ungroup
            } else {
                TreeKey::Group
            }),
            _ => None,
        };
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
        Key::Named(Named::ArrowLeft) => TreeKey::Collapse,
        Key::Named(Named::ArrowRight) => TreeKey::Open,
        Key::Named(Named::Enter) => TreeKey::Edit,
        Key::Named(Named::F2) => TreeKey::Rename,
        Key::Named(Named::Delete | Named::Backspace) => TreeKey::Delete,
        Key::Character("h") => TreeKey::ToggleVisibility,
        _ => return None,
    })
}

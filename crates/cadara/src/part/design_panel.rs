//! The Design panel: the step timeline with its cursor, row menu, and
//! inline rename.

use crate::part::parts_panel::PanelMessage;
use crate::{step_glyph, step_kind};
use crate::{App, Message, StepKind};
use icara::{menu_item, menu_separator, RailMark, RowState};
use modeling_module::body::PartId;
use modeling_module::operation::joint::JointKind;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{ModelingTransaction, Step};
use modeling_module::session_data::{Rollback, SessionChange};
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

/// Gap between the left column and the window edge.
pub const COLUMN_MARGIN: f32 = 16.0;
/// Width of the floating design tree panel.
pub const SIDE_PANEL_WIDTH: f32 = 300.0;
/// Width of the floating parameter dialog.
pub const DIALOG_WIDTH: f32 = 360.0;
/// Left edge of feature dialogs, right of the left column.
pub const DIALOG_LEFT: f32 = COLUMN_MARGIN + SIDE_PANEL_WIDTH + 12.0;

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
    Title,
    Parameter(String),
    /// The dropdown of the toolbar group at this index.
    Toolbar(usize),
}

/// Keys the Design panel handles while it has focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeKey {
    Up,
    Down,
    Edit,
    Rename,
    Delete,
    ToggleVisibility,
}

/// Steps shown with an eye: reference geometry rather than bodies.
const fn has_eye(kind: StepKind) -> bool {
    matches!(kind, StepKind::Sketch | StepKind::Datum | StepKind::Image)
}

/// The timeline glyph of a step, per joint kind for joints.
const fn row_glyph(operation: &ModelingOperation) -> &'static str {
    match operation {
        ModelingOperation::Insert(_) => "\u{2295}",
        ModelingOperation::Joint(joint) => match joint.kind {
            JointKind::Rigid => "\u{229e}",
            JointKind::Revolute => "\u{27f2}",
            JointKind::Slider => "\u{21c6}",
        },
        operation => step_glyph(step_kind(operation)),
    }
}

/// Step messages, see `App::update_tree`.
#[derive(Debug, Clone)]
pub enum StepMessage {
    SelectRow(Uuid),
    ClearRowSelection,
    EditStep(Uuid),
    /// The timeline cursor was dragged to the gap after this many steps.
    CursorDrag(usize),
    /// A timeline row dragged from one gap to another, counted in steps.
    ReorderStep(usize, usize),
    DeleteStep,
    ConfirmDeleteStep,
    CancelDeleteStep,
    StartRename(RenameTarget),
    RenameInput(String),
    CommitRename,
    SetRollback(Rollback),
    TreeKey(TreeKey),
    AcceptStep,
    CancelStep,
}

impl App {
    /// Opens a row, title or toolbar menu, except a step's while a dialog keeps the tree fixed.
    pub(crate) fn open_menu(&mut self, target: &MenuTarget, position: iced::Point) {
        if let MenuTarget::Step(id) = target {
            if self.draft().is_some() {
                return;
            }
            self.doc.part.tree_selected = Some(*id);
            self.doc.part.tree_focused = true;
            self.clear_parameter_selection();
        }
        self.doc.menu = Some((target.clone(), position));
        self.menu_submenu = None;
    }

    /// A press outside the timeline takes the keys and selection from the Design panel.
    pub(crate) fn blur_tree(&mut self) {
        self.doc.part.tree_focused = false;
        self.doc.part.tree_selected = None;
        self.doc.part.params.typing = None;
        self.clear_parameter_selection();
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn update_tree(&mut self, message: &StepMessage) -> iced::Task<Message> {
        let confirmed = match message {
            StepMessage::ConfirmDeleteStep => self.doc.part.confirm_delete_step.take(),
            StepMessage::CancelDeleteStep => {
                self.doc.part.confirm_delete_step = None;
                return iced::Task::none();
            }
            _ => None,
        };
        let message = if let Some(id) = confirmed {
            self.doc.part.tree_selected = Some(id);
            &StepMessage::DeleteStep
        } else {
            message
        };
        if let StepMessage::SelectRow(id) = message {
            if let Some(step) = self.steps().iter().find(|s| s.id == *id) {
                if self.picks_feature_row(step) {
                    self.pick_feature_row(*id);
                    return iced::Task::none();
                }
            }
        }
        let drafting = self.draft().is_some();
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
                        | StepMessage::ClearRowSelection
                        | StepMessage::EditStep(_)
                        | StepMessage::CursorDrag(_)
                        | StepMessage::SetRollback(_)
                        | StepMessage::StartRename(_)
                        | StepMessage::TreeKey(_)
                ))
        {
            return iced::Task::none();
        }
        if confirmed.is_none() && self.refuses_restructure(message) {
            return iced::Task::none();
        }
        match message {
            StepMessage::SelectRow(id) => {
                self.doc.part.insert_picker = None;
                self.doc.part.reorder_notice = None;
                self.doc.part.tree_selected = Some(*id);
                self.doc.part.tree_focused = true;
                self.clear_parameter_selection();
                self.select_row_sketch();
            }
            StepMessage::ClearRowSelection => {
                self.doc.part.reorder_notice = None;
                self.doc.part.tree_selected = None;
                self.doc.part.tree_focused = true;
                self.clear_parameter_selection();
                self.select_row_sketch();
            }
            StepMessage::StartRename(target) => {
                self.doc.menu = None;
                return self.start_rename(target.clone());
            }
            StepMessage::RenameInput(text) => {
                self.doc.part.params.typing = None;
                if let Some(renaming) = &mut self.doc.part.renaming {
                    renaming.text.clone_from(text);
                }
            }
            StepMessage::CommitRename => self.commit_rename(),
            StepMessage::SetRollback(rollback) => {
                self.doc.menu = None;
                self.commit_session(SessionChange::SetRollback(*rollback));
            }
            StepMessage::TreeKey(key) => return self.tree_key(*key),
            StepMessage::EditStep(id) => self.edit_step_from_tree(*id),
            StepMessage::CursorDrag(gap) => {
                let steps = self.steps();
                let rollback = match *gap {
                    0 => Rollback::Start,
                    n if n >= steps.len() => Rollback::End,
                    n => Rollback::After(steps[n - 1].id),
                };
                if self.session().rollback != rollback {
                    self.commit_session(SessionChange::SetRollback(rollback));
                }
            }
            StepMessage::ReorderStep(from, to) => {
                let steps = self.steps();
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
                    let rollback = (self.session().rollback == Rollback::After(id)).then(|| {
                        from.checked_sub(1)
                            .map_or(Rollback::Start, |i| Rollback::After(steps[i].id))
                    });
                    self.commit(|data, cb| {
                        data.apply_persistent(reorder, cb);
                        if let Some(rollback) = rollback {
                            data.apply_session(SessionChange::SetRollback(rollback), cb);
                        }
                    });
                }
            }
            StepMessage::DeleteStep => {
                self.doc.menu = None;
                if let Some(id) = self.doc.part.tree_selected.take() {
                    // Deleting the sketch being edited also leaves sketch mode.
                    if self.session().active_sketch == Some(id) {
                        self.commit(|data, cb| {
                            data.apply_session(SessionChange::LeaveSketch, cb);
                        });
                    }
                    let joints = self.joints_using(id);
                    let before = self.steps();
                    self.commit(|data, cb| {
                        for id in std::iter::once(id).chain(joints) {
                            data.apply_persistent(
                                ModelingTransaction::Delete(
                                    modeling_module::persistent_data::Delete { id },
                                ),
                                cb,
                            );
                        }
                    });
                    self.carry_rollback_over(&before);
                }
            }
            StepMessage::AcceptStep if drafting => self.accept_draft(),
            StepMessage::CancelStep if drafting => self.cancel_draft(),
            // Without a draft, Accept keeps the step and closes its dialog. Cancel deletes a
            // still-pending step, otherwise it just closes.
            StepMessage::AcceptStep => {
                self.doc.part.pending_step = None;
                self.doc.part.selected_step = None;
            }
            StepMessage::CancelStep => {
                if self.doc.part.pending_step.take() == self.doc.part.selected_step {
                    if let Some(id) = self.doc.part.selected_step.take() {
                        self.commit_tx(ModelingTransaction::Delete(
                            modeling_module::persistent_data::Delete { id },
                        ));
                    }
                }
                self.doc.part.selected_step = None;
            }
            _ => {}
        }
        iced::Task::none()
    }

    /// Opens a step for editing: a sketch in sketch mode, other kinds in their draft dialog.
    fn edit_step_from_tree(&mut self, id: Uuid) {
        let Some(step) = self.steps().into_iter().find(|s| s.id == id) else {
            return;
        };
        self.doc.part.insert_picker = None;
        self.doc.menu = None;
        self.doc.part.tree_selected = Some(id);
        self.doc.part.value_input.clear();
        if matches!(step.operation, ModelingOperation::Sketch(_)) {
            self.enter_sketch(id);
        } else {
            self.open_edit_draft(step);
        }
    }

    /// Refuses a reorder that breaks a reference and asks before deleting a step others use.
    fn refuses_restructure(&mut self, message: &StepMessage) -> bool {
        let steps = self.steps();
        if let StepMessage::ReorderStep(from, to) = message {
            let blocker = self.persistent().order_blocker(*from, *to);
            self.doc.part.reorder_notice = blocker.map(|(later, earlier)| {
                let (later, earlier) = (&steps[later], &steps[earlier]);
                self.joint_order_notice(later, earlier).unwrap_or_else(|| {
                    format!(
                        "{} uses {}, it must stay after it.",
                        self.step_title(later),
                        self.step_title(earlier)
                    )
                })
            });
            return self.doc.part.reorder_notice.is_some();
        }
        let Some(index) = steps
            .iter()
            .position(|s| Some(s.id) == self.doc.part.tree_selected)
        else {
            return false;
        };
        match message {
            StepMessage::DeleteStep
                if !self.persistent().dependents(steps[index].id).is_empty() =>
            {
                self.doc.part.confirm_delete_step = Some(steps[index].id);
                true
            }
            _ => false,
        }
    }

    fn start_rename(&mut self, target: RenameTarget) -> iced::Task<Message> {
        let text = match &target {
            RenameTarget::Step(id) => {
                let Some(step) = self.steps().into_iter().find(|s| s.id == *id) else {
                    return iced::Task::none();
                };
                self.step_title(&step)
            }
            RenameTarget::Part(part) => self.part_title(part),
        };
        self.doc.part.renaming = Some(Renaming { target, text });
        iced::widget::operation::focus(RENAME_FIELD)
            .chain(iced::widget::operation::select_all(RENAME_FIELD))
    }

    /// Commits the inline rename. Empty and unchanged names revert.
    fn commit_rename(&mut self) {
        let Some(Renaming { target, text }) = self.doc.part.renaming.take() else {
            return;
        };
        let name = text.trim();
        if name.is_empty() {
            return;
        }
        match target {
            RenameTarget::Step(id) => {
                if self
                    .steps()
                    .iter()
                    .any(|s| s.id == id && self.step_title(s) != name)
                {
                    self.commit_tx(ModelingTransaction::Rename(
                        modeling_module::persistent_data::Rename {
                            id,
                            new_name: name.to_string(),
                        },
                    ));
                }
            }
            RenameTarget::Part(part) if name != self.part_title(&part) => match part {
                PartId::Body(id) => self.commit_tx(ModelingTransaction::RenameBody(
                    modeling_module::persistent_data::RenameBody {
                        id,
                        new_name: name.to_string(),
                    },
                )),
                PartId::Insert(id) => {
                    self.commit_tx(ModelingTransaction::Rename(
                        modeling_module::persistent_data::Rename {
                            id,
                            new_name: name.to_string(),
                        },
                    ));
                }
            },
            RenameTarget::Part(_) => {}
        }
    }

    fn tree_key(&mut self, key: TreeKey) -> iced::Task<Message> {
        let steps = self.steps();
        let selected = self
            .doc
            .part
            .tree_selected
            .filter(|id| steps.iter().any(|s| s.id == *id));
        match key {
            TreeKey::Up | TreeKey::Down => {
                let index = selected.and_then(|id| steps.iter().position(|s| s.id == id));
                let next = match (index, key) {
                    (None, TreeKey::Up) => steps.len().checked_sub(1),
                    (None, _) => (!steps.is_empty()).then_some(0),
                    (Some(i), TreeKey::Up) => Some(i.saturating_sub(1)),
                    (Some(i), _) => Some((i + 1).min(steps.len() - 1)),
                };
                self.doc.part.tree_selected = next.map(|i| steps[i].id);
                self.select_row_sketch();
            }
            TreeKey::Edit => {
                if let Some(id) = selected {
                    self.edit_step_from_tree(id);
                }
            }
            TreeKey::Rename => {
                if let Some(id) = selected {
                    return self.start_rename(RenameTarget::Step(id));
                }
            }
            TreeKey::Delete => {
                if selected.is_some() {
                    return self.update_tree(&StepMessage::DeleteStep);
                }
            }
            TreeKey::ToggleVisibility => {
                if let Some(step) = steps.iter().find(|s| Some(s.id) == selected) {
                    if has_eye(step_kind(&step.operation)) {
                        let change = self.session().toggle_step_visibility(&steps, step.id);
                        self.commit_session(change);
                        self.remember_hidden();
                    }
                }
            }
        }
        iced::Task::none()
    }

    /// Selects the sketch of the selected row in the view, which draws it
    /// through the model until the view's selection changes.
    fn select_row_sketch(&self) {
        let sketch = self.doc.part.tree_selected.filter(|id| {
            self.persistent()
                .steps()
                .iter()
                .any(|s| s.id == *id && matches!(s.operation, ModelingOperation::Sketch(_)))
        });
        self.doc
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.selected_sketch = sketch);
    }

    pub(crate) fn persistent(&self) -> &modeling_module::persistent_data::PersistentData {
        self.project_view
            .open_data_by_id::<modeling_module::ModelingModule>(self.doc.data_uuid)
            .unwrap()
            .persistent
    }

    /// The question before deleting a step others use: joints on an insert
    /// go with it, other users stay and show errors.
    pub(crate) fn delete_step_dialog(&self) -> Option<iced::Element<'_, Message>> {
        let step = self.step(self.doc.part.confirm_delete_step?)?;
        let joints = self.joints_using(step.id);
        let (deleted, broken): (Vec<Uuid>, Vec<Uuid>) = self
            .persistent()
            .dependents(step.id)
            .into_iter()
            .partition(|id| joints.contains(id));
        let names = |ids: Vec<Uuid>| -> Option<String> {
            let names: Vec<String> = ids
                .into_iter()
                .filter_map(|id| Some(self.step_title(&self.step(id)?)))
                .collect();
            match names.as_slice() {
                [] => None,
                [one] => Some(format!("{one} uses")),
                [rest @ .., last] => Some(format!("{} and {last} use", rest.join(", "))),
            }
        };
        let mut question = vec![format!("Delete {}?", self.step_title(&step))];
        question
            .extend(names(deleted).map(|users| format!("{users} it and will be deleted with it.")));
        question.extend(names(broken).map(|users| format!("{users} it and will show errors.")));
        let body = iced::widget::column![
            iced::widget::text(question.join(" ")).size(icara::theme::TEXT_BODY),
            icara::dialog_footer(
                ("Cancel", Some(Message::Step(StepMessage::CancelDeleteStep))),
                (
                    "Delete",
                    Some(Message::Step(StepMessage::ConfirmDeleteStep))
                ),
            ),
        ]
        .spacing(12);
        Some(iced::widget::opaque(
            iced::widget::container(
                icara::panel("Delete", body)
                    .style(icara::theme::panel_translucent_style)
                    .width(420),
            )
            .center(iced::Length::Fill),
        ))
    }

    /// The open popup menu as a full-window layer.
    pub(crate) fn menu_layer(&self) -> Option<iced::Element<'_, Message>> {
        let (target, position) = self.doc.menu.clone()?;
        let id = match target {
            MenuTarget::Step(id) => id,
            MenuTarget::Part(part) => {
                return Some(self.context_menu(position, &self.part_menu_items(part)));
            }
            MenuTarget::Title => {
                return Some(self.context_menu(position, &self.title_menu_items()));
            }
            MenuTarget::Parameter(name) => {
                return Some(self.context_menu(position, &Self::parameter_menu_items(&name)));
            }
            MenuTarget::Toolbar(group) => {
                let items = self
                    .toolbar_groups()
                    .get(group)?
                    .menu_items(|m| Message::ToolbarPick(Box::new(m)));
                return Some(self.context_menu(position, &items));
            }
        };
        let steps = self.steps();
        let step = steps.iter().find(|s| s.id == id)?;
        let rollback = self.session().rollback;
        let cursor_below = rollback == Rollback::After(id)
            || (rollback == Rollback::End && steps.last().is_some_and(|s| s.id == id));
        let mut items = vec![
            menu_item("Edit", Some(Message::Step(StepMessage::EditStep(id)))).shortcut("Enter"),
            menu_item(
                "Rename",
                Some(Message::Step(StepMessage::StartRename(RenameTarget::Step(
                    id,
                )))),
            )
            .shortcut("F2"),
        ];
        if has_eye(step_kind(&step.operation)) {
            let hidden = self.session().step_hidden(self.persistent().steps(), id);
            items.push(
                menu_item(
                    if hidden { "Show" } else { "Hide" },
                    Some(Message::Panel(PanelMessage::ToggleStepVisibility(id))),
                )
                .shortcut("H"),
            );
        }
        items.push(menu_item(
            "Roll back to here",
            (!cursor_below).then_some(Message::Step(StepMessage::SetRollback(Rollback::After(id)))),
        ));
        if rollback != Rollback::End {
            items.push(menu_item(
                "Roll to end",
                Some(Message::Step(StepMessage::SetRollback(Rollback::End))),
            ));
        }
        items.push(menu_separator());
        items.push(
            menu_item("Delete", Some(Message::Step(StepMessage::DeleteStep))).shortcut("Del"),
        );
        Some(self.context_menu(position, &items))
    }

    /// A context menu of `items` at `position`, kept inside the window.
    fn context_menu(
        &self,
        position: iced::Point,
        items: &[icara::MenuItem<Message>],
    ) -> iced::Element<'_, Message> {
        let window = self.doc.viewport.bounds();
        #[allow(clippy::cast_precision_loss, reason = "menus have a handful of rows")]
        let height = icara::menu::ROW_HEIGHT.mul_add(items.len() as f32, 8.0);
        let position = iced::Point::new(
            position
                .x
                .clamp(0.0, (window.width - icara::menu::MENU_WIDTH).max(0.0)),
            position.y.clamp(0.0, (window.height - height).max(0.0)),
        );
        icara::context_menu(
            position,
            items,
            self.menu_submenu,
            Message::HoverMenu,
            Message::CloseMenu,
        )
    }

    pub(crate) fn design_panel(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, scrollable, text};

        let mut body = column![scrollable(self.timeline()).width(iced::Length::Fill)];
        if let Some(notice) = self
            .doc
            .part
            .reorder_notice
            .as_ref()
            .filter(|_| self.draft().is_none())
        {
            body = body.push(
                text(notice.clone())
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::DANGER),
            );
        }
        icara::collapsible_panel(
            "Design",
            self.part_session.design_collapsed,
            Message::Panel(PanelMessage::ToggleDesignPanel),
            None,
            container(body.spacing(4)).max_height(self.design_max_height()),
        )
        .style(icara::theme::panel_translucent_style)
        .width(iced::Length::Fill)
        .into()
    }

    /// Design grows with its content up to 55% of the left column.
    fn design_max_height(&self) -> f32 {
        let column = self.doc.viewport.bounds().height - crate::PANEL_TOP - COLUMN_MARGIN;
        (column * 0.55).max(120.0)
    }

    /// The steps on the rail, with the cursor between them or the open
    /// draft in its place.
    #[allow(clippy::too_many_lines)]
    fn timeline(&self) -> iced::Element<'_, Message> {
        use iced::widget::{row, space, text};

        let session = self.session();
        let draft = session.draft.clone();
        let (step_errors, step_warnings) = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| (s.step_errors, s.step_warnings))
            .unwrap_or_default();
        let mut steps = self.steps();
        if let Some(draft) = &draft {
            draft.splice_into(&mut steps);
        }
        let draft_index = draft
            .as_ref()
            .and_then(|d| steps.iter().position(|s| s.id == d.step.id));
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
                    text("\u{283f}").size(icara::theme::TEXT_LARGE)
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
            && self.doc.part.active_field != Some(crate::part::selection::PickField::Features);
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
            let error = step_errors
                .iter()
                .find(|e| e.step == step.id)
                .map(|e| e.error.to_string());
            let warning = step_warnings
                .iter()
                .find(|w| w.step == step.id)
                .map(|w| w.message.clone());
            rows.push((
                self.step_row(step, mark, draft.is_some(), error, warning, !finish_first),
                mark,
            ));
        }
        if steps.is_empty() {
            rows.push(cursor_row());
            rows.push((
                iced::widget::container(
                    text("Create a sketch to start")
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
        let mut timeline = icara::timeline(rows).on_press_outside(Message::Blur);
        if draft.is_none() && !steps.is_empty() {
            let design = self.persistent().clone();
            timeline = timeline
                .on_cursor_drag(|gap| Message::Step(StepMessage::CursorDrag(gap)))
                .on_reorder(
                    move |from, to| design.order_blocker(from, to).is_none(),
                    |from, to| Message::Step(StepMessage::ReorderStep(from, to)),
                );
        }
        let body = iced::widget::mouse_area(timeline)
            .on_press(Message::Step(StepMessage::ClearRowSelection));
        match draft {
            Some(draft) if finish_first => icara::tooltip(
                body,
                format!("Finish or cancel {} first", self.step_title(&draft.step)),
            ),
            _ => body.into(),
        }
    }

    /// One timeline row: glyph, name, and an eye for reference geometry.
    fn step_row(
        &self,
        step: &Step,
        mark: RailMark,
        drafting: bool,
        error: Option<String>,
        warning: Option<String>,
        tip: bool,
    ) -> iced::Element<'_, Message> {
        let kind = step_kind(&step.operation);
        let feature_pick = mark == RailMark::Active && self.picks_feature_row(step);
        let state = match mark {
            RailMark::Draft => RowState::Draft,
            RailMark::RolledBack | RailMark::Cursor => RowState::RolledBack,
            RailMark::Active if drafting && !feature_pick => RowState::Disabled,
            RailMark::Active => RowState::Normal,
        };
        let eye = (has_eye(kind) && mark != RailMark::Draft).then(|| {
            let hidden = self
                .session()
                .step_hidden(self.persistent().steps(), step.id);
            icara::eye_toggle(
                hidden,
                (mark == RailMark::Active)
                    .then_some(Message::Panel(PanelMessage::ToggleStepVisibility(step.id))),
            )
            .into()
        });
        let name: icara::NameCell<'_, Message> = match &self.doc.part.renaming {
            Some(renaming) if renaming.target == RenameTarget::Step(step.id) => {
                icara::NameCell::Editor(icara::commit_outside(
                    icara::inline_text(
                        RENAME_FIELD,
                        &renaming.text,
                        |text| Message::Step(StepMessage::RenameInput(text)),
                        Message::Step(StepMessage::CommitRename),
                    ),
                    Message::Step(StepMessage::CommitRename),
                    Message::Escape,
                ))
            }
            _ => self.step_title(step).into(),
        };
        let mut row = icara::tree_row(icara::RowIcon::Text(row_glyph(&step.operation)), name)
            .trailing(eye)
            .state(state)
            .error(error.is_some())
            .warning(warning.is_some())
            .selected(if feature_pick {
                self.draft().is_some_and(|d| match &d.step.operation {
                    ModelingOperation::Pattern(p) => p.source_steps().contains(&step.id),
                    _ => false,
                })
            } else {
                !drafting
                    && (self.doc.part.tree_selected == Some(step.id)
                        || self.doc.part.params.shown_uses.contains(&step.id))
            });
        if feature_pick {
            row = row.on_press(Message::Step(StepMessage::SelectRow(step.id)));
        } else if !drafting {
            let id = step.id;
            row = row
                .on_press(Message::Step(StepMessage::SelectRow(id)))
                .on_double_click(Message::Step(StepMessage::EditStep(id)))
                .on_right_press(move |at| Message::OpenMenu(MenuTarget::Step(id), at));
        }
        match error.or(warning).filter(|_| tip) {
            Some(notice) => icara::tooltip(row, notice),
            None => row.into(),
        }
    }
}

/// The tree key a key press stands for, if any.
pub fn tree_key(
    key: &iced::keyboard::Key,
    modifiers: iced::keyboard::Modifiers,
) -> Option<TreeKey> {
    use iced::keyboard::{key::Named, Key};
    if modifiers.command() || modifiers.control() || modifiers.alt() || modifiers.shift() {
        return None;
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

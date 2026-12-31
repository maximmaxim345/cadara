//! The Move tool of a sketch: its dialog, its handles and its live preview.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::tool::sketch_names::{element_name, polygon_name};
use modeling_module::tool::sketch_transform as tool;
use workspace::Read;

use crate::numbers::{Field, Input, NumberMessage, Unit};
use modeling_module::operation::sketch::{Point2D, Sketch, SketchChange, SketchEntity};
use modeling_module::operation::sketch_commit::followed_changes;
use modeling_module::operation::sketch_pattern::copy_id;
use modeling_module::operation::sketch_solve::{apply_solution_from, solve_typed};
use modeling_module::operation::sketch_transform::{
    PickError, TransformCenter, TransformValue, TransformValues, Transformed,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::placement::Placement;
use modeling_module::session_data::{SessionChange, TransformDialog, TransformDraft};
use modeling_workspace::viewport::manipulator::{Manipulator, PlaneAxes};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use sketch_solver::SolveStatus;
use std::collections::BTreeMap;
use uuid::Uuid;

/// What clicks in the view go to while the move dialog is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransformField {
    Picks,
    Center,
}

#[derive(Debug, Clone, Copy)]
pub enum TransformMessage {
    Open,
    /// Starts or stops picking into a field.
    Activate(TransformField),
    Clear(TransformField),
    Copy(bool),
    Accept,
    Cancel,
    /// Takes a pick like a click while the dialog picks curves and points.
    #[cfg(debug_driver)]
    Pick(SketchPick),
    #[cfg(debug_driver)]
    SetCenter(TransformCenter),
}

/// The sketch an open move dialog started from.
#[derive(Debug)]
pub struct MoveStart {
    dialog: Uuid,
    /// With projected edges resolved.
    sketch: Sketch,
    /// Changes taking the stored sketch to where the model has it.
    followed: Vec<SketchChange>,
}

/// The dialog last built, with what it writes or why it writes nothing.
pub type TransformState = Option<(Uuid, TransformDialog, Result<Transformed, String>)>;

pub const fn transform_unit(value: TransformValue) -> Unit {
    match value {
        TransformValue::Angle => Unit::Degree,
        TransformValue::X | TransformValue::Y => Unit::Millimeter,
        TransformValue::Scale => Unit::Factor,
    }
}

pub fn field_id(value: TransformValue) -> iced::widget::Id {
    iced::widget::Id::from(format!("transform-number-{}", value.label()))
}

impl PartWorkspace {
    fn picks_summary(sketch: &Sketch, picks: &[Uuid]) -> Option<String> {
        let name = |id: Uuid| {
            sketch.polygon_of(id).map_or_else(
                || element_name(sketch, SketchPick::of(sketch, id)),
                |(polygon, _)| polygon_name(sketch, polygon),
            )
        };
        let curves = picks
            .iter()
            .filter(|id| sketch.entity(**id).is_some())
            .count();
        let counted = |count: usize, what: &str| match count {
            0 => None,
            1 => Some(format!("1 {what}")),
            _ => Some(format!("{count} {what}s")),
        };
        match picks {
            [] => None,
            [id] => Some(name(*id)),
            _ => Some(
                [
                    counted(curves, "curve"),
                    counted(picks.len() - curves, "point"),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(", "),
            ),
        }
    }

    /// The open move dialog.
    pub(crate) fn transform_draft<'v>(cx: &ViewCx<'v>) -> Option<&'v TransformDraft> {
        Self::session(cx).sketch_transform.as_ref()
    }

    /// The Move tool of the Modify group.
    pub(crate) fn transform_tool(cx: &ViewCx<'_>) -> icara::Tool<Message> {
        let blocked = Self::fillet_draft(cx).is_some()
            || Self::pattern_draft(cx).is_some()
            || Self::polygon_draft(cx).is_some();
        icara::Tool::new(
            icara::Icon::Move,
            "Move",
            Self::transform_draft(cx).is_some(),
            (!blocked).then_some(Message::SketchTransform(TransformMessage::Open)),
        )
        .search_names(&[
            "transform",
            "translate",
            "rotate",
            "scale",
            "resize",
            "copy",
            "duplicate",
        ])
        .help(Some(crate::sketch_help::TRANSFORM))
        .tip(blocked.then_some(workspace_kit::views::open_dialog_tip()))
    }

    pub(crate) fn update_sketch_transform(&mut self, cx: &mut Cx<'_>, message: TransformMessage) {
        match message {
            TransformMessage::Open => self.open_transform(cx),
            TransformMessage::Activate(field) => {
                let empty = Self::transform_draft(&cx.read())
                    .is_none_or(|edit| edit.dialog.picks.is_empty());
                self.transform_field = if self.transform_field != Some(field) {
                    Some(field)
                } else if empty {
                    Some(TransformField::Picks)
                } else {
                    None
                };
            }
            TransformMessage::Clear(TransformField::Picks) => {
                self.change_transform(cx, |edit| edit.dialog.picks.clear());
                self.transform_field = Some(TransformField::Picks);
            }
            TransformMessage::Clear(TransformField::Center) => {
                self.change_transform(cx, |edit| edit.dialog.center = TransformCenter::Middle);
            }
            TransformMessage::Copy(copy) => {
                self.change_transform(cx, |edit| edit.dialog.copy = copy);
            }
            TransformMessage::Accept => self.accept_transform(cx),
            TransformMessage::Cancel => self.cancel_transform(cx),
            #[cfg(debug_driver)]
            TransformMessage::Pick(pick) => self.pick_moved(cx, pick, false),
            #[cfg(debug_driver)]
            TransformMessage::SetCenter(center) => {
                self.change_transform(cx, |edit| edit.dialog.center = center);
            }
        }
    }

    fn open_transform(&mut self, cx: &mut Cx<'_>) {
        if Self::sketch_dialog_open(&cx.read()) || !self.clear_for_dialog(cx) {
            return;
        }
        let Some((_, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return;
        };
        let selected = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.tools.sketch_boxed = false;
                std::mem::take(&mut s.tools.sketch_selection)
            })
            .unwrap_or_default();
        let (dialog, refused) = tool::opened(&sketch, selected);
        let id = Uuid::new_v4();
        let stored = Self::draft(&cx.read()).and_then(|draft| match &draft.item.operation {
            ModelingOperation::Sketch(stored) => Some(stored.clone()),
            _ => None,
        });
        self.move_start = stored.map(|stored| MoveStart {
            dialog: id,
            followed: followed_changes(&stored, &sketch),
            sketch: sketch.clone(),
        });
        self.transform_field = Some(TransformField::Picks);
        self.transform_typing = None;
        self.transform_target = None;
        let history = Self::draft(&cx.read()).map_or(0, |d| d.history.len());
        Self::commit_session(
            cx,
            SessionChange::SetSketchTransform(Some(TransformDraft {
                id,
                opened: dialog.clone(),
                dialog,
                texts: BTreeMap::new(),
                history,
            })),
        );
        if let Some((pick, error)) = refused {
            self.refuse_moved(&sketch, pick, error);
        }
    }

    /// The sketch the open dialog moves, as it was before the preview.
    fn moving_sketch(&self, cx: &ViewCx<'_>) -> Option<Sketch> {
        let edit = Self::transform_draft(cx)?;
        if let Some(start) = self.move_start.as_ref().filter(|s| s.dialog == edit.id) {
            return Some(start.sketch.clone());
        }
        let draft = Self::draft(cx)?;
        let operation = draft
            .history
            .get(edit.history)
            .map_or(&draft.item.operation, |checkpoint| {
                &checkpoint.snapshot.operation
            });
        match operation {
            ModelingOperation::Sketch(stored) => {
                Some(Self::shown_sketch(cx, draft.item.id, stored))
            }
            _ => None,
        }
    }

    /// What the open dialog writes, or why it writes nothing.
    fn transformed(&self, cx: &ViewCx<'_>) -> Option<Result<Transformed, String>> {
        let edit = Self::transform_draft(cx)?;
        if let Some((id, dialog, built)) = &*self.transform_built.borrow() {
            if *id == edit.id && *dialog == edit.dialog {
                return Some(built.clone());
            }
        }
        let sketch = self.moving_sketch(cx)?;
        let step = Self::step(cx, Self::session(cx).active_sketch?)?;
        let built = tool::build(
            &sketch,
            edit.id,
            &edit.dialog,
            &**cx.view,
            &tool::expressed(&step),
            |id| Self::conflict_name(cx, step.id, &sketch, id),
        );
        *self.transform_built.borrow_mut() = Some((edit.id, edit.dialog.clone(), built.clone()));
        Some(built)
    }

    /// Changes the open dialog, previewing it in the sketch when what it does changed.
    fn change_transform(&self, cx: &mut Cx<'_>, change: impl FnOnce(&mut TransformDraft)) {
        let Some(before) = Self::transform_draft(&cx.read()).cloned() else {
            return;
        };
        let mut edit = before.clone();
        change(&mut edit);
        if edit == before {
            return;
        }
        let previews = edit.dialog != before.dialog;
        Self::commit_session(cx, SessionChange::SetSketchTransform(Some(edit)));
        if previews {
            self.preview_transform(cx);
        }
    }

    /// Writes what the open dialog does into the draft in place of its previous preview.
    fn preview_transform(&self, cx: &mut Cx<'_>) {
        let Some((id, history)) = Self::transform_draft(&cx.read()).map(|e| (e.id, e.history))
        else {
            return;
        };
        let built = self.transformed(&cx.read());
        if Self::draft(&cx.read()).is_some_and(|d| d.history.len() > history) {
            Self::commit_session(cx, SessionChange::RevertDraft(history));
        }
        let (Some(Ok(transformed)), Some(step)) = (built, Self::session(&cx.read()).active_sketch)
        else {
            return;
        };
        let changes = self
            .move_start
            .iter()
            .filter(|start| start.dialog == id)
            .flat_map(|start| start.followed.iter().cloned())
            .chain(transformed.changes)
            .collect();
        Self::edit_sketch(cx, step, changes);
    }

    /// Starts the open dialog over from its sketch with the values the expressions have now, which a
    /// changed parameter gives the previews of the other dialogs by itself.
    pub(crate) fn restart_transform(&mut self, cx: &mut Cx<'_>) {
        let read = cx.read();
        let (Some(edit), Some(draft)) = (Self::transform_draft(&read), Self::draft(&read)) else {
            return;
        };
        let mut opened = draft.item.clone();
        if let Some(checkpoint) = draft.history.get(edit.history) {
            opened.operation.clone_from(&checkpoint.snapshot.operation);
            opened
                .expressions
                .clone_from(&checkpoint.snapshot.expressions);
        }
        let resolved = Self::persistent(&read)
            .resolved(&opened, &Self::outer_parameters(&read))
            .0;
        let (ModelingOperation::Sketch(stored), ModelingOperation::Sketch(resolved)) =
            (&opened.operation, &resolved.operation)
        else {
            return;
        };
        let mut sketch = Self::shown_sketch(&read, opened.id, resolved);
        if opened.solves_in_walk() {
            let solved = solve_typed(&sketch);
            if solved.status == SolveStatus::Converged {
                apply_solution_from(&mut sketch, &solved, stored);
            }
        }
        let start = MoveStart {
            dialog: edit.id,
            followed: followed_changes(stored, &sketch),
            sketch,
        };
        if self
            .move_start
            .as_ref()
            .is_some_and(|s| s.dialog == start.dialog && s.sketch == start.sketch)
        {
            return;
        }
        self.move_start = Some(start);
        *self.transform_built.borrow_mut() = None;
        self.preview_transform(cx);
    }

    /// Why the dialog cannot be accepted, `None` when it can.
    pub(crate) fn transform_blocker(&self, cx: &ViewCx<'_>) -> Option<String> {
        let edit = Self::transform_draft(cx)?;
        if edit.texts.iter().any(|(value, text)| {
            self.parse_field(cx, Field::SketchTransform(*value), text)
                .is_none()
        }) {
            return Some("Fix the values first.".into());
        }
        self.transformed(cx)?.err()
    }

    /// Keeps what the dialog previews, its copied dimensions following the expressions of the original ones.
    fn accept_transform(&mut self, cx: &mut Cx<'_>) {
        if self.transform_blocker(&cx.read()).is_some() {
            self.blink_prompt();
            return;
        }
        let copied = match self.transformed(&cx.read()) {
            Some(Ok(transformed)) => transformed.copied,
            _ => return,
        };
        let Some(step) = Self::session(&cx.read()).active_sketch else {
            return;
        };
        let expressions = Self::step(&cx.read(), step).map_or_else(Vec::new, |s| s.expressions);
        for (source, copy) in copied {
            let expression = expressions
                .iter()
                .find(|(input, _)| *input == Input::Dimension(source))
                .map(|(_, expression)| expression.clone());
            if expression.is_some() {
                Self::set_step_expression(cx, step, Input::Dimension(copy), expression);
            }
        }
        self.close_transform_dialog(cx);
    }

    fn cancel_transform(&mut self, cx: &mut Cx<'_>) {
        let Some(history) = Self::transform_draft(&cx.read()).map(|e| e.history) else {
            return;
        };
        Self::commit_session(cx, SessionChange::RevertDraft(history));
        self.close_transform_dialog(cx);
    }

    fn close_transform_dialog(&mut self, cx: &mut Cx<'_>) {
        self.transform_field = None;
        self.transform_typing = None;
        self.transform_target = None;
        self.move_start = None;
        *self.transform_built.borrow_mut() = None;
        if Self::transform_draft(&cx.read()).is_some() {
            Self::commit_session(cx, SessionChange::SetSketchTransform(None));
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.highlighted.clear());
    }

    /// Whether the open dialog differs from what it opened with.
    pub(crate) fn transform_changed(cx: &ViewCx<'_>) -> bool {
        Self::transform_draft(cx)
            .is_some_and(|edit| edit.dialog != edit.opened || !edit.texts.is_empty())
    }

    fn refuse_moved(&mut self, sketch: &Sketch, pick: SketchPick, error: PickError) {
        match error {
            PickError::Copy => self.notify_copies(sketch, &[pick]),
            PickError::Origin | PickError::Projected => self.notify(error.to_string()),
        }
    }

    /// Adds `pick` to what moves, or takes it out unless a box picked it.
    fn pick_moved(&mut self, cx: &mut Cx<'_>, pick: SketchPick, boxed: bool) {
        let (Some(sketch), Some(edit)) = (
            self.moving_sketch(&cx.read()),
            Self::transform_draft(&cx.read()),
        ) else {
            return;
        };
        let id = tool::source_of(&sketch, edit.id, pick.id());
        if let Err(error) = sketch.takes_transform(id) {
            if !boxed {
                self.refuse_moved(&sketch, SketchPick::of(&sketch, id), error);
                self.blink_prompt();
            }
            return;
        }
        let id = tool::whole_pick(&sketch, id);
        self.change_transform(cx, |edit| {
            let picks = &mut edit.dialog.picks;
            match picks.iter().position(|p| *p == id) {
                Some(_) if boxed => {}
                Some(at) => {
                    picks.remove(at);
                }
                None => picks.push(id),
            }
        });
    }

    /// Turns the picks about the picked point, the center of the picked circle or arc, or `at` where neither lies.
    fn pick_center(&mut self, cx: &mut Cx<'_>, pick: Option<SketchPick>, at: Option<Point2D>) {
        let (Some(sketch), Some(edit)) = (
            self.moving_sketch(&cx.read()),
            Self::transform_draft(&cx.read()),
        ) else {
            return;
        };
        let shift = edit.dialog.values;
        let source = pick.map(|pick| tool::source_of(&sketch, edit.id, pick.id()));
        let point = source.and_then(|id| match sketch.entity(id) {
            Some(SketchEntity::Circle { center, .. } | SketchEntity::Arc { center, .. }) => {
                Some(center)
            }
            Some(_) => None,
            None => sketch.point_position(id).map(|_| id),
        });
        let Some(center) = point
            .map(TransformCenter::Point)
            // The place clicked is where the center lies once the distances shifted it.
            .or_else(|| {
                at.map(|at| TransformCenter::At(Point2D::new(at.x - shift.x, at.y - shift.y)))
            })
        else {
            return;
        };
        self.change_transform(cx, |edit| edit.dialog.center = center);
        self.transform_field = Some(TransformField::Picks);
    }

    /// Routes clicks in the sketch to the dialog's active field. Runs after every message.
    pub(crate) fn apply_transform_picks(&mut self, cx: &mut Cx<'_>) {
        if Self::transform_draft(&cx.read()).is_none() {
            return;
        }
        if Self::session(&cx.read())
            .active_sketch
            .is_none_or(|id| !Self::drafting(&cx.read(), id))
        {
            self.close_transform_dialog(cx);
            return;
        }
        let (picks, boxed, at) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                (
                    std::mem::take(&mut s.tools.sketch_selection),
                    std::mem::take(&mut s.tools.sketch_boxed),
                    s.outbox
                        .take(|request| match request {
                            ViewRequest::SketchPlace(at) => Some(*at),
                            _ => None,
                        })
                        .pop(),
                )
            })
            .unwrap_or_default();
        match self.transform_field {
            Some(TransformField::Picks) => {
                for pick in picks {
                    self.pick_moved(cx, pick, boxed);
                }
            }
            Some(TransformField::Center) if !boxed => {
                self.pick_center(cx, picks.first().copied(), at);
            }
            _ => {}
        }
    }

    /// Shows what the open dialog moves, or its copy. Runs after every message.
    pub(crate) fn sync_transform_highlight(cx: &ViewCx<'_>) {
        let (Some(edit), Some((_, sketch))) = (Self::transform_draft(cx), Self::active_sketch(cx))
        else {
            return;
        };
        let shown = |id: Uuid| {
            let copy = copy_id(edit.id, id, 1);
            if edit.dialog.copy
                && (sketch.entity(copy).is_some() || sketch.point_position(copy).is_some())
            {
                copy
            } else {
                id
            }
        };
        let picks: Vec<SketchPick> = edit
            .dialog
            .picks
            .iter()
            .flat_map(|id| {
                sketch.polygon_of(*id).map_or_else(
                    || vec![SketchPick::of(&sketch, shown(*id))],
                    |(polygon, _)| {
                        let copy = copy_id(edit.id, polygon, 1);
                        let polygon = if edit.dialog.copy && sketch.polygon(copy).is_some() {
                            copy
                        } else {
                            polygon
                        };
                        sketch
                            .polygon_curves(polygon)
                            .into_iter()
                            .map(SketchPick::Entity)
                            .collect()
                    },
                )
            })
            .collect();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.highlighted = picks);
    }

    /// The handles of the open dialog, in the sketch plane at the center of its turn.
    #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
    pub(crate) fn transform_manipulator(&self, cx: &ViewCx<'_>) -> Option<Manipulator> {
        let edit = Self::transform_draft(cx)?;
        if edit.dialog.picks.is_empty() {
            return None;
        }
        let center = tool::center_of(&self.moving_sketch(cx)?, &edit.dialog, &**cx.view)?;
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let frame = state.view.last_sketch_frame.as_ref()?;
        let pivot = frame.lift(center);
        let axis = |v: [f64; 3]| glam::Vec3::from_array(v.map(|c| c as f32));
        let TransformValues { x, y, angle, .. } = edit.dialog.values;
        Some(Manipulator {
            step: Self::session(cx).active_sketch?,
            placement: Placement {
                translation: [x, y, 0.0],
                rotation_deg: [0.0, 0.0, angle],
            },
            pivot: [pivot.x(), pivot.y(), pivot.z()],
            plane: Some(PlaneAxes {
                x: axis(frame.x_axis.into()),
                y: axis(frame.y_axis.into()),
            }),
            touch_sized: true,
        })
    }

    /// Takes the placement the dragged handle reached, which replaces the text of each number it changes.
    pub(crate) fn drag_transform(&mut self, cx: &mut Cx<'_>, placement: Placement) {
        let [x, y, _] = placement.translation;
        self.transform_typing = None;
        self.change_transform(cx, |edit| {
            let dragged = TransformValues {
                x,
                y,
                angle: placement.rotation_deg[2],
                ..edit.dialog.values
            };
            edit.texts.retain(|value, _| {
                edit.dialog.values.get(*value).to_bits() == dragged.get(*value).to_bits()
            });
            edit.dialog.values = dragged;
        });
    }

    /// Esc during a drag of a handle: puts the selection back to where the drag found it.
    pub(crate) fn cancel_transform_drag(&mut self, cx: &mut Cx<'_>) -> bool {
        if Self::transform_draft(&cx.read()).is_none() {
            return false;
        }
        let start: Option<Placement> = cx
            .viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::cancel_manipulator_drag)
            .flatten();
        let Some(start) = start else {
            return false;
        };
        self.drag_transform(cx, start);
        true
    }

    /// The number of the open dialog that typing goes to: the one Tab moved to, else the first.
    fn transform_typing_target(&self) -> TransformValue {
        self.transform_target.unwrap_or(TransformValue::X)
    }

    /// Whether the field of `value` shows that typing goes into it.
    pub(crate) fn transform_field_ready(&self, cx: &ViewCx<'_>, value: TransformValue) -> bool {
        self.transform_typing.is_none()
            && Self::transform_draft(cx).is_some()
            && self.transform_typing_target() == value
    }

    /// Typing into the field of `value` starts, remembering the dialog to go back to.
    pub(crate) fn note_transform_typing(&mut self, cx: &ViewCx<'_>, value: TransformValue) {
        if self
            .transform_typing
            .as_ref()
            .is_some_and(|(v, _)| *v == value)
        {
            return;
        }
        self.transform_typing = Self::transform_draft(cx).map(|edit| (value, edit.clone()));
    }

    /// A digit, `.` or `-` typed outside text fields while the dialog is open: replaces its number that takes typing.
    pub(crate) fn type_transform(
        &mut self,
        cx: &mut Cx<'_>,
        text: &str,
    ) -> Option<iced::Task<Message>> {
        let edit = Self::transform_draft(&cx.read())?;
        let (value, typed) = match &self.transform_typing {
            Some((value, _)) => (
                *value,
                format!(
                    "{}{text}",
                    edit.texts.get(value).cloned().unwrap_or_default()
                ),
            ),
            None => (self.transform_typing_target(), text.to_string()),
        };
        self.note_transform_typing(&cx.read(), value);
        self.update_number_text(cx, Field::SketchTransform(value), typed);
        cx.request(workspace::Request::ShowDialogInputs);
        let id = field_id(value);
        Some(
            icara::system_keyboard::focus(id.clone())
                .chain(iced::widget::operation::move_cursor_to_end(id)),
        )
    }

    /// Enter: keeps what was typed, or accepts the dialog when nothing was.
    pub(crate) fn submit_transform(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if self.transform_typing.take().is_some() {
            self.params.typing = None;
            return crate::value_box::unfocus();
        }
        self.accept_transform(cx);
        iced::Task::none()
    }

    /// Esc while typing: puts the dialog's numbers back as typing found them. Returns whether it was typed into.
    pub(crate) fn cancel_transform_typing(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some((_, before)) = self.transform_typing.take() else {
            return false;
        };
        self.change_transform(cx, |edit| {
            edit.texts = before.texts;
            edit.dialog.values = before.dialog.values;
        });
        self.params.typing = None;
        true
    }

    /// The number of the open dialog that is typed into, else the one typing goes to.
    pub(crate) fn current_transform_value(&self, cx: &ViewCx<'_>) -> Option<TransformValue> {
        Self::transform_draft(cx)?;
        Some(
            self.transform_typing
                .as_ref()
                .map_or_else(|| self.transform_typing_target(), |(value, _)| *value),
        )
    }

    /// The text a number field of the dialog shows: what was typed, else its value.
    pub(crate) fn transform_field_text(cx: &ViewCx<'_>, value: TransformValue) -> Option<String> {
        let edit = Self::transform_draft(cx)?;
        Some(edit.texts.get(&value).cloned().unwrap_or_else(|| {
            Self::value_text(cx, transform_unit(value), edit.dialog.values.get(value))
        }))
    }

    /// `value` of the open dialog when typing into it started and as it is now.
    pub(crate) fn transform_started_and_now(
        &self,
        cx: &ViewCx<'_>,
        value: TransformValue,
    ) -> [Option<f64>; 2] {
        let typing = self.transform_typing.as_ref().filter(|(v, _)| *v == value);
        let held = |edit: &TransformDraft| edit.dialog.values.get(value);
        [
            typing.map(|(_, edit)| held(edit)),
            Self::transform_draft(cx).map(held),
        ]
    }

    /// Takes typed text of a number field of the dialog, previewing it when it evaluates.
    pub(crate) fn transform_number_input(
        &self,
        cx: &mut Cx<'_>,
        value: TransformValue,
        text: String,
    ) {
        let parsed = self.parse_field(&cx.read(), Field::SketchTransform(value), &text);
        self.change_transform(cx, |edit| {
            edit.texts.insert(value, text);
            if let Some(typed) = parsed {
                edit.dialog.values.set(value, typed);
            }
        });
    }

    /// The move dialog in place of the Sketch dialog.
    pub(crate) fn transform_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<icara::Dialog<'a, Message>> {
        use iced::widget::column;

        let edit = Self::transform_draft(cx)?;
        let sketch = self.moving_sketch(cx)?;
        let blocker = self.transform_blocker(cx);
        let prompt = if self.transform_field == Some(TransformField::Center) {
            "Pick a point or a place to turn about.".to_string()
        } else {
            blocker
                .clone()
                .unwrap_or_else(|| "Set the place, then Accept.".to_string())
        };
        let message = Message::SketchTransform;
        let center = match edit.dialog.center {
            TransformCenter::Middle => "Middle of the selection".to_string(),
            TransformCenter::Point(id) => element_name(&sketch, SketchPick::Point(id)),
            TransformCenter::At(at) => format!(
                "{}, {} {}",
                Self::value_text(cx, Unit::Millimeter, at.x),
                Self::value_text(cx, Unit::Millimeter, at.y),
                Self::units(cx).suffix(Unit::Millimeter)
            ),
        };
        let mut center_field = icara::selection_field("Center", Some(center), "")
            .active(self.transform_field == Some(TransformField::Center))
            .on_activate(message(TransformMessage::Activate(TransformField::Center)));
        if edit.dialog.center != TransformCenter::Middle {
            center_field =
                center_field.on_clear(message(TransformMessage::Clear(TransformField::Center)));
        }
        let number = |value: TransformValue| {
            self.number_field(
                cx,
                Field::SketchTransform(value),
                value.label(),
                Self::transform_field_text(cx, value).unwrap_or_default(),
                Some(Message::Number(NumberMessage::Submit)),
                Some(field_id(value)),
            )
        };
        let losses = match self.transformed(cx) {
            Some(Ok(built)) => Self::session(cx).active_sketch.map_or_default(|step| {
                tool::losses(&sketch, edit.dialog.copy, &built, |id| {
                    Self::conflict_name(cx, step, &sketch, id)
                })
            }),
            _ => Vec::new(),
        };
        let body = column![
            Self::step(cx, Self::session(cx).active_sketch?).map(|step| {
                let mut lines = self.status_lines(cx, &step, |_| false);
                lines.extend(losses.into_iter().map(icara::StatusLine::warning));
                lines.extend(self.note_lines(cx, &step));
                icara::status_block(lines)
            }),
            column![
                icara::selection_field(
                    "Curves and points",
                    Self::picks_summary(&sketch, &edit.dialog.picks),
                    "Pick curves or points",
                )
                .active(self.transform_field == Some(TransformField::Picks))
                .on_activate(message(TransformMessage::Activate(TransformField::Picks)))
                .on_clear(message(TransformMessage::Clear(TransformField::Picks))),
                number(TransformValue::X),
                number(TransformValue::Y),
                number(TransformValue::Angle),
                number(TransformValue::Scale),
                center_field,
                icara::checkbox("Copy", edit.dialog.copy, |copy| {
                    Message::SketchTransform(TransformMessage::Copy(copy))
                }),
            ]
            .spacing(8)
        ];
        let hints = self.number_hints(
            cx,
            TransformValue::ALL.map(|value| {
                (
                    Field::SketchTransform(value),
                    value.label(),
                    Self::transform_field_text(cx, value),
                )
            }),
        );
        Some(
            icara::Dialog::new("Move", body)
                .hint(Some(self.prompt_above_footer(prompt, hints)))
                .hold(&"Move")
                .actions(
                    ("Cancel", Some(message(TransformMessage::Cancel))),
                    (
                        "Accept",
                        blocker
                            .is_none()
                            .then_some(message(TransformMessage::Accept)),
                    ),
                ),
        )
    }

    /// Debug summary of the open dialog.
    #[cfg(debug_driver)]
    pub(crate) fn transform_dump(&self, cx: &ViewCx<'_>) -> String {
        let Some(edit) = Self::transform_draft(cx) else {
            return "closed".into();
        };
        let sketch = self.moving_sketch(cx).unwrap_or_default();
        let losses = match self.transformed(cx) {
            Some(Ok(built)) => Self::session(cx).active_sketch.map_or_default(|step| {
                tool::losses(&sketch, edit.dialog.copy, &built, |id| {
                    Self::conflict_name(cx, step, &sketch, id)
                })
            }),
            _ => Vec::new(),
        };
        format!(
            "picks={} field={:?} values={:?} center={:?} copy={} losses={losses:?} blocker={:?}",
            edit.dialog.picks.len(),
            self.transform_field,
            edit.dialog.values,
            tool::center_of(&sketch, &edit.dialog, &**cx.view),
            edit.dialog.copy,
            self.transform_blocker(cx)
        )
    }

    /// Move dialog messages of the debug driver, `None` for names they don't take.
    #[cfg(debug_driver)]
    pub(crate) fn debug_transform_message(
        cx: &ViewCx<'_>,
        head: &str,
        arg: &str,
    ) -> Option<Message> {
        let (_, sketch) = Self::active_sketch(cx)?;
        let open = Self::transform_draft(cx).is_some();
        let index = || arg.parse::<usize>().ok();
        let message = |m| Some(Message::SketchTransform(m));
        match head {
            "smove" => message(TransformMessage::Open),
            "smcurve" => message(TransformMessage::Pick(SketchPick::Entity(
                sketch.entities.get(index()?)?.0,
            ))),
            "smpoint" => message(TransformMessage::Pick(SketchPick::Point(
                sketch.points.get(index()?)?.0,
            ))),
            "smcenter" => message(TransformMessage::SetCenter(match arg {
                "middle" => TransformCenter::Middle,
                "origin" => TransformCenter::Point(modeling_module::operation::sketch::ORIGIN),
                _ => match arg.split_once(',') {
                    Some((x, y)) => {
                        TransformCenter::At(Point2D::new(x.parse().ok()?, y.parse().ok()?))
                    }
                    None => TransformCenter::Point(sketch.points.get(index()?)?.0),
                },
            })),
            "smpick" => message(TransformMessage::Activate(match arg {
                "center" => TransformField::Center,
                _ => TransformField::Picks,
            })),
            "smcopy" => message(TransformMessage::Copy(arg != "0")),
            "smaccept" => message(TransformMessage::Accept),
            "smcancel" => message(TransformMessage::Cancel),
            "smvalue" | "value" if open => {
                let (name, text) = arg.split_once('=')?;
                let value = match name {
                    "x" => TransformValue::X,
                    "y" => TransformValue::Y,
                    "angle" => TransformValue::Angle,
                    "scale" => TransformValue::Scale,
                    _ => return None,
                };
                Some(Message::Number(NumberMessage::NumberText(
                    Field::SketchTransform(value),
                    text.into(),
                )))
            }
            _ => None,
        }
    }
}

//! The value box beside the open draft's drag handle, and typing into the
//! draft's numbers: a click opens the box, a digit typed anywhere opens the
//! number that takes typing in the box or in its dialog field.

use crate::numbers::{Field, Number, NumberMessage, Unit};
use crate::selection::PickField;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use icara::focus::Direction;
#[cfg(debug_driver)]
use modeling_module::operation::sketch_pattern::PatternValue;
use modeling_module::operation::sketch_transform::TransformValue;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::ValueHandle;
use workspace::Read;

/// The text field of the value box while it is typed into.
const VALUE_BOX_FIELD: &str = "value-box";
/// How far above a dragging finger the box sits.
const ABOVE_FINGER_PX: f32 = 76.0;

#[derive(Debug, Clone)]
pub enum ValueBoxMessage {
    /// Turns the box into a text field holding the number.
    Edit,
    /// Enter or a press outside the field keeps what was typed.
    Commit,
}

/// A number of the draft being typed into, in the value box or in its dialog field.
#[derive(Debug, Clone)]
pub struct NumberEdit {
    number: Number,
    /// The field's text when typing started.
    original: String,
    /// How many undo steps the draft had when typing started.
    history: usize,
    in_box: bool,
}

/// The id of the dialog field of a step's `number`.
pub fn step_field_id(number: Number) -> iced::widget::Id {
    let label = number.label();
    iced::widget::Id::from(match number {
        Number::RadiusOf(set) | Number::EndRadiusOf(set) => {
            format!("step-number-{label}-{set}")
        }
        _ => format!("step-number-{label}"),
    })
}

/// What the box shows: the handle, the value and whether a finger drags.
pub struct Shown {
    pub handle: ValueHandle,
    pub value: f64,
    pub finger: Option<iced::Point>,
}

impl Shown {
    /// The handle being dragged, else the handle that shows.
    pub fn of(state: &ModelingViewportState) -> Option<Self> {
        if let Some(drag) = &state.tools.value_drag {
            return Some(Self {
                handle: drag.handle.clone(),
                value: drag.value,
                finger: drag.touch.then_some(state.view.cursor_position),
            });
        }
        let handle = state.tools.value_handle.clone()?;
        Some(Self {
            value: handle.value,
            handle,
            finger: None,
        })
    }
}

impl PartWorkspace {
    fn value_box_shown(cx: &ViewCx<'_>, state: &ModelingViewportState) -> Option<Shown> {
        if Self::session(cx).active_sketch.is_some() || Self::draft(cx).is_none() {
            return None;
        }
        Shown::of(state)
    }

    /// The box of `shown`: the number it shows and the box reading its value or the text typed into it.
    fn value_box_of<'a>(
        &'a self,
        cx: &ViewCx<'_>,
        shown: &Shown,
    ) -> (Number, icara::ValueBox<'a, Message>) {
        let (number, value) = shown.handle.shown(shown.value);
        let units = Self::units(cx);
        let unit = match number.unit() {
            Unit::Millimeter => units.length.suffix(),
            Unit::Degree => units.angle.suffix(),
            other => units.suffix(other),
        };
        let label = Self::draft(cx).map_or_else(
            || number.box_label(),
            |draft| match number.fillet_set() {
                Some(_) => number.field_label(&draft.item.operation),
                None => number.box_label(),
            },
        );
        let editing = self
            .number_edit
            .as_ref()
            .is_some_and(|e| e.in_box && e.number == number);
        let value_box = if editing {
            icara::ValueBox::typing(
                label,
                VALUE_BOX_FIELD,
                self.numbers.get(&number).cloned().unwrap_or_default(),
                unit,
                move |text| Message::Number(NumberMessage::NumberText(Field::Step(number), text)),
                Message::ValueBox(ValueBoxMessage::Commit),
                Message::Number(NumberMessage::CancelTyping),
            )
        } else {
            icara::ValueBox::reading(
                label,
                Self::value_text(cx, number.unit(), value),
                unit,
                Message::ValueBox(ValueBoxMessage::Edit),
            )
            .ready(self.ready_number(cx) == Some(number))
        };
        (number, value_box)
    }

    /// Where the box's center sits in the view: beside the handle's tip clear of the panels, or above a dragging finger.
    pub(crate) fn value_box_center(
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
        shown: &Shown,
        width: f32,
    ) -> Option<glam::Vec2> {
        Self::value_box_center_among(cx, state, shown, width, &Self::box_covers_in_view(cx))
    }

    /// The panels over the view a value box keeps clear of, in the view's pixels.
    pub(crate) fn box_covers_in_view(cx: &ViewCx<'_>) -> Vec<(glam::Vec2, glam::Vec2)> {
        let bounds = cx.viewport.bounds();
        let origin = glam::Vec2::new(bounds.x, bounds.y);
        workspace_kit::view_frame::box_covers(cx.viewport, &cx.layout, cx.shared.dialog_height)
            .into_iter()
            .map(|(min, max)| (min - origin, max - origin))
            .collect()
    }

    /// Where the box's center sits in the view, clear of `covers` in the view's pixels where it can be.
    pub(crate) fn value_box_center_among(
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
        shown: &Shown,
        width: f32,
        covers: &[(glam::Vec2, glam::Vec2)],
    ) -> Option<glam::Vec2> {
        let bounds = cx.viewport.bounds();
        let camera = &state.view.camera;
        // Far away the arrow tip turns edge on, so the box sits beside the anchor to take the value typed back.
        let (tip, direction) = shown
            .handle
            .tip_on_screen(shown.value, camera, local(bounds))
            .or_else(|| shown.handle.tip_on_screen(0.0, camera, local(bounds)))?;
        let (low, high) =
            workspace_kit::value_box::center_range(local(bounds), state.inbox.top_inset, width);
        if let Some(finger) = shown.finger {
            return Some(glam::Vec2::new(finger.x, finger.y - ABOVE_FINGER_PX).clamp(low, high));
        }
        let spots = workspace_kit::value_box::beside_tip(tip, direction, width, (low, high));
        Some(workspace_kit::view_frame::clear_spot(
            spots,
            workspace_kit::value_box::half(width),
            covers,
            low,
            high,
        ))
    }

    /// The box's center in the view and whether it is typed into, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn value_box_at(&self, cx: &ViewCx<'_>) -> Option<(glam::Vec2, bool)> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let shown = Self::value_box_shown(cx, &state)?;
        let width = self.value_box_of(cx, &shown).1.width();
        Some((
            Self::value_box_center(cx, &state, &shown, width)?,
            self.number_edit.as_ref().is_some_and(|e| e.in_box),
        ))
    }

    /// The number that takes typing, where it shows ready and what is typed into, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn typing_dump(&self, cx: &ViewCx<'_>) -> String {
        let ready = match self.ready_number(cx) {
            Some(number) if Self::box_number(cx) == Some(number) => "box",
            Some(_) => "field",
            None => "none",
        };
        let edit = self.number_edit.as_ref().map(|e| {
            format!(
                "{} in {} from {:?}",
                e.number.label(),
                if e.in_box { "box" } else { "field" },
                e.original
            )
        });
        format!(
            "target={:?} ready={ready} edit={edit:?} pattern={:?} pattern_focused={:?} pattern_edit={:?}",
            self.typing_target(cx).map(Number::label),
            self.pattern_typing_target(cx).map(PatternValue::label),
            self.focused_pattern.map(PatternValue::label),
            self.pattern_edit.as_ref().map(|e| e.value.label()),
        )
    }

    /// The number the value box shows, while it shows.
    fn box_number(cx: &ViewCx<'_>) -> Option<Number> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let shown = Self::value_box_shown(cx, &state)?;
        Self::value_box_center(cx, &state, &shown, icara::VALUE_BOX_WIDTH)?;
        Some(shown.handle.shown(shown.value).0)
    }

    /// The number of the open step dialog that typing goes to: the one Tab moved to, else the first.
    pub(crate) fn typing_target(&self, cx: &ViewCx<'_>) -> Option<Number> {
        let operation = &Self::draft(cx)?.item.operation;
        if Self::session(cx).active_sketch.is_some()
            || Self::pattern_draft(cx).is_some()
            || Self::polygon_draft(cx).is_some()
            || Self::fillet_draft(cx).is_some()
            || Self::transform_draft(cx).is_some()
            || Self::text_draft(cx).is_some()
            || self.calibration.is_some()
            || (self.dialog.end_face_pending && PickField::EndFace.summary(operation).is_none())
        {
            return None;
        }
        let numbers = Number::of(operation);
        self.number_target
            .filter(|n| numbers.contains(n))
            .or_else(|| numbers.first().copied())
    }

    /// The number typed into or whose field has the focus.
    pub(crate) fn typed_number(&self) -> Option<Number> {
        self.number_edit
            .as_ref()
            .map(|edit| edit.number)
            .or(self.focused_number)
    }

    /// The number shown ready for typing, `None` while one is typed into or its field has the focus.
    fn ready_number(&self, cx: &ViewCx<'_>) -> Option<Number> {
        (self.number_edit.is_none() && self.focused_number.is_none())
            .then(|| self.typing_target(cx))
            .flatten()
    }

    /// Whether the dialog field of `number` shows that typing goes into it.
    pub(crate) fn field_ready(&self, cx: &ViewCx<'_>, number: Number) -> bool {
        self.ready_number(cx) == Some(number) && Self::box_number(cx) != Some(number)
    }

    /// The dialog field of `number` lost the focus, which ends typing into it and keeps what was typed.
    pub(crate) fn number_blurred(&mut self, cx: &mut Cx<'_>, number: Number) {
        if self.focused_number == Some(number) {
            self.focused_number = None;
        }
        if self
            .number_edit
            .as_ref()
            .is_some_and(|e| !e.in_box && e.number == number)
        {
            self.end_number_edit(cx);
        }
    }

    /// Remembers what `number` held before typing into it, unless typing into it already started.
    pub(crate) fn note_number_edit(&mut self, cx: &ViewCx<'_>, number: Number, in_box: bool) {
        if self
            .number_edit
            .as_ref()
            .is_some_and(|e| e.number == number)
        {
            return;
        }
        let Some(draft) = Self::draft(cx) else {
            return;
        };
        let original = self
            .numbers
            .get(&number)
            .cloned()
            .unwrap_or_else(|| Self::step_field_text(cx, &draft.item, number));
        self.number_edit = Some(NumberEdit {
            number,
            original,
            history: draft.history.len(),
            in_box,
        });
        self.dialog.batch.end();
    }

    /// A digit, `.` or `-` typed outside text fields: replaces the number that takes typing with `text`,
    /// or adds it to the number already typed into, and opens it for more.
    pub(crate) fn type_key(&mut self, cx: &mut Cx<'_>, text: &str) -> iced::Task<Message> {
        let dragging = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.tools.value_drag.is_some());
        if dragging {
            return iced::Task::none();
        }
        let (number, in_box, typed) = if let Some(edit) = &self.number_edit {
            let typed = self.numbers.get(&edit.number).cloned().unwrap_or_default();
            (edit.number, edit.in_box, format!("{typed}{text}"))
        } else {
            let Some(number) = self.typing_target(&cx.read()) else {
                if let Some(task) = self.type_calibration(cx, text) {
                    return task;
                }
                if let Some(task) = self.type_polygon_key(cx, text) {
                    return task;
                }
                if let Some(task) = self.type_text_height(cx, text) {
                    return task;
                }
                if let Some(task) = self.type_pattern_key(cx, text) {
                    return task;
                }
                if let Some(task) = self.type_fillet(cx, text) {
                    return task;
                }
                if let Some(task) = self.type_transform(cx, text) {
                    return task;
                }
                if let Some(task) = self.type_draw_size(&cx.read(), text) {
                    return task;
                }
                self.drop_sketch_typing(&cx.read());
                return iced::Task::none();
            };
            let in_box = Self::box_number(&cx.read()) == Some(number);
            self.note_number_edit(&cx.read(), number, in_box);
            (number, in_box, text.to_string())
        };
        self.update_number_text(cx, Field::Step(number), typed);
        let id = if in_box {
            iced::widget::Id::new(VALUE_BOX_FIELD)
        } else {
            cx.request(workspace::Request::ShowDialogInputs);
            step_field_id(number)
        };
        icara::system_keyboard::focus(id.clone())
            .chain(iced::widget::operation::move_cursor_to_end(id))
    }

    /// Enter in a dialog number field: keeps what was typed, or finishes the dialog when nothing was.
    pub(crate) fn submit_number(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if Self::fillet_draft(&cx.read()).is_some() {
            return self.submit_fillet(cx);
        }
        if Self::transform_draft(&cx.read()).is_some() {
            return self.submit_transform(cx);
        }
        if Self::polygon_draft(&cx.read()).is_some() {
            if self.polygon_typing.take().is_some() {
                self.params.typing = None;
                return unfocus();
            }
            self.update_sketch_polygon(cx, crate::sketch_polygons::PolygonMessage::Accept);
            return iced::Task::none();
        }
        if Self::text_draft(&cx.read()).is_some() {
            if self.text_typing.take().is_some() {
                self.params.typing = None;
                return unfocus();
            }
            return self.update_sketch_text(cx, crate::sketch_texts::TextMessage::Accept);
        }
        if Self::pattern_draft(&cx.read()).is_some() {
            if self.pattern_edit.take().is_some() {
                self.params.typing = None;
                return unfocus();
            }
            self.update_sketch_pattern(cx, crate::sketch_patterns::PatternMessage::Accept);
            return iced::Task::none();
        }
        if self.end_number_edit(cx) {
            self.params.typing = None;
            return unfocus();
        }
        self.update_tree(cx, &crate::design_panel::StepMessage::AcceptStep)
    }

    /// Keeps what was typed, framing the scene when it changed the number, and applies the
    /// typed numbers that it made valid.
    fn end_number_edit(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some(edit) = self.number_edit.take() else {
            return false;
        };
        self.typed_fit_pending |= self.numbers.get(&edit.number) != Some(&edit.original);
        self.apply_typed_numbers(cx);
        self.show_turned_number(&cx.read(), edit.number);
        true
    }

    /// Gives a positive `number` typed into a cut Subtract turned into the body the sign it has.
    fn show_turned_number(&mut self, cx: &ViewCx<'_>, number: Number) {
        let typed = self.numbers.get(&number);
        let value = typed.and_then(|text| self.parse_field(cx, Field::Step(number), text));
        if value.is_some_and(|v| Self::tool(cx).types_into_body(&self.dialog, number, v)) {
            if let Some(draft) = Self::draft(cx) {
                let text = Self::step_field_text(cx, &draft.item, number);
                self.numbers.insert(number, text);
            }
        }
    }

    /// Ends typing as the tab goes to the background, where no blur reaches its focused field.
    pub(crate) fn end_typing(&mut self, cx: &mut Cx<'_>) {
        self.params.typing = None;
        self.focused_number = None;
        if !self.end_number_edit(cx) {
            self.apply_typed_numbers(cx);
        }
    }

    /// Esc while typing: puts the number back, reverting the draft to where typing started
    /// without an undo step when nothing else changed since.
    pub(crate) fn cancel_typing(&mut self, cx: &mut Cx<'_>) {
        if self.params.typing == Some(Field::SketchOffset) {
            self.params.typing = None;
            self.sync_offset_input(&cx.read());
            return;
        }
        if self.params.typing == Some(Field::PartnerTeeth) {
            self.params.typing = None;
            self.partner_teeth = std::mem::take(&mut self.partner_before);
            return;
        }
        if self.cancel_fillet_typing(cx) || self.cancel_transform_typing(cx) {
            self.params.typing = None;
            return;
        }
        if self.cancel_polygon_typing(cx) {
            self.params.typing = None;
            return;
        }
        if self.cancel_text_typing(cx) {
            self.params.typing = None;
            return;
        }
        if self.cancel_pattern_typing(cx) {
            self.params.typing = None;
            return;
        }
        let Some(edit) = self.number_edit.take() else {
            return;
        };
        let typed_steps =
            Self::draft(&cx.read()).map_or(0, |d| d.history.len().saturating_sub(edit.history));
        let only_typed = typed_steps == 0
            || (typed_steps == 1
                && self.dialog.batch.current()
                    == Some(crate::draft::DraftBatch::Number(edit.number)));
        if only_typed {
            Self::commit_session(
                cx,
                modeling_module::session_data::SessionChange::RevertDraft(edit.history),
            );
            self.dialog.batch.end();
            self.numbers.insert(edit.number, edit.original);
        } else {
            self.update_number_text(cx, Field::Step(edit.number), edit.original);
        }
        self.params.typing = None;
    }

    /// Text `number` refuses applies nothing, so the draft drops what the typing into `number` applied.
    pub(crate) fn put_back_typed_number(&mut self, cx: &mut Cx<'_>, number: Number) {
        let Some(history) = self
            .number_edit
            .as_ref()
            .filter(|edit| edit.number == number)
            .map(|edit| edit.history)
        else {
            return;
        };
        let typed_steps =
            Self::draft(&cx.read()).map_or(0, |d| d.history.len().saturating_sub(history));
        // A typing that shares its undo step with another change keeps it, since a revert would drop that change too.
        if typed_steps == 1
            && self.dialog.batch.current() == Some(crate::draft::DraftBatch::Number(number))
        {
            Self::commit_session(
                cx,
                modeling_module::session_data::SessionChange::RevertDraft(history),
            );
            self.dialog.batch.end();
        }
    }

    /// Tab: keeps what was typed and moves the ring to the dialog's next control.
    ///
    /// Typing moves to the next number at once, for a digit that comes before the ring moved.
    pub(crate) fn step_ring(
        &mut self,
        cx: &mut Cx<'_>,
        direction: Direction,
    ) -> iced::Task<Message> {
        let current = self.current_number(&cx.read());
        if direction == Direction::Forward && workspace_kit::ui::numbers::tab_leaves_number() {
            self.next_number(cx, current);
        }
        let from = current.and_then(number_field_id);
        let leave = current.is_some() && self.leave_number(cx);
        icara::focus::step(direction, from, leave)
            .map(|reached| Message::Number(NumberMessage::RingAt(reached.number)))
    }

    /// The number of the open dialog that is typed into, else the one typing goes to.
    fn current_number(&self, cx: &ViewCx<'_>) -> Option<Field> {
        if let Some(value) = self.current_fillet_value(cx) {
            return Some(Field::SketchFillet(value));
        }
        if let Some(value) = self.current_pattern_value(cx) {
            return Some(Field::SketchPattern(value));
        }
        if let Some(value) = self.current_transform_value(cx) {
            return Some(Field::SketchTransform(value));
        }
        if Self::polygon_draft(cx).is_some() {
            return Some(Field::PolygonSides);
        }
        self.number_edit
            .as_ref()
            .map(|e| e.number)
            .or(self.focused_number)
            .or_else(|| self.typing_target(cx))
            .map(Field::Step)
    }

    /// Moves typing from `current` to the dialog's next number, after its last to its first.
    fn next_number(&mut self, cx: &mut Cx<'_>, current: Option<Field>) {
        let next = |at: usize, count: usize| (at + 1) % count;
        match current {
            Some(Field::SketchFillet(value)) => {
                let values = Self::fillet_values(&cx.read());
                let at = values.iter().position(|v| *v == value);
                self.fillet_target = at.map(|at| values[next(at, values.len())]);
            }
            Some(Field::SketchPattern(value)) => {
                let values = Self::pattern_values(&cx.read());
                let at = values.iter().position(|v| *v == value);
                self.pattern_target = at.map(|at| values[next(at, values.len())]);
            }
            Some(Field::SketchTransform(value)) => {
                let values = TransformValue::ALL;
                let at = values.iter().position(|v| *v == value);
                self.transform_target = at.map(|at| values[next(at, values.len())]);
            }
            Some(Field::Step(number)) => {
                let numbers =
                    Self::draft(&cx.read()).map_or_default(|d| Number::of(&d.item.operation));
                if let Some(at) = numbers.iter().position(|n| *n == number) {
                    self.target_number(cx, numbers[next(at, numbers.len())]);
                }
            }
            _ => {}
        }
    }

    /// Digits go to `number` of the open step's dialog, whose fillet set opens with it.
    fn target_number(&mut self, cx: &mut Cx<'_>, number: Number) {
        self.number_target = Some(number);
        self.follow_set(cx, number);
    }

    /// Ends typing into a number of the open dialog, keeping what was typed. Returns whether one had the focus.
    fn leave_number(&mut self, cx: &mut Cx<'_>) -> bool {
        self.params.typing = None;
        let fillet = self.fillet_typing.take().is_some();
        self.pattern_edit = None;
        let pattern = self.focused_pattern.take().is_some();
        self.polygon_typing = None;
        let polygon = std::mem::take(&mut self.polygon_focused);
        let step = self.end_number_edit(cx) || self.focused_number.take().is_some();
        let transform = self.transform_typing.take().is_some();
        fillet || pattern || polygon || step || transform
    }

    /// Digits go to the number `field` once the ring is on it or on a control before it.
    pub(crate) fn ring_at(&mut self, cx: &mut Cx<'_>, field: Option<&iced::widget::Id>) {
        let Some(field) = field.filter(|_| !self.types_number()) else {
            return;
        };
        let is = |number: Field| number_field_id(number).as_ref() == Some(field);
        if let Some(value) = Self::fillet_values(&cx.read())
            .into_iter()
            .find(|value| is(Field::SketchFillet(*value)))
        {
            self.fillet_target = Some(value);
        } else if let Some(value) = Self::pattern_values(&cx.read())
            .into_iter()
            .find(|value| is(Field::SketchPattern(*value)))
        {
            self.pattern_target = Some(value);
        } else if let Some(value) = TransformValue::ALL
            .into_iter()
            .find(|value| is(Field::SketchTransform(*value)))
        {
            self.transform_target = Some(value);
        } else if let Some(number) = Self::draft(&cx.read()).and_then(|draft| {
            Number::of(&draft.item.operation)
                .iter()
                .copied()
                .find(|number| is(Field::Step(*number)))
        }) {
            self.target_number(cx, number);
        }
    }

    /// A number of the open dialog is typed into.
    const fn types_number(&self) -> bool {
        self.number_edit.is_some()
            || self.focused_number.is_some()
            || self.pattern_edit.is_some()
            || self.focused_pattern.is_some()
            || self.fillet_typing.is_some()
            || self.transform_typing.is_some()
    }

    /// The box beside the tip of the draft's handle, while the handle shows.
    pub(crate) fn value_box<'a>(&'a self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let shown = Self::value_box_shown(cx, &state)?;
        let (_, value_box) = self.value_box_of(cx, &shown);
        let width = value_box.width();
        let center = Self::value_box_center(cx, &state, &shown, width)?;
        Some(placed(cx, center, width, value_box))
    }

    /// Ends typing once the draft closes or its number reloads, like after an undo.
    pub(crate) fn sync_value_box(&mut self, cx: &ViewCx<'_>) {
        if Self::draft(cx).is_none() {
            self.number_target = None;
            self.number_edit = None;
        } else if self
            .number_edit
            .as_ref()
            .is_some_and(|edit| !self.numbers.contains_key(&edit.number))
        {
            self.number_edit = None;
        }
        let number = self.typed_number().or_else(|| self.typing_target(cx));
        if let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() {
            if state.inbox.handle_number != number {
                cx.viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.inbox.handle_number = number;
                    });
            }
        }
    }

    pub(crate) fn update_value_box(
        &mut self,
        cx: &mut Cx<'_>,
        message: &ValueBoxMessage,
    ) -> iced::Task<Message> {
        match message {
            ValueBoxMessage::Edit => {
                let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
                    return iced::Task::none();
                };
                let Some(shown) = Self::value_box_shown(&cx.read(), &state) else {
                    return iced::Task::none();
                };
                let (number, _) = shown.handle.shown(shown.value);
                let Some(draft) = Self::draft(&cx.read()).cloned() else {
                    return iced::Task::none();
                };
                self.number_edit = None;
                self.note_number_edit(&cx.read(), number, true);
                let text = self
                    .numbers
                    .get(&number)
                    .cloned()
                    .unwrap_or_else(|| Self::step_field_text(&cx.read(), &draft.item, number));
                self.numbers.insert(number, text);
                return icara::system_keyboard::focus(VALUE_BOX_FIELD)
                    .chain(iced::widget::operation::select_all(VALUE_BOX_FIELD));
            }
            ValueBoxMessage::Commit => {
                self.end_number_edit(cx);
                self.params.typing = None;
            }
        }
        iced::Task::none()
    }
}

/// A value box `content` `width` wide centered on `center` in the view.
pub fn placed<'a>(
    cx: &ViewCx<'_>,
    center: glam::Vec2,
    width: f32,
    content: impl Into<iced::Element<'a, Message>>,
) -> iced::Element<'a, Message> {
    let bounds = cx.viewport.bounds();
    workspace_kit::value_box::placed(center + glam::Vec2::new(bounds.x, bounds.y), width, content)
}

/// Takes the focus from the focused text field.
pub fn unfocus() -> iced::Task<Message> {
    iced::advanced::widget::operate(iced::advanced::widget::operation::focusable::unfocus())
}

/// The dialog field of `number`, for a number digits go to without a click.
fn number_field_id(number: Field) -> Option<iced::widget::Id> {
    match number {
        Field::Step(number) => Some(step_field_id(number)),
        Field::SketchFillet(value) => Some(crate::sketch_fillets::fillet_field_id(value)),
        Field::SketchPattern(value) => Some(crate::sketch_patterns::pattern_field_id(value)),
        Field::SketchTransform(value) => Some(crate::sketch_transforms::field_id(value)),
        Field::PolygonSides => Some(iced::widget::Id::new(crate::sketch_polygons::SIDES_FIELD)),
        _ => None,
    }
}

/// `bounds` moved to the origin, as the view's camera projects onto it.
pub const fn local(bounds: iced::Rectangle) -> iced::Rectangle {
    iced::Rectangle {
        x: 0.0,
        y: 0.0,
        ..bounds
    }
}

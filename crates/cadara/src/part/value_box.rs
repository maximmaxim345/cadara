//! The value box beside the open draft's drag handle, typed into on a click.

use crate::part::numbers::{Field, Number, NumberMessage, Unit};
use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::ValueHandle;
use workspace::Read;

/// The text field of the value box while it is typed into.
const VALUE_BOX_FIELD: &str = "value-box";
/// Gap between the handle's tip and the box.
const TIP_GAP_PX: f32 = 16.0;
/// How far the box sits along the handle past its tip.
const ALONG_PX: f32 = 14.0;
/// How far above a dragging finger the box sits.
const ABOVE_FINGER_PX: f32 = 76.0;

#[derive(Debug, Clone)]
pub enum ValueBoxMessage {
    /// Turns the box into a text field holding the number.
    Edit,
    /// Enter or a press outside the field keeps what was typed.
    Commit,
    /// Esc puts back the value the box had.
    Cancel,
}

/// The value box being typed into.
#[derive(Debug, Clone)]
pub struct ValueBoxEdit {
    number: Number,
    /// The field's text when typing started.
    original: String,
}

/// What the box shows: the handle, the value, the step and whether a finger drags.
struct Shown {
    handle: ValueHandle,
    value: f64,
    step: Option<f64>,
    finger: Option<iced::Point>,
}

impl PartWorkspace {
    fn value_box_shown(cx: &ViewCx<'_>, state: &ModelingViewportState) -> Option<Shown> {
        if Self::session(cx).active_sketch.is_some() || Self::draft(cx).is_none() {
            return None;
        }
        if let Some(drag) = &state.value_drag {
            return Some(Shown {
                handle: drag.handle,
                value: drag.value,
                step: drag.step,
                finger: drag.touch.then_some(state.cursor_position),
            });
        }
        let handle = state.value_handle?;
        let floor = handle.floor(&state.camera, local(cx.viewport.bounds()), false);
        Some(Shown {
            handle,
            value: handle.value,
            step: Some(handle.step_at(handle.value, floor)),
            finger: None,
        })
    }

    /// Where the box's center sits in the view: beside the handle's tip, above a dragging finger, below the header.
    fn value_box_center(
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
        shown: &Shown,
    ) -> Option<glam::Vec2> {
        let bounds = cx.viewport.bounds();
        let (tip, direction) =
            shown
                .handle
                .tip_on_screen(shown.value, &state.camera, local(bounds))?;
        let half = glam::Vec2::new(icara::VALUE_BOX_WIDTH, icara::VALUE_BOX_HEIGHT) / 2.0;
        let center = shown.finger.map_or_else(
            || {
                let side = glam::Vec2::new(-direction.y, direction.x);
                let reach = TIP_GAP_PX + side.abs().dot(half);
                tip + direction * ALONG_PX + side * reach
            },
            |finger| glam::Vec2::new(finger.x, finger.y - ABOVE_FINGER_PX),
        );
        let low = half + glam::Vec2::new(0.0, state.top_inset);
        Some(center.clamp(
            low,
            (glam::Vec2::new(bounds.width, bounds.height) - half).max(low),
        ))
    }

    /// The box's center in the view and whether it is typed into, for the debug driver.
    pub(crate) fn value_box_at(&self, cx: &ViewCx<'_>) -> Option<(glam::Vec2, bool)> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let shown = Self::value_box_shown(cx, &state)?;
        Some((
            Self::value_box_center(cx, &state, &shown)?,
            self.value_box.is_some(),
        ))
    }

    /// The box beside the tip of the draft's handle, while the handle shows.
    pub(crate) fn value_box<'a>(&'a self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let shown = Self::value_box_shown(cx, &state)?;
        let bounds = cx.viewport.bounds();
        let half = glam::Vec2::new(icara::VALUE_BOX_WIDTH, icara::VALUE_BOX_HEIGHT) / 2.0;
        let center = Self::value_box_center(cx, &state, &shown)?;
        let (number, value) = shown.handle.shown(shown.value);
        let units = Self::units(cx);
        let unit = match number.unit() {
            Unit::Millimeter => units.length.suffix(),
            Unit::Degree => units.angle.suffix(),
            other => units.suffix(other),
        };
        let editing = self.value_box.as_ref().is_some_and(|e| e.number == number);
        let content = if editing {
            let text = self.numbers.get(&number).cloned().unwrap_or_default();
            let field = icara::inline_text(
                VALUE_BOX_FIELD,
                &text,
                move |text| Message::Number(NumberMessage::NumberText(Field::Step(number), text)),
                Message::ValueBox(ValueBoxMessage::Commit),
            );
            icara::commit_outside(
                icara::value_box_editor(
                    number.label(),
                    iced::widget::row![
                        field,
                        iced::widget::text(unit).size(icara::theme::TEXT_SMALL)
                    ]
                    .spacing(4)
                    .align_y(iced::Alignment::Center),
                ),
                Message::ValueBox(ValueBoxMessage::Commit),
                Message::ValueBox(ValueBoxMessage::Cancel),
            )
        } else {
            // A degree sign joins its number, other units stand apart.
            let gap = if unit == "\u{b0}" { "" } else { " " };
            let step = shown.step.map_or_else(
                || "step free".to_string(),
                |step| {
                    let step_unit = match number.unit() {
                        Unit::Millimeter | Unit::Degree => number.unit(),
                        _ => Unit::Count,
                    };
                    format!("step {}{gap}{unit}", Self::value_text(cx, step_unit, step))
                },
            );
            let value = Self::value_text(cx, number.unit(), value);
            let (value, unit) = if gap.is_empty() {
                (format!("{value}{unit}"), "")
            } else {
                (value, unit)
            };
            icara::value_box(
                number.label(),
                value,
                unit,
                step,
                Message::ValueBox(ValueBoxMessage::Edit),
            )
        };
        Some(
            iced::widget::container(icara::shield(content))
                .padding(iced::Padding {
                    top: bounds.y + center.y - half.y,
                    left: bounds.x + center.x - half.x,
                    right: 0.0,
                    bottom: 0.0,
                })
                .into(),
        )
    }

    /// Ends typing into the box once the draft closes or its number reloads, like after an undo.
    pub(crate) fn sync_value_box(&mut self, cx: &ViewCx<'_>) {
        if Self::draft(cx).is_none()
            || self
                .value_box
                .as_ref()
                .is_some_and(|edit| !self.numbers.contains_key(&edit.number))
        {
            self.value_box = None;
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
                let original = self
                    .numbers
                    .get(&number)
                    .cloned()
                    .unwrap_or_else(|| Self::step_field_text(&cx.read(), &draft.step, number));
                self.numbers.insert(number, original.clone());
                self.value_box = Some(ValueBoxEdit { number, original });
                return iced::widget::operation::focus(VALUE_BOX_FIELD)
                    .chain(iced::widget::operation::select_all(VALUE_BOX_FIELD));
            }
            ValueBoxMessage::Commit => {
                self.value_box = None;
                self.params.typing = None;
            }
            ValueBoxMessage::Cancel => {
                if let Some(edit) = self.value_box.take() {
                    self.update_number_text(cx, Field::Step(edit.number), edit.original);
                    self.params.typing = None;
                }
            }
        }
        iced::Task::none()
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

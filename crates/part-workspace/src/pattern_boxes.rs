//! The value boxes beside the drag handles of the open sketch pattern dialog:
//! the offset's distance, or the spacings, angle and counts of a pattern.

use crate::numbers::{Field, NumberMessage};
use crate::sketch_patterns::PatternMessage;
use crate::value_box::{local, placed, Shown};
use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::number::Unit;
use modeling_module::operation::sketch_pattern::PatternValue;
use modeling_workspace::viewport::pattern_handles;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::{HandleTarget, KNOB_PX};
use workspace::Read;
use workspace_kit::view_frame::is_clear;

/// The text field of the pattern box being typed into.
pub const PATTERN_BOX_FIELD: &str = "pattern-box";
/// How far a pattern box keeps from the knobs of the pattern's handles.
const KNOB_CLEAR_PX: f32 = 4.0;

/// A box that shows: its value, the box and its center in the view.
struct PatternBox<'a> {
    value: PatternValue,
    value_box: icara::ValueBox<'a, Message>,
    center: glam::Vec2,
}

impl PartWorkspace {
    /// The boxes beside the handles of the open pattern dialog that show. A box takes the side of its handle clear of the knobs and the boxes before it, and hides while its handle's tip lies outside the view or under a panel or no side is clear, unless it is typed into.
    fn pattern_box_spots<'a>(&'a self, cx: &ViewCx<'_>) -> Vec<PatternBox<'a>> {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return Vec::new();
        };
        if Self::pattern_draft(cx).is_none() {
            return Vec::new();
        }
        let offset = Shown::of(&state)
            .filter(|shown| matches!(shown.handle.target, HandleTarget::SketchOffset(_)))
            .and_then(|shown| {
                let value = PatternValue::Distance;
                let value_box = self.pattern_box(cx, value);
                let center = Self::value_box_center(cx, &state, &shown, value_box.width())?;
                Some(PatternBox {
                    value,
                    value_box,
                    center,
                })
            });
        let view = local(cx.viewport.bounds());
        let panels = Self::box_covers_in_view(cx);
        let reach = glam::Vec2::splat(KNOB_PX + KNOB_CLEAR_PX);
        let handles = pattern_handles::drawn(&state);
        let knobs = handles.iter().filter_map(|handle| {
            let at = state
                .view
                .camera
                .world_to_screen(handle.at(handle.value).to_array().map(f64::from), view)?;
            let at = glam::Vec2::new(at.x, at.y);
            Some((at - reach, at + reach))
        });
        let mut covers: Vec<_> = panels.iter().copied().chain(knobs).collect();
        let mut spots: Vec<PatternBox> = offset.into_iter().collect();
        for handle in &handles {
            let HandleTarget::Pattern(value) = handle.target else {
                continue;
            };
            let typing = self.pattern_box_typing() == Some(value);
            let tip_shows = handle
                .tip_on_screen(handle.value, &state.view.camera, view)
                .is_some_and(|(tip, _)| {
                    view.contains(iced::Point::new(tip.x, tip.y))
                        && is_clear(tip, glam::Vec2::ZERO, &panels)
                });
            if !typing && !tip_shows {
                continue;
            }
            let shown = Shown {
                handle: handle.clone(),
                value: handle.value,
                finger: state
                    .tools
                    .value_drag
                    .as_ref()
                    .filter(|d| d.handle.target == handle.target && d.touch)
                    .map(|_| state.view.cursor_position),
            };
            let value_box = self.pattern_box(cx, value);
            let width = value_box.width();
            let half = workspace_kit::value_box::half(width);
            let Some(center) = Self::value_box_center_among(cx, &state, &shown, width, &covers)
                .filter(|center| typing || is_clear(*center, half, &covers))
            else {
                continue;
            };
            covers.push((center - half, center + half));
            spots.push(PatternBox {
                value,
                value_box,
                center,
            });
        }
        spots
    }

    /// The unit `value` reads in.
    fn pattern_box_unit(cx: &ViewCx<'_>, value: PatternValue) -> &'static str {
        let units = Self::units(cx);
        match value.number().unit() {
            Unit::Millimeter => units.length.suffix(),
            Unit::Degree => units.angle.suffix(),
            other => units.suffix(other),
        }
    }

    /// The box of `value`, reading its value or the text typed into it.
    fn pattern_box<'a>(
        &'a self,
        cx: &ViewCx<'_>,
        value: PatternValue,
    ) -> icara::ValueBox<'a, Message> {
        let unit = Self::pattern_box_unit(cx, value);
        if self.pattern_box_typing() == Some(value) {
            return icara::ValueBox::typing(
                value.label(),
                PATTERN_BOX_FIELD,
                Self::pattern_field_text(cx, value).unwrap_or_default(),
                unit,
                move |text| {
                    Message::Number(NumberMessage::NumberText(Field::SketchPattern(value), text))
                },
                Message::SketchPattern(PatternMessage::CommitBox),
                Message::Number(NumberMessage::CancelTyping),
            );
        }
        let shown = Self::pattern_draft(cx)
            .and_then(|edit| value.get(&edit.pattern.kind))
            .unwrap_or_default();
        let ready = (self.pattern_edit.is_none() && self.focused_pattern.is_none())
            .then(|| self.pattern_typing_target(cx))
            .flatten();
        icara::ValueBox::reading(
            value.label(),
            Self::value_text(cx, value.number().unit(), shown),
            unit,
            Message::SketchPattern(PatternMessage::EditBox(value)),
        )
        .ready(ready == Some(value))
    }

    /// Whether typing into `value` of the pattern dialog goes to its box.
    pub(crate) fn pattern_box_takes(&self, cx: &ViewCx<'_>, value: PatternValue) -> bool {
        self.pattern_box_spots(cx).iter().any(|b| b.value == value)
    }

    /// The value whose box is typed into.
    fn pattern_box_typing(&self) -> Option<PatternValue> {
        self.pattern_edit
            .as_ref()
            .filter(|e| e.in_box)
            .map(|e| e.value)
    }

    /// Where each box sits in the view and whether it is typed into, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn pattern_boxes_at(
        &self,
        cx: &ViewCx<'_>,
    ) -> Vec<(PatternValue, glam::Vec2, bool)> {
        let typing = self.pattern_box_typing();
        self.pattern_box_spots(cx)
            .into_iter()
            .map(|b| (b.value, b.center, typing == Some(b.value)))
            .collect()
    }

    /// The boxes beside the tips of the pattern's handles: their values, or a field typing one.
    pub(crate) fn pattern_boxes<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let typing = self.pattern_box_typing();
        let mut reading: Vec<iced::Element<'a, Message>> = Vec::new();
        let mut typed = None;
        for b in self.pattern_box_spots(cx) {
            let width = b.value_box.width();
            let layer = placed(cx, b.center, width, b.value_box);
            if typing == Some(b.value) {
                typed = Some(layer);
                // Keeps the places of the other boxes, so a press on one survives the end of typing.
                reading.push(iced::widget::Space::new().into());
            } else {
                reading.push(layer);
            }
        }
        if reading.is_empty() {
            return None;
        }
        let fill = |layers: Vec<iced::Element<'a, Message>>| -> iced::Element<'a, Message> {
            iced::widget::stack(layers)
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .into()
        };
        // A layer of its own for the box typed into, so it keeps the focus while others hide.
        Some(fill(std::iter::once(fill(reading)).chain(typed).collect()))
    }

    /// Opens the box of `value` for typing, remembering what the value held for Esc.
    pub(crate) fn edit_pattern_box(
        &mut self,
        cx: &Cx<'_>,
        value: PatternValue,
    ) -> iced::Task<Message> {
        if !self.pattern_box_takes(&cx.read(), value) {
            return iced::Task::none();
        }
        self.pattern_edit = None;
        self.note_pattern_edit(&cx.read(), value);
        if let Some(edit) = &mut self.pattern_edit {
            edit.in_box = true;
        }
        icara::system_keyboard::focus(PATTERN_BOX_FIELD)
            .chain(iced::widget::operation::select_all(PATTERN_BOX_FIELD))
    }
}

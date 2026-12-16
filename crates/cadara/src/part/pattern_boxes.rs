//! The value boxes beside the drag handles of the open sketch pattern dialog:
//! the offset's distance, or the spacings, angle and counts of a pattern.

use crate::part::numbers::{Field, NumberMessage};
use crate::part::sketch_patterns::PatternMessage;
use crate::part::value_box::{local, placed, Shown};
use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use crate::view_frame::is_clear;
use modeling_module::number::Unit;
use modeling_module::operation::sketch_pattern::PatternValue;
use modeling_workspace::viewport::pattern_handles;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::{HandleTarget, KNOB_PX};
use workspace::Read;

/// The text field of the pattern box being typed into.
pub const PATTERN_BOX_FIELD: &str = "pattern-box";
/// How far a pattern box keeps from the knobs of the pattern's handles.
const KNOB_CLEAR_PX: f32 = 4.0;

/// A box that shows: its value, what it reads, its width and its center in the view.
struct PatternBox {
    value: PatternValue,
    text: String,
    unit: &'static str,
    width: f32,
    center: glam::Vec2,
}

impl PartWorkspace {
    /// The boxes beside the handles of the open pattern dialog that show. A box takes the side of its handle clear of the knobs and the boxes before it, and hides while its handle's tip lies outside the view or under a panel or no side is clear.
    fn pattern_box_spots(&self, cx: &ViewCx<'_>) -> Vec<PatternBox> {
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
                let (text, unit, width) = self.pattern_box_reading(cx, value);
                let center = Self::value_box_center(cx, &state, &shown, width)?;
                Some(PatternBox {
                    value,
                    text,
                    unit,
                    width,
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
            let Some((tip, _)) = handle.tip_on_screen(handle.value, &state.view.camera, view)
            else {
                continue;
            };
            if !view.contains(iced::Point::new(tip.x, tip.y))
                || !is_clear(tip, glam::Vec2::ZERO, &panels)
            {
                continue;
            }
            let shown = Shown {
                handle: *handle,
                value: handle.value,
                finger: state
                    .tools
                    .value_drag
                    .as_ref()
                    .filter(|d| d.handle.target == handle.target && d.touch)
                    .map(|_| state.view.cursor_position),
            };
            let (text, unit, width) = self.pattern_box_reading(cx, value);
            let half = glam::Vec2::new(width, icara::VALUE_BOX_HEIGHT) / 2.0;
            let Some(center) = Self::value_box_center_among(cx, &state, &shown, width, &covers)
                .filter(|center| is_clear(*center, half, &covers))
            else {
                continue;
            };
            covers.push((center - half, center + half));
            spots.push(PatternBox {
                value,
                text,
                unit,
                width,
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

    /// What the box of `value` reads, its value or the text typed into it, its unit and its width.
    fn pattern_box_reading(
        &self,
        cx: &ViewCx<'_>,
        value: PatternValue,
    ) -> (String, &'static str, f32) {
        let unit = Self::pattern_box_unit(cx, value);
        if self.pattern_box_typing() == Some(value) {
            let text = Self::pattern_field_text(cx, value).unwrap_or_default();
            let width = icara::value_box_editor_width(value.label(), &text, unit);
            return (text, unit, width);
        }
        let shown = Self::pattern_draft(cx)
            .and_then(|edit| value.get(&edit.pattern.kind))
            .unwrap_or_default();
        let text = Self::value_text(cx, value.number().unit(), shown);
        // A degree sign joins its number, other units stand apart.
        let (text, unit) = if unit == "\u{b0}" {
            (format!("{text}{unit}"), "")
        } else {
            (text, unit)
        };
        let width = icara::value_box_width(value.label(), &text, unit);
        (text, unit, width)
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
        let ready = (self.pattern_edit.is_none() && self.focused_pattern.is_none())
            .then(|| self.pattern_typing_target(cx))
            .flatten();
        let boxes: Vec<iced::Element<'a, Message>> = self
            .pattern_box_spots(cx)
            .into_iter()
            .map(
                |PatternBox {
                     value,
                     text,
                     unit,
                     width,
                     center,
                 }| {
                    let content = if typing == Some(value) {
                        let field = icara::system_keyboard(
                            icara::inline_text(
                                PATTERN_BOX_FIELD,
                                &text,
                                move |text| {
                                    Message::Number(NumberMessage::NumberText(
                                        Field::SketchPattern(value),
                                        text,
                                    ))
                                },
                                Message::SketchPattern(PatternMessage::CommitBox),
                            ),
                            &text,
                        );
                        icara::commit_outside(
                            icara::value_box_editor(
                                value.label(),
                                iced::widget::row![
                                    field,
                                    iced::widget::text(unit).size(icara::theme::TEXT_SMALL)
                                ]
                                .spacing(4)
                                .align_y(iced::Alignment::Center),
                                width,
                            ),
                            Message::SketchPattern(PatternMessage::CommitBox),
                            Message::Number(NumberMessage::CancelTyping),
                        )
                    } else {
                        icara::value_box(
                            value.label(),
                            text,
                            unit,
                            ready == Some(value),
                            Message::SketchPattern(PatternMessage::EditBox(value)),
                        )
                    };
                    placed(cx, center, width, content)
                },
            )
            .collect();
        (!boxes.is_empty()).then(|| {
            iced::widget::stack(boxes)
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .into()
        })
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

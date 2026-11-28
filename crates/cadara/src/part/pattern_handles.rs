//! The drag handles of the sketch pattern dialog: what their drags change and
//! the value box beside each one.

use crate::part::numbers::{Field, NumberMessage};
use crate::part::value_box::{local, Shown};
use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::number::{Number, Unit};
use modeling_module::operation::sketch_pattern::PatternValue;
use modeling_module::session_data::PatternDraft;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::HandleTarget;
use workspace::Read;

/// The text field of the pattern value box being typed into.
const PATTERN_BOX_FIELD: &str = "pattern-box";

#[derive(Debug, Clone, Copy)]
pub enum PatternBoxMessage {
    /// Turns the box of this value into a text field.
    Edit(PatternValue),
    /// Enter or a press outside the field keeps what was typed.
    Keep,
    /// Esc in the field puts back what the value held.
    Cancel,
}

/// The pattern value boxes and drags in progress.
#[derive(Debug, Clone, Default)]
pub struct PatternHandles {
    /// The value typed into in its box, with the dialog as typing found it.
    typing: Option<(PatternValue, PatternDraft)>,
    /// The dialog as the handle drag in progress found it.
    drag_start: Option<PatternDraft>,
}

impl PartWorkspace {
    /// Writes a dragged pattern value into the dialog like typing it, skipping values the pattern can't take.
    pub(crate) fn drag_pattern_value(
        &mut self,
        cx: &mut Cx<'_>,
        value: PatternValue,
        dragged: f64,
        first: bool,
    ) {
        if first || self.pattern_handles.drag_start.is_none() {
            self.pattern_handles.drag_start = Self::pattern_draft(&cx.read()).cloned();
        }
        if !value.accepts(dragged) || !Self::pattern_fits(&cx.read(), value, dragged) {
            return;
        }
        let text = Self::value_text(&cx.read(), value.number().unit(), dragged);
        Self::set_pattern_value(cx, value, Some(text), Some(dragged));
    }

    /// Ends a pattern handle drag once the view lets go of it.
    pub(crate) fn end_pattern_drag(&mut self) {
        self.pattern_handles.drag_start = None;
    }

    /// Esc on a pattern handle drag: puts the dialog back as the drag found it. Returns whether a drag was cancelled.
    pub(crate) fn cancel_pattern_drag(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some(start) = self.pattern_handles.drag_start.take() else {
            return false;
        };
        Self::restore_pattern(cx, start);
        true
    }

    fn restore_pattern(cx: &mut Cx<'_>, start: PatternDraft) {
        Self::change_pattern(cx, |edit| {
            edit.pattern = start.pattern;
            edit.texts = start.texts;
        });
    }

    /// Sets the dialog's text of `value` (`None` drops it) and the value it gives.
    fn set_pattern_value(
        cx: &mut Cx<'_>,
        value: PatternValue,
        text: Option<String>,
        shown: Option<f64>,
    ) {
        Self::change_pattern(cx, |edit| {
            match text {
                Some(text) => edit.texts.insert(value, text),
                None => edit.texts.remove(&value),
            };
            if let Some(shown) = shown {
                value.set(&mut edit.pattern.kind, shown);
            }
        });
    }

    pub(crate) fn update_pattern_box(
        &mut self,
        cx: &mut Cx<'_>,
        message: PatternBoxMessage,
    ) -> iced::Task<Message> {
        match message {
            PatternBoxMessage::Edit(value) => {
                let Some(edit) = Self::pattern_draft(&cx.read()).cloned() else {
                    return iced::Task::none();
                };
                self.pattern_handles.typing = Some((value, edit));
                return icara::system_keyboard::focus(PATTERN_BOX_FIELD)
                    .chain(iced::widget::operation::select_all(PATTERN_BOX_FIELD));
            }
            PatternBoxMessage::Keep => self.pattern_handles.typing = None,
            PatternBoxMessage::Cancel => {
                self.cancel_pattern_box(cx);
            }
        }
        iced::Task::none()
    }

    /// Esc while a pattern value box is typed into: puts back what the value held. Returns whether one was.
    pub(crate) fn cancel_pattern_box(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some((value, start)) = self.pattern_handles.typing.take() else {
            return false;
        };
        Self::set_pattern_value(
            cx,
            value,
            start.texts.get(&value).cloned(),
            value.get(&start.pattern.kind),
        );
        true
    }

    /// Ends typing into a pattern value box once the dialog closes or the value leaves it.
    pub(crate) fn sync_pattern_handles(&mut self, cx: &ViewCx<'_>) {
        let Some(edit) = Self::pattern_draft(cx) else {
            self.pattern_handles = PatternHandles::default();
            return;
        };
        if self
            .pattern_handles
            .typing
            .as_ref()
            .is_some_and(|(value, _)| !PatternValue::of(&edit.pattern.kind).contains(value))
        {
            self.pattern_handles.typing = None;
        }
    }

    /// The handles the view shows on the open pattern with where their boxes sit. A box that would overlap an earlier one takes the other side of its handle, and a box hides while its tip lies outside the view or its tip or box under a panel or another box.
    fn pattern_box_spots(
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
    ) -> Vec<(PatternValue, Shown, glam::Vec2)> {
        if Self::pattern_draft(cx).is_none() {
            return Vec::new();
        }
        let view = local(cx.viewport.bounds());
        let size = glam::Vec2::new(view.width, view.height);
        let half = glam::Vec2::new(icara::VALUE_BOX_WIDTH, icara::VALUE_BOX_HEIGHT) / 2.0;
        let covers: Vec<iced::Rectangle> = state
            .panel_covers
            .iter()
            .map(|cover| iced::Rectangle {
                x: cover.x * size.x,
                y: cover.y * size.y,
                width: cover.width * size.x,
                height: cover.height * size.y,
            })
            .collect();
        let box_at = |center: glam::Vec2| {
            let corner = center - half;
            iced::Rectangle::new(
                iced::Point::new(corner.x, corner.y),
                iced::Size::new(half.x * 2.0, half.y * 2.0),
            )
        };
        let dragged = state.value_drag.as_ref();
        let mut spots: Vec<(PatternValue, Shown, glam::Vec2)> = Vec::new();
        for handle in &state.pattern_handles {
            let HandleTarget::Pattern(value) = handle.target else {
                continue;
            };
            let Some((tip, direction)) = handle.tip_on_screen(handle.value, &state.camera, view)
            else {
                continue;
            };
            let tip_point = iced::Point::new(tip.x, tip.y);
            if !view.contains(tip_point) || covers.iter().any(|c| c.contains(tip_point)) {
                continue;
            }
            let shown = Shown {
                handle: *handle,
                value: handle.value,
                finger: dragged
                    .filter(|d| d.handle.target == handle.target && d.touch)
                    .map(|_| state.cursor_position),
            };
            let Some(center) = Self::value_box_center(cx, state, &shown) else {
                continue;
            };
            let across = glam::Vec2::new(-direction.y, direction.x);
            let mirrored = center - 2.0 * (center - tip).dot(across) * across;
            let free = |center: glam::Vec2| {
                let rect = box_at(center);
                !covers.iter().any(|c| c.intersects(&rect))
                    && !spots.iter().any(|(_, _, at)| box_at(*at).intersects(&rect))
            };
            if let Some(center) = [center, mirrored].into_iter().find(|c| free(*c)) {
                spots.push((value, shown, center));
            }
        }
        spots
    }

    /// Where each pattern value box sits in the view and whether it is typed into, for the debug driver.
    pub(crate) fn pattern_boxes_at(
        &self,
        cx: &ViewCx<'_>,
    ) -> Vec<(PatternValue, glam::Vec2, bool)> {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return Vec::new();
        };
        let typing = self.pattern_handles.typing.as_ref().map(|(v, _)| *v);
        Self::pattern_box_spots(cx, &state)
            .into_iter()
            .map(|(value, _, at)| (value, at, typing == Some(value)))
            .collect()
    }

    /// The value boxes beside the pattern handles.
    pub(crate) fn pattern_boxes<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let bounds = cx.viewport.bounds();
        let half = glam::Vec2::new(icara::VALUE_BOX_WIDTH, icara::VALUE_BOX_HEIGHT) / 2.0;
        let units = Self::units(cx);
        let boxes: Vec<iced::Element<'a, Message>> = Self::pattern_box_spots(cx, &state)
            .into_iter()
            .map(|(value, shown, center)| {
                let unit = match value.number().unit() {
                    Unit::Millimeter => units.length.suffix(),
                    Unit::Degree => units.angle.suffix(),
                    other => units.suffix(other),
                };
                let typing = self
                    .pattern_handles
                    .typing
                    .as_ref()
                    .is_some_and(|(v, _)| *v == value);
                let content = if typing {
                    let text = Self::pattern_field_text(cx, value).unwrap_or_default();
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
                            Message::PatternBox(PatternBoxMessage::Keep),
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
                        ),
                        Message::PatternBox(PatternBoxMessage::Keep),
                        Message::PatternBox(PatternBoxMessage::Cancel),
                    )
                } else {
                    let shown_value = if value.number() == Number::Count {
                        shown.value.round()
                    } else {
                        shown.value
                    };
                    let text = Self::value_text(cx, value.number().unit(), shown_value);
                    // A degree sign joins its number, other units stand apart.
                    let (text, unit) = if unit == "\u{b0}" {
                        (format!("{text}{unit}"), "")
                    } else {
                        (text, unit)
                    };
                    icara::value_box(
                        value.label(),
                        text,
                        unit,
                        false,
                        Message::PatternBox(PatternBoxMessage::Edit(value)),
                    )
                };
                iced::widget::container(icara::shield(content))
                    .padding(iced::Padding {
                        top: bounds.y + center.y - half.y,
                        left: bounds.x + center.x - half.x,
                        right: 0.0,
                        bottom: 0.0,
                    })
                    .into()
            })
            .collect();
        (!boxes.is_empty()).then(|| {
            iced::widget::stack(boxes)
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .into()
        })
    }
}

//! The value box beside the drag handle of the sketch offset the pattern dialog edits.

use crate::part::numbers::{Field, NumberMessage};
use crate::part::sketch_patterns::PatternMessage;
use crate::part::value_box::{placed, Shown};
use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::operation::sketch_pattern::PatternValue;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::HandleTarget;
use workspace::Read;

/// The text field of the offset box while it is typed into.
pub const OFFSET_BOX_FIELD: &str = "offset-box";

impl PartWorkspace {
    /// Where the center of the offset box `width` wide sits in the view, while the offset's handle shows.
    fn offset_box_center(cx: &ViewCx<'_>, width: f32) -> Option<glam::Vec2> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let shown = Shown::of(&state)
            .filter(|shown| matches!(shown.handle.target, HandleTarget::SketchOffset(_)))?;
        Self::value_box_center(cx, &state, &shown, width)
    }

    /// What the offset box reads, the distance or the text typed into it, and its width.
    fn offset_box_reading(&self, cx: &ViewCx<'_>) -> (String, f32) {
        let value = PatternValue::Distance;
        let unit = Self::units(cx).length.suffix();
        if self.offset_box_typing() {
            let text = Self::pattern_field_text(cx, value).unwrap_or_default();
            let width = icara::value_box_editor_width(value.label(), &text, unit);
            return (text, width);
        }
        let distance = Self::pattern_draft(cx)
            .and_then(|edit| value.get(&edit.pattern.kind))
            .unwrap_or_default();
        let text = Self::value_text(cx, value.number().unit(), distance);
        let width = icara::value_box_width(value.label(), &text, unit);
        (text, width)
    }

    /// Whether typing into `value` of the pattern dialog goes to the offset box.
    pub(crate) fn offset_box_takes(cx: &ViewCx<'_>, value: PatternValue) -> bool {
        value == PatternValue::Distance
            && Self::offset_box_center(cx, icara::VALUE_BOX_WIDTH).is_some()
    }

    fn offset_box_typing(&self) -> bool {
        self.pattern_edit.as_ref().is_some_and(|e| e.in_box)
    }

    /// The offset box's center in the view and whether it is typed into, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn offset_box_at(&self, cx: &ViewCx<'_>) -> Option<(glam::Vec2, bool)> {
        let width = self.offset_box_reading(cx).1;
        Some((
            Self::offset_box_center(cx, width)?,
            self.offset_box_typing(),
        ))
    }

    /// The box beside the tip of the offset's handle: its distance, or a field typing it.
    pub(crate) fn offset_box<'a>(&'a self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let (text, width) = self.offset_box_reading(cx);
        let center = Self::offset_box_center(cx, width)?;
        let value = PatternValue::Distance;
        let unit = Self::units(cx).length.suffix();
        let content = if self.offset_box_typing() {
            let field = icara::system_keyboard(
                icara::inline_text(
                    OFFSET_BOX_FIELD,
                    &text,
                    move |text| {
                        Message::Number(NumberMessage::NumberText(
                            Field::SketchPattern(value),
                            text,
                        ))
                    },
                    Message::SketchPattern(PatternMessage::CommitDistance),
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
                Message::SketchPattern(PatternMessage::CommitDistance),
                Message::Number(NumberMessage::CancelTyping),
            )
        } else {
            let ready = self.pattern_edit.is_none()
                && self.focused_pattern.is_none()
                && self.pattern_typing_target(cx) == Some(value);
            icara::value_box(
                value.label(),
                text,
                unit,
                ready,
                Message::SketchPattern(PatternMessage::EditDistance),
            )
        };
        Some(placed(cx, center, width, content))
    }

    /// Opens the offset box for typing, remembering what the distance held for Esc.
    pub(crate) fn edit_offset_distance(&mut self, cx: &Cx<'_>) -> iced::Task<Message> {
        if !Self::offset_box_takes(&cx.read(), PatternValue::Distance) {
            return iced::Task::none();
        }
        self.pattern_edit = None;
        self.note_pattern_edit(&cx.read(), PatternValue::Distance);
        if let Some(edit) = &mut self.pattern_edit {
            edit.in_box = true;
        }
        icara::system_keyboard::focus(OFFSET_BOX_FIELD)
            .chain(iced::widget::operation::select_all(OFFSET_BOX_FIELD))
    }
}

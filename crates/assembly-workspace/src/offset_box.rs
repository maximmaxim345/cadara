//! The value box beside the tip of the open joint's offset arrow, which reads the Offset with its
//! sign, and typing into a value box.

use crate::boundary::{DraftMessage, Message};
use crate::dialogs::{Number, UNITS};
use crate::{AssemblyWorkspace, Cx, ViewCx};
use modeling_workspace::viewport::joint_handle::JointHandle;
use modeling_workspace::viewport::part_drag::PartMotion;
use modeling_workspace::viewport::state::ModelingViewportState;
use workspace::Read;

/// The text field of the box typed into.
const BOX_FIELD: &str = "value-box";

impl AssemblyWorkspace {
    /// The box's center in the view, the offset it shows and the limit a drag holds it at, while the offset arrow shows.
    pub(crate) fn offset_box_at(&self, cx: &ViewCx<'_>) -> Option<(glam::Vec2, f64, &'static str)> {
        let handles = self.offset_handle(cx)?;
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let bounds = cx.viewport.bounds();
        let [_, base, tip] =
            handles.slide_arrow(&state.view.camera, bounds, state.handle_scale())?;
        let screen = |p: glam::Vec3| {
            let at = state
                .view
                .camera
                .world_to_screen([p.x.into(), p.y.into(), p.z.into()], bounds)?;
            Some(glam::Vec2::new(at.x, at.y))
        };
        let (base, tip) = (screen(base)?, screen(tip)?);
        let direction = (tip - base).try_normalize()?;
        let PartMotion::Joint { joint, offset, .. } = handles.motion else {
            return None;
        };
        let dragged = state
            .tools
            .part_drag
            .as_ref()
            .filter(|d| d.handle == Some(JointHandle::Slide))
            .and_then(|d| match d.motion {
                PartMotion::Joint {
                    joint: j,
                    offset_range,
                    ..
                } if j == joint => Some((d.offset, super::drag::held_at(d.offset, offset_range))),
                _ => None,
            });
        let (value, held) = dragged.unwrap_or((offset, ""));
        // The side is chosen for the box without the limit, so it grows away from the tip
        // rather than hopping to the other side when the drag reaches a limit.
        let width = self.number_box(Number::Offset, value, "").width();
        let half = workspace_kit::value_box::half(width);
        let (low, high) =
            workspace_kit::value_box::center_range(bounds, state.inbox.top_inset, width);
        let spots = workspace_kit::value_box::beside_tip(tip, direction, width, (low, high));
        let covers =
            workspace_kit::view_frame::box_covers(cx.viewport, &cx.layout, self.dialog_height);
        let moved = self
            .moved_corners(cx, joint, occara::shape::Shape::enclosing_box)
            .into_iter()
            .filter_map(screen)
            .fold(None, |around: Option<(glam::Vec2, glam::Vec2)>, at| {
                Some(around.map_or((at, at), |(min, max)| (min.min(at), max.max(at))))
            });
        let avoided: Vec<_> = covers.iter().copied().chain(moved).collect();
        let side = spots
            .iter()
            .position(|&at| workspace_kit::view_frame::is_clear(at, half, &avoided));
        let center = side.map_or_else(
            || workspace_kit::view_frame::clear_spot(spots, half, &covers, low, high),
            |side| {
                let width = self.number_box(Number::Offset, value, held).width();
                let range =
                    workspace_kit::value_box::center_range(bounds, state.inbox.top_inset, width);
                workspace_kit::value_box::beside_tip(tip, direction, width, range)[side]
            },
        );
        Some((center, value, held))
    }

    /// The box of `number` reading `value` and the limit `held` names, or the text typed into it.
    pub(crate) fn number_box(
        &self,
        number: Number,
        value: f64,
        held: &'static str,
    ) -> icara::ValueBox<'_, Message> {
        let unit = UNITS.suffix(number.unit());
        if self.typing_in_box(number) {
            return icara::ValueBox::typing(
                number.label(),
                BOX_FIELD,
                self.numbers.get(&number).cloned().unwrap_or_default(),
                unit,
                move |text| Message::Draft(DraftMessage::Number(number, text)),
                Message::Draft(DraftMessage::CommitBox),
                Message::Draft(DraftMessage::CancelBox),
            );
        }
        // A held drag names its limit after the unit, as the part drag's label does.
        icara::ValueBox::reading(
            number.label(),
            workspace_kit::ui::numbers::value_text(UNITS, number.unit(), value),
            unit,
            Message::Draft(DraftMessage::EditBox(number)),
        )
        .note(held)
    }

    /// Whether the box of `number` is typed into.
    pub(crate) fn typing_in_box(&self, number: Number) -> bool {
        matches!(self.typed_box, Some((n, _)) if n == number)
    }

    /// Whether `number` shows a box beside its handle, which then takes typing.
    pub(crate) fn has_box(&self, cx: &ViewCx<'_>, number: Number) -> bool {
        if number == Number::Offset {
            self.offset_box_at(cx).is_some()
        } else {
            self.has_pattern_box(cx, number)
        }
    }

    /// The box beside the tip of the offset arrow, while the arrow shows.
    pub(crate) fn offset_box_layer<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let (center, value, held) = self.offset_box_at(cx)?;
        let ready = self.focused_number.is_none() && self.typing_target(cx) == Some(Number::Offset);
        let value_box = self.number_box(Number::Offset, value, held).ready(ready);
        let width = value_box.width();
        Some(workspace_kit::value_box::placed(center, width, value_box))
    }

    /// Turns the box of `number` into a text field holding it, `text` replacing it when given.
    pub(crate) fn edit_box(
        &mut self,
        cx: &mut Cx<'_>,
        number: Number,
        text: Option<String>,
    ) -> iced::Task<Message> {
        let original = self.number_text(&cx.read(), number);
        if !self.typing_in_box(number) {
            self.typed_box = Some((number, original.clone()));
        }
        self.focused_number = None;
        let Some(text) = text else {
            self.numbers.insert(number, original);
            return icara::system_keyboard::focus(BOX_FIELD)
                .chain(iced::widget::operation::select_all(BOX_FIELD));
        };
        self.note_typing(&cx.read(), number);
        self.type_number(cx, number, text);
        cx.request(workspace::Request::ShowDialogInputs);
        icara::system_keyboard::focus(BOX_FIELD)
            .chain(iced::widget::operation::move_cursor_to_end(BOX_FIELD))
    }

    /// Esc in a box puts back the number it held when typing started.
    pub(crate) fn cancel_box(&mut self, cx: &mut Cx<'_>) {
        if let Some((number, original)) = self.typed_box.take() {
            self.type_number(cx, number, original);
        }
        self.typed_number = None;
    }
}

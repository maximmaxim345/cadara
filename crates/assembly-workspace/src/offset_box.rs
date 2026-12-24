//! The value box beside the tip of the open joint's offset arrow: it reads the Offset with its
//! sign, and a click types into it.

use crate::boundary::{DraftMessage, Message};
use crate::dialogs::{Batch, Number};
use crate::{AssemblyWorkspace, Cx, ViewCx};
use assembly_module::joint::JointAxis;
use modeling_module::expression::Units;
use modeling_module::number::Unit;
use modeling_workspace::viewport::joint_handle::JointHandle;
use modeling_workspace::viewport::part_drag::PartMotion;
use modeling_workspace::viewport::state::ModelingViewportState;
use workspace::Read;

/// The text field of the box while it is typed into.
const OFFSET_BOX_FIELD: &str = "joint-offset-box";

impl AssemblyWorkspace {
    /// The box's center in the view, the offset it shows and the limit a drag holds it at, while the offset arrow shows.
    pub(crate) fn offset_box_at(&self, cx: &ViewCx<'_>) -> Option<(glam::Vec2, f64, &'static str)> {
        let units = Self::units(cx);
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
        let width = self.offset_value_box(units, value, "").width();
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
                let width = self.offset_value_box(units, value, held).width();
                let range =
                    workspace_kit::value_box::center_range(bounds, state.inbox.top_inset, width);
                workspace_kit::value_box::beside_tip(tip, direction, width, range)[side]
            },
        );
        Some((center, value, held))
    }

    /// The box reading `value` and the limit `held` names, or the text typed into it.
    fn offset_value_box(
        &self,
        units: Units,
        value: f64,
        held: &'static str,
    ) -> icara::ValueBox<'_, Message> {
        let unit = units.suffix(Unit::Millimeter);
        if self.offset_box.is_some() {
            return icara::ValueBox::typing(
                Number::Offset.label(JointAxis::Z),
                OFFSET_BOX_FIELD,
                self.numbers
                    .get(&Number::Offset)
                    .cloned()
                    .unwrap_or_default(),
                unit,
                |text| Message::Draft(DraftMessage::Number(Number::Offset, text)),
                Message::Draft(DraftMessage::CommitOffsetBox),
                Message::Draft(DraftMessage::CancelOffsetBox),
            );
        }
        // A held drag names its limit after the unit, as the part drag's label does.
        icara::ValueBox::reading(
            Number::Offset.label(JointAxis::Z),
            workspace_kit::ui::numbers::value_text(units, Unit::Millimeter, value),
            unit,
            Message::Draft(DraftMessage::EditOffsetBox),
        )
        .note(held)
    }

    /// The box beside the tip of the offset arrow, while the arrow shows.
    pub(crate) fn offset_box_layer<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let units = Self::units(cx);
        let (center, value, held) = self.offset_box_at(cx)?;
        let ready = self.focused_number.is_none() && self.typing_target(cx) == Some(Number::Offset);
        let value_box = self.offset_value_box(units, value, held).ready(ready);
        let width = value_box.width();
        Some(workspace_kit::value_box::placed(center, width, value_box))
    }

    /// Turns the box into a text field holding the offset, `text` replacing it when given.
    pub(crate) fn edit_offset_box(
        &mut self,
        cx: &mut Cx<'_>,
        text: Option<String>,
    ) -> iced::Task<Message> {
        let original = self.number_text(&cx.read(), Number::Offset);
        if self.offset_box.is_none() {
            self.offset_box = Self::held(&cx.read(), Number::Offset);
        }
        self.focused_number = None;
        let Some(text) = text else {
            self.numbers.insert(Number::Offset, original);
            return icara::system_keyboard::focus(OFFSET_BOX_FIELD)
                .chain(iced::widget::operation::select_all(OFFSET_BOX_FIELD));
        };
        self.note_typing(&cx.read(), Number::Offset);
        self.type_number(cx, Number::Offset, text);
        cx.request(workspace::Request::ShowDialogInputs);
        icara::system_keyboard::focus(OFFSET_BOX_FIELD).chain(
            iced::widget::operation::move_cursor_to_end(OFFSET_BOX_FIELD),
        )
    }

    /// Esc in the box puts back the offset it held when typing started.
    pub(crate) fn cancel_offset_box(&mut self, cx: &mut Cx<'_>) {
        if let Some(original) = self.offset_box.take() {
            self.put_back(cx, Batch::Typing(Number::Offset), Number::Offset, &original);
            self.numbers.remove(&Number::Offset);
        }
        self.typed_number = None;
    }
}

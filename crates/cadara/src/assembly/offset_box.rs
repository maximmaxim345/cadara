//! The value box beside the tip of the open joint's offset arrow: it reads the Offset with its
//! sign, and a click types into it.

use crate::assembly::boundary::{DraftMessage, Message};
use crate::assembly::dialogs::{Number, UNITS};
use crate::assembly::{AssemblyWorkspace, Cx, ViewCx};
use modeling_module::number::Unit;
use modeling_workspace::viewport::joint_handle::JointHandle;
use modeling_workspace::viewport::part_drag::PartMotion;
use modeling_workspace::viewport::state::ModelingViewportState;
use workspace::Read;

/// The text field of the box while it is typed into.
const OFFSET_BOX_FIELD: &str = "joint-offset-box";
/// Gap between the arrow's tip and the box.
const TIP_GAP_PX: f32 = 16.0;
/// How far the box sits along the arrow past its tip.
const ALONG_PX: f32 = 14.0;

impl AssemblyWorkspace {
    /// The box's center in the view and the offset it shows, while the offset arrow shows.
    pub(crate) fn offset_box_at(&self, cx: &ViewCx<'_>) -> Option<(glam::Vec2, f64)> {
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
            .filter(|d| matches!(d.motion, PartMotion::Joint { joint: j, .. } if j == joint))
            .map(|d| d.offset);
        let value = dragged.unwrap_or(offset);
        let side = glam::Vec2::new(-direction.y, direction.x);
        let half = glam::Vec2::new(self.offset_box_width(value), icara::VALUE_BOX_HEIGHT) / 2.0;
        let beside = side * (TIP_GAP_PX + side.abs().dot(half));
        let spots = [1.0, -1.0].map(|s| tip + direction * ALONG_PX + beside * s);
        let low = glam::Vec2::new(bounds.x, bounds.y + state.inbox.top_inset) + half;
        let high =
            (glam::Vec2::new(bounds.x + bounds.width, bounds.y + bounds.height) - half).max(low);
        let spots = spots.map(|at| at.clamp(low, high));
        let covers = crate::view_frame::box_covers(cx.viewport, &cx.layout, self.dialog_height);
        let moved = self
            .moved_corners(cx, joint, occara::shape::Shape::enclosing_box)
            .into_iter()
            .filter_map(screen)
            .fold(None, |around: Option<(glam::Vec2, glam::Vec2)>, at| {
                Some(around.map_or((at, at), |(min, max)| (min.min(at), max.max(at))))
            });
        let avoided: Vec<_> = covers.iter().copied().chain(moved).collect();
        let center = spots
            .into_iter()
            .find(|&at| crate::view_frame::is_clear(at, half, &avoided))
            .unwrap_or_else(|| crate::view_frame::clear_spot(spots, half, &covers, low, high));
        Some((center, value))
    }

    /// Width of the box reading `value`, or the text typed into it.
    fn offset_box_width(&self, value: f64) -> f32 {
        let unit = UNITS.suffix(Unit::Millimeter);
        if self.offset_box.is_some() {
            let text = self.numbers.get(&Number::Offset).map_or("", String::as_str);
            icara::value_box_editor_width(Number::Offset.label(), text, unit)
        } else {
            let value = crate::ui::numbers::value_text(UNITS, Unit::Millimeter, value);
            icara::value_box_width(Number::Offset.label(), &value, unit)
        }
    }

    /// The box beside the tip of the offset arrow, while the arrow shows.
    pub(crate) fn offset_box<'a>(&'a self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let (center, value) = self.offset_box_at(cx)?;
        let width = self.offset_box_width(value);
        let half = glam::Vec2::new(width, icara::VALUE_BOX_HEIGHT) / 2.0;
        let unit = UNITS.suffix(Unit::Millimeter);
        let content = if self.offset_box.is_some() {
            let text = self
                .numbers
                .get(&Number::Offset)
                .cloned()
                .unwrap_or_default();
            let field = icara::system_keyboard(
                icara::inline_text(
                    OFFSET_BOX_FIELD,
                    &text,
                    |text| Message::Draft(DraftMessage::Number(Number::Offset, text)),
                    Message::Draft(DraftMessage::CommitOffsetBox),
                ),
                &text,
            );
            icara::commit_outside(
                icara::value_box_editor(
                    Number::Offset.label(),
                    iced::widget::row![
                        field,
                        iced::widget::text(unit).size(icara::theme::TEXT_SMALL)
                    ]
                    .spacing(4)
                    .align_y(iced::Alignment::Center),
                    width,
                ),
                Message::Draft(DraftMessage::CommitOffsetBox),
                Message::Draft(DraftMessage::CancelOffsetBox),
            )
        } else {
            icara::value_box(
                Number::Offset.label(),
                crate::ui::numbers::value_text(UNITS, Unit::Millimeter, value),
                unit,
                self.focused_number.is_none() && self.typing_target(cx) == Some(Number::Offset),
                Message::Draft(DraftMessage::EditOffsetBox),
            )
        };
        Some(
            iced::widget::container(icara::shield(content))
                .padding(iced::Padding {
                    top: center.y - half.y,
                    left: center.x - half.x,
                    right: 0.0,
                    bottom: 0.0,
                })
                .into(),
        )
    }

    /// Turns the box into a text field holding the offset, `text` replacing it when given.
    pub(crate) fn edit_offset_box(
        &mut self,
        cx: &mut Cx<'_>,
        text: Option<String>,
    ) -> iced::Task<Message> {
        let original = self.number_text(&cx.read(), Number::Offset);
        if self.offset_box.is_none() {
            self.offset_box = Some(original.clone());
        }
        self.focused_number = None;
        let Some(text) = text else {
            self.numbers.insert(Number::Offset, original);
            return icara::system_keyboard::focus(OFFSET_BOX_FIELD)
                .chain(iced::widget::operation::select_all(OFFSET_BOX_FIELD));
        };
        self.typed_number = Some(Number::Offset);
        self.type_number(cx, Number::Offset, text);
        cx.request(workspace::Request::ShowDialogInputs);
        icara::system_keyboard::focus(OFFSET_BOX_FIELD).chain(
            iced::widget::operation::move_cursor_to_end(OFFSET_BOX_FIELD),
        )
    }

    /// Esc in the box puts back the offset it held when typing started.
    pub(crate) fn cancel_offset_box(&mut self, cx: &mut Cx<'_>) {
        if let Some(original) = self.offset_box.take() {
            self.type_number(cx, Number::Offset, original);
        }
        self.typed_number = None;
    }
}

//! The value box beside the tip of the open joint's offset arrow or of the open explode step's
//! arrow, which reads the number with its sign, and typing into a value box.

use crate::boundary::{DraftMessage, Message};
use crate::dialogs::{Batch, Number};
use crate::{AssemblyWorkspace, Cx, ViewCx};
use assembly_module::joint::JointAxis;
use modeling_module::expression::Units;
use modeling_module::persistent_data::BuiltModel;
use modeling_workspace::viewport::joint_handle::JointHandle;
use modeling_workspace::viewport::part_drag::PartMotion;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::ValueHandle;
use workspace::Read;

/// The text field of the box typed into.
const BOX_FIELD: &str = "value-box";

/// How many small boxes stand for an arrow the box keeps clear of, past its first.
const ARROW_BOXES: u8 = 6;
/// Half the size of each of them, wider than the arrow so the box never reads as its value.
const ARROW_HALF_PX: f32 = 14.0;

/// An arrow with a value box: its tip in the view, the screen direction it points, its value
/// and the limit a drag holds it at.
type Arrow = (glam::Vec2, glam::Vec2, f64, &'static str);

impl AssemblyWorkspace {
    /// The number whose arrow carries the box: the offset of a joint, the distance of an explode step.
    pub(crate) fn box_number(cx: &ViewCx<'_>) -> Option<Number> {
        Self::draft_joint(cx)
            .map(|_| Number::Offset)
            .or_else(|| Self::step_distance(cx))
    }

    /// The arrow moving the parts of the open explode step, `None` before they moved.
    fn distance_arrow(cx: &ViewCx<'_>) -> Option<Arrow> {
        let step = Self::tool(cx).open_step()?;
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        #[allow(
            clippy::float_cmp,
            reason = "the arrow holds the step's distance itself"
        )]
        let arrow = state
            .inbox
            .arrows
            .first()
            .filter(|arrow| arrow.value != 0.0 && arrow.value == step.distance)?;
        let (tip, direction) =
            arrow.tip_on_screen(arrow.value, &state.view.camera, cx.viewport.bounds())?;
        Some((tip, direction, arrow.value, ""))
    }

    /// The arrow on the axis of the open joint.
    fn offset_arrow(&self, cx: &ViewCx<'_>) -> Option<Arrow> {
        let handles = self.offset_handle(cx)?;
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let bounds = cx.viewport.bounds();
        let [_, base, tip] =
            handles.slide_arrow(&state.view.camera, bounds, state.handle_scale())?;
        let (base, tip) = (
            on_screen(&state, bounds, base)?,
            on_screen(&state, bounds, tip)?,
        );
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
        Some((tip, direction, value, held))
    }

    /// The corners of the boxes around the parts the arrow with the box moves.
    fn arrow_moves(&self, cx: &ViewCx<'_>) -> Vec<glam::Vec3> {
        if let Some(joint) = Self::draft_joint(cx) {
            return self.moved_corners(cx, joint.id, BuiltModel::enclosing_box);
        }
        let step = self.explode.step.as_ref();
        step.map_or_default(|step| step.corners.clone())
    }

    /// What the arrows of the open explode step without the box cover on screen, each in small
    /// boxes along its line.
    fn other_arrows(cx: &ViewCx<'_>) -> Vec<(glam::Vec2, glam::Vec2)> {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return Vec::new();
        };
        let bounds = cx.viewport.bounds();
        let line = |arrow: &ValueHandle| {
            let line = arrow.outline(arrow.value, &state.view.camera, bounds)?;
            let (from, to) = (*line.first()?, *line.last()?);
            Some((
                on_screen(&state, bounds, from)?,
                on_screen(&state, bounds, to)?,
            ))
        };
        let boxes = |(from, to): (glam::Vec2, glam::Vec2)| {
            (0u8..=ARROW_BOXES).map(move |i| {
                let at = from.lerp(to, f32::from(i) / f32::from(ARROW_BOXES));
                (at - ARROW_HALF_PX, at + ARROW_HALF_PX)
            })
        };
        let others = state.inbox.arrows.iter().skip(1);
        others.filter_map(line).flat_map(boxes).collect()
    }

    /// The box's center in the view, the value it shows and the limit a drag holds it at, while its arrow shows.
    pub(crate) fn offset_box_at(&self, cx: &ViewCx<'_>) -> Option<(glam::Vec2, f64, &'static str)> {
        let number = Self::box_number(cx)?;
        let (tip, direction, value, held) =
            self.offset_arrow(cx).or_else(|| Self::distance_arrow(cx))?;
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let bounds = cx.viewport.bounds();
        // The side is chosen for the box without the limit, so it grows away from the tip
        // rather than hopping to the other side when the drag reaches a limit.
        let units = Self::units(cx);
        let width = self.number_box(units, number, value, "").width();
        let half = workspace_kit::value_box::half(width);
        let (low, high) =
            workspace_kit::value_box::center_range(bounds, state.inbox.top_inset, width);
        let spots = workspace_kit::value_box::beside_tip(tip, direction, width, (low, high));
        let covers =
            workspace_kit::view_frame::box_covers(cx.viewport, &cx.layout, self.dialog_height);
        let moved = self
            .arrow_moves(cx)
            .into_iter()
            .filter_map(|corner| on_screen(&state, bounds, corner))
            .fold(None, |around: Option<(glam::Vec2, glam::Vec2)>, at| {
                Some(around.map_or((at, at), |(min, max)| (min.min(at), max.max(at))))
            });
        let clear = workspace_kit::view_frame::is_clear;
        let and_arrows: Vec<_> = covers
            .iter()
            .copied()
            .chain(Self::other_arrows(cx))
            .collect();
        let avoided: Vec<_> = and_arrows.iter().copied().chain(moved).collect();
        let beside = |avoided: &[_]| spots.iter().position(|&at| clear(at, half, avoided));
        let side = beside(&avoided).or_else(|| beside(&and_arrows));
        let center = side.map_or_else(
            || {
                let past = |covers: &[_]| {
                    workspace_kit::view_frame::clear_spot(spots, half, covers, low, high)
                };
                let at = past(&and_arrows);
                if clear(at, half, &and_arrows) {
                    at
                } else {
                    past(&covers)
                }
            },
            |side| {
                let width = self.number_box(units, number, value, held).width();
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
        units: Units,
        number: Number,
        value: f64,
        held: &'static str,
    ) -> icara::ValueBox<'_, Message> {
        let unit = units.suffix(number.unit());
        if self.typing_in_box(number) {
            return icara::ValueBox::typing(
                number.label(JointAxis::Z),
                BOX_FIELD,
                self.numbers.get(&number).cloned().unwrap_or_default(),
                unit,
                move |text| Message::Draft(DraftMessage::Number(number, text)),
                Message::Draft(DraftMessage::CommitBox),
                Message::Draft(DraftMessage::CancelBox),
            )
            .keyboard_on_box();
        }
        // A held drag names its limit after the unit, as the part drag's label does.
        icara::ValueBox::reading(
            number.label(JointAxis::Z),
            workspace_kit::ui::numbers::value_text(units, number.unit(), value),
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
        if Self::box_number(cx) == Some(number) {
            self.offset_box_at(cx).is_some()
        } else {
            self.has_pattern_box(cx, number)
        }
    }

    /// The box beside the tip of its arrow, while the arrow shows.
    pub(crate) fn offset_box_layer<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let units = Self::units(cx);
        let (center, value, held) = self.offset_box_at(cx)?;
        let number = Self::box_number(cx)?;
        let ready = self.focused_number.is_none() && self.typing_target(cx) == Some(number);
        let value_box = self.number_box(units, number, value, held).ready(ready);
        let width = value_box.width();
        Some(workspace_kit::value_box::placed(
            cx.viewport,
            workspace_kit::view_frame::box_covers(cx.viewport, &cx.layout, self.dialog_height),
            Vec::new(),
            center,
            width,
            value_box,
        ))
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
            self.typed_box = Self::held(&cx.read(), number).map(|held| (number, held));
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
            self.put_back(cx, Batch::Typing(number), number, &original);
            self.numbers.remove(&number);
        }
        self.typed_number = None;
    }
}

/// Where `at` shows in a view of `bounds`.
fn on_screen(
    state: &ModelingViewportState,
    bounds: iced::Rectangle,
    at: glam::Vec3,
) -> Option<glam::Vec2> {
    let at = state
        .view
        .camera
        .world_to_screen([at.x.into(), at.y.into(), at.z.into()], bounds)?;
    Some(glam::Vec2::new(at.x, at.y))
}

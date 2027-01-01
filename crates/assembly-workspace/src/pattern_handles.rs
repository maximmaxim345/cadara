//! The drag handles of the open Pattern dialog and the value boxes beside them: an arrow for the
//! spacing and knobs for the angle and the count.

use crate::boundary::Message;
use crate::dialogs::{Batch, Number};
use crate::{AssemblyWorkspace, Cx, ViewCx};
use assembly_module::build::BuiltAssembly;
use assembly_module::pattern::{InstancePattern, InstancePatternKind};
use assembly_module::tool::pattern::copied_corners;
use assembly_module::tool::ItemTool;
use modeling_module::expression::{Expression, Units};
use modeling_module::operation::sketch_pattern::PatternValue;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::pattern_handles::PartPattern;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::{HandleTarget, ValueDragged};
use nalgebra::{Point3, Vector3};
use workspace::Read;
use workspace_kit::value_box::{beside_pattern_handles, local};

/// The values with a handle, in the order the boxes take their places.
const VALUES: [PatternValue; 3] = [
    PatternValue::Spacing,
    PatternValue::Angle,
    PatternValue::Count,
];

/// The dialog's number of a dragged `value`, `None` for one only sketch patterns have.
pub const fn number_of(value: PatternValue) -> Option<Number> {
    match value {
        PatternValue::Count => Some(Number::Count),
        PatternValue::Spacing => Some(Number::Spacing),
        PatternValue::Angle => Some(Number::Angle),
        PatternValue::SecondCount | PatternValue::SecondSpacing | PatternValue::Distance => None,
    }
}

/// The value of the handle beside which `number` shows its box.
fn value_of(number: Number) -> Option<PatternValue> {
    VALUES
        .into_iter()
        .find(|value| number_of(*value) == Some(number))
}

#[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
fn drawn(v: Vector3<f64>) -> glam::Vec3 {
    glam::Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

/// Where `pattern` puts its copies in `built`: linear from the middle of what it copies, circular
/// from there too unless that lies on the axis, then from the corner farthest from it. `None`
/// without parts or an axis, and for a pattern in holes.
fn placed(pattern: &InstancePattern, built: &BuiltAssembly) -> Option<PartPattern> {
    let axis = pattern.kind.axis()?;
    let (origin, direction) = axis.line(&built.model.occurrences).ok()?;
    let corners = copied_corners(&pattern.parts, built);
    let first = *corners.first()?;
    let (low, high) = corners.iter().fold((first, first), |(low, high), corner| {
        (low.inf(corner), high.sup(corner))
    });
    let middle = nalgebra::center(&low, &high);
    match pattern.kind {
        InstancePatternKind::Linear { count, spacing, .. } => Some(PartPattern::Linear {
            at: drawn(middle.coords),
            direction: drawn(direction.into_inner()),
            spacing,
            count,
        }),
        InstancePatternKind::Circular {
            count, angle_deg, ..
        } => {
            let reach = |p: &Point3<f64>| direction.cross(&(p - origin)).norm();
            let size = (high - low).norm();
            let at = if reach(&middle) > 1e-3 * size {
                middle
            } else {
                *corners
                    .iter()
                    .max_by(|a, b| reach(a).total_cmp(&reach(b)))?
            };
            #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
            let step = pattern.kind.step_deg()? as f32;
            Some(PartPattern::Circular {
                center: drawn(origin.coords),
                axis: drawn(direction.into_inner()),
                at: drawn(at.coords),
                angle: angle_deg,
                step,
                count,
            })
        }
        InstancePatternKind::Holes { .. } => None,
    }
}

impl AssemblyWorkspace {
    /// Shows the handles of the open Pattern dialog while no field picks. A number typed as an
    /// expression has none, so a drag never replaces it.
    pub(crate) fn sync_pattern_handles(&self, cx: &ViewCx<'_>) {
        let shown = Self::draft_pattern(cx)
            .filter(|_| self.pattern_field.is_none() && cx.read_only.is_none())
            .filter(|_| Self::draft(cx).is_some_and(|d| d.draft.preview))
            .zip(self.built(cx))
            .and_then(|(pattern, built)| {
                let placed = placed(pattern, &built)?;
                let drags = |value: &PatternValue| {
                    let bound = number_of(*value).and_then(Number::bound);
                    bound.is_some_and(|n| pattern.expressions.get(n).is_none())
                };
                Some((placed, VALUES.into_iter().filter(drags).collect::<Vec<_>>()))
            });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.part_pattern != shown {
                    s.inbox.part_pattern = shown;
                }
            });
    }

    /// Takes a dragged handle's value into the draft, one draft undo step per drag.
    pub(crate) fn apply_pattern_drag(&mut self, cx: &mut Cx<'_>) {
        // The arrows of the Explode dialog report their drags the same way.
        if Self::draft_explosion(&cx.read()).is_some() {
            return;
        }
        let (dragged, dropped, live) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let dragged = s
                    .outbox
                    .take(|request| match request {
                        ViewRequest::ValueDragged(dragged) => Some(*dragged),
                        _ => None,
                    })
                    .pop();
                let dropped = s
                    .outbox
                    .withdraw(|r| matches!(r, ViewRequest::ValueDragDropped));
                (dragged, dropped, s.tools.value_drag.is_some())
            })
            .unwrap_or_default();
        if dropped {
            self.put_back_pattern_drag(cx);
            return;
        }
        if let Some(ValueDragged {
            target: HandleTarget::Pattern(value),
            value: to,
            first,
            ..
        }) = dragged
        {
            if let Some(number) = number_of(value) {
                self.drag_pattern_number(cx, number, to, first);
            }
        }
        if !live {
            self.pattern_drag = None;
        }
    }

    fn drag_pattern_number(&mut self, cx: &mut Cx<'_>, number: Number, to: f64, first: bool) {
        let read = cx.read();
        let draft = Self::draft_pattern(&read);
        if draft.is_none_or(|pattern| !pattern.kind.numbers().iter().any(|n| number == (*n).into()))
        {
            return;
        }
        let Some(built) = self.built(&read) else {
            return;
        };
        let most = Self::tool(&read).most_places(&built);
        if first || self.pattern_drag.is_none() {
            self.batch.end();
            let dialog = self.kept_pattern_dialog(&read, &built).clone();
            self.pattern_drag = Some(dialog);
        }
        let to = if number == Number::Count {
            to.min(f64::from(most.max(2)))
        } else {
            to
        };
        self.numbers.remove(&number);
        self.set_pattern_number(cx, number, to);
    }

    /// Sets `number` of the drafted pattern to the plain value `to` within the drag's undo step.
    #[allow(
        clippy::float_cmp,
        reason = "a drag over the same step hands back the held value itself"
    )]
    fn set_pattern_number(&mut self, cx: &mut Cx<'_>, number: Number, to: f64) {
        let read = cx.read();
        let held = Self::draft(&read).and_then(|d| number.get(&d.draft.item));
        let Some(bound) = number.bound().filter(|_| held != Some(to)) else {
            return;
        };
        let expression = Expression::new(to.to_string(), Units::default());
        let edits =
            Self::tool(&read).with_pattern_number(&mut self.pattern_dialog, bound, expression);
        self.edit_draft(cx, Some(Batch::Drag), edits);
    }

    /// Drops a live handle drag and puts back the number it dragged. `false` when none is live.
    pub(crate) fn cancel_pattern_drag(&mut self, cx: &mut Cx<'_>) -> bool {
        if Self::draft_explosion(&cx.read()).is_some() {
            return false;
        }
        let live = cx
            .viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::cancel_value_drag)
            .unwrap_or(false);
        if live {
            self.put_back_pattern_drag(cx);
        }
        live
    }

    fn put_back_pattern_drag(&mut self, cx: &mut Cx<'_>) {
        if let Some(dialog) = self.pattern_drag.take() {
            Self::commit_writes(cx, ItemTool::take_back(&mut self.batch, Batch::Drag));
            self.end_preview_hold(cx);
            self.pattern_dialog = Some(dialog);
        }
    }

    /// The numbers whose boxes show beside their handles, each with the center of its box in the
    /// window.
    pub(crate) fn pattern_boxes_at(&self, cx: &ViewCx<'_>) -> Vec<(Number, glam::Vec2)> {
        if Self::draft_pattern(cx).is_none() {
            return Vec::new();
        }
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return Vec::new();
        };
        let bounds = cx.viewport.bounds();
        let corner = glam::Vec2::new(bounds.x, bounds.y);
        let panels: Vec<_> =
            workspace_kit::view_frame::box_covers(cx.viewport, &cx.layout, self.dialog_height)
                .into_iter()
                .map(|(min, max)| (min - corner, max - corner))
                .collect();
        let width = |value| {
            number_of(value).map_or(icara::VALUE_BOX_WIDTH, |n| self.pattern_box(cx, n).width())
        };
        let typing = (self.typed_box.as_ref()).and_then(|(number, _)| value_of(*number));
        beside_pattern_handles(&state, local(bounds), &panels, typing, width)
            .into_iter()
            .filter_map(|(value, center)| Some((number_of(value)?, center + corner)))
            .collect()
    }

    /// The box reading `number` of the drafted pattern, or the text typed into it.
    fn pattern_box(&self, cx: &ViewCx<'_>, number: Number) -> icara::ValueBox<'_, Message> {
        let value = Self::draft(cx).and_then(|d| number.get(&d.draft.item));
        self.number_box(Self::units(cx), number, value.unwrap_or_default(), "")
            .ready(self.focused_number.is_none() && self.typing_target(cx) == Some(number))
    }

    /// Whether `number` shows a box beside its handle, which then takes typing.
    pub(crate) fn has_pattern_box(&self, cx: &ViewCx<'_>, number: Number) -> bool {
        value_of(number).is_some() && self.pattern_boxes_at(cx).iter().any(|(n, _)| *n == number)
    }

    /// The boxes beside the handles of the open Pattern dialog.
    pub(crate) fn pattern_box_layer<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let shown = self.pattern_boxes_at(cx);
        let covers =
            workspace_kit::view_frame::box_covers(cx.viewport, &cx.layout, self.dialog_height);
        let place = |number| {
            let (_, center) = *shown.iter().find(|(n, _)| *n == number)?;
            let half = workspace_kit::value_box::half(self.pattern_box(cx, number).width());
            Some((center - half, center + half))
        };
        let boxes: Vec<iced::Element<'a, Message>> = shown
            .iter()
            .map(|&(number, center)| {
                let value_box = self.pattern_box(cx, number);
                let width = value_box.width();
                let others = shown
                    .iter()
                    .filter(|(other, _)| *other != number)
                    .filter_map(|(other, _)| place(*other))
                    .collect();
                workspace_kit::value_box::placed(
                    cx.viewport,
                    covers.clone(),
                    others,
                    center,
                    width,
                    value_box,
                )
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

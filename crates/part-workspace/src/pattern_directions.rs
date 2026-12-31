//! The second direction of a linear Pattern.

use crate::params::DraftMessage;
use crate::selection::{sets_direction, PickField};
use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::number::Number;
use modeling_module::operation::pattern::{Axis, Pattern};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Step};
use modeling_module::session_data::DraftOrigin;
use modeling_module::tool::inputs::StepInput;
use modeling_module::tool::pattern::Fit;
use workspace::Read;

type Panel<'a> = iced::widget::Column<'a, Message>;

impl PartWorkspace {
    /// The numbers of a linear pattern and its second direction below its checkbox.
    pub(crate) fn linear_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        panel: Panel<'a>,
        operation: &ModelingOperation,
        second: bool,
    ) -> Panel<'a> {
        let numbers = |numbers: [Number; 2]| {
            numbers
                .into_iter()
                .fold(iced::widget::column![].spacing(4), |fields, number| {
                    fields.push(self.step_number_field(cx, operation, number))
                })
        };
        let panel = panel
            .push(numbers([Number::Count, Number::Spacing]))
            .push(icara::checkbox("Second direction", second, |on| {
                Message::Draft(DraftMessage::SetSecondDirection(on))
            }));
        if !second {
            return panel;
        }
        panel
            .push(self.flip_field(
                cx,
                PickField::SecondAxis,
                operation,
                DraftMessage::FlipSecondAxis,
            ))
            .push(numbers([Number::SecondCount, Number::SecondSpacing]))
    }

    /// Gives the drafted linear pattern a second direction that fits its features, or takes it off.
    pub(crate) fn set_second_direction(&mut self, cx: &mut Cx<'_>, on: bool) {
        let second =
            Self::draft(&cx.read())
                .filter(|_| on)
                .and_then(|draft| match &draft.item.operation {
                    ModelingOperation::Pattern(pattern) => {
                        let read = cx.read();
                        let model = Self::model_in_view(&read);
                        Self::pattern_fit(&read, &model, &Self::steps(&read))
                            .second_direction(pattern)
                    }
                    _ => None,
                });
        if on != second.is_some() {
            return;
        }
        self.dialog.batch.end();
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Pattern(Pattern::Linear { second: slot, .. }) = op {
                *slot = second;
            }
        });
        self.dialog.batch.end();
        self.axes_picked[1] = false;
        self.direction_set[1] = false;
        if !on && self.active_field == Some(PickField::SecondAxis) {
            self.deactivate_field(cx);
        }
        self.load_numbers();
    }

    /// Notes that the user picked the direction in `field` of the linear pattern `operation`. The
    /// other direction moves to another origin axis when it lies on the same line, unless the user
    /// picked it too or it lies on the model. Returns whether it moved.
    pub(crate) fn pick_direction(
        &mut self,
        cx: &ViewCx<'_>,
        field: PickField,
        operation: &mut ModelingOperation,
    ) -> bool {
        if !sets_direction(field, operation) {
            return false;
        }
        let second_picked = field == PickField::SecondAxis;
        self.axes_picked[usize::from(second_picked)] = true;
        self.direction_set[usize::from(second_picked)] = true;
        let (Some(StepInput::Pattern(picked)), ModelingOperation::Pattern(pattern)) =
            (field.input(operation), operation)
        else {
            return false;
        };
        // The other direction's distance follows until it is typed.
        let number = if second_picked {
            Number::Spacing
        } else {
            Number::SecondSpacing
        };
        let keeps_spacing = self.numbers_edited.contains(&number)
            || !Self::draft(cx).is_some_and(|draft| matches!(draft.origin, DraftOrigin::New(_)));
        let other_picked = self.axes_picked[usize::from(!second_picked)];
        let model = Self::model_in_view(cx);
        Self::pattern_fit(cx, &model, &Self::steps(cx)).part_directions(
            pattern,
            picked,
            other_picked,
            keeps_spacing,
        )
    }

    /// The origin axis a cleared direction `field` of the drafted linear pattern goes back to, one
    /// the other direction doesn't lie on. `None` for any other field.
    pub(crate) fn cleared_direction(&mut self, cx: &ViewCx<'_>, field: PickField) -> Option<Axis> {
        let operation = &Self::draft(cx)?.item.operation;
        let (Some(StepInput::Pattern(input)), ModelingOperation::Pattern(pattern)) =
            (field.input(operation), operation)
        else {
            return None;
        };
        let model = Self::model_in_view(cx);
        let axis =
            Self::pattern_fit(cx, &model, &Self::steps(cx)).cleared_direction(pattern, input)?;
        let second_cleared = field == PickField::SecondAxis;
        self.axes_picked[usize::from(second_cleared)] = false;
        self.direction_set[usize::from(second_cleared)] = false;
        Some(axis)
    }

    /// Fits `operation` to what was picked first. A linear pattern keeps each direction the user
    /// picked or flipped and spaces its copies along it.
    pub(crate) fn fit_directions(
        &self,
        cx: &ViewCx<'_>,
        built: &BuiltModel,
        operation: &mut ModelingOperation,
    ) {
        if let ModelingOperation::Pattern(pattern) = operation {
            let model = Self::model_in_view(cx);
            Self::pattern_fit(cx, &model, &Self::steps(cx))
                .size_directions(pattern, self.direction_set);
        } else {
            Self::size_to_first_pick(cx, built, operation);
        }
    }

    /// What the directions and distances of a drafted pattern are fitted to, `model` the one in view.
    pub(crate) fn pattern_fit<'a>(
        cx: &ViewCx<'_>,
        model: &'a BuiltModel,
        steps: &'a [Step],
    ) -> Fit<'a> {
        Fit {
            model,
            steps,
            rounding: Self::rounding(cx),
        }
    }
}

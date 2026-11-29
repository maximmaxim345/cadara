//! The dialogs of an open draft: Insert and Move with the placement fields,
//! and Joint with its snaps, motion and axis.

use crate::assembly::boundary::{DraftMessage, Message};
use crate::assembly::joints::SnapField;
use crate::assembly::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;

use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind};
use assembly_module::number::Numbered;
use assembly_module::session::{DraftItem, DraftOrigin};
use modeling_module::expression::{Expression, ExpressionError, Parameter, Units};
use modeling_module::number::Unit;

pub use assembly_module::number::{axis_index, Number};

/// What one draft undo step groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Batch {
    Typing(Number),
    /// One drag of the manipulator.
    Drag,
}

/// Assembly values are plain millimeters and degrees.
pub const UNITS: Units = Units {
    length: modeling_module::expression::LengthUnit::Millimeter,
    angle: modeling_module::expression::AngleUnit::Degree,
};

/// The numbers the dialog of `item` shows.
pub const fn numbers_of(item: &DraftItem) -> &'static [Number] {
    match item {
        DraftItem::Instance(_) => &Number::PLACEMENT,
        DraftItem::Joint(_) => &Number::JOINT,
    }
}

pub fn number_value(item: &DraftItem, number: Number) -> Option<f64> {
    match item {
        DraftItem::Instance(instance) => instance.value(number),
        DraftItem::Joint(joint) => joint.value(number),
    }
}

pub fn number_expression(item: &DraftItem, number: Number) -> Option<&Expression> {
    match item {
        DraftItem::Instance(instance) => instance.expressions.get(number),
        DraftItem::Joint(joint) => joint.expressions.get(number),
    }
}

/// The edits typing `number` of `item` as `expression`, then storing `value` in it.
pub fn number_edits(
    item: &DraftItem,
    number: Number,
    value: Option<f64>,
    expression: Option<Expression>,
) -> Vec<AssemblyTransaction> {
    let set_value = value.map(|value| match item {
        DraftItem::Instance(instance) => {
            let mut moved = instance.clone();
            moved.set_value(number, value);
            AssemblyTransaction::EditInstance {
                id: instance.id,
                change: InstanceChange::SetPlacement(moved.placement),
            }
        }
        DraftItem::Joint(joint) => {
            let mut moved = joint.clone();
            moved.set_value(number, value);
            edit_joint(
                joint,
                if number == Number::Angle {
                    JointChange::SetAngle(moved.angle_deg)
                } else {
                    JointChange::SetOffset(moved.offset)
                },
            )
        }
    });
    let set_expression = match item {
        DraftItem::Instance(instance) => AssemblyTransaction::EditInstance {
            id: instance.id,
            change: InstanceChange::SetExpression(number, expression),
        },
        DraftItem::Joint(joint) => {
            edit_joint(joint, JointChange::SetExpression(number, expression))
        }
    };
    std::iter::once(set_expression).chain(set_value).collect()
}

pub const fn edit_joint(joint: &Joint, change: JointChange) -> AssemblyTransaction {
    AssemblyTransaction::EditJoint {
        id: joint.id,
        change,
    }
}

/// The value `text` stands for in `number`, in mm or degrees, reading `parameters`.
pub fn evaluate(number: Number, text: &str, parameters: &[Parameter]) -> Result<f64, String> {
    Expression::new(text, UNITS)
        .evaluate(number.unit(), parameters)
        .map_err(|e| match e {
            ExpressionError::Invalid if number.unit() == Unit::Degree => {
                "Enter an angle, like 30.".to_string()
            }
            ExpressionError::Invalid => "Enter a length, like 5 or 5 mm.".to_string(),
            e => e.to_string(),
        })
}

/// The color of axis `index` of a triad, as the viewport draws the axes.
pub const fn axis_color(index: usize) -> iced::Color {
    let [r, g, b, _] = modeling_workspace::viewport::AXIS_COLORS[index];
    iced::Color::from_rgb(r, g, b)
}

impl AssemblyWorkspace {
    /// The text a number field shows: what was typed, else the draft's expression or value.
    pub(crate) fn number_text(&self, cx: &ViewCx<'_>, number: Number) -> String {
        self.numbers.get(&number).cloned().unwrap_or_else(|| {
            Self::draft(cx).map_or_default(|d| {
                number_expression(&d.item, number).map_or_else(
                    || {
                        number_value(&d.item, number).map_or_default(|v| {
                            crate::ui::numbers::value_text(UNITS, number.unit(), v)
                        })
                    },
                    |e| e.text.clone(),
                )
            })
        })
    }

    pub(crate) fn has_invalid_number(&self, cx: &ViewCx<'_>) -> bool {
        let Some(draft) = Self::draft(cx) else {
            return false;
        };
        let parameters = Self::assembly(cx).parameters();
        numbers_of(&draft.item).iter().any(|n| {
            self.numbers
                .get(n)
                .is_some_and(|text| evaluate(*n, text, parameters).is_err())
        })
    }

    /// Types `text` into `number`, editing the draft when it reads as a value.
    pub(crate) fn type_number(&mut self, cx: &mut Cx<'_>, number: Number, text: String) {
        self.params.typing = Some(number);
        let value = evaluate(number, &text, Self::assembly(&cx.read()).parameters()).ok();
        let typed = Expression::new(text.trim(), UNITS);
        self.numbers.insert(number, text);
        let (Some(value), Some(item)) = (value, Self::draft(&cx.read()).map(|d| d.item.clone()))
        else {
            return;
        };
        let expression = (!typed.is_plain()).then_some(typed);
        if number_value(&item, number) == Some(value)
            && number_expression(&item, number) == expression.as_ref()
        {
            return;
        }
        let edits = number_edits(&item, number, Some(value), expression);
        self.edit_draft(cx, Some(Batch::Typing(number)), edits);
    }

    fn number_field<'a>(&'a self, cx: &ViewCx<'a>, number: Number) -> iced::Element<'a, Message> {
        let text = self.number_text(cx, number);
        let parameters = Self::assembly(cx).parameters();
        let evaluated = evaluate(number, &text, parameters);
        let is_expression = !Expression::new(text.trim(), UNITS).is_plain();
        let note = match &evaluated {
            Ok(value) if is_expression => Some(format!(
                "= {} {}",
                crate::ui::numbers::value_text(UNITS, number.unit(), *value),
                UNITS.suffix(number.unit())
            )),
            _ => None,
        };
        let error = (is_expression || self.numbers.contains_key(&number))
            .then(|| evaluated.err())
            .flatten();
        let suggestions = if self.params.typing == Some(number) {
            crate::parameters::suggestions(parameters, &text, true)
        } else {
            vec![]
        };
        let input = icara::value_field(number.label(), text, UNITS.suffix(number.unit()))
            .on_input(move |text| Message::Draft(DraftMessage::Number(number, text)))
            .on_focus(Message::Draft(DraftMessage::Focus(number)))
            .on_submit(Message::Draft(DraftMessage::Accept))
            .error(error)
            .note(note);
        iced::widget::column![input]
            .push(crate::parameters::suggestion_list(suggestions, move |s| {
                Message::Draft(DraftMessage::Suggest(number, s))
            }))
            .spacing(2)
            .into()
    }

    /// The open draft's dialog.
    pub(crate) fn draft_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<icara::Dialog<'a, Message>> {
        use iced::widget::{column, container, text};
        let draft = Self::draft(cx)?;
        let new = matches!(draft.origin, DraftOrigin::New);
        let (title, body) = match &draft.item {
            DraftItem::Instance(instance) => {
                let name = Self::instance_name(cx, instance.id);
                let title = if new {
                    format!("Insert {name}")
                } else {
                    format!("Move {name}")
                };
                (title, self.placement_fields(cx, instance, new))
            }
            DraftItem::Joint(joint) => (joint.name.clone(), self.joint_fields(cx, joint)),
        };
        let blocker = self.accept_blocker(cx);
        // An always present wrapper keeps the fields' widget state when the reason clears.
        let reason = container(blocker.clone().filter(|r| !r.is_empty()).map(|reason| {
            text(reason)
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DISABLED_INK)
        }));
        let footer = icara::dialog_footer(
            ("Cancel", Some(Message::Draft(DraftMessage::Cancel))),
            (
                "Accept",
                blocker
                    .is_none()
                    .then_some(Message::Draft(DraftMessage::Accept)),
            ),
        );
        Some(
            icara::Dialog::new(title, column![self.status(cx), body, reason].spacing(8))
                .footer(footer),
        )
    }

    /// The errors of the drafted item and the draft's notice.
    fn status(&self, cx: &ViewCx<'_>) -> iced::Element<'static, Message> {
        let mut lines = Vec::new();
        if let (Some(draft), Some(built)) = (Self::draft(cx), self.built(cx)) {
            let id = draft.item.id();
            for (_, error) in built.instance_errors.iter().filter(|(i, _)| *i == id) {
                lines.push(icara::StatusLine::error(error.to_string()));
            }
            for (_, error) in built.joint_errors.iter().filter(|(j, _)| *j == id) {
                lines.push(icara::StatusLine::error(error.to_string()));
            }
            for (_, error) in built.input_errors.iter().filter(|(i, _)| *i == id) {
                lines.push(icara::StatusLine::error(error.to_string()));
            }
        }
        if let Some(notice) = Self::session(cx)
            .draft_notice
            .clone()
            .filter(|_| Self::draft(cx).is_some())
        {
            lines.push(icara::StatusLine::warning(notice));
        }
        icara::status_block(lines)
    }

    fn placement_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        instance: &assembly_module::assembly::Instance,
        new: bool,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row, text};
        let small = |line: String| {
            text(line)
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DISABLED_INK)
        };
        let mut fields = column![].spacing(4);
        if new && instance.grounded {
            fields = fields.push(small(format!(
                "{} is grounded, it won't move.",
                Self::instance_name(cx, instance.id)
            )));
        }
        fields = fields.push(
            text(format!("From {}", Self::source_name(cx, instance.source)))
                .size(icara::theme::TEXT_SMALL),
        );
        for number in Number::PLACEMENT {
            fields = fields.push(self.number_field(cx, number));
        }
        fields
            .push(row![icara::segment_button(
                "Grounded",
                instance.grounded,
                Some(Message::Draft(DraftMessage::ToggleGrounded))
            )])
            .into()
    }

    fn joint_fields<'a>(&'a self, cx: &ViewCx<'a>, joint: &Joint) -> iced::Element<'a, Message> {
        use iced::widget::{column, row, text};
        let mut fields = column![].spacing(6);
        if !cx.shared.joint_intro_dismissed {
            fields = fields.push(
                row![
                    text("A joint snaps two parts together and sets how they can move.")
                        .size(icara::theme::TEXT_SMALL)
                        .width(iced::Length::Fill),
                    icara::icon_pill_button(icara::Icon::Close, Some(Message::DismissJointIntro)),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center),
            );
        }
        if let Some(field) = self.field {
            fields = fields.push(icara::prompt_line(field.prompt(), false));
        }
        for field in [SnapField::First, SnapField::Second] {
            fields = fields.push(
                icara::selection_field(
                    field.label(),
                    self.snap_summary(cx, joint, field),
                    "Pick a face, edge or circle",
                )
                .active(self.field == Some(field))
                .on_activate(Message::Draft(DraftMessage::Activate(field)))
                .on_clear(Message::Draft(DraftMessage::Clear(field))),
            );
            if let Some(face) = Self::snap_face_name(cx, joint, field) {
                fields = fields.push(
                    row![
                        text(format!("On {face}"))
                            .size(icara::theme::TEXT_SMALL)
                            .color(icara::theme::DISABLED_INK)
                            .width(iced::Length::Fill),
                        icara::link_button(
                            "Use the other face",
                            Some(Message::Draft(DraftMessage::OtherFace(field)))
                        ),
                    ]
                    .align_y(iced::Alignment::Center),
                );
            }
        }
        let kind = |label, kind| {
            icara::segment_button(
                label,
                joint.kind == kind,
                Some(Message::Draft(DraftMessage::SetKind(kind))),
            )
        };
        fields = fields.push(icara::caption(
            "Motion",
            row![
                kind("Rigid", JointKind::Rigid),
                kind("Revolute", JointKind::Revolute),
                kind("Slider", JointKind::Slider),
                kind("Cylindrical", JointKind::Cylindrical),
            ],
        ));
        let axis = |label, axis: JointAxis| {
            icara::colored_segment_button(
                label,
                axis_color(axis_index(axis)),
                joint.axis == axis,
                Some(Message::Draft(DraftMessage::SetAxis(axis))),
            )
        };
        fields = fields.push(icara::caption(
            "Axis",
            row![
                axis("X", JointAxis::X),
                axis("Y", JointAxis::Y),
                axis("Z", JointAxis::Z)
            ],
        ));
        fields = fields
            .push(self.number_field(cx, Number::Offset))
            .push(self.number_field(cx, Number::Angle));
        fields
            .push(row![icara::segment_button(
                "Flip",
                joint.flip,
                Some(Message::Draft(DraftMessage::ToggleFlip))
            )])
            .into()
    }
}

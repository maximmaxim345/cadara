//! The dialogs of an open draft: Insert and Move with the placement fields,
//! Joint with its snaps, motion and axis, and the numbers of a Motion link.

use crate::boundary::{turned_about, DraftMessage, Message};
use crate::joints::SnapField;
use crate::links::link_prompt;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;
use workspace_kit::ui::numbers::value_text;
use workspace_kit::units::with_unit;

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits};
use assembly_module::session::{DraftItem, DraftOrigin};
use assembly_module::swing::{Swing, MOST_TILT};
use modeling_module::expression::{Expression, ExpressionError, Parameter, Units};
use modeling_module::number::Unit;
use modeling_module::placement::Placement;
use nalgebra::Vector3;

/// A number field of the open dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Number {
    /// Shift of the placement along a world axis.
    Position(usize),
    /// Turn of the placement about a world axis.
    Rotation(usize),
    /// Shift along the joint axis.
    Offset,
    /// Turn about the joint axis.
    Angle,
    MinAngle,
    MaxAngle,
    MinOffset,
    MaxOffset,
    /// How far a Ball joint tilts its part off the joint axis.
    Tilt,
    /// Which way about the joint axis a Ball joint tilts its part.
    Direction,
    MaxTilt,
    /// Shift of a Planar joint along one of the two axes across the joint axis.
    Across(usize),
    MinAcross(usize),
    MaxAcross(usize),
    /// How far a joint of a motion link turns while the other one moves its own.
    PerAngle(SnapField),
    /// How far a joint of a motion link slides while the other one moves its own.
    PerOffset(SnapField),
}

/// What one draft undo step groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Batch {
    Typing(Number),
    /// Typing into the field of a parameter, by its id.
    Override(uuid::Uuid),
    /// Typing a number of a flexible instance's joint, by the joint's place in the dialog.
    Position(usize, Number),
    /// One drag of the manipulator.
    Drag,
}

/// How far off, in degrees and millimeters, a joint still counts as standing at its value.
pub const FOLLOWED: f64 = 1e-6;

/// The joint limits in dialog order.
pub const LIMITS: [Number; 9] = [
    Number::MaxTilt,
    Number::MinAngle,
    Number::MaxAngle,
    Number::MinOffset,
    Number::MaxOffset,
    Number::MinAcross(0),
    Number::MaxAcross(0),
    Number::MinAcross(1),
    Number::MaxAcross(1),
];

const PLACEMENT: [Number; 6] = [
    Number::Position(0),
    Number::Position(1),
    Number::Position(2),
    Number::Rotation(0),
    Number::Rotation(1),
    Number::Rotation(2),
];

impl Number {
    /// How far the joint in `field` of a motion link moves by its angle or offset, `number`.
    pub const fn per(field: SnapField, number: assembly_module::number::Number) -> Self {
        match number {
            assembly_module::number::Number::Offset => Self::PerOffset(field),
            _ => Self::PerAngle(field),
        }
    }

    /// What the number is called in the dialog of a joint about `axis`, which names the shifts across it.
    pub const fn label(self, axis: JointAxis) -> &'static str {
        match self {
            Self::Position(0) => "X",
            Self::Position(1) => "Y",
            Self::Position(_) => "Z",
            Self::Rotation(0) => "Rotate X",
            Self::Rotation(1) => "Rotate Y",
            Self::Rotation(_) => "Rotate Z",
            Self::Offset => "Offset",
            Self::Angle => "Angle",
            Self::Tilt => "Tilt",
            Self::Direction => "Direction",
            Self::MaxTilt => "Maximum tilt",
            Self::MinAngle => "Minimum angle",
            Self::MaxAngle => "Maximum angle",
            Self::MinOffset => "Minimum offset",
            Self::MaxOffset => "Maximum offset",
            Self::Across(i) => assembly_module::number::Number::Across(i).label(axis),
            Self::MinAcross(i) => match axis.across()[i] {
                JointAxis::X => "Minimum X offset",
                JointAxis::Y => "Minimum Y offset",
                JointAxis::Z => "Minimum Z offset",
            },
            Self::MaxAcross(i) => match axis.across()[i] {
                JointAxis::X => "Maximum X offset",
                JointAxis::Y => "Maximum Y offset",
                JointAxis::Z => "Maximum Z offset",
            },
            Self::PerAngle(SnapField::First) => "Joint 1 turns",
            Self::PerAngle(SnapField::Second) => "Joint 2 turns",
            Self::PerOffset(SnapField::First) => "Joint 1 slides",
            Self::PerOffset(SnapField::Second) => "Joint 2 slides",
        }
    }

    pub(crate) const fn unit(self) -> Unit {
        match self {
            Self::Position(_)
            | Self::Offset
            | Self::MinOffset
            | Self::MaxOffset
            | Self::Across(_)
            | Self::MinAcross(_)
            | Self::MaxAcross(_)
            | Self::PerOffset(_) => Unit::Millimeter,
            Self::Rotation(_)
            | Self::Angle
            | Self::MinAngle
            | Self::MaxAngle
            | Self::Tilt
            | Self::Direction
            | Self::MaxTilt
            | Self::PerAngle(_) => Unit::Degree,
        }
    }

    /// The numbers the dialog of `item` shows.
    pub fn of(item: &DraftItem) -> Vec<Self> {
        match item {
            DraftItem::Instance(_) => PLACEMENT.to_vec(),
            DraftItem::Joint(joint) => Self::of_motion(joint.kind)
                .iter()
                .copied()
                .chain(
                    LIMITS
                        .into_iter()
                        .filter(|n| n.limits(joint.kind) && n.get(item).is_some()),
                )
                .collect(),
            DraftItem::MotionLink(link) => [SnapField::First, SnapField::Second]
                .into_iter()
                .filter_map(|field| {
                    let side = link.motion.sides[field.index()]?;
                    Some(Self::per(field, side.number))
                })
                .collect(),
        }
    }

    /// The numbers beside the limits in the dialog of a joint with the motion `kind`.
    const fn of_motion(kind: JointKind) -> &'static [Self] {
        if kind.slides_across() {
            &[Self::Offset, Self::Across(0), Self::Across(1), Self::Angle]
        } else if kind.swings() {
            &[Self::Offset, Self::Tilt, Self::Direction, Self::Angle]
        } else {
            &[Self::Offset, Self::Angle]
        }
    }

    /// Whether this is a limit the motion `kind` has.
    pub const fn limits(self, kind: JointKind) -> bool {
        match self {
            Self::MinAngle | Self::MaxAngle => kind.turns(),
            Self::MinOffset | Self::MaxOffset => kind.slides(),
            Self::MinAcross(_) | Self::MaxAcross(_) => kind.slides_across(),
            Self::MaxTilt => kind.swings(),
            _ => false,
        }
    }

    /// The bound of `limits` this limit sets, `None` for other numbers.
    pub const fn limit(self, limits: &mut JointLimits) -> Option<&mut Option<f64>> {
        Some(match self {
            Self::MinAngle => &mut limits.angle.min,
            Self::MaxAngle => &mut limits.angle.max,
            Self::MinOffset => &mut limits.offset.min,
            Self::MaxOffset => &mut limits.offset.max,
            Self::MinAcross(i) => &mut limits.across[i].min,
            Self::MaxAcross(i) => &mut limits.across[i].max,
            Self::MaxTilt => &mut limits.tilt,
            _ => return None,
        })
    }

    /// The number of the stored item this field types, which takes an expression, `None` for a limit
    /// or a number of a motion link.
    pub const fn bound(self) -> Option<assembly_module::number::Number> {
        use assembly_module::number::Number as Bound;
        Some(match self {
            Self::Position(i) => Bound::Position(i),
            Self::Rotation(i) => Bound::Rotation(i),
            Self::Offset => Bound::Offset,
            Self::Angle => Bound::Angle,
            Self::Across(i) => Bound::Across(i),
            Self::Tilt => Bound::Tilt,
            Self::Direction => Bound::Direction,
            Self::MinAngle
            | Self::MaxAngle
            | Self::MinOffset
            | Self::MaxOffset
            | Self::MinAcross(_)
            | Self::MaxAcross(_)
            | Self::MaxTilt
            | Self::PerAngle(_)
            | Self::PerOffset(_) => return None,
        })
    }

    /// The expression `item` holds for this number.
    pub fn expression(self, item: &DraftItem) -> Option<&Expression> {
        let bound = self.bound()?;
        match item {
            DraftItem::Instance(instance) => instance.expressions.get(bound),
            DraftItem::Joint(joint) => joint.expressions.get(bound),
            DraftItem::MotionLink(_) => None,
        }
    }

    /// The joint value this limit holds.
    pub const fn limited(self) -> Self {
        match self {
            Self::MinOffset | Self::MaxOffset => Self::Offset,
            Self::MinAcross(i) | Self::MaxAcross(i) => Self::Across(i),
            Self::MaxTilt => Self::Tilt,
            _ => Self::Angle,
        }
    }

    /// Why `value` can't be this number of `joint`: it would pass the opposite limit or is no tilt.
    fn order_error(self, joint: &Joint, value: f64, units: Units) -> Option<String> {
        if matches!(self, Self::Tilt | Self::MaxTilt) && !(0.0..=MOST_TILT).contains(&value) {
            let [least, most] = [0.0, MOST_TILT].map(|tilt| with_unit(units, self.unit(), tilt));
            return Some(format!("Enter an angle from {least} to {most}."));
        }
        let limits = joint.limits;
        let (opposite, minimum) = match self {
            Self::MinAngle => (limits.angle.max, true),
            Self::MaxAngle => (limits.angle.min, false),
            Self::MinOffset => (limits.offset.max, true),
            Self::MaxOffset => (limits.offset.min, false),
            Self::MinAcross(i) => (limits.across[i].max, true),
            Self::MaxAcross(i) => (limits.across[i].min, false),
            _ => return None,
        };
        let opposite = opposite?;
        let shown = with_unit(units, self.unit(), opposite);
        if minimum && value > opposite {
            Some(format!("Enter at most the maximum, {shown}."))
        } else if !minimum && value < opposite {
            Some(format!("Enter at least the minimum, {shown}."))
        } else {
            None
        }
    }

    pub const fn get(self, item: &DraftItem) -> Option<f64> {
        match (self, item) {
            (Self::Position(i), DraftItem::Instance(instance)) => {
                Some(instance.placement.translation[i])
            }
            (Self::Rotation(i), DraftItem::Instance(instance)) => {
                Some(instance.placement.rotation_deg[i])
            }
            (Self::Offset, DraftItem::Joint(joint)) => Some(joint.offset[axis_index(joint.axis)]),
            (Self::Angle, DraftItem::Joint(joint)) => Some(joint.angle_deg),
            (Self::MinAngle, DraftItem::Joint(joint)) => joint.limits.angle.min,
            (Self::MaxAngle, DraftItem::Joint(joint)) => joint.limits.angle.max,
            (Self::MinOffset, DraftItem::Joint(joint)) => joint.limits.offset.min,
            (Self::MaxOffset, DraftItem::Joint(joint)) => joint.limits.offset.max,
            (Self::Across(i), DraftItem::Joint(joint)) => {
                Some(joint.offset[axis_index(joint.axis.across()[i])])
            }
            (Self::Tilt, DraftItem::Joint(joint)) => Some(joint.swing.tilt_deg),
            (Self::Direction, DraftItem::Joint(joint)) => Some(joint.swing.direction_deg),
            (Self::MaxTilt, DraftItem::Joint(joint)) => joint.limits.tilt,
            (Self::MinAcross(i), DraftItem::Joint(joint)) => joint.limits.across[i].min,
            (Self::MaxAcross(i), DraftItem::Joint(joint)) => joint.limits.across[i].max,
            (Self::PerAngle(field) | Self::PerOffset(field), DraftItem::MotionLink(link)) => {
                match link.motion.sides[field.index()] {
                    Some(side) => Some(side.per),
                    None => None,
                }
            }
            _ => None,
        }
    }

    /// The draft edits setting this number of `item` to `value`, turning an instance about `middle` in its own coordinates.
    fn edit(self, item: &DraftItem, value: f64, middle: Vector3<f64>) -> Vec<AssemblyTransaction> {
        match (self, item) {
            (Self::Position(i) | Self::Rotation(i), DraftItem::Instance(instance)) => {
                let mut placement = instance.placement;
                if matches!(self, Self::Position(_)) {
                    placement.translation[i] = value;
                } else {
                    placement.rotation_deg[i] = value;
                    placement = turned_about(middle, &instance.placement, placement);
                }
                edit_placement(instance, placement)
            }
            (Self::Offset, DraftItem::Joint(joint)) => {
                let mut offset = joint.offset;
                offset[axis_index(joint.axis)] = value;
                edit_joint_unbinding(joint, vec![JointChange::SetOffset(offset)])
            }
            (Self::Across(i), DraftItem::Joint(joint)) => {
                let mut offset = joint.offset;
                offset[axis_index(joint.axis.across()[i])] = value;
                edit_joint_unbinding(joint, vec![JointChange::SetOffset(offset)])
            }
            (Self::Angle, DraftItem::Joint(joint)) => {
                edit_joint_unbinding(joint, vec![JointChange::SetAngle(value)])
            }
            (Self::Tilt, DraftItem::Joint(joint)) => {
                let swing = Swing {
                    tilt_deg: value,
                    ..joint.swing
                };
                edit_joint_unbinding(joint, vec![JointChange::SetSwing(swing)])
            }
            (Self::Direction, DraftItem::Joint(joint)) => {
                let swing = Swing {
                    direction_deg: value,
                    ..joint.swing
                };
                edit_joint_unbinding(joint, vec![JointChange::SetSwing(swing)])
            }
            (_, DraftItem::Joint(joint)) => {
                let mut limits = joint.limits;
                let Some(bound) = self.limit(&mut limits) else {
                    return Vec::new();
                };
                *bound = Some(value);
                vec![edit_joint(joint, JointChange::SetLimits(limits))]
            }
            _ => Vec::new(),
        }
    }

    /// The draft edit typing this number of `item` as `expression`, `None` for a plain value.
    fn set_expression(
        self,
        item: &DraftItem,
        expression: Option<Expression>,
    ) -> Option<AssemblyTransaction> {
        let bound = self.bound()?;
        Some(match item {
            DraftItem::Instance(instance) => AssemblyTransaction::EditInstance {
                id: instance.id,
                change: InstanceChange::SetExpression(bound, expression),
            },
            DraftItem::Joint(joint) => {
                edit_joint(joint, JointChange::SetExpression(bound, expression))
            }
            DraftItem::MotionLink(_) => return None,
        })
    }
}

/// The id of `number`'s dialog field.
fn field_id(number: Number) -> iced::widget::Id {
    iced::widget::Id::from(format!("assembly-number-{number:?}"))
}

pub use assembly_module::number::axis_index;
pub use assembly_module::tool::joint::edit_joint;

/// The edits moving `instance` to `placement`, each number with an expression it moves storing its new value in place of the expression.
pub fn edit_placement(instance: &Instance, placement: Placement) -> Vec<AssemblyTransaction> {
    instance
        .moved_to(placement)
        .into_iter()
        .map(|change| AssemblyTransaction::EditInstance {
            id: instance.id,
            change,
        })
        .collect()
}

/// The edits making `changes` to `joint`, each number with an expression they move storing its new value in place of the expression.
pub fn edit_joint_unbinding(joint: &Joint, changes: Vec<JointChange>) -> Vec<AssemblyTransaction> {
    joint
        .unbinding(changes)
        .into_iter()
        .map(|change| edit_joint(joint, change))
        .collect()
}

/// The value `text` typed in `units` stands for in `number`, in mm or degrees, reading `parameters`.
pub fn evaluate(
    units: Units,
    number: Number,
    text: &str,
    parameters: &[Parameter],
) -> Result<f64, String> {
    Expression::new(text, units)
        .evaluate(number.unit(), parameters)
        .map_err(|e| match e {
            ExpressionError::Invalid if number.unit() == Unit::Degree => {
                "Enter an angle, like 30.".to_string()
            }
            ExpressionError::Invalid => "Enter a length, like 5 or 5 mm.".to_string(),
            e => e.to_string(),
        })
}

/// The value `text` stands for in `number` of `item` in `assembly`, refused when it would pass the opposite limit or is no tilt.
/// Only numbers that take an expression read the parameters.
pub fn value(
    assembly: &Assembly,
    item: &DraftItem,
    number: Number,
    text: &str,
) -> Result<f64, String> {
    // A field shows its value rounded, so the shown text stands for the value itself.
    let value = match shown_value(assembly, item, number, text) {
        Some(shown) => shown,
        None if number.bound().is_some() => {
            evaluate(assembly.units(), number, text, assembly.parameters())?
        }
        None => evaluate(assembly.units(), number, text, &[])?,
    };
    accepted(assembly.units(), item, number, value)
}

/// The value of `number` in `item` without a formula, when its field shows it as `text`.
fn shown_value(assembly: &Assembly, item: &DraftItem, number: Number, text: &str) -> Option<f64> {
    let held = Held::of(item, number)?;
    held.value()
        .filter(|_| held.text(assembly, number) == text.trim())
}

/// `value` for `number` of `item`, refused when it would pass the opposite limit or is no tilt.
fn accepted(units: Units, item: &DraftItem, number: Number, value: f64) -> Result<f64, String> {
    match item {
        DraftItem::Joint(joint) => number
            .order_error(joint, value, units)
            .map_or(Ok(value), Err),
        DraftItem::MotionLink(_) if value <= 0.0 => Err("Enter a value above 0.".into()),
        DraftItem::Instance(_) | DraftItem::MotionLink(_) => Ok(value),
    }
}

/// What an item holds for a number.
#[derive(Debug, Clone, PartialEq)]
pub enum Held {
    Value(f64),
    Formula(Expression),
}

impl Held {
    fn of(item: &DraftItem, number: Number) -> Option<Self> {
        let formula = number.expression(item).cloned().map(Self::Formula);
        formula.or_else(|| number.get(item).map(Self::Value))
    }

    const fn value(&self) -> Option<f64> {
        match self {
            Self::Value(value) => Some(*value),
            Self::Formula(_) => None,
        }
    }

    /// The text its field shows for it, a value rounded.
    fn text(&self, assembly: &Assembly, number: Number) -> String {
        let units = assembly.units();
        match self {
            Self::Value(value) => value_text(units, number.unit(), *value),
            Self::Formula(formula) => formula_text(assembly, units, number, formula),
        }
    }
}

/// The text of the stored `expression` of `number` in a field in `units`, meaning the same typed there.
fn formula_text(
    assembly: &Assembly,
    units: Units,
    number: Number,
    expression: &Expression,
) -> String {
    expression.text_in(units, Some(number.unit()), assembly.parameters())
}

/// Whether `number` of `item` holds the value `typed`, or the formula `expression` as its field shows it.
fn holds(
    assembly: &Assembly,
    item: &DraftItem,
    number: Number,
    typed: f64,
    expression: Option<&Expression>,
) -> bool {
    match (number.expression(item), expression) {
        (Some(stored), Some(typed)) => {
            stored == typed || formula_text(assembly, typed.units, number, stored) == typed.text
        }
        (None, None) => number.get(item) == Some(typed),
        _ => false,
    }
}

/// The expression `text` stores, `None` for a plain number.
fn typed_expression(units: Units, text: &str) -> Option<Expression> {
    Some(Expression::new(text.trim(), units)).filter(|e| !e.is_plain())
}

/// The color of axis `index` of a triad, as the viewport draws the axes.
pub const fn axis_color(index: usize) -> iced::Color {
    let [r, g, b, _] = modeling_workspace::viewport::AXIS_COLORS[index];
    iced::Color::from_rgb(r, g, b)
}

impl AssemblyWorkspace {
    /// The text a number field shows: what was typed, else the draft's expression or value.
    pub(crate) fn number_text(&self, cx: &ViewCx<'_>, number: Number) -> String {
        self.numbers
            .get(&number)
            .cloned()
            .unwrap_or_else(|| Self::held_text(cx, number))
    }

    /// The text of what the draft holds for `number`, its expression or its value.
    fn held_text(cx: &ViewCx<'_>, number: Number) -> String {
        Self::held(cx, number).map_or_default(|held| held.text(Self::assembly(cx), number))
    }

    /// What the draft holds for `number`.
    pub(crate) fn held(cx: &ViewCx<'_>, number: Number) -> Option<Held> {
        Held::of(&Self::draft(cx)?.draft.item, number)
    }

    /// Writes the old units out in the texts being typed once the assembly's changed, here, in another tab or by Undo.
    pub(crate) fn follow_units(&mut self, cx: &ViewCx<'_>) {
        let assembly = Self::assembly(cx);
        let units = assembly.units();
        let Some(before) = self.typed_in.replace(units).filter(|b| *b != units) else {
            return;
        };
        // A field still showing what is stored keeps following it.
        if let Some(item) = Self::draft(cx).map(|d| &d.draft.item) {
            self.numbers.retain(|number, text| {
                let shown = match Held::of(item, *number) {
                    Some(Held::Value(value)) => value_text(before, number.unit(), value),
                    Some(Held::Formula(formula)) => {
                        formula_text(assembly, before, *number, &formula)
                    }
                    None => return true,
                };
                shown != text.trim()
            });
        }
        let retyped = |number: Number, text: &str| {
            formula_text(
                assembly,
                units,
                number,
                &Expression::new(text.trim(), before),
            )
        };
        for (number, text) in &mut self.numbers {
            *text = retyped(*number, text);
        }
        if self.offset_box.is_some() {
            let shown = Self::held_text(cx, Number::Offset);
            self.numbers.entry(Number::Offset).or_insert(shown);
        }
        for (position, text) in &mut self.typed_positions {
            *text = retyped(crate::positions::field(position.number), text);
        }
        self.follow_override_units(cx, before);
        self.analysis.sync_section_offset(units);
        if self.params.edit.is_some() {
            let reads = self.parameter_reads(cx);
            if let Some(edit) = &mut self.params.edit {
                workspace_kit::units::follow_edit(edit, before, &reads);
            }
        }
    }

    pub(crate) fn has_invalid_number(&self, cx: &ViewCx<'_>) -> bool {
        let Some(draft) = Self::draft(cx) else {
            return false;
        };
        let assembly = Self::assembly(cx);
        Number::of(&draft.draft.item).iter().any(|n| {
            self.numbers
                .get(n)
                .is_some_and(|text| value(assembly, &draft.draft.item, *n, text).is_err())
        })
    }

    /// Types `text` into `number`, editing the draft when it reads as a value, a limit holding the values from before its typing.
    pub(crate) fn type_number(&mut self, cx: &mut Cx<'_>, number: Number, text: String) {
        self.params.typing = Some(number);
        self.type_number_in(cx, Batch::Typing(number), number, text);
    }

    /// [`Self::type_number`] as part of the undo step `batch`.
    fn type_number_in(&mut self, cx: &mut Cx<'_>, batch: Batch, number: Number, text: String) {
        let Some(item) = Self::draft(&cx.read()).map(|d| d.draft.item.clone()) else {
            return;
        };
        let original = self.typed_from.clone().filter(|held| {
            self.typed_number == Some(number)
                && held.value().is_some()
                && held.text(Self::assembly(&cx.read()), number) == text.trim()
        });
        if let Some(original) = original {
            self.put_back(cx, batch, number, &original);
            self.numbers.insert(number, text);
            return;
        }
        let typed = value(Self::assembly(&cx.read()), &item, number, &text).ok();
        let expression = typed_expression(Self::units(&cx.read()), &text);
        if LIMITS.contains(&number) {
            self.numbers.remove(&number.limited());
        }
        self.numbers.insert(number, text);
        let Some(typed) = typed else {
            self.put_back_typed(cx, batch, number);
            return;
        };
        if holds(
            Self::assembly(&cx.read()),
            &item,
            number,
            typed,
            expression.as_ref(),
        ) {
            return;
        }
        self.set_number(cx, batch, number, &item, typed, expression);
    }

    /// Sets `number` of the drafted `item` to `typed`, or to the formula `expression` giving it.
    fn set_number(
        &mut self,
        cx: &mut Cx<'_>,
        batch: Batch,
        number: Number,
        item: &DraftItem,
        typed: f64,
        expression: Option<Expression>,
    ) {
        let middle = match item {
            DraftItem::Instance(instance) => self.part_middle(&cx.read(), instance.id),
            DraftItem::Joint(_) | DraftItem::MotionLink(_) => Vector3::zeros(),
        };
        let mut edits = if let Number::PerAngle(field) | Number::PerOffset(field) = number {
            let read = cx.read();
            Self::tool(&read).with_per(field.index(), typed, self.built(&read).as_deref())
        } else {
            number.edit(item, typed, middle)
        };
        if edits.is_empty() {
            return;
        }
        edits.extend(number.set_expression(item, expression));
        if let DraftItem::Joint(joint) = item {
            if LIMITS.contains(&number) {
                if self.batch.current() != Some(batch) {
                    self.limit_start = Some((joint.angle_deg, joint.offset, joint.swing));
                }
                if let Some((angle, offset, swing)) = self.limit_start {
                    edits.push(edit_joint(joint, JointChange::SetAngle(angle)));
                    edits.push(edit_joint(joint, JointChange::SetOffset(offset)));
                    if joint.kind.swings() {
                        edits.push(edit_joint(joint, JointChange::SetSwing(swing)));
                    }
                }
            }
        }
        self.edit_draft(cx, Some(batch), edits);
    }

    /// Notes typing into `number`, keeping what the draft holds when typing into it starts.
    pub(crate) fn note_typing(&mut self, cx: &ViewCx<'_>, number: Number) {
        if self.typed_number != Some(number) {
            self.typed_from = Self::held(cx, number);
        }
        self.typed_number = Some(number);
    }

    /// Text `number` refuses applies nothing, so the draft gets back the value it held when typing started, in `batch`.
    fn put_back_typed(&mut self, cx: &mut Cx<'_>, batch: Batch, number: Number) {
        let Some(original) = self
            .typed_from
            .clone()
            .filter(|_| self.typed_number == Some(number))
        else {
            return;
        };
        self.put_back(cx, batch, number, &original);
    }

    /// Gives `number` of the draft back what it `held`, a value itself and not its rounded text.
    pub(crate) fn put_back(&mut self, cx: &mut Cx<'_>, batch: Batch, number: Number, held: &Held) {
        let read = cx.read();
        let assembly = Self::assembly(&read);
        let Some(item) = Self::draft(&read).map(|d| d.draft.item.clone()) else {
            return;
        };
        let (taken, formula) = match held {
            Held::Value(value) => (accepted(assembly.units(), &item, number, *value), None),
            Held::Formula(formula) => {
                let text = held.text(assembly, number);
                (value(assembly, &item, number, &text), Some(formula.clone()))
            }
        };
        if let Ok(value) = taken {
            if Held::of(&item, number).as_ref() != Some(held) {
                self.set_number(cx, batch, number, &item, value, formula);
            }
        }
    }

    /// Esc in the dialog field of `number` puts back what the draft held when typing into it started.
    pub(crate) fn cancel_typing(&mut self, cx: &mut Cx<'_>, number: Number) {
        if self.typed_number != Some(number) {
            return;
        }
        if let Some(original) = self.typed_from.take() {
            self.put_back(cx, Batch::Typing(number), number, &original);
        }
        self.numbers.remove(&number);
        self.typed_number = None;
        self.params.typing = None;
    }

    /// Applies, as one undo step, the typed text of the open dialog's numbers that their fields
    /// take and the draft doesn't hold yet, until none is left.
    pub(crate) fn apply_typed_numbers(&mut self, cx: &mut Cx<'_>) {
        let mut batch = None;
        for _ in 0..self.numbers.len() {
            let read = cx.read();
            let Some(item) = Self::draft(&read).map(|d| &d.draft.item) else {
                break;
            };
            let assembly = Self::assembly(&read);
            let typed_expression = |text| typed_expression(assembly.units(), text);
            let Some((number, text)) = self
                .numbers
                .iter()
                .find(|(number, text)| {
                    Number::of(item).contains(number)
                        && value(assembly, item, **number, text).is_ok_and(|typed| {
                            let expression = typed_expression(text);
                            !holds(assembly, item, **number, typed, expression.as_ref())
                        })
                })
                .map(|(number, text)| (*number, text.clone()))
            else {
                break;
            };
            let batch = *batch.get_or_insert_with(|| {
                self.batch.end();
                Batch::Typing(number)
            });
            self.type_number_in(cx, batch, number, text);
        }
        if batch.is_some() {
            self.batch.end();
        }
    }

    pub(crate) fn number_field<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        number: Number,
    ) -> iced::Element<'a, Message> {
        let assembly = Self::assembly(cx);
        let units = assembly.units();
        let typed = self.number_text(cx, number);
        let (error, held) = self.number_hints(cx, number, &typed);
        // A kept value a limit holds shows as held, while the typed text keeps its note.
        let text = if held.is_some() && self.typed_number != Some(number) {
            Self::draft(cx)
                .and_then(|d| number.get(&d.draft.item))
                .map_or(typed, |v| value_text(units, number.unit(), v))
        } else {
            typed
        };
        let text = (number == Number::Offset)
            .then(|| Self::dragged_offset(cx))
            .flatten()
            .map_or(text, |offset| value_text(units, number.unit(), offset));
        let expression = typed_expression(units, &text);
        let note = (error.is_none() && number.bound().is_some() && expression.is_some())
            .then(|| evaluate(units, number, &text, assembly.parameters()).ok())
            .flatten()
            .map(|v| format!("= {}", with_unit(units, number.unit(), v)));
        let suggestions = if self.params.typing == Some(number) && number.bound().is_some() {
            workspace_kit::parameters::suggestions(assembly.parameters(), &text, true)
        } else {
            Vec::new()
        };
        let axis = Self::draft_joint(cx).map_or_default(|j| j.axis);
        let field =
            |text| icara::value_field(number.label(axis), text, units.suffix(number.unit()));
        if let Some(reason) = self.idle_reason(cx, number) {
            let text = self
                .closing_value(cx, number)
                .map_or(text, |value| value_text(units, number.unit(), value));
            return icara::side_tooltip(field(text), reason);
        }
        let field = field(text);
        let field = field
            .id(field_id(number))
            .on_input(move |text| Message::Draft(DraftMessage::Number(number, text)))
            .on_focus(Message::Draft(DraftMessage::NumberFocused(number)))
            .on_blur(Message::Draft(DraftMessage::NumberBlurred(number)))
            .on_escape(Message::Draft(DraftMessage::CancelTyping(number)))
            .on_submit(Message::Draft(DraftMessage::Submit))
            .ready(
                self.focused_number.is_none()
                    && self.typing_target(cx) == Some(number)
                    && (number != Number::Offset || self.offset_box_at(cx).is_none()),
            )
            .invalid(error.is_some())
            .note(note)
            .keep_note_line(false);
        let field = icara::drop_below(
            field,
            workspace_kit::parameters::suggestion_list(suggestions, move |s| {
                Message::Draft(DraftMessage::Suggest(number, s))
            }),
        );
        if number == Number::Direction {
            let [zero, quarter] = axis.leans();
            let [start, right] = [0.0, 90.0].map(|turn| with_unit(units, number.unit(), turn));
            let tip = format!("{start} leans toward {zero:?}, {right} toward {quarter:?}");
            return icara::side_tooltip(field, tip);
        }
        field
    }

    /// Where the other joints hold the open joint, whose `number` they can't follow, `None` when
    /// it stands there and while the build doesn't show it yet.
    fn held_by_others(&self, cx: &ViewCx<'_>, number: Number) -> Option<f64> {
        let joint = Self::draft_joint(cx)?;
        let of = number.bound()?;
        let shown = Self::assembly(cx).solves_together()
            && self.idle_reason(cx, number).is_none()
            && self.cache.shown_landed(cx.view, self.data);
        if !joint.kind.leaves(of) || !shown {
            return None;
        }
        let at = self.built(cx)?.stands(joint.id)?.get(of);
        let set = number.get(&Self::draft(cx)?.draft.item)?;
        ((at - set).abs() > FOLLOWED).then_some(at)
    }

    /// Why the text typed into `number` is no value, and what held the value it reads.
    fn number_hints(
        &self,
        cx: &ViewCx<'_>,
        number: Number,
        text: &str,
    ) -> (Option<String>, Option<String>) {
        let assembly = Self::assembly(cx);
        let units = assembly.units();
        let typed = (self.numbers.contains_key(&number) || typed_expression(units, text).is_some())
            .then(|| Self::draft(cx).map(|d| value(assembly, &d.draft.item, number, text)))
            .flatten();
        let error = typed.clone().and_then(Result::err);
        let held = typed
            .filter(|_| {
                matches!(
                    number,
                    Number::Angle | Number::Offset | Number::Across(_) | Number::Tilt
                )
            })
            .and_then(Result::ok)
            .zip(Self::draft(cx).and_then(|d| number.get(&d.draft.item)))
            .filter(|(typed, held)| (typed - held).abs() > 1e-9)
            .map(|(typed, held)| {
                let side = if typed > held { "maximum" } else { "minimum" };
                format!(
                    "Held at the {side}, {}.",
                    with_unit(units, number.unit(), held)
                )
            });
        let held = held.or_else(|| {
            let at = with_unit(units, number.unit(), self.held_by_others(cx, number)?);
            Some(format!("Held at {at} by the other joints."))
        });
        (error, held)
    }

    /// The `number` the other joints give the open joint while it closes a loop.
    pub(crate) fn closing_value(&self, cx: &ViewCx<'_>, number: Number) -> Option<f64> {
        let joint = Self::draft_joint(cx)?;
        let built = self.built(cx)?;
        let stands = built
            .stands(joint.id)
            .filter(|_| built.joint_moves.contains(&(joint.id, None)))?;
        let free = number.bound().filter(|of| joint.kind.leaves(*of))?;
        Some(stands.get(free))
    }

    /// Why `number` of the open joint does nothing: the free motion of a joint closing a loop follows the other joints.
    pub(crate) fn idle_reason(&self, cx: &ViewCx<'_>, number: Number) -> Option<&'static str> {
        let joint = Self::draft_joint(cx)?;
        let closes = self
            .built(cx)?
            .joint_moves
            .iter()
            .any(|(id, moved)| *id == joint.id && moved.is_none());
        match number {
            Number::Angle if closes && joint.kind.turns() => {
                Some("This joint closes a loop, so the other joints set its angle.")
            }
            Number::Offset if closes && joint.kind.slides() => {
                Some("This joint closes a loop, so the other joints set its offset.")
            }
            Number::Across(_) if closes => {
                Some("This joint closes a loop, so the other joints set its offsets.")
            }
            Number::Tilt | Number::Direction if closes => {
                Some("This joint closes a loop, so the other joints set its tilt.")
            }
            _ => None,
        }
    }

    /// The numbers of the open dialog that take a value, none in the Parameters dialog, which shows none.
    fn live_numbers(&self, cx: &ViewCx<'_>) -> Vec<Number> {
        Self::draft(cx)
            .filter(|d| !d.parameters_only)
            .map_or_default(|draft| {
                Number::of(&draft.draft.item)
                    .iter()
                    .copied()
                    .filter(|n| self.idle_reason(cx, *n).is_none())
                    .collect()
            })
    }

    /// The number of the open dialog that typing goes to: the one Tab moved to, else the first.
    pub(crate) fn typing_target(&self, cx: &ViewCx<'_>) -> Option<Number> {
        let numbers = self.live_numbers(cx);
        self.number_target
            .filter(|n| numbers.contains(n))
            .or_else(|| numbers.first().copied())
    }

    /// Tab: keeps what was typed and moves typing to the dialog's next number, after its last to its first.
    pub(crate) fn next_number(&mut self, cx: &ViewCx<'_>) -> iced::Task<Message> {
        let numbers = self.live_numbers(cx);
        if numbers.is_empty() {
            return iced::Task::none();
        }
        let next = self
            .focused_number
            .or_else(|| self.typing_target(cx))
            .and_then(|current| numbers.iter().position(|n| *n == current))
            .map_or(0, |i| (i + 1) % numbers.len());
        self.number_target = numbers.get(next).copied();
        if self.focused_number.take().is_some() {
            return iced::advanced::widget::operate(
                iced::advanced::widget::operation::focusable::unfocus(),
            );
        }
        iced::Task::none()
    }

    /// A digit, `.` or `-` typed outside text fields: replaces the number typing goes to and opens it for more, keys that follow before its field has the focus append.
    pub(crate) fn type_key(&mut self, cx: &mut Cx<'_>, text: String) -> iced::Task<Message> {
        let Some(number) = self.typing_target(&cx.read()) else {
            return iced::Task::none();
        };
        if number == Number::Offset && self.offset_box_at(&cx.read()).is_some() {
            let text = match (&self.offset_box, self.numbers.get(&number)) {
                (Some(_), Some(typed)) => format!("{typed}{text}"),
                _ => text,
            };
            return self.edit_offset_box(cx, Some(text));
        }
        let text = match self.numbers.get(&number) {
            Some(typed) if self.focused_number == Some(number) => format!("{typed}{text}"),
            _ => text,
        };
        self.focused_number = Some(number);
        self.note_typing(&cx.read(), number);
        self.type_number(cx, number, text);
        cx.request(workspace::Request::ShowDialogInputs);
        let id = field_id(number);
        icara::system_keyboard::focus(id.clone())
            .chain(iced::widget::operation::move_cursor_to_end(id))
    }

    /// The open draft's dialog.
    pub(crate) fn draft_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<icara::Dialog<'a, Message>> {
        use iced::widget::{column, text};
        let draft = Self::draft(cx)?;
        let new = matches!(draft.draft.origin, DraftOrigin::New(()));
        let (title, body) = match &draft.draft.item {
            DraftItem::Instance(instance)
                if draft.parameters_only && instance.flexible.is_some() =>
            {
                let name = Self::instance_name(cx, instance.id);
                (
                    format!("Positions of {name}"),
                    self.position_fields(cx, instance),
                )
            }
            DraftItem::Instance(instance) if draft.parameters_only => {
                let name = Self::instance_name(cx, instance.id);
                let fields = self
                    .parameter_fields(cx, instance)
                    .unwrap_or_else(|| column![].into());
                (format!("Parameters of {name}"), fields)
            }
            DraftItem::Instance(instance) => {
                let name = Self::instance_name(cx, instance.id);
                let title = if new {
                    format!("Insert {name}")
                } else {
                    format!("Move {name}")
                };
                let mut fields = column![self.placement_fields(cx, instance, new)].spacing(8);
                if let Some(parameters) = self.parameter_fields(cx, instance) {
                    fields = fields.push(parameters);
                }
                (title, fields.into())
            }
            DraftItem::Joint(joint) => (joint.name.clone(), self.joint_fields(cx, joint)),
            DraftItem::MotionLink(link) => (link.name.clone(), self.motion_link_fields(cx, link)),
        };
        let blocker = self.accept_blocker(cx);
        // Above the footer, so the inputs stay in place when a status line or the reason comes or goes.
        let lines = self.status_lines(cx);
        let prompt = self.field.and_then(|field| match draft.draft.item {
            DraftItem::Joint(_) => Some(field.prompt()),
            DraftItem::MotionLink(_) => Some(link_prompt(field)),
            DraftItem::Instance(_) => None,
        });
        let prompt = prompt.map(|line| icara::prompt_line(icara::pointer::tap_word(line), false));
        let reason = blocker.clone().filter(|r| !r.is_empty());
        let below = (!lines.is_empty() || prompt.is_some() || reason.is_some()).then(|| {
            column![icara::status_block(lines)].push(prompt.or_else(|| {
                reason.map(|reason| {
                    text(reason)
                        .size(icara::theme::TEXT_SMALL)
                        .color(icara::theme::DISABLED_INK)
                })
            }))
        });
        Some(
            icara::Dialog::new(title, body)
                .hint(below)
                .actions(
                    ("Cancel", Some(Message::Draft(DraftMessage::Cancel))),
                    (
                        "Accept",
                        blocker
                            .is_none()
                            .then_some(Message::Draft(DraftMessage::Accept)),
                    ),
                )
                .hold(&(draft.draft.item.id(), draft.parameters_only)),
        )
    }

    /// The errors of the drafted item, the hints of its typed numbers and the draft's notice.
    pub(crate) fn status_lines(&self, cx: &ViewCx<'_>) -> Vec<icara::StatusLine<'static, Message>> {
        let mut lines = Vec::new();
        if let (Some(draft), Some(built)) = (Self::draft(cx), self.built(cx)) {
            let status = Self::tool(cx).status(&built);
            // Why the overrides fail the part, in place of the bare "builds nothing".
            let failure = match &draft.draft.item {
                DraftItem::Instance(instance) => self.override_failure(cx, instance),
                DraftItem::Joint(_) | DraftItem::MotionLink(_) => None,
            };
            let overridden_empty = failure.is_some();
            lines.extend(failure.map(icara::StatusLine::error));
            for error in status.instance_errors.into_iter().filter(|e| {
                !(overridden_empty && **e == assembly_module::build::SourceError::Empty)
            }) {
                lines.push(icara::StatusLine::error(error.to_string()));
            }
            for error in status.joint_errors {
                lines.push(icara::StatusLine::error(error.to_string()));
            }
            for error in status.link_errors {
                lines.push(icara::StatusLine::error(error.to_string()));
            }
            for error in status.input_errors {
                lines.push(icara::StatusLine::error(error.to_string()));
            }
            for field in status.found_by_position {
                let pick = (self.field != Some(field))
                    .then_some(Message::Draft(DraftMessage::Activate(field)));
                lines.push(
                    icara::StatusLine::warning(field.found_by_position())
                        .action("Pick again", pick),
                );
            }
        }
        let axis = Self::draft_joint(cx).map_or_default(|j| j.axis);
        for number in self.live_numbers(cx) {
            let (error, held) = self.number_hints(cx, number, &self.number_text(cx, number));
            let label = number.label(axis);
            lines.extend(error.map(|e| icara::StatusLine::error(format!("{label}: {e}"))));
            lines.extend(held.map(|h| icara::StatusLine::warning(format!("{label}: {h}"))));
        }
        if let Some(notice) = Self::session(cx)
            .draft_notice
            .clone()
            .filter(|_| Self::draft(cx).is_some())
        {
            lines.push(icara::StatusLine::warning(notice));
        }
        lines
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
                "{} is grounded, so it won't move.",
                Self::instance_name(cx, instance.id)
            )));
        }
        fields = fields.push(
            text(format!("From {}", Self::source_name(cx, instance.source)))
                .size(icara::theme::TEXT_SMALL),
        );
        for number in PLACEMENT {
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
        let mut snaps = column![].spacing(6);
        for field in [SnapField::First, SnapField::Second] {
            snaps = snaps.push(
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
                snaps = snaps.push(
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
        // Clearing a snap or picking a shorter one keeps the rows below where they were.
        fields = fields.push(icara::short_end(icara::held_height_top(
            snaps,
            joint.id.as_u64_pair().0,
        )));
        let kind = |label, kind| {
            icara::segment_button(
                label,
                joint.kind == kind,
                Some(Message::Draft(DraftMessage::SetKind(kind))),
            )
        };
        fields = fields.push(icara::caption(
            "Motion",
            column![
                row![
                    kind("Rigid", JointKind::Rigid),
                    kind("Revolute", JointKind::Revolute),
                    kind("Slider", JointKind::Slider),
                ],
                row![
                    kind("Cylindrical", JointKind::Cylindrical),
                    kind("Planar", JointKind::Planar),
                    kind("Ball", JointKind::Ball),
                ],
            ]
            .spacing(4),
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
        for number in Number::of_motion(joint.kind) {
            fields = fields.push(self.number_field(cx, *number));
        }
        fields
            .push(self.limit_fields(cx, joint))
            .push(self.flip_row(cx, joint))
            .into()
    }

    /// Flip and Animate, and beside them whether the joint seats a boss in a hole.
    fn flip_row<'a>(&'a self, cx: &ViewCx<'a>, joint: &Joint) -> iced::Element<'a, Message> {
        iced::widget::row![icara::segment_button(
            "Flip",
            joint.flip,
            Some(Message::Draft(DraftMessage::ToggleFlip))
        )]
        .push(crate::animation::OFFERED.then(|| self.animate_button(cx)))
        .push(self.seat_note(cx, joint).map(|note| {
            iced::widget::text(note)
                .size(icara::theme::TEXT_ROW)
                .color(icara::theme::DIMMED_INK)
        }))
        .spacing(12)
        .align_y(iced::Alignment::Center)
        .into()
    }

    /// A checkbox per limit of the joint's motion, with its number once checked. In an assembly
    /// whose loops close without limits, a joint closing one shows only those it had before,
    /// which still stop a drag.
    fn limit_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        joint: &Joint,
    ) -> Option<iced::Element<'a, Message>> {
        use iced::widget::{column, row};
        let units = Self::units(cx);
        let unlimited = !Self::assembly(cx).solves_together()
            && self
                .built(cx)
                .is_some_and(|b| b.joint_moves.contains(&(joint.id, None)));
        let item = DraftItem::Joint(joint.clone());
        let mut rows = column![].spacing(4);
        let mut any = false;
        let shown = |n: &Number| n.limits(joint.kind) && (!unlimited || n.get(&item).is_some());
        for number in LIMITS.into_iter().filter(shown) {
            any = true;
            let toggle = move |_| Message::Draft(DraftMessage::ToggleLimit(number));
            rows = rows.push(if number.get(&item).is_some() {
                row![
                    icara::checkbox("", true, toggle),
                    self.number_field(cx, number)
                ]
                .align_y(iced::Alignment::Center)
            } else {
                // A greyed field holds the place of the number checking it adds.
                row![
                    icara::checkbox(number.label(joint.axis), false, toggle),
                    icara::value_field::<Message>("", "", units.suffix(number.unit()))
                ]
                .align_y(iced::Alignment::Center)
            });
        }
        any.then(|| icara::caption("Limits", rows))
    }
}

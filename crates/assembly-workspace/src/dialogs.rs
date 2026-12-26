//! The dialogs of an open draft: Insert and Move with the placement fields,
//! Joint with its snaps, motion and axis, the frame and numbers of Pattern, and the numbers of a
//! Motion link.

use crate::boundary::{turned_about, DraftMessage, Message};
use crate::joints::SnapField;
use crate::links::link_prompt;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use modeling_workspace::viewport::state::ModelingViewportState;
use workspace::Read;
use workspace_kit::parameters::Suggestion;
use workspace_kit::ui::numbers::{unfinished, value_text};
use workspace_kit::units::with_unit;

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use assembly_module::build::SourceError;
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits};
use assembly_module::number::Numbered;
use assembly_module::session::{DraftItem, DraftOrigin};
use assembly_module::swing::{Swing, MOST_TILT};
use assembly_module::tool::pattern::{PatternField, PatternType};
use icara::focus::Direction;
use modeling_module::expression::{Expression, ExpressionError, Parameter, Units};
use modeling_module::number::Unit;
use modeling_module::placement::Placement;
use nalgebra::Vector3;
use uuid::Uuid;

/// A number field of the open dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Number {
    /// Shift of the placement along a world axis.
    Position(usize),
    /// Turn of the placement about a world axis.
    Rotation(usize),
    /// Shift along the joint axis.
    Offset,
    /// Turn about the joint axis, or the whole sweep of a circular pattern.
    Angle,
    /// Places of a pattern, with the one its parts lie at.
    Count,
    /// Distance from one place of a linear pattern to the next.
    Spacing,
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
    /// How far a step of an exploded view, by its id, moves its parts.
    Distance(uuid::Uuid),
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
    /// One drag of the manipulator or of an arrow.
    Drag,
}

/// How far off, in degrees and millimeters, a joint still counts as standing at its value.
pub const FOLLOWED: f64 = 1e-6;

/// The line under which the limits of the Joint dialog are folded away.
const LIMITS_FOLDED: &str = "Limits: how far the joint can go";
/// That line while the limits show.
pub const LIMITS_OPEN: &str = "Limits";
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

/// Space between the box of a checked limit and the label of its number.
const CHECKBOX_GAP: f32 = 8.0;

const PLACEMENT: [Number; 6] = [
    Number::Position(0),
    Number::Position(1),
    Number::Position(2),
    Number::Rotation(0),
    Number::Rotation(1),
    Number::Rotation(2),
];

impl From<assembly_module::number::Number> for Number {
    fn from(number: assembly_module::number::Number) -> Self {
        use assembly_module::number::Number as Bound;
        match number {
            Bound::Position(i) => Self::Position(i),
            Bound::Rotation(i) => Self::Rotation(i),
            Bound::Offset => Self::Offset,
            Bound::Angle => Self::Angle,
            Bound::Across(i) => Self::Across(i),
            Bound::Tilt => Self::Tilt,
            Bound::Direction => Self::Direction,
            Bound::Count => Self::Count,
            Bound::Spacing => Self::Spacing,
        }
    }
}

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
            Self::Count => "Count",
            Self::Spacing => "Spacing",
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
            Self::Distance(_) => "Distance",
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
            | Self::Spacing
            | Self::MinOffset
            | Self::MaxOffset
            | Self::Across(_)
            | Self::MinAcross(_)
            | Self::MaxAcross(_)
            | Self::PerOffset(_)
            | Self::Distance(_) => Unit::Millimeter,
            Self::Count => Unit::Count,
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
            DraftItem::Pattern(pattern) => pattern
                .kind
                .numbers()
                .iter()
                .copied()
                .map(Self::from)
                .collect(),
            DraftItem::Explosion(explosion) => explosion
                .steps
                .iter()
                .map(|step| Self::Distance(step.id))
                .collect(),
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

    /// The number of the stored item this field types, which takes an expression, `None` for a limit,
    /// a distance or a number of a motion link.
    pub const fn bound(self) -> Option<assembly_module::number::Number> {
        use assembly_module::number::Number as Bound;
        Some(match self {
            Self::Position(i) => Bound::Position(i),
            Self::Rotation(i) => Bound::Rotation(i),
            Self::Offset => Bound::Offset,
            Self::Angle => Bound::Angle,
            Self::Count => Bound::Count,
            Self::Spacing => Bound::Spacing,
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
            | Self::PerOffset(_)
            | Self::Distance(_) => return None,
        })
    }

    /// The expression `item` holds for this number.
    pub fn expression(self, item: &DraftItem) -> Option<&Expression> {
        let bound = self.bound()?;
        match item {
            DraftItem::Instance(instance) => instance.expressions.get(bound),
            DraftItem::Joint(joint) => joint.expressions.get(bound),
            DraftItem::Pattern(pattern) => pattern.expressions.get(bound),
            DraftItem::MotionLink(_) | DraftItem::Explosion(_) => None,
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

    pub fn get(self, item: &DraftItem) -> Option<f64> {
        match (self, item) {
            (_, DraftItem::Pattern(pattern)) => pattern.value(self.bound()?),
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
            (Self::Distance(id), DraftItem::Explosion(explosion)) => explosion
                .steps
                .iter()
                .find(|step| step.id == id)
                .map(|step| step.distance),
            (Self::PerAngle(field) | Self::PerOffset(field), DraftItem::MotionLink(link)) => {
                link.motion.sides[field.index()]
                    .as_ref()
                    .map(|side| side.per)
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
            (Self::Distance(id), DraftItem::Explosion(explosion)) => {
                crate::explode::set_distance(explosion, id, value)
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
            // Typed through the tool, which stores the value of a plain expression.
            DraftItem::Pattern(_) | DraftItem::MotionLink(_) | DraftItem::Explosion(_) => {
                return None
            }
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
    let value = read(units, number, text, parameters)?;
    let refusal = number.unit().size_refusal(value);
    refusal.map_or(Ok(value), |hint| Err(hint.to_string()))
}

/// The value `text` stands for in `number`, however long.
fn read(units: Units, number: Number, text: &str, parameters: &[Parameter]) -> Result<f64, String> {
    Expression::new(text, units)
        .evaluate(number.unit(), parameters)
        .map_err(|e| match e {
            ExpressionError::Invalid if number.unit() == Unit::Degree => {
                "Enter an angle, like 30.".to_string()
            }
            ExpressionError::Invalid if number.unit() == Unit::Count => {
                "Enter a whole number, like 3.".to_string()
            }
            ExpressionError::Invalid => "Enter a length, like 5 or 5 mm.".to_string(),
            e => e.to_string(),
        })
}

/// The value `text` stands for in `number` of `item` in `assembly`, refused when it would pass the opposite limit, is
/// no tilt or a pattern can't take it.
/// Only numbers that take an expression read the parameters.
pub fn value(
    assembly: &Assembly,
    item: &DraftItem,
    number: Number,
    text: &str,
) -> Result<f64, String> {
    // A field shows its value rounded, so the shown text stands for the value itself.
    let value = if let Some(shown) = shown_value(assembly, item, number, text) {
        shown
    } else {
        let bound = number.bound().is_some();
        let parameters: &[Parameter] = if bound { assembly.parameters() } else { &[] };
        let value = read(assembly.units(), number, text, parameters)?;
        if number.get(item) != Some(value) {
            evaluate(assembly.units(), number, text, parameters)?;
        }
        value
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
        DraftItem::Pattern(_) => number
            .bound()
            .and_then(|n| n.pattern_refusal(value))
            .map_or(Ok(value), |refusal| Err(refusal.into())),
        DraftItem::MotionLink(_) if value <= 0.0 => Err("Enter a value above 0.".into()),
        DraftItem::Instance(_) | DraftItem::MotionLink(_) | DraftItem::Explosion(_) => Ok(value),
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
    /// The offset in mm `text` typed for the section stands for.
    pub(crate) fn section_offset(&self, units: Units, text: &str) -> Result<f64, String> {
        let shown =
            |offset| workspace_kit::ui::numbers::value_text(units, Number::Offset.unit(), offset);
        let value = read(units, Number::Offset, text, &[])?;
        // A section across a longer model starts past the limit.
        if self.analysis.section_offset().map(shown) == Some(shown(value)) {
            return Ok(value);
        }
        evaluate(units, Number::Offset, text, &[])
    }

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
        if let Some((number, _)) = self.typed_box {
            let shown = Self::held_text(cx, number);
            self.numbers.entry(number).or_insert(shown);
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
        let text = workspace_kit::ui::numbers::formula_text(text);
        self.params.typing = Some(number);
        self.params.names = None;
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
        if let (DraftItem::Pattern(_), Some(bound)) = (item, number.bound()) {
            let expression =
                expression.unwrap_or_else(|| Expression::new(typed.to_string(), Units::default()));
            let edits = Self::tool(&cx.read()).with_pattern_number(
                &mut self.pattern_dialog,
                bound,
                expression,
            );
            self.edit_draft(cx, Some(batch), edits);
            return;
        }
        let middle = match item {
            DraftItem::Instance(instance) => self.part_middle(&cx.read(), instance.id),
            DraftItem::Joint(_)
            | DraftItem::Pattern(_)
            | DraftItem::MotionLink(_)
            | DraftItem::Explosion(_) => Vector3::zeros(),
        };
        let mut edits = if let Number::PerAngle(field) | Number::PerOffset(field) = number {
            let read = cx.read();
            Self::tool(&read).with_per(field.index(), typed, self.built(&read).as_deref())
        } else {
            number.edit(item, typed, middle)
        };
        // An expression of the value the number has moves nothing, yet is typed all the same.
        if edits.is_empty() && number.get(item).is_none() {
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
        let held = self.held_numbers(&cx.read());
        self.edit_draft(cx, Some(batch), edits);
        let still = self.held_numbers(&cx.read());
        // Turning a part about its middle moves its position, whose typed text a blur would type again.
        self.numbers
            .retain(|n, _| *n == number || !held.contains(n) || still.contains(n));
    }

    /// The numbers whose typed text the draft holds.
    fn held_numbers(&self, cx: &ViewCx<'_>) -> Vec<Number> {
        let Some(item) = Self::draft(cx).map(|d| &d.draft.item) else {
            return Vec::new();
        };
        let assembly = Self::assembly(cx);
        self.numbers
            .iter()
            .filter(|(number, text)| {
                value(assembly, item, **number, text).is_ok_and(|typed| {
                    let expression = typed_expression(assembly.units(), text);
                    holds(assembly, item, **number, typed, expression.as_ref())
                })
            })
            .map(|(number, _)| *number)
            .collect()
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
            .then(|| read(units, number, &text, assembly.parameters()).ok())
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
            let pressed = Message::Draft(DraftMessage::PressGreyed(number));
            return icara::side_tooltip(field(text).on_disabled_press(pressed), reason);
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
                    && !self.has_box(cx, number),
            )
            .invalid(error.is_some())
            .note(note)
            .keep_note_line(false);
        let field = self.with_names(cx, number, field, suggestions);
        if number == Number::Direction {
            let [zero, quarter] = axis.leans();
            let [start, right] = [0.0, 90.0].map(|turn| with_unit(units, number.unit(), turn));
            let tip = format!("{start} leans toward {zero:?}, {right} toward {quarter:?}");
            return icara::side_tooltip(field, tip);
        }
        field
    }

    /// `field` of `number` with its `fx` and the list open below it: of the names the `fx` opened
    /// or the `suggestions` while a name is typed.
    fn with_names<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        number: Number,
        field: icara::ValueField<'a, Message>,
        suggestions: Vec<Suggestion>,
    ) -> iced::Element<'a, Message> {
        let names = self.params.names.as_ref().filter(|(of, _)| *of == number);
        let field = if number.bound().is_some() {
            field.names(names.is_some(), move |before| {
                Message::Draft(DraftMessage::Names(number, before))
            })
        } else {
            field
        };
        if let Some((_, before)) = names {
            let reads = self.parameter_reads(cx);
            let list = workspace_kit::parameters::name_list(&reads, before, move |name| {
                Message::Draft(DraftMessage::PutName(number, name))
            });
            icara::drop_while_typing(field, Some(list))
        } else if suggestions.is_empty() {
            icara::drop_below(field, None)
        } else {
            let reads = self.parameter_reads(cx);
            icara::drop_below(
                field,
                workspace_kit::parameters::suggestion_list(suggestions, &reads, move |s| {
                    Message::Draft(DraftMessage::Suggest(number, s))
                }),
            )
        }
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
        // While a number is only begun nothing is wrong with it yet.
        let begun = self.focused_number == Some(number) && unfinished(text);
        let error = typed.clone().and_then(Result::err).filter(|_| !begun);
        let held = typed
            .filter(|_| {
                matches!(
                    number,
                    Number::Angle | Number::Offset | Number::Across(_) | Number::Tilt
                )
            })
            .filter(|_| Self::draft_joint(cx).is_some())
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

    /// The numbers the open dialog shows, of an exploded view those of its open step, none in the
    /// Parameters dialog.
    pub(crate) fn dialog_numbers(cx: &ViewCx<'_>) -> Vec<Number> {
        let Some(draft) = Self::draft(cx).filter(|d| !d.parameters_only) else {
            return Vec::new();
        };
        Self::step_distance(cx).map_or_else(|| Number::of(&draft.draft.item), |n| vec![n])
    }

    /// Whether the open dialog places a new part with its numbers folded away.
    fn position_folded(&self, cx: &ViewCx<'_>) -> bool {
        Self::draft(cx).is_some_and(|draft| match &draft.draft.item {
            DraftItem::Instance(instance) if !draft.parameters_only => {
                matches!(draft.draft.origin, DraftOrigin::New(()))
                    && self.position_open != Some(instance.id)
            }
            _ => false,
        })
    }

    /// The numbers of the open dialog that take a value.
    fn live_numbers(&self, cx: &ViewCx<'_>) -> Vec<Number> {
        let mut numbers = Self::dialog_numbers(cx);
        numbers.retain(|n| self.idle_reason(cx, *n).is_none());
        numbers
    }

    /// The number of the open dialog that typing goes to: the one entered or Tabbed to last, else
    /// the first, none while a part parameter field takes typing, they are folded away or the last
    /// one entered or pressed is greyed, set by the other joints. An unchecked limit reached with
    /// Tab counts, as typing checks it.
    pub(crate) fn typing_target(&self, cx: &ViewCx<'_>) -> Option<Number> {
        if self.override_target(cx).is_some() || self.position_folded(cx) {
            return None;
        }
        let greyed = |n: Number| self.idle_reason(cx, n).is_some();
        if self.number_target.is_some_and(greyed) {
            return None;
        }
        let numbers = self.live_numbers(cx);
        self.number_target
            .filter(|n| numbers.contains(n) || self.unchecked_limits(cx).contains(n))
            .or_else(|| numbers.first().copied())
    }

    /// A press on the greyed box of `number`: switches its limit on and opens it for typing. What
    /// the other joints set takes none, so typing goes nowhere then.
    pub(crate) fn press_greyed(&mut self, cx: &mut Cx<'_>, number: Number) -> iced::Task<Message> {
        if !LIMITS.contains(&number) {
            self.number_target = Some(number);
            return iced::Task::none();
        }
        if self.unchecked_limits(&cx.read()).contains(&number) {
            self.toggle_joint_limit(cx, number);
        }
        icara::system_keyboard::focus(field_id(number))
            .chain(iced::widget::operation::select_all(field_id(number)))
    }

    /// The part parameter field of the open Insert or Parameters dialog that typing goes to, the
    /// first while the numbers above it are folded away.
    pub(crate) fn override_target(&self, cx: &ViewCx<'_>) -> Option<Uuid> {
        let ids = Self::override_ids(cx);
        let first = || ids.first().copied().filter(|_| self.position_folded(cx));
        self.override_target
            .filter(|id| ids.contains(id))
            .or_else(first)
    }

    /// The parameters of the drafted instance's part, in the order its dialog shows their fields.
    fn override_ids(cx: &ViewCx<'_>) -> Vec<Uuid> {
        Self::draft_instance(cx)
            .and_then(|instance| Self::placed_part(cx, instance.source))
            .map_or_default(|part| part.parameters().iter().map(|p| p.id).collect())
    }

    /// Tab: keeps what was typed and moves the ring to the dialog's next control.
    ///
    /// Typing moves to the next number at once, for a digit that comes before the ring moved.
    pub(crate) fn step_ring(
        &mut self,
        cx: &ViewCx<'_>,
        direction: Direction,
    ) -> iced::Task<Message> {
        let in_box = self.typed_box.take().map(|(number, _)| number);
        if in_box.is_some() {
            self.typed_number = None;
        }
        let over = self.override_target(cx);
        let typed = self.focused_number.take().or(in_box);
        let from = typed.or_else(|| self.typing_target(cx));
        let leave = self.focused_override.take().is_some() || typed.is_some();
        if direction == Direction::Forward && workspace_kit::ui::numbers::tab_leaves_number() {
            match over {
                Some(current) => self.next_override(cx, current),
                None if self.position_folded(cx) => {}
                None => self.next_number(cx, from),
            }
        }
        let from = over
            .map(crate::overrides::override_field_id)
            .or_else(|| from.map(field_id));
        icara::focus::step(direction, from, leave)
            .map(|reached| Message::Draft(DraftMessage::RingAt(reached.number)))
    }

    /// Moves typing from the part parameter `current` to the next one, after the last to the first number.
    fn next_override(&mut self, cx: &ViewCx<'_>, current: Uuid) {
        let ids = Self::override_ids(cx);
        let next = ids
            .iter()
            .position(|id| *id == current)
            .and_then(|i| ids.get(i + 1));
        self.override_target = next.copied();
        if next.is_none() {
            self.number_target = None;
        }
    }

    /// Moves typing from `current` to the dialog's next number, after its last to its first.
    fn next_number(&mut self, cx: &ViewCx<'_>, current: Option<Number>) {
        let numbers = self.live_numbers(cx);
        let next = current
            .and_then(|current| numbers.iter().position(|n| *n == current))
            .map_or(0, |i| (i + 1) % numbers.len());
        self.number_target = numbers.get(next).copied();
    }

    /// Digits go to the number `field` once the ring is on it or on a control before it.
    pub(crate) fn ring_at(&mut self, cx: &ViewCx<'_>, field: Option<&iced::widget::Id>) {
        if self.focused_number.is_some() || self.focused_override.is_some() {
            return;
        }
        let number = self
            .live_numbers(cx)
            .into_iter()
            .chain(self.unchecked_limits(cx))
            .find(|number| Some(&field_id(*number)) == field);
        let over = Self::override_ids(cx)
            .into_iter()
            .find(|id| Some(&crate::overrides::override_field_id(*id)) == field);
        if number.is_some() {
            self.number_target = number;
            self.override_target = None;
        } else if over.is_some() {
            self.override_target = over;
        }
    }

    /// The character of a key press that types a formula into the open dialog instead of being a
    /// shortcut: any one while a number is typed into, else a letter, `(` or `=`.
    pub(crate) fn typed_into_number(
        &self,
        cx: &ViewCx<'_>,
        key: &iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<String> {
        let text = workspace_kit::ui::numbers::typed_character(key, modifiers)?;
        let takes = !workspace_kit::ui::numbers::starts_number(&text)
            && !icara::focus::covered()
            && self.number_takes(cx, &text);
        takes.then_some(text)
    }

    /// Whether a number of the open dialog takes the character `text`, which isn't the start of a number.
    fn number_takes(&self, cx: &ViewCx<'_>, text: &str) -> bool {
        let typing = self.focused_number.is_some()
            || self.focused_override.is_some()
            || self.typed_box.is_some();
        (typing || icara::focus::starts_formula(text))
            && (self.typing_target(cx).is_some() || self.override_target(cx).is_some())
            && self.confirm_delete.is_none()
            && self.params.confirm_delete.is_none()
    }

    /// Tells the view whether F types into a number instead of framing the model.
    pub(crate) fn sync_fit_key(&self, cx: &ViewCx<'_>) {
        let typed = self.number_takes(cx, "f");
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.fit_key_types = typed);
    }

    /// A character typed outside text fields: replaces the number typing goes to and opens it for more, keys that follow before its field has the focus append.
    pub(crate) fn type_key(&mut self, cx: &mut Cx<'_>, text: String) -> iced::Task<Message> {
        if let Some(id) = self.override_target(&cx.read()) {
            let text = match self.typed_overrides.get(&id) {
                Some(typed) if self.focused_override == Some(id) => format!("{typed}{text}"),
                _ => text,
            };
            self.focused_override = Some(id);
            self.type_override(cx, id, text);
            cx.request(workspace::Request::ShowDialogInputs);
            let id = crate::overrides::override_field_id(id);
            return icara::system_keyboard::focus(id.clone())
                .chain(iced::widget::operation::move_cursor_to_end(id));
        }
        let Some(number) = self.typing_target(&cx.read()) else {
            return iced::Task::none();
        };
        if self.unchecked_limits(&cx.read()).contains(&number) {
            self.toggle_joint_limit(cx, number);
        }
        if self.has_box(&cx.read(), number) {
            let text = match (self.typing_in_box(number), self.numbers.get(&number)) {
                (true, Some(typed)) => format!("{typed}{text}"),
                _ => text,
            };
            return self.edit_box(cx, number, Some(text));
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
            DraftItem::Pattern(pattern) => (pattern.name.clone(), self.pattern_fields(cx, pattern)),
            DraftItem::Explosion(explosion) => {
                (explosion.name.clone(), self.explode_fields(cx, explosion))
            }
            DraftItem::MotionLink(link) => (link.name.clone(), self.motion_link_fields(cx, link)),
        };
        let blocker = self.accept_blocker(cx);
        // Above the footer, so the inputs stay in place when a status line or the reason comes or goes.
        let lines = self.status_lines(cx);
        // The kept failure takes the prompt's place, so the footer stays where it was.
        let kept_failure = !self.drafted_joint_errors(cx).is_empty();
        let prompt = (self.field.filter(|_| !kept_failure))
            .and_then(|field| match draft.draft.item {
                DraftItem::Joint(_) => Some(field.prompt()),
                DraftItem::MotionLink(_) => Some(link_prompt(field)),
                DraftItem::Instance(_) | DraftItem::Pattern(_) | DraftItem::Explosion(_) => None,
            })
            .or_else(|| self.pattern_prompt(cx))
            .or_else(|| self.explode_prompt())
            .map(|prompt| icara::prompt_line(icara::pointer::tap_word(prompt), false));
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

    /// The errors of the drafted item, the hints of its typed numbers, the draft's notice and what a
    /// pattern leaves out.
    pub(crate) fn status_lines(&self, cx: &ViewCx<'_>) -> Vec<icara::StatusLine<'static, Message>> {
        let mut lines = Vec::new();
        if let (Some(draft), Some(built)) = (Self::draft(cx), self.built(cx)) {
            let status = Self::tool(cx).status(&built);
            // Why the overrides fail the part, in place of the bare "builds nothing".
            let failure = match &draft.draft.item {
                DraftItem::Instance(instance) => self.override_failure(cx, instance),
                DraftItem::Joint(_)
                | DraftItem::Pattern(_)
                | DraftItem::MotionLink(_)
                | DraftItem::Explosion(_) => None,
            };
            lines.extend(failure.map(icara::StatusLine::error));
            let empty = status.instance_errors.into_iter();
            lines.extend(
                empty
                    .filter(|e| **e == SourceError::Empty)
                    .map(|e| icara::StatusLine::error(e.to_string())),
            );
            lines.extend(self.failure_statuses(cx, draft.draft.item.id()));
            for error in &self.drafted_joint_errors(cx) {
                let text = Self::draft_joint(cx).map_or_else(
                    || error.to_string(),
                    |j| self.joint_error_text(cx, j, error),
                );
                let unground = (*error == assembly_module::build::JointError::BothGrounded)
                    .then(|| Self::grounded_first(cx))
                    .flatten()
                    .map(|_| Message::Draft(DraftMessage::UngroundFirst));
                lines.push(icara::StatusLine::error(text).action("Unground", unground));
            }
            for error in status.pattern_errors {
                lines.push(self.pattern_status(cx, *error));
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
            if let Some(pattern) = Self::draft_pattern(cx).filter(|_| status.axis_by_position) {
                let again = DraftMessage::ActivatePattern(PatternField::Axis);
                let pick = (self.pattern_field != Some(PatternField::Axis))
                    .then_some(Message::Draft(again));
                let found = PatternType::of(&pattern.kind).found_by_position();
                lines.push(icara::StatusLine::warning(found).action("Pick again", pick));
            }
        }
        lines.extend(self.gear_lines(cx));
        lines.extend(self.explode_status(cx));
        let axis = Self::draft_joint(cx).map_or_default(|j| j.axis);
        for number in self.live_numbers(cx) {
            let (error, held) = self.number_hints(cx, number, &self.number_text(cx, number));
            let label = number.label(axis);
            lines.extend(error.map(|e| icara::StatusLine::error(format!("{label}: {e}"))));
            lines.extend(held.map(|h| icara::StatusLine::warning(format!("{label}: {h}"))));
        }
        if Self::tool(cx).deleted() {
            lines.push(icara::StatusLine::warning(crate::boundary::ITEM_GONE));
        }
        if let Some(notice) = Self::session(cx)
            .draft_notice
            .clone()
            .filter(|_| Self::draft(cx).is_some())
        {
            lines.push(icara::StatusLine::warning(notice));
        }
        lines.extend(Self::draft_pattern(cx).and_then(|pattern| self.left_out_line(pattern)));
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
        let open = !new || self.position_open == Some(instance.id);
        if new {
            let glyph = if open {
                icara::Icon::ChevronDown
            } else {
                icara::Icon::ChevronRight
            };
            fields = fields.push(icara::icon_link_button(
                glyph,
                "Position",
                Some(Message::Draft(DraftMessage::TogglePosition)),
            ));
        }
        if open {
            for number in PLACEMENT {
                fields = fields.push(self.number_field(cx, number));
            }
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
                    icara::icon_pill_button(icara::Icon::Close, Some(Message::DismissJointIntro))
                        .name("Close the introduction"),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center),
            );
        }
        let mut snaps = column![].spacing(6);
        for field in [SnapField::First, SnapField::Second] {
            let (summary, kept) = self
                .snap_summary(cx, joint, field)
                .map_or((None, 0), |(summary, kept)| (Some(summary), kept));
            snaps = snaps.push(
                icara::selection_field(field.label(), summary, "Pick a face, edge or circle")
                    .kept_end(kept)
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
        fields = fields.push(icara::held_height_top(snaps, joint.id.as_u64_pair().0));
        let kind = |label, kind| {
            icara::segment_button(
                label,
                joint.kind == kind,
                Some(Message::Draft(DraftMessage::SetKind(kind))),
            )
        };
        // The next input after the snaps, so a short sheet shows it with them.
        fields = fields.push(icara::short_end(icara::caption(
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
        )));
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
        let fields = fields
            .push(self.flip_row(cx, joint))
            .push(self.limit_fields(cx, joint));
        icara::option_help(fields, crate::option_help::JOINT)
            .greyed(LIMITS_OPEN, "Stays open while a limit is set")
            .into()
    }

    /// Flip and Animate, and beside them that the joint seats a boss in a hole.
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

    /// The limits under the Limits line of `joint`, those of its motion. In an assembly whose loops
    /// close without limits, a joint closing one shows only those it had before, which still stop
    /// a drag.
    fn shown_limits(&self, cx: &ViewCx<'_>, joint: &Joint) -> Vec<Number> {
        let unlimited = !Self::assembly(cx).solves_together()
            && self
                .built(cx)
                .is_some_and(|b| b.joint_moves.contains(&(joint.id, None)));
        let item = DraftItem::Joint(joint.clone());
        let shown = |n: &Number| n.limits(joint.kind) && (!unlimited || n.get(&item).is_some());
        LIMITS.into_iter().filter(shown).collect()
    }

    /// Whether one of the limits under the Limits line of `joint` is set, which keeps it open.
    fn limit_set(&self, cx: &ViewCx<'_>, joint: &Joint) -> bool {
        let item = DraftItem::Joint(joint.clone());
        let limits = self.shown_limits(cx, joint);
        limits.into_iter().any(|n| n.get(&item).is_some())
    }

    /// The unchecked limits the open dialog shows, which typing into checks, none while they are
    /// folded away.
    fn unchecked_limits(&self, cx: &ViewCx<'_>) -> Vec<Number> {
        let open = |joint: &&Joint| cx.shared.limits_open || self.limit_set(cx, joint);
        let Some(joint) = Self::draft_joint(cx).filter(open) else {
            return Vec::new();
        };
        let item = DraftItem::Joint(joint.clone());
        let mut limits = self.shown_limits(cx, joint);
        limits.retain(|n| n.get(&item).is_none());
        limits
    }

    /// The Limits line, which shows a checkbox per limit of the joint's motion under it once it is
    /// pressed or one is set, with the limit's number once checked.
    fn limit_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        joint: &Joint,
    ) -> Option<iced::Element<'a, Message>> {
        use iced::widget::{column, row};
        let units = Self::units(cx);
        let item = DraftItem::Joint(joint.clone());
        let mut rows = column![].spacing(4);
        let mut any = false;
        for number in self.shown_limits(cx, joint) {
            any = true;
            let toggle = move |_| Message::Draft(DraftMessage::ToggleLimit(number));
            rows = rows.push(if number.get(&item).is_some() {
                row![
                    icara::bare_checkbox(number.label(joint.axis), true, toggle),
                    self.number_field(cx, number)
                ]
                .spacing(CHECKBOX_GAP)
                .align_y(iced::Alignment::Center)
            } else {
                // A greyed field holds the place of the number checking it adds.
                let pressed = Message::Draft(DraftMessage::PressGreyed(number));
                row![
                    icara::number_checkbox(number.label(joint.axis), field_id(number), toggle),
                    icara::value_field("", "", units.suffix(number.unit()))
                        .on_disabled_press(pressed)
                ]
                .align_y(iced::Alignment::Center)
            });
        }
        if !any {
            return None;
        }
        let set = self.limit_set(cx, joint);
        let open = set || cx.shared.limits_open;
        let line = if open { LIMITS_OPEN } else { LIMITS_FOLDED };
        let line = icara::fold_line(line, open, (!set).then_some(Message::ToggleLimits));
        Some(column![line].push(open.then_some(rows)).spacing(4).into())
    }
}

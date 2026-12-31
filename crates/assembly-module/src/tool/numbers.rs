//! The numbers of placed parts and joints as a dialog, a drag and an outside program set them.

use crate::assembly::{AssemblyTransaction, Instance, InstanceChange};
use crate::joint::{Joint, JointAxis, JointChange, JointLimits};
use crate::number::{axis_index, Number, Numbered};
use crate::session::DraftItem;
use crate::swing::{Swing, MOST_TILT};
use crate::tool::joint::edit_joint;
use crate::tool::ItemTool;
use modeling_module::expression::Expression;
use modeling_module::number::Unit;
use modeling_module::occurrence::isometry;
use modeling_module::placement::{MovedNumbers, Placement};
use nalgebra::Vector3;
use uuid::Uuid;

texts::area!(words, "assembly");

/// The end of a motion's range a limit holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitEnd {
    Min,
    Max,
}

/// Why a joint does not take a value for its tilt or a limit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LimitRefusal {
    /// A tilt runs from 0 to [`MOST_TILT`].
    Tilt,
    /// The minimum would pass this maximum.
    PastMaximum(f64),
    /// The maximum would pass this minimum.
    PastMinimum(f64),
}

impl LimitRefusal {
    /// The refusal of a value of `number`, `shown` being a value with its unit as the caller
    /// shows it.
    #[must_use]
    pub fn message(self, number: Number, shown: impl Fn(Unit, f64) -> String) -> String {
        let shown = |value| shown(number.unit(), value);
        match self {
            Self::Tilt => {
                let [least, most] = [0.0, MOST_TILT].map(shown);
                words::assembly_tilt_range(least, most)
            }
            Self::PastMaximum(most) => words::assembly_limit_above_maximum(shown(most)),
            Self::PastMinimum(least) => words::assembly_limit_below_minimum(shown(least)),
        }
    }
}

/// The bound of `limits` that holds `number` at `end`, `None` for a number without one. A tilt
/// has a maximum alone.
pub const fn limit_of(
    limits: &mut JointLimits,
    number: Number,
    end: LimitEnd,
) -> Option<&mut Option<f64>> {
    let range = match number {
        Number::Angle => &mut limits.angle,
        Number::Offset => &mut limits.offset,
        Number::Across(i) => &mut limits.across[i],
        Number::Tilt => {
            return match end {
                LimitEnd::Min => None,
                LimitEnd::Max => Some(&mut limits.tilt),
            }
        }
        Number::Direction
        | Number::Position(_)
        | Number::Rotation(_)
        | Number::Count
        | Number::Spacing => return None,
    };
    Some(match end {
        LimitEnd::Min => &mut range.min,
        LimitEnd::Max => &mut range.max,
    })
}

/// Why `joint` does not take `value` for the limit of `number` at `end`, `None` when it does.
#[must_use]
pub fn limit_refusal(
    joint: &Joint,
    number: Number,
    end: LimitEnd,
    value: f64,
) -> Option<LimitRefusal> {
    if number == Number::Tilt {
        return tilt_refusal(value);
    }
    let mut limits = joint.limits;
    match end {
        LimitEnd::Min => {
            let most = (*limit_of(&mut limits, number, LimitEnd::Max)?)?;
            (value > most).then_some(LimitRefusal::PastMaximum(most))
        }
        LimitEnd::Max => {
            let least = (*limit_of(&mut limits, number, LimitEnd::Min)?)?;
            (value < least).then_some(LimitRefusal::PastMinimum(least))
        }
    }
}

/// Why a Ball joint does not tilt its part by `value`, `None` when it does.
#[must_use]
pub fn tilt_refusal(value: f64) -> Option<LimitRefusal> {
    (!(0.0..=MOST_TILT).contains(&value)).then_some(LimitRefusal::Tilt)
}

/// The edit setting the limit of `number` of `joint` at `end`, `None` taking it off. No edit for
/// a number without that limit.
#[must_use]
pub fn with_limit(
    joint: &Joint,
    number: Number,
    end: LimitEnd,
    value: Option<f64>,
) -> Vec<AssemblyTransaction> {
    let mut limits = joint.limits;
    let Some(bound) = limit_of(&mut limits, number, end) else {
        return Vec::new();
    };
    *bound = value;
    vec![edit_joint(joint, JointChange::SetLimits(limits))]
}

/// Where a joint stood before a limit of it was typed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JointStart {
    angle_deg: f64,
    offset: [f64; 3],
    swing: Swing,
}

impl JointStart {
    #[must_use]
    pub const fn of(joint: &Joint) -> Self {
        Self {
            angle_deg: joint.angle_deg,
            offset: joint.offset,
            swing: joint.swing,
        }
    }

    /// The edits putting `joint` back here, for the limits it has then to hold. Without them the
    /// first digits of a limit would leave the joint where they held it.
    #[must_use]
    pub fn put_back(self, joint: &Joint) -> Vec<AssemblyTransaction> {
        let swings = joint.kind.swings();
        [
            Some(JointChange::SetAngle(self.angle_deg)),
            Some(JointChange::SetOffset(self.offset)),
            swings.then_some(JointChange::SetSwing(self.swing)),
        ]
        .into_iter()
        .flatten()
        .map(|change| edit_joint(joint, change))
        .collect()
    }
}

/// The edits making `changes` to `joint`, each number with an expression they move storing its
/// new value in place of the expression.
fn unbinding(joint: &Joint, changes: Vec<JointChange>) -> Vec<AssemblyTransaction> {
    let changes = joint.unbinding(changes).into_iter();
    changes.map(|change| edit_joint(joint, change)).collect()
}

/// The edits setting `number` of `joint` to `value`, in place of an expression it had. None for
/// a number joints do not have.
#[must_use]
pub fn with_joint_value(joint: &Joint, number: Number, value: f64) -> Vec<AssemblyTransaction> {
    let shifted = |axis: JointAxis| {
        let mut offset = joint.offset;
        offset[axis_index(axis)] = value;
        JointChange::SetOffset(offset)
    };
    let change = match number {
        Number::Offset => shifted(joint.axis),
        Number::Across(i) => shifted(joint.axis.across()[i]),
        Number::Angle => JointChange::SetAngle(value),
        Number::Tilt => JointChange::SetSwing(Swing {
            tilt_deg: value,
            ..joint.swing
        }),
        Number::Direction => JointChange::SetSwing(Swing {
            direction_deg: value,
            ..joint.swing
        }),
        Number::Position(_) | Number::Rotation(_) | Number::Count | Number::Spacing => {
            return Vec::new()
        }
    };
    unbinding(joint, vec![change])
}

/// The edits storing the offset along its axis that a drag gave `joint`, none when it keeps it.
#[allow(
    clippy::float_cmp,
    reason = "a drag that ends where it started hands back the stored offset itself"
)]
#[must_use]
pub fn slid(joint: &Joint, offset: f64) -> Vec<AssemblyTransaction> {
    if joint.value(Number::Offset) == Some(offset) {
        return Vec::new();
    }
    with_joint_value(joint, Number::Offset, offset)
}

/// The edits moving `joint` to where `to` has it, one per number it changes.
#[must_use]
pub fn moved_joint(joint: &Joint, to: &crate::linkage::JointValue) -> Vec<AssemblyTransaction> {
    unbinding(joint, joint.moved_to(to))
}

/// The edits moving `instance` to `placement`, each number with an expression it moves storing
/// its new value in place of the expression.
#[must_use]
pub fn moved_instance(instance: &Instance, placement: Placement) -> Vec<AssemblyTransaction> {
    edit_instance(instance.id, instance.moved_to(placement))
}

fn edit_instance(
    id: Uuid,
    changes: impl IntoIterator<Item = InstanceChange>,
) -> Vec<AssemblyTransaction> {
    let changes = changes.into_iter();
    changes
        .map(|change| AssemblyTransaction::EditInstance { id, change })
        .collect()
}

/// `to` shifted so that its turn from `from` keeps `middle`, in the part's own coordinates, in place.
#[must_use]
pub fn turned_about(middle: Vector3<f64>, from: &Placement, mut to: Placement) -> Placement {
    let shift = isometry(from).rotation * middle - isometry(&to).rotation * middle;
    for (at, by) in to.translation.iter_mut().zip(shift.iter()) {
        *at += by;
    }
    to
}

/// The edits setting `number` of the placement of `instance` to `value`, turning it about
/// `middle` in the part's own coordinates. None for a number placements do not have.
#[must_use]
pub fn with_placement_value(
    instance: &Instance,
    number: Number,
    value: f64,
    middle: Vector3<f64>,
) -> Vec<AssemblyTransaction> {
    let mut placement = instance.placement;
    match number {
        Number::Position(i) => placement.translation[i] = value,
        Number::Rotation(i) => {
            placement.rotation_deg[i] = value;
            placement = turned_about(middle, &instance.placement, placement);
        }
        _ => return Vec::new(),
    }
    moved_instance(instance, placement)
}

/// The edit typing `number` of a placed part or a joint as `expression`, `None` for a plain
/// value. No edit for other items: a pattern takes its numbers through
/// [`ItemTool::with_pattern_number`].
#[must_use]
pub fn with_expression(
    item: &DraftItem,
    number: Number,
    expression: Option<Expression>,
) -> Option<AssemblyTransaction> {
    match item {
        DraftItem::Instance(instance) => Some(AssemblyTransaction::EditInstance {
            id: instance.id,
            change: InstanceChange::SetExpression(number, expression),
        }),
        DraftItem::Joint(joint) => Some(edit_joint(
            joint,
            JointChange::SetExpression(number, expression),
        )),
        DraftItem::Pattern(_) | DraftItem::MotionLink(_) | DraftItem::Explosion(_) => None,
    }
}

impl ItemTool<'_> {
    /// The instance of the open Insert, Move or Parameters dialog.
    #[must_use]
    pub fn instance(&self) -> Option<&Instance> {
        match &self.draft()?.draft.item {
            DraftItem::Instance(instance) => Some(instance),
            _ => None,
        }
    }

    /// The edit grounding the part of the open dialog, or letting it move again.
    #[must_use]
    pub fn ground_toggled(&self) -> Vec<AssemblyTransaction> {
        self.instance().map_or_else(Vec::new, |instance| {
            edit_instance(
                instance.id,
                [InstanceChange::SetGrounded(!instance.grounded)],
            )
        })
    }

    /// The edits putting the part of the open dialog back at `start`, where a drag found it, with
    /// the expressions it stored values in place of. None when the drag changed nothing.
    #[must_use]
    pub fn drag_taken_back(&self, start: Placement) -> Vec<AssemblyTransaction> {
        let (Some(draft), Some(instance)) = (self.draft(), self.instance()) else {
            return Vec::new();
        };
        let before = draft
            .draft
            .history
            .last()
            .and_then(|checkpoint| match &checkpoint.snapshot {
                DraftItem::Instance(before) if before.id == instance.id => {
                    Some(before.expressions.clone())
                }
                _ => None,
            })
            .unwrap_or_default();
        if instance.placement == start && before == instance.expressions {
            return Vec::new();
        }
        let back = MovedNumbers::between(&instance.placement, &start);
        let restored = before
            .iter()
            .map(|(number, expression)| {
                InstanceChange::SetExpression(*number, Some(expression.clone()))
            })
            .chain((!back.is_empty()).then_some(InstanceChange::MoveNumbers(back)));
        edit_instance(instance.id, restored)
    }

    /// What a drag shows: `items`, those it moves, after `edits`, with the joints and parts that
    /// `edits` change beside them.
    #[must_use]
    pub fn dragged(
        &self,
        mut items: Vec<DraftItem>,
        edits: Vec<AssemblyTransaction>,
    ) -> Vec<DraftItem> {
        for edit in edits {
            let (AssemblyTransaction::EditInstance { id, .. }
            | AssemblyTransaction::EditJoint { id, .. }) = &edit
            else {
                continue;
            };
            if items.iter().all(|item| item.id() != *id) {
                let joint = self.assembly.joint(*id).cloned().map(DraftItem::Joint);
                let instance = || self.assembly.instance(*id).cloned();
                items.extend(joint.or_else(|| instance().map(DraftItem::Instance)));
            }
            for item in &mut items {
                item.apply_edit(edit.clone());
            }
        }
        items
    }
}

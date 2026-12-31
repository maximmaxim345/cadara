//! Joint inputs follow the ordered snap frames, including a flip chosen by
//! the caller. Driving a joint only changes a free, literal motion.
use super::super::wire::assembly_edit::{Axis, Bound, Field, Kind, SnapSide};
use super::{problem, target, Dialog, DraftItem, Edit, Error, ItemTool, Target, Tx, Uuid};
use assembly_module::{
    joint::{Joint, JointAxis, JointChange, JointKind, Snap},
    number::{axis_index, Number},
    tool::joint::{edit_joint, JointDialog, SnapField},
};
use modeling_module::{operation::pattern::WorldAxis, snap::SnapGeometry};

const fn kind(value: Kind) -> JointKind {
    match value {
        Kind::Rigid => JointKind::Rigid,
        Kind::Revolute => JointKind::Revolute,
        Kind::Slider => JointKind::Slider,
        Kind::Cylindrical => JointKind::Cylindrical,
        Kind::Planar => JointKind::Planar,
        Kind::Ball => JointKind::Ball,
    }
}

const fn axis(value: Axis) -> JointAxis {
    match value {
        Axis::X => JointAxis::X,
        Axis::Y => JointAxis::Y,
        Axis::Z => JointAxis::Z,
    }
}

pub(super) const fn number(field: Field) -> Number {
    match field {
        Field::AngleDeg => Number::Angle,
        Field::OffsetMm => Number::Offset,
        Field::FirstAcrossMm => Number::Across(0),
        Field::SecondAcrossMm => Number::Across(1),
        Field::TiltDeg => Number::Tilt,
        Field::DirectionDeg => Number::Direction,
    }
}

fn limit(
    joint: &Joint,
    field: Field,
    bound: Bound,
    value: Option<f64>,
) -> Result<JointChange, Error> {
    if !joint.kind.leaves(number(field)) {
        return Err(problem(texts::untranslated(
            "This joint kind has no such motion to limit.",
        )));
    }
    let mut limits = joint.limits;
    let range = match field {
        Field::AngleDeg => &mut limits.angle,
        Field::OffsetMm => &mut limits.offset,
        Field::FirstAcrossMm => &mut limits.across[0],
        Field::SecondAcrossMm => &mut limits.across[1],
        Field::TiltDeg if bound == Bound::Max => {
            limits.tilt = value;
            return Ok(JointChange::SetLimits(limits));
        }
        _ => return Err(Error::Invalid),
    };
    match bound {
        Bound::Min => range.min = value,
        Bound::Max => range.max = value,
    }
    if range.min.zip(range.max).is_some_and(|(lo, hi)| lo > hi) {
        return Err(problem(texts::untranslated(
            "The minimum cannot exceed the maximum. Adjust the opposite bound first.",
        )));
    }
    Ok(JointChange::SetLimits(limits))
}

fn drive(joint: &Joint, field: Field, value: f64) -> Result<JointChange, Error> {
    let n = number(field);
    if !joint.kind.leaves(n) {
        return Err(problem(texts::untranslated(
            "This joint kind does not allow the requested motion.",
        )));
    }
    if joint.expressions.get(n).is_some() {
        return Err(problem(texts::untranslated(
            "A formula controls this motion. Edit its parameters first.",
        )));
    }
    Ok(match n {
        Number::Angle => JointChange::SetAngle(value),
        Number::Offset | Number::Across(_) => {
            let mut offset = joint.offset;
            let axis = match n {
                Number::Across(i) => joint.axis.across()[i],
                _ => joint.axis,
            };
            offset[axis_index(axis)] = value;
            JointChange::SetOffset(offset)
        }
        Number::Tilt | Number::Direction => {
            let mut swing = joint.swing;
            if n == Number::Tilt {
                swing.tilt_deg = value;
            } else {
                swing.direction_deg = value;
            }
            JointChange::SetSwing(swing)
        }
        _ => return Err(Error::Invalid),
    })
}

impl Dialog<'_> {
    pub(super) fn joint_id(&self, t: &Target) -> Result<Uuid, Error> {
        let id = target(t)?;
        let mut found = self.assembly.joints().iter().filter(|j| j.id == id);
        found.next().ok_or(Error::Stale)?;
        if found.next().is_some() {
            return Err(Error::Invalid);
        }
        Ok(id)
    }

    fn pick(
        &mut self,
        dialog: &mut JointDialog,
        field: SnapField,
        part: &Target,
    ) -> Result<(), Error> {
        let instance = self.instance(part)?.id;
        let snap = self
            .snaps
            .iter()
            .find(|s| s.instance == instance)
            .cloned()
            .unwrap_or_else(|| {
                Snap::new(instance, SnapGeometry::Origin { axis: WorldAxis::Z }, None)
            });
        let changes = self
            .tool()
            .pick_snap(dialog, Some(&self.built.model), field, snap)
            .map_err(|_| {
                problem(texts::untranslated(
                    "Pick snaps on two different placements.",
                ))
            })?;
        self.edit(changes);
        Ok(())
    }

    fn new_joint(
        &mut self,
        dialog: &mut JointDialog,
        id: Uuid,
        first: &Target,
        second: &Target,
    ) -> Result<(), Error> {
        self.check_new(id)?;
        let mut joint = self.tool().new_joint(&[]).ok_or_else(|| {
            problem(texts::untranslated(
                "Place two parts before adding a joint.",
            ))
        })?;
        joint.id = id;
        self.session(ItemTool::open(DraftItem::Joint(joint), true, false));
        self.pick(dialog, SnapField::First, first)?;
        self.pick(dialog, SnapField::Second, second)
    }

    pub(super) fn prepare_joint(&mut self, edit: &Edit, new_id: Uuid) -> Result<Uuid, Error> {
        let mut dialog = JointDialog::default();
        let joint = match edit {
            Edit::CreateJoint {
                first,
                second,
                kind: k,
                axis: a,
                flip,
                ..
            } => {
                self.new_joint(&mut dialog, new_id, first, second)?;
                self.edit(self.tool().with_kind(kind(*k)));
                self.edit(self.tool().with_axis(&mut dialog, axis(*a)));
                if self.tool().joint().ok_or(Error::Failed)?.flip != *flip {
                    self.edit(self.tool().flipped(&mut dialog));
                }
                return Ok(new_id);
            }
            Edit::RepickSnap { joint, .. }
            | Edit::SetAxis { joint, .. }
            | Edit::FlipJoint { joint }
            | Edit::ChangeJointKind { joint, .. }
            | Edit::SetLimit { joint, .. }
            | Edit::ClearLimit { joint, .. }
            | Edit::DriveJoint { joint, .. } => joint,
            _ => return Err(Error::Invalid),
        };
        let id = self.joint_id(joint)?;
        self.session(
            self.tool()
                .open_joint(id, Some(self.built))
                .ok_or(Error::Stale)?,
        );
        if let Edit::RepickSnap { side, instance, .. } = edit {
            let field = match side {
                SnapSide::First => SnapField::First,
                SnapSide::Second => SnapField::Second,
            };
            // Repicking one side preserves the existing motion settings.
            dialog.axis_chosen = true;
            dialog.flip_chosen = true;
            self.pick(&mut dialog, field, instance)?;
            return Ok(id);
        }
        let tool = self.tool();
        let current = tool.joint().ok_or(Error::Failed)?;
        let changes: Vec<Tx> = match edit {
            Edit::ChangeJointKind { kind: k, .. } => tool.with_kind(kind(*k)),
            Edit::SetAxis { axis: a, .. } => tool.with_axis(&mut dialog, axis(*a)),
            Edit::FlipJoint { .. } => tool.flipped(&mut dialog),
            Edit::SetLimit {
                field,
                bound,
                value,
                ..
            } => vec![edit_joint(
                current,
                limit(current, *field, *bound, Some(*value))?,
            )],
            Edit::ClearLimit { field, bound, .. } => {
                vec![edit_joint(current, limit(current, *field, *bound, None)?)]
            }
            Edit::DriveJoint { field, value, .. } => {
                vec![edit_joint(current, drive(current, *field, *value)?)]
            }
            _ => return Err(Error::Invalid),
        };
        self.edit(changes);
        Ok(id)
    }
}

impl Dialog<'_> {
    pub(super) fn new_link(
        &mut self,
        id: Uuid,
        sides: &[super::super::wire::assembly_edit::Side; 2],
        reversed: bool,
    ) -> Result<(), Error> {
        self.check_new(id)?;
        let mut link = self.tool().new_link(&[], Some(self.built)).ok_or_else(|| {
            problem(texts::untranslated(
                "Link two free motions in an assembly that solves its joints together.",
            ))
        })?;
        link.id = id;
        self.session(ItemTool::open(DraftItem::MotionLink(link), true, false));
        for (index, side) in sides.iter().enumerate() {
            let joint = self.joint_id(&side.joint)?;
            let n = number(side.field);
            if !self
                .assembly
                .joint(joint)
                .is_some_and(|j| j.motions().contains(&n))
                || self.built.stands(joint).is_none()
            {
                return Err(problem(texts::untranslated(
                    "Choose the free turn or slide of a solved joint.",
                )));
            }
            let picked = self
                .tool()
                .pick_linked(index, joint, Some(self.built))
                .map_err(|_| problem(texts::untranslated("Choose two different free motions.")))?;
            self.edit(picked);
            self.edit(self.tool().with_linked_number(index, n, Some(self.built)));
        }
        for (index, side) in sides.iter().enumerate() {
            self.edit(self.tool().with_per(index, side.per, Some(self.built)));
        }
        let motion = &self.tool().motion_link().ok_or(Error::Failed)?.motion;
        if motion.reversed != reversed {
            self.edit(self.tool().link_reversed(Some(self.built)));
        }
        Ok(())
    }
}

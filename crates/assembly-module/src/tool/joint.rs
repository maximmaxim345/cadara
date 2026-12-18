//! The Joint dialog without UI: its snap inputs, its motion axis and its default name.

use crate::assembly::{Assembly, AssemblyTransaction};
use crate::joint::{Joint, JointAxis, JointChange, JointKind, Snap};
use crate::number::axis_index;
use modeling_module::snap::SnapGeometry;

/// A snap input of the Joint dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapField {
    First,
    Second,
}

impl SnapField {
    /// The field of a joint's snap at `index`, 0 for the first.
    #[must_use]
    pub const fn at(index: usize) -> Self {
        if index == 0 {
            Self::First
        } else {
            Self::Second
        }
    }

    /// What the Joints row and the Joint dialog say when the build found this snap by its position.
    #[must_use]
    pub fn found_by_position(self) -> String {
        format!("{} was found by its position, check it.", self.label())
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::First => "Snap 1",
            Self::Second => "Snap 2",
        }
    }

    #[must_use]
    pub const fn prompt(self) -> &'static str {
        match self {
            Self::First => "Click a face, edge or circle on the first part.",
            Self::Second => "Click a face, edge or circle on the part to join it to.",
        }
    }

    #[must_use]
    pub fn snap(self, joint: &Joint) -> Option<&Snap> {
        match self {
            Self::First => joint.first.as_deref(),
            Self::Second => joint.second.as_deref(),
        }
    }

    /// The change putting `snap` into this field.
    #[must_use]
    pub fn change(self, snap: Option<Snap>) -> JointChange {
        let snap = snap.map(Box::new);
        match self {
            Self::First => JointChange::SetFirst(snap),
            Self::Second => JointChange::SetSecond(snap),
        }
    }

    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::First => Self::Second,
            Self::Second => Self::First,
        }
    }
}

/// The joint axis a snap gets unless the user chose one: along an edge for edge and vertex snaps.
#[must_use]
pub const fn default_axis(snap: &Snap) -> JointAxis {
    match snap.at {
        SnapGeometry::EdgeMidpoint(_) | SnapGeometry::Vertex { .. } => JointAxis::Y,
        _ => JointAxis::Z,
    }
}

/// The changes moving `joint` onto `axis`, its offset along the old axis carried over to the new one.
#[must_use]
pub const fn switch_axis(joint: &Joint, axis: JointAxis) -> [JointChange; 2] {
    let mut offset = [0.0; 3];
    offset[axis_index(axis)] = joint.offset[axis_index(joint.axis)];
    [JointChange::SetAxis(axis), JointChange::SetOffset(offset)]
}

#[must_use]
pub const fn kind_label(kind: JointKind) -> &'static str {
    match kind {
        JointKind::Rigid => "Rigid",
        JointKind::Revolute => "Revolute",
        JointKind::Slider => "Slider",
        JointKind::Cylindrical => "Cylindrical",
    }
}

/// The `N` of a joint named `<Kind> N`.
#[must_use]
pub fn joint_number(name: &str, kind: JointKind) -> Option<u32> {
    name.strip_prefix(kind_label(kind))?
        .strip_prefix(' ')?
        .parse()
        .ok()
}

/// `<Kind> N`, numbered past every joint of `assembly` already named `<Kind> N`.
#[must_use]
pub fn next_joint_name(assembly: &Assembly, kind: JointKind) -> String {
    let label = kind_label(kind);
    let last = assembly
        .joints()
        .iter()
        .filter_map(|j| joint_number(&j.name, kind))
        .max()
        .unwrap_or(0);
    format!("{label} {}", last + 1)
}

#[must_use]
pub const fn edit_joint(joint: &Joint, change: JointChange) -> AssemblyTransaction {
    AssemblyTransaction::EditJoint {
        id: joint.id,
        change,
    }
}

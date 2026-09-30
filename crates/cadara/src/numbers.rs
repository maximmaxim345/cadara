//! Labelled numeric inputs of the step dialogs, with their units.

use modeling_module::operation::{
    extrude::ExtrudeExtent, hole::HoleKind, pattern::Pattern, ModelingOperation,
};

/// One numeric input of a step dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Number {
    Depth,
    Radius,
    Distance,
    Thickness,
    Diameter,
    Angle,
    Offset,
    Count,
    Spacing,
    X,
    Y,
    Z,
    RotateX,
    RotateY,
    RotateZ,
    /// A joint's turn about its snap axis.
    JointAngle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Millimeter,
    Degree,
    /// A plain number of instances.
    Count,
}

impl Number {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Depth => "Depth",
            Self::Radius => "Radius",
            Self::Distance => "Distance",
            Self::Thickness => "Thickness",
            Self::Diameter => "Diameter",
            Self::Angle | Self::JointAngle => "Angle",
            Self::Offset => "Offset",
            Self::Count => "Count",
            Self::Spacing => "Spacing",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::RotateX => "Rotate X",
            Self::RotateY => "Rotate Y",
            Self::RotateZ => "Rotate Z",
        }
    }

    pub const fn unit(self) -> Unit {
        match self {
            Self::Angle | Self::RotateX | Self::RotateY | Self::RotateZ | Self::JointAngle => {
                Unit::Degree
            }
            Self::Count => Unit::Count,
            Self::Spacing
            | Self::Depth
            | Self::Radius
            | Self::Distance
            | Self::Thickness
            | Self::Diameter
            | Self::Offset
            | Self::X
            | Self::Y
            | Self::Z => Unit::Millimeter,
        }
    }

    /// The inputs a step dialog shows, in order.
    pub const fn of(operation: &ModelingOperation) -> &'static [Self] {
        match operation {
            ModelingOperation::Extrude(e) => match e.extent {
                ExtrudeExtent::Blind { .. } | ExtrudeExtent::Symmetric { .. } => &[Self::Depth],
                _ => &[],
            },
            ModelingOperation::Fillet(_) => &[Self::Radius],
            ModelingOperation::Chamfer(_) => &[Self::Distance],
            ModelingOperation::Shell(_) => &[Self::Thickness],
            ModelingOperation::Hole(h) => match h.extent {
                ExtrudeExtent::Blind { .. } => &[Self::Diameter, Self::Depth],
                _ => &[Self::Diameter],
            },
            ModelingOperation::Revolve(_) => &[Self::Angle],
            ModelingOperation::Datum(_) => &[Self::Offset],
            ModelingOperation::Pattern(Pattern::Linear { .. }) => &[Self::Count, Self::Spacing],
            ModelingOperation::Pattern(Pattern::Circular { .. }) => &[Self::Count, Self::Angle],
            ModelingOperation::Insert(_) => &[
                Self::X,
                Self::Y,
                Self::Z,
                Self::RotateX,
                Self::RotateY,
                Self::RotateZ,
            ],
            ModelingOperation::Joint(_) => &[Self::Offset, Self::JointAngle],
            _ => &[],
        }
    }

    /// The value this input shows for the operation.
    pub const fn get(self, operation: &ModelingOperation) -> Option<f64> {
        match (self, operation) {
            (Self::Depth, ModelingOperation::Extrude(e)) => match e.extent {
                ExtrudeExtent::Blind { depth } | ExtrudeExtent::Symmetric { depth } => Some(depth),
                _ => None,
            },
            (Self::Depth, ModelingOperation::Hole(h)) => match h.extent {
                ExtrudeExtent::Blind { depth } => Some(depth),
                _ => None,
            },
            (Self::Radius, ModelingOperation::Fillet(f)) => Some(f.radius),
            (Self::Distance, ModelingOperation::Chamfer(c)) => Some(c.distance),
            (Self::Thickness, ModelingOperation::Shell(s)) => Some(s.thickness.abs()),
            (Self::Diameter, ModelingOperation::Hole(h)) => match h.kind {
                HoleKind::Simple { diameter }
                | HoleKind::Counterbore { diameter, .. }
                | HoleKind::Countersink { diameter, .. } => Some(diameter),
            },
            (Self::Angle, ModelingOperation::Revolve(r)) => Some(r.angle.to_degrees()),
            (Self::Offset, ModelingOperation::Datum(d)) => Some(d.offset),
            (
                Self::Count,
                ModelingOperation::Pattern(
                    Pattern::Linear { count, .. } | Pattern::Circular { count, .. },
                ),
            ) => Some(*count as f64),
            (Self::Spacing, ModelingOperation::Pattern(Pattern::Linear { spacing, .. })) => {
                Some(*spacing)
            }
            (Self::Angle, ModelingOperation::Pattern(Pattern::Circular { angle, .. })) => {
                Some(angle.to_degrees())
            }
            (Self::Offset, ModelingOperation::Joint(j)) => Some(j.offset[2]),
            (Self::JointAngle, ModelingOperation::Joint(j)) => Some(j.angle_deg),
            (_, ModelingOperation::Insert(insert)) => match self.placement_index() {
                Some(i) if i < 3 => Some(insert.placement.translation[i]),
                Some(i) => Some(insert.placement.rotation_deg[i - 3]),
                None => None,
            },
            _ => None,
        }
    }

    /// Writes a parsed value into the operation.
    pub const fn set(self, operation: &mut ModelingOperation, value: f64) {
        match (self, operation) {
            (Self::Depth, ModelingOperation::Extrude(e)) => match &mut e.extent {
                ExtrudeExtent::Blind { depth } | ExtrudeExtent::Symmetric { depth } => {
                    *depth = value;
                }
                _ => {}
            },
            (Self::Depth, ModelingOperation::Hole(h)) => {
                if let ExtrudeExtent::Blind { depth } = &mut h.extent {
                    *depth = value;
                }
            }
            (Self::Radius, ModelingOperation::Fillet(f)) => f.radius = value,
            (Self::Distance, ModelingOperation::Chamfer(c)) => c.distance = value,
            // The field shows the wall size, the sign keeps the direction.
            (Self::Thickness, ModelingOperation::Shell(s)) => {
                s.thickness = value.copysign(s.thickness);
            }
            (Self::Diameter, ModelingOperation::Hole(h)) => match &mut h.kind {
                HoleKind::Simple { diameter }
                | HoleKind::Counterbore { diameter, .. }
                | HoleKind::Countersink { diameter, .. } => *diameter = value,
            },
            (Self::Angle, ModelingOperation::Revolve(r)) => r.angle = value.to_radians(),
            (Self::Offset, ModelingOperation::Datum(d)) => d.offset = value,
            // Parsing only accepts whole counts from 2 up.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            (
                Self::Count,
                ModelingOperation::Pattern(
                    Pattern::Linear { count, .. } | Pattern::Circular { count, .. },
                ),
            ) => *count = value as u32,
            (Self::Spacing, ModelingOperation::Pattern(Pattern::Linear { spacing, .. })) => {
                *spacing = value;
            }
            (Self::Angle, ModelingOperation::Pattern(Pattern::Circular { angle, .. })) => {
                *angle = value.to_radians();
            }
            (Self::Offset, ModelingOperation::Joint(j)) => j.offset[2] = value,
            (Self::JointAngle, ModelingOperation::Joint(j)) => j.angle_deg = value,
            (_, ModelingOperation::Insert(insert)) => match self.placement_index() {
                Some(i) if i < 3 => insert.placement.translation[i] = value,
                Some(i) => insert.placement.rotation_deg[i - 3] = value,
                None => {}
            },
            _ => {}
        }
    }

    /// Position in an insert's placement: X, Y, Z, then the rotations.
    const fn placement_index(self) -> Option<usize> {
        match self {
            Self::X => Some(0),
            Self::Y => Some(1),
            Self::Z => Some(2),
            Self::RotateX => Some(3),
            Self::RotateY => Some(4),
            Self::RotateZ => Some(5),
            _ => None,
        }
    }

    /// Parses the field text, `None` when it is not an accepted value.
    pub fn parse(self, input: &str) -> Option<f64> {
        let value = match self.unit() {
            Unit::Millimeter => crate::dialogs::parse_length(input)?,
            Unit::Degree => {
                let t = input.trim();
                let t = t
                    .strip_suffix("deg")
                    .or_else(|| t.strip_suffix('\u{b0}'))
                    .unwrap_or(t);
                t.trim().parse::<f64>().ok()?
            }
            Unit::Count => f64::from(input.trim().parse::<u32>().ok()?),
        };
        let valid = match self {
            Self::Depth | Self::Spacing => value.abs() > 1e-12,
            Self::Radius | Self::Distance | Self::Thickness | Self::Diameter => value > 1e-12,
            Self::Angle => value.abs() > 1e-12 && value.abs() <= 360.0,
            Self::Offset
            | Self::X
            | Self::Y
            | Self::Z
            | Self::RotateX
            | Self::RotateY
            | Self::RotateZ
            | Self::JointAngle => true,
            Self::Count => value >= 2.0,
        };
        (valid && value.is_finite()).then_some(value)
    }

    /// One line telling what the field accepts.
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Depth | Self::Spacing => "Enter a length other than 0, like 10 or 5 mm.",
            Self::Radius | Self::Distance | Self::Thickness | Self::Diameter => {
                "Enter a length above 0, like 2 or 0.5 mm."
            }
            Self::Angle => "Enter an angle up to 360, like 90 or 180 deg.",
            Self::Offset | Self::X | Self::Y | Self::Z => "Enter a length, like 10 or -5 mm.",
            Self::RotateX | Self::RotateY | Self::RotateZ | Self::JointAngle => {
                "Enter an angle, like 90 or -45 deg."
            }
            Self::Count => "Enter a whole number from 2 up, like 3.",
        }
    }
}

impl Unit {
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Millimeter => "mm",
            Self::Degree => "\u{b0}",
            Self::Count => "total",
        }
    }
}

/// A value for a dialog field with 2 decimals, trailing zeros trimmed.
pub fn format_value(value: f64) -> String {
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_string()
}

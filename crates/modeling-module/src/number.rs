//! Labelled numeric inputs of the steps, with their units.

use crate::operation::sketch::SketchConstraint;
use crate::operation::sketch_pattern::PatternValue;
use crate::operation::{
    extrude::ExtrudeExtent, hole::HoleKind, move_body::MoveBody, pattern::Pattern,
    sweep::SweepOrientation, ModelingOperation,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// One numeric input of a step dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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
    /// A reference image's size across.
    Width,
    /// A reference image's turn in its plane.
    Rotation,
    Opacity,
    /// A sweep's taper angle.
    Taper,
    /// A sweep's twist angle.
    Twist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Millimeter,
    Degree,
    /// A plain number of instances.
    Count,
    /// A plain share from 0 to 100.
    Percent,
}

impl Number {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Depth => "Depth",
            Self::Radius => "Radius",
            Self::Distance => "Distance",
            Self::Thickness => "Thickness",
            Self::Diameter => "Diameter",
            Self::Angle => "Angle",
            Self::Offset => "Offset",
            Self::Count => "Count",
            Self::Spacing => "Spacing",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::RotateX => "Rotate X",
            Self::RotateY => "Rotate Y",
            Self::RotateZ => "Rotate Z",
            Self::Width => "Width",
            Self::Rotation => "Rotation",
            Self::Opacity => "Opacity",
            Self::Taper => "Taper angle",
            Self::Twist => "Twist angle",
        }
    }

    #[must_use]
    pub const fn unit(self) -> Unit {
        match self {
            Self::Angle
            | Self::RotateX
            | Self::RotateY
            | Self::RotateZ
            | Self::Rotation
            | Self::Taper
            | Self::Twist => Unit::Degree,
            Self::Count => Unit::Count,
            Self::Opacity => Unit::Percent,
            Self::Spacing
            | Self::Depth
            | Self::Radius
            | Self::Distance
            | Self::Thickness
            | Self::Diameter
            | Self::Offset
            | Self::X
            | Self::Y
            | Self::Z
            | Self::Width => Unit::Millimeter,
        }
    }

    /// The inputs a step dialog shows, in order.
    #[must_use]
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
            ModelingOperation::Sweep(s) => match (&s.guide, s.orientation) {
                (Some(_), _) => &[],
                (None, SweepOrientation::Perpendicular) => &[Self::Taper, Self::Twist],
                (None, SweepOrientation::Parallel) => &[Self::Taper],
            },
            ModelingOperation::Datum(_) => &[Self::Offset],
            ModelingOperation::Pattern(Pattern::Linear { .. }) => &[Self::Count, Self::Spacing],
            ModelingOperation::Pattern(Pattern::Circular { .. }) => &[Self::Count, Self::Angle],
            ModelingOperation::Move(_) => &[
                Self::X,
                Self::Y,
                Self::Z,
                Self::RotateX,
                Self::RotateY,
                Self::RotateZ,
            ],
            ModelingOperation::ReferenceImage(_) => {
                &[Self::X, Self::Y, Self::Rotation, Self::Width, Self::Opacity]
            }
            _ => &[],
        }
    }

    /// The value this input shows for the operation.
    #[must_use]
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
            (Self::Taper, ModelingOperation::Sweep(s)) => Some(s.taper.to_degrees()),
            (Self::Twist, ModelingOperation::Sweep(s)) => Some(s.twist.to_degrees()),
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
            (Self::X, ModelingOperation::ReferenceImage(i)) => Some(i.center[0]),
            (Self::Y, ModelingOperation::ReferenceImage(i)) => Some(i.center[1]),
            (Self::Rotation, ModelingOperation::ReferenceImage(i)) => Some(i.rotation_deg),
            (Self::Width, ModelingOperation::ReferenceImage(i)) => Some(i.width),
            (Self::Opacity, ModelingOperation::ReferenceImage(i)) => Some(i.opacity),
            (_, ModelingOperation::Move(MoveBody { placement, .. })) => {
                match self.placement_index() {
                    Some(i) if i < 3 => Some(placement.translation[i]),
                    Some(i) => Some(placement.rotation_deg[i - 3]),
                    None => None,
                }
            }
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
            (Self::Taper, ModelingOperation::Sweep(s)) => s.taper = value.to_radians(),
            (Self::Twist, ModelingOperation::Sweep(s)) => s.twist = value.to_radians(),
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
            (Self::X, ModelingOperation::ReferenceImage(i)) => i.center[0] = value,
            (Self::Y, ModelingOperation::ReferenceImage(i)) => i.center[1] = value,
            (Self::Rotation, ModelingOperation::ReferenceImage(i)) => i.rotation_deg = value,
            (Self::Width, ModelingOperation::ReferenceImage(i)) => i.width = value,
            (Self::Opacity, ModelingOperation::ReferenceImage(i)) => i.opacity = value,
            (_, ModelingOperation::Move(MoveBody { placement, .. })) => {
                match self.placement_index() {
                    Some(i) if i < 3 => placement.translation[i] = value,
                    Some(i) => placement.rotation_deg[i - 3] = value,
                    None => {}
                }
            }
            _ => {}
        }
    }

    /// Position in a move's placement: X, Y, Z, then the rotations.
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

    /// Whether the input takes `value`, in its [`Unit`].
    #[must_use]
    pub fn accepts(self, value: f64) -> bool {
        match self {
            Self::Depth | Self::Spacing => value.abs() > 1e-12,
            Self::Radius | Self::Distance | Self::Thickness | Self::Diameter | Self::Width => {
                value > 1e-12
            }
            Self::Opacity => (0.0..=100.0).contains(&value),
            Self::Angle => value.abs() > 1e-12 && value.abs() <= 360.0,
            Self::Taper => value.abs() < 89.0 + 1e-9,
            Self::Offset
            | Self::X
            | Self::Y
            | Self::Z
            | Self::RotateX
            | Self::RotateY
            | Self::RotateZ
            | Self::Rotation
            | Self::Twist => true,
            Self::Count => value >= 2.0 && value.fract() == 0.0,
        }
    }

    /// One line telling what the field accepts.
    #[must_use]
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Depth | Self::Spacing => "Enter a length other than 0, like 10 or 5 mm.",
            Self::Radius | Self::Distance | Self::Thickness | Self::Diameter | Self::Width => {
                "Enter a length above 0, like 2 or 0.5 mm."
            }
            Self::Opacity => "Enter a share from 0 to 100, like 50.",
            Self::Angle => "Enter an angle up to 360, like 90 or 180 deg.",
            Self::Taper => "Enter an angle from -89 to 89, like 5 or -10 deg.",
            Self::Offset | Self::X | Self::Y | Self::Z => "Enter a length, like 10 or -5 mm.",
            Self::RotateX | Self::RotateY | Self::RotateZ | Self::Rotation | Self::Twist => {
                "Enter an angle, like 90 or -45 deg."
            }
            Self::Count => "Enter a whole number from 2 up, like 3.",
        }
    }
}

/// A number of a step that can be typed as an expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Input {
    Number(Number),
    /// The value of a sketch dimension.
    Dimension(Uuid),
    /// How far a sketch sits from its plane.
    SketchOffset,
    /// A value of a sketch pattern.
    SketchPattern {
        pattern: Uuid,
        value: PatternValue,
    },
}

impl Input {
    /// The unit of the input in `operation`, lengths for missing dimensions.
    #[must_use]
    pub fn unit(self, operation: &ModelingOperation) -> Unit {
        match (self, operation) {
            (Self::Number(number), _) => number.unit(),
            (Self::Dimension(id), ModelingOperation::Sketch(sketch))
                if sketch
                    .constraints
                    .iter()
                    .any(|(i, c)| *i == id && matches!(c, SketchConstraint::Angle { .. })) =>
            {
                Unit::Degree
            }
            (Self::SketchPattern { value, .. }, _) => value.number().unit(),
            (Self::Dimension(_) | Self::SketchOffset, _) => Unit::Millimeter,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Number(number) => number.label(),
            Self::Dimension(_) => "Dimension",
            Self::SketchOffset => "Offset",
            Self::SketchPattern { value, .. } => value.label(),
        }
    }

    /// Whether `operation` has this input, which a change of its kind or extent can remove.
    #[must_use]
    pub fn is_in(self, operation: &ModelingOperation) -> bool {
        match (self, operation) {
            (Self::Number(number), operation) => Number::of(operation).contains(&number),
            (Self::Dimension(id), ModelingOperation::Sketch(sketch)) => {
                sketch.constraints.iter().any(|(i, c)| {
                    *i == id
                        && matches!(
                            c,
                            SketchConstraint::Distance { .. }
                                | SketchConstraint::PointLineDistance { .. }
                                | SketchConstraint::Radius { .. }
                                | SketchConstraint::Angle { .. }
                        )
                })
            }
            (Self::SketchOffset, ModelingOperation::Sketch(_)) => true,
            (Self::SketchPattern { pattern, value }, ModelingOperation::Sketch(sketch)) => sketch
                .pattern(pattern)
                .is_some_and(|p| PatternValue::of(&p.kind).contains(&value)),
            _ => false,
        }
    }
}

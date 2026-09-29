//! Labelled numeric inputs of the step dialogs, with their units.

use modeling_module::operation::{extrude::ExtrudeExtent, hole::HoleKind, ModelingOperation};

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Millimeter,
    Degree,
}

impl Number {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Depth => "Depth",
            Self::Radius => "Radius",
            Self::Distance => "Distance",
            Self::Thickness => "Thickness",
            Self::Diameter => "Diameter",
            Self::Angle => "Angle",
            Self::Offset => "Offset",
        }
    }

    pub const fn unit(self) -> Unit {
        match self {
            Self::Angle => Unit::Degree,
            Self::Depth
            | Self::Radius
            | Self::Distance
            | Self::Thickness
            | Self::Diameter
            | Self::Offset => Unit::Millimeter,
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
            _ => {}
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
        };
        let valid = match self {
            Self::Depth => value.abs() > 1e-12,
            Self::Radius | Self::Distance | Self::Thickness | Self::Diameter => value > 1e-12,
            Self::Angle => value.abs() > 1e-12 && value.abs() <= 360.0,
            Self::Offset => true,
        };
        (valid && value.is_finite()).then_some(value)
    }

    /// One line telling what the field accepts.
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Depth => "Enter a length other than 0, like 10 or 5 mm.",
            Self::Radius | Self::Distance | Self::Thickness | Self::Diameter => {
                "Enter a length above 0, like 2 or 0.5 mm."
            }
            Self::Angle => "Enter an angle up to 360, like 90 or 180 deg.",
            Self::Offset => "Enter a length, like 10 or -5 mm.",
        }
    }
}

impl Unit {
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Millimeter => "mm",
            Self::Degree => "\u{b0}",
        }
    }
}

/// A value for a dialog field, without its unit.
pub fn format_value(value: f64) -> String {
    // Adding zero turns a negative zero into a plain one.
    ((value * 1e4).round() / 1e4 + 0.0).to_string()
}

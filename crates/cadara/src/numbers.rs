//! Labelled numeric inputs of the step dialogs, with their units.

use modeling_module::operation::{extrude::ExtrudeExtent, ModelingOperation};

/// One numeric input of a step dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Number {
    Depth,
    Radius,
    Distance,
    Thickness,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Millimeter,
}

impl Number {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Depth => "Depth",
            Self::Radius => "Radius",
            Self::Distance => "Distance",
            Self::Thickness => "Thickness",
        }
    }

    pub const fn unit(self) -> Unit {
        match self {
            Self::Depth | Self::Radius | Self::Distance | Self::Thickness => Unit::Millimeter,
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
            (Self::Radius, ModelingOperation::Fillet(f)) => Some(f.radius),
            (Self::Distance, ModelingOperation::Chamfer(c)) => Some(c.distance),
            (Self::Thickness, ModelingOperation::Shell(s)) => Some(s.thickness.abs()),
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
            (Self::Radius, ModelingOperation::Fillet(f)) => f.radius = value,
            (Self::Distance, ModelingOperation::Chamfer(c)) => c.distance = value,
            // The field shows the wall size, the sign keeps the direction.
            (Self::Thickness, ModelingOperation::Shell(s)) => {
                s.thickness = value.copysign(s.thickness);
            }
            _ => {}
        }
    }

    /// Parses the field text, `None` when it is not an accepted value.
    pub fn parse(self, input: &str) -> Option<f64> {
        let value = match self.unit() {
            Unit::Millimeter => crate::dialogs::parse_length(input)?,
        };
        let valid = match self {
            Self::Depth => value.abs() > 1e-12,
            Self::Radius | Self::Distance | Self::Thickness => value > 1e-12,
        };
        (valid && value.is_finite()).then_some(value)
    }

    /// One line telling what the field accepts.
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Depth => "Enter a length other than 0, like 10 or 5 mm.",
            Self::Radius | Self::Distance | Self::Thickness => {
                "Enter a length above 0, like 2 or 0.5 mm."
            }
        }
    }
}

impl Unit {
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Millimeter => "mm",
        }
    }
}

/// A value for a dialog field, without its unit.
pub fn format_value(value: f64) -> String {
    // Adding zero turns a negative zero into a plain one.
    ((value * 1e4).round() / 1e4 + 0.0).to_string()
}

//! Part edits use the units of the model, independent of document settings.
use super::sketch_edit::{coordinate, length, text, Plane, Target};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Add,
    Subtract,
    NewBody,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Mm,
    Deg,
    Scalar,
    Count,
    Percent,
    Turns,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Extrude {
        name: String,
        sketch: Target,
        mode: Mode,
        depth_mm: f64,
        #[serde(default)]
        symmetric: bool,
        #[serde(default)]
        taper_deg: f64,
    },
    Revolve {
        name: String,
        sketch: Target,
        mode: Mode,
        axis: Axis,
        angle_deg: f64,
        #[serde(default)]
        symmetric: bool,
    },
    ThroughHole {
        name: String,
        plane: Plane,
        centers_mm: Vec<[f64; 2]>,
        diameter_mm: f64,
    },
    Number {
        step: Target,
        field: Field,
        unit: Unit,
        value: f64,
        #[serde(default)]
        replace_expression: bool,
    },
    Expression {
        step: Target,
        field: Field,
        unit: Unit,
        expression: String,
    },
    Rename {
        step: Target,
        name: String,
    },
    Suppress {
        step: Target,
        suppressed: bool,
    },
    Remove {
        step: Target,
    },
    Reorder {
        step: Target,
        before: Option<Target>,
    },
    Group {
        steps: Vec<Target>,
        name: String,
    },
    Ungroup {
        folder: Target,
    },
    RenameFolder {
        folder: Target,
        name: String,
    },
    AddParameter {
        name: String,
        expression: String,
    },
    EditParameter {
        parameter: Target,
        expression: String,
    },
    RenameParameter {
        parameter: Target,
        name: String,
    },
    RemoveParameter {
        parameter: Target,
    },
}

impl Edit {
    #[must_use]
    pub fn valid(&self) -> bool {
        self.clone().resolve(|_| Some(Uuid::max()))
    }

    pub fn resolve(&mut self, mut resolve: impl FnMut(&str) -> Option<Uuid>) -> bool {
        let resolve = &mut resolve;
        match self {
            Self::Extrude {
                name,
                sketch,
                depth_mm,
                symmetric,
                taper_deg,
                ..
            } => {
                text(name)
                    && sketch.resolve(resolve)
                    && length(depth_mm.abs())
                    && (!*symmetric || *depth_mm > 0.)
                    && taper_deg.abs() < 90.
                    && (!*symmetric || *taper_deg == 0.)
            }
            Self::Revolve {
                name,
                sketch,
                angle_deg,
                ..
            } => text(name) && sketch.resolve(resolve) && (0.001..=360.).contains(&angle_deg.abs()),
            Self::ThroughHole {
                name,
                centers_mm,
                diameter_mm,
                ..
            } => {
                text(name)
                    && (1..=64).contains(&centers_mm.len())
                    && centers_mm.iter().flatten().copied().all(coordinate)
                    && length(*diameter_mm)
            }
            Self::Number { step, value, .. } => step.resolve(resolve) && coordinate(*value),
            Self::Expression {
                step, expression, ..
            }
            | Self::EditParameter {
                parameter: step,
                expression,
            } => step.resolve(resolve) && text(expression),
            Self::Rename { step, name }
            | Self::RenameFolder { folder: step, name }
            | Self::RenameParameter {
                parameter: step,
                name,
            } => step.resolve(resolve) && text(name),
            Self::Suppress { step, .. }
            | Self::Remove { step }
            | Self::Ungroup { folder: step }
            | Self::RemoveParameter { parameter: step } => step.resolve(resolve),
            Self::Reorder { step, before } => {
                step.resolve(resolve) && before.as_mut().is_none_or(|t| t.resolve(resolve))
            }
            Self::Group { steps, name } => {
                text(name)
                    && (1..=256).contains(&steps.len())
                    && steps.iter_mut().all(|t| t.resolve(resolve))
            }
            Self::AddParameter { name, expression } => text(name) && text(expression),
        }
    }
}

macro_rules! fields {
    ($($name:ident),*)=>{
        #[derive(Clone,Copy,Debug,PartialEq,Eq,Deserialize,Serialize)]
        #[serde(rename_all="snake_case")]
        pub enum Field { $($name),* }
        impl Field {
            pub const ALL:&'static [Self] = &[$(Self::$name),*];
        }
    };
}

fields!(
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
    Width,
    Rotation,
    Opacity,
    HoleDepth,
    CounterboreDiameter,
    CounterboreDepth,
    CountersinkDiameter,
    CountersinkAngle,
    TipAngle,
    FromEdge1,
    FromEdge2,
    SecondAngle,
    Taper,
    Twist,
    DatumAngle,
    Revolutions,
    Pitch,
    Height,
    SectionSize,
    Share,
    AcrossFlats,
    AcrossFlat,
    Turn,
    Travel,
    DraftAngle,
    EndRadius,
    SecondDistance,
    ChamferAngle,
    LipHeight,
    LipThickness,
    Gap,
    SnapSize,
    BendRadius,
    Length,
    BendAngle,
    StartInset,
    EndInset,
    ReliefWidth,
    ReliefDepth,
    CornerGap,
    Relief,
    StartWeight,
    EndWeight,
    Factor,
    FromEnd,
    Around,
    Teeth,
    Module,
    Back,
    Play,
    ThreadLength,
    SecondCount,
    SecondSpacing
);

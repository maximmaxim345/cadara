//! Commands on one Assembly document. Targets always name direct items of that
//! assembly, except for the source document of an insertion.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(untagged, deny_unknown_fields)]
pub enum Target {
    Id(Uuid),
    Named {
        #[serde(rename = "ref")]
        alias: String,
    },
}

impl Target {
    #[must_use]
    pub const fn id(&self) -> Option<Uuid> {
        match self {
            Self::Id(id) => Some(*id),
            Self::Named { .. } => None,
        }
    }

    fn valid(&self) -> bool {
        match self {
            Self::Id(id) => !id.is_nil(),
            Self::Named { alias } => {
                (1..=64).contains(&alias.len())
                    && alias
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_')
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Rigid,
    Revolute,
    Slider,
    Cylindrical,
    Planar,
    Ball,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    AngleDeg,
    OffsetMm,
    FirstAcrossMm,
    SecondAcrossMm,
    TiltDeg,
    DirectionDeg,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Bound {
    Min,
    Max,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Side {
    pub joint: Target,
    pub field: Field,
    pub per: f64,
}

impl Side {
    fn valid(&self) -> bool {
        matches!(self.field, Field::AngleDeg | Field::OffsetMm)
            && (0.000_001..=1_000_000.).contains(&self.per)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Insert {
        source_document: Target,
        translation_mm: [f64; 3],
        rotation_deg: [f64; 3],
    },
    Move {
        instance: Target,
        translation_mm: Option<[f64; 3]>,
        rotation_deg: Option<[f64; 3]>,
    },
    Ground {
        instance: Target,
        grounded: bool,
    },
    RemoveInstance {
        instance: Target,
    },
    CreateJoint {
        first: Target,
        second: Target,
        kind: Kind,
        axis: Axis,
        flip: bool,
    },
    ChangeJointKind {
        joint: Target,
        kind: Kind,
    },
    SetAxis {
        joint: Target,
        axis: Axis,
    },
    FlipJoint {
        joint: Target,
    },
    SetLimit {
        joint: Target,
        field: Field,
        bound: Bound,
        value: f64,
    },
    ClearLimit {
        joint: Target,
        field: Field,
        bound: Bound,
    },
    DriveJoint {
        joint: Target,
        field: Field,
        value: f64,
        check_pair: Option<[Target; 2]>,
    },
    RemoveJoint {
        joint: Target,
    },
    SolveTogether {
        joint: Target,
    },
    CreateLink {
        sides: [Side; 2],
        reversed: bool,
    },
    ReverseLink {
        link: Target,
    },
    RemoveLink {
        link: Target,
    },
}

const fn size(value: f64) -> bool {
    value.abs() <= 1_000_000.
}

impl Edit {
    fn targets(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::CreateLink { sides, .. } => sides.iter_mut().all(|side| visit(&mut side.joint)),
            Self::ReverseLink { link } | Self::RemoveLink { link } => visit(link),
            Self::Insert {
                source_document, ..
            } => visit(source_document),
            Self::Move { instance, .. }
            | Self::Ground { instance, .. }
            | Self::RemoveInstance { instance } => visit(instance),
            Self::CreateJoint { first, second, .. } => visit(first) && visit(second),
            Self::DriveJoint {
                joint, check_pair, ..
            } => visit(joint) && check_pair.iter_mut().flatten().all(visit),
            Self::ChangeJointKind { joint, .. }
            | Self::SetAxis { joint, .. }
            | Self::FlipJoint { joint }
            | Self::SetLimit { joint, .. }
            | Self::ClearLimit { joint, .. }
            | Self::RemoveJoint { joint }
            | Self::SolveTogether { joint } => visit(joint),
        }
    }

    #[must_use]
    pub fn resolve(&mut self, mut resolve: impl FnMut(&str) -> Option<Uuid>) -> bool {
        self.targets(|target| {
            if let Target::Named { alias } = target {
                let Some(id) = resolve(alias) else {
                    return false;
                };
                *target = Target::Id(id);
            }
            target.valid()
        })
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        if !self.clone().targets(|t| t.valid()) {
            return false;
        }
        match self {
            Self::Insert {
                translation_mm,
                rotation_deg,
                ..
            } => translation_mm.iter().chain(rotation_deg).copied().all(size),
            Self::Move {
                translation_mm,
                rotation_deg,
                ..
            } => {
                (translation_mm.is_some() || rotation_deg.is_some())
                    && translation_mm
                        .iter()
                        .chain(rotation_deg)
                        .flatten()
                        .copied()
                        .all(size)
            }
            Self::CreateJoint { first, second, .. } => first != second,
            Self::CreateLink { sides, .. } => {
                sides.iter().all(Side::valid)
                    && (sides[0].joint != sides[1].joint || sides[0].field != sides[1].field)
            }
            Self::SetLimit { field, value, .. } | Self::DriveJoint { field, value, .. } => {
                size(*value)
                    && (*field != Field::TiltDeg || (0.0..=180.0).contains(value))
                    && !matches!(
                        self,
                        Self::SetLimit {
                            field: Field::DirectionDeg,
                            ..
                        } | Self::SetLimit {
                            field: Field::TiltDeg,
                            bound: Bound::Min,
                            ..
                        }
                    )
            }
            Self::ClearLimit { field, bound, .. } => {
                *field != Field::DirectionDeg && !(*field == Field::TiltDeg && *bound == Bound::Min)
            }
            _ => true,
        }
    }
}

pub const MAX_SAMPLES: usize = 16;

/// Read-only poses always start at the same committed model. No aliases or
/// newly created items can be referenced by this query.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub joint: Uuid,
    pub field: Field,
    pub values: Vec<f64>,
    pub check_pair: Option<[Uuid; 2]>,
}

impl Sample {
    #[must_use]
    pub fn valid(&self) -> bool {
        !self.joint.is_nil()
            && (1..=MAX_SAMPLES).contains(&self.values.len())
            && self
                .values
                .iter()
                .all(|v| size(*v) && (self.field != Field::TiltDeg || (0.0..=180.0).contains(v)))
            && self
                .check_pair
                .is_none_or(|[a, b]| !a.is_nil() && !b.is_nil() && a != b)
    }
}

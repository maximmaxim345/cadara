//! Commands on one Assembly document. Targets always name direct items of that
//! assembly, except for the source document of an insertion.
use super::{sketch_edit::text, Selection, SelectionKind};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use super::sketch_edit::Target;

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    Z,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Bound {
    Min,
    Max,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Side {
    pub joint: Target,
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::schema::linked_field")
    )]
    pub field: Field,
    #[cfg_attr(feature = "schema", schemars(range(min = 0.000_001, max = 1_000_000)))]
    pub per: f64,
}

impl Side {
    fn valid(&self) -> bool {
        matches!(self.field, Field::AngleDeg | Field::OffsetMm)
            && (0.000_001..=1_000_000.).contains(&self.per)
    }
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SnapSide {
    First,
    Second,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Insert {
        source_document: Target,
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        translation_mm: [f64; 3],
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        rotation_deg: [f64; 3],
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::movement))]
    Move {
        instance: Target,
        #[cfg_attr(feature = "schema", schemars(with = "[f64; 3]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        translation_mm: Option<[f64; 3]>,
        #[cfg_attr(feature = "schema", schemars(with = "[f64; 3]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        rotation_deg: Option<[f64; 3]>,
    },
    Ground {
        instance: Target,
        grounded: bool,
    },
    RenameInstance {
        instance: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
    },
    SetOverride {
        instance: Target,
        parameter: Uuid,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        expression: String,
    },
    ResetOverride {
        instance: Target,
        parameter: Uuid,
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
        #[serde(default)]
        #[cfg_attr(
            feature = "schema",
            schemars(schema_with = "crate::schema::joint_picks")
        )]
        picks: Vec<Selection>,
    },
    RepickSnap {
        joint: Target,
        side: SnapSide,
        instance: Target,
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::snap"))]
        picks: Vec<Selection>,
    },
    RenameJoint {
        joint: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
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
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::limit))]
    SetLimit {
        joint: Target,
        #[cfg_attr(
            feature = "schema",
            schemars(schema_with = "crate::schema::limit_field")
        )]
        field: Field,
        bound: Bound,
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))]
        value: f64,
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::limit))]
    ClearLimit {
        joint: Target,
        #[cfg_attr(
            feature = "schema",
            schemars(schema_with = "crate::schema::limit_field")
        )]
        field: Field,
        bound: Bound,
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::drive))]
    DriveJoint {
        joint: Target,
        field: Field,
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))]
        value: f64,
        #[cfg_attr(feature = "schema", schemars(with = "[Target; 2]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        check_pair: Option<[Target; 2]>,
    },
    RemoveJoint {
        joint: Target,
    },
    SolveTogether {
        joint: Target,
    },
    CreateLink {
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        sides: [Side; 2],
        reversed: bool,
    },
    RenameLink {
        link: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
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
    #[must_use]
    pub fn selections(&self) -> &[Selection] {
        match self {
            Self::CreateJoint { picks, .. } | Self::RepickSnap { picks, .. } => picks,
            _ => &[],
        }
    }

    fn targets(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::CreateLink { sides, .. } => sides.iter_mut().all(|side| visit(&mut side.joint)),
            Self::RenameLink { link, .. }
            | Self::ReverseLink { link }
            | Self::RemoveLink { link } => visit(link),
            Self::Insert {
                source_document, ..
            } => visit(source_document),
            Self::Move { instance, .. }
            | Self::RenameInstance { instance, .. }
            | Self::SetOverride { instance, .. }
            | Self::ResetOverride { instance, .. }
            | Self::Ground { instance, .. }
            | Self::RemoveInstance { instance } => visit(instance),
            Self::CreateJoint { first, second, .. } => visit(first) && visit(second),
            Self::DriveJoint {
                joint, check_pair, ..
            } => visit(joint) && check_pair.iter_mut().flatten().all(visit),
            Self::RepickSnap {
                joint, instance, ..
            } => visit(joint) && visit(instance),
            Self::RenameJoint { joint, .. }
            | Self::ChangeJointKind { joint, .. }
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
            Self::RenameInstance { name, .. }
            | Self::RenameJoint { name, .. }
            | Self::RenameLink { name, .. } => text(name),
            Self::SetOverride {
                parameter,
                expression,
                ..
            } => !parameter.is_nil() && text(expression),
            Self::ResetOverride { parameter, .. } => !parameter.is_nil(),
            Self::CreateJoint {
                first,
                second,
                picks,
                ..
            } => first != second && valid_picks(picks, &[first, second]),
            Self::RepickSnap {
                instance, picks, ..
            } => valid_picks(picks, &[instance]),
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

// A pick is for one side only. Never fall back to an origin for a mismatched path.
fn valid_picks(picks: &[Selection], instances: &[&Target]) -> bool {
    picks.len() <= instances.len()
        && picks.iter().all(|pick| {
            !pick.snapshot.is_nil()
                && !pick.document.is_nil()
                && !pick.id.is_nil()
                && matches!(pick.kind, SelectionKind::Face | SelectionKind::Edge)
                && matches!(pick.path.as_slice(), [id] if !id.is_nil()
                    && instances.iter().any(|t| t.id().is_none_or(|instance| instance == *id)))
        })
        && picks.windows(2).all(|pair| {
            pair[0].snapshot == pair[1].snapshot
                && pair[0].document == pair[1].document
                && pair[0].id != pair[1].id
                && pair[0].path != pair[1].path
        })
}

pub const MAX_SAMPLES: usize = 16;

/// Read-only poses always start at the same committed model. No aliases or
/// newly created items can be referenced by this query.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(transform = crate::schema::samples))]
pub struct Sample {
    pub joint: Uuid,
    pub field: Field,
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 16)))]
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
    pub values: Vec<f64>,
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
    #[cfg_attr(feature = "schema", schemars(with = "[Uuid; 2]", default))]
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

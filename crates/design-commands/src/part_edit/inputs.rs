//! What the commands of the steps with dialogs of several inputs take in them.
use super::super::sketch_edit::{coordinate, text, Target};
use super::super::{Selection, SelectionKind};
use super::{given, MAX_HOLES, MAX_PICKS};
use serde::Deserialize;

/// Whether `value` may be a size. Zero and less are left to the tool of the step, which refuses them
/// in the words of its dialog.
pub(super) fn size(value: f64) -> bool {
    coordinate(value) && (value <= 0. || value >= 0.001)
}

pub(super) fn sizes<const N: usize>(values: [Option<f64>; N]) -> bool {
    values.into_iter().flatten().all(size)
}

/// Whether `pick` is one of `kinds` in the document itself.
pub(super) fn pick(pick: &Selection, kinds: &[SelectionKind]) -> bool {
    kinds.contains(&pick.kind)
        && pick.path.is_empty()
        && !pick.snapshot.is_nil()
        && !pick.document.is_nil()
        && !pick.id.is_nil()
}

/// Whether the picks of all inputs of a command, a list and one more, come from one reading of one
/// document.
pub(super) fn one_snapshot(picks: &[&Selection]) -> bool {
    picks.len() <= MAX_PICKS + 1
        && picks
            .iter()
            .all(|p| p.snapshot == picks[0].snapshot && p.document == picks[0].document)
}

/// Whether no pick of a command is there twice.
pub(super) fn different(picks: &[&Selection]) -> bool {
    let mut seen = picks.iter().enumerate();
    seen.all(|(index, pick)| picks[..index].iter().all(|other| other.id != pick.id))
}

/// A straight edge and how far a hole stays from it.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeDistance {
    #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::edge"))]
    pub edge: Selection,
    #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
    pub distance_mm: f64,
}

crate::named::commands! { "kind",
/// Where a hole drills.
pub enum HolePlace {
    /// At the point of a flat or cylindrical face, or on a flat one at distances from its edges.
    Face {
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::face"))]
        face: Selection,
        /// A point of the face in Part coordinates.
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        at_mm: [f64; 3],
        #[serde(default)]
        #[cfg_attr(feature = "schema", schemars(length(max = 2)))]
        from_edges: Vec<EdgeDistance>,
    },
    /// At the center of a round edge, which it follows.
    Edge {
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::edge"))]
        edge: Selection,
    },
    /// One hole at each point of a sketch, along its plane.
    Points {
        sketch: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 64)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        points: Vec<Target>,
    },
}
}

impl HolePlace {
    pub(super) fn selections(&self) -> Vec<&Selection> {
        match self {
            Self::Face {
                face, from_edges, ..
            } => {
                let edges = from_edges.iter().map(|held| &held.edge);
                std::iter::once(face).chain(edges).collect()
            }
            Self::Edge { edge } => vec![edge],
            Self::Points { .. } => Vec::new(),
        }
    }

    pub(super) const fn drawn_in(&self) -> Option<&Target> {
        match self {
            Self::Points { sketch, .. } => Some(sketch),
            Self::Face { .. } | Self::Edge { .. } => None,
        }
    }

    pub(super) fn check(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Face {
                face,
                at_mm,
                from_edges,
            } => {
                pick(face, &[SelectionKind::Face])
                    && at_mm.iter().copied().all(coordinate)
                    && from_edges.len() <= 2
                    && from_edges.iter().all(|held| {
                        pick(&held.edge, &[SelectionKind::Edge]) && size(held.distance_mm)
                    })
                    && !matches!(&from_edges[..], [a, b] if a.edge.id == b.edge.id)
            }
            Self::Edge { edge } => pick(edge, &[SelectionKind::Edge]),
            Self::Points { sketch, points } => {
                visit(sketch)
                    && (1..=MAX_HOLES).contains(&points.len())
                    && points.iter_mut().all(visit)
                    && !points.contains(sketch)
                    && points
                        .iter()
                        .enumerate()
                        .all(|(index, point)| !points[..index].contains(point))
            }
        }
    }
}

/// What a hole is sized for.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoleStandard {
    MetricScrew,
    HeatSetInsert,
    WoodScrew,
    HexNut,
    DShaft,
}

/// What a hole leaves around a metric screw. Tapped drills for its thread and marks it.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoleFit {
    Close,
    Normal,
    Loose,
    TapDrill,
    Tapped,
}

crate::named::commands! { "kind",
/// The outline of a hole.
pub enum HoleShape {
    Round {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        diameter_mm: f64,
    },
    /// The size of a part to buy.
    Sized {
        #[serde(deserialize_with = "crate::string_enum")]
        standard: HoleStandard,
        /// M5, insert M3 x 5.7, wood screw 4 mm, nut M5, shaft 5 x 4.5 mm. A refusal lists them.
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 32)))]
        size: String,
        /// Only for a metric screw. Omit for normal.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "HoleFit", default))]
        fit: Option<HoleFit>,
    },
    Hexagon {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        across_flats_mm: f64,
    },
    /// Round with one flat.
    DShaft {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        diameter_mm: f64,
        /// From the flat to the round side.
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        across_flat_mm: f64,
    },
}
}

impl HoleShape {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Round { diameter_mm } => size(*diameter_mm),
            Self::Sized {
                standard,
                size,
                fit,
            } => {
                text(size)
                    && size.len() <= 32
                    && (fit.is_none() || *standard == HoleStandard::MetricScrew)
            }
            Self::Hexagon { across_flats_mm } => size(*across_flats_mm),
            Self::DShaft {
                diameter_mm,
                across_flat_mm,
            } => size(*diameter_mm) && size(*across_flat_mm),
        }
    }
}

crate::named::commands! { "kind",
/// The recess for a screw head. Omit a size for the one the screw or the diameter asks for.
pub enum HoleHead {
    Counterbore {
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        diameter_mm: Option<f64>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        depth_mm: Option<f64>,
    },
    Countersink {
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        diameter_mm: Option<f64>,
        /// The full angle of the cone.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 30, max = 170)))]
        angle_deg: Option<f64>,
    },
}
}

impl HoleHead {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Counterbore {
                diameter_mm,
                depth_mm,
            } => sizes([*diameter_mm, *depth_mm]),
            Self::Countersink {
                diameter_mm,
                angle_deg,
            } => sizes([*diameter_mm, *angle_deg]),
        }
    }
}

crate::named::commands! { "kind",
/// How far a hole drills.
pub enum HoleEnd {
    Through {},
    Blind {
        /// Omit for the depth its size asks for, else 10 mm.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        depth_mm: Option<f64>,
        /// No drill tip.
        #[serde(default)]
        flat: bool,
    },
    Face {
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::face"))]
        face: Selection,
    },
    /// The plane of a datum step.
    Datum {
        step: Target,
    },
}
}

impl HoleEnd {
    pub(super) const fn selection(&self) -> Option<&Selection> {
        match self {
            Self::Face { face } => Some(face),
            Self::Through {} | Self::Blind { .. } | Self::Datum { .. } => None,
        }
    }

    pub(super) fn check(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Through {} => true,
            Self::Blind { depth_mm, .. } => sizes([*depth_mm]),
            Self::Face { face } => pick(face, &[SelectionKind::Face]),
            Self::Datum { step } => visit(step),
        }
    }
}

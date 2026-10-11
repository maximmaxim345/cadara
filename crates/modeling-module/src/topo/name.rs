//! The vocabulary of topological names, serializable and orderable.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SubshapeKind {
    Face,
    Edge,
    Vertex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CapSide {
    Start,
    End,
}

/// Stable identity of one split sketch curve fragment in a solved profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CurveFragmentKey {
    pub entity: Uuid,
    pub start: FragmentStart,
}

/// Where a fragment starts along its entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FragmentStart {
    /// At the entity's own start point, or anywhere on an uncut full circle.
    Own,
    /// At the `nth` crossing by entity `by`, counted from the entity's start.
    Cut { by: Uuid, nth: u32 },
}

/// Stable identity of one sketch region computed by the profile module.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RegionKey {
    pub sketch: Uuid,
    pub boundary: Vec<CurveFragmentKey>,
    /// Disambiguates genuinely identical boundary sets after deterministic sorting.
    pub ordinal: u32,
}

/// Persistent identity of one subshape of the built model.
///
/// `step` is the feature step whose operation first created the subshape. `tag` encodes
/// why it exists within that step. `parents` are the named inputs that caused this
/// topology to exist. Names never encode B-Rep indices or coordinates.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TopoName {
    pub step: Uuid,
    pub kind: SubshapeKind,
    pub tag: NameTag,
    pub parents: Vec<Self>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NameTag {
    /// Cap face of an extrude. The source region is part of the tag because
    /// a single extrude step can extrude several profile regions.
    ExtrudeCap { region: RegionKey, side: CapSide },
    /// Side face swept from one profile boundary fragment.
    ExtrudeSide { boundary: CurveFragmentKey },
    /// Edge of an extrude cap swept from one profile boundary fragment.
    ExtrudeCapEdge {
        boundary: CurveFragmentKey,
        side: CapSide,
    },
    /// Edge swept from one profile vertex. `incident` are the two boundary
    /// fragments that meet at that vertex, sorted deterministically.
    ExtrudeSpineEdge { incident: [CurveFragmentKey; 2] },
    /// Cap face of an extruded body face. The first parent is the source face.
    FaceExtrudeCap { side: CapSide },
    /// Side face swept from one source face edge. The parents are the source
    /// face and the neighbor face across that edge, `index` orders the edges
    /// they share.
    FaceExtrudeSide { index: u32 },
    /// Edge of a face extrude cap on the side face with the same parents and `index`.
    FaceExtrudeCapEdge { side: CapSide, index: u32 },
    /// Edge swept from one source face vertex. The parents are the source
    /// face and the neighbor faces meeting at that vertex, `index` orders
    /// the vertices they share.
    FaceExtrudeSpineEdge { index: u32 },
    /// Face created by filleting the first parent edge.
    FilletFace,
    /// Face created by chamfering the first parent edge.
    ChamferFace,
    /// Cylindrical or conical wall of one drilled hole. `section` orders the
    /// counterbore/countersink segments from the surface inward.
    HoleWall { center: u32, section: u8 },
    /// Inner face of a shell, offset from the first parent face.
    ShellInnerFace,
    /// Side face of a sweep: one profile fragment swept along one path fragment.
    SweepSide {
        profile: CurveFragmentKey,
        path: CurveFragmentKey,
    },
    /// Lateral face of a loft, attributed to one fragment of the lower of
    /// the two sections it spans.
    LoftSide {
        section: u32,
        boundary: CurveFragmentKey,
    },
    /// Subshape copied by a pattern instance. The first parent is the
    /// source subshape's name.
    PatternInstance { index: u32 },
    /// Face, edge or vertex of an imported solid. `body` is the solid's
    /// position in the file, `index` the subshape's position in that solid.
    Imported { body: u32, index: u32 },
    /// Subshape of an inserted document. The first parent is the name of
    /// the subshape in the source document.
    Inserted,
    /// Fragment of the first parent's subshapes that a split left on another
    /// solid than the first one. `index` orders the solids by their oldest face names.
    SplitPiece { index: u32 },
    /// Face no step names on purpose. The parents are the names of its
    /// named neighbor faces, `index` orders faces with the same parents.
    FaceAmong { index: u32 },
    /// Edge no step names on purpose. The parents are the two faces it lies
    /// between (the same face twice for a seam), `index` orders edges with the same parents.
    EdgeBetween { index: u32 },
    /// Vertex. The parents are the edges meeting at it, `index` orders
    /// vertices with the same parents.
    VertexOf { index: u32 },
}

/// Geometric snapshot used to repair references when a name no longer resolves.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub centroid: [f64; 3],
    /// Area for faces, length for edges, 0.0 for vertices.
    pub size: f64,
    pub geometry: GeometryKey,
}

/// The kind of surface or curve a subshape lies on, with its orientation and size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum GeometryKey {
    /// `normal` points out of the face's material side.
    Plane {
        normal: [f64; 3],
    },
    Cylinder {
        axis: [f64; 3],
        radius: f64,
    },
    Cone {
        axis: [f64; 3],
        half_angle: f64,
    },
    Sphere {
        radius: f64,
    },
    Torus {
        axis: [f64; 3],
        major: f64,
        minor: f64,
    },
    OtherSurface,
    Line {
        direction: [f64; 3],
    },
    Circle {
        axis: [f64; 3],
        radius: f64,
    },
    OtherCurve,
    Point,
    /// A subshape the kernel can't measure, never repaired by fingerprint.
    Unknown,
}

impl GeometryKey {
    /// The variant and its numbers, for a total order and hashing.
    const fn parts(&self) -> (u8, [f64; 5]) {
        match *self {
            Self::Plane { normal: [x, y, z] } => (0, [x, y, z, 0.0, 0.0]),
            Self::Cylinder {
                axis: [x, y, z],
                radius,
            } => (1, [x, y, z, radius, 0.0]),
            Self::Cone {
                axis: [x, y, z],
                half_angle,
            } => (2, [x, y, z, half_angle, 0.0]),
            Self::Sphere { radius } => (3, [radius, 0.0, 0.0, 0.0, 0.0]),
            Self::Torus {
                axis: [x, y, z],
                major,
                minor,
            } => (4, [x, y, z, major, minor]),
            Self::OtherSurface => (5, [0.0; 5]),
            Self::Line {
                direction: [x, y, z],
            } => (6, [x, y, z, 0.0, 0.0]),
            Self::Circle {
                axis: [x, y, z],
                radius,
            } => (7, [x, y, z, radius, 0.0]),
            Self::OtherCurve => (8, [0.0; 5]),
            Self::Point => (9, [0.0; 5]),
            Self::Unknown => (10, [0.0; 5]),
        }
    }

    /// This key with its direction mapped by `rotate`.
    #[must_use]
    pub fn rotated(self, rotate: impl Fn([f64; 3]) -> [f64; 3]) -> Self {
        match self {
            Self::Plane { normal } => Self::Plane {
                normal: rotate(normal),
            },
            Self::Cylinder { axis, radius } => Self::Cylinder {
                axis: rotate(axis),
                radius,
            },
            Self::Cone { axis, half_angle } => Self::Cone {
                axis: rotate(axis),
                half_angle,
            },
            Self::Torus { axis, major, minor } => Self::Torus {
                axis: rotate(axis),
                major,
                minor,
            },
            Self::Line { direction } => Self::Line {
                direction: rotate(direction),
            },
            Self::Circle { axis, radius } => Self::Circle {
                axis: rotate(axis),
                radius,
            },
            other => other,
        }
    }
}

impl Fingerprint {
    /// This fingerprint seen through `placement`.
    #[must_use]
    pub fn transformed(&self, placement: &nalgebra::Isometry3<f64>) -> Self {
        let centroid = placement.transform_point(&self.centroid.into());
        Self {
            centroid: centroid.coords.into(),
            size: self.size,
            geometry: self.geometry.rotated(|v| {
                placement
                    .transform_vector(&nalgebra::Vector3::from(v))
                    .into()
            }),
        }
    }
}

impl Eq for Fingerprint {}

impl Hash for Fingerprint {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let (variant, numbers) = self.geometry.parts();
        variant.hash(state);
        for x in self.centroid.iter().chain([&self.size]).chain(&numbers) {
            x.to_bits().hash(state);
        }
    }
}

impl Ord for Fingerprint {
    fn cmp(&self, other: &Self) -> Ordering {
        let (a, a_numbers) = self.geometry.parts();
        let (b, b_numbers) = other.geometry.parts();
        self.centroid
            .iter()
            .zip(&other.centroid)
            .map(|(x, y)| x.total_cmp(y))
            .chain([self.size.total_cmp(&other.size), a.cmp(&b)])
            .chain(
                a_numbers
                    .iter()
                    .zip(&b_numbers)
                    .map(|(x, y)| x.total_cmp(y)),
            )
            .find(|o| o.is_ne())
            .unwrap_or(Ordering::Equal)
    }
}

impl PartialOrd for Fingerprint {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// How a [`TopoRef`] chooses among the live fragments its name resolves to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RefSelector {
    /// Select every live subshape currently produced by this semantic name.
    All,
    /// Select one live subshape using adjacency first, then fingerprint repair.
    Single,
    /// Select one fragment by index into the deterministically sorted live list.
    Fragment { index: u32 },
}

/// A user-held reference: semantic name plus enough context to choose a live fragment.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TopoRef {
    pub name: TopoName,
    pub selector: RefSelector,
    pub fingerprint: Fingerprint,
    pub adjacency: Vec<TopoName>,
}

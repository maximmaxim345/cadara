/// Where a face or edge offers its snap point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SnapKind {
    FaceCenter,
    CircleCenter,
    CylinderAxis,
    /// A cylinder's end at one of its closed rims, picked as the rim's center from the cylinder.
    CylinderEnd,
    SphereCenter,
    EdgeMidpoint,
    /// One end of an edge that isn't closed, 0 for its first vertex.
    EdgeEnd(u8),
}

/// The world point a face or edge snaps to.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SnapPoint {
    pub kind: SnapKind,
    pub at: glam::Vec3,
}

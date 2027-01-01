//! What the rows of a geometry page can be narrowed to.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The surface or curve a face or an edge lies on, named like `geometry.type` of a row.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GeometryType {
    Plane,
    Cylinder,
    Cone,
    Sphere,
    Torus,
    OtherSurface,
    Line,
    Circle,
    OtherCurve,
}

impl GeometryType {
    /// Whether an edge can lie on it. All others are of faces.
    #[must_use]
    pub const fn is_curve(self) -> bool {
        matches!(self, Self::Line | Self::Circle | Self::OtherCurve)
    }

    #[must_use]
    pub const fn has_radius(self) -> bool {
        matches!(
            self,
            Self::Cylinder | Self::Sphere | Self::Torus | Self::Circle
        )
    }
}

/// Keep only rows that match every given field.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeometryFilter {
    /// The step that made the body, face, edge or vertex.
    #[serde(default, deserialize_with = "crate::given")]
    #[cfg_attr(feature = "schema", schemars(with = "Uuid", default))]
    pub step: Option<Uuid>,
    /// The step of the body that holds the face, edge or vertex.
    #[serde(default, deserialize_with = "crate::given")]
    #[cfg_attr(feature = "schema", schemars(with = "Uuid", default))]
    pub body_step: Option<Uuid>,
    /// Of an edge line, circle or `other_curve`, of a face any other.
    #[serde(rename = "type", default, deserialize_with = "crate::given_name")]
    #[cfg_attr(feature = "schema", schemars(with = "GeometryType", default))]
    pub geometry: Option<GeometryType>,
    /// The radius of a cylinder, sphere or circle, or either one of a torus, within 0.001 mm.
    #[serde(default, deserialize_with = "crate::given")]
    #[cfg_attr(feature = "schema", schemars(with = "f64", default))]
    pub radius_mm: Option<f64>,
}

impl GeometryFilter {
    /// How far a radius may be from the one asked for, in mm.
    const RADIUS_TOLERANCE: f64 = 0.001 + 1e-9;

    #[must_use]
    pub fn takes_radius(&self, radius: f64) -> bool {
        self.radius_mm
            .is_none_or(|wanted| (wanted - radius).abs() <= Self::RADIUS_TOLERANCE)
    }
}

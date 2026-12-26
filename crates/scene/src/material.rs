//! The resolved material of a body, as `docs/specs/materials.md` section 5 promises it.

/// A material of the project's library, resolved for one body, or the color an imported file gives
/// a body without one, which has the nil id and no name.
#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    pub id: uuid::Uuid,
    pub name: String,
    pub look: Look,
}

/// An `OpenPBR` Surface with these three set and every other parameter at its `OpenPBR` default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// Linear Rec.709, each 0 to 1.
    pub base_color: [f64; 3],
    /// 0 to 1.
    pub base_metalness: f64,
    /// Perceptual roughness, 0 to 1, GGX alpha is its square.
    pub specular_roughness: f64,
}

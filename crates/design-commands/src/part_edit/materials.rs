//! What a command says about a material of the project.
use super::{text, Edit};

/// The highest density a material can have.
pub const MAX_DENSITY_KG_M3: f64 = 50_000.0;

/// The values a command gives a material, `None` for one it leaves as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialValues<'a> {
    pub name: Option<&'a str>,
    /// The sRGB code, `#RRGGBB`.
    pub color: Option<&'a str>,
    pub metalness: Option<f64>,
    pub roughness: Option<f64>,
    /// 0 for unknown.
    pub density_kg_m3: Option<f64>,
}

impl MaterialValues<'_> {
    pub(super) fn valid(&self) -> bool {
        let share = |value: Option<f64>| value.is_none_or(|v| (0.0..=1.0).contains(&v));
        self.name.is_none_or(text)
            && self.color.is_none_or(color)
            && share(self.metalness)
            && share(self.roughness)
            && self
                .density_kg_m3
                .is_none_or(|density| (0.0..=MAX_DENSITY_KG_M3).contains(&density))
    }

    pub(super) const fn any(&self) -> bool {
        self.name.is_some()
            || self.color.is_some()
            || self.metalness.is_some()
            || self.roughness.is_some()
            || self.density_kg_m3.is_some()
    }
}

fn color(code: &str) -> bool {
    code.strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|c| c.is_ascii_hexdigit()))
}

impl Edit {
    /// Whether the command writes the material library of the branch, which every document
    /// shares, instead of the Part it names.
    #[must_use]
    pub const fn writes_library(&self) -> bool {
        matches!(
            self,
            Self::AddMaterial { .. }
                | Self::UseMaterial { .. }
                | Self::EditMaterial { .. }
                | Self::DeleteMaterial { .. }
        )
    }

    /// The values the command gives a new or changed material.
    #[must_use]
    pub fn material_values(&self) -> Option<MaterialValues<'_>> {
        let (name, color, metalness, roughness, density_kg_m3) = match self {
            Self::AddMaterial {
                name,
                color,
                metalness,
                roughness,
                density_kg_m3,
            } => (
                Some(name.as_str()),
                color,
                metalness,
                roughness,
                density_kg_m3,
            ),
            Self::EditMaterial {
                name,
                color,
                metalness,
                roughness,
                density_kg_m3,
                ..
            } => (name.as_deref(), color, metalness, roughness, density_kg_m3),
            _ => return None,
        };
        Some(MaterialValues {
            name,
            color: color.as_deref(),
            metalness: *metalness,
            roughness: *roughness,
            density_kg_m3: *density_kg_m3,
        })
    }
}

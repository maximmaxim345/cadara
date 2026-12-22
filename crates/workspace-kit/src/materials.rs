//! How materials and their densities read in both workspaces (`docs/specs/materials.md`).

use crate::ui::numbers::format_significant;
use materials::{DensityUnit, Library, Look, Material, Resolved};

/// A density in kg/m³ with its unit: "1.24 g/cm³".
#[must_use]
pub fn density_text(density: f64, unit: DensityUnit) -> String {
    let mut text = format_significant(density / unit.factor(), 4);
    if unit == DensityUnit::GramPerCubicCentimeter {
        // "2.7" would look less exact than the "1.24" listed above it.
        let point = text.find('.').unwrap_or_else(|| {
            text.push('.');
            text.len() - 1
        });
        while text.len() < point + 3 {
            text.push('0');
        }
    }
    format!("{text} {}", unit.suffix())
}

/// The density of `material` as the lists show it.
#[must_use]
pub fn density_label(material: &Material, unit: DensityUnit) -> String {
    material
        .valid_density()
        .map_or_else(|| "No density".into(), |d| density_text(d, unit))
}

/// The name `material` shows, telling it from others of its name and when it is deleted.
#[must_use]
pub fn material_name(library: Option<&Library>, material: &Material) -> String {
    library
        .and_then(|l| l.shown_name(material.id))
        .unwrap_or_else(|| material.name.clone())
}

/// What the tip of a row says of the material of its `body`: "PLA, 1.24 g/cm³".
#[must_use]
pub fn material_tip(library: Option<&Library>, body: &Resolved, unit: DensityUnit) -> String {
    let Some(material) = &body.material else {
        return if body.missing() {
            "Its material is missing in this project".into()
        } else {
            "No material".into()
        };
    };
    let density = material
        .valid_density()
        .map_or_else(|| "no density".into(), |d| density_text(d, unit));
    format!("{}, {density}", material_name(library, material))
}

/// The base color of `look` on screen.
#[must_use]
pub fn swatch(look: &Look) -> iced::Color {
    let [r, g, b] = materials::srgb8(look.clamped().base_color);
    iced::Color::from_rgb8(r, g, b)
}

/// The fill of the glyph of a body with `look`, light enough for the ink lines on it to read.
#[must_use]
pub fn glyph_fill(look: &Look) -> iced::Color {
    const LEAST: f32 = 0.4;
    let color = swatch(look);
    let light = 0.2126f32.mul_add(color.r, 0.7152f32.mul_add(color.g, 0.0722 * color.b));
    let white = ((LEAST - light) / (1.0 - light)).max(0.0);
    let lift = |c: f32| white.mul_add(1.0 - c, c);
    iced::Color::from_rgb(lift(color.r), lift(color.g), lift(color.b))
}

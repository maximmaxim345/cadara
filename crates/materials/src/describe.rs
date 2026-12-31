//! What the review of a merge calls a material, its fields and their values.

use crate::fields::{change_of, parse_target};
use crate::{density_text, srgb_hex, DensityUnit, Library, MaterialChange};
use modeling_module::number_text::format_significant;
use serde_json::Value;
use uuid::Uuid;

texts::area!(words, "materials");

/// The name of the material `object` starts with, a field of it or `["<id>"]`.
pub fn object_name(library: &Library, object: &Value) -> Option<String> {
    let id: Uuid = object.as_array()?.first()?.as_str()?.parse().ok()?;
    library.shown_name(id)
}

pub fn field_name(target: &Value) -> Option<String> {
    let (_, field) = parse_target(target)?;
    let label = match field {
        "name" => words::materials_name(),
        "density" => words::materials_density(),
        "base_color" => words::materials_color(),
        "base_metalness" => words::materials_metalness(),
        "specular_roughness" => words::materials_roughness(),
        _ => return None,
    };
    Some(label.into())
}

/// `value` as the Material dialog shows it, a density in the unit of a document in millimeters,
/// since the library belongs to no document.
pub fn value_text(target: &Value, value: &Value) -> Option<String> {
    let (_, field) = parse_target(target)?;
    Some(match change_of(field, value)? {
        MaterialChange::SetName(name) => name,
        MaterialChange::SetDensity(density) => density.map_or_else(
            || words::materials_no_density().into(),
            |density| density_text(density, DensityUnit::GramPerCubicCentimeter),
        ),
        MaterialChange::SetBaseColor(color) => srgb_hex(color),
        MaterialChange::SetBaseMetalness(value) | MaterialChange::SetSpecularRoughness(value) => {
            format_significant(value, 4)
        }
    })
}

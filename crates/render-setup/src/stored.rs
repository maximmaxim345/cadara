//! Reads the numbers of a view JSON could not keep, which it writes as `null`, so the project
//! still opens and the view is left out.

use crate::SavedView;
use serde::{Deserialize, Deserializer};

/// Infinity writes as `null` again and, unlike NaN, equals itself.
fn or_infinite(number: Option<f32>) -> f32 {
    number.unwrap_or(f32::INFINITY)
}

pub fn number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    Option::deserialize(deserializer).map(or_infinite)
}

fn numbers<'de, D: Deserializer<'de>, const N: usize>(deserializer: D) -> Result<[f32; N], D::Error>
where
    [Option<f32>; N]: Deserialize<'de>,
{
    <[Option<f32>; N]>::deserialize(deserializer).map(|n| n.map(or_infinite))
}

pub fn optional_numbers<'de, D: Deserializer<'de>, const N: usize>(
    deserializer: D,
) -> Result<Option<[f32; N]>, D::Error>
where
    [Option<f32>; N]: Deserialize<'de>,
{
    Ok(Option::<[Option<f32>; N]>::deserialize(deserializer)?.map(|n| n.map(or_infinite)))
}

/// The fields of [`SavedView`], read as above.
#[derive(Deserialize)]
#[serde(remote = "SavedView")]
pub struct Camera {
    #[serde(deserialize_with = "numbers")]
    target: [f32; 3],
    #[serde(deserialize_with = "number")]
    yaw: f32,
    #[serde(deserialize_with = "number")]
    pitch: f32,
    #[serde(deserialize_with = "number")]
    roll: f32,
    #[serde(deserialize_with = "number")]
    distance: f32,
    orthographic: bool,
    #[serde(default, deserialize_with = "optional_numbers")]
    window: Option<[f32; 2]>,
    #[serde(default)]
    face_view: bool,
}

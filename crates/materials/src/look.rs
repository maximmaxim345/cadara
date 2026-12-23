//! How a material looks: `OpenPBR` Surface parameters under their `OpenPBR` names, in linear
//! Rec.709 (`docs/specs/materials.md` sections 2 and 5).

use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// `OpenPBR` Surface parameters. Every other parameter stays at its `OpenPBR` default.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    /// Linear Rec.709 (sRGB primaries, D65 white, no transfer curve), each 0 to 1.
    #[serde(default = "Look::default_base_color")]
    pub base_color: [f64; 3],
    /// 0 to 1.
    #[serde(default)]
    pub base_metalness: f64,
    /// 0 to 1, GGX alpha is its square.
    #[serde(default = "Look::default_specular_roughness")]
    pub specular_roughness: f64,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            base_color: Self::default_base_color(),
            base_metalness: 0.0,
            specular_roughness: Self::default_specular_roughness(),
        }
    }
}

impl Hash for Look {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.base_color.iter().for_each(|c| c.to_bits().hash(state));
        self.base_metalness.to_bits().hash(state);
        self.specular_roughness.to_bits().hash(state);
    }
}

impl Look {
    /// The default base color of `OpenPBR`.
    #[must_use]
    pub const fn default_base_color() -> [f64; 3] {
        [0.8, 0.8, 0.8]
    }

    /// The default specular roughness of `OpenPBR`.
    #[must_use]
    pub const fn default_specular_roughness() -> f64 {
        0.3
    }

    /// The look of a body an imported file gives the color of these sRGB codes and nothing else.
    #[must_use]
    pub fn of_file(codes: [u8; 3]) -> Self {
        Self {
            base_color: codes.map(|code| linear_from_srgb(f64::from(code) / 255.0)),
            ..Self::default()
        }
    }

    /// The look to draw with: every value clamped to 0 to 1, a value that is not a number taking
    /// its default, as a damaged or hand edited file may hold.
    #[must_use]
    pub fn clamped(&self) -> Self {
        let unit = |value: f64, default: f64| {
            if value.is_nan() {
                default
            } else {
                value.clamp(0.0, 1.0)
            }
        };
        let base = Self::default_base_color();
        Self {
            base_color: [0, 1, 2].map(|i| unit(self.base_color[i], base[i])),
            base_metalness: unit(self.base_metalness, 0.0),
            specular_roughness: unit(self.specular_roughness, Self::default_specular_roughness()),
        }
    }
}

/// Whether `value` lies in 0 to 1, the range of every look value.
#[must_use]
pub fn in_unit_range(value: f64) -> bool {
    (0.0..=1.0).contains(&value)
}

/// The linear color of an sRGB hex code `#RRGGBB` or `RRGGBB`, as a color picker shows it.
#[must_use]
pub fn linear_from_srgb_hex(hex: &str) -> Option<[f64; 3]> {
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?].map(|c| linear_from_srgb(f64::from(c) / 255.0)))
}

/// The sRGB hex code `#RRGGBB` of a linear color, each channel rounded to 8 bits.
#[must_use]
pub fn srgb_hex(linear: [f64; 3]) -> String {
    let [r, g, b] = srgb8(linear);
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// The sRGB codes of a linear color, each channel rounded to 8 bits.
#[must_use]
pub fn srgb8(linear: [f64; 3]) -> [u8; 3] {
    linear.map(|c| {
        let encoded = srgb_from_linear(if c.is_nan() { 0.0 } else { c.clamp(0.0, 1.0) });
        // In 0 to 255 after the clamp, so the cast keeps the value.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let byte = (encoded * 255.0).round() as u8;
        byte
    })
}

/// The sRGB transfer curve undone: an encoded channel in 0 to 1 to its linear value.
#[must_use]
pub fn linear_from_srgb(encoded: f64) -> f64 {
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// The sRGB transfer curve: a linear channel in 0 to 1 to its encoded value.
#[must_use]
pub fn srgb_from_linear(linear: f64) -> f64 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055f64.mul_add(linear.powf(1.0 / 2.4), -0.055)
    }
}

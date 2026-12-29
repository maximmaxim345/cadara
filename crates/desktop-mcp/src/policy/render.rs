//! One transient, orthographic image of a committed model.
use super::{valid_distance_mm, MAX_VALUE};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_SIDE: u32 = 1536;
pub const MAX_PIXELS: u32 = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standard {
    Isometric,
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum View {
    Standard(Standard),
    Camera { eye: [f64; 3], up: [f64; 3] },
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Crop {
    pub center_mm: [f64; 3],
    pub width_mm: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Cut {
    pub normal: [f64; 3],
    pub offset_mm: f64,
    #[serde(default)]
    pub flip: bool,
    #[serde(default = "yes")]
    pub hatch: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Highlight,
    Isolate,
    Fit,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Focus {
    #[serde(default)]
    pub path: Vec<Uuid>,
    #[serde(
        default,
        deserialize_with = "body",
        skip_serializing_if = "Option::is_none"
    )]
    pub body_step: Option<Uuid>,
    pub mode: Mode,
}

fn body<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Uuid>, D::Error> {
    Uuid::deserialize(d).map(Some)
}

const fn yes() -> bool {
    true
}
const fn width() -> u32 {
    800
}
const fn height() -> u32 {
    600
}
const fn iso() -> View {
    View::Standard(Standard::Isometric)
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Render {
    pub document: Uuid,
    #[serde(default = "width")]
    pub width_px: u32,
    #[serde(default = "height")]
    pub height_px: u32,
    #[serde(default = "iso")]
    pub view: View,
    pub crop: Option<Crop>,
    pub section: Option<Cut>,
    pub focus: Option<Focus>,
}

fn bounded(v: [f64; 3]) -> bool {
    v.iter().all(|n| n.abs() <= MAX_VALUE)
}

fn squared([x, y, z]: [f64; 3]) -> f64 {
    x.mul_add(x, y.mul_add(y, z * z))
}

impl Render {
    pub(super) fn valid(&self) -> bool {
        if self.document.is_nil()
            || ![self.width_px, self.height_px]
                .iter()
                .all(|n| (64..=MAX_SIDE).contains(n))
            || self.width_px * self.height_px > MAX_PIXELS
        {
            return false;
        }
        if let View::Camera { eye, up } = self.view {
            let ([ex, ey, ez], [ux, uy, uz]) = (eye, up);
            let cross = [
                ey.mul_add(uz, -ez * uy),
                ez.mul_add(ux, -ex * uz),
                ex.mul_add(uy, -ey * ux),
            ];
            if !bounded(eye)
                || !bounded(up)
                || squared(eye) < 1e-12
                || squared(up) < 1e-12
                || squared(cross) <= 1e-12 * squared(eye) * squared(up)
            {
                return false;
            }
        }
        self.crop
            .is_none_or(|c| bounded(c.center_mm) && valid_distance_mm(c.width_mm))
            && self.section.is_none_or(|c| {
                bounded(c.normal) && squared(c.normal) >= 1e-12 && c.offset_mm.abs() <= MAX_VALUE
            })
            && self.focus.as_ref().is_none_or(|f| {
                (!f.path.is_empty() || f.body_step.is_some())
                    && f.path.len() <= 128
                    && f.path.iter().all(|id| !id.is_nil())
                    && f.body_step.is_none_or(|id| !id.is_nil())
                    && (f.mode != Mode::Fit || self.crop.is_none())
            })
    }
}

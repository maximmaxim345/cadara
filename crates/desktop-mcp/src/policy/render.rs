//! One transient image of a committed model, drawing sheet or sketch.
use super::{named, present_id, valid_distance_mm, MAX_VALUE};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

pub const DEFAULT_WIDTH_PX: u32 = 800;
pub const DEFAULT_HEIGHT_PX: u32 = 600;
pub const MIN_SIDE: u32 = 64;
pub const MAX_SIDE: u32 = 1536;
pub const MAX_PIXELS: u32 = 1024 * 1024;
/// A tiled view only uses the full dimensions for projection.
pub const MAX_CANVAS_SIDE: u32 = 16_384;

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
    Camera {
        eye: [f64; 3],
        up: [f64; 3],
    },
    /// Straight onto the reference image of this step, with the image as its file has it.
    Image {
        image: Uuid,
    },
}

/// How the reference images of a Part lie in the picture.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Images {
    /// In front of and behind the bodies, as in the app.
    #[default]
    Shown,
    /// Half transparent over the bodies.
    Over,
    /// Over the bodies, with the edges of the bodies on top.
    Outlines,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Crop {
    pub center_mm: [f64; 3],
    pub width_mm: f64,
}

/// Top-left pixel of the requested PNG within a larger orthographic view.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Tile {
    pub full_width_px: u32,
    pub full_height_px: u32,
    pub x_px: u32,
    pub y_px: u32,
}

// Serde also accepts a struct's fields as a positional array. Require the
// named canvas dimensions and offsets advertised by the tool schema.
fn tile<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Tile>, D::Error> {
    let fields = serde_json::Map::deserialize(d)?;
    Tile::deserialize(serde_json::Value::Object(fields))
        .map(Some)
        .map_err(serde::de::Error::custom)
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
        deserialize_with = "present_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub body_step: Option<Uuid>,
    pub mode: Mode,
}

const fn yes() -> bool {
    true
}
const fn width() -> u32 {
    DEFAULT_WIDTH_PX
}
const fn height() -> u32 {
    DEFAULT_HEIGHT_PX
}
const fn iso() -> View {
    View::Standard(Standard::Isometric)
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Render {
    pub document: Uuid,
    /// A part modeled in the assembly of `document`, drawn in place of the assembly.
    #[serde(default, deserialize_with = "present_id")]
    pub inline_part: Option<Uuid>,
    #[serde(default = "width")]
    pub width_px: u32,
    #[serde(default = "height")]
    pub height_px: u32,
    #[serde(default = "iso")]
    pub view: View,
    /// A saved exploded view of this Assembly, shown fully apart.
    #[serde(default, deserialize_with = "present_id")]
    pub explosion: Option<Uuid>,
    pub crop: Option<Crop>,
    #[serde(default, deserialize_with = "tile")]
    pub tile: Option<Tile>,
    pub section: Option<Cut>,
    pub focus: Option<Focus>,
    #[serde(default)]
    pub images: Images,
    /// The images the person hides in the app, which no client sends.
    #[serde(skip)]
    pub hidden_images: BTreeSet<Uuid>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderSheet {
    pub document: Uuid,
    pub sheet: Uuid,
    #[serde(default = "width")]
    pub width_px: u32,
    #[serde(default = "height")]
    pub height_px: u32,
}

impl RenderSheet {
    pub(super) const fn valid(&self) -> bool {
        !self.document.is_nil()
            && !self.sheet.is_nil()
            && valid_dimensions(self.width_px, self.height_px)
    }
}

/// One sketch step in a Part, drawn in its local plane.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderSketch {
    pub document: Uuid,
    /// A part modeled in the assembly of `document`, drawn in place of the assembly.
    #[serde(default, deserialize_with = "present_id")]
    pub inline_part: Option<Uuid>,
    pub sketch: Uuid,
    #[serde(default = "width")]
    pub width_px: u32,
    #[serde(default = "height")]
    pub height_px: u32,
}

impl RenderSketch {
    pub(super) fn valid(&self) -> bool {
        named(self.document, self.inline_part)
            && !self.sketch.is_nil()
            && valid_dimensions(self.width_px, self.height_px)
    }
}

/// Check both side lengths and the total pixel limit before rendering a PNG.
#[must_use]
pub const fn valid_dimensions(width_px: u32, height_px: u32) -> bool {
    width_px >= MIN_SIDE
        && width_px <= MAX_SIDE
        && height_px >= MIN_SIDE
        && height_px <= MAX_SIDE
        && width_px * height_px <= MAX_PIXELS
}

fn bounded(v: [f64; 3]) -> bool {
    v.iter().all(|n| n.abs() <= MAX_VALUE)
}

fn squared([x, y, z]: [f64; 3]) -> f64 {
    x.mul_add(x, y.mul_add(y, z * z))
}

impl Render {
    pub(super) fn valid(&self) -> bool {
        if !named(self.document, self.inline_part)
            // Only an assembly has exploded views.
            || (self.inline_part.is_some() && self.explosion.is_some())
            || self.explosion.is_some_and(|id| id.is_nil())
            || !valid_dimensions(self.width_px, self.height_px)
        {
            return false;
        }
        if let Some(tile) = self.tile {
            for (origin, side, full) in [
                (tile.x_px, self.width_px, tile.full_width_px),
                (tile.y_px, self.height_px, tile.full_height_px),
            ] {
                if !(side..=MAX_CANVAS_SIDE).contains(&full) || origin > full - side {
                    return false;
                }
            }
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
        if matches!(self.view, View::Image { image } if image.is_nil()) {
            return false;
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

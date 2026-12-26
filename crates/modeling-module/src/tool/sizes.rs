//! The sizes a new step starts with, read from what it was seeded with.

// A new step's first sizes are stored as values, so they may come from the platform's math library.
#![allow(clippy::disallowed_methods)]

use crate::expression::{LengthUnit, Units};
use crate::inputs::ProjectInputs;
use crate::operation::sketch::{Point2D, Sketch, SketchEntity};
use crate::oval::OvalPart;
use crate::profile::RegionRef;
use crate::topo::name::{GeometryKey, TopoRef};
use uuid::Uuid;

/// The unit whose round numbers start sizes, drags and grid lines use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rounding {
    /// Also for centimeters and meters, which are round where millimeters are.
    #[default]
    Millimeters,
    Inches,
}

impl Rounding {
    #[must_use]
    pub const fn of(units: Units) -> Self {
        match units.length {
            LengthUnit::Inch => Self::Inches,
            LengthUnit::Millimeter | LengthUnit::Centimeter | LengthUnit::Meter => {
                Self::Millimeters
            }
        }
    }

    /// The length of the unit, in millimeters.
    #[must_use]
    pub const fn unit(self) -> f64 {
        match self {
            Self::Millimeters => 1.0,
            Self::Inches => 25.4,
        }
    }

    /// `millimeters` or, where inches are round, `inches`, both returned in millimeters.
    #[must_use]
    pub const fn size(self, millimeters: f64, inches: f64) -> f64 {
        match self {
            Self::Millimeters => millimeters,
            Self::Inches => inches * 25.4,
        }
    }

    /// `value` millimeters rounded down to 1, 2 or 5 times a power of ten of the unit.
    #[must_use]
    pub fn nice(self, value: f64) -> f64 {
        round_nice(value / self.unit()) * self.unit()
    }

    /// Fillet radius and chamfer distance used until edges are picked.
    #[must_use]
    pub const fn radius(self) -> f64 {
        self.size(1.0, 0.05)
    }

    /// Extrude depth used for sketches without profile geometry.
    #[must_use]
    pub const fn depth(self) -> f64 {
        self.size(10.0, 0.5)
    }
}

/// Half the larger extent of the sketch's profile geometry.
#[must_use]
pub fn default_depth(sketch: &Sketch, inputs: &dyn ProjectInputs, rounding: Rounding) -> f64 {
    let pos = |id: &Uuid| {
        sketch
            .points
            .iter()
            .find(|(p, _)| p == id)
            .map(|(_, p)| p.pos)
    };
    // Each entry is a circle around a point, radius zero for plain points.
    let mut extents: Vec<(Point2D, f64)> = vec![];
    for (id, entity) in &sketch.entities {
        if sketch.construction.contains(id) {
            continue;
        }
        match entity {
            SketchEntity::Line { start, end } => {
                extents.extend([start, end].into_iter().filter_map(pos).map(|p| (p, 0.0)));
            }
            SketchEntity::Circle { center, radius } => {
                extents.extend(pos(center).map(|c| (c, *radius)));
            }
            SketchEntity::Arc { center, start, .. } => {
                if let (Some(c), Some(s)) = (pos(center), pos(start)) {
                    extents.push((c, (s.x - c.x).hypot(s.y - c.y)));
                }
            }
            SketchEntity::Ellipse { .. } | SketchEntity::EllipticalArc { .. } => {
                if let Some(part) = OvalPart::of(sketch, entity) {
                    let [left, low, right, high] = part.oval.bounds();
                    let corners = [Point2D::new(left, low), Point2D::new(right, high)];
                    extents.extend(corners.map(|p| (p, 0.0)));
                }
            }
            SketchEntity::Spline { through, .. } => {
                extents.extend(
                    through
                        .iter()
                        .filter_map(|p| pos(&p.point))
                        .map(|p| (p, 0.0)),
                );
            }
            SketchEntity::Curve(curve) => {
                extents.extend(
                    curve
                        .pieces
                        .iter()
                        .flat_map(|p| p.control)
                        .map(|p| (p, 0.0)),
                );
            }
            SketchEntity::Text(_) => {
                if let Some(text) = sketch.placed_text(*id, inputs) {
                    extents.extend(text.corners.into_iter().map(|p| (p, 0.0)));
                }
            }
            SketchEntity::Projected { .. } => {}
        }
    }
    let (mut min, mut max) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for (p, r) in extents {
        for (axis, v) in [p.x, p.y].into_iter().enumerate() {
            min[axis] = min[axis].min(v - r);
            max[axis] = max[axis].max(v + r);
        }
    }
    let extent = (max[0] - min[0]).max(max[1] - min[1]);
    if extent.is_finite() && extent > 0.0 {
        rounding.nice(extent / 2.0)
    } else {
        rounding.depth()
    }
}

/// Half the side of a square as large as the first face.
#[must_use]
pub fn default_face_depth(faces: &[TopoRef], rounding: Rounding) -> f64 {
    match faces.first() {
        Some(face) if face.fingerprint.size > 0.0 => {
            rounding.nice(face.fingerprint.size.sqrt() / 2.0)
        }
        _ => rounding.depth(),
    }
}

/// A tenth of the shortest picked edge, a circle or arc counting at most its diameter.
#[must_use]
pub fn default_radius(edges: &[TopoRef], rounding: Rounding) -> f64 {
    let shortest = edges
        .iter()
        .map(|e| match e.fingerprint.geometry {
            GeometryKey::Circle { radius, .. } => e.fingerprint.size.min(2.0 * radius),
            _ => e.fingerprint.size,
        })
        .filter(|size| *size > 0.0)
        .fold(f64::INFINITY, f64::min);
    if shortest.is_finite() {
        rounding.nice(shortest / 10.0)
    } else {
        rounding.radius()
    }
}

/// The size a Fillet or Chamfer on `edges` starts with, the one accepted `last` where it fits.
///
/// Without one it is a tenth of the shortest edge or of the `room` beside the edges, whichever is
/// larger, since a corner of a flat plate is short but has much room.
#[must_use]
pub fn start_radius(
    last: Option<f64>,
    edges: &[TopoRef],
    room: Option<f64>,
    rounding: Rounding,
) -> f64 {
    let size = last.unwrap_or_else(|| {
        let of_edges = default_radius(edges, rounding);
        room.map_or(of_edges, |room| of_edges.max(rounding.nice(room / 10.0)))
    });
    within_room(size, room, rounding)
}

/// `size`, or a round one that leaves some of the `room` beside the picked edges when it takes it all.
#[must_use]
pub fn within_room(size: f64, room: Option<f64>, rounding: Rounding) -> f64 {
    // A size as large as the room leaves no face to end on, which the kernel mostly refuses.
    match room.map(|room| room * 0.9) {
        Some(most) if most > 0.0 && size > most => rounding.nice(most),
        _ => size,
    }
}

/// Rounds down to 1, 2 or 5 times a power of ten.
fn round_nice(value: f64) -> f64 {
    // Sizes a hair under a nice number, like single precision mesh bounds, count as that number.
    let value = value * (1.0 + 1e-6);
    let magnitude = 10f64.powf(value.log10().floor());
    let mantissa = value / magnitude;
    let step = if mantissa >= 5.0 {
        5.0
    } else if mantissa >= 2.0 {
        2.0
    } else {
        1.0
    };
    step * magnitude
}

/// The filled region of a sketch that has exactly one, or its only text when no curve closes any.
#[must_use]
pub fn only_region(
    sketch_id: Uuid,
    sketch: &Sketch,
    inputs: &dyn ProjectInputs,
) -> Option<RegionRef> {
    let profile = crate::profile::shown_profile(sketch_id, sketch, inputs)?;
    let region = match (
        &profile.offset_filled_regions(sketch)[..],
        &profile.texts[..],
    ) {
        ([region], _) => region,
        ([], [text]) if profile.regions.is_empty() => text.letters.regions.first()?,
        _ => return None,
    };
    let pick = profile.pick(region, region.probe);
    sketch.region_picks(sketch_id, vec![pick]).pop()
}

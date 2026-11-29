//! Where dimension values sit: where the user dragged them, else the first
//! spot free of the other values and the sketch's curves.

use super::camera::Camera;
use super::picking::screen_ray;
use super::ruler::{self, Measure, Ruler};
use super::sketch_mode::cursor_on_plane;
use modeling_module::operation::sketch::{
    DimensionPlacement, Point2D, ResolvedFrame, Sketch, SketchChange, SketchConstraint,
    SketchEntity,
};
use uuid::Uuid;

/// A dimension's ruler and where its value sits, `None` for an angle at its default spot.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub id: Uuid,
    pub ruler: Ruler,
    pub at: Option<Point2D>,
    /// Which of its automatic spots the value took, `None` where it has at most one.
    pub spot: Option<usize>,
}

/// A dimension value held by its pill while the button is down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DimensionDrag {
    pub id: Uuid,
    /// Where the value sat when pressed.
    pub from: Point2D,
    pub press: iced::Point,
    /// Where the value follows the cursor, once it moved past the click threshold.
    pub at: Option<Point2D>,
}

/// The changes that leave the value of dimension `id` at `at`, turning a
/// distance between two points to the axis that spot picks.
#[must_use]
pub fn place(sketch: &Sketch, id: Uuid, at: Point2D) -> Vec<SketchChange> {
    let Some((_, constraint)) = sketch.constraints.iter().find(|(i, _)| *i == id) else {
        return vec![];
    };
    let placed = ruler::placed_axis(sketch, constraint, at);
    let Some(ruler) = ruler::of_stored(sketch, id, &placed) else {
        return vec![];
    };
    let turn = match placed {
        SketchConstraint::Distance { axis, .. } if placed != *constraint => {
            Some(SketchChange::SetDistanceAxis { id, axis })
        }
        _ => None,
    };
    turn.into_iter()
        .chain([SketchChange::PlaceDimension {
            id,
            at: ruler.placement(at),
        }])
        .collect()
}

/// Pixels a value's pill covers above and below its point.
const PILL_HALF_HEIGHT_PX: f64 = 14.0;

/// Pixels kept free beside a pill.
const PILL_MARGIN_PX: f64 = 2.0;

/// Estimated pixel width of a pill showing `text`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn pill_width(text: &str) -> f64 {
    6.8f64.mul_add(text.chars().count() as f64, 20.0)
}

/// Width of a pill whose text the application has not measured yet.
const DEFAULT_PILL_PX: f64 = 84.0;

/// Offsets from the span tried for a length nobody placed, nearest first.
const ACROSS_PX: [f64; 10] = [
    18.0, -18.0, 27.0, -27.0, 36.0, -36.0, 54.0, -54.0, 72.0, -72.0,
];

/// Positions along the span tried for a length, as fractions of the span from its middle.
const ALONG: [f64; 3] = [0.0, 0.3, -0.3];

/// Positions along the line tried for a length placed by its creation click.
const SLIDE: [f64; 7] = [0.0, 0.25, -0.25, 0.45, -0.45, 0.7, -0.7];

/// Pixels beyond the rim and directions tried for a radius or diameter nobody placed.
const RIM_PX: [f64; 2] = [10.0, 34.0];
const RIM_DEGREES: [f64; 8] = [45.0, 135.0, -45.0, -135.0, 90.0, -90.0, 0.0, 180.0];

#[derive(Debug, Clone, Copy)]
struct Rect {
    min: Point2D,
    max: Point2D,
}

impl Rect {
    fn pill(at: Point2D, world_per_px: f64, width_px: f64) -> Self {
        let half_width = width_px.mul_add(0.5, PILL_MARGIN_PX) * world_per_px;
        let half_height = PILL_HALF_HEIGHT_PX * world_per_px;
        Self {
            min: Point2D::new(at.x - half_width, at.y - half_height),
            max: Point2D::new(at.x + half_width, at.y + half_height),
        }
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.min.x < other.max.x
            && other.min.x < self.max.x
            && self.min.y < other.max.y
            && other.min.y < self.max.y
    }

    /// Whether segment `a`-`b` passes through the rectangle, by Liang-Barsky clipping.
    fn crosses(&self, a: Point2D, b: Point2D) -> bool {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
        for (p, q) in [
            (-dx, a.x - self.min.x),
            (dx, self.max.x - a.x),
            (-dy, a.y - self.min.y),
            (dy, self.max.y - a.y),
        ] {
            if p == 0.0 {
                if q < 0.0 {
                    return false;
                }
            } else {
                let t = q / p;
                if p < 0.0 {
                    t0 = t0.max(t);
                } else {
                    t1 = t1.min(t);
                }
                if t0 > t1 {
                    return false;
                }
            }
        }
        true
    }
}

/// The sketch's curves as straight segments.
fn curve_segments(sketch: &Sketch) -> Vec<(Point2D, Point2D)> {
    let mut out = vec![];
    let ring = |out: &mut Vec<_>, center: Point2D, radius: f64, start: f64, sweep: f64| {
        let steps = 24;
        let at = |i: u32| {
            let t = (f64::from(i) / f64::from(steps)).mul_add(sweep, start);
            Point2D::new(
                radius.mul_add(t.cos(), center.x),
                radius.mul_add(t.sin(), center.y),
            )
        };
        out.extend((0..steps).map(|i| (at(i), at(i + 1))));
    };
    for (_, entity) in &sketch.entities {
        match entity {
            SketchEntity::Line { start, end } => {
                if let (Some(a), Some(b)) =
                    (sketch.point_position(*start), sketch.point_position(*end))
                {
                    out.push((a, b));
                }
            }
            SketchEntity::Circle { center, radius } => {
                if let Some(c) = sketch.point_position(*center) {
                    ring(&mut out, c, *radius, 0.0, std::f64::consts::TAU);
                }
            }
            SketchEntity::Arc { center, start, end } => {
                if let (Some(c), Some(s), Some(e)) = (
                    sketch.point_position(*center),
                    sketch.point_position(*start),
                    sketch.point_position(*end),
                ) {
                    let from = (s.y - c.y).atan2(s.x - c.x);
                    let sweep =
                        ((e.y - c.y).atan2(e.x - c.x) - from).rem_euclid(std::f64::consts::TAU);
                    ring(&mut out, c, c.distance(s), from, sweep);
                }
            }
            SketchEntity::Projected { .. } => {}
        }
    }
    out
}

/// The boxes on the sketch plane `frame` around what the panels `covers`
/// hide of the view in `bounds`, the covers given in fractions of its size,
/// followed by the boxes of the plane outside the view.
#[must_use]
pub fn covered_on_plane(
    camera: &Camera,
    frame: &ResolvedFrame,
    covers: &[iced::Rectangle],
    bounds: iced::Rectangle,
) -> Vec<(Point2D, Point2D)> {
    let on_plane = |cover: &iced::Rectangle| {
        let (left, top) = (
            cover.x.mul_add(bounds.width, bounds.x),
            cover.y.mul_add(bounds.height, bounds.y),
        );
        let (right, bottom) = (
            cover.width.mul_add(bounds.width, left),
            cover.height.mul_add(bounds.height, top),
        );
        let corners = [(left, top), (right, top), (right, bottom), (left, bottom)].map(|(x, y)| {
            cursor_on_plane(&screen_ray(camera, iced::Point::new(x, y), bounds), frame)
        });
        corners
            .iter()
            .try_fold(None, |acc: Option<(Point2D, Point2D)>, p| {
                let p = (*p)?;
                Some(Some(acc.map_or((p, p), |(min, max)| {
                    (
                        Point2D::new(min.x.min(p.x), min.y.min(p.y)),
                        Point2D::new(max.x.max(p.x), max.y.max(p.y)),
                    )
                })))
            })?
    };
    let view = iced::Rectangle {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };
    let far = f64::INFINITY;
    let outside = on_plane(&view).into_iter().flat_map(|(min, max)| {
        [
            (Point2D::new(-far, -far), Point2D::new(min.x, far)),
            (Point2D::new(max.x, -far), Point2D::new(far, far)),
            (Point2D::new(-far, -far), Point2D::new(far, min.y)),
            (Point2D::new(-far, max.y), Point2D::new(far, far)),
        ]
    });
    covers.iter().filter_map(on_plane).chain(outside).collect()
}

/// Where the value of a length nobody placed shows: on the other side of
/// its span when its usual spot lies under more of the `covered` boxes,
/// else `None` for the usual spot.
#[must_use]
pub fn ruler_spot(
    ruler: &Ruler,
    world_per_px: f64,
    covered: &[(Point2D, Point2D)],
) -> Option<Point2D> {
    if ruler.measure != Measure::Length {
        return None;
    }
    let offset = ruler::OFFSET_PX * world_per_px;
    let clashes = |at: Point2D| {
        let pill = Rect::pill(at, world_per_px, DEFAULT_PILL_PX);
        covered
            .iter()
            .filter(|&&(min, max)| Rect { min, max }.overlaps(&pill))
            .count()
    };
    let other = ruler.layout(None, -offset).1;
    (clashes(other) < clashes(ruler.layout(None, offset).1)).then_some(other)
}

/// Where the values of `rulers` sit, each like [`ruler_spot`] with the values before it covered too.
/// A radius or diameter sits outside its rim, toward `side` (radians) where no box covers it.
#[must_use]
pub fn ruler_spots(
    rulers: &[&Ruler],
    world_per_px: f64,
    covered: &[(Point2D, Point2D)],
    side: Option<f64>,
) -> Vec<Point2D> {
    let mut covered = covered.to_vec();
    rulers
        .iter()
        .map(|ruler| {
            let at = side
                .and_then(|side| outside_rim(ruler, world_per_px, &covered, side))
                .or_else(|| ruler_spot(ruler, world_per_px, &covered))
                .unwrap_or_else(|| ruler.layout(None, ruler::OFFSET_PX * world_per_px).1);
            let pill = Rect::pill(at, world_per_px, DEFAULT_PILL_PX);
            covered.push((pill.min, pill.max));
            at
        })
        .collect()
}

/// The spot of a radius or diameter value whose pill clears its circle, the
/// fewest `covered` boxes and then nearest `side` (radians).
fn outside_rim(
    ruler: &Ruler,
    world_per_px: f64,
    covered: &[(Point2D, Point2D)],
    side: f64,
) -> Option<Point2D> {
    let center = match ruler.measure {
        Measure::Diameter => Point2D::new(
            f64::midpoint(ruler.from.x, ruler.to.x),
            f64::midpoint(ruler.from.y, ruler.to.y),
        ),
        Measure::Radius => ruler.from,
        Measure::Length | Measure::Angle => return None,
    };
    let radius = center.distance(ruler.to);
    let half_width = DEFAULT_PILL_PX.mul_add(0.5, PILL_MARGIN_PX);
    let spot = |angle: f64| {
        let (sin, cos) = angle.sin_cos();
        let clear = half_width.mul_add(cos.abs(), PILL_HALF_HEIGHT_PX * sin.abs()) + RIM_PX[0];
        let r = clear.mul_add(world_per_px, radius);
        Point2D::new(r.mul_add(cos, center.x), r.mul_add(sin, center.y))
    };
    let clashes = |angle: f64| {
        let pill = Rect::pill(spot(angle), world_per_px, DEFAULT_PILL_PX);
        covered
            .iter()
            .filter(|&&(min, max)| Rect { min, max }.overlaps(&pill))
            .count()
    };
    let off_side = |angle: f64| (angle - side).sin().hypot((angle - side).cos() - 1.0);
    std::iter::once(side)
        .chain(RIM_DEGREES.iter().map(|degrees| degrees.to_radians()))
        .min_by(|&a, &b| {
            clashes(a)
                .cmp(&clashes(b))
                .then_with(|| off_side(a).total_cmp(&off_side(b)))
        })
        .map(spot)
}

/// The value points tried for `ruler`, best first. A single one is fixed.
fn candidates(
    ruler: &Ruler,
    stored: Option<DimensionPlacement>,
    world_per_px: f64,
) -> Vec<Point2D> {
    match (ruler.measure, stored) {
        (Measure::Length, Some(placement)) if placement.along.is_none() => SLIDE
            .iter()
            .map(|f| {
                ruler.placed_at(DimensionPlacement {
                    along: Some(f * ruler.span()),
                    ..placement
                })
            })
            .collect(),
        (_, Some(placement)) => vec![ruler.placed_at(placement)],
        (Measure::Length, None) => ACROSS_PX
            .iter()
            .flat_map(|across| {
                ALONG.iter().map(move |f| {
                    ruler.placed_at(DimensionPlacement {
                        along: Some(f * ruler.span()),
                        across: across * world_per_px,
                    })
                })
            })
            .collect(),
        (Measure::Diameter | Measure::Radius, None) => {
            let center = if ruler.measure == Measure::Diameter {
                Point2D::new(
                    f64::midpoint(ruler.from.x, ruler.to.x),
                    f64::midpoint(ruler.from.y, ruler.to.y),
                )
            } else {
                ruler.from
            };
            let radius = center.distance(ruler.to);
            RIM_PX
                .iter()
                .flat_map(|px| {
                    RIM_DEGREES.iter().map(move |degrees: &f64| {
                        let (sin, cos) = degrees.to_radians().sin_cos();
                        let r = px.mul_add(world_per_px, radius);
                        Point2D::new(r.mul_add(cos, center.x), r.mul_add(sin, center.y))
                    })
                })
                .collect()
        }
        (Measure::Angle, None) => vec![],
    }
}

/// Where every dimension of `sketch` shows its value.
///
/// The geometry is moved to `preview` points and `radii`, `widths` holds the
/// pixel widths of the pills, `dragged` the value being dragged and `covered`
/// the boxes the floating panels hide. Values the user placed stay put. The
/// others keep their `kept` spot while it overlaps no panel, no other value
/// and no curve. Else they take, in constraint order, the first such spot,
/// else the one under the fewest panels that overlaps the fewest.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn layout(
    sketch: &Sketch,
    preview: &[(Uuid, Point2D)],
    radii: &[(Uuid, f64)],
    world_per_px: f64,
    widths: &[(Uuid, f64)],
    dragged: Option<(Uuid, Point2D)>,
    covered: &[(Point2D, Point2D)],
    kept: &[(Uuid, usize)],
) -> Vec<Placed> {
    let width = |id: Uuid| {
        widths
            .iter()
            .find(|(i, _)| *i == id)
            .map_or(DEFAULT_PILL_PX, |(_, w)| *w)
    };
    let moved = ruler::moved(sketch, preview, radii);
    let dimensions: Vec<(Uuid, Ruler, Vec<Point2D>)> = moved
        .constraints
        .iter()
        .filter_map(|(id, constraint)| {
            Some(match dragged {
                Some((drag, at)) if drag == *id => {
                    let placed = ruler::placed_axis(&moved, constraint, at);
                    (*id, ruler::of_stored(&moved, *id, &placed)?, vec![at])
                }
                _ => {
                    let ruler = ruler::of_stored(&moved, *id, constraint)?;
                    let spots = candidates(&ruler, sketch.dimension_label(*id), world_per_px);
                    (*id, ruler, spots)
                }
            })
        })
        .collect();
    let curves = curve_segments(&moved);
    let covered: Vec<Rect> = covered
        .iter()
        .map(|&(min, max)| Rect { min, max })
        .collect();
    let mut taken: Vec<Rect> = dimensions
        .iter()
        .filter(|(_, _, spots)| spots.len() <= 1)
        .map(|(id, ruler, spots)| {
            let at = spots
                .first()
                .copied()
                .unwrap_or_else(|| ruler.layout(None, ruler::OFFSET_PX * world_per_px).1);
            Rect::pill(at, world_per_px, width(*id))
        })
        .collect();
    dimensions
        .into_iter()
        .map(|(id, ruler, spots)| {
            let (at, spot) = if spots.len() <= 1 {
                (spots.first().copied(), None)
            } else {
                let clashes = |at: Point2D| {
                    let pill = Rect::pill(at, world_per_px, width(id));
                    (
                        covered.iter().filter(|c| c.overlaps(&pill)).count(),
                        taken.iter().filter(|t| t.overlaps(&pill)).count()
                            + curves.iter().filter(|(a, b)| pill.crosses(*a, *b)).count(),
                    )
                };
                let held = kept
                    .iter()
                    .find(|(k, _)| *k == id)
                    .map(|(_, spot)| *spot)
                    .filter(|spot| spots.get(*spot).is_some_and(|at| clashes(*at) == (0, 0)));
                let spot = held.unwrap_or_else(|| {
                    let mut best = ((usize::MAX, usize::MAX), 0);
                    for (n, at) in spots.iter().enumerate() {
                        let count = clashes(*at);
                        if count < best.0 {
                            best = (count, n);
                        }
                        if count == (0, 0) {
                            break;
                        }
                    }
                    best.1
                });
                let at = spots[spot];
                taken.push(Rect::pill(at, world_per_px, width(id)));
                (Some(at), Some(spot))
            };
            Placed {
                id,
                ruler,
                at,
                spot,
            }
        })
        .collect()
}

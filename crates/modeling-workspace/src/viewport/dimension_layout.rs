//! Where dimension values sit: where the user dragged them, else the first
//! spot free of the other values and the sketch's curves.

use super::camera::Camera;
use super::layout_memo::Inputs;
use super::picking::screen_ray;
use super::ruler::{self, Measure, Ruler};
use super::sketch_mode::{cursor_on_plane, LiveSize};
use super::spot_grid::SpotGrid;
use super::state::ModelingViewportState;
use modeling_module::inputs::ProjectInputs;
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
pub const DEFAULT_PILL_PX: f64 = 84.0;

/// Pixels beyond a pill's half height tried across a length's span for its value, nearest first.
const CLEAR_PX: [f64; 5] = [4.0, 13.0, 22.0, 40.0, 58.0];

/// Positions along the span tried for a length, as fractions of the span from its middle.
const ALONG: [f64; 3] = [0.0, 0.3, -0.3];

/// Positions along the line tried for a length placed by its creation click,
/// as fractions of its span or of [`SLIDE_PILLS`] pill widths when that is longer.
const SLIDE: [f64; 7] = [0.0, 0.25, -0.25, 0.45, -0.45, 0.7, -0.7];

/// Pill widths a length's value slides over at least, so a short span still has spots clear of its neighbours.
const SLIDE_PILLS: f64 = 3.0;

/// Pixels beyond the rim and directions tried for a radius or diameter nobody placed.
const RIM_PX: [f64; 2] = [10.0, 34.0];
const RIM_DEGREES: [f64; 8] = [45.0, 135.0, -45.0, -135.0, 90.0, -90.0, 0.0, 180.0];

#[derive(Debug, Clone, Copy)]
struct Rect {
    min: Point2D,
    max: Point2D,
}

impl Rect {
    fn pill_sized(at: Point2D, world_per_px: f64, width_px: f64, half_height_px: f64) -> Self {
        let half_width = width_px.mul_add(0.5, PILL_MARGIN_PX) * world_per_px;
        let half_height = half_height_px * world_per_px;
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

/// The sketch's curves as straight segments, each with the id of its curve.
#[must_use]
pub fn curve_segments(
    sketch: &Sketch,
    inputs: &dyn ProjectInputs,
) -> Vec<(Uuid, (Point2D, Point2D))> {
    let mut out = vec![];
    let ring = |center: Point2D, radius: f64, start: f64, sweep: f64| {
        let steps = 24;
        let at = |i: u32| {
            let t = (f64::from(i) / f64::from(steps)).mul_add(sweep, start);
            Point2D::new(
                radius.mul_add(t.cos(), center.x),
                radius.mul_add(t.sin(), center.y),
            )
        };
        (0..steps).map(|i| (at(i), at(i + 1))).collect::<Vec<_>>()
    };
    for (id, entity) in &sketch.entities {
        match entity {
            SketchEntity::Ellipse { .. }
            | SketchEntity::EllipticalArc { .. }
            | SketchEntity::Spline { .. }
            | SketchEntity::Curve(_)
            | SketchEntity::Text(_) => {
                for points in super::sketch_mode::entity_strokes(sketch, *id, &[], &[], inputs) {
                    out.extend(points.windows(2).map(|pair| (*id, (pair[0], pair[1]))));
                }
            }
            SketchEntity::Line { start, end } => {
                if let (Some(a), Some(b)) =
                    (sketch.point_position(*start), sketch.point_position(*end))
                {
                    out.push((*id, (a, b)));
                }
            }
            SketchEntity::Circle { center, radius } => {
                if let Some(c) = sketch.point_position(*center) {
                    let ring = ring(c, *radius, 0.0, std::f64::consts::TAU);
                    out.extend(ring.into_iter().map(|segment| (*id, segment)));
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
                    let ring = ring(c, c.distance(s), from, sweep);
                    out.extend(ring.into_iter().map(|segment| (*id, segment)));
                }
            }
            SketchEntity::Projected { .. } => {}
        }
    }
    out
}

/// The box on the sketch plane `frame` around `rect` of the window, `None` where it looks past the plane.
#[must_use]
pub fn box_on_plane(
    camera: &Camera,
    frame: &ResolvedFrame,
    rect: iced::Rectangle,
    bounds: iced::Rectangle,
) -> Option<(Point2D, Point2D)> {
    let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
    let corners = [
        (rect.x, rect.y),
        (right, rect.y),
        (right, bottom),
        (rect.x, bottom),
    ]
    .map(|(x, y)| cursor_on_plane(&screen_ray(camera, iced::Point::new(x, y), bounds), frame));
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
        let rect = iced::Rectangle {
            x: cover.x.mul_add(bounds.width, bounds.x),
            y: cover.y.mul_add(bounds.height, bounds.y),
            width: cover.width * bounds.width,
            height: cover.height * bounds.height,
        };
        box_on_plane(camera, frame, rect, bounds)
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

/// Pixels a pill of `width` by `height` reaches across the span of `ruler` from its middle.
fn across_reach_px(ruler: &Ruler, (width, height): (f64, f64)) -> f64 {
    let (dx, dy) = (ruler.to.x - ruler.from.x, ruler.to.y - ruler.from.y);
    let length = dx.hypot(dy).max(1e-12);
    (width / 2.0).mul_add(dy.abs() / length, height / 2.0 * dx.abs() / length)
}

/// Size in pixels of the value pill of a ruler before the application measured it.
pub const DEFAULT_RULER_PILL: (f64, f64) = (DEFAULT_PILL_PX, 24.0);

/// Where the value of a ruler nobody placed shows: a length's pill a click's reach off its span,
/// a radius's or diameter's outside its rim.
///
/// `pill` is the pill's width and height in pixels. A length's value takes the other
/// side of the span when its usual spot lies under more of the `covered` boxes, under as
/// many while its pill lies on more curves of `sketch`, or on as many while more of them
/// cross its dimension line, a radial value the direction around the rim under the fewest,
/// and `None` keeps the usual spot.
#[must_use]
pub fn ruler_spot(
    ruler: &Ruler,
    sketch: &Sketch,
    inputs: &dyn ProjectInputs,
    world_per_px: f64,
    pill: (f64, f64),
    covered: &[(Point2D, Point2D)],
) -> Option<Point2D> {
    let (width, height) = pill;
    match ruler.measure {
        Measure::Length => {}
        Measure::Diameter | Measure::Radius => {
            let center = rim_center(ruler);
            let side = (ruler.to.y - center.y).atan2(ruler.to.x - center.x);
            return outside_rim(ruler, world_per_px, pill, covered, side);
        }
        Measure::Angle => return None,
    }
    let reach_px = across_reach_px(ruler, pill) + super::inference::ENTITY_SNAP_PX;
    let offset_px = ruler::OFFSET_PX.max(reach_px);
    let offset = offset_px * world_per_px;
    let curves = curve_segments(sketch, inputs);
    let clashes = |((from, to), at): ((Point2D, Point2D), Point2D)| {
        let pill = Rect::pill_sized(at, world_per_px, width, height / 2.0);
        (
            covered
                .iter()
                .filter(|&&(min, max)| Rect { min, max }.overlaps(&pill))
                .count(),
            curves
                .iter()
                .filter(|&&(_, (a, b))| pill.crosses(a, b))
                .count(),
            curves
                .iter()
                .filter(|&&(_, (a, b))| cuts(from, to, a, b))
                .count(),
        )
    };
    let (usual, other) = (ruler.layout(None, offset), ruler.layout(None, -offset));
    if clashes(other) < clashes(usual) {
        Some(other.1)
    } else {
        (offset_px > ruler::OFFSET_PX).then_some(usual.1)
    }
}

/// Whether segment `a`-`b` crosses the dimension line `from`-`to` between its ends, so a
/// curve the line only reaches at an end, like the side of a rectangle, does not count.
fn cuts(from: Point2D, to: Point2D, a: Point2D, b: Point2D) -> bool {
    /// The share of the dimension line at each end a crossing must stay clear of.
    const END: f64 = 0.01;
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let (ex, ey) = (b.x - a.x, b.y - a.y);
    let denominator = dx.mul_add(ey, -(dy * ex));
    if denominator.abs() < f64::EPSILON {
        return false;
    }
    let (fx, fy) = (a.x - from.x, a.y - from.y);
    let t = fx.mul_add(ey, -(fy * ex)) / denominator;
    let u = fx.mul_add(dy, -(fy * dx)) / denominator;
    (END..=1.0 - END).contains(&t) && (0.0..=1.0).contains(&u)
}

/// The boxes the values of `placed` cover, their pills `widths` wide (else a default) and `pill_height_px` high.
#[must_use]
pub fn value_boxes(
    placed: &[Placed],
    world_per_px: f64,
    widths: &[(Uuid, f64)],
    pill_height_px: f64,
) -> Vec<(Point2D, Point2D)> {
    placed
        .iter()
        .map(|placed| {
            let at = placed
                .at
                .unwrap_or_else(|| placed.ruler.layout(None, ruler::OFFSET_PX * world_per_px).1);
            let width = value_width(widths, placed.id);
            let pill = Rect::pill_sized(at, world_per_px, width, pill_height_px / 2.0);
            (pill.min, pill.max)
        })
        .collect()
}

/// How wide the value pill of the dimension `id` is in pixels, by the `widths` the
/// application measured.
#[must_use]
pub fn value_width(widths: &[(Uuid, f64)], id: Uuid) -> f64 {
    widths
        .iter()
        .find(|(known, _)| *known == id)
        .map_or(DEFAULT_PILL_PX, |(_, width)| *width)
}

/// How high value pills are in pixels, under touch density when `touch`.
#[must_use]
pub const fn pill_height_px(touch: bool) -> f64 {
    if touch {
        TOUCH_PILL_PX
    } else {
        2.0 * PILL_HALF_HEIGHT_PX
    }
}

/// Height of a value pill under touch density.
const TOUCH_PILL_PX: f64 = 44.0;

/// Where the values of the live sizes `rulers` sit, clear of the `covered` boxes and each other where a spot allows.
///
/// A length keeps the side of its span away from the middle of the shape until every distance
/// there is covered. A radius or diameter sits outside its rim, toward `side` (radians).
#[must_use]
pub fn ruler_spots(
    rulers: &[&Ruler],
    world_per_px: f64,
    pill_height_px: f64,
    covered: &[(Point2D, Point2D)],
    side: Option<f64>,
) -> Vec<Point2D> {
    let half_height = pill_height_px / 2.0;
    let ends = || rulers.iter().flat_map(|r| [r.from, r.to]);
    let low = ends().reduce(|a, b| Point2D::new(a.x.min(b.x), a.y.min(b.y)));
    let high = ends().reduce(|a, b| Point2D::new(a.x.max(b.x), a.y.max(b.y)));
    let middle = low.zip(high).map(|(low, high)| {
        Point2D::new(f64::midpoint(low.x, high.x), f64::midpoint(low.y, high.y))
    });
    let mut covered = covered.to_vec();
    rulers
        .iter()
        .map(|ruler| {
            let at = side
                .and_then(|side| {
                    outside_rim(
                        ruler,
                        world_per_px,
                        (DEFAULT_PILL_PX, pill_height_px),
                        &covered,
                        side,
                    )
                })
                .or_else(|| live_length_spot(ruler, world_per_px, half_height, &covered, middle))
                .unwrap_or_else(|| ruler.layout(None, ruler::OFFSET_PX * world_per_px).1);
            let pill = Rect::pill_sized(at, world_per_px, DEFAULT_PILL_PX, half_height);
            covered.push((pill.min, pill.max));
            at
        })
        .collect()
}

/// The first spot of a length's value under none of the `covered` boxes, else the one under the
/// fewest, trying the side of its span away from `middle` first.
fn live_length_spot(
    ruler: &Ruler,
    world_per_px: f64,
    half_height_px: f64,
    covered: &[(Point2D, Point2D)],
    middle: Option<Point2D>,
) -> Option<Point2D> {
    if ruler.measure != Measure::Length {
        return None;
    }
    let away = match middle.map(|at| ruler.offset_through(at)) {
        Some(offset) if offset > 0.0 => -1.0,
        _ => 1.0,
    };
    let reach_px = across_reach_px(ruler, (DEFAULT_PILL_PX, 2.0 * half_height_px));
    let spots = [away, -away].into_iter().flat_map(|side: f64| {
        CLEAR_PX.iter().flat_map(move |clear| {
            let clear = clear.max(super::inference::ENTITY_SNAP_PX);
            ALONG.iter().map(move |f| {
                ruler.placed_at(DimensionPlacement {
                    along: Some(f * ruler.span()),
                    across: side * (reach_px + clear) * world_per_px,
                })
            })
        })
    });
    least_covered(
        spots,
        world_per_px,
        DEFAULT_PILL_PX,
        half_height_px,
        covered,
    )
}

/// Pixels the length of a running chain's line keeps off the line, so its value covers neither of
/// the line's ends, the pointer at one and the check dot on the other.
const CHAIN_CLEAR_PX: f64 = 16.0;

/// Pixels around a point that closes the chain which no value covers where a spot allows.
const CLOSING_CLEAR_PX: f64 = 14.0;

/// The boxes around the points `closing` a chain that its values keep clear of.
#[must_use]
pub fn closing_boxes(closing: &[Point2D], world_per_px: f64) -> Vec<(Point2D, Point2D)> {
    let reach = CLOSING_CLEAR_PX * world_per_px;
    closing
        .iter()
        .map(|at| {
            (
                Point2D::new(at.x - reach, at.y - reach),
                Point2D::new(at.x + reach, at.y + reach),
            )
        })
        .collect()
}

/// Where the value of a running chain's line shows in a pill of `width` by `height` pixels: off
/// the line on `side`, over none of the points `closing` the chain, and then under the fewest
/// `covered` boxes.
#[must_use]
pub fn chain_spot(
    ruler: &Ruler,
    world_per_px: f64,
    (width, height): (f64, f64),
    covered: &[(Point2D, Point2D)],
    (closing, side): (&[Point2D], f64),
) -> Point2D {
    let reach_px = across_reach_px(ruler, (2.0f64.mul_add(PILL_MARGIN_PX, width), height));
    let closing = closing_boxes(closing, world_per_px);
    let clear = std::iter::once(CHAIN_CLEAR_PX)
        .chain(CLEAR_PX.into_iter().filter(|px| *px > CHAIN_CLEAR_PX));
    clear
        .flat_map(|clear| [side, -side].map(|side| side * (reach_px + clear) * world_per_px))
        .flat_map(|across| ALONG.map(|along| (across, along * ruler.span())))
        .map(|(across, along)| {
            ruler.placed_at(DimensionPlacement {
                along: Some(along),
                across,
            })
        })
        .enumerate()
        .min_by_key(|(order, at)| {
            let pill = Rect::pill_sized(*at, world_per_px, width, height / 2.0);
            let under = |boxes: &[(Point2D, Point2D)]| {
                (boxes.iter())
                    .filter(|&&(min, max)| Rect { min, max }.overlaps(&pill))
                    .count()
            };
            (under(&closing), under(covered), *order)
        })
        .map_or_else(
            || ruler.layout(None, ruler::OFFSET_PX * world_per_px).1,
            |(_, at)| at,
        )
}

/// The first of `spots` whose pill lies under none of the `covered` boxes, else the one under the fewest.
fn least_covered(
    spots: impl IntoIterator<Item = Point2D>,
    world_per_px: f64,
    width_px: f64,
    half_height_px: f64,
    covered: &[(Point2D, Point2D)],
) -> Option<Point2D> {
    let mut best: Option<(usize, Point2D)> = None;
    for at in spots {
        let pill = Rect::pill_sized(at, world_per_px, width_px, half_height_px);
        let count = covered
            .iter()
            .filter(|&&(min, max)| Rect { min, max }.overlaps(&pill))
            .count();
        if best.is_none_or(|(least, _)| count < least) {
            best = Some((count, at));
        }
        if count == 0 {
            break;
        }
    }
    best.map(|(_, at)| at)
}

/// Whether the two lengths of a rectangle or ellipse show in one joined value, while both are shorter on screen than a pill.
#[must_use]
pub fn joined(sizes: &[LiveSize], world_per_px: f64) -> bool {
    sizes.len() == 2
        && sizes
            .iter()
            .all(|size| size.measure.is_some() && size.value < DEFAULT_PILL_PX * world_per_px)
}

/// Pixels between the joined value and the shape's first point.
const JOINED_GAP_PX: f64 = 6.0;

/// Where the joined value of `width_px` sits beside the shape's first point `first`: diagonally
/// away from its other corner `corner` where no `covered` box or the shape lies, else under the fewest.
#[must_use]
pub fn joined_spot(
    first: Point2D,
    corner: Point2D,
    world_per_px: f64,
    (width_px, height_px): (f64, f64),
    covered: &[(Point2D, Point2D)],
) -> Point2D {
    let half_height = height_px / 2.0;
    let away = |d: f64| if d > 0.0 { -1.0_f64 } else { 1.0 };
    let (sx, sy) = (away(corner.x - first.x), away(corner.y - first.y));
    let dx = width_px.mul_add(0.5, JOINED_GAP_PX) * world_per_px;
    let dy = (half_height + JOINED_GAP_PX) * world_per_px;
    let shape = (
        Point2D::new(first.x.min(corner.x), first.y.min(corner.y)),
        Point2D::new(first.x.max(corner.x), first.y.max(corner.y)),
    );
    let covered: Vec<_> = covered.iter().copied().chain([shape]).collect();
    let spots = [(sx, sy), (sx, -sy), (-sx, sy), (-sx, -sy)]
        .map(|(x, y): (f64, f64)| Point2D::new(x.mul_add(dx, first.x), y.mul_add(dy, first.y)));
    least_covered(spots, world_per_px, width_px, half_height, &covered).unwrap_or(spots[0])
}

/// The center of the circle a radius or diameter measures.
fn rim_center(ruler: &Ruler) -> Point2D {
    if ruler.measure == Measure::Diameter {
        Point2D::new(
            f64::midpoint(ruler.from.x, ruler.to.x),
            f64::midpoint(ruler.from.y, ruler.to.y),
        )
    } else {
        ruler.from
    }
}

/// The spot of a radius or diameter value whose pill of `width` by `height` pixels clears its
/// circle, the fewest `covered` boxes and then nearest `side` (radians).
fn outside_rim(
    ruler: &Ruler,
    world_per_px: f64,
    (width_px, height_px): (f64, f64),
    covered: &[(Point2D, Point2D)],
    side: f64,
) -> Option<Point2D> {
    if !matches!(ruler.measure, Measure::Diameter | Measure::Radius) {
        return None;
    }
    let center = rim_center(ruler);
    let half_height_px = height_px / 2.0;
    let radius = center.distance(ruler.to);
    let half_width = width_px.mul_add(0.5, PILL_MARGIN_PX);
    let spot = |angle: f64| {
        let (sin, cos) = angle.sin_cos();
        let clear = half_width.mul_add(cos.abs(), half_height_px * sin.abs()) + RIM_PX[0];
        let r = clear.mul_add(world_per_px, radius);
        Point2D::new(r.mul_add(cos, center.x), r.mul_add(sin, center.y))
    };
    let clashes = |angle: f64| {
        let pill = Rect::pill_sized(spot(angle), world_per_px, width_px, half_height_px);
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
    width_px: f64,
    half_height_px: f64,
) -> Vec<Point2D> {
    match (ruler.measure, stored) {
        (Measure::Length, Some(placement)) if placement.along.is_none() => SLIDE
            .iter()
            .map(|f| {
                let slide = ruler.span().max(SLIDE_PILLS * width_px * world_per_px);
                ruler.placed_at(DimensionPlacement {
                    along: Some(f * slide),
                    ..placement
                })
            })
            .collect(),
        (_, Some(placement)) => vec![ruler.placed_at(placement)],
        (Measure::Length, None) => CLEAR_PX
            .iter()
            .flat_map(|clear| [1.0, -1.0].map(|side| side * (half_height_px + clear)))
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
            let center = rim_center(ruler);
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

/// Points tried last for an offset's value in a sketch with a text, past the copy and past the source, where letters
/// around the copy leave none beside the span.
fn past_ends(ruler: &Ruler, world_per_px: f64, width_px: f64, half_height_px: f64) -> [Point2D; 2] {
    let span = ruler.span().max(1e-12);
    let half = (width_px / 2.0).mul_add(
        (ruler.to.x - ruler.from.x).abs(),
        half_height_px * (ruler.to.y - ruler.from.y).abs(),
    ) / span;
    let along = (half + CLEAR_PX[0] + PILL_MARGIN_PX).mul_add(world_per_px, span / 2.0);
    [along, -along].map(|along| {
        ruler.placed_at(DimensionPlacement {
            along: Some(along),
            across: 0.0,
        })
    })
}

/// Where the values of the active `sketch` show in the view `state` at `world_per_px`, clear of the `covered` boxes.
#[must_use]
pub fn shown(
    state: &ModelingViewportState,
    sketch: &Sketch,
    world_per_px: f64,
    covered: &[(Point2D, Point2D)],
) -> Vec<Placed> {
    let closing = closing_boxes(&state.tools.tool_state.closing, world_per_px);
    let covered = &[covered, &closing].concat();
    state.tools.layouts.layout(Inputs {
        sketch,
        preview: &state.tools.drag_preview,
        radii: &state.tools.drag_radii,
        world_per_px,
        widths: &state.inbox.dimension_widths,
        pill_height_px: pill_height_px(state.inbox.touch_density),
        dragged: state.tools.dimension_drag.and_then(|d| Some((d.id, d.at?))),
        covered,
        spots: &state.tools.dimension_spots,
        files: &state.tools.sketch_files,
    })
}

/// Where every dimension and offset distance of `sketch` shows its value, an offset by its pattern id.
///
/// The geometry is moved to `preview` points and `radii`, `widths` holds the
/// pixel widths of the pills, `pill_height_px` their height, `dragged` the value being dragged and `covered`
/// the boxes the floating panels hide. Values the user placed stay put. The
/// others keep their `kept` spot while it overlaps no panel, no other value
/// and no curve, and no other such spot has fewer curves crossing a length's
/// dimension line between its extension lines. Else they take, in constraint
/// order, the first spot under the fewest panels, then over the fewest values,
/// then on the fewest letters, then on the fewest curves, then with the fewest
/// crossing its dimension line.
/// Values left over another value then take their spots first when that leaves fewer so.
#[must_use]
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn layout(
    sketch: &Sketch,
    preview: &[(Uuid, Point2D)],
    radii: &[(Uuid, f64)],
    world_per_px: f64,
    widths: &[(Uuid, f64)],
    pill_height_px: f64,
    dragged: Option<(Uuid, Point2D)>,
    covered: &[(Point2D, Point2D)],
    kept: &[(Uuid, usize)],
    inputs: &dyn ProjectInputs,
) -> Vec<Placed> {
    let pill = |at: Point2D, width_px: f64| {
        Rect::pill_sized(at, world_per_px, width_px, pill_height_px / 2.0)
    };
    let width = |id: Uuid| {
        widths
            .iter()
            .find(|(i, _)| *i == id)
            .map_or(DEFAULT_PILL_PX, |(_, w)| *w)
    };
    let moved = ruler::moved(sketch, preview, radii);
    let (letters, curves): (Vec<_>, Vec<_>) = curve_segments(&moved, inputs)
        .into_iter()
        .partition(|(id, _)| moved.text(*id).is_some());
    let segments = |lines: Vec<(Uuid, _)>| lines.into_iter().map(|(_, s)| s).collect::<Vec<_>>();
    let (letters, curves) = (segments(letters), segments(curves));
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
                    let spots = candidates(
                        &ruler,
                        sketch.dimension_label(*id),
                        world_per_px,
                        width(*id),
                        pill_height_px / 2.0,
                    );
                    (*id, ruler, spots)
                }
            })
        })
        .chain(moved.patterns.iter().filter_map(|(id, _)| {
            let ruler = ruler::of_offset(&moved, *id)?;
            let half_height = pill_height_px / 2.0;
            let mut spots = candidates(&ruler, None, world_per_px, width(*id), half_height);
            if !letters.is_empty() {
                spots.extend(past_ends(&ruler, world_per_px, width(*id), half_height));
            }
            Some((*id, ruler, spots))
        }))
        .collect();
    let covered: Vec<Rect> = covered
        .iter()
        .map(|&(min, max)| Rect { min, max })
        .collect();
    let fixed: Vec<Rect> = dimensions
        .iter()
        .filter(|(_, _, spots)| spots.len() <= 1)
        .map(|(id, ruler, spots)| {
            let at = spots
                .first()
                .copied()
                .unwrap_or_else(|| ruler.layout(None, ruler::OFFSET_PX * world_per_px).1);
            pill(at, width(*id))
        })
        .collect();
    let natural: Vec<usize> = (0..dimensions.len()).collect();
    let widths: Vec<f64> = dimensions.iter().map(|(id, _, _)| width(*id)).collect();
    let pill = |at: Point2D, i: usize| pill(at, widths[i]);
    let spots = dimensions
        .iter()
        .flat_map(|(_, _, spots)| spots.iter().copied());
    let cell = (
        DEFAULT_PILL_PX * world_per_px,
        pill_height_px * world_per_px,
    );
    let (mut near_lines, taken) = grids([&letters, &curves], spots, fixed, cell);
    let mut place = |order: &[usize]| {
        place_in_order(
            order,
            &dimensions,
            pill,
            taken.clone(),
            &covered,
            &mut near_lines,
            kept,
        )
    };
    let (mut spots, on_values) = place(&natural);
    if !on_values.is_empty() {
        let first: Vec<usize> = on_values
            .iter()
            .chain(natural.iter().filter(|i| !on_values.contains(i)))
            .copied()
            .collect();
        let (again, still) = place(&first);
        if still.len() < on_values.len() {
            spots = again;
        }
    }
    dimensions
        .into_iter()
        .zip(spots)
        .map(|((id, ruler, _), (at, spot))| Placed {
            id,
            ruler,
            at,
            spot,
        })
        .collect()
}

/// The segments of the letters and curves, `lines`, and the values `fixed` by where they lie, in cells of about `cell` around the segments and `spots`.
fn grids(
    lines: [&[(Point2D, Point2D)]; 2],
    spots: impl Iterator<Item = Point2D>,
    fixed: Vec<Rect>,
    cell: (f64, f64),
) -> ([SpotGrid<(Point2D, Point2D)>; 2], SpotGrid<Rect>) {
    let (low, high) = lines
        .into_iter()
        .flatten()
        .flat_map(|(a, b)| [*a, *b])
        .chain(spots)
        .map(|p| (p, p))
        .reduce(|(low, high), (p, _)| {
            (
                Point2D::new(low.x.min(p.x), low.y.min(p.y)),
                Point2D::new(high.x.max(p.x), high.y.max(p.y)),
            )
        })
        .unwrap_or_default();
    let near_lines = lines.map(|segments| {
        let mut near = SpotGrid::new(low, high, cell);
        for &(a, b) in segments {
            near.insert_segment((a, b), a, b);
        }
        near
    });
    let mut taken = SpotGrid::new(low, high, cell);
    for rect in fixed {
        taken.insert_box(rect, rect.min, rect.max);
    }
    (near_lines, taken)
}

/// Where a value shows and which of its automatic spots that is.
type Spot = (Option<Point2D>, Option<usize>);

/// How many panels, values, letters and curves a value lies on at a spot and how many lines cross its dimension line.
type Clashes = (usize, usize, usize, usize, usize);

/// Each value's spot when placed in `order`, and the values left on another value.
fn place_in_order(
    order: &[usize],
    dimensions: &[(Uuid, Ruler, Vec<Point2D>)],
    pill: impl Fn(Point2D, usize) -> Rect,
    mut taken: SpotGrid<Rect>,
    covered: &[Rect],
    [letters, curves]: &mut [SpotGrid<(Point2D, Point2D)>; 2],
    kept: &[(Uuid, usize)],
) -> (Vec<Spot>, Vec<usize>) {
    let mut placed = vec![(None, None); dimensions.len()];
    let mut on_values = Vec::new();
    for &i in order {
        let (id, ruler, spots) = &dimensions[i];
        if spots.len() <= 1 {
            placed[i] = (spots.first().copied(), None);
            continue;
        }
        // The panels, values, letters and curves at a spot and the lines across its dimension line, `None` where they are no fewer than `least`.
        let mut clashes = |at: Point2D, least: Clashes| -> Option<Clashes> {
            let up_to = |tied: bool, count: usize| if tied { count } else { usize::MAX };
            let pill = pill(at, i);
            let panels = covered.iter().filter(|c| c.overlaps(&pill)).count();
            if panels > least.0 {
                return None;
            }
            let bounds = (pill.min, pill.max);
            let tied = panels == least.0;
            let values = taken.count(bounds, up_to(tied, least.1), |t| t.overlaps(&pill))?;
            let tied = tied && values == least.1;
            let on_letters =
                letters.count(bounds, up_to(tied, least.2), |(a, b)| pill.crosses(*a, *b))?;
            let tied = tied && on_letters == least.2;
            let crossed =
                curves.count(bounds, up_to(tied, least.3), |(a, b)| pill.crosses(*a, *b))?;
            let most = if tied && crossed == least.3 {
                least.4.checked_sub(1)?
            } else {
                usize::MAX
            };
            let cut = if ruler.measure == Measure::Length {
                let (from, to) = ruler.layout(Some(at), 0.0).0;
                let across = |(a, b): &(Point2D, Point2D)| cuts(from, to, *a, *b);
                let letters = letters.count_along((from, to), most, across)?;
                letters + curves.count_along((from, to), most - letters, across)?
            } else {
                0
            };
            Some((panels, values, on_letters, crossed, cut))
        };
        let held = kept
            .iter()
            .find(|(k, _)| k == id)
            .and_then(|(_, spot)| Some((clashes(*spots.get(*spot)?, (0, 0, 0, 1, 0))?, *spot)));
        // The held spot goes first, so only a spot that counts less takes the value from it.
        let most = usize::MAX;
        let mut best = held.unwrap_or(((most, most, most, most, most), 0));
        for (n, at) in spots.iter().enumerate() {
            if best.0 == (0, 0, 0, 0, 0) {
                break;
            }
            if let Some(count) = clashes(*at, best.0) {
                best = (count, n);
            }
        }
        let (count, spot) = best;
        let at = spots[spot];
        if count.1 > 0 {
            on_values.push(i);
        }
        let pill = pill(at, i);
        taken.insert_box(pill, pill.min, pill.max);
        placed[i] = (Some(at), Some(spot));
    }
    (placed, on_values)
}

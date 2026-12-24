//! Where the constraint glyphs of a sketch sit on screen: in a row beside the curve or point they hold.
//!
//! A row's place follows from the geometry of the sketch, the zoom, how many glyphs it has and
//! the values, never from which other rows there are or show, so it can't jump as those change.

use iced::{Point, Rectangle, Size, Vector};
use modeling_module::free_curve::Chain;
use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, X_AXIS, Y_AXIS};
use modeling_module::oval::OvalPart;
use modeling_workspace::viewport::sketch_mode::SketchPick;
use uuid::Uuid;

/// Size of an [`icara::glyph_button`] as drawn.
pub const PLATE: Size = Size::new(24.0, 18.0);

/// Pixels between a curve and the plates beside it, and what a narrow gap between curves leaves of them.
const CURVE_GAP: f32 = 10.0;
const TIGHT_GAP: f32 = 3.0;

/// How far into a narrow gap a row centers, nearer to its own curve, so in a small rectangle the rows of two sides stand apart.
const INTO_GAP: f32 = 0.375;

/// Pixels from the origin to the first glyph of an axis, past the glyph of a point there.
const AXIS_START: f32 = 44.0;

/// How much of the best room beside a curve the usual spot needs to be taken.
const ENOUGH_ROOM: f64 = 0.6;

/// Millimeters between points taken as one.
const SAME_POINT: f64 = 1e-4;

type Segment = (Point2D, Point2D);

/// Half of what a glyph takes presses on around its center: its plate, or a finger's reach.
fn half_reach() -> Vector {
    if icara::density::touch() {
        let half = icara::density::TOUCH_TARGET / 2.0;
        Vector::new(half, half)
    } else {
        Vector::new(PLATE.width / 2.0, PLATE.height / 2.0)
    }
}

/// How far apart two glyph centers of a row lie, across or down, so neither takes the presses on the other's plate.
fn pitch() -> Vector {
    let half = half_reach();
    Vector::new(
        half.x + PLATE.width / 2.0 + 2.0,
        half.y + PLATE.height / 2.0 + 2.0,
    )
}

fn unit(v: Vector) -> Option<Vector> {
    let length = v.x.hypot(v.y);
    (length > 1e-3).then(|| v * (1.0 / length))
}

fn dot(a: Vector, b: Vector) -> f32 {
    a.x.mul_add(b.x, a.y * b.y)
}

/// How far a box of `half` size reaches from its center in the direction `v`.
fn extent(half: Vector, v: Vector) -> f32 {
    half.x.mul_add(v.x.abs(), half.y * v.y.abs())
}

fn half_plate() -> Vector {
    Vector::new(PLATE.width / 2.0, PLATE.height / 2.0)
}

/// `at` moved by `distance` in the direction `v` of the sketch.
const fn moved(at: Point2D, v: Point2D, distance: f64) -> Point2D {
    Point2D::new(v.x.mul_add(distance, at.x), v.y.mul_add(distance, at.y))
}

/// `p` from `at` as its distances along `out` and across it.
fn local(at: Point2D, out: Point2D, p: Point2D) -> (f64, f64) {
    let (x, y) = (p.x - at.x, p.y - at.y);
    (x.mul_add(out.x, y * out.y), x.mul_add(-out.y, y * out.x))
}

/// A place on a curve a row may sit beside.
struct Spot {
    /// The place in the sketch and the direction from the curve to the row.
    from: Point2D,
    normal: Point2D,
    /// The same on screen.
    at: Point,
    out: Vector,
    /// Direction of the row: to the right, or down when upright.
    along: Vector,
    /// Screen pixels per millimeter.
    scale: f64,
    /// Pixels of a line before and after `at`, which a row stays between where it fits.
    ends: Option<(f32, f32)>,
}

impl Spot {
    /// The spot at `from` on a curve running in the direction `tangent` there, about `size` large.
    fn new(
        from: Point2D,
        tangent: Point2D,
        normal: Point2D,
        size: f64,
        project: &impl Fn(Point2D) -> Option<Point>,
    ) -> Option<Self> {
        let at = project(from)?;
        let step = 0.1 * size;
        let curve =
            unit(project(moved(from, tangent, step))? - at).unwrap_or(Vector::new(1.0, 0.0));
        let toward = project(moved(from, normal, step))? - at;
        let mut above = Vector::new(curve.y, -curve.x);
        if !is_above(above) {
            above *= -1.0;
        }
        Some(Self {
            from,
            normal,
            at,
            out: if dot(above, toward) < 0.0 {
                above * -1.0
            } else {
                above
            },
            along: Vector::new(-above.y, above.x),
            scale: f64::from(toward.x.hypot(toward.y)) / step.max(1e-9),
            ends: None,
        })
    }

    /// Radius of the largest circle touching the curve here on this side and crossing none of
    /// `others`, at most `limit`.
    fn room(&self, others: &[Segment], limit: f64) -> f64 {
        // A circle through a point `out` and `across` away has the radius (out² + across²) / (2 out).
        let radius = |(out, across): (f64, f64)| {
            if out > 1e-9 {
                out.mul_add(out, across * across) / (2.0 * out)
            } else {
                f64::INFINITY
            }
        };
        others.iter().fold(limit, |room, (a, b)| {
            // A circle reaches no farther than twice its radius from where it touches the curve.
            if box_gap(self.from, *a, *b) >= 2.0 * room {
                return room;
            }
            let (a, b) = (
                local(self.from, self.normal, *a),
                local(self.from, self.normal, *b),
            );
            let d = (b.0 - a.0, b.1 - a.1);
            let at = |t: f64| radius((d.0.mul_add(t, a.0), d.1.mul_add(t, a.1)));
            let mut room = room.min(at(0.0)).min(at(1.0));
            // Where the radius along the segment is smallest: the roots of its derivative.
            let (dd, ad, aa) = (
                d.0.mul_add(d.0, d.1 * d.1),
                a.0.mul_add(d.0, a.1 * d.1),
                a.0.mul_add(a.0, a.1 * a.1),
            );
            let (qa, qb, qc) = (dd * d.0, dd * a.0, 2.0f64.mul_add(ad * a.0, -(aa * d.0)));
            let roots = if qa.abs() < 1e-12 * dd {
                [-qc / (2.0 * qb), f64::NAN]
            } else {
                let width = qb.mul_add(qb, -(qa * qc)).sqrt();
                [(-qb + width) / qa, (-qb - width) / qa]
            };
            for t in roots {
                if (0.0..=1.0).contains(&t) {
                    room = room.min(at(t));
                }
            }
            // A curve passing right through the spot leaves no room on either side.
            if crosses(a, b) {
                0.0
            } else {
                room
            }
        })
    }

    /// Pixels to the nearest of `others` straight out from the curve, within `half_width` pixels across.
    fn channel(&self, others: &[Segment], half_width: f32) -> f32 {
        let half = f64::from(half_width) / self.scale;
        let nearest = others.iter().fold(f64::INFINITY, |nearest, (a, b)| {
            let (a, b) = (
                local(self.from, self.normal, *a),
                local(self.from, self.normal, *b),
            );
            if a.1.max(b.1) < -half || a.1.min(b.1) > half {
                return nearest;
            }
            let at = |across: f64| {
                let t = (across.clamp(-half, half) - a.1) / (b.1 - a.1);
                if t.is_finite() {
                    (b.0 - a.0).mul_add(t, a.0)
                } else {
                    a.0.min(b.0)
                }
            };
            [at(a.1), at(b.1)]
                .into_iter()
                .filter(|out| *out > 1e-6)
                .fold(nearest, f64::min)
        });
        #[allow(clippy::cast_possible_truncation)]
        {
            (nearest * self.scale) as f32
        }
    }

    /// Centers of `count` glyphs in a row here, closer to the curve in a narrow gap to the next of `others`.
    #[allow(clippy::cast_precision_loss)]
    fn row(&self, count: usize, others: &[Segment]) -> Vec<Point> {
        let pitch = pitch();
        let step = (pitch.x / self.along.x.abs()).min(pitch.y / self.along.y.abs());
        let half_row = step * (count - 1) as f32 / 2.0;
        let half_width = half_row + extent(half_plate(), self.along);
        let gap = if icara::density::touch() {
            2.0
        } else {
            CURVE_GAP
        };
        let plate = extent(half_plate(), self.out);
        let usual = extent(half_reach(), self.out) + gap;
        let away = (self.channel(others, half_width) * INTO_GAP).clamp(plate + TIGHT_GAP, usual);
        let slide = self.ends.map_or(0.0, |(before, after)| {
            let keep = (half_width + 2.0).min(f32::midpoint(before, after));
            before.clamp(keep, before + after - keep) - before
        });
        let middle = self.at + self.out * away + self.along * slide;
        (0..count)
            .map(|k| middle + self.along * step.mul_add(k as f32, -half_row))
            .collect()
    }
}

/// How far the box around `a` and `b` lies from `p` across or up, at most the distance to the segment between them.
fn box_gap(p: Point2D, a: Point2D, b: Point2D) -> f64 {
    let gap = |p: f64, a: f64, b: f64| (a.min(b) - p).max(p - a.max(b));
    gap(p.x, a.x, b.x).max(gap(p.y, a.y, b.y))
}

/// Whether `out` points up on screen, or right where it runs level.
fn is_above(out: Vector) -> bool {
    dot(out, Vector::new(0.3, -1.0)) >= 0.0
}

/// Whether the segment between two [`local`] points runs through the spot they are local to, to its row's side.
fn crosses(a: (f64, f64), b: (f64, f64)) -> bool {
    let length = (b.0 - a.0).hypot(b.1 - a.1);
    let off = a.0.mul_add(b.1, -(a.1 * b.0)).abs();
    let between = a.0.mul_add(b.0, a.1 * b.1) <= SAME_POINT * length;
    off <= SAME_POINT * length && between && a.0.max(b.0) > SAME_POINT
}

/// The curves of a sketch as straight segments.
#[derive(Default)]
pub struct Curves(Vec<(Uuid, Segment)>);

impl Curves {
    pub fn of(sketch: &Sketch, inputs: &dyn ProjectInputs) -> Self {
        Self(modeling_workspace::viewport::dimension_layout::curve_segments(sketch, inputs))
    }

    /// The segments of all curves but `id` that come within `reach` of `at`.
    fn others(&self, id: Uuid, at: Point2D, reach: f64) -> Vec<Segment> {
        self.0
            .iter()
            .filter(|(other, (a, b))| *other != id && box_gap(at, *a, *b) <= reach)
            .map(|(_, segment)| *segment)
            .collect()
    }
}

/// The spots of the row beside line `a`-`b`, the usual one first.
fn line_spots(
    a: Point2D,
    b: Point2D,
    project: &impl Fn(Point2D) -> Option<Point>,
) -> Option<Vec<Spot>> {
    let length = a.distance(b).max(1e-9);
    let tangent = Point2D::new((b.x - a.x) / length, (b.y - a.y) / length);
    let normal = Point2D::new(-tangent.y, tangent.x);
    let (start, end) = (project(a)?, project(b)?);
    let middle = Spot::new(
        moved(a, tangent, length / 2.0),
        tangent,
        normal,
        length,
        project,
    )?;
    let normal = if is_above(middle.out) {
        normal
    } else {
        Point2D::new(-normal.x, -normal.y)
    };
    let forward = dot(middle.along, end - start) >= 0.0;
    // A steep line's row sits toward its upper end, past the glyphs above a level line below it.
    let usual = (0.2 * middle.along.y).mul_add(-middle.along.y.abs(), 0.5);
    [
        (usual, 1.0),
        (usual, -1.0),
        (0.25, 1.0),
        (0.75, 1.0),
        (0.25, -1.0),
        (0.75, -1.0),
    ]
    .into_iter()
    .map(|(t, side): (f32, f64)| {
        let from = f64::from(if forward { t } else { 1.0 - t }) * length;
        let normal = Point2D::new(side * normal.x, side * normal.y);
        let mut spot = Spot::new(moved(a, tangent, from), tangent, normal, length, project)?;
        let (before, after) = (spot.at.distance(start), spot.at.distance(end));
        spot.ends = Some(if forward {
            (before, after)
        } else {
            (after, before)
        });
        Some(spot)
    })
    .collect()
}

/// The spots of the row beside a circle or arc: outside its rim at each of `degrees`, then inside.
fn rim_spots(
    center: Point2D,
    radius: f64,
    degrees: &[f64],
    project: &impl Fn(Point2D) -> Option<Point>,
) -> Option<Vec<Spot>> {
    [1.0, -1.0]
        .into_iter()
        .flat_map(|side| degrees.iter().map(move |angle| (side, angle)))
        .map(|(side, angle)| {
            let (sin, cos) = angle.to_radians().sin_cos();
            Spot::new(
                moved(center, Point2D::new(cos, sin), radius),
                Point2D::new(-sin, cos),
                Point2D::new(side * cos, side * sin),
                radius,
                project,
            )
        })
        .collect()
}

/// The spots of the row beside an ellipse or part of one: outside it at each of `params`, then inside.
fn oval_spots(
    part: &OvalPart,
    params: &[f64],
    project: &impl Fn(Point2D) -> Option<Point>,
) -> Option<Vec<Spot>> {
    let [a, b] = part.oval.radii();
    [1.0, -1.0]
        .into_iter()
        .flat_map(|side| params.iter().map(move |param| (side, param)))
        .map(|(side, param)| {
            let run = part.oval.direction(part.start + param);
            let speed = run.x.hypot(run.y).max(1e-9);
            let along = Point2D::new(run.x / speed, run.y / speed);
            let out = Point2D::new(side * along.y, -side * along.x);
            Spot::new(part.at(*param), along, out, a.min(b), project)
        })
        .collect()
}

/// The spots of the row beside an axis, clear of the other one: past the origin, then before it.
fn axis_spots(
    axis: Point2D,
    count: usize,
    project: &impl Fn(Point2D) -> Option<Point>,
) -> Option<Vec<Spot>> {
    let origin = Point2D::new(0.0, 0.0);
    let normal = Point2D::new(axis.y, axis.x);
    let spot = Spot::new(origin, axis, normal, 1.0, project)?;
    let pitch = pitch();
    let step = (pitch.x / spot.along.x.abs()).min(pitch.y / spot.along.y.abs());
    #[allow(clippy::cast_precision_loss)]
    let start = step.mul_add((count - 1) as f32 / 2.0, AXIS_START);
    let direction = project(moved(origin, axis, 0.1))? - spot.at;
    let start = if dot(direction, spot.along) < 0.0 {
        -start
    } else {
        start
    };
    [start, -start]
        .into_iter()
        .map(|start| {
            let mut spot = Spot::new(origin, axis, normal, 1.0, project)?;
            spot.at += spot.along * start;
            Some(spot)
        })
        .collect()
}

/// A curve's spots for its row with the room each has, the one to take first.
fn curve_spots(
    sketch: &Sketch,
    curves: &Curves,
    id: Uuid,
    count: usize,
    project: &impl Fn(Point2D) -> Option<Point>,
) -> Option<(Vec<Spot>, Vec<Segment>)> {
    if id == X_AXIS || id == Y_AXIS {
        let axis = if id == X_AXIS { (1.0, 0.0) } else { (0.0, 1.0) };
        let spots = axis_spots(Point2D::new(axis.0, axis.1), count, project)?;
        return Some((spots, vec![]));
    }
    let position = |id| sketch.point_position(id);
    // Upper left first, the diameter value starts at the upper right.
    let around = [135.0, -135.0, -45.0, 45.0];
    let (spots, middle, size) = match sketch.entity(id)? {
        SketchEntity::Line { start, end } => {
            let (a, b) = (position(start)?, position(end)?);
            let middle = Point2D::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y));
            (line_spots(a, b, project)?, middle, a.distance(b))
        }
        SketchEntity::Circle { center, radius } => {
            let center = position(center)?;
            let spots = rim_spots(center, radius, &around, project)?;
            (spots, center, 2.0 * radius)
        }
        SketchEntity::Arc { center, start, end } => {
            let (center, start, end) = (position(center)?, position(start)?, position(end)?);
            let angle = |p: Point2D| (p.y - center.y).atan2(p.x - center.x).to_degrees();
            let from = angle(start);
            let sweep = (angle(end) - from).rem_euclid(360.0);
            let radius = center.distance(start);
            let degrees = [0.5, 0.25, 0.75].map(|t| sweep.mul_add(t, from));
            let spots = rim_spots(center, radius, &degrees, project)?;
            (spots, center, 2.0 * radius)
        }
        curve @ (SketchEntity::Spline { .. } | SketchEntity::Curve(_)) => {
            let chain = Chain::of(sketch, &curve)?;
            let middle = chain.at(chain.end() / 2.0);
            let run = chain.direction(chain.end() / 2.0);
            let [left, low, right, high] = chain.bounds();
            let size = (right - left).hypot(high - low);
            let half = size / 4.0 / run.x.hypot(run.y).max(1e-9);
            let a = Point2D::new(
                run.x.mul_add(-half, middle.x),
                run.y.mul_add(-half, middle.y),
            );
            let b = Point2D::new(run.x.mul_add(half, middle.x), run.y.mul_add(half, middle.y));
            (line_spots(a, b, project)?, middle, size)
        }
        curve @ SketchEntity::Ellipse { .. } => {
            let part = OvalPart::of(sketch, &curve)?;
            let toward = |degrees: f64| {
                let (sin, cos) = degrees.to_radians().sin_cos();
                let out = moved(part.oval.center, Point2D::new(cos, sin), 1.0);
                part.oval.toward(out) - part.start
            };
            let spots = oval_spots(&part, &around.map(toward), project)?;
            let [a, b] = part.oval.radii();
            (spots, part.oval.center, 2.0 * a.max(b))
        }
        curve @ SketchEntity::EllipticalArc { .. } => {
            let part = OvalPart::of(sketch, &curve)?;
            let params = [0.5, 0.25, 0.75].map(|t| t * part.sweep);
            let spots = oval_spots(&part, &params, project)?;
            let [a, b] = part.oval.radii();
            (spots, part.oval.center, 2.0 * a.max(b))
        }
        SketchEntity::Projected { .. } | SketchEntity::Text(_) => return None,
    };
    let scale = spots.first()?.scale.max(1e-9);
    // Nothing farther changes the room up to `size`, or a gap the row would move into.
    let others = curves.others(id, middle, 2.5f64.mul_add(size, 100.0 / scale));
    let rooms: Vec<f64> = spots.iter().map(|spot| spot.room(&others, size)).collect();
    let enough = ENOUGH_ROOM * rooms.iter().copied().fold(0.0, f64::max);
    let (mut good, rest): (Vec<_>, Vec<_>) = spots
        .into_iter()
        .zip(rooms)
        .partition(|(_, room)| *room >= enough);
    good.extend(rest);
    Some((good.into_iter().map(|(spot, _)| spot).collect(), others))
}

/// The rows of `count` glyphs that may start beside a point at `p`, the one to take first.
///
/// They start in the quarter that keeps farthest from the curves at the point and from the
/// side of a line its own row takes.
fn point_rows(
    sketch: &Sketch,
    curves: &Curves,
    p: Point2D,
    count: usize,
    project: &impl Fn(Point2D) -> Option<Point>,
) -> Option<Vec<Vec<Point>>> {
    let at = project(p)?;
    // Each direction a curve leaves in, with the side of a line its row is on.
    let mut leaving: Vec<(Vector, Option<Vector>)> = vec![];
    for (id, (a, b)) in &curves.0 {
        let length = a.distance(*b);
        if length < SAME_POINT {
            continue;
        }
        let tangent = Point2D::new((b.x - a.x) / length, (b.y - a.y) / length);
        let (ahead, off) = local(*a, tangent, p);
        if off.abs() > SAME_POINT || !(-SAME_POINT..=length + SAME_POINT).contains(&ahead) {
            continue;
        }
        let line = matches!(sketch.entity(*id), Some(SketchEntity::Line { .. }));
        let row_side = line
            .then(|| curve_spots(sketch, curves, *id, 1, project))
            .flatten()
            .and_then(|(spots, _)| spots.first().map(|spot| spot.out));
        for (end, reaches) in [(b, ahead < length - SAME_POINT), (a, ahead > SAME_POINT)] {
            if let Some(direction) = reaches.then(|| project(*end)).flatten() {
                leaving.extend(unit(direction - at).map(|v| (v, row_side)));
            }
        }
    }
    let clear = |quarter: Vector| {
        leaving.iter().fold(180.0f32, |clear, (v, row_side)| {
            let angle = dot(quarter, *v).clamp(-1.0, 1.0).acos().to_degrees();
            let taken = row_side.is_some_and(|side| dot(side, quarter) > 0.0) && angle < 97.25;
            clear.min(if taken { 0.0 } else { angle })
        })
    };
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let mut quarters = [(1.0, -1.0), (1.0, 1.0), (-1.0, -1.0), (-1.0, 1.0)]
        .map(|(x, y)| (Vector::new(x, y), clear(Vector::new(x * half, y * half))));
    // Upper right unless another is clearer, a right angle being clear enough. A whole or half degree is never the edge of a step, where rounding would turn the row as the view zooms.
    quarters.sort_by(|(_, a), (_, b)| {
        let steps = |clear: f32| ((clear.min(89.0) + 1.25) / 5.0).floor();
        steps(*b).total_cmp(&steps(*a))
    });
    let (first, step) = (half_reach().x + 6.0, pitch().x);
    Some(
        quarters
            .iter()
            .map(|(quarter, _)| {
                #[allow(clippy::cast_precision_loss)]
                let mut row: Vec<Point> = (0..count)
                    .map(|k| {
                        let across = step.mul_add(k as f32, first);
                        at + Vector::new(quarter.x * across, quarter.y * 15.0)
                    })
                    .collect();
                if quarter.x < 0.0 {
                    row.reverse();
                }
                row
            })
            .collect(),
    )
}

/// The element a row sits beside, with its place when it is a point.
#[derive(Clone, Copy)]
pub struct Beside {
    pub pick: SketchPick,
    at: Option<Point2D>,
}

impl Beside {
    pub fn new(sketch: &Sketch, pick: SketchPick) -> Self {
        let at = match pick {
            SketchPick::Point(id) => sketch.point_position(id),
            SketchPick::Entity(_) => None,
        };
        Self { pick, at }
    }

    /// Whether both are one element or points at one place, which share a row.
    pub fn shares_row(self, other: Self) -> bool {
        self.pick == other.pick
            || (self.at.zip(other.at)).is_some_and(|(a, b)| a.distance(b) < SAME_POINT)
    }
}

/// Centers of the `count` glyphs beside `pick`, `None` when `project` can't put it on screen.
///
/// The row takes its next best spot where a value of `pills` covers the best.
pub fn places(
    sketch: &Sketch,
    curves: &Curves,
    pick: SketchPick,
    count: usize,
    pills: &[Rectangle],
    project: &impl Fn(Point2D) -> Option<Point>,
) -> Option<Vec<Point>> {
    let half = half_plate();
    let free = |row: &Vec<Point>| {
        row.iter().all(|at| {
            !pills
                .iter()
                .any(|pill| pill.expand([half.y + 2.0, half.x + 2.0]).contains(*at))
        })
    };
    match pick {
        SketchPick::Point(id) => {
            let at = sketch.point_position(id)?;
            first_free(point_rows(sketch, curves, at, count, project)?, free)
        }
        SketchPick::Entity(id) => {
            let (spots, others) = curve_spots(sketch, curves, id, count, project)?;
            first_free(spots.iter().map(|spot| spot.row(count, &others)), free)
        }
    }
}

/// The first of `rows` that is `free`, or the first of all.
fn first_free(
    rows: impl IntoIterator<Item = Vec<Point>>,
    free: impl Fn(&Vec<Point>) -> bool,
) -> Option<Vec<Point>> {
    let mut rows = rows.into_iter();
    let first = rows.next()?;
    if free(&first) {
        return Some(first);
    }
    Some(rows.find(free).unwrap_or(first))
}

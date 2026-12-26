//! Where a drawn or dragged sketch point lands and the constraints that hold it there.

use iced::time::Duration;
use modeling_module::operation::sketch::SketchPoint;
use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_solve::takes_freedom;
use modeling_module::operation::Operation;
use modeling_module::oval::OvalPart;
use modeling_module::persistent_data::ModelProjection;
use uuid::Uuid;

use super::sketch_mode::{
    closes_loop, closest_on_entity, dist2d, point_pos, spline_chain, Cursor, SketchPick,
};

/// Point snap radius in logical pixels.
pub(super) const POINT_SNAP_PX: f64 = 10.0;
/// Entity snap radius in logical pixels.
pub(super) const ENTITY_SNAP_PX: f64 = 6.0;
/// Auto horizontal, vertical, parallel and perpendicular threshold.
const AUTO_CONSTRAINT_DEGREES: f64 = 3.0;
/// How far off level or upright a line drawn with a finger still snaps, looser since a finger is less exact.
const TOUCH_AXIS_DEGREES: f64 = 5.0;
/// How far off level or upright a short line still snaps where `ENTITY_SNAP_PX` is more than its angle.
const SHORT_AXIS_DEGREES: f64 = 10.0;
/// Auto tangent threshold, looser since arcs are drawn by eye.
const TANGENT_DEGREES: f64 = 8.0;
/// Logical pixels past its catch zone a drag still holds a snap, as far as touchpad jitter moves the cursor between two moves.
pub(super) const HOLD_MARGIN_PX: f64 = 3.0;
/// Degrees past its catch zone a drag still holds a direction snap, at least `HOLD_MARGIN_PX` on short lines.
const HOLD_DEGREES: f64 = 1.0;
/// How long a drag holds a snap before its release stores it, so a flick through a zone stores nothing.
pub(super) const SNAP_SETTLE: Duration = Duration::from_millis(120);
/// Logical pixels a direction must be closer by to win over a curve or axis, so rounding never decides a tie.
const CLOSER_PX: f64 = 1.0;

/// How far off level or upright a line still being drawn snaps, beyond what every line takes.
#[derive(Debug, Clone, Copy)]
pub(super) struct AxisReach {
    degrees: f64,
    px_per_world: f64,
}

impl AxisReach {
    pub(super) const fn drawn(touch: bool, px_per_world: f64) -> Self {
        Self {
            degrees: if touch {
                TOUCH_AXIS_DEGREES
            } else {
                AUTO_CONSTRAINT_DEGREES
            },
            px_per_world,
        }
    }

    /// Sine of the angle a line of `length` snaps within.
    fn sine(self, length: f64) -> f64 {
        let short = ENTITY_SNAP_PX / (length * self.px_per_world).max(1e-9);
        self.degrees
            .to_radians()
            .sin()
            .max(short.min(SHORT_AXIS_DEGREES.to_radians().sin()))
    }
}

/// What a point may land on and how far its lines reach.
#[derive(Debug, Clone, Copy)]
pub(super) struct Rules<'a> {
    /// Points and entities that are never targets.
    pub(super) excluded: &'a [Uuid],
    /// Constraints that are never inferred.
    pub(super) refused: &'a [SketchConstraint],
    /// Set while a line is drawn, `None` for a drag of a stored one.
    pub(super) reach: Option<AxisReach>,
}

/// The cursor against the zones a snap catches and holds in, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Zone {
    /// From the cursor to the target, square to the direction for a direction snap.
    pub(super) off: f64,
    pub(super) catch: f64,
    pub(super) hold: f64,
}

impl Zone {
    fn around(off: f64, radius: f64) -> Self {
        Self {
            off,
            catch: radius,
            hold: radius + HOLD_MARGIN_PX,
        }
    }

    /// A direction missed by the sine `miss` at `length` pixels from the line's other end, caught within `degrees`.
    fn along(miss: f64, degrees: f64, length: f64) -> Self {
        let catch = length * degrees.to_radians().sin();
        Self {
            off: length * miss,
            catch,
            hold: (length * (degrees + HOLD_DEGREES).to_radians().sin())
                .max(catch + HOLD_MARGIN_PX),
        }
    }

    /// Caps a dragged direction at the point zones, so a long line lets go once the cursor clearly leaves it.
    fn capped(self) -> Self {
        Self {
            catch: self.catch.min(POINT_SNAP_PX),
            hold: self.hold.min(POINT_SNAP_PX + HOLD_MARGIN_PX),
            ..self
        }
    }

    pub(super) fn catches(&self) -> bool {
        self.off <= self.catch
    }

    pub(super) fn holds(&self) -> bool {
        self.off <= self.hold
    }
}

/// Model vertices and edges a point can snap onto, projected into the sketch
/// only by a committed constraint on them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelSnaps(pub Vec<ModelProjection>);

impl ModelSnaps {
    /// `sketch` with these projections resolved in it, as fixed points and curves.
    #[must_use]
    pub fn onto(&self, sketch: &Sketch) -> Sketch {
        let mut out = sketch.clone();
        for projection in &self.unstored(sketch).0 {
            out.points.extend(projection.points.iter().map(|(id, pos)| {
                (
                    *id,
                    SketchPoint {
                        pos: *pos,
                        fixed: true,
                    },
                )
            }));
            let resolved = projection.curve.as_ref().unwrap_or(&projection.entity);
            out.entities.push((projection.id, resolved.clone()));
        }
        out
    }

    /// The projections `sketch` does not store yet.
    #[must_use]
    pub fn unstored(&self, sketch: &Sketch) -> Self {
        Self(
            self.0
                .iter()
                .filter(|p| sketch.entities.iter().all(|(id, _)| *id != p.id))
                .cloned()
                .collect(),
        )
    }

    fn is_point(&self, id: Uuid) -> bool {
        self.0
            .iter()
            .any(|p| p.points.iter().any(|(point, _)| *point == id))
    }

    fn is_edge(&self, id: Uuid) -> bool {
        self.0.iter().any(|p| p.id == id && p.curve.is_some())
    }

    fn vertices(&self) -> impl Iterator<Item = (Uuid, Point2D)> + '_ {
        self.0
            .iter()
            .filter(|p| p.curve.is_none())
            .flat_map(|p| p.points.iter().copied())
    }

    fn uses(projection: &ModelProjection, refs: &[Uuid]) -> bool {
        refs.iter()
            .any(|r| *r == projection.id || projection.points.iter().any(|(point, _)| point == r))
    }

    /// The vertex nearest `cursor` in the point snap zone, else the edge nearest it in the curve snap zone, with its distance to `cursor`.
    #[must_use]
    pub fn pick(&self, cursor: Point2D, px_per_world: f64) -> Option<(SketchPick, f64)> {
        let scale = px_per_world.max(1e-9);
        let nearest = |near: Vec<(Uuid, f64)>, px: f64| {
            near.into_iter()
                .filter(|(_, d)| *d * scale <= px)
                .min_by(|a, b| a.1.total_cmp(&b.1))
        };
        let vertices = self
            .vertices()
            .map(|(id, at)| (id, dist2d(at, cursor)))
            .collect();
        if let Some((id, d)) = nearest(vertices, POINT_SNAP_PX) {
            return Some((SketchPick::Point(id), d));
        }
        let resolved = self.onto(&Sketch::default());
        let edges = self
            .0
            .iter()
            .filter_map(|p| {
                let on = closest_on_entity(&resolved, p.curve.as_ref()?, cursor)?;
                Some((p.id, dist2d(on, cursor)))
            })
            .collect();
        nearest(edges, ENTITY_SNAP_PX).map(|(id, d)| (SketchPick::Entity(id), d))
    }

    /// These and `other`'s projections, each once.
    #[must_use]
    pub fn with(&self, other: &Self) -> Self {
        let mut out = self.clone();
        out.0.extend(
            other
                .0
                .iter()
                .filter(|p| self.0.iter().all(|q| q.id != p.id))
                .cloned(),
        );
        out
    }

    /// The projections holding a point or curve of `refs`.
    #[must_use]
    pub fn used_by(&self, refs: &[Uuid]) -> Self {
        Self(
            self.0
                .iter()
                .filter(|p| Self::uses(p, refs))
                .cloned()
                .collect(),
        )
    }

    /// `changes` with each projection a constraint among them uses stored before its first use.
    #[must_use]
    pub fn stored_in(&self, changes: Vec<SketchChange>) -> Vec<SketchChange> {
        let mut stored: Vec<Uuid> = vec![];
        let mut out = Vec::with_capacity(changes.len());
        for change in changes {
            if let SketchChange::AddConstraint { constraint, .. } = &change {
                for projection in &self.0 {
                    if !stored.contains(&projection.id)
                        && Self::uses(projection, &constraint.refs())
                    {
                        stored.push(projection.id);
                        out.push(SketchChange::AddEntity {
                            id: projection.id,
                            entity: projection.entity.clone(),
                        });
                    }
                }
            }
            out.push(change);
        }
        out
    }
}

/// Where a placed or dragged point lands and the constraints that hold it there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inference {
    pub pos: Point2D,
    /// The one on the point itself first, then those on the lines through it.
    pub constraints: Vec<SketchConstraint>,
}

pub(super) fn is_fixed(sketch: &Sketch, point: Uuid) -> bool {
    sketch.points.iter().any(|(i, p)| *i == point && p.fixed)
}

/// Unit direction of `a` to `b`, `None` for coincident points.
pub(super) fn unit(a: Point2D, b: Point2D) -> Option<(f64, f64)> {
    let length = dist2d(a, b);
    (length > 1e-12).then_some(((b.x - a.x) / length, (b.y - a.y) / length))
}

/// Sine of the angle by which the unit direction `d` misses running along `along`, or square to it.
fn miss(d: (f64, f64), along: (f64, f64), square: bool) -> f64 {
    if square {
        d.0.mul_add(along.0, d.1 * along.1).abs()
    } else {
        d.0.mul_add(along.1, -(d.1 * along.0)).abs()
    }
}

/// Lines through the stored `point` at `from` but `except` and projected ones, pointing away from it where they end at it.
fn lines_at(
    sketch: &Sketch,
    point: Uuid,
    from: Point2D,
    except: Uuid,
) -> impl Iterator<Item = (Uuid, (f64, f64))> + '_ {
    let fixed = is_fixed(sketch, point);
    let ends = sketch.entities.iter().filter_map(move |(id, entity)| {
        let SketchEntity::Line { start, end } = entity else {
            return None;
        };
        let other = if fixed || *id == except {
            return None;
        } else if *start == point {
            end
        } else if *end == point {
            start
        } else {
            return None;
        };
        Some((*id, unit(from, point_pos(sketch, *other, &[])?)?))
    });
    let bodies = sketch
        .constraints
        .iter()
        .filter_map(move |(_, constraint)| {
            let line = match constraint {
                SketchConstraint::PointOnEntity { point: on, entity }
                | SketchConstraint::Midpoint {
                    point: on,
                    line: entity,
                } if *on == point => *entity,
                _ => return None,
            };
            if fixed || line == except || line == X_AXIS || line == Y_AXIS {
                return None;
            }
            let SketchEntity::Line { start, end } = sketch.entity(line)? else {
                return None;
            };
            Some((
                line,
                unit(point_pos(sketch, start, &[])?, point_pos(sketch, end, &[])?)?,
            ))
        });
    ends.chain(bodies)
}

/// `at` mirrored in the sketch axis `axis`, `None` for any other line.
fn mirrored(at: Point2D, axis: Uuid) -> Option<Point2D> {
    match axis {
        X_AXIS => Some(Point2D::new(at.x, -at.y)),
        Y_AXIS => Some(Point2D::new(-at.x, at.y)),
        _ => None,
    }
}

/// The snap targets of a point at `cursor` in priority order, each kind
/// nearest first: the constraint putting `subject` on it and where it lands.
/// `ends` are the other ends of the lines `subject` ends, which it mirrors in
/// the axes. The `model` vertices and then the midpoints of its straight
/// edges rank after the sketch's own point targets, its edges after the
/// sketch's curves.
fn point_targets(
    sketch: &Sketch,
    subject: Uuid,
    cursor: Cursor,
    ends: &[Uuid],
    model: &ModelSnaps,
    is_target: impl Fn(Uuid) -> bool,
) -> Vec<(SketchConstraint, Point2D)> {
    let at = cursor.pos;
    let point_radius = POINT_SNAP_PX / cursor.px_per_world.max(1e-9);
    let entity_radius = ENTITY_SNAP_PX / cursor.px_per_world.max(1e-9);
    let in_range = |candidates: Vec<(SketchConstraint, Point2D)>, radius: f64| {
        let mut near: Vec<(f64, SketchConstraint, Point2D)> = candidates
            .into_iter()
            .map(|(c, p)| (dist2d(at, p), c, p))
            .filter(|(d, _, _)| *d <= radius)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.into_iter().map(|(_, c, p)| (c, p))
    };
    let coincident = |(id, pos)| (SketchConstraint::Coincident { a: subject, b: id }, pos);
    let points = sketch
        .drawn_points()
        .filter(|(id, _)| !model.is_point(*id))
        .map(|(id, p)| (*id, p.pos))
        .chain([(ORIGIN, Point2D::default())])
        .filter(|(id, _)| is_target(*id))
        .map(coincident)
        .collect();
    let vertices = model
        .vertices()
        .filter(|(id, _)| is_target(*id))
        .map(coincident)
        .collect();
    let (model_midpoints, midpoints): (Vec<_>, Vec<_>) = sketch
        .entities
        .iter()
        .filter_map(|(id, entity)| {
            let SketchEntity::Line { start, end } = entity else {
                return None;
            };
            if !is_target(*id) {
                return None;
            }
            let (a, b) = (
                point_pos(sketch, *start, &[])?,
                point_pos(sketch, *end, &[])?,
            );
            Some((
                SketchConstraint::Midpoint {
                    point: subject,
                    line: *id,
                },
                Point2D::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y)),
            ))
        })
        .partition(|(c, _)| c.refs().iter().any(|r| model.is_edge(*r)));
    let mirrors = ends
        .iter()
        .filter_map(|end| Some((*end, point_pos(sketch, *end, &[])?)))
        .flat_map(|(end, from)| {
            [X_AXIS, Y_AXIS].into_iter().filter_map(move |axis| {
                let to = mirrored(from, axis)?;
                // A mirror image next to its end would pull the line to nothing.
                (dist2d(from, to) > point_radius).then_some((
                    SketchConstraint::Symmetric {
                        a: subject,
                        b: end,
                        axis,
                    },
                    to,
                ))
            })
        })
        .collect();
    let (edges, curves): (Vec<_>, Vec<_>) = sketch
        .entities
        .iter()
        // Nothing is held on the outline of a letter.
        .filter(|(id, _)| is_target(*id) && sketch.text(*id).is_none())
        .filter_map(|(id, e)| {
            Some((
                SketchConstraint::PointOnEntity {
                    point: subject,
                    entity: *id,
                },
                closest_on_entity(sketch, e, at)?,
            ))
        })
        .partition(|(c, _)| c.refs().iter().any(|r| model.is_edge(*r)));
    let on = |axis| SketchConstraint::PointOnEntity {
        point: subject,
        entity: axis,
    };
    let axis = if at.y.abs() <= entity_radius && at.y.abs() <= at.x.abs() {
        Some((on(X_AXIS), Point2D::new(at.x, 0.0)))
    } else {
        (at.x.abs() <= entity_radius).then(|| (on(Y_AXIS), Point2D::new(0.0, at.y)))
    };
    in_range(points, point_radius)
        .chain(in_range(midpoints, point_radius))
        .chain(in_range(mirrors, point_radius))
        .chain(in_range(vertices, point_radius))
        .chain(in_range(model_midpoints, point_radius))
        .chain(in_range(curves, entity_radius))
        .chain(in_range(edges, entity_radius))
        .chain(axis)
        .collect()
}

/// Whether nothing holds `point` yet, so any one constraint on it takes freedom.
fn is_free(sketch: &Sketch, point: Uuid) -> bool {
    let using: Vec<Uuid> = sketch
        .entities
        .iter()
        .filter(|(_, e)| e.points().contains(&point))
        .map(|(id, _)| *id)
        .collect();
    !is_fixed(sketch, point)
        && !std::iter::once(&point)
            .chain(&using)
            .any(|id| sketch.polygon_of(*id).is_some())
        && sketch
            .constraints
            .iter()
            .all(|(_, c)| !c.refs().iter().any(|r| *r == point || using.contains(r)))
        && sketch
            .pattern_copies()
            .iter()
            .all(|(id, copy)| *id != point && copy.source != point && !using.contains(&copy.source))
}

/// Remembers which inferred constraints take freedom, so hover solves only when they change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Classified {
    /// Sketches without their positions, the constraints kept before and the candidate.
    answers: Vec<(Sketch, Vec<SketchConstraint>, SketchConstraint, bool)>,
}

impl Classified {
    /// Whether `candidate` takes freedom from `sketch` with `kept` added. An
    /// answer holds for every position but singular ones, so moves reuse it.
    pub(super) fn takes_freedom(
        &mut self,
        sketch: &Sketch,
        kept: &[SketchConstraint],
        candidate: &SketchConstraint,
    ) -> bool {
        let mut shape = sketch.clone();
        for (_, point) in &mut shape.points {
            point.pos = Point2D::default();
        }
        for (_, entity) in &mut shape.entities {
            if let Some(radius) = entity.saved_radius_mut() {
                *radius = 0.0;
            }
        }
        if let Some((.., answer)) = self
            .answers
            .iter()
            .find(|(s, k, c, _)| *s == shape && k == kept && c == candidate)
        {
            return *answer;
        }
        let mut base = sketch.clone();
        for constraint in kept {
            base.apply_change(SketchChange::AddConstraint {
                id: Uuid::new_v4(),
                constraint: constraint.clone(),
            });
        }
        let add = SketchChange::AddConstraint {
            id: Uuid::new_v4(),
            constraint: candidate.clone(),
        };
        // Geometry that contradicts itself can't judge an addition, so it keeps them all.
        let answer = takes_freedom(&base, &add).unwrap_or(true);
        if self.answers.len() >= 32 {
            self.answers.clear();
        }
        self.answers
            .push((shape, kept.to_vec(), candidate.clone(), answer));
        answer
    }
}

/// The direction constraint a line from `anchor` to `to` picks up: an axis, or
/// parallel or perpendicular to another line at `anchor`, with that direction.
fn line_direction(
    sketch: &Sketch,
    line: Uuid,
    anchor: Uuid,
    to: Point2D,
) -> Option<(SketchConstraint, (f64, f64))> {
    let start = point_pos(sketch, anchor, &[])?;
    let (dx, dy) = unit(start, to)?;
    let tolerance = AUTO_CONSTRAINT_DEGREES.to_radians().sin();
    if miss((dx, dy), (1.0, 0.0), false) < tolerance {
        return Some((SketchConstraint::Horizontal { line }, (1.0, 0.0)));
    }
    if miss((dx, dy), (0.0, 1.0), false) < tolerance {
        return Some((SketchConstraint::Vertical { line }, (0.0, 1.0)));
    }
    lines_at(sketch, anchor, start, line).find_map(|(other, (lx, ly))| {
        if miss((dx, dy), (lx, ly), false) < tolerance {
            Some((SketchConstraint::Parallel { a: line, b: other }, (lx, ly)))
        } else if miss((dx, dy), (lx, ly), true) < tolerance {
            Some((
                SketchConstraint::Perpendicular { a: line, b: other },
                (-ly, lx),
            ))
        } else {
            None
        }
    })
}

/// The direction the ellipse, spline or projected curve `id` runs in where it is nearest to `at`, `None` for other curves.
fn runs_at(sketch: &Sketch, id: Uuid, at: Point2D) -> Option<(f64, f64)> {
    let entity = sketch.entity(id)?;
    if let Some(part) = OvalPart::of(sketch, &entity) {
        return unit(
            Point2D::default(),
            part.oval.direction(part.oval.nearest(at)),
        );
    }
    let chain = spline_chain(sketch, &entity, &[])?;
    unit(Point2D::default(), chain.direction(chain.nearest(at).0))
}

/// Whether a line from `anchor` ending at `at` on the curve `round` touches it.
fn touches(sketch: &Sketch, round: Uuid, anchor: Uuid, at: Point2D) -> Option<bool> {
    if let Some(along) = runs_at(sketch, round, at) {
        let d = unit(point_pos(sketch, anchor, &[])?, at)?;
        return Some(miss(d, along, false) < TANGENT_DEGREES.to_radians().sin());
    }
    let center = match sketch.entity(round)? {
        SketchEntity::Circle { center, .. } | SketchEntity::Arc { center, .. } => center,
        SketchEntity::Line { .. }
        | SketchEntity::Ellipse { .. }
        | SketchEntity::EllipticalArc { .. }
        | SketchEntity::Spline { .. }
        | SketchEntity::Curve(_)
        | SketchEntity::Text(_)
        | SketchEntity::Projected { .. } => return None,
    };
    let d = unit(point_pos(sketch, anchor, &[])?, at)?;
    let r = unit(point_pos(sketch, center, &[])?, at)?;
    Some(miss(d, r, true) < TANGENT_DEGREES.to_radians().sin())
}

/// The line an arc starting or ending at the stored `point` at `at` around `center` leaves tangentially.
pub(super) fn arc_end_tangent(
    sketch: &Sketch,
    point: Uuid,
    at: Point2D,
    center: Point2D,
) -> Option<Uuid> {
    let r = unit(center, at)?;
    let tolerance = TANGENT_DEGREES.to_radians().sin();
    lines_at(sketch, point, at, Uuid::nil())
        .find(|(_, l)| miss(*l, r, true) < tolerance)
        .map(|(line, _)| line)
}

/// The Tangent an arc `arc` around `center` ending at the stored `point` at `at` takes with a line or arc it leaves along.
pub(super) fn end_tangent(
    sketch: &Sketch,
    point: Uuid,
    at: Point2D,
    center: Point2D,
    arc: Uuid,
) -> Option<SketchConstraint> {
    if let Some(line) = arc_end_tangent(sketch, point, at, center) {
        return Some(SketchConstraint::Tangent {
            a: line,
            b: arc,
            internal: false,
        });
    }
    let r = unit(center, at)?;
    let tolerance = TANGENT_DEGREES.to_radians().sin();
    sketch.entities.iter().find_map(|(id, entity)| {
        let SketchEntity::Arc { center, start, end } = entity else {
            return None;
        };
        if *start != point && *end != point {
            return None;
        }
        let other = unit(point_pos(sketch, *center, &[])?, at)?;
        (miss(other, r, false) < tolerance).then(|| SketchConstraint::Tangent {
            a: *id,
            b: arc,
            internal: other.0.mul_add(r.0, other.1 * r.1) > 0.0,
        })
    })
}

/// The Tangent a circle or arc `round` around `center` takes with the curve `landing` puts its click at `at` on.
pub(super) fn rim_tangent(
    sketch: &Sketch,
    landing: Option<&SketchConstraint>,
    round: Uuid,
    center: Point2D,
    at: Point2D,
    px_per_world: f64,
) -> Option<SketchConstraint> {
    let Some(SketchConstraint::PointOnEntity { entity: curve, .. }) = landing else {
        return None;
    };
    let r = unit(center, at)?;
    let radius = dist2d(center, at);
    let (off, internal, radius) = match sketch.entity(*curve)? {
        SketchEntity::Line { start, end } => (
            miss(
                unit(point_pos(sketch, start, &[])?, point_pos(sketch, end, &[])?)?,
                r,
                true,
            ),
            false,
            radius,
        ),
        SketchEntity::Circle { center: other, .. } | SketchEntity::Arc { center: other, .. } => {
            let other = point_pos(sketch, other, &[])?;
            let o = unit(other, at)?;
            (
                miss(o, r, false),
                o.0.mul_add(r.0, o.1 * r.1) > 0.0,
                radius.min(dist2d(other, at)),
            )
        }
        SketchEntity::Ellipse { .. }
        | SketchEntity::EllipticalArc { .. }
        | SketchEntity::Spline { .. }
        | SketchEntity::Curve(_) => (miss(runs_at(sketch, *curve, at)?, r, true), false, radius),
        SketchEntity::Text(_) | SketchEntity::Projected { .. } => return None,
    };
    Zone::along(off, TANGENT_DEGREES, radius * px_per_world)
        .capped()
        .catches()
        .then_some(SketchConstraint::Tangent {
            a: *curve,
            b: round,
            internal,
        })
}

/// How far `at` is square to the nearest direction of a line `through` it is in the zone of.
fn nearest_direction(
    sketch: &Sketch,
    through: &[(Uuid, Uuid)],
    at: Point2D,
    free: bool,
    refused: &[SketchConstraint],
    classified: &mut Classified,
) -> Option<f64> {
    through
        .iter()
        .filter_map(|(line, anchor)| {
            let (direction, along) = line_direction(sketch, *line, *anchor, at)?;
            let start = point_pos(sketch, *anchor, &[])?;
            let off = miss(unit(start, at)?, along, false) * dist2d(start, at);
            (!refused.contains(&direction)
                && (free || classified.takes_freedom(sketch, &[], &direction)))
            .then_some(off)
        })
        .min_by(f64::total_cmp)
}

/// The axis a drawn line from `anchor` to `to` snaps onto within `reach`, `None`
/// where it runs closer along an arc that ends at `anchor` clearly off the axis.
fn near_axis(
    sketch: &Sketch,
    line: Uuid,
    anchor: Uuid,
    to: Point2D,
    reach: AxisReach,
) -> Option<(SketchConstraint, (f64, f64))> {
    let start_pos = point_pos(sketch, anchor, &[])?;
    let d = unit(start_pos, to)?;
    let (constraint, along) = if d.1.abs() <= d.0.abs() {
        (SketchConstraint::Horizontal { line }, (1.0, 0.0))
    } else {
        (SketchConstraint::Vertical { line }, (0.0, 1.0))
    };
    let off = miss(d, along, false);
    let follows_arc = || {
        sketch.entities.iter().any(|(_, entity)| match entity {
            SketchEntity::Arc { center, start, end } if *start == anchor || *end == anchor => {
                point_pos(sketch, *center, &[])
                    .and_then(|center| unit(center, start_pos))
                    .is_some_and(|radial| {
                        miss(d, radial, true) < off
                            && miss(along, radial, true)
                                >= AUTO_CONSTRAINT_DEGREES.to_radians().sin()
                    })
            }
            _ => false,
        })
    };
    (off < reach.sine(dist2d(start_pos, to)) && !follows_arc()).then_some((constraint, along))
}

/// Infers only the direction the drawn lines through `subject` snap onto, turning `cursor` about their other end at its distance from it.
#[must_use]
pub(super) fn infer_direction(
    sketch: &Sketch,
    subject: Uuid,
    cursor: Cursor,
    reach: AxisReach,
    classified: &mut Classified,
) -> Inference {
    let free = is_free(sketch, subject);
    let mut constraints: Vec<SketchConstraint> = vec![];
    let mut pos = cursor.pos;
    for (id, entity) in &sketch.entities {
        let anchor = match entity {
            SketchEntity::Line { start, end } if *end == subject => *start,
            SketchEntity::Line { start, end } if *start == subject => *end,
            _ => continue,
        };
        let Some((direction, (dx, dy))) = line_direction(sketch, *id, anchor, cursor.pos)
            .or_else(|| near_axis(sketch, *id, anchor, cursor.pos, reach))
        else {
            continue;
        };
        let Some(start) = point_pos(sketch, anchor, &[]) else {
            continue;
        };
        if (free && constraints.is_empty())
            || classified.takes_freedom(sketch, &constraints, &direction)
        {
            let reach = dist2d(start, cursor.pos)
                .copysign((cursor.pos.x - start.x).mul_add(dx, (cursor.pos.y - start.y) * dy));
            pos = Point2D::new(dx.mul_add(reach, start.x), dy.mul_add(reach, start.y));
            constraints.push(direction);
            break;
        }
    }
    Inference { pos, constraints }
}

/// The direction the drawn `line` from `anchor` to `subject` picks up with `subject` on
/// `target`, and where it meets a curve it ends on in that direction.
fn drawn_direction(
    sketch: &Sketch,
    subject: Uuid,
    (line, anchor): (Uuid, Uuid),
    target: Option<&(SketchConstraint, Point2D)>,
    cursor: Cursor,
    reach: AxisReach,
) -> Option<(SketchConstraint, (f64, f64), Option<Point2D>)> {
    let pos = target.map_or(cursor.pos, |(_, on)| *on);
    let near = line_direction(sketch, line, anchor, pos);
    let far = |at| near_axis(sketch, line, anchor, at, reach);
    let (constraint, along) = match target {
        None => near.or_else(|| far(pos))?,
        Some((SketchConstraint::Coincident { b, .. }, _)) => near.or_else(|| {
            closes_loop(sketch, anchor, *b, subject)
                .then(|| far(pos))
                .flatten()
        })?,
        Some((on @ SketchConstraint::PointOnEntity { entity, .. }, _))
            if touches(sketch, *entity, anchor, pos) != Some(true) =>
        {
            let start = point_pos(sketch, anchor, &[])?;
            let meets = |along| meeting(sketch, subject, on, (start, along), cursor);
            if let Some((constraint, along)) = near {
                return Some((constraint, along, meets(along)));
            }
            let (constraint, along) = far(cursor.pos)?;
            return meets(along).map(|at| (constraint, along, Some(at)));
        }
        Some(_) => near?,
    };
    Some((constraint, along, None))
}

/// Where the line from `start` running `along` meets the curve `on` puts `subject` on, `None` where they cross at a flat angle.
fn meeting(
    sketch: &Sketch,
    subject: Uuid,
    on: &SketchConstraint,
    (start, along): (Point2D, (f64, f64)),
    cursor: Cursor,
) -> Option<Point2D> {
    let onto = |at: Point2D| {
        let t = (at.x - start.x).mul_add(along.0, (at.y - start.y) * along.1);
        Point2D::new(along.0.mul_add(t, start.x), along.1.mul_add(t, start.y))
    };
    let mut at = onto(cursor.pos);
    // Going back and forth between both closes in on where they cross, in 64 rounds only
    // where that is steeper than about 35 degrees, so the end never runs far along the curve.
    for _ in 0..64 {
        let on_curve = target(sketch, subject, on, at)?;
        let next = onto(on_curve);
        if dist2d(next, on_curve) * cursor.px_per_world < 1e-9 {
            return Some(next);
        }
        at = next;
    }
    None
}

/// The Tangents the arcs ending at `subject` take with a line they leave along with it at `at`.
fn arc_tangents(
    sketch: &Sketch,
    subject: Uuid,
    at: Point2D,
) -> impl Iterator<Item = SketchConstraint> + '_ {
    sketch.entities.iter().filter_map(move |(arc, entity)| {
        let SketchEntity::Arc { center, start, end } = entity else {
            return None;
        };
        if *start != subject && *end != subject {
            return None;
        }
        let center = point_pos(sketch, *center, &[])?;
        Some(SketchConstraint::Tangent {
            a: arc_end_tangent(sketch, subject, at, center)?,
            b: *arc,
            internal: false,
        })
    })
}

/// Infers where the point `subject` of `sketch` lands near `cursor` and what holds it there.
///
/// The nearest stored point or the origin wins, then a line midpoint, then the
/// other end of a line through it mirrored in a sketch axis, then a `model`
/// vertex, then a curve, a `model` edge or a sketch axis. `sketch` holds the
/// `model` projections. Without one, the point follows the direction a
/// line through it snaps onto. Lines through it then pick up a direction
/// and, ending on a circle or arc, Tangent.
/// Arcs ending at it pick up Tangent with a line they leave along.
/// Only constraints that take freedom from the sketch with the ones before
/// them are inferred, trying farther targets of a kind when the nearest is
/// refused. The subject and the entities using it are never targets.
/// The reach of `rules` counts for a line whose end lands on nothing or on a
/// curve, or closes a loop.
#[must_use]
pub(super) fn infer(
    sketch: &Sketch,
    subject: Uuid,
    cursor: Cursor,
    rules: Rules,
    model: &ModelSnaps,
    classified: &mut Classified,
) -> Inference {
    let Rules {
        excluded,
        refused,
        reach,
    } = rules;
    let uses_subject = |id: Uuid| {
        sketch
            .entities
            .iter()
            .any(|(i, e)| *i == id && e.points().contains(&subject))
    };
    let through: Vec<(Uuid, Uuid)> = sketch
        .entities
        .iter()
        .filter_map(|(id, entity)| match entity {
            SketchEntity::Line { start, end } if *end == subject => Some((*id, *start)),
            SketchEntity::Line { start, end } if *start == subject => Some((*id, *end)),
            _ => None,
        })
        .collect();
    let free = is_free(sketch, subject);
    let nearest_direction =
        nearest_direction(sketch, &through, cursor.pos, free, refused, classified);
    let mut constraints: Vec<SketchConstraint> = vec![];
    let mut keep = |constraints: &mut Vec<SketchConstraint>, candidate: SketchConstraint| {
        let kept = !refused.contains(&candidate)
            && ((free && constraints.is_empty())
                || classified.takes_freedom(sketch, constraints, &candidate));
        if kept {
            constraints.push(candidate);
        }
        kept
    };
    let ends: Vec<Uuid> = through.iter().map(|(_, end)| *end).collect();
    let target = point_targets(sketch, subject, cursor, &ends, model, |id| {
        id != subject && !excluded.contains(&id) && !uses_subject(id)
    })
    .into_iter()
    .find(|(candidate, _)| keep(&mut constraints, candidate.clone()));
    // A curve or axis gives way to a direction the cursor is clearly closer to.
    let target = match target {
        Some((SketchConstraint::PointOnEntity { .. }, on))
            if nearest_direction.is_some_and(|off| {
                (dist2d(cursor.pos, on) - off) * cursor.px_per_world > CLOSER_PX
            }) =>
        {
            constraints.clear();
            None
        }
        target => target,
    };
    let mut pos = target.as_ref().map_or(cursor.pos, |(_, p)| *p);
    let mut follows = target.is_some();
    let round = match &target {
        Some((SketchConstraint::PointOnEntity { entity, .. }, _)) => Some(*entity),
        _ => None,
    };
    for (line, anchor) in &through {
        let direction = reach.map_or_else(
            || line_direction(sketch, *line, *anchor, pos).map(|(c, along)| (c, along, None)),
            |reach| {
                drawn_direction(
                    sketch,
                    subject,
                    (*line, *anchor),
                    target.as_ref(),
                    cursor,
                    reach,
                )
            },
        );
        if let Some((direction, (dx, dy), meeting)) = direction {
            let kept = keep(&mut constraints, direction);
            if kept && follows {
                pos = meeting.unwrap_or(pos);
            } else if kept {
                follows = true;
                if let Some(start) = point_pos(sketch, *anchor, &[]) {
                    let (x, y) = (cursor.pos.x - start.x, cursor.pos.y - start.y);
                    let t = x.mul_add(dx, y * dy);
                    pos = Point2D::new(dx.mul_add(t, start.x), dy.mul_add(t, start.y));
                }
            }
        }
        if let Some(round) = round.filter(|r| touches(sketch, *r, *anchor, pos) == Some(true)) {
            keep(
                &mut constraints,
                SketchConstraint::Tangent {
                    a: round,
                    b: *line,
                    internal: false,
                },
            );
        }
    }
    for tangent in arc_tangents(sketch, subject, pos) {
        keep(&mut constraints, tangent);
    }
    Inference { pos, constraints }
}

/// Where `constraint` puts `subject` itself for a cursor at `at`, `None` for constraints on lines.
pub(super) fn target(
    sketch: &Sketch,
    subject: Uuid,
    constraint: &SketchConstraint,
    at: Point2D,
) -> Option<Point2D> {
    match constraint {
        SketchConstraint::Coincident { a, b } if *a == subject => point_pos(sketch, *b, &[]),
        SketchConstraint::Coincident { a, b } if *b == subject => point_pos(sketch, *a, &[]),
        SketchConstraint::Midpoint { point, line } if *point == subject => {
            let SketchEntity::Line { start, end } = sketch.entity(*line)? else {
                return None;
            };
            let (a, b) = (point_pos(sketch, start, &[])?, point_pos(sketch, end, &[])?);
            Some(Point2D::new(
                f64::midpoint(a.x, b.x),
                f64::midpoint(a.y, b.y),
            ))
        }
        SketchConstraint::Symmetric { a, b, axis } if *a == subject => {
            mirrored(point_pos(sketch, *b, &[])?, *axis)
        }
        SketchConstraint::PointOnEntity { point, entity } if *point == subject => match *entity {
            X_AXIS => Some(Point2D::new(at.x, 0.0)),
            Y_AXIS => Some(Point2D::new(0.0, at.y)),
            entity => closest_on_entity(sketch, &sketch.entity(entity)?, at),
        },
        _ => None,
    }
}

/// The catch radius of a snap putting the point on its target.
const fn radius(constraint: &SketchConstraint) -> f64 {
    if matches!(constraint, SketchConstraint::PointOnEntity { .. }) {
        ENTITY_SNAP_PX
    } else {
        POINT_SNAP_PX
    }
}

/// The cursor against the zones of `constraint` on `subject` or a line through it, directions judged with the point at `at`.
#[allow(clippy::too_many_lines, reason = "one arm per constraint kind")]
pub(super) fn zone(
    sketch: &Sketch,
    subject: Uuid,
    constraint: &SketchConstraint,
    cursor: Cursor,
    at: Point2D,
) -> Option<Zone> {
    let px = cursor.px_per_world;
    if let Some(on) = target(sketch, subject, constraint, cursor.pos) {
        return Some(Zone::around(
            dist2d(cursor.pos, on) * px,
            radius(constraint),
        ));
    }
    let other_end = |line: Uuid| match sketch.entity(line)? {
        SketchEntity::Line { start, end } if start == subject => point_pos(sketch, end, &[]),
        SketchEntity::Line { start, end } if end == subject => point_pos(sketch, start, &[]),
        _ => None,
    };
    let direction = |line: Uuid| match sketch.entity(line)? {
        SketchEntity::Line { start, end } => {
            unit(point_pos(sketch, start, &[])?, point_pos(sketch, end, &[])?)
        }
        _ => None,
    };
    let along = |line: Uuid, to: (f64, f64), square: bool, degrees: f64| {
        let from = other_end(line)?;
        Some(Zone::along(
            miss(unit(from, at)?, to, square),
            degrees,
            dist2d(from, at) * px,
        ))
    };
    let through = |a: Uuid, b: Uuid| {
        if other_end(a).is_some() {
            (a, b)
        } else {
            (b, a)
        }
    };
    match constraint {
        SketchConstraint::Horizontal { line } => {
            along(*line, (1.0, 0.0), false, AUTO_CONSTRAINT_DEGREES).map(Zone::capped)
        }
        SketchConstraint::Vertical { line } => {
            along(*line, (0.0, 1.0), false, AUTO_CONSTRAINT_DEGREES).map(Zone::capped)
        }
        SketchConstraint::Parallel { a, b } | SketchConstraint::Perpendicular { a, b } => {
            let (line, other) = through(*a, *b);
            let square = matches!(constraint, SketchConstraint::Perpendicular { .. });
            along(line, direction(other)?, square, AUTO_CONSTRAINT_DEGREES).map(Zone::capped)
        }
        SketchConstraint::Tangent { a, b, .. } => {
            let (line, round) = through(*a, *b);
            if let Some(direction) = runs_at(sketch, round, at) {
                return along(line, direction, false, TANGENT_DEGREES).map(Zone::capped);
            }
            let center = match sketch.entity(round)? {
                SketchEntity::Circle { center, .. } | SketchEntity::Arc { center, .. } => center,
                // An arc ending at the point on the body of the line `round`, its angle judged at its radius.
                SketchEntity::Line { .. } => {
                    let SketchEntity::Arc { center, start, end } = sketch.entity(line)? else {
                        return None;
                    };
                    if start != subject && end != subject {
                        return None;
                    }
                    let center = point_pos(sketch, center, &[])?;
                    return Some(
                        Zone::along(
                            miss(direction(round)?, unit(center, at)?, true),
                            TANGENT_DEGREES,
                            dist2d(center, at) * px,
                        )
                        .capped(),
                    );
                }
                SketchEntity::Ellipse { .. }
                | SketchEntity::EllipticalArc { .. }
                | SketchEntity::Spline { .. }
                | SketchEntity::Curve(_)
                | SketchEntity::Text(_)
                | SketchEntity::Projected { .. } => return None,
            };
            along(
                line,
                unit(point_pos(sketch, center, &[])?, at)?,
                true,
                TANGENT_DEGREES,
            )
            .map(Zone::capped)
        }
        SketchConstraint::HorizontalPoints { a, b } | SketchConstraint::VerticalPoints { a, b } => {
            let other = if *a == subject { *b } else { *a };
            let from = point_pos(sketch, other, &[])?;
            let to = if matches!(constraint, SketchConstraint::HorizontalPoints { .. }) {
                (1.0, 0.0)
            } else {
                (0.0, 1.0)
            };
            Some(
                Zone::along(
                    miss(unit(from, at)?, to, false),
                    AUTO_CONSTRAINT_DEGREES,
                    dist2d(from, at) * px,
                )
                .capped(),
            )
        }
        _ => None,
    }
}

/// The gap in logical pixels past which a drag breaks the stored automatic `constraint`.
pub(super) fn hold_px(
    sketch: &Sketch,
    subject: Uuid,
    constraint: &SketchConstraint,
    cursor: Cursor,
) -> f64 {
    zone(sketch, subject, constraint, cursor, cursor.pos)
        .unwrap_or_else(|| Zone::around(0.0, radius(constraint)))
        .hold
}

/// The cursor against the zones of a `tangent` between a line and an arc both ending at
/// `subject`, judged by how far the line to the cursor turns off where the arc left it.
pub(super) fn joint_zone(
    sketch: &Sketch,
    subject: Uuid,
    tangent: &SketchConstraint,
    cursor: Cursor,
) -> Option<Zone> {
    let SketchConstraint::Tangent { a, b, .. } = tangent else {
        return None;
    };
    let far = |line: Uuid| match sketch.entity(line)? {
        SketchEntity::Line { start, end } if start == subject => Some(end),
        SketchEntity::Line { start, end } if end == subject => Some(start),
        _ => None,
    };
    let center = |arc: Uuid| match sketch.entity(arc)? {
        SketchEntity::Arc { center, start, end } if start == subject || end == subject => {
            Some(center)
        }
        _ => None,
    };
    let (far, center) = far(*a)
        .zip(center(*b))
        .or_else(|| far(*b).zip(center(*a)))?;
    let from = point_pos(sketch, far, &[])?;
    let radial = unit(
        point_pos(sketch, center, &[])?,
        point_pos(sketch, subject, &[])?,
    )?;
    Some(
        Zone::along(
            miss(unit(from, cursor.pos)?, radial, true),
            TANGENT_DEGREES,
            dist2d(from, cursor.pos) * cursor.px_per_world,
        )
        .capped(),
    )
}

/// Whether the `tangent` of a line or arc ending at `subject` touches only because `support` puts `subject` on the other curve.
pub(super) fn rests_on(
    sketch: &Sketch,
    subject: Uuid,
    tangent: &SketchConstraint,
    support: &SketchConstraint,
) -> bool {
    let SketchConstraint::Tangent { a, b, .. } = tangent else {
        return false;
    };
    let ends = |entity: Uuid, at: Uuid| match sketch.entity(entity) {
        Some(SketchEntity::Line { start, end } | SketchEntity::Arc { start, end, .. }) => {
            start == at || end == at
        }
        _ => false,
    };
    let on = |entity: Uuid| match support {
        SketchConstraint::PointOnEntity { point, entity: on } => *point == subject && *on == entity,
        SketchConstraint::Coincident { a, b } if *a == subject => ends(entity, *b),
        SketchConstraint::Coincident { a, b } if *b == subject => ends(entity, *a),
        _ => false,
    };
    (on(*a) && ends(*b, subject)) || (on(*b) && ends(*a, subject))
}

/// Marks the inferred constraints automatic with what snapped, so a drag can pull them off.
pub(super) fn mark_automatic(inferred: &[(Uuid, Uuid)]) -> impl Iterator<Item = SketchChange> + '_ {
    inferred
        .iter()
        .map(|(id, snapped)| SketchChange::SetAutomatic {
            id: *id,
            snapped: Some(*snapped),
        })
}

/// Whether `constraint` holds the point `subject` itself rather than a line through it.
pub(super) fn holds_point(constraint: &SketchConstraint, subject: Uuid) -> bool {
    match constraint {
        SketchConstraint::Coincident { a, .. } | SketchConstraint::Symmetric { a, .. } => {
            *a == subject
        }
        SketchConstraint::Midpoint { point, .. }
        | SketchConstraint::PointOnEntity { point, .. } => *point == subject,
        _ => false,
    }
}

/// Where a drag of `point` toward `cursor` lands and what holds it there,
/// never on its pattern source, copies or their curves or its own polygon, a
/// center never on its own rim, never by `refused`.
///
/// `sketch` holds the `model` projections, and `carried` moves along with the drag, so it takes no snaps.
#[must_use]
pub fn drag_inference(
    sketch: &Sketch,
    point: Uuid,
    cursor: Cursor,
    refused: &[SketchConstraint],
    carried: &[Uuid],
    model: &ModelSnaps,
    classified: &mut Classified,
) -> Inference {
    let copies = sketch.pattern_copies();
    let source = copies
        .iter()
        .find(|(id, _)| *id == point)
        .map_or(point, |(_, copy)| copy.source);
    let relatives: Vec<Uuid> = std::iter::once(source)
        .chain(
            copies
                .iter()
                .filter(|(_, copy)| copy.source == source)
                .map(|(id, _)| *id),
        )
        .chain(sketch.polygon_of(point).into_iter().flat_map(|(id, _)| {
            sketch
                .polygon(id)
                .map_or_default(|polygon| polygon.parts(id))
                .into_iter()
                .map(|(part, _)| part)
        }))
        .collect();
    let rounds: Vec<Uuid> = sketch
        .entities
        .iter()
        .filter(|(_, e)| e.center() == Some(point))
        .map(|(id, _)| *id)
        .collect();
    // A center on its own rim would shrink the curve to nothing.
    let rims = sketch
        .entities
        .iter()
        .filter(|(id, _)| rounds.contains(id))
        .flat_map(|(_, e)| e.points().into_iter().filter(|p| *p != point))
        .chain(sketch.constraints.iter().filter_map(|(_, c)| match c {
            SketchConstraint::PointOnEntity { point, entity } if rounds.contains(entity) => {
                Some(*point)
            }
            _ => None,
        }));
    let excluded: Vec<Uuid> = sketch
        .entities
        .iter()
        .filter(|(_, e)| e.points().iter().any(|p| relatives.contains(p)))
        .map(|(id, _)| *id)
        .chain(relatives.iter().copied())
        .chain(rims)
        .chain(carried.iter().copied())
        .collect();
    let rules = Rules {
        excluded: &excluded,
        refused,
        reach: None,
    };
    infer(sketch, point, cursor, rules, model, classified)
}

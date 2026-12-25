//! Which picks each toolbar constraint accepts, in any pick order.
//!
//! One table serves both directions: selecting geometry and then a
//! constraint, or arming a constraint and then picking geometry. Only
//! complete picks produce constraints, so both directions create the same
//! result for the same entities.

use super::inference::ModelSnaps;
use super::sketch_mode::{SketchPick, LETTERS_MOVE};
use modeling_module::operation::sketch::{
    axis_line, DistanceAxis, Point2D, Sketch, SketchConstraint, SketchEntity, ORIGIN, X_AXIS,
    Y_AXIS,
};
use modeling_module::operation::sketch_solve::touch_point;
use modeling_module::operation::sketch_spline::OtherSide;
use modeling_module::session_data::ConstraintKind;
use uuid::Uuid;

/// How far a set of picks gets a constraint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fit {
    /// The picks define these constraints.
    Complete(Vec<SketchConstraint>),
    /// More picks can still complete the constraint.
    Prefix,
    /// No further pick makes these picks valid, with what the constraint needs.
    Invalid(&'static str),
}

/// Toolbar name of a constraint kind.
#[must_use]
pub const fn name(kind: ConstraintKind) -> &'static str {
    match kind {
        ConstraintKind::Dimension => "Dimension",
        ConstraintKind::Coincident => "Coincident",
        ConstraintKind::Concentric => "Concentric",
        ConstraintKind::Horizontal => "Horizontal",
        ConstraintKind::Vertical => "Vertical",
        ConstraintKind::Parallel => "Parallel",
        ConstraintKind::Collinear => "Collinear",
        ConstraintKind::Perpendicular => "Perpendicular",
        ConstraintKind::Tangent => "Tangent",
        ConstraintKind::Equal => "Equal",
        ConstraintKind::Midpoint => "Midpoint",
        ConstraintKind::Symmetric => "Symmetric",
        ConstraintKind::Fix => "Fix",
    }
}

const fn needs(kind: ConstraintKind) -> &'static str {
    match kind {
        ConstraintKind::Dimension => {
            "Dimension needs a line, a circle or arc, two points, two lines, two circles or arcs, a point and a line, or a line and a circle or arc"
        }
        ConstraintKind::Coincident => {
            "Coincident needs two points, a point and a curve, or two circles, arcs or ellipses"
        }
        ConstraintKind::Concentric => "Concentric needs two circles, arcs or ellipses",
        ConstraintKind::Horizontal => "Horizontal needs lines only, or two points",
        ConstraintKind::Vertical => "Vertical needs lines only, or two points",
        ConstraintKind::Parallel => "Parallel needs two lines",
        ConstraintKind::Collinear => "Collinear needs two lines",
        ConstraintKind::Perpendicular => "Perpendicular needs two lines",
        ConstraintKind::Tangent => {
            "Tangent needs a line and a curve, or two curves"
        }
        ConstraintKind::Equal => "Equal needs lines only, or circles and arcs only",
        ConstraintKind::Midpoint => "Midpoint needs a point and a line, or three points",
        ConstraintKind::Symmetric => "Symmetric needs two points or two lines, and a mirror line",
        ConstraintKind::Fix => "Fix needs points or curves drawn in the sketch",
    }
}

const SPLINE_SIZE: &str = "A spline has no single size. Dimension its points.";
const CURVE_SIZE: &str = "A projected curve has no single size. Dimension its ends.";
const OVAL_EQUAL: &str = "Equal can't take an ellipse. Dimension its axes instead.";
const SHAPED_BY: &str = "This point already shapes the spline";

/// Whether `kind` holds something along a curve, so it takes a spline and a projected curve.
const fn runs_along(kind: ConstraintKind) -> bool {
    matches!(kind, ConstraintKind::Coincident | ConstraintKind::Tangent)
}

/// Why an armed `kind` can't take the spline, projected curve, text or ellipse `pick`, `None` for other picks.
#[must_use]
pub fn refusal(kind: ConstraintKind, sketch: &Sketch, pick: SketchPick) -> Option<&'static str> {
    let SketchPick::Entity(id) = pick else {
        return None;
    };
    match sketch.entity(id)? {
        SketchEntity::Text(_) => Some(LETTERS_MOVE),
        SketchEntity::Ellipse { .. } | SketchEntity::EllipticalArc { .. } => {
            (kind == ConstraintKind::Equal).then_some(OVAL_EQUAL)
        }
        SketchEntity::Spline { .. } | SketchEntity::Curve(_) if runs_along(kind) => None,
        SketchEntity::Spline { .. } if kind == ConstraintKind::Dimension => Some(SPLINE_SIZE),
        SketchEntity::Curve(_) if kind == ConstraintKind::Dimension => Some(CURVE_SIZE),
        SketchEntity::Spline { .. } | SketchEntity::Curve(_) => Some(needs(kind)),
        _ => None,
    }
}

const ARM_SIDE: &str =
    "Only its own length can be set on this side of an arm. Pick the arm's other end instead.";

/// The arm whose other side a Dimension of `picks` measures: the end toward the point before, alone or with the arm's own point.
fn other_side_of(sketch: &Sketch, picks: &[SketchPick]) -> Option<Uuid> {
    let behind = |pick: &SketchPick| match pick {
        SketchPick::Point(id) => sketch.arm_behind(*id),
        SketchPick::Entity(_) => None,
    };
    let arm = picks.iter().find_map(behind)?;
    let (own, _) = line_ends(sketch, arm)?;
    let rest = picks.iter().filter(|pick| behind(pick).is_none());
    (picks.len() <= 2 && rest.copied().all(|pick| pick == SketchPick::Point(own))).then_some(arm)
}

/// `picks` with the end of an arm toward the point before as its stored end, which stands for the whole arm.
fn stored_ends(sketch: &Sketch, picks: &[SketchPick]) -> Vec<SketchPick> {
    picks
        .iter()
        .map(|pick| match pick {
            SketchPick::Point(id) => SketchPick::Point(sketch.arm_behind(*id).unwrap_or(*id)),
            SketchPick::Entity(_) => *pick,
        })
        .collect()
}

/// Whether `kind` relates directions, so the end of a spline's arm stands for the arm in it.
const fn takes_arms(kind: ConstraintKind) -> bool {
    matches!(
        kind,
        ConstraintKind::Horizontal
            | ConstraintKind::Vertical
            | ConstraintKind::Parallel
            | ConstraintKind::Perpendicular
            | ConstraintKind::Tangent
    )
}

/// `picks` with each arm end `kind` takes as its arm in place of its point, dropping that arm's own point beside it.
fn arms_as_lines(kind: ConstraintKind, sketch: &Sketch, picks: &[SketchPick]) -> Vec<SketchPick> {
    let arm = |pick: &SketchPick| match pick {
        SketchPick::Point(id) => sketch.arm_of(*id).map(|_| *id),
        SketchPick::Entity(_) => None,
    };
    let own: Vec<Uuid> = picks
        .iter()
        .filter_map(arm)
        .filter_map(|handle| Some(line_ends(sketch, handle)?.0))
        .collect();
    let others = picks.iter().any(
        |pick| matches!(pick, SketchPick::Point(id) if arm(pick).is_none() && !own.contains(id)),
    );
    // An angle needs a line beside the arm, everything else measures to the point its end is.
    let measures = kind == ConstraintKind::Dimension
        && picks.len() == 3
        && picks
            .iter()
            .any(|p| matches!(p, SketchPick::Point(id) if own.contains(id)));
    // Two points side by side level with each other, also where one ends an arm.
    if own.is_empty() || others || !(takes_arms(kind) || measures) {
        return picks.to_vec();
    }
    picks
        .iter()
        .filter(|pick| !matches!(pick, SketchPick::Point(id) if own.contains(id)))
        .map(|pick| arm(pick).map_or(*pick, SketchPick::Entity))
        .collect()
}

/// Picks sorted by role, each list in pick order.
#[derive(Default)]
struct Roles {
    points: Vec<Uuid>,
    lines: Vec<Uuid>,
    /// Circles, arcs and every other curve but a line.
    rounds: Vec<Uuid>,
    /// How many of `lines` are sketch axes.
    axes: usize,
}

impl Roles {
    /// `None` when a pick is neither a point, a line nor another curve.
    fn of(sketch: &Sketch, picks: &[SketchPick]) -> Option<Self> {
        let mut roles = Self::default();
        for pick in picks {
            match pick {
                SketchPick::Point(id) => roles.points.push(*id),
                SketchPick::Entity(id) if axis_line(*id).is_some() => {
                    roles.axes += 1;
                    roles.lines.push(*id);
                }
                SketchPick::Entity(id) => match sketch.entity(*id)? {
                    SketchEntity::Line { .. } => roles.lines.push(*id),
                    SketchEntity::Circle { .. }
                    | SketchEntity::Arc { .. }
                    | SketchEntity::Ellipse { .. }
                    | SketchEntity::EllipticalArc { .. }
                    | SketchEntity::Spline { .. }
                    | SketchEntity::Curve(_) => roles.rounds.push(*id),
                    SketchEntity::Text(_) | SketchEntity::Projected { .. } => return None,
                },
            }
        }
        Some(roles)
    }

    const fn counts(&self) -> (usize, usize, usize) {
        (self.points.len(), self.lines.len(), self.rounds.len())
    }

    /// The axes are fixed and infinite, so only constraints relating geometry to them apply.
    fn fits_axes(&self, kind: ConstraintKind) -> bool {
        use ConstraintKind as K;
        match self.axes {
            0 => true,
            1 => {
                !(matches!(kind, K::Horizontal | K::Vertical | K::Equal | K::Midpoint)
                    || kind == K::Dimension && self.counts() == (0, 1, 0))
            }
            _ => false,
        }
    }
}

fn line_ends(sketch: &Sketch, id: Uuid) -> Option<(Uuid, Uuid)> {
    match sketch.entity(id)? {
        SketchEntity::Line { start, end } => Some((start, end)),
        _ => None,
    }
}

/// The line that `a` and `b` end.
fn line_between(sketch: &Sketch, a: Uuid, b: Uuid) -> Option<Uuid> {
    sketch.entities.iter().find_map(|(id, _)| {
        line_ends(sketch, *id)
            .filter(|&(s, e)| (s, e) == (a, b) || (e, s) == (a, b))
            .map(|_| *id)
    })
}

fn distance(sketch: &Sketch, a: Uuid, b: Uuid) -> Option<f64> {
    let (a, b) = (sketch.point_position(a)?, sketch.point_position(b)?);
    Some((a.x - b.x).hypot(a.y - b.y))
}

/// Radius of a circle or arc.
fn radius(sketch: &Sketch, id: Uuid) -> Option<f64> {
    match sketch.entity(id)? {
        SketchEntity::Circle { radius, .. } => Some(radius),
        SketchEntity::Arc { center, start, .. } => distance(sketch, center, start),
        _ => None,
    }
}

fn center(sketch: &Sketch, id: Uuid) -> Option<Uuid> {
    sketch.entity(id)?.center()
}

/// Whether two circles or arcs of different size touch from inside: at their
/// shared point when they have one, else when one lies inside the other.
fn touches_inside(sketch: &Sketch, a: Uuid, b: Uuid) -> bool {
    let position = |id| center(sketch, id).and_then(|c| sketch.point_position(c));
    let (Some(ra), Some(rb), Some(ca), Some(cb)) = (
        radius(sketch, a),
        radius(sketch, b),
        position(a),
        position(b),
    ) else {
        return false;
    };
    let gap = (ra - rb).abs();
    let tolerance = 1e-6 * ra.max(rb);
    if gap <= tolerance {
        return false;
    }
    touch_point(sketch, a, b)
        .and_then(|p| sketch.point_position(p))
        .map_or_else(
            || ca.distance(cb) <= gap + tolerance,
            |p| (p.x - ca.x).mul_add(p.x - cb.x, (p.y - ca.y) * (p.y - cb.y)) > 0.0,
        )
}

/// Signed angle at the corner of lines `a` and `b`, from the ray along `a` to the
/// ray along `b`, and whether the ray along `b` runs against it. `None` for parallel lines.
fn corner_angle(sketch: &Sketch, a: Uuid, b: Uuid) -> Option<(f64, bool)> {
    let ((a0, a1), (b0, b1)) = super::ruler::angle_lines(sketch, a, b, None)?;
    let (da, db) = ((a1.x - a0.x, a1.y - a0.y), (b1.x - b0.x, b1.y - b0.y));
    let cross = da.0.mul_add(db.1, -(da.1 * db.0));
    if cross.abs() <= 1e-9 * da.0.hypot(da.1) * db.0.hypot(db.1) {
        return None;
    }
    let along = (b0.x - a0.x).mul_add(db.1, -((b0.y - a0.y) * db.0)) / cross;
    let corner = (along.mul_add(da.0, a0.x), along.mul_add(da.1, a0.y));
    // The ray along a line points from the corner toward the line's middle.
    let toward = |s: Point2D, e: Point2D, d: (f64, f64)| {
        let middle = (
            f64::midpoint(s.x, e.x) - corner.0,
            f64::midpoint(s.y, e.y) - corner.1,
        );
        if middle.0.mul_add(d.0, middle.1 * d.1) >= 0.0 {
            d
        } else {
            (-d.0, -d.1)
        }
    };
    let (ra, rb) = (toward(a0, a1, da), toward(b0, b1, db));
    let reversed = (ra == da) != (rb == db);
    Some((
        f64::atan2(
            ra.0.mul_add(rb.1, -(ra.1 * rb.0)),
            ra.0.mul_add(rb.0, ra.1 * rb.1),
        ),
        reversed,
    ))
}

/// What `picks` amount to for `kind`. Pick order never matters.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "one arm per constraint and pick count"
)]
pub fn evaluate(kind: ConstraintKind, sketch: &Sketch, picks: &[SketchPick]) -> Fit {
    use ConstraintKind as K;
    use SketchConstraint as C;
    if picks.is_empty() {
        return Fit::Prefix;
    }
    let invalid = Fit::Invalid(needs(kind));
    let repeated = picks
        .iter()
        .enumerate()
        .any(|(i, pick)| picks[..i].contains(pick));
    if let Some(refusal) = picks.iter().find_map(|pick| refusal(kind, sketch, *pick)) {
        return Fit::Invalid(refusal);
    }
    if kind == K::Dimension && !repeated {
        if let Some(arm) = other_side_of(sketch, picks) {
            return sketch
                .other_side(arm)
                .map_or(invalid, |OtherSide { length, .. }| {
                    Fit::Complete(vec![C::ArmLength { arm, value: length }])
                });
        }
    }
    let stored = stored_ends(sketch, picks);
    // An angle turns the arm as a whole, a distance to anything else would measure from its stored end.
    if kind == K::Dimension && stored != picks && picks.len() < 3 {
        return Fit::Invalid(ARM_SIDE);
    }
    let picks = &arms_as_lines(kind, sketch, &stored)[..];
    let Some(roles) = Roles::of(sketch, picks).filter(|r| !repeated && r.fits_axes(kind)) else {
        return invalid;
    };
    let Roles {
        points,
        lines,
        rounds,
        ..
    } = &roles;
    match (kind, roles.counts()) {
        (K::Coincident, (2, 0, 0)) => Fit::Complete(vec![C::Coincident {
            a: points[0],
            b: points[1],
        }]),
        (K::Coincident, (1, 1, 0)) => Fit::Complete(vec![C::PointOnEntity {
            point: points[0],
            entity: lines[0],
        }]),
        (K::Coincident, (1, 0, 1))
            if sketch.spline_points(rounds[0]).is_some_and(|through| {
                through
                    .iter()
                    .any(|p| p.point == points[0] || p.handle == Some(points[0]))
            }) =>
        {
            Fit::Invalid(SHAPED_BY)
        }
        (K::Coincident, (1, 0, 1)) => Fit::Complete(vec![C::PointOnEntity {
            point: points[0],
            entity: rounds[0],
        }]),
        // A spline and a projected curve have no center.
        (K::Coincident, (0, 0, 2)) if rounds.iter().any(|id| center(sketch, *id).is_none()) => {
            invalid
        }
        (K::Coincident | K::Concentric, (0, 0, 2)) => Fit::Complete(vec![C::Concentric {
            a: rounds[0],
            b: rounds[1],
        }]),
        (K::Horizontal, (0, _, 0)) => Fit::Complete(
            lines
                .iter()
                .map(|line| C::Horizontal { line: *line })
                .collect(),
        ),
        (K::Vertical, (0, _, 0)) => Fit::Complete(
            lines
                .iter()
                .map(|line| C::Vertical { line: *line })
                .collect(),
        ),
        (K::Horizontal | K::Vertical, (2, 0, 0)) => {
            let line = line_between(sketch, points[0], points[1]);
            Fit::Complete(vec![match (kind, line) {
                (K::Horizontal, Some(line)) => C::Horizontal { line },
                (K::Horizontal, None) => C::HorizontalPoints {
                    a: points[0],
                    b: points[1],
                },
                (_, Some(line)) => C::Vertical { line },
                (_, None) => C::VerticalPoints {
                    a: points[0],
                    b: points[1],
                },
            }])
        }
        (K::Parallel, (0, 2, 0)) => Fit::Complete(vec![C::Parallel {
            a: lines[0],
            b: lines[1],
        }]),
        (K::Collinear, (0, 2, 0)) => Fit::Complete(vec![C::Collinear {
            a: lines[0],
            b: lines[1],
        }]),
        (K::Perpendicular, (0, 2, 0)) => Fit::Complete(vec![C::Perpendicular {
            a: lines[0],
            b: lines[1],
        }]),
        (K::Parallel | K::Collinear | K::Perpendicular, (0, 1, 0))
        | (K::Coincident, (1, 0, 0) | (0, 1, 0) | (0, 0, 1))
        | (K::Tangent | K::Equal, (0, 1, 0) | (0, 0, 1))
        | (K::Concentric, (0, 0, 1))
        | (K::Midpoint, (1 | 2, 0, 0) | (0, 1, 0))
        | (K::Symmetric, (1 | 2, 0, 0) | (0 | 1, 1, 0) | (0, 2, 0))
        | (K::Horizontal | K::Vertical | K::Dimension, (1, 0, 0)) => Fit::Prefix,
        (K::Tangent, (0, 1, 1)) => Fit::Complete(vec![C::Tangent {
            a: lines[0],
            b: rounds[0],
            internal: false,
        }]),
        (K::Tangent, (0, 0, 2)) => Fit::Complete(vec![C::Tangent {
            a: rounds[0],
            b: rounds[1],
            internal: touches_inside(sketch, rounds[0], rounds[1]),
        }]),
        (K::Equal, (0, _, 0)) => Fit::Complete(
            lines[1..]
                .iter()
                .map(|b| C::EqualLength { a: lines[0], b: *b })
                .collect(),
        ),
        (K::Equal, (0, 0, _)) => Fit::Complete(
            rounds[1..]
                .iter()
                .map(|b| C::EqualRadius {
                    a: rounds[0],
                    b: *b,
                })
                .collect(),
        ),
        (K::Midpoint, (1, 1, 0)) => Fit::Complete(vec![C::Midpoint {
            point: points[0],
            line: lines[0],
        }]),
        (K::Midpoint, (3, 0, 0)) => Fit::Complete(vec![line_between(sketch, points[0], points[1])
            .map_or(
                C::MidpointBetween {
                    point: points[2],
                    a: points[0],
                    b: points[1],
                },
                |line| C::Midpoint {
                    point: points[2],
                    line,
                },
            )]),
        (K::Symmetric, (2, 1, 0)) => Fit::Complete(vec![C::Symmetric {
            a: points[0],
            b: points[1],
            axis: lines[0],
        }]),
        (K::Symmetric, (0, 3, 0)) => symmetric_lines(sketch, lines).map_or(invalid, Fit::Complete),
        (K::Dimension, (1, 1, 0))
            if line_ends(sketch, lines[0])
                .is_some_and(|(a, b)| points[0] == a || points[0] == b) =>
        {
            Fit::Invalid("Dimension needs a point off the ends of the line")
        }
        (K::Fix, _) => fixes(sketch, picks).map_or(invalid, Fit::Complete),
        (K::Dimension, _) => dimension(sketch, &roles).map_or(invalid, |c| Fit::Complete(vec![c])),
        _ => invalid,
    }
}

/// A Fix for each pick, the points of picked curves left to theirs, `None` when the model or the origin already holds one.
fn fixes(sketch: &Sketch, picks: &[SketchPick]) -> Option<Vec<SketchConstraint>> {
    let mut of_curves = vec![];
    for pick in picks {
        let held = match *pick {
            SketchPick::Point(id) => id == ORIGIN || sketch.is_projected_point(id),
            SketchPick::Entity(id) => {
                of_curves.extend(sketch.entity(id)?.points());
                axis_line(id).is_some() || sketch.is_projected(id)
            }
        };
        if held {
            return None;
        }
    }
    let fixes = picks.iter().filter_map(|pick| match *pick {
        SketchPick::Point(id) if of_curves.contains(&id) => None,
        SketchPick::Point(id) | SketchPick::Entity(id) => {
            Some(SketchConstraint::Fix { geometry: id })
        }
    });
    Some(fixes.collect())
}

/// Two lines mirrored about a third: the one axis or construction line among them, else the last pick.
fn symmetric_lines(sketch: &Sketch, lines: &[Uuid]) -> Option<Vec<SketchConstraint>> {
    let guides: Vec<usize> = (0..lines.len())
        .filter(|i| axis_line(lines[*i]).is_some() || sketch.construction.contains(&lines[*i]))
        .collect();
    let mirror = match guides[..] {
        [i] => i,
        _ => lines.len() - 1,
    };
    let axis = lines[mirror];
    let mut mirrored = lines.iter().filter(|id| **id != axis);
    let (a, b) = (*mirrored.next()?, *mirrored.next()?);
    if axis_line(a).is_some() || axis_line(b).is_some() {
        return None;
    }
    let ((a0, a1), (b0, b1)) = (line_ends(sketch, a)?, line_ends(sketch, b)?);
    let shared = [(a0, a1), (a1, a0)].into_iter().find_map(|(s, p)| {
        [(b0, b1), (b1, b0)]
            .into_iter()
            .find(|(t, _)| *t == s)
            .map(|(_, q)| (s, p, q))
    });
    if let Some((point, a, b)) = shared {
        return Some(vec![
            SketchConstraint::Symmetric { a, b, axis },
            SketchConstraint::PointOnEntity {
                point,
                entity: axis,
            },
        ]);
    }
    let (m0, m1) = line_ends(sketch, axis)?;
    let (m0, m1) = (sketch.point_position(m0)?, sketch.point_position(m1)?);
    let (dx, dy) = (m1.x - m0.x, m1.y - m0.y);
    let length = dx.mul_add(dx, dy * dy);
    let reflect = |p: Point2D| {
        let t = (p.x - m0.x).mul_add(dx, (p.y - m0.y) * dy) / length;
        let foot = Point2D::new(t.mul_add(dx, m0.x), t.mul_add(dy, m0.y));
        Point2D::new(2.0f64.mul_add(foot.x, -p.x), 2.0f64.mul_add(foot.y, -p.y))
    };
    let gap = |p: Uuid, q: Uuid| -> Option<f64> {
        Some(reflect(sketch.point_position(p)?).distance(sketch.point_position(q)?))
    };
    let (b0, b1) = if gap(a0, b1)? + gap(a1, b0)? < gap(a0, b0)? + gap(a1, b1)? {
        (b1, b0)
    } else {
        (b0, b1)
    };
    Some(vec![
        SketchConstraint::Symmetric { a: a0, b: b0, axis },
        SketchConstraint::Symmetric { a: a1, b: b1, axis },
    ])
}

/// The dimension the picks measure, holding the current measured value.
fn dimension(sketch: &Sketch, roles: &Roles) -> Option<SketchConstraint> {
    match roles.counts() {
        (2, 0, 0) => Some(SketchConstraint::Distance {
            a: roles.points[0],
            b: roles.points[1],
            value: distance(sketch, roles.points[0], roles.points[1])?,
            axis: DistanceAxis::Aligned,
        }),
        (0, 1, 0) => {
            let (a, b) = line_ends(sketch, roles.lines[0])?;
            Some(SketchConstraint::Distance {
                a,
                b,
                value: distance(sketch, a, b)?,
                axis: DistanceAxis::Aligned,
            })
        }
        (1, 1, 0) | (0, 1, 1) => {
            let point = match roles.points.first() {
                Some(point) => *point,
                None => center(sketch, roles.rounds[0])?,
            };
            let p = sketch.point_position(point)?;
            let (a, b) = line_ends(sketch, roles.lines[0])?;
            let (a, b) = (sketch.point_position(a)?, sketch.point_position(b)?);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let length = dx.hypot(dy);
            (length > 1e-12).then(|| SketchConstraint::PointLineDistance {
                point,
                line: roles.lines[0],
                value: dx.mul_add(p.y - a.y, -(dy * (p.x - a.x))).abs() / length,
            })
        }
        (0, 0, 1)
            if sketch
                .entity(roles.rounds[0])
                .is_some_and(|e| e.oval().is_some()) =>
        {
            oval_dimension(sketch, roles.rounds[0])
        }
        (0, 0, 1) => Some(SketchConstraint::Radius {
            entity: roles.rounds[0],
            value: radius(sketch, roles.rounds[0])?,
        }),
        (0, 0, 2) => {
            let (a, b) = (
                center(sketch, roles.rounds[0])?,
                center(sketch, roles.rounds[1])?,
            );
            let value = distance(sketch, a, b)?;
            (value > 1e-9).then_some(SketchConstraint::Distance {
                a,
                b,
                value,
                axis: DistanceAxis::Aligned,
            })
        }
        (0, 2, 0) => corner_angle(sketch, roles.lines[0], roles.lines[1]).map_or_else(
            || parallel_distance(sketch, roles.lines[0], roles.lines[1]),
            |(radians, reversed)| {
                Some(SketchConstraint::Angle {
                    a: roles.lines[0],
                    b: roles.lines[1],
                    radians,
                    reversed,
                })
            },
        ),
        _ => None,
    }
}

/// The first of the two sizes of an ellipse without a dimension, that along the axis with a point first.
fn oval_dimension(sketch: &Sketch, id: Uuid) -> Option<SketchConstraint> {
    let oval = sketch.entity(id)?.oval()?;
    let along = SketchConstraint::Distance {
        a: oval.center,
        b: oval.major,
        value: distance(sketch, oval.center, oval.major)?,
        axis: DistanceAxis::Aligned,
    };
    if !sketch.has_equivalent(&along) {
        return Some(along);
    }
    Some(SketchConstraint::Radius {
        entity: id,
        value: oval.minor,
    })
}

/// The distance between parallel lines `a` and `b`, measured from the end of `b` nearest the middle of `a`.
fn parallel_distance(sketch: &Sketch, a: Uuid, b: Uuid) -> Option<SketchConstraint> {
    let (a0, a1) = line_ends(sketch, a)?;
    let (a0, a1) = (sketch.point_position(a0)?, sketch.point_position(a1)?);
    let middle = Point2D::new(f64::midpoint(a0.x, a1.x), f64::midpoint(a0.y, a1.y));
    let ends: [Uuid; 2] = line_ends(sketch, b)?.into();
    let point = ends
        .into_iter()
        .filter_map(|id| Some((id, sketch.point_position(id)?.distance(middle))))
        .min_by(|(_, x), (_, y)| x.total_cmp(y))?
        .0;
    let p = sketch.point_position(point)?;
    let (dx, dy) = (a1.x - a0.x, a1.y - a0.y);
    let length = dx.hypot(dy);
    let value = dx.mul_add(p.y - a0.y, -(dy * (p.x - a0.x))).abs() / length;
    (length > 1e-12 && value > 1e-9 * length).then_some(SketchConstraint::PointLineDistance {
        point,
        line: a,
        value,
    })
}

/// How many points, lines and circles or arcs `picks` give `kind`.
fn counts(kind: ConstraintKind, sketch: &Sketch, picks: &[SketchPick]) -> (usize, usize, usize) {
    let picks = arms_as_lines(kind, sketch, &stored_ends(sketch, picks));
    Roles::of(sketch, &picks).map_or((0, 0, 0), |r| r.counts())
}

/// What to pick next for an armed constraint, as a dialog prompt.
#[must_use]
pub fn prompt(kind: ConstraintKind, sketch: &Sketch, picks: &[SketchPick]) -> String {
    use ConstraintKind as K;
    let counts = counts(kind, sketch, picks);
    let next = match (kind, counts) {
        (K::Dimension, _) if other_side_of(sketch, picks).is_some() => "click to place it",
        (K::Dimension, (0, 0, 0)) => "pick a line, circle, arc, or point",
        (K::Dimension, (0, 1, 0)) => "click to place it, or pick a point or curve",
        (K::Dimension, (0, 0, 1)) => "click to place it, or pick another curve",
        (K::Dimension, (2, 0, 0) | (1, 1, 0) | (0, 0, 2) | (0, 2, 0) | (0, 1, 1)) => {
            "click to place it"
        }
        (K::Coincident, (1, 0, 0)) => "pick a second point or a curve",
        (K::Coincident, (0, 0, 0)) => "pick a point or a curve",
        (K::Coincident, (0, 0, 1)) => "pick a point, or a second circle or arc",
        (K::Coincident, _) | (K::Midpoint, (0, 1, 0)) => "pick a point",
        (K::Midpoint, (0, 0, 0)) => "pick a point or a line",
        (K::Midpoint, (1, 0, 0)) => "pick a line or a second point",
        (K::Midpoint, (2, 0, 0)) => "pick the point between them",
        (K::Parallel | K::Collinear | K::Perpendicular | K::Equal, (0, 1, 0)) => {
            "pick a second line"
        }
        (K::Tangent | K::Equal, (0, 0, 0)) | (K::Tangent, (0, 0, 1)) => {
            "pick a line, circle, or arc"
        }
        (K::Tangent, _) | (K::Concentric, (0, 0, 0)) => "pick a circle or arc",
        (K::Equal | K::Concentric, _) => "pick a second circle or arc",
        (K::Symmetric, (0, 0, 0)) => "pick two points or lines, and a mirror line",
        (K::Symmetric, (1, 0, 0)) => "pick a point and a line",
        (K::Symmetric, (0, 1, 0)) => "pick two points or a second line",
        (K::Symmetric, (0, 2, 0)) => "pick the mirror line",
        (K::Dimension, (1, 0, 0)) => "pick a second point or a line",
        (K::Horizontal | K::Vertical, (0, 0, 0)) => "pick a line or two points",
        (K::Horizontal | K::Vertical, (1, 0, 0)) | (K::Symmetric, (1, 1, 0)) => {
            "pick a second point"
        }
        (K::Fix, _) => "pick a point or curve, or a fixed one to unfix it",
        _ => "pick a line",
    };
    format!("{}: {next}", name(kind))
}

/// What an armed constraint takes after `picks`, a noun per pick in the order it takes them.
#[must_use]
pub fn next_picks(
    kind: ConstraintKind,
    sketch: &Sketch,
    picks: &[SketchPick],
) -> &'static [&'static str] {
    use ConstraintKind as K;
    let counts = counts(kind, sketch, picks);
    match (kind, counts) {
        (K::Dimension, _) if other_side_of(sketch, picks).is_some() => &[],
        (K::Dimension, (0, 0, 0)) => &["Curve or point"],
        (K::Dimension, (1, 0, 0)) => &["Point or line"],
        (K::Coincident, (0, 0, 0)) => &["Point or curve", "Point or curve"],
        (K::Coincident, (1, 0, 0)) | (K::Fix, _) => &["Point or curve"],
        (K::Coincident, (0, 0, 1)) => &["Point or circle"],
        (K::Midpoint, (0, 0, 0)) => &["Point or line", "Point or line"],
        (K::Parallel | K::Collinear | K::Perpendicular, (0, 0, 0)) => &["Line", "Line"],
        (K::Equal, (0, 0, 0)) => &["Line or circle", "Line or circle"],
        (K::Tangent, (0, 0, 0)) => &["Curve", "Circle or arc"],
        (K::Concentric, (0, 0, 0)) => &["Circle or arc", "Circle or arc"],
        (K::Symmetric, (0, 0, 0)) => &["Point", "Point", "Mirror line"],
        (K::Symmetric, (1, 0, 0)) => &["Point", "Mirror line"],
        (K::Symmetric, (0, 1, 0)) => &["Point", "Point"],
        (K::Symmetric, (2, 0, 0)) => &["Mirror line"],
        (K::Horizontal | K::Vertical, (0, 0, 0)) | (K::Midpoint, (1, 0, 0)) => &["Line or point"],
        (K::Tangent, (0, 0, 1)) => &["Curve"],
        (K::Midpoint, (2, 0, 0)) => &["Point between"],
        (K::Parallel | K::Collinear | K::Perpendicular | K::Equal, (0, 1, 0)) => &["Line"],
        (K::Equal | K::Concentric, (0, 0, 1)) | (K::Tangent, (0, 1, 0)) => &["Circle or arc"],
        (K::Coincident | K::Midpoint, (0, 1, 0))
        | (K::Symmetric, (1, 1, 0))
        | (K::Horizontal | K::Vertical, (1, 0, 0)) => &["Point"],
        _ => &[],
    }
}

/// What `pick` is, as a pick chip names it.
#[must_use]
pub fn pick_noun(sketch: &Sketch, pick: SketchPick) -> &'static str {
    match pick {
        SketchPick::Point(id) if id == ORIGIN => "Origin",
        SketchPick::Point(id) if sketch.arm_behind(id).is_some() => "Arm",
        SketchPick::Point(_) => "Point",
        SketchPick::Entity(id) if id == X_AXIS => "X axis",
        SketchPick::Entity(id) if id == Y_AXIS => "Y axis",
        SketchPick::Entity(id) => match sketch.entity(id) {
            Some(SketchEntity::Line { .. }) => "Line",
            Some(SketchEntity::Circle { .. }) => "Circle",
            Some(SketchEntity::Arc { .. }) => "Arc",
            Some(SketchEntity::Ellipse { .. }) => "Ellipse",
            Some(SketchEntity::EllipticalArc { .. }) => "Elliptical arc",
            Some(SketchEntity::Spline { .. }) => "Spline",
            _ => "Curve",
        },
    }
}

/// What one click does to an armed constraint's picks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Click {
    /// Empty canvas: picks stay as they are.
    Ignored,
    /// The pick joined or left the list.
    Changed,
    /// The pick cannot lead to this constraint.
    Rejected,
    /// The picks are complete, the list is cleared.
    Complete(Vec<SketchConstraint>),
    /// Empty canvas with a complete Dimension: it goes where the click was, the list is cleared.
    Place(Vec<SketchConstraint>),
}

/// Whether hovering `pick` should highlight it for the armed constraint.
#[must_use]
pub fn accepts(
    kind: ConstraintKind,
    sketch: &Sketch,
    picks: &[SketchPick],
    pick: SketchPick,
) -> bool {
    let mut next = picks.to_vec();
    next.push(pick);
    let fit = evaluate(kind, sketch, &next);
    if kind == ConstraintKind::Dimension
        && matches!(evaluate(kind, sketch, picks), Fit::Complete(_))
    {
        return !picks.contains(&pick) && matches!(fit, Fit::Complete(_));
    }
    picks.contains(&pick) || !matches!(fit, Fit::Invalid(_))
}

/// What a constraining click at `cursor` picks: `pick` of the sketch's own geometry or the origin, else the vertex or edge of `model` there that `kind` accepts after `picks`, held to the placement rule of the axes while a Dimension waits for its placement, else the origin axis `pick` names. `sketch` holds the projections of `model`.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn model_pick(
    kind: ConstraintKind,
    sketch: &Sketch,
    picks: &[SketchPick],
    pick: Option<SketchPick>,
    model: &ModelSnaps,
    cursor: Point2D,
    px_per_world: f64,
    touch: bool,
) -> Option<SketchPick> {
    if pick.is_some_and(|p| !matches!(p, SketchPick::Entity(id) if axis_line(id).is_some())) {
        return pick;
    }
    let placing = kind == ConstraintKind::Dimension
        && matches!(evaluate(kind, sketch, picks), Fit::Complete(_));
    model
        .pick(cursor, px_per_world)
        .filter(|(m, gap)| {
            accepts(kind, sketch, picks, *m)
                && (!placing || picks.contains(m) || gap * px_per_world <= placing_reach(touch))
        })
        .map(|(m, _)| m)
        .or(pick)
}

/// How close to an origin axis or model geometry a click must land to take it while a Dimension waits for its placement.
pub const PLACING_AXIS_PX: f64 = 2.0;
/// [`PLACING_AXIS_PX`] for a finger, which lands about 8 px off where it aims.
pub const TOUCH_PLACING_AXIS_PX: f64 = 10.0;

const fn placing_reach(touch: bool) -> f64 {
    if touch {
        TOUCH_PLACING_AXIS_PX
    } else {
        PLACING_AXIS_PX
    }
}

/// The pick of a click at `cursor`, leaving out an origin axis while a Dimension waits for its placement, so the click places it, unless the click, by a finger when `touch`, lands on the axis.
#[must_use]
pub fn placing_pick(
    kind: ConstraintKind,
    sketch: &Sketch,
    picks: &[SketchPick],
    pick: Option<SketchPick>,
    cursor: Point2D,
    px_per_world: f64,
    touch: bool,
) -> Option<SketchPick> {
    let gap = match pick {
        Some(SketchPick::Entity(X_AXIS)) => cursor.y.abs(),
        Some(SketchPick::Entity(Y_AXIS)) => cursor.x.abs(),
        _ => return pick,
    };
    let placing = kind == ConstraintKind::Dimension
        && matches!(evaluate(kind, sketch, picks), Fit::Complete(_));
    pick.filter(|_| !placing || gap * px_per_world <= placing_reach(touch))
}

/// Applies a click on `pick`, or on empty canvas for `None`.
pub fn click(
    kind: ConstraintKind,
    sketch: &Sketch,
    picks: &mut Vec<SketchPick>,
    pick: Option<SketchPick>,
) -> Click {
    let Some(pick) = pick else {
        return match evaluate(kind, sketch, picks) {
            Fit::Complete(constraints) if kind == ConstraintKind::Dimension => {
                picks.clear();
                Click::Place(constraints)
            }
            _ => Click::Ignored,
        };
    };
    let placing = match evaluate(kind, sketch, picks) {
        Fit::Complete(constraints) if kind == ConstraintKind::Dimension => Some(constraints),
        _ => None,
    };
    let mut next = picks.clone();
    next.push(pick);
    let fit = evaluate(kind, sketch, &next);
    // A click that can't make another dimension places the one waiting for its placement.
    if let Some(constraints) =
        placing.filter(|_| picks.contains(&pick) || !matches!(fit, Fit::Complete(_)))
    {
        picks.clear();
        return Click::Place(constraints);
    }
    if let Some(index) = picks.iter().position(|p| *p == pick) {
        picks.remove(index);
        return Click::Changed;
    }
    match fit {
        Fit::Invalid(_) => Click::Rejected,
        Fit::Prefix => {
            *picks = next;
            Click::Changed
        }
        // A dimension waits for its placement, so another pick can still upgrade it.
        Fit::Complete(_) if kind == ConstraintKind::Dimension => {
            *picks = next;
            Click::Changed
        }
        Fit::Complete(constraints) => {
            picks.clear();
            Click::Complete(constraints)
        }
    }
}

//! The open sketch of a Part, read by the numbers the debug driver's dump gives its points and curves.

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::{
    Sketch, SketchConstraint, SketchEntity, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use uuid::Uuid;

/// The sketch the open draft edits.
pub fn sketch(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data
        .session_data
        .draft
        .as_ref()
        .expect("the sketch is open");
    match &draft.item.operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("expected a sketch, got {other:?}"),
    }
}

pub fn near(a: (f64, f64), b: (f64, f64), tolerance: f64) -> bool {
    (a.0 - b.0).hypot(a.1 - b.1) <= tolerance
}

/// The id of Point `n`, counted from 1 in the order the sketch stores its points.
pub fn pid(sketch: &Sketch, n: usize) -> Uuid {
    sketch.points[n - 1].0
}

/// Where Point `n` lies.
pub fn p(sketch: &Sketch, n: usize) -> (f64, f64) {
    let at = sketch.points[n - 1].1.pos;
    (at.x, at.y)
}

fn pos(sketch: &Sketch, point: Uuid) -> (f64, f64) {
    if point == ORIGIN {
        return (0.0, 0.0);
    }
    let at = sketch.point_position(point).expect("the point is stored");
    (at.x, at.y)
}

fn number(sketch: &Sketch, point: Uuid) -> usize {
    sketch
        .points
        .iter()
        .position(|(id, _)| *id == point)
        .expect("the point is stored")
        + 1
}

/// The id of Line `n`, counted from 1 among the sketch's lines.
pub fn line(sketch: &Sketch, n: usize) -> Uuid {
    sketch
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, SketchEntity::Line { .. }))
        .nth(n - 1)
        .expect("the sketch has that many lines")
        .0
}

/// The id of Circle `n`, the number of its center point and its radius.
pub fn circle(sketch: &Sketch, n: usize) -> (Uuid, usize, f64) {
    sketch
        .entities
        .iter()
        .filter_map(|(id, e)| match e {
            SketchEntity::Circle { center, radius } => {
                Some((*id, number(sketch, *center), *radius))
            }
            _ => None,
        })
        .nth(n - 1)
        .expect("the sketch has that many circles")
}

pub fn arcs(sketch: &Sketch) -> usize {
    sketch
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, SketchEntity::Arc { .. }))
        .count()
}

/// The points among `numbers` that lie more than `tolerance` from where `before` has them.
pub fn moved(after: &Sketch, before: &Sketch, numbers: &[usize], tolerance: f64) -> Vec<usize> {
    numbers
        .iter()
        .copied()
        .filter(|n| !near(p(after, *n), p(before, *n), tolerance))
        .collect()
}

/// The stored constraints `is` accepts, automatic ones only when `automatic`.
pub fn stored(
    sketch: &Sketch,
    automatic: bool,
    is: impl Fn(&SketchConstraint) -> bool,
) -> Vec<SketchConstraint> {
    sketch
        .constraints
        .iter()
        .filter(|(id, c)| is(c) && (!automatic || sketch.is_automatic(*id)))
        .map(|(_, c)| c.clone())
        .collect()
}

/// The stored constraints naming `id`, a point or a curve.
pub fn naming(sketch: &Sketch, id: Uuid) -> Vec<SketchConstraint> {
    stored(sketch, false, |c| c.refs().contains(&id))
}

pub fn has(sketch: &Sketch, constraint: &SketchConstraint) -> bool {
    sketch.constraints.iter().any(|(_, c)| c == constraint)
}

pub fn has_automatic(sketch: &Sketch, constraint: &SketchConstraint) -> bool {
    !stored(sketch, true, |c| c == constraint).is_empty()
}

fn line_ends(sketch: &Sketch, line: Uuid) -> ((f64, f64), (f64, f64)) {
    match sketch.entities.iter().find(|(id, _)| *id == line) {
        Some((_, SketchEntity::Line { start, end })) => (pos(sketch, *start), pos(sketch, *end)),
        other => panic!("expected a line, got {other:?}"),
    }
}

/// The arc `arc` as its center and the radius at its start and at its end.
fn arc_radii(sketch: &Sketch, arc: Uuid) -> Option<((f64, f64), f64, f64)> {
    match sketch.entities.iter().find(|(id, _)| *id == arc) {
        Some((_, SketchEntity::Arc { center, start, end })) => {
            let (c, p, q) = (pos(sketch, *center), pos(sketch, *start), pos(sketch, *end));
            Some((
                c,
                (p.0 - c.0).hypot(p.1 - c.1),
                (q.0 - c.0).hypot(q.1 - c.1),
            ))
        }
        _ => None,
    }
}

/// How far from tangent the line `line` and the arc `arc` lie.
fn tangent_off(sketch: &Sketch, line: Uuid, arc: Uuid) -> Option<f64> {
    let (c, radius, _) = arc_radii(sketch, arc)?;
    let (q, r) = line_ends(sketch, line);
    let distance = (r.0 - q.0)
        .mul_add(c.1 - q.1, -(r.1 - q.1) * (c.0 - q.0))
        .abs()
        / (r.0 - q.0).hypot(r.1 - q.1);
    Some((distance - radius).abs())
}

/// The arcs whose ends lie off one circle and the stored Horizontal, Vertical, Perpendicular,
/// Parallel, Midpoint, Coincident, Point on curve and line to arc Tangent constraints the stored
/// geometry breaks.
pub fn violations(sketch: &Sketch) -> Vec<String> {
    const TOLERANCE: f64 = 0.03;
    let mut bad = Vec::new();
    for (id, _) in &sketch.entities {
        if let Some((_, start, end)) = arc_radii(sketch, *id) {
            if (start - end).abs() > TOLERANCE {
                bad.push(format!(
                    "arc ends off its circle by {:.2}",
                    (start - end).abs()
                ));
            }
        }
    }
    for (_, constraint) in &sketch.constraints {
        match constraint {
            SketchConstraint::Horizontal { line } => {
                let (p, q) = line_ends(sketch, *line);
                if (p.1 - q.1).abs() > TOLERANCE {
                    bad.push(format!("Horizontal off by {:.2}", (p.1 - q.1).abs()));
                }
            }
            SketchConstraint::Vertical { line } => {
                let (p, q) = line_ends(sketch, *line);
                if (p.0 - q.0).abs() > TOLERANCE {
                    bad.push(format!("Vertical off by {:.2}", (p.0 - q.0).abs()));
                }
            }
            SketchConstraint::Perpendicular { a, b } | SketchConstraint::Parallel { a, b } => {
                let ((p, q), (r, s)) = (line_ends(sketch, *a), line_ends(sketch, *b));
                let (u, v) = ((q.0 - p.0, q.1 - p.1), (s.0 - r.0, s.1 - r.1));
                let lengths = u.0.hypot(u.1) * v.0.hypot(v.1);
                let off = if matches!(constraint, SketchConstraint::Perpendicular { .. }) {
                    u.0.mul_add(v.0, u.1 * v.1)
                } else {
                    u.0.mul_add(v.1, -u.1 * v.0)
                } / lengths;
                if off.abs() > 1e-3 {
                    bad.push(format!(
                        "{constraint:?} off by {:.2} deg",
                        off.abs().min(1.0).asin().to_degrees()
                    ));
                }
            }
            SketchConstraint::Midpoint { point, line } => {
                let (at, (q, r)) = (pos(sketch, *point), line_ends(sketch, *line));
                let middle = (f64::midpoint(q.0, r.0), f64::midpoint(q.1, r.1));
                if !near(at, middle, TOLERANCE) {
                    bad.push(format!(
                        "Midpoint off by {:.2}",
                        (at.0 - middle.0).hypot(at.1 - middle.1)
                    ));
                }
            }
            SketchConstraint::Coincident { a, b } => {
                let (p, q) = (pos(sketch, *a), pos(sketch, *b));
                if !near(p, q, TOLERANCE) {
                    bad.push(format!(
                        "Coincident off by {:.2}",
                        (p.0 - q.0).hypot(p.1 - q.1)
                    ));
                }
            }
            SketchConstraint::PointOnEntity { point, entity } => {
                let at = pos(sketch, *point);
                let off = if *entity == X_AXIS {
                    at.1.abs()
                } else if *entity == Y_AXIS {
                    at.0.abs()
                } else {
                    match sketch.entities.iter().find(|(id, _)| id == entity) {
                        Some((_, SketchEntity::Line { .. })) => {
                            let (q, r) = line_ends(sketch, *entity);
                            let length = (r.0 - q.0).hypot(r.1 - q.1);
                            (r.0 - q.0)
                                .mul_add(at.1 - q.1, -(r.1 - q.1) * (at.0 - q.0))
                                .abs()
                                / length
                        }
                        Some((_, SketchEntity::Circle { center, radius })) => {
                            let c = pos(sketch, *center);
                            ((at.0 - c.0).hypot(at.1 - c.1) - radius).abs()
                        }
                        _ => continue,
                    }
                };
                if off > TOLERANCE {
                    bad.push(format!("Point on curve off by {off:.2}"));
                }
            }
            SketchConstraint::Tangent { a, b, .. } => {
                let is_line = |id: &Uuid| {
                    sketch
                        .entities
                        .iter()
                        .any(|(i, e)| i == id && matches!(e, SketchEntity::Line { .. }))
                };
                let (line, arc) = if is_line(a) { (*a, *b) } else { (*b, *a) };
                if is_line(&line) {
                    if let Some(off) = tangent_off(sketch, line, arc).filter(|o| *o > TOLERANCE) {
                        bad.push(format!("Tangent off by {off:.2}"));
                    }
                }
            }
            _ => {}
        }
    }
    bad
}

/// The checks of one scenario, reported together when any fails.
#[derive(Default)]
pub struct Checks(Vec<String>);

impl Checks {
    pub fn check(&mut self, holds: bool, failure: impl FnOnce() -> String) {
        if !holds {
            self.0.push(failure());
        }
    }

    #[track_caller]
    pub fn done(self) {
        assert!(self.0.is_empty(), "{}", self.0.join("; "));
    }
}

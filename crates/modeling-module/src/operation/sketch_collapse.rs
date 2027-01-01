//! Curves and closed loops a solve shrinks to nothing.

use super::sketch::{Point2D, Sketch, SketchConstraint, SketchEntity};
use crate::profile::POINT_TOLERANCE;
use sketch_solver::math;
use std::collections::HashMap;
use std::f64::consts::TAU;
use uuid::Uuid;

/// Shortest length or radius a curve keeps, and the least a closed loop spans across.
const COLLAPSE_TOLERANCE: f64 = 1e-6;

/// Geometry shrunk to nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Collapse {
    /// A line of zero length, or a circle, arc or ellipse of zero radius.
    Curve(Uuid),
    /// The drawn lines of a closed loop, all on one straight line, in sketch order.
    Region(Vec<Uuid>),
    /// A curve that fillet `fillet` trims, its kept part no longer running toward the corner it ends at.
    Folded { curve: Uuid, fillet: Uuid },
}

impl Sketch {
    /// The curves without length and the closed loops of drawn lines without area.
    #[must_use]
    pub fn collapses(&self) -> Vec<Collapse> {
        let curves = self
            .entities
            .iter()
            .filter(|(_, entity)| {
                let gap = |a: Uuid, b: Uuid| {
                    self.point_position(a)
                        .zip(self.point_position(b))
                        .map(|(a, b)| a.distance(b))
                };
                let size = match *entity {
                    SketchEntity::Line { start, end } => gap(start, end),
                    SketchEntity::Circle { radius, .. } => Some(radius),
                    SketchEntity::Arc { center, start, .. } => gap(center, start),
                    SketchEntity::Ellipse {
                        center,
                        major,
                        minor,
                    }
                    | SketchEntity::EllipticalArc {
                        center,
                        major,
                        minor,
                        ..
                    } => gap(center, major).map(|radius| radius.min(minor)),
                    // The curve runs from one end to the other, so its points on one spot leave nothing.
                    SketchEntity::Spline { ref through, .. } => through
                        .iter()
                        .map(|p| gap(through[0].point, p.point))
                        .try_fold(0.0, |size: f64, gap| Some(size.max(gap?))),
                    SketchEntity::Projected { .. }
                    | SketchEntity::Curve(_)
                    | SketchEntity::Text(_) => None,
                };
                size.is_some_and(|size| size < COLLAPSE_TOLERANCE)
            })
            .map(|(id, _)| Collapse::Curve(*id));
        let regions = self
            .line_loops()
            .into_iter()
            .filter(|lines| self.flat(lines))
            .map(Collapse::Region);
        curves.chain(regions).chain(self.folded()).collect()
    }

    /// The curves a fillet trims whose new end no longer lies between their other end and the sharp corner.
    fn folded(&self) -> impl Iterator<Item = Collapse> + '_ {
        self.fillets.iter().flat_map(move |(fillet, f)| {
            f.corners.iter().flat_map(move |corner| {
                corner.sides.iter().filter_map(move |side| {
                    let position = |id| self.point_position(id);
                    let t = match self.entity(side.curve)? {
                        SketchEntity::Line { start, end } => {
                            let far = if start == side.end { end } else { start };
                            let (from, to, sharp) =
                                (position(far)?, position(side.end)?, position(corner.sharp)?);
                            let span = (sharp.x - from.x, sharp.y - from.y);
                            let length = math::mul_add(span.0, span.0, span.1 * span.1);
                            if length < COLLAPSE_TOLERANCE * COLLAPSE_TOLERANCE {
                                return None;
                            }
                            math::mul_add(to.x - from.x, span.0, (to.y - from.y) * span.1) / length
                        }
                        SketchEntity::Arc { center, start, end } => {
                            let c = position(center)?;
                            let angle = |id| {
                                position(id).map(|p: Point2D| math::atan2(p.y - c.y, p.x - c.x))
                            };
                            let far_is_start = end == side.end;
                            let far = if far_is_start { start } else { end };
                            let (from, to, sharp) =
                                (angle(far)?, angle(side.end)?, angle(corner.sharp)?);
                            // The kept arc runs from its far end toward the sharp, counterclockwise from its start.
                            let sweep = |a: f64, b: f64| {
                                if far_is_start { b - a } else { a - b }.rem_euclid(TAU)
                            };
                            let span = sweep(from, sharp);
                            if span < COLLAPSE_TOLERANCE {
                                return None;
                            }
                            sweep(from, to) / span
                        }
                        SketchEntity::Circle { .. }
                        | SketchEntity::Spline { .. }
                        | SketchEntity::Curve(_)
                        | SketchEntity::Text(_)
                        | SketchEntity::Ellipse { .. }
                        | SketchEntity::EllipticalArc { .. }
                        | SketchEntity::Projected { .. } => {
                            return None;
                        }
                    };
                    (t <= COLLAPSE_TOLERANCE || t >= 1.0 - COLLAPSE_TOLERANCE).then_some(
                        Collapse::Folded {
                            curve: side.curve,
                            fillet: *fillet,
                        },
                    )
                })
            })
        })
    }

    /// The first collapse of `self` that `before` does not have.
    #[must_use]
    pub fn new_collapse(&self, before: &Self) -> Option<Collapse> {
        let had = before.collapses();
        self.collapses().into_iter().find(|c| !had.contains(c))
    }

    /// Whether the solved `radii` leave a circle the sketch draws too small to draw. Circles touching from outside solve with a negative radius too.
    ///
    /// Copies of an offset have a warning of their own.
    pub(crate) fn loses_circle(&self, radii: impl IntoIterator<Item = (Uuid, f64)>) -> bool {
        radii.into_iter().any(|(id, radius)| {
            radius <= POINT_TOLERANCE
                && matches!(self.entity(id), Some(SketchEntity::Circle { radius, .. }) if radius > POINT_TOLERANCE)
                && self.pattern_copy(id).is_none()
        })
    }

    /// The drawn lines joined end to end into closed loops without a branch, with no other curve on their ends.
    fn line_loops(&self) -> Vec<Vec<Uuid>> {
        let mut joint: HashMap<Uuid, Uuid> = HashMap::new();
        let root = |joint: &HashMap<Uuid, Uuid>, mut id: Uuid| {
            while let Some(next) = joint.get(&id).filter(|next| **next != id) {
                id = *next;
            }
            id
        };
        for (_, constraint) in &self.constraints {
            if let SketchConstraint::Coincident { a, b } = *constraint {
                let (a, b) = (root(&joint, a), root(&joint, b));
                joint.insert(a, b);
            }
        }
        let drawn: Vec<(Uuid, &SketchEntity)> = self
            .entities
            .iter()
            .filter(|(id, _)| !self.construction.contains(id))
            .map(|(id, entity)| (*id, entity))
            .collect();
        let mut degree: HashMap<Uuid, usize> = HashMap::new();
        for (id, _) in &drawn {
            if let Some(ends) = self.end_points(*id) {
                for point in ends {
                    *degree.entry(root(&joint, point)).or_default() += 1;
                }
            }
        }
        let lines: Vec<(Uuid, [Uuid; 2])> = drawn
            .iter()
            .filter_map(|(id, entity)| match **entity {
                SketchEntity::Line { start, end } => {
                    Some((*id, [root(&joint, start), root(&joint, end)]))
                }
                _ => None,
            })
            .filter(|(_, ends)| ends.iter().all(|end| degree.get(end) == Some(&2)))
            .collect();
        let mut loops = vec![];
        let mut used = vec![false; lines.len()];
        for first in 0..lines.len() {
            if used[first] {
                continue;
            }
            let [start, mut at] = lines[first].1;
            let mut chain = vec![first];
            used[first] = true;
            while at != start {
                let Some(next) = (0..lines.len()).find(|i| !used[*i] && lines[*i].1.contains(&at))
                else {
                    break;
                };
                used[next] = true;
                chain.push(next);
                at = if lines[next].1[0] == at {
                    lines[next].1[1]
                } else {
                    lines[next].1[0]
                };
            }
            if at == start && chain.len() >= 3 {
                let mut ids: Vec<Uuid> = chain.iter().map(|i| lines[*i].0).collect();
                ids.sort_by_key(|id| self.entities.iter().position(|(e, _)| e == id));
                loops.push(ids);
            }
        }
        loops
    }

    /// Whether the ends of `lines` all lie on one straight line.
    fn flat(&self, lines: &[Uuid]) -> bool {
        let points: Vec<Point2D> = lines
            .iter()
            .filter_map(|id| self.entity(*id))
            .flat_map(|entity| entity.points())
            .filter_map(|point| self.point_position(point))
            .collect();
        let Some(&first) = points.first() else {
            return false;
        };
        let Some(&far) = points
            .iter()
            .max_by(|a, b| first.distance(**a).total_cmp(&first.distance(**b)))
        else {
            return false;
        };
        let length = first.distance(far);
        if length < COLLAPSE_TOLERANCE {
            return true;
        }
        let (dx, dy) = ((far.x - first.x) / length, (far.y - first.y) / length);
        points.iter().all(|p| {
            math::mul_add(dx, p.y - first.y, -(dy * (p.x - first.x))).abs() < COLLAPSE_TOLERANCE
        })
    }
}

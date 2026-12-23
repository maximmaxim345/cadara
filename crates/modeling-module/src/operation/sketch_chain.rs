//! Tangent chains and paths: drawn curves joined end to end.

use super::sketch::{Point2D, Sketch, SketchConstraint, SketchEntity};
use super::sketch_polygon::PolygonPart;
use crate::free_curve::Chain;
use crate::oval::OvalPart;
use crate::step_error::PathError;
use sketch_solver::math;
use std::collections::VecDeque;
use uuid::Uuid;

/// Farthest apart two curve ends may lie and still join.
const JOIN_DISTANCE: f64 = 1e-6;
/// Least cosine between two curve directions that meet without a corner.
const TANGENT_COS: f64 = 1.0 - 1e-6;

/// A curve end: where it lies and the unit direction pointing out of the curve there.
type End = (Point2D, (f64, f64));

impl Sketch {
    /// `entity` and the drawn lines, arcs and splines joined to it end to end tangentially, in order
    /// along the chain. A chain stops at a corner, at an end shared by more than one other
    /// tangent curve, and where it closes.
    #[must_use]
    pub fn tangent_chain(&self, entity: Uuid) -> Vec<Uuid> {
        self.chain(entity, true)
    }

    /// `entity` and the drawn lines, arcs and splines joined to it end to end, corners included, in
    /// order along the chain. A chain stops at an end shared by more than one other curve
    /// and where it closes. A chain from a polygon's side runs along that polygon's sides only.
    #[must_use]
    pub fn connected_chain(&self, entity: Uuid) -> Vec<Uuid> {
        self.chain(entity, false)
    }

    fn chain(&self, entity: Uuid, tangent: bool) -> Vec<Uuid> {
        let Some(own) = self.curve_ends(entity) else {
            return vec![entity];
        };
        let sides = self
            .polygon_of(entity)
            .filter(|(_, part)| !tangent && matches!(part, PolygonPart::Side(_)))
            .map(|(polygon, _)| self.polygon_curves(polygon));
        let ends: Vec<(Uuid, [End; 2])> = self
            .entities
            .iter()
            .filter(|(id, _)| *id != entity && !self.construction.contains(id))
            .filter(|(id, _)| sides.as_ref().is_none_or(|sides| sides.contains(id)))
            .filter_map(|(id, _)| Some((*id, self.curve_ends(*id)?)))
            .collect();
        let mut chain = VecDeque::from([entity]);
        for forward in [true, false] {
            let mut end = own[usize::from(forward)];
            loop {
                let next: Vec<(Uuid, End)> = ends
                    .iter()
                    .filter(|(id, _)| !chain.contains(id))
                    .flat_map(|(id, [start, finish])| {
                        [(*start, *finish), (*finish, *start)]
                            .into_iter()
                            .filter(|(near, _)| {
                                if tangent {
                                    continues(end, *near)
                                } else {
                                    end.0.distance(near.0) <= JOIN_DISTANCE
                                }
                            })
                            .map(|(_, far)| (*id, far))
                    })
                    .collect();
                let [(id, far)] = next[..] else {
                    break;
                };
                if forward {
                    chain.push_back(id);
                } else {
                    chain.push_front(id);
                }
                end = far;
            }
        }
        chain.into()
    }

    /// Whether another drawn curve meets a free end of `chain` at a corner.
    #[must_use]
    pub fn stops_at_corner(&self, chain: &[Uuid]) -> bool {
        let own: Vec<End> = chain
            .iter()
            .filter_map(|id| self.curve_ends(*id))
            .flatten()
            .collect();
        let others: Vec<End> = self
            .entities
            .iter()
            .filter(|(id, _)| !chain.contains(id) && !self.construction.contains(id))
            .filter_map(|(id, _)| self.curve_ends(*id))
            .flatten()
            .collect();
        let joins = |a: &End, b: &End| a.0.distance(b.0) <= JOIN_DISTANCE;
        own.iter()
            .filter(|end| own.iter().filter(|e| joins(end, e)).count() == 1)
            .any(|end| {
                others
                    .iter()
                    .any(|next| joins(end, next) && !continues(*end, *next))
            })
    }

    /// `curves` ordered end to end into one open or closed path without a corner.
    ///
    /// # Errors
    ///
    /// [`PathError::Gap`] when the curves leave a gap, branch, or hold a circle beside other
    /// curves, [`PathError::Corner`] when two of them meet at a corner.
    pub fn joined_path(&self, curves: &[Uuid]) -> Result<Vec<Uuid>, PathError> {
        if curves.len() < 2 {
            return Ok(curves.to_vec());
        }
        let ends: Vec<(Uuid, [End; 2])> = curves
            .iter()
            .map(|id| Some((*id, self.curve_ends(*id)?)))
            .collect::<Option<_>>()
            .ok_or(PathError::Gap)?;
        let meets = |a: End, b: End| a.0.distance(b.0) <= JOIN_DISTANCE;
        let meeting = |p: End| {
            ends.iter()
                .flat_map(|(_, e)| e)
                .filter(|q| meets(p, **q))
                .count()
        };
        if ends.iter().flat_map(|(_, e)| e).any(|p| meeting(*p) > 2) {
            return Err(PathError::Gap);
        }
        let (first, start, mut at) = ends
            .iter()
            .find_map(|(id, [a, b])| match (meeting(*a), meeting(*b)) {
                (1, _) => Some((*id, None, *b)),
                (_, 1) => Some((*id, None, *a)),
                _ => None,
            })
            .unwrap_or((ends[0].0, Some(ends[0].1[0]), ends[0].1[1]));
        let mut path = vec![first];
        while let Some((id, near, far)) = ends.iter().find_map(|(id, [a, b])| {
            if path.contains(id) {
                None
            } else if meets(*a, at) {
                Some((*id, *a, *b))
            } else if meets(*b, at) {
                Some((*id, *b, *a))
            } else {
                None
            }
        }) {
            if !continues(at, near) {
                return Err(PathError::Corner);
            }
            path.push(id);
            at = far;
        }
        if path.len() < ends.len() {
            return Err(PathError::Gap);
        }
        match start {
            Some(start) if !continues(at, start) => Err(PathError::Corner),
            _ => Ok(path),
        }
    }

    /// The points an open curve starts and ends at, `None` for closed curves and projections the walk has yet to resolve.
    #[must_use]
    pub fn end_points(&self, id: Uuid) -> Option<[Uuid; 2]> {
        match self.entity(id)? {
            SketchEntity::Line { start, end }
            | SketchEntity::Arc { start, end, .. }
            | SketchEntity::EllipticalArc { start, end, .. } => Some([start, end]),
            SketchEntity::Spline { through, closed } => {
                let [first, .., last] = through.as_slice() else {
                    return None;
                };
                (!closed).then_some([first.point, last.point])
            }
            SketchEntity::Curve(curve) => curve.ends,
            SketchEntity::Circle { .. }
            | SketchEntity::Ellipse { .. }
            | SketchEntity::Text(_)
            | SketchEntity::Projected { .. } => None,
        }
    }

    /// The end points of an open curve, each with the direction pointing out of the curve there.
    pub(super) fn open_ends(&self, id: Uuid) -> Option<[(Uuid, (f64, f64)); 2]> {
        let ([start, end], [(_, first), (_, last)]) = (self.end_points(id)?, self.curve_ends(id)?);
        Some([(start, first), (end, last)])
    }

    /// Whether `a` and `b` are one point, or made coincident, also through others.
    #[must_use]
    pub fn joined_points(&self, a: Uuid, b: Uuid) -> bool {
        let mut reached = vec![a];
        let mut next = 0;
        while let Some(&at) = reached.get(next) {
            if at == b {
                return true;
            }
            next += 1;
            for (_, constraint) in &self.constraints {
                if let SketchConstraint::Coincident { a, b } = *constraint {
                    for (from, to) in [(a, b), (b, a)] {
                        if from == at && !reached.contains(&to) {
                            reached.push(to);
                        }
                    }
                }
            }
        }
        false
    }

    /// The start and end of an open curve, `None` for other entities.
    fn curve_ends(&self, id: Uuid) -> Option<[End; 2]> {
        let pos = |id: Uuid| self.point_position(id);
        let unit = |x: f64, y: f64| {
            let length = math::hypot(x, y);
            (length > 1e-12).then(|| (x / length, y / length))
        };
        match self.entity(id)? {
            SketchEntity::Line { start, end } => {
                let (a, b) = (pos(start)?, pos(end)?);
                let (dx, dy) = unit(b.x - a.x, b.y - a.y)?;
                Some([(a, (-dx, -dy)), (b, (dx, dy))])
            }
            SketchEntity::Arc { center, start, end } => {
                let (c, s, e) = (pos(center)?, pos(start)?, pos(end)?);
                // Counterclockwise travel turns the radius a quarter turn left.
                let (sx, sy) = unit(s.x - c.x, s.y - c.y)?;
                let (ex, ey) = unit(e.x - c.x, e.y - c.y)?;
                Some([(s, (sy, -sx)), (e, (-ey, ex))])
            }
            entity @ (SketchEntity::Spline { .. } | SketchEntity::Curve(_)) => {
                let chain = Chain::of(self, &entity).filter(|chain| !chain.is_closed())?;
                let (from, to) = (chain.direction(0.0), chain.direction(chain.end()));
                let (sx, sy) = unit(from.x, from.y)?;
                Some([
                    (chain.at(0.0), (-sx, -sy)),
                    (chain.at(chain.end()), unit(to.x, to.y)?),
                ])
            }
            entity @ SketchEntity::EllipticalArc { .. } => {
                let part = OvalPart::of(self, &entity)?;
                let way = |param: f64| {
                    let d = part.oval.direction(part.start + param);
                    unit(d.x, d.y)
                };
                let (sx, sy) = way(0.0)?;
                Some([
                    (part.at(0.0), (-sx, -sy)),
                    (part.at(part.sweep), way(part.sweep)?),
                ])
            }
            SketchEntity::Circle { .. }
            | SketchEntity::Ellipse { .. }
            | SketchEntity::Text(_)
            | SketchEntity::Projected { .. } => None,
        }
    }
}

/// Whether a curve starting at `next` carries on from `end` without a corner.
fn continues(end: End, next: End) -> bool {
    let ((p, (ax, ay)), (q, (bx, by))) = (end, next);
    p.distance(q) <= JOIN_DISTANCE && -math::mul_add(ax, bx, ay * by) >= TANGENT_COS
}

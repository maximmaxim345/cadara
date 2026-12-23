//! Tangent chains and paths: drawn curves joined end to end.

use super::sketch::{Point2D, Sketch, SketchEntity};
use super::sketch_polygon::PolygonPart;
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
    /// `entity` and the drawn lines and arcs joined to it end to end tangentially, in order
    /// along the chain. A chain stops at a corner, at an end shared by more than one other
    /// tangent curve, and where it closes.
    #[must_use]
    pub fn tangent_chain(&self, entity: Uuid) -> Vec<Uuid> {
        self.chain(entity, true)
    }

    /// `entity` and the drawn lines and arcs joined to it end to end, corners included, in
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

    /// Whether another drawn line or arc meets a free end of `chain` at a corner.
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
        self.join_curves(curves, |a, b| continues(*a, *b))
    }

    /// `curves` ordered end to end into one open or closed path, which may turn at corners.
    ///
    /// # Errors
    ///
    /// [`PathError::Gap`] like [`Self::joined_path`].
    pub fn cornered_path(&self, curves: &[Uuid]) -> Result<Vec<Uuid>, PathError> {
        self.join_curves(curves, |_, _| true)
    }

    fn join_curves(
        &self,
        curves: &[Uuid],
        continues: impl Fn(&End, &End) -> bool,
    ) -> Result<Vec<Uuid>, PathError> {
        if curves.len() < 2 {
            return Ok(curves.to_vec());
        }
        let ends: Vec<(Uuid, [End; 2])> = curves
            .iter()
            .map(|id| Some((*id, self.curve_ends(*id)?)))
            .collect::<Option<_>>()
            .ok_or(PathError::Gap)?;
        let ends_only: Vec<[End; 2]> = ends.iter().map(|(_, ends)| *ends).collect();
        let meets = |a: &End, b: &End| a.0.distance(b.0) <= JOIN_DISTANCE;
        match join(&ends_only, meets, continues) {
            Ok(order) => Ok(order.into_iter().map(|i| ends[i].0).collect()),
            Err(JoinError::Gap) => Err(PathError::Gap),
            Err(JoinError::Corner) => Err(PathError::Corner),
        }
    }

    /// The start and end of a line or arc, `None` for other entities.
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
            SketchEntity::Circle { .. } | SketchEntity::Projected { .. } => None,
        }
    }
}

/// Why curves form no path without a corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinError {
    /// The curves leave a gap or branch.
    Gap,
    /// Two of them meet at a corner.
    Corner,
}

/// The places of `curves`, each given by its two ends, in the order they join end to end into one open or closed path.
pub fn join<E>(
    curves: &[[E; 2]],
    meets: impl Fn(&E, &E) -> bool,
    continues: impl Fn(&E, &E) -> bool,
) -> Result<Vec<usize>, JoinError> {
    if curves.len() < 2 {
        return Ok((0..curves.len()).collect());
    }
    let meeting = |p: &E| curves.iter().flatten().filter(|q| meets(p, q)).count();
    if curves.iter().flatten().any(|p| meeting(p) > 2) {
        return Err(JoinError::Gap);
    }
    let (first, start, mut at) = curves
        .iter()
        .enumerate()
        .find_map(|(i, [a, b])| match (meeting(a), meeting(b)) {
            (1, _) => Some((i, None, b)),
            (_, 1) => Some((i, None, a)),
            _ => None,
        })
        .unwrap_or((0, Some(&curves[0][0]), &curves[0][1]));
    let mut path = vec![first];
    while let Some((i, near, far)) = curves.iter().enumerate().find_map(|(i, [a, b])| {
        if path.contains(&i) {
            None
        } else if meets(a, at) {
            Some((i, a, b))
        } else if meets(b, at) {
            Some((i, b, a))
        } else {
            None
        }
    }) {
        if !continues(at, near) {
            return Err(JoinError::Corner);
        }
        path.push(i);
        at = far;
    }
    if path.len() < curves.len() {
        return Err(JoinError::Gap);
    }
    match start {
        Some(start) if !continues(at, start) => Err(JoinError::Corner),
        _ => Ok(path),
    }
}

/// Whether a curve starting at `next` carries on from `end` without a corner.
fn continues(end: End, next: End) -> bool {
    let ((p, (ax, ay)), (q, (bx, by))) = (end, next);
    p.distance(q) <= JOIN_DISTANCE && -math::mul_add(ax, bx, ay * by) >= TANGENT_COS
}

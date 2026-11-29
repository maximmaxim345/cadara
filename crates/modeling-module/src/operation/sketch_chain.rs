//! Tangent chains: drawn curves joined end to end without a corner.

use super::sketch::{Point2D, Sketch, SketchEntity};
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
        let Some(own) = self.curve_ends(entity) else {
            return vec![entity];
        };
        let ends: Vec<(Uuid, [End; 2])> = self
            .entities
            .iter()
            .filter(|(id, _)| *id != entity && !self.construction.contains(id))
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
                            .filter(|(near, _)| continues(end, *near))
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

    /// The start and end of a line or arc, `None` for other entities.
    fn curve_ends(&self, id: Uuid) -> Option<[End; 2]> {
        let pos = |id: Uuid| self.point_position(id);
        let unit = |x: f64, y: f64| {
            let length = x.hypot(y);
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

/// Whether a curve starting at `next` carries on from `end` without a corner.
fn continues(end: End, next: End) -> bool {
    let ((p, (ax, ay)), (q, (bx, by))) = (end, next);
    p.distance(q) <= JOIN_DISTANCE && -ax.mul_add(bx, ay * by) >= TANGENT_COS
}

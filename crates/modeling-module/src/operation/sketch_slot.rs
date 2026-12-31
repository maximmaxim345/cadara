//! Slots drawn around the line between two placed centers. Their points, walls, caps and constraints
//! remain ordinary editable sketch geometry.

use super::sketch::{
    Point2D, SketchChange as Change, SketchConstraint as Constraint, SketchEntity as Entity,
    SketchPoint,
};
use sketch_solver::math;
use uuid::Uuid;

/// The outline of a slot, both walls sharing their ends with the caps. The solver can then hold
/// tangency at each actual contact instead of along an extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// The ends of the wall left of the way from the first center to the second, then those of the
    /// other wall on the way back.
    pub corners: [Uuid; 4],
    pub walls: [Uuid; 2],
    /// The arcs around the first and the second center.
    pub caps: [Uuid; 2],
}

impl Slot {
    /// Draws the outline `radius` away from two centers the caller placed, the second one lying in the
    /// unit direction `along` from the first. Supply fresh ids in creation order.
    pub fn around(
        [(first, start), (second, end)]: [(Uuid, Point2D); 2],
        (dx, dy): (f64, f64),
        radius: f64,
        changes: &mut Vec<Change>,
        mut next: impl FnMut() -> Uuid,
    ) -> Self {
        let beside = |center: Point2D, radius: f64| {
            Point2D::new(
                math::mul_add(-dy, radius, center.x),
                math::mul_add(dx, radius, center.y),
            )
        };
        let corners = [
            beside(start, radius),
            beside(end, radius),
            beside(end, -radius),
            beside(start, -radius),
        ]
        .map(|pos| {
            let id = next();
            let point = SketchPoint { pos, fixed: false };
            changes.push(Change::AddPoint { id, point });
            id
        });
        let [a, b, c, d] = corners;
        let mut add = |entity| {
            let id = next();
            changes.push(Change::AddEntity { id, entity });
            id
        };
        let walls = [(a, b), (c, d)].map(|(start, end)| add(Entity::Line { start, end }));
        let caps = [(first, a, d), (second, c, b)]
            .map(|(center, start, end)| add(Entity::Arc { center, start, end }));
        let tangents = walls.into_iter().flat_map(|a| {
            caps.map(|b| Constraint::Tangent {
                a,
                b,
                internal: false,
            })
        });
        let [a, b] = caps;
        for constraint in tangents.chain([Constraint::EqualRadius { a, b }]) {
            let id = next();
            changes.push(Change::AddConstraint { id, constraint });
        }
        Self {
            corners,
            walls,
            caps,
        }
    }
}

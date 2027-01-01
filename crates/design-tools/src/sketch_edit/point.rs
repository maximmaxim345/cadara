//! Move points without breaking constraints, and release a named geometry's own Fix.
use super::{
    id, input, problem, reserved, unique, wire, Change, Constraint, Editor, Error, Point2D, Target,
};
use modeling_module::operation::{
    sketch_commit::followed_changes,
    sketch_polygon::PolygonPart,
    sketch_solve::{move_to, solve_drag},
};
use texts::untranslated;
use uuid::Uuid;

pub(super) fn check_target(pos: Point2D, target: Point2D) -> Result<(), Error> {
    if pos.distance(target) <= 1e-7 {
        Ok(())
    } else {
        Err(problem(untranslated(
            "The point cannot reach this position with its current constraints.",
        )))
    }
}

fn follows() -> Error {
    input(untranslated("The point follows a polygon, a pattern, a text, a projection or a Fix, so it has no position of its own. Move what it follows, or remove the Fix."))
}

fn held() -> Error {
    problem(untranslated("The constraints of the sketch keep the point from getting there. Change a dimension, or remove the constraint that holds it."))
}

impl Editor<'_> {
    /// A polygon's own center drives its placement. Its other points
    /// must keep following the polygon rather than moving independently.
    pub(super) fn coordinate_point(&self, point: Uuid) -> Result<Point2D, Error> {
        if let Some((id, PolygonPart::Center)) = self.stored.polygon_of(point) {
            if self.shown.polygon_of(point) != Some((id, PolygonPart::Center))
                || self.stored.pattern_copy(point).is_some()
                || self.stored.fillet_owning(point).is_some()
            {
                return Err(follows());
            }
            return self.editable_point(point);
        }
        self.movable_point(point)
    }

    fn movable_point(&self, point: Uuid) -> Result<Point2D, Error> {
        if self.stored.shape_owning(point).is_some() {
            return Err(follows());
        }
        self.editable_point(point)
    }

    fn editable_point(&self, point: Uuid) -> Result<Point2D, Error> {
        unique(&self.stored.points, point)?;
        if reserved(point)
            || self.stored.is_projected_point(point)
            || self.stored.holds_still(point)
            || self.shown.holds_still(point)
        {
            return Err(follows());
        }
        Ok(unique(&self.shown.points, point)?.pos)
    }

    pub(super) fn move_point(
        &self,
        point: &Target,
        [x, y]: [f64; 2],
    ) -> Result<(Uuid, Vec<Change>), Error> {
        let point = id(point)?;
        let target = Point2D::new(x, y);
        if self.movable_point(point)?.distance(target) <= 1e-9 {
            return Err(Error::Unchanged(untranslated(
                "The point already lies there.",
            )));
        }
        let drag = solve_drag(self.shown, point, target, &[], &[]).ok_or_else(held)?;
        if !drag.stuck.is_empty() {
            return Err(held());
        }
        check_target(*unique(&drag.positions, point)?, target)?;
        let mut moved = self.shown.clone();
        move_to(&mut moved, &drag.positions, &drag.radii);
        let changes = followed_changes(self.shown, &moved);
        if !changes
            .iter()
            .any(|c| matches!(c, Change::MovePoint { id, .. } if *id == point))
        {
            return Err(held());
        }
        for change in &changes {
            match change {
                Change::MovePoint { pos, .. }
                    if wire::coordinate(pos.x) && wire::coordinate(pos.y) => {}
                Change::SetCircleRadius { radius, .. } if wire::length(*radius) => {}
                _ => return Err(Error::Invalid),
            }
        }
        Ok((point, changes))
    }

    pub(super) fn release_fix(&self, geometry: &Target) -> Result<(Uuid, Vec<Change>), Error> {
        let geometry = id(geometry)?;
        let s = self.stored;
        if reserved(geometry)
            || s.is_projected(geometry)
            || s.is_projected_point(geometry)
            || s.shape_owning(geometry).is_some()
        {
            return Err(follows());
        }
        if s.points.iter().any(|(i, _)| *i == geometry) {
            unique(&s.points, geometry)?;
            if s.entity(geometry).is_some() {
                return Err(Error::Invalid);
            }
        } else {
            unique(&s.entities, geometry)?;
        }

        // Include anchors as the same point-named Fix the editor presents.
        let visible = s.with_anchors_as_fixes();
        let mut fixes = visible
            .constraints
            .iter()
            .filter(|(_, c)| matches!(c, Constraint::Fix { geometry: held } if *held == geometry));
        let (fix, constraint) = fixes
            .next()
            .ok_or(Error::Unchanged(untranslated("This geometry has no Fix.")))?;
        if fixes.next().is_some() || s.fillet_owning(*fix).is_some() {
            return Err(Error::Invalid);
        }
        unique(&visible.constraints, *fix)?;
        if self.shown.equivalent(constraint) != Some(*fix)
            || self.shown.is_anchored(geometry) != s.is_anchored(geometry)
        {
            return Err(Error::Stale);
        }
        Ok((geometry, vec![s.constraint_removal(*fix)]))
    }
}

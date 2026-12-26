//! A curve drag: a line or spline moved whole or a circle, arc or ellipse resized by its outline, and the automatic constraints it breaks.

use modeling_module::operation::sketch::{
    projected_point_ids, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_solve::{detached, rim_turned, DragSolve, DragSolver, Turn};
use modeling_module::operation::Operation;
use modeling_module::oval::{Oval, OvalPart};
use uuid::Uuid;

use super::inference::{hold_px, rests_on};
use super::point_drag::{judged_frozen, moved_apart, BREAK_CANDIDATES, TETHER_PX};
use super::sketch_mode::{drag_release_changes, Cursor};

/// A live drag of one sketch curve by the Select tool. It snaps nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct CurveDrag {
    pub curve: Uuid,
    /// Where the press grabbed the curve.
    grab: Point2D,
    /// The point a rim drag pulls, added on the rim where the press grabbed it.
    rim: Option<Rim>,
    /// The end of the axis of an ellipse a drag pulls, and the way it goes for the cursor: 1 grabbed on its side, -1 across from it.
    axis: Option<(Uuid, f64)>,
    /// Stored automatic constraints the drag broke.
    pub broken: Vec<Uuid>,
    /// Leaves behind what snapped onto the curve and what it snapped onto, as while the command key is held.
    pub free: bool,
    /// The cursor on the sketch plane.
    pub cursor: Point2D,
    px_per_world: f64,
    /// Logical pixels from the pulled point farthest from where the cursor pulls it.
    pub gap_px: f64,
    /// The automatic constraint that holds the curve back from the cursor.
    pub holding: Option<SketchConstraint>,
    /// Each pulled point and where the cursor pulls it.
    pub pulls: Vec<(Uuid, Point2D)>,
    /// Where a rim drag leads the center and the arc ends while the constraints leave them free.
    guides: Vec<(Uuid, Point2D)>,
    /// Where a rim drag leads the center and the arc ends while the constraints hold the radius: moved by the cursor's travel.
    moves: Vec<(Uuid, Point2D)>,
    holder: Option<Holder>,
    /// The rim attachments a rim drag turns around, found on its first move.
    turn: Option<Turn>,
    solver: DragSolver,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rim {
    point: Uuid,
    on: Uuid,
    at: Point2D,
}

/// What holds the curve back, found with `broken` constraints broken at a gap of `gap` sketch units.
#[derive(Debug, Clone, PartialEq)]
struct Holder {
    broken: usize,
    free: bool,
    found: Option<(Uuid, SketchConstraint)>,
    gap: f64,
}

/// The point of the circle around `center` nearest `toward`.
fn rim_at(center: Point2D, radius: f64, toward: Point2D) -> Point2D {
    let distance = center.distance(toward);
    if distance < 1e-12 {
        return Point2D::new(center.x + radius, center.y);
    }
    let scale = radius / distance;
    Point2D::new(
        (toward.x - center.x).mul_add(scale, center.x),
        (toward.y - center.y).mul_add(scale, center.y),
    )
}

impl CurveDrag {
    /// A drag of `curve` grabbed at `grab`, of its line for a text, `None` for pattern copies and fixed or projected curves.
    #[must_use]
    pub fn new(sketch: &Sketch, curve: Uuid, grab: Point2D) -> Option<Self> {
        let curve = sketch.text(curve).map_or(curve, |text| text.on);
        if sketch.pattern_copies().iter().any(|(id, _)| *id == curve) {
            return None;
        }
        let (_, entity) = sketch.entities.iter().find(|(id, _)| *id == curve)?;
        if sketch.has_equivalent(&SketchConstraint::Fix { geometry: curve }) {
            return None;
        }
        let free = |point: &Uuid| !sketch.holds_still(*point);
        let mut axis = None;
        let rim = match entity {
            SketchEntity::Line { .. }
            | SketchEntity::Arc { .. }
            | SketchEntity::Ellipse { .. }
            | SketchEntity::EllipticalArc { .. }
            | SketchEntity::Spline { .. }
                if !entity.points().iter().any(free) =>
            {
                return None;
            }
            SketchEntity::Line { .. } | SketchEntity::Spline { .. } => None,
            SketchEntity::Circle { center, radius } => {
                if *center == projected_point_ids(curve)[2] {
                    return None;
                }
                Some(rim_at(sketch.point_position(*center)?, *radius, grab))
            }
            SketchEntity::Arc { center, start, .. } => {
                let center = sketch.point_position(*center)?;
                let radius = sketch.point_position(*start)?.distance(center);
                Some(rim_at(center, radius, grab))
            }
            SketchEntity::Ellipse { major, .. } | SketchEntity::EllipticalArc { major, .. } => {
                let oval = OvalPart::of(sketch, entity)?.oval;
                let angle = oval.nearest(grab);
                let (across, along) = angle.sin_cos();
                // Near the ends of the axis with a point the drag pulls that point, elsewhere it sets how wide it is.
                if free(major) && along.abs() >= across.abs() {
                    axis = Some((*major, 1.0_f64.copysign(along)));
                    None
                } else {
                    Some(oval.at(angle))
                }
            }
            SketchEntity::Projected { .. } | SketchEntity::Curve(_) | SketchEntity::Text(_) => {
                return None
            }
        };
        Some(Self {
            curve,
            grab,
            rim: rim.map(|at| Rim {
                point: Uuid::new_v4(),
                on: Uuid::new_v4(),
                at,
            }),
            axis,
            broken: vec![],
            free: false,
            cursor: grab,
            px_per_world: 1.0,
            gap_px: 0.0,
            holding: None,
            pulls: vec![],
            guides: vec![],
            moves: vec![],
            holder: None,
            turn: None,
            solver: DragSolver::default(),
        })
    }

    /// Whether the drag changes the size of its curve instead of moving it.
    const fn resizes(&self) -> bool {
        self.rim.is_some() || self.axis.is_some()
    }

    /// The stored points of the curve.
    fn points(&self, sketch: &Sketch) -> Vec<Uuid> {
        sketch
            .entity(self.curve)
            .map_or_default(|entity| entity.points())
    }

    /// `sketch` with the rim point on the curve.
    fn rigged(&self, sketch: &Sketch) -> Sketch {
        let mut rigged = sketch.clone();
        if let Some(rim) = self.rim {
            rigged.points.push((
                rim.point,
                SketchPoint {
                    pos: rim.at,
                    fixed: false,
                },
            ));
            rigged.constraints.push((
                rim.on,
                SketchConstraint::PointOnEntity {
                    point: rim.point,
                    entity: self.curve,
                },
            ));
        }
        rigged
    }

    fn unbroken(&self, sketch: &Sketch) -> Sketch {
        let mut base = sketch.clone();
        for id in &self.broken {
            base.apply_change(SketchChange::DeleteConstraint { id: *id });
        }
        base
    }

    /// `sketch` without the constraints this drag broke, its turned attachments turned, and while free without the ones it lets go of.
    fn base(&self, sketch: &Sketch) -> Sketch {
        let mut base = self.unbroken(sketch);
        for (id, on) in self.turn.iter().flat_map(|turn| &turn.snapped) {
            base.apply_change(SketchChange::SetAutomatic {
                id: *id,
                snapped: Some(*on),
            });
        }
        if self.free {
            for id in self.detached(&base) {
                base.apply_change(SketchChange::DeleteConstraint { id });
            }
        }
        base
    }

    fn detached(&self, sketch: &Sketch) -> Vec<Uuid> {
        let mut ids: Vec<Uuid> = self
            .points(sketch)
            .into_iter()
            .flat_map(|point| detached(sketch, point))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// The center of the ellipse `curve` where it is, and its other points on the ellipse through `target`.
    fn oval_guides(
        &self,
        sketch: &Sketch,
        curve: &SketchEntity,
        target: Point2D,
    ) -> Vec<(Uuid, Point2D)> {
        let (Some(entity), Some(part)) = (curve.oval(), OvalPart::of(sketch, curve)) else {
            return vec![];
        };
        let old = part.oval;
        let major = old.at(0.0);
        let resized = if self.axis.is_some() {
            Oval::new(old.center, target, entity.minor)
        } else {
            let radii = old.radii();
            let along = |axis: Point2D| {
                (target.x - old.center.x).mul_add(axis.x, (target.y - old.center.y) * axis.y)
            };
            let x = along(old.first) / (radii[0] * radii[0]);
            let rest = x.mul_add(-x, 1.0);
            // Past the end of the axis no width reaches the cursor.
            let minor = if rest > 0.05 {
                along(old.second).abs() / radii[1] / rest.sqrt()
            } else {
                entity.minor
            };
            Oval::new(old.center, major, minor)
        };
        let Some(new) = resized else {
            return vec![];
        };
        [(entity.center, new.center), (entity.major, new.at(0.0))]
            .into_iter()
            .chain(
                entity
                    .ends
                    .into_iter()
                    .flatten()
                    .filter_map(|end| Some((end, new.at(old.toward(sketch.point_position(end)?))))),
            )
            .collect()
    }

    /// The center of a rim drag where it is and the arc ends scaled from it to the pulled radius.
    fn guides(&self, sketch: &Sketch) -> Vec<(Uuid, Point2D)> {
        let Some(&(_, target)) = self.pulls.first().filter(|_| self.resizes()) else {
            return vec![];
        };
        let (center, ends) = match sketch.entity(self.curve) {
            Some(SketchEntity::Circle { center, .. }) => (center, vec![]),
            Some(SketchEntity::Arc { center, start, end }) => (center, vec![start, end]),
            Some(curve) => return self.oval_guides(sketch, &curve, target),
            None => return vec![],
        };
        let Some(at) = sketch.point_position(center) else {
            return vec![];
        };
        let radius = target.distance(at);
        std::iter::once((center, at))
            .chain(
                ends.into_iter()
                    .filter_map(|end| Some((end, rim_at(at, radius, sketch.point_position(end)?)))),
            )
            .collect()
    }

    /// Resizes the curve toward the pulls, else moves it when that gets closer.
    fn solve_on(&self, base: &Sketch, frozen: &[Uuid]) -> Option<DragSolve> {
        let resized = self
            .solver
            .solve_curve_drag(base, &self.pulls, &self.guides, frozen);
        if self.moves.is_empty() || resized.as_ref().is_some_and(|s| s.gap <= 1e-9) {
            return resized;
        }
        let moved = self
            .solver
            .solve_curve_drag(base, &self.pulls, &self.moves, frozen);
        match (resized, moved) {
            (Some(resized), Some(moved)) if moved.gap < resized.gap => Some(moved),
            (resized, moved) => resized.or(moved),
        }
    }

    /// The solve judging breaks: each pulled end judged like a dragged point, with the far ends of its automatically directed lines still.
    fn judged(&self, base: &Sketch) -> Option<DragSolve> {
        let mut own = self.points(base);
        own.extend(self.rim.map(|rim| rim.point));
        let frozen: Vec<Uuid> = self
            .pulls
            .iter()
            .flat_map(|(point, _)| judged_frozen(base, *point, &[]))
            .filter(|id| !own.contains(id))
            .collect();
        self.solve_on(base, &frozen)
    }

    /// Breaks and solves toward the cursor, `None` keeping the last preview.
    pub fn update(&mut self, sketch: &Sketch, cursor: Cursor) -> Option<DragSolve> {
        self.cursor = cursor.pos;
        self.px_per_world = cursor.px_per_world;
        let rigged = self.rigged(sketch);
        if self.turn.is_none() {
            self.turn = Some(if self.resizes() {
                rim_turned(&self.unbroken(sketch), self.curve)
            } else {
                Turn::default()
            });
        }
        let (dx, dy) = (cursor.pos.x - self.grab.x, cursor.pos.y - self.grab.y);
        let pulled = match (self.rim, self.axis) {
            (Some(rim), _) => vec![rim.point],
            (None, Some((major, _))) => vec![major],
            (None, None) => self.points(sketch),
        };
        let way = self.axis.map_or(1.0, |(_, way)| way);
        self.pulls = pulled
            .into_iter()
            .filter(|point| !rigged.holds_still(*point))
            .filter_map(|point| {
                let at = rigged.point_position(point)?;
                Some((
                    point,
                    Point2D::new(way.mul_add(dx, at.x), way.mul_add(dy, at.y)),
                ))
            })
            .collect();
        self.guides = self.guides(sketch);
        self.moves = if self.resizes() {
            self.points(sketch)
                .into_iter()
                .filter_map(|point| {
                    let at = sketch.point_position(point)?;
                    Some((point, Point2D::new(at.x + dx, at.y + dy)))
                })
                .collect()
        } else {
            vec![]
        };
        let px = |solved: &DragSolve| solved.gap * cursor.px_per_world;
        let mut solved = self.judged(&self.base(&rigged))?;
        self.holding = None;
        loop {
            if px(&solved) <= TETHER_PX {
                break;
            }
            let base = self.base(&rigged);
            let fresh = self.holder.as_ref().filter(|h| {
                h.broken == self.broken.len() && h.free == self.free && solved.gap <= 2.0 * h.gap
            });
            let found = if let Some(holder) = fresh {
                holder.found.clone()
            } else {
                let found = self.find_holder(&base, &solved);
                self.holder = Some(Holder {
                    broken: self.broken.len(),
                    free: self.free,
                    found: found.clone(),
                    gap: solved.gap,
                });
                found
            };
            let Some((id, constraint)) = found else {
                break;
            };
            if px(&solved) <= self.hold(&base, &constraint) {
                self.holding = Some(constraint);
                break;
            }
            self.break_stored(&base, id, &constraint);
            solved = self.judged(&self.base(&rigged))?;
        }
        let base = self.base(&rigged);
        // User constraints never break, so without an automatic one holding the curve the far ends follow.
        if self.holding.is_none() && solved.gap > 1e-9 {
            solved = self.solve_on(&base, &[])?;
        }
        self.broken.extend(
            base.constraints
                .iter()
                .map(|(id, _)| *id)
                .filter(|id| solved.stuck.contains(id)),
        );
        self.gap_px = px(&solved);
        Some(solved)
    }

    /// The gap in logical pixels past which the drag breaks the stored automatic `constraint`, judged on the pulled point it holds.
    fn hold(&self, base: &Sketch, constraint: &SketchConstraint) -> f64 {
        let refs = constraint.refs();
        let holds = |point: Uuid| {
            refs.contains(&point)
                || refs
                    .iter()
                    .any(|r| base.entity(*r).is_some_and(|e| e.points().contains(&point)))
        };
        let Some(&(subject, pos)) = self
            .pulls
            .iter()
            .find(|(point, _)| holds(*point))
            .or_else(|| self.pulls.first())
        else {
            return 0.0;
        };
        hold_px(
            base,
            subject,
            constraint,
            Cursor {
                pos,
                px_per_world: self.px_per_world,
            },
        )
    }

    /// Breaks the stored `constraint` and the automatic tangents resting on it.
    fn break_stored(&mut self, base: &Sketch, id: Uuid, constraint: &SketchConstraint) {
        self.broken.push(id);
        let resting: Vec<Uuid> = base
            .constraints
            .iter()
            .filter(|(i, c)| {
                base.is_automatic(*i)
                    && self
                        .pulls
                        .iter()
                        .any(|(point, _)| rests_on(base, *point, c, constraint))
            })
            .map(|(i, _)| *i)
            .collect();
        self.broken.extend(resting);
    }

    /// The automatic constraint holding the curve back most, if removing it or all of them halves the gap.
    fn find_holder(&self, base: &Sketch, solved: &DragSolve) -> Option<(Uuid, SketchConstraint)> {
        let mut own = self.points(base);
        own.push(self.curve);
        own.extend(self.rim.map(|rim| rim.point));
        let using: Vec<Uuid> = base
            .entities
            .iter()
            .filter(|(_, e)| e.points().iter().any(|p| own.contains(p)))
            .map(|(id, _)| *id)
            .collect();
        let ends: Vec<Uuid> = base
            .entities
            .iter()
            .filter(|(id, _)| using.contains(id))
            .flat_map(|(_, e)| e.points())
            .filter(|p| !own.contains(p))
            .collect();
        let on_curve = |c: &SketchConstraint| {
            c.refs()
                .iter()
                .any(|r| own.contains(r) || using.contains(r))
        };
        let automatic: Vec<&(Uuid, SketchConstraint)> = base
            .constraints
            .iter()
            .filter(|(id, _)| base.is_automatic(*id))
            .collect();
        // Then those on the other ends of the lines through its points, which hold it through user constraints on them.
        let candidates: Vec<&(Uuid, SketchConstraint)> = automatic
            .iter()
            .copied()
            .filter(|(_, c)| on_curve(c))
            .chain(
                automatic
                    .iter()
                    .copied()
                    .filter(|(_, c)| !on_curve(c) && c.refs().iter().any(|r| ends.contains(r))),
            )
            .take(BREAK_CANDIDATES)
            .collect();
        let without = |ids: &[Uuid]| {
            let mut base = base.clone();
            for id in ids {
                base.apply_change(SketchChange::DeleteConstraint { id: *id });
            }
            self.judged(&base)
        };
        let mut best: Option<(Uuid, SketchConstraint, f64)> = None;
        for (id, constraint) in &candidates {
            if let Some(trial) = without(&[*id]).filter(|t| t.gap < solved.gap) {
                if best.as_ref().is_none_or(|(.., gap)| trial.gap < *gap) {
                    best = Some((*id, constraint.clone(), trial.gap));
                }
            }
        }
        let (id, constraint, gap) = best?;
        let together = || {
            let ids: Vec<Uuid> = candidates.iter().map(|(i, _)| *i).collect();
            without(&ids).is_some_and(|t| t.gap <= solved.gap / 2.0)
        };
        (gap <= solved.gap / 2.0 || together()).then_some((id, constraint))
    }

    /// The moves and radii of `preview` and the broken deletions, with the attachments a free drag moved apart.
    #[must_use]
    pub fn release_changes(
        &self,
        sketch: &Sketch,
        preview: &[(Uuid, Point2D)],
        radii: &[(Uuid, f64)],
    ) -> Vec<SketchChange> {
        let mut changes: Vec<SketchChange> = self
            .broken
            .iter()
            .map(|id| SketchChange::DeleteConstraint { id: *id })
            .collect();
        let moves = drag_release_changes(sketch, preview, radii);
        if self.free {
            let base = self.unbroken(sketch);
            let mut released = base.clone();
            for change in &moves {
                released.apply_change(change.clone());
            }
            changes.extend(
                moved_apart(
                    &released,
                    &self.detached(&base),
                    TETHER_PX / self.px_per_world,
                )
                .into_iter()
                .map(|id| SketchChange::DeleteConstraint { id }),
            );
        }
        changes.extend(moves);
        changes
    }
}

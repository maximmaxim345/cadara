//! A point drag: the snaps it holds, the automatic constraints it breaks, and its solved preview.

use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
};
use modeling_module::operation::sketch_solve::{drag_pinned, solve_drag, DragSolve};
use modeling_module::operation::Operation;
use uuid::Uuid;

use super::inference::{drag_inference, holds_point, is_fixed, mark_automatic, Classified};
use super::sketch_mode::{drag_release_changes, Cursor};

/// Gap in logical pixels past which a drag breaks the automatic constraint holding the point.
pub const BREAK_PX: f64 = 15.0;
/// Gap in logical pixels past which the tether and the holding constraint show.
pub const TETHER_PX: f64 = 2.0;
/// Automatic constraints tried per move to find the one holding the point.
const BREAK_CANDIDATES: usize = 8;

/// A live drag of one sketch point by the Select tool.
#[derive(Debug, Clone, PartialEq)]
pub struct PointDrag {
    pub point: Uuid,
    /// Snaps the drag holds, with the ids they get on release.
    pub held: Vec<(Uuid, SketchConstraint)>,
    /// Stored automatic constraints the drag broke.
    pub broken: Vec<Uuid>,
    /// Snaps that broke or gave way, offered again once the cursor left their snap zone.
    cooling: Vec<SketchConstraint>,
    /// The cursor on the sketch plane.
    pub cursor: Point2D,
    /// Logical pixels from the cursor to where the solve put the point.
    pub gap_px: f64,
    /// The automatic constraint that holds the point back from the cursor.
    pub holding: Option<SketchConstraint>,
    classified: Classified,
    /// Snaps refused, with the state they were refused in, tried again once the cursor left their snap zone.
    refused: Vec<(SketchConstraint, State)>,
    holder: Option<Holder>,
    /// The judged and the shown solve of a state, kept while it pins the point.
    judged: Option<Pinned>,
    shown: Option<Pinned>,
}

/// Whether `state` pins the point, with the solve that showed it.
#[derive(Debug, Clone, PartialEq)]
struct Pinned {
    state: State,
    solve: Option<DragSolve>,
}

/// The held snaps and the number of broken constraints an answer was found for.
type State = (Vec<Uuid>, usize);

/// What holds the point back, found in `state` at a gap of `gap` sketch units.
#[derive(Debug, Clone, PartialEq)]
struct Holder {
    state: State,
    found: Option<(Uuid, SketchConstraint)>,
    gap: f64,
}

/// The ends and radii a held constraint keeps still: everything it references but `point`.
fn frozen_by(sketch: &Sketch, point: Uuid, held: &[(Uuid, SketchConstraint)]) -> Vec<Uuid> {
    let mut frozen = vec![];
    for (_, constraint) in held {
        for id in constraint.refs() {
            frozen.push(id);
            if let Some(entity) = sketch.entity(id) {
                frozen.extend(entity.points());
            }
        }
    }
    frozen.retain(|id| *id != point);
    frozen
}

/// What a judging solve holds still: what `held` references, and the other
/// ends of the lines through `point` whose direction an automatic constraint sets.
fn judged_frozen(sketch: &Sketch, point: Uuid, held: &[(Uuid, SketchConstraint)]) -> Vec<Uuid> {
    let directs = |c: &SketchConstraint, line: Uuid| {
        matches!(
            c,
            SketchConstraint::Horizontal { .. }
                | SketchConstraint::Vertical { .. }
                | SketchConstraint::Parallel { .. }
                | SketchConstraint::Perpendicular { .. }
                | SketchConstraint::Tangent { .. }
        ) && c.refs().contains(&line)
    };
    let automatic = |line: Uuid| {
        held.iter().any(|(_, c)| directs(c, line))
            || sketch
                .constraints
                .iter()
                .any(|(id, c)| sketch.is_automatic(*id) && directs(c, line))
    };
    let mut frozen = frozen_by(sketch, point, held);
    frozen.extend(
        sketch
            .entities
            .iter()
            .filter_map(|(id, entity)| match entity {
                SketchEntity::Line { start, end } if *start == point && automatic(*id) => {
                    Some(*end)
                }
                SketchEntity::Line { start, end } if *end == point && automatic(*id) => {
                    Some(*start)
                }
                _ => None,
            }),
    );
    frozen
}

/// Whether `a` and `b` are the same constraint on the same geometry, in any reference order.
fn same_constraint(a: &SketchConstraint, b: &SketchConstraint) -> bool {
    Sketch {
        constraints: vec![(Uuid::nil(), a.clone())],
        ..Sketch::default()
    }
    .has_equivalent(b)
}

/// What a snap fills: the point itself, the direction of a line, or the tangent of a curve at the point.
fn slot(constraint: &SketchConstraint, point: Uuid) -> (u8, Option<Uuid>) {
    match constraint {
        _ if holds_point(constraint, point) => (0, None),
        SketchConstraint::Tangent { b, .. } => (2, Some(*b)),
        _ => (1, constraint.refs().first().copied()),
    }
}

/// Solves the drag, reusing the solve of a state that pins the point, since the cursor then only changes the gap.
fn pinned_solve(
    state: State,
    cache: &mut Option<Pinned>,
    base: &Sketch,
    point: Uuid,
    target: Point2D,
    held: &[(Uuid, SketchConstraint)],
    frozen: &[Uuid],
) -> Option<DragSolve> {
    if let Some(Pinned { solve, .. }) = cache.as_ref().filter(|c| c.state == state) {
        if let Some(solved) = solve {
            let at = solved.positions.iter().find(|(id, _)| *id == point)?.1;
            return Some(DragSolve {
                gap: at.distance(target),
                ..solved.clone()
            });
        }
        return solve_drag(base, point, target, held, frozen);
    }
    let solved = solve_drag(base, point, target, held, frozen)?;
    *cache = Some(Pinned {
        state,
        solve: drag_pinned(base, point, held, frozen).then(|| solved.clone()),
    });
    Some(solved)
}

impl PointDrag {
    #[must_use]
    pub fn new(point: Uuid) -> Self {
        Self {
            point,
            held: vec![],
            broken: vec![],
            cooling: vec![],
            cursor: Point2D::default(),
            gap_px: 0.0,
            holding: None,
            classified: Classified::default(),
            refused: vec![],
            holder: None,
            judged: None,
            shown: None,
        }
    }

    /// `sketch` without the constraints this drag broke.
    fn base(&self, sketch: &Sketch) -> Sketch {
        let mut base = sketch.clone();
        for id in &self.broken {
            base.apply_change(SketchChange::DeleteConstraint { id: *id });
        }
        base
    }

    fn state(&self) -> State {
        (
            self.held.iter().map(|(id, _)| *id).collect(),
            self.broken.len(),
        )
    }

    /// Snaps, breaks and solves toward the cursor, `None` keeping the last preview.
    pub fn update(&mut self, sketch: &Sketch, cursor: Cursor) -> Option<DragSolve> {
        self.cursor = cursor.pos;
        let base = self.base(sketch);
        if is_fixed(&base, self.point) {
            return None;
        }
        let reach = drag_inference(&base, self.point, cursor, &[], &mut self.classified);
        let cooling: Vec<SketchConstraint> = reach
            .constraints
            .iter()
            .filter(|c| self.cooling.iter().any(|k| same_constraint(k, c)))
            .cloned()
            .collect();
        self.cooling
            .retain(|k| cooling.iter().any(|c| same_constraint(k, c)));
        self.refused.retain(|(c, _)| reach.constraints.contains(c));
        let inferred = drag_inference(&base, self.point, cursor, &cooling, &mut self.classified);
        let point = self.point;
        let px = |solved: &DragSolve| solved.gap * cursor.px_per_world;
        // Snaps and breaks are judged with the far ends of automatically directed lines still, so such a line can't dodge them by moving along.
        let judge = |held: &[(Uuid, SketchConstraint)], base: &Sketch| {
            solve_drag(
                base,
                point,
                cursor.pos,
                held,
                &judged_frozen(base, point, held),
            )
        };
        let judged = self.take_snaps(&base, inferred.constraints, &judge, cursor.px_per_world);
        let mut solved = if let Some(solved) = judged {
            solved
        } else {
            let frozen = judged_frozen(&base, point, &self.held);
            pinned_solve(
                self.state(),
                &mut self.judged,
                &base,
                point,
                cursor.pos,
                &self.held,
                &frozen,
            )?
        };
        self.holding = None;
        if px(&solved) > TETHER_PX {
            let state = self.state();
            let fresh = self
                .holder
                .as_ref()
                .filter(|h| h.state == state && solved.gap <= 2.0 * h.gap);
            let found = if let Some(holder) = fresh {
                holder.found.clone()
            } else {
                let found = self.find_holder(&base, &solved, judge);
                self.holder = Some(Holder {
                    state,
                    found: found.clone(),
                    gap: solved.gap,
                });
                found
            };
            if let Some((id, constraint)) = found {
                if px(&solved) > BREAK_PX {
                    if self.held.iter().any(|(i, _)| *i == id) {
                        self.held.retain(|(i, _)| *i != id);
                    } else {
                        self.broken.push(id);
                    }
                    self.cooling.push(constraint);
                    let base = self.base(sketch);
                    let frozen = judged_frozen(&base, point, &self.held);
                    solved = pinned_solve(
                        self.state(),
                        &mut self.judged,
                        &base,
                        point,
                        cursor.pos,
                        &self.held,
                        &frozen,
                    )?;
                } else {
                    self.holding = Some(constraint);
                }
            }
        }
        // User constraints never break, so without an automatic one holding the point the far ends follow.
        if self.holding.is_none() && solved.gap > 1e-9 {
            let base = self.base(sketch);
            let frozen = frozen_by(&base, point, &self.held);
            solved = pinned_solve(
                self.state(),
                &mut self.shown,
                &base,
                point,
                cursor.pos,
                &self.held,
                &frozen,
            )?;
        }
        self.gap_px = px(&solved);
        Some(solved)
    }

    /// Holds the `candidates` the point gets close to, a point snap displacing held directions, and returns the judged solve of the last one held.
    fn take_snaps(
        &mut self,
        base: &Sketch,
        candidates: Vec<SketchConstraint>,
        judge: &impl Fn(&[(Uuid, SketchConstraint)], &Sketch) -> Option<DragSolve>,
        px_per_world: f64,
    ) -> Option<DragSolve> {
        let mut judged: Option<DragSolve> = None;
        let point = self.point;
        let px = |solved: &DragSolve| solved.gap * px_per_world;
        for candidate in candidates {
            let held: Vec<SketchConstraint> = self.held.iter().map(|(_, c)| c.clone()).collect();
            let state = self.state();
            if held
                .iter()
                .any(|c| slot(c, point) == slot(&candidate, point))
                || self
                    .refused
                    .iter()
                    .any(|(c, at)| *c == candidate && *at == state)
                || !self.classified.takes_freedom(base, &held, &candidate)
            {
                continue;
            }
            let reaches =
                |held: &[(Uuid, SketchConstraint)]| judge(held, base).filter(|t| px(t) <= BREAK_PX);
            let mut trial = self.held.clone();
            trial.push((Uuid::new_v4(), candidate.clone()));
            if let Some(solved) = reaches(&trial) {
                self.held = trial;
                judged = Some(solved);
                continue;
            }
            // A point snap comes first: the held directions and tangents give way to it.
            if holds_point(&candidate, point) && !self.held.is_empty() {
                let (kept, left): (Vec<_>, Vec<_>) =
                    trial.into_iter().partition(|(_, c)| holds_point(c, point));
                if let Some(solved) = reaches(&kept) {
                    self.cooling.extend(left.into_iter().map(|(_, c)| c));
                    self.held = kept;
                    judged = Some(solved);
                    continue;
                }
            }
            if self.refused.len() >= 32 {
                self.refused.clear();
            }
            self.refused.push((candidate, state));
        }

        judged
    }

    /// The automatic constraint, held or stored on the point, its lines or their other ends, whose removal at least halves the gap of `solved`.
    fn find_holder(
        &self,
        base: &Sketch,
        solved: &DragSolve,
        judge: impl Fn(&[(Uuid, SketchConstraint)], &Sketch) -> Option<DragSolve>,
    ) -> Option<(Uuid, SketchConstraint)> {
        let using: Vec<Uuid> = base
            .entities
            .iter()
            .filter(|(_, e)| e.points().contains(&self.point))
            .map(|(id, _)| *id)
            .collect();
        let ends: Vec<Uuid> = base
            .entities
            .iter()
            .filter(|(id, _)| using.contains(id))
            .flat_map(|(_, e)| e.points())
            .filter(|p| *p != self.point)
            .collect();
        let on_point = |c: &SketchConstraint| {
            c.refs()
                .iter()
                .any(|r| *r == self.point || using.contains(r))
        };
        let automatic: Vec<&(Uuid, SketchConstraint)> = base
            .constraints
            .iter()
            .filter(|(id, _)| base.is_automatic(*id))
            .collect();
        // Then those on the other ends of its lines, which hold the point through user constraints on them.
        let stored = automatic
            .iter()
            .copied()
            .filter(|(_, c)| on_point(c))
            .chain(
                automatic
                    .iter()
                    .copied()
                    .filter(|(_, c)| !on_point(c) && c.refs().iter().any(|r| ends.contains(r))),
            );
        let mut best: Option<(Uuid, SketchConstraint, f64)> = None;
        for (id, constraint) in self.held.iter().chain(stored).take(BREAK_CANDIDATES) {
            let trial = if self.held.iter().any(|(i, _)| i == id) {
                let held: Vec<_> = self.held.iter().filter(|(i, _)| i != id).cloned().collect();
                judge(&held, base)
            } else {
                let mut without = base.clone();
                without.apply_change(SketchChange::DeleteConstraint { id: *id });
                judge(&self.held, &without)
            };
            if let Some(trial) = trial.filter(|t| t.gap <= solved.gap / 2.0) {
                if best.as_ref().is_none_or(|(.., gap)| trial.gap < *gap) {
                    best = Some((*id, constraint.clone(), trial.gap));
                }
            }
        }
        best.map(|(id, constraint, _)| (id, constraint))
    }

    /// The moves of `preview`, the held snaps as automatic constraints and the deletion of the broken ones.
    #[must_use]
    pub fn release_changes(
        &self,
        sketch: &Sketch,
        preview: &[(Uuid, Point2D)],
    ) -> Vec<SketchChange> {
        let mut changes: Vec<SketchChange> = self
            .broken
            .iter()
            .map(|id| SketchChange::DeleteConstraint { id: *id })
            .collect();
        changes.extend(drag_release_changes(sketch, preview));
        changes.extend(
            self.held
                .iter()
                .map(|(id, constraint)| SketchChange::AddConstraint {
                    id: *id,
                    constraint: constraint.clone(),
                }),
        );
        let ids: Vec<Uuid> = self.held.iter().map(|(id, _)| *id).collect();
        changes.extend(mark_automatic(&ids));
        changes
    }
}

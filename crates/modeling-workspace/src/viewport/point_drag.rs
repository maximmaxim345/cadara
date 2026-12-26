//! A point drag: the snaps it holds, the automatic constraints it breaks, and its solved preview.

use iced::time::Instant;
use modeling_module::free_curve::Chain;
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
};
use modeling_module::operation::sketch_solve::{
    detached, drag_pinned, turned, DragSolve, DragSolver, Turn,
};
use modeling_module::operation::sketch_spline::{arm_changes, pulled_arm};
use modeling_module::operation::Operation;
use std::borrow::Cow;
use uuid::Uuid;

use super::inference::{
    drag_inference, hold_px, holds_point, joint_zone, mark_automatic, rests_on, target, zone,
    Classified, Inference, ModelSnaps, Zone, SNAP_SETTLE,
};
use super::sketch_mode::{dist2d, drag_release_changes, Cursor};
use super::spline_arms::ArmEnd;

/// Gap in logical pixels past which the tether and the holding constraint show.
pub const TETHER_PX: f64 = 2.0;
/// Automatic constraints tried per move to find the one holding the point.
pub(super) const BREAK_CANDIDATES: usize = 8;

/// A live drag of one sketch point by the Select tool.
#[derive(Debug, Clone, PartialEq)]
pub struct PointDrag {
    pub point: Uuid,
    /// Snaps the drag holds, with the ids they get on release.
    pub held: Vec<(Uuid, SketchConstraint)>,
    /// When each held snap was taken.
    taken: Vec<(Uuid, Instant)>,
    /// Stored automatic constraints the drag broke.
    pub broken: Vec<Uuid>,
    /// Snaps nothing and leaves behind what snapped onto the dragged geometry, as while the command key is held.
    pub free: bool,
    /// The model geometry near the cursor the point can snap onto.
    pub model: ModelSnaps,
    /// The model geometry the held snaps snapped onto.
    carried: ModelSnaps,
    /// Snaps that broke or gave way, offered again once the cursor left their snap zone.
    cooling: Vec<SketchConstraint>,
    /// The cursor on the sketch plane.
    pub cursor: Point2D,
    px_per_world: f64,
    /// Logical pixels from the cursor to where the solve put the point.
    pub gap_px: f64,
    /// The automatic constraint that holds the point back from the cursor.
    pub holding: Option<SketchConstraint>,
    /// The ids of the held snaps a release now drops: outside their catch zone or not held for `SNAP_SETTLE` yet.
    pub dropping: Vec<Uuid>,
    /// The held snaps the cursor is outside the catch zone of.
    outside: Vec<Uuid>,
    /// Whether a held snap was not held for `SNAP_SETTLE` yet at the last [`Self::settle`].
    pub settling: bool,
    classified: Classified,
    /// Snaps refused, with the state they were refused in, tried again once the cursor left their snap zone.
    refused: Vec<(SketchConstraint, State)>,
    holder: Option<Holder>,
    /// The judged and the shown solve of a state, kept while it pins the point.
    judged: Option<Pinned>,
    shown: Option<Pinned>,
    /// The rim attachments the drag turns around, found on its first move.
    turn: Option<Turn>,
    solver: DragSolver,
    arm: Option<PulledArm>,
}

/// The arm of a spline a drag pulls, whose stored end is the dragged point.
#[derive(Debug, Clone, PartialEq)]
struct PulledArm {
    end: ArmEnd,
    /// The change that adds its stored end, `None` for one used before.
    adds: Option<SketchChange>,
    /// How long its side toward the point before is while the drag runs, `None` at a free end of the curve, where both sides are as long.
    back: Option<f64>,
    /// Where the pulled end stays and where the cursor is while a dimension holds the length of that side.
    locked: Option<(Point2D, Point2D)>,
}

impl PulledArm {
    /// The changes that store the arm of `sketch` whose end is `handle` as the drag has it, but for the place of that end. With `only_moved` none while it is as long as before.
    fn stores(&self, sketch: &Sketch, handle: Uuid, only_moved: bool) -> Vec<SketchChange> {
        let ArmEnd { spline, index, .. } = self.end;
        let own = sketch.spline_points(spline).and_then(|p| p.get(index));
        let Some(own) = own else {
            return vec![];
        };
        let before = sketch
            .arm_ends(spline, index)
            .map(|(_, behind)| dist2d(behind, self.end.from));
        let as_long = self
            .back
            .zip(before)
            .is_none_or(|(back, before)| (back - before).abs() < 1e-6);
        if only_moved && as_long {
            return vec![];
        }
        let shapes = SketchChange::SetSplineHandle {
            entity: spline,
            point: own.point,
            handle: Some(handle),
            back: self.back,
        };
        let same = own.handle == Some(handle) && own.back == self.back;
        let shapes = (!same).then_some(shapes);
        self.adds.iter().cloned().chain(shapes).collect()
    }
}

/// The length a dimension holds the side of the arm ending at `handle` at, the one of its `stored` end or the other.
fn held_side(sketch: &Sketch, handle: Uuid, stored: bool) -> Option<f64> {
    let point = sketch
        .arm_of(handle)
        .and_then(|arm| Some(sketch.spline_points(arm.spline)?.get(arm.index)?.point))?;
    sketch.constraints.iter().find_map(|(id, c)| match *c {
        SketchConstraint::ArmLength { arm, value } if !stored && arm == handle => {
            (!sketch.is_driven(*id)).then_some(value)
        }
        SketchConstraint::Distance {
            a,
            b,
            value,
            axis: DistanceAxis::Aligned,
        } if stored && ((a, b) == (point, handle) || (b, a) == (point, handle)) => {
            (!sketch.is_driven(*id)).then_some(value)
        }
        _ => None,
    })
}

/// `sketch` without the constraints `broken`.
pub(super) fn without(sketch: &Sketch, broken: &[Uuid]) -> Sketch {
    let mut base = sketch.clone();
    for id in broken {
        base.apply_change(SketchChange::DeleteConstraint { id: *id });
    }
    base
}

/// The attachments among `detached` that `sketch` moved more than `slack` apart, with the tangents resting on them.
pub(super) fn moved_apart(sketch: &Sketch, detached: &[Uuid], slack: f64) -> Vec<Uuid> {
    let attached: Vec<(Uuid, SketchConstraint)> = sketch
        .constraints
        .iter()
        .filter(|(id, _)| detached.contains(id))
        .cloned()
        .collect();
    let on_target = |constraint: &SketchConstraint| {
        let point = match constraint {
            SketchConstraint::Coincident { a: point, .. }
            | SketchConstraint::PointOnEntity { point, .. }
            | SketchConstraint::Midpoint { point, .. } => *point,
            _ => return None,
        };
        let at = sketch.point_position(point)?;
        Some(target(sketch, point, constraint, at).is_some_and(|on| on.distance(at) <= slack))
    };
    let kept: Vec<&(Uuid, SketchConstraint)> = attached
        .iter()
        .filter(|(_, c)| on_target(c) == Some(true))
        .collect();
    attached
        .iter()
        .filter(|(_, c)| {
            on_target(c).map_or_else(
                || {
                    !kept.iter().any(|(_, support)| {
                        support
                            .refs()
                            .into_iter()
                            .any(|point| rests_on(sketch, point, c, support))
                    })
                },
                |on| !on,
            )
        })
        .map(|(id, _)| *id)
        .collect()
}

/// Whether `state` pins the point.
#[derive(Debug, Clone, PartialEq)]
struct Pinned {
    state: State,
    hold: Hold,
}

#[derive(Debug, Clone, PartialEq)]
enum Hold {
    /// The only solve so far, the next move looks whether it pins the point.
    Unknown(DragSolve),
    Free,
    /// The point can't move, with the solve that showed it.
    Pinned(DragSolve),
}

/// The held snaps, the number of broken constraints and whether the drag was free when an answer was found.
type State = (Vec<Uuid>, usize, bool);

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

/// What a judging solve holds still: what `held` references, the other ends of
/// the arcs through `point` and of the lines through it whose direction an
/// automatic constraint sets, the curves that constraint sets it against, and
/// the points an automatic Symmetric mirrors `point` from.
pub(super) fn judged_frozen(
    sketch: &Sketch,
    point: Uuid,
    held: &[(Uuid, SketchConstraint)],
) -> Vec<Uuid> {
    let directs = |c: &SketchConstraint, entity: Uuid| {
        matches!(
            c,
            SketchConstraint::Horizontal { .. }
                | SketchConstraint::Vertical { .. }
                | SketchConstraint::Parallel { .. }
                | SketchConstraint::Perpendicular { .. }
                | SketchConstraint::Tangent { .. }
        ) && c.refs().contains(&entity)
    };
    let directing = |entity: Uuid| -> Vec<(Uuid, &SketchConstraint)> {
        held.iter()
            .map(|(id, c)| (*id, c))
            .chain(
                sketch
                    .constraints
                    .iter()
                    .filter(|(id, _)| sketch.is_automatic(*id))
                    .map(|(id, c)| (*id, c)),
            )
            .filter(|(_, c)| directs(c, entity))
            .collect()
    };
    let through: Vec<(Uuid, Uuid, bool)> = sketch
        .entities
        .iter()
        .filter_map(|(id, entity)| match entity {
            SketchEntity::Line { start, end } if *start == point => Some((*id, *end, false)),
            SketchEntity::Line { start, end } if *end == point => Some((*id, *start, false)),
            SketchEntity::Arc { start, end, .. }
            | SketchEntity::EllipticalArc { start, end, .. }
                if *start == point =>
            {
                Some((*id, *end, true))
            }
            SketchEntity::Arc { start, end, .. }
            | SketchEntity::EllipticalArc { start, end, .. }
                if *end == point =>
            {
                Some((*id, *start, true))
            }
            _ => None,
        })
        .collect();
    let mut frozen = frozen_by(sketch, point, held);
    frozen.extend(sketch.constraints.iter().filter_map(|(id, c)| match c {
        SketchConstraint::Symmetric { a, b, .. } if *a == point && sketch.is_automatic(*id) => {
            Some(*b)
        }
        _ => None,
    }));
    for (entity, far, arc) in &through {
        let directed = directing(*entity);
        if *arc || !directed.is_empty() {
            frozen.push(*far);
        }
        // Directions carry nothing, so the curve a direction is set against holds still, unless a tangent carries it.
        for other in directed
            .iter()
            .flat_map(|(id, c)| {
                let carried = matches!(c, SketchConstraint::Tangent { .. })
                    .then(|| sketch.snapped(*id))
                    .flatten();
                c.refs().into_iter().filter(move |r| carried != Some(*r))
            })
            .filter(|r| through.iter().all(|(e, ..)| e != r))
        {
            frozen.push(other);
            if let Some(curve) = sketch.entity(other) {
                frozen.extend(curve.points());
            }
        }
    }
    frozen.retain(|id| *id != point);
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

/// Where the point snap among `held` puts `point` for the cursor, else the cursor.
fn landing(
    sketch: &Sketch,
    point: Uuid,
    held: &[(Uuid, SketchConstraint)],
    cursor: Cursor,
) -> Point2D {
    held.iter()
        .find_map(|(_, c)| target(sketch, point, c, cursor.pos))
        .unwrap_or(cursor.pos)
}

fn position(solved: &DragSolve, point: Uuid) -> Option<Point2D> {
    solved
        .positions
        .iter()
        .find(|(id, _)| *id == point)
        .map(|(_, p)| *p)
}

/// Solves the drag with `solve`, reusing the solve of a state that pins the point, since the cursor then only changes the gap.
#[allow(clippy::too_many_arguments)]
fn pinned_solve(
    state: State,
    cache: &mut Option<Pinned>,
    base: &Sketch,
    point: Uuid,
    target: Point2D,
    held: &[(Uuid, SketchConstraint)],
    frozen: &[Uuid],
    solve: impl FnOnce() -> Option<DragSolve>,
) -> Option<DragSolve> {
    let known = cache.take_if(|c| c.state == state).map(|c| c.hold);
    let verdict = match known {
        None => {
            let solved = solve()?;
            *cache = Some(Pinned {
                state,
                hold: Hold::Unknown(solved.clone()),
            });
            return Some(solved);
        }
        // A far cursor can pull a pinned point over to another solution, so the first solve stays.
        Some(Hold::Unknown(first)) if drag_pinned(base, point, held, frozen) => Hold::Pinned(first),
        Some(Hold::Unknown(_)) => Hold::Free,
        Some(known) => known,
    };
    let solved = match &verdict {
        Hold::Pinned(first) => Some(DragSolve {
            gap: position(first, point)?.distance(target),
            ..first.clone()
        }),
        _ => solve(),
    };
    *cache = Some(Pinned {
        state,
        hold: verdict,
    });
    solved
}

impl PointDrag {
    #[must_use]
    pub fn new(point: Uuid) -> Self {
        Self {
            point,
            held: vec![],
            taken: vec![],
            broken: vec![],
            free: false,
            model: ModelSnaps::default(),
            carried: ModelSnaps::default(),
            cooling: vec![],
            cursor: Point2D::default(),
            px_per_world: 1.0,
            gap_px: 0.0,
            holding: None,
            dropping: vec![],
            outside: vec![],
            settling: false,
            classified: Classified::default(),
            refused: vec![],
            holder: None,
            judged: None,
            shown: None,
            turn: None,
            solver: DragSolver::default(),
            arm: None,
        }
    }

    /// A drag of the arm end `end` of a spline of `sketch`, which snaps to nothing.
    #[must_use]
    pub fn pulling(sketch: &Sketch, end: ArmEnd) -> Option<Self> {
        let (ahead, behind) = sketch.arm_ends(end.spline, end.index)?;
        let (handle, changes) = arm_changes(sketch, end.spline, end.index, ahead, Uuid::new_v4)?;
        let adds = changes
            .into_iter()
            .find(|change| matches!(change, SketchChange::AddPoint { .. }));
        let free = Chain::of_spline(sketch, end.spline)?.is_free_end(end.index);
        let back = (!free).then(|| dist2d(behind, end.from));
        Some(Self {
            arm: Some(PulledArm {
                end,
                adds,
                back,
                locked: None,
            }),
            ..Self::new(handle)
        })
    }

    /// The arm end this drag pulls.
    #[must_use]
    pub fn arm(&self) -> Option<ArmEnd> {
        self.arm.as_ref().map(|arm| arm.end)
    }

    /// Where the pulled end of an arm stays and where the cursor is, `None` unless a dimension holds that side back.
    #[must_use]
    pub fn locked(&self) -> Option<(Point2D, Point2D)> {
        self.arm.as_ref()?.locked
    }

    /// `sketch` with the pulled arm stored.
    pub(super) fn with_arm<'a>(&self, sketch: &'a Sketch) -> Cow<'a, Sketch> {
        let stores = self
            .arm
            .as_ref()
            .map_or_default(|arm| arm.stores(sketch, self.point, false));
        if stores.is_empty() {
            return Cow::Borrowed(sketch);
        }
        let mut armed = sketch.clone();
        for change in stores {
            armed.apply_change(change);
        }
        Cow::Owned(armed)
    }

    /// Turns the pulled arm of `sketch` so its dragged end follows `cursor`, and solves for its stored end.
    fn pull(&mut self, sketch: &Sketch, cursor: Cursor) -> Option<DragSolve> {
        let ArmEnd {
            spline,
            index,
            from,
            ahead,
            ..
        } = self.arm.as_ref()?.end;
        let (to, back) = pulled_arm(sketch, spline, index, ahead, cursor.pos)?;
        let model = self.model.onto(sketch);
        let mut solved = self.step(&model, Cursor { pos: to, ..cursor }, false)?;
        let mut length = back;
        let end = position(&solved, self.point).filter(|end| dist2d(*end, to) > 1e-9);
        // A constraint may hold the direction. Then the side toward the point before goes as far along it as the cursor, and the other stays as long.
        if let (false, Some(back), Some(end)) = (ahead, back, end) {
            let reach = dist2d(end, from);
            if reach > 1e-9 {
                let (x, y) = ((end.x - from.x) / reach, (end.y - from.y) / reach);
                let past = (from.x - cursor.pos.x).mul_add(x, (from.y - cursor.pos.y) * y);
                length = Some(if past > 1e-6 { past } else { back });
                let kept = dist2d(to, from);
                let pos = Point2D::new(x.mul_add(kept, from.x), y.mul_add(kept, from.y));
                solved = self
                    .step(&model, Cursor { pos, ..cursor }, false)
                    .unwrap_or(solved);
            }
        }
        // At a free end the stored end is both sides.
        let held = held_side(sketch, self.point, ahead || back.is_none());
        if !ahead {
            length = length.map(|length| held.unwrap_or(length));
        }
        let at = position(&solved, self.point).and_then(|end| {
            let reach = dist2d(end, from);
            let along = if ahead {
                1.0
            } else {
                -length.unwrap_or(reach) / reach
            };
            (reach > 1e-9).then(|| {
                Point2D::new(
                    along.mul_add(end.x - from.x, from.x),
                    along.mul_add(end.y - from.y, from.y),
                )
            })
        });
        if let Some(arm) = &mut self.arm {
            arm.back = length;
            arm.locked = held
                .and(at)
                .filter(|at| dist2d(*at, cursor.pos) * cursor.px_per_world > TETHER_PX)
                .map(|at| (at, cursor.pos));
        }
        Some(solved)
    }

    /// `sketch` without the constraints this drag broke, its turned attachments turned, and while free without the ones it lets go of.
    fn base(&self, sketch: &Sketch) -> Sketch {
        let mut base = without(sketch, &self.broken);
        for (id, on) in self.turn.iter().flat_map(|turn| &turn.snapped) {
            base.apply_change(SketchChange::SetAutomatic {
                id: *id,
                snapped: Some(*on),
            });
        }
        if self.free {
            for id in detached(&base, self.point) {
                base.apply_change(SketchChange::DeleteConstraint { id });
            }
        }
        base
    }

    fn state(&self) -> State {
        (
            self.held.iter().map(|(id, _)| *id).collect(),
            self.broken.len(),
            self.free,
        )
    }

    /// The held snaps the cursor is in the zone of as `keeps` judges it, without the tangents resting on the others.
    fn in_zones(
        &self,
        base: &Sketch,
        cursor: Cursor,
        keeps: impl Fn(&Zone) -> bool,
    ) -> Vec<(Uuid, SketchConstraint)> {
        let point = self.point;
        let inside =
            |c: &SketchConstraint, at| zone(base, point, c, cursor, at).is_some_and(|z| keeps(&z));
        let snapped: Vec<_> = self
            .held
            .iter()
            .filter(|(_, c)| target(base, point, c, cursor.pos).is_some() && inside(c, cursor.pos))
            .cloned()
            .collect();
        let at = landing(base, point, &snapped, cursor);
        let (kept, lost): (Vec<_>, Vec<_>) =
            self.held.iter().cloned().partition(|(_, c)| inside(c, at));
        kept.into_iter()
            .filter(|(_, c)| !lost.iter().any(|(_, s)| rests_on(base, point, c, s)))
            .collect()
    }

    fn dropped(&self, base: &Sketch, cursor: Cursor) -> Vec<Uuid> {
        let caught = self.in_zones(base, cursor, Zone::catches);
        self.held
            .iter()
            .filter(|(id, _)| !caught.iter().any(|(c, _)| c == id))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Offers `constraint` again only once the cursor leaves its catch zone, unless it already is outside.
    fn start_cooling(&mut self, base: &Sketch, constraint: SketchConstraint, cursor: Cursor) {
        if zone(base, self.point, &constraint, cursor, cursor.pos).is_none_or(|z| z.catches()) {
            self.cooling.push(constraint);
        }
    }

    /// Breaks the stored `constraint` and the stored automatic and held tangents resting on it.
    fn break_stored(
        &mut self,
        base: &Sketch,
        id: Uuid,
        constraint: &SketchConstraint,
        cursor: Cursor,
    ) {
        let point = self.point;
        let resting: Vec<(Uuid, SketchConstraint)> = base
            .constraints
            .iter()
            .filter(|(i, c)| base.is_automatic(*i) && rests_on(base, point, c, constraint))
            .cloned()
            .collect();
        for (i, c) in std::iter::once((id, constraint.clone())).chain(resting) {
            self.broken.push(i);
            self.start_cooling(base, c, cursor);
        }
        let (resting, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held)
            .into_iter()
            .partition(|(_, c)| rests_on(base, point, c, constraint));
        self.held = kept;
        for (_, c) in resting {
            self.start_cooling(base, c, cursor);
        }
    }

    /// Breaks the `stuck` attachments of what can't follow, offered again once the cursor left their catch zone.
    fn break_stuck(&mut self, sketch: &Sketch, stuck: &[Uuid], cursor: Cursor) {
        let base = self.base(sketch);
        for (id, constraint) in base.constraints.iter().filter(|(id, _)| stuck.contains(id)) {
            self.broken.push(*id);
            self.start_cooling(&base, constraint.clone(), cursor);
        }
    }

    /// Lets go of the held snaps the cursor left the hold zone of.
    fn let_go(&mut self, base: &Sketch, cursor: Cursor) {
        let kept = self.in_zones(base, cursor, Zone::holds);
        for (id, constraint) in std::mem::replace(&mut self.held, kept.clone()) {
            if !kept.iter().any(|(i, _)| *i == id) {
                self.start_cooling(base, constraint, cursor);
            }
        }
    }

    /// The cooling snaps among `reach`, ending the cooling of those the cursor left the catch zone of.
    fn cool(
        &mut self,
        base: &Sketch,
        reach: &[SketchConstraint],
        cursor: Cursor,
    ) -> Vec<SketchConstraint> {
        let cooling: Vec<SketchConstraint> = reach
            .iter()
            .filter(|c| self.cooling.iter().any(|k| same_constraint(k, c)))
            .cloned()
            .collect();
        let point = self.point;
        let catches = |c: &SketchConstraint| {
            zone(base, point, c, cursor, cursor.pos).is_none_or(|z| z.catches())
        };
        self.cooling
            .retain(|k| cooling.iter().any(|c| same_constraint(k, c)) && catches(k));
        cooling
    }

    /// Snaps, breaks and solves toward the cursor at `now`, `None` keeping the last preview.
    pub fn update(&mut self, sketch: &Sketch, cursor: Cursor, now: Instant) -> Option<DragSolve> {
        let stored = self.with_arm(sketch).into_owned();
        let sketch = &stored;
        if self.turn.is_none() {
            self.turn = Some(turned(&without(sketch, &self.broken), self.point));
        }
        self.model = self.model.with(&self.carried);
        let solved = if self.arm.is_some() {
            self.pull(sketch, cursor)
        } else {
            self.step(&self.model.onto(sketch), cursor, true)
        };
        let refs: Vec<Uuid> = self.held.iter().flat_map(|(_, c)| c.refs()).collect();
        self.carried = self.model.used_by(&refs);
        let held = &self.held;
        self.taken
            .retain(|(id, _)| held.iter().any(|(h, _)| h == id));
        for (id, _) in held {
            if !self.taken.iter().any(|(t, _)| t == id) {
                self.taken.push((*id, now));
            }
        }
        self.settle(now);
        solved
    }

    /// Updates `dropping` and `settling` for the time `now`.
    pub fn settle(&mut self, now: Instant) {
        let unsettled: Vec<Uuid> = self
            .taken
            .iter()
            .filter(|(_, at)| now.duration_since(*at) < SNAP_SETTLE)
            .map(|(id, _)| *id)
            .collect();
        self.settling = !unsettled.is_empty();
        self.dropping = self.outside.clone();
        self.dropping.extend(
            unsettled
                .into_iter()
                .filter(|id| !self.outside.contains(id)),
        );
    }

    /// The point of `sketch` whose arm this drag pulls, which stays while its arm turns.
    fn arm_point(&self, sketch: &Sketch) -> Option<Uuid> {
        let end = self.arm.as_ref()?.end;
        Some(sketch.spline_points(end.spline)?.get(end.index)?.point)
    }

    /// Breaks and solves toward the cursor, taking new snaps only when `snaps`. `sketch` holds the projections of `model`.
    fn step(&mut self, sketch: &Sketch, cursor: Cursor, snaps: bool) -> Option<DragSolve> {
        self.cursor = cursor.pos;
        self.px_per_world = cursor.px_per_world;
        let base = self.base(sketch);
        if base.holds_still(self.point) {
            return None;
        }
        let snaps = snaps && !self.free;
        if self.free {
            self.cooling
                .extend(self.held.drain(..).map(|(_, constraint)| constraint));
        }
        let point = self.point;
        let reach = self.inference(&base, cursor, &[]);
        let cooling = self.cool(&base, &reach.constraints, cursor);
        self.refused.retain(|(c, _)| reach.constraints.contains(c));
        self.let_go(&base, cursor);
        let inferred = self.inference(&base, cursor, &cooling);
        let px = |solved: &DragSolve| solved.gap * cursor.px_per_world;
        // Snaps and breaks are judged with the far ends of automatically directed lines still, so such a line can't dodge them by moving along.
        let kept = self.solver.clone();
        let arm_point = self.arm_point(sketch);
        let judge = |held: &[(Uuid, SketchConstraint)], base: &Sketch| {
            let mut frozen = judged_frozen(base, point, held);
            frozen.extend(arm_point);
            kept.solve_drag(base, point, cursor.pos, held, &frozen)
        };
        let candidates = if snaps { inferred.constraints } else { vec![] };
        let judged = self.take_snaps(&base, candidates, &judge, cursor);
        let mut solved = match judged {
            Some(solved) => solved,
            None => self.judged_solve(sketch, cursor)?,
        };
        self.holding = None;
        // The arc at a joint turns with the line, so its tangent never holds the point back and breaks by how far the line turns instead.
        let turned = base
            .constraints
            .iter()
            .find(|(id, c)| {
                base.is_automatic(*id)
                    && joint_zone(&base, point, c, cursor).is_some_and(|z| !z.holds())
            })
            .cloned();
        if let Some((id, constraint)) = turned {
            self.break_stored(&base, id, &constraint, cursor);
            solved = self.judged_solve(sketch, cursor)?;
        } else {
            // A break can leave another automatic constraint holding the point, judged against the cursor before the far ends follow.
            loop {
                if px(&solved) <= TETHER_PX {
                    break;
                }
                let base = self.base(sketch);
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
                let Some((id, constraint)) = found else {
                    break;
                };
                // Held snaps let go by their zones above, stored ones once the gap passes their hold.
                let stored = !self.held.iter().any(|(i, _)| *i == id);
                if stored && px(&solved) > hold_px(&base, point, &constraint, cursor) {
                    self.break_stored(&base, id, &constraint, cursor);
                    solved = self.judged_solve(sketch, cursor)?;
                } else {
                    self.holding = Some(constraint);
                    break;
                }
            }
        }
        // User constraints never break, so without an automatic one holding the point the far ends follow.
        if self.holding.is_none() && solved.gap > 1e-9 {
            solved = self.shown_solve(sketch, solved, cursor)?;
        }
        self.break_stuck(sketch, &solved.stuck, cursor);
        self.gap_px = px(&solved);
        self.outside = self.dropped(&self.base(sketch), cursor);
        Some(solved)
    }

    /// Where the cursor would put the point on `base`, never by `refused`.
    fn inference(
        &mut self,
        base: &Sketch,
        cursor: Cursor,
        refused: &[SketchConstraint],
    ) -> Inference {
        let carried = self.turn.as_ref().map_or(&[][..], |turn| &turn.carried);
        drag_inference(
            base,
            self.point,
            cursor,
            refused,
            carried,
            &self.model,
            &mut self.classified,
        )
    }

    /// The judging solve of the held snaps on `sketch` without what the drag broke.
    fn judged_solve(&mut self, sketch: &Sketch, cursor: Cursor) -> Option<DragSolve> {
        let base = self.base(sketch);
        let mut frozen = judged_frozen(&base, self.point, &self.held);
        frozen.extend(self.arm_point(&base));
        pinned_solve(
            self.state(),
            &mut self.judged,
            &base,
            self.point,
            cursor.pos,
            &self.held,
            &frozen,
            || {
                self.solver
                    .solve_drag(&base, self.point, cursor.pos, &self.held, &frozen)
            },
        )
    }

    /// The solve the drag shows, where the far ends follow, `judged` being the judging solve of this move.
    fn shown_solve(
        &mut self,
        sketch: &Sketch,
        judged: DragSolve,
        cursor: Cursor,
    ) -> Option<DragSolve> {
        let base = self.base(sketch);
        let mut frozen = frozen_by(&base, self.point, &self.held);
        frozen.extend(self.arm_point(&base));
        // Without a far end that only judging holds still, both solve the same.
        let pinned = matches!(&self.judged, Some(j) if matches!(j.hold, Hold::Pinned(_)));
        let same = !pinned
            && judged_frozen(&base, self.point, &self.held)
                .iter()
                .all(|id| frozen.contains(id));
        pinned_solve(
            self.state(),
            &mut self.shown,
            &base,
            self.point,
            cursor.pos,
            &self.held,
            &frozen,
            || {
                if same {
                    return Some(judged);
                }
                self.solver
                    .solve_drag(&base, self.point, cursor.pos, &self.held, &frozen)
            },
        )
    }

    /// Holds the `candidates` that move the point by at most their catch zone, returning the judged solve of the held snaps once solved.
    fn take_snaps(
        &mut self,
        base: &Sketch,
        candidates: Vec<SketchConstraint>,
        judge: &impl Fn(&[(Uuid, SketchConstraint)], &Sketch) -> Option<DragSolve>,
        cursor: Cursor,
    ) -> Option<DragSolve> {
        let mut judged: Option<Option<DragSolve>> = None;
        let point = self.point;
        let px = |solved: &DragSolve| solved.gap * cursor.px_per_world;
        for candidate in candidates {
            let mut trial = self.held.clone();
            if holds_point(&candidate, point)
                && !matches!(candidate, SketchConstraint::PointOnEntity { .. })
            {
                trial.retain(|(_, c)| {
                    !(holds_point(c, point) && matches!(c, SketchConstraint::PointOnEntity { .. }))
                });
            }
            // A candidate outside its catch zone waits instead of being refused, so it still catches once the cursor comes near.
            let at = landing(base, point, &trial, cursor);
            if zone(base, point, &candidate, cursor, at).is_some_and(|z| !z.catches()) {
                continue;
            }
            let kept: Vec<SketchConstraint> = trial.iter().map(|(_, c)| c.clone()).collect();
            let state = self.state();
            if kept
                .iter()
                .any(|c| slot(c, point) == slot(&candidate, point))
                || self
                    .refused
                    .iter()
                    .any(|(c, at)| *c == candidate && *at == state)
                || !self.classified.takes_freedom(base, &kept, &candidate)
            {
                continue;
            }
            let from = judged
                .get_or_insert_with(|| {
                    let frozen = judged_frozen(base, point, &self.held);
                    pinned_solve(
                        self.state(),
                        &mut self.judged,
                        base,
                        point,
                        cursor.pos,
                        &self.held,
                        &frozen,
                        || judge(&self.held, base),
                    )
                })
                .as_ref()
                .and_then(|s| position(s, point))
                .unwrap_or(cursor.pos);
            // The last snap of `trial` moves the point from where the held ones put it by at most its catch zone, and all of them keep it within their zones of the cursor.
            let fits = |trial: &[(Uuid, SketchConstraint)]| {
                let at = landing(base, point, trial, cursor);
                let catch = |c: &SketchConstraint| {
                    zone(base, point, c, cursor, at).map_or(0.0, |z| z.catch)
                };
                let reach: f64 = trial.iter().map(|(_, c)| catch(c)).sum();
                let solved = judge(trial, base).filter(|t| px(t) <= reach)?;
                let moved = position(&solved, point)?.distance(from) * cursor.px_per_world;
                (moved <= catch(&candidate)).then_some(solved)
            };
            trial.push((Uuid::new_v4(), candidate.clone()));
            if let Some(solved) = fits(&trial) {
                self.held = trial;
                judged = Some(Some(solved));
                continue;
            }
            // A point snap comes first: the held directions and tangents give way to it.
            if holds_point(&candidate, point) && trial.len() > 1 {
                let (kept, left): (Vec<_>, Vec<_>) =
                    trial.into_iter().partition(|(_, c)| holds_point(c, point));
                if let Some(solved) = fits(&kept) {
                    self.cooling.extend(left.into_iter().map(|(_, c)| c));
                    self.held = kept;
                    judged = Some(Some(solved));
                    continue;
                }
            }
            if self.refused.len() >= 32 {
                self.refused.clear();
            }
            self.refused.push((candidate, state));
        }
        judged.flatten()
    }

    /// The automatic constraint holding the point back most, if removing it or all of them halves the gap.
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
        let candidates: Vec<&(Uuid, SketchConstraint)> = self
            .held
            .iter()
            .chain(stored)
            .take(BREAK_CANDIDATES)
            .collect();
        let without = |ids: &[Uuid]| {
            let held: Vec<_> = self
                .held
                .iter()
                .filter(|(i, _)| !ids.contains(i))
                .cloned()
                .collect();
            let mut base = base.clone();
            for id in ids {
                base.apply_change(SketchChange::DeleteConstraint { id: *id });
            }
            judge(&held, &base)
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
        // Automatic constraints holding the point together each shrink the gap less than alone, so the one shrinking it most goes first.
        let together = || {
            let ids: Vec<Uuid> = candidates.iter().map(|(i, _)| *i).collect();
            without(&ids).is_some_and(|t| t.gap <= solved.gap / 2.0)
        };
        (gap <= solved.gap / 2.0 || together()).then_some((id, constraint))
    }

    /// The moves of `preview` and the broken deletions, storing a pulled arm and the snaps settled at `now` in their catch zone.
    #[must_use]
    pub fn release_changes(
        &self,
        sketch: &Sketch,
        preview: &[(Uuid, Point2D)],
        radii: &[(Uuid, f64)],
        now: Instant,
    ) -> Vec<SketchChange> {
        let changes = self.released(&self.with_arm(sketch), preview, radii, now);
        let stores = self
            .arm
            .as_ref()
            .map(|arm| arm.stores(sketch, self.point, changes.is_empty()));
        stores.into_iter().flatten().chain(changes).collect()
    }

    fn released(
        &self,
        sketch: &Sketch,
        preview: &[(Uuid, Point2D)],
        radii: &[(Uuid, f64)],
        now: Instant,
    ) -> Vec<SketchChange> {
        let cursor = Cursor {
            pos: self.cursor,
            px_per_world: self.px_per_world,
        };
        let model = self.model.with(&self.carried);
        let sketch = &model.onto(sketch);
        let settled = |id: &Uuid| {
            self.taken
                .iter()
                .any(|(t, at)| t == id && now.duration_since(*at) >= SNAP_SETTLE)
        };
        let caught: Vec<_> = self
            .in_zones(&self.base(sketch), cursor, Zone::catches)
            .into_iter()
            .filter(|(id, _)| settled(id))
            .collect();
        if caught.len() == self.held.len() {
            return model.stored_in(self.changes(sketch, preview, radii));
        }
        let mut settled = self.clone();
        settled.held = caught;
        settled.model = model.clone();
        let changes = match settled.step(sketch, cursor, false) {
            Some(solved) => settled.changes(sketch, &solved.positions, &solved.radii),
            None => settled.changes(sketch, preview, radii),
        };
        model.stored_in(changes)
    }

    fn changes(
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
            let base = without(sketch, &self.broken);
            let mut released = base.clone();
            for change in &moves {
                released.apply_change(change.clone());
            }
            changes.extend(
                moved_apart(
                    &released,
                    &detached(&base, self.point),
                    TETHER_PX / self.px_per_world,
                )
                .into_iter()
                .map(|id| SketchChange::DeleteConstraint { id }),
            );
        }
        changes.extend(moves);
        changes.extend(
            self.held
                .iter()
                .map(|(id, constraint)| SketchChange::AddConstraint {
                    id: *id,
                    constraint: constraint.clone(),
                }),
        );
        let point = self.point;
        let uses_point = |id: &Uuid| {
            *id == point
                || sketch
                    .entity(*id)
                    .is_some_and(|e| e.points().contains(&point))
        };
        let inferred: Vec<(Uuid, Uuid)> = self
            .held
            .iter()
            .filter_map(|(id, c)| Some((*id, c.refs().into_iter().find(uses_point)?)))
            .collect();
        changes.extend(mark_automatic(&inferred));
        changes
    }
}

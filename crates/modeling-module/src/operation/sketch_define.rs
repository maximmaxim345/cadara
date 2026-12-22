//! The constraints and dimensions an under defined sketch still lacks, with the sizes it has now.

use super::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, ORIGIN, X_AXIS,
    Y_AXIS,
};
use super::sketch_commit::constraint_value;
use super::sketch_polygon::{polygon_part, PolygonPart};
use super::sketch_solve::{
    conflicts, solve_sketch, touch_point, translate, translate_constraint, Translated,
};
use super::Operation;
use sketch_solver::math;
use sketch_solver::{Constraint, ConstraintState, Remaining, SolveStatus};
use std::collections::{HashMap, HashSet};
use std::f64::consts::FRAC_PI_2;
use uuid::Uuid;

/// How far the drawing may miss a constraint that counts as met.
const MET: f64 = 1e-9;
/// How independent of the constraints before it one must be to be worth adding.
const INDEPENDENT: f64 = 0.02;
/// The least independence at which a point is still measured rather than counted as held.
const HELD: f64 = 1e-6;

/// What [`define_rest`] adds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinedRest {
    /// The added constraints and dimensions, none of which moves the sketch.
    pub changes: Vec<SketchChange>,
    pub constraints: usize,
    pub dimensions: usize,
    /// The degrees of freedom still left.
    pub left: usize,
}

/// Why nothing defines the rest of a sketch.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DefineError {
    #[error("The sketch is fully defined already.")]
    FullyDefined,
    #[error("Some constraints of the sketch repeat or contradict each other.")]
    OverDefined(Vec<Uuid>),
    #[error("The sketch could not be defined without moving it.")]
    WouldMove,
}

/// The constraints `sketch` meets already and the dimensions with its sizes that together define it, each taking freedom.
///
/// Dimensions in `bound` hold an expression, so a driven one among them never starts to drive.
///
/// # Errors
/// A [`DefineError`] when there is nothing to add or the sketch can't take anything.
pub fn define_rest<S: std::hash::BuildHasher>(
    sketch: &Sketch,
    bound: &HashSet<Uuid, S>,
) -> Result<DefinedRest, DefineError> {
    let read = Reading::new(sketch)
        .filter(|read| !read.remaining.repeats())
        .ok_or_else(|| DefineError::OverDefined(conflicts(sketch, |_| true)))?;
    if sketch.points.is_empty() || read.remaining.directions() == 0 {
        return Err(DefineError::FullyDefined);
    }
    let define = |read: Reading, relations: bool| {
        let mut definer = Definer::new(sketch, read, bound.iter().copied().collect());
        definer.parentheses();
        if relations {
            definer.relations();
        }
        definer.sizes();
        definer.positions();
        definer.finish(sketch)
    };
    define(read, true)
        // Dimensions alone never change how a Tangent touches, which added constraints can.
        .or_else(|| define(Reading::new(sketch)?, false))
        .ok_or(DefineError::WouldMove)
}

/// A solved sketch with the freedom it has left, which takes long to work out for a large one.
struct Reading {
    translated: Translated,
    remaining: Remaining,
    at: HashMap<Uuid, Point2D>,
}

impl Reading {
    /// `None` when `sketch` does not solve.
    fn new(sketch: &Sketch) -> Option<Self> {
        let mut translated = translate(sketch, &HashSet::new());
        if translated.sys.solve().status != SolveStatus::Converged {
            return None;
        }
        let at = translated
            .points
            .iter()
            .map(|(id, h)| {
                let (x, y) = translated.sys.point(*h);
                (*id, Point2D::new(x, y))
            })
            .collect();
        Some(Self {
            remaining: translated.sys.remaining(),
            translated,
            at,
        })
    }
}

/// A curve that can take constraints, with the points it ends at.
#[derive(Clone, Copy)]
struct Line {
    id: Uuid,
    ends: (Uuid, Uuid),
    /// The ends, or the corner a fillet or chamfer cut off beyond them.
    span: (Uuid, Uuid),
    /// A side of a polygon, whose size and angle follow the polygon.
    side: bool,
}

#[derive(Clone, Copy)]
struct Round {
    id: Uuid,
    center: Uuid,
    /// The ends of an arc, `None` for a circle.
    ends: Option<(Uuid, Uuid)>,
}

struct Definer {
    /// The sketch with everything added so far.
    sketch: Sketch,
    translated: Translated,
    remaining: Remaining,
    /// Whether an added constraint changed the form a Tangent of the sketch takes.
    stale: bool,
    bound: HashSet<Uuid>,
    changes: Vec<SketchChange>,
    constraints: usize,
    dimensions: usize,
    at: HashMap<Uuid, Point2D>,
    lines: Vec<Line>,
    rounds: Vec<Round>,
    /// The points that take constraints, in the order drawn.
    points: Vec<Uuid>,
    /// The points a fillet or chamfer made, which only take what nothing else can define.
    cut: HashSet<Uuid>,
}

impl Definer {
    fn new(sketch: &Sketch, read: Reading, bound: HashSet<Uuid>) -> Self {
        let mut follows: HashSet<Uuid> = sketch
            .pattern_copies()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        follows.extend(sketch.turned_corners());
        let mut cut: HashSet<Uuid> = HashSet::new();
        let mut corner_curves: HashSet<Uuid> = HashSet::new();
        let mut sharp: HashMap<Uuid, Uuid> = HashMap::new();
        for corner in sketch.fillets.iter().flat_map(|(_, f)| &f.corners) {
            corner_curves.insert(corner.curve);
            for side in &corner.sides {
                cut.insert(side.end);
                sharp.insert(side.end, corner.sharp);
            }
            if let Some(SketchEntity::Arc { center, .. }) = sketch.entity(corner.curve) {
                cut.insert(center);
            }
        }
        let sides: HashSet<Uuid> = sketch
            .polygons
            .iter()
            .flat_map(|(id, polygon)| polygon.parts(*id))
            .filter(|(_, part)| matches!(part, PolygonPart::Side(_)))
            .map(|(id, _)| id)
            .collect();
        let points: Vec<Uuid> = sketch
            .points
            .iter()
            .filter(|(id, p)| !p.fixed && !follows.contains(id))
            .map(|(id, _)| *id)
            .collect();
        let (mut lines, mut rounds) = (Vec::new(), Vec::new());
        for (id, entity) in sketch.entities.iter().filter(|(id, _)| {
            !follows.contains(id) && !corner_curves.contains(id) && !sketch.is_projected(*id)
        }) {
            match *entity {
                SketchEntity::Line { start, end } => {
                    let kept = |end: Uuid| sharp.get(&end).copied().unwrap_or(end);
                    lines.push(Line {
                        id: *id,
                        ends: (start, end),
                        span: (kept(start), kept(end)),
                        side: sides.contains(id),
                    });
                }
                SketchEntity::Circle { center, .. } => rounds.push(Round {
                    id: *id,
                    center,
                    ends: None,
                }),
                SketchEntity::Arc { center, start, end } => rounds.push(Round {
                    id: *id,
                    center,
                    ends: Some((start, end)),
                }),
                SketchEntity::Projected { .. } => {}
            }
        }
        Self {
            sketch: sketch.clone(),
            translated: read.translated,
            remaining: read.remaining,
            stale: false,
            bound,
            changes: Vec::new(),
            constraints: 0,
            dimensions: 0,
            at: read.at,
            lines,
            rounds,
            points,
            cut,
        }
    }

    /// Reads the sketch with what was added again where a Tangent takes another form, as once its curves share a point.
    fn refresh(&mut self) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        if let Some(read) = Reading::new(&self.sketch) {
            self.translated = read.translated;
            self.remaining = read.remaining;
            self.at = read.at;
        }
    }

    const fn done(&self) -> bool {
        self.remaining.directions() == 0
    }

    fn solver_form(&mut self, constraint: &SketchConstraint) -> Vec<Constraint> {
        let Translated {
            sys,
            points,
            scalars,
            ..
        } = &mut self.translated;
        let first = sys.constraint_count();
        translate_constraint(&self.sketch, points, scalars, constraint, sys);
        sys.split_constraints(first)
    }

    /// Adds `constraint`, or lets the same one in parentheses drive, see [`Self::add`].
    fn offer(&mut self, constraint: SketchConstraint, independence: f64) -> bool {
        let driven = self
            .sketch
            .equivalent(&constraint)
            .filter(|id| self.may_drive(*id));
        match driven {
            Some(id) => self.drive(id, independence),
            None => self.add(None, constraint, independence),
        }
    }

    /// Whether dimension `id` is in parentheses without an expression that sets it.
    fn may_drive(&self, id: Uuid) -> bool {
        self.sketch.is_driven(id) && !self.bound.contains(&id)
    }

    /// Lets dimension `id` drive with the value it measures itself, since an angle turns its sign with its lines swapped.
    fn drive(&mut self, id: Uuid, independence: f64) -> bool {
        let measured = self
            .sketch
            .constraints
            .iter()
            .find(|(c, _)| *c == id)
            .and_then(|(_, stored)| stored.measured(&self.sketch))
            // Lined up points and lines get a constraint in place of a 0.
            .filter(|measured| constraint_value(measured).is_some_and(|v| v.abs() > MET));
        measured.is_some_and(|measured| self.add(Some(id), measured, independence))
    }

    /// Lets the dimensions in parentheses drive that measure what is missing.
    fn parentheses(&mut self) {
        let driven: Vec<Uuid> = self
            .sketch
            .constraints
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| self.may_drive(*id))
            .collect();
        for id in driven {
            self.drive(id, INDEPENDENT);
        }
    }

    /// Adds `constraint`, or drives `driven` with it, when the drawing meets it and it takes freedom, at least `independence` of its own.
    fn add(
        &mut self,
        driven: Option<Uuid>,
        constraint: SketchConstraint,
        independence: f64,
    ) -> bool {
        if self.done() {
            return false;
        }
        let form = self.solver_form(&constraint);
        let value = constraint_value(&constraint);
        // A dimension is measured where the sketch lies, which joining points may have shifted by as much as they were apart.
        let gap = if value.is_some() { 100.0 * MET } else { MET };
        if self.remaining.gap(&form) > gap || self.remaining.independence(&form) < independence {
            return false;
        }
        self.remaining.take(&form);
        self.stale |= matches!(
            constraint,
            SketchConstraint::Coincident { .. } | SketchConstraint::PointOnEntity { .. }
        ) && self
            .sketch
            .constraints
            .iter()
            .any(|(_, c)| matches!(c, SketchConstraint::Tangent { .. }));
        let changes = match (driven, value) {
            (Some(id), Some(value)) => vec![
                SketchChange::SetConstraintValue { id, value },
                SketchChange::SetDriven { id, driven: false },
            ],
            _ => vec![SketchChange::AddConstraint {
                id: Uuid::new_v4(),
                constraint,
            }],
        };
        for change in &changes {
            self.sketch.apply_change(change.clone());
        }
        self.changes.extend(changes);
        if value.is_some() {
            self.dimensions += 1;
        } else {
            self.constraints += 1;
        }
        true
    }

    /// Offers a constraint the drawing may meet.
    fn relate(&mut self, constraint: SketchConstraint) -> bool {
        self.offer(constraint, INDEPENDENT)
    }

    /// Offers dimension `constraint` with the value the sketch measures.
    fn dimension(&mut self, constraint: &SketchConstraint, independence: f64) -> bool {
        constraint
            .measured(&self.sketch)
            .is_some_and(|measured| self.offer(measured, independence))
    }

    fn relations(&mut self) {
        self.same_places();
        self.refresh();
        for line in self.lines.clone() {
            self.relate(SketchConstraint::Horizontal { line: line.id });
            self.relate(SketchConstraint::Vertical { line: line.id });
        }
        self.tangents();
        self.directions();
        for point in self.placed_first() {
            for entity in [X_AXIS, Y_AXIS] {
                self.relate(SketchConstraint::PointOnEntity { point, entity });
            }
        }
        self.equal_sizes();
        self.refresh();
    }

    /// The points that hold a shape in place, without those a fillet or chamfer made.
    fn placed_first(&self) -> Vec<Uuid> {
        let kept = |p: &&Uuid| !self.cut.contains(p);
        self.points.iter().filter(kept).copied().collect()
    }

    /// Joins points drawn on the same place.
    fn same_places(&mut self) {
        let mut points: Vec<(Uuid, Point2D)> = std::iter::once(ORIGIN)
            .chain(
                self.placed_first()
                    .into_iter()
                    .filter(|p| !self.sketch.is_sharp(*p)),
            )
            .map(|id| (id, self.at[&id]))
            .collect();
        points.sort_by(|(_, a), (_, b)| a.x.total_cmp(&b.x));
        let ends_one_curve = |sketch: &Sketch, a: Uuid, b: Uuid| {
            sketch.entities.iter().any(|(_, e)| {
                let ends = e.points();
                ends.contains(&a) && ends.contains(&b)
            })
        };
        for (i, &(a, at)) in points.iter().enumerate() {
            let near: Vec<Uuid> = points[i + 1..]
                .iter()
                .take_while(|(_, p)| p.x - at.x <= MET)
                .filter(|(_, p)| at.distance(*p) <= MET)
                .map(|(b, _)| *b)
                .collect();
            for b in near {
                if ends_one_curve(&self.sketch, a, b) {
                    continue;
                }
                let round = |center| self.rounds.iter().find(|r| r.center == center);
                let joined = match (round(a), round(b)) {
                    (Some(a), Some(b)) => SketchConstraint::Concentric { a: a.id, b: b.id },
                    _ => SketchConstraint::Coincident { a, b },
                };
                if !self.relate(joined) {
                    self.relate(SketchConstraint::HorizontalPoints { a, b });
                    self.relate(SketchConstraint::VerticalPoints { a, b });
                }
            }
        }
    }

    /// Ties curves that run on smoothly from a shared end, and circles that touch a line or a circle.
    fn tangents(&mut self) {
        let lines: Vec<Line> = self.lines.iter().filter(|l| !l.side).copied().collect();
        let rounds = self.rounds.clone();
        for (i, b) in rounds.iter().enumerate() {
            for a in &lines {
                if self.touches_line(*a, *b) {
                    self.relate(SketchConstraint::Tangent {
                        a: a.id,
                        b: b.id,
                        internal: false,
                    });
                }
            }
            for a in &rounds[..i] {
                if let Some(internal) = self.touches_round(*a, *b) {
                    self.relate(SketchConstraint::Tangent {
                        a: a.id,
                        b: b.id,
                        internal,
                    });
                }
            }
        }
    }

    fn radius(&self, round: Round) -> f64 {
        self.translated
            .scalars
            .get(&round.id)
            .map_or(0.0, |s| self.translated.sys.scalar(*s))
    }

    /// Whether `line` and `round` touch at a shared end, or within the line for a circle.
    fn touches_line(&self, line: Line, round: Round) -> bool {
        let (a, b, c) = (
            self.at[&line.ends.0],
            self.at[&line.ends.1],
            self.at[&round.center],
        );
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let length = math::hypot(dx, dy);
        if length <= MET {
            return false;
        }
        let across = math::mul_add(dx, c.y - a.y, -(dy * (c.x - a.x))) / length;
        if (across.abs() - self.radius(round)).abs() > MET {
            return false;
        }
        if touch_point(&self.sketch, line.id, round.id).is_some() {
            return true;
        }
        let along = math::mul_add(dx, c.x - a.x, dy * (c.y - a.y)) / length;
        round.ends.is_none() && (0.0..=length).contains(&along)
    }

    /// Whether `a` and `b` touch from inside, `None` where they don't touch.
    fn touches_round(&self, a: Round, b: Round) -> Option<bool> {
        let (ra, rb) = (self.radius(a), self.radius(b));
        let apart = self.at[&a.center].distance(self.at[&b.center]);
        let inside = apart > MET && (apart - (ra - rb).abs()).abs() <= MET;
        let outside = (apart - (ra + rb)).abs() <= MET;
        if !inside && !outside {
            return None;
        }
        let circles = a.ends.is_none() && b.ends.is_none();
        (circles || touch_point(&self.sketch, a.id, b.id).is_some()).then_some(inside)
    }

    /// Ties slanted lines that run parallel or square to each other.
    fn directions(&mut self) {
        let mut slanted: Vec<(f64, usize, Line, f64)> = Vec::new();
        for (i, line) in self.lines.iter().enumerate().filter(|(_, l)| !l.side) {
            let (a, b) = (self.at[&line.ends.0], self.at[&line.ends.1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            if dx.abs() <= MET || dy.abs() <= MET {
                continue;
            }
            let angle = math::atan2(dy, dx);
            slanted.push((angle.rem_euclid(FRAC_PI_2), i, *line, angle));
        }
        for class in classes(slanted, |(turn, ..)| *turn, |(_, i, ..)| *i) {
            let ((_, _, first, angle), others) = class.split_first().expect("no class is empty");
            for (_, _, other, turned) in others {
                let (a, b) = (first.id, other.id);
                // Odd quarter turns apart is square, even ones is parallel.
                let square = math::cos(turned - angle).abs() < 0.5;
                self.relate(if square {
                    SketchConstraint::Perpendicular { a, b }
                } else {
                    SketchConstraint::Parallel { a, b }
                });
            }
        }
    }

    fn length(&self, line: Line) -> f64 {
        self.at[&line.span.0].distance(self.at[&line.span.1])
    }

    fn equal_sizes(&mut self) {
        let lines: Vec<(f64, usize, Line)> = self
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| !l.side)
            .map(|(i, l)| (self.length(*l), i, *l))
            .filter(|(length, ..)| *length > MET)
            .collect();
        for class in classes(lines, |(length, ..)| *length, |(_, i, _)| *i) {
            let ((_, _, a), others) = class.split_first().expect("no class is empty");
            for (_, _, b) in others {
                self.relate(if a.span == a.ends && b.span == b.ends {
                    SketchConstraint::EqualLength { a: a.id, b: b.id }
                } else {
                    SketchConstraint::EqualDistance {
                        a: a.span.into(),
                        b: b.span.into(),
                    }
                });
            }
        }
        let rounds: Vec<(f64, usize, Round)> = self
            .rounds
            .iter()
            .enumerate()
            .map(|(i, r)| (self.radius(*r), i, *r))
            .collect();
        for class in classes(rounds, |(radius, ..)| *radius, |(_, i, _)| *i) {
            let ((_, _, a), others) = class.split_first().expect("no class is empty");
            for (_, _, b) in others {
                self.relate(SketchConstraint::EqualRadius { a: a.id, b: b.id });
            }
        }
    }

    /// Dimensions the diameters and radii, the lengths, then the corners of slanted lines.
    fn sizes(&mut self) {
        for round in self.rounds.clone() {
            self.dimension(&radius(round.id), INDEPENDENT);
        }
        let lines: Vec<Line> = self.lines.iter().filter(|l| !l.side).copied().collect();
        for line in &lines {
            if self.length(*line) > MET {
                let (a, b) = line.span;
                self.dimension(&distance(a, b, DistanceAxis::Aligned), INDEPENDENT);
            }
        }
        // Each line with the number of the lines it holds an angle to, since an angle to one of them says those to the others.
        let mut meeting: HashMap<Uuid, Vec<(Line, usize)>> = HashMap::new();
        for line in lines {
            for end in <[Uuid; 2]>::from(line.span) {
                let others = meeting.entry(end).or_default();
                let mut held = HashSet::new();
                for (other, turned) in others.iter() {
                    if held.contains(turned) {
                        continue;
                    }
                    if let Some(corner) = self.corner(*other, line, end) {
                        if self.offer(corner, INDEPENDENT) {
                            held.insert(*turned);
                        }
                    }
                }
                let own = others.len();
                for (_, turned) in others.iter_mut().filter(|(_, t)| held.contains(t)) {
                    *turned = own;
                }
                others.push((line, own));
            }
        }
    }

    /// The angle `a` and `b` show at the end `at` they share, `None` where one runs on straight from the other.
    fn corner(&self, a: Line, b: Line, at: Uuid) -> Option<SketchConstraint> {
        let ray = |line: Line| {
            let from = self.at[&at];
            let forward = line.span.0 == at;
            let to = self.at[&if forward { line.span.1 } else { line.span.0 }];
            ((to.x - from.x, to.y - from.y), forward)
        };
        let (((ax, ay), a_forward), ((bx, by), b_forward)) = (ray(a), ray(b));
        let cross = math::mul_add(ax, by, -(ay * bx));
        if cross.abs() <= MET * math::hypot(ax, ay) * math::hypot(bx, by) {
            return None;
        }
        Some(SketchConstraint::Angle {
            a: a.id,
            b: b.id,
            radians: math::atan2(cross, math::mul_add(ax, bx, ay * by)),
            reversed: a_forward != b_forward,
        })
    }

    /// The points of each shape, curves and lone points that hang together, in the order drawn.
    fn shapes(&self) -> Vec<Vec<Uuid>> {
        let mut parent: HashMap<Uuid, Uuid> = HashMap::new();
        let mut join = |ids: Vec<Uuid>| {
            let Some((first, others)) = ids.split_first() else {
                return;
            };
            for other in others {
                let (a, b) = (root(&parent, *first), root(&parent, *other));
                if a != b {
                    parent.insert(b, a);
                }
            }
        };
        for (_, entity) in &self.sketch.entities {
            join(entity.points());
        }
        for (id, polygon) in &self.sketch.polygons {
            join(vec![polygon.center, first_corner(*id)]);
        }
        for (_, constraint) in &self.sketch.constraints {
            use SketchConstraint as C;
            if matches!(
                constraint,
                C::Coincident { .. }
                    | C::Concentric { .. }
                    | C::PointOnEntity { .. }
                    | C::Midpoint { .. }
                    | C::MidpointBetween { .. }
            ) && !constraint
                .refs()
                .iter()
                .any(|r| [ORIGIN, X_AXIS, Y_AXIS].contains(r))
            {
                join(
                    constraint
                        .refs()
                        .into_iter()
                        .flat_map(|r| {
                            self.sketch
                                .entity(r)
                                .map_or_else(|| vec![r], |e| e.points())
                        })
                        .collect(),
                );
            }
        }
        let mut shapes: Vec<(Uuid, Vec<Uuid>)> = Vec::new();
        let mut index: HashMap<Uuid, usize> = HashMap::new();
        for point in &self.points {
            let of = root(&parent, *point);
            let at = *index.entry(of).or_insert_with(|| {
                shapes.push((of, Vec::new()));
                shapes.len() - 1
            });
            shapes[at].1.push(*point);
        }
        shapes.into_iter().map(|(_, points)| points).collect()
    }

    /// How free `point` is horizontally and vertically.
    fn freedom(&self, point: Uuid) -> (f64, f64) {
        self.translated
            .points
            .get(&point)
            .map_or((0.0, 0.0), |h| self.remaining.point(*h))
    }

    /// Whether `point` no longer moves.
    fn holds(&self, point: Uuid) -> bool {
        let (x, y) = self.freedom(point);
        x <= HELD && y <= HELD
    }

    /// Measures the first point of each shape from the origin and its others from the nearest one that holds.
    fn positions(&mut self) {
        let mut anchors: Vec<Uuid> = Vec::new();
        let corners: HashSet<Uuid> = self
            .sketch
            .polygons
            .iter()
            .map(|(id, _)| first_corner(*id))
            .collect();
        for shape in self.shapes() {
            let (cut, kept): (Vec<Uuid>, Vec<Uuid>) =
                shape.iter().partition(|p| self.cut.contains(p));
            if !shape.iter().any(|p| self.holds(*p)) {
                let near = |p: &Uuid| self.at[p].distance(Point2D::default());
                if let Some(first) = kept
                    .iter()
                    .copied()
                    // A polygon is placed by its center.
                    .min_by(|a, b| {
                        let turns = |p| corners.contains(p);
                        (turns(a).cmp(&turns(b))).then(near(a).total_cmp(&near(b)))
                    })
                {
                    self.anchor(first, &anchors);
                }
            }
            self.place(&kept, INDEPENDENT);
            anchors.extend(kept.iter().find(|p| self.holds(**p)));
            self.place(&cut, INDEPENDENT);
        }
        // What only a weak measurement can take, the largest share first.
        let points = self.points.clone();
        self.place(&points, HELD);
        for round in self.rounds.clone() {
            self.dimension(&radius(round.id), HELD);
        }
    }

    /// Places `point` from the origin, level with or straight above one of `anchors` where the drawing is.
    fn anchor(&mut self, point: Uuid, anchors: &[Uuid]) {
        let at = self.at[&point];
        for axis in [DistanceAxis::Horizontal, DistanceAxis::Vertical] {
            let (free, off) = match axis {
                DistanceAxis::Vertical => (self.freedom(point).1, at.y),
                _ => (self.freedom(point).0, at.x),
            };
            if free < INDEPENDENT {
                continue;
            }
            let lined_up = anchors
                .iter()
                .copied()
                .filter(|_| off.abs() > MET)
                .find(|a| axis.measure(self.at[a], at) <= MET);
            self.measure(lined_up.unwrap_or(ORIGIN), point, axis, INDEPENDENT);
        }
    }

    /// Measures the freest of `points` from the nearest of them that holds, until none is free by `least`.
    fn place(&mut self, points: &[Uuid], least: f64) {
        let mut refused: HashSet<(Uuid, bool)> = HashSet::new();
        while !self.done() {
            let freest = points
                .iter()
                .flat_map(|p| {
                    let (x, y) = self.freedom(*p);
                    [(*p, false, x), (*p, true, y)]
                })
                .filter(|(p, vertical, free)| *free >= least && !refused.contains(&(*p, *vertical)))
                // The first of equals, so the order drawn decides.
                .reduce(|best, next| if next.2 > best.2 + 1e-9 { next } else { best });
            let Some((point, vertical, _)) = freest else {
                return;
            };
            let at = self.at[&point];
            let from = points
                .iter()
                .copied()
                .filter(|p| *p != point && self.holds(*p))
                .min_by(|a, b| {
                    let near = |p: &Uuid| self.at[p].distance(at);
                    near(a).total_cmp(&near(b))
                })
                .unwrap_or(ORIGIN);
            let axis = if vertical {
                DistanceAxis::Vertical
            } else {
                DistanceAxis::Horizontal
            };
            if !self.measure(from, point, axis, least) {
                refused.insert((point, vertical));
            }
        }
    }

    /// Places `point` along `axis` from `from`, which holds, by a distance or by lining it up.
    fn measure(&mut self, from: Uuid, point: Uuid, axis: DistanceAxis, least: f64) -> bool {
        let vertical = axis == DistanceAxis::Vertical;
        if axis.measure(self.at[&from], self.at[&point]) > MET {
            return self.dimension(&distance(from, point, axis), least);
        }
        let lined_up = match (from == ORIGIN, vertical) {
            (true, true) => SketchConstraint::PointOnEntity {
                point,
                entity: X_AXIS,
            },
            (true, false) => SketchConstraint::PointOnEntity {
                point,
                entity: Y_AXIS,
            },
            (false, true) => SketchConstraint::HorizontalPoints { a: from, b: point },
            (false, false) => SketchConstraint::VerticalPoints { a: from, b: point },
        };
        self.offer(lined_up, least)
    }

    /// What was added, `None` when `sketch` with it does not solve where it lies or repeats itself.
    fn finish(self, sketch: &Sketch) -> Option<DefinedRest> {
        let solved = solve_sketch(&self.sketch, None);
        let left = match solved.state? {
            ConstraintState::UnderConstrained { dof } => dof,
            ConstraintState::FullyConstrained => 0,
            ConstraintState::Redundant => return None,
        };
        let moved = solved.positions.iter().any(|(id, to)| {
            sketch
                .point_position(*id)
                .is_none_or(|from| from.distance(*to) > 10.0 * MET)
        });
        (!moved && !self.changes.is_empty()).then_some(DefinedRest {
            changes: self.changes,
            constraints: self.constraints,
            dimensions: self.dimensions,
            left,
        })
    }
}

/// The corner that sets the size and angle of polygon `id`.
const fn first_corner(id: Uuid) -> Uuid {
    polygon_part(id, PolygonPart::Corner(0))
}

const fn distance(a: Uuid, b: Uuid, axis: DistanceAxis) -> SketchConstraint {
    SketchConstraint::Distance {
        a,
        b,
        value: 0.0,
        axis,
    }
}

const fn radius(entity: Uuid) -> SketchConstraint {
    SketchConstraint::Radius { entity, value: 0.0 }
}

/// `items` grouped by equal `size`, each group in `order`, and the groups by their first.
fn classes<T: Copy>(
    mut items: Vec<T>,
    size: impl Fn(&T) -> f64,
    order: impl Fn(&T) -> usize,
) -> Vec<Vec<T>> {
    items.sort_by(|a, b| size(a).total_cmp(&size(b)));
    let mut out: Vec<Vec<T>> = Vec::new();
    for item in items {
        match out.last_mut() {
            Some(class) if size(&item) - size(&class[0]) <= MET => class.push(item),
            _ => out.push(vec![item]),
        }
    }
    for class in &mut out {
        class.sort_by_key(|item| order(item));
    }
    out.sort_by_key(|class| order(&class[0]));
    out
}

/// The point that stands for the shape of `id`, which `parent` links to it.
fn root(parent: &HashMap<Uuid, Uuid>, mut id: Uuid) -> Uuid {
    while let Some(next) = parent.get(&id) {
        id = *next;
    }
    id
}

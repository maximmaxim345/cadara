//! Where dimensions and the selection's ruler sit in the sketch, and what
//! they read. A ruler is a dimension not yet added.

use super::constrain::{evaluate, Fit};
use super::sketch_mode::SketchPick;
use modeling_module::operation::sketch::{
    axis_line, DimensionPlacement, DistanceAxis, Point2D, Sketch, SketchConstraint, SketchEntity,
};
use modeling_module::oval::{Oval, OvalPart};
use modeling_module::session_data::ConstraintKind;
use std::borrow::Cow;
use uuid::Uuid;

/// Pixels between a measured span and its dimension line.
pub const OFFSET_PX: f64 = 18.0;

/// What a dimension measures, which decides its label and its line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Measure {
    Length,
    Diameter,
    Radius,
    Angle,
}

/// A dimension's constraint with the geometry it measures.
#[derive(Debug, Clone, PartialEq)]
pub struct Ruler {
    pub constraint: SketchConstraint,
    pub measure: Measure,
    /// The shown value: a diameter for circles, degrees for angles.
    pub value: f64,
    /// Ends of the measured span, or the midpoints of the two lines of an angle.
    /// A point-line span ends at the foot of the point on the line.
    pub from: Point2D,
    pub to: Point2D,
    /// The measured points the extension lines of a length start at, beside the span of a horizontal or vertical one.
    pub anchors: (Point2D, Point2D),
    /// Whether the constraint holds half the shown value, like the radius behind a diameter.
    pub halved: bool,
    /// Where the lines of an angle meet and the direction the arc starts in, `None` otherwise.
    pub corner: Option<(Point2D, f64)>,
}

const fn midpoint(a: Point2D, b: Point2D) -> Point2D {
    Point2D::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y))
}

fn line_ends(sketch: &Sketch, id: uuid::Uuid) -> Option<(Point2D, Point2D)> {
    match sketch.entity(id)? {
        SketchEntity::Line { start, end } => {
            Some((sketch.point_position(start)?, sketch.point_position(end)?))
        }
        _ => None,
    }
}

/// Where lines `a` and `b` meet, `None` for parallel lines.
fn meet(a: (Point2D, Point2D), b: (Point2D, Point2D)) -> Option<Point2D> {
    let (da, db) = (
        (a.1.x - a.0.x, a.1.y - a.0.y),
        (b.1.x - b.0.x, b.1.y - b.0.y),
    );
    let cross = da.0.mul_add(db.1, -da.1 * db.0);
    if cross.abs() <= 1e-9 * da.0.hypot(da.1) * db.0.hypot(db.1) {
        return None;
    }
    let along = (b.0.x - a.0.x).mul_add(db.1, -(b.0.y - a.0.y) * db.0) / cross;
    Some(Point2D::new(
        along.mul_add(da.0, a.0.x),
        along.mul_add(da.1, a.0.y),
    ))
}

/// Where two lines meet, and the direction along `a` that faces its midpoint.
fn corner(a: (Point2D, Point2D), b: (Point2D, Point2D)) -> Option<(Point2D, f64)> {
    let vertex = meet(a, b)?;
    let da = (a.1.x - a.0.x, a.1.y - a.0.y);
    let middle = midpoint(a.0, a.1);
    let toward = (middle.x - vertex.x).mul_add(da.0, (middle.y - vertex.y) * da.1) >= 0.0;
    let (dx, dy) = if toward { da } else { (-da.0, -da.1) };
    Some((vertex, dy.atan2(dx)))
}

/// The ends of lines `a` and `b` an angle between them measures.
///
/// A sketch axis has its middle as far from the corner as the other line's,
/// on the side `reversed` picks for a stored angle, else on that line's side.
#[must_use]
pub fn angle_lines(
    sketch: &Sketch,
    a: Uuid,
    b: Uuid,
    reversed: Option<bool>,
) -> Option<((Point2D, Point2D), (Point2D, Point2D))> {
    let (la, lb) = (line_ends(sketch, a)?, line_ends(sketch, b)?);
    let Some(vertex) = meet(la, lb) else {
        return Some((la, lb));
    };
    let beside = |axis: (Point2D, Point2D), other: (Point2D, Point2D)| {
        let (dx, dy) = (axis.1.x - axis.0.x, axis.1.y - axis.0.y);
        let to_other = midpoint(other.0, other.1);
        let (ox, oy) = (to_other.x - vertex.x, to_other.y - vertex.y);
        let forward = reversed.map_or_else(
            || ox.mul_add(dx, oy * dy) >= 0.0,
            |reversed| {
                let (ex, ey) = (other.1.x - other.0.x, other.1.y - other.0.y);
                reversed != (ox.mul_add(ex, oy * ey) >= 0.0)
            },
        );
        let along = ox.hypot(oy).copysign(if forward { 1.0 } else { -1.0 }) / dx.hypot(dy);
        let middle = Point2D::new(along.mul_add(dx, vertex.x), along.mul_add(dy, vertex.y));
        (
            Point2D::new(middle.x - dx / 2.0, middle.y - dy / 2.0),
            Point2D::new(middle.x + dx / 2.0, middle.y + dy / 2.0),
        )
    };
    Some(match (axis_line(a).is_some(), axis_line(b).is_some()) {
        (true, false) => (beside(la, lb), lb),
        (false, true) => (la, beside(lb, la)),
        _ => (la, lb),
    })
}

/// The spans across an ellipse along its axes, each beside it on the side a value goes to, with the ends of the axis.
fn across_oval(oval: &Oval) -> [[Point2D; 4]; 2] {
    let at = |x: f64, y: f64| {
        Point2D::new(
            y.mul_add(oval.second.x, x.mul_add(oval.first.x, oval.center.x)),
            y.mul_add(oval.second.y, x.mul_add(oval.first.y, oval.center.y)),
        )
    };
    [
        [at(-1.0, 1.0), at(1.0, 1.0), at(-1.0, 0.0), at(1.0, 0.0)],
        [at(1.0, 1.0), at(1.0, -1.0), at(0.0, 1.0), at(0.0, -1.0)],
    ]
}

/// The whole ellipse with an axis from its center to the other of the points `a` and `b`.
fn oval_through(sketch: &Sketch, a: Uuid, b: Uuid) -> Option<Oval> {
    sketch.entities.iter().find_map(|(_, entity)| {
        let SketchEntity::Ellipse { center, major, .. } = entity else {
            return None;
        };
        if (*center, *major) != (a, b) && (*center, *major) != (b, a) {
            return None;
        }
        Some(OvalPart::of(sketch, entity)?.oval)
    })
}

impl Ruler {
    /// The geometry a dimensional constraint measures, `None` for other constraints.
    #[must_use]
    #[allow(clippy::too_many_lines, reason = "one arm per constraint kind")]
    pub fn of(sketch: &Sketch, constraint: &SketchConstraint) -> Option<Self> {
        let ruler = |measure, value, from, to| Self {
            constraint: constraint.clone(),
            measure,
            value,
            from,
            to,
            anchors: (from, to),
            halved: false,
            corner: None,
        };
        let across = |value: f64, [from, to, first, last]: [Point2D; 4]| Self {
            anchors: (first, last),
            halved: true,
            ..ruler(Measure::Length, 2.0 * value, from, to)
        };
        match constraint {
            SketchConstraint::Distance { a, b, value, axis } => {
                if *axis == DistanceAxis::Aligned {
                    if let Some(oval) = oval_through(sketch, *a, *b) {
                        return Some(across(*value, across_oval(&oval)[0]));
                    }
                }
                let (a, b) = (sketch.point_position(*a)?, sketch.point_position(*b)?);
                // Spans run right and down so their positive side is up and right.
                let ((from, to), anchors) = match axis {
                    DistanceAxis::Aligned => ((a, b), (a, b)),
                    DistanceAxis::Horizontal => {
                        let (left, right) = if a.x <= b.x { (a, b) } else { (b, a) };
                        let y = a.y.max(b.y);
                        (
                            (Point2D::new(left.x, y), Point2D::new(right.x, y)),
                            (left, right),
                        )
                    }
                    DistanceAxis::Vertical => {
                        let (top, bottom) = if a.y >= b.y { (a, b) } else { (b, a) };
                        let x = a.x.max(b.x);
                        (
                            (Point2D::new(x, top.y), Point2D::new(x, bottom.y)),
                            (top, bottom),
                        )
                    }
                };
                Some(Self {
                    anchors,
                    ..ruler(Measure::Length, *value, from, to)
                })
            }
            SketchConstraint::PointLineDistance { point, line, value } => {
                let p = sketch.point_position(*point)?;
                let (a, b) = line_ends(sketch, *line)?;
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let t = (p.x - a.x).mul_add(dx, (p.y - a.y) * dy) / dx.mul_add(dx, dy * dy);
                let foot = Point2D::new(t.mul_add(dx, a.x), t.mul_add(dy, a.y));
                t.is_finite()
                    .then(|| ruler(Measure::Length, *value, p, foot))
            }
            SketchConstraint::Radius { entity, value } => {
                let (_, curve) = sketch.entities.iter().find(|(i, _)| i == entity)?;
                if let Some(OvalPart { oval, .. }) = OvalPart::of(sketch, curve) {
                    return Some(if matches!(curve, SketchEntity::Ellipse { .. }) {
                        across(*value, across_oval(&oval)[1])
                    } else {
                        let (c, v) = (oval.center, oval.second);
                        let end = Point2D::new(c.x + v.x, c.y + v.y);
                        ruler(Measure::Length, *value, c, end)
                    });
                }
                let (center, circle) = match curve {
                    SketchEntity::Circle { center, .. } => (*center, true),
                    SketchEntity::Arc { center, .. } => (*center, false),
                    SketchEntity::Line { .. }
                    | SketchEntity::Ellipse { .. }
                    | SketchEntity::EllipticalArc { .. }
                    | SketchEntity::Spline { .. }
                    | SketchEntity::Curve(_)
                    | SketchEntity::Text(_)
                    | SketchEntity::Projected { .. } => return None,
                };
                let center = sketch.point_position(center)?;
                let rim = |sign: f64| {
                    let d = sign * value * std::f64::consts::FRAC_1_SQRT_2;
                    Point2D::new(center.x + d, center.y + d)
                };
                Some(if circle {
                    Self {
                        halved: true,
                        ..ruler(Measure::Diameter, 2.0 * value, rim(-1.0), rim(1.0))
                    }
                } else {
                    ruler(Measure::Radius, *value, center, rim(1.0))
                })
            }
            SketchConstraint::ArmLength { arm, value } => {
                let from = match sketch.entity(*arm)? {
                    SketchEntity::Line { start, .. } => sketch.point_position(start)?,
                    _ => return None,
                };
                let to = sketch.other_side(*arm)?.end;
                Some(ruler(Measure::Length, *value, from, to))
            }
            SketchConstraint::Angle {
                a,
                b,
                radians,
                reversed,
            } => {
                let (a, b) = angle_lines(sketch, *a, *b, Some(*reversed))?;
                Some(Self {
                    corner: corner(a, b),
                    ..ruler(
                        Measure::Angle,
                        radians.to_degrees().abs(),
                        midpoint(a.0, a.1),
                        midpoint(b.0, b.1),
                    )
                })
            }
            _ => None,
        }
    }

    /// The dimension line, `offset` beside the span for lengths and on it for radial measures.
    #[must_use]
    pub fn line(&self, offset: f64) -> (Point2D, Point2D) {
        let (dx, dy) = (self.to.x - self.from.x, self.to.y - self.from.y);
        let length = dx.hypot(dy);
        if self.measure != Measure::Length || length < 1e-12 {
            return (self.from, self.to);
        }
        let (nx, ny) = (-dy / length * offset, dx / length * offset);
        (
            Point2D::new(self.from.x + nx, self.from.y + ny),
            Point2D::new(self.to.x + nx, self.to.y + ny),
        )
    }

    /// Signed distance of `at` from the measured span, the offset that puts the line through it.
    #[must_use]
    pub fn offset_through(&self, at: Point2D) -> f64 {
        let (dx, dy) = (self.to.x - self.from.x, self.to.y - self.from.y);
        let length = dx.hypot(dy).max(1e-12);
        (at.x - self.from.x).mul_add(-dy, (at.y - self.from.y) * dx) / length
    }

    /// Dimension line and value position, at `placed` when the user put it there.
    #[must_use]
    pub fn layout(
        &self,
        placed: Option<Point2D>,
        default_offset: f64,
    ) -> ((Point2D, Point2D), Point2D) {
        let line = match (placed, self.measure) {
            (Some(at), Measure::Length) => self.line(self.offset_through(at)),
            (Some(at), Measure::Diameter | Measure::Radius) => self.aimed_at(at),
            _ => self.line(default_offset),
        };
        let arc_middle = self
            .arc(placed)
            .and_then(|arc| arc.get(arc.len() / 2).copied());
        let label = arc_middle.or(placed).unwrap_or_else(|| match self.measure {
            Measure::Length | Measure::Angle => midpoint(line.0, line.1),
            Measure::Diameter | Measure::Radius => line.1,
        });
        (line, label)
    }

    /// Where the dimension line of a length or radial measure runs on past its nearer end to a value beyond it.
    #[must_use]
    pub fn run_on(
        &self,
        placed: Option<Point2D>,
        default_offset: f64,
    ) -> Option<(Point2D, Point2D)> {
        if self.measure == Measure::Angle {
            return None;
        }
        let ((a, b), label) = self.layout(placed, default_offset);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let t = (label.x - a.x).mul_add(dx, (label.y - a.y) * dy) / dx.mul_add(dx, dy * dy);
        let foot = Point2D::new(t.mul_add(dx, a.x), t.mul_add(dy, a.y));
        if t < 0.0 {
            Some((a, foot))
        } else if t > 1.0 {
            Some((b, foot))
        } else {
            None
        }
    }

    /// The arc of an angle between its lines, through `placed` or near the closer line's midpoint.
    #[must_use]
    pub fn arc(&self, placed: Option<Point2D>) -> Option<Vec<Point2D>> {
        let (vertex, start) = self.corner?;
        let SketchConstraint::Angle { radians, .. } = self.constraint else {
            return None;
        };
        let distance = |p: Point2D| (p.x - vertex.x).hypot(p.y - vertex.y);
        let radius = placed.map_or_else(|| distance(self.from).min(distance(self.to)), distance);
        Some(
            (0..=32u8)
                .map(|i| {
                    let t = (f64::from(i) / 32.0).mul_add(radians, start);
                    Point2D::new(
                        radius.mul_add(t.cos(), vertex.x),
                        radius.mul_add(t.sin(), vertex.y),
                    )
                })
                .collect(),
        )
    }

    /// The span's middle and its unit direction, the frame placements are stored in.
    fn frame(&self) -> (Point2D, f64, f64) {
        let (dx, dy) = (self.to.x - self.from.x, self.to.y - self.from.y);
        let length = dx.hypot(dy);
        let middle = midpoint(self.from, self.to);
        if length < 1e-12 {
            (middle, 1.0, 0.0)
        } else {
            (middle, dx / length, dy / length)
        }
    }

    /// `at` relative to the measured geometry, so the value moves along with it.
    #[must_use]
    pub fn placement(&self, at: Point2D) -> DimensionPlacement {
        let (middle, ux, uy) = self.frame();
        let (x, y) = (at.x - middle.x, at.y - middle.y);
        DimensionPlacement {
            along: Some(x.mul_add(ux, y * uy)),
            across: y.mul_add(ux, -x * uy),
        }
    }

    /// The placement a creation click at `at` picks: a length keeps only its side and distance.
    #[must_use]
    pub fn click_placement(&self, at: Point2D) -> DimensionPlacement {
        let placement = self.placement(at);
        if self.measure == Measure::Length {
            DimensionPlacement {
                along: None,
                ..placement
            }
        } else {
            placement
        }
    }

    /// The sketch point of a placement from [`Self::placement`], at the span's middle without `along`.
    #[must_use]
    pub fn placed_at(&self, placement: DimensionPlacement) -> Point2D {
        let (middle, ux, uy) = self.frame();
        let along = placement.along.unwrap_or(0.0);
        Point2D::new(
            placement.across.mul_add(-uy, along.mul_add(ux, middle.x)),
            placement.across.mul_add(ux, along.mul_add(uy, middle.y)),
        )
    }

    /// Length of the measured span.
    #[must_use]
    pub fn span(&self) -> f64 {
        self.from.distance(self.to)
    }

    /// A radial dimension line turned to point at `at`.
    fn aimed_at(&self, at: Point2D) -> (Point2D, Point2D) {
        let center = if self.measure == Measure::Diameter {
            midpoint(self.from, self.to)
        } else {
            self.from
        };
        let radius = (self.to.x - center.x).hypot(self.to.y - center.y);
        let (dx, dy) = (at.x - center.x, at.y - center.y);
        let length = dx.hypot(dy);
        if length < 1e-12 {
            return (self.from, self.to);
        }
        let rim = |sign: f64| {
            Point2D::new(
                (sign * radius * dx / length) + center.x,
                (sign * radius * dy / length) + center.y,
            )
        };
        if self.measure == Measure::Diameter {
            (rim(-1.0), rim(1.0))
        } else {
            (center, rim(1.0))
        }
    }

    /// The constraint with `shown`, a value as the ruler displays it.
    #[must_use]
    pub fn constraint_with(&self, shown: f64) -> SketchConstraint {
        let mut constraint = self.constraint.clone();
        match &mut constraint {
            SketchConstraint::PointLineDistance { value, .. }
            | SketchConstraint::ArmLength { value, .. } => *value = shown,
            SketchConstraint::Distance { value, .. } | SketchConstraint::Radius { value, .. } => {
                *value = if self.halved { shown / 2.0 } else { shown };
            }
            SketchConstraint::Angle { radians, .. } => {
                *radians = radians.signum() * shown.to_radians();
            }
            _ => {}
        }
        constraint
    }
}

/// The dimension offset `id` shows, from the middle of its top source to its copy, its constraint naming the offset.
#[must_use]
pub fn of_offset(sketch: &Sketch, id: Uuid) -> Option<Ruler> {
    let (from, to) = sketch.offset_span(id)?;
    let value = from.distance(to);
    Some(Ruler {
        constraint: SketchConstraint::Distance {
            a: id,
            b: id,
            value,
            axis: DistanceAxis::Aligned,
        },
        measure: Measure::Length,
        value,
        from,
        to,
        anchors: (from, to),
        halved: false,
        corner: None,
    })
}

/// The ruler of stored dimension `id` on the geometry moved to `preview`
/// points and radii, measured from it when the dimension is driven.
#[must_use]
pub fn of_dimension(
    sketch: &Sketch,
    id: Uuid,
    constraint: &SketchConstraint,
    preview: &[(Uuid, Point2D)],
    radii: &[(Uuid, f64)],
) -> Option<Ruler> {
    of_stored(&moved(sketch, preview, radii), id, constraint)
}

/// The ruler of stored dimension `id`, measured from the geometry when it is driven.
#[must_use]
pub fn of_stored(sketch: &Sketch, id: Uuid, constraint: &SketchConstraint) -> Option<Ruler> {
    if sketch.is_driven(id) {
        Ruler::of(sketch, &constraint.measured(sketch)?)
    } else {
        Ruler::of(sketch, constraint)
    }
}

/// The sketch with its points moved to `preview` and its circles and ellipses to `radii`.
#[must_use]
pub fn moved<'a>(
    sketch: &'a Sketch,
    preview: &[(Uuid, Point2D)],
    radii: &[(Uuid, f64)],
) -> Cow<'a, Sketch> {
    if preview.is_empty() && radii.is_empty() {
        return Cow::Borrowed(sketch);
    }
    let mut moved = sketch.clone();
    for (id, point) in &mut moved.points {
        if let Some((_, pos)) = preview.iter().find(|(i, _)| i == id) {
            point.pos = *pos;
        }
    }
    for (id, entity) in &mut moved.entities {
        if let (Some(radius), Some((_, r))) = (
            entity.saved_radius_mut(),
            radii.iter().find(|(i, _)| i == id),
        ) {
            *radius = *r;
        }
    }
    Cow::Owned(moved)
}

/// `constraint` measuring along the axis a value placed at `at` picks, for a distance between two points.
#[must_use]
pub fn placed_axis(
    sketch: &Sketch,
    constraint: &SketchConstraint,
    at: Point2D,
) -> SketchConstraint {
    let SketchConstraint::Distance { a, b, axis, .. } = constraint else {
        return constraint.clone();
    };
    let on_line = sketch.entities.iter().any(|(_, e)| {
        matches!(e, SketchEntity::Line { start, end } if (start, end) == (a, b) || (start, end) == (b, a))
    });
    let (Some(pa), Some(pb)) = (sketch.point_position(*a), sketch.point_position(*b)) else {
        return constraint.clone();
    };
    let placed = if on_line || sketch.measures_radius(constraint) {
        DistanceAxis::Aligned
    } else {
        DistanceAxis::placed(pa, pb, at)
    };
    if placed == *axis {
        return constraint.clone();
    }
    SketchConstraint::Distance {
        a: *a,
        b: *b,
        value: placed.measure(pa, pb),
        axis: placed,
    }
}

/// The dimension `picks` define for the Dimension constraint, if complete.
#[must_use]
pub fn dimension_for(sketch: &Sketch, picks: &[SketchPick]) -> Option<Ruler> {
    let Fit::Complete(constraints) = evaluate(ConstraintKind::Dimension, sketch, picks) else {
        return None;
    };
    let [constraint] = constraints.as_slice() else {
        return None;
    };
    Ruler::of(sketch, constraint)
}

/// The dimension the Dimension tool's `picks` complete, measured the way a value placed at the
/// `cursor` measures it, with where that value goes while it waits for its placement.
#[must_use]
pub fn waiting(
    sketch: &Sketch,
    picks: &[SketchPick],
    cursor: Option<Point2D>,
) -> Option<(Ruler, Option<Point2D>)> {
    let ruler = dimension_for(sketch, picks)?;
    match cursor {
        Some(at) => {
            Ruler::of(sketch, &placed_axis(sketch, &ruler.constraint, at)).map(|r| (r, Some(at)))
        }
        None => Some((ruler, None)),
    }
}

/// The ruler of a dimensionable selection, unless that dimension exists.
#[must_use]
pub fn measure(sketch: &Sketch, selection: &[SketchPick]) -> Option<Ruler> {
    dimension_for(sketch, selection).filter(|r| !sketch.has_equivalent(&r.constraint))
}

use super::{
    conflicts, input, problem, reserved,
    wire::{Axis, Measure, Relation},
    Change, Constraint as C, Editor, Entity, Error, Target, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::{
    operation::{
        sketch::DistanceAxis,
        sketch_commit::{add_constraints, driven_dimension, AddError, Adding},
        sketch_solve::{line_between, touches_inside},
    },
    session_data::ConstraintKind as Kind,
};
use texts::untranslated;
use uuid::Uuid;

impl Editor<'_> {
    pub(super) fn point_or_origin(&self, t: &Target) -> Result<Uuid, Error> {
        match t.id() {
            Some(ORIGIN) => Ok(ORIGIN),
            _ => self.point(t),
        }
    }

    pub(super) fn line_or_axis(&self, t: &Target) -> Result<Uuid, Error> {
        match t.id() {
            Some(axis @ (X_AXIS | Y_AXIS)) => Ok(axis),
            _ => self.line(t),
        }
    }

    fn line(&self, t: &Target) -> Result<Uuid, Error> {
        let id = self.entity(t)?;
        matches!(self.shown.entity(id), Some(Entity::Line { .. }))
            .then_some(id)
            .ok_or_else(|| {
                input(untranslated(
                    "This relation takes a line where another entity is given.",
                ))
            })
    }
    fn round(&self, t: &Target) -> Result<Uuid, Error> {
        let id = self.entity(t)?;
        matches!(
            self.shown.entity(id),
            Some(Entity::Circle { .. } | Entity::Arc { .. })
        )
        .then_some(id)
        .ok_or_else(|| {
            input(untranslated(
                "This relation takes a circle or an arc where another entity is given.",
            ))
        })
    }

    fn point_pair(&self, a: &Target, b: &Target) -> Result<[Uuid; 2], Error> {
        let pair = [self.point_or_origin(a)?, self.point_or_origin(b)?];
        (pair[0] != pair[1]).then_some(pair).ok_or_else(|| {
            input(untranslated(
                "The two points are the same. Name two different ones.",
            ))
        })
    }

    fn tangent(&self, a: &Target, b: &Target) -> Result<C, Error> {
        enum Operand {
            Line(Uuid),
            Curve(Uuid),
        }
        use Operand::{Curve, Line};

        // Spline tangency can add handles. Accept only cases that need one constraint.
        let operand = |t: &Target| {
            if let Some(axis @ (X_AXIS | Y_AXIS)) = t.id() {
                return Ok(Line(axis));
            }
            let id = self.entity(t)?;
            match self.shown.entity(id) {
                Some(Entity::Line { .. }) => Ok(Line(id)),
                Some(
                    Entity::Circle { .. }
                    | Entity::Arc { .. }
                    | Entity::Ellipse { .. }
                    | Entity::EllipticalArc { .. },
                ) => Ok(Curve(id)),
                _ => Err(input(untranslated("tangent takes lines, circles, arcs, ellipses and elliptical arcs. A spline takes it at its ends only."))),
            }
        };
        // Store the line first, as the desktop does regardless of pick order.
        let (a, b) = match (operand(a)?, operand(b)?) {
            (Line(a) | Curve(a), Curve(b)) | (Curve(b), Line(a)) => (a, b),
            (Line(_), Line(_)) => {
                return Err(input(untranslated(
                    "Two lines cannot be tangent. Use parallel or collinear, or give a curve.",
                )))
            }
        };
        Ok(C::Tangent {
            a,
            b,
            internal: touches_inside(self.shown, a, b),
        })
    }

    #[allow(clippy::too_many_lines, reason = "one arm per supported relation")]
    fn relation(&self, r: &Relation) -> Result<(Kind, C), Error> {
        Ok(match r {
            Relation::Horizontal { line } => (
                Kind::Horizontal,
                C::Horizontal {
                    line: self.line(line)?,
                },
            ),
            Relation::Vertical { line } => (
                Kind::Vertical,
                C::Vertical {
                    line: self.line(line)?,
                },
            ),
            Relation::HorizontalPoints { a, b } => {
                let [a, b] = self.point_pair(a, b)?;
                let constraint = line_between(self.shown, a, b)
                    .map_or(C::HorizontalPoints { a, b }, |line| C::Horizontal { line });
                (Kind::Horizontal, constraint)
            }
            Relation::VerticalPoints { a, b } => {
                let [a, b] = self.point_pair(a, b)?;
                let constraint = line_between(self.shown, a, b)
                    .map_or(C::VerticalPoints { a, b }, |line| C::Vertical { line });
                (Kind::Vertical, constraint)
            }
            Relation::Coincident { a, b } => (
                Kind::Coincident,
                C::Coincident {
                    a: self.point_or_origin(a)?,
                    b: self.point_or_origin(b)?,
                },
            ),
            Relation::Parallel { a, b } => (
                Kind::Parallel,
                C::Parallel {
                    a: self.line_or_axis(a)?,
                    b: self.line_or_axis(b)?,
                },
            ),
            Relation::Perpendicular { a, b } => (
                Kind::Perpendicular,
                C::Perpendicular {
                    a: self.line_or_axis(a)?,
                    b: self.line_or_axis(b)?,
                },
            ),
            Relation::Collinear { a, b } => (
                Kind::Collinear,
                C::Collinear {
                    a: self.line_or_axis(a)?,
                    b: self.line_or_axis(b)?,
                },
            ),
            Relation::EqualLength { a, b } => (
                Kind::Equal,
                C::EqualLength {
                    a: self.line(a)?,
                    b: self.line(b)?,
                },
            ),
            Relation::EqualDistance { a, b } => {
                let a = self.point_pair(&a[0], &a[1])?;
                let b = self.point_pair(&b[0], &b[1])?;
                if a == b || a == [b[1], b[0]] {
                    return Err(input(untranslated(
                        "Both distances are between the same two points.",
                    )));
                }
                (Kind::Equal, C::EqualDistance { a, b })
            }
            Relation::EqualRadius { a, b } => (
                Kind::Equal,
                C::EqualRadius {
                    a: self.round(a)?,
                    b: self.round(b)?,
                },
            ),
            Relation::Concentric { a, b } => (
                Kind::Concentric,
                C::Concentric {
                    a: self.round(a)?,
                    b: self.round(b)?,
                },
            ),
            Relation::Tangent { a, b } => (Kind::Tangent, self.tangent(a, b)?),
            Relation::Symmetric { a, b, axis } => {
                let [a, b] = self.point_pair(a, b)?;
                let axis = self.line_or_axis(axis)?;
                (Kind::Symmetric, C::Symmetric { a, b, axis })
            }
            Relation::MidpointBetween { point, a, b } => {
                let [a, b] = self.point_pair(a, b)?;
                let point = self.point_or_origin(point)?;
                if point == a || point == b {
                    return Err(input(untranslated(
                        "The point has to be another one than the two it lies between.",
                    )));
                }
                let midpoint = line_between(self.shown, a, b).map_or(
                    C::MidpointBetween { point, a, b },
                    |line| C::Midpoint { point, line },
                );
                (Kind::Midpoint, midpoint)
            }
            Relation::Midpoint { point, line } => (
                Kind::Midpoint,
                C::Midpoint {
                    point: self.point_or_origin(point)?,
                    line: self.line(line)?,
                },
            ),
            Relation::PointOnEntity { point, entity } => (
                Kind::Coincident,
                C::PointOnEntity {
                    point: self.point_or_origin(point)?,
                    entity: self.line_or_axis(entity).or_else(|_| self.round(entity))?,
                },
            ),
            Relation::Fix { geometry } => (
                Kind::Fix,
                C::Fix {
                    geometry: self.point(geometry).or_else(|_| self.entity(geometry))?,
                },
            ),
            Relation::Distance {
                a,
                b,
                axis,
                distance_mm,
            } => (
                Kind::Dimension,
                C::Distance {
                    a: self.point_or_origin(a)?,
                    b: self.point_or_origin(b)?,
                    axis: match axis {
                        Axis::Aligned => DistanceAxis::Aligned,
                        Axis::Horizontal => DistanceAxis::Horizontal,
                        Axis::Vertical => DistanceAxis::Vertical,
                    },
                    value: *distance_mm,
                },
            ),
            Relation::Radius { entity, radius_mm } => (
                Kind::Dimension,
                C::Radius {
                    entity: self.round(entity)?,
                    value: *radius_mm,
                },
            ),
            Relation::PointLineDistance {
                point,
                line,
                distance_mm,
            } => (
                Kind::Dimension,
                C::PointLineDistance {
                    point: self.point_or_origin(point)?,
                    line: self.line_or_axis(line)?,
                    value: *distance_mm,
                },
            ),
            Relation::Angle {
                a,
                b,
                angle_deg,
                reversed,
            } => (
                Kind::Dimension,
                C::Angle {
                    a: self.line_or_axis(a)?,
                    b: self.line_or_axis(b)?,
                    radians: angle_deg.to_radians(),
                    reversed: *reversed,
                },
            ),
        })
    }

    pub(super) fn constrain(&self, r: &Relation) -> Result<Vec<Change>, Error> {
        let (kind, relation) = self.relation(r)?;
        let refs = relation.refs();
        if matches!(refs.as_slice(), [a, b] if a == b) || refs.iter().copied().all(reserved) {
            return Err(input(untranslated("A relation needs two different entities, at least one of them drawn in the sketch.")));
        }
        let adding = add_constraints(
            self.shown,
            kind,
            vec![relation],
            None,
            kind == Kind::Dimension,
        )
        .map_err(|e| match e {
            AddError::OnMirrorLine(point) => {
                let message = texts::untranslated(
                    "A point held on the mirror line can only mirror onto itself.",
                );
                Error::Design(format!("{message} {point}"))
            }
            AddError::TooLarge => Error::TooLarge,
            AddError::Conflicts(ids) => conflicts(&ids),
            _ => problem(texts::untranslated(
                "The relation is already implied or the sketch is inconsistent.",
            )),
        })?;
        let Adding::Constrains {
            mut changes,
            added: Some(added),
        } = adding
        else {
            return Err(problem(texts::untranslated("This relation would keep or release another constraint. Edit that constraint explicitly.")));
        };
        // The desktop gives each new constraint a random id. Bind it to the
        // operation seed for deterministic replay by the host.
        for change in &mut changes {
            if let Change::AddConstraint { id, .. } = change {
                if *id != added {
                    return Err(Error::Invalid);
                }
                *id = self.seed;
            }
        }
        Ok(changes)
    }

    /// Adds a dimension that measures without holding anything.
    pub(super) fn driven(&self, measure: &Measure) -> Result<Vec<Change>, Error> {
        // The number only fills the relation. The dimension takes what it measures below.
        let relation = match measure.clone() {
            Measure::Distance { a, b, axis } => Relation::Distance {
                a,
                b,
                axis,
                distance_mm: 1.,
            },
            Measure::PointLineDistance { point, line } => Relation::PointLineDistance {
                point,
                line,
                distance_mm: 1.,
            },
            Measure::Radius { entity } => Relation::Radius {
                entity,
                radius_mm: 1.,
            },
            Measure::Angle { a, b, reversed } => Relation::Angle {
                a,
                b,
                angle_deg: 1.,
                reversed,
            },
        };
        let unmeasured = || {
            input(untranslated("There is nothing to measure between these. Name two different items, at least one of them drawn in the sketch."))
        };
        let (_, relation) = self.relation(&relation)?;
        let refs = relation.refs();
        if matches!(refs.as_slice(), [a, b] if a == b) || refs.iter().copied().all(reserved) {
            return Err(unmeasured());
        }
        let measured = relation.measured(self.shown).ok_or_else(unmeasured)?;
        if self.shown.has_equivalent(&measured) {
            return Err(problem(texts::untranslated(
                "The sketch already has a dimension of this.",
            )));
        }
        let mut changes = driven_dimension(self.shown, &measured, None).ok_or_else(|| {
            problem(texts::untranslated(
                "The sketch does not define this measure yet. Use constrain to add a driving dimension.",
            ))
        })?;
        // As in constrain, the id must not be random.
        for change in &mut changes {
            if let Change::AddConstraint { id, .. }
            | Change::SetDriven { id, .. }
            | Change::PlaceDimension { id, .. } = change
            {
                *id = self.seed;
            }
        }
        Ok(changes)
    }
}

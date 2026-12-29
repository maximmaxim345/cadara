use super::{
    conflicts, problem,
    wire::{Axis, Relation},
    Change, Constraint as C, Editor, Entity, Error, Target,
};
use modeling_module::{
    operation::{
        sketch::DistanceAxis,
        sketch_commit::{add_constraints, AddError, Adding},
    },
    session_data::ConstraintKind as Kind,
};
use uuid::Uuid;

impl Editor<'_> {
    fn line(&self, t: &Target) -> Result<Uuid, Error> {
        let id = self.entity(t)?;
        matches!(self.shown.entity(id), Some(Entity::Line { .. }))
            .then_some(id)
            .ok_or(Error::Invalid)
    }
    fn round(&self, t: &Target) -> Result<Uuid, Error> {
        let id = self.entity(t)?;
        matches!(
            self.shown.entity(id),
            Some(Entity::Circle { .. } | Entity::Arc { .. })
        )
        .then_some(id)
        .ok_or(Error::Invalid)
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
            Relation::Coincident { a, b } => (
                Kind::Coincident,
                C::Coincident {
                    a: self.point(a)?,
                    b: self.point(b)?,
                },
            ),
            Relation::Parallel { a, b } => (
                Kind::Parallel,
                C::Parallel {
                    a: self.line(a)?,
                    b: self.line(b)?,
                },
            ),
            Relation::Perpendicular { a, b } => (
                Kind::Perpendicular,
                C::Perpendicular {
                    a: self.line(a)?,
                    b: self.line(b)?,
                },
            ),
            Relation::Collinear { a, b } => (
                Kind::Collinear,
                C::Collinear {
                    a: self.line(a)?,
                    b: self.line(b)?,
                },
            ),
            Relation::EqualLength { a, b } => (
                Kind::Equal,
                C::EqualLength {
                    a: self.line(a)?,
                    b: self.line(b)?,
                },
            ),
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
            Relation::Midpoint { point, line } => (
                Kind::Midpoint,
                C::Midpoint {
                    point: self.point(point)?,
                    line: self.line(line)?,
                },
            ),
            Relation::PointOnEntity { point, entity } => (
                Kind::Coincident,
                C::PointOnEntity {
                    point: self.point(point)?,
                    entity: self.line(entity).or_else(|_| self.round(entity))?,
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
                    a: self.point(a)?,
                    b: self.point(b)?,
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
                    point: self.point(point)?,
                    line: self.line(line)?,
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
                    a: self.line(a)?,
                    b: self.line(b)?,
                    radians: angle_deg.to_radians(),
                    reversed: *reversed,
                },
            ),
        })
    }

    pub(super) fn constrain(&self, r: &Relation) -> Result<Vec<Change>, Error> {
        let (kind, relation) = self.relation(r)?;
        if matches!(&relation.refs()[..],[a,b] if a==b) {
            return Err(Error::Invalid);
        }
        let adding = add_constraints(
            self.shown,
            kind,
            vec![relation],
            None,
            kind == Kind::Dimension,
        )
        .map_err(|e| match e {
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
}

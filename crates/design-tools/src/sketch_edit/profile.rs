//! A round profile is an ordinary circle and three independently editable constraints.
use super::{
    formula, id, input, length, problem, unique, wire, Change, Constraint, Editor, Entity, Error,
    Expression, Input, PersistentData, Point2D, SketchPoint, Target, Unit, ORIGIN,
};
use modeling_module::operation::{sketch::DistanceAxis, sketch_solve::typed_moves, Operation};
use serde_json::{json, Value};
use texts::untranslated;
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Axis {
    X,
    Y,
}

fn no_coordinate() -> Error {
    input(untranslated("set_coordinate takes a constraint that holds a point across or up from the origin of the sketch. Read them with sketch."))
}

impl Axis {
    const fn alignment(self, point: Uuid, reference: Uuid) -> Constraint {
        match self {
            Self::X => Constraint::VerticalPoints {
                a: point,
                b: reference,
            },
            Self::Y => Constraint::HorizontalPoints {
                a: point,
                b: reference,
            },
        }
    }

    // At zero the alignment is a real snap. A zero driving length cannot
    // represent it, and two snaps keep the coordinates separately editable.
    const fn constraint(self, point: Uuid, offset: f64) -> Constraint {
        if offset == 0. {
            return self.alignment(point, ORIGIN);
        }
        Constraint::Distance {
            a: ORIGIN,
            b: point,
            value: offset.abs(),
            axis: match self {
                Self::X => DistanceAxis::Horizontal,
                Self::Y => DistanceAxis::Vertical,
            },
        }
    }

    fn measured(constraint: &Constraint) -> Result<(Self, Uuid), Error> {
        let (axis, a, b) = match *constraint {
            Constraint::Distance {
                a,
                b,
                axis: DistanceAxis::Horizontal,
                ..
            }
            | Constraint::VerticalPoints { a, b } => (Self::X, a, b),
            Constraint::Distance {
                a,
                b,
                axis: DistanceAxis::Vertical,
                ..
            }
            | Constraint::HorizontalPoints { a, b } => (Self::Y, a, b),
            _ => return Err(no_coordinate()),
        };
        match (a, b) {
            (ORIGIN, point) | (point, ORIGIN) => Ok((axis, point)),
            _ => Err(no_coordinate()),
        }
    }
}

// Sketch distances are positive. Their side comes from the point's position.
// Keep the signed input's magnitude linked to the same parameters.
fn coordinate(
    part: &PersistentData,
    value: &wire::Coordinate,
) -> Result<(f64, Option<Expression>), Error> {
    let text = match value {
        wire::Coordinate::Millimeters(mm) => return Ok((*mm, None)),
        wire::Coordinate::Expression(text) => text,
    };
    let (mm, expression) = formula(part, text, Unit::Millimeter)?;
    if !wire::coordinate(mm) {
        return Err(input(untranslated(
            "The expression gives a position beyond 1000000 mm.",
        )));
    }
    if expression.is_plain() {
        return Ok((mm, None));
    }
    if mm == 0. {
        return Err(problem(untranslated(
            "A coordinate formula must stay on one side of the origin. Use a numeric zero for an axis alignment.",
        )));
    }
    let distance = if mm < 0. {
        expression.negated()
    } else {
        expression
    };
    Ok((mm, Some(distance)))
}

/// A center stays editable on both axes, including at the origin.
pub(super) struct Center {
    pub(super) pos: Point2D,
    x_formula: Option<Expression>,
    y_formula: Option<Expression>,
}

impl Center {
    pub(super) fn new(
        part: &PersistentData,
        x: &wire::Coordinate,
        y: &wire::Coordinate,
    ) -> Result<Self, Error> {
        let (x, x_formula) = coordinate(part, x)?;
        let (y, y_formula) = coordinate(part, y)?;
        Ok(Self {
            pos: Point2D::new(x, y),
            x_formula,
            y_formula,
        })
    }

    pub(super) fn constrain(
        self,
        center: Uuid,
        [x_id, y_id]: [Uuid; 2],
        changes: &mut Vec<Change>,
        expressions: &mut Vec<(Input, Option<Expression>)>,
    ) {
        for (axis, id, mm, expression) in [
            (Axis::X, x_id, self.pos.x, self.x_formula),
            (Axis::Y, y_id, self.pos.y, self.y_formula),
        ] {
            changes.push(Change::AddConstraint {
                id,
                constraint: axis.constraint(center, mm),
            });
            if mm == 0. {
                changes.push(Change::SetAutomatic {
                    id,
                    snapped: Some(center),
                });
            }
            if expression.is_some() {
                expressions.push((Input::Dimension(id), expression));
            }
        }
    }
}

// Construction circles and round profiles both display a diameter.
pub(super) fn diameter(expression: Option<Expression>) -> Option<Expression> {
    expression
        .filter(|e| !e.is_plain())
        .map(|r| Expression::new(format!("({}) * 2", r.text), r.units))
}

/// Reconstruct a polygon or slot from its recorded literal dimensions.
///
/// This does not solve a sketch or authorize edits. Use [`super::plan`]
/// to place a profile or evaluate parameter expressions.
///
/// # Errors
/// Returns an error for an invalid seed, a formula, unsupported geometry or
/// a size outside the command limits.
pub fn profile_changes(edit: &wire::Edit, seed: Uuid) -> Result<Vec<Change>, Error> {
    use wire::{Coordinate::Millimeters as Position, Edit, Length::Millimeters as Size};
    if seed.is_nil() || super::reserved(seed) || !edit.valid() {
        return Err(Error::Invalid);
    }
    let builder = super::Profile { seed };
    let part = PersistentData::default();
    let (changes, _) = match edit {
        Edit::RegularPolygon {
            x_mm: Position(_),
            y_mm: Position(_),
            radius_mm: Size(_),
            ..
        } => builder.regular_polygon(&part, edit, &mut Vec::new())?,
        Edit::Slot {
            x_mm: Position(_),
            y_mm: Position(_),
            width_mm: Size(_),
            spacing_mm: Size(_),
            ..
        } => builder.slot(&part, edit, &mut Vec::new())?,
        _ => return Err(Error::Invalid),
    };
    Ok(changes)
}

impl Editor<'_> {
    pub(super) fn round_profile(
        &self,
        part: &PersistentData,
        [x, y]: [&wire::Coordinate; 2],
        radius: &wire::Length,
        expressions: &mut Vec<(Input, Option<Expression>)>,
    ) -> Result<(Vec<Change>, Value), Error> {
        let position = Center::new(part, x, y)?;
        let (radius, radius_formula) = length(part, radius)?;
        if !wire::length(2. * radius) {
            return Err(input(untranslated("The profile would reach beyond 1000000 mm from the origin of the sketch, or is smaller than 0.001 mm.")));
        }

        let center = self.seed;
        let mut next = self.profile().sub_ids();
        let (circle, x_id, y_id, radius_id) = (next(), next(), next(), next());
        let mut changes = vec![
            Change::AddPoint {
                id: center,
                point: SketchPoint {
                    pos: position.pos,
                    fixed: false,
                },
            },
            Change::AddEntity {
                id: circle,
                entity: Entity::Circle { center, radius },
            },
        ];
        position.constrain(center, [x_id, y_id], &mut changes, expressions);
        changes.push(Change::AddConstraint {
            id: radius_id,
            constraint: Constraint::Radius {
                entity: circle,
                value: radius,
            },
        });
        if let Some(formula) = diameter(radius_formula) {
            expressions.push((Input::Dimension(radius_id), Some(formula)));
        }
        Ok((
            changes,
            json!({
                "center":center, "circle":circle, "x_constraint":x_id, "y_constraint":y_id,
                "radius_constraint":radius_id,
            }),
        ))
    }

    pub(super) fn set_coordinate(
        &self,
        part: &PersistentData,
        constraint: &Target,
        offset: &wire::Coordinate,
        replace_expression: bool,
        expressions: &mut Vec<(Input, Option<Expression>)>,
    ) -> Result<(Uuid, Vec<Change>), Error> {
        let id = id(constraint)?;
        let old = unique(&self.stored.constraints, id)?;
        if self.stored.is_driven(id) || self.stored.fillet_owning(id).is_some() {
            return Err(input(untranslated("This dimension only measures, or belongs to a sketch fillet, so it holds no position.")));
        }
        let (axis, point) = Axis::measured(old)?;
        // A distance and a snap can share an ID and axis across edits. Require
        // the same relation in the build, allowing its evaluated value to differ.
        unique(&self.shown.constraints, id)?;
        if self.shown.is_driven(id) || self.shown.equivalent(old) != Some(id) {
            return Err(Error::Stale);
        }
        let mut pos = self.coordinate_point(point)?;
        let (mm, expression) = coordinate(part, offset)?;
        let input = Input::Dimension(id);
        let linked = self.step.formula(&input).is_some();
        if linked && expression.is_none() && !replace_expression {
            return Err(problem(untranslated(
                "This coordinate has a formula. Set replace_expression or edit its expression.",
            )));
        }
        // The solver takes the side of every distance from the current point
        // order. Moving this point first can reverse its other dimensions.
        let current = match axis {
            Axis::X => &mut pos.x,
            Axis::Y => &mut pos.y,
        };
        let crosses =
            mm != 0. && (*current == 0. || current.is_sign_negative() != mm.is_sign_negative());
        // A formula holds the distance alone, so the side has to be the same too.
        if let Some(formula) = expression.as_ref().filter(|_| !crosses) {
            if self.holds(part, input, formula) {
                return Err(problem(super::super::part_edit::STORED));
            }
        }
        if linked || expression.is_some() {
            expressions.push((input, expression));
        }
        let mut changes = if crosses {
            *current = mm;
            self.change_side(id, axis, point, pos)?
        } else {
            Vec::new()
        };
        if matches!(old, Constraint::Distance { .. }) && mm != 0. {
            // Keep the original endpoint order and hence the label orientation.
            changes.push(Change::SetConstraintValue {
                id,
                value: mm.abs(),
            });
        } else {
            if !matches!(old, Constraint::Distance { .. }) && mm == 0. {
                return Err(Error::Invalid);
            }
            changes.extend([
                Change::SetConstraint {
                    id,
                    constraint: axis.constraint(point, mm),
                },
                Change::SetAutomatic {
                    id,
                    snapped: (mm == 0.).then_some(point),
                },
            ]);
        }
        Ok((id, changes))
    }

    // Across an axis the origin distance alone would keep the old sign.
    // Solve the signed target as a single-axis alignment in a scratch sketch.
    // Only the solved moves carry over, never the temporary reference.
    fn change_side(
        &self,
        id: Uuid,
        axis: Axis,
        point: Uuid,
        pos: Point2D,
    ) -> Result<Vec<Change>, Error> {
        let mut trial = self.shown.clone();
        trial
            .points
            .push((self.seed, SketchPoint { pos, fixed: true }));
        trial.apply_change(Change::SetConstraint {
            id,
            constraint: axis.alignment(point, self.seed),
        });
        let mut moves = typed_moves(&trial);
        let destination = moves
            .iter_mut()
            .find_map(|change| match change {
                Change::MovePoint { id, pos } if *id == point => Some(pos),
                _ => None,
            })
            .ok_or(Error::Invalid)?;
        match axis {
            Axis::X => destination.x = pos.x,
            Axis::Y => destination.y = pos.y,
        }
        Ok(moves)
    }
}

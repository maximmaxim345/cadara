//! A slot with editable center spacing and width, two walls and equal semicircular caps.
use super::{
    input, length, problem, profile::Center, solve_sketch, wire, Change, Constraint,
    ConstraintState, Edit, Error, Expression, Input, Parameter, Point2D, Profile, Sketch,
    SketchPoint,
};
use modeling_module::operation::{sketch::DistanceAxis, sketch_slot::Slot, Operation};
use serde_json::{json, Value};
use texts::untranslated;
use uuid::Uuid;

const fn point(id: Uuid, pos: Point2D) -> Change {
    Change::AddPoint {
        id,
        point: SketchPoint { pos, fixed: false },
    }
}

// When the walls are very short compared to the caps, the solver can lose
// rank at the tangencies. Other geometry in the sketch can still be free.
pub(super) fn check_slot(changes: &[Change]) -> Result<(), Error> {
    let mut slot = Sketch::default();
    for change in changes {
        slot.apply_change(change.clone());
    }
    if solve_sketch(&slot, None).state != Some(ConstraintState::FullyConstrained) {
        return Err(problem(texts::untranslated(
            "The solver cannot fully constrain this slot. Try increasing the center spacing or reducing the width.",
        )));
    }
    Ok(())
}

impl Profile {
    pub(super) fn slot(
        &self,
        scope: &[Parameter],
        edit: &Edit,
        expressions: &mut Vec<(Input, Option<Expression>)>,
    ) -> Result<(Vec<Change>, Value), Error> {
        let Edit::Slot {
            x_mm,
            y_mm,
            spacing_mm,
            width_mm,
            vertical,
            ..
        } = edit
        else {
            return Err(Error::Invalid);
        };
        let center = Center::new(scope, x_mm, y_mm)?;
        let (spacing, spacing_formula) = length(scope, spacing_mm)?;
        let (width, width_formula) = length(scope, width_mm)?;
        let radius = width / 2.;
        let Point2D { x, y } = center.pos;
        // Bound both walls and the two outer tips, including when reconstructing
        // the outline without the rest of the sketch.
        let (start, offset) = if *vertical { (y, x) } else { (x, y) };
        if !wire::coordinate(start - radius)
            || !wire::coordinate(start + spacing + radius)
            || !wire::coordinate(offset.abs() + radius)
        {
            return Err(input(untranslated("The profile would reach beyond 1000000 mm from the origin of the sketch, or is smaller than 0.001 mm.")));
        }
        let opposite = if *vertical {
            Point2D::new(x, y + spacing)
        } else {
            Point2D::new(x + spacing, y)
        };
        let mut next = self.sub_ids();
        let (first, second) = (self.seed, next());
        let mut changes = vec![point(first, center.pos), point(second, opposite)];
        let along = if *vertical { (0., 1.) } else { (1., 0.) };
        let centers = [(first, center.pos), (second, opposite)];
        let slot = Slot::around(centers, along, radius, &mut changes, &mut next);
        let (x_id, y_id) = (next(), next());
        center.constrain(first, [x_id, y_id], &mut changes, expressions);
        let (alignment, along, across) = if *vertical {
            (
                Constraint::VerticalPoints {
                    a: first,
                    b: second,
                },
                DistanceAxis::Vertical,
                DistanceAxis::Horizontal,
            )
        } else {
            (
                Constraint::HorizontalPoints {
                    a: first,
                    b: second,
                },
                DistanceAxis::Horizontal,
                DistanceAxis::Vertical,
            )
        };
        changes.push(Change::AddConstraint {
            id: next(),
            constraint: alignment,
        });
        // Measure the full width across the first cap, so expressions and numeric
        // edits both use the same distance the user sees.
        let (spacing_id, width_id) = (next(), next());
        for (id, a, b, axis, value, expression) in [
            (spacing_id, first, second, along, spacing, spacing_formula),
            (
                width_id,
                slot.corners[0],
                slot.corners[3],
                across,
                width,
                width_formula,
            ),
        ] {
            changes.push(Change::AddConstraint {
                id,
                constraint: Constraint::Distance { a, b, value, axis },
            });
            if let Some(formula) = expression.filter(|e| !e.is_plain()) {
                expressions.push((Input::Dimension(id), Some(formula)));
            }
        }
        Ok((
            changes,
            json!({
                "center":first, "second_center":second, "points":slot.corners,
                "lines":slot.walls, "arcs":slot.caps,
                "x_constraint":x_id, "y_constraint":y_id,
                "spacing_constraint":spacing_id, "width_constraint":width_id,
            }),
        ))
    }
}

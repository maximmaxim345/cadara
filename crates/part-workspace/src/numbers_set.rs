//! The numbers a change of a part set, for its line in History.

use modeling_module::expression::Units;
use modeling_module::number::{Number, Unit};
use modeling_module::operation::sketch::{Sketch, SketchConstraint};
use modeling_module::operation::sketch_commit::constraint_value;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use workspace::NumbersSet;
use workspace_kit::numbers_set::{listed, number_set, parameter_set, Table};

/// The numbers that differ in the part `data` between the views `before` and `after` a change.
pub fn numbers_set(before: &ProjectView, after: &ProjectView, data: DataId) -> Option<NumbersSet> {
    let was = before.open_data_by_id::<ModelingModule>(data)?.persistent;
    let is = after.open_data_by_id::<ModelingModule>(data)?.persistent;
    let units = is.units();
    let outer_was = model_cache::outer_parameters(before, data);
    let outer_is = model_cache::outer_parameters(after, data);
    let parameter = parameter_set(
        units,
        Table {
            own: was.parameters(),
            reads: &was.parameter_reads(&outer_was, None),
        },
        Table {
            own: is.parameters(),
            reads: &is.parameter_reads(&outer_is, None),
        },
    );
    if parameter.is_some() {
        return parameter;
    }
    let old = |id| was.steps().iter().find(|step| step.id == id);
    let mut changed = is
        .steps()
        .iter()
        .filter(|step| old(step.id).is_none_or(|old| old != *step));
    let (Some(step), None) = (changed.next(), changed.next()) else {
        return None;
    };
    let (to, _) = is.resolved(step, &outer_is);
    let from = old(step.id).map(|old| was.resolved(old, &outer_was).0);
    let from = from.as_ref().map(|step| &step.operation);
    let numbers = match (&to.operation, from) {
        (ModelingOperation::Sketch(sketch), Some(ModelingOperation::Sketch(old))) => {
            sketch_numbers(units, old, sketch)
        }
        (ModelingOperation::Sketch(_), _) => Vec::new(),
        (operation, from) => Number::of(operation)
            .iter()
            .filter_map(|number| {
                let old = from.and_then(|from| number.get(from));
                number_set(
                    units,
                    number.unit(),
                    number.label(),
                    old,
                    number.get(operation)?,
                )
            })
            .collect(),
    };
    listed(&numbers).map(NumbersSet::Of)
}

/// How far the sketch sits from its plane and its one changed dimension. Several changed
/// dimensions would read alike, so none of them is named.
fn sketch_numbers(units: Units, from: &Sketch, sketch: &Sketch) -> Vec<String> {
    let old = |id| {
        from.constraints
            .iter()
            .find(|(i, _)| *i == id)
            .and_then(|(_, constraint)| constraint_value(constraint))
    };
    let dimensions: Vec<String> = sketch
        .constraints
        .iter()
        .filter_map(|(id, constraint)| {
            let (from, to) = (old(*id)?, constraint_value(constraint)?);
            let (label, unit, shown): (_, _, fn(f64) -> f64) = match constraint {
                SketchConstraint::Angle { .. } => {
                    ("Angle", Unit::Degree, |radians| radians.abs().to_degrees())
                }
                // As its dimension in the sketch shows it.
                _ if sketch.shows_diameter(*id) => {
                    (Number::Diameter.label(), Unit::Millimeter, |value| {
                        value * 2.0
                    })
                }
                SketchConstraint::Radius { .. } => ("Radius", Unit::Millimeter, |value| value),
                _ => ("Dimension", Unit::Millimeter, |value| value),
            };
            number_set(units, unit, label, Some(shown(from)), shown(to))
        })
        .collect();
    let offset = number_set(
        units,
        Unit::Millimeter,
        "Offset",
        Some(from.plane.offset()),
        sketch.plane.offset(),
    );
    let dimensions = if dimensions.len() == 1 {
        dimensions
    } else {
        Vec::new()
    };
    offset.into_iter().chain(dimensions).collect()
}

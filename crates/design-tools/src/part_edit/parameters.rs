use super::{
    id, json, problem, Edit, Error, Expression, PersistentData, Target, Tx, Unit, Units, Uuid,
    Value,
};
use modeling_module::expression::{parameter_literal, Parameter, Values};
use modeling_module::persistent_data::{Fitted, TypedNote};
use modeling_module::tool::parameters::ParameterTool;
use module::DataSection;

pub fn quantity(values: &Values<'_>, p: &Parameter) -> Result<(Unit, f64), Error> {
    [Unit::Factor, Unit::Millimeter, Unit::Degree]
        .into_iter()
        .find_map(|unit| {
            let value = p.expression.evaluate_with(unit, values).ok()?;
            value.is_finite().then_some((unit, value))
        })
        .ok_or_else(|| {
            problem(texts::untranslated(
                "Check parameter units, names and circular references.",
            ))
        })
}

/// What the reply says about an expression that older steps do not read as given.
fn reported(given: &Parameter, fitted: Fitted, result: &mut Value) {
    if fitted.expression.text != given.expression.text {
        result["stored_expression"] = json!(fitted.expression.text);
    }
    let note = match fitted.note {
        None => return,
        Some(TypedNote::Stored { .. }) => {
            texts::untranslated("Steps that use this parameter take a size, so its unit was added.")
        }
        Some(TypedNote::Converted { .. }) => texts::untranslated(
            "Steps that use this parameter read it in another unit, so the number was converted.",
        ),
        Some(TypedNote::ReadAs { units, instead, .. }) => {
            result["read_in"] = json!(units);
            result["alternative"] = json!(instead);
            texts::untranslated(
                "Steps that use this parameter read the plain number in other units.",
            )
        }
        Some(TypedNote::Size { value, unit }) => {
            result["read_in"] = json!([unit]);
            result["alternative"] = json!(value.to_string());
            texts::untranslated("Steps that use this parameter expect a plain number in this unit.")
        }
        Some(TypedNote::PlainOnly) => {
            texts::untranslated("Some formulas take only a number without a unit here.")
        }
    };
    result["note"] = json!(note);
}

/// Check that the parameters `after` an edit of the one called `id` keep the kinds of values they
/// had `before`, in sizes parts can have.
///
/// `typed` are those after the edit as they were given: a plain number stored with the unit older
/// steps read it in still is one.
pub fn check_values(
    before: &[Parameter],
    after: &[Parameter],
    typed: &[Parameter],
    id: Uuid,
) -> Result<(), Error> {
    let old_values = Values::new(before);
    let new_values = Values::new(after);
    let typed_values = Values::new(typed);
    for p in after {
        let old = before.iter().find(|old| old.id == p.id);
        let was = old.and_then(|old| quantity(&old_values, old).ok());
        // One that was broken before can stay so.
        if was.is_none() && p.id != id {
            continue;
        }
        let (unit, value) = quantity(&new_values, p)?;
        let as_typed = typed.iter().find(|typed| typed.id == p.id);
        let as_typed = as_typed.and_then(|p| Some(quantity(&typed_values, p).ok()?.0));
        if was.is_some_and(|(old, _)| old != unit && Some(old) != as_typed)
            || (was != Some((unit, value)) && unit.size_refusal(value).is_some())
        {
            return Err(Error::Invalid);
        }
    }
    Ok(())
}

pub(super) fn edit(
    part: &PersistentData,
    edit: &Edit,
    seed: Uuid,
) -> Result<(Uuid, Vec<Tx>, Value), Error> {
    let params = part.parameters();
    let get = |target: &Target| {
        let wanted = id(target)?;
        let mut matching = params.iter().filter(|p| p.id == wanted);
        let parameter = matching.next().ok_or(Error::Stale)?;
        if matching.next().is_some() {
            return Err(Error::Invalid);
        }
        Ok(parameter)
    };
    // A command writes in millimeters and degrees whatever the document shows.
    let set = |id, name: &str, expression: &str| Parameter {
        id,
        name: name.to_owned(),
        expression: Expression::new(expression, Units::default()),
    };
    let tool = ParameterTool::new(part, &[], None);
    let mut given = None;
    let mut save = |parameter: Parameter| {
        given = Some(parameter.clone());
        tool.save(Some(parameter), None)
    };
    let (id, writes) = match edit {
        Edit::AddParameter { name, expression } => {
            if params.iter().any(|p| p.id == seed) {
                return Err(Error::Invalid);
            }
            (seed, save(set(seed, name, expression)))
        }
        Edit::EditParameter {
            parameter,
            expression,
        } => {
            let p = get(parameter)?;
            let typed = set(p.id, &p.name, expression);
            if tool.holds(&typed) {
                return Err(problem(super::STORED));
            }
            (p.id, save(typed))
        }
        Edit::RenameParameter { parameter, name } => {
            let p = get(parameter)?;
            let renamed = (p.name.clone(), name.clone());
            (p.id, tool.save(None, Some(renamed)))
        }
        Edit::RemoveParameter { parameter } => {
            let p = get(parameter)?;
            // The dialog leaves the uses of a parameter without a value unresolved, a command
            // breaks no formula.
            parameter_literal(&p.name, params).ok_or(Error::Invalid)?;
            let writes = tool.delete(&p.name).map_err(|_| Error::TooLarge)?;
            (p.id, Ok(writes))
        }
        _ => return Err(Error::Invalid),
    };
    let writes = writes.map_err(|_| Error::Invalid)?.into_persistent();
    // What a command may do is narrower than in the panel: no parameter changes what it measures
    // and none that has a value loses it.
    let mut next = part.clone();
    for tx in &writes {
        next.apply(tx.clone());
    }
    let mut typed = next.parameters().clone();
    let mut result = json!({"object": id});
    if let Some(given) = given {
        reported(&given, tool.fitted(&given), &mut result);
        typed.set(given);
    }
    check_values(params, next.parameters(), &typed, id)?;
    Ok((id, writes, result))
}

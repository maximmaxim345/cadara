use super::{id, problem, Edit, Error, Expression, PersistentData, Target, Tx, Unit, Units, Uuid};
use modeling_module::expression::{parameter_literal, Parameter, Values};
use modeling_module::tool::parameters::ParameterTool;
use module::DataSection;

fn quantity(values: &Values<'_>, p: &Parameter) -> Result<(Unit, f64), Error> {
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

pub(super) fn edit(
    part: &PersistentData,
    edit: &Edit,
    seed: Uuid,
) -> Result<(Uuid, Vec<Tx>), Error> {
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
    // A command writes in millimeters and degrees whatever the document shows, and stores the
    // expression as given, since the host matches both against the request.
    let set = |id, name: &str, expression: &str| Parameter {
        id,
        name: name.to_owned(),
        expression: Expression::new(expression, Units::default()),
    };
    let tool = ParameterTool::new(part, &[], None);
    let (id, writes) = match edit {
        Edit::AddParameter { name, expression } => {
            if params.iter().any(|p| p.id == seed) {
                return Err(Error::Invalid);
            }
            (seed, tool.save(Some(set(seed, name, expression)), None))
        }
        Edit::EditParameter {
            parameter,
            expression,
        } => {
            let p = get(parameter)?;
            (p.id, tool.save(Some(set(p.id, &p.name, expression)), None))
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
    let old_values = Values::new(params);
    let new_values = Values::new(next.parameters());
    for p in next.parameters().iter() {
        let old = params.iter().find(|old| old.id == p.id);
        let before = old.and_then(|old| quantity(&old_values, old).ok());
        if before.is_none() && p.id != id {
            continue;
        }
        let (unit, value) = quantity(&new_values, p)?;
        if before.is_some_and(|(old, _)| old != unit)
            || (before != Some((unit, value)) && unit.size_refusal(value).is_some())
        {
            return Err(Error::Invalid);
        }
    }
    Ok((id, writes))
}

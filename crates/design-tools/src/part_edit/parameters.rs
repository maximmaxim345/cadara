use super::{id, problem, Edit, Error, Expression, PersistentData, Target, Tx, Unit, Units, Uuid};
use modeling_module::expression::{parameter_literal, valid_name, Parameter, Values};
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
    let available = |name: &str| valid_name(name) && !params.iter().any(|p| p.name == name);
    let (id, tx) = match edit {
        Edit::AddParameter { name, expression } => {
            if !available(name) || params.iter().any(|p| p.id == seed) {
                return Err(Error::Invalid);
            }
            (
                seed,
                Tx::SetParameter(Parameter {
                    id: seed,
                    name: name.clone(),
                    expression: Expression::new(expression.clone(), Units::default()),
                }),
            )
        }
        Edit::EditParameter {
            parameter,
            expression,
        } => {
            let mut p = get(parameter)?.clone();
            p.expression = Expression::new(expression.clone(), Units::default());
            (p.id, Tx::SetParameter(p))
        }
        Edit::RenameParameter { parameter, name } => {
            let p = get(parameter)?;
            if !available(name) || !part.may_replace_parameter(&p.name, name) {
                return Err(Error::Invalid);
            }
            (
                p.id,
                Tx::RenameParameter {
                    from: p.name.clone(),
                    to: name.clone(),
                },
            )
        }
        Edit::RemoveParameter { parameter } => {
            let p = get(parameter)?;
            let literal = parameter_literal(&p.name, params).ok_or(Error::Invalid)?;
            if !part.may_replace_parameter(&p.name, &literal) {
                return Err(Error::TooLarge);
            }
            (
                p.id,
                Tx::DeleteParameter {
                    name: p.name.clone(),
                    value: Some(literal),
                    settled: None,
                },
            )
        }
        _ => return Err(Error::Invalid),
    };
    let writes = part.settled(vec![tx]);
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

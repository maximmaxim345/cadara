//! Edits of a part's parameters: adding, changing, renaming and deleting them.
//!
//! [`name_refusal`] and [`value_refusal`] say why a typed row can't be saved, for a table of a part
//! or of an assembly. [`ParameterTool`] writes the changes of a part.

use super::Writes;
use crate::expression::{self, Expression, ExpressionError, Parameter, Units};
use crate::number::Unit;
use crate::persistent_data::{Fitted, ModelingTransaction, ParameterReads, PersistentData, Step};
use uuid::Uuid;

texts::area!(words, "parameters");

/// Why a parameter can't have a name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NameRefusal {
    #[error("{}", words::parameters_name_missing())]
    Missing,
    #[error("{}", words::parameters_name_is_unit(.0))]
    IsUnit(String),
    #[error("{}", words::parameters_name_malformed())]
    Malformed,
    #[error("{}", words::parameters_name_taken(.0))]
    Taken(String),
    /// The expressions reading the parameter of this name would get too long.
    #[error("{}", words::parameters_name_too_long(.0))]
    TooLong(String),
}

/// Why a parameter can't have a value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValueRefusal {
    #[error("{}", words::parameters_value_missing())]
    Missing,
    #[error("{0}")]
    Fails(ExpressionError),
    /// It is too large, in the words of its unit.
    #[error("{0}")]
    TooLarge(&'static str),
}

/// Why the parameter of this name stays: the expressions reading it would get too long with its
/// value in its place.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", words::parameters_stays(.0))]
pub struct Stays(pub String);

/// A row of a parameter table as typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypedRow<'a> {
    /// The parameter's name before, `None` for a new one.
    pub original: Option<&'a str>,
    pub name: &'a str,
    pub expression: &'a str,
    pub units: Units,
}

/// Why the parameter `original` of `own`, or a new one, can't be named `name`.
#[must_use]
pub fn name_refusal(own: &[Parameter], original: Option<&str>, name: &str) -> Option<NameRefusal> {
    if name.is_empty() {
        Some(NameRefusal::Missing)
    } else if expression::is_unit(name) {
        Some(NameRefusal::IsUnit(name.to_owned()))
    } else if !expression::valid_name(name) {
        Some(NameRefusal::Malformed)
    } else if original != Some(name) && own.iter().any(|p| p.name == name) {
        Some(NameRefusal::Taken(name.to_owned()))
    } else {
        None
    }
}

/// Why `row`, whose name is fine, can't have its value in the table `own`, which also reads
/// `outer`. The formulas read the parameters as `reads` says.
#[must_use]
pub fn value_refusal(
    own: &[Parameter],
    outer: &[Parameter],
    row: TypedRow<'_>,
    reads: &ParameterReads,
) -> Option<ValueRefusal> {
    if row.expression.is_empty() {
        return Some(ValueRefusal::Missing);
    }
    let mut candidate = saved_table(own, row);
    let shown: Vec<Parameter> = outer
        .iter()
        .filter(|p| candidate.iter().all(|c| c.name != p.name))
        .cloned()
        .collect();
    candidate.extend(shown);
    if let Err(e) = expression::parameter_value(row.name, &candidate) {
        return Some(ValueRefusal::Fails(e));
    }
    let original = own.iter().find(|p| Some(p.name.as_str()) == row.original);
    if original.is_some_and(|p| p.expression.text == row.expression) {
        return None;
    }
    let saved = candidate.iter().find(|p| p.name == row.name)?;
    let unit = reads.unit_in_place(row.original, saved, &candidate);
    size_refusal(saved, &candidate, unit).map(ValueRefusal::TooLarge)
}

/// The parameters of `own` as they are after saving `row`.
fn saved_table(own: &[Parameter], row: TypedRow<'_>) -> Vec<Parameter> {
    let mut parameters: Vec<Parameter> = own
        .iter()
        .filter(|p| Some(p.name.as_str()) != row.original)
        .cloned()
        .collect();
    parameters.push(Parameter {
        id: Uuid::nil(),
        name: row.name.to_owned(),
        expression: Expression::new(row.expression, row.units),
    });
    // Save sets the value under the old name before renaming every reference, including its own.
    if let Some(original) = row.original.filter(|name| *name != row.name) {
        for parameter in &mut parameters {
            let text = &mut parameter.expression.text;
            *text = expression::replace_name(text, original, row.name);
        }
    }
    parameters
}

/// Why `parameter`, which reads as a `unit`, takes no value as long as it has in `scope`, `None`
/// when it does.
#[must_use]
pub fn size_refusal(
    parameter: &Parameter,
    scope: &[Parameter],
    unit: Option<Unit>,
) -> Option<&'static str> {
    let unit = unit?;
    unit.size_refusal(parameter.expression.evaluate(unit, scope).ok()?)
}

/// The parameters of a part.
#[derive(Debug, Clone, Copy)]
pub struct ParameterTool<'a> {
    data: &'a PersistentData,
    outer: &'a [Parameter],
    draft: Option<&'a Step>,
}

impl<'a> ParameterTool<'a> {
    /// The parameters of `data`, whose formulas also read `outer`, those of the assembly around the
    /// part. `draft` is the step open in a dialog, whose formulas count in place of its step's.
    #[must_use]
    pub const fn new(
        data: &'a PersistentData,
        outer: &'a [Parameter],
        draft: Option<&'a Step>,
    ) -> Self {
        Self { data, outer, draft }
    }

    /// Whether the expressions of the part and of the open dialog may take `to` in place of the
    /// parameter `from`, none getting too long.
    #[must_use]
    pub fn may_replace(&self, from: &str, to: &str) -> bool {
        self.data.may_replace_parameter(from, to)
            && self
                .draft
                .is_none_or(|draft| draft.may_replace_parameter(from, to))
    }

    /// The expression to store for `parameter` as typed into its row, which older steps read as
    /// it is meant, and what to say about it.
    #[must_use]
    pub fn fitted(&self, parameter: &Parameter) -> Fitted {
        self.data.fitting(parameter, self.outer, self.draft)
    }

    /// Whether the row of `parameter` shows its expression already, also stored in other units.
    #[must_use]
    pub fn holds(&self, parameter: &Parameter) -> bool {
        let same = |p: &&Parameter| p.id == parameter.id && p.name == parameter.name;
        self.data.parameters().iter().find(same).is_some_and(|p| {
            let reads = self.data.parameter_reads(self.outer, self.draft);
            let shown = reads.shown_in(parameter.expression.units).text(p);
            shown == parameter.expression.text
        })
    }

    /// Adds or changes the parameter `set` as typed, then renames the parameter `renamed.0` to
    /// `renamed.1`, with what the sketches reading them settle on.
    ///
    /// The value is stored as older steps read it ([`Self::fitted`]), and not again when its row
    /// shows it already ([`Self::holds`]). Whether it is a good one is
    /// up to the caller, who asks [`value_refusal`] about a typed one.
    ///
    /// # Errors
    /// When a new parameter or the renamed one can't have its name.
    pub fn save(
        &self,
        set: Option<Parameter>,
        renamed: Option<(String, String)>,
    ) -> Result<Writes, NameRefusal> {
        let own = self.data.parameters();
        let mut changes = Vec::new();
        if let Some(set) = set {
            let known = own.iter().any(|p| p.id == set.id && p.name == set.name);
            if let Some(refusal) = name_refusal(own, None, &set.name).filter(|_| !known) {
                return Err(refusal);
            }
            if !self.holds(&set) {
                let expression = self.fitted(&set).expression;
                changes.push(ModelingTransaction::SetParameter(Parameter {
                    expression,
                    ..set
                }));
            }
        }
        if let Some((from, to)) = renamed {
            // The name it has already is taken, as one of any other parameter.
            if let Some(refusal) = name_refusal(own, None, &to) {
                return Err(refusal);
            }
            if !self.may_replace(&from, &to) {
                return Err(NameRefusal::TooLong(from));
            }
            changes.push(ModelingTransaction::RenameParameter { from, to });
        }
        Ok(self.settled(changes))
    }

    /// The value [`Self::delete`] puts where the parameter `name` was used, `None` for one
    /// without a value.
    ///
    /// # Errors
    /// When an expression would get too long with the value in it.
    pub fn stand_in(&self, name: &str) -> Result<Option<String>, Stays> {
        let scope = self.data.parameters().scoped(self.outer);
        let value = expression::parameter_literal(name, &scope);
        if value.as_ref().is_some_and(|value| {
            expression::check_name(value).is_err() || !self.may_replace(name, value)
        }) {
            return Err(Stays(name.to_owned()));
        }
        Ok(value)
    }

    /// Deletes the parameter `name`, putting its value where it was used, with what the sketches
    /// reading it settle on. One without a value leaves its uses unresolved.
    ///
    /// # Errors
    /// When [`Self::stand_in`] refuses it.
    pub fn delete(&self, name: &str) -> Result<Writes, Stays> {
        let value = self.stand_in(name)?;
        Ok(self.settled(vec![ModelingTransaction::DeleteParameter {
            name: name.to_owned(),
            value,
            settled: None,
        }]))
    }

    fn settled(&self, changes: Vec<ModelingTransaction>) -> Writes {
        super::expressions::edits(self.data, false, changes)
    }
}

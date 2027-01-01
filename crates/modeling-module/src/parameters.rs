//! The parameter table of a part or assembly.

use crate::expression::{self, Expression, Parameter, ParameterOverrides, Units, Values};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// The named values a document's numbers read, in the order they were added.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Parameters(Vec<Parameter>);

impl std::ops::Deref for Parameters {
    type Target = [Parameter];

    fn deref(&self) -> &[Parameter] {
        &self.0
    }
}

impl Parameters {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Sets the expression of the parameter with the same name, else adds it, under another
    /// id derived from its own while that one is taken.
    pub fn set(&mut self, mut parameter: Parameter) {
        if let Some(slot) = self.0.iter_mut().find(|p| p.name == parameter.name) {
            slot.expression = parameter.expression;
        } else {
            while self.0.iter().any(|p| p.id == parameter.id) {
                parameter.id = expression::next_id(parameter.id);
            }
            self.0.push(parameter);
        }
    }

    /// Renames `from` and the uses of it in the table, `false` when `to` can't name a new parameter.
    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        if !expression::valid_name(to) || self.0.iter().any(|p| p.name == to) {
            return false;
        }
        for parameter in &mut self.0 {
            if parameter.name == from {
                parameter.name = to.to_string();
            }
            parameter.expression.text =
                expression::replace_name(&parameter.expression.text, from, to);
        }
        true
    }

    /// Sets the expression of each parameter `overrides` holds one for.
    pub fn apply_overrides(&mut self, overrides: &ParameterOverrides) {
        for parameter in &mut self.0 {
            if let Some(expression) = overrides.get(&parameter.id) {
                parameter.expression = expression.clone();
            }
        }
    }

    pub fn delete(&mut self, name: &str) {
        self.0.retain(|p| p.name != name);
    }

    pub fn expressions_mut(&mut self) -> impl Iterator<Item = &mut Expression> {
        self.0.iter_mut().map(|p| &mut p.expression)
    }

    /// `name` and the parameters reading it directly or through others.
    #[must_use]
    pub fn readers(&self, name: &str) -> Vec<String> {
        let mut readers: HashMap<String, Vec<&str>> = HashMap::new();
        for parameter in &self.0 {
            for read in expression::names(&parameter.expression.text) {
                readers.entry(read).or_default().push(&parameter.name);
            }
        }
        let mut using = vec![name.to_string()];
        let mut seen = HashSet::from([name]);
        let mut at = 0;
        while let Some(read) = using.get(at) {
            let more = readers.get(read).into_iter().flatten();
            let more: Vec<String> = more
                .filter(|reader| seen.insert(**reader))
                .map(|reader| (*reader).to_string())
                .collect();
            using.extend(more);
            at += 1;
        }
        using
    }

    /// These parameters, then those of `outer` that none of them hides.
    #[must_use]
    pub fn scoped<'a>(&'a self, outer: &[Parameter]) -> Cow<'a, [Parameter]> {
        if outer.is_empty() {
            return Cow::Borrowed(&self.0);
        }
        let own: HashSet<&str> = self.0.iter().map(|p| p.name.as_str()).collect();
        let hidden = |p: &&Parameter| own.contains(p.name.as_str());
        Cow::Owned(
            self.0
                .iter()
                .chain(outer.iter().filter(|p| !hidden(p)))
                .cloned()
                .collect(),
        )
    }

    /// The table as its values, so names inside it read this table wherever it is used.
    #[must_use]
    pub fn as_outer(&self) -> Vec<Parameter> {
        self.outer_rows(|_| true)
    }

    /// The parameters among `names` as their values, like [`Self::as_outer`].
    #[must_use]
    pub fn as_outer_of(&self, names: &[String]) -> Vec<Parameter> {
        self.outer_rows(|name| names.iter().any(|n| n == name))
    }

    fn outer_rows(&self, keep: impl Fn(&str) -> bool) -> Vec<Parameter> {
        let values = Values::new(&self.0);
        self.0
            .iter()
            .filter(|p| keep(&p.name))
            .map(|p| {
                values.read_inside(&p.name).map_or_else(
                    || p.clone(),
                    |value| Parameter {
                        id: p.id,
                        name: p.name.clone(),
                        expression: Expression::new(value, Units::default()),
                    },
                )
            })
            .collect()
    }
}

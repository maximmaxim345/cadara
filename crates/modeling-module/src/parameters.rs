//! The parameter table of a part or assembly.

use crate::expression::{self, Expression, Parameter};
use serde::{Deserialize, Serialize};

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

    /// Replaces the parameter with the same name, else adds it.
    pub fn set(&mut self, parameter: Parameter) {
        if let Some(slot) = self.0.iter_mut().find(|p| p.name == parameter.name) {
            *slot = parameter;
        } else {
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

    pub fn delete(&mut self, name: &str) {
        self.0.retain(|p| p.name != name);
    }

    pub fn expressions_mut(&mut self) -> impl Iterator<Item = &mut Expression> {
        self.0.iter_mut().map(|p| &mut p.expression)
    }

    /// `name` and the parameters reading it directly or through others.
    #[must_use]
    pub fn readers(&self, name: &str) -> Vec<String> {
        let mut using = vec![name.to_string()];
        loop {
            let more: Vec<String> = self
                .0
                .iter()
                .filter(|p| !using.contains(&p.name))
                .filter(|p| {
                    expression::names(&p.expression.text)
                        .iter()
                        .any(|n| using.contains(n))
                })
                .map(|p| p.name.clone())
                .collect();
            if more.is_empty() {
                return using;
            }
            using.extend(more);
        }
    }
}

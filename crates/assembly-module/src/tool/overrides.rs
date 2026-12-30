//! The parameters of a placed part as one instance sets them.

use crate::assembly::{AssemblyTransaction, Instance, InstanceChange};
use modeling_module::expression::{
    Expression, ExpressionError, Parameter, ParameterOverrides, Units,
};
use modeling_module::persistent_data::{Fitted, PersistentData};
use uuid::Uuid;

/// Why an instance can't set a parameter to a value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OverrideRefusal {
    /// The value does not evaluate, or is of another kind than the part's own.
    #[error("{0}")]
    Value(ExpressionError),
    /// It is too large, in the words of its unit.
    #[error("{0}")]
    TooLarge(&'static str),
}

/// The parameters of the part an instance places, each of which it can set for itself.
#[derive(Debug, Clone, Copy)]
pub struct OverrideTool<'a> {
    part: &'a PersistentData,
    outer: &'a [Parameter],
    instance: &'a Instance,
}

impl<'a> OverrideTool<'a> {
    /// The overrides of `instance`, which places `part`. Its formulas also read `outer`, the
    /// parameters of the assembly around a part made in it.
    #[must_use]
    pub const fn new(
        part: &'a PersistentData,
        outer: &'a [Parameter],
        instance: &'a Instance,
    ) -> Self {
        Self {
            part,
            outer,
            instance,
        }
    }

    /// `parameter` of the part as typed for this instance, which older steps read as it is meant,
    /// and what to say about it.
    #[must_use]
    pub fn fitted(&self, parameter: &Parameter, typed: Expression) -> Fitted {
        let typed = Parameter {
            expression: typed,
            ..parameter.clone()
        };
        let part = self.part.overridden(&self.instance.overrides);
        part.fitting(&typed, self.outer, None)
    }

    /// Whether the parameter `id` can take `expression` beside the other overrides.
    ///
    /// # Errors
    /// When it does not evaluate, reads itself or is another kind of value than the part's own.
    pub fn check(&self, id: Uuid, expression: &Expression) -> Result<(), OverrideRefusal> {
        let others = &self.instance.overrides;
        self.part
            .check_override(id, expression, others, self.outer)
            .map_err(OverrideRefusal::Value)
    }

    /// Whether the value of `expression` in place of the parameter `id` is one parts can have.
    ///
    /// # Errors
    /// When it is too large, or does not evaluate in the unit its readers take it in.
    pub fn check_size(&self, id: Uuid, expression: &Expression) -> Result<(), OverrideRefusal> {
        let mut tried = self.instance.overrides.clone();
        tried.insert(id, expression.clone());
        let tried = self.part.overridden(&tried);
        let reads = tried.parameter_reads(self.outer, None);
        let Some(set) = tried.parameters().iter().find(|p| p.id == id) else {
            return Ok(());
        };
        let Some(unit) = reads.unit_in_place(Some(&set.name), set, reads.scope()) else {
            return Ok(());
        };
        let value = set.expression.evaluate(unit, reads.scope());
        let value = value.map_err(OverrideRefusal::Value)?;
        let refusal = unit.size_refusal(value);
        refusal.map_or(Ok(()), |refusal| Err(OverrideRefusal::TooLarge(refusal)))
    }

    /// The overrides without that of the parameter `id`, which follows the part again.
    #[must_use]
    pub fn reset(&self, id: Uuid) -> ParameterOverrides {
        let mut overrides = self.instance.overrides.clone();
        overrides.remove(&id);
        overrides
    }

    /// The overrides with `expression` for the parameter `id`, which [`Self::check`] and
    /// [`Self::check_size`] ask about.
    #[must_use]
    pub fn with(&self, id: Uuid, expression: Expression) -> ParameterOverrides {
        let mut overrides = self.instance.overrides.clone();
        overrides.insert(id, expression);
        overrides
    }

    /// The overrides with what `text` typed in `units` into the field of the parameter `id` sets.
    /// An empty text and the text the field shows for the part's own value follow the part again,
    /// and the text it shows for the value set keeps that. A parameter the part no longer has
    /// loses its override.
    ///
    /// # Errors
    /// When the text can't stand for the parameter.
    pub fn typed(
        &self,
        id: Uuid,
        text: &str,
        units: Units,
    ) -> Result<ParameterOverrides, OverrideRefusal> {
        let text = text.trim();
        let reset = self.reset(id);
        let Some(own) = self.part.parameters().iter().find(|p| p.id == id) else {
            return Ok(reset);
        };
        let shown = |parameter: &Parameter, overrides: &ParameterOverrides| {
            let part = self.part.overridden(overrides);
            let reads = part.parameter_reads(self.outer, None).shown_in(units);
            reads.text(parameter)
        };
        if text.is_empty() || shown(own, &reset) == text {
            return Ok(reset);
        }
        let set = &self.instance.overrides;
        if let Some(stored) = set.get(&id) {
            let stored = Parameter {
                expression: stored.clone(),
                ..own.clone()
            };
            if shown(&stored, set) == text {
                return Ok(set.clone());
            }
        }
        let expression = self.fitted(own, Expression::new(text, units)).expression;
        self.check(id, &expression)?;
        if set.get(&id) != Some(&expression) {
            match self.check_size(id, &expression) {
                // The check before found that it has a value.
                Ok(()) | Err(OverrideRefusal::Value(_)) => {}
                Err(refusal) => return Err(refusal),
            }
        }
        Ok(self.with(id, expression))
    }

    /// The edit giving the instance `overrides`, none when it has them.
    #[must_use]
    pub fn set(&self, overrides: ParameterOverrides) -> Vec<AssemblyTransaction> {
        if overrides == self.instance.overrides {
            return Vec::new();
        }
        vec![AssemblyTransaction::EditInstance {
            id: self.instance.id,
            change: InstanceChange::SetOverrides(overrides),
        }]
    }
}

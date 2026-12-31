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

    fn own(&self, id: Uuid) -> Option<&'a Parameter> {
        self.part.parameters().iter().find(|p| p.id == id)
    }

    fn without(&self, id: Uuid) -> ParameterOverrides {
        let mut overrides = self.instance.overrides.clone();
        overrides.remove(&id);
        overrides
    }

    /// The overrides without that of the parameter `id`, which follows the part again. The
    /// override of a parameter the part no longer has always goes.
    ///
    /// # Errors
    /// When the part's own formula would read itself through another override.
    pub fn reset(&self, id: Uuid) -> Result<ParameterOverrides, OverrideRefusal> {
        let set = self.instance.overrides.contains_key(&id);
        if let Some(own) = self.own(id).filter(|_| set) {
            // Any other fault of the part's own formula is the part's, with or without a reset.
            if let Err(refusal @ OverrideRefusal::Value(ExpressionError::Cycle(_))) =
                self.check(id, &own.expression)
            {
                return Err(refusal);
            }
        }
        Ok(self.without(id))
    }

    /// The overrides with `expression` for the parameter `id`, which [`Self::check`] and
    /// [`Self::check_size`] ask about. The part's own formula is no override, so the parameter
    /// follows the part, as one the part no longer has.
    #[must_use]
    pub fn with(&self, id: Uuid, expression: Expression) -> ParameterOverrides {
        let mut overrides = self.without(id);
        if self.own(id).is_some_and(|own| own.expression != expression) {
            overrides.insert(id, expression);
        }
        overrides
    }

    /// What the field of the parameter `id` shows in `units` for the part's own value.
    #[must_use]
    pub fn own_text(&self, id: Uuid, units: Units) -> Option<String> {
        let part = self.part.overridden(&self.without(id));
        let reads = part.parameter_reads(self.outer, None).shown_in(units);
        self.own(id).map(|own| reads.text(own))
    }

    /// The overrides with what `text` typed in `units` into the field of the parameter `id` sets.
    /// An empty text and the text the field shows for the part's own value reset it, and the text
    /// it shows for the value set keeps that.
    ///
    /// # Errors
    /// When the text can't stand for the parameter, or it can't be reset.
    pub fn typed(
        &self,
        id: Uuid,
        text: &str,
        units: Units,
    ) -> Result<ParameterOverrides, OverrideRefusal> {
        let text = text.trim();
        let Some(own) = self.own(id).filter(|_| !text.is_empty()) else {
            return self.reset(id);
        };
        if self.own_text(id, units).as_deref() == Some(text) {
            return self.reset(id);
        }
        let set = &self.instance.overrides;
        if let Some(stored) = set.get(&id) {
            let stored = Parameter {
                expression: stored.clone(),
                ..own.clone()
            };
            let part = self.part.overridden(set);
            let reads = part.parameter_reads(self.outer, None).shown_in(units);
            if reads.text(&stored) == text {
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

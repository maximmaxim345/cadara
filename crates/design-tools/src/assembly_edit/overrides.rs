//! Change one placement's parameter table through the parameters-only draft.
use super::{problem, Dialog, DraftItem, Error, ItemTool, ProjectView, Target, Uuid};
use crate::formula;
use assembly_module::{
    host_of,
    tool::overrides::{OverrideRefusal, OverrideTool},
};
use modeling_module::{
    expression::{Expression, ExpressionError, Parameter, Units},
    persistent_data::{PersistentData, TypedNote},
    ModelingModule,
};
use texts::untranslated;

fn unit_conflict() -> Error {
    problem(untranslated(
        "A formula may read this override in different units. Specify the length or angle unit explicitly.",
    ))
}

/// Whether a stored override now needs an explicit unit in the placed Part.
///
/// A reader such as `depth in` can have stripped a suffix when the override
/// was set. Accept that representation only when fitting the explicit formula
/// yields exactly the stored expression again.
#[must_use]
pub fn override_unit_conflict(
    placed: &PersistentData,
    set: &Parameter,
    outer: &[Parameter],
) -> bool {
    let fitted = placed.fitting(set, outer, None);
    match fitted.note {
        Some(TypedNote::ReadAs { units, .. }) => !units.iter().any(|unit| {
            let explicit = Parameter {
                expression: Expression::new(
                    format!("({}) {unit}", set.expression.text),
                    set.expression.units,
                ),
                ..set.clone()
            };
            let fit = placed.fitting(&explicit, outer, None);
            fit.note.is_none() && fit.expression == set.expression
        }),
        // A converted literal is already expressed in the reader's units.
        Some(TypedNote::Converted { .. }) => false,
        _ => fitted.expression != set.expression,
    }
}

impl Dialog<'_> {
    pub(super) fn change_override(
        &mut self,
        view: &ProjectView,
        target: &Target,
        parameter: Uuid,
        expression: Option<&str>,
    ) -> Result<Uuid, Error> {
        let item = self.instance(target)?;
        let id = item.id;
        let part = view
            .open_data_by_id::<ModelingModule>(item.source)
            .ok_or_else(|| problem(untranslated("Only a placed Part has parameter overrides.")))?
            .persistent;
        let mut matches = part.parameters().iter().filter(|p| p.id == parameter);
        let source = matches.next();
        if matches.next().is_some() {
            return Err(Error::Invalid);
        }
        // A parameter the Part no longer has can only lose its override.
        if source.is_none() && (expression.is_some() || !item.overrides.contains_key(&parameter)) {
            return Err(Error::Stale);
        }
        let outer = model_cache::outer_parameters(view, item.source);
        let tool = OverrideTool::new(part, &outer, item);
        let refused = |refusal: OverrideRefusal, value: Option<&Expression>| {
            match (refusal, value) {
            (OverrideRefusal::Value(error), Some(value))
                if !matches!(error, ExpressionError::WrongKind(_)) =>
            {
                let placed = part.overridden(&tool.with(parameter, value.clone()));
                let read = placed.parameters().scoped(&outer);
                let why = formula::refusal(value, None, &read, &outer, &error);
                // The numbers of the placement itself do read these.
                let named = |name: &str| {
                    let mut words = value.text.split(|c: char| !(c.is_alphanumeric() || c == '_'));
                    words.any(|word| word == name)
                };
                let own = self.assembly.parameters();
                let apart = host_of(view, item.source).is_none();
                Error::Design(if apart && own.iter().any(|p| named(&p.name)) {
                    format!("{why} {}", untranslated("A Part with a document of its own cannot read the parameters of this Assembly. Give the value itself, or model the Part in the Assembly."))
                } else {
                    why
                })
            }
            _ => problem(untranslated(
                "The value is not of the kind the parameter has in the Part. Give a length for a length, an angle for an angle and a plain number for a plain one.",
            )),
        }
        };
        let overrides = if let (Some(source), Some(text)) = (source, expression) {
            let fitted = tool.fitted(source, Expression::new(text.trim(), Units::default()));
            // ReadAs leaves a bare value for older formulas to interpret in
            // their own units. A command has no dialog to show that warning.
            if matches!(fitted.note, Some(TypedNote::ReadAs { .. })) {
                return Err(unit_conflict());
            }
            tool.check(parameter, &fitted.expression)
                .map_err(|refusal| refused(refusal, Some(&fitted.expression)))?;
            tool.with(parameter, fitted.expression)
        } else {
            // Even a reset can close a cycle through another override.
            tool.reset(parameter)
                .map_err(|refusal| refused(refusal, source.map(|p| &p.expression)))?
        };
        let before = part.overridden(&item.overrides);
        let next = part.overridden(&overrides);
        // Restoring a reader can expose another override to a different unit.
        // Compare with its previous readers so unrelated edits can repair old files.
        for set in next
            .parameters()
            .iter()
            .filter(|p| p.id != parameter && overrides.contains_key(&p.id))
        {
            if override_unit_conflict(&next, set, &outer)
                && !override_unit_conflict(&before, set, &outer)
            {
                return Err(unit_conflict());
            }
        }
        // Resetting one override can also change the value of another.
        crate::part_edit::check_budget_with_host(&before, &next, &outer, view)?;
        if let Some(value) = overrides.get(&parameter) {
            let size = tool.check_size(parameter, value);
            size.map_err(|refusal| match refusal {
                OverrideRefusal::Value(_) => problem(untranslated(
                    "The Part reads this parameter in a unit the value does not have. Write the unit it has in the Part.",
                )),
                OverrideRefusal::TooLarge(why) => Error::Input(why.to_owned()),
            })?;
        }
        let edits = tool.set(overrides);
        self.session(ItemTool::open(
            DraftItem::Instance(item.clone()),
            false,
            true,
        ));
        self.edit(edits);
        Ok(id)
    }
}

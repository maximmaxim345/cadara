//! Change one placement's parameter table through the parameters-only draft.
use super::{problem, Dialog, DraftItem, Error, ItemTool, ProjectView, Target, Uuid};
use assembly_module::tool::overrides::OverrideTool;
use modeling_module::{
    expression::{Expression, Parameter, Units},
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
        let source = matches.next().ok_or(Error::Stale)?;
        if matches.next().is_some() {
            return Err(Error::Invalid);
        }
        let outer = model_cache::outer_parameters(view, item.source);
        let tool = OverrideTool::new(part, &outer, item);
        let value = if let Some(text) = expression {
            let fitted = tool.fitted(source, Expression::new(text.trim(), Units::default()));
            // ReadAs leaves a bare value for older formulas to interpret in
            // their own units. A command has no dialog to show that warning.
            if matches!(fitted.note, Some(TypedNote::ReadAs { .. })) {
                return Err(unit_conflict());
            }
            fitted.expression
        } else {
            source.expression.clone()
        };
        // Even a reset can close a cycle through another override.
        tool.check(parameter, &value).map_err(|_| {
            problem(untranslated(
                "Check the override's units, parameter names and circular references.",
            ))
        })?;
        let changed = value != source.expression;
        let overrides = if changed {
            tool.with(parameter, value.clone())
        } else {
            tool.reset(parameter)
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
        crate::part_edit::check_budget_with_host(&before, &next, &outer)?;
        if changed {
            let size = tool.check_size(parameter, &value);
            size.map_err(|_| Error::Invalid)?;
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

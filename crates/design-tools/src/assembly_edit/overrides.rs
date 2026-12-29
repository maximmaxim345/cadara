//! Change one placement's parameter table through the parameters-only draft.
use super::{problem, Dialog, DraftItem, Error, ItemTool, ProjectView, Target, Tx, Uuid};
use assembly_module::assembly::InstanceChange;
use modeling_module::{
    expression::{Expression, Parameter, Units},
    ModelingModule,
};
use texts::untranslated;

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
        let mut overrides = item.overrides.clone();
        overrides.remove(&parameter);
        let outer = model_cache::outer_parameters(view, item.source);
        // Even a reset can close a cycle through another override.
        let value = expression.map_or_else(
            || source.expression.clone(),
            |text| {
                let typed = Parameter {
                    expression: Expression::new(text.trim(), Units::default()),
                    ..source.clone()
                };
                part.overridden(&item.overrides)
                    .fitting(&typed, &outer, None)
                    .expression
            },
        );
        part.check_override(parameter, &value, &overrides, &outer)
            .map_err(|_| {
                problem(untranslated(
                    "Check the override's units, parameter names and circular references.",
                ))
            })?;
        if value != source.expression {
            overrides.insert(parameter, value);
            let next = part.overridden(&overrides);
            let reads = next.parameter_reads(&outer, None);
            let set = next
                .parameters()
                .iter()
                .find(|p| p.id == parameter)
                .ok_or(Error::Stale)?;
            if let Some(unit) = reads.unit_in_place(Some(&set.name), set, reads.scope()) {
                let value = set
                    .expression
                    .evaluate(unit, reads.scope())
                    .map_err(|_| Error::Invalid)?;
                if unit.size_refusal(value).is_some() {
                    return Err(Error::Invalid);
                }
            }
        }
        self.session(ItemTool::open(
            DraftItem::Instance(item.clone()),
            false,
            true,
        ));
        self.edit(vec![Tx::EditInstance {
            id,
            change: InstanceChange::SetOverrides(overrides),
        }]);
        Ok(id)
    }
}

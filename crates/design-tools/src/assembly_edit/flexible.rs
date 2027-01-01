//! Placed assemblies whose joints stand elsewhere than in their own document. Only the placement
//! changes, never the assembly it places.
use super::{
    build, joints::number, problem, target, Dialog, DraftItem, Edit, Error, ItemTool, ProjectView,
    Target, Tx, Uuid,
};
use assembly_module::{
    assembly::Instance,
    build::BuiltAssembly,
    number::Numbered,
    tool::positions::{moving_joints, PlacedBuilds, PlacedNumber},
    AssemblyModule,
};
use design_commands::assembly_edit::Field;
use texts::untranslated;

/// Where a command puts a joint inside a placement.
struct Position<'a> {
    path: &'a [Uuid],
    joint: Uuid,
    field: Field,
    /// `None` lets it follow its document.
    value: Option<f64>,
}

/// Why the joints inside the placement `id` no longer hold after an edit, `None` when they do or
/// already failed before it.
pub(super) fn position_failure(
    view: &ProjectView,
    (before, old): (&BuiltAssembly, Option<&Instance>),
    (after, new): (&BuiltAssembly, Option<&Instance>),
) -> Option<Error> {
    let failure = after.position_failure(view, new?)?;
    let known = old.and_then(|old| before.position_failure(view, old));
    // The dialog names what fails. Those names come from inside the placement and may read like
    // the app, so a command points to the rows that list the joints by ID.
    (known.as_ref() != Some(&failure)).then(|| {
        problem(untranslated(
            "The joints and motion links inside this placement cannot hold this position. Inspect its rows with position_of, then try another value or reset one.",
        ))
    })
}

impl Dialog<'_> {
    pub(super) fn change_flexible(
        &mut self,
        view: &ProjectView,
        edit: &Edit,
    ) -> Result<(Uuid, Vec<Tx>), Error> {
        match edit {
            Edit::SetFlexible { instance, flexible } => self.switch(view, instance, *flexible),
            Edit::SetPosition {
                instance,
                path,
                joint,
                field,
                value,
            } => {
                let position = Position {
                    path,
                    joint: *joint,
                    field: *field,
                    value: Some(*value),
                };
                self.position(view, instance, &position)
            }
            Edit::ResetPosition {
                instance,
                path,
                joint,
                field,
            } => {
                let position = Position {
                    path,
                    joint: *joint,
                    field: *field,
                    value: None,
                };
                self.position(view, instance, &position)
            }
            _ => Err(Error::Invalid),
        }
    }

    fn switch(
        &self,
        view: &ProjectView,
        instance: &Target,
        flexible: bool,
    ) -> Result<(Uuid, Vec<Tx>), Error> {
        let item = self.instance(instance)?;
        if view
            .open_data_by_id::<AssemblyModule>(item.source)
            .is_none()
        {
            return Err(problem(untranslated(
                "Only the placement of an Assembly can be flexible.",
            )));
        }
        if item.flexible.is_some() == flexible {
            return Ok((item.id, Vec::new()));
        }
        if flexible && moving_joints(view, item).is_empty() {
            return Err(problem(untranslated(
                "No joint inside the placed Assembly can move.",
            )));
        }
        let writes = self.assembly.switched(item.id, flexible, self.built);
        Ok((item.id, writes))
    }

    fn position(
        &mut self,
        view: &ProjectView,
        instance: &Target,
        to: &Position<'_>,
    ) -> Result<(Uuid, Vec<Tx>), Error> {
        let id = target(instance)?;
        let item = self.instance(instance)?.clone();
        if item.flexible.is_none() {
            return Err(problem(untranslated(
                "Make the placement flexible before moving the joints inside it.",
            )));
        }
        let number = number(to.field);
        let moving = moving_joints(view, &item)
            .into_iter()
            .find(|moving| moving.path == to.path && moving.own.id == to.joint)
            .ok_or_else(|| {
                problem(untranslated(
                    "No joint inside the placement moves there. Inspect the assembly for its positions.",
                ))
            })?;
        if !moving.own.frees(number) {
            return Err(problem(untranslated(
                "This joint does not allow the requested motion.",
            )));
        }
        // The limits of the joint hold a value, as in the dialog.
        let value = to.value.map(|value| {
            let mut held = moving.own.clone();
            held.set_value(number, value);
            held.value(number).unwrap_or(value)
        });
        self.session(ItemTool::open(DraftItem::Instance(item), false, false));
        let place = PlacedNumber {
            path: to.path.to_vec(),
            joint: to.joint,
            number,
        };
        let (cache, shown) = self.shown;
        let built = PlacedBuilds {
            around: Some(self.built),
            source: &|source| build(cache, shown, source).ok(),
        };
        let moved = self.tool().with_position(view, &place, value, false, built);
        self.edit(moved);
        Ok((id, Vec::new()))
    }
}

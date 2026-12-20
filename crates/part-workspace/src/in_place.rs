//! What the part says about its placements while it is edited in place in an assembly.

use crate::{PartWorkspace, ViewCx};
use assembly_module::AssemblyModule;
use modeling_module::expression::Parameter;
use workspace_kit::placements::{self, Placement};

impl PartWorkspace {
    /// The placements of the part in the assembly it is edited in place in, in the order of that
    /// assembly's Parts panel, `None` in its own tab.
    pub(crate) fn placements(cx: &ViewCx<'_>) -> Option<Vec<Placement>> {
        let in_place = cx.in_place?;
        let instances = cx
            .view
            .open_data_by_id::<AssemblyModule>(in_place.host)?
            .persistent
            .instances();
        let part = Self::persistent(cx);
        Some(
            instances
                .iter()
                .filter(|instance| instance.source == cx.data)
                .map(|instance| Placement {
                    name: workspace_kit::documents::instance_name(cx.view, instances, instance.id),
                    edited: instance.id == in_place.instance,
                    overrides: part.effective_overrides(&instance.overrides),
                })
                .collect(),
        )
    }

    /// The placement edited in place, `None` in the part's own tab.
    pub(crate) fn edited_placement(cx: &ViewCx<'_>) -> Option<Placement> {
        Self::placements(cx)?.into_iter().find(|p| p.edited)
    }

    /// The note under a dialog's number field reading `expression` in `unit` while the part is
    /// edited in place, naming the edited placement's value where it differs from the part's.
    pub(crate) fn field_placement_note(
        cx: &ViewCx<'_>,
        expression: &modeling_module::expression::Expression,
        unit: modeling_module::number::Unit,
    ) -> Option<String> {
        let edited = Self::edited_placement(cx)?;
        placements::field_note(
            expression,
            unit,
            Self::persistent(cx).parameters(),
            &Self::outer_parameters(cx),
            &edited,
            Self::units(cx),
        )
    }

    /// The notes under the Parameters row of `parameter` naming its value at each placement.
    pub(crate) fn parameter_notes(cx: &ViewCx<'_>, parameter: &Parameter) -> Vec<String> {
        let Some(placements) = Self::placements(cx) else {
            return Vec::new();
        };
        let part = Self::persistent(cx);
        let uses = part.parameter_units(&parameter.name, Self::draft(cx).map(|d| &d.item));
        let unit =
            workspace_kit::parameters::shown_unit(parameter, &Self::scope_parameters(cx), &uses);
        placements::row_notes(
            parameter,
            part.parameters(),
            &Self::outer_parameters(cx),
            &placements,
            unit,
            Self::units(cx),
        )
    }
}

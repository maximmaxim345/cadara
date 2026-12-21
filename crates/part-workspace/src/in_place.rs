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

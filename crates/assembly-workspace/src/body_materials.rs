//! The materials of the placed parts, which their own documents set (`docs/specs/materials.md`).

use crate::dialogs::UNITS;
use crate::{AssemblyWorkspace, ViewCx};
use materials::{DensityUnit, Resolved};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use uuid::Uuid;
use workspace_kit::analysis::MeasuredPart;
use workspace_kit::documents::source_name;
use workspace_kit::materials::{material_tip, measured_densities};

/// Materials a tip lists before it counts the rest.
const LISTED: usize = 4;

/// The bodies of an instance in the order of the solids of its shape.
type Bodies = Arc<[Option<Arc<Resolved>>]>;

/// The materials of the instances, worked out anew once the project or the shown model changed.
#[derive(Debug, Default)]
pub struct PlacedMaterials {
    view: Weak<ProjectView>,
    model: Weak<BuiltModel>,
    instances: HashMap<Uuid, Bodies>,
}

impl AssemblyWorkspace {
    fn placed_materials(&self, cx: &ViewCx<'_>, instance: Uuid) -> Option<Bodies> {
        let model = Self::shown_model(cx)?;
        let mut held = self.placed_materials.borrow_mut();
        if !held.view.ptr_eq(&Arc::downgrade(cx.view))
            || !held.model.ptr_eq(&Arc::downgrade(&model))
        {
            *held = PlacedMaterials {
                view: Arc::downgrade(cx.view),
                model: Arc::downgrade(&model),
                instances: HashMap::new(),
            };
        }
        if let Some(bodies) = held.instances.get(&instance) {
            return Some(Arc::clone(bodies));
        }
        let occurrence = model.occurrences.iter().find(|o| o.id == instance)?;
        let bodies: Bodies =
            materials::of_solids(&**cx.view, occurrence.data, &occurrence.source).into();
        held.instances.insert(instance, Arc::clone(&bodies));
        Some(bodies)
    }

    /// The materials of `instance`, a placement of `source`, and where to set them.
    pub(crate) fn instance_material_tip(
        &self,
        cx: &ViewCx<'_>,
        instance: Uuid,
        source: DataId,
    ) -> Option<String> {
        let bodies = self.placed_materials(cx, instance)?;
        let library = materials::library(cx.view, materials::library_id(cx.project));
        let unit = DensityUnit::for_length(UNITS.length);
        let mut tips: Vec<String> = Vec::new();
        for body in bodies.iter().flatten() {
            let tip = material_tip(library, body, unit);
            if !tips.contains(&tip) {
                tips.push(tip);
            }
        }
        let part = cx.view.open_data_by_id::<ModelingModule>(source).is_some();
        let place = if part {
            source_name(cx.view, source)
        } else {
            "its parts".into()
        };
        if tips.len() > LISTED {
            let more = tips.len() - LISTED;
            tips.truncate(LISTED);
            tips.push(format!("and {more} more"));
        }
        match tips.as_slice() {
            [] => None,
            [tip] => Some(format!("{tip}\nSet it in {place}")),
            tips => Some(format!("{}\nSet them in {place}", tips.join("\n"))),
        }
    }

    /// Gives Measure the densities of the part it measures.
    pub(crate) fn sync_densities(&mut self, cx: &ViewCx<'_>) {
        if !self.analysis.measuring() {
            return;
        }
        let mut analysis = std::mem::take(&mut self.analysis);
        analysis.sync_densities(|part| {
            let bodies = match part {
                MeasuredPart::Instance(id) => self.placed_materials(cx, id),
                MeasuredPart::Body(_) => None,
            };
            let library = materials::library(cx.view, materials::library_id(cx.project));
            measured_densities(library, bodies.as_deref().unwrap_or_default(), |part| {
                format!("Set one in {}.", source_name(cx.view, part))
            })
        });
        self.analysis = analysis;
    }
}

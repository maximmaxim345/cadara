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

/// The materials of what the shown assembly places, each by the instances down to it, worked out anew once the project or the shown model changed.
#[derive(Debug, Default)]
pub struct PlacedMaterials {
    view: Weak<ProjectView>,
    model: Weak<BuiltModel>,
    placed: HashMap<Vec<Uuid>, Bodies>,
}

impl AssemblyWorkspace {
    fn placed_materials(&self, cx: &ViewCx<'_>, path: &[Uuid]) -> Option<Bodies> {
        let model = Self::shown_model(cx)?;
        let mut held = self.placed_materials.borrow_mut();
        if !held.view.ptr_eq(&Arc::downgrade(cx.view))
            || !held.model.ptr_eq(&Arc::downgrade(&model))
        {
            *held = PlacedMaterials {
                view: Arc::downgrade(cx.view),
                model: Arc::downgrade(&model),
                placed: HashMap::new(),
            };
        }
        if let Some(bodies) = held.placed.get(path) {
            return Some(Arc::clone(bodies));
        }
        let placed = model.placed_at(path)?;
        let occurrence = placed.occurrence();
        let bodies: Bodies =
            materials::of_solids(&**cx.view, occurrence.data, occurrence.shown_source()).into();
        held.placed.insert(path.to_vec(), Arc::clone(&bodies));
        Some(bodies)
    }

    /// The materials of what the instances of `path` place, a placement of `source`, and where to
    /// set them.
    pub(crate) fn placed_material_tip(
        &self,
        cx: &ViewCx<'_>,
        path: &[Uuid],
        source: DataId,
    ) -> Option<String> {
        let bodies = self.placed_materials(cx, path)?;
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
                MeasuredPart::Placed(path) => self.placed_materials(cx, path),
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

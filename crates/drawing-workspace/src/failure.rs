//! What failed in a model a view shows, so that its lines may miss something.

use assembly_module::AssemblyModule;
use model_cache::{ModelCache, Soon};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use std::collections::HashSet;
use std::sync::Arc;
use uuid::Uuid;
use workspace_kit::documents::{instance_name, source_name};

/// The first thing that failed in a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Step {
        part: DataId,
        step: Uuid,
    },
    /// A part an assembly could not place.
    Instance {
        assembly: DataId,
        instance: Uuid,
    },
}

impl Failure {
    /// What failed, by the names it has on `view`, and what helps.
    #[must_use]
    pub fn text(self, view: &ProjectView) -> String {
        let (what, of) = match self {
            Self::Step { part, step } => {
                let name = view.open_data_by_id::<ModelingModule>(part).and_then(|p| {
                    let steps = p.persistent.steps().iter();
                    Some(steps.clone().find(|s| s.id == step)?.name.clone())
                });
                let name = name.unwrap_or_else(|| "A step".into());
                (
                    format!("{name} of {} failed", source_name(view, part)),
                    part,
                )
            }
            Self::Instance { assembly, instance } => {
                let name = view
                    .open_data_by_id::<AssemblyModule>(assembly)
                    .map_or_else(
                        || "A part".into(),
                        |a| instance_name(view, a.persistent.instances(), instance),
                    );
                let of = source_name(view, assembly);
                (format!("{name} of {of} could not be placed"), assembly)
            }
        };
        let of = source_name(view, of);
        format!("{what}, so the view may miss something. Open {of} to see why.")
    }
}

/// Looks for what failed in models, going into the parts of assemblies.
pub struct Search<'a> {
    cache: &'a Arc<ModelCache>,
    view: &'a Arc<ProjectView>,
    seen: HashSet<*const BuiltModel>,
    /// Everything it looked at was built.
    pub settled: bool,
}

impl<'a> Search<'a> {
    pub fn new(cache: &'a Arc<ModelCache>, view: &'a Arc<ProjectView>) -> Self {
        Self {
            cache,
            view,
            seen: HashSet::new(),
            settled: true,
        }
    }

    /// The first failure in `model`, which `data` built to.
    pub fn first(&mut self, data: DataId, model: &Arc<BuiltModel>) -> Option<Failure> {
        if !self.seen.insert(Arc::as_ptr(model)) {
            return None;
        }
        if let Some(error) = model.errors.first() {
            return Some(Failure::Step {
                part: data,
                step: error.step,
            });
        }
        let view = Arc::clone(self.view);
        let assembly = view.open_data_by_id::<AssemblyModule>(data)?;
        (assembly.persistent.instances().iter()).find_map(|instance| {
            let unplaced = Failure::Instance {
                assembly: data,
                instance: instance.id,
            };
            let placed = model.occurrences.iter().find(|o| o.id == instance.id);
            if let Some(placed) = placed {
                return (self.first(instance.source, &placed.source))
                    .or_else(|| (!placed.shown).then_some(unplaced));
            }
            match self.cache.built_now(self.view, instance.source) {
                Soon::Built(Ok(own)) => self.first(instance.source, &own).or_else(|| {
                    // A part nobody modeled yet has not failed.
                    own.shape.faces().next().map(|_| unplaced)
                }),
                Soon::Building => {
                    self.settled = false;
                    None
                }
                Soon::Failed | Soon::Built(Err(_)) => Some(unplaced),
            }
        })
    }
}

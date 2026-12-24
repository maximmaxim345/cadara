//! What fails or was repaired in the result of a merge and in neither of its branches.

use crate::states::{assembly, States};
use crate::{About, Item};
use assembly_module::build::{BuiltAssembly, JointError, SourceError};
use assembly_module::names::inline_host;
use assembly_module::tool::joint::SnapField;
use assembly_module::AssemblyModule;
use model_cache::{Kinds, ModelCache};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction};
use modeling_module::snap::SnapError;
use modeling_module::ModelingModule;
use project::{DataId, ModuleRegistry, ProjectView};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use std::mem::discriminant;
use std::sync::Arc;
use uuid::Uuid;

/// The models of the three states of a merge, kept apart from those of the tabs, so a review
/// made again after a choice builds only what the choice changed.
#[derive(Debug)]
pub struct Builds {
    before: ModelCache,
    source: ModelCache,
    result: ModelCache,
}

impl Builds {
    /// Builds of `kinds`, made on the thread that asks for the review.
    #[must_use]
    pub fn new(kinds: &Kinds) -> Self {
        let cache = || ModelCache::new(kinds.clone());
        Self {
            before: cache(),
            source: cache(),
            result: cache(),
        }
    }
}

/// Something a build tells of an object of its data.
struct Finding {
    object: Value,
    about: About,
    text: String,
}

/// The findings of the result that neither branch has, building only the data both branches
/// had a part in.
pub fn only_in_result(states: &States, builds: &Builds, reg: &ModuleRegistry) -> Vec<Item> {
    let mut items = Vec::new();
    let mut data: Vec<DataId> = states.result.data_ids().collect();
    data.sort_unstable();
    for data in data {
        let reads = reads(&states.result, data);
        let changed =
            |from: &ProjectView| reads.iter().any(|id| differs(&states.result, from, *id));
        if !changed(&states.before) || !changed(&states.source) {
            continue;
        }
        let mut found = findings(&builds.result, &states.result, data);
        for (cache, view) in [
            (&builds.before, &states.before),
            (&builds.source, &states.source),
        ] {
            if found.is_empty() {
                break;
            }
            let known: HashSet<_> = findings(cache, view, data)
                .into_iter()
                .map(|known| (known.object.to_string(), discriminant(&known.about)))
                .collect();
            found.retain(|f| !known.contains(&(f.object.to_string(), discriminant(&f.about))));
        }
        items.extend(found.into_iter().map(|found| Item {
            data: Some(data),
            name: crate::states::object_name(&states.views(), reg, data, &found.object),
            object: Some(found.object),
            about: found.about,
            text: found.text,
        }));
    }
    items
}

/// `data` and everything its build reads, further down included.
fn reads(view: &ProjectView, data: DataId) -> BTreeSet<DataId> {
    let mut seen = BTreeSet::new();
    let mut waiting = vec![data];
    while let Some(data) = waiting.pop() {
        if !seen.insert(data) {
            continue;
        }
        if let Some(assembly) = assembly(view, data) {
            waiting.extend(assembly.instances().iter().map(|i| i.source));
        }
    }
    seen
}

/// Whether `data` builds from something else in `a` than in `b`.
fn differs(a: &ProjectView, b: &ProjectView, data: DataId) -> bool {
    let part = |view: &ProjectView| {
        let part = view.open_data_by_id::<ModelingModule>(data);
        part.map(|part| part.persistent.clone())
    };
    // An inline part reads the parameters of its assembly.
    let outer = |view: &ProjectView| {
        let (host, _) = inline_host(view, data)?;
        Some(assembly(view, host)?.parameters().to_vec())
    };
    assembly(a, data) != assembly(b, data) || part(a) != part(b) || outer(a) != outer(b)
}

fn findings(cache: &ModelCache, view: &Arc<ProjectView>, data: DataId) -> Vec<Finding> {
    if view.open_data_by_id::<AssemblyModule>(data).is_some() {
        let shown = cache.shown(view, data);
        let built = shown.and_then(|shown| shown.output::<BuiltAssembly>());
        return built.map_or_else(Vec::new, |built| of_assembly(view, data, &built));
    }
    if view.open_data_by_id::<ModelingModule>(data).is_none() {
        return Vec::new();
    }
    let built = cache.built(view, data);
    built.map_or_else(|_| Vec::new(), |built| of_part(&built))
}

fn of_part(built: &BuiltModel) -> Vec<Finding> {
    let step = |id: Uuid| json!({ "step": id });
    let errors = built.errors.iter().map(|failed| Finding {
        object: step(failed.step),
        about: if failed.error.is_unsolved() {
            About::Unsolved
        } else if failed.error.lost_reference() {
            About::LostAnchor
        } else {
            About::Error
        },
        text: failed.to_string(),
    });
    let repaired = built.warnings.iter().filter(|warning| {
        let accepts = matches!(
            warning.accept,
            Some(ModelingTransaction::ReplaceReferences { .. })
        );
        accepts || warning.pick_again.is_some()
    });
    let repaired = repaired.map(|warning| Finding {
        object: step(warning.step),
        about: About::RepairedPick,
        text: warning.message.clone(),
    });
    errors.chain(repaired).collect()
}

fn of_assembly(view: &ProjectView, data: DataId, built: &BuiltAssembly) -> Vec<Finding> {
    let instance = |id: Uuid| json!({ "instance": id });
    let joint = |id: Uuid| json!({ "joint": id });
    let finding = |object, about, text| Finding {
        object,
        about,
        text,
    };
    let is_joint = |id| assembly(view, data).is_some_and(|a| a.joint(id).is_some());
    let mut found: Vec<Finding> = Vec::new();
    found.extend(built.instance_errors.iter().map(|(id, error)| {
        let about = match error {
            SourceError::Loop => About::Loop,
            SourceError::Missing | SourceError::MissingBody => About::LostAnchor,
            _ => About::Error,
        };
        finding(instance(*id), about, error.to_string())
    }));
    found.extend(built.override_failures.iter().map(|(id, step)| {
        let source = assembly(view, data).and_then(|a| Some(a.instance(*id)?.source));
        let part = source.and_then(|source| view.open_data_by_id::<ModelingModule>(source));
        let name = part.and_then(|part| {
            let steps = part.persistent.steps();
            Some(steps.iter().find(|s| s.id == *step)?.name.clone())
        });
        let name = name.unwrap_or_else(|| "A step".into());
        let text = format!("{name} fails with the values of this placement.");
        finding(instance(*id), About::Error, text)
    }));
    found.extend(
        built.joint_errors.iter().map(|(id, error)| {
            let about = match error {
                JointError::MissingPart
                | JointError::Snap(
                    SnapError::FaceGone | SnapError::EdgeGone | SnapError::VertexGone,
                ) => About::LostAnchor,
                _ => About::Error,
            };
            finding(joint(*id), about, error.to_string())
        }),
    );
    found.extend(built.joint_warnings.iter().map(|(id, snap)| {
        let text = SnapField::at(*snap).found_by_position();
        finding(joint(*id), About::RepairedPick, text)
    }));
    found.extend(built.input_errors.iter().map(|(id, error)| {
        let object = if is_joint(*id) {
            joint(*id)
        } else {
            instance(*id)
        };
        finding(object, About::Error, error.to_string())
    }));
    found
}

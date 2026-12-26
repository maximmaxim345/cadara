//! What fails or was repaired in the result of a merge and in neither of its branches.

use crate::states::{assembly, States};
use crate::About;
use assembly_module::build::{BuiltAssembly, JointError, SourceError};
use assembly_module::motion_link::LinkError;
use assembly_module::names::inline_host;
use assembly_module::pattern::PatternError;
use assembly_module::tool::joint::SnapField;
use assembly_module::tool::pattern::PatternType;
use assembly_module::AssemblyModule;
use model_cache::{ModelCache, Soon};
use modeling_module::expression::Parameter;
use modeling_module::holes::HoleError;
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::snap::SnapError;
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::mem::{discriminant, Discriminant};
use std::sync::Arc;
use uuid::Uuid;

/// Something a build tells of an object of its data.
#[derive(Debug)]
pub struct Finding {
    pub object: Value,
    pub about: About,
    pub text: String,
}

/// What two findings of one object share whatever their words.
pub type Key = (String, Discriminant<About>);

impl Finding {
    pub fn key(&self) -> Key {
        (self.object.to_string(), discriminant(&self.about))
    }
}

/// What a model tells.
pub enum Told {
    Findings(Vec<Finding>),
    /// The cache builds it.
    Building,
    /// Its build was stopped or crashed.
    Unbuilt,
}

/// The parts and assemblies of the result both branches had a part in, whose build alone can tell
/// something neither branch has.
pub fn of_both(states: &States) -> Vec<DataId> {
    let result = states.result;
    let mut data: Vec<DataId> = result.data_ids().collect();
    data.retain(|data| {
        let reads = reads(result, *data);
        let apart = |view| reads.iter().any(|id| differs(result, view, *id));
        (is_part(result, *data) || assembly(result, *data).is_some())
            && apart(states.before)
            && apart(states.source)
    });
    data.sort_unstable();
    data
}

fn is_part(view: &ProjectView, data: DataId) -> bool {
    view.open_data_by_id::<ModelingModule>(data).is_some()
}

/// Whether `data` builds in `a` from what it builds from in `b`.
pub fn builds_alike(a: &ProjectView, b: &ProjectView, data: DataId) -> bool {
    !reads(a, data).iter().any(|id| differs(a, b, *id))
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

fn part(view: &ProjectView, data: DataId) -> Option<&PersistentData> {
    Some(view.open_data_by_id::<ModelingModule>(data)?.persistent)
}

/// The parameters of the assembly around an inline part, which its build reads.
fn outer(view: &ProjectView, data: DataId) -> Option<&[Parameter]> {
    let (host, _) = inline_host(view, data)?;
    Some(assembly(view, host)?.parameters())
}

/// Whether `data` builds from something else in `a` than in `b`.
fn differs(a: &ProjectView, b: &ProjectView, data: DataId) -> bool {
    assembly(a, data) != assembly(b, data)
        || part(a, data) != part(b, data)
        || outer(a, data) != outer(b, data)
}

/// What the model of `data` on `view` tells, asking `cache` to build it.
pub fn of_model(cache: &Arc<ModelCache>, view: &Arc<ProjectView>, data: DataId) -> Told {
    if view.open_data_by_id::<AssemblyModule>(data).is_some() {
        return match cache.shown_now(view, data) {
            Some(Soon::Built(Ok(shown))) => {
                let built = shown.output::<BuiltAssembly>();
                built.map_or(Told::Unbuilt, |built| {
                    Told::Findings(of_assembly(view, data, &built))
                })
            }
            Some(Soon::Building) => Told::Building,
            _ => Told::Unbuilt,
        };
    }
    if !is_part(view, data) {
        return Told::Findings(Vec::new());
    }
    match cache.built_now(view, data) {
        Soon::Built(Ok(built)) => Told::Findings(of_part(&built)),
        Soon::Building => Told::Building,
        Soon::Built(Err(_)) | Soon::Failed => Told::Unbuilt,
    }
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
        let replaces = |t: &_| matches!(t, ModelingTransaction::ReplaceReferences { .. });
        warning.accept.iter().any(replaces) || warning.pick_again.is_some()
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
    let pattern = |id: Uuid| json!({ "pattern": id });
    let is_joint = |id| assembly(view, data).is_some_and(|a| a.joint(id).is_some());
    let is_pattern = |id| assembly(view, data).is_some_and(|a| a.pattern(id).is_some());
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
    found.extend(built.joint_errors.iter().map(|(id, error)| {
        let about = match error {
            JointError::MissingPart => About::LostAnchor,
            JointError::Snap(snap) if is_gone(*snap) => About::LostAnchor,
            _ => About::Error,
        };
        finding(joint(*id), about, error.to_string())
    }));
    found.extend(built.joint_warnings.iter().map(|(id, snap)| {
        let text = SnapField::at(*snap).found_by_position();
        finding(joint(*id), About::RepairedPick, text)
    }));
    found.extend(built.link_errors.iter().map(|(id, error)| {
        let about = match error {
            LinkError::MissingJoint => About::LostAnchor,
            _ => About::Error,
        };
        finding(json!({ "link": id }), about, error.to_string())
    }));
    found.extend(built.pattern_errors.iter().map(|(id, error)| {
        let about = match error {
            PatternError::NoParts | PatternError::AxisPart | PatternError::JointGone => {
                About::LostAnchor
            }
            PatternError::Axis(axis) if axis.lost_reference() => About::LostAnchor,
            PatternError::Hole(HoleError::Snap(snap)) if is_gone(*snap) => About::LostAnchor,
            _ => About::Error,
        };
        finding(pattern(*id), about, error.to_string())
    }));
    found.extend(built.pattern_warnings.iter().filter_map(|id| {
        let kind = &assembly(view, data)?.pattern(*id)?.kind;
        let text = PatternType::of(kind).found_by_position();
        Some(finding(pattern(*id), About::RepairedPick, text))
    }));
    let placed = assembly(view, data).map_or(&[][..], |assembly| assembly.instances());
    found.extend(placed.iter().filter_map(|placed| {
        let text = built.position_failure(view, placed)?;
        Some(finding(instance(placed.id), About::Error, text))
    }));
    found.extend(built.input_errors.iter().map(|(id, error)| {
        let object = if is_joint(*id) {
            joint(*id)
        } else if is_pattern(*id) {
            pattern(*id)
        } else {
            instance(*id)
        };
        finding(object, About::Error, error.to_string())
    }));
    found
}

/// Whether a snap fails because what it was picked on is gone.
const fn is_gone(error: SnapError) -> bool {
    matches!(
        error,
        SnapError::FaceGone | SnapError::EdgeGone | SnapError::VertexGone
    )
}

//! What is wrong with a built model.
//!
//! Everything that shows or writes one asks here, so a new kind of failure reaches all of them:
//! drawings, the exports of Parts and Assemblies, the rows of placed Assemblies and the exports of
//! assistants.

use crate::documents::{few_list, instance_name, source_name};
use crate::{export, words};
use assembly_module::assembly::Assembly;
use assembly_module::AssemblyModule;
use modeling_module::assembly_fault::AssemblyFault;
use modeling_module::occurrence::Occurrence;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData, Step};
use modeling_module::step_error::LeftOut;
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// Something wrong with a model or with what it places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wrong {
    Failure(Failure),
    Doubt(Doubt),
    /// What an Import step did not bring in of its file.
    LeftOut(LeftOut),
}

/// Something that failed, so the shape misses it or stands elsewhere.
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
    Joint {
        assembly: DataId,
        joint: Uuid,
    },
    /// Joints of a flexible instance that don't hold at the positions it has.
    Positions {
        assembly: DataId,
        instance: Uuid,
    },
    Link {
        assembly: DataId,
        link: Uuid,
    },
    Pattern {
        assembly: DataId,
        pattern: Uuid,
    },
    /// An instance, joint or pattern whose expression gives no value it takes.
    Input {
        assembly: DataId,
        of: Uuid,
    },
}

/// Something that worked but may have another shape than was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Doubt {
    /// The steps of a part that warn.
    Steps { part: DataId, steps: Vec<Uuid> },
    /// A joint that holds a snap found by its position.
    Snap { assembly: DataId, joint: Uuid },
    /// A pattern along an axis found by its position.
    Axis { assembly: DataId, pattern: Uuid },
}

/// Which hidden parts and assemblies of a model count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hidden {
    /// None, for what a view shows.
    LeftOut,
    /// Those picked of the model itself, for a file, which never holds what is hidden inside them.
    Picked,
    /// All, for what tells of the assembly and not of a view or a file.
    Told,
}

/// What is wrong with `model`, which `data` built to, and with the parts and assemblies it places
/// whose ids `holds` accepts and `hidden` lets count, each once.
///
/// What is wrong with an instance, a joint or a motion link counts while `holds` accepts one of
/// its parts or a copy of one. What is wrong with where the copies of a pattern stand counts while
/// it accepts one of those.
///
/// A warning counts when the shape may differ from what was asked for
/// ([`StepWarning::only_here`](modeling_module::step_error::StepWarning::only_here)), the one of a
/// sketch or datum only when a later step takes its shape from it.
#[must_use]
pub fn wrong_with(
    view: &ProjectView,
    data: DataId,
    model: &BuiltModel,
    hidden: Hidden,
    holds: impl Fn(Uuid) -> bool,
) -> Vec<Wrong> {
    let mut search = Search::new(view, hidden);
    let enters =
        |placed: &Occurrence| (placed.shown || hidden != Hidden::LeftOut) && holds(placed.id);
    search.look_into(data, model, (&holds, &enters), &[]);
    search.found
}

/// What is wrong inside each instance that the assembly `model` places, for the rows that tell of
/// it, whatever is hidden. Instances with nothing wrong are not in it.
///
/// A list of parts asks with every frame it draws, so this goes through the instances once.
#[must_use]
pub fn wrong_inside(view: &ProjectView, model: &BuiltModel) -> HashMap<Uuid, Vec<Wrong>> {
    if model.is_flawless() {
        return HashMap::new();
    }
    let positioned = positions_of(model);
    let instances = (model.occurrences.iter())
        .filter(|placed| placed.copy.is_none() && !placed.source.is_flawless());
    let inside = instances.map(|placed| {
        let mut search = Search::new(view, Hidden::Told);
        search.enter(placed, &positioned);
        (placed.id, search.found)
    });
    inside.filter(|(_, wrongs)| !wrongs.is_empty()).collect()
}

/// The joints of flexible instances that `model` can't hold, by the instances down to them.
fn positions_of(model: &BuiltModel) -> Vec<(&[Uuid], Uuid)> {
    let faults = model.faults.iter();
    let positions = faults.filter_map(|fault| match fault {
        AssemblyFault::Position { path, joint } => Some((&**path, *joint)),
        _ => None,
    });
    positions.collect()
}

struct Search<'a> {
    view: &'a ProjectView,
    hidden: Hidden,
    seen: HashSet<*const BuiltModel>,
    found: Vec<Wrong>,
}

/// Whether an id is of something looked at, and whether to look into something placed.
type Looks<'a> = (&'a dyn Fn(Uuid) -> bool, &'a dyn Fn(&Occurrence) -> bool);

impl<'a> Search<'a> {
    fn new(view: &'a ProjectView, hidden: Hidden) -> Self {
        Self {
            view,
            hidden,
            seen: HashSet::new(),
            found: Vec::new(),
        }
    }

    /// Adds what is wrong with `model`. The joints of `positioned` fail only where a flexible
    /// instance around it holds them, which it told of already.
    fn look_into(
        &mut self,
        data: DataId,
        model: &BuiltModel,
        (holds, enters): Looks<'_>,
        positioned: &[(&[Uuid], Uuid)],
    ) {
        if model.is_flawless() || !self.seen.insert(std::ptr::from_ref(model)) {
            return;
        }
        for error in &model.errors {
            self.add(Wrong::Failure(Failure::Step {
                part: data,
                step: error.step,
            }));
        }
        let steps = self.doubted_steps(data, model);
        if !steps.is_empty() {
            self.add(Wrong::Doubt(Doubt::Steps { part: data, steps }));
        }
        for left_out in &model.left_out {
            self.add(Wrong::LeftOut(left_out.clone()));
        }
        let assembly = self.view.open_data_by_id::<AssemblyModule>(data);
        let assembly = assembly.as_ref().map(|assembly| assembly.persistent);
        let copies = || {
            model
                .occurrences
                .iter()
                .filter_map(|o| Some((o.id, o.copy?)))
        };
        let held =
            |id: Uuid| holds(id) || copies().any(|(copy, of)| of.instance == id && holds(copy));
        let concerns = |id: Uuid| {
            // A pattern copies only what comes before the copies.
            let mut placed = HashSet::new();
            for (copy, of) in copies() {
                if of.pattern == id || placed.contains(&of.from) {
                    placed.insert(copy);
                }
            }
            if !placed.is_empty() {
                return placed.into_iter().any(holds);
            }
            let parts = assembly.map_or_default(|assembly| parts_of(assembly, id));
            parts.is_empty() || parts.into_iter().any(held)
        };
        let faults = model.faults.iter().filter_map(|fault| {
            let (id, wrong) = wrong_of(data, fault);
            let around = match fault {
                AssemblyFault::Joint(joint) | AssemblyFault::Link(joint) => {
                    positioned.contains(&(&[], *joint))
                }
                AssemblyFault::Position { path, joint } => positioned.contains(&(path, *joint)),
                _ => false,
            };
            (!around && concerns(id)).then_some(wrong)
        });
        // First what is missing, then what may stand elsewhere because of it.
        let (unplaced, others): (Vec<_>, Vec<_>) =
            faults.partition(|wrong| matches!(wrong, Wrong::Failure(f) if f.is_unplaced()));
        for wrong in unplaced {
            self.add(wrong);
        }
        let mut positioned = positioned.to_vec();
        positioned.extend(positions_of(model));
        for placed in model.occurrences.iter().filter(|placed| enters(placed)) {
            self.enter(placed, &positioned);
        }
        for wrong in others {
            self.add(wrong);
        }
    }

    /// Adds what is wrong with what `placed` places, `positioned` being those of the model around it.
    fn enter(&mut self, placed: &Occurrence, positioned: &[(&[Uuid], Uuid)]) {
        let of = placed.copy.map_or(placed.id, |copy| copy.instance);
        let inside = positioned.iter().filter_map(|(path, joint)| {
            let (first, below) = path.split_first()?;
            (*first == of).then_some((below, *joint))
        });
        let inside: Vec<_> = inside.collect();
        let source = match self.hidden {
            Hidden::Told => &placed.source,
            Hidden::LeftOut | Hidden::Picked => placed.shown_source(),
        };
        // One the kernel can't place shows in neither, and its fault says so.
        let hides = |id: Uuid| shows(&placed.source, id) && !shows(source, id);
        let looks: Looks<'_> = (&|id| !hides(id), &|placed| placed.shown);
        self.look_into(placed.data, source, looks, &inside);
    }

    fn add(&mut self, wrong: Wrong) {
        if !self.found.contains(&wrong) {
            self.found.push(wrong);
        }
    }

    /// The steps of the part `data` that warn that its shape may be another one, each once.
    fn doubted_steps(&self, data: DataId, model: &BuiltModel) -> Vec<Uuid> {
        let part = self.view.open_data_by_id::<ModelingModule>(data);
        let mut steps = Vec::new();
        for warning in model.warnings.iter().filter(|warning| !warning.only_here) {
            let shapes = |part: &PersistentData| shapes_the_part(part, warning.step);
            let counts = part.as_ref().is_none_or(|part| shapes(part.persistent));
            if counts && !steps.contains(&warning.step) {
                steps.push(warning.step);
            }
        }
        steps
    }
}

fn shows(model: &BuiltModel, id: Uuid) -> bool {
    let mut placed = model.occurrences.iter();
    placed.any(|placed| placed.id == id && placed.shown)
}

/// Whether `step` makes some of the shape of `part`, or a later step that does builds on it.
fn shapes_the_part(part: &PersistentData, step: Uuid) -> bool {
    let makes = |id: Uuid| {
        let mut steps = part.steps().iter();
        steps.find(|step| step.id == id).is_none_or(makes_shape)
    };
    makes(step) || part.dependents(&[step]).into_iter().any(makes)
}

/// Whether `step` can make some of the shape of its part itself.
#[must_use]
pub const fn makes_shape(step: &Step) -> bool {
    !matches!(
        step.operation,
        ModelingOperation::Sketch(_)
            | ModelingOperation::Datum(_)
            | ModelingOperation::ReferenceImage(_)
    )
}

/// What `fault` of the assembly `assembly` is to those outside, and the instance, joint, motion
/// link or pattern it is about.
fn wrong_of(assembly: DataId, fault: &AssemblyFault) -> (Uuid, Wrong) {
    let failure = |id, failure| (id, Wrong::Failure(failure));
    match *fault {
        AssemblyFault::Unplaced {
            instance,
            step: Some((part, step)),
        } => failure(instance, Failure::Step { part, step }),
        AssemblyFault::Unplaced {
            instance,
            step: None,
        } => failure(instance, Failure::Instance { assembly, instance }),
        AssemblyFault::Joint(joint) => failure(joint, Failure::Joint { assembly, joint }),
        AssemblyFault::Position { ref path, .. } => {
            let instance = path.first().copied().unwrap_or_default();
            failure(instance, Failure::Positions { assembly, instance })
        }
        AssemblyFault::Link(link) => failure(link, Failure::Link { assembly, link }),
        AssemblyFault::Pattern(pattern) => failure(pattern, Failure::Pattern { assembly, pattern }),
        AssemblyFault::Input(of) => failure(of, Failure::Input { assembly, of }),
        AssemblyFault::JointSnap(joint) => (joint, Wrong::Doubt(Doubt::Snap { assembly, joint })),
        AssemblyFault::PatternAxis(pattern) => {
            (pattern, Wrong::Doubt(Doubt::Axis { assembly, pattern }))
        }
    }
}

/// The instances and copies the instance, joint, motion link or pattern `id` is about.
fn parts_of(assembly: &Assembly, id: Uuid) -> Vec<Uuid> {
    if let Some(joint) = assembly.joint(id) {
        let snaps = [&joint.first, &joint.second].into_iter().flatten();
        return snaps.map(|snap| snap.instance).collect();
    }
    if let Some(link) = assembly.motion_link(id) {
        let sides = link.motion.sides.iter().flatten();
        let joints = sides.filter(|side| assembly.joint(side.joint).is_some());
        return joints
            .flat_map(|side| parts_of(assembly, side.joint))
            .collect();
    }
    // A pattern repeats others with all they place.
    let (mut parts, mut asked, mut known) = (Vec::new(), vec![id], HashSet::from([id]));
    while let Some(id) = asked.pop() {
        match assembly.pattern(id) {
            Some(pattern) => {
                asked.extend(pattern.parts.iter().filter(|part| known.insert(**part)));
            }
            None => parts.push(id),
        }
    }
    parts
}

impl Failure {
    /// Whether it leaves a whole part out.
    const fn is_unplaced(self) -> bool {
        matches!(self, Self::Step { .. } | Self::Instance { .. })
    }

    /// What failed, by the names it has on `view`, and what helps.
    #[must_use]
    pub fn text(self, view: &ProjectView) -> String {
        let named = |data, id| (name_in(view, data, id), source_name(view, data));
        match self {
            Self::Step { part, step } => {
                let (step, part) = named(part, step);
                words::kit_wrong_step(step, part)
            }
            Self::Instance { assembly, instance } => {
                let (part, assembly) = named(assembly, instance);
                words::kit_wrong_unplaced(part, assembly)
            }
            Self::Joint {
                assembly,
                joint: id,
            }
            | Self::Link { assembly, link: id } => {
                let (joint, assembly) = named(assembly, id);
                words::kit_wrong_joint(joint, assembly)
            }
            Self::Positions { assembly, instance } => {
                let (part, assembly) = named(assembly, instance);
                words::kit_wrong_positions(part, assembly)
            }
            Self::Pattern { assembly, pattern } => {
                let (pattern, assembly) = named(assembly, pattern);
                words::kit_wrong_pattern(pattern, assembly)
            }
            Self::Input { assembly, of } => {
                let (name, assembly) = named(assembly, of);
                words::kit_wrong_input(name, assembly)
            }
        }
    }
}

impl Doubt {
    /// What may be another shape than meant, by the names it has on `view`, and what helps.
    #[must_use]
    pub fn text(&self, view: &ProjectView) -> String {
        match self {
            Self::Steps { part, steps } => {
                let names: Vec<_> = steps.iter().map(|id| name_in(view, *part, *id)).collect();
                words::kit_doubt_steps(few_list(&names), source_name(view, *part))
            }
            Self::Snap { assembly, joint } => {
                let name = name_in(view, *assembly, *joint);
                words::kit_doubt_snap(name, source_name(view, *assembly))
            }
            Self::Axis { assembly, pattern } => {
                let name = name_in(view, *assembly, *pattern);
                words::kit_doubt_axis(name, source_name(view, *assembly))
            }
        }
    }
}

impl Wrong {
    /// It in one line for a file or a drawing of another document, what a file was damaged in line
    /// by line.
    #[must_use]
    pub fn lines(&self, view: &ProjectView) -> Vec<String> {
        match self {
            Self::Failure(failure) => vec![failure.text(view)],
            Self::Doubt(doubt) => vec![doubt.text(view)],
            Self::LeftOut(left_out) => export::left_out_lines(left_out),
        }
    }
}

/// The name of the step, instance, joint, motion link or pattern `id` of `data`.
#[must_use]
pub fn name_in(view: &ProjectView, data: DataId, id: Uuid) -> String {
    if let Some(part) = view.open_data_by_id::<ModelingModule>(data) {
        let mut steps = part.persistent.steps().iter();
        let step = steps.find(|step| step.id == id);
        return step.map_or_else(|| words::kit_nameless().into(), |step| step.name.clone());
    }
    let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) else {
        return words::kit_nameless().into();
    };
    let assembly = &assembly.persistent;
    let joint = assembly.joint(id).map(|joint| &joint.name);
    let link = || assembly.motion_link(id).map(|link| &link.name);
    let pattern = || assembly.pattern(id).map(|pattern| &pattern.name);
    (joint.or_else(link).or_else(pattern)).map_or_else(
        || instance_name(view, assembly.instances(), id),
        Clone::clone,
    )
}

//! The Explode dialog without UI: the step it has open, its default direction and name, the
//! edits its fields and arrows make and what blocks its Accept.

use crate::assembly::{Assembly, AssemblyTransaction};
use crate::build::BuiltAssembly;
use crate::explosion::{Along, ExplodeStep, Exploded, Explosion, ExplosionChange, Extent};
use crate::joint::Snap;
use crate::session::SessionChange;
use crate::tool::{ItemTool, Writes};
use modeling_module::operation::pattern::{Axis, AxisRef};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::{way_out, FaceNormal, SnapGeometry};
use modeling_module::topo::name::TopoRef;
use nalgebra::{Isometry3, Point3, Vector3};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Two directions closer than this run along one line.
const PARALLEL: f64 = 1e-9;
/// The least share of a snap's way out along the joint's axis that tells its side.
const ALONG_AXIS: f64 = 1e-3;
/// How far, in millimeters, a joint sits off the middle of the part it is on to tell the side it is on.
const OFF_MIDDLE: f64 = 1e-6;
/// Lengths in millimeters below this tell nothing about a part in a hole.
const SLACK: f64 = 1e-3;
/// How many points of each edge tell how wide a part is.
const OUTLINE: usize = 9;

/// What blocks Accept of an exploded view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplodeBlocker {
    /// No step has parts.
    Parts,
    /// No step with parts has a distance.
    Distance,
}

impl ExplodeBlocker {
    /// The line under the dialog naming what it needs.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Parts => "Click the parts to move.",
            Self::Distance => "Pull an arrow or type a distance.",
        }
    }
}

/// Where a step's list entry goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepMove {
    Up,
    Down,
    /// In front of the step with this id.
    Before(Uuid),
    /// Behind every other step.
    Last,
}

/// Whether `a` and `b` run along one line, either way.
#[must_use]
pub fn parallel(a: &Vector3<f64>, b: &Vector3<f64>) -> bool {
    a.cross(b).norm_squared() < PARALLEL * a.norm_squared() * b.norm_squared()
}

/// `Exploded N`, numbered past every exploded view of `assembly` already named so.
#[must_use]
pub fn next_explosion_name(assembly: &Assembly) -> String {
    let last = assembly
        .explosions()
        .iter()
        .filter_map(|e| e.name.strip_prefix("Exploded ")?.parse().ok())
        .max()
        .unwrap_or(0u32);
    format!("Exploded {}", last.saturating_add(1))
}

/// The edit giving `explosion` the steps `steps`, as they were before a pull that is taken back.
#[must_use]
pub fn with_steps(explosion: &Explosion, steps: Vec<ExplodeStep>) -> Vec<AssemblyTransaction> {
    vec![AssemblyTransaction::EditExplosion {
        id: explosion.id,
        change: ExplosionChange::SetSteps(steps),
    }]
}

/// The edit setting the distance of the step `id` of `explosion`.
#[must_use]
pub fn with_distance(explosion: &Explosion, id: Uuid, distance: f64) -> Vec<AssemblyTransaction> {
    let mut steps = explosion.steps.clone();
    for step in steps.iter_mut().filter(|step| step.id == id) {
        // Adding 0 turns -0 into 0, which would show a sign.
        step.distance = distance + 0.0;
    }
    with_steps(explosion, steps)
}

/// The unit direction the edge or face `reference` of `source` gives, in the frame of
/// `source`: a flat face's points out of it, an edge or round face runs along its axis.
#[must_use]
pub fn part_direction(source: &BuiltModel, reference: TopoRef, face: bool) -> Option<Vector3<f64>> {
    if face {
        let flat = source
            .names
            .resolve_single(&reference)
            .and_then(occara::shape::Shape::as_face)
            .and_then(|face| FaceNormal::Outward.of(&face));
        if flat.is_some() {
            return flat;
        }
    }
    let reference = Box::new(reference);
    let (_, direction) = source.axis_line(&Axis::picked(if face {
        AxisRef::Face(reference)
    } else {
        AxisRef::Edge(reference)
    }))?;
    Vector3::from(direction).try_normalize(PARALLEL)
}

/// The placement of `part` in `model` and the middle of the box around its shape before it.
fn middle_of(model: &BuiltModel, part: Uuid) -> Option<(Isometry3<f64>, Point3<f64>)> {
    let occurrence = model.occurrences.iter().find(|o| o.id == part)?;
    let (min, max) = occurrence.source.enclosing_box()?;
    let middle = Vector3::from(min).lerp(&Vector3::from(max), 0.5);
    Some((occurrence.placement, Point3::from(middle)))
}

/// The middle of the box around `part` where `model`, which shows no exploded view, places it.
#[must_use]
pub fn middle_in(model: &BuiltModel, part: Uuid) -> Option<Point3<f64>> {
    let (placement, middle) = middle_of(model, part)?;
    Some(placement * middle)
}

impl BuiltAssembly {
    /// The middle of the box around `part` where it really stands.
    #[must_use]
    pub fn middle(&self, part: Uuid) -> Option<Point3<f64>> {
        Some(self.placement(part)? * middle_of(&self.model, part)?.1)
    }

    /// The way out of the flat face `snap` sits on where its part really stands, `None` for a
    /// snap on no flat face.
    fn snap_way_out(&self, snap: &Snap) -> Option<Vector3<f64>> {
        let occurrences = &self.model.occurrences;
        let source = &occurrences.iter().find(|o| o.id == snap.instance)?.source;
        let out = way_out(&source.names, &source.shape, &snap.at, snap.on.as_ref())?;
        Some(self.placement(snap.instance)? * out)
    }

    /// Which way along the Z axis of `axis` `part` comes out of the hole it goes through in
    /// `other`: towards the end where it is wider than the hole, like a bolt's head. `None`
    /// when it is in no hole around the axis, or wider at both ends or at none.
    fn headed(&self, part: Uuid, other: Uuid, axis: &Isometry3<f64>) -> Option<f64> {
        let from_axis = |of: Uuid| Some(axis.inverse() * self.placement(of)?);
        let shape = |of: Uuid| {
            let occurrence = self.model.occurrences.iter().find(|o| o.id == of)?;
            Some(&occurrence.source.shape)
        };
        let into_axis = from_axis(other)?;
        let mut holes: Vec<(f64, [f64; 2])> = Vec::new();
        for face in shape(other)?.faces() {
            let Some(span) = face.cylinder_span().filter(|span| !span.boss) else {
                continue;
            };
            let ends = [span.start, span.end].map(|end| into_axis * Point3::from(end));
            if ends.iter().all(|end| end.xy().coords.norm() < SLACK) {
                let [a, b] = ends.map(|end| end.z);
                holes.push((face.cylinder_radius()?, [a.min(b), a.max(b)]));
            }
        }
        if holes.is_empty() {
            return None;
        }

        let into_axis = from_axis(part)?;
        let outline: Vec<(f64, f64)> = shape(part)?
            .edges()
            .filter_map(|edge| edge.sample(OUTLINE))
            .flatten()
            .map(|at| into_axis * Point3::new(at.x(), at.y(), at.z()))
            .map(|at| (at.xy().coords.norm(), at.z))
            .collect();
        let above = |z: f64| outline.iter().any(|(_, at)| *at > z + SLACK);
        let below = |z: f64| outline.iter().any(|(_, at)| *at < z - SLACK);
        holes.retain(|(_, [low, high])| below(*high) && above(*low));
        let narrowest = holes.iter().map(|(radius, _)| *radius);
        let radius = narrowest.fold(f64::INFINITY, f64::min) + SLACK;
        holes.retain(|(hole, _)| *hole <= radius);
        let low = holes.iter().map(|(_, [low, _])| *low).reduce(f64::min)?;
        let high = holes.iter().map(|(_, [_, high])| *high).reduce(f64::max)?;

        let wide = outline.iter().filter(|(from, _)| *from > radius);
        let (mut under, mut over) = (false, false);
        for (_, at) in wide {
            under |= *at < low - SLACK;
            over |= *at > high + SLACK;
        }
        (under != over).then_some(if over { 1.0 } else { -1.0 })
    }
}

/// A line the Explode dialog offers to move the parts of the open step along.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepArrow {
    /// 0 to 2 along X, Y and Z of the assembly, else [`StepArrow::WAY_OUT`] or [`StepArrow::OWN`].
    pub line: u8,
    pub along: Along,
    /// The unit direction in the assembly.
    pub direction: Vector3<f64>,
    /// The middle of the parts at a value of 0.
    pub zero: Point3<f64>,
    /// How far the parts moved along the line, in millimeters.
    pub value: f64,
}

impl StepArrow {
    /// The line of an arrow along the joint of the first part.
    pub const WAY_OUT: u8 = 3;
    /// The line of an arrow along another direction the step has.
    pub const OWN: u8 = 4;
}

/// A step moving `instances` along `along`, no distance yet.
#[must_use]
pub fn new_step(instances: BTreeSet<Uuid>, along: Along) -> ExplodeStep {
    ExplodeStep {
        id: Uuid::new_v4(),
        instances,
        along,
        distance: 0.0,
        evenly: false,
    }
}

/// The direction of a step until a joint or the user gives another.
pub const UP: Along = Along::of_assembly([0.0, 0.0, 1.0]);

impl<'a> ItemTool<'a> {
    /// The exploded view of the open Explode dialog.
    #[must_use]
    pub fn explosion(&self) -> Option<&'a Explosion> {
        self.draft()?.draft.item.explosion()
    }

    /// The axis of the joint placing `part`, pointing the way the part comes off the one it is
    /// joined to: towards its head when it goes through a hole there, else out of the flat face
    /// the joint sits on, else out of the side it sits on, or towards `part` where it sits on no
    /// side, as on its origin. `None` without a joint on `part`.
    #[must_use]
    pub fn way_out(&self, built: &BuiltAssembly, part: Uuid) -> Option<Along> {
        let ((id, _), joint) = built
            .joint_moves
            .iter()
            .zip(&built.applied)
            .filter(|(_, joint)| joint.parts().contains(&part))
            .min_by_key(|((_, moved), _)| *moved != Some(part))?;
        let other = joint.parts().into_iter().find(|p| *p != part)?;
        let snap = self
            .assembly
            .joint(*id)
            .into_iter()
            .flat_map(|joint| [&joint.first, &joint.second])
            .flatten()
            .find(|snap| snap.instance == other);
        let axis = joint.axis.rotation * Vector3::z();
        let out_of_face = snap
            .and_then(|snap| built.snap_way_out(snap))
            .map(|out| out.dot(&axis))
            .filter(|along| along.abs() > ALONG_AXIS);
        let side = if let Some(head) = built.headed(part, other, &joint.axis) {
            head
        } else if let Some(along) = out_of_face {
            along
        } else {
            let middle = built.middle(other)?;
            let from_side = (Point3::from(joint.axis.translation.vector) - middle).dot(&axis);
            let on_origin = snap.is_some_and(|s| matches!(s.at, SnapGeometry::Origin { .. }));
            if on_origin || from_side.abs() <= OFF_MIDDLE {
                (built.middle(part)? - middle).dot(&axis)
            } else {
                from_side
            }
        };
        let axis = if side < 0.0 { -axis } else { axis };
        Some(Along::of_part(part, &built.placement(part)?, axis))
    }

    /// A new exploded view of one step moving `parts`, along the way out of the first of them
    /// that `built` joins.
    #[must_use]
    pub fn new_explosion(&self, parts: &[Uuid], built: Option<&BuiltAssembly>) -> Explosion {
        let along = built.and_then(|b| parts.iter().find_map(|part| self.way_out(b, *part)));
        Explosion {
            id: Uuid::new_v4(),
            name: next_explosion_name(self.assembly),
            steps: vec![new_step(
                parts.iter().copied().collect(),
                along.unwrap_or(UP),
            )],
            trails: true,
        }
    }

    /// The step the dialog has open: the last one the view shows, else the last of the list.
    #[must_use]
    pub fn open_step(&self) -> Option<&'a ExplodeStep> {
        let explosion = self.explosion()?;
        let until = self.session.exploded.map(|e| e.extent);
        explosion
            .steps
            .iter()
            .find(|step| Some(Extent::UpTo(step.id)) == until)
            .or_else(|| explosion.steps.last())
    }

    /// Opens the step `id`, the view showing the steps up to it.
    #[must_use]
    pub fn show_step(&self, id: Uuid) -> Writes {
        let mut writes = Writes::new();
        let exploded = self.explosion().map(|e| Exploded {
            explosion: e.id,
            extent: Extent::UpTo(id),
        });
        if exploded.is_some() && self.session.exploded != exploded {
            writes.session(SessionChange::Explode(exploded));
        }
        writes
    }

    /// The middle of the box around the parts of the open step that show, where the steps
    /// before it leave them. `None` while none shows.
    fn step_middle(&self, built: &BuiltAssembly) -> Option<Point3<f64>> {
        let (explosion, open) = (self.explosion()?, self.open_step()?);
        let before = explosion
            .steps
            .iter()
            .take_while(|s| s.id != open.id)
            .last();
        let shifts = before.map_or_else(BTreeMap::new, |step| {
            let middle = |part| built.middle(part);
            explosion.shifts(&built.places(), Extent::UpTo(step.id), &middle)
        });
        let mut around: Option<(Point3<f64>, Point3<f64>)> = None;
        for occurrence in &built.model.occurrences {
            if !occurrence.shown || !open.instances.contains(&occurrence.id) {
                continue;
            }
            let (Some(place), Some((low, high))) = (
                built.placement(occurrence.id),
                occurrence.source.enclosing_box(),
            ) else {
                continue;
            };
            let shift = shifts.get(&occurrence.id).copied().unwrap_or_default();
            for corner in 0..8 {
                let pick = |i: usize| {
                    if corner >> i & 1 == 0 {
                        low[i]
                    } else {
                        high[i]
                    }
                };
                let at = place * Point3::new(pick(0), pick(1), pick(2)) + shift;
                around = Some(around.map_or((at, at), |(min, max)| (min.inf(&at), max.sup(&at))));
            }
        }
        around.map(|(min, max)| nalgebra::center(&min, &max))
    }

    /// The arrows of the open step in the view: its own direction with its distance, the way
    /// out of its first joined part and the axes of the assembly, each line once.
    #[must_use]
    pub fn arrows(&self, built: &BuiltAssembly) -> Vec<StepArrow> {
        let (Some(open), Some(middle)) = (self.open_step(), self.step_middle(built)) else {
            return Vec::new();
        };
        let places = built.places();
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let own = open.along.direction(&places);
        let shown = own.map_or(middle, |own| middle + own * open.distance);
        let way_out = open
            .instances
            .iter()
            .find_map(|part| self.way_out(built, *part));
        let mut arrows: Vec<StepArrow> = Vec::new();
        for along in [Some(open.along), way_out]
            .into_iter()
            .flatten()
            .chain(axes.map(Along::of_assembly))
        {
            let Some(direction) = along.direction(&places) else {
                continue;
            };
            if arrows.iter().any(|a| parallel(&a.direction, &direction)) {
                continue;
            }
            let is = |other: &Vector3<f64>| parallel(&direction, other);
            let line = (0u8..)
                .zip(axes)
                .find(|(_, axis)| is(&Vector3::from(*axis)))
                .map(|(line, _)| line);
            let follows_joint = way_out
                .and_then(|w| w.direction(&places))
                .is_some_and(|w| is(&w));
            let carries = own.is_some() && arrows.is_empty();
            arrows.push(StepArrow {
                line: line.unwrap_or(if follows_joint {
                    StepArrow::WAY_OUT
                } else {
                    StepArrow::OWN
                }),
                along,
                direction,
                zero: if carries { middle } else { shown },
                value: if carries { open.distance } else { 0.0 },
            });
        }
        arrows
    }

    pub(super) fn set_steps(&self, steps: Vec<ExplodeStep>) -> Vec<AssemblyTransaction> {
        self.explosion()
            .filter(|e| e.steps != steps)
            .map(|e| AssemblyTransaction::EditExplosion {
                id: e.id,
                change: ExplosionChange::SetSteps(steps),
            })
            .into_iter()
            .collect()
    }

    /// The edit showing the way each part took, or not.
    #[must_use]
    pub fn set_trails(&self, trails: bool) -> Vec<AssemblyTransaction> {
        self.explosion()
            .filter(|e| e.trails != trails)
            .map(|e| AssemblyTransaction::EditExplosion {
                id: e.id,
                change: ExplosionChange::SetTrails(trails),
            })
            .into_iter()
            .collect()
    }

    /// The edit making `change` to the open step, none when it changes nothing.
    #[must_use]
    pub fn edit_step(&self, change: impl FnOnce(&mut ExplodeStep)) -> Vec<AssemblyTransaction> {
        let (Some(explosion), Some(open)) = (self.explosion(), self.open_step()) else {
            return Vec::new();
        };
        let mut steps = explosion.steps.clone();
        if let Some(step) = steps.iter_mut().find(|s| s.id == open.id) {
            change(step);
        }
        self.set_steps(steps)
    }

    /// The edit adding `parts` to the open step, or taking them out when it holds them all.
    /// The first part of a step without a distance brings its way out from `built` along, unless
    /// `chosen` says the user gave the direction.
    #[must_use]
    pub fn toggle_step_parts(
        &self,
        parts: &[Uuid],
        built: Option<&BuiltAssembly>,
        chosen: bool,
    ) -> Vec<AssemblyTransaction> {
        self.edit_step(|step| {
            if parts.iter().all(|part| step.instances.contains(part)) {
                step.instances.retain(|part| !parts.contains(part));
                return;
            }
            if step.instances.is_empty() && step.distance == 0.0 && !chosen {
                let way_out = built.and_then(|b| parts.iter().find_map(|p| self.way_out(b, *p)));
                step.along = way_out.unwrap_or(UP);
            }
            step.instances.extend(parts);
        })
    }

    /// The edit putting `step` behind every other one.
    #[must_use]
    pub fn add_step(&self, step: ExplodeStep) -> Vec<AssemblyTransaction> {
        self.explosion().map_or_else(Vec::new, |explosion| {
            self.set_steps(explosion.steps.iter().cloned().chain([step]).collect())
        })
    }

    /// Pulling the arrow `along` starts: the edit turning the open step that way, or a new step
    /// behind it with the same parts once it has a distance along another line, and the step
    /// the pull moves.
    #[must_use]
    pub fn pull(&self, along: Along, built: &BuiltAssembly) -> (Vec<AssemblyTransaction>, Uuid) {
        let (Some(explosion), Some(open)) = (self.explosion(), self.open_step()) else {
            return (Vec::new(), Uuid::nil());
        };
        let places = built.places();
        let same = match (along.direction(&places), open.along.direction(&places)) {
            (Some(a), Some(b)) => parallel(&a, &b),
            _ => false,
        };
        if same || open.distance == 0.0 {
            let turned = if same { open.along } else { along };
            return (self.edit_step(|step| step.along = turned), open.id);
        }
        let step = new_step(open.instances.clone(), along);
        let id = step.id;
        let mut steps = explosion.steps.clone();
        let after = steps
            .iter()
            .position(|s| s.id == open.id)
            .map_or(0, |i| i + 1);
        steps.insert(after, step);
        (self.set_steps(steps), id)
    }

    /// The edit deleting the step `id`. The last step empties instead, so one is always open.
    #[must_use]
    pub fn delete_step(&self, id: Uuid) -> Vec<AssemblyTransaction> {
        let Some(explosion) = self.explosion() else {
            return Vec::new();
        };
        let mut steps = explosion.steps.clone();
        steps.retain(|step| step.id != id);
        if steps.is_empty() {
            steps.push(new_step(BTreeSet::new(), UP));
        }
        self.set_steps(steps)
    }

    /// The edit moving the step `id` in the list.
    #[must_use]
    pub fn move_step(&self, id: Uuid, to: StepMove) -> Vec<AssemblyTransaction> {
        let Some(explosion) = self.explosion() else {
            return Vec::new();
        };
        let mut steps = explosion.steps.clone();
        let Some(from) = steps.iter().position(|step| step.id == id) else {
            return Vec::new();
        };
        let step = steps.remove(from);
        let at = match to {
            StepMove::Up => from.saturating_sub(1),
            StepMove::Down => (from + 1).min(steps.len()),
            StepMove::Before(next) if next == id => from,
            StepMove::Before(next) => steps
                .iter()
                .position(|step| step.id == next)
                .unwrap_or(steps.len()),
            StepMove::Last => steps.len(),
        };
        steps.insert(at, step);
        self.set_steps(steps)
    }

    /// The edit dropping every step without parts or distance, which Accept makes first.
    #[must_use]
    pub fn without_empty_steps(&self) -> Vec<AssemblyTransaction> {
        self.explosion().map_or_else(Vec::new, |explosion| {
            self.set_steps(
                explosion
                    .steps
                    .iter()
                    .filter(|step| step.moves())
                    .cloned()
                    .collect(),
            )
        })
    }

    /// The change adding a copy of the exploded view `id` under the next free name.
    #[must_use]
    pub fn duplicate_explosion(&self, id: Uuid) -> Writes {
        let copied = self.assembly.explosion(id).map(|explosion| {
            let copy = explosion.duplicate(next_explosion_name(self.assembly));
            AssemblyTransaction::AddExplosion(copy)
        });
        copied.into_iter().collect()
    }

    /// What blocks Accept of the drafted exploded view, `None` when nothing does or no Explode
    /// dialog is open.
    #[must_use]
    pub fn explode_blocker(&self) -> Option<ExplodeBlocker> {
        let steps = &self.explosion()?.steps;
        if steps.iter().any(ExplodeStep::moves) {
            None
        } else if steps.iter().any(|step| !step.instances.is_empty()) {
            Some(ExplodeBlocker::Distance)
        } else {
            Some(ExplodeBlocker::Parts)
        }
    }
}

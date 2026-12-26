//! The gears two joints turn: the motion their teeth give a link, what keeps them from meshing
//! and the turn that interlocks them.

use crate::build::BuiltAssembly;
use crate::joint_solver::JOINT_TOLERANCE;
use crate::linkage::Bodies;
use crate::motion_link::LinkedMotion;
use crate::number::Number;
use modeling_module::operation::gear::{BuiltGear, Gear};
use modeling_module::operation::sketch::ResolvedFrame;
use modeling_module::persistent_data::BuiltModel;
use nalgebra::{Isometry3, Point3, Vector3};
use sketch_solver::math;
use std::f64::consts::TAU;
use uuid::Uuid;

/// The smallest gap or difference in millimeters named, as the dialog shows two decimals.
const NAMED: f64 = 0.01;
/// The largest tilt between two axes, in radians, that still counts as parallel.
const PARALLEL: f64 = 1e-4;
/// How far teeth may be off the middle of a gap, in pitches, and count as interlocked.
const INTERLOCKED: f64 = 1e-3;

/// The gear a joint turns, where it lies in the assembly.
#[derive(Debug, Clone, PartialEq)]
struct JointGear {
    gear: Gear,
    frame: ResolvedFrame,
    part: Uuid,
    /// The body it turns on, see [`BuiltAssembly::body`].
    on: Option<Uuid>,
    /// The axis it turns about against the clock as the joint's angle grows.
    turns: Vector3<f64>,
}

impl JointGear {
    /// The degrees from one tooth to the next.
    fn pitch_deg(&self) -> f64 {
        360.0 / f64::from(self.gear.teeth)
    }

    /// How far the direction `to` from the center is past the first tooth, in pitches.
    fn past_tooth(&self, to: &Vector3<f64>) -> f64 {
        let angle = math::atan2(to.dot(&self.frame.y_axis), to.dot(&self.frame.x_axis));
        (angle - self.gear.turn) / TAU * f64::from(self.gear.teeth)
    }
}

/// Two gears that turn on the same body, each about the axis of its own joint.
#[derive(Debug, Clone, PartialEq)]
pub struct GearPair([JointGear; 2]);

/// What keeps the teeth of two gears from meshing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Misfit {
    /// The angle between the axes, in degrees.
    Tilted(f64),
    /// The modules of both, in millimeters.
    Modules([f64; 2]),
    /// The distance between the axes and the one the teeth need, in millimeters.
    Distance { is: f64, needed: f64 },
    /// How far the gears lie apart along their axes, in millimeters, 0 where their ends touch.
    Apart(f64),
}

impl Misfit {
    /// Whether no turn of a gear can put its teeth into the gaps of the other.
    #[must_use]
    pub const fn never_meshes(self) -> bool {
        matches!(self, Self::Tilted(_) | Self::Modules(_))
    }
}

impl GearPair {
    #[must_use]
    pub fn teeth(&self) -> [u32; 2] {
        self.0.each_ref().map(|gear| gear.gear.teeth)
    }

    /// Whether the angle of one joint falls while the other grows as the teeth roll.
    #[must_use]
    pub fn rolls_reversed(&self) -> bool {
        let [first, second] = &self.0;
        first.turns.dot(&second.turns) > 0.0
    }

    /// Whether both gears grow the same way.
    fn alike(&self) -> bool {
        let [first, second] = &self.0;
        first.frame.normal.dot(&second.frame.normal) > 0.0
    }

    /// From the first center to the second, across the axis of the first.
    fn across(&self) -> Vector3<f64> {
        let [first, second] = &self.0;
        let apart = second.frame.origin - first.frame.origin;
        apart - first.frame.normal * first.frame.normal.dot(&apart)
    }

    /// What keeps the teeth from meshing where the gears lie.
    #[must_use]
    pub fn misfit(&self) -> Option<Misfit> {
        let [first, second] = &self.0;
        let normal = first.frame.normal;
        let tilt = normal.cross(&second.frame.normal).norm();
        if tilt > PARALLEL {
            let along = normal.dot(&second.frame.normal).abs();
            return Some(Misfit::Tilted(math::atan2(tilt, along).to_degrees()));
        }
        let modules = [first.gear.module, second.gear.module];
        let [one, other] = modules.map(|module| (module / NAMED).round());
        if (one - other).abs() > 0.5 {
            return Some(Misfit::Modules(modules));
        }
        let is = self.across().norm();
        let distances =
            [(first, second), (second, first)].map(|(a, b)| a.gear.partner(b.gear.teeth).distance);
        // Both dialogs name a distance, which differ by what the modules do.
        let [needed, _] = distances;
        if distances.iter().all(|needed| (is - needed).abs() >= NAMED) {
            return Some(Misfit::Distance { is, needed });
        }
        let start = normal.dot(&(second.frame.origin - first.frame.origin));
        let end = if self.alike() {
            start + second.gear.width
        } else {
            start - second.gear.width
        };
        let gap = (start.min(end) - first.gear.width).max(-start.max(end));
        (gap > -NAMED).then_some(Misfit::Apart(if gap < NAMED { 0.0 } else { gap }))
    }

    /// How far the second gear's teeth are past the middle of the first one's gaps, in pitches
    /// against the clock around its own direction, from -0.5 to 0.5.
    fn off(&self) -> Option<f64> {
        let across = self.across();
        if self.misfit().is_some_and(Misfit::never_meshes) || across.norm() < NAMED {
            return None;
        }
        let [first, second] = &self.0;
        let gap = 0.5 - first.past_tooth(&across);
        let past = second.past_tooth(&-across);
        // Beside each other, teeth counted against the clock on both run opposite ways.
        let off = if self.alike() { past - gap } else { past + gap };
        Some(off - off.round())
    }

    /// Whether the second gear's teeth lie in the middle of the first one's gaps, `None` where no
    /// turn puts them there.
    #[must_use]
    pub fn interlocked(&self) -> Option<bool> {
        Some(self.off()?.abs() < INTERLOCKED)
    }

    /// The turns of the second joint, in degrees, that put its teeth into the middle of the first
    /// one's gaps, the shorter first. Empty where none does.
    #[must_use]
    pub fn interlocking(&self) -> Vec<f64> {
        let Some(off) = self.off() else {
            return Vec::new();
        };
        let second = &self.0[1];
        let way = second.turns.dot(&second.frame.normal).signum();
        [off, off - 1.0_f64.copysign(off)]
            .map(|off| off * way * second.pitch_deg())
            .to_vec()
    }

    /// `motion` with the numbers the teeth give it.
    #[must_use]
    pub fn drives(&self, mut motion: LinkedMotion) -> LinkedMotion {
        let teeth = self.teeth();
        for (side, other) in motion.sides.iter_mut().zip([teeth[1], teeth[0]]) {
            if let Some(side) = side {
                side.per = f64::from(other);
            }
        }
        motion.teeth = Some(teeth);
        motion
    }
}

/// Adds the gears of `model`, which lies at `placement`, also those of the parts it places.
fn gears_of(model: &BuiltModel, placement: &Isometry3<f64>, into: &mut Vec<BuiltGear>) {
    into.extend(model.gears.iter().map(|gear| BuiltGear {
        frame: gear.frame.moved(placement),
        ..gear.clone()
    }));
    for part in &model.occurrences {
        gears_of(&part.source, &(placement * part.placement), into);
    }
}

/// Whether the center line of a gear at `frame` is the Z axis of `axis`, as near as joints hold.
fn turns_about(frame: &ResolvedFrame, axis: &Isometry3<f64>) -> bool {
    let along = axis * Vector3::z();
    let off = frame.origin - Point3::from(axis.translation.vector);
    (off - along * along.dot(&off)).norm() < JOINT_TOLERANCE
        && along.cross(&frame.normal).norm() < JOINT_TOLERANCE
}

impl BuiltAssembly {
    /// The gears the angles of both joints of `motion` turn, `None` unless each joint turns one on
    /// the same body.
    #[must_use]
    pub fn gear_pair(&self, motion: &LinkedMotion) -> Option<GearPair> {
        let sides = motion.both()?;
        if sides.iter().any(|side| side.number != Number::Angle) {
            return None;
        }
        let [first, second] = [self.gear_of(sides[0].joint)?, self.gear_of(sides[1].joint)?];
        let pair = GearPair([first, second].map(|gear| JointGear {
            on: gear.on.and_then(|on| self.body(on)),
            ..gear
        }));
        let [first, second] = &pair.0;
        (first.part != second.part && first.on == second.on).then_some(pair)
    }

    /// The body of `part`, `None` when it is fixed to a grounded part.
    fn body(&self, part: Uuid) -> Option<Uuid> {
        let bodies = (self.bodies).get_or_init(|| Bodies::of(self.jointed()).into_merged());
        bodies.get(&part).copied().flatten()
    }

    /// The gear the applied `joint` turns: the one of the part it moves, else of its other part,
    /// with that part's opposite as what it turns on.
    fn gear_of(&self, joint: Uuid) -> Option<JointGear> {
        let index = self
            .applied
            .iter()
            .position(|applied| applied.id == joint)?;
        let applied = &self.applied[index];
        let moved = self.moves[index].1.unwrap_or_else(|| applied.parts()[0]);
        let axis = applied.axis * Vector3::z();
        [(moved, axis), (applied.other(moved), -axis)]
            .into_iter()
            .find_map(|(part, turns)| {
                let BuiltGear { gear, frame, .. } = self.gear_about(part, &applied.axis)?;
                Some(JointGear {
                    gear,
                    frame,
                    part,
                    on: Some(applied.other(part)),
                    turns,
                })
            })
    }

    /// The gear of `part` whose axis is `axis`, `None` unless it has exactly one.
    fn gear_about(&self, part: Uuid, axis: &Isometry3<f64>) -> Option<BuiltGear> {
        let path = self.paths.iter().find(|(id, _)| *id == part);
        let mut model = &self.model;
        for instance in path.map_or_else(|| std::slice::from_ref(&part), |(_, path)| path) {
            let placed = model.occurrences.iter().find(|o| o.id == *instance)?;
            model = &placed.source;
        }
        let mut gears = Vec::new();
        gears_of(model, &self.jointed().stand(part)?.placement, &mut gears);
        gears.retain(|gear| turns_about(&gear.frame, axis));
        gears.pop().filter(|_| gears.is_empty())
    }
}

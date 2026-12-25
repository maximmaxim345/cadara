//! Joints: one instance placed against another by matching two snap points.

use crate::build::BuiltAssembly;
use crate::linkage::JointValue;
use crate::number::{axis_index, Number, Numbered};
use crate::swing::{nearest, BallTurn, Swing, MOST_TILT};
use modeling_module::expression::Parameter;
use modeling_module::occurrence::Occurrence;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::{
    open_cylinder_end, picked_in, settled, snapped_sphere, FaceNormal, SnapError, SnapGeometry,
};
use modeling_module::topo::name::TopoRef;
use modeling_module::topo::registry::NameRegistry;
use nalgebra::{Isometry3, Quaternion, UnitQuaternion, Vector3};
use occara::shape::Shape;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// How much wider than its hole, relative to the hole's radius, a boss may be and still seat.
pub const FIT_TOLERANCE: f64 = 1e-6;
/// The largest change, in degrees, a roll makes to a value it leaves.
const ROLLED: f64 = 1e-6;

/// The largest difference, in degrees and millimeters, at which a joint stands at a value.
const STANDS: f64 = 1e-6;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum JointKind {
    #[default]
    Rigid,
    Revolute,
    Slider,
    Cylindrical,
    /// Slides across the joint axis, the normal of its plane, and turns about it.
    Planar,
    /// Turns every way about the point where the snaps meet.
    Ball,
}

impl JointKind {
    /// Whether the joint leaves the turn about its axis free.
    #[must_use]
    pub const fn turns(self) -> bool {
        matches!(
            self,
            Self::Revolute | Self::Cylindrical | Self::Planar | Self::Ball
        )
    }

    /// Whether the joint leaves the shift along its axis free.
    #[must_use]
    pub const fn slides(self) -> bool {
        matches!(self, Self::Slider | Self::Cylindrical)
    }

    /// Whether the joint leaves the shifts across its axis free.
    #[must_use]
    pub const fn slides_across(self) -> bool {
        matches!(self, Self::Planar)
    }

    /// Whether the joint leaves the tilt off its axis free.
    #[must_use]
    pub const fn swings(self) -> bool {
        matches!(self, Self::Ball)
    }

    /// Whether the joint leaves `number` free.
    #[must_use]
    pub const fn leaves(self, number: Number) -> bool {
        match number {
            Number::Angle => self.turns(),
            Number::Offset => self.slides(),
            Number::Across(_) => self.slides_across(),
            Number::Tilt | Number::Direction => self.swings(),
            Number::Position(_) | Number::Rotation(_) | Number::Count | Number::Spacing => false,
        }
    }
}

/// The axis of the second snap's frame a joint moves about or along.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum JointAxis {
    X,
    Y,
    #[default]
    Z,
}

impl JointAxis {
    #[must_use]
    pub fn direction(self) -> Vector3<f64> {
        match self {
            Self::X => Vector3::x(),
            Self::Y => Vector3::y(),
            Self::Z => Vector3::z(),
        }
    }

    /// The other two axes in the order of a joint's two offsets across this one.
    #[must_use]
    pub const fn across(self) -> [Self; 2] {
        match self {
            Self::X => [Self::Y, Self::Z],
            Self::Y => [Self::X, Self::Z],
            Self::Z => [Self::X, Self::Y],
        }
    }

    /// The turn taking Z onto this axis.
    #[must_use]
    pub fn from_z(self) -> UnitQuaternion<f64> {
        let quarter = std::f64::consts::FRAC_PI_2;
        match self {
            Self::X => UnitQuaternion::from_axis_angle(&Vector3::y_axis(), quarter),
            Self::Y => UnitQuaternion::from_axis_angle(&Vector3::x_axis(), -quarter),
            Self::Z => UnitQuaternion::identity(),
        }
    }

    /// The axes the part of a Ball joint on this one leans toward in direction 0 and 90, the next
    /// two in the order X, Y, Z, X.
    #[must_use]
    pub const fn leans(self) -> [Self; 2] {
        match self {
            Self::X => [Self::Y, Self::Z],
            Self::Y => [Self::Z, Self::X],
            Self::Z => [Self::X, Self::Y],
        }
    }

    /// The frame a Ball joint turns its part in, Z along this axis and X and Y along
    /// [`Self::leans`]. Saved tilts mean this, so it never changes.
    #[must_use]
    pub fn ball_frame(self) -> UnitQuaternion<f64> {
        // A third of a turn about the diagonal swaps the axes without rounding.
        let half = match self {
            Self::X => 0.5,
            Self::Y => -0.5,
            Self::Z => return UnitQuaternion::identity(),
        };
        UnitQuaternion::new_unchecked(Quaternion::new(0.5, half, half, half))
    }
}

/// Bounds on one value of a joint, each `None` while off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl Limits {
    /// `value` moved inside the bounds that are on.
    #[must_use]
    pub fn clamp(self, value: f64) -> f64 {
        let value = self.max.map_or(value, |max| value.min(max));
        self.min.map_or(value, |min| value.max(min))
    }

    const fn is_off(self) -> bool {
        self.min.is_none() && self.max.is_none()
    }

    fn hash<H: Hasher>(self, state: &mut H) {
        for bound in [self.min, self.max] {
            bound.map(f64::to_bits).hash(state);
        }
    }
}

/// The limits of a joint's turn, in degrees, and of its slides along and across the axis, in millimeters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct JointLimits {
    pub angle: Limits,
    pub offset: Limits,
    /// Those of the offsets along [`JointAxis::across`].
    #[serde(default, skip_serializing_if = "across_off")]
    pub across: [Limits; 2],
    /// The most degrees a Ball joint tilts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt: Option<f64>,
}

fn across_off(across: &[Limits; 2]) -> bool {
    across.iter().all(|limits| limits.is_off())
}

impl JointLimits {
    fn hash<H: Hasher>(self, state: &mut H) {
        self.angle.hash(state);
        self.offset.hash(state);
        for limits in self.across {
            limits.hash(state);
        }
        self.tilt.map(f64::to_bits).hash(state);
    }
}

/// Names the subshapes of a snap anew on the part it lies on.
type Rename =
    fn(&NameRegistry, &Shape, &SnapGeometry, Option<&TopoRef>) -> (SnapGeometry, Option<TopoRef>);

/// A point with a full frame on one instance, named in the instance's source.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Snap {
    pub instance: Uuid,
    pub at: SnapGeometry,
    /// The face an edge, vertex or circle snap was picked from, whose normal is then its Z axis.
    pub on: Option<TopoRef>,
    /// Reads the normals of flat faces out of the material, which snaps saved before it read
    /// from the face's plane axis, into the material on some revolved, mirrored and chamfered faces.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub oriented: bool,
    /// How its frame is turned against the one its geometry gives, set when its instance becomes
    /// flexible or rigid, which reads that frame in other axes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turned: Option<Turn>,
}

/// A turn as a vector along its axis, as long as its angle in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Turn([f64; 3]);

impl Eq for Turn {}

impl Hash for Turn {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.map(f64::to_bits).hash(state);
    }
}

impl Turn {
    /// `None` for a `rotation` that turns nothing.
    #[must_use]
    pub fn of(rotation: &UnitQuaternion<f64>) -> Option<Self> {
        (rotation.angle() > NO_TURN)
            .then(|| Self(rotation.scaled_axis().map(f64::to_degrees).into()))
    }

    #[must_use]
    pub fn rotation(self) -> UnitQuaternion<f64> {
        UnitQuaternion::from_scaled_axis(Vector3::from(self.0).map(f64::to_radians))
    }
}

/// The rounding of a turn and back, in radians.
const NO_TURN: f64 = 1e-9;

impl Snap {
    #[must_use]
    pub const fn new(instance: Uuid, at: SnapGeometry, on: Option<TopoRef>) -> Self {
        Self {
            instance,
            at,
            on,
            oriented: true,
            turned: None,
        }
    }

    /// The normal the snap's flat faces read.
    #[must_use]
    pub const fn face_normal(&self) -> FaceNormal {
        FaceNormal::new(self.oriented)
    }

    /// The snap's frame in the assembly `model`, `None` when its instance or geometry is gone.
    #[must_use]
    pub fn frame(&self, model: &BuiltModel) -> Option<Isometry3<f64>> {
        model
            .occurrences
            .iter()
            .find(|o| o.id == self.instance)
            .and_then(|part| self.frame_on(part).ok())
    }

    /// The snap's frame on `part`, the placed instance it lies on.
    ///
    /// # Errors
    /// Returns the [`SnapError`] of geometry that is gone from the part.
    pub fn frame_on(&self, part: &Occurrence) -> Result<Isometry3<f64>, SnapError> {
        let frame = part.frame_at(&self.at, self.on.as_ref(), self.face_normal())?;
        Ok(self
            .turned
            .map_or(frame, |turned| frame * turned.rotation()))
    }

    /// The snap once `part`, the placed instance it lies on, becomes `flexible` or rigid, its frame
    /// where it was against the part inside it that it lies on. `None` for one that stays as it is.
    #[must_use]
    pub fn switched(&self, part: &Occurrence, flexible: bool) -> Option<Self> {
        let turn = part.turn_when_flexible(&self.at, self.on.as_ref(), self.face_normal());
        let turn = turn.ok().filter(|turn| Turn::of(turn).is_some())?;
        let own = self
            .turned
            .map_or_else(UnitQuaternion::identity, Turn::rotation);
        let turned = Turn::of(&(if flexible { turn.inverse() } else { turn } * own));
        Some(Self {
            turned,
            ..self.clone()
        })
    }

    /// The snap naming what it uses in the assembly `model`, also where the model repaired it.
    #[must_use]
    pub fn settled(&self, model: &BuiltModel) -> Self {
        self.renamed(model, settled)
    }

    /// The snap as picked in the assembly `model`, which stores where it lies on its part.
    #[must_use]
    pub fn picked_in(&self, model: &BuiltModel) -> Self {
        self.renamed(model, picked_in)
    }

    fn renamed(&self, model: &BuiltModel, rename: Rename) -> Self {
        let occurrence = model.occurrences.iter().find(|o| o.id == self.instance);
        occurrence.map_or_else(
            || self.clone(),
            |o| {
                let placed = self.at.map(|r| o.placed_reference(r));
                let on = self.on.as_ref().map(|r| o.placed_reference(r));
                let (at, on) = rename(&o.source.names, &o.source.shape, &placed, on.as_ref());
                Self {
                    at: at.map(|r| o.stored_reference(r)),
                    on: on.map(|r| o.stored_reference(&r)),
                    ..self.clone()
                }
            },
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Joint {
    pub id: Uuid,
    pub name: String,
    pub kind: JointKind,
    /// The joint holds `first`'s frame on `second`'s, turned to face it.
    pub first: Option<Box<Snap>>,
    pub second: Option<Box<Snap>>,
    /// The axis of `second`'s frame the motion runs about or along, and the angle turns about.
    pub axis: JointAxis,
    /// Shift of the first snap in the second snap's frame.
    pub offset: [f64; 3],
    /// Turn about the joint axis, of a Ball joint about the axis of the part it tilted.
    pub angle_deg: f64,
    /// The tilt of a Ball joint.
    #[serde(default, skip_serializing_if = "Swing::is_upright")]
    pub swing: Swing,
    /// Points both Z axes the same way instead of against each other.
    pub flip: bool,
    /// Hold the angle while the joint turns and the offsets it slides by.
    #[serde(default)]
    pub limits: JointLimits,
    /// Offsets and Angle typed as expressions, which the build evaluates over the values.
    #[serde(default, skip_serializing_if = "crate::number::Expressions::is_empty")]
    pub expressions: crate::number::Expressions,
    /// Solved with all other joints within their limits where it closes a loop. An assembly with
    /// a joint saved without it closes loops as before, so its parts stay where they were.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub together: bool,
}

impl Eq for Joint {}

impl Hash for Joint {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.name.hash(state);
        self.kind.hash(state);
        self.first.hash(state);
        self.second.hash(state);
        self.axis.hash(state);
        let Swing {
            tilt_deg,
            direction_deg,
        } = &self.swing;
        let turns = [&self.angle_deg, tilt_deg, direction_deg];
        for c in self.offset.iter().chain(turns) {
            c.to_bits().hash(state);
        }
        self.flip.hash(state);
        self.limits.hash(state);
        self.expressions.hash(state);
        self.together.hash(state);
    }
}

impl Joint {
    /// Whether a snap of the joint sits on `instance`.
    #[must_use]
    pub fn uses(&self, instance: Uuid) -> bool {
        [&self.first, &self.second]
            .into_iter()
            .flatten()
            .any(|snap| snap.instance == instance)
    }

    /// The frame on the part the joint holds still that the moved part turns about and slides
    /// along at its angle and offset: Z the way both grow, X at angle 0, the origin at offset 0.
    /// Of a Ball joint, whose Z tilts with the part, the origin is its center at every offset.
    /// `second_moves` when the build moved the second snap's part, `seated` when it seated a
    /// boss in a hole.
    #[must_use]
    pub fn motion_frame(
        &self,
        model: &BuiltModel,
        second_moves: bool,
        seated: bool,
    ) -> Option<Isometry3<f64>> {
        if second_moves {
            let half_turn =
                UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI);
            let first = self.first.as_deref()?.frame(model)?;
            return Some(first * self.facing(seated) * self.axis_frame() * half_turn);
        }
        let second = self.second.as_deref()?.frame(model)?;
        let mut shift = Vector3::from(self.offset);
        if self.kind.swings() {
            let center = second * nalgebra::Translation3::from(shift);
            return Some(center * self.axis_frame() * self.swing.rotation());
        }
        shift -= self.axis.direction() * shift.dot(&self.axis.direction());
        Some(second * nalgebra::Translation3::from(shift) * self.axis_frame())
    }

    /// The frame the joint's numbers count in, turned from the second snap's: Z along the joint
    /// axis, and of a Ball joint X where a tilt in direction 0 leans.
    #[must_use]
    pub fn axis_frame(&self) -> UnitQuaternion<f64> {
        if self.kind.swings() {
            self.axis.ball_frame()
        } else {
            self.axis.from_z()
        }
    }

    /// How the first snap's frame turns onto the second's: Z against Z, or along it with
    /// `flip`, the other way round when `seated`.
    #[must_use]
    pub fn facing(&self, seated: bool) -> UnitQuaternion<f64> {
        if self.flip == seated {
            UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI)
        } else {
            UnitQuaternion::identity()
        }
    }

    /// Whether the joint seats a boss in a hole: both snaps are open cylinder ends, one a boss
    /// and the other a hole at least as wide, `occurrences` holding their parts.
    #[must_use]
    pub fn seats_inside(&self, occurrences: &[Occurrence]) -> bool {
        let (Some(first), Some(second)) = (self.first.as_deref(), self.second.as_deref()) else {
            return false;
        };
        let end = |snap: &Snap| {
            let part = occurrences.iter().find(|o| o.id == snap.instance)?;
            let (source, at) = (&part.source, snap.at.map(|r| part.placed_reference(r)));
            open_cylinder_end(&source.names, &source.shape, &at, snap.face_normal())
        };
        let (Some(a), Some(b)) = (end(first), end(second)) else {
            return false;
        };
        let (boss, hole) = match (a.boss, b.boss) {
            (true, false) => (a, b),
            (false, true) => (b, a),
            _ => return false,
        };
        boss.radius <= hole.radius * (1.0 + FIT_TOLERANCE)
    }

    /// Its numbers as stored.
    pub(crate) fn set_to(&self) -> JointValue {
        JointValue {
            joint: self.id,
            angle_deg: self.angle_deg,
            offset: self.offset[axis_index(self.axis)],
            across: self.across(),
            swing: self.swing,
        }
    }

    /// The `flip` that holds a ball in a socket turned less than a quarter turn against how both
    /// lie in their parts, `None` unless one snap is the center of a ball and the other one of a
    /// socket, `occurrences` holding their parts.
    #[must_use]
    pub fn flip_as_drawn(&self, occurrences: &[Occurrence]) -> Option<bool> {
        let sphere = |snap: &Snap| {
            let part = occurrences.iter().find(|o| o.id == snap.instance)?;
            let at = snap.at.map(|r| part.placed_reference(r));
            snapped_sphere(&part.source.names, &part.source.shape, &at)
        };
        let (first_boss, first_z) = sphere(self.first.as_deref()?)?;
        let (second_boss, second_z) = sphere(self.second.as_deref()?)?;
        // The joint turns the two against each other.
        (first_boss != second_boss).then(|| first_z.dot(&second_z) > 1e-9)
    }

    /// The changes a drag to `angle_deg` and to `offset` mm along the joint axis makes, none for values it keeps.
    #[must_use]
    #[allow(
        clippy::float_cmp,
        reason = "a drag that ends where it started hands back the stored values themselves"
    )]
    pub fn dragged(&self, angle_deg: f64, offset: f64) -> Vec<JointChange> {
        let mut changes = Vec::new();
        if self.kind.turns() && angle_deg != self.angle_deg {
            changes.push(JointChange::SetAngle(angle_deg));
        }
        let axis = self.axis.direction();
        let along = self
            .offset
            .iter()
            .zip(axis.iter())
            .map(|(o, a)| o * a)
            .sum::<f64>();
        if self.kind.slides() && offset != along {
            changes.push(JointChange::SetOffset(std::array::from_fn(|i| {
                if axis[i] == 0.0 {
                    self.offset[i]
                } else {
                    offset
                }
            })));
        }
        changes
    }

    /// The turn of a Ball joint.
    #[must_use]
    pub const fn ball_turn(&self) -> BallTurn {
        BallTurn {
            swing: self.swing,
            angle_deg: self.angle_deg,
        }
    }

    /// Where a drag that turns this Ball joint's part `by` in the frame whose Z is the joint axis
    /// leaves it, within the limits. `snap` rounds its tilt and its angle, given where each was
    /// and where the roll takes it.
    #[must_use]
    pub fn rolled(&self, by: &UnitQuaternion<f64>, snap: impl Fn(f64, f64) -> f64) -> BallTurn {
        let stored = self.ball_turn();
        let most = self.limits.tilt.unwrap_or(MOST_TILT);
        let mut turn = stored.rolled(by, most);
        // The same turn counted so the limits hold it, where one way round does.
        if let (Some(min), Some(max)) = (self.limits.angle.min, self.limits.angle.max) {
            if max - min < 360.0 {
                turn.angle_deg = nearest(turn.angle_deg, f64::midpoint(min, max), 360.0);
            }
        }
        // A roll leaves a value but for rounding, which would snap it away from where it was.
        let moved = |to: f64, from: f64| {
            if (to - from).abs() <= ROLLED {
                from
            } else {
                snap(from, to)
            }
        };
        turn.angle_deg = (self.limits.angle).clamp(moved(turn.angle_deg, stored.angle_deg));
        // At the most tilt it reaches the limit itself, not the step before it.
        if turn.swing.tilt_deg < most {
            let tilt_deg = moved(turn.swing.tilt_deg, stored.swing.tilt_deg);
            turn.swing.tilt_deg = self.held_tilt(tilt_deg);
        }
        if turn.swing.tilt_deg <= 0.0 {
            turn.swing.direction_deg = stored.swing.direction_deg;
        }
        turn
    }

    fn held_tilt(&self, tilt_deg: f64) -> f64 {
        tilt_deg
            .min(self.limits.tilt.unwrap_or(MOST_TILT))
            .clamp(0.0, MOST_TILT)
    }

    /// The change a drag to the tilt `swing` makes, `None` when it keeps it.
    #[must_use]
    pub fn swung(&self, swing: Swing) -> Option<JointChange> {
        (self.kind.swings() && swing != self.swing).then_some(JointChange::SetSwing(swing))
    }

    /// The offsets along [`JointAxis::across`].
    #[must_use]
    pub fn across(&self) -> [f64; 2] {
        self.axis.across().map(|axis| self.offset[axis_index(axis)])
    }

    /// The change a drag to the offsets `across` the joint axis makes, `None` when it keeps them.
    #[must_use]
    #[allow(
        clippy::float_cmp,
        reason = "a drag that ends where it started hands back the stored values themselves"
    )]
    pub fn slid_across(&self, across: [f64; 2]) -> Option<JointChange> {
        if !self.kind.slides_across() || across == self.across() {
            return None;
        }
        let mut offset = self.offset;
        for (axis, to) in self.axis.across().into_iter().zip(across) {
            offset[axis_index(axis)] = to;
        }
        Some(JointChange::SetOffset(offset))
    }

    /// The changes storing the numbers at which `built` holds the parts of the joint, where a loop
    /// of joints took them from the stored ones, and whether an expression or a limit keeps a
    /// number at another value.
    pub(crate) fn standing(
        &self,
        parameters: &[Parameter],
        built: &BuiltAssembly,
    ) -> (Vec<JointChange>, bool) {
        let occurrences = &built.model.occurrences;
        let frame = |snap: Option<&Snap>| {
            let snap = snap?;
            let part = occurrences.iter().find(|o| o.id == snap.instance)?;
            // An exploded view shows it elsewhere.
            let part = Occurrence {
                placement: built.placement(part.id)?,
                ..part.clone()
            };
            let frame = part.frame_at(&snap.at, snap.on.as_ref(), snap.face_normal());
            frame.ok()
        };
        let frames = frame(self.first.as_deref()).zip(frame(self.second.as_deref()));
        let Some((first, second)) = frames else {
            return (Vec::new(), false);
        };
        let facing = self.facing(self.seats_inside(occurrences));
        let axis = self.axis_frame();
        let motion = axis.inverse() * (second.inverse() * first * facing.inverse()) * axis;

        let index = axis_index(self.axis);
        let (resolved, _) = self.resolved(parameters);
        if self.kind.swings() {
            return self.standing_turn(&resolved.ball_turn(), &motion.rotation);
        }
        let turn = motion.rotation.scaled_axis().z.to_degrees();
        let turns = ((resolved.angle_deg - turn) / 360.0).round();
        let mut kept = false;
        let mut value = |number, limits: Limits, own: f64, stored: f64, shown: f64| {
            if (shown - stored).abs() < STANDS {
                return own;
            }
            let limited = limits.clamp(shown);
            if self.expressions.get(number).is_some() || (limited - shown).abs() > STANDS {
                kept = true;
                return own;
            }
            limited
        };
        let (mut angle, mut offset) = (self.angle_deg, self.offset[index]);
        if self.kind.turns() {
            let shown = turns.mul_add(360.0, turn);
            let limits = self.limits.angle;
            angle = value(Number::Angle, limits, angle, resolved.angle_deg, shown);
        }
        if self.kind.slides() {
            let (stored, shown) = (resolved.offset[index], motion.translation.z);
            offset = value(Number::Offset, self.limits.offset, offset, stored, shown);
        }
        let mut changes = self.dragged(angle, offset);
        if self.kind.slides_across() {
            let shift = axis * motion.translation.vector;
            let mut across = self.across();
            for (i, axis) in self.axis.across().map(axis_index).into_iter().enumerate() {
                let (own, limits) = (across[i], self.limits.across[i]);
                let stored = resolved.offset[axis];
                across[i] = value(Number::Across(i), limits, own, stored, shift[axis]);
            }
            changes.extend(self.slid_across(across));
        }
        (changes, kept)
    }

    /// [`Self::standing`] of a Ball joint that turns its part by `shown`, `stored` its own turn.
    fn standing_turn(
        &self,
        stored: &BallTurn,
        shown: &UnitQuaternion<f64>,
    ) -> (Vec<JointChange>, bool) {
        if stored.rotation().angle_to(shown).to_degrees() < STANDS {
            return (Vec::new(), false);
        }
        let turn = BallTurn::near(shown, stored);
        let BallTurn { swing, angle_deg } = turn;
        let bound = [Number::Angle, Number::Tilt, Number::Direction]
            .into_iter()
            .any(|number| self.expressions.get(number).is_some());
        let beyond = (self.limits.angle.clamp(angle_deg) - angle_deg).abs() > STANDS
            || (self.held_tilt(swing.tilt_deg) - swing.tilt_deg).abs() > STANDS;
        if bound || beyond {
            return (Vec::new(), true);
        }
        let mut changes = self.dragged(angle_deg, 0.0);
        changes.extend(self.swung(swing));
        (changes, false)
    }

    /// The changes storing that it stands `at`, none for numbers it keeps.
    #[must_use]
    pub fn moved_to(&self, at: &JointValue) -> Vec<JointChange> {
        let mut changes = self.dragged(at.angle_deg, at.offset);
        changes.extend(self.slid_across(at.across));
        changes.extend(self.swung(at.swing));
        changes
    }

    pub fn apply_change(&mut self, change: JointChange) {
        match change {
            JointChange::SetKind(kind) => self.kind = kind,
            JointChange::SetFirst(snap) => self.first = snap,
            JointChange::SetSecond(snap) => self.second = snap,
            JointChange::SetAxis(axis) => self.axis = axis,
            JointChange::SetOffset(offset) => self.offset = offset,
            JointChange::SetAngle(angle) => self.angle_deg = angle,
            JointChange::SetSwing(swing) => self.swing = swing,
            JointChange::SetFlip(flip) => self.flip = flip,
            JointChange::SetLimits(limits) => self.limits = limits,
            JointChange::Rename(name) => self.name = name,
            JointChange::SetExpression(number, expression) => {
                crate::number::Numbered::set_expression(self, number, expression);
            }
            JointChange::SetTogether(together) => self.together = together,
        }
        self.hold_limits();
    }

    pub(crate) fn hold_limits(&mut self) {
        if self.kind.turns() {
            self.angle_deg = self.limits.angle.clamp(self.angle_deg);
        }
        if self.kind.slides() {
            let along = &mut self.offset[axis_index(self.axis)];
            *along = self.limits.offset.clamp(*along);
        }
        if self.kind.slides_across() {
            for (axis, limits) in self.axis.across().into_iter().zip(self.limits.across) {
                let across = &mut self.offset[axis_index(axis)];
                *across = limits.clamp(*across);
            }
        }
        if self.kind.swings() {
            self.swing.tilt_deg = self.held_tilt(self.swing.tilt_deg);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum JointChange {
    SetKind(JointKind),
    SetFirst(Option<Box<Snap>>),
    SetSecond(Option<Box<Snap>>),
    SetAxis(JointAxis),
    SetOffset([f64; 3]),
    SetAngle(f64),
    SetSwing(Swing),
    SetFlip(bool),
    SetLimits(JointLimits),
    Rename(String),
    /// Types a number as an expression, `None` leaving it its stored value.
    SetExpression(
        crate::number::Number,
        Option<modeling_module::expression::Expression>,
    ),
    /// Sets [`Joint::together`].
    SetTogether(bool),
}

impl JointChange {
    /// Whether this change and `earlier` set the same field.
    #[must_use]
    pub fn same_field(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (Self::SetExpression(a, _), Self::SetExpression(b, _)) => a == b,
            _ => std::mem::discriminant(self) == std::mem::discriminant(earlier),
        }
    }
}

impl Eq for JointChange {}

impl Hash for JointChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetKind(kind) => kind.hash(state),
            Self::SetFirst(snap) | Self::SetSecond(snap) => snap.hash(state),
            Self::SetAxis(axis) => axis.hash(state),
            Self::SetOffset(offset) => offset.iter().for_each(|c| c.to_bits().hash(state)),
            Self::SetAngle(angle) => angle.to_bits().hash(state),
            Self::SetSwing(swing) => {
                [swing.tilt_deg, swing.direction_deg]
                    .map(f64::to_bits)
                    .hash(state);
            }
            Self::SetFlip(flip) => flip.hash(state),
            Self::SetLimits(limits) => limits.hash(state),
            Self::Rename(name) => name.hash(state),
            Self::SetExpression(number, expression) => (number, expression).hash(state),
            Self::SetTogether(together) => together.hash(state),
        }
    }
}

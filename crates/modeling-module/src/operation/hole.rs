//! Hole steps: drilled holes without manual sketch + cut-extrude pairs.

use super::extrude::ExtrudeExtent;
use super::hole_size::HoleSize;
use super::on_cylinder::OnCylinder;
use super::sketch::{Point2D, ResolvedFrame, Sketch, SketchPlane};
use super::thread::Thread;
use crate::built_model::BuiltModel;
use crate::persistent_data::Step;
use crate::step_error::HoleError;
use crate::topo::name::{GeometryKey, TopoRef};
use nalgebra::{Point3, Vector2, Vector3};
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// Round holes or pockets drilled at `centers` on `plane` or at sketch `points`, or a round hole on a `cylinder`.
///
/// A hole with a `drill` reads `extent` from the plane along its drilling direction:
/// `Blind` to the depth where the tip starts, `ThroughAll` through every body that way, or both
/// ways when [`Drill::both_ways`], and
/// `UpToFace` or `UpToDatum` to where each axis meets the flat face's or datum's plane, or to a
/// curved face itself. Without a `drill` it reads `extent` like an extrude's from the plane,
/// with a flat end, and opens its counterbore or countersink toward the side it reaches.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Hole {
    pub plane: SketchPlane,
    /// The centers in the frame of `plane`.
    pub centers: Vec<Point2D>,
    pub kind: HoleKind,
    pub extent: ExtrudeExtent,
    /// The sketch points the hole drills at, followed when the sketch changes, in place of
    /// `plane` and `centers`.
    #[serde(default)]
    pub points: Option<SketchPoints>,
    /// Straight edges the first center keeps its distances to, across the plane.
    #[serde(default)]
    pub references: Vec<EdgeDistance>,
    #[serde(default)]
    pub drill: Option<Drill>,
    /// The screw size the numbers were filled for, dropped once the diameter changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<HoleSize>,
    /// The thread cut into the hole, which its shape doesn't show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<Box<Thread>>,
    /// The round edge the first center follows, which stays where `centers` puts it once
    /// that is gone or no longer round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concentric: Option<Box<TopoRef>>,
    /// What the first flat of a pocket runs along at a turn of 0, the longest straight edge of
    /// the face it was placed on. The plane's x axis without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub along: Option<Box<Along>>,
    /// The place on a cylindrical face the hole drills at, in place of `plane` and `centers`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cylinder: Option<Box<OnCylinder>>,
}

impl Default for Hole {
    /// Fusion's first hole, 5 mm across.
    fn default() -> Self {
        Self::new(5.0)
    }
}

impl Hole {
    /// The tip angle a new angled tip starts at, in radians, a twist drill's 118 degrees.
    pub const DRILL_TIP_ANGLE: f64 = 118.0_f64.to_radians();
    /// The countersink angle a new countersink starts at, in radians.
    pub const SINK_ANGLE: f64 = std::f64::consts::FRAC_PI_2;
    /// How much wider than the hole a new counterbore or countersink starts.
    const WIDER: f64 = 1.8;

    /// A simple hole of `diameter` twice as deep as wide with a drill tip, placed nowhere yet.
    #[must_use]
    pub fn new(diameter: f64) -> Self {
        Self {
            plane: SketchPlane::default(),
            centers: Vec::new(),
            kind: HoleKind::Simple { diameter },
            extent: ExtrudeExtent::Blind {
                depth: 2.0 * diameter,
            },
            points: None,
            references: Vec::new(),
            drill: Some(Drill {
                tip: HoleTip::Angle {
                    angle: Self::DRILL_TIP_ANGLE,
                },
                flipped: false,
                oriented: true,
                both_ways: false,
            }),
            size: None,
            thread: None,
            concentric: None,
            along: None,
            cylinder: None,
        }
    }

    /// The diameter, or the width across the flats of a hexagon.
    #[must_use]
    pub const fn diameter(&self) -> f64 {
        match self.kind {
            HoleKind::Simple { diameter }
            | HoleKind::Counterbore { diameter, .. }
            | HoleKind::Countersink { diameter, .. }
            | HoleKind::DShaft { diameter, .. }
            | HoleKind::Hexagon {
                width: diameter, ..
            } => diameter,
        }
    }

    /// How far a pocket is turned, in radians, `None` for a round hole.
    #[must_use]
    pub const fn turn(&self) -> Option<f64> {
        match self.kind {
            HoleKind::Hexagon { turn, .. } | HoleKind::DShaft { turn, .. } => Some(turn),
            _ => None,
        }
    }

    /// The shape of a pocket at a turn of 0, `None` for a round hole.
    #[must_use]
    pub const fn unturned(&self) -> Option<HoleKind> {
        match self.kind {
            HoleKind::Hexagon { width, .. } => Some(HoleKind::Hexagon { width, turn: 0.0 }),
            HoleKind::DShaft { diameter, flat, .. } => Some(HoleKind::DShaft {
                diameter,
                flat,
                turn: 0.0,
            }),
            _ => None,
        }
    }

    /// Whether the hole is a hexagon or a D instead of round.
    #[must_use]
    pub const fn is_pocket(&self) -> bool {
        self.turn().is_some()
    }

    /// Sets how far a D reaches from its round side to its flat, which makes a listed shaft a
    /// custom one unless it stays.
    pub fn set_flat(&mut self, value: f64) {
        if let HoleKind::DShaft { flat, .. } = &mut self.kind {
            if flat.to_bits() != value.to_bits() {
                self.size = None;
            }
            *flat = value;
        }
    }

    /// The diameter of the hole or of its recess, whichever is wider.
    #[must_use]
    pub const fn widest(&self) -> f64 {
        match self.kind {
            HoleKind::Counterbore {
                diameter,
                bore_diameter: recess,
                ..
            }
            | HoleKind::Countersink {
                diameter,
                sink_diameter: recess,
                ..
            } => diameter.max(recess),
            HoleKind::Simple { .. } | HoleKind::Hexagon { .. } | HoleKind::DShaft { .. } => {
                self.diameter()
            }
        }
    }

    /// Sets the diameter, which makes a hole sized for a screw a custom one unless it stays.
    pub fn set_diameter(&mut self, value: f64) {
        if self.diameter().to_bits() != value.to_bits() {
            self.size = None;
        }
        match &mut self.kind {
            HoleKind::Simple { diameter }
            | HoleKind::Counterbore { diameter, .. }
            | HoleKind::Countersink { diameter, .. }
            | HoleKind::DShaft { diameter, .. }
            | HoleKind::Hexagon {
                width: diameter, ..
            } => *diameter = value,
        }
    }

    /// The counterbore of the screw the hole is sized for, else one sized from the hole: as deep
    /// as the hole is wide, at most half its depth.
    #[must_use]
    pub fn counterbore(&self) -> HoleKind {
        let diameter = self.diameter();
        if let Some(head) = self.standard_counterbore() {
            return HoleKind::Counterbore {
                diameter,
                bore_diameter: head.diameter,
                bore_depth: head.depth,
            };
        }
        let bore_depth = match self.extent {
            ExtrudeExtent::Blind { depth } => diameter.min(depth.abs() / 2.0),
            _ => diameter,
        };
        HoleKind::Counterbore {
            diameter,
            bore_diameter: diameter * Self::WIDER,
            bore_depth,
        }
    }

    /// The countersink of the screw the hole is sized for, else one sized from the hole's diameter.
    #[must_use]
    pub fn countersink(&self) -> HoleKind {
        let diameter = self.diameter();
        HoleKind::Countersink {
            diameter,
            sink_diameter: self
                .standard_countersink()
                .unwrap_or(diameter * Self::WIDER),
            angle: Self::SINK_ANGLE,
        }
    }

    /// How deep the counterbore or countersink reaches from the plane.
    #[must_use]
    pub fn recess_depth(&self) -> f64 {
        match self.kind {
            HoleKind::Simple { .. } | HoleKind::Hexagon { .. } | HoleKind::DShaft { .. } => 0.0,
            HoleKind::Counterbore { bore_depth, .. } => bore_depth,
            HoleKind::Countersink {
                diameter,
                sink_diameter,
                angle,
            } => {
                let (sin, cos) = math::sin_cos(angle / 2.0);
                (sink_diameter - diameter) / 2.0 * cos / sin
            }
        }
    }

    /// Makes a hole to a depth `depth` deep, or twice as deep as its recess where that is
    /// deeper than `depth`.
    pub fn seat_recess(&mut self, depth: f64) {
        let recess = self.recess_depth();
        if let ExtrudeExtent::Blind { depth: end } = &mut self.extent {
            *end = if recess < depth { depth } else { 2.0 * recess };
        }
    }

    /// Whether the plane `end` lies ahead of the plane the hole sits on, along its normal.
    fn ahead(
        &self,
        end: Option<(Point3<f64>, Vector3<f64>)>,
        datums: &[(Uuid, ResolvedFrame)],
    ) -> bool {
        picked_frame(&self.plane, datums).zip(end).is_some_and(
            |((origin, normal), (on, end_normal))| {
                (on - origin).dot(&end_normal) * normal.dot(&end_normal) > 0.0
            },
        )
    }

    /// The hole as it drills today, with the same shape. One with an extent no drill takes keeps it,
    /// which fails with [`HoleError::DrillExtent`]. `datums` holds the frames of the datum planes it
    /// may sit on.
    #[must_use]
    pub fn drilled(&self, datums: &[(Uuid, ResolvedFrame)]) -> Self {
        if self.drill.is_some() {
            return self.clone();
        }
        let flat = |flipped| Drill {
            tip: HoleTip::Flat,
            flipped,
            oriented: false,
            both_ways: false,
        };
        let mut extent = self.extent.clone();
        let drill = match &mut extent {
            ExtrudeExtent::Blind { depth } => {
                let along_normal = *depth > 0.0;
                *depth = depth.abs();
                flat(along_normal)
            }
            ExtrudeExtent::UpToFace(face) => flat(self.ahead(face_plane(face), datums)),
            ExtrudeExtent::UpToDatum(id) => {
                flat(self.ahead(picked_frame(&SketchPlane::Datum(*id), datums), datums))
            }
            // It widened along the plane's normal, also on a face.
            ExtrudeExtent::ThroughAll if self.recess_depth() > 0.0 => Drill {
                both_ways: true,
                ..flat(true)
            },
            ExtrudeExtent::ThroughAll => Drill::both_ways_from(&self.plane),
            ExtrudeExtent::Symmetric { .. }
            | ExtrudeExtent::TwoSides { .. }
            | ExtrudeExtent::UpToNext
            | ExtrudeExtent::UpToNextBackward => flat(false),
        };
        Self {
            extent,
            drill: Some(drill),
            ..self.clone()
        }
    }

    /// Whether the hole goes through everything on both sides of its plane.
    #[must_use]
    pub fn drills_both_ways(&self) -> bool {
        self.extent == ExtrudeExtent::ThroughAll
            && self.on_cylinder().is_none()
            && self.drill.is_some_and(|drill| drill.both_ways)
    }

    /// Makes a hole that drills both ways one that drills into the face it is placed on next.
    pub const fn drill_one_way(&mut self) {
        if let Some(drill) = &mut self.drill {
            if drill.both_ways {
                drill.both_ways = false;
                drill.flipped = false;
            }
        }
    }

    /// Makes a hole saved before [`Drill::oriented`] drill into the body once its face, framed
    /// `from` as saved, is picked again and framed `to` by its face normal.
    pub fn orient(&mut self, from: &ResolvedFrame, to: &ResolvedFrame) {
        if let Some(drill) = &mut self.drill {
            if !drill.oriented && from.normal.dot(&to.normal) < 0.0 {
                drill.flipped = false;
            }
            drill.oriented = true;
        }
    }

    /// Lines a pocket up with the longest straight edge of the face it sits on in `model`, built
    /// from `steps`, and lets a round hole go of the edge it had.
    pub fn line_up(&mut self, model: &BuiltModel, steps: &[Step]) {
        self.along = self
            .is_pocket()
            .then(|| model.pocket_along(self, steps))
            .flatten()
            .map(Box::new);
    }

    /// Whether the hole has a center to drill at.
    #[must_use]
    pub fn is_placed(&self) -> bool {
        self.points.as_ref().map_or_else(
            || !self.centers.is_empty() || self.on_cylinder().is_some(),
            |p| !p.points.is_empty(),
        )
    }

    /// The place on a cylindrical face the hole drills at.
    #[must_use]
    pub fn on_cylinder(&self) -> Option<&OnCylinder> {
        self.cylinder
            .as_deref()
            .filter(|_| self.drill.is_some() && self.points.is_none())
    }

    /// The round edge the hole follows, which only a single hole on a face does.
    #[must_use]
    pub fn followed(&self) -> Option<&TopoRef> {
        self.concentric
            .as_deref()
            .filter(|_| self.drill.is_some() && self.points.is_none() && self.centers.len() == 1)
            .filter(|_| self.cylinder.is_none())
    }

    /// Like [`Self::followed`], reading what the hole of the edge drills at now from `steps`.
    ///
    /// # Errors
    ///
    /// That hole drills at sketch points, whose rims trade names when a point goes.
    pub fn followed_among(&self, steps: &[Step]) -> Result<Option<&TopoRef>, HoleError> {
        let round = self.followed();
        if round.is_some_and(|edge| crate::walk::drilled_points(&edge.name, steps).is_some()) {
            return Err(HoleError::RoundAtPoints);
        }
        Ok(round)
    }

    /// The edge the first flat of a pocket lines up with, `None` for a round hole.
    #[must_use]
    pub fn lined_up(&self) -> Option<&TopoRef> {
        let along = self.along.as_deref()?;
        along
            .edge
            .as_ref()
            .filter(|_| self.is_pocket() && self.drill.is_some())
    }

    /// The plane a hole placed on a flat face sits on.
    #[must_use]
    pub fn face_plane(&self) -> Option<&SketchPlane> {
        (self.points.is_none() && self.on_cylinder().is_none()).then_some(&self.plane)
    }

    /// Whether the hole drills along its plane's normal instead of against it.
    #[must_use]
    pub fn flipped(&self) -> bool {
        self.drill.is_some_and(|d| d.flipped)
    }

    /// The tip of a drilled hole, flat for a hole without a drill.
    #[must_use]
    pub fn tip(&self) -> HoleTip {
        self.drill.map_or(HoleTip::Flat, |d| d.tip)
    }
}

/// The origin and normal `plane` had when it was picked.
fn picked_frame(
    plane: &SketchPlane,
    datums: &[(Uuid, ResolvedFrame)],
) -> Option<(Point3<f64>, Vector3<f64>)> {
    match plane {
        SketchPlane::World(p) => {
            let frame = ResolvedFrame::world(*p);
            Some((frame.origin, frame.normal))
        }
        SketchPlane::Offset { base, distance } => {
            picked_frame(base, datums).map(|(origin, normal)| (origin + normal * *distance, normal))
        }
        SketchPlane::Datum(id) => datums
            .iter()
            .find(|(datum, _)| datum == id)
            .map(|(_, frame)| (frame.origin, frame.normal)),
        SketchPlane::Face {
            reference,
            frame_hint,
        } => {
            let (on, normal) = face_plane(reference)?;
            let hint = Point3::from(frame_hint.origin_hint);
            Some((hint - normal * (hint - on).dot(&normal), normal))
        }
    }
}

/// A point on the flat face `face` and its outward normal, as picked.
fn face_plane(face: &TopoRef) -> Option<(Point3<f64>, Vector3<f64>)> {
    match face.fingerprint.geometry {
        GeometryKey::Plane { normal } => Some((
            Point3::from(face.fingerprint.centroid),
            Vector3::from(normal),
        )),
        _ => None,
    }
}

/// The direction a pocket lines up with.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Along {
    /// In the plane of the hole, as it was placed.
    pub direction: Point2D,
    /// The edge `direction` was read from. Each build reads it again, with the face on the left
    /// seen from outside, and takes `direction` once the edge is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<TopoRef>,
}

/// The points of a sketch a hole drills at.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SketchPoints {
    pub sketch: Uuid,
    pub points: Vec<Uuid>,
}

impl SketchPoints {
    /// The points that `sketch` still has, in order. The place of one is the number of its hole.
    pub fn left_in<'a>(&'a self, sketch: &'a Sketch) -> impl Iterator<Item = (Uuid, Point2D)> + 'a {
        self.points.iter().filter_map(|id| {
            let mut points = sketch.points.iter();
            points
                .find(|(point, _)| point == id)
                .map(|(_, p)| (*id, p.pos))
        })
    }
}

/// A straight edge the hole center keeps `distance` from, across the plane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EdgeDistance {
    pub edge: TopoRef,
    pub distance: f64,
}

impl Eq for EdgeDistance {}

impl Hash for EdgeDistance {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.edge.hash(state);
        self.distance.to_bits().hash(state);
    }
}

/// Every diameter is a full diameter in mm, every angle a full cone angle in radians.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum HoleKind {
    Simple {
        diameter: f64,
    },
    /// A wider bore at the top, `bore_depth` deep from the plane.
    Counterbore {
        diameter: f64,
        bore_diameter: f64,
        bore_depth: f64,
    },
    /// A cone at the top, `sink_diameter` across at the plane.
    Countersink {
        diameter: f64,
        sink_diameter: f64,
        /// Full cone angle in radians.
        angle: f64,
    },
    /// A flat pocket with six sides, for a nut.
    Hexagon {
        /// From one flat to the one across.
        width: f64,
        /// In radians, counterclockwise from [`Hole::along`].
        turn: f64,
    },
    /// A round pocket with one flat, for the shaft of a motor or knob.
    DShaft {
        diameter: f64,
        /// From the flat to the round side across.
        flat: f64,
        /// In radians, counterclockwise from [`Hole::along`].
        turn: f64,
    },
}

impl Eq for HoleKind {}

impl Hash for HoleKind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Simple { diameter } => {
                0u8.hash(state);
                diameter.to_bits().hash(state);
            }
            Self::Counterbore {
                diameter,
                bore_diameter,
                bore_depth,
            } => {
                1u8.hash(state);
                diameter.to_bits().hash(state);
                bore_diameter.to_bits().hash(state);
                bore_depth.to_bits().hash(state);
            }
            Self::Countersink {
                diameter,
                sink_diameter,
                angle,
            } => {
                2u8.hash(state);
                diameter.to_bits().hash(state);
                sink_diameter.to_bits().hash(state);
                angle.to_bits().hash(state);
            }
            Self::Hexagon { width, turn } => {
                3u8.hash(state);
                width.to_bits().hash(state);
                turn.to_bits().hash(state);
            }
            Self::DShaft {
                diameter,
                flat,
                turn,
            } => {
                4u8.hash(state);
                diameter.to_bits().hash(state);
                flat.to_bits().hash(state);
                turn.to_bits().hash(state);
            }
        }
    }
}

/// How a hole drills: the end of a hole to a depth and the side of its plane it drills into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Drill {
    pub tip: HoleTip,
    /// Drills along the plane's normal instead of against it.
    pub flipped: bool,
    /// Takes the plane's normal from the orientation of the face under it, which holes saved
    /// before it read from the face's plane axis, the other way on some revolved and mirrored faces.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub oriented: bool,
    /// Goes through everything on the other side of the plane too, which only a hole through all
    /// does. Its counterbore or countersink stays on the side it drills into.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub both_ways: bool,
}

impl Drill {
    /// Drills both ways from `plane`, into its face first, or along the normal of any other plane,
    /// the side a part usually stands on.
    #[must_use]
    pub fn both_ways_from(plane: &SketchPlane) -> Self {
        Self {
            tip: HoleTip::Flat,
            flipped: !matches!(plane.base(), SketchPlane::Face { .. }),
            oriented: true,
            both_ways: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum HoleTip {
    Flat,
    Angle {
        /// Full cone angle in radians.
        angle: f64,
    },
}

impl Eq for HoleTip {}

impl Hash for HoleTip {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Flat => 0u8.hash(state),
            Self::Angle { angle } => {
                1u8.hash(state);
                angle.to_bits().hash(state);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HoleChange {
    SetPlane(SketchPlane),
    SetCenters(Vec<Point2D>),
    SetKind(HoleKind),
    SetExtent(ExtrudeExtent),
    SetPoints(Option<SketchPoints>),
    SetReferences(Vec<EdgeDistance>),
    SetDrill(Option<Drill>),
    SetSize(Option<HoleSize>),
    SetThread(Option<Box<Thread>>),
    SetConcentric(Option<Box<TopoRef>>),
    SetAlong(Option<Box<Along>>),
    SetCylinder(Option<Box<OnCylinder>>),
}

impl crate::operation::Operation for Hole {
    type Change = HoleChange;

    fn apply_change(&mut self, change: HoleChange) {
        match change {
            HoleChange::SetPlane(p) => self.plane = p,
            HoleChange::SetCenters(c) => self.centers = c,
            HoleChange::SetKind(k) => self.kind = k,
            HoleChange::SetExtent(e) => self.extent = e,
            HoleChange::SetPoints(p) => self.points = p,
            HoleChange::SetReferences(r) => self.references = r,
            HoleChange::SetDrill(d) => self.drill = d,
            HoleChange::SetSize(s) => self.size = s,
            HoleChange::SetThread(t) => self.thread = t,
            HoleChange::SetConcentric(c) => self.concentric = c,
            HoleChange::SetAlong(a) => self.along = a,
            HoleChange::SetCylinder(c) => self.cylinder = c,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<HoleChange> {
        let mut changes = vec![];
        if self.plane != target.plane {
            changes.push(HoleChange::SetPlane(target.plane.clone()));
        }
        if self.centers != target.centers {
            changes.push(HoleChange::SetCenters(target.centers.clone()));
        }
        if self.kind != target.kind {
            changes.push(HoleChange::SetKind(target.kind));
        }
        if self.extent != target.extent {
            changes.push(HoleChange::SetExtent(target.extent.clone()));
        }
        if self.points != target.points {
            changes.push(HoleChange::SetPoints(target.points.clone()));
        }
        if self.references != target.references {
            changes.push(HoleChange::SetReferences(target.references.clone()));
        }
        if self.drill != target.drill {
            changes.push(HoleChange::SetDrill(target.drill));
        }
        if self.size != target.size {
            changes.push(HoleChange::SetSize(target.size.clone()));
        }
        if self.thread != target.thread {
            changes.push(HoleChange::SetThread(target.thread.clone()));
        }
        if self.concentric != target.concentric {
            changes.push(HoleChange::SetConcentric(target.concentric.clone()));
        }
        if self.along != target.along {
            changes.push(HoleChange::SetAlong(target.along.clone()));
        }
        if self.cylinder != target.cylinder {
            changes.push(HoleChange::SetCylinder(target.cylinder.clone()));
        }
        changes
    }
}

impl HoleChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetPlane(_) => "Set plane",
            Self::SetCenters(_) => "Set centers",
            Self::SetKind(_) => "Set hole kind",
            Self::SetExtent(_) => "Set extent",
            Self::SetPoints(_) | Self::SetCylinder(_) => "Place hole",
            Self::SetReferences(_) => "Set from edges",
            Self::SetDrill(_) => "Set drill",
            Self::SetSize(_) => "Set size",
            Self::SetThread(_) => "Set thread",
            Self::SetConcentric(_) => "Set center",
            Self::SetAlong(_) => "Line up hole",
        }
    }
}

/// A straight edge flattened onto a hole's plane: a point on it and its unit direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeLine {
    pub on: Vector2<f64>,
    pub along: Vector2<f64>,
}

impl EdgeLine {
    #[must_use]
    pub fn distance(&self, p: Point2D) -> f64 {
        let from = Vector2::new(p.x, p.y) - self.on;
        self.along.perp(&from).abs()
    }

    /// Whether `p` lies left of the line or on it.
    #[must_use]
    pub fn is_left(&self, p: Point2D) -> bool {
        let from = Vector2::new(p.x, p.y) - self.on;
        self.along.perp(&from) >= 0.0
    }

    /// The point of the line nearest `p`.
    #[must_use]
    pub fn foot(&self, p: Point2D) -> Point2D {
        let from = Vector2::new(p.x, p.y) - self.on;
        let foot = self.on + self.along * from.dot(&self.along);
        Point2D::new(foot.x, foot.y)
    }
}

/// The center the reference edges hold at their distances, on the side of each edge `at` lies on.
///
/// # Errors
///
/// Two parallel edges hold no single center.
pub fn held_center(
    at: Point2D,
    references: &[EdgeDistance],
    lines: &[EdgeLine],
) -> Result<Point2D, HoleError> {
    held_beside(at, references, lines, &vec![at; lines.len()])
}

/// The center the reference edges hold at their distances, on the side of each edge its point of
/// `beside` lies on. With one edge the center keeps the place of `at` along it.
///
/// # Errors
///
/// Two parallel edges hold no single center.
pub fn held_beside(
    at: Point2D,
    references: &[EdgeDistance],
    lines: &[EdgeLine],
    beside: &[Point2D],
) -> Result<Point2D, HoleError> {
    let at = Vector2::new(at.x, at.y);
    // The unit normal of the line toward its side, and where the line offset by the distance crosses it.
    let offset = |place: usize| {
        let line = &lines[place];
        let normal = Vector2::new(-line.along.y, line.along.x);
        let side = if line.is_left(beside[place]) {
            normal
        } else {
            -normal
        };
        (side, line.on.dot(&side) + references[place].distance)
    };
    let center = match (references, lines) {
        ([_], [_]) => {
            let (normal, reach) = offset(0);
            at + normal * (reach - at.dot(&normal))
        }
        ([_, _], [_, _]) => {
            let (na, ra) = offset(0);
            let (nb, rb) = offset(1);
            let det = na.perp(&nb);
            if det.abs() < 1e-6 {
                return Err(HoleError::ParallelEdges);
            }
            Vector2::new(
                math::mul_add(ra, nb.y, -(rb * na.y)) / det,
                math::mul_add(na.x, rb, -(nb.x * ra)) / det,
            )
        }
        _ => at,
    };
    Ok(Point2D::new(center.x, center.y))
}

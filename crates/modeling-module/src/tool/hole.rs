//! The inputs of the Hole dialog: where it drills, how far and what type, and how each of them
//! changes the others.

use super::inputs::words;
use super::kind::{Kind, NewStep, Takes};
use super::last_sizes::{LastHole, StartSizes};
use super::sizes::Rounding;
use super::StepTool;
use crate::built_model::{BuiltModel, RoundSeat};
use crate::operation::extrude::ExtrudeExtent;
use crate::operation::hole::{
    Drill, EdgeDistance, EdgeLine, Hole, HoleChange, HoleKind, HoleTip, SketchPoints,
};
use crate::operation::hole_size::{HoleFit, HoleShape};
use crate::operation::on_cylinder::OnCylinder;
use crate::operation::sketch::{PlaneFrame, Point2D, ResolvedFrame, SketchPlane};
use crate::operation::{ModelingChange, ModelingOperation, Operation};
use crate::persistent_data::{ModelingTransaction, Step};
use crate::topo::name::TopoRef;
use std::borrow::Cow;
use uuid::Uuid;

/// The extents of a hole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtentKind {
    Distance,
    ToFace,
    ThroughAll,
}

/// The types of a hole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoleType {
    Simple,
    Counterbore,
    Countersink,
    Hexagon,
    DShaft,
}

impl HoleType {
    const fn shape(self) -> HoleShape {
        match self {
            Self::Simple | Self::Counterbore | Self::Countersink => HoleShape::Round,
            Self::Hexagon => HoleShape::Hexagon,
            Self::DShaft => HoleShape::DShaft,
        }
    }

    /// Whether `hole` can become this type.
    #[must_use]
    pub fn fits(self, hole: &Hole) -> bool {
        fits(self.shape(), hole)
    }
}

/// Whether `hole` can become a `shape`. A hexagon or a D fits no round face.
#[must_use]
pub fn fits(shape: HoleShape, hole: &Hole) -> bool {
    shape == HoleShape::Round || hole.on_cylinder().is_none()
}

/// What choosing an extent does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtentChoice {
    /// To face waits for its pick, `true` while the hole has no End face yet.
    AwaitsEndFace(bool),
    Set(ExtrudeExtent),
}

/// An input of a Hole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoleInput {
    Centers,
    /// The straight edges a hole on a flat face keeps its distance from, which may stay empty.
    References,
    EndFace,
}

impl HoleInput {
    /// The sentence asking for this input's picks.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Centers => words::inputs_hole_centers(),
            Self::References => words::inputs_hole_references(),
            Self::EndFace => words::inputs_hole_end_face(),
        }
    }
}

/// The inputs `hole` has, in the order it asks for them, `end_face_pending` while To face waits
/// for its pick.
#[must_use]
pub fn inputs(hole: &Hole, end_face_pending: bool) -> Vec<HoleInput> {
    let mut inputs = vec![HoleInput::Centers];
    if hole.face_plane().is_some() {
        inputs.push(HoleInput::References);
    }
    if end_face_pending || hole.extent.ends_on_face_or_datum() {
        inputs.push(HoleInput::EndFace);
    }
    inputs
}

/// The first input `hole` still needs before Accept, `end_face_pending` while To face waits
/// for its pick.
#[must_use]
pub fn missing(hole: &Hole, end_face_pending: bool) -> Option<HoleInput> {
    if !hole.is_placed() {
        Some(HoleInput::Centers)
    } else if end_face_pending && !hole.extent.ends_on_face_or_datum() {
        Some(HoleInput::EndFace)
    } else {
        None
    }
}

/// Starts a new Hole like the one accepted last, else a plain one, placed nowhere yet.
pub fn start(hole: &mut Hole, from: &StartSizes) {
    *hole = from.last.hole.as_ref().map_or_else(
        || Hole::new(from.rounding.size(5.0, 0.25)),
        LastHole::started,
    );
}

/// Takes everything away that says where `hole` drills but its plane. Placed again, it drills one way.
pub fn unplace(hole: &mut Hole) {
    hole.centers.clear();
    hole.points = None;
    hole.references.clear();
    hole.concentric = None;
    hole.cylinder = None;
    hole.drill_one_way();
}

/// Drills through the whole part at the points `centers` of `plane`, to both sides of it.
pub fn drill_through(hole: &mut Hole, plane: SketchPlane, centers: Vec<Point2D>) {
    unplace(hole);
    hole.drill = Some(Drill::both_ways_from(&plane));
    hole.plane = plane;
    hole.centers = centers;
    hole.extent = ExtrudeExtent::ThroughAll;
}

/// Drills at the points `points` of the sketch `sketch`, along its plane.
pub fn take_sketch_points(hole: &mut Hole, sketch: Uuid, points: Vec<Uuid>) {
    unplace(hole);
    hole.plane = SketchPlane::default();
    hole.points = Some(SketchPoints { sketch, points });
}

/// Drills into the cylinder at `placed`, its numbers rounded to the finest steps their handles
/// snap to, the distance never 0 and the angle at most half a turn either way.
pub fn take_cylinder(hole: &mut Hole, placed: OnCylinder, rounding: Rounding) {
    let degrees = (placed.angle.to_degrees() * 10.0).round() / 10.0;
    let degrees = if degrees <= -180.0 { 180.0 } else { degrees };
    unplace(hole);
    hole.plane = SketchPlane::default();
    hole.cylinder = Some(Box::new(OnCylinder {
        distance: round_distance(placed.distance, rounding).max(0.01),
        angle: degrees.to_radians(),
        ..placed
    }));
}

/// Drills at `at` on the flat face `face` of `model`, following the round edge `edge` it is the
/// center of.
///
/// On the face it was on already, a hole keeps the edges it is placed from and measures
/// them again. A face the model has no frame for changes nothing.
pub fn take_face_spot(
    hole: &mut Hole,
    face: TopoRef,
    at: [f64; 3],
    edge: Option<TopoRef>,
    model: &BuiltModel,
    rounding: Rounding,
) {
    let frame_hint = PlaneFrame::new(at, [1.0, 0.0, 0.0]);
    // The frame must match how the model resolves the face plane.
    let Some(frame) = model.face_frame(&face, &frame_hint) else {
        return;
    };
    let center = frame.project(at.into());
    let held = match &hole.plane {
        SketchPlane::Face {
            reference,
            frame_hint,
        } if hole.points.is_none() && reference.name == face.name => Some((reference, frame_hint)),
        _ => None,
    };
    let same_face = held.is_some();
    if let Some(before) = held.and_then(|(face, hint)| model.face_frame(face, hint)) {
        hole.orient(&before, &frame);
    }
    if same_face && edge.is_none() {
        hole.references.retain_mut(|held| {
            let line = model.hole_edge(&held.edge, &frame).ok();
            let distance = line.map(|line| round_distance(line.distance(center), rounding));
            held.distance = distance.unwrap_or(held.distance);
            distance.is_some()
        });
    } else {
        hole.references.clear();
    }
    if !same_face {
        hole.drill_one_way();
    }
    hole.points = None;
    hole.cylinder = None;
    hole.plane = SketchPlane::Face {
        reference: Box::new(face),
        frame_hint,
    };
    hole.centers = vec![center];
    hole.concentric = edge.map(Box::new);
}

/// Why no hole drills into a face that is not flat, a `cylinder` or not, where `pocket` is a hexagon
/// or a D. `None` for a round hole on a cylinder.
#[must_use]
pub fn refused_face(cylinder: bool, pocket: bool) -> Option<&'static str> {
    match (cylinder, pocket) {
        (true, false) => None,
        (true, true) => Some(words::inputs_hole_pocket_face()),
        (false, _) => Some(words::inputs_hole_other_face()),
    }
}

/// Where a hole at the center of a round edge drills.
#[derive(Debug, Clone, PartialEq)]
pub enum CircleCenter {
    /// At the sketch point the hole of the edge drills at.
    Point { sketch: Uuid, point: Uuid },
    /// At `at` on `face`, following the edge while `follows`.
    Spot {
        face: Box<TopoRef>,
        at: [f64; 3],
        follows: bool,
    },
}

/// The center of the round `edge` of `model`, built from `steps`, on `face` or a flat face the
/// edge bounds. `None` for any other edge.
#[must_use]
pub fn circle_center(
    model: &BuiltModel,
    steps: &[Step],
    edge: &TopoRef,
    face: Option<&TopoRef>,
) -> Option<CircleCenter> {
    let (seat, at) = model.circle_seat(edge)?;
    let face = face.unwrap_or(&seat);
    let follows = match model.round_seat(edge, face, steps) {
        RoundSeat::SketchPoint { sketch, point } => {
            return Some(CircleCenter::Point { sketch, point })
        }
        RoundSeat::Edge => true,
        RoundSeat::Place => false,
    };
    Some(CircleCenter::Spot {
        face: Box::new(face.clone()),
        at,
        follows,
    })
}

/// Lines the pocket `hole` became or was moved to since `before` up with the face it lands on in
/// `model`, built from `steps`.
///
/// A pocket that stays on its plane keeps its direction, and a round hole has none.
pub fn line_up<M: std::ops::Deref<Target = BuiltModel>>(
    hole: &mut Hole,
    before: &Hole,
    model: impl FnOnce() -> M,
    steps: &[Step],
) {
    let sketch = |hole: &Hole| hole.points.as_ref().map(|points| points.sketch);
    let stays = before.is_pocket()
        && before.is_placed()
        && before.plane == hole.plane
        && sketch(before) == sketch(hole);
    if !hole.is_pocket() {
        hole.along = None;
    } else if stays {
        hole.along.clone_from(&before.along);
    } else {
        hole.line_up(&model(), steps);
    }
}

/// Whether `hole` sits on a flat face, where straight edges can place it.
#[must_use]
pub const fn takes_references(hole: &Hole) -> bool {
    let on_face = matches!(hole.plane, SketchPlane::Face { .. });
    hole.points.is_none() && on_face && !hole.centers.is_empty()
}

/// Whether nothing but References takes a click now: `hole` sits on a face and holds no edge. A
/// hole at the center of a round edge follows that edge instead.
#[must_use]
pub fn awaits_references(hole: &Hole) -> bool {
    hole.face_plane().is_some()
        && !hole.centers.is_empty()
        && hole.references.is_empty()
        && hole.concentric.is_none()
}

/// Places `hole` from the straight edges among `edges`, at most two: the first and the latest.
///
/// An edge it has keeps its distance, a new one counts from where the hole drills now. The first
/// edge of a hole following a round edge lets go of that edge. Returns whether the hole sits on a
/// face `model` still has.
pub fn take_references(
    hole: &mut Hole,
    edges: Vec<TopoRef>,
    model: &BuiltModel,
    steps: &[Step],
    rounding: Rounding,
) -> bool {
    let SketchPlane::Face {
        reference,
        frame_hint,
    } = &hole.plane
    else {
        return false;
    };
    let Some(frame) = model.face_frame(reference, frame_hint) else {
        return false;
    };
    let Some(placed) = hole.centers.first() else {
        return false;
    };
    let center = model.hole_center(hole, &frame, steps).unwrap_or(*placed);
    let mut picked = straight_edges(edges, model, &frame);
    if hole.concentric.is_none() || !picked.is_empty() {
        hole.centers[0] = center;
        hole.concentric = None;
    }
    let references = &mut hole.references;
    let held = |edge: &TopoRef| references.iter().position(|r| r.edge.name == edge.name);
    picked.sort_by_key(|(edge, _)| held(edge).unwrap_or(usize::MAX));
    if picked.len() > 2 {
        picked.drain(1..picked.len() - 1);
    }
    let placed = picked.into_iter().map(|(edge, line)| {
        let distance = held(&edge).map(|place| references[place].distance);
        let measured = || round_distance(line.distance(center), rounding);
        EdgeDistance {
            distance: distance.unwrap_or_else(measured),
            edge,
        }
    });
    *references = placed.collect();
    true
}

/// The straight ones of `edges`, flattened onto the plane of `frame`.
fn straight_edges(
    edges: Vec<TopoRef>,
    model: &BuiltModel,
    frame: &ResolvedFrame,
) -> Vec<(TopoRef, EdgeLine)> {
    let lines = edges.into_iter().filter_map(|edge| {
        let line = model.hole_edge(&edge, frame).ok()?;
        Some((edge, line))
    });
    lines.collect()
}

/// A new reference distance, to the finest step a handle drag snaps to.
fn round_distance(distance: f64, rounding: Rounding) -> f64 {
    let steps = match rounding {
        Rounding::Millimeters => 100.0,
        Rounding::Inches => 1000.0 / 25.4,
    };
    (distance * steps).round() / steps
}

/// The fit `hole` keeps when it is sized for another screw.
#[must_use]
pub const fn kept_fit(hole: &Hole) -> HoleFit {
    match &hole.size {
        Some(size) => size.fit,
        None if hole.thread.is_some() => HoleFit::TapDrill,
        None => HoleFit::Normal,
    }
}

/// Drills to the plane of the datum step `datum`.
pub fn end_on_datum(hole: &mut Hole, datum: Uuid) {
    hole.extent = ExtrudeExtent::UpToDatum(datum);
}

/// Drills to the face `face`.
pub fn end_on_face(hole: &mut Hole, face: TopoRef) {
    hole.extent = ExtrudeExtent::UpToFace(Box::new(face));
}

/// Empties `input`. Without its End face a Hole goes through all.
pub fn clear(hole: &mut Hole, input: HoleInput) {
    match input {
        HoleInput::Centers => unplace(hole),
        HoleInput::References => hole.references.clear(),
        HoleInput::EndFace if hole.extent.ends_on_face_or_datum() => {
            hole.extent = ExtrudeExtent::ThroughAll;
        }
        HoleInput::EndFace => {}
    }
}

impl StepTool<'_> {
    /// The newest value `read` takes from the earlier states of the open hole.
    fn drilled_before<T>(&self, read: impl Fn(&Hole) -> Option<T>) -> Option<T> {
        self.drafted_before(|operation| match operation {
            ModelingOperation::Hole(hole) => read(hole),
            _ => None,
        })
    }

    fn drafted_hole(&self) -> Option<&Hole> {
        match &self.draft()?.item.operation {
            ModelingOperation::Hole(hole) => Some(hole),
            _ => None,
        }
    }

    /// The edit that lines the pocket `edits` leave up with the face it lands on, for an open hole
    /// they move or make a pocket, see [`line_up`]. It forgets the direction of a round hole.
    pub fn pocket_edit<M: std::ops::Deref<Target = BuiltModel>>(
        &self,
        edits: &[ModelingTransaction],
        model: impl FnOnce() -> M,
    ) -> Option<ModelingTransaction> {
        let step_id = self.draft()?.item.id;
        let before = self.drafted_hole()?;
        let mut after = before.clone();
        for edit in edits {
            if let ModelingTransaction::Edit {
                change: ModelingChange::Hole(change),
                ..
            } = edit
            {
                after.apply_change(change.clone());
            }
        }
        let mut placed = after.clone();
        line_up(&mut placed, before, model, self.steps());
        (placed.along != after.along).then_some(ModelingTransaction::Edit {
            step_id,
            change: ModelingChange::Hole(HoleChange::SetAlong(placed.along)),
        })
    }

    /// The edits making the open hole one of type `kind`, with what was typed for that type since
    /// it was sized. `None` when that changes nothing, also for one that can't become it.
    #[must_use]
    pub fn hole_type_edits(&self, kind: HoleType) -> Option<Vec<ModelingTransaction>> {
        let drafted = self.drafted_hole()?;
        if !kind.fits(drafted) {
            return None;
        }
        let reshaped = self.reshaped(kind.shape());
        if kind.shape() != HoleShape::Round {
            return reshaped.map(|hole| self.reshape_edits(hole));
        }
        let depth = match reshaped.as_ref().map(|hole| &hole.extent) {
            Some(ExtrudeExtent::Blind { depth }) => Some(*depth),
            _ => self.resting_depth(),
        };
        let mut hole = reshaped.unwrap_or_else(|| drafted.clone());
        hole.kind = self.round_kind(&hole, kind);
        if let Some(depth) = depth {
            hole.seat_recess(depth);
        }
        Some(if drafted.is_pocket() {
            self.reshape_edits(hole)
        } else {
            self.edits(&ModelingOperation::Hole(hole))
        })
    }

    /// `hole` with the head of `kind`: the one it has, the one it had before for the same screw,
    /// else a new one.
    fn round_kind(&self, hole: &Hole, kind: HoleType) -> HoleKind {
        // Numbers held for another screw don't fit the head of this one.
        let same = |before: &Hole| match (&before.size, &hole.size) {
            (Some(a), Some(b)) => a.same_screw(b),
            (a, b) => a.is_none() && b.is_none(),
        };
        let diameter = hole.diameter();
        match (kind, hole.kind) {
            (HoleType::Counterbore, kept @ HoleKind::Counterbore { .. })
            | (HoleType::Countersink, kept @ HoleKind::Countersink { .. }) => kept,
            (HoleType::Counterbore, _) => {
                let bore = self.drilled_before(|before| match before.kind {
                    HoleKind::Counterbore {
                        bore_diameter,
                        bore_depth,
                        ..
                    } if same(before) => Some(HoleKind::Counterbore {
                        diameter,
                        bore_diameter,
                        bore_depth,
                    }),
                    _ => None,
                });
                bore.unwrap_or_else(|| hole.counterbore())
            }
            (HoleType::Countersink, _) => {
                let sink = self.drilled_before(|before| match before.kind {
                    HoleKind::Countersink {
                        sink_diameter,
                        angle,
                        ..
                    } if same(before) => Some(HoleKind::Countersink {
                        diameter,
                        sink_diameter,
                        angle,
                    }),
                    _ => None,
                });
                sink.unwrap_or_else(|| hole.countersink())
            }
            _ => HoleKind::Simple { diameter },
        }
    }

    /// What choosing the extent `kind` does to the open hole. A Distance comes back with the depth
    /// it had, but not with the one of another insert or nut.
    #[must_use]
    pub fn hole_extent(&self, kind: ExtentKind) -> Option<ExtentChoice> {
        let hole = self.drafted_hole()?;
        let depth = || {
            let typed = self.drilled_before(|before| match before.extent {
                ExtrudeExtent::Blind { depth }
                    if before.size == hole.size
                        || (hole.size_depth().is_none() && before.size_depth() != Some(depth)) =>
                {
                    Some(depth)
                }
                _ => None,
            });
            typed
                .or_else(|| hole.size_depth())
                .unwrap_or_else(|| 2.0 * hole.diameter())
        };
        Some(match (kind, &hole.extent) {
            (ExtentKind::ToFace, extent) => {
                ExtentChoice::AwaitsEndFace(!extent.ends_on_face_or_datum())
            }
            (ExtentKind::Distance, extent @ ExtrudeExtent::Blind { .. }) => {
                ExtentChoice::Set(extent.clone())
            }
            (ExtentKind::Distance, _) => ExtentChoice::Set(ExtrudeExtent::Blind { depth: depth() }),
            (ExtentKind::ThroughAll, _) => ExtentChoice::Set(ExtrudeExtent::ThroughAll),
        })
    }

    /// The tip the open hole drills: flat, or the angle it has or had before.
    #[must_use]
    pub fn hole_tip(&self, angled: bool) -> HoleTip {
        if !angled {
            return HoleTip::Flat;
        }
        let angle = |hole: &Hole| match hole.drill?.tip {
            HoleTip::Angle { angle } => Some(angle),
            HoleTip::Flat => None,
        };
        let now = self.drafted_hole().and_then(angle);
        let angle = now.or_else(|| self.drilled_before(angle));
        HoleTip::Angle {
            angle: angle.unwrap_or(Hole::DRILL_TIP_ANGLE),
        }
    }
}

/// A switch of a Hole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoleSwitch {
    /// Drills out of the face instead of into it, only that way from now on.
    Flipped(bool),
    /// The end of a blind hole, see [`StepTool::hole_tip`].
    Tip(HoleTip),
    /// How far it drills, see [`StepTool::hole_extent`].
    Extent(ExtrudeExtent),
}

impl Kind for Hole {
    type Input = HoleInput;
    type Switch = HoleSwitch;

    fn inputs(&self, end_face_pending: bool) -> Vec<HoleInput> {
        inputs(self, end_face_pending)
    }

    fn missing(&self, end_face_pending: bool) -> Option<HoleInput> {
        missing(self, end_face_pending)
    }

    fn hint(&self, input: HoleInput) -> Cow<'static, str> {
        input.hint().into()
    }

    fn takes(input: HoleInput) -> Takes {
        match input {
            HoleInput::Centers | HoleInput::References => Takes::Other,
            HoleInput::EndFace => Takes::Plane,
        }
    }

    fn clear(&mut self, input: HoleInput) {
        clear(self, input);
    }

    fn switch(&mut self, switch: HoleSwitch) {
        match switch {
            HoleSwitch::Flipped(flipped) => {
                if let Some(drill) = &mut self.drill {
                    drill.flipped = flipped;
                    drill.both_ways = false;
                }
            }
            HoleSwitch::Tip(tip) => {
                if let Some(drill) = &mut self.drill {
                    drill.tip = tip;
                }
            }
            HoleSwitch::Extent(extent) => self.extent = extent,
        }
    }

    fn take_plane(&mut self, input: HoleInput, plane: SketchPlane, _model: &BuiltModel) {
        if let (HoleInput::EndFace, SketchPlane::Datum(datum)) = (input, plane) {
            end_on_datum(self, datum);
        }
    }

    fn start(&mut self, from: &NewStep) {
        start(self, &from.sizes);
    }
}

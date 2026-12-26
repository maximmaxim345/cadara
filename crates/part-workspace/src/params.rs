//! Parameter edits and pick sessions of the selected step.

use crate::row_selection::RowSelection;
#[cfg(debug_driver)]
use crate::Message;
use crate::{Cx, PartWorkspace, ViewCx};
use workspace::Read;

use crate::align::MoveType;
use crate::draft::DraftBatch;
use crate::numbers::{Input, Number, Unit};
use crate::selection::PickField;
use crate::selection::Preselection;
use crate::step_kind::StepKind;
use crate::suggestions::Preset;
use crate::thread_dialog::ThreadEdit;
use modeling_module::body::BodyId;
use modeling_module::operation::pattern::{Axis, AxisRef, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::{
    coil::{Coil, CoilSection, CoilSize},
    contour_flange::{ContourFlange, WidthSide},
    convert_to_sheet::ConvertToSheet,
    datum::{DatumKind, NEW_ANGLE},
    datum_axis::DatumAxis,
    datum_point::DatumPoint,
    extrude::{Extrude, ExtrudeExtent, ExtrudeMode},
    fillet::Fillet,
    flange::{Flange, FlangePosition, Relief},
    gear::GearType,
    hole::{Drill, Hole, HoleKind, HoleTip},
    hole_size::{HoleFit, HoleShape, HoleSize, HoleStandard},
    loft::LoftEnd,
    move_body::{default_pivot, MoveBody},
    move_face::MoveFaceKind,
    revolve::RevolveExtent,
    rib::RibSide,
    scale::{Scale, ScaleCenter},
    sketch::{Sketch, SketchChange, SketchPlane},
    split::Split,
    sweep::{PartLength, PathEnd, Sweep, SweepGuide, SweepOrientation, SweepPart},
    thread_step::{ThreadKind, ThreadStep},
    ModelingOperation,
};
use modeling_module::persistent_data::{HandleAnchor, ModelingTransaction};
use modeling_module::placement::Placement;
use modeling_module::session_data::{DraftOrigin, SessionChange};
use modeling_module::tool::contour_flange::Sheet;
use modeling_module::tool::datum;
use modeling_module::tool::extrude::ExtentChoice;
use modeling_module::topo::name::{CapSide, NameTag, TopoRef};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::{HandleTarget, ValueDragged};
use uuid::Uuid;

pub use modeling_module::tool::extrude::ExtentKind;

/// The open draft as a handle drag found it, for Esc to put back.
#[derive(Debug, Clone, Copy)]
pub struct ValueDragStart {
    /// How many undo steps it had.
    history: usize,
    aimed: bool,
    side_picked: bool,
}

/// Extents the revolve dialog can switch to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevolveExtentKind {
    OneSide,
    Symmetric,
    TwoSides,
}

/// What sizes a chamfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChamferType {
    Equal,
    Two,
    Angle,
}

/// The two numbers a coil is given besides its revolutions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoilSizeKind {
    Pitch,
    Height,
}

/// How much of its path a sweep runs along.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepExtentKind {
    WholePath,
    Distance,
    Share,
}

impl SweepExtentKind {
    pub(crate) const fn of(sweep: &Sweep) -> Self {
        match sweep.part {
            None => Self::WholePath,
            Some(SweepPart {
                length: PartLength::Distance(_),
                ..
            }) => Self::Distance,
            Some(SweepPart {
                length: PartLength::Share(_),
                ..
            }) => Self::Share,
        }
    }
}

/// Pattern types the pattern dialog can switch to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternKind {
    Mirror,
    Linear,
    Circular,
}

/// What the datum dialog can make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatumGroup {
    Plane,
    Axis,
    Point,
}

impl DatumGroup {
    /// The type of the group that takes the most of what `kind` holds, else its first one.
    fn type_for(self, kind: &DatumKind) -> DatumType {
        let points = !kind.points().is_empty();
        let planes = kind.second_plane().is_some();
        let line =
            kind.line().is_some() || matches!(kind, DatumKind::Tangent { face: Some(_), .. });
        match self {
            Self::Plane if line => DatumType::EdgeAndPoint,
            Self::Plane if points => DatumType::Points,
            Self::Plane if planes => DatumType::Midway,
            Self::Plane => DatumType::Offset,
            Self::Axis if line => DatumType::AxisAlong,
            Self::Axis if points => DatumType::AxisPoints,
            Self::Axis if planes => DatumType::AxisPlanes,
            Self::Axis => DatumType::AxisAlong,
            Self::Point if points => DatumType::PointAt,
            Self::Point if line => DatumType::PointLines,
            Self::Point => DatumType::PointAt,
        }
    }
}

/// Datum types the datum dialog can switch to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatumType {
    Offset,
    Angle,
    Midway,
    /// Through three points.
    Points,
    EdgeAndPoint,
    Tangent,
    /// Along an edge, a sketch line or the axis of a face.
    AxisAlong,
    AxisPoints,
    AxisPlanes,
    PointAt,
    PointLines,
    PointLineAndPlane,
}

impl DatumType {
    pub const fn of(kind: &DatumKind) -> Self {
        match kind {
            DatumKind::Offset => Self::Offset,
            DatumKind::Angle { .. } => Self::Angle,
            DatumKind::Midway { .. } => Self::Midway,
            DatumKind::Points { .. } => Self::Points,
            DatumKind::LineAndPoint { .. } => Self::EdgeAndPoint,
            DatumKind::Tangent { .. } => Self::Tangent,
            DatumKind::Axis(DatumAxis::Line { .. }) => Self::AxisAlong,
            DatumKind::Axis(DatumAxis::Points { .. }) => Self::AxisPoints,
            DatumKind::Axis(DatumAxis::Planes { .. }) => Self::AxisPlanes,
            DatumKind::Point(DatumPoint::At { .. }) => Self::PointAt,
            DatumKind::Point(DatumPoint::Lines { .. }) => Self::PointLines,
            DatumKind::Point(DatumPoint::LineAndPlane { .. }) => Self::PointLineAndPlane,
        }
    }

    pub const fn group(self) -> DatumGroup {
        match self {
            Self::Offset
            | Self::Angle
            | Self::Midway
            | Self::Points
            | Self::EdgeAndPoint
            | Self::Tangent => DatumGroup::Plane,
            Self::AxisAlong | Self::AxisPoints | Self::AxisPlanes => DatumGroup::Axis,
            Self::PointAt | Self::PointLines | Self::PointLineAndPlane => DatumGroup::Point,
        }
    }

    /// The kind a datum switched to this type starts with.
    pub const fn start(self) -> DatumKind {
        match self {
            Self::Offset => DatumKind::Offset,
            Self::Angle => DatumKind::Angle {
                axis: None,
                angle: NEW_ANGLE,
            },
            Self::Midway => DatumKind::Midway { second: None },
            Self::Points => DatumKind::Points {
                points: Vec::new(),
                flip: false,
            },
            Self::EdgeAndPoint => DatumKind::LineAndPoint {
                line: None,
                point: None,
                along: None,
            },
            Self::Tangent => DatumKind::Tangent {
                face: None,
                angle: 0.0,
                flip: false,
                along: None,
            },
            Self::AxisAlong => DatumKind::Axis(DatumAxis::Line {
                line: None,
                along: None,
            }),
            Self::AxisPoints => DatumKind::Axis(DatumAxis::Points {
                points: Vec::new(),
                flip: false,
            }),
            Self::AxisPlanes => DatumKind::Axis(DatumAxis::Planes {
                second: None,
                along: None,
                flip: false,
            }),
            Self::PointAt => DatumKind::Point(DatumPoint::At { point: None }),
            Self::PointLines => DatumKind::Point(DatumPoint::Lines {
                first: None,
                second: None,
            }),
            Self::PointLineAndPlane => DatumKind::Point(DatumPoint::LineAndPlane { line: None }),
        }
    }
}

/// Whether a datum of `kind` has a Flip of its own, beside the one of its Axis field.
#[cfg(debug_driver)]
pub fn has_flip(kind: &DatumKind) -> bool {
    flip_mut(&mut kind.clone()).is_some()
}

/// Where a datum of `kind` keeps its own Flip, `None` for one without.
const fn flip_mut(kind: &mut DatumKind) -> Option<&mut bool> {
    match kind {
        DatumKind::Points { flip, .. }
        | DatumKind::Tangent { flip, .. }
        | DatumKind::Axis(DatumAxis::Points { flip, .. } | DatumAxis::Planes { flip, .. }) => {
            Some(flip)
        }
        _ => None,
    }
}

/// What the pattern dialog can copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternObjects {
    Features,
    Bodies,
}

/// Extents the hole dialog can switch to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoleExtentKind {
    Distance,
    ToFace,
    ThroughAll,
}

/// Hole types the hole dialog can switch to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoleType {
    Simple,
    Counterbore,
    Countersink,
    Hexagon,
    DShaft,
}

/// Draft messages, see `PartWorkspace::update_params`.
#[derive(Debug, Clone)]
pub enum DraftMessage {
    AddStep(StepKind),
    #[cfg_attr(not(debug_driver), allow(dead_code))]
    ValueInput(String),
    /// Makes the field the pick target, or stops picking when it already is.
    ActivateField(PickField),
    ClearField(PickField),
    /// Makes the field the pick target to pick what its warning or error names again, also when it
    /// picks already.
    PickAgain(PickField),
    /// Drops what the model lost of the field.
    RemoveLost(PickField),
    SetExtrudeExtent(ExtentKind),
    SetExtrudeMode(ExtrudeMode),
    SetRevolveExtent(RevolveExtentKind),
    /// Puts the origin axis into the draft's Axis field.
    SetAxis(WorldAxis),
    /// Puts the origin axis into the Second line field of a datum point or the Direction 2 field of a pattern.
    SetSecondAxis(WorldAxis),
    /// Runs the draft's axis the other way.
    FlipAxis,
    /// Runs the second direction of a linear pattern the other way.
    FlipSecondAxis,
    /// The Second direction checkbox of a linear pattern.
    SetSecondDirection(bool),
    /// Faces or runs the drafted datum the other way, a Tangent one from the cylinder's other side.
    FlipDatum,
    /// Runs the drafted Distance or To next extrude the other way.
    FlipExtrude,
    SetPatternKind(PatternKind),
    SetDatumType(DatumType),
    SetMoveType(MoveType),
    /// Puts the plane into the To field of an Align.
    SetAlignPlane(SketchPlane),
    FlipAlign,
    /// Makes a plane, an axis or a point of the drafted datum.
    SetDatumGroup(DatumGroup),
    /// Moves the drafted faces along the axis or turns them around it.
    SetMoveFaceKind(MoveFaceKind),
    SetPatternObjects(PatternObjects),
    TogglePatternNewBody,
    SetCombineMode(modeling_module::operation::combine::CombineMode),
    ToggleKeepTools,
    /// Puts a plain Gap in mm into the draft, in place of an expression.
    SetGap(f64),
    /// The Snap fit checkbox of the Lid dialog.
    ToggleSnapFit,
    SetScaleCenter(ScaleCenter),
    /// The Chain selection checkbox of the Sweep dialog's Path field.
    ToggleSweepChain,
    /// The Closed checkbox of the Loft dialog.
    ToggleLoftClosed,
    /// Free or Tangent at an end of the Loft dialog.
    SetLoftTangent(CapSide, bool),
    /// Puts the sketch being placed, the draft's Plane field or the selected sketch on the plane.
    SetPlane(SketchPlane),
    /// Puts the plane into the Second plane field of a datum.
    SetSecondPlane(SketchPlane),
    /// The Fillet or Chamfer switch of an edge step.
    SetEdgeKind(StepKind),
    /// Gives the fillet another set of edges with its own radius.
    AddRadius,
    /// Removes the fillet's set at this place, counting from 0.
    RemoveRadius(usize),
    /// Lets the radius of the fillet's set at this place change along its edge.
    ChangeRadius(usize),
    /// Gives the fillet's set at this place one radius again.
    UseOneRadius(usize),
    /// Starts the changing radius of the fillet's set at this place at the other end.
    SwapRadiusEnds(usize),
    SetChamferType(ChamferType),
    /// Swaps the faces a chamfer's sizes lie on.
    FlipChamfer,
    SetHoleType(HoleType),
    /// Drills the hole to its depth, to a face or through everything.
    SetHoleExtent(HoleExtentKind),
    /// Gives the hole an angled drill tip, or a flat one.
    SetHoleAngledTip(bool),
    FlipHole,
    /// Sizes the hole for the screw or insert, keeping the fit of a metric screw, or makes it a custom one.
    SetHoleSize(Option<(HoleStandard, &'static str)>),
    SetHoleFit(HoleFit),
    /// Gives the hole the thread of its screw, or takes it away.
    SetHoleThreaded(bool),
    /// Accepts the threaded hole and opens the Thread step that cuts its thread.
    MakePrintable,
    SetSweepOrientation(SweepOrientation),
    /// The sweep's Profile: regions of a sketch, or a round one.
    SetSweepRound(bool),
    ToggleSweepHollow,
    SetSweepExtent(SweepExtentKind),
    /// Measures the sweep's part from the other end of its path.
    FlipSweep,
    /// The sweep's Type: along the path alone, or with a guide rail.
    SetSweepGuided(bool),
    /// The Profile scaling of a guide rail sweep.
    SetGuideScale(bool),
    /// The coil's Size by, keeping the coil as it is.
    SetCoilSize(CoilSizeKind),
    SetCoilSection(CoilSection),
    SetGearType(GearType),
    /// Grows the rib to the other side of its curve.
    FlipRib,
    SetRibSide(RibSide),
    /// Runs the pull direction of the drafted Draft the other way.
    FlipPull,
    /// The Connected faces checkbox of the Delete face dialog.
    ToggleConnectedFaces,
    /// The Side of a Thicken, into the body or out of it.
    SetThickenInside(bool),
    /// Moves the sheet of a contour flange to the other side of its curve.
    FlipSheet,
    SetWidthSide(WidthSide),
    SetFlangePosition(FlangePosition),
    SetRelief(Relief),
    Thread(ThreadEdit),
}

impl PartWorkspace {
    /// The step a new step goes before: a rolled-back tree inserts new steps
    /// at the bar, and the bar advances to include them.
    pub(crate) fn new_step_position(cx: &ViewCx<'_>) -> Option<Uuid> {
        Self::session(cx).new_step_position(&Self::steps(cx))
    }

    /// The sheet of the newest contour flange or flange before the open new step, or before the one added next.
    pub(crate) fn last_sheet(cx: &ViewCx<'_>) -> Option<Sheet> {
        let before = match Self::draft(cx).map(|draft| &draft.origin) {
            Some(DraftOrigin::New(before)) => *before,
            _ => Self::new_step_position(cx),
        };
        Self::tool(cx).last_sheet(before, &Self::outer_parameters(cx))
    }

    /// Parameter-panel message handling: add steps, edit values, pick flows.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn update_params(&mut self, cx: &mut Cx<'_>, message: &DraftMessage) {
        match message {
            DraftMessage::AddStep(kind) => self.add_step(cx, *kind, None),
            DraftMessage::ValueInput(text) => {
                self.params.typing = None;
                self.value_input.clone_from(text);
            }
            DraftMessage::ActivateField(field) => {
                if self.active_field != Some(*field) {
                    self.leave_radius(cx, *field);
                    self.activate_field(cx, *field);
                } else if Self::draft(&cx.read())
                    .is_some_and(|draft| field.summary(&draft.item.operation).is_some())
                {
                    self.deactivate_field(cx);
                }
            }
            DraftMessage::PickAgain(field) => self.pick_again(cx, *field),
            DraftMessage::RemoveLost(field) => self.remove_lost(cx, *field),
            DraftMessage::ClearField(field) => {
                if *field == PickField::EndFace {
                    self.dialog.end_face_pending = true;
                }
                self.clear_field(cx, *field);
            }
            DraftMessage::SetExtrudeExtent(kind) => self.set_extrude_extent(cx, *kind),
            DraftMessage::SetRevolveExtent(kind) => self.set_revolve_extent(cx, *kind),
            DraftMessage::SetExtrudeMode(mode) => {
                let turn_back = Self::tool(&cx.read()).turns_back(&self.dialog, *mode);
                self.dialog.mode_turned = None;
                if let Some(operation) = Self::tool(&cx.read()).with_mode(*mode) {
                    self.edit_draft(cx, |op| *op = operation);
                }
                if turn_back {
                    self.dialog.cut_turned = false;
                    Self::turn_extrude(cx);
                    self.load_numbers();
                }
            }
            DraftMessage::SetCoilSize(kind) => {
                self.edit_draft(cx, |op| {
                    if let ModelingOperation::Coil(c) = op {
                        c.size = match kind {
                            CoilSizeKind::Pitch => CoilSize::Pitch { pitch: c.pitch() },
                            CoilSizeKind::Height => CoilSize::Height { height: c.height() },
                        };
                    }
                });
                self.load_numbers();
            }
            DraftMessage::SetCoilSection(section) => {
                let resize = self.wraps_coil(&cx.read());
                let Some(mut operation) = Self::draft(&cx.read()).map(|d| d.item.operation.clone())
                else {
                    return;
                };
                if let ModelingOperation::Coil(c) = &mut operation {
                    c.section = *section;
                    if resize {
                        c.set_pitch(Self::rounding(&cx.read()).size(Coil::default().pitch(), 0.25));
                        let model = Self::model_in_view(&cx.read());
                        Self::size_to_first_pick(&cx.read(), &model, &mut operation);
                    }
                }
                self.edit_draft(cx, |op| *op = operation);
                self.load_numbers();
                if *section == CoilSection::Sketch {
                    self.activate_field(cx, PickField::Profiles);
                } else if self.active_field == Some(PickField::Profiles) {
                    self.deactivate_field(cx);
                }
            }
            DraftMessage::SetGearType(kind) => {
                self.edit_draft(cx, |op| {
                    if let ModelingOperation::Gear(gear) = op {
                        gear.kind = *kind;
                    }
                });
                self.load_numbers();
            }
            DraftMessage::SetAxis(world) => {
                self.set_axis_field(cx, PickField::Axis, AxisRef::World(*world));
            }
            DraftMessage::SetSecondAxis(world) => {
                self.set_axis_field(cx, PickField::SecondAxis, AxisRef::World(*world));
            }
            DraftMessage::FlipAxis => {
                let mut direction = false;
                self.edit_draft(cx, |op| {
                    direction = crate::selection::sets_direction(PickField::Axis, op);
                    if let Some(axis) = crate::selection::axis_of_mut(op) {
                        axis.flip = !axis.flip;
                    }
                });
                self.direction_set[0] |= direction;
            }
            DraftMessage::FlipDatum => self.edit_draft(cx, |op| {
                if let ModelingOperation::Datum(datum) = op {
                    if let Some(flip) = flip_mut(&mut datum.kind) {
                        *flip = !*flip;
                    }
                }
            }),
            DraftMessage::FlipExtrude => self.flip_extrude(cx),
            DraftMessage::FlipPull => self.edit_draft(cx, |op| {
                if let ModelingOperation::Draft(d) = op {
                    d.flipped = !d.flipped;
                }
            }),
            DraftMessage::SetPatternKind(kind) => self.set_pattern_kind(cx, *kind),
            DraftMessage::SetDatumType(kind) => self.set_datum_type(cx, *kind),
            DraftMessage::SetMoveType(kind) => self.set_move_type(cx, *kind),
            DraftMessage::SetAlignPlane(plane) => {
                self.set_plane_field(cx, PickField::AlignTo, plane.clone());
            }
            DraftMessage::FlipAlign => self.edit_draft(cx, |op| {
                if let Some(align) = crate::align::align_of_mut(op) {
                    align.flip = !align.flip;
                }
            }),
            DraftMessage::SetDatumGroup(group) => {
                let current = Self::draft(&cx.read()).and_then(|d| match &d.item.operation {
                    ModelingOperation::Datum(datum) => Some(datum.kind.clone()),
                    _ => None,
                });
                if let Some(kind) = current.filter(|kind| DatumType::of(kind).group() != *group) {
                    self.set_datum_type(cx, group.type_for(&kind));
                }
            }
            DraftMessage::SetMoveFaceKind(kind) => self.set_move_face_kind(cx, *kind),
            DraftMessage::SetSecondPlane(plane) => {
                self.set_plane_field(cx, PickField::SecondPlane, plane.clone());
            }
            DraftMessage::SetEdgeKind(kind) => self.pick_edge_kind(cx, *kind),
            DraftMessage::AddRadius => self.add_radius(cx),
            DraftMessage::RemoveRadius(place) => self.remove_radius(cx, *place),
            DraftMessage::ChangeRadius(place) => self.change_radius(cx, *place),
            DraftMessage::UseOneRadius(place) => self.use_one_radius(cx, *place),
            DraftMessage::SwapRadiusEnds(place) => self.swap_radius_ends(cx, *place),
            DraftMessage::SetChamferType(of) => self.set_chamfer_type(cx, *of),
            DraftMessage::FlipChamfer => self.flip_chamfer(cx),
            DraftMessage::SetHoleType(kind) => self.set_hole_type(cx, *kind),
            DraftMessage::SetHoleExtent(kind) => self.set_hole_extent(cx, *kind),
            DraftMessage::SetHoleAngledTip(angled) => {
                let angle = Self::drafted_before(&cx.read(), |hole| match hole.drill?.tip {
                    HoleTip::Angle { angle } => Some(angle),
                    HoleTip::Flat => None,
                })
                .unwrap_or(Hole::DRILL_TIP_ANGLE);
                self.edit_hole(cx, |hole| {
                    if let Some(drill) = &mut hole.drill {
                        drill.tip = match (angled, drill.tip) {
                            (false, _) => HoleTip::Flat,
                            (true, tip @ HoleTip::Angle { .. }) => tip,
                            (true, HoleTip::Flat) => HoleTip::Angle { angle },
                        };
                    }
                });
            }
            DraftMessage::FlipHole => self.edit_hole(cx, |hole| {
                if let Some(Drill { flipped, .. }) = &mut hole.drill {
                    *flipped = !*flipped;
                }
            }),
            // The list has no such sizes there, a hexagon or D fits no round face.
            DraftMessage::SetHoleSize(Some((HoleStandard::HexNut | HoleStandard::DShaft, _)))
                if Self::hole_on_cylinder(&cx.read()) => {}
            DraftMessage::SetHoleSize(size) => {
                let fit = Self::drafted_hole(&cx.read()).map_or(HoleFit::Normal, |hole| {
                    let unsized_fit = if hole.thread.is_some() {
                        HoleFit::TapDrill
                    } else {
                        HoleFit::Normal
                    };
                    hole.size.map_or(unsized_fit, |size| size.fit)
                });
                let size = size.map(|(standard, name)| HoleSize::new(standard, name, fit));
                let edits = Self::tool(&cx.read()).size_edits(size);
                self.size_hole(cx, edits);
            }
            DraftMessage::SetHoleFit(fit) => {
                let edits = Self::tool(&cx.read()).fit_edits(*fit);
                self.size_hole(cx, edits);
            }
            DraftMessage::SetHoleThreaded(threaded) => {
                let edits = Self::tool(&cx.read()).thread_edits(*threaded);
                self.size_hole(cx, edits);
            }
            DraftMessage::MakePrintable => self.make_printable(cx),
            DraftMessage::Thread(edit) => self.edit_thread(cx, *edit),
            DraftMessage::SetSweepOrientation(orientation) => self.edit_draft(cx, |op| {
                if let ModelingOperation::Sweep(s) = op {
                    s.orientation = *orientation;
                }
            }),
            DraftMessage::SetSweepRound(round) => self.set_sweep_round(cx, *round),
            DraftMessage::ToggleSweepHollow => {
                let wall = Self::drafted_operation_before(&cx.read(), |op| match op {
                    ModelingOperation::Sweep(s) => s.round?.wall,
                    _ => None,
                });
                self.edit_draft(cx, |op| {
                    if let ModelingOperation::Sweep(Sweep {
                        round: Some(round), ..
                    }) = op
                    {
                        round.wall = match round.wall {
                            Some(_) => None,
                            None => Some(wall.unwrap_or_else(|| round.default_wall())),
                        };
                    }
                });
                self.load_numbers();
            }
            DraftMessage::SetSweepExtent(kind) => self.set_sweep_extent(cx, *kind),
            DraftMessage::FlipSweep => self.edit_draft(cx, |op| {
                if let ModelingOperation::Sweep(Sweep {
                    part: Some(part), ..
                }) = op
                {
                    part.flipped = !part.flipped;
                }
            }),
            DraftMessage::SetThickenInside(inside) => self.edit_draft(cx, |op| {
                if let ModelingOperation::Thicken(t) = op {
                    let size = t.thickness.abs();
                    t.thickness = if *inside { -size } else { size };
                }
            }),
            DraftMessage::SetSweepGuided(guided) => {
                self.edit_draft(cx, |op| {
                    if let ModelingOperation::Sweep(s) = op {
                        if s.guide.is_some() != *guided {
                            s.guide = guided.then(SweepGuide::default);
                        }
                    }
                });
                if *guided {
                    self.activate_field(cx, PickField::GuideRail);
                } else if self.active_field == Some(PickField::GuideRail) {
                    self.deactivate_field(cx);
                }
            }
            DraftMessage::SetGuideScale(scale) => self.edit_draft(cx, |op| {
                if let ModelingOperation::Sweep(s) = op {
                    if let Some(guide) = &mut s.guide {
                        guide.scale = *scale;
                    }
                }
            }),
            DraftMessage::FlipRib => self.edit_draft(cx, |op| {
                if let ModelingOperation::Rib(r) = op {
                    r.flipped = !r.flipped;
                }
            }),
            DraftMessage::SetRibSide(side) => self.edit_draft(cx, |op| {
                if let ModelingOperation::Rib(r) = op {
                    r.side = *side;
                }
            }),
            DraftMessage::FlipSheet => self.edit_draft(cx, |op| {
                if let ModelingOperation::ContourFlange(f) = op {
                    f.flip();
                }
            }),
            DraftMessage::SetWidthSide(side) => self.edit_draft(cx, |op| {
                if let ModelingOperation::ContourFlange(f) = op {
                    f.side = *side;
                }
            }),
            DraftMessage::SetFlangePosition(position) => self.edit_draft(cx, |op| {
                if let ModelingOperation::Flange(f) = op {
                    f.position = *position;
                }
            }),
            DraftMessage::SetRelief(relief) => self.edit_draft(cx, |op| {
                if let ModelingOperation::Flange(f) = op {
                    f.relief = *relief;
                }
            }),
            DraftMessage::SetPatternObjects(objects) => self.set_pattern_objects(cx, *objects),
            DraftMessage::SetSecondDirection(on) => self.set_second_direction(cx, *on),
            DraftMessage::FlipSecondAxis => {
                self.direction_set[1] = true;
                self.edit_draft(cx, |op| {
                    if let ModelingOperation::Pattern(p) = op {
                        if let Some(second) = p.second_mut() {
                            second.direction.flip = !second.direction.flip;
                        }
                    }
                });
            }
            DraftMessage::TogglePatternNewBody => self.edit_draft(cx, |op| {
                if let ModelingOperation::Pattern(p) = op {
                    if let PatternSource::Bodies { new_body, .. } = p.source_mut() {
                        *new_body = !*new_body;
                    }
                }
            }),
            DraftMessage::SetCombineMode(mode) => self.edit_draft(cx, |op| {
                if let ModelingOperation::Combine(c) = op {
                    c.mode = *mode;
                }
            }),
            DraftMessage::SetScaleCenter(center) => self.set_scale_center(cx, center),
            DraftMessage::ToggleKeepTools => self.edit_draft(cx, |op| {
                if let ModelingOperation::Combine(c) = op {
                    c.keep_tools = !c.keep_tools;
                }
            }),
            DraftMessage::SetGap(gap) => self.set_gap(cx, *gap),
            DraftMessage::ToggleConnectedFaces => {
                self.dialog.single_faces = !self.dialog.single_faces;
            }
            DraftMessage::ToggleSnapFit => {
                self.edit_draft(cx, |op| {
                    if let ModelingOperation::Lid(l) = op {
                        l.snap = !l.snap;
                    }
                });
                self.load_numbers();
            }
            DraftMessage::ToggleSweepChain => self.edit_draft(cx, |op| {
                if let ModelingOperation::Sweep(s) = op {
                    s.chain = !s.chain;
                }
            }),
            DraftMessage::SetLoftTangent(side, tangent) => {
                self.edit_draft(cx, |op| {
                    if let ModelingOperation::Loft(l) = op {
                        let end = match side {
                            CapSide::Start => &mut l.start,
                            CapSide::End => &mut l.end,
                        };
                        if end.is_free() == *tangent {
                            *end = if *tangent {
                                LoftEnd::Tangent {
                                    weight: LoftEnd::WEIGHT,
                                }
                            } else {
                                LoftEnd::Free
                            };
                        }
                    }
                });
                self.load_numbers();
            }
            DraftMessage::ToggleLoftClosed => self.edit_draft(cx, |op| {
                if let ModelingOperation::Loft(l) = op {
                    l.closed = !l.closed;
                }
            }),
            DraftMessage::SetPlane(plane) if self.plane_pick.is_some() => {
                self.choose_sketch_plane(cx, plane.clone());
            }
            DraftMessage::SetPlane(plane)
                if Self::draft(&cx.read()).is_some_and(|d| {
                    PickField::fields(&d.item.operation).contains(&PickField::Plane)
                }) =>
            {
                self.set_plane_field(cx, PickField::Plane, plane.clone());
            }
            DraftMessage::SetPlane(plane)
                if Self::draft(&cx.read())
                    .is_some_and(|d| matches!(d.item.operation, ModelingOperation::Split(_))) =>
            {
                self.set_plane_field(cx, PickField::Splitter, plane.clone());
            }
            DraftMessage::SetPlane(plane) => {
                let Some(step_id) = self.selected_step else {
                    return;
                };
                let current = Self::step(&cx.read(), step_id).and_then(|s| match s.operation {
                    ModelingOperation::Sketch(sketch) => Some(sketch.plane),
                    _ => None,
                });
                let Some(current) = current else {
                    return;
                };
                if current.base() == plane {
                    return;
                }
                let plane = crate::sketch_plane::for_sketch(plane.clone());
                Self::edit_sketch(cx, step_id, vec![SketchChange::SetBase(plane)]);
                self.sync_offset_input(&cx.read());
            }
        }
    }

    /// Whether the drafted hole sits on a cylinder.
    fn hole_on_cylinder(cx: &ViewCx<'_>) -> bool {
        Self::drafted_hole(cx).is_some_and(|hole| hole.on_cylinder().is_some())
    }

    /// Switches the drafted hole's type, keeping what was typed for each since it was sized.
    fn set_hole_type(&mut self, cx: &mut Cx<'_>, kind: HoleType) {
        let shape = match kind {
            HoleType::Simple | HoleType::Counterbore | HoleType::Countersink => HoleShape::Round,
            HoleType::Hexagon => HoleShape::Hexagon,
            HoleType::DShaft => HoleShape::DShaft,
        };
        if shape != HoleShape::Round && Self::hole_on_cylinder(&cx.read()) {
            return;
        }
        let reshaped = Self::tool(&cx.read()).reshaped(shape);
        if shape != HoleShape::Round {
            if let Some(hole) = reshaped {
                let edits = Self::tool(&cx.read()).reshape_edits(hole);
                self.size_hole(cx, edits);
            }
            return;
        }
        let depth = match reshaped.as_ref().map(|hole| &hole.extent) {
            Some(ExtrudeExtent::Blind { depth }) => Some(*depth),
            _ => Self::tool(&cx.read()).resting_depth(),
        };
        let Some(mut hole) = reshaped.or_else(|| Self::drafted_hole(&cx.read())) else {
            return;
        };
        let size = hole.size.clone();
        // Numbers held for another screw don't fit the head of this one.
        let same = |hole: &Hole| match (&hole.size, &size) {
            (Some(a), Some(b)) => a.same_screw(b),
            (a, b) => a.is_none() && b.is_none(),
        };
        let bore = Self::drafted_before(&cx.read(), |hole| match hole.kind {
            HoleKind::Counterbore {
                bore_diameter,
                bore_depth,
                ..
            } if same(hole) => Some((bore_diameter, bore_depth)),
            _ => None,
        });
        let sink = Self::drafted_before(&cx.read(), |hole| match hole.kind {
            HoleKind::Countersink {
                sink_diameter,
                angle,
                ..
            } if same(hole) => Some((sink_diameter, angle)),
            _ => None,
        });
        let diameter = hole.diameter();
        hole.kind = match (kind, hole.kind, bore, sink) {
            (HoleType::Counterbore, kept @ HoleKind::Counterbore { .. }, ..)
            | (HoleType::Countersink, kept @ HoleKind::Countersink { .. }, ..) => kept,
            (HoleType::Counterbore, _, Some((bore_diameter, bore_depth)), _) => {
                HoleKind::Counterbore {
                    diameter,
                    bore_diameter,
                    bore_depth,
                }
            }
            (HoleType::Countersink, _, _, Some((sink_diameter, angle))) => HoleKind::Countersink {
                diameter,
                sink_diameter,
                angle,
            },
            (HoleType::Counterbore, ..) => hole.counterbore(),
            (HoleType::Countersink, ..) => hole.countersink(),
            _ => HoleKind::Simple { diameter },
        };
        if let Some(depth) = depth {
            hole.seat_recess(depth);
        }
        let tool = Self::tool(&cx.read());
        let edits = if Self::drafted_hole(&cx.read()).is_some_and(|hole| hole.is_pocket()) {
            tool.reshape_edits(hole)
        } else {
            tool.edits(&ModelingOperation::Hole(hole))
        };
        self.write_draft_edits(cx, None, edits);
        self.load_numbers();
    }

    /// Switches the drafted hole's extent. `To face` waits for a face pick.
    fn set_hole_extent(&mut self, cx: &mut Cx<'_>, kind: HoleExtentKind) {
        let Some(ModelingOperation::Hole(hole)) =
            Self::draft(&cx.read()).map(|d| d.item.operation.clone())
        else {
            return;
        };
        let extent = match (kind, hole.extent.clone()) {
            (HoleExtentKind::ToFace, extent) => {
                if !extent.ends_on_face_or_datum() {
                    self.dialog.end_face_pending = true;
                }
                self.activate_field(cx, PickField::EndFace);
                return;
            }
            (HoleExtentKind::Distance, extent @ ExtrudeExtent::Blind { .. }) => extent,
            (HoleExtentKind::Distance, _) => ExtrudeExtent::Blind {
                depth: Self::drafted_before(&cx.read(), |before| match before.extent {
                    // The depth of an insert or nut is no other size's.
                    ExtrudeExtent::Blind { depth }
                        if before.size == hole.size
                            || (hole.size_depth().is_none()
                                && before.size_depth() != Some(depth)) =>
                    {
                        Some(depth)
                    }
                    _ => None,
                })
                .or_else(|| hole.size_depth())
                .unwrap_or_else(|| 2.0 * hole.diameter()),
            },
            (HoleExtentKind::ThroughAll, _) => ExtrudeExtent::ThroughAll,
        };
        self.dialog.end_face_pending = false;
        let left_end_face = self.active_field == Some(PickField::EndFace);
        self.edit_hole(cx, |hole| hole.extent = extent);
        if left_end_face {
            self.pick_after_end_face(cx);
        }
    }

    /// Picks into the field the dialog opens with, now that End face is gone, else stops picking.
    fn pick_after_end_face(&mut self, cx: &mut Cx<'_>) {
        match Self::draft(&cx.read()).and_then(|d| PickField::opening(&d.item.operation)) {
            Some(field) => self.activate_field(cx, field),
            None => self.deactivate_field(cx),
        }
    }

    /// The newest value `read` takes from the open draft's earlier states, so a choice switched away and back keeps what was typed.
    fn drafted_operation_before<T>(
        cx: &ViewCx<'_>,
        read: impl Fn(&ModelingOperation) -> Option<T>,
    ) -> Option<T> {
        Self::draft(cx)?
            .history
            .iter()
            .rev()
            .find_map(|state| read(&state.snapshot.operation))
    }

    /// [`Self::drafted_operation_before`] of a hole.
    fn drafted_before<T>(cx: &ViewCx<'_>, read: impl Fn(&Hole) -> Option<T>) -> Option<T> {
        Self::drafted_operation_before(cx, |op| match op {
            ModelingOperation::Hole(hole) => read(hole),
            _ => None,
        })
    }

    /// Gives the drafted sweep a round profile or the regions of a sketch, and picks what it then misses.
    fn set_sweep_round(&mut self, cx: &mut Cx<'_>, round: bool) {
        let before = Self::drafted_operation_before(&cx.read(), |op| match op {
            ModelingOperation::Sweep(s) => s.round,
            _ => None,
        })
        .unwrap_or_else(|| Self::new_round_profile(&cx.read()));
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Sweep(s) = op {
                s.round = round.then(|| s.round.unwrap_or(before));
            }
        });
        self.load_numbers();
        let Some(operation) = Self::draft(&cx.read()).map(|d| d.item.operation.clone()) else {
            return;
        };
        if let Some(missing) = self.missing_field(&operation) {
            self.activate_field(cx, missing);
        } else if self
            .active_field
            .is_some_and(|active| !PickField::fields(&operation).contains(&active))
        {
            self.deactivate_field(cx);
        }
    }

    pub(crate) fn drafted_hole(cx: &ViewCx<'_>) -> Option<Hole> {
        match &Self::draft(cx)?.item.operation {
            ModelingOperation::Hole(hole) => Some(hole.clone()),
            _ => None,
        }
    }

    /// Sizes the drafted hole with `edits` as one undo step.
    fn size_hole(&mut self, cx: &mut Cx<'_>, edits: Vec<ModelingTransaction>) {
        self.size_list = None;
        self.write_draft_edits(cx, None, edits);
        self.load_numbers();
    }

    /// Switches how much of its path the drafted sweep runs along. Between a distance and a share it ends where it did.
    fn set_sweep_extent(&mut self, cx: &mut Cx<'_>, kind: SweepExtentKind) {
        let Some(ModelingOperation::Sweep(sweep)) = Self::resolved_draft(&cx.read()) else {
            return;
        };
        if SweepExtentKind::of(&sweep) == kind {
            return;
        }
        let path = Self::drafted_path_length(&cx.read());
        let end = sweep
            .part
            .zip(path)
            .map(|(part, path)| (part.length.of(path).min(path), path));
        let before = |fits: fn(&PartLength) -> bool| {
            Self::drafted_operation_before(&cx.read(), |op| match op {
                ModelingOperation::Sweep(s) => s.part.map(|part| part.length).filter(fits),
                _ => None,
            })
        };
        let hundredths = |value: f64| (value * 100.0).round() / 100.0;
        let length = match (kind, end) {
            (SweepExtentKind::WholePath, _) => None,
            (SweepExtentKind::Distance, Some((end, path))) => {
                Some(PartLength::Distance(hundredths(end).min(path)))
            }
            (SweepExtentKind::Share, Some((end, path))) => {
                Some(PartLength::Share(hundredths(end / path * 100.0)))
            }
            (SweepExtentKind::Distance, None) => {
                let half = path.map_or(10.0, |path| Self::rounding(&cx.read()).nice(path / 2.0));
                let typed = before(|length| matches!(length, PartLength::Distance(_)));
                Some(typed.unwrap_or(PartLength::Distance(half)))
            }
            (SweepExtentKind::Share, None) => {
                let typed = before(|length| matches!(length, PartLength::Share(_)));
                Some(typed.unwrap_or(PartLength::Share(50.0)))
            }
        };
        let before = Self::drafted_operation_before(&cx.read(), |op| match op {
            ModelingOperation::Sweep(s) => s.part,
            _ => None,
        });
        let shown = Self::drafted_path_start(&cx.read());
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Sweep(s) = op {
                let part = s.part.or(before);
                s.part = length.map(|length| SweepPart {
                    length,
                    flipped: part.is_some_and(|part| part.flipped),
                    start: part.and_then(|part| part.start).or(shown),
                });
            }
        });
        self.load_numbers();
        self.number_target = match kind {
            SweepExtentKind::WholePath => None,
            SweepExtentKind::Distance => Some(Number::Distance),
            SweepExtentKind::Share => Some(Number::Share),
        };
    }

    /// The end the drafted sweep's part runs from unless flipped, once the view drew its preview.
    fn drafted_path_start(cx: &ViewCx<'_>) -> Option<PathEnd> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        state.view.model.as_ref()?.0.preview.as_ref()?.path_start
    }

    /// Keeps the end the view shows the drafted sweep's part running from with the part, for a
    /// part set before the first preview or whose path was picked again.
    pub(crate) fn keep_path_start(&mut self, cx: &mut Cx<'_>) {
        let Some(shown) = Self::drafted_path_start(&cx.read()) else {
            return;
        };
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Sweep(Sweep {
                part: Some(part), ..
            }) = op
            {
                part.start = Some(shown);
            }
        });
    }

    /// The length of the drafted sweep's path, once the view drew its preview.
    fn drafted_path_length(cx: &ViewCx<'_>) -> Option<f64> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let model = state.view.model.as_ref()?;
        let handles = &model.0.preview.as_ref()?.number_handles;
        handles.iter().find_map(|(number, anchor)| match anchor {
            HandleAnchor::Path(points) if *number == Number::Distance => {
                points.last().map(|(length, _)| *length)
            }
            _ => None,
        })
    }

    /// Switches Threaded off once a typed or dragged diameter leaves the thread no room, in the
    /// undo step of that diameter, and says so.
    pub(crate) fn drop_misfit_thread(&mut self, cx: &mut Cx<'_>) {
        let Some(ModelingOperation::Hole(hole)) = Self::resolved_draft(&cx.read()) else {
            return;
        };
        let misfit = (hole.thread.as_ref())
            .filter(|thread| thread.misfit(hole.diameter()).is_some())
            .map(ToString::to_string);
        let Some(thread) = misfit else {
            return;
        };
        let batch = Some(DraftBatch::Number(Number::Diameter));
        self.edit_draft_in(cx, batch, |op| {
            if let ModelingOperation::Hole(hole) = op {
                hole.set_threaded(false);
            }
        });
        let width = Self::value_text(&cx.read(), Unit::Millimeter, hole.diameter());
        let unit = Self::units(&cx.read()).suffix(Unit::Millimeter);
        self.notify(format!(
            "Threaded is off now, {thread} doesn't fit a {width} {unit} hole"
        ));
    }

    /// Edits the drafted hole with `edit`.
    fn edit_hole(&mut self, cx: &mut Cx<'_>, edit: impl FnOnce(&mut Hole)) {
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Hole(hole) = op {
                edit(hole);
            }
        });
        self.load_numbers();
    }

    /// Opens a new step of `kind` filled from the selection, with `preset` applied before the selection fills it.
    pub(crate) fn add_step(&mut self, cx: &mut Cx<'_>, kind: StepKind, preset: Option<&Preset>) {
        // The toolbar disables adding while a dialog is open.
        if Self::draft(&cx.read()).is_some() {
            return;
        }
        // The value draft belongs to the previous step's panel.
        self.value_input.clear();
        let Some((operation, label)) = Self::new_step_operation(&cx.read(), kind) else {
            return;
        };
        let name = Self::next_step_name(&cx.read(), label);
        let id = Uuid::new_v4();
        let insert_before = Self::new_step_position(&cx.read());
        // A face picked before pressing Sketch becomes its plane.
        let face_plane = matches!(kind, StepKind::Sketch)
            .then(|| Self::picked_face_sketch_plane(&cx.read()))
            .flatten();
        let mut operation = operation;
        if let (ModelingOperation::Sketch(sketch), Some(plane)) = (&mut operation, &face_plane) {
            sketch.plane = plane.clone();
        }
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        let held = state
            .as_ref()
            .and_then(|state| self.selected_plane(&cx.read(), state))
            .map(SketchPlane::World)
            .or_else(|| self.selected_datum(&cx.read()).map(SketchPlane::Datum));
        // A datum picked in the view is the plane of a Sketch, whose plane has no pick field.
        let view_datum = state
            .as_ref()
            .filter(|_| face_plane.is_none() && kind == StepKind::Sketch)
            .and_then(|state| state.view.selected_datums.first().copied())
            .map(SketchPlane::Datum);
        let axis_row = self.selected_datum_axis(&cx.read());
        let preselection = self.preselection(&cx.read());
        self.body_selected = None;
        self.rows = RowSelection::default();
        Self::pick_bodies(&preselection, &mut operation);
        self.add_draft_step(
            cx,
            operation,
            id,
            name,
            insert_before,
            &preselection,
            preset,
        );
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if face_plane.is_some() {
                    s.view.selected = Shared::default();
                }
                s.view.selected_datums.clear();
            });
        match (held.or(view_datum), kind) {
            (
                Some(plane),
                StepKind::Sketch
                | StepKind::Datum
                | StepKind::Image
                | StepKind::Split
                | StepKind::Draft,
            ) => {
                self.update_params(cx, &DraftMessage::SetPlane(plane));
            }
            (Some(plane), StepKind::Move) if preset == Some(&Preset::Align) => {
                self.set_plane_field(cx, PickField::AlignTo, plane);
            }
            _ => {}
        }
        let takes_axis = Self::draft(&cx.read())
            .is_some_and(|d| PickField::fields(&d.item.operation).contains(&PickField::Axis));
        if let Some(axis) = axis_row.filter(|_| takes_axis) {
            self.set_axis_field(cx, PickField::Axis, AxisRef::DatumAxis(axis));
        }
    }

    /// The operation and name of a new step of `kind`, `None` for kinds that start elsewhere.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn new_step_operation(
        cx: &ViewCx<'_>,
        kind: StepKind,
    ) -> Option<(ModelingOperation, &'static str)> {
        Some(match kind {
            StepKind::Sketch => (ModelingOperation::Sketch(Sketch::default()), "Sketch"),
            StepKind::Extrude => (ModelingOperation::Extrude(Extrude::default()), "Extrude"),
            StepKind::Fillet => (ModelingOperation::Fillet(Fillet::default()), "Fillet"),
            StepKind::Chamfer => (
                ModelingOperation::Chamfer(modeling_module::operation::chamfer::Chamfer::default()),
                "Chamfer",
            ),
            StepKind::Hole => (ModelingOperation::Hole(Hole::default()), "Hole"),
            StepKind::Thread => (ModelingOperation::Thread(ThreadStep::default()), "Thread"),
            StepKind::Datum => (
                ModelingOperation::Datum(modeling_module::operation::datum::DatumPlane::default()),
                "Datum",
            ),
            StepKind::Shell => (
                ModelingOperation::Shell(modeling_module::operation::shell::Shell::default()),
                "Shell",
            ),
            StepKind::Lid => (
                ModelingOperation::Lid(modeling_module::operation::lid::Lid::default()),
                "Lid",
            ),
            StepKind::Revolve => (
                ModelingOperation::Revolve(modeling_module::operation::revolve::Revolve::default()),
                "Revolve",
            ),
            StepKind::Sweep => (
                ModelingOperation::Sweep(modeling_module::operation::sweep::Sweep::default()),
                "Sweep",
            ),
            StepKind::Loft => (
                ModelingOperation::Loft(modeling_module::operation::loft::Loft::new()),
                "Loft",
            ),
            StepKind::Coil => (
                ModelingOperation::Coil(modeling_module::operation::coil::Coil::default()),
                "Coil",
            ),
            StepKind::Gear => (
                ModelingOperation::Gear(modeling_module::operation::gear::Gear::default()),
                "Gear",
            ),
            StepKind::Pattern => (
                ModelingOperation::Pattern(Self::default_linear(cx, PatternSource::default())),
                "Pattern",
            ),
            StepKind::Move => (ModelingOperation::Move(Self::new_move(cx)), "Move"),
            StepKind::Combine => (
                ModelingOperation::Combine(modeling_module::operation::combine::Combine::default()),
                "Combine",
            ),
            StepKind::Split => (
                ModelingOperation::Split(Split {
                    bodies: Self::only_body(cx),
                    tool: None,
                }),
                "Split",
            ),
            StepKind::Rib => (
                ModelingOperation::Rib(modeling_module::operation::rib::Rib::default()),
                "Rib",
            ),
            StepKind::Draft => (
                ModelingOperation::Draft(modeling_module::operation::draft::DraftFaces::default()),
                "Draft",
            ),
            StepKind::DeleteFace => (
                ModelingOperation::DeleteFace(
                    modeling_module::operation::delete_face::DeleteFace::default(),
                ),
                "Delete face",
            ),
            StepKind::OffsetFace => (
                ModelingOperation::OffsetFace(
                    modeling_module::operation::offset_face::OffsetFace::default(),
                ),
                "Offset face",
            ),
            StepKind::MoveFace => (
                ModelingOperation::MoveFace(
                    modeling_module::operation::move_face::MoveFace::default(),
                ),
                "Move face",
            ),
            StepKind::Thicken => (
                ModelingOperation::Thicken(modeling_module::operation::thicken::Thicken::default()),
                "Thicken",
            ),
            StepKind::ContourFlange => (
                ModelingOperation::ContourFlange(ContourFlange::default()),
                "Contour flange",
            ),
            StepKind::Flange => (ModelingOperation::Flange(Flange::default()), "Flange"),
            StepKind::ConvertToSheet => (
                ModelingOperation::ConvertToSheet(ConvertToSheet::default()),
                "Convert to sheet",
            ),
            StepKind::Scale => (
                ModelingOperation::Scale(Scale {
                    bodies: Self::only_body(cx),
                    ..Scale::default()
                }),
                "Scale",
            ),
            // Images and imports open their file pickers.
            StepKind::Image | StepKind::Import => return None,
        })
    }

    /// Typing into a number of the step dialog: previews and applies the value once it parses, as part of `batch`.
    pub(crate) fn step_number_input(
        &mut self,
        cx: &mut Cx<'_>,
        batch: DraftBatch,
        number: Number,
        text: String,
    ) {
        let parsed = self.parse_field(&cx.read(), crate::numbers::Field::Step(number), &text);
        let expression = Self::typed_expression(&cx.read(), &text);
        self.numbers.insert(number, text);
        self.numbers_edited.insert(number);
        let mut by_hand = self.thread_by_hand(&cx.read());
        match number {
            Number::Diameter | Number::Pitch => by_hand.size = true,
            Number::ThreadLength => by_hand.length = true,
            Number::Play => by_hand.play = true,
            _ => {}
        }
        let held = Self::preview_held(&cx.read());
        // Preview the typed value while the field keeps picking.
        let preview_typed = |app: &Self, cx: &ViewCx<'_>| {
            Self::draft(cx).is_some_and(|d| {
                !d.preview
                    && app
                        .active_field
                        .is_some_and(|f| f.hides_preview(&d.item.operation))
            })
        };
        if !held && preview_typed(self, &cx.read()) {
            Self::commit_session(cx, SessionChange::SetDraftPreview(true));
        }
        let Some(mut value) = parsed else {
            self.put_back_typed_number(cx, number);
            self.choose_by_hand(cx, by_hand);
            return;
        };
        let mut expression = expression;
        if Self::tool(&cx.read()).types_into_body(&self.dialog, number, value) {
            value = -value;
            expression = expression.map(|e| e.negated());
        }
        self.set_step_number(cx, batch, number, value);
        if held && !Self::preview_held(&cx.read()) && preview_typed(self, &cx.read()) {
            Self::commit_session(cx, SessionChange::SetDraftPreview(true));
        }
        if let Some(step_id) = Self::draft(&cx.read()).map(|d| d.item.id) {
            self.type_draft_expression(cx, Some(batch), step_id, Input::Number(number), expression);
        }
        self.choose_by_hand(cx, by_hand);
    }

    /// Writes `value` into the draft's `number`, one undo step while `batch` runs.
    pub(crate) fn set_step_number(
        &mut self,
        cx: &mut Cx<'_>,
        batch: DraftBatch,
        number: Number,
        value: f64,
    ) {
        if let Some(operation) = Self::tool(&cx.read()).with_number(number, value) {
            self.edit_draft_in(cx, Some(batch), |op| *op = operation);
        }
    }

    fn set_gap(&mut self, cx: &mut Cx<'_>, gap: f64) {
        let Some(draft) = Self::draft(&cx.read()) else {
            return;
        };
        let (id, input) = (draft.item.id, Input::Number(Number::Gap));
        if Number::Gap.get(&draft.item.operation) == Some(gap) {
            self.type_draft_expression(cx, None, id, input, None);
        } else {
            self.edit_draft(cx, |op| Number::Gap.set(op, gap));
            Self::set_step_expression(cx, id, input, None);
        }
        self.load_numbers();
    }

    /// Writes a dragged handle's value into the draft as one undo step per drag, opening the draft a selection handle drags.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn apply_value_drags(&mut self, cx: &mut Cx<'_>) {
        let dropped = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| {
                s.outbox
                    .iter()
                    .any(|r| matches!(r, ViewRequest::ValueDragDropped))
            });
        if dropped && self.cancel_value_drag(cx) {
            return;
        }
        let dragging = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.tools.value_drag.is_some());
        if Self::session(&cx.read()).handle_drag != dragging {
            Self::commit_session(cx, SessionChange::SetHandleDrag(dragging));
        }
        let dragged = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .take(|request| match request {
                        ViewRequest::ValueDragged(dragged) => Some(*dragged),
                        _ => None,
                    })
                    .pop()
            })
            .flatten();
        match dragged {
            Some(ValueDragged {
                target: HandleTarget::Selection(tool),
                value,
                ..
            }) => self.drag_selection_handle(cx, tool, value),
            Some(ValueDragged {
                target: HandleTarget::SketchOffset(id),
                value,
                first,
                ..
            }) => self.drag_pattern_value(
                cx,
                id,
                modeling_module::operation::sketch_pattern::PatternValue::Distance,
                value,
                first,
            ),
            Some(ValueDragged {
                target: HandleTarget::Pattern(value),
                value: dragged,
                first,
                ..
            }) => {
                if let Some(id) = Self::pattern_draft(&cx.read()).map(|edit| edit.id) {
                    self.drag_pattern_value(cx, id, value, dragged, first);
                }
            }
            Some(
                dragged @ ValueDragged {
                    target: HandleTarget::Step(step),
                    ..
                },
            ) if Self::draft(&cx.read()).map(|d| d.item.id) == Some(step) => {
                if dragged.first {
                    self.dialog.batch.end();
                    self.load_numbers();
                    self.value_drag_start = Self::draft(&cx.read()).map(|d| ValueDragStart {
                        history: d.history.len(),
                        aimed: self.dialog.aimed,
                        side_picked: self.dialog.side_picked,
                    });
                }
                let fits = Self::resolved_draft(&cx.read()).is_some_and(|operation| {
                    dragged.number.refusal(&operation, dragged.value).is_none()
                });
                if dragged.signed {
                    self.set_edge_size(cx, dragged.value);
                } else if fits {
                    self.dialog.aimed |= dragged.number == Number::Depth;
                    self.dialog.side_picked |= dragged.number == Number::Depth
                        && Self::draft(&cx.read()).is_some_and(|d| {
                            matches!(&d.item.operation, ModelingOperation::Extrude(e)
                                if e.picked_mode == Some(ExtrudeMode::Subtract))
                        });
                    let batch = DraftBatch::Number(dragged.number);
                    self.set_step_number(cx, batch, dragged.number, dragged.value);
                    // The dragged value replaces the number's expression.
                    Self::set_step_expression(cx, step, Input::Number(dragged.number), None);
                }
            }
            _ => {}
        }
        if !dragging {
            let ended = self.value_drag_start.take().is_some();
            if ended && self.dialog.batch.current() == Some(DraftBatch::Number(Number::Diameter)) {
                self.drop_misfit_thread(cx);
            }
            self.pattern_fit_pending |= self.pattern_drag_start.take().is_some();
            self.end_selection_drag(cx);
            self.leave_zero(cx);
        }
    }

    /// Esc or a lost finger on a handle drag: puts the draft back as the drag found it, a draft the drag opened closes.
    pub(crate) fn cancel_value_drag(&mut self, cx: &mut Cx<'_>) -> bool {
        let cancelled = cx
            .viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::cancel_value_drag)
            .unwrap_or(false);
        if !cancelled {
            return false;
        }
        if let Some(drag) = &mut self.selection_drag {
            drag.cancel();
        } else if let Some(start) = self.pattern_drag_start.take() {
            Self::restore_pattern(cx, start);
        } else if let Some(start) = self.value_drag_start {
            if Self::draft(&cx.read()).is_some_and(|d| d.history.len() > start.history) {
                Self::commit_session(cx, SessionChange::RevertDraft(start.history));
            }
            self.dialog.aimed = start.aimed;
            self.dialog.side_picked = start.side_picked;
            if let Some(draft) = Self::draft(&cx.read()) {
                self.rename_draft.clone_from(&draft.item.name);
            }
        }
        self.apply_value_drags(cx);
        self.load_numbers();
        true
    }

    /// A reference to the single selected face, when there is exactly one.
    pub(crate) fn picked_face_ref(cx: &ViewCx<'_>) -> Option<TopoRef> {
        let picks: Vec<_> = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| {
                s.view
                    .selected
                    .iter()
                    .filter(|p| p.kind == modeling_module::topo::name::SubshapeKind::Face)
                    .filter(|p| p.name.tag != NameTag::Inserted)
                    .cloned()
                    .collect()
            });
        // Only a planar face can host a sketch plane.
        let [pick] = picks.try_into().ok()?;
        if !pick.planar {
            return None;
        }
        Some(pick.reference())
    }

    /// The sketch plane on the selected face, when exactly one is selected.
    pub(crate) fn picked_face_sketch_plane(cx: &ViewCx<'_>) -> Option<SketchPlane> {
        Some(crate::sketch_plane::for_sketch(
            crate::sketch_plane::face_plane(Self::picked_face_ref(cx)?),
        ))
    }

    /// A `SetPlane(Face)` message when exactly one face is selected.
    #[cfg(debug_driver)]
    pub(crate) fn picked_face_plane(cx: &ViewCx<'_>) -> Option<Message> {
        Some(Message::Draft(DraftMessage::SetPlane(
            crate::sketch_plane::face_plane(Self::picked_face_ref(cx)?),
        )))
    }

    /// A linear pattern of `source` before its features size it.
    fn default_linear(cx: &ViewCx<'_>, source: PatternSource) -> Pattern {
        // Twice the latest sketch's size leaves a gap between copies.
        let spacing = Self::tool(cx)
            .built_steps()
            .iter()
            .rev()
            .find_map(|s| match &s.operation {
                ModelingOperation::Sketch(sketch) => Some(crate::draft::default_depth(
                    sketch,
                    &**cx.view,
                    Self::rounding(cx),
                )),
                _ => None,
            })
            .map_or_else(|| Self::rounding(cx).radius(), |half| half * 4.0);
        Pattern::Linear {
            source,
            direction: Axis::world(WorldAxis::X),
            count: 3,
            spacing,
            second: None,
        }
    }

    /// Switches the drafted pattern's type, keeping its features.
    fn set_pattern_kind(&mut self, cx: &mut Cx<'_>, kind: PatternKind) {
        let source = match Self::draft(&cx.read()).map(|d| &d.item.operation) {
            Some(ModelingOperation::Pattern(pattern)) => pattern.source().clone(),
            _ => PatternSource::default(),
        };
        let linear = Self::default_linear(&cx.read(), source);
        if kind != PatternKind::Linear {
            self.direction_set = [false; 2];
            self.axes_picked = [false; 2];
        }
        self.edit_draft(cx, |op| {
            let ModelingOperation::Pattern(pattern) = op else {
                return;
            };
            let source = pattern.source().clone();
            *pattern = match (kind, &*pattern) {
                (PatternKind::Mirror, Pattern::Mirror { .. })
                | (PatternKind::Linear, Pattern::Linear { .. })
                | (PatternKind::Circular, Pattern::Circular { .. }) => return,
                (PatternKind::Mirror, _) => Pattern::Mirror {
                    source,
                    plane: SketchPlane::World(modeling_module::operation::sketch::Plane::YZ),
                },
                (PatternKind::Linear, _) => linear,
                (PatternKind::Circular, _) => Self::default_circular(source),
            };
        });
        // Every type keeps the Features and Bodies fields, the other fields belong to the old type.
        if self
            .active_field
            .is_some_and(|field| !matches!(field, PickField::Features | PickField::Bodies))
        {
            self.deactivate_field(cx);
        }
        self.load_numbers();
    }

    /// Switches between moving and turning the drafted faces. The axis they started to move along is no axis to turn around.
    fn set_move_face_kind(&mut self, cx: &mut Cx<'_>, kind: MoveFaceKind) {
        let Some(ModelingOperation::MoveFace(mut m)) =
            Self::draft(&cx.read()).map(|d| d.item.operation.clone())
        else {
            return;
        };
        if m.kind == kind {
            return;
        }
        m.kind = kind;
        let built = Self::model_in_view(&cx.read());
        let chosen = self.dialog.chosen_axis.as_ref();
        if (m.axis.as_ref())
            .is_some_and(|axis| crate::selection::is_started(&built, chosen, &m.faces, axis))
        {
            m.axis = None;
        }
        let mut operation = ModelingOperation::MoveFace(m);
        crate::selection::start_direction(&built, chosen, &[], &mut operation);
        let opening = PickField::opening(&operation);
        self.edit_draft(cx, |op| *op = operation);
        self.deactivate_field(cx);
        self.load_numbers();
        if let Some(field) = opening {
            self.activate_field(cx, field);
        }
    }

    /// Switches the drafted datum's type, keeping the picks the new one takes, and picks into its first empty field.
    fn set_datum_type(&mut self, cx: &mut Cx<'_>, kind: DatumType) {
        let mut switched = None;
        let model = Self::model_in_view(&cx.read());
        let saved = match Self::saved_step(&cx.read()).map(|step| step.operation) {
            Some(ModelingOperation::Datum(saved)) => Some(saved),
            _ => None,
        };
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Datum(datum) = op {
                if DatumType::of(&datum.kind) != kind {
                    let before = datum.clone();
                    datum.kind = datum::switched(&before.kind, kind.start(), &model);
                    datum::settle(datum, &before, saved.as_ref(), &model);
                    switched = Some(op.clone());
                }
            }
        });
        let Some(operation) = switched else {
            return;
        };
        self.deactivate_field(cx);
        self.load_numbers();
        if let Some(field) = PickField::opening(&operation) {
            self.activate_field(cx, field);
        }
    }

    /// A new circular pattern of `source`: four copies all around the Z axis.
    pub(crate) const fn default_circular(source: PatternSource) -> Pattern {
        Pattern::Circular {
            source,
            axis: Axis::world(WorldAxis::Z),
            count: 4,
            angle: std::f64::consts::TAU,
        }
    }

    /// Switches what the drafted pattern copies, emptying its picks and picking the new kind.
    fn set_pattern_objects(&mut self, cx: &mut Cx<'_>, objects: PatternObjects) {
        let source = match Self::draft(&cx.read()).map(|d| &d.item.operation) {
            Some(ModelingOperation::Pattern(pattern)) => pattern.source().clone(),
            _ => return,
        };
        let (source, field) = match (objects, source) {
            (PatternObjects::Features, PatternSource::Features(_))
            | (PatternObjects::Bodies, PatternSource::Bodies { .. }) => return,
            (PatternObjects::Features, _) => (PatternSource::default(), PickField::Features),
            (PatternObjects::Bodies, _) => (
                PatternSource::Bodies {
                    bodies: Vec::new(),
                    new_body: false,
                },
                PickField::Bodies,
            ),
        };
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Pattern(p) = op {
                *p.source_mut() = source;
            }
        });
        self.activate_field(cx, field);
    }

    /// The selection a new step starts from.
    pub(crate) fn preselection(&self, cx: &ViewCx<'_>) -> Preselection {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| Preselection::of(&s, self.body_selected.clone()))
            .with_rows(self.rows.ids(&Self::steps(cx)))
    }

    /// A pattern copies the selected body row's body while no face is picked.
    pub(crate) fn pick_bodies(preselection: &Preselection, operation: &mut ModelingOperation) {
        if let ModelingOperation::Pattern(pattern) = operation {
            if preselection.body().is_some() && !preselection.has_faces() {
                *pattern.source_mut() = PatternSource::Bodies {
                    bodies: Vec::new(),
                    new_body: false,
                };
            }
        }
    }

    /// The body of a part that has one, which a step on bodies starts with until a pick chooses others.
    fn only_body(cx: &ViewCx<'_>) -> Vec<BodyId> {
        let model = Self::shown_model(cx);
        match model.as_ref().map(|model| model.bodies.as_slice()) {
            Some([only]) => vec![only.id.clone()],
            _ => Vec::new(),
        }
    }

    /// Switches what the drafted scale keeps in place, picking the vertex when it needs one.
    fn set_scale_center(&mut self, cx: &mut Cx<'_>, center: &ScaleCenter) {
        let mut vertex = false;
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Scale(s) = op {
                if std::mem::discriminant(&s.center) != std::mem::discriminant(center) {
                    s.center = center.clone();
                }
                vertex = s.center == ScaleCenter::Vertex(None);
            }
        });
        if vertex {
            self.activate_field(cx, PickField::Vertex);
        } else if self.active_field == Some(PickField::Vertex) {
            self.deactivate_field(cx);
        }
    }

    /// A move of the only body, until a pick chooses another.
    fn new_move(cx: &ViewCx<'_>) -> MoveBody {
        let body = Self::shown_model(cx).and_then(|model| match model.bodies.as_slice() {
            [only] => Some(only.clone()),
            _ => None,
        });
        MoveBody {
            pivot: body
                .as_ref()
                .and_then(|b| default_pivot(&b.shape))
                .unwrap_or_default(),
            body: body.map(|b| b.id),
            placement: Placement::default(),
            align: None,
        }
    }

    /// Switches the drafted revolve's extent, keeping its Angle.
    fn set_revolve_extent(&mut self, cx: &mut Cx<'_>, kind: RevolveExtentKind) {
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Revolve(r) = op {
                r.extent = match kind {
                    RevolveExtentKind::OneSide => RevolveExtent::OneSide,
                    RevolveExtentKind::Symmetric => RevolveExtent::Symmetric,
                    RevolveExtentKind::TwoSides => match r.extent {
                        two @ RevolveExtent::TwoSides { .. } => two,
                        _ => RevolveExtent::TwoSides {
                            second_angle: r.angle.signum()
                                * r.angle.abs().min(std::f64::consts::TAU - r.angle.abs()),
                        },
                    },
                };
            }
        });
        self.load_numbers();
    }

    /// Switches the drafted extrude's extent. `To face` waits for a face pick.
    fn set_extrude_extent(&mut self, cx: &mut Cx<'_>, kind: ExtentKind) {
        let Some(choice) = Self::tool(&cx.read()).extent(kind, &**cx.view) else {
            return;
        };
        let extrude = match choice {
            ExtentChoice::AwaitsEndFace(pending) => {
                if pending {
                    self.dialog.end_face_pending = true;
                }
                self.activate_field(cx, PickField::EndFace);
                return;
            }
            ExtentChoice::Set(extrude) => extrude,
        };
        self.dialog.end_face_pending = false;
        let left_end_face = self.active_field == Some(PickField::EndFace);
        self.edit_draft(cx, |op| *op = ModelingOperation::Extrude(extrude));
        if left_end_face {
            self.pick_after_end_face(cx);
        }
        self.load_numbers();
    }

    /// Runs the drafted extrude the other way, negating the expression its depth reads.
    fn flip_extrude(&mut self, cx: &mut Cx<'_>) {
        let read = cx.read();
        let (Some(step_id), Some((extrude, negated))) = (
            Self::draft(&read).map(|d| d.item.id),
            Self::tool(&read).flipped(self.landed_side(&read)),
        ) else {
            return;
        };
        self.dialog.flipped = Some(extrude.clone());
        self.dialog.side_picked = true;
        self.dialog.aimed = true;
        self.edit_draft(cx, |op| *op = ModelingOperation::Extrude(extrude));
        if negated.is_some() {
            Self::set_step_expression(cx, step_id, Input::Number(Number::Depth), negated);
        }
        self.load_numbers();
    }

    /// Runs the drafted Distance extrude the other way as part of the newest undo step, keeping
    /// what is typed into its fields.
    fn turn_extrude(cx: &mut Cx<'_>) {
        let Some((extrude, negated)) = Self::tool(&cx.read()).flipped(None) else {
            return;
        };
        let edits = Self::tool(&cx.read()).edits(&ModelingOperation::Extrude(extrude));
        let Some(step_id) = Self::draft(&cx.read()).map(|d| d.item.id) else {
            return;
        };
        let expression = negated.map(|expression| ModelingTransaction::SetExpression {
            step_id,
            input: Input::Number(Number::Depth),
            expression: Some(expression),
            settled: None,
        });
        Self::commit(cx, |data, cb| {
            for edit in edits.into_iter().chain(expression) {
                data.apply_session(SessionChange::EditDraft(edit), cb);
            }
        });
    }

    /// Changes Add to Subtract, or back, for a new Extrude whose mode the user has not picked, once
    /// its build says that it changes nothing as it is. Part of the newest undo step.
    pub(crate) fn turn_landed_mode(&mut self, cx: &mut Cx<'_>) {
        let Some(operation) = self.mode_turned(&cx.read()) else {
            return;
        };
        let before = Self::draft(&cx.read()).map(|d| d.item.operation.clone());
        if let Some(ModelingOperation::Extrude(before)) = before {
            self.dialog.mode_turned = Some(before);
        }
        let edits = Self::tool(&cx.read()).edits(&operation);
        Self::commit(cx, |data, cb| {
            for edit in edits {
                data.apply_session(SessionChange::EditDraft(edit), cb);
            }
        });
        if self.accept_on_land.is_some() {
            self.accept_on_land = Self::draft(&cx.read()).map(|d| d.item.operation.clone());
        }
    }

    /// Turns a new Subtract that runs away from the body around once its build says so.
    pub(crate) fn turn_landed_cut(&mut self, cx: &mut Cx<'_>) {
        if !self.cut_runs_away(&cx.read()) {
            return;
        }
        self.dialog.cut_turned = true;
        Self::turn_extrude(cx);
        if self.number_edit.is_none() {
            self.load_numbers();
        }
        if self.accept_on_land.is_some() {
            self.accept_on_land = Self::draft(&cx.read()).map(|d| d.item.operation.clone());
        }
    }

    /// Mirrors the selected step into the viewport preview tint: red for
    /// material-removing steps, green otherwise, none for sketches/datums.
    pub(crate) fn sync_preview(&self, cx: &ViewCx<'_>) {
        let draft = Self::draft(cx);
        let preview = self.selected_step.and_then(|id| {
            // An open draft previews only while the walk includes it.
            if let Some(draft) = draft.as_ref().filter(|d| d.item.id == id) {
                if !draft.preview {
                    return None;
                }
            }
            let step = Self::step(cx, id)?;
            let subtractive = match &step.operation {
                ModelingOperation::Hole(_) | ModelingOperation::Shell(_) => true,
                ModelingOperation::Thread(thread) => thread.kind == ThreadKind::Screw,
                ModelingOperation::Sketch(_) | ModelingOperation::Datum(_) => return None,
                operation => operation.mode() == Some(ExtrudeMode::Subtract),
            };
            Some((id, subtractive))
        });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.preview = preview);
    }
}

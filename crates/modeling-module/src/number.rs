//! Labelled numeric inputs of the steps, with their units.

use crate::gear_ring::RingTooth;
use crate::operation::pattern::MAX_COUNT;
use crate::operation::sketch::SketchConstraint;
use crate::operation::sketch_pattern::PatternValue;
use crate::operation::{
    chamfer::{ChamferChange, SecondSize},
    coil::{Coil, CoilSection, CoilSize},
    combine::{Combine, CombineMode},
    datum::DatumKind,
    extrude::ExtrudeExtent,
    fillet::Fillet,
    flange::{Flange, Relief},
    gear::{Gear, GearType},
    hole::{Drill, Hole, HoleKind, HoleTip},
    lid::Lid,
    loft::LoftEnd,
    move_body::MoveBody,
    move_face::MoveFaceKind,
    pattern::Pattern,
    revolve::{Revolve, RevolveExtent},
    sweep::{PartLength, RoundProfile, Sweep, SweepOrientation, SweepPart},
    thread_step::{ThreadKind, ThreadLength, ThreadStep},
    ModelingOperation, Operation,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The gaps every step with a Gap offers by name, in mm, for printed parts that press together,
/// slide and fall into place.
pub const TIGHT_GAP: f64 = 0.1;
pub const SLIDING_GAP: f64 = 0.2;
pub const LOOSE_GAP: f64 = 0.4;

/// How far a new lid's snap sticks out in mm. A first guess, to be set by the test print of
/// 0.4, 0.5 and 0.6 mm. A side has to give the size less the gap to let go.
pub const SNAP_SIZE: f64 = 0.5;

/// The most play a thread takes, in mm.
const MAX_PLAY: f64 = 1.0;

/// One numeric input of a step dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Number {
    Depth,
    Radius,
    Distance,
    Thickness,
    Diameter,
    Angle,
    Offset,
    Count,
    Spacing,
    X,
    Y,
    Z,
    RotateX,
    RotateY,
    RotateZ,
    /// A reference image's size across, or how wide a contour flange is.
    Width,
    /// A reference image's turn in its plane.
    Rotation,
    Opacity,
    /// A hole's depth to where its tip starts, above 0.
    HoleDepth,
    CounterboreDiameter,
    CounterboreDepth,
    CountersinkDiameter,
    CountersinkAngle,
    /// A hole's drill tip cone angle.
    TipAngle,
    /// A face hole center's distance to its first reference edge.
    FromEdge1,
    FromEdge2,
    /// A two sided revolve's turn against its Angle.
    SecondAngle,
    /// The taper angle of an extrude or a sweep.
    Taper,
    /// A sweep's twist angle.
    Twist,
    /// An Angle datum's turn from its base plane, or the turn of moved faces.
    DatumAngle,
    /// A coil's turns, fractions allowed.
    Revolutions,
    /// A coil's rise per turn.
    Pitch,
    /// A coil's rise from its first section to its last.
    Height,
    /// A coil section's diameter or side.
    SectionSize,
    /// How much of its path a sweep runs along.
    Share,
    /// A hexagon's width from one flat to the one across.
    AcrossFlats,
    /// How far a D reaches from its flat to the round side across.
    AcrossFlat,
    /// How far a hexagon or D is turned, or a gear about its center.
    Turn,
    /// How far faces move along an axis, against it below 0.
    Travel,
    /// The slope of a Draft's faces from the pull direction.
    DraftAngle,
    /// The radius of a fillet's further set of edges with this id.
    RadiusOf(Uuid),
    /// The radius at the far end of the edge of a fillet's first set.
    EndRadius,
    /// The radius at the far end of the edge of the fillet's further set with this id.
    EndRadiusOf(Uuid),
    /// The distance of a chamfer along the other face of its edges.
    SecondDistance,
    /// The angle of a chamfer to the face its distance lies on.
    ChamferAngle,
    /// How far a lid's lip reaches into the opening.
    LipHeight,
    /// How thick a lid's lip is.
    LipThickness,
    /// How far a lid's lip stays from the edge of the opening, or how far a Combine grows its tools
    /// before it cuts with them.
    Gap,
    /// How far a lid's snap sticks out of its lip.
    SnapSize,
    /// The inside radius of a sheet's bends.
    BendRadius,
    /// How long a flange is.
    Length,
    /// How far a flange turns out of its sheet.
    BendAngle,
    /// What a flange leaves free at the start of its edge.
    StartInset,
    EndInset,
    ReliefWidth,
    ReliefDepth,
    /// What two flanges or ripped walls leave open at their corner.
    CornerGap,
    /// How wide and deep the reliefs of a converted sheet are.
    Relief,
    /// How far a loft goes on from the faces beside its first section.
    StartWeight,
    /// How far a loft comes in along the faces beside its last section.
    EndWeight,
    /// How many times larger a scale makes its bodies.
    Factor,
    /// A hole's distance along the cylinder it sits on, from one of its ends.
    FromEnd,
    /// A hole's turn around the cylinder it sits on.
    Around,
    /// A gear's number of teeth.
    Teeth,
    /// The size of a gear's teeth.
    Module,
    /// How thick a ring or rack is behind its teeth.
    Back,
    /// The play between two gears, or how far a thread moves away from its partner on each side.
    Play,
    /// How far a thread runs from the end it starts at.
    ThreadLength,
    /// How many rows a linear pattern makes along its second direction.
    SecondCount,
    /// How far apart the rows of a linear pattern are.
    SecondSpacing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Millimeter,
    Degree,
    /// A plain number of instances.
    Count,
    /// A plain share from 0 to 100.
    Percent,
    /// Turns about an axis, fractions allowed.
    Turns,
    /// How many times as large.
    Factor,
}

texts::area!(pub(crate) words, "fields");

/// The longest length a field takes, 1 km in mm, either way from 0.
pub const LENGTH_LIMIT: f64 = 1e6;

impl Unit {
    /// Why no field of this unit takes a typed `value`, `None` when its size is fine. Saved values
    /// past the limit still build.
    #[must_use]
    pub fn size_refusal(self, value: f64) -> Option<&'static str> {
        let fits = self != Self::Millimeter || value.abs() <= LENGTH_LIMIT;
        (!fits).then(words::fields_too_long)
    }
}

impl Number {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Depth | Self::HoleDepth => words::fields_depth(),
            Self::Radius | Self::RadiusOf(_) => words::fields_radius(),
            Self::EndRadius | Self::EndRadiusOf(_) => words::fields_end_radius(),
            Self::Distance | Self::Travel => words::fields_distance(),
            Self::SecondDistance => words::fields_distance_2(),
            Self::Thickness => words::fields_thickness(),
            Self::Diameter => words::fields_diameter(),
            Self::Angle
            | Self::DatumAngle
            | Self::Turn
            | Self::DraftAngle
            | Self::ChamferAngle
            | Self::BendAngle => words::fields_angle(),
            Self::Offset => words::fields_offset(),
            Self::Count => words::fields_count(),
            Self::Spacing => words::fields_spacing(),
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::RotateX => words::fields_rotate_x(),
            Self::RotateY => words::fields_rotate_y(),
            Self::RotateZ => words::fields_rotate_z(),
            Self::Width => words::fields_width(),
            Self::Rotation => words::fields_rotation(),
            Self::Opacity => words::fields_opacity(),
            Self::CounterboreDiameter => words::fields_counterbore_diameter(),
            Self::CounterboreDepth => words::fields_counterbore_depth(),
            Self::CountersinkDiameter => words::fields_countersink_diameter(),
            Self::CountersinkAngle => words::fields_countersink_angle(),
            Self::TipAngle => words::fields_tip_angle(),
            Self::FromEdge1 => words::fields_from_edge_1(),
            Self::FromEdge2 => words::fields_from_edge_2(),
            Self::SecondAngle => words::fields_second_angle(),
            Self::Taper => words::fields_taper_angle(),
            Self::Twist => words::fields_twist_angle(),
            Self::Revolutions => words::fields_revolutions(),
            Self::Pitch => words::fields_pitch(),
            Self::Height => words::fields_height(),
            Self::SectionSize => words::fields_section_size(),
            Self::LipHeight => words::fields_lip_height(),
            Self::LipThickness => words::fields_lip_thickness(),
            Self::Gap => words::fields_gap(),
            Self::SnapSize => words::fields_snap_size(),
            Self::BendRadius => words::fields_inside_radius(),
            Self::Length | Self::ThreadLength => words::fields_length(),
            Self::StartInset => words::fields_start_inset(),
            Self::EndInset => words::fields_end_inset(),
            Self::ReliefWidth => words::fields_relief_width(),
            Self::ReliefDepth => words::fields_relief_depth(),
            Self::CornerGap => words::fields_corner_gap(),
            Self::Relief => words::fields_relief(),
            Self::StartWeight => words::fields_start_weight(),
            Self::EndWeight => words::fields_end_weight(),
            Self::Share => words::fields_percent(),
            Self::Factor => words::fields_scale_factor(),
            Self::AcrossFlats => words::fields_across_flats(),
            Self::AcrossFlat => words::fields_across_flat(),
            Self::FromEnd => words::fields_from_end(),
            Self::Around => words::fields_angle_around(),
            Self::Teeth => words::fields_teeth(),
            Self::Module => words::fields_module(),
            Self::Back => words::fields_back(),
            Self::Play => words::fields_play(),
            Self::SecondCount => words::fields_count_2(),
            Self::SecondSpacing => words::fields_spacing_2(),
        }
    }

    /// The label in a message about `operation`, telling the radii of a fillet's sets apart.
    #[must_use]
    pub fn label_in(self, operation: &ModelingOperation) -> &'static str {
        let ModelingOperation::Fillet(fillet) = operation else {
            return self.field_label(operation);
        };
        let place = match self {
            Self::Radius | Self::EndRadius if !fillet.more_sets.is_empty() => Some(0),
            Self::RadiusOf(id) | Self::EndRadiusOf(id) => fillet
                .more_sets
                .iter()
                .position(|s| s.id == id)
                .map(|further| further + 1),
            _ => None,
        };
        let Some(set) = place.map(|place| place + 1) else {
            return self.field_label(operation);
        };
        crate::transfer::keep(if matches!(self, Self::EndRadius | Self::EndRadiusOf(_)) {
            words::fields_set_end_radius(set)
        } else if self.is_start_of(fillet) {
            words::fields_set_start_radius(set)
        } else {
            words::fields_set_radius(set)
        })
    }

    /// The label of the field in the dialog of `operation`, telling the two radii of a fillet that changes along its edge apart.
    #[must_use]
    pub fn field_label(self, operation: &ModelingOperation) -> &'static str {
        match operation {
            ModelingOperation::Gear(_) if self == Self::Turn => words::fields_turn(),
            ModelingOperation::Fillet(fillet) if self.is_start_of(fillet) => {
                words::fields_start_radius()
            }
            _ => self.label(),
        }
    }

    /// Whether this is the first of the two radii of a set of `fillet` that changes along its edges.
    fn is_start_of(self, fillet: &Fillet) -> bool {
        match self {
            Self::Radius => fillet.end.is_some(),
            Self::RadiusOf(id) => fillet.end_of(Some(id)).is_some(),
            _ => false,
        }
    }

    /// The numbers of a fillet's further set with id `set`, or of its first without one: the radius, then the end radius.
    #[must_use]
    pub fn of_set(fillet: &Fillet, set: Option<Uuid>) -> Vec<Self> {
        let (radius, end) = set.map_or((Self::Radius, Self::EndRadius), |id| {
            (Self::RadiusOf(id), Self::EndRadiusOf(id))
        });
        let mut numbers = vec![radius];
        numbers.extend(fillet.end_of(set).map(|_| end));
        numbers
    }

    /// The set of a fillet whose radius this is: `Some(None)` for the first, `None` for any other number.
    #[must_use]
    pub const fn fillet_set(self) -> Option<Option<Uuid>> {
        match self {
            Self::Radius | Self::EndRadius => Some(None),
            Self::RadiusOf(id) | Self::EndRadiusOf(id) => Some(Some(id)),
            _ => None,
        }
    }

    /// Whether the number has a handle no other number of its step stands in for: the radii of a fillet and the sizes of a chamfer.
    #[must_use]
    pub const fn has_own_handle(self) -> bool {
        self.fillet_set().is_some()
            || matches!(
                self,
                Self::Distance | Self::SecondDistance | Self::ChamferAngle
            )
    }

    /// The label in the value box beside the number's handle, shorter where the box has no room.
    #[must_use]
    pub fn box_label(self) -> &'static str {
        match self {
            Self::CounterboreDiameter => words::fields_box_bore(),
            Self::CounterboreDepth => words::fields_box_bore_depth(),
            Self::CountersinkDiameter => words::fields_box_sink(),
            Self::Around => words::fields_angle(),
            _ => self.label(),
        }
    }

    #[must_use]
    pub const fn unit(self) -> Unit {
        match self {
            Self::Angle
            | Self::SecondAngle
            | Self::RotateX
            | Self::RotateY
            | Self::RotateZ
            | Self::Rotation
            | Self::CountersinkAngle
            | Self::TipAngle
            | Self::Taper
            | Self::Twist
            | Self::DatumAngle
            | Self::Turn
            | Self::DraftAngle
            | Self::ChamferAngle
            | Self::BendAngle
            | Self::Around => Unit::Degree,
            Self::Count | Self::SecondCount | Self::Teeth => Unit::Count,
            Self::Revolutions => Unit::Turns,
            Self::Opacity | Self::Share => Unit::Percent,
            Self::StartWeight | Self::EndWeight | Self::Factor => Unit::Factor,
            Self::Spacing
            | Self::SecondSpacing
            | Self::Depth
            | Self::Radius
            | Self::RadiusOf(_)
            | Self::EndRadius
            | Self::EndRadiusOf(_)
            | Self::Distance
            | Self::SecondDistance
            | Self::Thickness
            | Self::Diameter
            | Self::Offset
            | Self::X
            | Self::Y
            | Self::Z
            | Self::Width
            | Self::Back
            | Self::HoleDepth
            | Self::CounterboreDiameter
            | Self::CounterboreDepth
            | Self::CountersinkDiameter
            | Self::FromEdge1
            | Self::FromEdge2
            | Self::Pitch
            | Self::Height
            | Self::SectionSize
            | Self::LipHeight
            | Self::LipThickness
            | Self::Gap
            | Self::SnapSize
            | Self::BendRadius
            | Self::Length
            | Self::StartInset
            | Self::EndInset
            | Self::ReliefWidth
            | Self::ReliefDepth
            | Self::CornerGap
            | Self::Relief
            | Self::AcrossFlats
            | Self::AcrossFlat
            | Self::FromEnd
            | Self::Module
            | Self::ThreadLength
            | Self::Play
            | Self::Travel => Unit::Millimeter,
        }
    }

    /// The input a previewed step's own drag handle sets: a gear's Width, since its Teeth are counted, else the first.
    #[must_use]
    pub fn main_handle(operation: &ModelingOperation) -> Option<Self> {
        match operation {
            ModelingOperation::Gear(_) => Some(Self::Width),
            _ => Self::of(operation).first().copied(),
        }
    }

    /// The inputs a step dialog shows, in order.
    #[must_use]
    pub fn of(operation: &ModelingOperation) -> Vec<Self> {
        let ModelingOperation::Fillet(fillet) = operation else {
            return Self::fixed(operation).to_vec();
        };
        std::iter::once(None)
            .chain(fillet.more_sets.iter().map(|s| Some(s.id)))
            .flat_map(|set| Self::of_set(fillet, set))
            .collect()
    }

    /// The inputs every operation of this kind and extent has.
    #[allow(clippy::too_many_lines, reason = "one arm per kind of step")]
    fn fixed(operation: &ModelingOperation) -> &'static [Self] {
        match operation {
            ModelingOperation::Extrude(e) => match e.extent {
                ExtrudeExtent::Blind { .. } => &[Self::Depth, Self::Taper],
                ExtrudeExtent::Symmetric { .. } => &[Self::Depth],
                _ => &[],
            },
            ModelingOperation::Chamfer(c) => match c.uneven.as_ref().map(|u| u.size) {
                None => &[Self::Distance],
                Some(SecondSize::Distance(_)) => &[Self::Distance, Self::SecondDistance],
                Some(SecondSize::Angle(_)) => &[Self::Distance, Self::ChamferAngle],
            },
            ModelingOperation::Shell(_)
            | ModelingOperation::Rib(_)
            | ModelingOperation::Thicken(_) => &[Self::Thickness],
            ModelingOperation::Lid(Lid { snap: true, .. }) => &[
                Self::Thickness,
                Self::LipHeight,
                Self::LipThickness,
                Self::Gap,
                Self::SnapSize,
            ],
            ModelingOperation::Lid(_) => &[
                Self::Thickness,
                Self::LipHeight,
                Self::LipThickness,
                Self::Gap,
            ],
            ModelingOperation::Hole(h) => Self::of_hole(h),
            ModelingOperation::Revolve(Revolve {
                extent: RevolveExtent::TwoSides { .. },
                ..
            }) => &[Self::Angle, Self::SecondAngle],
            ModelingOperation::Revolve(_) => &[Self::Angle],
            ModelingOperation::Sweep(s) => Self::of_sweep(s),
            ModelingOperation::Loft(l) if l.has_ends() => match (l.start, l.end) {
                (LoftEnd::Free, LoftEnd::Free) => &[],
                (LoftEnd::Tangent { .. }, LoftEnd::Free) => &[Self::StartWeight],
                (LoftEnd::Free, LoftEnd::Tangent { .. }) => &[Self::EndWeight],
                (LoftEnd::Tangent { .. }, LoftEnd::Tangent { .. }) => {
                    &[Self::StartWeight, Self::EndWeight]
                }
            },
            ModelingOperation::Datum(d) => match d.kind {
                DatumKind::Offset => &[Self::Offset],
                DatumKind::Angle { .. } | DatumKind::Tangent { .. } => &[Self::DatumAngle],
                DatumKind::Midway { .. }
                | DatumKind::Points { .. }
                | DatumKind::LineAndPoint { .. }
                | DatumKind::Axis(_)
                | DatumKind::Point(_) => &[],
            },
            ModelingOperation::MoveFace(m) => match m.kind {
                MoveFaceKind::Along => &[Self::Travel],
                MoveFaceKind::Turn => &[Self::DatumAngle],
            },
            ModelingOperation::Pattern(Pattern::Linear { second: None, .. }) => {
                &[Self::Count, Self::Spacing]
            }
            ModelingOperation::Pattern(Pattern::Linear { .. }) => &[
                Self::Count,
                Self::Spacing,
                Self::SecondCount,
                Self::SecondSpacing,
            ],
            ModelingOperation::Pattern(Pattern::Circular { .. }) => &[Self::Count, Self::Angle],
            ModelingOperation::OffsetFace(_)
            | ModelingOperation::Move(MoveBody { align: Some(_), .. }) => &[Self::Offset],
            ModelingOperation::Move(_) => &[
                Self::X,
                Self::Y,
                Self::Z,
                Self::RotateX,
                Self::RotateY,
                Self::RotateZ,
            ],
            ModelingOperation::ReferenceImage(_) => {
                &[Self::X, Self::Y, Self::Rotation, Self::Width, Self::Opacity]
            }
            ModelingOperation::Combine(Combine {
                mode: CombineMode::Cut,
                ..
            }) => &[Self::Gap],
            ModelingOperation::Coil(Coil {
                section: CoilSection::Sketch,
                size: CoilSize::Pitch { .. },
                ..
            }) => &[Self::Revolutions, Self::Pitch],
            ModelingOperation::Coil(Coil {
                section: CoilSection::Sketch,
                ..
            }) => &[Self::Revolutions, Self::Height],
            ModelingOperation::Coil(Coil {
                size: CoilSize::Pitch { .. },
                ..
            }) => &[
                Self::Diameter,
                Self::Revolutions,
                Self::Pitch,
                Self::SectionSize,
            ],
            ModelingOperation::Coil(_) => &[
                Self::Diameter,
                Self::Revolutions,
                Self::Height,
                Self::SectionSize,
            ],
            ModelingOperation::Scale(_) => &[Self::Factor],
            ModelingOperation::Gear(Gear {
                kind: GearType::Outside,
                ..
            }) => &[
                Self::Teeth,
                Self::Module,
                Self::Width,
                Self::Play,
                Self::Turn,
            ],
            ModelingOperation::Gear(_) => &[
                Self::Teeth,
                Self::Module,
                Self::Width,
                Self::Back,
                Self::Play,
                Self::Turn,
            ],
            ModelingOperation::Draft(_) => &[Self::DraftAngle],
            ModelingOperation::ContourFlange(_) => {
                &[Self::Width, Self::Thickness, Self::BendRadius]
            }
            ModelingOperation::Flange(f) => Self::of_flange(f),
            ModelingOperation::ConvertToSheet(_) => {
                &[Self::BendRadius, Self::CornerGap, Self::Relief]
            }
            ModelingOperation::Thread(t) => Self::of_thread(t),
            // Those of a Fillet depend on its sets, see `of`.
            ModelingOperation::Fillet(_)
            | ModelingOperation::Sketch(_)
            | ModelingOperation::Loft(_)
            | ModelingOperation::Import(_)
            | ModelingOperation::Pattern(Pattern::Mirror { .. })
            | ModelingOperation::Combine(_)
            | ModelingOperation::Split(_)
            | ModelingOperation::DeleteFace(_) => &[],
        }
    }

    /// The value this input shows for the operation.
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn get(self, operation: &ModelingOperation) -> Option<f64> {
        match (self, operation) {
            (Self::Depth, ModelingOperation::Extrude(e)) => match e.extent {
                ExtrudeExtent::Blind { depth } | ExtrudeExtent::Symmetric { depth } => Some(depth),
                _ => None,
            },
            (Self::Radius, ModelingOperation::Fillet(f)) => Some(f.radius),
            (Self::RadiusOf(id), ModelingOperation::Fillet(f)) => f.set(id).map(|s| s.radius),
            (Self::EndRadius, ModelingOperation::Fillet(f)) => f.end_of(None).map(|e| e.radius),
            (Self::EndRadiusOf(id), ModelingOperation::Fillet(f)) => {
                f.end_of(Some(id)).map(|e| e.radius)
            }
            (Self::Distance, ModelingOperation::Chamfer(c)) => Some(c.distance),
            (Self::SecondDistance, ModelingOperation::Chamfer(c)) => c.second_distance(),
            (Self::ChamferAngle, ModelingOperation::Chamfer(c)) => c.angle().map(f64::to_degrees),
            (Self::Thickness, ModelingOperation::Shell(s)) => Some(s.thickness.abs()),
            (Self::Thickness, ModelingOperation::Rib(r)) => Some(r.thickness),
            (Self::Thickness, ModelingOperation::Thicken(t)) => Some(t.thickness.abs()),
            (_, ModelingOperation::Hole(h)) => self.get_hole(h),
            (Self::Angle, ModelingOperation::Revolve(r)) => Some(r.angle.to_degrees()),
            (
                Self::SecondAngle,
                ModelingOperation::Revolve(Revolve {
                    extent: RevolveExtent::TwoSides { second_angle },
                    ..
                }),
            ) => Some(second_angle.to_degrees()),
            (Self::Taper, ModelingOperation::Extrude(e)) => Some(e.taper.to_degrees()),
            (Self::Taper, ModelingOperation::Sweep(s)) => Some(s.taper.to_degrees()),
            (Self::Twist, ModelingOperation::Sweep(s)) => Some(s.twist.to_degrees()),
            (
                Self::Diameter,
                ModelingOperation::Sweep(Sweep {
                    round: Some(round), ..
                }),
            ) => Some(round.diameter),
            (
                Self::Thickness,
                ModelingOperation::Sweep(Sweep {
                    round: Some(round), ..
                }),
            ) => round.wall,
            (Self::StartWeight, ModelingOperation::Loft(l)) => l.start.weight(),
            (Self::EndWeight, ModelingOperation::Loft(l)) => l.end.weight(),
            (
                Self::Distance | Self::Share,
                ModelingOperation::Sweep(Sweep {
                    part: Some(SweepPart { length, .. }),
                    ..
                }),
            ) => self.of_part(*length),
            (Self::Offset, ModelingOperation::Datum(d)) => match d.kind {
                DatumKind::Offset => Some(d.offset),
                _ => None,
            },
            (Self::Offset, ModelingOperation::OffsetFace(o)) => Some(o.offset),
            (Self::Travel, ModelingOperation::MoveFace(m)) => Some(m.distance),
            (Self::DatumAngle, ModelingOperation::MoveFace(m)) => Some(m.angle.to_degrees()),
            (Self::DatumAngle, ModelingOperation::Datum(d)) => match d.kind {
                DatumKind::Angle { angle, .. } | DatumKind::Tangent { angle, .. } => {
                    Some(angle.to_degrees())
                }
                _ => None,
            },
            (
                Self::Count,
                ModelingOperation::Pattern(
                    Pattern::Linear { count, .. } | Pattern::Circular { count, .. },
                ),
            ) => Some(f64::from(*count)),
            (Self::Spacing, ModelingOperation::Pattern(Pattern::Linear { spacing, .. })) => {
                Some(*spacing)
            }
            (Self::SecondCount, ModelingOperation::Pattern(pattern)) => {
                pattern.second().map(|second| f64::from(second.count))
            }
            (Self::SecondSpacing, ModelingOperation::Pattern(pattern)) => {
                pattern.second().map(|second| second.spacing)
            }
            (Self::Angle, ModelingOperation::Pattern(Pattern::Circular { angle, .. })) => {
                Some(angle.to_degrees())
            }
            (Self::X, ModelingOperation::ReferenceImage(i)) => Some(i.center[0]),
            (Self::Y, ModelingOperation::ReferenceImage(i)) => Some(i.center[1]),
            (Self::Rotation, ModelingOperation::ReferenceImage(i)) => Some(i.rotation_deg),
            (Self::Width, ModelingOperation::ReferenceImage(i)) => Some(i.width),
            (Self::Opacity, ModelingOperation::ReferenceImage(i)) => Some(i.opacity),
            (Self::Diameter, ModelingOperation::Coil(c)) => Some(c.diameter),
            (Self::Revolutions, ModelingOperation::Coil(c)) => Some(c.revolutions),
            (Self::SectionSize, ModelingOperation::Coil(c)) => Some(c.section_size),
            (Self::Thickness, ModelingOperation::Lid(l)) => Some(l.thickness),
            (Self::LipHeight, ModelingOperation::Lid(l)) => Some(l.lip_height),
            (Self::LipThickness, ModelingOperation::Lid(l)) => Some(l.lip_thickness),
            (Self::Gap, ModelingOperation::Lid(l)) => Some(l.gap),
            (Self::SnapSize, ModelingOperation::Lid(l)) => Some(l.snap_size),
            (Self::Width, ModelingOperation::ContourFlange(f)) => Some(f.width),
            (Self::Thickness, ModelingOperation::ContourFlange(f)) => Some(f.thickness),
            (Self::BendRadius, ModelingOperation::ContourFlange(f)) => Some(f.bend_radius),
            (_, ModelingOperation::Flange(f)) => self.get_flange(f),
            (Self::BendRadius, ModelingOperation::ConvertToSheet(c)) => Some(c.bend_radius),
            (Self::CornerGap, ModelingOperation::ConvertToSheet(c)) => Some(c.gap),
            (Self::Relief, ModelingOperation::ConvertToSheet(c)) => Some(c.relief),
            (Self::Gap, ModelingOperation::Combine(c)) => Some(c.gap),
            (Self::Pitch, ModelingOperation::Coil(c)) => match c.size {
                CoilSize::Pitch { pitch } => Some(pitch),
                CoilSize::Height { .. } => None,
            },
            (Self::DraftAngle, ModelingOperation::Draft(d)) => Some(d.angle.to_degrees()),
            (Self::Height, ModelingOperation::Coil(c)) => match c.size {
                CoilSize::Height { height } => Some(height),
                CoilSize::Pitch { .. } => None,
            },
            (Self::Factor, ModelingOperation::Scale(s)) => Some(s.factor),
            (Self::Teeth, ModelingOperation::Gear(g)) => Some(f64::from(g.teeth)),
            (Self::Module, ModelingOperation::Gear(g)) => Some(g.module),
            (Self::Width, ModelingOperation::Gear(g)) => Some(g.width),
            (Self::Back, ModelingOperation::Gear(g)) => Some(g.back),
            (Self::Play, ModelingOperation::Gear(g)) => Some(g.play),
            (Self::Turn, ModelingOperation::Gear(g)) => Some(g.turn.to_degrees()),
            (Self::Diameter, ModelingOperation::Thread(t)) => Some(t.diameter),
            (Self::Pitch, ModelingOperation::Thread(t)) => Some(t.pitch),
            (Self::Play, ModelingOperation::Thread(t)) => Some(t.play),
            (Self::ThreadLength, ModelingOperation::Thread(t)) => match t.length {
                ThreadLength::Distance { length } => Some(length),
                ThreadLength::WholeFace => None,
            },
            (
                Self::Offset,
                ModelingOperation::Move(MoveBody {
                    align: Some(align), ..
                }),
            ) => Some(align.offset),
            (_, ModelingOperation::Move(MoveBody { placement, .. })) => {
                match self.placement_index() {
                    Some(i) if i < 3 => Some(placement.translation[i]),
                    Some(i) => Some(placement.rotation_deg[i - 3]),
                    None => None,
                }
            }
            _ => None,
        }
    }

    /// Writes a parsed value into the operation.
    #[allow(clippy::too_many_lines)]
    pub fn set(self, operation: &mut ModelingOperation, value: f64) {
        match (self, operation) {
            (Self::Depth, ModelingOperation::Extrude(e)) => match &mut e.extent {
                ExtrudeExtent::Blind { depth } | ExtrudeExtent::Symmetric { depth } => {
                    *depth = value;
                }
                _ => {}
            },
            (Self::Radius, ModelingOperation::Fillet(f)) => f.radius = value,
            (Self::RadiusOf(id), ModelingOperation::Fillet(f)) => {
                if let Some(set) = f.more_sets.iter_mut().find(|s| s.id == id) {
                    set.radius = value;
                }
            }
            (Self::EndRadius | Self::EndRadiusOf(_), ModelingOperation::Fillet(f)) => {
                if let Some(end) = f
                    .end_mut(self.fillet_set().flatten())
                    .and_then(Option::as_mut)
                {
                    end.radius = value;
                }
            }
            (Self::Distance, ModelingOperation::Chamfer(c)) => c.distance = value,
            (Self::SecondDistance, ModelingOperation::Chamfer(c)) => {
                c.apply_change(ChamferChange::SetSecondSize(SecondSize::Distance(value)));
            }
            (Self::ChamferAngle, ModelingOperation::Chamfer(c)) => {
                c.apply_change(ChamferChange::SetSecondSize(SecondSize::Angle(
                    value.to_radians(),
                )));
            }
            // The field shows the wall size, the sign keeps the direction.
            (Self::Thickness, ModelingOperation::Rib(r)) => r.thickness = value,
            (Self::Thickness, ModelingOperation::Shell(s)) => {
                s.thickness = value.copysign(s.thickness);
            }
            (Self::Thickness, ModelingOperation::Thicken(t)) => {
                t.thickness = value.copysign(t.thickness);
            }
            (_, ModelingOperation::Hole(h)) => self.set_hole(h, value),
            (Self::Angle, ModelingOperation::Revolve(r)) => r.angle = value.to_radians(),
            (
                Self::SecondAngle,
                ModelingOperation::Revolve(Revolve {
                    extent: RevolveExtent::TwoSides { second_angle },
                    ..
                }),
            ) => *second_angle = value.to_radians(),
            (Self::Taper, ModelingOperation::Extrude(e)) => e.taper = value.to_radians(),
            (Self::Taper, ModelingOperation::Sweep(s)) => s.taper = value.to_radians(),
            (Self::Twist, ModelingOperation::Sweep(s)) => s.twist = value.to_radians(),
            (
                Self::Diameter,
                ModelingOperation::Sweep(Sweep {
                    round: Some(round), ..
                }),
            ) => round.diameter = value,
            (
                Self::Thickness,
                ModelingOperation::Sweep(Sweep {
                    round:
                        Some(RoundProfile {
                            wall: Some(wall), ..
                        }),
                    ..
                }),
            ) => *wall = value,
            (Self::StartWeight, ModelingOperation::Loft(l)) => {
                l.start = LoftEnd::Tangent { weight: value };
            }
            (Self::EndWeight, ModelingOperation::Loft(l)) => {
                l.end = LoftEnd::Tangent { weight: value };
            }
            (
                Self::Distance | Self::Share,
                ModelingOperation::Sweep(Sweep {
                    part: Some(SweepPart { length, .. }),
                    ..
                }),
            ) => self.set_part(length, value),
            (Self::Offset, ModelingOperation::Datum(d)) => d.offset = value,
            (Self::Offset, ModelingOperation::OffsetFace(o)) => o.offset = value,
            (Self::Travel, ModelingOperation::MoveFace(m)) => m.distance = value,
            (Self::DatumAngle, ModelingOperation::MoveFace(m)) => m.angle = value.to_radians(),
            (Self::DatumAngle, ModelingOperation::Datum(d)) => {
                if let DatumKind::Angle { angle, .. } | DatumKind::Tangent { angle, .. } =
                    &mut d.kind
                {
                    *angle = value.to_radians();
                }
            }
            // Parsing only accepts whole counts from 2 up.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            (
                Self::Count,
                ModelingOperation::Pattern(
                    Pattern::Linear { count, .. } | Pattern::Circular { count, .. },
                ),
            ) => *count = value as u32,
            (Self::Spacing, ModelingOperation::Pattern(Pattern::Linear { spacing, .. })) => {
                *spacing = value;
            }
            // Parsing only accepts whole counts from 2 up.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            (Self::SecondCount, ModelingOperation::Pattern(pattern)) => {
                if let Some(second) = pattern.second_mut() {
                    second.count = value as u32;
                }
            }
            (Self::SecondSpacing, ModelingOperation::Pattern(pattern)) => {
                if let Some(second) = pattern.second_mut() {
                    second.spacing = value;
                }
            }
            (Self::Angle, ModelingOperation::Pattern(Pattern::Circular { angle, .. })) => {
                *angle = value.to_radians();
            }
            (Self::X, ModelingOperation::ReferenceImage(i)) => i.center[0] = value,
            (Self::Y, ModelingOperation::ReferenceImage(i)) => i.center[1] = value,
            (Self::Rotation, ModelingOperation::ReferenceImage(i)) => i.rotation_deg = value,
            (Self::Width, ModelingOperation::ReferenceImage(i)) => i.width = value,
            (Self::Opacity, ModelingOperation::ReferenceImage(i)) => i.opacity = value,
            (Self::Diameter, ModelingOperation::Coil(c)) => c.diameter = value,
            (Self::Revolutions, ModelingOperation::Coil(c)) => c.revolutions = value,
            (Self::SectionSize, ModelingOperation::Coil(c)) => c.section_size = value,
            (Self::Thickness, ModelingOperation::Lid(l)) => l.thickness = value,
            (Self::LipHeight, ModelingOperation::Lid(l)) => l.lip_height = value,
            (Self::LipThickness, ModelingOperation::Lid(l)) => l.lip_thickness = value,
            (Self::Gap, ModelingOperation::Lid(l)) => l.gap = value,
            (Self::SnapSize, ModelingOperation::Lid(l)) => l.snap_size = value,
            (Self::Width, ModelingOperation::ContourFlange(f)) => f.width = value,
            (Self::Thickness, ModelingOperation::ContourFlange(f)) => f.thickness = value,
            (Self::BendRadius, ModelingOperation::ContourFlange(f)) => f.bend_radius = value,
            (_, ModelingOperation::Flange(f)) => self.set_flange(f, value),
            (Self::BendRadius, ModelingOperation::ConvertToSheet(c)) => c.bend_radius = value,
            (Self::CornerGap, ModelingOperation::ConvertToSheet(c)) => c.gap = value,
            (Self::Relief, ModelingOperation::ConvertToSheet(c)) => c.relief = value,
            (Self::Gap, ModelingOperation::Combine(c)) => c.gap = value,
            (Self::Pitch, ModelingOperation::Coil(c)) => {
                if let CoilSize::Pitch { pitch } = &mut c.size {
                    *pitch = value;
                }
            }
            (Self::DraftAngle, ModelingOperation::Draft(d)) => d.angle = value.to_radians(),
            (Self::Height, ModelingOperation::Coil(c)) => {
                if let CoilSize::Height { height } = &mut c.size {
                    *height = value;
                }
            }
            (Self::Factor, ModelingOperation::Scale(s)) => s.factor = value,
            // Parsing only accepts whole numbers of teeth from 8 to 200.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            (Self::Teeth, ModelingOperation::Gear(g)) => g.teeth = value as u32,
            (Self::Module, ModelingOperation::Gear(g)) => g.module = value,
            (Self::Width, ModelingOperation::Gear(g)) => g.width = value,
            (Self::Back, ModelingOperation::Gear(g)) => g.back = value,
            (Self::Play, ModelingOperation::Gear(g)) => g.play = value,
            (Self::Turn, ModelingOperation::Gear(g)) => g.turn = value.to_radians(),
            (Self::Diameter, ModelingOperation::Thread(t)) => t.diameter = value,
            (Self::Pitch, ModelingOperation::Thread(t)) => t.pitch = value,
            (Self::Play, ModelingOperation::Thread(t)) => t.play = value,
            (Self::ThreadLength, ModelingOperation::Thread(t)) => {
                if let ThreadLength::Distance { length } = &mut t.length {
                    *length = value;
                }
            }
            (
                Self::Offset,
                ModelingOperation::Move(MoveBody {
                    align: Some(align), ..
                }),
            ) => align.offset = value,
            (_, ModelingOperation::Move(MoveBody { placement, .. })) => {
                match self.placement_index() {
                    Some(i) if i < 3 => placement.translation[i] = value,
                    Some(i) => placement.rotation_deg[i - 3] = value,
                    None => {}
                }
            }
            _ => {}
        }
    }

    /// The numbers of a flange: its reliefs only where it leaves some of an edge free, the gap only between two edges.
    const fn of_flange(flange: &Flange) -> &'static [Self] {
        let has_reliefs = flange.is_set_in() && !matches!(flange.relief, Relief::None);
        macro_rules! with_reliefs {
            ($($n:expr),*) => {
                match (has_reliefs, flange.edges.len()) {
                    (false, 0 | 1) => &[$($n),*],
                    (false, _) => &[$($n,)* Self::CornerGap],
                    (true, 0 | 1) => &[$($n,)* Self::ReliefWidth, Self::ReliefDepth],
                    (true, _) => &[$($n,)* Self::ReliefWidth, Self::ReliefDepth, Self::CornerGap],
                }
            };
        }
        with_reliefs!(
            Self::Length,
            Self::BendAngle,
            Self::BendRadius,
            Self::StartInset,
            Self::EndInset
        )
    }

    const fn get_flange(self, flange: &Flange) -> Option<f64> {
        Some(match self {
            Self::Length => flange.length,
            Self::BendAngle => flange.angle.to_degrees(),
            Self::BendRadius => flange.bend_radius,
            Self::StartInset => flange.inset[0],
            Self::EndInset => flange.inset[1],
            Self::ReliefWidth => flange.relief_width,
            Self::ReliefDepth => flange.relief_depth,
            Self::CornerGap => flange.gap,
            _ => return None,
        })
    }

    const fn set_flange(self, flange: &mut Flange, value: f64) {
        match self {
            Self::Length => flange.length = value,
            Self::BendAngle => flange.angle = value.to_radians(),
            Self::BendRadius => flange.bend_radius = value,
            Self::StartInset => flange.inset[0] = value,
            Self::EndInset => flange.inset[1] = value,
            Self::ReliefWidth => flange.relief_width = value,
            Self::ReliefDepth => flange.relief_depth = value,
            Self::CornerGap => flange.gap = value,
            _ => {}
        }
    }

    const fn of_part(self, length: PartLength) -> Option<f64> {
        match (self, length) {
            (Self::Distance, PartLength::Distance(value))
            | (Self::Share, PartLength::Share(value)) => Some(value),
            _ => None,
        }
    }

    const fn set_part(self, length: &mut PartLength, value: f64) {
        match (self, length) {
            (Self::Distance, PartLength::Distance(part))
            | (Self::Share, PartLength::Share(part)) => *part = value,
            _ => {}
        }
    }

    const fn of_sweep(sweep: &Sweep) -> &'static [Self] {
        macro_rules! with_part {
            ([$($before:expr),*], [$($after:expr),*]) => {
                match sweep.part {
                    None => &[$($before,)* $($after),*],
                    Some(SweepPart {
                        length: PartLength::Distance(_),
                        ..
                    }) => &[$($before,)* Self::Distance, $($after),*],
                    Some(SweepPart {
                        length: PartLength::Share(_),
                        ..
                    }) => &[$($before,)* Self::Share, $($after),*],
                }
            };
        }
        match (&sweep.round, &sweep.guide, sweep.orientation) {
            (Some(RoundProfile { wall: Some(_), .. }), ..) => {
                with_part!([Self::Diameter, Self::Thickness], [])
            }
            (Some(_), ..) => with_part!([Self::Diameter], []),
            (None, Some(_), _) => with_part!([], []),
            (None, None, SweepOrientation::Perpendicular) => {
                with_part!([], [Self::Taper, Self::Twist])
            }
            (None, None, SweepOrientation::Parallel) => with_part!([], [Self::Taper]),
        }
    }

    /// The diameter and the pitch come from the size, so only a thread without one types them. A jar lid has no diameter.
    const fn of_thread(thread: &ThreadStep) -> &'static [Self] {
        if matches!(thread.kind, ThreadKind::JarLid) {
            return match thread.length {
                ThreadLength::Distance { .. } => &[Self::Pitch, Self::ThreadLength, Self::Play],
                ThreadLength::WholeFace => &[Self::Pitch, Self::Play],
            };
        }
        match (&thread.size, thread.length) {
            (None, ThreadLength::Distance { .. }) => {
                &[Self::Diameter, Self::Pitch, Self::ThreadLength, Self::Play]
            }
            (None, ThreadLength::WholeFace) => &[Self::Diameter, Self::Pitch, Self::Play],
            (Some(_), ThreadLength::Distance { .. }) => &[Self::ThreadLength, Self::Play],
            (Some(_), ThreadLength::WholeFace) => &[Self::Play],
        }
    }

    const fn of_hole(hole: &Hole) -> &'static [Self] {
        use ExtrudeExtent::Blind;
        use HoleKind::{Counterbore, Countersink, DShaft, Hexagon, Simple};
        use HoleTip::{Angle, Flat};
        let Some(drill) = hole.drill else {
            return match hole.extent {
                Blind { .. } => &[Self::Diameter, Self::Depth],
                _ => &[Self::Diameter],
            };
        };
        let (edges, on_cylinder) = match (&hole.points, &hole.cylinder) {
            (None, None) => (hole.references.len(), false),
            (None, Some(_)) => (0, true),
            (Some(_), _) => (0, false),
        };
        macro_rules! with_edges {
            ($($n:expr),*) => {
                match edges {
                    _ if on_cylinder => &[$($n,)* Self::FromEnd, Self::Around],
                    0 => &[$($n),*],
                    1 => &[$($n,)* Self::FromEdge1],
                    _ => &[$($n,)* Self::FromEdge1, Self::FromEdge2],
                }
            };
        }
        match (hole.kind, &hole.extent, drill.tip) {
            (Simple { .. }, Blind { .. }, Flat) => with_edges!(Self::Diameter, Self::HoleDepth),
            (Simple { .. }, Blind { .. }, Angle { .. }) => {
                with_edges!(Self::Diameter, Self::HoleDepth, Self::TipAngle)
            }
            (Simple { .. }, _, _) => with_edges!(Self::Diameter),
            (Counterbore { .. }, Blind { .. }, Flat) => with_edges!(
                Self::Diameter,
                Self::HoleDepth,
                Self::CounterboreDiameter,
                Self::CounterboreDepth
            ),
            (Counterbore { .. }, Blind { .. }, Angle { .. }) => with_edges!(
                Self::Diameter,
                Self::HoleDepth,
                Self::TipAngle,
                Self::CounterboreDiameter,
                Self::CounterboreDepth
            ),
            (Counterbore { .. }, _, _) => with_edges!(
                Self::Diameter,
                Self::CounterboreDiameter,
                Self::CounterboreDepth
            ),
            (Countersink { .. }, Blind { .. }, Flat) => with_edges!(
                Self::Diameter,
                Self::HoleDepth,
                Self::CountersinkDiameter,
                Self::CountersinkAngle
            ),
            (Countersink { .. }, Blind { .. }, Angle { .. }) => with_edges!(
                Self::Diameter,
                Self::HoleDepth,
                Self::TipAngle,
                Self::CountersinkDiameter,
                Self::CountersinkAngle
            ),
            (Countersink { .. }, _, _) => with_edges!(
                Self::Diameter,
                Self::CountersinkDiameter,
                Self::CountersinkAngle
            ),
            (Hexagon { .. }, Blind { .. }, _) => {
                with_edges!(Self::AcrossFlats, Self::HoleDepth, Self::Turn)
            }
            (Hexagon { .. }, _, _) => with_edges!(Self::AcrossFlats, Self::Turn),
            (DShaft { .. }, Blind { .. }, _) => with_edges!(
                Self::Diameter,
                Self::AcrossFlat,
                Self::HoleDepth,
                Self::Turn
            ),
            (DShaft { .. }, _, _) => {
                with_edges!(Self::Diameter, Self::AcrossFlat, Self::Turn)
            }
        }
    }

    const fn get_hole(self, hole: &Hole) -> Option<f64> {
        let drilled = hole.drill.is_some();
        match (self, &hole.extent, hole.kind) {
            (Self::AcrossFlats, _, HoleKind::Hexagon { width, .. }) => Some(width),
            (Self::AcrossFlat, _, HoleKind::DShaft { flat, .. }) => Some(flat),
            (Self::Turn, ..) => match hole.turn() {
                Some(turn) => Some(turn.to_degrees()),
                None => None,
            },
            (Self::Diameter, _, HoleKind::Hexagon { .. }) => None,
            (Self::Diameter, ..) => Some(hole.diameter()),
            (Self::Depth, &ExtrudeExtent::Blind { depth }, _) if !drilled => Some(depth),
            (Self::HoleDepth, &ExtrudeExtent::Blind { depth }, _) if drilled => Some(depth),
            (Self::CounterboreDepth, _, HoleKind::Counterbore { bore_depth, .. }) if drilled => {
                Some(bore_depth)
            }
            (Self::TipAngle, ..) => match hole.drill {
                Some(Drill {
                    tip: HoleTip::Angle { angle },
                    ..
                }) => Some(angle.to_degrees()),
                _ => None,
            },
            (
                Self::CounterboreDiameter,
                _,
                HoleKind::Counterbore {
                    bore_diameter: diameter,
                    ..
                },
            )
            | (
                Self::CountersinkDiameter,
                _,
                HoleKind::Countersink {
                    sink_diameter: diameter,
                    ..
                },
            ) if drilled => Some(diameter),
            (Self::CountersinkAngle, _, HoleKind::Countersink { angle, .. }) if drilled => {
                Some(angle.to_degrees())
            }
            (Self::FromEdge1, ..) => Self::edge_distance(hole, 0),
            (Self::FromEdge2, ..) => Self::edge_distance(hole, 1),
            (Self::FromEnd | Self::Around, ..) if hole.points.is_none() => match &hole.cylinder {
                Some(placed) if matches!(self, Self::FromEnd) => Some(placed.distance),
                Some(placed) => Some(placed.angle.to_degrees()),
                None => None,
            },
            _ => None,
        }
    }

    const fn edge_distance(hole: &Hole, index: usize) -> Option<f64> {
        if hole.drill.is_none() || hole.points.is_some() || hole.cylinder.is_some() {
            return None;
        }
        match (index, hole.references.as_slice()) {
            (0, [first, ..]) => Some(first.distance),
            (1, [_, second, ..]) => Some(second.distance),
            _ => None,
        }
    }

    fn set_hole(self, hole: &mut Hole, value: f64) {
        if self.get_hole(hole).is_none() {
            return;
        }
        match (self, &mut hole.extent, &mut hole.kind, &mut hole.drill) {
            (Self::Diameter | Self::AcrossFlats, ..) => hole.set_diameter(value),
            (Self::AcrossFlat, ..) => hole.set_flat(value),
            (Self::Turn, _, HoleKind::Hexagon { turn, .. } | HoleKind::DShaft { turn, .. }, _) => {
                *turn = value.to_radians();
            }
            (Self::Depth | Self::HoleDepth, ExtrudeExtent::Blind { depth: length }, ..)
            | (
                Self::CounterboreDepth,
                _,
                HoleKind::Counterbore {
                    bore_depth: length, ..
                },
                _,
            )
            | (
                Self::CounterboreDiameter,
                _,
                HoleKind::Counterbore {
                    bore_diameter: length,
                    ..
                },
                _,
            )
            | (
                Self::CountersinkDiameter,
                _,
                HoleKind::Countersink {
                    sink_diameter: length,
                    ..
                },
                _,
            ) => {
                *length = value;
            }
            (
                Self::TipAngle,
                _,
                _,
                Some(Drill {
                    tip: HoleTip::Angle { angle },
                    ..
                }),
            )
            | (Self::CountersinkAngle, _, HoleKind::Countersink { angle, .. }, _) => {
                *angle = value.to_radians();
            }
            (Self::FromEdge1, ..) => {
                if let [first, ..] = hole.references.as_mut_slice() {
                    first.distance = value;
                }
            }
            (Self::FromEdge2, ..) => {
                if let [_, second, ..] = hole.references.as_mut_slice() {
                    second.distance = value;
                }
            }
            (Self::FromEnd, ..) => {
                if let Some(placed) = &mut hole.cylinder {
                    placed.distance = value;
                }
            }
            (Self::Around, ..) => {
                if let Some(placed) = &mut hole.cylinder {
                    placed.angle = value.to_radians();
                }
            }
            _ => {}
        }
    }

    /// Position in a move's placement: X, Y, Z, then the rotations.
    const fn placement_index(self) -> Option<usize> {
        match self {
            Self::X => Some(0),
            Self::Y => Some(1),
            Self::Z => Some(2),
            Self::RotateX => Some(3),
            Self::RotateY => Some(4),
            Self::RotateZ => Some(5),
            _ => None,
        }
    }

    /// Whether the input takes `value`, in its [`Unit`].
    #[must_use]
    pub fn accepts(self, value: f64) -> bool {
        match self {
            Self::Depth | Self::Spacing | Self::SecondSpacing => value.abs() > 1e-12,
            Self::Radius
            | Self::RadiusOf(_)
            | Self::EndRadius
            | Self::EndRadiusOf(_)
            | Self::Distance
            | Self::SecondDistance
            | Self::Thickness
            | Self::Diameter
            | Self::Width
            | Self::Back
            | Self::HoleDepth
            | Self::CounterboreDiameter
            | Self::CounterboreDepth
            | Self::CountersinkDiameter
            | Self::FromEdge1
            | Self::FromEdge2
            | Self::Pitch
            | Self::Height
            | Self::SectionSize
            | Self::LipHeight
            | Self::LipThickness
            | Self::SnapSize
            | Self::BendRadius
            | Self::Length
            | Self::ReliefWidth
            | Self::ReliefDepth
            | Self::CornerGap
            | Self::Relief
            | Self::AcrossFlats
            | Self::AcrossFlat
            | Self::FromEnd
            | Self::ThreadLength => value > 1e-12,
            // The kernel takes a gap of less than 1e-4 for none.
            Self::Gap => value == 0.0 || value >= 1e-3,
            Self::StartInset | Self::EndInset | Self::Play => value >= 0.0,
            Self::BendAngle => {
                let [least, most] = Flange::ANGLES;
                (least - 1e-9..=most + 1e-9).contains(&value)
            }
            Self::Revolutions | Self::Share => value > 1e-12 && value <= 100.0,
            Self::Factor => (0.001..=1000.0).contains(&value),
            Self::CountersinkAngle | Self::TipAngle => (30.0..=170.0).contains(&value),
            Self::ChamferAngle => (1.0..180.0).contains(&value),
            Self::Opacity => (0.0..=100.0).contains(&value),
            Self::Angle => value.abs() > 1e-12 && value.abs() <= 360.0,
            Self::SecondAngle | Self::DatumAngle | Self::Turn | Self::Around => {
                value.abs() <= 360.0
            }
            Self::Taper => value.abs() < 89.0 + 1e-9,
            // The kernel leaves a face alone below about 0.006 degrees.
            Self::DraftAngle => value.abs() >= 0.01 && value.abs() < 89.0 + 1e-9,
            Self::Twist => value.abs() <= 36000.0,
            Self::StartWeight | Self::EndWeight => (0.01..=20.0).contains(&value),
            Self::Offset
            | Self::Travel
            | Self::X
            | Self::Y
            | Self::Z
            | Self::RotateX
            | Self::RotateY
            | Self::RotateZ
            | Self::Rotation => true,
            Self::Teeth => {
                (f64::from(Gear::FEWEST_TEETH)..=f64::from(Gear::MOST_TEETH)).contains(&value)
                    && value.fract() == 0.0
            }
            Self::Module => Gear::MODULE.contains(&value),
            Self::Count | Self::SecondCount => value >= 2.0 && value.fract() == 0.0,
        }
    }

    /// Why the number of `operation` does not take `value`, `None` when it does.
    #[must_use]
    pub fn refusal(self, operation: &ModelingOperation, value: f64) -> Option<&'static str> {
        let too_few = self.is_teeth_of_a_ring(operation) && value < f64::from(RingTooth::FEWEST);
        let too_loose = self.is_play_of_a_thread(operation) && value > MAX_PLAY;
        if too_few || too_loose || !self.accepts(value) {
            return Some(self.hint_in(operation));
        }
        // `accepts` has no upper end, since it decides what a saved expression stores.
        if matches!(self, Self::Count | Self::SecondCount) {
            if value > f64::from(MAX_COUNT) {
                return Some(words::fields_hint_count_most());
            }
            let mut counted = operation.clone();
            self.set(&mut counted, value);
            if matches!(&counted, ModelingOperation::Pattern(p) if p.instances() > u64::from(MAX_COUNT))
            {
                return Some(words::fields_hint_counts_together());
            }
        }
        let ModelingOperation::Revolve(revolve) = operation else {
            return None;
        };
        let mut revolve = ModelingOperation::Revolve(revolve.clone());
        self.set(&mut revolve, value);
        match revolve {
            ModelingOperation::Revolve(r) => r.refusal(),
            _ => None,
        }
    }

    const fn is_teeth_of_a_ring(self, operation: &ModelingOperation) -> bool {
        let ring =
            matches!(operation, ModelingOperation::Gear(g) if matches!(g.kind, GearType::Ring));
        ring && matches!(self, Self::Teeth)
    }

    /// One line telling what the field of `operation` accepts.
    #[must_use]
    pub fn hint_in(self, operation: &ModelingOperation) -> &'static str {
        if self.is_teeth_of_a_ring(operation) {
            return words::fields_hint_ring_teeth();
        }
        if self.is_play_of_a_thread(operation) {
            return words::fields_hint_thread_play();
        }
        self.hint()
    }

    const fn is_play_of_a_thread(self, operation: &ModelingOperation) -> bool {
        matches!(
            (self, operation),
            (Self::Play, ModelingOperation::Thread(_))
        )
    }

    /// One line telling what the field accepts.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Depth | Self::Spacing | Self::SecondSpacing => words::fields_hint_not_zero(),
            Self::Radius
            | Self::RadiusOf(_)
            | Self::EndRadius
            | Self::EndRadiusOf(_)
            | Self::Distance
            | Self::SecondDistance
            | Self::Thickness
            | Self::Diameter
            | Self::Width
            | Self::Back
            | Self::HoleDepth
            | Self::CounterboreDiameter
            | Self::CounterboreDepth
            | Self::CountersinkDiameter
            | Self::FromEdge1
            | Self::FromEdge2
            | Self::Pitch
            | Self::Height
            | Self::SectionSize
            | Self::LipHeight
            | Self::LipThickness
            | Self::SnapSize
            | Self::BendRadius
            | Self::Length
            | Self::ReliefWidth
            | Self::ReliefDepth
            | Self::CornerGap
            | Self::Relief
            | Self::AcrossFlats
            | Self::AcrossFlat
            | Self::FromEnd
            | Self::ThreadLength => words::fields_hint_above_zero(),
            Self::Gap => words::fields_hint_gap(),
            Self::StartInset | Self::EndInset => words::fields_hint_inset(),
            Self::BendAngle => words::fields_hint_bend_angle(),
            Self::Revolutions => words::fields_hint_revolutions(),
            Self::Factor => words::fields_hint_factor(),
            Self::CountersinkAngle | Self::TipAngle => words::fields_hint_cone_angle(),
            Self::ChamferAngle => words::fields_hint_chamfer_angle(),
            Self::Opacity => words::fields_hint_opacity(),
            Self::Share => words::fields_hint_percent(),
            Self::Angle => words::fields_hint_angle(),
            Self::SecondAngle => words::fields_hint_second_angle(),
            Self::DatumAngle | Self::Turn | Self::Around => words::fields_hint_turn(),
            Self::Taper => words::fields_hint_taper(),
            Self::DraftAngle => words::fields_hint_draft(),
            Self::Offset | Self::Travel | Self::X | Self::Y | Self::Z => {
                words::fields_hint_any_length()
            }
            Self::RotateX | Self::RotateY | Self::RotateZ | Self::Rotation => {
                words::fields_hint_any_angle()
            }
            Self::Twist => words::fields_hint_twist(),
            Self::StartWeight | Self::EndWeight => words::fields_hint_weight(),
            Self::Count | Self::SecondCount => words::fields_hint_count(),
            Self::Teeth => words::fields_hint_teeth(),
            Self::Module => words::fields_hint_module(),
            Self::Play => words::fields_hint_play(),
        }
    }
}

/// A number of a step that can be typed as an expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Input {
    Number(Number),
    /// The value of a sketch dimension.
    Dimension(Uuid),
    /// How far a sketch sits from its plane.
    SketchOffset,
    /// A value of a sketch pattern.
    SketchPattern {
        pattern: Uuid,
        value: PatternValue,
    },
    /// The height of a text in a sketch.
    TextHeight(Uuid),
}

impl Input {
    /// The unit of the input in `operation`, lengths for missing dimensions.
    #[must_use]
    pub fn unit(self, operation: &ModelingOperation) -> Unit {
        match (self, operation) {
            (Self::Number(number), _) => number.unit(),
            (Self::Dimension(id), ModelingOperation::Sketch(sketch))
                if sketch
                    .constraints
                    .iter()
                    .any(|(i, c)| *i == id && matches!(c, SketchConstraint::Angle { .. })) =>
            {
                Unit::Degree
            }
            (Self::SketchPattern { value, .. }, _) => value.number().unit(),
            (Self::Dimension(_) | Self::SketchOffset | Self::TextHeight(_), _) => Unit::Millimeter,
        }
    }

    /// The label in a message about `operation`.
    #[must_use]
    pub fn label_in(self, operation: &ModelingOperation) -> &'static str {
        match self {
            Self::Number(number) => number.label_in(operation),
            _ => self.label(),
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Number(number) => number.label(),
            Self::Dimension(_) => words::fields_dimension(),
            Self::SketchOffset => words::fields_offset(),
            Self::SketchPattern { value, .. } => value.label(),
            Self::TextHeight(_) => words::fields_height(),
        }
    }

    /// Whether `operation` has this input, which a change of its kind or extent can remove.
    #[must_use]
    pub fn is_in(self, operation: &ModelingOperation) -> bool {
        match (self, operation) {
            (Self::Number(number), operation) => Number::of(operation).contains(&number),
            (Self::Dimension(id), ModelingOperation::Sketch(sketch)) => {
                sketch.constraints.iter().any(|(i, c)| {
                    *i == id
                        && matches!(
                            c,
                            SketchConstraint::Distance { .. }
                                | SketchConstraint::PointLineDistance { .. }
                                | SketchConstraint::Radius { .. }
                                | SketchConstraint::ArmLength { .. }
                                | SketchConstraint::Angle { .. }
                        )
                })
            }
            (Self::SketchOffset, ModelingOperation::Sketch(_)) => true,
            (Self::SketchPattern { pattern, value }, ModelingOperation::Sketch(sketch)) => sketch
                .pattern(pattern)
                .is_some_and(|p| PatternValue::of(&p.kind).contains(&value)),
            (Self::TextHeight(text), ModelingOperation::Sketch(sketch)) => {
                sketch.text(text).is_some()
            }
            _ => false,
        }
    }
}

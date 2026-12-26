//! Dialog inputs filled by picking in the viewport.

use crate::align::{align_of, align_of_mut};
use crate::{Cx, PartWorkspace, ViewCx};
use modeling_module::session_data::StepDraft;
use workspace::Read;

use modeling_module::body::{replace_ids, Body, BodyId, PieceMark};
use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::move_body::{default_pivot, AlignTo};
use modeling_module::operation::{
    chamfer::{ChamferSide, ChamferTarget},
    coil::{CoilProfile, CoilSection},
    contour_flange::ContourFlange,
    datum::{DatumKind, DatumPlane, POINTS},
    datum_axis::{DatumAxis, AXIS_POINTS},
    datum_point::DatumPoint,
    delete_face::DeleteFace,
    draft::DraftFaces,
    extrude::{Extrude, ExtrudeExtent, RegionSelection},
    fillet::FilletTarget,
    flange::Flange,
    gear::{Gear, GearCenter},
    hole::{EdgeDistance, EdgeLine, Hole, SketchPoints},
    loft::{Loft, LoftPoint},
    move_face::{MoveFace, MoveFaceKind},
    offset_face::OffsetFace,
    on_cylinder::OnCylinder,
    pattern::{Axis, AxisRef, Pattern, PatternSource, WorldAxis},
    point::PointRef,
    rib::Rib,
    scale::{Scale, ScaleCenter},
    shell::Shell,
    sketch::{Plane, PlaneFrame, Point2D, ResolvedFrame, Sketch, SketchEntity, SketchPlane},
    split::{Split, SplitTool},
    sweep::{CurveChain, PathCurve, Sweep},
    thicken::Thicken,
    thread_step::{ByHand, ThreadKind, ThreadStep},
    ModelingOperation,
};
use modeling_module::persistent_data::{BuiltModel, RoundSeat, Step};
use modeling_module::profile::{shown_profile, Profile, RegionLookup, RegionRef};
use modeling_module::session_data::{Draft, DraftOrigin, SessionChange};
use modeling_module::step_error::WalkError;
use modeling_module::tool::sizes::{start_radius, Rounding};
use modeling_module::tool::{
    contour_flange, convert_to_sheet::size_to_walls, datum, extrude, flange, StepTool,
};
use modeling_module::topo::name::{
    Fingerprint, NameTag, RegionKey, SubshapeKind, TopoName, TopoRef,
};
use modeling_workspace::viewport::axis_pick::AxisCandidate;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::state::{
    BodyRole, ModelingViewportState, PickMode, Picks, PointPick, SelectedPick, ShownAxis, SnapPick,
    ViewState,
};
use std::borrow::Cow;
use std::collections::HashMap;
use uuid::Uuid;

fn picked_whole<'a>(bodies: impl IntoIterator<Item = &'a BodyId>) -> Vec<(BodyId, BodyRole)> {
    (bodies.into_iter())
        .map(|body| (body.clone(), BodyRole::Picked))
        .collect()
}

/// A step input picked in the viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickField {
    Profiles,
    EndFace,
    Edges,
    /// The edges of a Fillet's further set with this id.
    SetEdges(Uuid),
    /// The faces a Shell opens, a Thread is cut into or another step takes.
    Faces,
    /// The axis of a Revolve or Coil, or the axis or direction of a Pattern or Move face.
    Axis,
    /// Where a Gear sits.
    Center,
    Centers,
    /// The edges a face hole's center keeps its distances to.
    References,
    /// The second line of a datum point where two cross.
    SecondAxis,
    /// The plane of a Datum, Mirror or Image, or the neutral plane of a Draft.
    Plane,
    /// The Second plane of a Midway datum or a datum axis.
    SecondPlane,
    /// The points of a datum through two or three.
    Points,
    /// The one point of a datum made of one.
    Point,
    /// The cylinder a Tangent datum touches.
    Cylinder,
    Features,
    Bodies,
    Path,
    GuideRail,
    Sections,
    Centerline,
    MoveBody,
    /// The body a Combine merges its tools into.
    Target,
    /// The bodies a Combine merges into its target.
    Tools,
    /// The plane or face a Split cuts with.
    Splitter,
    /// The point on the moved body an Align lays on its To.
    AlignFrom,
    /// Where an Align puts its From.
    AlignTo,
    /// The open curve of a Rib or Contour flange.
    Curve,
    /// The flat face a lid lies on, or one of its edges.
    Rim,
    /// The face of a hollow body that stays in place as it becomes a sheet.
    Face,
    /// The vertex a Scale keeps in place.
    Vertex,
}

impl PickField {
    const fn mode(self, operation: &ModelingOperation) -> PickMode {
        match self {
            Self::Profiles if matches!(operation, ModelingOperation::Extrude(_)) => {
                PickMode::Profiles
            }
            Self::Profiles => PickMode::Regions,
            Self::Sections => PickMode::Sections,
            Self::EndFace => PickMode::FacesOrDatums,
            Self::Faces
            | Self::Features
            | Self::Bodies
            | Self::MoveBody
            | Self::Target
            | Self::Tools
            | Self::Cylinder
            | Self::Face => PickMode::Faces,
            Self::Plane | Self::SecondPlane => PickMode::Plane,
            Self::Splitter => PickMode::PlanesOrFaces,
            Self::Vertex => PickMode::Corners,
            Self::Edges | Self::SetEdges(_) | Self::References => PickMode::Edges,
            Self::Axis | Self::SecondAxis => PickMode::Axis,
            Self::Path => PickMode::CurvesAndEdges,
            Self::GuideRail | Self::Centerline | Self::Curve => PickMode::Curves,
            Self::Center => PickMode::Center,
            Self::Centers => PickMode::Points,
            Self::AlignFrom => PickMode::PartSnaps { planes: false },
            Self::AlignTo => PickMode::PartSnaps { planes: true },
            Self::Points | Self::Point => PickMode::ExactPoints,
            Self::Rim => PickMode::Rim,
        }
    }

    /// The field of the input whose failure `error` reports, if it names one.
    #[allow(clippy::too_many_lines)]
    pub fn failed(error: &WalkError, operation: &ModelingOperation) -> Option<Self> {
        use modeling_module::step_error::{
            ChamferError, CoilError, CombineError, ContourFlangeError, ConvertError, DatumError,
            DeleteFaceError, DraftFacesError, ExtentError, FilletError, FlangeError, GearError,
            HoleError, LidError, MoveError, MoveFaceError, OffsetFaceError, PatternError,
            ProfileError, ProfileFeature, RibError, ScaleError, ShellError, SplitError,
            ThickenError, ThreadError,
        };
        let picks_edges = |error: &FilletError| {
            matches!(
                error,
                FilletError::MissingTarget
                    | FilletError::OnThread
                    | FilletError::SmoothEdge
                    | FilletError::TooLarge { .. }
                    | FilletError::Meets { .. }
                    | FilletError::MeetsSet { .. }
                    | FilletError::NarrowFace { .. }
                    | FilletError::LooseCorner { .. }
                    | FilletError::Corner(_)
                    | FilletError::Touched(_)
                    | FilletError::SeveralChains
                    | FilletError::ClosedChain
                    | FilletError::UnclearStart
            )
        };
        Some(match error {
            WalkError::Fillet(error) if picks_edges(error) => Self::Edges,
            WalkError::FilletSet { set, error } if picks_edges(error) => match operation {
                ModelingOperation::Fillet(f) => return crate::fillet_sets::field_at(f, *set),
                _ => return None,
            },
            WalkError::Chamfer(
                ChamferError::MissingTarget
                | ChamferError::OnThread
                | ChamferError::SmoothEdge
                | ChamferError::TooLarge { .. }
                | ChamferError::Meets { .. }
                | ChamferError::NarrowFace { .. }
                | ChamferError::LooseCorner { .. }
                | ChamferError::MissingSide { .. }
                | ChamferError::Corner(_)
                | ChamferError::Touched(_),
            )
            | WalkError::Flange(
                FlangeError::MissingEdge | FlangeError::Edge { .. } | FlangeError::Meet { .. },
            )
            | WalkError::ConvertToSheet(
                ConvertError::MissingEdge | ConvertError::LooseWall | ConvertError::Edge { .. },
            ) => Self::Edges,
            WalkError::ConvertToSheet(
                ConvertError::MissingFace
                | ConvertError::CurvedFace
                | ConvertError::TooThick(_)
                | ConvertError::OneWall,
            ) => Self::Face,
            WalkError::Shell(
                ShellError::MissingFace | ShellError::FaceWithHoles | ShellError::SmoothOpening,
            )
            | WalkError::Draft(
                DraftFacesError::MissingFace
                | DraftFacesError::Parallel { .. }
                | DraftFacesError::AxisNotSquare { .. }
                | DraftFacesError::Curved { .. }
                | DraftFacesError::Chain { .. },
            )
            | WalkError::DeleteFace(
                DeleteFaceError::MissingFace
                | DeleteFaceError::WholeBody
                | DeleteFaceError::PartPicked
                | DeleteFaceError::NeverMeet { .. }
                | DeleteFaceError::TakesOthers
                | DeleteFaceError::Kernel,
            )
            | WalkError::OffsetFace(
                OffsetFaceError::MissingFace | OffsetFaceError::Smooth | OffsetFaceError::Kernel,
            )
            | WalkError::MoveFace(
                MoveFaceError::MissingFace | MoveFaceError::Smooth | MoveFaceError::Kernel,
            )
            | WalkError::Thicken(
                ThickenError::MissingFace | ThickenError::Tip | ThickenError::Kernel,
            )
            | WalkError::Thread(
                ThreadError::MissingFace | ThreadError::NotRound | ThreadError::PartOfTurn,
            ) => Self::Faces,
            WalkError::Lid(
                LidError::MissingRim | LidError::NotRim | LidError::Broken | LidError::Blocked,
            ) => Self::Rim,
            WalkError::Profile(ProfileError::Extent(
                ExtentError::MissingEndFace
                | ExtentError::MissingEndDatum
                | ExtentError::EndFaceOnSketchPlane
                | ExtentError::MissesEndFace
                | ExtentError::NeverMeetsEndFace
                | ExtentError::EndFaceCrossesProfile
                | ExtentError::EndFaceTooFar
                | ExtentError::EndPlaneOnSketchPlane
                | ExtentError::NeverMeetsEndPlane
                | ExtentError::EndPlaneCrossesProfile
                | ExtentError::EndPlaneTooFar,
            ))
            | WalkError::Hole(
                HoleError::MissingEndFace
                | HoleError::MissingEndDatum
                | HoleError::MissesEndFace
                | HoleError::NeverMeetsEndFace
                | HoleError::EndFaceBehind
                | HoleError::EndFaceParallel
                | HoleError::EndPlaneBehind
                | HoleError::EndPlaneParallel,
            ) => Self::EndFace,
            WalkError::Profile(
                ProfileError::MissingSketch(ProfileFeature::Loft)
                | ProfileError::MissingRegion(ProfileFeature::Loft)
                | ProfileError::MissingText(ProfileFeature::Loft)
                | ProfileError::MissingLoftPoint
                | ProfileError::LoftPointBetween
                | ProfileError::LoftPointsOnly
                | ProfileError::LoftClosedPoint
                | ProfileError::LoftClosedBroken
                | ProfileError::LoftClosedUnchecked,
            )
            | WalkError::InputFailed {
                missing: ProfileError::MissingSketch(ProfileFeature::Loft),
                ..
            } => Self::Sections,
            WalkError::Profile(ProfileError::MissingGuide | ProfileError::GuideWire)
            | WalkError::InputFailed {
                missing: ProfileError::MissingGuide,
                ..
            } => Self::GuideRail,
            WalkError::Profile(
                ProfileError::MissingCenterline
                | ProfileError::CenterlineWire
                | ProfileError::LoftPointRegions
                | ProfileError::LoftPastPoint
                | ProfileError::LoftClosedCenterlineOpen,
            )
            | WalkError::InputFailed {
                missing: ProfileError::MissingCenterline,
                ..
            } => Self::Centerline,
            WalkError::Profile(
                ProfileError::MissingRibCurve | ProfileError::MissingFlangeCurve,
            )
            | WalkError::InputFailed {
                missing: ProfileError::MissingRibCurve | ProfileError::MissingFlangeCurve,
                ..
            }
            | WalkError::Rib(
                RibError::Gap
                | RibError::Spline
                | RibError::Closed
                | RibError::MeetsItself
                | RibError::EndMeetsCurve
                | RibError::EndsCross
                | RibError::EndPastBody
                | RibError::Open
                | RibError::InsideBody,
            )
            | WalkError::ContourFlange(
                ContourFlangeError::Gap
                | ContourFlangeError::Spline
                | ContourFlangeError::Closed
                | ContourFlangeError::MeetsItself
                | ContourFlangeError::ArcCorner
                | ContourFlangeError::MissingEdge,
            ) => Self::Curve,
            WalkError::Profile(
                ProfileError::MissingPathSketch
                | ProfileError::MissingPath
                | ProfileError::MissingPathEdges { .. }
                | ProfileError::Path(_)
                | ProfileError::SweepPathCorner
                | ProfileError::TurningPath
                | ProfileError::CornerTooTight
                | ProfileError::CornerNearPath
                | ProfileError::ParallelInPlane
                | ProfileError::CornerOptions
                | ProfileError::ClosedPath,
            )
            | WalkError::InputFailed {
                missing: ProfileError::MissingPathSketch,
                ..
            } => Self::Path,
            WalkError::Profile(
                ProfileError::Axis(_) | ProfileError::AxisAcrossPlane | ProfileError::CrossesAxis,
            )
            | WalkError::Pattern(PatternError::Axis(_))
            | WalkError::Datum(
                DatumError::Axis(_)
                | DatumError::AxisAcrossBase
                | DatumError::Line(_)
                | DatumError::LineAlongPlane,
            )
            | WalkError::MoveFace(MoveFaceError::Axis(_))
            | WalkError::Coil(
                CoilError::Axis(_) | CoilError::AxisOutOfPlane | CoilError::ProfileReachesAxis,
            )
            | WalkError::InputFailed {
                missing: ProfileError::Axis(_),
                ..
            } => Self::Axis,
            WalkError::Gear(
                GearError::MissingFace
                | GearError::CurvedFace
                | GearError::MissingEdge
                | GearError::StraightEdge
                | GearError::MissingPoint,
            )
            | WalkError::Profile(ProfileError::MissingSketch(ProfileFeature::Gear))
            | WalkError::InputFailed {
                missing: ProfileError::MissingSketch(ProfileFeature::Gear),
                ..
            } => Self::Center,
            WalkError::Datum(
                DatumError::Point(_)
                | DatumError::SamePoint
                | DatumError::PointsOnLine
                | DatumError::PointOnLine,
            )
            | WalkError::InputFailed {
                missing: ProfileError::Point(_),
                ..
            } => match operation {
                ModelingOperation::Datum(datum) if datum.kind.points_needed() == 1 => Self::Point,
                _ => Self::Points,
            },
            WalkError::Datum(
                DatumError::SecondLine(_) | DatumError::LinesParallel | DatumError::LinesApart,
            )
            | WalkError::Pattern(PatternError::SecondAxis(_) | PatternError::SameDirection) => {
                Self::SecondAxis
            }
            WalkError::Datum(DatumError::MissingCylinder | DatumError::NotCylinder) => {
                Self::Cylinder
            }
            WalkError::Profile(
                ProfileError::MissingSketch(_)
                | ProfileError::NothingPicked(_)
                | ProfileError::MissingRegion(_)
                | ProfileError::MissingText(_)
                | ProfileError::MissingFace,
            )
            | WalkError::InputFailed { .. } => Self::Profiles,
            WalkError::Hole(
                HoleError::Plane(_)
                | HoleError::MissingSketch
                | HoleError::MissingPoint
                | HoleError::MissingRound
                | HoleError::NotRound
                | HoleError::RoundAtPoints
                | HoleError::MissingCylinder
                | HoleError::NotCylinder
                | HoleError::PocketOnRound
                | HoleError::MissingAlong,
            ) => Self::Centers,
            WalkError::Hole(
                HoleError::MissingEdge
                | HoleError::CurvedEdge
                | HoleError::EdgeIntoFace
                | HoleError::ParallelEdges,
            ) => Self::References,
            WalkError::Plane(_)
                if matches!(
                    operation,
                    ModelingOperation::Datum(_) | ModelingOperation::ReferenceImage(_)
                ) =>
            {
                Self::Plane
            }
            WalkError::Datum(DatumError::SecondPlane(_) | DatumError::PlanesParallel) => {
                Self::SecondPlane
            }
            WalkError::Pattern(PatternError::MissingSource | PatternError::DeletedSource) => {
                Self::Features
            }
            WalkError::Pattern(PatternError::MissingBody)
            | WalkError::Split(SplitError::MissingBody)
            | WalkError::Scale(ScaleError::MissingBody) => Self::Bodies,
            WalkError::Pattern(PatternError::Plane(_))
            | WalkError::Datum(DatumError::BaseAcrossCylinder)
            | WalkError::Draft(DraftFacesError::Neutral(_)) => Self::Plane,
            WalkError::Move(MoveError::MissingBody) => Self::MoveBody,
            WalkError::Move(MoveError::MissingFrom | MoveError::FromElsewhere) => Self::AlignFrom,
            WalkError::Move(
                MoveError::MissingTo | MoveError::MissingToPlane | MoveError::ToOnBody,
            ) => Self::AlignTo,
            WalkError::Combine(CombineError::MissingTarget) => Self::Target,
            WalkError::Combine(
                CombineError::MissingTool
                | CombineError::RemovesTarget
                | CombineError::NothingLeft
                | CombineError::NoCommonPart
                | CombineError::GapTooLarge { .. }
                | CombineError::GapKernel { .. }
                | CombineError::GapUntried { .. }
                | CombineError::GapClock { .. },
            ) => Self::Tools,
            WalkError::Scale(ScaleError::MissingVertex) => Self::Vertex,
            WalkError::Split(SplitError::Tool(_) | SplitError::Misses) => Self::Splitter,
            _ => return None,
        })
    }

    /// Picks on model topology need the model without the draft's own changes.
    pub const fn picks_model(self) -> bool {
        !matches!(
            self,
            Self::Profiles | Self::GuideRail | Self::Sections | Self::Centerline | Self::Curve
        )
    }

    /// Whether picking into the field turns the preview off. Fields of a datum, the faces of a thread and fields picking whole features, bodies, edges, a path or hole centers keep it.
    pub const fn hides_preview(self, operation: &ModelingOperation) -> bool {
        // The pieces a previewed Split shows can't be the bodies it splits.
        if matches!(operation, ModelingOperation::Split(_)) {
            return true;
        }
        !matches!(operation, ModelingOperation::Datum(_))
            && !matches!(
                (self, operation),
                (Self::Faces, ModelingOperation::Thread(_))
            )
            && self.picks_model()
            && !matches!(
                self,
                Self::Features
                    | Self::Bodies
                    | Self::Edges
                    | Self::SetEdges(_)
                    | Self::Path
                    | Self::References
                    | Self::Centers
            )
    }

    /// Whether the field picks planes, like the Plane and Second plane fields.
    pub(crate) const fn mode_is_plane(self) -> bool {
        matches!(self, Self::Plane | Self::SecondPlane | Self::Splitter)
    }

    /// Whether the field picks axes, like the Axis and Second line fields.
    pub(crate) const fn mode_is_axis(self) -> bool {
        matches!(self, Self::Axis | Self::SecondAxis)
    }

    /// Whether the field picks points of the model, like the Points and Point fields.
    pub(crate) const fn mode_is_points(self) -> bool {
        matches!(self, Self::Points | Self::Point)
    }

    /// Whether one pick fills the field and ends picking into it.
    pub(crate) const fn takes_one(self) -> bool {
        matches!(
            self,
            Self::EndFace
                | Self::MoveBody
                | Self::Target
                | Self::Rim
                | Self::Splitter
                | Self::AlignFrom
                | Self::AlignTo
                | Self::Point
                | Self::Cylinder
                | Self::Face
                | Self::Vertex
                | Self::Center
        )
    }

    /// Whether the field holds a list of picks, which it keeps when the model changes under it.
    pub(crate) const fn holds_list(self) -> bool {
        !self.takes_one()
            && !matches!(
                self,
                Self::Plane
                    | Self::SecondPlane
                    | Self::Axis
                    | Self::SecondAxis
                    | Self::Points
                    | Self::Curve
            )
    }

    /// Whether the field picks snaps of the part, like From and To of an Align.
    pub(crate) const fn picks_snaps(self) -> bool {
        matches!(self, Self::AlignFrom | Self::AlignTo)
    }

    /// Whether the field takes a datum by its Design tree row.
    pub(crate) const fn takes_plane_row(self) -> bool {
        self.mode_is_plane() || matches!(self, Self::EndFace | Self::AlignTo)
    }

    /// Whether the field picks whole bodies, by a face or their Parts row.
    pub(crate) const fn picks_bodies(self) -> bool {
        matches!(
            self,
            Self::Bodies | Self::MoveBody | Self::Target | Self::Tools
        )
    }

    /// How the view marks the bodies of this field, for the two of a Combine.
    pub(crate) const fn mark(self) -> Option<icara::PickMark> {
        match self {
            Self::Target => Some(icara::PickMark {
                color: icara::theme::ACCENT,
                filled: false,
            }),
            Self::Tools => Some(icara::PickMark {
                color: icara::theme::PICKED,
                filled: true,
            }),
            _ => None,
        }
    }

    /// The bodies the field holds in `operation`.
    fn bodies(self, operation: &ModelingOperation) -> &[BodyId] {
        let mut fields = operation.body_fields().into_iter();
        fields
            .find(|(_, missing)| Self::failed(missing, operation) == Some(self))
            .map_or(&[], |(bodies, _)| bodies)
    }

    pub const fn label(self, operation: &ModelingOperation) -> &'static str {
        match self {
            Self::Plane => match operation {
                ModelingOperation::Datum(DatumPlane {
                    kind: DatumKind::Midway { .. } | DatumKind::Axis(_),
                    ..
                }) => "First plane",
                ModelingOperation::Datum(DatumPlane {
                    kind: DatumKind::Point(_),
                    ..
                }) => "Plane",
                ModelingOperation::Datum(_) => "Base plane",
                ModelingOperation::Pattern(_) => "Mirror plane",
                ModelingOperation::Draft(_) => "Neutral plane",
                _ => "Plane",
            },
            Self::SecondPlane => "Second plane",
            Self::Profiles => "Profiles",
            Self::EndFace => "End face",
            Self::Edges | Self::SetEdges(_) => "Edges",
            Self::Faces
                if matches!(
                    operation,
                    ModelingOperation::Draft(_)
                        | ModelingOperation::DeleteFace(_)
                        | ModelingOperation::OffsetFace(_)
                        | ModelingOperation::MoveFace(_)
                        | ModelingOperation::Thicken(_)
                        | ModelingOperation::Thread(_)
                ) =>
            {
                "Faces"
            }
            Self::Faces => "Leave open",
            Self::Axis
                if matches!(
                    operation,
                    ModelingOperation::Pattern(Pattern::Linear { .. })
                        | ModelingOperation::MoveFace(MoveFace {
                            kind: MoveFaceKind::Along,
                            ..
                        })
                ) =>
            {
                "Direction"
            }
            Self::Axis if takes_two_lines(operation) => "First line",
            Self::Axis if through_line(operation) => "Line",
            Self::Axis => "Axis",
            Self::Center => "Center",
            Self::SecondAxis if matches!(operation, ModelingOperation::Pattern(_)) => "Direction 2",
            Self::SecondAxis => "Second line",
            Self::Points => "Points",
            Self::Point => "Point",
            Self::Cylinder => "Cylinder",
            Self::Centers => "Centers",
            Self::References => "From edges",
            Self::Features => "Steps",
            Self::Bodies => "Bodies",
            Self::Path => "Path",
            Self::GuideRail => "Guide rail",
            Self::Sections => "Sections",
            Self::Centerline => "Centerline",
            Self::MoveBody => "Body",
            Self::Target => "Body to keep",
            Self::Tools => "Other bodies",
            Self::Splitter => "Split with",
            Self::AlignFrom => "From",
            Self::AlignTo => "To",
            Self::Curve => "Curve",
            Self::Rim => "Rim",
            Self::Face => "Face",
            Self::Vertex => "Vertex",
        }
    }

    pub const fn placeholder(self, operation: &ModelingOperation) -> &'static str {
        match self {
            Self::Profiles if matches!(operation, ModelingOperation::Extrude(_)) => {
                "Pick regions or flat faces"
            }
            Self::Profiles => "Pick regions",
            Self::EndFace | Self::Splitter => "Pick a face or plane",
            Self::Vertex => "Pick a vertex",
            Self::Plane | Self::SecondPlane => PLANE_PLACEHOLDER,
            Self::Features => "Pick faces the steps made",
            Self::Bodies | Self::Tools => "Pick faces or body rows",
            Self::Path => "Pick a sketch curve or edge",
            Self::GuideRail | Self::Curve => "Pick a sketch curve",
            Self::Sections => "Pick a region or point per sketch",
            Self::Centerline => "Optional, pick a sketch curve",
            Self::Edges | Self::SetEdges(_) => "Pick edges",
            Self::Faces if matches!(operation, ModelingOperation::Thread(_)) => "Pick round faces",
            Self::Faces => "Pick faces",
            Self::Axis | Self::SecondAxis => "Pick a line, edge or face",
            Self::Points if makes_axis(operation) => "Pick two points",
            Self::Points => "Pick three points",
            Self::Point => "Pick a point",
            Self::Cylinder => "Pick a round face",
            Self::Center => "Pick a face, round edge or point",
            Self::Centers => "Pick a face or sketch points",
            Self::References => "Optional, pick straight edges",
            Self::MoveBody => "Pick a face",
            Self::Target => "Pick a face or body row",
            Self::Rim => "Pick a flat rim",
            Self::Face => "Pick a flat face",
            Self::AlignFrom => "Pick a face or round edge",
            Self::AlignTo => "Pick a face, edge or plane",
        }
    }

    /// The sentence asking for this field's picks.
    pub fn hint(self, operation: &ModelingOperation) -> Cow<'static, str> {
        if let ModelingOperation::Fillet(f) = operation {
            if let Some(place) =
                crate::fillet_sets::place_of(f, self).filter(|_| !f.more_sets.is_empty())
            {
                return format!("Pick the edges of set {}, or remove the set.", place + 1).into();
            }
        }
        self.single_hint(operation).into()
    }

    #[allow(clippy::too_many_lines)]
    const fn single_hint(self, operation: &ModelingOperation) -> &'static str {
        match self {
            Self::Profiles => match operation {
                ModelingOperation::Extrude(_) => extrude::ExtrudeInput::Profiles.hint(),
                ModelingOperation::Revolve(_) => "Pick the regions to revolve.",
                ModelingOperation::Coil(_) => "Pick the profile for the coil.",
                _ => "Pick the regions to sweep.",
            },
            Self::EndFace if matches!(operation, ModelingOperation::Hole(_)) => {
                "Pick the face or plane to drill to."
            }
            Self::EndFace => extrude::ExtrudeInput::EndFace.hint(),
            Self::Edges | Self::SetEdges(_) => match operation {
                ModelingOperation::Chamfer(_) => {
                    "Pick the edges to chamfer, or faces for all their edges."
                }
                ModelingOperation::Flange(_) => {
                    "Pick the edges of the sheet to bend flanges up at."
                }
                ModelingOperation::ConvertToSheet(_) => {
                    "Pick the edges to bend, the others are ripped open."
                }
                _ => "Pick the edges to round, or faces for all their edges.",
            },
            Self::Center => "Pick a flat face, round edge or sketch point for the gear.",
            Self::Centers => "Pick a flat face, a cylinder or sketch points for the hole.",
            Self::References => "Pick up to two straight edges to place the hole from.",
            Self::Path => "Pick the path to sweep along.",
            Self::GuideRail => "Pick the guide rail.",
            Self::Centerline => "Pick a centerline for the loft to follow.",
            Self::Sections if matches!(operation, ModelingOperation::Loft(l) if l.closes_too_few()) => {
                "Pick at least three sections for a closed loft, a region per sketch in their order around the ring."
            }
            Self::Sections => {
                "Pick at least two sections: a region per sketch, or a sketch's Point at either end."
            },
            Self::Features => "Pick a face of each step to copy.",
            Self::Bodies if matches!(operation, ModelingOperation::Split(_)) => {
                "Pick the bodies to split."
            }
            Self::Bodies if matches!(operation, ModelingOperation::Scale(_)) => {
                "Pick the bodies to scale."
            }
            Self::Bodies => "Pick the bodies to copy.",
            Self::Axis => match operation {
                ModelingOperation::Pattern(Pattern::Linear { .. }) => {
                    "Pick the direction to pattern along."
                }
                ModelingOperation::Pattern(_) => "Pick the axis to pattern around.",
                operation if makes_axis(operation) => {
                    "Pick what the axis runs along: an edge, sketch line or face."
                }
                operation if takes_two_lines(operation) => {
                    "Pick the first of two lines that cross."
                }
                operation if makes_point(operation) => "Pick the line that runs through the plane.",
                operation if through_line(operation) => "Pick the line the plane goes through.",
                ModelingOperation::Datum(_) => "Pick the axis the plane turns about.",
                ModelingOperation::Coil(_) => "Pick the axis for the coil.",
                ModelingOperation::MoveFace(m) => match m.kind {
                    MoveFaceKind::Along => "Pick the direction to move the faces along.",
                    MoveFaceKind::Turn => "Pick the edge or axis to turn the faces around.",
                },
                _ => "Pick the axis to revolve around.",
            },
            Self::SecondAxis if matches!(operation, ModelingOperation::Pattern(_)) => {
                "Pick the direction the rows run along."
            }
            Self::SecondAxis => "Pick the line that crosses the first one.",
            Self::Points if makes_axis(operation) => {
                "Pick two points: corners, sketch points or round edges."
            }
            Self::Plane if matches!(operation, ModelingOperation::Draft(_)) => {
                "Pick the neutral plane."
            }
            Self::Points => "Pick three points: corners, sketch points or round edges.",
            Self::Point if makes_point(operation) => "Pick a corner, sketch point or round edge.",
            Self::Point => "Pick a point off the line: a corner, sketch point or round edge.",
            Self::Cylinder => "Pick the round face the plane touches.",
            Self::Plane => "Pick the plane.",
            Self::SecondPlane => "Pick the second plane.",
            Self::Faces if matches!(operation, ModelingOperation::Draft(_)) => {
                "Pick the faces to tilt."
            }
            Self::Faces if matches!(operation, ModelingOperation::DeleteFace(_)) => {
                "Pick the faces to delete."
            }
            Self::Faces if matches!(operation, ModelingOperation::OffsetFace(_)) => {
                "Pick the faces to push in or pull out."
            }
            Self::Faces if matches!(operation, ModelingOperation::MoveFace(_)) => {
                "Pick the faces to move."
            }
            Self::Faces if matches!(operation, ModelingOperation::Thicken(_)) => {
                "Pick the faces to thicken."
            }
            Self::Faces if matches!(operation, ModelingOperation::Thread(_)) => {
                "Pick the side of a rod or the wall of a hole."
            }
            Self::Faces => "Pick the faces to leave open.",
            Self::MoveBody => "Pick a face of the body to move.",
            Self::Target => "Pick the body to keep.",
            Self::Tools => "Pick the other bodies.",
            Self::Curve if matches!(operation, ModelingOperation::ContourFlange(_)) => {
                "Pick a sketch curve for the sheet."
            }
            Self::Splitter => "Pick the plane or face to split with.",
            Self::AlignFrom => "Pick a face or round edge of the body to move.",
            Self::AlignTo => "Pick where it goes: a face, a round edge or a plane.",
            Self::Curve => "Pick a sketch curve for the rib.",
            Self::Rim => "Pick the flat rim around an opening.",
            Self::Face => "Pick the face that stays in place. The edges to bend come from it.",
            Self::Vertex => "Pick the vertex that stays in place.",
        }
    }

    /// The field a new draft of this operation starts picking into.
    pub const fn first(operation: &ModelingOperation) -> Option<Self> {
        match operation {
            ModelingOperation::Extrude(_)
            | ModelingOperation::Revolve(_)
            | ModelingOperation::Sweep(Sweep { round: None, .. }) => Some(Self::Profiles),
            ModelingOperation::Sweep(_) => Some(Self::Path),
            ModelingOperation::Loft(_) => Some(Self::Sections),
            ModelingOperation::Pattern(p) => Some(match p.source() {
                PatternSource::Features(_) => Self::Features,
                PatternSource::Bodies { .. } => Self::Bodies,
            }),
            ModelingOperation::Hole(_) => Some(Self::Centers),
            ModelingOperation::Fillet(_)
            | ModelingOperation::Chamfer(_)
            | ModelingOperation::Flange(_) => Some(Self::Edges),
            ModelingOperation::Shell(_)
            | ModelingOperation::Draft(_)
            | ModelingOperation::DeleteFace(_)
            | ModelingOperation::OffsetFace(_)
            | ModelingOperation::MoveFace(_)
            | ModelingOperation::Thicken(_)
            | ModelingOperation::Thread(_) => Some(Self::Faces),
            ModelingOperation::Lid(_) => Some(Self::Rim),
            ModelingOperation::Move(_) => Some(Self::MoveBody),
            ModelingOperation::Combine(_) => Some(Self::Target),
            ModelingOperation::Rib(_) | ModelingOperation::ContourFlange(_) => Some(Self::Curve),
            ModelingOperation::ConvertToSheet(_) => Some(Self::Face),
            ModelingOperation::Split(_) | ModelingOperation::Scale(_) => Some(Self::Bodies),
            _ => None,
        }
    }

    /// The pick fields the dialog of `operation` shows, in dialog order.
    pub fn fields(operation: &ModelingOperation) -> Vec<Self> {
        match operation {
            ModelingOperation::Extrude(e) if e.extent.ends_on_face_or_datum() => {
                vec![Self::Profiles, Self::EndFace]
            }
            ModelingOperation::Extrude(_) => vec![Self::Profiles],
            ModelingOperation::Revolve(_) => vec![Self::Profiles, Self::Axis],
            ModelingOperation::Coil(c) if c.section == CoilSection::Sketch => {
                vec![Self::Axis, Self::Profiles]
            }
            ModelingOperation::Coil(_) => vec![Self::Axis],
            ModelingOperation::Gear(_) => vec![Self::Center],
            ModelingOperation::Sweep(s) if s.round.is_some() => vec![Self::Path],
            ModelingOperation::Sweep(s) if s.guide.is_some() => {
                vec![Self::Profiles, Self::Path, Self::GuideRail]
            }
            ModelingOperation::Sweep(_) => vec![Self::Profiles, Self::Path],
            ModelingOperation::Loft(_) => vec![Self::Sections, Self::Centerline],
            ModelingOperation::Pattern(p) => {
                let mut fields = vec![
                    match p.source() {
                        PatternSource::Features(_) => Self::Features,
                        PatternSource::Bodies { .. } => Self::Bodies,
                    },
                    match p {
                        Pattern::Mirror { .. } => Self::Plane,
                        Pattern::Linear { .. } | Pattern::Circular { .. } => Self::Axis,
                    },
                ];
                fields.extend(p.second().map(|_| Self::SecondAxis));
                fields
            }
            ModelingOperation::Hole(h) => {
                let mut fields = vec![Self::Centers];
                if h.face_plane().is_some() {
                    fields.push(Self::References);
                }
                if h.extent.ends_on_face_or_datum() {
                    fields.push(Self::EndFace);
                }
                fields
            }
            ModelingOperation::Fillet(f) => crate::fillet_sets::fields(f),
            ModelingOperation::Chamfer(_) | ModelingOperation::Flange(_) => vec![Self::Edges],
            ModelingOperation::Shell(_)
            | ModelingOperation::DeleteFace(_)
            | ModelingOperation::OffsetFace(_)
            | ModelingOperation::Thicken(_)
            | ModelingOperation::Thread(_) => vec![Self::Faces],
            ModelingOperation::MoveFace(_) => vec![Self::Faces, Self::Axis],
            ModelingOperation::Lid(_) => vec![Self::Rim],
            ModelingOperation::Datum(d) => match &d.kind {
                DatumKind::Offset => vec![Self::Plane],
                DatumKind::Angle { .. } => vec![Self::Plane, Self::Axis],
                DatumKind::Midway { .. } | DatumKind::Axis(DatumAxis::Planes { .. }) => {
                    vec![Self::Plane, Self::SecondPlane]
                }
                DatumKind::Points { .. } | DatumKind::Axis(DatumAxis::Points { .. }) => {
                    vec![Self::Points]
                }
                DatumKind::LineAndPoint { .. } => vec![Self::Axis, Self::Point],
                DatumKind::Tangent { .. } => vec![Self::Cylinder, Self::Plane],
                DatumKind::Axis(DatumAxis::Line { .. }) => vec![Self::Axis],
                DatumKind::Point(DatumPoint::At { .. }) => vec![Self::Point],
                DatumKind::Point(DatumPoint::Lines { .. }) => vec![Self::Axis, Self::SecondAxis],
                DatumKind::Point(DatumPoint::LineAndPlane { .. }) => vec![Self::Axis, Self::Plane],
            },
            ModelingOperation::ReferenceImage(_) => vec![Self::Plane],
            ModelingOperation::Move(m) if m.align.is_some() => {
                vec![Self::MoveBody, Self::AlignFrom, Self::AlignTo]
            }
            ModelingOperation::Move(_) => vec![Self::MoveBody],
            ModelingOperation::Combine(_) => vec![Self::Target, Self::Tools],
            ModelingOperation::Rib(_) | ModelingOperation::ContourFlange(_) => vec![Self::Curve],
            ModelingOperation::Split(_) => vec![Self::Bodies, Self::Splitter],
            ModelingOperation::Draft(_) => vec![Self::Faces, Self::Plane],
            ModelingOperation::ConvertToSheet(_) => vec![Self::Face, Self::Edges],
            ModelingOperation::Scale(Scale {
                center: ScaleCenter::Vertex(_),
                ..
            }) => vec![Self::Bodies, Self::Vertex],
            ModelingOperation::Scale(_) => vec![Self::Bodies],
            _ => vec![],
        }
    }

    /// The field a dialog opens picking into: the first empty required one, else
    /// the first when it picks regions, sketch curves or edges, which keep the preview.
    pub fn opening(operation: &ModelingOperation) -> Option<Self> {
        // From also gives an Align its body.
        if align_of(operation).is_some() && Self::AlignFrom.summary(operation).is_none() {
            return Some(Self::AlignFrom);
        }
        let fields = Self::fields(operation);
        let empty = fields.iter().find(|f| f.waits(operation));
        empty.copied().or_else(|| {
            Self::first(operation)
                .filter(|f| !f.picks_model())
                .or_else(|| fields.contains(&Self::Edges).then_some(Self::Edges))
        })
    }

    /// Whether the step builds with the field empty.
    pub const fn optional(self) -> bool {
        matches!(self, Self::References | Self::Centerline)
    }

    /// Whether the step can't build before the field takes a pick.
    pub fn waits(self, operation: &ModelingOperation) -> bool {
        let short = matches!((self, operation), (Self::Points, ModelingOperation::Datum(d))
            if d.kind.points().len() < d.kind.points_needed());
        !self.optional() && (short || self.summary(operation).is_none())
    }

    /// What the field holds, `None` when nothing is picked.
    #[allow(clippy::too_many_lines)]
    pub fn summary(self, operation: &ModelingOperation) -> Option<String> {
        let count = |n: usize, one: &str, many: &str| {
            (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
        };
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) if !e.faces.is_empty() => {
                count(e.faces.len(), "face", "faces")
            }
            (Self::Profiles, ModelingOperation::Extrude(e)) => profile_summary(&e.regions),
            (Self::Profiles, ModelingOperation::Revolve(r)) => profile_summary(&r.regions),
            (Self::Profiles, ModelingOperation::Sweep(s)) => profile_summary(&s.regions),
            (Self::Profiles, ModelingOperation::Coil(c)) => c
                .profile
                .as_ref()
                .and_then(|profile| profile_summary(&profile.regions)),
            (Self::Path, ModelingOperation::Sweep(s)) => {
                let edges = (s.along.iter())
                    .filter(|c| matches!(c, PathCurve::Edge { .. }))
                    .count();
                let counts = [
                    count(s.path_len() - edges, "curve", "curves"),
                    count(edges, "edge", "edges"),
                ];
                let counts: Vec<String> = counts.into_iter().flatten().collect();
                (!counts.is_empty()).then(|| counts.join(" and "))
            }
            (Self::GuideRail, ModelingOperation::Sweep(s)) => s
                .guide
                .as_ref()
                .and_then(|g| count(g.rail.curves.len(), "curve", "curves")),
            (Self::Centerline, ModelingOperation::Loft(l)) => {
                count(l.centerline.curves.len(), "curve", "curves")
            }
            (Self::Sections, ModelingOperation::Loft(l)) => {
                let regions = count(l.region_count(), "sketch", "sketches");
                let points = count(l.sections.len() - l.region_count(), "point", "points");
                match (regions, points) {
                    (Some(regions), Some(points)) => Some(format!("{regions} and {points}")),
                    (regions, points) => regions.or(points),
                }
            }
            (Self::Features, ModelingOperation::Pattern(p)) => {
                count(p.source_steps().len(), "step", "steps")
            }
            (Self::Bodies, ModelingOperation::Pattern(p)) => match p.source() {
                PatternSource::Bodies { bodies, .. } => count(bodies.len(), "body", "bodies"),
                PatternSource::Features(_) => None,
            },
            (Self::Axis | Self::SecondAxis, operation) => {
                axis_in(self, operation).map(|axis| axis_summary(&axis.reference))
            }
            (Self::Center, ModelingOperation::Gear(g)) => Some(
                match g.center {
                    GearCenter::Origin => "Origin",
                    GearCenter::Face(_) => "1 face",
                    GearCenter::Edge(_) => "1 edge",
                    GearCenter::Point { .. } => "1 point",
                }
                .into(),
            ),
            (Self::Centers, ModelingOperation::Hole(h)) => match &h.points {
                Some(points) => count(points.points.len(), "point", "points"),
                None if h.on_cylinder().is_some() => Some("1 point on a round face".into()),
                None if h.followed().is_some() => Some("Center of a round edge".into()),
                None if h.drill.is_some() => {
                    (!h.centers.is_empty()).then(|| "1 point on a face".into())
                }
                None => count(h.centers.len(), "point", "points"),
            },
            (Self::References, ModelingOperation::Hole(h)) => {
                count(h.references.len(), "edge", "edges")
            }
            (Self::Plane, operation) => plane_of(operation).map(plane_summary),
            (Self::SecondPlane, operation) => second_plane_of(operation).map(plane_summary),
            (Self::Points, ModelingOperation::Datum(d)) => {
                match (d.kind.points().len(), d.kind.points_needed()) {
                    (0, _) => None,
                    (n, needed) if n >= needed => Some(format!("{n} points")),
                    (n, needed) => Some(format!("{n} of {needed} points")),
                }
            }
            (Self::Point, ModelingOperation::Datum(d)) => {
                count(d.kind.points().len(), "point", "points")
            }
            (
                Self::Cylinder,
                ModelingOperation::Datum(DatumPlane {
                    kind: DatumKind::Tangent { face, .. },
                    ..
                }),
            ) => face.as_ref().map(|_| "1 face".into()),
            (
                Self::EndFace,
                ModelingOperation::Extrude(Extrude { extent, .. })
                | ModelingOperation::Hole(Hole { extent, .. }),
            ) => match extent {
                ExtrudeExtent::UpToFace(_) => Some("1 face".into()),
                ExtrudeExtent::UpToDatum(_) => Some("Datum plane".into()),
                _ => None,
            },
            (Self::Edges, ModelingOperation::Fillet(f)) => match &f.target {
                FilletTarget::WholeBody => Some("Whole body".into()),
                FilletTarget::Face(_) => Some("Edges of 1 face".into()),
                FilletTarget::Edges(edges) => count(edges.len(), "edge", "edges"),
            },
            (Self::SetEdges(id), ModelingOperation::Fillet(f)) => {
                count(f.set(id)?.edges.len(), "edge", "edges")
            }
            (Self::Edges, ModelingOperation::Chamfer(c)) => {
                let ChamferTarget::Edges(edges) = &c.target;
                count(edges.len(), "edge", "edges")
            }
            (Self::Edges, ModelingOperation::Flange(f)) => count(f.edges.len(), "edge", "edges"),
            (Self::Face, ModelingOperation::ConvertToSheet(c)) => {
                c.face.as_ref().map(|_| "1 face".into())
            }
            (Self::Edges, ModelingOperation::ConvertToSheet(c)) => {
                count(c.bends.len(), "edge", "edges")
            }
            (Self::Faces, ModelingOperation::Shell(s)) => count(s.faces.len(), "face", "faces"),
            (Self::Faces, ModelingOperation::Draft(d)) => count(d.faces.len(), "face", "faces"),
            (Self::Faces, ModelingOperation::DeleteFace(d)) => {
                count(d.faces.len(), "face", "faces")
            }
            (Self::Faces, ModelingOperation::OffsetFace(o)) => {
                count(o.faces.len(), "face", "faces")
            }
            (Self::Faces, ModelingOperation::MoveFace(m)) => count(m.faces.len(), "face", "faces"),
            (Self::Faces, ModelingOperation::Thicken(t)) => count(t.faces.len(), "face", "faces"),
            (Self::Faces, ModelingOperation::Thread(t)) => {
                count(t.faces.len(), "round face", "round faces")
            }
            (Self::Rim, ModelingOperation::Lid(l)) => l.rim.as_ref().map(|_| "1 rim".into()),
            (Self::MoveBody, ModelingOperation::Move(m)) => {
                m.body.as_ref().map(|_| "1 body".into())
            }
            (Self::Target, ModelingOperation::Combine(c)) => {
                c.target.as_ref().map(|_| "1 body".into())
            }
            (Self::Tools, ModelingOperation::Combine(c)) => count(c.tools.len(), "body", "bodies"),
            (Self::Bodies, ModelingOperation::Split(s)) => count(s.bodies.len(), "body", "bodies"),
            (Self::Splitter, ModelingOperation::Split(s)) => {
                split_plane_of(s).as_ref().map(plane_summary)
            }
            (Self::Bodies, ModelingOperation::Scale(s)) => count(s.bodies.len(), "body", "bodies"),
            (Self::Vertex, ModelingOperation::Scale(s)) => {
                matches!(s.center, ScaleCenter::Vertex(Some(_))).then(|| "1 vertex".into())
            }
            (Self::AlignFrom | Self::AlignTo, operation) => {
                align_of(operation).and_then(|align| crate::align::summary(self, align))
            }
            (Self::Curve, ModelingOperation::Rib(r)) => {
                count(r.curve.curves.len(), "curve", "curves")
            }
            (Self::Curve, ModelingOperation::ContourFlange(f)) => {
                count(f.curve.curves.len(), "curve", "curves")
            }
            _ => None,
        }
    }

    /// Empties the field.
    #[allow(clippy::too_many_lines)]
    pub fn clear(self, operation: &mut ModelingOperation) {
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) => {
                e.regions = RegionSelection::Regions(vec![]);
                e.faces.clear();
            }
            (Self::EndFace, ModelingOperation::Extrude(e)) => {
                if e.extent.ends_on_face_or_datum() {
                    e.set_extent(ExtrudeExtent::ThroughAll);
                }
            }
            (Self::EndFace, ModelingOperation::Hole(h)) => {
                if h.extent.ends_on_face_or_datum() {
                    h.extent = ExtrudeExtent::ThroughAll;
                }
            }
            (Self::Edges, ModelingOperation::Fillet(f)) => f.target = FilletTarget::Edges(vec![]),
            (Self::SetEdges(id), ModelingOperation::Fillet(f)) => {
                if let Some(set) = f.more_sets.iter_mut().find(|s| s.id == id) {
                    set.edges.clear();
                }
            }
            (Self::Edges, ModelingOperation::Chamfer(c)) => {
                c.target = ChamferTarget::Edges(vec![]);
            }
            (Self::Edges, ModelingOperation::Flange(f)) => f.edges.clear(),
            // The edges came with the face, and another one brings its own.
            (Self::Face, ModelingOperation::ConvertToSheet(c)) => {
                c.face = None;
                c.bends.clear();
            }
            (Self::Edges, ModelingOperation::ConvertToSheet(c)) => c.bends.clear(),
            (Self::Faces, ModelingOperation::Shell(s)) => s.faces.clear(),
            (Self::Faces, ModelingOperation::Draft(d)) => d.faces.clear(),
            (Self::Plane, ModelingOperation::Draft(d)) => d.neutral = None,
            (Self::Faces, ModelingOperation::DeleteFace(d)) => d.faces.clear(),
            (Self::Faces, ModelingOperation::OffsetFace(o)) => o.faces.clear(),
            (Self::Faces, ModelingOperation::Thicken(t)) => t.faces.clear(),
            (Self::Faces, ModelingOperation::Thread(t)) => t.faces.clear(),
            (Self::Rim, ModelingOperation::Lid(l)) => l.rim = None,
            (Self::Faces, ModelingOperation::MoveFace(m)) => m.faces.clear(),
            (Self::Profiles, ModelingOperation::Revolve(r)) => {
                r.regions = RegionSelection::Regions(vec![]);
            }
            (Self::Axis, ModelingOperation::Revolve(r)) => r.axis = None,
            (Self::Axis, ModelingOperation::Coil(c)) => c.axis = None,
            (Self::Axis, ModelingOperation::MoveFace(m)) => m.axis = None,
            (Self::Profiles, ModelingOperation::Coil(c)) => c.profile = None,
            (field, ModelingOperation::Datum(datum)) => field.clear_datum(datum),
            (Self::Center, ModelingOperation::Gear(g)) => g.center = GearCenter::Origin,
            (Self::Centers, ModelingOperation::Hole(h)) => unplace(h),
            (Self::References, ModelingOperation::Hole(h)) => h.references.clear(),
            (Self::Profiles, ModelingOperation::Sweep(s)) => {
                s.regions = RegionSelection::Regions(vec![]);
            }
            (Self::Path, ModelingOperation::Sweep(s)) => s.set_path_curves(Vec::new()),
            (Self::GuideRail, ModelingOperation::Sweep(s)) => {
                if let Some(guide) = &mut s.guide {
                    guide.rail.curves.clear();
                }
            }
            (Self::Sections, ModelingOperation::Loft(l)) => {
                l.sections.clear();
                l.points.clear();
            }
            (Self::Centerline, ModelingOperation::Loft(l)) => l.centerline.curves.clear(),
            (Self::Features, ModelingOperation::Pattern(p)) => {
                *p.source_mut() = PatternSource::Features(Vec::new());
            }
            (Self::Bodies, ModelingOperation::Pattern(p)) => {
                if let PatternSource::Bodies { bodies, .. } = p.source_mut() {
                    bodies.clear();
                }
            }
            (Self::Plane, ModelingOperation::Pattern(Pattern::Mirror { plane, .. })) => {
                *plane = SketchPlane::World(Plane::YZ);
            }
            (Self::Axis, ModelingOperation::Pattern(Pattern::Circular { axis, .. })) => {
                *axis = Axis::world(WorldAxis::Z);
            }
            (Self::Axis, ModelingOperation::Pattern(Pattern::Linear { direction, .. })) => {
                *direction = Axis::world(WorldAxis::X);
            }
            (Self::MoveBody, ModelingOperation::Move(m)) => m.body = None,
            (Self::AlignFrom, operation) => {
                if let Some(align) = align_of_mut(operation) {
                    crate::align::repick(align, None, |align| align.from = None);
                }
            }
            (Self::AlignTo, operation) => {
                if let Some(align) = align_of_mut(operation) {
                    crate::align::repick(align, None, |align| align.to = None);
                }
            }
            (Self::Target, ModelingOperation::Combine(c)) => c.target = None,
            (Self::Tools, ModelingOperation::Combine(c)) => c.tools.clear(),
            (Self::Bodies, ModelingOperation::Split(s)) => s.bodies.clear(),
            (Self::Splitter, ModelingOperation::Split(s)) => s.tool = None,
            (Self::Curve, ModelingOperation::Rib(r)) => r.curve.curves.clear(),
            (Self::Curve, ModelingOperation::ContourFlange(f)) => f.curve.curves.clear(),
            (Self::Bodies, ModelingOperation::Scale(s)) => s.bodies.clear(),
            (Self::Vertex, ModelingOperation::Scale(s)) => s.center = ScaleCenter::Vertex(None),
            (Self::Plane, ModelingOperation::ReferenceImage(i)) => {
                i.plane = SketchPlane::default();
            }
            _ => {}
        }
    }

    fn clear_datum(self, datum: &mut DatumPlane) {
        match (self, &mut datum.kind) {
            (Self::Plane, _) => datum.base = SketchPlane::World(Plane::XY),
            (Self::Axis, kind) => {
                if let Some(line) = kind.line_mut() {
                    *line = None;
                }
            }
            (Self::SecondAxis, DatumKind::Point(DatumPoint::Lines { second, .. })) => {
                *second = None;
            }
            (
                Self::SecondPlane,
                DatumKind::Midway { second } | DatumKind::Axis(DatumAxis::Planes { second, .. }),
            ) => *second = None,
            (
                Self::Points,
                DatumKind::Points { points, .. }
                | DatumKind::Axis(DatumAxis::Points { points, .. }),
            ) => points.clear(),
            (
                Self::Point,
                DatumKind::LineAndPoint { point, .. } | DatumKind::Point(DatumPoint::At { point }),
            ) => *point = None,
            (Self::Cylinder, DatumKind::Tangent { face, .. }) => *face = None,
            _ => {}
        }
    }

    /// Shows the field's current value as viewport picks.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per field keeps each field's seeding together"
    )]
    fn seed<'a>(
        self,
        operation: &ModelingOperation,
        marks: &[PieceMark],
        state: &mut ModelingViewportState,
        steps: &[Step],
        inputs: &dyn ProjectInputs,
        built: &dyn Fn() -> &'a BuiltModel,
    ) {
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) => {
                state
                    .view
                    .selected
                    .extend(e.faces.iter().map(|r| to_pick(r, SubshapeKind::Face)));
                if let RegionSelection::Regions(list) = &e.regions {
                    state.view.picked_regions =
                        seed_regions(state, e.sketch_id, list, steps, inputs);
                }
            }
            (
                Self::EndFace,
                ModelingOperation::Extrude(Extrude { extent, .. })
                | ModelingOperation::Hole(Hole { extent, .. }),
            ) => match extent {
                ExtrudeExtent::UpToFace(face) => {
                    state
                        .view
                        .selected
                        .insert(to_pick(face, SubshapeKind::Face));
                }
                ExtrudeExtent::UpToDatum(id) => state.view.selected_datums = vec![*id],
                _ => {}
            },
            (Self::Edges, ModelingOperation::Fillet(f)) => {
                if let FilletTarget::Edges(edges) = &f.target {
                    state
                        .view
                        .selected
                        .extend(edges.iter().map(|r| to_pick(r, SubshapeKind::Edge)));
                }
            }
            (Self::SetEdges(id), ModelingOperation::Fillet(f)) => {
                state.view.selected.extend(
                    f.set(id)
                        .into_iter()
                        .flat_map(|s| &s.edges)
                        .map(|r| to_pick(r, SubshapeKind::Edge)),
                );
            }
            (Self::Edges, ModelingOperation::Chamfer(c)) => {
                let ChamferTarget::Edges(edges) = &c.target;
                state
                    .view
                    .selected
                    .extend(edges.iter().map(|r| to_pick(r, SubshapeKind::Edge)));
            }
            (Self::Edges, ModelingOperation::Flange(f)) => {
                state
                    .view
                    .selected
                    .extend(f.edges.iter().map(|r| to_pick(r, SubshapeKind::Edge)));
            }
            (Self::Face, ModelingOperation::ConvertToSheet(c)) => {
                let face = c.face.iter().map(|r| to_pick(r, SubshapeKind::Face));
                state.view.selected.extend(face);
            }
            (Self::Edges, ModelingOperation::ConvertToSheet(c)) => show_edges(state, &c.bends),
            (
                Self::Faces,
                ModelingOperation::Shell(Shell { faces, .. })
                | ModelingOperation::Draft(DraftFaces { faces, .. })
                | ModelingOperation::DeleteFace(DeleteFace { faces })
                | ModelingOperation::OffsetFace(OffsetFace { faces, .. })
                | ModelingOperation::MoveFace(MoveFace { faces, .. })
                | ModelingOperation::Thicken(Thicken { faces, .. })
                | ModelingOperation::Thread(ThreadStep { faces, .. }),
            ) => {
                state
                    .view
                    .selected
                    .extend(faces.iter().map(|r| to_pick(r, SubshapeKind::Face)));
            }
            (Self::Rim, ModelingOperation::Lid(l)) => {
                let picks = l.rim.iter().map(|rim| to_pick(rim, rim.name.kind));
                state.view.selected.extend(picks);
            }
            (Self::Profiles, ModelingOperation::Revolve(r)) => {
                if let RegionSelection::Regions(list) = &r.regions {
                    state.view.picked_regions =
                        seed_regions(state, r.sketch_id, list, steps, inputs);
                }
            }
            (Self::Axis | Self::SecondAxis, operation) => {
                match axis_in(self, operation).map(|axis| &axis.reference) {
                    Some(AxisRef::SketchLine { sketch, entity }) => {
                        state.view.picked_curves = vec![(*sketch, *entity)];
                    }
                    Some(AxisRef::Edge(edge)) => {
                        state
                            .view
                            .selected
                            .insert(to_pick(edge, SubshapeKind::Edge));
                    }
                    Some(AxisRef::Face(face)) => {
                        state
                            .view
                            .selected
                            .insert(to_pick(face, SubshapeKind::Face));
                    }
                    Some(AxisRef::World(_) | AxisRef::Datum(_) | AxisRef::DatumAxis(_)) | None => {}
                }
            }
            (Self::Points | Self::Point, ModelingOperation::Datum(d)) => {
                state.view.picked_points = d.kind.points().iter().map(PointPick::of).collect();
            }
            (
                Self::Cylinder,
                ModelingOperation::Datum(DatumPlane {
                    kind:
                        DatumKind::Tangent {
                            face: Some(face), ..
                        },
                    ..
                }),
            ) => {
                state
                    .view
                    .selected
                    .insert(to_pick(face, SubshapeKind::Face));
            }
            (Self::Plane | Self::SecondPlane, operation) => match plane_in(self, operation) {
                Some(SketchPlane::Face { reference, .. }) => {
                    state
                        .view
                        .selected
                        .insert(to_pick(reference, SubshapeKind::Face));
                }
                Some(SketchPlane::World(plane)) => {
                    state.inbox.held_plane = Some(PlaneCandidate::World(*plane));
                }
                Some(SketchPlane::Datum(id)) => {
                    state.inbox.held_plane = Some(PlaneCandidate::Datum(*id));
                }
                Some(SketchPlane::Offset { .. }) | None => {}
            },
            (Self::Profiles, ModelingOperation::Sweep(s)) => {
                if let RegionSelection::Regions(list) = &s.regions {
                    state.view.picked_regions =
                        seed_regions(state, s.profile_sketch, list, steps, inputs);
                }
            }
            (Self::Profiles, ModelingOperation::Coil(c)) => {
                if let Some(CoilProfile {
                    sketch_id,
                    regions: RegionSelection::Regions(list),
                }) = &c.profile
                {
                    state.view.picked_regions =
                        seed_regions(state, *sketch_id, list, steps, inputs);
                }
            }
            (Self::Path, ModelingOperation::Sweep(s)) => {
                show_path(&s.path_curves(), state);
            }
            (Self::GuideRail, ModelingOperation::Sweep(s)) => {
                if let Some(guide) = &s.guide {
                    state.view.picked_curves = chain_picks(&guide.rail);
                }
            }
            (Self::Centerline, ModelingOperation::Loft(l)) => {
                state.view.picked_curves = chain_picks(&l.centerline);
            }
            (Self::Curve, ModelingOperation::Rib(r)) => {
                state.view.picked_curves = chain_picks(&r.curve);
            }
            (Self::Curve, ModelingOperation::ContourFlange(f)) => {
                state.view.picked_curves = chain_picks(&f.curve);
            }
            (Self::Sections, ModelingOperation::Loft(l)) => {
                state.view.picked_regions = l
                    .sections
                    .iter()
                    .filter(|id| l.point_of(**id).is_none())
                    .filter_map(|id| Some((*id, first_region(steps, *id, inputs)?)))
                    .collect();
                state.view.picked_points = l
                    .points
                    .iter()
                    .filter(|p| {
                        sketch_of(steps, p.sketch)
                            .is_some_and(|s| s.points.iter().any(|(id, _)| *id == p.point))
                    })
                    .map(|p| PointPick::Sketch {
                        sketch: p.sketch,
                        point: p.point,
                    })
                    .collect();
            }
            (Self::Features, ModelingOperation::Pattern(p)) => {
                let built = built();
                state
                    .view
                    .selected
                    .extend(p.source_steps().iter().filter_map(|step| {
                        Some(to_pick(&built.face_of_step(*step)?, SubshapeKind::Face))
                    }));
            }
            (Self::Bodies, ModelingOperation::Pattern(p)) => {
                if let PatternSource::Bodies { bodies, .. } = p.source() {
                    let built = built();
                    state.view.selected.extend(
                        bodies
                            .iter()
                            .flat_map(|id| built.picked_body_faces(id, marks))
                            .map(|face| to_pick(&face, SubshapeKind::Face)),
                    );
                }
            }
            (Self::Target, ModelingOperation::Combine(c)) => {
                let built = built();
                state.view.selected.extend(
                    c.target
                        .iter()
                        .flat_map(|id| built.picked_body_faces(id, marks))
                        .map(|face| to_pick(&face, SubshapeKind::Face)),
                );
            }
            (Self::Tools, ModelingOperation::Combine(c)) => {
                let built = built();
                state.view.selected.extend(
                    c.tools
                        .iter()
                        .flat_map(|id| built.picked_body_faces(id, marks))
                        .map(|face| to_pick(&face, SubshapeKind::Face)),
                );
            }
            (
                Self::Bodies,
                ModelingOperation::Split(Split { bodies, .. })
                | ModelingOperation::Scale(Scale { bodies, .. }),
            ) => {
                let built = built();
                state.view.selected.extend(
                    bodies
                        .iter()
                        .flat_map(|id| built.picked_body_faces(id, marks))
                        .map(|face| to_pick(&face, SubshapeKind::Face)),
                );
            }
            (Self::Vertex, ModelingOperation::Scale(s)) => {
                if let ScaleCenter::Vertex(Some(vertex)) = &s.center {
                    state.view.picked_snaps =
                        SnapPick::of_vertex(vertex, built()).into_iter().collect();
                }
            }
            (Self::Splitter, ModelingOperation::Split(s)) => match &s.tool {
                Some(SplitTool::Face(face)) => {
                    state
                        .view
                        .selected
                        .insert(to_pick(face, SubshapeKind::Face));
                }
                Some(SplitTool::World(plane)) => {
                    state.inbox.held_plane = Some(PlaneCandidate::World(*plane));
                }
                Some(SplitTool::Datum(id)) => {
                    state.inbox.held_plane = Some(PlaneCandidate::Datum(*id));
                }
                None => {}
            },
            (Self::Center, ModelingOperation::Gear(g)) => match &g.center {
                GearCenter::Origin => {}
                GearCenter::Face(face) => {
                    state
                        .view
                        .selected
                        .insert(to_pick(face, SubshapeKind::Face));
                }
                GearCenter::Edge(edge) => {
                    state
                        .view
                        .selected
                        .insert(to_pick(edge, SubshapeKind::Edge));
                }
                GearCenter::Point { sketch, point } => {
                    state.view.picked_points = vec![PointPick::Sketch {
                        sketch: *sketch,
                        point: *point,
                    }];
                }
            },
            (Self::Centers, ModelingOperation::Hole(h)) => {
                state.view.picked_points = seed_centers(h, steps, built);
            }
            (Self::References, ModelingOperation::Hole(h)) => {
                state.view.selected.extend(
                    h.references
                        .iter()
                        .map(|r| to_pick(&r.edge, SubshapeKind::Edge)),
                );
            }
            (Self::AlignFrom | Self::AlignTo, operation) => {
                if let Some(align) = align_of(operation) {
                    crate::align::seed(self, align, state, built());
                }
            }
            _ => {}
        }
    }

    /// Keeps the picks a click into the field could make. Faces stand for their
    /// edges in an edge field, the selected body row for its faces in a body field
    /// and the selected Design tree rows for their faces `row_faces` in the Features field.
    #[allow(clippy::too_many_lines)]
    fn admit(
        self,
        operation: &ModelingOperation,
        picks: &mut ModelingViewportState,
        body: Option<&BodyId>,
        row_faces: &[TopoRef],
        context: &ReadContext,
        boundary_edges: &dyn Fn(&[Fingerprint]) -> Vec<Vec<TopoRef>>,
    ) {
        let mode = self.mode(operation);
        let by_face = !matches!(operation, ModelingOperation::ConvertToSheet(_));
        if mode == PickMode::Edges && self != Self::References && by_face {
            let faces: Vec<_> = picks
                .view
                .selected
                .iter()
                .filter(|p| p.kind == SubshapeKind::Face)
                .map(|p| p.fingerprint)
                .collect();
            if !faces.is_empty() {
                let picked = &picks.view.selected;
                let mut edges = Picks::default();
                let mut around = boundary_edges(&faces).into_iter();
                for pick in picked.iter() {
                    if pick.kind != SubshapeKind::Face {
                        edges.insert(pick.clone());
                        continue;
                    }
                    for edge in around.next().unwrap_or_default() {
                        let same = |p: &&SelectedPick| p.fingerprint == edge.fingerprint;
                        if edges.iter().any(|e| same(&e)) {
                            continue;
                        }
                        // An edge also picked by itself stays that pick.
                        let own = picked.iter().filter(same).cloned();
                        edges.extend(own);
                        if !edges.iter().any(|e| same(&e)) {
                            edges.insert(to_pick(&edge, SubshapeKind::Edge));
                        }
                    }
                }
                picks.view.selected = edges.into();
            }
        }
        // A circular edge stands for its center on the flat face it bounds.
        if self == Self::Centers {
            let centers: Vec<PointPick> = picks
                .view
                .selected
                .iter()
                .filter(|p| p.kind == SubshapeKind::Edge)
                .filter_map(|p| (context.circle_center)(&p.reference(), None))
                .collect();
            for center in centers {
                // Both rims of a hole stand for the same sketch point.
                if !picks.view.picked_points.contains(&center) {
                    picks.view.picked_points.push(center);
                }
            }
        }
        // A circle of a sketch stands for its center.
        if matches!(self, Self::Center | Self::Centers) {
            let sketch_centers: Vec<PointPick> = picks
                .view
                .picked_curves
                .iter()
                .filter_map(|&(sketch, curve)| {
                    let point = curve_center(context, sketch, curve)?;
                    Some(PointPick::Sketch { sketch, point })
                })
                .collect();
            picks.view.picked_points.extend(sketch_centers);
            // A face stands for the spot it was clicked at.
            if picks.view.picked_points.is_empty() {
                let spot = clicked_face(&picks.view);
                picks.view.picked_points.extend(spot);
            }
        }
        // The faces selected for an Align are its From and To.
        if self == Self::MoveBody && align_of(operation).is_some() {
            picks.view.selected = Shared::default();
        }
        if mode == PickMode::ExactPoints {
            let centers = centers_of(&picks.view, context);
            picks.view.picked_points.retain(|p| p.reference().is_some());
            picks
                .view
                .picked_points
                .extend(centers.iter().map(PointPick::of));
        }
        // A line beside a circle is the line, the circle's center the point.
        if self == Self::Axis && through_line(operation) {
            let selected = &picks.view.selected;
            let straight = selected.iter().any(|p| is_straight(p, context));
            if straight || !picks.view.picked_curves.is_empty() {
                picks.view.selected.retain(|p| is_straight(p, context));
            }
        }
        if let (true, Some(body)) = (self.picks_bodies(), body) {
            picks.view.selected.extend(
                (context.body_faces)(body)
                    .iter()
                    .map(|face| to_pick(face, SubshapeKind::Face)),
            );
        }
        if self == Self::Features {
            let faces = row_faces.iter();
            picks
                .view
                .selected
                .extend(faces.map(|face| to_pick(face, SubshapeKind::Face)));
        }
        picks.view.selected.retain(|p| match mode {
            PickMode::Edges | PickMode::CurvesAndEdges => p.kind == SubshapeKind::Edge,
            PickMode::Faces | PickMode::FacesOrDatums | PickMode::PlanesOrFaces => {
                p.kind == SubshapeKind::Face
            }
            PickMode::Axis | PickMode::PartSnaps { .. } => {
                matches!(p.kind, SubshapeKind::Edge | SubshapeKind::Face)
            }
            PickMode::Rim => p.kind == SubshapeKind::Edge || p.planar,
            PickMode::Profiles | PickMode::Plane => p.kind == SubshapeKind::Face && p.planar,
            PickMode::Center => match p.kind {
                SubshapeKind::Face => p.planar,
                SubshapeKind::Edge => (context.is_round)(&p.reference()),
                SubshapeKind::Vertex => false,
            },
            _ => false,
        });
        if !matches!(
            mode,
            PickMode::Plane
                | PickMode::PlanesOrFaces
                | PickMode::Axis
                | PickMode::FacesOrDatums
                | PickMode::PartSnaps { planes: true }
        ) {
            picks.view.selected_datums.clear();
        }
        if !matches!(
            mode,
            PickMode::Regions | PickMode::Sections | PickMode::Profiles
        ) {
            picks.view.picked_regions.clear();
        }
        // Profiles take the selected regions over the faces they lie on.
        if mode == PickMode::Profiles && !picks.view.picked_regions.is_empty() {
            picks.view.selected = Shared::default();
        }
        if !matches!(
            mode,
            PickMode::Curves | PickMode::CurvesAndEdges | PickMode::Axis
        ) {
            picks.view.picked_curves.clear();
        }
        if !matches!(
            mode,
            PickMode::Points | PickMode::ExactPoints | PickMode::Sections | PickMode::Center
        ) {
            picks.view.picked_points.clear();
        }
        if !matches!(
            mode,
            PickMode::Snaps | PickMode::PartSnaps { .. } | PickMode::Corners
        ) {
            picks.view.picked_snaps.clear();
        }
    }

    /// Writes the viewport picks into the operation, dropping picks the
    /// field cannot hold from `state`.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per field keeps each field's reading together"
    )]
    fn read(
        self,
        operation: &mut ModelingOperation,
        state: &mut ModelingViewportState,
        context: &ReadContext,
    ) {
        let steps = context.steps;
        // Picks already in the field keep their order, new ones follow.
        let refs = |state: &ModelingViewportState, kind, current: &[TopoRef]| -> Vec<TopoRef> {
            let mut refs: Vec<TopoRef> = state
                .view
                .selected
                .iter()
                .filter(|p| p.kind == kind)
                .map(SelectedPick::reference)
                .collect();
            refs.sort_by_key(|r| {
                current
                    .iter()
                    .position(|c| c.name == r.name)
                    .unwrap_or(usize::MAX)
            });
            refs
        };
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) => {
                unpick_pulled_sources(state, context.draft_id);
                state
                    .view
                    .selected
                    .retain(|p| p.kind == SubshapeKind::Face && p.planar);
                // The kind picked last replaces the other.
                if e.faces.is_empty() {
                    if !state.view.selected.is_empty() {
                        state.view.picked_regions.clear();
                    }
                } else if !state.view.picked_regions.is_empty() {
                    state.view.selected = Shared::default();
                }
                if state.view.selected.is_empty() {
                    let (sketch_id, regions) =
                        read_profiles(state, e.sketch_id, &e.regions, context);
                    extrude::take_regions(e, sketch_id, regions);
                } else {
                    let faces = refs(state, SubshapeKind::Face, &e.faces);
                    extrude::take_faces(e, faces);
                }
            }
            (Self::Profiles, ModelingOperation::Revolve(r)) => {
                (r.sketch_id, r.regions) = read_profiles(state, r.sketch_id, &r.regions, context);
            }
            (Self::Axis | Self::SecondAxis, operation) => {
                read_axis(self, operation, state, context);
            }
            (Self::Profiles, ModelingOperation::Sweep(s)) => {
                (s.profile_sketch, s.regions) =
                    read_profiles(state, s.profile_sketch, &s.regions, context);
            }
            (Self::Profiles, ModelingOperation::Coil(c)) => {
                let (sketch_id, held) = c.profile.clone().map_or_else(
                    || (Uuid::nil(), RegionSelection::Regions(vec![])),
                    |p| (p.sketch_id, p.regions),
                );
                let (sketch_id, regions) = read_profiles(state, sketch_id, &held, context);
                c.profile =
                    (!matches!(&regions, RegionSelection::Regions(list) if list.is_empty()))
                        .then_some(CoilProfile { sketch_id, regions });
            }
            (Self::Path, ModelingOperation::Sweep(s)) => {
                read_path(s, state, context);
            }
            (Self::GuideRail, ModelingOperation::Sweep(s)) => {
                if let Some(guide) = &mut s.guide {
                    let rail = (&mut guide.rail.sketch, &mut guide.rail.curves);
                    read_chain(rail, tangent(s.chain), state, steps);
                }
            }
            (Self::Centerline, ModelingOperation::Loft(l)) => read_chain(
                (&mut l.centerline.sketch, &mut l.centerline.curves),
                tangent(true),
                state,
                steps,
            ),
            (Self::Curve, ModelingOperation::Rib(r)) => read_chain(
                (&mut r.curve.sketch, &mut r.curve.curves),
                Some(Sketch::drawn_chain),
                state,
                steps,
            ),
            (Self::Curve, ModelingOperation::ContourFlange(f)) => read_chain(
                (&mut f.curve.sketch, &mut f.curve.curves),
                Some(Sketch::drawn_chain),
                state,
                steps,
            ),
            (Self::Sections, ModelingOperation::Loft(l)) => read_sections(l, state),
            (Self::Features, ModelingOperation::Pattern(p)) => {
                state
                    .view
                    .selected
                    .retain(|pick| pick.name.step != context.draft_id);
                let mut features: Vec<Uuid> = Vec::new();
                for pick in state.view.selected.iter() {
                    if !features.contains(&pick.name.step) {
                        features.push(pick.name.step);
                    }
                }
                let current = p.source_steps();
                features.sort_by_key(|f| current.iter().position(|c| c == f).unwrap_or(usize::MAX));
                *p.source_mut() = PatternSource::Features(features);
            }
            (Self::Bodies, ModelingOperation::Pattern(p)) => {
                let PatternSource::Bodies { bodies, .. } = p.source_mut() else {
                    return;
                };
                read_bodies(bodies, state, context);
            }
            (
                Self::Bodies,
                ModelingOperation::Split(Split { bodies, .. })
                | ModelingOperation::Scale(Scale { bodies, .. }),
            ) => read_bodies(bodies, state, context),
            (Self::Vertex, ModelingOperation::Scale(s)) => {
                let Some(corner) = state.view.picked_snaps.pop() else {
                    return;
                };
                if let Some(vertex) = (context.vertex_of)(&corner) {
                    s.center = ScaleCenter::Vertex(Some(Box::new(vertex)));
                }
                state.view.picked_snaps = vec![corner];
            }
            (Self::Splitter, ModelingOperation::Split(s)) => {
                if let Some(plane) = read_datum(state) {
                    s.tool = Some(split_tool(plane));
                    return;
                }
                let current = match &s.tool {
                    Some(SplitTool::Face(face)) => Some(&face.name),
                    _ => None,
                };
                if let Some(pick) = read_newest_pick(state, current) {
                    s.tool = Some(SplitTool::Face(Box::new(pick.reference())));
                }
            }
            (Self::Center, ModelingOperation::Gear(g)) => read_center(g, state),
            (Self::Centers, ModelingOperation::Hole(h)) => read_centers(h, state, context),
            (Self::References, ModelingOperation::Hole(h)) => read_references(h, state, context),
            (Self::Plane | Self::SecondPlane, operation) => {
                let current = plane_in(self, operation).cloned().unwrap_or_default();
                if let Some(picked) = read_datum(state).or_else(|| read_face_plane(state, &current))
                {
                    put_plane(self, operation, picked, context.model);
                }
            }
            (
                Self::Points,
                ModelingOperation::Datum(DatumPlane {
                    kind:
                        kind @ (DatumKind::Points { .. } | DatumKind::Axis(DatumAxis::Points { .. })),
                    ..
                }),
            ) => {
                let full = kind.points_needed();
                let (DatumKind::Points { points, .. }
                | DatumKind::Axis(DatumAxis::Points { points, .. })) = kind
                else {
                    return;
                };
                let picked = picked_points(state);
                points.retain(|held| picked.iter().any(|p| p.is_same(held)));
                for point in &picked {
                    if points.iter().all(|held| !held.is_same(point)) {
                        let lost = |held: &PointRef| context.model.point_at(held).is_none();
                        datum::take_point(points, full, context.model.with_neighbors(point), lost);
                    }
                }
                state.view.picked_points = points.iter().map(PointPick::of).collect();
            }
            (
                Self::Point,
                ModelingOperation::Datum(DatumPlane {
                    kind:
                        DatumKind::LineAndPoint { point: held, .. }
                        | DatumKind::Point(DatumPoint::At { point: held }),
                    ..
                }),
            ) => {
                let new = picked_points(state)
                    .into_iter()
                    .rfind(|p| held.as_ref().is_none_or(|held| !held.is_same(p)));
                if let Some(new) = new {
                    *held = Some(context.model.with_neighbors(&new));
                }
                state.view.picked_points = held.iter().map(PointPick::of).collect();
            }
            (
                Self::Cylinder,
                ModelingOperation::Datum(DatumPlane {
                    kind: DatumKind::Tangent { face, .. },
                    ..
                }),
            ) => {
                state
                    .view
                    .selected
                    .retain(|p| datum::is_cylinder(context.model, &p.reference()));
                let current = face.as_ref().map(|face| face.name.clone());
                if let Some(pick) = read_newest_pick(state, current.as_ref()) {
                    *face = Some(Box::new(pick.reference()));
                }
            }
            (Self::EndFace, ModelingOperation::Extrude(e)) => {
                if let Some(datum) = read_end_datum(state, &e.extent) {
                    extrude::end_on_datum(e, datum);
                    return;
                }
                let current = match &e.extent {
                    ExtrudeExtent::UpToFace(face) => Some(&face.name),
                    _ => None,
                };
                if let Some(pick) = read_newest_pick(state, current) {
                    extrude::end_on_face(e, pick.reference());
                    state.view.selected_datums.clear();
                }
            }
            (Self::EndFace, ModelingOperation::Hole(h)) => {
                if let Some(datum) = read_end_datum(state, &h.extent) {
                    h.extent = ExtrudeExtent::UpToDatum(datum);
                    return;
                }
                let current = match &h.extent {
                    ExtrudeExtent::UpToFace(face) => Some(&face.name),
                    _ => None,
                };
                if let Some(pick) = read_newest_pick(state, current) {
                    h.extent = ExtrudeExtent::UpToFace(Box::new(pick.reference()));
                    state.view.selected_datums.clear();
                }
            }
            (Self::Edges, ModelingOperation::Fillet(f)) => {
                let current = match &f.target {
                    FilletTarget::Edges(edges) => edges.as_slice(),
                    _ => &[],
                };
                f.target = FilletTarget::Edges(refs(state, SubshapeKind::Edge, current));
            }
            (Self::SetEdges(id), ModelingOperation::Fillet(f)) => {
                if let Some(set) = f.more_sets.iter_mut().find(|s| s.id == id) {
                    set.edges = refs(state, SubshapeKind::Edge, &set.edges);
                }
            }
            (Self::Edges, ModelingOperation::Chamfer(c)) => {
                let ChamferTarget::Edges(current) = &c.target;
                c.target = ChamferTarget::Edges(refs(state, SubshapeKind::Edge, current));
            }
            (Self::Edges, ModelingOperation::Flange(f)) => {
                f.edges = refs(state, SubshapeKind::Edge, &f.edges);
            }
            (Self::Face, ModelingOperation::ConvertToSheet(c)) => {
                let current = c.face.as_ref().map(|face| &face.name);
                if let Some(pick) = read_newest_pick(state, current) {
                    // The held reference stays while its face is picked again.
                    if current != Some(&pick.name) {
                        c.face = Some(pick.reference());
                    }
                }
            }
            (Self::Edges, ModelingOperation::ConvertToSheet(c)) => {
                c.bends = refs(state, SubshapeKind::Edge, &c.bends);
            }
            (
                Self::Faces,
                ModelingOperation::Shell(Shell { faces, .. })
                | ModelingOperation::Draft(DraftFaces { faces, .. })
                | ModelingOperation::DeleteFace(DeleteFace { faces })
                | ModelingOperation::OffsetFace(OffsetFace { faces, .. })
                | ModelingOperation::MoveFace(MoveFace { faces, .. })
                | ModelingOperation::Thicken(Thicken { faces, .. }),
            ) => {
                *faces = refs(state, SubshapeKind::Face, faces);
            }
            (Self::Rim, ModelingOperation::Lid(l)) => {
                let current = l.rim.as_ref().map(|rim| &rim.name);
                if let Some(pick) = read_newest_pick(state, current) {
                    l.rim = Some(pick.reference());
                }
            }
            (Self::Faces, ModelingOperation::Thread(t)) => {
                state.view.selected.retain(|p| (context.round)(p));
                t.faces = refs(state, SubshapeKind::Face, &t.faces);
            }
            (Self::MoveBody, ModelingOperation::Move(m)) => {
                // A pick on another body than the current one replaces it.
                let current = m.body.as_ref().and_then(|id| context.body_now(id));
                let picked: Vec<_> = state
                    .view
                    .selected
                    .iter()
                    .filter_map(|p| Some((p.clone(), (context.body_of)(&p.name)?)))
                    .collect();
                let Some((pick, body)) = picked
                    .iter()
                    .find(|(_, body)| current.as_ref() != Some(&body.id))
                    .or_else(|| picked.first())
                    .cloned()
                else {
                    return;
                };
                state.view.selected.retain(|p| *p == pick);
                m.pivot = default_pivot(&body.shape).unwrap_or(m.pivot);
                m.body = Some(body.id);
            }
            (Self::AlignFrom, ModelingOperation::Move(m)) => {
                crate::align::read_from(m, state, context.model);
            }
            (Self::AlignTo, ModelingOperation::Move(m)) => {
                crate::align::read_to(m, state, context.model);
            }
            (Self::Target, ModelingOperation::Combine(c)) => {
                // A pick on another body than the current one replaces it.
                let current = c.target.as_ref().and_then(|id| context.body_now(id));
                let picked: Vec<Body> = state
                    .view
                    .selected
                    .iter()
                    .filter_map(|p| (context.body_of)(&p.name))
                    .collect();
                let Some(body) = picked
                    .iter()
                    .find(|body| current.as_ref() != Some(&body.id))
                    .or_else(|| picked.first())
                else {
                    return;
                };
                state.view.selected = (context.body_faces)(&body.id)
                    .iter()
                    .map(|face| to_pick(face, SubshapeKind::Face))
                    .collect();
                c.tools
                    .retain(|tool| context.body_now(tool).as_ref() != Some(&body.id));
                c.target = Some(body.id.clone());
            }
            (Self::Tools, ModelingOperation::Combine(c)) => {
                if let Some(target) = &c.target {
                    let faces = (context.body_faces)(target);
                    state
                        .view
                        .selected
                        .retain(|p| faces.iter().all(|face| face.name != p.name));
                }
                read_bodies(&mut c.tools, state, context);
            }
            _ => {}
        }
    }
}

/// What reading picks into a field may look up.
struct ReadContext<'a> {
    steps: &'a [Step],
    /// The sketches as the model solved them, with their projections.
    sketches: &'a [(Uuid, Sketch)],
    inputs: &'a dyn ProjectInputs,
    draft_id: Uuid,
    model: &'a BuiltModel,
    gives_axis: &'a dyn Fn(&AxisRef) -> bool,
    face_frame: &'a dyn Fn(&TopoRef, &PlaneFrame) -> Option<ResolvedFrame>,
    /// The place a click on a cylinder gives a hole, `None` on any other face.
    cylinder_place: &'a dyn Fn(&TopoRef, [f64; 3]) -> Option<OnCylinder>,
    /// A straight edge flattened onto a face hole's plane.
    hole_edge: &'a dyn Fn(&TopoRef, &ResolvedFrame) -> Option<EdgeLine>,
    /// Whether an edge is a circle or a part of one.
    is_round: &'a dyn Fn(&TopoRef) -> bool,
    /// Where a hole's first center lies in its plane.
    hole_center: &'a dyn Fn(&Hole, &ResolvedFrame) -> Option<Point2D>,
    /// What a hole at the center of a circular edge sits on, on the given flat face or the one it bounds.
    circle_center: &'a dyn Fn(&TopoRef, Option<&TopoRef>) -> Option<PointPick>,
    /// Whether the pick is the wall of a rod or a hole.
    round: &'a dyn Fn(&SelectedPick) -> bool,
    body_of: &'a dyn Fn(&TopoName) -> Option<Body>,
    body_faces: &'a dyn Fn(&BodyId) -> Vec<TopoRef>,
    vertex_of: &'a dyn Fn(&SnapPick) -> Option<TopoRef>,
    rounding: Rounding,
    /// The edges carrying on smoothly from an edge and the edge itself, `None` when it is gone.
    edge_chain: &'a dyn Fn(&TopoRef) -> Option<Vec<TopoRef>>,
    /// Whether an edge is still there in one piece.
    holds_edge: &'a dyn Fn(&TopoRef) -> bool,
}

impl ReadContext<'_> {
    /// The id the body picked as `id` has now, `None` when it is gone.
    fn body_now(&self, id: &BodyId) -> Option<BodyId> {
        self.model.body(id).map(|body| body.id.clone())
    }
}

/// The selection made before a tool opens, which seeds the tool's pick fields.
#[derive(Debug, Default)]
pub struct Preselection {
    /// The viewport picks, with the walked sketches regions are read against.
    picks: ModelingViewportState,
    /// The body whose Parts row is selected.
    body: Option<BodyId>,
    /// The steps whose Design tree rows are selected.
    rows: Vec<Uuid>,
}

impl Preselection {
    /// The selected faces that stand for edges of `operation`, one for each of those edges.
    fn faces_of_edges(
        &self,
        operation: &ModelingOperation,
        model: &BuiltModel,
    ) -> Vec<ChamferSide> {
        let faces: Vec<(SelectedPick, Vec<SelectedPick>)> = self
            .picks
            .view
            .selected
            .iter()
            .filter(|p| p.kind == SubshapeKind::Face)
            .map(|face| {
                let edges = model.face_boundary_edges(&[face.fingerprint]).concat();
                let edges = edges.iter().map(|e| to_pick(e, SubshapeKind::Edge));
                (face.clone(), edges.collect())
            })
            .collect();
        crate::chamfer_sizes::faces_of_edges(operation, &faces)
    }

    /// The picks of plain selection in `state` and the selected body row.
    pub fn of(state: &ModelingViewportState, body: Option<BodyId>) -> Self {
        Self {
            picks: ModelingViewportState {
                view: modeling_workspace::viewport::state::ViewState {
                    // Features build on the own part only.
                    selected: state
                        .view
                        .selected
                        .iter()
                        .filter(|p| p.name.tag != NameTag::Inserted)
                        .cloned()
                        .collect(),
                    pick_order: state.view.pick_order.clone(),
                    selected_datums: state.view.selected_datums.clone(),
                    picked_regions: state.view.picked_regions.clone(),
                    picked_curves: state.view.picked_curves.clone(),
                    picked_points: state.view.picked_points.clone(),
                    picked_snaps: state.view.picked_snaps.clone(),
                    ..Default::default()
                }
                .into(),
                tools: modeling_workspace::viewport::state::Tools {
                    walked_sketches: state.tools.walked_sketches.clone(),
                    ..Default::default()
                }
                .into(),
                ..ModelingViewportState::default()
            },
            body,
            rows: Vec::new(),
        }
    }

    /// Whether the view holds no picks, whatever body row is selected.
    pub fn no_picks(&self) -> bool {
        no_picks(&self.picks)
    }

    pub fn has_faces(&self) -> bool {
        self.picks
            .view
            .selected
            .iter()
            .any(|p| p.kind == SubshapeKind::Face)
    }

    pub const fn body(&self) -> Option<&BodyId> {
        self.body.as_ref()
    }

    /// The Datum kind the picks ask for: a plane through three circles' centers or a line and a
    /// circle's center, Angle when the Axis field takes a picked edge or sketch line, Midway with
    /// two planes, flat faces or datums, Tangent with one cylinder.
    fn datum_kind(&self, context: &ReadContext) -> Option<DatumKind> {
        let view = &self.picks.view;
        let centers = centers_of(view, context).len();
        let lines = view
            .selected
            .iter()
            .filter(|p| is_straight(p, context))
            .count()
            + view
                .picked_curves
                .iter()
                .filter(|(sketch, curve)| curve_center(context, *sketch, *curve).is_none())
                .count();
        let cylinders = view
            .selected
            .iter()
            .filter(|p| datum::is_cylinder(context.model, &p.reference()))
            .count();
        match (lines, centers, cylinders) {
            (0, POINTS, _) => return Some(crate::params::DatumType::Points.start()),
            (0, AXIS_POINTS, _) => return Some(crate::params::DatumType::AxisPoints.start()),
            (1, 1, _) => return Some(crate::params::DatumType::EdgeAndPoint.start()),
            (0, 0, 1) => return Some(crate::params::DatumType::Tangent.start()),
            _ => {}
        }
        let mut picks = self.picks.clone();
        picks.view.selected.retain(|p| p.kind == SubshapeKind::Edge);
        picks.view.selected_datums.clear();
        let mut angle = ModelingOperation::Datum(DatumPlane {
            kind: crate::params::DatumType::Angle.start(),
            ..DatumPlane::default()
        });
        read_axis(PickField::Axis, &mut angle, &mut picks, context);
        if axis_of(&angle).is_some() {
            Some(crate::params::DatumType::Angle.start())
        } else if self
            .picks
            .view
            .selected
            .iter()
            .filter(|p| p.kind == SubshapeKind::Face && p.planar)
            .count()
            + self.picks.view.selected_datums.len()
            >= 2
        {
            Some(crate::params::DatumType::Midway.start())
        } else {
            None
        }
    }

    /// Adds the steps of the selected Design tree rows, whose features seed the Features field.
    #[must_use]
    pub fn with_rows(mut self, rows: Vec<Uuid>) -> Self {
        self.rows = rows;
        self
    }

    /// The picks with the step of each picked thread beside the step of its wall, so a pattern repeats a
    /// hole together with its thread.
    fn with_threads(&self, model: &BuiltModel) -> Self {
        let mut picks = self.picks.clone();
        let threads: Vec<Uuid> = picks
            .view
            .selected
            .iter()
            .filter_map(|pick| {
                // A copy of the thread already comes with the step that copied it.
                let own = |name: &&TopoName| {
                    name.thread_face().is_some() && Some(name.step) == pick.thread
                };
                pick.adjacency.iter().find(own)
            })
            .map(|flank| flank.step)
            .collect();
        for step in threads {
            if picks.view.selected.iter().all(|p| p.name.step != step) {
                let face = model.face_of_step(step);
                (picks.view.selected).extend(face.map(|face| to_pick(&face, SubshapeKind::Face)));
            }
        }
        Self {
            picks,
            body: self.body.clone(),
            rows: self.rows.clone(),
        }
    }

    /// Fills the pick fields of `operation` in dialog order, each with the picks
    /// it holds that no earlier field took. `row_faces` holds a face of the step of each selected
    /// Design tree row. `true` when a field took one. A Datum without a `typed` type first
    /// takes the one its picks ask for, an Extrude with profiles ends on a picked datum.
    #[allow(clippy::too_many_lines)]
    fn fill(
        &self,
        operation: &mut ModelingOperation,
        typed: bool,
        context: &ReadContext,
        boundary_edges: &dyn Fn(&[Fingerprint]) -> Vec<Vec<TopoRef>>,
        mut row_faces: &[TopoRef],
    ) -> Filled {
        if let ModelingOperation::Datum(datum) = operation {
            if let Some(kind) = self.datum_kind(context).filter(|_| !typed) {
                datum.kind = kind;
            }
        }
        if let ModelingOperation::Coil(coil) = operation {
            if !self.picks.view.picked_regions.is_empty() {
                coil.section = CoilSection::Sketch;
            }
        }
        if let ModelingOperation::Extrude(e) = &mut *operation {
            let flat_face = self
                .picks
                .view
                .selected
                .iter()
                .any(|p| p.kind == SubshapeKind::Face && p.planar);
            let profiles = !self.picks.view.picked_regions.is_empty() || flat_face;
            extrude::end_on_selected_datum(e, &self.picks.view.selected_datums, profiles);
        }
        let mut left = self.picks.clone();
        let mut body = self.body.clone();
        let mut took = false;
        for field in PickField::fields(operation) {
            let mut picks = left.clone();
            // Faces picked beside a body row, or while the only body is taken, are what a Split cuts with.
            let faces_cut = field == PickField::Bodies
                && matches!(&*operation, ModelingOperation::Split(split)
                    if body.is_some() || !split.bodies.is_empty());
            if faces_cut {
                picks.view.selected.clear();
            }
            field.admit(
                operation,
                &mut picks,
                body.as_ref(),
                row_faces,
                context,
                boundary_edges,
            );
            if no_picks(&picks) {
                continue;
            }
            // A face of the only body a new Scale starts with would take that body out again.
            if let (PickField::Bodies, ModelingOperation::Scale(scale)) = (field, &mut *operation) {
                scale.bodies.clear();
            }
            let before = operation.clone();
            field.read(operation, &mut picks, context);
            // A pick of what the field already holds, like the only body for Move, counts as taken.
            let kept = !no_picks(&picks) && field.summary(operation).is_some();
            if *operation == before && !kept {
                continue;
            }
            took = true;
            // Faces stand for their edges in an edge field.
            if field.mode(operation) == PickMode::Edges
                && !matches!(operation, ModelingOperation::ConvertToSheet(_))
            {
                left.view.selected.retain(|p| p.kind != SubshapeKind::Face);
            }
            if !faces_cut {
                left.view
                    .selected
                    .retain(|p| picks.view.selected.iter().all(|q| q.name != p.name));
            }
            left.view.picked_regions.retain(|(sketch, region)| {
                picks
                    .view
                    .picked_regions
                    .iter()
                    .all(|(s, r)| s != sketch || r.key != region.key)
            });
            left.view
                .selected_datums
                .retain(|d| !picks.view.selected_datums.contains(d));
            left.view
                .picked_curves
                .retain(|c| !picks.view.picked_curves.contains(c));
            left.view
                .picked_points
                .retain(|p| !picks.view.picked_points.contains(p));
            left.view
                .picked_snaps
                .retain(|p| !picks.view.picked_snaps.contains(p));
            if field == PickField::Center {
                left.view.picked_curves.retain(|&(sketch, curve)| {
                    curve_center(context, sketch, curve).is_none_or(|point| {
                        !picks
                            .view
                            .picked_points
                            .contains(&PointPick::Sketch { sketch, point })
                    })
                });
            }
            if field == PickField::Centers {
                let faces = &picks.view.picked_points;
                left.view.selected.retain(|p| {
                    !faces.iter().any(
                        |point| matches!(point, PointPick::Face { face, .. } if face.name == p.name),
                    )
                });
                left.view.selected.retain(|p| {
                    p.kind != SubshapeKind::Edge
                        || (context.circle_center)(&p.reference(), None).is_none()
                });
                left.view
                    .picked_curves
                    .retain(|&(sketch, curve)| curve_center(context, sketch, curve).is_none());
            }
            if let (true, ModelingOperation::Datum(datum)) = (field.mode_is_points(), &*operation) {
                drop_centers(&mut left.view, datum.kind.points(), context);
            }
            if field.picks_bodies() {
                body = None;
            }
            if field == PickField::Features {
                row_faces = &[];
            }
        }
        Filled {
            took,
            dropped: describe(&left, body.is_some()),
            only_region: None,
            faces: Vec::new(),
        }
    }

    /// The picks no tool field takes when `face` or `datum` alone is used, as [`Filled::dropped`] says them.
    pub fn dropped_besides(&self, face: Option<&TopoName>, datum: Option<Uuid>) -> Option<String> {
        let mut left = self.picks.clone();
        left.view.selected.retain(|p| Some(&p.name) != face);
        left.view.selected_datums.retain(|d| Some(*d) != datum);
        describe(&left, self.body.is_some())
    }

    /// The datum picked first in the view.
    pub fn first_datum(&self) -> Option<Uuid> {
        self.picks.view.selected_datums.first().copied()
    }
}

/// What filling a new step's fields from a [`Preselection`] did.
#[derive(Debug, Default)]
pub struct Filled {
    /// A field took a pick.
    pub took: bool,
    /// The picks no field took, as "2 edges and 1 region".
    pub dropped: Option<String>,
    /// The only region of a sketch with projections, which the step picked by itself.
    pub only_region: Option<RegionRef>,
    /// The picked faces that stand for edges of a Fillet or Chamfer, one for each of those edges.
    pub faces: Vec<ChamferSide>,
}

/// Whether a pick into `field` sets the direction of a linear pattern.
pub const fn sets_direction(field: PickField, operation: &ModelingOperation) -> bool {
    matches!(
        (field, operation),
        (
            PickField::Axis | PickField::SecondAxis,
            ModelingOperation::Pattern(Pattern::Linear { .. })
        )
    )
}

/// The picks of `state`, and a selected body row when `body`, counted by kind.
pub fn describe(state: &ModelingViewportState, body: bool) -> Option<String> {
    let count = |n: usize, one: &str, many: &str| {
        (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
    };
    let of_kind = |kind| {
        state
            .view
            .selected
            .iter()
            .filter(|p| p.kind == kind)
            .count()
    };
    let parts: Vec<String> = [
        count(of_kind(SubshapeKind::Face), "face", "faces"),
        count(of_kind(SubshapeKind::Edge), "edge", "edges"),
        count(state.view.selected_datums.len(), "plane", "planes"),
        count(state.view.picked_regions.len(), "region", "regions"),
        count(state.view.picked_curves.len(), "curve", "curves"),
        count(state.view.picked_points.len(), "point", "points"),
        count(state.view.picked_snaps.len(), "snap", "snaps"),
        body.then(|| "1 body".into()),
    ]
    .into_iter()
    .flatten()
    .collect();
    match parts.as_slice() {
        [] => None,
        [one] => Some(one.clone()),
        [rest @ .., last] => Some(format!("{} and {last}", rest.join(", "))),
    }
}

/// The spot the only selected face was clicked at, `None` for one selected without a click on it,
/// like with a box.
fn clicked_face(view: &modeling_workspace::viewport::state::ViewState) -> Option<PointPick> {
    let mut faces = view
        .in_pick_order()
        .filter(|(pick, _)| pick.kind == SubshapeKind::Face);
    let (face, at) = faces.next()?;
    if faces.next().is_some() {
        return None;
    }
    Some(PointPick::Face {
        face: Box::new(face.clone()),
        at: at?.as_dvec3().to_array(),
        round: None,
    })
}

fn no_picks(state: &ModelingViewportState) -> bool {
    state.view.selected.is_empty()
        && state.view.selected_datums.is_empty()
        && state.view.picked_regions.is_empty()
        && state.view.picked_curves.is_empty()
        && state.view.picked_points.is_empty()
        && state.view.picked_snaps.is_empty()
}

/// Picks every body with a picked face and selects all its faces. A face
/// clicked off a picked body unpicks the whole body.
fn read_bodies(bodies: &mut Vec<BodyId>, state: &mut ModelingViewportState, context: &ReadContext) {
    // A body found again under another id is one the picks below may name.
    replace_ids(bodies, |id| context.body_now(id));
    let picked: Vec<TopoName> = state
        .view
        .selected
        .iter()
        .filter(|p| p.kind == SubshapeKind::Face)
        .map(|p| p.name.clone())
        .collect();
    let (mut kept, dropped): (Vec<BodyId>, Vec<BodyId>) =
        std::mem::take(bodies).into_iter().partition(|id| {
            (context.body_faces)(id)
                .iter()
                .all(|face| picked.contains(&face.name))
        });
    for name in &picked {
        if let Some(body) = (context.body_of)(name) {
            if !dropped.contains(&body.id) && !kept.contains(&body.id) {
                kept.push(body.id);
            }
        }
    }
    state.view.selected = kept
        .iter()
        .flat_map(|id| (context.body_faces)(id))
        .map(|face| to_pick(&face, SubshapeKind::Face))
        .collect();
    *bodies = kept;
}

/// The picked points a step can store.
fn picked_points(state: &ModelingViewportState) -> Vec<PointRef> {
    let picked = state.view.picked_points.iter();
    picked.filter_map(PointPick::reference).collect()
}

/// The centers of the circular edges and sketch circles picked in `view`.
fn centers_of(view: &ViewState, context: &ReadContext) -> Vec<PointRef> {
    let edges = view
        .selected
        .iter()
        .filter(|p| p.kind == SubshapeKind::Edge)
        .map(|p| PointRef::CircleCenter(Box::new(p.reference())))
        .filter(|center| context.model.point_at(center).is_some());
    let circles = view.picked_curves.iter().filter_map(|&(sketch, curve)| {
        let point = curve_center(context, sketch, curve)?;
        Some(PointRef::SketchPoint { sketch, point })
    });
    edges.chain(circles).collect()
}

/// Drops the round edges and sketch circles from `view` whose centers are among `points`.
fn drop_centers(view: &mut ViewState, points: &[PointRef], context: &ReadContext) {
    let taken = |point: &PointRef| points.iter().any(|p| p.is_same(point));
    view.selected.retain(|p| {
        p.kind != SubshapeKind::Edge || !taken(&PointRef::CircleCenter(Box::new(p.reference())))
    });
    view.picked_curves.retain(|&(sketch, curve)| {
        curve_center(context, sketch, curve)
            .is_none_or(|point| !taken(&PointRef::SketchPoint { sketch, point }))
    });
}

/// Whether `pick` is an edge that gives an axis without being circular.
fn is_straight(pick: &SelectedPick, context: &ReadContext) -> bool {
    let edge = || Box::new(pick.reference());
    pick.kind == SubshapeKind::Edge
        && (context.gives_axis)(&AxisRef::Edge(edge()))
        && context
            .model
            .point_at(&PointRef::CircleCenter(edge()))
            .is_none()
}

/// Whether `operation` is a datum made of a line, which its Axis field takes, and not turned about one.
const fn through_line(operation: &ModelingOperation) -> bool {
    matches!(
        operation,
        ModelingOperation::Datum(DatumPlane {
            kind: DatumKind::LineAndPoint { .. } | DatumKind::Axis(_) | DatumKind::Point(_),
            ..
        })
    )
}

const fn makes_axis(operation: &ModelingOperation) -> bool {
    matches!(
        operation,
        ModelingOperation::Datum(DatumPlane {
            kind: DatumKind::Axis(_),
            ..
        })
    )
}

const fn makes_point(operation: &ModelingOperation) -> bool {
    matches!(
        operation,
        ModelingOperation::Datum(DatumPlane {
            kind: DatumKind::Point(_),
            ..
        })
    )
}

const fn takes_two_lines(operation: &ModelingOperation) -> bool {
    matches!(
        operation,
        ModelingOperation::Datum(DatumPlane {
            kind: DatumKind::Point(DatumPoint::Lines { .. }),
            ..
        })
    )
}

/// What the plane field of the dialogs shows while empty, the sketch's included.
pub const PLANE_PLACEHOLDER: &str = "Pick a plane or flat face";

pub const fn plane_of(operation: &ModelingOperation) -> Option<&SketchPlane> {
    match operation {
        ModelingOperation::Datum(d) => Some(&d.base),
        ModelingOperation::Pattern(Pattern::Mirror { plane, .. }) => Some(plane),
        ModelingOperation::ReferenceImage(i) => Some(&i.plane),
        ModelingOperation::Draft(d) => d.neutral.as_ref(),
        _ => None,
    }
}

const fn plane_of_mut(operation: &mut ModelingOperation) -> Option<&mut SketchPlane> {
    match operation {
        ModelingOperation::Datum(d) => Some(&mut d.base),
        ModelingOperation::Pattern(Pattern::Mirror { plane, .. }) => Some(plane),
        ModelingOperation::ReferenceImage(i) => Some(&mut i.plane),
        _ => None,
    }
}

/// The plane of a datum's Second plane field.
pub const fn second_plane_of(operation: &ModelingOperation) -> Option<&SketchPlane> {
    match operation {
        ModelingOperation::Datum(datum) => datum.kind.second_plane(),
        _ => None,
    }
}

/// What `split` cuts with as the plane or face of a plane field.
pub fn split_plane_of(split: &Split) -> Option<SketchPlane> {
    Some(match split.tool.as_ref()? {
        SplitTool::World(plane) => SketchPlane::World(*plane),
        SplitTool::Datum(id) => SketchPlane::Datum(*id),
        SplitTool::Face(face) => crate::sketch_plane::face_plane((**face).clone()),
    })
}

/// What a Split cuts with for the `plane` picked into its field.
fn split_tool(plane: SketchPlane) -> SplitTool {
    match plane {
        SketchPlane::World(plane) => SplitTool::World(plane),
        SketchPlane::Offset { base, .. } => split_tool(*base),
        SketchPlane::Datum(id) => SplitTool::Datum(id),
        SketchPlane::Face { reference, .. } => SplitTool::Face(reference),
    }
}

/// The plane `field` holds, for the Plane and Second plane fields.
pub const fn plane_in(field: PickField, operation: &ModelingOperation) -> Option<&SketchPlane> {
    match field {
        PickField::SecondPlane => second_plane_of(operation),
        _ => plane_of(operation),
    }
}

/// Puts `plane` into the Plane or Second plane `field` of `operation`.
fn put_plane(
    field: PickField,
    operation: &mut ModelingOperation,
    plane: SketchPlane,
    model: &BuiltModel,
) {
    match (field, operation, plane) {
        (PickField::EndFace, ModelingOperation::Extrude(e), SketchPlane::Datum(id)) => {
            extrude::end_on_datum(e, id);
        }
        (PickField::EndFace, ModelingOperation::Hole(h), SketchPlane::Datum(id)) => {
            h.extent = ExtrudeExtent::UpToDatum(id);
        }
        (
            PickField::SecondPlane,
            ModelingOperation::Datum(DatumPlane {
                kind:
                    DatumKind::Midway { second } | DatumKind::Axis(DatumAxis::Planes { second, .. }),
                ..
            }),
            plane,
        ) => *second = Some(plane),
        (PickField::AlignTo, operation, plane) => {
            if let Some(align) = align_of_mut(operation) {
                crate::align::repick(align, Some(model), |align| {
                    align.to = Some(AlignTo::Plane(plane));
                });
            }
        }
        (PickField::Splitter, ModelingOperation::Split(split), plane) => {
            split.tool = Some(split_tool(plane));
        }
        (PickField::SecondPlane | PickField::EndFace | PickField::Splitter, ..) => {}
        (_, ModelingOperation::Draft(d), plane) => {
            // Another plane faces another way, so Flip starts off like on another axis.
            d.flipped &= d.neutral.as_ref() == Some(&plane);
            d.neutral = Some(plane);
        }
        (_, operation, plane) => {
            if let Some(current) = plane_of_mut(operation) {
                *current = plane;
            }
        }
    }
}

/// Keeps a Datum `operation` facing or running its way after its picks changed from those of
/// `before`, a draft of the step `saved`.
fn settle_datum(
    operation: &mut ModelingOperation,
    before: &ModelingOperation,
    saved: Option<&Step>,
    model: &BuiltModel,
) {
    let saved = saved.and_then(|step| match &step.operation {
        ModelingOperation::Datum(saved) => Some(saved),
        _ => None,
    });
    if let (ModelingOperation::Datum(now), ModelingOperation::Datum(before)) = (operation, before) {
        datum::settle(now, before, saved, model);
    }
}

fn plane_summary(plane: &SketchPlane) -> String {
    match plane {
        SketchPlane::World(plane) => format!("{plane:?} plane"),
        SketchPlane::Offset { base, .. } => plane_summary(base),
        SketchPlane::Datum(_) => "Datum plane".into(),
        SketchPlane::Face { .. } => "1 face".into(),
    }
}

fn axis_summary(axis: &AxisRef) -> String {
    match axis {
        AxisRef::World(axis) => format!("{axis:?} axis"),
        AxisRef::SketchLine { .. } => "1 line".into(),
        AxisRef::Edge(_) => "1 edge".into(),
        AxisRef::Datum(_) => "Datum normal".into(),
        AxisRef::DatumAxis(_) => "Datum axis".into(),
        AxisRef::Face(_) => "1 face".into(),
    }
}

pub const fn axis_of(operation: &ModelingOperation) -> Option<&Axis> {
    match operation {
        ModelingOperation::Revolve(r) => r.axis.as_ref(),
        ModelingOperation::Coil(c) => c.axis.as_ref(),
        ModelingOperation::Datum(datum) => datum.kind.line(),
        ModelingOperation::MoveFace(m) => m.axis.as_ref(),
        ModelingOperation::Pattern(
            Pattern::Linear {
                direction: axis, ..
            }
            | Pattern::Circular { axis, .. },
        ) => Some(axis),
        _ => None,
    }
}

/// The axis `field` holds, for the Axis and Second line fields.
pub const fn axis_in(field: PickField, operation: &ModelingOperation) -> Option<&Axis> {
    match (field, operation) {
        (PickField::SecondAxis, ModelingOperation::Datum(datum)) => datum.kind.second_line(),
        (PickField::SecondAxis, ModelingOperation::Pattern(pattern)) => match pattern.second() {
            Some(second) => Some(&second.direction),
            None => None,
        },
        (PickField::SecondAxis, _) => None,
        _ => axis_of(operation),
    }
}

pub const fn axis_of_mut(operation: &mut ModelingOperation) -> Option<&mut Axis> {
    match operation {
        ModelingOperation::Revolve(r) => r.axis.as_mut(),
        ModelingOperation::Coil(c) => c.axis.as_mut(),
        ModelingOperation::Datum(datum) => match datum.kind.line_mut() {
            Some(line) => line.as_mut(),
            None => None,
        },
        ModelingOperation::MoveFace(m) => m.axis.as_mut(),
        ModelingOperation::Pattern(
            Pattern::Linear {
                direction: axis, ..
            }
            | Pattern::Circular { axis, .. },
        ) => Some(axis),
        _ => None,
    }
}

/// Puts `reference` into the Axis or Second line `field` of `operation`, with Flip off when the axis changes.
fn put_axis(
    field: PickField,
    operation: &mut ModelingOperation,
    reference: AxisRef,
    model: &BuiltModel,
) {
    let axis = match axis_in(field, operation) {
        Some(held) => model.repicked_axis(held, reference),
        None => Axis::picked(reference),
    };
    if field == PickField::SecondAxis {
        match operation {
            ModelingOperation::Datum(DatumPlane {
                kind: DatumKind::Point(DatumPoint::Lines { second, .. }),
                ..
            }) => *second = Some(axis),
            ModelingOperation::Pattern(pattern) => {
                if let Some(second) = pattern.second_mut() {
                    second.direction = axis;
                }
            }
            _ => {}
        }
        return;
    }
    match operation {
        ModelingOperation::Revolve(r) => r.axis = Some(axis),
        ModelingOperation::Coil(c) => c.axis = Some(axis),
        ModelingOperation::Datum(datum) => {
            if let Some(current) = datum.kind.line_mut() {
                *current = Some(axis);
            }
        }
        ModelingOperation::MoveFace(m) => m.axis = Some(axis),
        ModelingOperation::Pattern(
            Pattern::Linear {
                direction: current, ..
            }
            | Pattern::Circular { axis: current, .. },
        ) => *current = axis,
        _ => {}
    }
}

/// The axis of the first picked sketch line, else of the first picked edge or
/// face that gives one, else the normal of the first picked datum, dropping every other pick.
fn read_axis(
    field: PickField,
    operation: &mut ModelingOperation,
    state: &mut ModelingViewportState,
    context: &ReadContext,
) {
    let of_pick = |pick: &SelectedPick| match pick.kind {
        SubshapeKind::Edge => AxisRef::Edge(Box::new(pick.reference())),
        _ => AxisRef::Face(Box::new(pick.reference())),
    };
    let reference = if let Some((sketch, entity)) = read_line(state, context.steps) {
        state.view.selected = Shared::default();
        state.view.selected_datums.clear();
        Some(AxisRef::SketchLine { sketch, entity })
    } else {
        let pick = state
            .view
            .selected
            .iter()
            .find(|pick| (context.gives_axis)(&of_pick(pick)))
            .cloned();
        state.view.selected.retain(|p| Some(p) == pick.as_ref());
        let datum = pick
            .is_none()
            .then(|| {
                state
                    .view
                    .selected_datums
                    .iter()
                    .copied()
                    .find(|d| (context.gives_axis)(&AxisRef::Datum(*d)))
            })
            .flatten();
        state.view.selected_datums.retain(|d| Some(*d) == datum);
        pick.as_ref()
            .map(of_pick)
            .or_else(|| datum.map(AxisRef::Datum))
    };
    if let Some(reference) = reference {
        put_axis(field, operation, reference, context.model);
    }
}

/// The first picked sketch line, dropping every other curve pick.
fn read_line(state: &mut ModelingViewportState, steps: &[Step]) -> Option<(Uuid, Uuid)> {
    state.view.picked_curves.retain(|(sketch, entity)| {
        sketch_of(steps, *sketch).is_some_and(|s| {
            s.entities
                .iter()
                .any(|(id, e)| id == entity && matches!(e, SketchEntity::Line { .. }))
        })
    });
    let first = *state.view.picked_curves.first()?;
    state.view.picked_curves = vec![first];
    Some(first)
}

/// The first picked datum as a plane, dropping every other pick.
fn read_datum(state: &mut ModelingViewportState) -> Option<SketchPlane> {
    let datum = *state.view.selected_datums.first()?;
    state.view.selected_datums = vec![datum];
    state.view.selected = Shared::default();
    Some(SketchPlane::Datum(datum))
}

/// A datum picked into the End face field in place of `current`, dropping every other pick.
fn read_end_datum(state: &mut ModelingViewportState, current: &ExtrudeExtent) -> Option<Uuid> {
    let held = match current {
        ExtrudeExtent::UpToDatum(id) => Some(*id),
        _ => None,
    };
    let datum = state
        .view
        .selected_datums
        .iter()
        .copied()
        .find(|id| Some(*id) != held)
        .or_else(|| {
            held.filter(|id| {
                state.view.selected.is_empty() && state.view.selected_datums.contains(id)
            })
        })?;
    state.view.selected_datums = vec![datum];
    state.view.selected.clear();
    Some(datum)
}

/// The newest picked flat face as a plane, dropping every other face pick.
fn read_face_plane(
    state: &mut ModelingViewportState,
    current: &SketchPlane,
) -> Option<SketchPlane> {
    state.view.selected.retain(|p| p.planar);
    let current = match current {
        SketchPlane::Face { reference, .. } => Some(&reference.name),
        _ => None,
    };
    let pick = read_newest_pick(state, current)?;
    Some(SketchPlane::Face {
        reference: Box::new(pick.reference()),
        frame_hint: PlaneFrame::new(pick.fingerprint.centroid, [1.0, 0.0, 0.0]),
    })
}

/// Picks `edges` in the view.
fn show_edges(state: &mut ModelingViewportState, edges: &[TopoRef]) {
    let picks = edges.iter().map(|r| to_pick(r, SubshapeKind::Edge));
    state.view.selected.extend(picks);
}

/// The newest pick other than the one named `current`, dropping every other pick.
fn read_newest_pick(
    state: &mut ModelingViewportState,
    current: Option<&TopoName>,
) -> Option<SelectedPick> {
    if state.view.selected.len() > 1 {
        state.view.selected.retain(|p| Some(&p.name) != current);
    }
    let pick = state.view.selected.first()?.clone();
    state.view.selected.retain(|p| *p == pick);
    Some(pick)
}

/// A reference to the first region of a sketch, to show a loft section, without a boundary while the sketch shows no regions.
fn first_region(steps: &[Step], sketch_id: Uuid, inputs: &dyn ProjectInputs) -> Option<RegionRef> {
    let sketch = sketch_of(steps, sketch_id)?;
    if let Some(profile) = shown_profile(sketch_id, sketch, inputs) {
        let first = profile.all_regions().next()?;
        return Some(profile.pick(first, first.probe));
    }
    let key = RegionKey {
        sketch: sketch_id,
        boundary: Vec::new(),
        ordinal: 0,
    };
    Some(RegionRef::new(key, Point2D::new(0.0, 0.0)))
}

fn profile_summary(regions: &RegionSelection) -> Option<String> {
    match regions {
        RegionSelection::All => Some("All regions".into()),
        RegionSelection::Regions(list) => match list.len() {
            0 => None,
            1 => Some("1 profile".into()),
            n => Some(format!("{n} profiles")),
        },
    }
}

/// Turns a click on the draft's own pulled face preview into unpicking its source face.
fn unpick_pulled_sources(state: &mut ModelingViewportState, draft_id: Uuid) {
    let own: Vec<SelectedPick> = state
        .view
        .selected
        .iter()
        .filter(|p| p.name.step == draft_id)
        .cloned()
        .collect();
    for pick in own {
        state.view.selected.shift_remove(&pick);
        if matches!(
            pick.name.tag,
            NameTag::FaceExtrudeCap { .. } | NameTag::FaceExtrudeSide { .. }
        ) {
            if let Some(source) = pick.name.parents.first() {
                state.view.selected.retain(|p| p.name != *source);
            }
        }
    }
}

/// The picks of a step in its sketch as it is now.
struct HeldRegions {
    /// The regions each pick covers now, none for a copy its pattern no longer makes, `None` when it is lost.
    covered: Vec<Option<Vec<RegionRef>>>,
    /// Every region of the sketch.
    regions: Vec<RegionKey>,
}

/// What the picks `held` cover in a sketch with its regions.
fn held_regions((sketch, profile): (&Sketch, Profile), held: &[RegionRef]) -> HeldRegions {
    let mut lookup = RegionLookup::new(&profile, sketch);
    let mut covered = |r: &RegionRef| {
        let mut refs: Vec<RegionRef> = Vec::new();
        for region in lookup.pick(r)?.regions {
            // Every letter of a text picks the whole text.
            let pick = profile.pick(region, region.probe);
            if refs.iter().all(|known| known.key != pick.key) {
                let pattern = r.pattern;
                refs.push(RegionRef { pattern, ..pick });
            }
        }
        // A text without a word now stays picked.
        if refs.is_empty() && r.key.text().is_some_and(|text| sketch.text(text).is_some()) {
            refs.push(r.clone());
        }
        Some(refs)
    };
    let texts = profile.texts.iter();
    let texts = texts.filter_map(|text| {
        let letter = text.letters.regions.first()?;
        Some(RegionKey::of_text(letter.key.sketch, text.text))
    });
    HeldRegions {
        covered: held.iter().map(&mut covered).collect(),
        regions: (profile.regions.iter().map(|r| r.key.clone()))
            .chain(texts)
            .collect(),
    }
}

/// Drops a `held` pick the sketch lost for each region picked anew, so picking again repairs the step, and the copies a pattern it follows no longer makes.
fn replace_lost(picks: &mut Vec<(Uuid, RegionRef)>, held: &[RegionRef], now: &HeldRegions) {
    let (mut lost, mut dropped, mut covered) = (Vec::new(), Vec::new(), Vec::new());
    for (r, regions) in held.iter().zip(&now.covered) {
        match regions {
            None => lost.push(&r.key),
            Some(regions) if regions.is_empty() => dropped.push(&r.key),
            Some(regions) => covered.extend(regions.iter().map(|region| &region.key)),
        }
    }
    // A pick from before the sketch changed may name no region now, only one clicked since does.
    let anew = |r: &RegionRef| !covered.contains(&&r.key) && now.regions.contains(&r.key);
    let mut replaced = picks.iter().filter(|(_, r)| anew(r)).count();
    picks.retain(|(_, r)| {
        let replace = replaced > 0 && lost.contains(&&r.key);
        replaced -= usize::from(replace);
        !replace && !dropped.contains(&&r.key)
    });
}

/// The sketch `sketch_id` as the walk built it, with its regions unless it has too many crossings to show them.
fn sketch_profile<'a>(
    state: &'a ModelingViewportState,
    sketch_id: Uuid,
    steps: &'a [Step],
    inputs: &dyn ProjectInputs,
) -> Option<(&'a Sketch, Profile)> {
    let walked = state
        .tools
        .walked_sketches
        .iter()
        .find(|(id, _, _)| *id == sketch_id)
        .map(|(_, _, walked)| walked);
    let sketch = walked.or_else(|| sketch_of(steps, sketch_id))?;
    Some((sketch, shown_profile(sketch_id, sketch, inputs)?))
}

/// The picked regions of the latest pick's sketch, marked with the patterns they cover, and that sketch.
///
/// A `held` reference found again stays as it is while every region it covers now stays picked.
fn read_profiles(
    state: &mut ModelingViewportState,
    sketch_id: Uuid,
    held: &RegionSelection,
    context: &ReadContext,
) -> (Uuid, RegionSelection) {
    let sketch = state
        .view
        .picked_regions
        .last()
        .map_or(sketch_id, |(sketch, _)| *sketch);
    state.view.picked_regions.retain(|(s, _)| *s == sketch);
    let held = match held {
        RegionSelection::Regions(held) if sketch == sketch_id => held.as_slice(),
        _ => &[],
    };
    let now = (!held.is_empty())
        .then(|| sketch_profile(state, sketch, context.steps, context.inputs))
        .flatten()
        .map(|shown| held_regions(shown, held));
    if let Some(now) = &now {
        replace_lost(&mut state.view.picked_regions, held, now);
    }
    let mut refs: Vec<RegionRef> = state
        .view
        .picked_regions
        .iter()
        .map(|(_, r)| r.clone())
        .collect();
    // Regions are picked in the sketch the walk built, with counts its expressions resolved.
    let walked = state
        .tools
        .walked_sketches
        .iter()
        .find(|(id, _, _)| *id == sketch)
        .map(|(_, _, walked)| walked);
    if let Some(source) = walked.or_else(|| sketch_of(context.steps, sketch)) {
        refs = source.region_picks(sketch, refs);
    }
    for (stored, covered) in held.iter().zip(now.into_iter().flat_map(|now| now.covered)) {
        let covered = covered.unwrap_or_default();
        let found_again = covered.iter().all(|r| r.key != stored.key);
        let kept = |key: &RegionKey| refs.iter().position(|r| r.key == *key);
        if found_again && !covered.is_empty() && covered.iter().all(|r| kept(&r.key).is_some()) {
            let at = (covered.iter().filter_map(|r| kept(&r.key)).min())
                .expect("every covered region is picked");
            refs.retain(|r| covered.iter().all(|c| c.key != r.key));
            refs.insert(at.min(refs.len()), stored.clone());
        }
    }
    (sketch, RegionSelection::Regions(refs))
}

/// Every region the stored references cover now, so both pieces of a split region show picked.
fn seed_regions(
    state: &ModelingViewportState,
    sketch_id: Uuid,
    list: &[RegionRef],
    steps: &[Step],
    inputs: &dyn ProjectInputs,
) -> Vec<(Uuid, RegionRef)> {
    regions_in(
        sketch_profile(state, sketch_id, steps, inputs),
        sketch_id,
        list,
    )
}

/// The regions the picks `list` cover in the sketch `shown` with its regions, the picks themselves without one.
fn regions_in(
    shown: Option<(&Sketch, Profile)>,
    sketch_id: Uuid,
    list: &[RegionRef],
) -> Vec<(Uuid, RegionRef)> {
    let Some(now) = shown.map(|shown| held_regions(shown, list)) else {
        return list.iter().map(|r| (sketch_id, r.clone())).collect();
    };
    let mut seeded: Vec<(Uuid, RegionRef)> = Vec::new();
    for (r, covered) in list.iter().zip(now.covered) {
        match covered {
            Some(covered) if covered.iter().all(|region| region.key != r.key) => {
                for region in covered {
                    if seeded.iter().all(|(_, s)| s.key != region.key) {
                        seeded.push((sketch_id, region));
                    }
                }
            }
            _ => seeded.push((sketch_id, r.clone())),
        }
    }
    seeded
}

/// The curves a picked curve takes with it in a walked sketch, given the stored one.
type Chaining = fn(&Sketch, &Sketch, Uuid) -> Vec<Uuid>;

/// Tangent chains with `chain` selection, single curves without.
fn tangent(chain: bool) -> Option<Chaining> {
    chain.then_some(|walked, _, entity| walked.tangent_chain(entity))
}

/// A picked curve takes its `chain` into the field, unpicking a curve of the chain drops it.
/// Without chain selection the picked curves of the newest pick's sketch fill the field.
fn read_chain(
    (chain_sketch, curves): (&mut Uuid, &mut Vec<Uuid>),
    chain: Option<Chaining>,
    state: &mut ModelingViewportState,
    steps: &[Step],
) {
    let held: Vec<(Uuid, Uuid)> = curves.iter().map(|e| (*chain_sketch, *e)).collect();
    let newest = state
        .view
        .picked_curves
        .iter()
        .rev()
        .find(|c| !held.contains(c))
        .copied();
    let Some(chain) = chain else {
        if let Some((sketch, _)) = newest {
            *chain_sketch = sketch;
        }
        *curves = state
            .view
            .picked_curves
            .iter()
            .filter(|(sketch, _)| sketch == chain_sketch)
            .map(|(_, entity)| *entity)
            .collect();
        state.view.picked_curves = curves.iter().map(|e| (*chain_sketch, *e)).collect();
        return;
    };
    if let Some((sketch, entity)) = newest {
        let walked = state
            .tools
            .walked_sketches
            .iter()
            .find(|(id, _, _)| *id == sketch)
            .map(|(_, _, walked)| walked);
        *chain_sketch = sketch;
        *curves = sketch_of(steps, sketch).map_or_else(
            || vec![entity],
            |stored| chain(walked.unwrap_or(stored), stored, entity),
        );
    } else if held.iter().any(|c| !state.view.picked_curves.contains(c)) {
        curves.clear();
    }
    state.view.picked_curves = curves.iter().map(|e| (*chain_sketch, *e)).collect();
}

/// The tangent chain of a curve of `sketch` as the walk built the sketch.
fn sketch_chain(
    state: &ModelingViewportState,
    steps: &[Step],
    sketch: Uuid,
    curve: Uuid,
) -> Vec<Uuid> {
    (state.tools.walked_sketches.iter())
        .find(|(id, _, _)| *id == sketch)
        .map(|(_, _, walked)| walked)
        .or_else(|| sketch_of(steps, sketch))
        .map_or_else(|| vec![curve], |s| s.tangent_chain(curve))
}

/// A picked curve or edge takes its smooth chain into the path, unpicking one of the chain drops
/// it. Without chain selection every picked curve and edge joins the path.
fn read_path(sweep: &mut Sweep, state: &mut ModelingViewportState, context: &ReadContext) {
    let held = sweep.path_curves();
    let is_pick = |curve: &PathCurve, pick: &SelectedPick| {
        matches!(curve, PathCurve::Edge { reference, .. }
            if reference.name == pick.name && reference.fingerprint == pick.fingerprint)
    };
    let edge = |reference: TopoRef| {
        let pick = to_pick(&reference, SubshapeKind::Edge);
        // An edge picked again keeps the id its swept faces are named by.
        (held.iter().find(|c| is_pick(c, &pick)).cloned()).unwrap_or_else(|| PathCurve::Edge {
            id: Uuid::new_v4(),
            reference: Box::new(reference),
        })
    };
    let (kept, unpicked): (Vec<PathCurve>, Vec<PathCurve>) =
        held.iter().cloned().partition(|curve| match curve {
            PathCurve::Sketch { sketch, curve } => {
                state.view.picked_curves.contains(&(*sketch, *curve))
            }
            PathCurve::Edge { .. } => state.view.selected.iter().any(|p| is_pick(curve, p)),
        });
    let mut new: Vec<PathCurve> = (state.view.selected.iter())
        .filter(|p| p.kind == SubshapeKind::Edge && held.iter().all(|c| !is_pick(c, p)))
        .map(|p| edge(p.reference()))
        .collect();
    let last = |curve: &PathCurve| {
        matches!(curve, PathCurve::Edge { reference, .. }
            if state.view.last_pick().is_some_and(|pick| pick.name == reference.name))
    };
    new.sort_by_key(last);
    new.extend(
        (state.view.picked_curves.iter())
            .map(|&(sketch, curve)| PathCurve::Sketch { sketch, curve })
            .filter(|curve| !held.contains(curve)),
    );
    let gone = |curve: &PathCurve| {
        matches!(curve, PathCurve::Edge { reference, .. }
            if !(context.holds_edge)(reference))
    };
    let chain = |curve: PathCurve| match curve {
        PathCurve::Sketch { sketch, curve } => sketch_chain(state, context.steps, sketch, curve)
            .into_iter()
            .map(|curve| PathCurve::Sketch { sketch, curve })
            .collect(),
        PathCurve::Edge { ref reference, .. } => (context.edge_chain)(reference).map_or_else(
            || vec![curve.clone()],
            |chain| chain.into_iter().map(edge).collect(),
        ),
    };
    let curves = if !sweep.chain {
        kept.into_iter().chain(new).collect()
    } else if let Some(newest) = new.pop() {
        chain(newest)
    } else if let Some(clicked) = unpicked.into_iter().find(|curve| !gone(curve)) {
        // A click on what is left of a path with lost edges picks the path again.
        if held.iter().any(gone) {
            chain(clicked)
        } else {
            Vec::new()
        }
    } else {
        held
    };
    show_path(&curves, state);
    sweep.set_path_curves(curves);
}

/// Shows the curves of a path as viewport picks.
fn show_path(curves: &[PathCurve], state: &mut ModelingViewportState) {
    state.view.picked_curves.clear();
    state.view.selected = Shared::default();
    for curve in curves {
        match curve {
            PathCurve::Sketch { sketch, curve } => {
                state.view.picked_curves.push((*sketch, *curve));
            }
            PathCurve::Edge { reference, .. } => {
                (state.view.selected).insert(to_pick(reference, SubshapeKind::Edge));
            }
        }
    }
}

fn chain_picks(chain: &CurveChain) -> Vec<(Uuid, Uuid)> {
    chain.curves.iter().map(|c| (chain.sketch, *c)).collect()
}

pub fn sketch_of(steps: &[Step], id: Uuid) -> Option<&Sketch> {
    steps.iter().find_map(|s| match &s.operation {
        ModelingOperation::Sketch(sketch) if s.id == id => Some(sketch),
        _ => None,
    })
}

/// Sketch `id` with its projections as the model solved it, else as stored.
fn solved_sketch<'a>(context: &ReadContext<'a>, id: Uuid) -> Option<&'a Sketch> {
    let solved = context.sketches.iter().find(|(s, _)| *s == id);
    solved
        .map(|(_, sketch)| sketch)
        .or_else(|| sketch_of(context.steps, id))
}

/// The center point of a drawn or projected sketch circle, arc or ellipse.
fn curve_center(context: &ReadContext, sketch: Uuid, curve: Uuid) -> Option<Uuid> {
    solved_sketch(context, sketch)?
        .entities
        .iter()
        .find(|(id, _)| *id == curve)?
        .1
        .center()
}

/// One section per sketch in pick order, a region or the sketch's Point. The newer of both replaces the other.
fn read_sections(loft: &mut Loft, state: &mut ModelingViewportState) {
    let view = &mut *state.view;
    let mut points: Vec<LoftPoint> = Vec::new();
    view.picked_points.retain(|pick| match *pick {
        PointPick::Sketch { sketch, point }
            if points.iter().all(|p| p.sketch != sketch)
                && (loft.point_of(sketch).is_none()
                    || view.picked_regions.iter().all(|(s, _)| *s != sketch)) =>
        {
            points.push(LoftPoint { sketch, point });
            true
        }
        _ => false,
    });
    let mut regions: Vec<Uuid> = Vec::new();
    view.picked_regions.retain(|(sketch, _)| {
        let new = !regions.contains(sketch) && points.iter().all(|p| p.sketch != *sketch);
        if new {
            regions.push(*sketch);
        }
        new
    });
    let picked = || regions.iter().chain(points.iter().map(|p| &p.sketch));
    loft.sections.retain(|sketch| picked().any(|p| p == sketch));
    let new: Vec<Uuid> = picked()
        .filter(|sketch| !loft.sections.contains(sketch))
        .copied()
        .collect();
    loft.sections.extend(new);
    // A region between two points has one order that works, whatever was picked first.
    if let ([region], [_, _]) = (&regions[..], &points[..]) {
        loft.sections.retain(|sketch| sketch != region);
        loft.sections.insert(1, *region);
    }
    loft.points = points;
}

/// Puts the gear on the pick it does not hold yet and drops the others.
fn read_center(gear: &mut Gear, state: &mut ModelingViewportState) {
    let points = state.view.picked_points.iter().filter_map(|p| match p {
        PointPick::Sketch { sketch, point } => Some(GearCenter::Point {
            sketch: *sketch,
            point: *point,
        }),
        PointPick::Face { .. } | PointPick::Model { .. } => None,
    });
    let picks = state.view.selected.iter().filter_map(|p| match p.kind {
        SubshapeKind::Face => Some(GearCenter::Face(p.reference())),
        SubshapeKind::Edge => Some(GearCenter::Edge(p.reference())),
        SubshapeKind::Vertex => None,
    });
    let centers: Vec<GearCenter> = points.chain(picks).collect();
    let Some(center) = centers
        .iter()
        .find(|center| !same_center(center, &gear.center))
        .or_else(|| centers.first())
        .cloned()
    else {
        return;
    };
    state.view.picked_points.retain(|p| {
        matches!((p, &center), (PointPick::Sketch { point: a, .. }, GearCenter::Point { point: b, .. }) if a == b)
    });
    state.view.selected.retain(
        |p| matches!(&center, GearCenter::Face(r) | GearCenter::Edge(r) if *r == p.reference()),
    );
    if !same_center(&center, &gear.center) {
        gear.center = center;
    }
}

/// Whether two centers are the same place. The pieces of a split face share its name.
fn same_center(a: &GearCenter, b: &GearCenter) -> bool {
    match (a, b) {
        (GearCenter::Face(a), GearCenter::Face(b)) | (GearCenter::Edge(a), GearCenter::Edge(b)) => {
            a.name == b.name && a.fingerprint.matches(&b.fingerprint)
        }
        _ => a == b,
    }
}

/// The center of the circular `edge` of `model` as a pick, on `face` or a flat face the edge bounds.
fn circle_center(
    model: &BuiltModel,
    steps: &[Step],
    edge: &TopoRef,
    face: Option<&TopoRef>,
) -> Option<PointPick> {
    let (seat, at) = model.circle_seat(edge)?;
    let face = face.unwrap_or(&seat);
    let round = match model.round_seat(edge, face, steps) {
        RoundSeat::SketchPoint { sketch, point } => {
            return Some(PointPick::Sketch { sketch, point })
        }
        RoundSeat::Edge => Some(Box::new(to_pick(edge, SubshapeKind::Edge))),
        RoundSeat::Place => None,
    };
    Some(PointPick::Face {
        face: Box::new(to_pick(face, SubshapeKind::Face)),
        at,
        round,
    })
}

/// Turns a round edge clicked last into what a hole at its center sits on. The view rounds that
/// center to what it draws, and a sketch point picked before is taken out like by a click on it.
fn settle_round_pick(state: &mut ModelingViewportState, context: &ReadContext) {
    let points = &mut state.view.picked_points;
    let Some(PointPick::Face {
        face,
        at,
        round: Some(edge),
    }) = points.last().cloned()
    else {
        return;
    };
    points.pop();
    let center = (context.circle_center)(&edge.reference(), Some(&face.reference())).unwrap_or(
        PointPick::Face {
            face,
            at,
            round: None,
        },
    );
    if let Some(index) = points.iter().position(|p| *p == center) {
        points.remove(index);
    } else {
        points.push(center);
    }
}

/// Takes everything away that says where `hole` drills but its plane.
fn unplace(hole: &mut Hole) {
    hole.centers.clear();
    hole.points = None;
    hole.references.clear();
    hole.concentric = None;
    hole.cylinder = None;
}

/// `distance` along the normals of `faces`, cut to half the radius of their tightest bend on that side,
/// where a hole smaller than the distance would close.
fn within_bends(built: &BuiltModel, faces: &[TopoRef], distance: f64) -> f64 {
    built
        .tightest_radius(faces, distance > 0.0)
        .map_or(distance, |radius| {
            distance.abs().min(radius / 2.0).copysign(distance)
        })
}

/// The faces a Delete face, Offset face or Move face step holds, none for other steps.
fn faces_of(operation: &ModelingOperation) -> &[TopoRef] {
    match operation {
        ModelingOperation::DeleteFace(DeleteFace { faces })
        | ModelingOperation::OffsetFace(OffsetFace { faces, .. })
        | ModelingOperation::MoveFace(MoveFace { faces, .. }) => faces,
        _ => &[],
    }
}

/// Brings the faces that go with those picked since `before` into `operation`, and takes those of the dropped ones away.
/// Delete face and Move face bring what makes up a feature with one picked face, unless `single`, and take several picked at once as they are.
/// Offset face brings what every picked face runs smoothly into, and Move face the other pieces of a round one, since
/// they can't move without them.
/// Whether that changed the faces.
pub fn bring_faces(
    built: &BuiltModel,
    single: bool,
    before: Option<&ModelingOperation>,
    operation: &mut ModelingOperation,
) -> bool {
    let before = before.map_or(&[][..], faces_of);
    let none = |_: &BuiltModel, _: &TopoRef| Vec::new();
    let (faces, feature, each): (_, _, fn(&BuiltModel, &TopoRef) -> Vec<TopoRef>) = match operation
    {
        ModelingOperation::DeleteFace(DeleteFace { faces }) if !single => (faces, true, none),
        ModelingOperation::MoveFace(MoveFace { faces, .. }) => {
            (faces, !single, BuiltModel::round_pieces)
        }
        ModelingOperation::OffsetFace(OffsetFace { faces, .. }) => {
            (faces, false, BuiltModel::smooth_faces)
        }
        _ => return false,
    };
    let beyond = |all: &[TopoRef], rest: &[TopoRef]| -> Vec<TopoRef> {
        all.iter()
            .filter(|face| !rest.iter().any(|other| built.picks_same(other, face)))
            .cloned()
            .collect()
    };
    let with = |picked: Vec<TopoRef>| -> Vec<TopoRef> {
        let mut with: Vec<TopoRef> = picked.iter().flat_map(|f| each(built, f)).collect();
        if let ([only], true) = (picked.as_slice(), feature) {
            with.extend(built.connected_faces(only));
        }
        with
    };
    let count = faces.len();
    let added = beyond(faces, before);
    let dropped = with(beyond(before, faces));
    faces.retain(|held| !dropped.iter().any(|face| built.picks_same(face, held)));
    for face in with(added) {
        if !faces.iter().any(|held| built.picks_same(held, &face)) {
            faces.push(face);
        }
    }
    faces.len() != count
}

/// Whether the first of `faces` started `axis`, and the user did not choose it.
pub fn is_started(
    built: &BuiltModel,
    chosen: Option<&Axis>,
    faces: &[TopoRef],
    axis: &Axis,
) -> bool {
    let start = faces.first().map(|face| built.start_direction(face));
    chosen != Some(axis) && start.as_ref() == Some(axis)
}

/// Gives faces that move along nothing yet, or along what the first one of `before` started with, the direction the
/// first of them starts with.
pub fn start_direction(
    built: &BuiltModel,
    chosen: Option<&Axis>,
    before: &[TopoRef],
    operation: &mut ModelingOperation,
) {
    if let ModelingOperation::MoveFace(MoveFace {
        faces,
        axis,
        kind: MoveFaceKind::Along,
        ..
    }) = operation
    {
        if axis
            .as_ref()
            .is_none_or(|axis| is_started(built, chosen, before, axis))
        {
            *axis = faces.first().map(|face| built.start_direction(face));
        }
    }
}

/// Hole placement from the points picked: the latest face point alone, or the points of the latest pick's sketch.
fn read_centers(hole: &mut Hole, state: &mut ModelingViewportState, context: &ReadContext) {
    settle_round_pick(state, context);
    let Some(last) = state.view.picked_points.last().cloned() else {
        unplace(hole);
        return;
    };
    match last {
        PointPick::Sketch { sketch, .. } => {
            let has = |point: &Uuid| {
                solved_sketch(context, sketch)
                    .is_some_and(|s| s.points.iter().any(|(id, _)| id == point))
            };
            state.view.picked_points.retain(
                |p| matches!(p, PointPick::Sketch { sketch: s, point } if *s == sketch && has(point)),
            );
            unplace(hole);
            hole.plane = SketchPlane::default();
            hole.points = Some(SketchPoints {
                sketch,
                points: state
                    .view
                    .picked_points
                    .iter()
                    .filter_map(|p| match p {
                        PointPick::Sketch { point, .. } => Some(*point),
                        PointPick::Face { .. } | PointPick::Model { .. } => None,
                    })
                    .collect(),
            });
        }
        PointPick::Face { face, at, .. } if !face.planar => {
            let placed = (context.cylinder_place)(&face.reference(), at);
            let Some(placed) = placed.filter(|_| !hole.is_pocket()) else {
                // A face the hole doesn't fit on leaves the place picked before.
                state.view.picked_points.pop();
                return;
            };
            let kept = state.view.picked_points.len() - 1;
            state.view.picked_points.drain(..kept);
            unplace(hole);
            hole.plane = SketchPlane::default();
            hole.cylinder = Some(Box::new(rounded(placed, context.rounding)));
        }
        // Only the point fields of a Datum pick corners.
        PointPick::Model { .. } => state.view.picked_points.clear(),
        PointPick::Face { face, at, round } => {
            let edge = round.as_ref().map(|edge| Box::new(edge.reference()));
            state.view.picked_points = vec![PointPick::Face {
                face: face.clone(),
                at,
                round,
            }];
            let reference = face.reference();
            let frame_hint = PlaneFrame::new(at, [1.0, 0.0, 0.0]);
            // The frame must match how the model resolves the face plane.
            let Some(frame) = (context.face_frame)(&reference, &frame_hint) else {
                return;
            };
            let center = frame.project(at.into());
            let same_face = hole.points.is_none()
                && matches!(
                    &hole.plane,
                    SketchPlane::Face { reference: old, .. } if old.name == reference.name
                );
            let before = match &hole.plane {
                SketchPlane::Face {
                    reference: old,
                    frame_hint,
                } if same_face => (context.face_frame)(old, frame_hint),
                _ => None,
            };
            if let Some(before) = before {
                hole.orient(&before, &frame);
            }
            hole.references = if same_face && edge.is_none() {
                hole.references
                    .iter()
                    .filter_map(|r| {
                        let line = (context.hole_edge)(&r.edge, &frame)?;
                        Some(EdgeDistance {
                            edge: r.edge.clone(),
                            distance: round_distance(line.distance(center), context.rounding),
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            hole.points = None;
            hole.cylinder = None;
            hole.plane = SketchPlane::Face {
                reference: Box::new(reference),
                frame_hint,
            };
            hole.centers = vec![center];
            hole.concentric = edge;
        }
    }
}

/// The field that takes clicks once a hole sits on a face: References while it holds no edge, as
/// nothing else does then. A hole at the center of a round edge follows that edge instead.
pub fn edges_next(hole: &Hole) -> Option<PickField> {
    let free = hole.face_plane().is_some()
        && !hole.centers.is_empty()
        && hole.references.is_empty()
        && hole.concentric.is_none();
    free.then_some(PickField::References)
}

/// Fits `thread` to its first face in `model`, but for what was chosen `by_hand`. A thread that becomes
/// another kind takes the play that kind had last.
pub fn fit_thread(
    model: &BuiltModel,
    thread: &mut ThreadStep,
    by_hand: ByHand,
    last: &crate::draft::Sizes,
) {
    let wall = thread.faces.first().and_then(|face| model.round_wall(face));
    let Some(wall) = wall else { return };
    let kind = thread.kind;
    thread.fit_wall(&wall, by_hand);
    if thread.kind != kind && !by_hand.play {
        thread.play = last.play(thread.kind);
    }
}

/// `placed` with its numbers to the finest steps their handles snap to, the distance never 0
/// and the angle at most half a turn either way.
fn rounded(placed: OnCylinder, rounding: Rounding) -> OnCylinder {
    let degrees = (placed.angle.to_degrees() * 10.0).round() / 10.0;
    let degrees = if degrees <= -180.0 { 180.0 } else { degrees };
    OnCylinder {
        distance: round_distance(placed.distance, rounding).max(0.01),
        angle: degrees.to_radians(),
        ..placed
    }
}

/// The lines from what holds a hole on a face to its center, in the world: from the reference
/// edges of one on a flat face, from the end of its cylinder for one on a round face.
fn hole_guides(hole: &Hole, model: &BuiltModel, steps: &[Step]) -> Vec<[glam::Vec3; 2]> {
    if let Some(placed) = hole.on_cylinder() {
        #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
        let world = |p: [f64; 3]| glam::Vec3::from_array(p.map(|v| v as f32));
        return model
            .cylinder_seat(placed)
            .map(|seat| [world(seat.end_point().into()), world(seat.point().into())])
            .into_iter()
            .collect();
    }
    let (
        SketchPlane::Face {
            reference,
            frame_hint,
        },
        Some(placed),
    ) = (&hole.plane, hole.centers.first())
    else {
        return Vec::new();
    };
    let Some(frame) = model.face_frame(reference, frame_hint) else {
        return Vec::new();
    };
    let Some(lines) = hole
        .references
        .iter()
        .map(|r| model.hole_edge(&r.edge, &frame).ok())
        .collect::<Option<Vec<_>>>()
    else {
        return Vec::new();
    };
    let center = model.hole_center(hole, &frame, steps).unwrap_or(*placed);
    #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
    let world = |p| {
        let p = frame.lift(p);
        glam::Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32)
    };
    lines
        .iter()
        .map(|line| [world(line.foot(center)), world(center)])
        .collect()
}

/// A new reference distance, to the finest step a handle drag snaps to.
fn round_distance(distance: f64, rounding: Rounding) -> f64 {
    let steps = match rounding {
        Rounding::Millimeters => 100.0,
        Rounding::Inches => 1000.0 / 25.4,
    };
    (distance * steps).round() / steps
}

/// A face hole's reference edges from the straight edges picked, at most two: the first and the latest.
/// The first edge picked for a hole following a round edge lets go of that edge.
fn read_references(hole: &mut Hole, state: &mut ModelingViewportState, context: &ReadContext) {
    let (
        None,
        SketchPlane::Face {
            reference,
            frame_hint,
        },
        [placed, ..],
    ) = (&hole.points, &hole.plane, hole.centers.as_slice())
    else {
        state.view.selected = Shared::default();
        return;
    };
    let Some(frame) = (context.face_frame)(reference, frame_hint) else {
        return;
    };
    // New distances count from where the hole drills now.
    let center = (context.hole_center)(hole, &frame).unwrap_or(*placed);
    let mut picked: Vec<(TopoRef, EdgeLine)> = state
        .view
        .selected
        .iter()
        .filter(|p| p.kind == SubshapeKind::Edge)
        .filter_map(|p| {
            let edge = p.reference();
            let line = (context.hole_edge)(&edge, &frame)?;
            Some((edge, line))
        })
        .collect();
    if hole.concentric.is_none() || !picked.is_empty() {
        hole.centers[0] = center;
        hole.concentric = None;
    }
    let references = &mut hole.references;
    picked.sort_by_key(|(edge, _)| {
        references
            .iter()
            .position(|r| r.edge.name == edge.name)
            .unwrap_or(usize::MAX)
    });
    if picked.len() > 2 {
        picked.drain(1..picked.len() - 1);
    }
    *references = picked
        .into_iter()
        .map(|(edge, line)| {
            let distance = references
                .iter()
                .find(|r| r.edge.name == edge.name)
                .map_or_else(
                    || round_distance(line.distance(center), context.rounding),
                    |r| r.distance,
                );
            EdgeDistance { edge, distance }
        })
        .collect();
    state.view.selected.retain(|p| {
        p.kind == SubshapeKind::Edge && references.iter().any(|r| r.edge.name == p.name)
    });
}

/// The picks showing a hole's centers: its face points, the first where the references hold it, or its sketch points.
fn seed_centers<'a>(
    hole: &Hole,
    steps: &[Step],
    built: &dyn Fn() -> &'a BuiltModel,
) -> Vec<PointPick> {
    if let Some(points) = &hole.points {
        return points
            .points
            .iter()
            .map(|point| PointPick::Sketch {
                sketch: points.sketch,
                point: *point,
            })
            .collect();
    }
    if let Some(placed) = hole.on_cylinder() {
        return built()
            .cylinder_seat(placed)
            .map(|seat| PointPick::Face {
                face: Box::new(SelectedPick {
                    planar: false,
                    ..to_pick(&placed.face, SubshapeKind::Face)
                }),
                at: seat.point().into(),
                round: None,
            })
            .into_iter()
            .collect();
    }
    let SketchPlane::Face {
        reference,
        frame_hint,
    } = &hole.plane
    else {
        return vec![];
    };
    let built = built();
    let Some(frame) = built.face_frame(reference, frame_hint) else {
        return vec![];
    };
    let mut centers = hole.centers.clone();
    if let (Some(first), Some(center)) =
        (centers.first_mut(), built.hole_center(hole, &frame, steps))
    {
        *first = center;
    }
    let round = hole
        .followed()
        .map(|edge| Box::new(to_pick(edge, SubshapeKind::Edge)));
    let face = to_pick(reference, SubshapeKind::Face);
    centers
        .iter()
        .map(|c| {
            let at = frame.lift(*c);
            PointPick::Face {
                face: Box::new(face.clone()),
                at: [at.x(), at.y(), at.z()],
                round: round.clone(),
            }
        })
        .collect()
}

pub fn to_pick(reference: &TopoRef, kind: SubshapeKind) -> SelectedPick {
    SelectedPick {
        name: reference.name.clone(),
        kind,
        fingerprint: reference.fingerprint,
        planar: true,
        adjacency: reference.adjacency.clone(),
        thread: None,
    }
}

/// The picks of a viewport state, compared to skip unchanged reads.
pub type PickSnapshot = (
    Vec<SelectedPick>,
    Vec<(Uuid, RegionRef)>,
    Vec<(Uuid, Uuid)>,
    Vec<PointPick>,
    Vec<SnapPick>,
    Vec<Uuid>,
);

pub fn pick_snapshot(state: &ModelingViewportState) -> PickSnapshot {
    (
        state.view.selected.iter().cloned().collect(),
        state.view.picked_regions.clone(),
        state.view.picked_curves.clone(),
        state.view.picked_points.clone(),
        state.view.picked_snaps.clone(),
        state.view.selected_datums.clone(),
    )
}

/// Ends every selection in the view.
pub fn clear_picks(state: &mut ModelingViewportState) {
    state.view.selected = Shared::default();
    state.view.selected_datums.clear();
    state.inbox.held_plane = None;
    state.view.plane_hover = None;
    state.view.axis_hover = None;
    state.view.selected_sketch = None;
    state.view.picked_regions.clear();
    state.view.picked_curves.clear();
    state.view.picked_points.clear();
    state.view.picked_snaps.clear();
    state.view.hovered_snap = None;
    state.view.hovered_snap_pick = None;
    state.view.snap_candidates.clear();
}

impl PartWorkspace {
    /// Sends viewport picks to `field` of the open draft.
    pub(crate) fn activate_field(&mut self, cx: &mut Cx<'_>, field: PickField) {
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        self.active_field = Some(field);
        self.number_target =
            crate::fillet_sets::radius_beside(&draft.item.operation, field).or(self.number_target);
        self.picks_again = false;
        self.dialog.batch.end();
        let preview =
            !field.hides_preview(&draft.item.operation) && !Self::preview_held(&cx.read());
        if draft.preview != preview {
            Self::commit_session(cx, SessionChange::SetDraftPreview(preview));
        }
        // The previewed step may have consumed what the field holds, like a Combine its tools.
        self.seed_on_land = draft.preview && !preview;
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = field.mode(&draft.item.operation);
                s.inbox.thread_faces = field == PickField::Features;
                s.inbox.single_edges = field == PickField::References;
                s.inbox.picks_pieces = matches!(field, PickField::Edges | PickField::SetEdges(_));
                clear_picks(s);
            });
        if !self.seed_on_land {
            self.show_picks(&cx.read(), field, &draft.item);
        }
        self.unshown_picks.clear();
        self.picks_shown_in = None;
        // Only picks made after activation change the field.
        self.read_picks = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| pick_snapshot(&s));
    }

    /// Shows what `field` of the drafted `step` holds as the picks of the model they lie on.
    pub(crate) fn show_picks(&self, cx: &ViewCx<'_>, field: PickField, step: &Step) {
        let steps = Self::steps(cx);
        let model = self.model_picked_on(cx, field);
        let built = || &*model;
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                clear_picks(s);
                field.seed(
                    &step.operation,
                    &step.piece_marks,
                    s,
                    &steps,
                    &**cx.view,
                    &built,
                );
            });
    }

    /// Fills the pick fields of the new step `id` from `preselection`, reading
    /// against the model in view. A `typed` Datum keeps its type.
    pub(crate) fn preselect(
        cx: &ViewCx<'_>,
        preselection: &Preselection,
        operation: &mut ModelingOperation,
        id: Uuid,
        typed: bool,
    ) -> Filled {
        let before = operation.clone();
        let filled = Self::fill_fields(cx, preselection, operation, id, typed);
        settle_datum(operation, &before, None, &Self::model_in_view(cx));
        filled
    }

    fn fill_fields(
        cx: &ViewCx<'_>,
        preselection: &Preselection,
        operation: &mut ModelingOperation,
        id: Uuid,
        typed: bool,
    ) -> Filled {
        if preselection.no_picks() && preselection.body().is_none() && preselection.rows.is_empty()
        {
            return Filled::default();
        }
        let model = Self::model_in_view(cx);
        let threaded = matches!(operation, ModelingOperation::Pattern(_))
            .then(|| preselection.with_threads(&model));
        let preselection = threaded.as_ref().unwrap_or(preselection);
        // A sketch or a suppressed step makes nothing to copy and has no face.
        let row_faces: Vec<TopoRef> = (preselection.rows.iter())
            .filter_map(|step| model.face_of_step(*step))
            .collect();
        let steps = Self::steps(cx);
        let face_frame = |reference: &TopoRef, hint: &PlaneFrame| model.face_frame(reference, hint);
        let cylinder_place = |face: &TopoRef, at: [f64; 3]| model.place_on_cylinder(face, at);
        let hole_edge = |edge: &TopoRef, frame: &ResolvedFrame| model.hole_edge(edge, frame).ok();
        let is_round = |edge: &TopoRef| {
            model
                .names
                .resolve_single(edge)
                .and_then(|shape| shape.as_edge()?.circle_axis())
                .is_some()
        };
        let hole_center =
            |hole: &Hole, frame: &ResolvedFrame| model.hole_center(hole, frame, &steps);
        let circle_center =
            |edge: &TopoRef, face: Option<&TopoRef>| circle_center(&model, &steps, edge, face);
        let round = |pick: &SelectedPick| {
            pick.kind == SubshapeKind::Face
                && !pick.planar
                && model.round_wall(&pick.reference()).is_some()
        };
        let body_of = |face: &TopoName| model.body_of_face(face).cloned();
        let body_faces = |body: &BodyId| model.body_faces(body);
        let vertex_of = |corner: &SnapPick| corner.vertex(&model);
        let gives_axis =
            |reference: &AxisRef| model.axis_line(&Axis::picked(reference.clone())).is_some();
        let edge_chain = |edge: &TopoRef| {
            model.names.resolve_single(edge)?;
            Some(model.edge_chain(edge))
        };
        let holds_edge = |edge: &TopoRef| model.holds_edge(edge);
        let mut filled = preselection.fill(
            operation,
            typed,
            &ReadContext {
                steps: &steps,
                sketches: &model.sketches,
                inputs: &**cx.view,
                draft_id: id,
                model: &model,
                gives_axis: &gives_axis,
                face_frame: &face_frame,
                cylinder_place: &cylinder_place,
                hole_edge: &hole_edge,
                is_round: &is_round,
                hole_center: &hole_center,
                circle_center: &circle_center,
                round: &round,
                body_of: &body_of,
                body_faces: &body_faces,
                rounding: Self::rounding(cx),
                edge_chain: &edge_chain,
                holds_edge: &holds_edge,
                vertex_of: &vertex_of,
            },
            &|faces| model.face_boundary_edges(faces),
            &row_faces,
        );
        if matches!(
            operation,
            ModelingOperation::Fillet(_) | ModelingOperation::Chamfer(_)
        ) {
            filled.faces = preselection.faces_of_edges(operation, &model);
        }
        filled
    }

    /// Whether a timeline click on `step` picks it into the Features field.
    pub(crate) fn picks_feature_row(&self, cx: &ViewCx<'_>, step: &Step) -> bool {
        self.active_field == Some(PickField::Features)
            && Self::draft(cx).is_some_and(|d| d.item.id != step.id)
            && !matches!(
                step.operation,
                ModelingOperation::Sketch(_)
                    | ModelingOperation::Datum(_)
                    | ModelingOperation::ReferenceImage(_)
            )
    }

    /// Toggles `step` in the Features field as if one of its faces was picked.
    pub(crate) fn pick_feature_row(&mut self, cx: &mut Cx<'_>, step: Uuid) {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.view.selected.iter().any(|p| p.name.step == step) {
                    s.view.selected.retain(|p| p.name.step != step);
                } else if let Some(face) = s.outbox.step_faces.iter().find(|f| f.name.step == step)
                {
                    s.view.selected.insert(face.clone());
                }
            });
        self.sync_field(cx);
    }

    /// Toggles `body` in the active body field as if one of its faces was clicked.
    pub(crate) fn pick_body_row(&mut self, cx: &mut Cx<'_>, body: &BodyId) {
        let Some(model) = Self::shown_model(&cx.read()) else {
            return;
        };
        let faces = model.body_faces(body);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let of_body = |p: &SelectedPick| faces.iter().any(|f| f.name == p.name);
                if s.view.selected.iter().any(of_body) {
                    s.view.selected.retain(|p| !of_body(p));
                } else {
                    s.view
                        .selected
                        .extend(faces.iter().map(|f| to_pick(f, SubshapeKind::Face)));
                }
            });
        self.sync_field(cx);
    }

    /// The model the edges of the drafted Fillet, Chamfer or Hole are picked on, `None` until it lands.
    pub(crate) fn edges_picked_on(&self, cx: &ViewCx<'_>) -> Option<std::sync::Arc<BuiltModel>> {
        if Self::draft(cx).is_some_and(|d| d.preview) {
            return self
                .cache
                .before_draft_placed_ready(cx.view, cx.data, Self::placed(cx));
        }
        Self::shown_model(cx)
    }

    /// Drops the picks of faces, edges, sketch curves, regions and bodies the model they were
    /// picked on no longer holds. Those of a field with a list stay until the view draws the
    /// model, see [`Self::reshow_held_picks`].
    pub(crate) fn drop_vanished_picks(&mut self, cx: &ViewCx<'_>) {
        let Some(shown) = self.shown_ready(cx) else {
            return;
        };
        let model = shown.model();
        self.recheck_picks = self.cache.building(cx.data);
        let listed =
            self.active_field.is_some_and(PickField::holds_list) && Self::draft(cx).is_some();
        let sketch = |id: Uuid| {
            model
                .sketches
                .iter()
                .find(|(s, _)| *s == id)
                .map(|(_, s)| s)
        };
        let steps: Vec<Uuid> = Self::steps(cx).iter().map(|s| s.id).collect();
        let picks_snaps = self.active_field.is_some_and(PickField::picks_snaps);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if picks_snaps {
                    s.view
                        .picked_snaps
                        .retain(|p| !model.names.resolve_or_twins(&p.pick.name).is_empty());
                }
                if !listed {
                    s.view
                        .selected
                        .retain(|p| !model.names.resolve_or_twins(&p.name).is_empty());
                    let mut profiles: HashMap<Uuid, Option<Profile>> = HashMap::new();
                    for (id, _) in &s.view.picked_regions {
                        (profiles.entry(*id)).or_insert_with(|| {
                            sketch(*id).and_then(|s| shown_profile(*id, s, &**cx.view))
                        });
                    }
                    let mut lookups: HashMap<Uuid, RegionLookup> = (profiles.iter())
                        .filter_map(|(id, p)| {
                            Some((*id, RegionLookup::new(p.as_ref()?, sketch(*id)?)))
                        })
                        .collect();
                    s.view.picked_regions.retain(|(id, region)| {
                        let found = |lookup: &mut RegionLookup| {
                            (lookup.pick(region)).is_some_and(|picked| !picked.regions.is_empty())
                        };
                        sketch(*id).is_some() && lookups.get_mut(id).is_none_or(found)
                    });
                    s.view.picked_curves.retain(|(id, curve)| {
                        sketch(*id)
                            .is_some_and(|sketch| sketch.entities.iter().any(|(e, _)| e == curve))
                    });
                }
                s.view.selected_sketch = s
                    .view
                    .selected_sketch
                    .filter(|sketch| steps.contains(sketch));
            });
        if self
            .body_selected
            .as_ref()
            .is_some_and(|body| model.bodies.iter().all(|b| b.id != *body))
        {
            self.body_selected = None;
        }
    }

    /// Accepts the pieces projected edges cut the region into that the new step picked by itself,
    /// once the model holds its sketch as walked. A pick the user changed stays.
    pub(crate) fn settle_only_region(&mut self, cx: &mut Cx<'_>) {
        let Some((step, region)) = self.only_region.clone() else {
            return;
        };
        if Self::draft(&cx.read()).is_none_or(|draft| {
            draft.item.id != step || !matches!(draft.origin, DraftOrigin::New(_))
        }) {
            return;
        }
        let Some(shown) = self.shown_ready(&cx.read()) else {
            return;
        };
        let sketch_id = region.key.sketch;
        let model = std::sync::Arc::clone(shown.model());
        let walked = model.sketches.iter().find(|(id, _)| *id == sketch_id);
        let Some((_, walked)) = walked.filter(|_| !self.cache.building(cx.data)) else {
            return;
        };
        self.only_region = None;
        // Picks made since the last refresh belong to the draft before its region settles.
        self.sync_field(cx);
        let writes = StepTool::settle_only_region(&region, walked, &**cx.view);
        if writes.is_empty() {
            return;
        }
        Self::commit_writes(cx, writes);
        let mut operation = Self::draft(&cx.read()).map(|draft| draft.item.operation.clone());
        let regions = operation.as_mut().and_then(ModelingOperation::regions_mut);
        let (Some(PickField::Profiles), Some(RegionSelection::Regions(regions))) =
            (self.active_field, regions)
        else {
            return;
        };
        if regions.iter().any(|r| r.key.sketch != sketch_id) {
            return;
        }
        let shown = shown_profile(sketch_id, walked, &**cx.view).map(|profile| (walked, profile));
        let picks = regions_in(shown, sketch_id, regions);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.view.picked_regions = picks;
            });
        self.read_picks = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| pick_snapshot(&s));
    }

    /// Seeds the active field from the model without the draft's preview once it landed, unless a pick came first.
    pub(crate) fn seed_landed_field(&mut self, cx: &ViewCx<'_>) {
        let Some(shown) = self.shown_ready(cx) else {
            return;
        };
        let model = std::sync::Arc::clone(shown.model());
        if model.preview.is_some() {
            return;
        }
        self.seed_on_land = false;
        let (Some(field), Some(draft)) = (self.active_field, Self::draft(cx).cloned()) else {
            return;
        };
        let steps = Self::steps(cx);
        let model = match field {
            PickField::Centers => self.model_picked_on(cx, field),
            _ => model,
        };
        let built = || &*model;
        let read = self.read_picks.clone();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if read.as_ref() == Some(&pick_snapshot(s)) {
                    field.seed(
                        &draft.item.operation,
                        &draft.item.piece_marks,
                        s,
                        &steps,
                        &**cx.view,
                        &built,
                    );
                }
            });
        self.read_picks = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| pick_snapshot(&s));
    }

    /// Stops picking into the draft, keeping what is picked.
    pub(crate) fn deactivate_field(&mut self, cx: &mut Cx<'_>) {
        self.active_field = None;
        self.picks_again = false;
        self.seed_on_land = false;
        self.dialog.batch.end();
        self.read_picks = None;
        if !Self::preview_held(&cx.read()) && Self::draft(&cx.read()).is_some_and(|d| !d.preview) {
            Self::commit_session(cx, SessionChange::SetDraftPreview(true));
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = PickMode::Off;
                s.inbox.thread_faces = false;
                s.inbox.single_edges = false;
                clear_picks(s);
            });
    }

    pub(crate) fn preview_held(cx: &ViewCx<'_>) -> bool {
        cx.shared.preview_guards.is_held(cx.path, cx.data)
    }

    /// Where the model cache finds the overrides of the part edited in place, `None` in its own tab.
    pub(crate) fn placed(cx: &ViewCx<'_>) -> Option<model_cache::Placed> {
        cx.in_place.map(|in_place| model_cache::Placed {
            host: in_place.host,
            instance: in_place.instance,
        })
    }

    /// The model as the view shows it once built, with the overrides of its instance in place.
    pub(crate) fn shown_ready(&self, cx: &ViewCx<'_>) -> Option<model_cache::Shown> {
        Self::placed(cx).map_or_else(
            || self.cache.shown_ready(cx.view, cx.data),
            |placed| self.cache.placed_ready(cx.view, cx.data, placed),
        )
    }

    /// The model the viewport drew last.
    pub(crate) fn shown_model(
        cx: &ViewCx<'_>,
    ) -> Option<std::sync::Arc<modeling_module::persistent_data::BuiltModel>> {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| s.view.model.as_ref().map(|m| std::sync::Arc::clone(&m.0)))
    }

    /// The model the view shows, which picks name, else an empty one before the first draw.
    pub(crate) fn model_in_view(cx: &ViewCx<'_>) -> std::sync::Arc<BuiltModel> {
        Self::shown_model(cx).unwrap_or_else(|| {
            std::sync::Arc::new(modeling_module::persistent_data::PersistentData::default().build())
        })
    }

    /// `reference`, just picked in the view, holding its later repair to where it lies.
    pub(crate) fn place_pick(&self, cx: &ViewCx<'_>, reference: &TopoRef) -> Option<TopoRef> {
        (self.model_before_draft(cx))
            .and_then(|model| model.placing()(reference))
            .or_else(|| Self::model_in_view(cx).placing()(reference))
    }

    /// Has the picks of `operation` that `before` lacks, just made in the view, hold their later
    /// repair to where they lie.
    pub(crate) fn place_new_picks(
        &self,
        cx: &ViewCx<'_>,
        operation: &mut ModelingOperation,
        before: Option<&ModelingOperation>,
    ) {
        // A field that keeps the preview on picks on the body before the draft.
        let base = self.model_before_draft(cx);
        let shown = Self::model_in_view(cx);
        let (on_base, on_shown) = (base.as_ref().map(|m| m.placing()), shown.placing());
        operation.place_new_picks(before, |r| {
            let on_base = on_base.as_ref().and_then(|place| place(r));
            on_base.or_else(|| on_shown(r))
        });
    }

    /// The model the picks of `field` lie on: before the draft for a hole's placement, whose own
    /// cut may take the edges it is placed on away, and for the bodies of a Scale, whose marks hold
    /// where they lie before it, else the one in view.
    pub(crate) fn model_picked_on(
        &self,
        cx: &ViewCx<'_>,
        field: PickField,
    ) -> std::sync::Arc<BuiltModel> {
        let changed_in_view = || {
            Self::draft(cx).is_some_and(|d| match d.item.operation {
                // The thread in the view has cut up the wall its field holds.
                ModelingOperation::Thread(_) => true,
                ModelingOperation::Scale(_) => field.picks_bodies(),
                _ => false,
            })
        };
        let before = (matches!(field, PickField::Centers | PickField::References)
            || changed_in_view())
        .then(|| self.model_before_draft(cx))
        .flatten();
        before.unwrap_or_else(|| Self::model_in_view(cx))
    }

    /// The model before the open draft, once it is built.
    fn model_before_draft(&self, cx: &ViewCx<'_>) -> Option<std::sync::Arc<BuiltModel>> {
        self.cache
            .before_draft_placed_ready(cx.view, cx.data, Self::placed(cx))
    }

    /// Ends the preview hold of the open draft and drops its notice, `true` when it had one.
    pub(crate) fn end_preview_hold(cx: &mut Cx<'_>) -> bool {
        let folder = cx.path;
        let shown = Self::shown_model(&cx.read());
        if !cx
            .shared
            .preview_guards
            .release(folder, cx.data, shown.as_ref())
        {
            return false;
        }
        let notice = Self::session(&cx.read()).draft_notice.clone();
        let kept = workspace_kit::ui::recovery::notice_without_hold(notice.as_deref());
        if kept != notice {
            Self::commit_session(cx, SessionChange::NoteDraft(kept));
        }
        true
    }

    /// Guards the preview of the shown draft until a build of it is drawn.
    pub(crate) fn arm_preview_guard(cx: &mut Cx<'_>) {
        let folder = cx.path;
        let shown = Self::shown_model(&cx.read());
        // A background tab's draft cannot change, so its cached preview build stays safe.
        if shown.as_ref().is_some_and(|m| m.preview.is_some()) {
            return;
        }
        cx.shared
            .preview_guards
            .arm(folder, cx.data, shown.as_ref());
    }

    /// Drops the guard of the shown draft as it leaves the screen, keeping a hold.
    pub(crate) fn disarm_preview_guard(cx: &mut Cx<'_>) {
        cx.shared.preview_guards.disarm(cx.path, cx.data);
    }

    /// Ends the guard of the shown draft once the viewport drew a build of it.
    pub(crate) fn sync_preview_guard(cx: &mut Cx<'_>) {
        // A build missing attachments still to arrive did not run the draft on its real input.
        if cx.loading {
            return;
        }
        let folder = cx.path;
        let shown = Self::shown_model(&cx.read());
        let draft_open = Self::draft(&cx.read()).is_some();
        cx.shared
            .preview_guards
            .drawn(folder, cx.data, shown.as_ref(), draft_open);
    }

    /// Returns the viewport to plain model selection after a dialog closes.
    pub(crate) fn release_fields(&mut self, cx: &ViewCx<'_>) {
        self.active_field = None;
        self.read_picks = None;
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = PickMode::Normal;
                s.inbox.thread_faces = false;
                s.inbox.single_edges = false;
                s.inbox.picks_pieces = false;
                clear_picks(s);
            });
    }

    /// Puts `plane` into the draft's Plane or Second plane `field`, ending picking into it like the sketch plane picker.
    /// A Draft that has its faces then also stops picking them, so its preview shows.
    pub(crate) fn set_plane_field(
        &mut self,
        cx: &mut Cx<'_>,
        field: PickField,
        plane: SketchPlane,
    ) {
        let model = Self::model_in_view(&cx.read());
        let saved = Self::saved_step(&cx.read());
        self.edit_draft(cx, |op| {
            let before = op.clone();
            put_plane(field, op, plane, &model);
            settle_datum(op, &before, saved.as_ref(), &model);
        });
        let filled = self.active_field == Some(PickField::Faces)
            && Self::draft(&cx.read())
                .is_some_and(|d| PickField::opening(&d.item.operation).is_none());
        if self.active_field == Some(field) || filled {
            self.deactivate_field(cx);
        }
    }

    /// The step the open draft edits as last accepted, `None` for a new one.
    pub(crate) fn saved_step(cx: &ViewCx<'_>) -> Option<Step> {
        let id = Self::draft(cx)?.item.id;
        Self::steps(cx).into_iter().find(|step| step.id == id)
    }

    /// Settles `operation`, the draft's with other picks, by the draft and the step it edits.
    fn settle_draft(cx: &ViewCx<'_>, operation: &mut ModelingOperation, model: &BuiltModel) {
        let Some(draft) = Self::draft(cx) else {
            return;
        };
        let saved = Self::saved_step(cx);
        settle_datum(operation, &draft.item.operation, saved.as_ref(), model);
    }

    /// Puts `reference` into the draft's Axis or Second line `field`, ending picking into it like the Plane field.
    pub(crate) fn set_axis_field(&mut self, cx: &mut Cx<'_>, field: PickField, reference: AxisRef) {
        let Some(mut operation) = Self::draft(&cx.read()).map(|d| d.item.operation.clone()) else {
            return;
        };
        put_axis(
            field,
            &mut operation,
            reference,
            &Self::model_in_view(&cx.read()),
        );
        self.dialog.chosen_axis = axis_of(&operation).cloned();
        let wraps = self.wraps_coil(&cx.read());
        Self::settle_draft(&cx.read(), &mut operation, &Self::model_in_view(&cx.read()));
        let next = PickField::fields(&operation)
            .into_iter()
            .find(|f| matches!(f, PickField::Point | PickField::SecondAxis) && f.waits(&operation));
        if wraps {
            let model = Self::model_in_view(&cx.read());
            Self::size_to_first_pick(&cx.read(), &model, &mut operation);
        }
        let parted = self.pick_direction(&cx.read(), field, &mut operation);
        self.edit_draft(cx, |op| *op = operation);
        if wraps || parted {
            self.load_numbers();
        }
        if self.active_field == Some(field) {
            self.deactivate_field(cx);
            if let Some(next) = next {
                self.activate_field(cx, next);
            }
        }
    }

    /// Whether the draft is a new Coil whose numbers still follow the circle or cylinder its axis takes.
    pub(crate) fn wraps_coil(&self, cx: &ViewCx<'_>) -> bool {
        self.numbers_edited.is_empty()
            && Self::draft(cx).is_some_and(|d| {
                matches!(d.origin, DraftOrigin::New(_))
                    && matches!(d.item.operation, ModelingOperation::Coil(_))
            })
    }

    /// The diameter of the circular edge or cylindrical face `axis` names, in the model in view.
    fn round_diameter(cx: &ViewCx<'_>, axis: &AxisRef) -> Option<f64> {
        let built = Self::model_in_view(cx);
        let radius = match axis {
            AxisRef::Edge(edge) => built.names.resolve_single(edge)?.as_edge()?.circle_radius(),
            AxisRef::Face(face) => built
                .names
                .faces_around_axis(face)
                .first()?
                .cylinder_radius(),
            _ => None,
        }?;
        Some(radius * 2.0)
    }

    /// Applies an axis clicked in the view to the active Axis field.
    pub(crate) fn apply_axis_pick(&mut self, cx: &mut Cx<'_>) {
        let Some(candidate) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .take(|request| match request {
                        ViewRequest::AxisPicked(axis) => Some(axis.clone()),
                        _ => None,
                    })
                    .pop()
            })
            .flatten()
        else {
            return;
        };
        let Some(draft) = Self::draft(&cx.read()).map(|d| d.item.id) else {
            return;
        };
        let Some(field) = self.active_field.filter(|field| field.mode_is_axis()) else {
            return;
        };
        // A previewed draft shows its own faces and edges, which cannot be its inputs.
        if let AxisCandidate::Edge(pick) | AxisCandidate::Face(pick) = &candidate {
            if pick.name.step == draft {
                return;
            }
        }
        self.set_axis_field(cx, field, candidate.reference());
    }

    /// What an axis is called in tips and the dialog.
    pub(crate) fn axis_label(cx: &ViewCx<'_>, axis: &AxisRef) -> String {
        let step_name = |id, deleted: &str| {
            Self::step(cx, id).map_or_else(|| format!("a deleted {deleted}"), |s| s.name)
        };
        match axis {
            AxisRef::World(axis) => format!("{axis:?} axis"),
            AxisRef::Datum(id) | AxisRef::DatumAxis(id) => {
                Self::step(cx, *id).map_or_else(|| "Deleted datum".into(), |s| s.name)
            }
            AxisRef::SketchLine { sketch, .. } => {
                format!("Line of {}", step_name(*sketch, "sketch"))
            }
            AxisRef::Edge(edge) => format!("Edge of {}", step_name(edge.name.step, "step")),
            AxisRef::Face(face) => {
                let flank = face.name.flank_on(&face.adjacency);
                Self::thread_label(cx, flank.and_then(TopoName::thread_step))
                    .unwrap_or_else(|| format!("Face of {}", step_name(face.name.step, "step")))
            }
        }
    }

    /// What the Center field of a gear shows.
    pub(crate) fn center_label(cx: &ViewCx<'_>, operation: &ModelingOperation) -> String {
        let ModelingOperation::Gear(Gear { center, .. }) = operation else {
            return String::new();
        };
        let (what, step) = match center {
            GearCenter::Origin => return "Origin".into(),
            GearCenter::Face(face) => ("Face", face.name.step),
            GearCenter::Edge(edge) => ("Edge", edge.name.step),
            GearCenter::Point { sketch, .. } => ("Point", *sketch),
        };
        let step = Self::step(cx, step).map_or_else(|| "a deleted step".into(), |s| s.name);
        format!("{what} of {step}")
    }

    /// What a thread the step `thread` made is called.
    pub(crate) fn thread_label(cx: &ViewCx<'_>, thread: Option<Uuid>) -> Option<String> {
        let step = Self::step(cx, thread?)?;
        let ModelingOperation::Thread(thread) = step.operation else {
            return None;
        };
        Some(match thread.kind {
            ThreadKind::Screw => format!("Thread {}", thread.label()),
            ThreadKind::JarLid => thread.label(),
        })
    }

    /// Whether the step holding `axis` is gone.
    pub(crate) fn axis_deleted(cx: &ViewCx<'_>, axis: &AxisRef) -> bool {
        let step = match axis {
            AxisRef::World(_) => return false,
            AxisRef::Datum(id)
            | AxisRef::DatumAxis(id)
            | AxisRef::SketchLine { sketch: id, .. } => *id,
            AxisRef::Edge(pick) | AxisRef::Face(pick) => pick.name.step,
        };
        Self::step(cx, step).is_none()
    }

    /// `operation` without the sketch points of a hole its sketch no longer has.
    pub(crate) fn without_lost_points(
        cx: &ViewCx<'_>,
        operation: &ModelingOperation,
    ) -> ModelingOperation {
        let mut operation = operation.clone();
        if let ModelingOperation::Hole(hole) = &mut operation {
            if let Some(points) = &mut hole.points {
                let sketch = Self::step(cx, points.sketch).and_then(|s| match s.operation {
                    ModelingOperation::Sketch(sketch) => {
                        Some(Self::shown_sketch(cx, points.sketch, &sketch))
                    }
                    _ => None,
                });
                points.points.retain(|id| {
                    sketch
                        .as_ref()
                        .is_some_and(|s| s.points.iter().any(|(point, _)| point == id))
                });
            }
        }
        operation
    }

    /// Shows the axes or pull direction of the open draft in the view, where the model resolves them.
    pub(crate) fn sync_shown_axes(cx: &ViewCx<'_>) {
        let vector = |v: [f64; 3]| {
            #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
            glam::Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32)
        };
        let model = Self::shown_model(cx);
        let shown: Vec<ShownAxis> = Self::draft(cx)
            .filter(|_| Self::session(cx).active_sketch.is_none())
            .zip(model.as_ref())
            .map_or_else(Vec::new, |(draft, model)| {
                let operation = &draft.item.operation;
                let line = |axis: &Axis| match operation {
                    ModelingOperation::Datum(datum) => {
                        let line = datum::line_in(&datum.kind, axis, model)?;
                        Some((line.origin.into(), line.direction.into()))
                    }
                    _ => model.axis_line(axis),
                };
                let made = match operation {
                    ModelingOperation::Datum(datum) => datum::made_axis(datum, model)
                        .map(|line| (line.origin.into(), line.direction.into())),
                    ModelingOperation::Draft(draft) => model.pull_line(draft),
                    _ => None,
                };
                [PickField::Axis, PickField::SecondAxis]
                    .into_iter()
                    .filter_map(|field| axis_in(field, operation))
                    .filter_map(line)
                    .chain(made)
                    .map(|(origin, direction)| ShownAxis {
                        origin: vector(origin),
                        direction: vector(direction),
                    })
                    .collect()
            });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.shown_axes != shown {
                    s.inbox.shown_axes = shown;
                }
            });
    }

    /// Draws a line from each reference edge of the open Hole to the center it holds.
    pub(crate) fn sync_hole_guides(&self, cx: &ViewCx<'_>) {
        let steps = Self::steps(cx);
        let hole = Self::draft(cx)
            .filter(|_| Self::session(cx).active_sketch.is_none())
            .and_then(|d| match &d.item.operation {
                ModelingOperation::Hole(hole) if hole.points.is_none() => Some(hole.clone()),
                _ => None,
            });
        let guides = hole
            .zip(
                self.model_before_draft(cx)
                    .or_else(|| Self::shown_model(cx)),
            )
            .map_or_else(Vec::new, |(hole, model)| hole_guides(&hole, &model, &steps));
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.guide_lines != guides {
                    s.inbox.guide_lines = guides;
                }
            });
    }

    /// Marks the points of the open Datum in the view.
    pub(crate) fn sync_held_points(cx: &ViewCx<'_>) {
        let model = Self::shown_model(cx);
        let held: Vec<glam::Vec3> = Self::draft(cx)
            .filter(|_| Self::session(cx).active_sketch.is_none())
            .and_then(|draft| match &draft.item.operation {
                ModelingOperation::Datum(datum) => Some(datum.kind.points()),
                _ => None,
            })
            .zip(model.as_ref())
            .map_or_else(Vec::new, |(points, model)| {
                let at = points.iter().filter_map(|point| model.point_at(point));
                #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
                at.map(|p| glam::Vec3::new(p.x as f32, p.y as f32, p.z as f32))
                    .collect()
            });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.held_points != held {
                    s.inbox.held_points = held;
                }
            });
    }

    /// What a point is called in tips.
    pub(crate) fn point_label(cx: &ViewCx<'_>, point: &PointRef) -> String {
        let step = Self::step(cx, point.step()).map_or_else(|| "a deleted step".into(), |s| s.name);
        match point {
            PointRef::Vertex(_) => format!("Corner of {step}"),
            PointRef::SketchPoint { .. } => format!("Point of {step}"),
            PointRef::CircleCenter(_) => format!("Circle center of {step}"),
            PointRef::Datum(_) => step,
        }
    }

    /// Draws the edges of the open Fillet, Chamfer, Flange, Convert to sheet or Sweep as picked while the
    /// field holding them does not pick, the round edge the open Hole follows and its reference edges,
    /// and the whole bodies of the step while a field takes bodies,
    /// and tells the view which pieces of cut edges stay with other picks.
    pub(crate) fn sync_held_picks(&self, cx: &ViewCx<'_>) {
        let held: Vec<SelectedPick> = Self::draft(cx)
            .filter(|_| Self::session(cx).active_sketch.is_none())
            .map_or_else(Vec::new, |d| match &d.item.operation {
                ModelingOperation::Fillet(f) => crate::fillet_sets::fields(f)
                    .into_iter()
                    .enumerate()
                    .filter(|(_, field)| self.active_field != Some(*field))
                    .flat_map(|(place, _)| f.edges_of_set(place).unwrap_or_default().to_vec())
                    .collect(),
                ModelingOperation::Chamfer(c) if self.active_field != Some(PickField::Edges) => {
                    let ChamferTarget::Edges(edges) = &c.target;
                    edges.clone()
                }
                ModelingOperation::Hole(hole) => {
                    let followed = hole.followed_among(&Self::steps(cx)).ok().flatten();
                    let references = hole.references.iter().filter(|_| hole.points.is_none());
                    let edges = followed.into_iter().chain(references.map(|r| &r.edge));
                    edges.cloned().collect()
                }
                ModelingOperation::Sweep(s) if self.active_field != Some(PickField::Path) => {
                    (s.along.iter())
                        .filter_map(|curve| match curve {
                            PathCurve::Edge { reference, .. } => Some((**reference).clone()),
                            PathCurve::Sketch { .. } => None,
                        })
                        .collect()
                }
                ModelingOperation::Flange(f) => f.edges.clone(),
                ModelingOperation::ConvertToSheet(c) => c.bends.clone(),
                _ => Vec::new(),
            })
            .iter()
            .map(|r| to_pick(r, SubshapeKind::Edge))
            .collect();
        // The picks that keep pieces of a cut edge, `None` for a step that takes the edge it finds.
        let later = Self::draft(cx).and_then(|d| match &d.item.operation {
            ModelingOperation::Fillet(f) => {
                let mut later = d.later_picks(Self::steps(cx));
                if let Some(place) =
                    (self.active_field).and_then(|field| crate::fillet_sets::place_of(f, field))
                {
                    later.extend(f.picks_beside(place).cloned());
                }
                Some(later)
            }
            ModelingOperation::Chamfer(_) => Some(d.later_picks(Self::steps(cx))),
            _ => None,
        });
        let holds_pieces = later.is_some();
        let later = later.unwrap_or_default();
        // Without a picking field the preview shows, whose colors a tint would cover.
        let step_bodies = Self::draft(cx)
            .filter(|_| self.active_field.is_some_and(PickField::picks_bodies))
            .map_or_else(Vec::new, |d| match &d.item.operation {
                ModelingOperation::Combine(c) => {
                    let kept = c.target.iter().map(|body| (body.clone(), BodyRole::Kept));
                    let others = c.tools.iter().map(|body| (body.clone(), BodyRole::Picked));
                    kept.chain(others).collect()
                }
                ModelingOperation::Split(Split { bodies, .. })
                | ModelingOperation::Scale(Scale { bodies, .. }) => picked_whole(bodies),
                operation => picked_whole(operation.bodies()),
            });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.holds_pieces = holds_pieces;
                if s.inbox.later_picks != later {
                    s.inbox.later_picks = later;
                }
                if s.inbox.held_picks != held {
                    s.inbox.held_picks = held;
                }
                if s.inbox.step_bodies != step_bodies {
                    s.inbox.step_bodies = step_bodies;
                }
            });
    }

    /// Empties `field` of the draft and picks into it.
    pub(crate) fn clear_field(&mut self, cx: &mut Cx<'_>, field: PickField) {
        let built = Self::model_in_view(&cx.read());
        let chosen = self.dialog.chosen_axis.clone();
        let start = self.cleared_direction(&cx.read(), field);
        self.edit_draft(cx, |op| {
            let before = op.clone();
            field.clear(op);
            if let (Some(start), ModelingOperation::Pattern(pattern)) = (start, &mut *op) {
                if let Some(axis) = pattern.direction_mut(field == PickField::SecondAxis) {
                    *axis = start;
                }
            }
            if field == PickField::Faces {
                start_direction(&built, chosen.as_ref(), faces_of(&before), op);
            }
        });
        // A cleared Center holds the origin, and picking on would hide the gear there.
        if field == PickField::Center {
            self.deactivate_field(cx);
        } else {
            self.activate_field(cx, field);
        }
    }

    /// Reads the picks in `state` into `field` of `operation`, the step of `draft`, against the
    /// model they lie on.
    pub(crate) fn read_picks_into(
        &self,
        cx: &ViewCx<'_>,
        field: PickField,
        draft: &Draft,
        operation: &mut ModelingOperation,
        state: &mut ModelingViewportState,
    ) {
        let steps = Self::steps(cx);
        let later = draft.steps_from(&steps);
        let built = self.model_picked_on(cx, field);
        let face_frame = |reference: &TopoRef, hint: &PlaneFrame| built.face_frame(reference, hint);
        let cylinder_place = |face: &TopoRef, at: [f64; 3]| built.place_on_cylinder(face, at);
        let hole_edge = |edge: &TopoRef, frame: &ResolvedFrame| built.hole_edge(edge, frame).ok();
        let is_round = |edge: &TopoRef| {
            built
                .names
                .resolve_single(edge)
                .and_then(|shape| shape.as_edge()?.circle_axis())
                .is_some()
        };
        let hole_center =
            |hole: &Hole, frame: &ResolvedFrame| built.hole_center(hole, frame, &steps);
        let circle_center =
            |edge: &TopoRef, face: Option<&TopoRef>| circle_center(&built, &steps, edge, face);
        let round = |pick: &SelectedPick| {
            pick.kind == SubshapeKind::Face
                && !pick.planar
                && built.round_wall(&pick.reference()).is_some()
        };
        let body_of = |face: &TopoName| built.body_of_face(face).cloned();
        let body_faces = |id: &BodyId| built.body_faces(id);
        let vertex_of = |corner: &SnapPick| corner.vertex(&built);
        // The picks lie on the body before the draft, which may have cut the chain apart.
        let before = draft.preview.then(|| self.model_before_draft(cx)).flatten();
        let below = before.as_ref().unwrap_or(&built);
        let holds_edge = |edge: &TopoRef| below.holds_edge(edge);
        let edge_chain = |edge: &TopoRef| {
            below.names.resolve_single(edge)?;
            let mut chain = below.edge_chain(edge);
            chain.retain(|e| !later.contains(&e.name.step));
            Some(chain)
        };
        let gives_axis =
            |reference: &AxisRef| built.axis_line(&Axis::picked(reference.clone())).is_some();
        field.read(
            operation,
            state,
            &ReadContext {
                steps: &steps,
                sketches: &built.sketches,
                inputs: &**cx.view,
                draft_id: draft.item.id,
                rounding: Self::rounding(cx),
                model: &built,
                gives_axis: &gives_axis,
                face_frame: &face_frame,
                cylinder_place: &cylinder_place,
                hole_edge: &hole_edge,
                is_round: &is_round,
                hole_center: &hole_center,
                circle_center: &circle_center,
                round: &round,
                body_of: &body_of,
                body_faces: &body_faces,
                edge_chain: &edge_chain,
                holds_edge: &holds_edge,
                vertex_of: &vertex_of,
            },
        );
    }

    /// Copies the active field's viewport picks into the draft.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn sync_field(&mut self, cx: &mut Cx<'_>) {
        let Some(field) = self.active_field else {
            return;
        };
        let Some(draft) = Self::session(&cx.read()).placed_draft() else {
            self.release_fields(&cx.read());
            return;
        };
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        let picks = pick_snapshot(&state);
        if self.read_picks.as_ref() == Some(&picks) {
            return;
        }
        let mut read = (*state).clone();
        let faces = read.outbox.take(|request| match request {
            ViewRequest::FaceEdgesPicked(face, edges) => Some((face.clone(), edges.clone())),
            _ => None,
        });
        let steps = Self::steps(&cx.read());
        // The preview and the steps after the draft show faces and edges that cannot be its inputs.
        let later = draft.steps_from(&steps);
        let names_steps = !field.picks_bodies();
        let picked = read.view.selected.len() + read.view.picked_snaps.len();
        let made_before = |p: &SelectedPick| {
            p.name.step != draft.item.id && !(names_steps && later.contains(&p.name.step))
        };
        read.view.selected.retain(&made_before);
        if field.picks_snaps() {
            read.view
                .picked_snaps
                .retain(|s| made_before(&s.pick) && s.on.as_ref().is_none_or(made_before));
        }
        if read.view.selected.len() + read.view.picked_snaps.len() < picked {
            cx.request(workspace::Request::Notice(format!(
                "{} can only use what the steps before it made.",
                draft.item.name
            )));
        }
        if field.mode_is_points() {
            read.view.picked_points.retain(|p| {
                p.reference().is_none_or(|point| {
                    point.step() != draft.item.id && !later.contains(&point.step())
                })
            });
        }
        let mut operation = draft.item.operation.clone();
        let built = self.model_picked_on(&cx.read(), field);
        let not_round = field == PickField::Cylinder
            && read
                .view
                .selected
                .iter()
                .any(|p| !datum::is_cylinder(&built, &p.reference()));
        let refused = match read.view.picked_points.last() {
            Some(PointPick::Face { face, at, .. })
                if field == PickField::Centers && !face.planar =>
            {
                let cylinder = built.place_on_cylinder(&face.reference(), *at).is_some();
                let pocket =
                    matches!(&operation, ModelingOperation::Hole(hole) if hole.is_pocket());
                match (cylinder, pocket) {
                    (true, false) => None,
                    (true, true) => Some("Hexagon and D shaft are for flat faces. Pick a flat face, or another type."),
                    (false, _) => Some("Hole takes flat faces and cylinders. For another face, sketch a point on a plane and pick that point."),
                }
            }
            _ => None,
        };
        // A body its mark finds under another id is held by that id, so a click on either is told apart.
        let marks = &draft.item.piece_marks;
        let mut found = Vec::new();
        if field.picks_bodies() {
            for id in draft.item.operation.bodies() {
                let body = built.marked_body(id, marks);
                found.extend(body.filter(|b| b.id != *id).map(|b| b.id.clone()));
            }
            operation.replace_bodies(|id| built.marked_body(id, marks).map(|b| b.id.clone()));
        }
        let held: Vec<BodyId> = operation
            .bodies()
            .into_iter()
            .map(|id| built.body(id).map_or_else(|| id.clone(), |b| b.id.clone()))
            .collect();
        let before = operation.clone();
        self.read_picks_into(&cx.read(), field, &draft, &mut operation, &mut read);
        let lost = self.lost_picks(&cx.read(), draft.item.id);
        let mut shown_as = before.clone();
        crate::lost_picks::hold_found_ids(&mut shown_as, &built, &draft);
        field.fill_lost_places(&shown_as, &mut operation, &lost, &self.unshown_picks);
        if bring_faces(
            &built,
            self.dialog.single_faces,
            Some(&draft.item.operation),
            &mut operation,
        ) {
            read.view.selected = faces_of(&operation)
                .iter()
                .map(|face| to_pick(face, SubshapeKind::Face))
                .collect();
        }
        self.place_new_picks(&cx.read(), &mut operation, Some(&draft.item.operation));
        let picked_on = self.edges_picked_on(&cx.read());
        crate::fillet_sets::take_from_others(
            &mut operation,
            &draft.item.operation,
            field,
            picked_on.as_deref(),
        );
        crate::fillet_sets::follow_ends(
            &mut operation,
            &draft.item.operation,
            picked_on.as_deref(),
        );
        self.follow_clicked_faces(&draft, &mut operation, &faces, picked_on.as_deref());
        if self.picks_again && field.picks_bodies() {
            // The first click on a held piece whose mark is old marks it anew instead of taking it out.
            let (was, now) = (field.bodies(&before), field.bodies(&operation));
            let confirmed: Vec<BodyId> = was
                .iter()
                .filter(|id| !now.contains(id))
                .filter_map(|id| Some(&built.body(id)?.id))
                .filter(|id| {
                    // A piece whose cut is gone is whole and has none any more.
                    let mark = built.piece_mark(id);
                    mark.as_ref() != marks.iter().find(|mark| mark.body == **id)
                })
                .cloned()
                .collect();
            if !confirmed.is_empty() && was.len() == now.len() + confirmed.len() {
                operation = before;
                for id in confirmed {
                    let faces = built.body_faces(&id);
                    let picks = faces.iter().map(|face| to_pick(face, SubshapeKind::Face));
                    read.view.selected.extend(picks);
                    found.push(id);
                }
            }
        }
        if field == PickField::Faces {
            start_direction(
                &built,
                self.dialog.chosen_axis.as_ref(),
                faces_of(&draft.item.operation),
                &mut operation,
            );
        }
        if field == PickField::Axis {
            self.dialog.chosen_axis = axis_of(&operation).cloned();
        }
        field.unshow_replaced(&operation, &mut read, &lost);
        if not_round {
            cx.request(workspace::Request::Notice(
                "A Tangent datum touches a cylinder. Pick a round face, like the wall of a hole."
                    .into(),
            ));
        }
        if let Some(notice) = refused {
            cx.request(workspace::Request::Notice(notice.into()));
        }
        Self::settle_draft(&cx.read(), &mut operation, &built);
        self.read_picks = Some(pick_snapshot(&read));
        if read != *state {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| *s = read);
        }
        // A face takes one hole, so its click ends picking like a field taking one pick.
        let face_hole = field == PickField::Centers
            && matches!(&operation, ModelingOperation::Hole(h) if h.points.is_none());
        // A pick of what the field holds ends picking too, like Plane and Axis, a refused one doesn't.
        let ends = (field.takes_one() || face_hole || field == PickField::Points)
            && refused.is_none()
            && !field.waits(&operation);
        // The Target's pick moves picking on to Tools while they are empty, the Face's to the Edges it brings, From's on to To.
        let next = match (field, &operation) {
            _ if !ends => None,
            (_, ModelingOperation::Move(m)) => crate::align::next_field(field, m, &built),
            (PickField::Target, _) if PickField::Tools.summary(&operation).is_none() => {
                Some(PickField::Tools)
            }
            (PickField::Face, _) => Some(PickField::Edges),
            (_, ModelingOperation::Hole(hole)) if face_hole => edges_next(hole),
            _ => None,
        };
        self.place_new_picks(&cx.read(), &mut operation, Some(&draft.item.operation));
        let bodies = field.bodies(&operation);
        // A click in a field taking one body confirms the body it holds.
        found.extend(
            bodies
                .iter()
                .filter(|id| field.takes_one() || !held.contains(id))
                .cloned(),
        );
        if Self::tool(&cx.read())
            .marked_edits(&operation, &built, &found)
            .is_empty()
        {
            if let (Some(next), PickField::Face) = (next, field) {
                self.activate_field(cx, next);
            } else if ends {
                self.deactivate_field(cx);
            }
            return;
        }
        // Fillet and chamfer keep the size their dialog shows, like Fusion. The steps of a sheet
        // size the numbers nobody typed yet.
        let first_pick = ((field.summary(&draft.item.operation).is_none()
            || match &draft.item.operation {
                ModelingOperation::Flange(f) => Self::flange_thickness(&cx.read(), f).is_none(),
                ModelingOperation::ConvertToSheet(c) => {
                    field == PickField::Face
                        && c.face
                            .as_ref()
                            .is_none_or(|face| built.hollow_sheet(face).is_none())
                }
                _ => false,
            })
            && matches!(draft.origin, DraftOrigin::New(_))
            && (self.numbers_edited.is_empty()
                || matches!(
                    operation,
                    ModelingOperation::ContourFlange(_)
                        | ModelingOperation::Flange(_)
                        | ModelingOperation::ConvertToSheet(_)
                        | ModelingOperation::Thread(_)
                ))
            && !matches!(
                operation,
                ModelingOperation::Fillet(_) | ModelingOperation::Chamfer(_)
            ))
            || self.wraps_coil(&cx.read());
        if first_pick {
            if let ModelingOperation::Thread(thread) = &mut operation {
                fit_thread(
                    &built,
                    thread,
                    self.thread_by_hand(&cx.read()),
                    cx.shared.last_sizes.of(Self::rounding(&cx.read())),
                );
            } else {
                self.fit_directions(&cx.read(), &built, &mut operation);
                for number in &self.numbers_edited {
                    if let Some(typed) = number.get(&draft.item.operation) {
                        number.set(&mut operation, typed);
                    }
                }
            }
        }
        Self::settle_curve(&cx.read(), Some(&draft.item.operation), &mut operation);
        self.settle_sheet(cx, Some(&draft.item.operation), &mut operation);
        if let (PickField::Edges, ModelingOperation::ConvertToSheet(c)) = (field, &operation) {
            self.read_picks =
                cx.viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.view.selected.clear();
                        show_edges(s, &c.bends);
                        pick_snapshot(s)
                    });
        }
        let parted = self.pick_direction(&cx.read(), field, &mut operation);
        let edits = Self::tool(&cx.read()).picked_edits(&operation, &built, &found);
        self.write_draft_edits(cx, None, edits);
        if first_pick || parted {
            self.load_numbers();
        }
        if let Some(next) = next {
            self.activate_field(cx, next);
        } else if ends {
            self.deactivate_field(cx);
        }
    }

    /// How thick the sheet is at the first edge of `flange` that lies at the rim of one.
    fn flange_thickness(cx: &ViewCx<'_>, flange: &Flange) -> Option<f64> {
        let built = Self::model_in_view(cx);
        let mut edges = flange.edges.iter();
        edges.find_map(|edge| built.sheet_thickness(edge))
    }

    /// Scales a new draft's default size to what was picked first on `model`.
    #[expect(clippy::too_many_lines, reason = "one arm per operation")]
    pub(crate) fn size_to_first_pick(
        cx: &ViewCx<'_>,
        model: &BuiltModel,
        operation: &mut ModelingOperation,
    ) {
        let rounding = Self::rounding(cx);
        let last = cx.shared.last_sizes.of(rounding);
        match operation {
            ModelingOperation::Coil(coil) if coil.section == CoilSection::Sketch => {
                if let Some(length) = model.coil_profile_length(coil, &**cx.view) {
                    coil.set_pitch(length * 2.0);
                }
            }
            ModelingOperation::Coil(coil) => {
                let axis = coil.axis.as_ref();
                if let Some(diameter) = axis.and_then(|a| Self::round_diameter(cx, &a.reference)) {
                    coil.wrap(diameter);
                }
            }
            ModelingOperation::Thread(thread) => {
                fit_thread(model, thread, ByHand::default(), last);
            }
            ModelingOperation::Rib(rib) => {
                if let Some(chain) = model.open_chain(&rib.curve) {
                    rib.thickness = rounding.nice(chain.length() / 10.0);
                }
            }
            ModelingOperation::ContourFlange(flange) => {
                if let Some(chain) = Self::model_in_view(cx).open_chain(&flange.curve) {
                    contour_flange::size_to_curve(flange, &chain, Self::last_sheet(cx), rounding);
                }
            }
            ModelingOperation::Flange(f) => {
                if let Some(thickness) = Self::flange_thickness(cx, f) {
                    flange::size_to_sheet(f, thickness, Self::last_sheet(cx), rounding);
                }
            }
            ModelingOperation::ConvertToSheet(convert) => {
                let built = Self::model_in_view(cx);
                let sheet = convert
                    .face
                    .as_ref()
                    .and_then(|face| built.hollow_sheet(face));
                if let Some(sheet) = sheet {
                    size_to_walls(convert, sheet.thickness(), Self::last_sheet(cx), rounding);
                }
            }
            ModelingOperation::Extrude(e) => {
                let sketch = Self::step(cx, e.sketch_id).and_then(|s| match s.operation {
                    ModelingOperation::Sketch(sketch) => Some(sketch),
                    _ => None,
                });
                extrude::size_to_profiles(e, sketch.as_ref(), &**cx.view, rounding);
            }
            ModelingOperation::OffsetFace(o) => {
                o.offset = within_bends(model, &o.faces, o.offset);
            }
            ModelingOperation::Thicken(t) if last.thicken.is_none() => {
                t.thickness = within_bends(model, &t.faces, t.thickness);
            }
            ModelingOperation::Fillet(f) => {
                if let FilletTarget::Edges(edges) = &f.target {
                    f.radius = start_radius(last.fillet, edges, model.fillet_room(edges), rounding);
                }
            }
            ModelingOperation::Chamfer(c) => {
                let ChamferTarget::Edges(edges) = &c.target;
                c.distance = start_radius(last.chamfer, edges, model.chamfer_room(edges), rounding);
            }
            ModelingOperation::Pattern(Pattern::Linear {
                source: PatternSource::Bodies { bodies, .. },
                direction,
                spacing,
                ..
            }) => {
                if let Some(apart) = Self::spacing_of_bodies(cx, bodies, direction) {
                    *spacing = apart;
                }
            }
            ModelingOperation::Pattern(Pattern::Linear {
                source: PatternSource::Features(source_steps),
                direction,
                count,
                spacing,
                ..
            }) => {
                let built = Self::model_in_view(cx);
                let body = built.body_of_steps(source_steps).unwrap_or(&built.shape);
                if let (Some(body), Some(feature)) =
                    (body.exact_box(), built.steps_bounds(source_steps))
                {
                    let normal = source_steps
                        .first()
                        .and_then(|step| Self::placement_normal(cx, &built, *step));
                    let (fitted, fitted_spacing) =
                        modeling_module::operation::pattern::fitted_linear(
                            body, feature, normal, *count, rounding,
                        );
                    // An origin axis follows the fit, an axis picked on the model stays.
                    if matches!(direction.reference, AxisRef::World(_)) {
                        *direction = fitted;
                    }
                    *spacing = fitted_spacing;
                }
            }
            _ => {}
        }
    }

    /// Grows a rib that took another curve than `before` held to the side the body lies nearer on.
    fn grow_to_body(cx: &ViewCx<'_>, before: Option<&ModelingOperation>, rib: &mut Rib) {
        if matches!(before, Some(ModelingOperation::Rib(b)) if b.curve == rib.curve) {
            return;
        }
        if let Some(right) = Self::model_in_view(cx).rib_grows_right(&rib.curve) {
            rib.flipped = right;
        }
    }

    /// Settles the side of a rib or contour flange that took another curve than `before` held.
    pub(crate) fn settle_curve(
        cx: &ViewCx<'_>,
        before: Option<&ModelingOperation>,
        operation: &mut ModelingOperation,
    ) {
        if let ModelingOperation::Rib(rib) = operation {
            Self::grow_to_body(cx, before, rib);
            return;
        }
        let ModelingOperation::ContourFlange(flange) = operation else {
            return;
        };
        let before = match before {
            Some(ModelingOperation::ContourFlange(before)) => before.clone(),
            _ => ContourFlange::default(),
        };
        if before.curve == flange.curve {
            return;
        }
        if let Some(chain) = Self::model_in_view(cx).open_chain(&flange.curve) {
            contour_flange::take_curve(flange, &before, &chain);
        }
    }

    /// Settles the edges a Convert to sheet bends: a face other than `before` held brings its own, and an edge
    /// picked by hand takes the place of the one its walls hung on.
    pub(crate) fn settle_sheet(
        &self,
        cx: &mut Cx<'_>,
        before: Option<&ModelingOperation>,
        operation: &mut ModelingOperation,
    ) {
        let ModelingOperation::ConvertToSheet(convert) = operation else {
            return;
        };
        let (held, bends) = match before {
            Some(ModelingOperation::ConvertToSheet(before)) => {
                (before.face.as_ref(), before.bends.as_slice())
            }
            _ => (None, [].as_slice()),
        };
        let Some(face) = &convert.face else {
            return;
        };
        let model = {
            let read = cx.read();
            // The preview made a sheet of the walls already.
            if Self::draft(&read).is_some_and(|d| d.preview) {
                let placed = Self::placed(&read);
                self.cache
                    .before_draft_placed_ready(read.view, read.data, placed)
            } else {
                Some(Self::model_in_view(&read))
            }
        };
        let Some(sheet) = model.as_ref().and_then(|model| model.hollow_sheet(face)) else {
            return;
        };
        // Edges picked before any face are the ones to bend.
        let picked_first = held.is_none() && !convert.bends.is_empty();
        if held.map(|held| &held.name) != Some(&face.name) && !picked_first {
            convert.bends = sheet.proposed(convert);
            return;
        }
        let bends = if picked_first { [].as_slice() } else { bends };
        let (settled, missed) = sheet.settled(bends, &convert.bends);
        // A face clicked for its edges brings those at the rim too, which nobody meant.
        let is_unchanged = settled == bends;
        convert.bends = settled;
        if missed && is_unchanged {
            cx.request(workspace::Request::Notice(
                "Pick an edge where two walls meet.".into(),
            ));
        }
    }

    /// Normal of the plane `step` was placed on, for steps placed on one.
    pub(crate) fn placement_normal(
        cx: &ViewCx<'_>,
        built: &BuiltModel,
        step: Uuid,
    ) -> Option<[f64; 3]> {
        let frame_of = |frames: &[(Uuid, ResolvedFrame)], id: Uuid| {
            frames
                .iter()
                .find(|(f, _)| *f == id)
                .map(|(_, f)| f.normal.into())
        };
        match Self::step(cx, step)?.operation {
            ModelingOperation::Extrude(e) => frame_of(&built.sketch_frames, e.sketch_id),
            ModelingOperation::Hole(Hole {
                points: Some(points),
                ..
            }) => frame_of(&built.sketch_frames, points.sketch),
            ModelingOperation::Hole(h) if h.on_cylinder().is_some() => built
                .cylinder_seat(h.on_cylinder()?)
                .ok()
                .map(|seat| seat.out.into()),
            ModelingOperation::Hole(h) => match h.plane.base() {
                SketchPlane::World(plane) => Some(ResolvedFrame::world(*plane).normal.into()),
                SketchPlane::Datum(id) => frame_of(&built.datum_frames, *id),
                SketchPlane::Face {
                    reference,
                    frame_hint,
                } => built
                    .face_frame(reference, frame_hint)
                    .map(|f| f.normal.into()),
                SketchPlane::Offset { .. } => None,
            },
            _ => None,
        }
    }
}

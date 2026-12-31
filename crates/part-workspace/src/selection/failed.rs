//! Which pick field a failed step points at.

use super::PickField;
use modeling_module::operation::ModelingOperation;
use modeling_module::step_error::WalkError;

impl PickField {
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
}

use crate::body::BodyId;
use crate::expression::{ExpressionError, LengthUnit, Units};
use crate::number::Unit;
use crate::number_text::with_unit;
use crate::operation::coil::MAX_TURNS;
use crate::operation::gear::Gear;
use crate::operation::import::{Damage, TRIANGLES};
use crate::operation::open_chain::ChainError;
use crate::operation::pattern::MAX_COUNT;
use crate::operation::sketch::ComputeRegionsError;
use crate::persistent_data::ModelingTransaction;
use crate::profile::RegionRef;
use crate::topo::name::CapSide;
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

texts::area!(words, "import");

/// A step that could not be applied. The walk skips it and continues.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepError {
    pub step: Uuid,
    pub error: WalkError,
    /// Name of a suppressed step the failed step reads, which the message names instead.
    pub suppressed: Option<String>,
}

impl std::fmt::Display for StepError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.suppressed {
            Some(name) => write!(f, "{name} is suppressed."),
            None => self.error.fmt(f),
        }
    }
}

impl StepError {
    /// The message with its sizes in the length unit of `units`, where [`ToString`] writes
    /// millimeters.
    #[must_use]
    pub fn text(&self, units: Units) -> String {
        match &self.suppressed {
            Some(_) => self.to_string(),
            None => self.error.text(units.length),
        }
    }
}

/// What a step did that needs nothing done, which its dialog shows as an info line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepNote {
    pub step: Uuid,
    /// With its sizes in millimeters.
    pub message: String,
    /// What the message says, when it names sizes.
    pub sizes: Option<FarWall>,
}

impl StepNote {
    pub(crate) fn new(step: Uuid, message: impl Into<String>) -> Self {
        Self {
            step,
            message: message.into(),
            sizes: None,
        }
    }

    pub(crate) fn sized(step: Uuid, wall: FarWall) -> Self {
        Self {
            step,
            message: wall.text(Units::default()),
            sizes: Some(wall),
        }
    }

    /// The message with its sizes in `units`.
    #[must_use]
    pub fn text(&self, units: Units) -> String {
        (self.sizes.as_ref()).map_or_else(|| self.message.clone(), |wall| wall.text(units))
    }
}

/// A wall much wider or narrower than the thread cut into it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FarWall {
    /// Whether it is a rod, not a hole.
    pub boss: bool,
    pub across: Length,
    /// How much its width changes.
    pub off: Length,
    /// The size of the thread, as `M10`.
    pub size: String,
}

impl FarWall {
    fn text(&self, units: Units) -> String {
        let [across, off] =
            [self.across, self.off].map(|size| with_unit(units, Unit::Millimeter, size.to_mm()));
        let size = &self.size;
        if self.boss {
            format!("This face is {across} wide, so {off} is turned off for {size}.")
        } else {
            format!("This hole is {across} wide, so it is widened by {off} for {size}.")
        }
    }
}

/// A step that applied but likely not as meant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepWarning {
    pub step: Uuid,
    /// May repeat a name of the project. `part_edit::Names` in `design-tools` marks those for an
    /// assistant and finds every text the Part saves, but one from anywhere else, such as a file
    /// it imports, only when it is added there.
    pub message: String,
    /// Keeps what the walk did so it no longer warns, empty when that is not possible.
    pub accept: Vec<ModelingTransaction>,
    /// A failure naming the input that picking again repairs.
    pub pick_again: Option<WalkError>,
    /// Whether only its Part tells of it: the shape is what the step asks for all the same, or
    /// [`LeftOut`] says what it lacks. Others reach the exports, drawings and Assemblies of the part.
    pub only_here: bool,
}

/// What an Import step could not bring in as its file means it, parts by their names, which are
/// empty for one without. One of a single part knows only the bodies that part lacks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    /// The name of the file.
    pub file: String,
    /// Bodies without a shape.
    pub damaged: Vec<Damage>,
    /// Lie at the origin of their assembly.
    pub misplaced: Vec<String>,
    /// Files it refers to that hold parts of it.
    pub other_files: Vec<String>,
}

impl LeftOut {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.damaged.is_empty() && self.misplaced.is_empty() && self.other_files.is_empty()
    }
}

/// An entry of a list a step picks into that the step found nothing for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LostPick {
    pub step: Uuid,
    pub pick: ListPick,
    /// Whether it lies on a suppressed step, so unsuppressing that brings it back.
    pub suppressed: bool,
}

/// An entry of a list a step picks into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ListPick {
    Subshape(Box<TopoRef>),
    Region(Box<RegionRef>),
    Body(BodyId),
    /// A feature of a Pattern or the sketch of a Loft section.
    Step(Uuid),
    /// A curve of a path or a point of a Hole's sketch.
    SketchItem(Uuid),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum WalkError {
    #[error(transparent)]
    Input(#[from] InputError),
    #[error(transparent)]
    Sketch(#[from] SketchError),
    /// A datum plane's base plane.
    #[error(transparent)]
    Plane(#[from] PlaneError),
    #[error(transparent)]
    Profile(#[from] ProfileError),
    #[error(transparent)]
    Fillet(#[from] FilletError),
    /// A fillet of several sets failing at one of them, by its place among them.
    #[error("{}", in_set(*.set, &.error.to_string()))]
    FilletSet { set: usize, error: FilletError },
    #[error(transparent)]
    Chamfer(#[from] ChamferError),
    #[error(transparent)]
    Shell(#[from] ShellError),
    #[error(transparent)]
    Lid(#[from] LidError),
    #[error(transparent)]
    Hole(#[from] HoleError),
    #[error(transparent)]
    Pattern(#[from] PatternError),
    #[error(transparent)]
    Datum(#[from] DatumError),
    #[error(transparent)]
    Move(#[from] MoveError),
    #[error(transparent)]
    Import(#[from] ImportError),
    #[error(transparent)]
    Combine(#[from] CombineError),
    #[error(transparent)]
    Coil(#[from] CoilError),
    #[error(transparent)]
    Split(#[from] SplitError),
    #[error(transparent)]
    Scale(#[from] ScaleError),
    #[error(transparent)]
    Gear(#[from] GearError),
    #[error(transparent)]
    DeleteFace(#[from] DeleteFaceError),
    #[error(transparent)]
    OffsetFace(#[from] OffsetFaceError),
    #[error(transparent)]
    MoveFace(#[from] MoveFaceError),
    #[error(transparent)]
    Thicken(#[from] ThickenError),
    #[error(transparent)]
    Thread(#[from] ThreadError),
    #[error(transparent)]
    Halted(#[from] crate::inputs::Halt),
    #[error(transparent)]
    Rib(#[from] RibError),
    #[error(transparent)]
    ContourFlange(#[from] ContourFlangeError),
    #[error(transparent)]
    Flange(#[from] FlangeError),
    #[error(transparent)]
    ConvertToSheet(#[from] ConvertError),
    /// A sketch the step builds from failed, so it gave nothing to build from.
    #[error("{input} failed, so {step} can't build.")]
    InputFailed {
        input: String,
        step: String,
        /// The error the step would show if the sketch were missing, naming the field it fills.
        missing: ProfileError,
    },
    /// Every feature a pattern copies failed or changed nothing, so it has nothing to copy.
    #[error("{feature} failed, so {step} can't build.")]
    FeatureFailed { feature: String, step: String },
    /// The features a pattern copies changed nothing, `feature` the first of them that cuts.
    #[error("{feature} removes nothing, so {step} has nothing to copy. Edit {feature} so that it reaches the body.")]
    FeatureCutsNothing { feature: String, step: String },
    #[error(transparent)]
    Draft(#[from] DraftFacesError),
}

impl AxisError {
    /// Whether what the axis was picked on is gone.
    #[must_use]
    pub const fn lost_reference(self) -> bool {
        matches!(
            self,
            Self::MissingDatum
                | Self::MissingDatumAxis
                | Self::MissingSketch
                | Self::MissingLine
                | Self::MissingEdge
                | Self::MissingFace
        )
    }
}

impl PointError {
    const fn lost_reference(self) -> bool {
        matches!(
            self,
            Self::MissingVertex
                | Self::MissingSketch
                | Self::MissingPoint
                | Self::MissingCircle
                | Self::MissingDatum
        )
    }
}

impl ExtentError {
    const fn lost_reference(self) -> bool {
        matches!(self, Self::MissingEndFace | Self::MissingEndDatum)
    }
}

impl ProfileError {
    const fn lost_reference(self) -> bool {
        match self {
            Self::MissingSketch(_)
            | Self::MissingRegion(_)
            | Self::MissingText(_)
            | Self::MissingFace
            | Self::MissingPathSketch
            | Self::MissingPath
            | Self::MissingPathEdges { .. }
            | Self::MissingGuide
            | Self::MissingLoftPoint
            | Self::MissingCenterline
            | Self::MissingRibCurve
            | Self::MissingFlangeCurve => true,
            Self::Extent(extent) => extent.lost_reference(),
            Self::Axis(axis) => axis.lost_reference(),
            Self::Point(point) => point.lost_reference(),
            Self::NothingPicked(_)
            | Self::NoRegions(_)
            | Self::ZeroAngle
            | Self::AxisAcrossPlane
            | Self::CrossesAxis
            | Self::NoVolume(_)
            | Self::Path(_)
            | Self::PathWire
            | Self::GuideWire
            | Self::GuideFailed
            | Self::TaperVanishes
            | Self::ClosedPath
            | Self::TurningPath
            | Self::ZeroPart
            | Self::ZeroShare
            | Self::PartMissesProfile
            | Self::ZeroDiameter
            | Self::ZeroWall
            | Self::WallFillsTube
            | Self::CornerTooTight
            | Self::CornerNearPath
            | Self::ParallelInPlane
            | Self::CornerOptions
            | Self::SweepFlat
            | Self::SweepPathCorner
            | Self::SweepSelfIntersects
            | Self::LoftSection
            | Self::LoftSections
            | Self::LoftPointBetween
            | Self::LoftPointsOnly
            | Self::LoftClosedPoint
            | Self::LoftClosedCenterlineOpen
            | Self::LoftClosedBroken
            | Self::LoftClosedUnchecked
            | Self::LoftNoFace(_)
            | Self::LoftFlatFace(_)
            | Self::LoftTangentPoint(_)
            | Self::LoftFolds(_)
            | Self::LoftFoldsAlways
            | Self::LoftTangentBroken
            | Self::LoftTangentUnchecked
            | Self::CenterlineWire
            | Self::LoftPointRegions
            | Self::LoftPastPoint
            | Self::LoftCenterline
            | Self::LoftClosedCenterline
            | Self::Kernel(_)
            | Self::Boolean(_)
            | Self::LineContact
            | Self::NoBody(_)
            | Self::RemovesBody
            | Self::TaperTooFar { .. }
            | Self::Taper
            | Self::TaperCurved => false,
        }
    }
}

impl WalkError {
    /// The message with its sizes in `unit`.
    fn text(&self, unit: LengthUnit) -> String {
        match self {
            Self::Fillet(error) => error.text(unit),
            Self::FilletSet { set, error } => in_set(*set, &error.text(unit)),
            Self::Chamfer(error) => error.text(unit),
            Self::Combine(error) => error.text(unit),
            Self::Thicken(error) => error.text(unit),
            Self::ContourFlange(error) => error.text(unit),
            Self::Flange(error) => error.text(unit),
            Self::ConvertToSheet(error) => error.text(unit),
            // None of these holds a [`Length`].
            Self::Input(_)
            | Self::Sketch(_)
            | Self::Plane(_)
            | Self::Profile(_)
            | Self::Shell(_)
            | Self::Lid(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Move(_)
            | Self::Import(_)
            | Self::Coil(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Gear(_)
            | Self::DeleteFace(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Thread(_)
            | Self::Halted(_)
            | Self::Rib(_)
            | Self::InputFailed { .. }
            | Self::FeatureFailed { .. }
            | Self::FeatureCutsNothing { .. }
            | Self::Draft(_) => self.to_string(),
        }
    }

    /// Whether the step fails because something it was picked on is gone from the model.
    #[must_use]
    pub const fn lost_reference(&self) -> bool {
        match self {
            Self::Sketch(error) => matches!(
                error,
                SketchError::MissingProjection { .. } | SketchError::Plane(_)
            ),
            Self::Plane(_) => true,
            Self::Profile(profile) => profile.lost_reference(),
            Self::Fillet(error) | Self::FilletSet { error, .. } => {
                matches!(error, FilletError::MissingTarget)
            }
            Self::Chamfer(error) => matches!(error, ChamferError::MissingTarget),
            Self::Shell(error) => matches!(error, ShellError::MissingFace),
            Self::Lid(error) => matches!(error, LidError::MissingRim),
            Self::Hole(HoleError::Extent(extent)) => extent.lost_reference(),
            Self::Hole(error) => matches!(
                error,
                HoleError::Plane(_)
                    | HoleError::MissingSketch
                    | HoleError::MissingPoint
                    | HoleError::MissingEdge
                    | HoleError::MissingEndFace
                    | HoleError::MissingEndDatum
                    | HoleError::MissingRound
                    | HoleError::MissingAlong
                    | HoleError::MissingCylinder
            ),
            Self::Pattern(PatternError::Axis(axis))
            | Self::Datum(
                DatumError::Axis(axis) | DatumError::Line(axis) | DatumError::SecondLine(axis),
            )
            | Self::Coil(CoilError::Axis(axis))
            | Self::MoveFace(MoveFaceError::Axis(axis)) => axis.lost_reference(),
            Self::Pattern(error) => matches!(
                error,
                PatternError::Plane(_)
                    | PatternError::MissingSource
                    | PatternError::DeletedSource
                    | PatternError::MissingBody
            ),
            Self::Datum(DatumError::Point(point)) => point.lost_reference(),
            Self::Datum(error) => matches!(
                error,
                DatumError::SecondPlane(_) | DatumError::MissingCylinder
            ),
            Self::Move(error) => matches!(
                error,
                MoveError::MissingBody
                    | MoveError::MissingFrom
                    | MoveError::MissingTo
                    | MoveError::MissingToPlane
            ),
            Self::Combine(error) => matches!(
                error,
                CombineError::MissingTarget | CombineError::MissingTool
            ),
            Self::Split(error) => {
                matches!(error, SplitError::MissingBody | SplitError::Tool(_))
            }
            Self::Scale(error) => {
                matches!(error, ScaleError::MissingBody | ScaleError::MissingVertex)
            }
            Self::Gear(error) => matches!(
                error,
                GearError::MissingFace | GearError::MissingEdge | GearError::MissingPoint
            ),
            Self::DeleteFace(error) => matches!(error, DeleteFaceError::MissingFace),
            Self::OffsetFace(error) => matches!(error, OffsetFaceError::MissingFace),
            Self::MoveFace(error) => matches!(error, MoveFaceError::MissingFace),
            Self::Thicken(error) => matches!(error, ThickenError::MissingFace),
            Self::Thread(error) => matches!(error, ThreadError::MissingFace),
            Self::ContourFlange(error) => matches!(error, ContourFlangeError::MissingEdge),
            Self::Flange(error) => matches!(error, FlangeError::MissingEdge),
            Self::ConvertToSheet(error) => {
                matches!(error, ConvertError::MissingFace | ConvertError::MissingEdge)
            }
            Self::Draft(error) => {
                matches!(
                    error,
                    DraftFacesError::MissingFace | DraftFacesError::Neutral(_)
                )
            }
            // A step added here says above which of its errors name a pick that is gone.
            Self::Coil(_)
            | Self::Rib(_)
            | Self::Import(_)
            | Self::Input(_)
            | Self::Halted(_)
            | Self::InputFailed { .. }
            | Self::FeatureFailed { .. }
            | Self::FeatureCutsNothing { .. } => false,
        }
    }

    /// Whether a sketch fails because its constraints do not solve.
    #[must_use]
    pub const fn is_unsolved(&self) -> bool {
        matches!(
            self,
            Self::Sketch(
                SketchError::ProjectionsUnsolved
                    | SketchError::Unsolved
                    | SketchError::MergeContradicts
                    | SketchError::MergeUnsolved
            )
        )
    }

    /// The place among the step's picked edges of the edge the error names.
    #[must_use]
    pub const fn named_edge(&self) -> Option<usize> {
        match self {
            Self::Fillet(error) | Self::FilletSet { error, .. } => error.named_edge(),
            Self::Chamfer(error) => error.named_edge(),
            Self::Flange(FlangeError::Edge { edge, .. } | FlangeError::Meet { edge, .. })
            | Self::ConvertToSheet(ConvertError::Edge { edge, .. }) => edge.0,
            Self::Input(_)
            | Self::Sketch(_)
            | Self::Plane(_)
            | Self::Profile(_)
            | Self::Shell(_)
            | Self::Lid(_)
            | Self::Hole(_)
            | Self::Pattern(_)
            | Self::Datum(_)
            | Self::Move(_)
            | Self::Import(_)
            | Self::Combine(_)
            | Self::Coil(_)
            | Self::Split(_)
            | Self::Scale(_)
            | Self::Gear(_)
            | Self::DeleteFace(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Thicken(_)
            | Self::Thread(_)
            | Self::Halted(_)
            | Self::Rib(_)
            | Self::ContourFlange(_)
            | Self::Flange(_)
            | Self::ConvertToSheet(_)
            | Self::InputFailed { .. }
            | Self::FeatureFailed { .. }
            | Self::FeatureCutsNothing { .. }
            | Self::Draft(_) => None,
        }
    }

    /// The place among a fillet's sets of the one the error names.
    #[must_use]
    pub const fn fillet_set(&self) -> Option<usize> {
        if let Self::FilletSet { set, .. } = self {
            Some(*set)
        } else {
            None
        }
    }
}

/// The text of an error of the fillet's set at `set`.
fn in_set(set: usize, error: &str) -> String {
    format!("In set {}, {}", set + 1, lowercased(error))
}

/// `sentence` to go on after a comma.
pub(crate) fn lowercased(sentence: &str) -> String {
    let mut letters = sentence.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(letters).collect()
    })
}

/// Why a typed input does not evaluate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum InputError {
    #[error("{label}: {error}")]
    Expression {
        #[serde(deserialize_with = "crate::transfer::label")]
        label: crate::transfer::Label,
        error: ExpressionError,
    },
    #[error("{label}: {hint}")]
    OutOfRange {
        #[serde(deserialize_with = "crate::transfer::label")]
        label: crate::transfer::Label,
        #[serde(deserialize_with = "crate::transfer::label")]
        hint: crate::transfer::Label,
    },
}

/// Why a sketch plane does not resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum PlaneError {
    #[error("The datum plane this step uses is no longer in the model. Pick another plane.")]
    MissingDatum,
    #[error("The face this step uses is no longer in the model. Pick another plane or face.")]
    MissingFace,
}

/// Why a rotation or direction axis does not resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum AxisError {
    #[error("The datum plane of the axis is no longer in the model. Pick another axis.")]
    MissingDatum,
    #[error("The datum axis is no longer in the model. Pick another axis.")]
    MissingDatumAxis,
    #[error("The sketch holding the axis line is gone, pick another axis.")]
    MissingSketch,
    #[error("The axis line is no longer in its sketch. Pick another axis.")]
    MissingLine,
    #[error("The axis line has no length. Pick another axis.")]
    DegenerateLine,
    #[error("The axis edge is no longer in the model. Pick another axis.")]
    MissingEdge,
    #[error("The axis edge is not straight or circular. Pick another axis.")]
    CurvedEdge,
    #[error("The axis face is no longer in the model. Pick another axis.")]
    MissingFace,
    #[error("The axis face is not flat, cylindrical or conical. Pick another axis.")]
    NoFaceAxis,
}

/// Why a point does not resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum PointError {
    #[error("A picked corner is no longer in the model. Pick another point.")]
    MissingVertex,
    #[error("The sketch holding a picked point is gone. Pick another point.")]
    MissingSketch,
    #[error("A picked point is no longer in its sketch. Pick another point.")]
    MissingPoint,
    #[error("A picked circle is no longer in the model. Pick another point.")]
    MissingCircle,
    #[error("A picked edge is not circular, so it has no center. Pick another point.")]
    NotCircular,
    #[error("A picked datum point is no longer in the model. Pick another point.")]
    MissingDatum,
}

/// Why an extent does not resolve to distances.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ExtentError {
    #[error("The depth is 0. Enter another depth.")]
    Zero,
    #[error("All needs a body to cut through. Make a body first, or pick Distance.")]
    NoBodyToPass,
    #[error("The body could not be measured for All. Pick Distance instead.")]
    Unmeasured,
    #[error("The end face is no longer in the model. Pick another face.")]
    MissingEndFace,
    #[error("The end plane is no longer in the model. Pick another face or plane.")]
    MissingEndDatum,
    #[error("The end face lies on the sketch plane. Pick a face away from it.")]
    EndFaceOnSketchPlane,
    #[error("There is no body to extrude up to. Make a body first, or pick Distance.")]
    NoBodyToReach,
    #[error("The extrude doesn't reach the body. Pick Distance instead.")]
    NoHit,
    #[error(
        "Part of the profile misses the body. Move the profile over the body, or pick Distance."
    )]
    MissesBody,
    #[error("Part of the profile misses the end face. Pick a face the whole profile meets, or pick Distance.")]
    MissesEndFace,
    #[error(
        "The profile never meets the end face. Pick a face the profile meets, or pick Distance."
    )]
    NeverMeetsEndFace,
    #[error("The plane of the end face crosses the profile. Pick a face the whole profile lies on one side of, or pick Distance.")]
    EndFaceCrossesProfile,
    #[error("The plane of the end face meets the profile more than 1 km away. Pick a face nearer the profile, or pick Distance.")]
    EndFaceTooFar,
    #[error("The end plane lies on the sketch plane. Pick a plane away from it.")]
    EndPlaneOnSketchPlane,
    #[error(
        "The profile never meets the end plane. Pick a plane the profile meets, or pick Distance."
    )]
    NeverMeetsEndPlane,
    #[error("The end plane crosses the profile. Pick a plane the whole profile lies on one side of, or pick Distance.")]
    EndPlaneCrossesProfile,
    #[error("The end plane meets the profile more than 1 km away. Pick a plane nearer the profile, or pick Distance.")]
    EndPlaneTooFar,
}

/// Why the regions of a sketch could not be built or projected into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum SketchError {
    #[error(transparent)]
    Plane(#[from] PlaneError),
    #[error(transparent)]
    Regions(#[from] ComputeRegionsError),
    #[error("A projected edge or point is no longer in the model. Delete it from the sketch, or project another one.")]
    MissingProjection {
        /// The projected entity whose edge or vertex is gone.
        entity: Uuid,
    },
    #[error(transparent)]
    Projection(#[from] ProjectionError),
    #[error("The constraints no longer solve since the projected edges moved. Edit the sketch and change a constraint.")]
    ProjectionsUnsolved,
    #[error("The constraints don't solve with these dimension values. Change a value or remove a constraint.")]
    Unsolved,
    #[error("Edits that didn't know of each other left this sketch with constraints that contradict each other. Remove a constraint or change a value.")]
    MergeContradicts,
    #[error("Edits that didn't know of each other left this sketch with no positions that fit its constraints. Move its points closer to the shape you want, or change a value.")]
    MergeUnsolved,
    #[error("{}", crate::operation::sketch_solve::TOO_LARGE_TO_SOLVE)]
    TooLarge,
    #[error("The font {font} is not here yet, so {text} can't be drawn. If it doesn't arrive, open the file again in the text's dialog.")]
    MissingFont { font: String, text: String },
    #[error(
        "The font {font} can't be read, so {text} can't be drawn. Open another font in its dialog."
    )]
    UnreadableFont { font: String, text: String },
}

/// Why a model edge can't be projected into a sketch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ProjectionError {
    #[error("This edge has no curve that can be projected onto this plane.")]
    Unsupported,
}

/// A feature that turns sketch profiles into a tool solid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProfileFeature {
    Extrude,
    Revolve,
    Sweep,
    Loft,
    Coil,
    Thicken,
    ContourFlange,
    Gear,
}

impl std::fmt::Display for ProfileFeature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Extrude => "extrude",
            Self::Revolve => "revolve",
            Self::Sweep => "sweep",
            Self::Loft => "loft",
            Self::Coil => "coil",
            Self::Gear => "gear",
            Self::Thicken => "thicken",
            Self::ContourFlange => "contour flange",
        })
    }
}

/// Why picked curves do not form one sweep path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum PathError {
    #[error("The path curves don't join end to end into one path. Pick curves that form one chain without branches.")]
    Gap,
    #[error("The path turns at a corner. Round the corner with an arc, or pick curves that join without one.")]
    Corner,
    /// The ends of the edges lie farther from their shared corner than the kernel sweeps across.
    #[error("The path edges meet too loosely to sweep along, as in some imported files. Pick a single edge, or draw the path in a sketch.")]
    Loose,
    /// The pieces of a split edge don't all lie on the path without a gap between them.
    #[error("An edge of the path was split by an earlier step. Pick the path again.")]
    EdgeSplit,
}

fn missing_path_edges(lost: usize, of: usize) -> String {
    match (lost, of) {
        (1, 1) => "The path edge is no longer in the model. Pick the path again.".into(),
        (1, of) => {
            format!(
                "1 of the {of} path curves is an edge no longer in the model. Pick the path again."
            )
        }
        (lost, of) => format!(
            "{lost} of the {of} path curves are edges no longer in the model. Pick the path again."
        ),
    }
}

fn missing_sketch(feature: ProfileFeature) -> String {
    match feature {
        ProfileFeature::Loft => {
            "A sketch of this loft was deleted. Pick the sections again.".into()
        }
        ProfileFeature::Gear => "The sketch of this gear was deleted. Pick another center.".into(),
        feature => format!("The sketch of this {feature} was deleted. Pick other profiles."),
    }
}

fn no_regions(feature: ProfileFeature) -> String {
    match feature {
        ProfileFeature::Loft => {
            "A sketch of this loft has no closed region. Draw a closed shape in it.".into()
        }
        feature => {
            format!("The sketch has no closed regions to {feature}. Draw a closed shape in it.")
        }
    }
}

pub(crate) const fn nth_section(end: CapSide) -> &'static str {
    match end {
        CapSide::Start => "first",
        CapSide::End => "last",
    }
}

const fn end_field(end: CapSide) -> &'static str {
    match end {
        CapSide::Start => "Start",
        CapSide::End => "End",
    }
}

/// A weight below which the sides of a tangent loft no longer fold back over themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoftFold {
    /// The end to lower, `None` for both.
    pub end: Option<CapSide>,
    /// The weight in hundredths.
    pub hundredths: u16,
}

impl LoftFold {
    /// `weight` rounded down, but not below the least one.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    #[must_use]
    pub const fn hundredths(weight: f64) -> u16 {
        let exact = weight * 100.0;
        let hundredths = (exact + 1e-6) as u16;
        if hundredths == 0 {
            1
        } else {
            hundredths
        }
    }

    #[must_use]
    pub fn weight(self) -> f64 {
        f64::from(self.hundredths) / 100.0
    }

    /// The weights of a loft at its start and end after what the message asks for.
    #[must_use]
    pub fn lowered(self, [start, end]: [Option<f64>; 2]) -> [Option<f64>; 2] {
        let lower = |weight: Option<f64>, side| match self.end {
            Some(end) if end != side => weight,
            _ => weight.map(|weight| weight.min(self.weight())),
        };
        [lower(start, CapSide::Start), lower(end, CapSide::End)]
    }
}

impl std::fmt::Display for LoftFold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let weight = self.weight();
        match self.end {
            Some(end) => write!(
                f,
                "Lower the weight of {} to {weight} or less.",
                end_field(end)
            ),
            None => write!(f, "Lower the weights of Start and End to {weight} or less."),
        }
    }
}

fn nothing_picked(feature: ProfileFeature) -> String {
    match feature {
        ProfileFeature::Extrude => "Pick a sketch region or a face to extrude.".into(),
        feature => format!("Pick a sketch region to {feature}."),
    }
}

/// Why an extrude, revolve, sweep or loft could not be applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ProfileError {
    #[error("{}", missing_sketch(*.0))]
    MissingSketch(ProfileFeature),
    #[error("{}", nothing_picked(*.0))]
    NothingPicked(ProfileFeature),
    #[error("A picked region is no longer in its sketch. Pick the regions again.")]
    MissingRegion(ProfileFeature),
    #[error("A picked text was deleted from its sketch. Undo that, or pick the regions again.")]
    MissingText(ProfileFeature),
    #[error("{}", no_regions(*.0))]
    NoRegions(ProfileFeature),
    #[error("A picked face is no longer in the model. Pick the faces again.")]
    MissingFace,
    #[error(transparent)]
    Extent(#[from] ExtentError),
    #[error("The angle is 0. Enter another angle.")]
    ZeroAngle,
    #[error(transparent)]
    Axis(#[from] AxisError),
    #[error(transparent)]
    Point(#[from] PointError),
    #[error("The axis must run parallel to the plane of the regions. Pick another axis.")]
    AxisAcrossPlane,
    #[error("The profile crosses the axis. Pick an axis beside the profile, or a profile on one side of it.")]
    CrossesAxis,
    #[error("The {0} has no volume. Check its picks and values.")]
    NoVolume(ProfileFeature),
    #[error("The sketch of the path was deleted. Pick another path.")]
    MissingPathSketch,
    #[error("The path curve is no longer in its sketch. Pick the path again.")]
    MissingPath,
    #[error("{}", missing_path_edges(*.lost, *.of))]
    MissingPathEdges {
        lost: usize,
        /// How many curves the path has.
        of: usize,
    },
    #[error(transparent)]
    Path(#[from] PathError),
    #[error("The path curves don't join end to end. Pick curves that form one chain.")]
    PathWire,
    #[error("The sketch or a curve of the guide rail was deleted. Pick the guide rail again.")]
    MissingGuide,
    #[error("The guide rail curves don't join end to end. Pick curves that form one chain.")]
    GuideWire,
    #[error("The sweep could not follow the guide rail. Pick a rail that runs beside the path along its whole length.")]
    GuideFailed,
    #[error(
        "The taper shrinks the profile to nothing before the path ends. Use a smaller taper angle."
    )]
    TaperVanishes,
    #[error("Twist and taper need a path with two ends. Pick an open path, or set both to 0.")]
    ClosedPath,
    #[error("The path closes without lying in one plane, so the profile comes back turned and its ends don't meet. Leave out a curve so the path has two ends.")]
    TurningPath,
    #[error(
        "The sweep needs a distance above 0. Enter a larger one, or sweep along the whole path."
    )]
    ZeroPart,
    #[error(
        "The sweep needs a percentage above 0. Enter a larger one, or sweep along the whole path."
    )]
    ZeroShare,
    #[error("The sweep ends before the path reaches the profile. Sweep a larger part of it, flip it, or draw the profile at the start of the path.")]
    PartMissesProfile,
    #[error("The profile needs a diameter above 0. Enter a larger one.")]
    ZeroDiameter,
    #[error(
        "The tube needs a wall above 0. Enter a thicker wall, or uncheck Hollow for a full rod."
    )]
    ZeroWall,
    #[error("The wall leaves no room inside the tube. Enter a wall below half the diameter, or uncheck Hollow for a full rod.")]
    WallFillsTube,
    #[error("The path turns too tightly at a corner for the profile. Make the profile smaller or the curves beside the corner longer, or round the corner with an arc.")]
    CornerTooTight,
    #[error("Another part of the path runs too close to a corner for the mitre there. Make the profile smaller, or keep the path away from its corners.")]
    CornerNearPath,
    #[error("With Orientation Parallel a curve that runs in the profile's plane sweeps nothing. Choose Perpendicular, or leave that curve out of the path.")]
    ParallelInPlane,
    #[error("Twist, taper and a guide rail need a path without corners. Round its corners, or sweep without them.")]
    CornerOptions,
    #[error("The sweep has no volume. The profile must sit on the start of the path, across it.")]
    SweepFlat,
    #[error(
        "The sweep has no volume. Its path stops at a corner, so uncheck Chain selection and add the curves past it, or pick the curves that start at the profile."
    )]
    SweepPathCorner,
    #[error(
        "The sweep intersects itself. Bend the path less tightly than the profile's size, or keep its turns apart."
    )]
    SweepSelfIntersects,
    #[error("Each section must be one region of its own sketch. Pick one region per sketch.")]
    LoftSection,
    #[error(
        "The loft could not be built through these sections. Try sections that are more alike."
    )]
    LoftSections,
    #[error("The sketch point of a section was deleted. Pick the sections again.")]
    MissingLoftPoint,
    #[error("A point can only be the first or the last section. Move it to an end of the list, or pick the sections again.")]
    LoftPointBetween,
    #[error("A loft needs a region. Pick a region for one of its sections.")]
    LoftPointsOnly,
    #[error("A loft that ends at a point can't close. Take the point out, or clear Closed.")]
    LoftClosedPoint,
    #[error("A closed loft needs a closed centerline. Pick one, leave it out, or clear Closed.")]
    LoftClosedCenterlineOpen,
    #[error("The closed loft comes out broken. Put the sections in their order around the ring, or use sections that are more alike.")]
    LoftClosedBroken,
    #[error("Whether the closed loft crosses itself could not be told. Move a section a little, or use sections that are more alike.")]
    LoftClosedUnchecked,
    #[error("The {} section has an edge without a face beside it. Draw the section along the edges of a face, or set {} to Free.", nth_section(*.0), end_field(*.0))]
    LoftNoFace(CapSide),
    #[error("A face beside the {} section lies flat against it, so the loft can't go on from it. Set {} to Free.", nth_section(*.0), end_field(*.0))]
    LoftFlatFace(CapSide),
    #[error("The {} section is a point, which has no faces beside it. Set {} to Free.", nth_section(*.0), end_field(*.0))]
    LoftTangentPoint(CapSide),
    #[error("The sides fold back over themselves. {0}")]
    LoftFolds(LoftFold),
    #[error("The sides fold back over themselves. Change the weights, or use sections that are more alike.")]
    LoftFoldsAlways,
    #[error("The loft crosses itself. Change its weights, or use sections that are more alike.")]
    LoftTangentBroken,
    #[error("Whether the loft crosses itself could not be told. Change a weight a little, or use sections that are more alike.")]
    LoftTangentUnchecked,
    #[error("The sketch or a curve of the centerline was deleted. Pick the centerline again.")]
    MissingCenterline,
    #[error("The centerline curves don't join end to end. Pick curves that form one chain.")]
    CenterlineWire,
    #[error("A loft to a point follows a centerline only with one region. Leave out the centerline, or use one region.")]
    LoftPointRegions,
    #[error("The centerline goes on past the point. Pick a centerline that ends at the point.")]
    LoftPastPoint,
    #[error("The sections can't be lofted along the centerline. Pick a centerline that runs through the sections.")]
    LoftCenterline,
    #[error("The loft comes out broken around this closed centerline. Use fewer sections, or pick an open centerline.")]
    LoftClosedCenterline,
    #[error(
        "The {0} could not be built from these profiles. Try other profiles, or fewer at once."
    )]
    Kernel(ProfileFeature),
    #[error(
        "The {0} could not be combined with the body. Try a slightly different size or position."
    )]
    Boolean(ProfileFeature),
    #[error("This can't be joined where it touches the body only along a line. Move it into the body or away from it.")]
    LineContact,
    #[error("Subtract needs a body to cut from. Pick Add or New body.")]
    NoBody(ProfileFeature),
    #[error("This cut would remove the whole body. Make it smaller, or delete the body instead.")]
    RemovesBody,
    #[error("The sketch or a curve of the rib was deleted. Pick the curve again.")]
    MissingRibCurve,
    /// The taper that builds, in hundredths of a degree.
    #[error("The sides can't taper this far. Try an angle between 0 and {} deg.", f64::from(*.builds) / 100.0)]
    TaperTooFar { builds: i32 },
    #[error("The sides could not be tapered. Try another taper angle, or a smaller depth.")]
    Taper,
    #[error("A side along a free form curve can't taper. Set the taper angle to 0, or draw the profile with lines and arcs.")]
    TaperCurved,
    #[error("The sketch or a curve of the contour flange was deleted. Pick the curve again.")]
    MissingFlangeCurve,
}

/// A length the user can type, held in whole nanometres.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Length(u64);

impl Length {
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn mm(value: f64) -> Self {
        Self((value.max(0.0) * 1e6).round() as u64)
    }

    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn to_mm(self) -> f64 {
        self.0 as f64 / 1e6
    }

    /// The length in `unit`, rounded to two significant digits.
    fn about(self, unit: LengthUnit) -> String {
        self.rounded(unit, f64::round)
    }

    /// The length in `unit`, rounded up to two significant digits, so the size it names is enough.
    fn enough(self, unit: LengthUnit) -> String {
        // The nudge keeps a value already on two digits from rising a step through float division.
        self.rounded(unit, |scaled| (scaled - 1e-6).ceil())
    }

    /// The length in `unit`, rounded down to two significant digits, so a size that builds in
    /// millimeters still does.
    fn text(self, unit: LengthUnit) -> String {
        // The nudge keeps a value already on two digits from dropping a step through float division.
        self.rounded(unit, |scaled| (scaled + 1e-6).floor())
    }

    fn rounded(self, unit: LengthUnit, round: impl Fn(f64) -> f64) -> String {
        let value = self.to_mm() / unit.millimeters();
        let digits = (1.0 - value.log10().floor()).clamp(0.0, 9.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let digits = digits as usize;
        let scale = (0..digits).fold(1.0, |scale, _| scale * 10.0);
        let value = round(value * scale) / scale;
        let value = format!("{value:.digits$}");
        let value = if value.contains('.') {
            value.trim_end_matches('0').trim_end_matches('.')
        } else {
            &value
        };
        format!("{value} {}", unit.suffix())
    }
}

impl std::fmt::Display for Length {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.about(LengthUnit::Millimeter))
    }
}

/// The texts of a fillet that name a size, and of a chamfer where they are the same.
struct SizeTexts {
    feature: &'static str,
    size: &'static str,
    /// What the feature does to an edge.
    verb: &'static str,
}

const FILLET: SizeTexts = SizeTexts {
    feature: "fillet",
    size: "radius",
    verb: "round",
};

const CHAMFER: SizeTexts = SizeTexts {
    feature: "chamfer",
    size: "distance",
    verb: "cut",
};

impl SizeTexts {
    fn too_large(&self, edge: PickedEdge, builds: Length, unit: LengthUnit) -> String {
        let Self { feature, size, .. } = self;
        let builds = builds.text(unit);
        format!("The {feature} is larger than the face beside {edge} allows. Try a {size} of {builds} or less.")
    }

    fn narrow_face(&self, edge: PickedEdge, width: Length, unit: LengthUnit) -> String {
        let verb = self.verb;
        let width = width.text(unit);
        format!("The face beside {edge} is only {width} wide, too narrow to {verb}. Change the steps that made that face so it goes away, or pick other edges.")
    }

    fn meets(&self, edges: [PickedEdge; 2], builds: Length, unit: LengthUnit) -> String {
        let Self { feature, size, .. } = self;
        let [edge, other] = edges;
        let builds = builds.text(unit);
        format!("The {feature}s on {edge} and {other} meet across the face between them. Try a {size} of {builds} or less.")
    }

    fn smaller(&self, builds: Length, unit: LengthUnit) -> String {
        let Self { feature, size, .. } = self;
        let builds = builds.text(unit);
        format!(
            "The {feature} could not be built with this {size}. Try a {size} of {builds} or less."
        )
    }
}

/// The picked edge a failure names, `None` when the edges were not picked one by one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickedEdge(pub Option<usize>);

impl std::fmt::Display for PickedEdge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Some(index) => write!(f, "Edge {}", index + 1),
            None => f.write_str("a picked edge"),
        }
    }
}

/// The text for the fillets of two sets meeting, `set` the place of the one holding the other edge.
fn meets_set(edges: [PickedEdge; 2], set: usize, builds: Length, unit: LengthUnit) -> String {
    let [edge, other] = edges;
    let set = set + 1;
    let builds = builds.text(unit);
    format!("The fillets on {edge} and {other} of set {set} meet across the face between them. Try a radius of {builds} or less in this set, or a smaller one in set {set}.")
}

/// Where a fillet or chamfer that reaches a corner it can't end at runs into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Corner {
    pub edge: PickedEdge,
    /// The corner lies on the edges running smoothly on from the picked edge, which the feature follows.
    pub on_chain: bool,
    /// The radius the edges meeting it there build with in a set of their own, since a radius that changes covers one chain only.
    pub radius: Option<Length>,
}

impl Corner {
    fn place(&self) -> String {
        if self.on_chain {
            format!("the chain of edges running smoothly on from {}", self.edge)
        } else {
            self.edge.to_string()
        }
    }

    fn describe_touched(&self, feature: &str, size: &str) -> String {
        format!(
            "Another edge of the same face only just touches {}, so the {feature} can't be built there. Change an earlier step to leave a gap or an overlap larger than the {size}.",
            self.place()
        )
    }

    fn describe(&self, feature: &str, unit: LengthUnit) -> String {
        let place = self.place();
        let advice = self.radius.map_or_else(
            || "Pick the edges that meet it there too.".into(),
            |radius| {
                let radius = radius.text(unit);
                format!("Use Add another radius to round the edges that meet it there too. A radius of {radius} builds.")
            },
        );
        format!("The {feature} can't end at the corner where {place} meets other edges. {advice}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum FilletError {
    #[error("The picked edges are no longer in the model. Pick the edges again.")]
    MissingTarget,
    #[error("The edges of a thread can't be rounded. Pick other edges, or put this step before the thread.")]
    OnThread,
    #[error(
        "Every picked edge joins its faces smoothly, so there is no corner to round. Pick a sharp edge instead."
    )]
    SmoothEdge,
    #[error("{}", FILLET.too_large(*edge, *builds, LengthUnit::Millimeter))]
    TooLarge { edge: PickedEdge, builds: Length },
    #[error("{}", FILLET.narrow_face(*edge, *width, LengthUnit::Millimeter))]
    NarrowFace { edge: PickedEdge, width: Length },
    #[error("{}", .0.describe("fillet", LengthUnit::Millimeter))]
    Corner(Corner),
    /// Another edge of a face beside the edge touches it in a point.
    #[error("{}", .0.describe_touched("fillet", "radius"))]
    Touched(Corner),
    #[error("{}", FILLET.meets([*edge, *other], *builds, LengthUnit::Millimeter))]
    Meets {
        edge: PickedEdge,
        other: PickedEdge,
        builds: Length,
    },
    /// The fillet of one set meeting the one of another.
    #[error("{}", meets_set([*edge, *other], *set, *builds, LengthUnit::Millimeter))]
    MeetsSet {
        edge: PickedEdge,
        other: PickedEdge,
        /// The place among the sets of the one holding `other`.
        set: usize,
        builds: Length,
    },
    #[error("{}", FILLET.smaller(*builds, LengthUnit::Millimeter))]
    Smaller { builds: Length },
    /// A changing radius on edges that form no single chain.
    #[error("A radius changes along one edge and the edges that continue it smoothly. Give the other edges a radius of their own.")]
    SeveralChains,
    /// A changing radius on a chain without ends.
    #[error("This edge runs all the way around, so it has no start and end for the radius to change between. Use one radius.")]
    ClosedChain,
    /// Nothing tells anymore which end of a chain has the start radius.
    #[error(
        "It is no longer clear which end of the edge has the start radius. Pick the edge again."
    )]
    UnclearStart,
    #[error("The fillet could not be built on these edges. Try a smaller radius, or fewer edges at once.")]
    Kernel,
    #[error("The fillet could not be built on this edge. Try a smaller radius.")]
    KernelOnEdge,
    #[error(
        "The fillet could not be built with a smaller radius either, and {edge} ends in a corner that is not exact, as the Gap of a Combine can leave one. Leave that edge out, or set that Gap to 0."
    )]
    LooseCorner { edge: PickedEdge },
}

impl FilletError {
    /// The message with its size in `unit`.
    fn text(self, unit: LengthUnit) -> String {
        match self {
            Self::TooLarge { edge, builds } => FILLET.too_large(edge, builds, unit),
            Self::NarrowFace { edge, width } => FILLET.narrow_face(edge, width, unit),
            Self::Meets {
                edge,
                other,
                builds,
            } => FILLET.meets([edge, other], builds, unit),
            Self::MeetsSet {
                edge,
                other,
                set,
                builds,
            } => meets_set([edge, other], set, builds, unit),
            Self::Corner(corner) => corner.describe("fillet", unit),
            Self::Smaller { builds } => FILLET.smaller(builds, unit),
            error => error.to_string(),
        }
    }

    /// The place among the picked edges of its set of the edge the error names.
    const fn named_edge(&self) -> Option<usize> {
        match self {
            Self::TooLarge { edge, .. }
            | Self::Meets { edge, .. }
            | Self::MeetsSet { edge, .. }
            | Self::NarrowFace { edge, .. }
            | Self::LooseCorner { edge }
            | Self::Corner(Corner { edge, .. })
            | Self::Touched(Corner { edge, .. }) => edge.0,
            Self::MissingTarget
            | Self::OnThread
            | Self::SmoothEdge
            | Self::Smaller { .. }
            | Self::SeveralChains
            | Self::ClosedChain
            | Self::UnclearStart
            | Self::Kernel
            | Self::KernelOnEdge => None,
        }
    }
}

/// The distances of a chamfer to lower for it to build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Distances {
    /// The one distance of a chamfer without a second.
    Only,
    First,
    Second,
    Both,
}

impl Distances {
    fn advice(self, builds: Length, unit: LengthUnit) -> String {
        let builds = builds.text(unit);
        match self {
            Self::Only => format!("Try a distance of {builds} or less."),
            Self::First => format!("Try {builds} or less for Distance."),
            Self::Second => format!("Try {builds} or less for Distance 2."),
            Self::Both => format!("Try {builds} or less for both distances."),
        }
    }

    fn too_large(self, edge: PickedEdge, builds: Length, unit: LengthUnit) -> String {
        let advice = self.advice(builds, unit);
        format!("The chamfer is larger than the face beside {edge} allows. {advice}")
    }

    fn meets(self, edges: [PickedEdge; 2], builds: Length, unit: LengthUnit) -> String {
        let [edge, other] = edges;
        let advice = self.advice(builds, unit);
        format!("The chamfers on {edge} and {other} meet across the face between them. {advice}")
    }

    fn smaller(self, builds: Length, unit: LengthUnit) -> String {
        let these = match self {
            Self::Only => "this distance",
            Self::First | Self::Second | Self::Both => "these distances",
        };
        let advice = self.advice(builds, unit);
        format!("The chamfer could not be built with {these}. {advice}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ChamferError {
    #[error("The picked edges are no longer in the model. Pick the edges again.")]
    MissingTarget,
    #[error(
        "The edges of a thread can't be cut. Pick other edges, or put this step before the thread."
    )]
    OnThread,
    #[error(
        "Every picked edge joins its faces smoothly, so there is no corner to cut. Pick a sharp edge instead."
    )]
    SmoothEdge,
    #[error("{}", .lower.too_large(*edge, *builds, LengthUnit::Millimeter))]
    TooLarge {
        edge: PickedEdge,
        lower: Distances,
        builds: Length,
    },
    #[error("{}", CHAMFER.narrow_face(*edge, *width, LengthUnit::Millimeter))]
    NarrowFace { edge: PickedEdge, width: Length },
    #[error("{}", .0.describe("chamfer", LengthUnit::Millimeter))]
    Corner(Corner),
    /// Another edge of a face beside the edge touches it in a point.
    #[error("{}", .0.describe_touched("chamfer", "distance"))]
    Touched(Corner),
    #[error("{}", .lower.meets([*edge, *other], *builds, LengthUnit::Millimeter))]
    Meets {
        edge: PickedEdge,
        other: PickedEdge,
        lower: Distances,
        builds: Length,
    },
    #[error("{}", .lower.smaller(*builds, LengthUnit::Millimeter))]
    Smaller { lower: Distances, builds: Length },
    /// The face the distance lies on is gone, no longer beside the edge or named like the other face there.
    #[error(
        "It is no longer clear which face beside {edge} the distance lies on. Pick that edge again."
    )]
    MissingSide { edge: PickedEdge },
    #[error(
        "At this angle the cut never reaches the other face beside {edge}. Try an angle below {below} deg."
    )]
    AngleTooWide {
        edge: PickedEdge,
        /// The angle in whole degrees at which the cut runs along the other face.
        below: u32,
    },
    #[error(
        "The chamfer could not be built on these edges. Try a smaller distance, or fewer edges at once."
    )]
    Kernel,
    #[error("The chamfer could not be built on this edge. Try a smaller distance.")]
    KernelOnEdge,
    #[error(
        "The chamfer could not be built with a smaller distance either, and {edge} ends in a corner that is not exact, as the Gap of a Combine can leave one. Leave that edge out, or set that Gap to 0."
    )]
    LooseCorner { edge: PickedEdge },
}

impl ChamferError {
    /// The message with its size in `unit`.
    fn text(self, unit: LengthUnit) -> String {
        match self {
            Self::TooLarge {
                edge,
                lower,
                builds,
            } => lower.too_large(edge, builds, unit),
            Self::NarrowFace { edge, width } => CHAMFER.narrow_face(edge, width, unit),
            Self::Meets {
                edge,
                other,
                lower,
                builds,
            } => lower.meets([edge, other], builds, unit),
            Self::Corner(corner) => corner.describe("chamfer", unit),
            Self::Smaller { lower, builds } => lower.smaller(builds, unit),
            error => error.to_string(),
        }
    }

    /// The place among the picked edges of the edge the error names.
    const fn named_edge(&self) -> Option<usize> {
        match self {
            Self::TooLarge { edge, .. }
            | Self::Meets { edge, .. }
            | Self::NarrowFace { edge, .. }
            | Self::LooseCorner { edge }
            | Self::MissingSide { edge }
            | Self::AngleTooWide { edge, .. }
            | Self::Corner(Corner { edge, .. })
            | Self::Touched(Corner { edge, .. }) => edge.0,
            Self::MissingTarget
            | Self::OnThread
            | Self::SmoothEdge
            | Self::Smaller { .. }
            | Self::Kernel
            | Self::KernelOnEdge => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ShellError {
    #[error("Shell needs a body to hollow. Make a body first.")]
    NoBody,
    #[error("A picked face is no longer in the model. Pick the faces again.")]
    MissingFace,
    #[error("The walls are too thick for this body. Try a smaller thickness.")]
    TooThick,
    #[error(
        "The shell can't wall around a blind hole or boss in the opened face. Cut the hole through the body, or open other faces."
    )]
    FaceWithHoles,
    #[error(
        "The shell can't open a face that runs smoothly into a curved face, like a fillet. Open other faces, or add the fillet after the shell with a radius under the thickness."
    )]
    SmoothOpening,
    #[error("This body can't be hollowed from the opened faces, not with a thinner wall either. Open other faces.")]
    Kernel,
    #[error("The shell can't hollow this threaded body. Put the Thread after the Shell.")]
    AfterThread,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum HoleError {
    #[error("Hole needs a body to cut into. Make a body first.")]
    NoBody,
    #[error(transparent)]
    Plane(#[from] PlaneError),
    #[error(transparent)]
    Extent(#[from] ExtentError),
    #[error("The hole could not be cut into the body. Try another size or position.")]
    Kernel,
    #[error("The hole's sketch is gone. Pick a face or other sketch points.")]
    MissingSketch,
    #[error("The hole's sketch points are gone. Pick the points again.")]
    MissingPoint,
    #[error("An edge the hole is placed from is no longer in the model. Pick it again.")]
    MissingEdge,
    #[error("An edge the hole is placed from is not straight. Pick a straight edge.")]
    CurvedEdge,
    #[error("An edge the hole is placed from points into the face. Pick an edge along it.")]
    EdgeIntoFace,
    #[error("The edges the hole is placed from are parallel. Pick edges that cross.")]
    ParallelEdges,
    #[error("The hole depth must be above 0.")]
    Depth,
    #[error("A hole drills to a depth, to a face or through all. Pick one of them.")]
    DrillExtent,
    #[error("The end face is no longer in the model. Pick it again.")]
    MissingEndFace,
    #[error("The end plane is no longer in the model. Pick another face or plane.")]
    MissingEndDatum,
    #[error(
        "Part of the hole misses the end face. Pick a face the whole hole meets, or pick Distance."
    )]
    MissesEndFace,
    #[error("The hole never meets the end face. Pick a face it drills toward, or pick Distance.")]
    NeverMeetsEndFace,
    #[error("The end face is not ahead of the hole. Pick a face it drills toward, or press Flip.")]
    EndFaceBehind,
    #[error("The hole runs parallel to the end face and never reaches it. Pick a face it drills toward.")]
    EndFaceParallel,
    #[error(
        "The end plane is not ahead of the hole. Pick a plane it drills toward, or press Flip."
    )]
    EndPlaneBehind,
    #[error("The hole runs parallel to the end plane and never reaches it. Pick a plane it drills toward.")]
    EndPlaneParallel,
    #[error("The counterbore must be wider than the hole. Enter a larger counterbore diameter.")]
    BoreTooNarrow,
    #[error("The counterbore must be shallower than the hole. Make the hole deeper.")]
    BoreTooDeep,
    #[error("The countersink must be wider than the hole. Enter a larger countersink diameter.")]
    SinkTooNarrow,
    #[error(
        "The flat must cut into the round side. Enter a width across the flat below the diameter."
    )]
    FlatOutside,
    #[error("The hole would remove the whole body. Enter a smaller diameter or move the hole.")]
    RemovesBody,
    #[error("The countersink must be shallower than the hole. Make the hole deeper or enter a smaller countersink diameter.")]
    SinkTooDeep,
    #[error("The round edge the hole follows is gone, so the hole stays where it was placed.")]
    MissingRound,
    #[error(
        "The edge the hole follows is no longer round, so the hole stays where it was placed."
    )]
    NotRound,
    #[error("The hole whose edge this one follows now drills at sketch points, so this hole stays where it was placed.")]
    RoundAtPoints,
    #[error(
        "The edge the pocket lines up with is gone, so the pocket keeps the direction it was placed in."
    )]
    MissingAlong,
    #[error("The round face the hole sits on is no longer in the model. Pick it again.")]
    MissingCylinder,
    #[error("The face the hole sits on is no longer a cylinder. Pick a flat face or a cylinder.")]
    NotCylinder,
    #[error("Hexagon and D shaft are for flat faces. Pick a flat face, or another type.")]
    PocketOnRound,
    #[error("There is material over the hole, so no drill can reach it. Enter another distance or angle.")]
    Buried,
    #[error("The hole is too wide for the round face it starts on. Enter a smaller diameter.")]
    WiderThanInside,
}

/// Why a datum other than an offset plane does not build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum DatumError {
    #[error(transparent)]
    Axis(AxisError),
    #[error(
        "The axis crosses the base plane. Pick an axis parallel to it, like an edge of the face."
    )]
    AxisAcrossBase,
    #[error(transparent)]
    SecondPlane(PlaneError),
    #[error(transparent)]
    Point(PointError),
    #[error("Two of the points are at the same place. Pick another point in place of one.")]
    SamePoint,
    #[error("The three points lie on one line. Pick a point off that line in place of one.")]
    PointsOnLine,
    #[error(transparent)]
    Line(AxisError),
    #[error("The point lies on the line. Pick a point beside it.")]
    PointOnLine,
    #[error("The cylinder is no longer in the model. Pick another round face.")]
    MissingCylinder,
    #[error("The face is not a cylinder. Pick a cylindrical face, like the wall of a hole.")]
    NotCylinder,
    #[error("The cylinder runs straight through the plane it is measured from. Pick a plane along the cylinder.")]
    BaseAcrossCylinder,
    #[error("The two planes are parallel, so they share no line. Pick a plane that crosses the first one.")]
    PlanesParallel,
    #[error(transparent)]
    SecondLine(AxisError),
    #[error("The two lines are parallel, so they never cross. Pick another line.")]
    LinesParallel,
    #[error(
        "The two lines pass each other without crossing. Pick a line that crosses the first one."
    )]
    LinesApart,
    #[error("The line runs along the plane, so it crosses it at no point. Pick a line that runs through the plane.")]
    LineAlongPlane,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum PatternError {
    #[error("A picked step is no longer before the pattern. Pick the steps again.")]
    MissingSource,
    #[error("A picked step was deleted. Pick the steps again.")]
    DeletedSource,
    #[error("A picked body is no longer in the model. Pick the bodies again.")]
    MissingBody,
    #[error("The picked steps add or remove nothing to copy. Pick other steps.")]
    NoMaterial,
    #[error("Enter a count of 2 or more.")]
    Count,
    #[error("Enter a count of {MAX_COUNT} or less.")]
    TooMany,
    #[error("Enter counts that make {MAX_COUNT} instances or less together.")]
    TooManyInRows,
    #[error(transparent)]
    Plane(#[from] PlaneError),
    #[error(transparent)]
    Axis(#[from] AxisError),
    /// The second direction of a linear pattern gives no axis.
    #[error(transparent)]
    SecondAxis(AxisError),
    #[error("Both directions run the same way. Pick another line for Direction 2.")]
    SameDirection,
    #[error("The pattern copies could not be placed. Try another axis or spacing.")]
    Transform,
    #[error(
        "The pattern copies could not be combined with the body. Try another spacing or count."
    )]
    Boolean,
    #[error("Instance {instance} would be a closed hollow, as the body reaches further out there than at the original. Pattern only the cut, without the other steps.")]
    Hollow { instance: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum MoveError {
    #[error("The body to move is no longer in the model. Pick the body again.")]
    MissingBody,
    #[error("The body could not be moved there. Try another placement.")]
    Kernel,
    /// The From of an Align is gone or no longer gives a point.
    #[error("The picked face or edge is no longer there. Pick it again.")]
    MissingFrom,
    #[error("This is on another body. Pick a face or round edge of the body that moves.")]
    FromElsewhere,
    /// The face or edge of the To of an Align is gone or no longer gives a point.
    #[error("The picked face or edge is no longer there. Pick it again.")]
    MissingTo,
    #[error("The picked plane is no longer there. Pick it again.")]
    MissingToPlane,
    #[error(
        "This is on the body that moves. Pick a face or round edge of another body, or a plane."
    )]
    ToOnBody,
}

/// Why an import step brings in no solids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ImportError {
    #[error("The imported file is missing from this project.")]
    MissingFile,
    #[error("The imported file is not a readable STEP or STL file.")]
    Unreadable,
    /// The kernel crashed on it, in a process of its own.
    #[error("{}", words::import_damaged())]
    Damaged,
    /// None of its solids has a shape, since a number in them is none or too large.
    #[error("{}", words::import_numbers())]
    Numbers,
    #[error("{}", words::import_too_slow())]
    TooSlow,
    /// The system ended the process that read it, or the kernel found no memory.
    #[error("{}", words::import_no_memory())]
    NoMemory,
    /// No process could be started to read it.
    #[error("{}", words::import_no_reader())]
    NoReader,
    #[error("The imported file holds no solids. Import another file.")]
    NoSolids,
    /// How many triangles an STL file has.
    #[error(
        "The mesh has {} triangles. Hinagata can turn up to {} into a solid. Export it with fewer.",
        thousands(*.0),
        thousands(TRIANGLES)
    )]
    ManyTriangles(usize),
    /// How many edges of an STL file don't join two triangles.
    #[error(
        "The mesh is not closed, so it is no solid: {} of its edges {} not join two triangles. Repair it in the program it comes from.",
        thousands(*.0),
        if *.0 == 1 { "does" } else { "do" }
    )]
    OpenMesh(usize),
    /// At how many edges of an STL file the triangles don't face the same side of the surface.
    #[error(
        "The mesh is no solid: at {} of its edges the triangles face different ways. Repair it in the program it comes from.",
        thousands(*.0)
    )]
    TurnedTriangles(usize),
    /// A surface of an STL file runs along the same edge twice.
    #[error("The mesh is no solid: it touches itself along an edge. Leave a gap there or join the parts, then export it again.")]
    MeetsItself,
    /// Every surface of an STL file is thinner than its numbers round.
    #[error("The mesh is thinner than its numbers are exact, so it is no solid. Export it closer to the origin or with more digits.")]
    ThinMesh,
    /// The files the parts of the imported one lie in.
    #[error(
        "The parts of the imported file lie in other files: {}. Import those instead.",
        .0.join(", ")
    )]
    OtherFiles(Vec<String>),
    #[error("The imported file holds no such part. Import the file again.")]
    MissingPart,
    #[error("The names saved for the replaced file don't fit it. Replace the file again.")]
    Names,
    #[error("The imported solids could not be copied. Import the file again.")]
    Kernel,
}

impl ImportError {
    /// Whether it says nothing about the file, so reading it again may go well.
    #[must_use]
    pub const fn may_pass(&self) -> bool {
        matches!(self, Self::NoMemory | Self::NoReader)
    }
}

/// `count` with a comma between thousands.
fn thousands(count: usize) -> String {
    let digits = count.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// Why a coil could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum CoilError {
    #[error(transparent)]
    Axis(AxisError),
    #[error("The section reaches the axis. Enter a diameter larger than the section size.")]
    ReachesAxis,
    #[error("The turns touch or overlap. Enter a pitch larger than the section size.")]
    TurnsOverlap,
    #[error(
        "The turns touch or overlap. Enter a larger height, fewer revolutions or a smaller section."
    )]
    TurnsOverlapByHeight,
    #[error("The coil could not be built. Try other sizes.")]
    Kernel,
    #[error("Enter {MAX_TURNS} revolutions or fewer.")]
    TooManyTurns,
    #[error("The axis must lie in the plane of the profile. Pick a line of its sketch, or an axis on its plane.")]
    AxisOutOfPlane,
    #[error("The profile reaches the axis. Pick an axis beside the profile, or draw the profile away from it.")]
    ProfileReachesAxis,
    #[error(
        "The turns touch or overlap. Enter a pitch larger than the profile's length along the axis."
    )]
    ProfileTurnsOverlap,
    #[error("The turns touch or overlap. Enter a larger height or fewer revolutions.")]
    ProfileTurnsOverlapByHeight,
}

/// Why a thread could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ThreadError {
    #[error("A picked face is no longer in the model. Pick the faces again.")]
    MissingFace,
    #[error("A thread needs a round face, like the side of a rod or the wall of a hole. Pick the faces again.")]
    NotRound,
    #[error("A picked face goes only partly around. Pick the side of a whole rod or hole.")]
    PartOfTurn,
    #[error("The face is too thin for this thread. Pick a smaller size.")]
    TooThin,
    #[error("The hole is too wide for this thread. Pick a larger size.")]
    TooWide,
    #[error("The pitch is too coarse for this diameter. Enter a smaller pitch.")]
    TooCoarse,
    #[error("The thread is too short for its pitch. Make it longer or enter a smaller pitch.")]
    TooShort,
    #[error("The thread has more than 100 turns. Make it shorter or enter a larger pitch.")]
    TooLong,
    #[error("Something stands on the face where the thread runs, like a rib or a key. Set a Distance that ends before it, or put this step before the one that adds it.")]
    Blocked,
    #[error("The groove cuts through the material behind the face. Pick a smaller size, leave more material there, or chamfer the end after the thread.")]
    CutThrough,
    #[error("The play leaves nothing of the thread. Enter less play or a larger pitch.")]
    NoRidge,
    #[error("The raised thread needs a whole wall under it, without holes, flats or grooves. Set a Distance that ends before them, or pick another face.")]
    NoWall,
    #[error("The thread could not be built. Try another length or play.")]
    Kernel,
}

fn gap_too_large(works: Length, unit: LengthUnit) -> String {
    let works = works.text(unit);
    format!("This gap is too large for this body. A gap of {works} works.")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum CombineError {
    #[error("The body to keep is no longer in the model. Pick it again.")]
    MissingTarget,
    #[error("One of the other bodies is no longer in the model. Pick them again.")]
    MissingTool,
    #[error("This would remove the whole body to keep. Pick other bodies, or delete it instead.")]
    RemovesTarget,
    #[error(
        "The other bodies don't overlap the body to keep, so nothing would be left. Pick bodies that overlap it."
    )]
    NothingLeft,
    #[error("The bodies could not be combined. Try a slightly different size or position.")]
    Boolean,
    #[error("The bodies can't be joined where they touch only along a line. Move one into the other or away from it.")]
    LineContact,
    #[error(
        "Each other body overlaps the body to keep, but no part of it lies in all of them, so nothing would be left. Pick bodies that overlap each other inside it."
    )]
    NoCommonPart,
    /// `works` is a smaller gap `tool` was seen to grow by.
    #[error("{}", gap_too_large(*.works, LengthUnit::Millimeter))]
    GapTooLarge { tool: Box<BodyId>, works: Length },
    #[error("The app can't grow this body. Set Gap to 0, or cut with a simpler body.")]
    GapKernel { tool: Box<BodyId> },
    /// Like `GapKernel`, but the time ran out before every smaller gap was tried.
    #[error(
        "The app can't grow this body by this gap. Try a smaller gap, or cut with a simpler body."
    )]
    GapUntried { tool: Box<BodyId> },
    /// The clock ended it, so the next walk tries it again.
    #[error(
        "Growing this body took more than a minute on this device, so it was stopped. Change this step to try again, set Gap to 0, or cut with a simpler body."
    )]
    GapClock { tool: Box<BodyId> },
}

impl CombineError {
    /// The message with its size in `unit`.
    fn text(&self, unit: LengthUnit) -> String {
        match self {
            Self::GapTooLarge { works, .. } => gap_too_large(*works, unit),
            error => error.to_string(),
        }
    }

    /// The tool that can't grow by the gap.
    #[must_use]
    pub const fn ungrown(&self) -> Option<&BodyId> {
        match self {
            Self::GapTooLarge { tool, .. }
            | Self::GapKernel { tool }
            | Self::GapUntried { tool }
            | Self::GapClock { tool } => Some(tool),
            Self::MissingTarget
            | Self::MissingTool
            | Self::RemovesTarget
            | Self::NothingLeft
            | Self::Boolean
            | Self::LineContact
            | Self::NoCommonPart => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum SplitError {
    #[error("A body to split is no longer in the model. Pick the bodies again.")]
    MissingBody,
    /// The plane or face the bodies are split with.
    #[error(transparent)]
    Tool(#[from] PlaneError),
    #[error(
        "The plane or face doesn't pass all the way through the bodies. Pick another one, or move it."
    )]
    Misses,
    #[error("The bodies could not be split here. Try a slightly different position.")]
    Kernel,
    #[error(
        "A body to split crosses itself, so it can't be split here. Change the step where it crosses itself."
    )]
    CrossesItself,
}

/// Why a gear could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum GearError {
    #[error("The face at the center is no longer in the model. Pick another center.")]
    MissingFace,
    #[error(
        "The face at the center is not flat. Pick a flat face, a round edge or a sketch point."
    )]
    CurvedFace,
    #[error("The edge at the center is no longer in the model. Pick another center.")]
    MissingEdge,
    #[error(
        "The edge at the center is not round. Pick a round edge, a flat face or a sketch point."
    )]
    StraightEdge,
    #[error("The sketch point at the center is gone. Pick another center.")]
    MissingPoint,
    #[error("A ring needs 20 teeth or more. Enter more teeth.")]
    FewTeeth,
    #[error("Enter {} teeth or fewer.", Gear::MOST_TEETH)]
    TooManyTeeth,
    #[error("The play leaves the teeth no tip. Enter less play or a larger module.")]
    NoTip,
    #[error("The gear could not be built. Try other sizes.")]
    Kernel,
}

/// Why a rib could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum RibError {
    #[error("The curves don't join end to end. Pick curves that form one chain without branches.")]
    Gap,
    #[error("A rib can't follow a spline or an ellipse yet. Draw its edge with lines and arcs.")]
    Spline,
    #[error("The curve is closed. Pick an open curve, or extrude the closed shape.")]
    Closed,
    #[error("The curve crosses itself. Pick curves that don't cross.")]
    MeetsItself,
    #[error(
        "An end of the curve runs on across the curve itself, in front of the body or behind it. Point both ends at each other, or turn them clear of the curve."
    )]
    EndMeetsCurve,
    #[error(
        "The ends of the curve cross before they reach the body. Turn them apart, or draw them up to the body."
    )]
    EndsCross,
    #[error("Rib needs a body to grow to. Make a body first.")]
    NoBody,
    #[error("The body doesn't close the rib on this side of the curve. Press Flip to grow it the other way.")]
    OtherSide,
    #[error(
        "An end of the curve runs past the body. Turn it toward the body, or draw it up to the body."
    )]
    EndPastBody,
    #[error("The body doesn't close the rib on either side of the curve. Move the curve so the body lies all along one side of it.")]
    Open,
    #[error("The rib is thicker than the body it grows to. Enter a smaller thickness, or change its side.")]
    TooThick,
    #[error("The curve lies in the body, so the rib adds nothing. Draw it beside the body.")]
    InsideBody,
    #[error(
        "The rib could not be combined with the body. Try a slightly different thickness or curve."
    )]
    Kernel,
}

/// Why faces could not be tilted. Each `face` counts the picked faces from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum DraftFacesError {
    #[error("Draft needs a body whose faces it tilts. Make a body first.")]
    NoBody,
    #[error("A picked face is no longer in the model. Pick the faces again.")]
    MissingFace,
    #[error(transparent)]
    Neutral(#[from] PlaneError),
    #[error(
        "Face {face} lies parallel to the neutral plane, so there is no line to tilt it about. Pick faces that cross the plane, or another neutral plane."
    )]
    Parallel { face: usize },
    #[error(
        "Face {face} is round about an axis that is not square to the neutral plane, so it can't tilt. Pick a neutral plane square to its axis, or other faces."
    )]
    AxisNotSquare { face: usize },
    #[error(
        "Face {face} is not flat, cylindrical or conical, so it can't tilt. Pick other faces."
    )]
    Curved { face: usize },
    #[error(
        "Face {face} runs smoothly into a face that can't tilt, like a fillet's. Move the Draft before the step that rounds it, or pick other faces."
    )]
    Chain { face: usize },
    /// The angle that builds, in hundredths of a degree.
    #[error("The faces can't tilt this far. Try an angle between 0 and {} deg.", f64::from(*.builds) / 100.0)]
    TooSteep { builds: i32 },
    #[error("The faces could not be tilted. Try another angle, or fewer faces at once.")]
    Kernel,
}

/// Why picked faces could not be removed from a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum DeleteFaceError {
    #[error("Delete face needs a body. Make a body first.")]
    NoBody,
    #[error("A picked face is no longer in the model. Pick the faces again.")]
    MissingFace,
    #[error("These are all the faces of the body, so nothing would be left. Pick fewer faces.")]
    WholeBody,
    #[error("Only part of a hole, pocket, boss or fillet is picked. Turn on Connected faces and pick it again, or pick its other faces too.")]
    PartPicked,
    #[error("{}", never_meet(*kept, *picked))]
    NeverMeet { kept: usize, picked: usize },
    #[error("Without the picked faces, faces next to them would vanish too. Pick those faces as well, or pick other faces.")]
    TakesOthers,
    #[error("The body could not be closed without these faces. Pick fewer faces, or remove them in several steps.")]
    Kernel,
}

fn never_meet(kept: usize, picked: usize) -> String {
    let which = if picked == 1 {
        "The faces around this face don't meet without it".to_owned()
    } else if kept == picked {
        "The faces around the picked ones don't meet without them".to_owned()
    } else {
        format!("{kept} of the {picked} picked faces can't go, since the faces around them don't meet without them")
    };
    format!("{which}, so the body would stay open. Pick all faces of a hole, pocket, boss, fillet or chamfer.")
}

/// Why picked faces could not move along their normals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum OffsetFaceError {
    #[error("Offset face needs a body. Make a body first.")]
    NoBody,
    #[error("A picked face is no longer in the model. Pick the faces again.")]
    MissingFace,
    #[error("A picked face runs smoothly into one that is not picked, like a fillet, and can't move without it. Pick that face too.")]
    Smooth,
    #[error("The offset is larger than the radius of a picked face. Enter a smaller offset.")]
    RadiusGone,
    #[error("The faces can't move that far, since a face would vanish or the body would cross itself. Enter a smaller offset.")]
    TooFar,
    #[error("The faces can't move that far, since {face} would pass through {other}. Enter a smaller offset.")]
    Crossing { face: FaceLook, other: FaceLook },
    #[error("The faces around the picked ones can't follow them. Pick other faces, or fewer.")]
    Kernel,
}

/// Why picked faces could not move along an axis or turn around one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum MoveFaceError {
    #[error("Move face needs a body. Make a body first.")]
    NoBody,
    #[error("A picked face is no longer in the model. Pick the faces again.")]
    MissingFace,
    #[error(transparent)]
    Axis(AxisError),
    #[error("A picked face or its fillet runs smoothly into a face that can't follow it this way. Pick that face too, or delete the fillet first.")]
    Smooth,
    #[error("The faces can't move that far, since a face would vanish or the body would cross itself. Enter a smaller value.")]
    TooFar,
    #[error("The faces can't move that far, since {face} would pass through {other}. Enter a smaller value.")]
    Crossing { face: FaceLook, other: FaceLook },
    #[error("The faces around the picked ones can't follow them this way. Pick those faces too, like a chamfer beside them, or another axis.")]
    Kernel,
}

/// What a message calls a face, which has no name of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum FaceLook {
    #[error("a flat face facing up")]
    Up,
    #[error("a flat face facing down")]
    Down,
    #[error("a flat face facing to the right")]
    Right,
    #[error("a flat face facing to the left")]
    Left,
    #[error("a flat face facing to the back")]
    Back,
    #[error("a flat face facing to the front")]
    Front,
    #[error("a slanted face")]
    Slanted,
    #[error("a round face")]
    Round,
    #[error("a curved face")]
    Curved,
}

fn face_too_tight(radius: Length, unit: LengthUnit) -> String {
    let radius = radius.about(unit);
    format!(
        "A picked face curves with a radius of {radius} on that side. Enter a smaller thickness."
    )
}

/// Why picked faces could not be thickened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ThickenError {
    #[error("Thicken needs a body. Make a body first.")]
    NoBody,
    #[error("A picked face is no longer in the model. Pick the faces again.")]
    MissingFace,
    #[error("A picked cone ends in a point and can't be thickened. Pick faces without a point.")]
    Tip,
    #[error("{}", face_too_tight(*.0, LengthUnit::Millimeter))]
    TooTight(Length),
    #[error("The thickness is too small to build. Enter at least 0.001 mm.")]
    TooThin,
    #[error("The thickness is too large for these faces, since the walls would cross. Enter a smaller thickness.")]
    TooThick,
    #[error("These faces can't be thickened together. Pick fewer faces, or round the sharp edges between them first.")]
    Kernel,
}

impl ThickenError {
    /// The message with its size in `unit`.
    fn text(self, unit: LengthUnit) -> String {
        match self {
            Self::TooTight(radius) => face_too_tight(radius, unit),
            error => error.to_string(),
        }
    }
}

/// Why a rim could not get a lid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum LidError {
    #[error("Lid needs a body. Make a body first.")]
    NoBody,
    #[error("The picked rim is no longer in the model. Pick it again.")]
    MissingRim,
    #[error("Pick the flat rim around an opening.")]
    NotRim,
    #[error("This rim has a gap. Pick one that runs all the way around.")]
    Broken,
    #[error("Something stands above this rim, so a lid can't lie on it.")]
    Blocked,
    #[error("The opening is too narrow for this lip. Make the lip thinner.")]
    TooNarrow,
    #[error("Something in the box is in the way of the lip. Make it shorter or thinner.")]
    InTheWay,
    #[error("The app can't build a lid on this rim. Try another gap or lip thickness.")]
    Kernel,
    #[error("The snap only holds when it is larger than the gap. Make it larger.")]
    SnapTooSmall,
    #[error("The lip is too low for this snap. Make the lip higher or the snap smaller.")]
    SnapTooTall,
    #[error("No side of the opening is long and straight enough for a snap. Turn Snap fit off.")]
    SnapNoSide,
    #[error("The snap would not reach into the wall. Make it larger.")]
    SnapNoHold,
    #[error(
        "The wall is too thin for the groove of this snap. Make the snap smaller or the wall thicker."
    )]
    SnapThinWall,
    #[error("The app can't make this snap. Try another snap size or lip height.")]
    SnapKernel,
}

fn line_too_short(needs: Length, unit: LengthUnit) -> String {
    let needs = needs.enough(unit);
    format!("A line is too short for the bends at its ends, which need {needs}. Make it longer, or enter a smaller inside radius.")
}

fn line_too_short_for_thickness(needs: Length, unit: LengthUnit) -> String {
    let needs = needs.enough(unit);
    format!("A line is too short for the bends of a sheet this thick, which need {needs}. Make it longer, enter a smaller thickness, or try Flip.")
}

fn arc_too_tight(needs: Length, unit: LengthUnit) -> String {
    let needs = needs.enough(unit);
    format!("An arc of the curve is too tight for this thickness. Draw it with a radius above {needs}, or press Flip.")
}

/// Why a contour flange could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ContourFlangeError {
    #[error("The curves don't join end to end. Pick curves that form one chain without branches.")]
    Gap,
    #[error("A contour flange can't follow a spline yet. Draw its curve with lines and arcs.")]
    Spline,
    #[error("The curve is closed. A bent sheet needs two free ends, so leave a gap in the curve.")]
    Closed,
    #[error("The curve crosses itself. Pick curves that don't cross.")]
    MeetsItself,
    #[error(
        "The sheet runs into itself. Draw the curve further apart there, enter a smaller thickness, or press Flip."
    )]
    SheetMeetsItself,
    #[error("{}", line_too_short(*.0, LengthUnit::Millimeter))]
    LineTooShort(Length),
    /// Its bends need more than the line at any inside radius.
    #[error("{}", line_too_short_for_thickness(*.0, LengthUnit::Millimeter))]
    LineTooShortForThickness(Length),
    #[error(
        "The curve meets an arc at a corner. Make them tangent, or draw lines there, whose corners get the inside radius."
    )]
    ArcCorner,
    #[error("{}", arc_too_tight(*.0, LengthUnit::Millimeter))]
    ArcTooTight(Length),
    #[error(
        "The sketch no longer draws the projected edge this sheet follows. Repair the edge in the sketch, or pick another curve."
    )]
    MissingEdge,
    #[error("The contour flange could not be built from this curve. Try other sizes.")]
    Kernel,
}

impl ContourFlangeError {
    /// The message with its size in `unit`.
    fn text(self, unit: LengthUnit) -> String {
        match self {
            Self::LineTooShort(needs) => line_too_short(needs, unit),
            Self::LineTooShortForThickness(needs) => line_too_short_for_thickness(needs, unit),
            Self::ArcTooTight(needs) => arc_too_tight(needs, unit),
            error => error.to_string(),
        }
    }
}

impl From<ChainError> for RibError {
    fn from(error: ChainError) -> Self {
        match error {
            ChainError::Gap => Self::Gap,
            ChainError::Closed => Self::Closed,
            ChainError::Spline => Self::Spline,
        }
    }
}

impl From<ChainError> for ContourFlangeError {
    fn from(error: ChainError) -> Self {
        match error {
            ChainError::Gap => Self::Gap,
            ChainError::Closed => Self::Closed,
            ChainError::Spline => Self::Spline,
        }
    }
}

fn flange_too_short(needs: Length, unit: LengthUnit) -> String {
    let needs = needs.enough(unit);
    format!("The flange is too short for its bend, which needs {needs}. Make it longer, or enter a smaller inside radius.")
}

fn shallow_relief(needs: Length, unit: LengthUnit) -> String {
    let needs = needs.enough(unit);
    format!(
        "A round relief is at least half as deep as it is wide. Enter a depth of {needs} or more."
    )
}

/// Why a flange could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum FlangeError {
    #[error("The picked edges are no longer in the model. Pick the edges again.")]
    MissingEdge,
    #[error("{}", why.about(*edge, LengthUnit::Millimeter))]
    Edge { edge: PickedEdge, why: EdgeRefusal },
    #[error("{}", why.about([*edge, *other], LengthUnit::Millimeter))]
    Meet {
        edge: PickedEdge,
        other: PickedEdge,
        why: MeetRefusal,
    },
    #[error("{}", flange_too_short(*.0, LengthUnit::Millimeter))]
    TooShort(Length),
    #[error(
        "A flush flange on part of an edge needs reliefs. Pick Square or Round, or Beyond edge."
    )]
    FlushWithoutRelief,
    #[error("{}", shallow_relief(*.0, LengthUnit::Millimeter))]
    ShallowRelief(Length),
    #[error("The flange could not be joined to the sheet. Try a slightly different size.")]
    Kernel,
}

impl FlangeError {
    /// The message with its size in `unit`.
    fn text(self, unit: LengthUnit) -> String {
        match self {
            Self::Edge { edge, why } => why.about(edge, unit),
            Self::Meet { edge, other, why } => why.about([edge, other], unit),
            Self::TooShort(needs) => flange_too_short(needs, unit),
            Self::ShallowRelief(needs) => shallow_relief(needs, unit),
            error => error.to_string(),
        }
    }
}

/// Why no flange can be bent from one picked edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EdgeRefusal {
    Curved,
    /// One of its faces is curved, as along a bend or a fillet.
    Rounded,
    /// It isn't where a flat part ends.
    NoRim,
    SlantedRim,
    /// The rim's other edge is rounded or chamfered.
    BrokenRim,
    /// It runs through the sheet's thickness.
    Across,
    TooThick(Length),
    Uneven,
    /// The sheet goes on past one of its ends, which needs this inset.
    RunsOn(Length),
    /// A flush bend would run out of the sheet at a corner that isn't square, unless set in this much.
    FlushCorner(Length),
    /// The sheet gets narrower before a flush bend starts, which needs this inset.
    Narrows(Length),
    /// A relief would cut a corner that isn't square off, unless set in this much.
    CutCorner(Length),
    /// What is cut out for it takes some other piece of the sheet off.
    CutOff,
    /// The insets and reliefs leave nothing of it.
    NoRoom,
    /// The flush bends beside it leave nothing of it.
    NoRoomFlush,
    /// The corners with the flanges beside it take all of it.
    TooNarrow,
    /// A flush bend takes more than there is of the sheet.
    FlushTooDeep(Length),
    /// The part is thicker than the sheet within this much behind the edge, which a flush bend takes.
    ThickerBend(Length),
    /// The part is thicker than the sheet where a relief is cut.
    ThickerRelief,
    /// The part is thicker than the sheet where the corner with another flange is cut out.
    ThickerCorner,
    /// Its flange ends in a point between two neighbors.
    Pointed,
}

impl EdgeRefusal {
    fn about(self, edge: PickedEdge, unit: LengthUnit) -> String {
        match self {
            Self::Curved => format!("{edge} is curved. Pick a straight edge at the rim of a sheet."),
            Self::Rounded => format!(
                "{edge} runs along a bend or a rounding. Pick a sharp edge where a flat part of the sheet ends."
            ),
            Self::NoRim => format!(
                "{edge} isn't at the rim of a sheet. Pick an edge where a flat part of the sheet ends."
            ),
            Self::SlantedRim => format!(
                "The rim at {edge} isn't square to the sheet. Pick an edge with a square rim, or suppress the step that slants it."
            ),
            Self::BrokenRim => format!(
                "The other side of the rim at {edge} is rounded or chamfered. Suppress that step, or put the flange before it."
            ),
            Self::Across => format!(
                "{edge} runs through the thickness of the sheet. Pick a long edge of its rim."
            ),
            Self::TooThick(thickness) => format!(
                "The part is {thickness} thick at {edge}, too thick for a sheet of its size. Pick an edge of a thin flat part.",
                thickness = thickness.about(unit)
            ),
            Self::Uneven => format!(
                "The sheet isn't equally thick all along {edge}. Set the flange in from the ends, or pick another edge."
            ),
            Self::RunsOn(inset) => format!(
                "The sheet goes on past an end of {edge}, where a flange would tear it. Set the flange in there by {inset} or more. For flanges that meet at a corner, pick their edges in one step.",
                inset = inset.enough(unit)
            ),
            Self::FlushCorner(inset) => format!(
                "{edge} ends at a corner that isn't square, so its flange can't lie flush there. Pick Beyond edge, or set the flange in there by {inset} or more.",
                inset = inset.enough(unit)
            ),
            Self::Narrows(inset) => format!(
                "The sheet gets narrower right behind an end of {edge}, so its flange can't lie flush there. Pick Beyond edge, or set the flange in there by {inset} or more.",
                inset = inset.enough(unit)
            ),
            Self::CutOff => format!(
                "The reliefs at {edge} cut a piece of the sheet off. Enter a smaller relief, or other insets."
            ),
            Self::CutCorner(inset) => format!(
                "The relief at {edge} cuts the corner beside it off. Set the flange in there by {inset} or more, or enter a smaller relief.",
                inset = inset.enough(unit)
            ),
            Self::NoRoom => format!("Nothing is left of {edge} for a bend. Enter smaller insets."),
            Self::NoRoomFlush => format!(
                "The flush bends beside {edge} leave nothing of it for its own. Enter a smaller inside radius, or pick Beyond edge."
            ),
            Self::TooNarrow => format!(
                "{edge} is too short for the corners with the flanges beside it. Enter a smaller corner gap, or take the edge out of Edges."
            ),
            Self::FlushTooDeep(depth) => format!(
                "A flush bend takes {depth} of the sheet at {edge}, more than there is. Pick Beyond edge, or enter a smaller inside radius.",
                depth = depth.enough(unit)
            ),
            Self::ThickerBend(depth) => format!(
                "A flush bend takes {depth} of the sheet at {edge}, where the part gets thicker. Pick Beyond edge, or enter a smaller inside radius.",
                depth = depth.enough(unit)
            ),
            Self::ThickerRelief => format!(
                "The part gets thicker than the sheet within the relief at {edge}. Enter a smaller relief."
            ),
            Self::ThickerCorner => format!(
                "The part gets thicker than the sheet within the corner cut out beside {edge}. Set the flanges in there."
            ),
            Self::Pointed => format!(
                "The flange at {edge} is too long for the angle, as its neighbors meet above it. Make the flanges shorter."
            ),
        }
    }
}

/// Why the flanges of two picked edges don't go together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeetRefusal {
    /// Both lie on one rim, on its two sides.
    SameRim,
    /// Their corner isn't square, so both need this inset there.
    SlantedCorner(Length),
    /// Their reliefs and bends need this inset at both edges of their corner.
    Corner(Length),
    /// The same at a square corner, where they also go together without insets.
    SquareCorner(Length),
    /// The sheet between them is too narrow for two flush bends with their reliefs.
    NarrowFlush,
    /// The sheet between them is too narrow for their reliefs.
    NarrowReliefs,
    /// Their flanges run into each other.
    Crossing,
}

impl MeetRefusal {
    fn about(self, [edge, other]: [PickedEdge; 2], unit: LengthUnit) -> String {
        match self {
            Self::SameRim => format!(
                "{edge} and {other} are the two sides of one rim. Keep only the one on the side to bend to."
            ),
            Self::SlantedCorner(inset) => format!(
                "{edge} and {other} meet at a corner that isn't square. Set both flanges in there by {inset} or more, or give each its own step.",
                inset = inset.enough(unit)
            ),
            Self::Corner(inset) => format!(
                "The flanges at {edge} and {other} take each other's sheet at their corner. Set both in there by {inset} or more.",
                inset = inset.enough(unit)
            ),
            Self::SquareCorner(inset) => format!(
                "The flanges at {edge} and {other} take each other's sheet at their corner. Set both in there by {inset} or more, or neither.",
                inset = inset.enough(unit)
            ),
            Self::NarrowFlush => format!(
                "The sheet between {edge} and {other} is too narrow for two flush bends. Enter a smaller inside radius or relief, or pick Beyond edge."
            ),
            Self::NarrowReliefs => format!(
                "The sheet between {edge} and {other} is too narrow for the reliefs. Enter a smaller relief."
            ),
            Self::Crossing => format!(
                "The flanges at {edge} and {other} run into each other. Make them shorter, or set them in at their corner."
            ),
        }
    }
}

fn wall_too_thick(thickness: Length, unit: LengthUnit) -> String {
    let thickness = thickness.about(unit);
    format!("The part is {thickness} thick behind the picked face, too thick for a sheet. Hollow it with Shell first, or pick a face of a thin wall.")
}

fn other_thickness(wall: Length, sheet: Length, unit: LengthUnit) -> String {
    let [wall, sheet] = [wall, sheet].map(|size| size.about(unit));
    format!("One wall is {wall} thick, the picked one {sheet}. A sheet has one thickness. Make them equal first.")
}

fn thinner(left: Length, sheet: Length, unit: LengthUnit) -> String {
    let [left, sheet] = [left, sheet].map(|size| size.about(unit));
    format!("A wall is only {left} thick in one place, {sheet} in the rest. A sheet has one thickness. Suppress the step that thins it.")
}

/// Why a body could not be made into a sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ConvertError {
    #[error("The picked face is no longer in the model. Pick the face again.")]
    MissingFace,
    #[error("The picked face is curved. Pick a flat face of a wall.")]
    CurvedFace,
    #[error("The picked edges are no longer in the model. Pick the edges again.")]
    MissingEdge,
    #[error("{}", wall_too_thick(*.0, LengthUnit::Millimeter))]
    TooThick(Length),
    #[error("No other wall meets the picked one, so there is nothing to bend. Bend walls up with Flange instead.")]
    OneWall,
    #[error("{}", other_thickness(*wall, *sheet, LengthUnit::Millimeter))]
    OtherThickness { wall: Length, sheet: Length },
    #[error("{}", thinner(*left, *sheet, LengthUnit::Millimeter))]
    Thinner { left: Length, sheet: Length },
    #[error("Three walls meet in one line, and a sheet can't branch. Make the divider a part of its own.")]
    Branches,
    #[error("A corner is rounded already. Suppress that step, the bends get their own radius.")]
    Rounded,
    #[error("Something other than a sharp edge joins two walls, or stands at the rim or a hole of one. Suppress the step that made it.")]
    NoSharpEdge,
    #[error(
        "Something stands on a wall where it is bent or ripped. Move that step after this one."
    )]
    InTheWay,
    #[error("A wall hangs on no bend. Pick one of its edges.")]
    LooseWall,
    #[error("The bends and rips cut a piece of the part off. Enter a smaller inside radius, corner gap or relief.")]
    CutsOff,
    #[error("{}", why.about(*edge))]
    Edge { edge: PickedEdge, why: BendRefusal },
    #[error("The bends could not be joined to the walls. Try a slightly different size.")]
    Kernel,
}

impl ConvertError {
    /// The message with its sizes in `unit`.
    fn text(self, unit: LengthUnit) -> String {
        match self {
            Self::TooThick(thickness) => wall_too_thick(thickness, unit),
            Self::OtherThickness { wall, sheet } => other_thickness(wall, sheet, unit),
            Self::Thinner { left, sheet } => thinner(left, sheet, unit),
            error => error.to_string(),
        }
    }
}

/// Why no bend can be made at one picked edge of a hollow body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BendRefusal {
    NotBetweenWalls,
    /// The walls it joins hang together without it.
    Ring,
    NoRoom,
    /// A groove runs into the bend.
    Uneven,
    /// The relief of another bend takes the sheet it starts at.
    Relief,
}

impl BendRefusal {
    fn about(self, edge: PickedEdge) -> String {
        match self {
            Self::NotBetweenWalls => {
                format!("{edge} isn't where two walls meet. Take it out of Edges.")
            }
            Self::Ring => format!(
                "{edge} closes a ring of walls, which can't lie flat. Take it out of Edges."
            ),
            Self::NoRoom => format!(
                "Nothing is left of {edge} for a bend. Enter a smaller inside radius or relief."
            ),
            Self::Uneven => format!(
                "The wall isn't equally thick along {edge}. Suppress the step that cuts into it there."
            ),
            Self::Relief => {
                format!("A relief cuts into the bend at {edge}. Enter a smaller relief.")
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ScaleError {
    #[error("A body to scale is no longer in the model. Pick the bodies again.")]
    MissingBody,
    #[error("The vertex to scale about is no longer in the model. Pick it again.")]
    MissingVertex,
    #[error("The scale factor has to be from 0.001 to 1000.")]
    Factor,
    #[error("The bodies could not be scaled by this factor. Try a slightly different one.")]
    Kernel,
}

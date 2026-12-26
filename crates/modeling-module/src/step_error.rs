use crate::body::BodyId;
use crate::expression::{ExpressionError, LengthUnit, Units};
use crate::operation::coil::MAX_TURNS;
use crate::operation::pattern::MAX_COUNT;
use crate::operation::sketch::ComputeRegionsError;
use crate::persistent_data::ModelingTransaction;
use crate::profile::RegionRef;
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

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
        match (&self.suppressed, &self.error) {
            (None, WalkError::Fillet(error)) => error.text(units.length),
            (None, WalkError::Chamfer(error)) => error.text(units.length),
            _ => self.to_string(),
        }
    }
}

/// What a step did that needs nothing done, which its dialog shows as an info line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepNote {
    pub step: Uuid,
    pub message: String,
}

/// A step that applied but likely not as meant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepWarning {
    pub step: Uuid,
    pub message: String,
    /// Keeps what the walk did so it no longer warns, empty when that is not possible.
    pub accept: Vec<ModelingTransaction>,
    /// A failure naming the input that picking again repairs.
    pub pick_again: Option<WalkError>,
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
    #[error("In set {}, {}", .set + 1, lowercased(&.error.to_string()))]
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
    Gear(#[from] GearError),
    #[error(transparent)]
    DeleteFace(#[from] DeleteFaceError),
    #[error(transparent)]
    OffsetFace(#[from] OffsetFaceError),
    #[error(transparent)]
    Thicken(#[from] ThickenError),
    #[error(transparent)]
    Halted(#[from] crate::inputs::Halt),
    #[error(transparent)]
    Rib(#[from] RibError),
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
    #[error(transparent)]
    Draft(#[from] DraftFacesError),
}

impl AxisError {
    const fn lost_reference(self) -> bool {
        matches!(
            self,
            Self::MissingDatum
                | Self::MissingSketch
                | Self::MissingLine
                | Self::MissingEdge
                | Self::MissingFace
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
            | Self::MissingFace
            | Self::MissingPathSketch
            | Self::MissingPath
            | Self::MissingGuide
            | Self::MissingCenterline => true,
            Self::Extent(extent) => extent.lost_reference(),
            Self::Axis(axis) => axis.lost_reference(),
            _ => false,
        }
    }
}

impl WalkError {
    /// Whether the step fails because something it was picked on is gone from the model.
    #[must_use]
    pub const fn lost_reference(&self) -> bool {
        match self {
            Self::Sketch(SketchError::MissingProjection { .. } | SketchError::Plane(_))
            | Self::Plane(_)
            | Self::Datum(DatumError::SecondPlane(_))
            | Self::Fillet(FilletError::MissingTarget)
            | Self::Chamfer(ChamferError::MissingTarget)
            | Self::Shell(ShellError::MissingFace)
            | Self::Hole(
                HoleError::Plane(_)
                | HoleError::MissingSketch
                | HoleError::MissingPoint
                | HoleError::MissingEdge
                | HoleError::MissingEndFace
                | HoleError::MissingEndDatum,
            )
            | Self::Pattern(
                PatternError::Plane(_)
                | PatternError::MissingSource
                | PatternError::DeletedSource
                | PatternError::MissingBody,
            )
            | Self::Move(MoveError::MissingBody)
            | Self::Combine(CombineError::MissingTarget | CombineError::MissingTool) => true,
            Self::Hole(HoleError::Extent(extent)) => extent.lost_reference(),
            Self::Pattern(PatternError::Axis(axis))
            | Self::Datum(DatumError::Axis(axis))
            | Self::Coil(CoilError::Axis(axis)) => axis.lost_reference(),
            Self::Profile(profile) => profile.lost_reference(),
            _ => false,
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
            Self::Chamfer(
                ChamferError::TooLarge { edge, .. }
                | ChamferError::Meets { edge, .. }
                | ChamferError::NarrowFace { edge, .. }
                | ChamferError::MissingSide { edge }
                | ChamferError::AngleTooWide { edge, .. }
                | ChamferError::Corner(Corner { edge, .. })
                | ChamferError::Touched(Corner { edge, .. }),
            ) => edge.0,
            _ => None,
        }
    }

    /// The place among a fillet's sets of the one the error names.
    #[must_use]
    pub const fn fillet_set(&self) -> Option<usize> {
        match self {
            Self::FilletSet { set, .. } => Some(*set),
            _ => None,
        }
    }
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
    /// The corner lies at an edge of the body.
    #[error("The path turns at a corner. Round the corner with a Fillet first, or pick edges that join without one.")]
    EdgeCorner,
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
        feature => format!("The sketch of this {feature} was deleted. Pick other regions."),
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

/// Why an extrude, revolve, sweep or loft could not be applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ProfileError {
    #[error("{}", missing_sketch(*.0))]
    MissingSketch(ProfileFeature),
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
    #[error("The profile needs a diameter above 0. Enter a larger one.")]
    ZeroDiameter,
    #[error(
        "The tube needs a wall above 0. Enter a thicker wall, or uncheck Hollow for a full rod."
    )]
    ZeroWall,
    #[error("The wall leaves no room inside the tube. Enter a wall below half the diameter, or uncheck Hollow for a full rod.")]
    WallFillsTube,
    #[error("The sweep has no volume. The profile must sit on the start of the path, across it.")]
    SweepFlat,
    #[error(
        "The sweep has no volume. Its path stops at a corner, so round the corner with an arc or pick the curves that start at the profile."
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
    #[error("The sketch or a curve of the centerline was deleted. Pick the centerline again.")]
    MissingCenterline,
    #[error("The centerline curves don't join end to end. Pick curves that form one chain.")]
    CenterlineWire,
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

    /// The length in `unit`, rounded down to two significant digits, so a size that builds in
    /// millimeters still does.
    #[must_use]
    fn text(self, unit: LengthUnit) -> String {
        let value = self.to_mm() / unit.millimeters();
        let digits = (1.0 - value.log10().floor()).clamp(0.0, 9.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let digits = digits as usize;
        let scale = (0..digits).fold(1.0, |scale, _| scale * 10.0);
        // The nudge keeps a value already on two digits from dropping a step through float division.
        let scaled = value * scale;
        let value = (scaled + 1e-6).floor() / scale;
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
        f.write_str(&self.text(LengthUnit::Millimeter))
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
            | Self::Corner(Corner { edge, .. })
            | Self::Touched(Corner { edge, .. }) => edge.0,
            _ => None,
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
    #[error("A reference edge is no longer in the model. Pick it again.")]
    MissingEdge,
    #[error("A reference edge is not straight. Pick a straight edge.")]
    CurvedEdge,
    #[error("A reference edge points into the face. Pick an edge along it.")]
    EdgeIntoFace,
    #[error("The reference edges are parallel. Pick edges that cross.")]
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
    #[error("A picked feature is no longer before the pattern. Pick the features again.")]
    MissingSource,
    #[error("A picked feature was deleted. Pick the features again.")]
    DeletedSource,
    #[error("A picked body is no longer in the model. Pick the bodies again.")]
    MissingBody,
    #[error("The picked features add or remove nothing to copy. Pick other features.")]
    NoMaterial,
    #[error("Enter a count of 2 or more.")]
    Count,
    #[error("Enter a count of {MAX_COUNT} or less.")]
    TooMany,
    #[error(transparent)]
    Plane(#[from] PlaneError),
    #[error(transparent)]
    Axis(#[from] AxisError),
    #[error("The pattern copies could not be placed. Try another axis or spacing.")]
    Transform,
    #[error(
        "The pattern copies could not be combined with the body. Try another spacing or count."
    )]
    Boolean,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ImportError {
    #[error("The imported file is missing from this project.")]
    MissingFile,
    #[error("The imported file is not a readable STEP file.")]
    Unreadable,
    #[error("The imported file holds no solids. Import another STEP file.")]
    NoSolids,
    #[error("The imported solids could not be copied. Import the file again.")]
    Kernel,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum CombineError {
    #[error("The target body is no longer in the model. Pick it again.")]
    MissingTarget,
    #[error("A tool body is no longer in the model. Pick the tools again.")]
    MissingTool,
    #[error(
        "This cut would remove the whole target. Pick other tools, or delete the target instead."
    )]
    RemovesTarget,
    #[error(
        "The tools don't overlap the target, so nothing would be left. Pick tools that overlap it."
    )]
    NothingLeft,
    #[error("The bodies could not be combined. Try a slightly different size or position.")]
    Boolean,
    #[error(
        "Each tool overlaps the target, but no part of it lies in all of them, so nothing would be left. Pick tools that overlap each other inside the target."
    )]
    NoCommonPart,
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

/// Why picked faces could not be thickened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ThickenError {
    #[error("Thicken needs a body. Make a body first.")]
    NoBody,
    #[error("A picked face is no longer in the model. Pick the faces again.")]
    MissingFace,
    #[error("A picked cone ends in a point and can't be thickened. Pick faces without a point.")]
    Tip,
    #[error("A picked face curves with a radius of {0} on that side. Enter a smaller thickness.")]
    TooTight(Length),
    #[error("The thickness is too small to build. Enter at least 0.001 mm.")]
    TooThin,
    #[error("The thickness is too large for these faces, since the walls would cross. Enter a smaller thickness.")]
    TooThick,
    #[error("These faces can't be thickened together. Pick fewer faces, or round the sharp edges between them first.")]
    Kernel,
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

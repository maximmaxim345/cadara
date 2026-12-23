use crate::expression::{ExpressionError, LengthUnit, Units};
use crate::operation::open_chain::ChainError;
use crate::operation::sketch::ComputeRegionsError;
use crate::persistent_data::ModelingTransaction;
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
            (None, WalkError::ContourFlange(error)) => error.text(units.length),
            (None, WalkError::Flange(error)) => error.text(units.length),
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
    /// Keeps what the walk did so it no longer warns, when that is possible.
    pub accept: Option<ModelingTransaction>,
    /// A failure naming the input that picking again repairs.
    pub pick_again: Option<WalkError>,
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
    #[error(transparent)]
    Chamfer(#[from] ChamferError),
    #[error(transparent)]
    Shell(#[from] ShellError),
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
    Halted(#[from] crate::inputs::Halt),
    #[error(transparent)]
    ContourFlange(#[from] ContourFlangeError),
    #[error(transparent)]
    Flange(#[from] FlangeError),
    /// A sketch the step builds from failed, so it gave nothing to build from.
    #[error("{input} failed, so {step} can't build.")]
    InputFailed {
        input: String,
        step: String,
        /// The error the step would show if the sketch were missing, naming the field it fills.
        missing: ProfileError,
    },
}

impl WalkError {
    /// The place among the step's picked edges of the edge the error names.
    #[must_use]
    pub const fn named_edge(&self) -> Option<usize> {
        match self {
            Self::Fillet(
                FilletError::TooLarge { edge, .. }
                | FilletError::Meets { edge, .. }
                | FilletError::NarrowFace { edge, .. }
                | FilletError::Corner(Corner { edge, .. }),
            )
            | Self::Chamfer(
                ChamferError::TooLarge { edge, .. }
                | ChamferError::Meets { edge, .. }
                | ChamferError::NarrowFace { edge, .. }
                | ChamferError::Corner(Corner { edge, .. }),
            )
            | Self::Flange(FlangeError::Edge { edge, .. } | FlangeError::Meet { edge, .. }) => {
                edge.0
            }
            _ => None,
        }
    }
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
}

/// Why a model edge can't be projected into a sketch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ProjectionError {
    #[error("This edge projects to a curve that is not a line, circle or arc, which a sketch can't hold.")]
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
    ContourFlange,
}

impl std::fmt::Display for ProfileFeature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Extrude => "extrude",
            Self::Revolve => "revolve",
            Self::Sweep => "sweep",
            Self::Loft => "loft",
            Self::Coil => "coil",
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
}

fn missing_sketch(feature: ProfileFeature) -> String {
    match feature {
        ProfileFeature::Loft => {
            "A sketch of this loft was deleted. Pick the sections again.".into()
        }
        feature => format!("The sketch of this {feature} was deleted. Pick other regions."),
    }
}

/// Why an extrude, revolve, sweep or loft could not be applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ProfileError {
    #[error("{}", missing_sketch(*.0))]
    MissingSketch(ProfileFeature),
    #[error("A picked region is no longer in its sketch. Pick the regions again.")]
    MissingRegion(ProfileFeature),
    #[error("The sketch has no closed regions to {0}. Draw a closed shape in it.")]
    NoRegions(ProfileFeature),
    #[error("A picked face is no longer in the model. Pick the faces again.")]
    MissingFace,
    #[error(transparent)]
    Extent(#[from] ExtentError),
    #[error("The angle is 0. Enter another angle.")]
    ZeroAngle,
    #[error(transparent)]
    Axis(#[from] AxisError),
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
    #[error("The sketch or a curve of the contour flange was deleted. Pick the curve again.")]
    MissingFlangeCurve,
}

/// A length the user can type, held in whole nanometres and shown rounded to two significant digits.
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
}

impl Length {
    /// The length in `unit`, rounded to two significant digits.
    fn about(self, unit: LengthUnit) -> String {
        self.rounded(unit, f64::round)
    }

    /// The length in `unit`, rounded up to two significant digits, so the size it names is enough.
    fn enough(self, unit: LengthUnit) -> String {
        // The nudge keeps a value already on two digits from rising a step through float division.
        self.rounded(unit, |scaled| (scaled - 1e-6).ceil())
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

/// Where a fillet or chamfer that reaches a corner it can't end at runs into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Corner {
    pub edge: PickedEdge,
    /// The corner lies on the edges running smoothly on from the picked edge, which the feature follows.
    pub on_chain: bool,
}

impl Corner {
    fn describe(&self, feature: &str) -> String {
        let place = if self.on_chain {
            format!("the chain of edges running smoothly on from {}", self.edge)
        } else {
            self.edge.to_string()
        };
        format!(
            "The {feature} can't end at the corner where {place} meets other edges. Pick the edges that meet it there too."
        )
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
    #[error(
        "The fillet is larger than the face beside {edge} allows. Try a radius of {builds} or less."
    )]
    TooLarge { edge: PickedEdge, builds: Length },
    #[error(
        "The face beside {edge} is only {width} wide, too narrow to round. Change the steps that made that face so it goes away, or pick other edges."
    )]
    NarrowFace { edge: PickedEdge, width: Length },
    #[error("{}", .0.describe("fillet"))]
    Corner(Corner),
    #[error(
        "The fillets on {edge} and {other} meet across the face between them. Try a radius of {builds} or less."
    )]
    Meets {
        edge: PickedEdge,
        other: PickedEdge,
        builds: Length,
    },
    #[error("The fillet could not be built with this radius. Try a radius of {builds} or less.")]
    Smaller { builds: Length },
    #[error("The fillet could not be built on these edges. Try a smaller radius, or fewer edges at once.")]
    Kernel,
    #[error("The fillet could not be built on this edge. Try a smaller radius.")]
    KernelOnEdge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ChamferError {
    #[error("The picked edges are no longer in the model. Pick the edges again.")]
    MissingTarget,
    #[error(
        "Every picked edge joins its faces smoothly, so there is no corner to cut. Pick a sharp edge instead."
    )]
    SmoothEdge,
    #[error(
        "The chamfer is larger than the face beside {edge} allows. Try a distance of {builds} or less."
    )]
    TooLarge { edge: PickedEdge, builds: Length },
    #[error(
        "The face beside {edge} is only {width} wide, too narrow to cut. Change the steps that made that face so it goes away, or pick other edges."
    )]
    NarrowFace { edge: PickedEdge, width: Length },
    #[error("{}", .0.describe("chamfer"))]
    Corner(Corner),
    #[error(
        "The chamfers on {edge} and {other} meet across the face between them. Try a distance of {builds} or less."
    )]
    Meets {
        edge: PickedEdge,
        other: PickedEdge,
        builds: Length,
    },
    #[error(
        "The chamfer could not be built with this distance. Try a distance of {builds} or less."
    )]
    Smaller { builds: Length },
    #[error(
        "The chamfer could not be built on these edges. Try a smaller distance, or fewer edges at once."
    )]
    Kernel,
    #[error("The chamfer could not be built on this edge. Try a smaller distance.")]
    KernelOnEdge,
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
    #[error("The shell failed for this body. Try a smaller thickness or other faces.")]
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
    #[error("The end face is not flat. Pick a flat face.")]
    CurvedEndFace,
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
    #[error("The counterbore must be shallower than the hole. Enter a smaller counterbore depth.")]
    BoreTooDeep,
    #[error("The countersink must be wider than the hole. Enter a larger countersink diameter.")]
    SinkTooNarrow,
    #[error("The hole would remove the whole body. Enter a smaller diameter or move the hole.")]
    RemovesBody,
    #[error("The countersink must be shallower than the hole. Enter a smaller countersink diameter or a larger angle.")]
    SinkTooDeep,
}

/// Why a datum plane at an angle or midway does not build.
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

impl From<ChainError> for ContourFlangeError {
    fn from(error: ChainError) -> Self {
        match error {
            ChainError::Gap => Self::Gap,
            ChainError::Closed => Self::Closed,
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

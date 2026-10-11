use crate::expression::ExpressionError;
use crate::operation::insert::InsertError;
use crate::operation::sketch::ComputeRegionsError;
use crate::persistent_data::ModelingTransaction;
use crate::snap::SnapError;
use uuid::Uuid;

/// A step that could not be applied. The walk skips it and continues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepError {
    pub step: Uuid,
    pub error: WalkError,
}

/// A step that applied but likely not as meant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepWarning {
    pub step: Uuid,
    pub message: String,
    /// Keeps what the walk did so it no longer warns, when that is possible.
    pub accept: Option<ModelingTransaction>,
}

/// Which reselect flow repairs a broken reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairTransactionHint {
    FilletTarget,
    ChamferTarget,
    ShellFaces,
    SketchPlaneFace,
    ExtrudeUpToFace,
    ExtrudeRegions,
    ProjectedEdge,
    JointSnap,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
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
    Insert(#[from] InsertError),
    #[error(transparent)]
    Joint(#[from] JointError),
    #[error(transparent)]
    Move(#[from] MoveError),
    #[error(transparent)]
    Import(#[from] ImportError),
}

impl WalkError {
    /// The reselect flow that repairs this error, `None` when reselecting can't.
    #[must_use]
    pub const fn repair(&self) -> Option<RepairTransactionHint> {
        match self {
            Self::Sketch(SketchError::Plane(PlaneError::MissingFace)) => {
                Some(RepairTransactionHint::SketchPlaneFace)
            }
            Self::Sketch(SketchError::MissingProjectedEdge) => {
                Some(RepairTransactionHint::ProjectedEdge)
            }
            Self::Profile(ProfileError::MissingRegion(_) | ProfileError::MissingFace) => {
                Some(RepairTransactionHint::ExtrudeRegions)
            }
            Self::Profile(ProfileError::Extent(
                ExtentError::MissingEndFace | ExtentError::EndFaceOnSketchPlane,
            )) => Some(RepairTransactionHint::ExtrudeUpToFace),
            Self::Fillet(FilletError::MissingTarget) => Some(RepairTransactionHint::FilletTarget),
            Self::Chamfer(ChamferError::MissingTarget) => {
                Some(RepairTransactionHint::ChamferTarget)
            }
            Self::Shell(ShellError::MissingFace) => Some(RepairTransactionHint::ShellFaces),
            Self::Joint(JointError::Snap(_)) => Some(RepairTransactionHint::JointSnap),
            _ => None,
        }
    }
}

/// Why a typed input does not evaluate.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InputError {
    #[error("{label}: {error}")]
    Expression {
        label: &'static str,
        error: ExpressionError,
    },
    #[error("{label}: {hint}")]
    OutOfRange {
        label: &'static str,
        hint: &'static str,
    },
}

/// Why a sketch plane does not resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PlaneError {
    #[error("The datum plane this plane is based on does not exist.")]
    MissingDatum,
    #[error("A sketch plane face reference could not be resolved after rebuilding.")]
    MissingFace,
}

/// Why a rotation or direction axis does not resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AxisError {
    #[error(transparent)]
    Plane(#[from] PlaneError),
    #[error("The axis references a datum plane that does not exist.")]
    MissingDatum,
    #[error("The axis references a sketch that does not exist.")]
    MissingSketch,
    #[error("The axis line is not in the sketch.")]
    MissingLine,
    #[error("The axis line is degenerate.")]
    DegenerateLine,
    #[error("The axis edge could not be resolved.")]
    MissingEdge,
}

/// Why an extent does not resolve to distances.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ExtentError {
    #[error("The depth is zero.")]
    Zero,
    #[error("A through-all extent has no body to pass through.")]
    NoBodyToPass,
    #[error("The extrude end face could not be resolved after rebuilding.")]
    MissingEndFace,
    #[error("The extrude end face lies on the sketch plane.")]
    EndFaceOnSketchPlane,
    #[error("An up-to-next extent has no body to reach.")]
    NoBodyToReach,
    #[error("An up-to-next extent does not hit the body along the normal.")]
    NoHit,
}

/// Why the regions of a sketch could not be built or projected into.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SketchError {
    #[error(transparent)]
    Plane(#[from] PlaneError),
    #[error(transparent)]
    Regions(#[from] ComputeRegionsError),
    #[error("A projected edge reference could not be resolved after rebuilding.")]
    MissingProjectedEdge,
    #[error(transparent)]
    Projection(#[from] ProjectionError),
    #[error("The sketch constraints no longer solve with its projected geometry.")]
    ProjectionsUnsolved,
    #[error("The sketch constraints do not solve with these dimension values.")]
    Unsolved,
}

/// Why a model edge can't be projected into a sketch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ProjectionError {
    #[error("Only straight edges and circles parallel to the sketch plane can be projected.")]
    Unsupported,
}

/// A feature that turns sketch profiles into a tool solid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileFeature {
    Extrude,
    Revolve,
    Sweep,
    Loft,
}

impl std::fmt::Display for ProfileFeature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Extrude => "extrude",
            Self::Revolve => "revolve",
            Self::Sweep => "sweep",
            Self::Loft => "loft",
        })
    }
}

/// Why an extrude, revolve, sweep or loft could not be applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ProfileError {
    #[error("The {0} references a sketch step that does not exist.")]
    MissingSketch(ProfileFeature),
    #[error("A region of the {0} could not be found after rebuilding.")]
    MissingRegion(ProfileFeature),
    #[error("The {0} has no sketch regions.")]
    NoRegions(ProfileFeature),
    #[error("An extrude face could not be found after rebuilding.")]
    MissingFace,
    #[error("An up-to-next extrude needs sketch regions.")]
    UpToNextOnFaces,
    #[error(transparent)]
    Extent(#[from] ExtentError),
    #[error("The revolve angle is zero.")]
    ZeroAngle,
    #[error(transparent)]
    Axis(#[from] AxisError),
    #[error("The sweep path sketch does not exist.")]
    MissingPathSketch,
    #[error("The sweep path entity is not in the path sketch.")]
    MissingPath,
    #[error("The sweep path could not form a spine wire.")]
    PathWire,
    #[error("Each loft section sketch must contain exactly one region.")]
    LoftSection,
    #[error("The loft sections are incompatible or failed in the kernel.")]
    LoftSections,
    #[error("The {0} failed in the kernel.")]
    Kernel(ProfileFeature),
    #[error("The {0} boolean failed in the kernel.")]
    Boolean(ProfileFeature),
    #[error("A subtract {0} has no body to cut from.")]
    NoBody(ProfileFeature),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FilletError {
    #[error("A fillet reference could not be resolved after rebuilding.")]
    MissingTarget,
    #[error("The fillet failed in the kernel.")]
    Kernel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ChamferError {
    #[error("A chamfer reference could not be resolved after rebuilding.")]
    MissingTarget,
    #[error("The chamfer failed in the kernel.")]
    Kernel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ShellError {
    #[error("A shell has no body to hollow.")]
    NoBody,
    #[error("A shell reference could not be resolved after rebuilding.")]
    MissingFace,
    #[error("The walls are too thick for this body. Try a smaller thickness.")]
    TooThick,
    #[error("The shell failed for this body. Try a smaller thickness or other faces.")]
    Kernel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HoleError {
    #[error("A hole has no body to cut from.")]
    NoBody,
    #[error(transparent)]
    Plane(#[from] PlaneError),
    #[error(transparent)]
    Extent(#[from] ExtentError),
    #[error("The hole cut failed in the kernel.")]
    Kernel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PatternError {
    #[error("A pattern source step does not exist before the pattern.")]
    MissingSource,
    #[error("The pattern source steps changed no material.")]
    NoMaterial,
    #[error("Pattern count must be at least two.")]
    Count,
    #[error(transparent)]
    Plane(#[from] PlaneError),
    #[error(transparent)]
    Axis(#[from] AxisError),
    #[error("The pattern direction is degenerate.")]
    DegenerateDirection,
    #[error("The pattern transform failed in the kernel.")]
    Transform,
    #[error("The pattern boolean failed in the kernel.")]
    Boolean,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JointError {
    #[error("Both snaps of this joint are on the same part.")]
    SamePart,
    #[error("The part this joint uses is not inserted before it.")]
    NotInserted,
    #[error(transparent)]
    Snap(#[from] SnapError),
    #[error("Both parts are grounded, so the joint can't move either.")]
    BothGrounded,
    #[error("This joint conflicts with {0}.")]
    Conflict(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MoveError {
    #[error("The body to move is no longer in the model.")]
    MissingBody,
    #[error("Moving the body failed in the kernel.")]
    Kernel,
}

/// Why an import step brings in no solids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    #[error("The imported file is missing from this project.")]
    MissingFile,
    #[error("The imported file is not a readable STEP file.")]
    Unreadable,
    #[error("The imported file contains no solids.")]
    NoSolids,
}

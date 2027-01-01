//! Part edits use the units of the model, independent of document settings.
//!
//! A body reference names its creating step, which must identify exactly one
//! whole body in the current Part. Each new feature returns its own step ID.
use super::datum::{self, Datum, DatumInput, DatumKind};
use super::sketch_edit::{coordinate, length, text, Plane, Target};
use super::{given, Exposure, Selection, SelectionKind};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod inputs;
mod materials;
mod options;
mod planes;
mod sheets;
mod solids;
pub use inputs::{EdgeDistance, HoleEnd, HoleFit, HoleHead, HolePlace, HoleShape, HoleStandard};
pub use materials::{MaterialValues, MAX_DENSITY_KG_M3};
pub use options::{ChamferSecond, ExtrudeEnd, FilletSet, MAX_FILLET_SETS};
pub use planes::{AxisPick, Calibration, FaceMovement, MovePivot, PlanePick};
pub use sheets::{FlangePosition, Relief, WidthSide};
pub use solids::{CoilRise, CoilSection, GearCenter, GearForm, RibSide, ThreadForm, ThreadRun};

/// Number of instances including the source in one Part pattern.
pub const MAX_PATTERN_COUNT: u32 = 32;

/// The most bodies the tool steps of one Combine can stand for, as each can be a pattern of bodies.
pub const MAX_COMBINED: usize = MAX_SOLID_INPUTS * MAX_PATTERN_COUNT as usize;

/// A body is copied whole. A feature repeats its material change.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatternSource {
    Body,
    Feature,
}

/// Maximum number of distinct regions, openings or edges on one feature.
pub const MAX_PICKS: usize = 32;
/// The most centers or sketch points of one Hole.
pub const MAX_HOLES: usize = 64;

/// Maximum number of Loft sections, Sweep curves, Combine tools or bodies to scale together.
pub const MAX_SOLID_INPUTS: usize = 16;

/// Maximum number of faces one step may change, with those that come along with the picks.
pub const MAX_STEP_FACES: usize = 256;

// Aliases can resolve to the same step. Check uniqueness both on the
// supplied command and after substituting its document's step IDs.
fn solid_inputs(
    items: &mut [Target],
    minimum: usize,
    visit: impl FnMut(&mut Target) -> bool,
) -> bool {
    (minimum..=MAX_SOLID_INPUTS).contains(&items.len())
        && items.iter_mut().all(visit)
        && items
            .iter()
            .enumerate()
            .all(|(index, item)| !items[..index].contains(item))
}

/// Whether these numbers of a Move are in range and move something.
#[must_use]
pub fn moves(translation_mm: &[f64; 3], rotation_deg: &[f64; 3]) -> bool {
    let apart = |n: &f64| n.abs() >= 0.001;
    translation_mm.iter().copied().all(coordinate)
        && rotation_deg.iter().all(|n| n.abs() <= 360.)
        && translation_mm.iter().chain(rotation_deg).any(apart)
}

// Omission means the whole sketch. An explicit null must never fill a hole.
fn regions<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Vec<Selection>>, D::Error> {
    Vec::deserialize(input).map(Some)
}

/// Up to [`MAX_PICKS`] of one answer and one of `kinds`, each once.
pub(crate) fn picks(items: &[Selection], kinds: &[SelectionKind]) -> bool {
    (1..=MAX_PICKS).contains(&items.len())
        && items.iter().enumerate().all(|(index, pick)| {
            kinds.contains(&pick.kind)
                && pick.path.is_empty()
                && !pick.snapshot.is_nil()
                && !pick.document.is_nil()
                && !pick.id.is_nil()
                && pick.snapshot == items[0].snapshot
                && pick.document == items[0].document
                && !items[..index].iter().any(|other| other.id == pick.id)
        })
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Add,
    Subtract,
    NewBody,
}

/// A tube needs a bore wider than the kernel's zero-radius tolerance.
#[must_use]
pub fn valid_round(diameter_mm: f64, wall_mm: Option<f64>) -> bool {
    length(diameter_mm) && wall_mm.is_none_or(|wall| length(wall) && diameter_mm / 2. - wall > 1e-9)
}

crate::named::commands! { "kind",
/// Sweep a rod or tube centered on the path, or a separate sketch's closed regions.
pub enum SweepProfile {
    Round {
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        diameter_mm: f64,
        /// Omit for a solid rod. A tube wall must leave an open bore.
        #[serde(default, deserialize_with = "wall_mm")]
        #[cfg_attr(
            feature = "schema",
            schemars(with = "f64", default, range(min = 0.001))
        )]
        #[cfg_attr(feature = "schema", schemars(extend("exclusiveMaximum" = 500_000)))]
        wall_mm: Option<f64>,
    },
    Sketch {
        sketch: Target,
    },
}
}

// A solid rod omits the wall. A present field must be a number.
fn wall_mm<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<f64>, D::Error> {
    f64::deserialize(input).map(Some)
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombineMode {
    Add,
    Subtract,
    Intersect,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScaleCenter {
    Bodies,
    Origin,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    Z,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Mm,
    Deg,
    Scalar,
    Count,
    Percent,
    Turns,
}

crate::named::commands! { "kind",
/// The flat face of a sheet that stays where it is.
#[derive(Eq)]
pub enum FlatBase {
    /// The largest flat face of the body.
    Largest {},
    Face {
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::face"))]
        face: Selection,
    },
}
}

/// The unit a Part shows its lengths in.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthUnit {
    Mm,
    Cm,
    M,
    In,
}

/// The unit a Part shows its angles in.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AngleUnit {
    Deg,
    Rad,
}

crate::named::commands! {
/// One Part command without its fields.
Action, "action",
pub enum Edit {
    Extrude {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        sketch: Target,
        /// Omit for all regions. Otherwise use selections from geometry of this sketch.
        #[serde(default, deserialize_with = "regions")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::regions"))]
        regions: Option<Vec<Selection>>,
        mode: Mode,
        /// Give this or an end.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = -1_000_000, max = 1_000_000), transform = crate::schema::nonzero))]
        depth_mm: Option<f64>,
        #[serde(default)]
        symmetric: bool,
        /// Above 0 the sides lean out and the end is larger than the sketch, below 0 they lean in.
        #[serde(default)]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::taper))]
        taper_deg: f64,
        /// In place of a depth. An Extrude with an end is neither symmetric nor tapered.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "ExtrudeEnd", default))]
        end: Option<ExtrudeEnd>,
    },
    Revolve {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        sketch: Target,
        /// Omit for all regions. Otherwise use selections from geometry of this sketch.
        #[serde(default, deserialize_with = "regions")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::regions"))]
        regions: Option<Vec<Selection>>,
        mode: Mode,
        /// Give this or around.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "Axis", default))]
        axis: Option<Axis>,
        #[cfg_attr(feature = "schema", schemars(range(min = -360, max = 360), transform = crate::schema::signed_angle))]
        angle_deg: f64,
        #[serde(default)]
        symmetric: bool,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "AxisPick", default))]
        around: Option<AxisPick>,
        /// Also turns this far the other way. Leave it out to turn one way.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = -360, max = 360), transform = crate::schema::signed_angle))]
        second_angle_deg: Option<f64>,
    },
    LinearPattern {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[serde(deserialize_with = "crate::string_enum")]
        source: PatternSource,
        step: Target,
        #[serde(deserialize_with = "crate::string_enum")]
        axis: Axis,
        #[cfg_attr(feature = "schema", schemars(range(min = 2, max = 32)))]
        count: u32,
        /// The distance from the original to the last copy cannot exceed 1000000 mm.
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        spacing_mm: f64,
    },
    CircularPattern {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[serde(deserialize_with = "crate::string_enum")]
        source: PatternSource,
        step: Target,
        /// Give this or around.
        #[serde(default, deserialize_with = "crate::given_name")]
        #[cfg_attr(feature = "schema", schemars(with = "Axis", default))]
        axis: Option<Axis>,
        #[cfg_attr(feature = "schema", schemars(range(min = 2, max = 32)))]
        count: u32,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 360)))]
        angle_deg: f64,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "AxisPick", default))]
        around: Option<AxisPick>,
    },
    Mirror {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[serde(deserialize_with = "crate::string_enum")]
        source: PatternSource,
        step: Target,
        /// Give this or across.
        #[serde(default, deserialize_with = "crate::given_name")]
        #[cfg_attr(feature = "schema", schemars(with = "Plane", default))]
        plane: Option<Plane>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "PlanePick", default))]
        across: Option<PlanePick>,
    },
    Loft {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[cfg_attr(feature = "schema", schemars(length(min = 2, max = 16)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        sections: Vec<Target>,
        #[serde(deserialize_with = "crate::string_enum")]
        mode: Mode,
    },
    Sweep {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[serde(deserialize_with = "crate::string_enum")]
        mode: Mode,
        path_sketch: Target,
        /// Ordered, connected lines, arcs and splines of the path sketch.
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 16)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        path: Vec<Target>,
        profile: SweepProfile,
    },
    Combine {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        target_step: Target,
        /// Steps of one whole body each. A pattern of bodies stands for all its copies without the original.
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 16)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        tool_steps: Vec<Target>,
        #[serde(deserialize_with = "crate::string_enum")]
        mode: CombineMode,
        keep_tools: bool,
    },
    Move {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        body_step: Target,
        /// More bodies that move the same way, one step for each.
        #[serde(default)]
        #[cfg_attr(feature = "schema", schemars(length(max = 15)))]
        more_body_steps: Vec<Target>,
        /// Applied after the rotation. Omit to only turn.
        #[serde(default)]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        translation_mm: [f64; 3],
        /// Turns about X, then Y, then Z, along the axes of the Part through the pivot.
        #[serde(default)]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::turns))]
        rotation_deg: [f64; 3],
        /// What the rotation turns about. Omit for the middle of the box around all these bodies.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "MovePivot", default))]
        pivot: Option<MovePivot>,
    },
    Scale {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 16)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        body_steps: Vec<Target>,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1000)))]
        #[cfg_attr(feature = "schema", schemars(extend("not" = {"const":1})))]
        factor: f64,
        #[serde(deserialize_with = "crate::string_enum")]
        center: ScaleCenter,
    },
    ThroughHole {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        plane: Plane,
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::centers))]
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 64)))]
        centers_mm: Vec<[f64; 2]>,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        diameter_mm: f64,
    },
    Fillet {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::edges"))]
        edges: Vec<Selection>,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        radius_mm: f64,
        /// More edges with other radii in the same step.
        #[serde(default)]
        #[cfg_attr(feature = "schema", schemars(length(max = 8)))]
        more_sets: Vec<FilletSet>,
    },
    Chamfer {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::edges"))]
        edges: Vec<Selection>,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        distance_mm: f64,
        /// Omit for the same distance on both faces.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "ChamferSecond", default))]
        second: Option<ChamferSecond>,
        /// Swaps the faces of an uneven chamfer.
        #[serde(default)]
        flip: bool,
    },
    Shell {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::faces"))]
        faces: Vec<Selection>,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        thickness_mm: f64,
    },
    /// A reference plane, axis or point. inputs in order: `offset_plane` a
    /// plane, `angle_plane` a plane and a line along it, `midway_plane` and
    /// `planes_axis` two planes, `points_plane` three points, `line_and_point_plane`
    /// a line and a point, `tangent_plane` a cylindrical face and optionally the
    /// plane its angle starts at, `line_axis` a line, `points_axis` two points,
    /// point a point, `lines_point` two crossing lines, `line_and_plane_point` a
    /// line and a plane. It faces or runs up where the inputs leave that open.
    /// flip turns it around.
    Datum {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[serde(deserialize_with = "crate::string_enum")]
        kind: DatumKind,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 3)))]
        inputs: Vec<DatumInput>,
        /// Required for `offset_plane`.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = -1_000_000, max = 1_000_000)))]
        offset_mm: Option<f64>,
        /// Required for `angle_plane` and `tangent_plane`.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = -360, max = 360)))]
        angle_deg: Option<f64>,
        #[serde(default)]
        flip: bool,
    },
    /// Makes a datum from other inputs, given like those of a new one. What
    /// builds on it follows. It keeps the way it faced or ran, flip turns it
    /// around. Picks that a later step makes or moves are refused.
    EditDatum {
        step: Target,
        #[serde(deserialize_with = "crate::string_enum")]
        kind: DatumKind,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 3)))]
        inputs: Vec<DatumInput>,
        /// Omit to keep the offset and its formula.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = -1_000_000, max = 1_000_000)))]
        offset_mm: Option<f64>,
        /// Omit to keep the angle and its formula.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = -360, max = 360)))]
        angle_deg: Option<f64>,
        #[serde(default)]
        flip: bool,
    },
    /// Moves, turns, sizes or shows a reference image the person placed. Its
    /// file never changes. Give at least one field beside step.
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::image_change))]
    EditReferenceImage {
        step: Target,
        /// The center, in the coordinates of a sketch on the same plane.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = -1_000_000, max = 1_000_000)))]
        x_mm: Option<f64>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = -1_000_000, max = 1_000_000)))]
        y_mm: Option<f64>,
        /// From the X axis of the plane toward its Y axis.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = -360, max = 360)))]
        rotation_deg: Option<f64>,
        /// The height follows.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        width_mm: Option<f64>,
        /// 100 is opaque.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0, max = 100)))]
        opacity_percent: Option<f64>,
        /// Mirrored left to right.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "bool", default))]
        flipped: Option<bool>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "PlanePick", default))]
        plane: Option<PlanePick>,
        /// Sizes the image so that two of its points are this far apart. The first stays where
        /// it is, after a turn or a flip of the same edit.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "Calibration", default))]
        calibrate: Option<Calibration>,
        /// Also gives up the formulas of the numbers that change.
        #[serde(default)]
        replace_expression: bool,
    },
    Number {
        step: Target,
        field: Field,
        unit: Unit,
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))]
        value: f64,
        #[serde(default)]
        replace_expression: bool,
    },
    Expression {
        step: Target,
        field: Field,
        unit: Unit,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        expression: String,
    },
    Rename {
        step: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
    },
    Suppress {
        step: Target,
        suppressed: bool,
    },
    Remove {
        step: Target,
    },
    Reorder {
        step: Target,
        #[cfg_attr(feature = "schema", schemars(with = "Target", default))]
        before: Option<Target>,
    },
    Group {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 256)))]
        steps: Vec<Target>,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
    },
    Ungroup {
        folder: Target,
    },
    RenameFolder {
        folder: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
    },
    /// Puts one step into a folder, first when it comes from above and last
    /// when it comes from below. It leaves the folder it was in.
    JoinFolder {
        step: Target,
        folder: Target,
    },
    /// Takes one step out of its folder. The first step stays above the
    /// folder, any other goes below it.
    LeaveFolder {
        step: Target,
    },
    /// Moves a folder with all its steps before a step outside of it. Omit
    /// before for the end.
    MoveFolder {
        folder: Target,
        #[cfg_attr(feature = "schema", schemars(with = "Target", default))]
        before: Option<Target>,
    },
    AddParameter {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        expression: String,
    },
    EditParameter {
        parameter: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        expression: String,
    },
    RenameParameter {
        parameter: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
    },
    RemoveParameter {
        parameter: Target,
    },
    /// Shows the numbers of the Part in other units. No size changes, and
    /// commands keep reading millimeters and degrees.
    SetUnits {
        #[serde(deserialize_with = "crate::string_enum")]
        length: LengthUnit,
        #[serde(deserialize_with = "crate::string_enum")]
        angle: AngleUnit,
    },
    /// Saves how one body of bent sheet is laid flat. Give a K factor, a base
    /// or both, the other one stays.
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::flat_pattern))]
    SetFlatPattern {
        body_step: Target,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0, max = 1)))]
        k_factor: Option<f64>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "FlatBase", default))]
        base: Option<FlatBase>,
    },
    /// Names one body, as the Parts panel shows it.
    RenameBody {
        body_step: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
    },
    /// Gives bodies a material the project has. Read their IDs with inspect
    /// section materials, or name the output of an earlier material command.
    SetMaterial {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 16)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        body_steps: Vec<Target>,
        material: Target,
    },
    /// Adds a material to the project, which all its documents share.
    AddMaterial {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        /// sRGB. Omit for light gray.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "String", default, regex(pattern = "^#[0-9a-fA-F]{6}$")))]
        color: Option<String>,
        /// 1 for bare metal, 0 for anything else.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0, max = 1)))]
        metalness: Option<f64>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0, max = 1)))]
        roughness: Option<f64>,
        /// 0 for unknown.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0, max = 50_000)))]
        density_kg_m3: Option<f64>,
    },
    /// Puts a built in material into the project, or a deleted one back.
    UseMaterial { material: Uuid },
    /// Changes a material wherever the project uses it.
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::material_change))]
    EditMaterial {
        material: Target,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "String", default, length(min = 1, max = 1024)))]
        name: Option<String>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "String", default, regex(pattern = "^#[0-9a-fA-F]{6}$")))]
        color: Option<String>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0, max = 1)))]
        metalness: Option<f64>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0, max = 1)))]
        roughness: Option<f64>,
        /// 0 for unknown.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0, max = 50_000)))]
        density_kg_m3: Option<f64>,
    },
    /// Takes a material out of the project and off every body that has it.
    DeleteMaterial { material: Target },
    /// Leaves bodies without a material, also ones cut off a body that has one.
    RemoveMaterial {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 16)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        body_steps: Vec<Target>,
    },
    Hole {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        place: HolePlace,
        shape: HoleShape,
        /// Omit for the head of its size, else none.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "HoleHead", default))]
        head: Option<HoleHead>,
        end: HoleEnd,
        /// Drills out of the face instead of into it.
        #[serde(default)]
        flip: bool,
    },
    DeleteFace {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::faces"))]
        faces: Vec<Selection>,
        /// Also takes the other faces of the hole, pocket or boss of the pick. Only with one pick.
        #[serde(default)]
        connected: bool,
    },
    OffsetFace {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        /// The faces these run smoothly into come along.
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::faces"))]
        faces: Vec<Selection>,
        /// Out of the body, negative into it.
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))]
        offset_mm: f64,
    },
    MoveFace {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::faces"))]
        faces: Vec<Selection>,
        /// Also takes the other faces of the hole, pocket or boss of the pick. Only with one pick.
        #[serde(default)]
        connected: bool,
        movement: FaceMovement,
    },
    Draft {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::faces"))]
        faces: Vec<Selection>,
        /// Keeps its outline. The faces narrow the body the way it faces.
        neutral: PlanePick,
        /// Negative widens the body.
        #[cfg_attr(feature = "schema", schemars(range(min = -89, max = 89)))]
        angle_deg: f64,
        #[serde(default)]
        flip: bool,
    },
    Thicken {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::faces"))]
        faces: Vec<Selection>,
        #[serde(deserialize_with = "crate::string_enum")]
        mode: Mode,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        thickness_mm: f64,
        /// Grows into the body instead of out of it.
        #[serde(default)]
        inside: bool,
    },
    Split {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        /// The steps that create the bodies to cut.
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 16)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        body_steps: Vec<Target>,
        /// A face cuts along its whole surface, also a round one.
        by: PlanePick,
    },
    Rib {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        sketch: Target,
        /// One curve of an open chain, which comes along to its ends.
        curve: Target,
        /// Omit for a tenth of the length of the chain.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        thickness_mm: Option<f64>,
        #[serde(default, deserialize_with = "crate::string_enum")]
        side: RibSide,
        /// Fills the other side of the chain than the one the body lies nearer on.
        #[serde(default)]
        flip: bool,
    },
    Coil {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[serde(deserialize_with = "crate::string_enum")]
        mode: Mode,
        axis: AxisPick,
        section: CoilSection,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 100)))]
        revolutions: f64,
        rise: CoilRise,
        /// Winds along the axis the other way.
        #[serde(default)]
        flip: bool,
    },
    Thread {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        /// Round faces, each a rod or a hole.
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::faces"))]
        faces: Vec<Selection>,
        /// Omit for the one that fits the first face.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "ThreadForm", default))]
        form: Option<ThreadForm>,
        /// Omit for the one that suits its form.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "ThreadRun", default))]
        run: Option<ThreadRun>,
        /// Moves the thread away from its partner. Omit for what prints well.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0, max = 1_000_000)))]
        play_mm: Option<f64>,
        #[serde(default)]
        left_handed: bool,
        /// Starts at the other end of the faces.
        #[serde(default)]
        flip: bool,
    },
    Gear {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        /// Keeps it a body of its own instead of joining it.
        #[serde(default)]
        new_body: bool,
        center: GearCenter,
        form: GearForm,
        /// A ring needs more.
        #[cfg_attr(feature = "schema", schemars(range(min = 8, max = 200)))]
        teeth: u32,
        /// The pitch diameter over the number of teeth.
        #[cfg_attr(feature = "schema", schemars(range(min = 0.5, max = 20)))]
        module_mm: f64,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        width_mm: f64,
        /// Between the teeth of two gears.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0, max = 1_000_000)))]
        play_mm: Option<f64>,
        #[serde(default)]
        #[cfg_attr(feature = "schema", schemars(range(min = -360, max = 360)))]
        turn_deg: f64,
    },
    Lid {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        /// A flat face around the opening of a hollow body, or one of its edges.
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::shape"))]
        rim: Selection,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        thickness_mm: Option<f64>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        lip_height_mm: Option<f64>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        lip_thickness_mm: Option<f64>,
        /// Between the lip and the wall.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0, max = 1_000_000)))]
        gap_mm: Option<f64>,
        /// Adds a ridge this high to the lip that snaps into the body.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        snap_mm: Option<f64>,
    },
    ContourFlange {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[serde(deserialize_with = "crate::string_enum")]
        mode: Mode,
        sketch: Target,
        /// One curve of the open chain the outside of the sheet follows.
        curve: Target,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        width_mm: f64,
        #[serde(default, deserialize_with = "crate::string_enum")]
        side: WidthSide,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        thickness_mm: Option<f64>,
        /// Inside the bends.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        bend_radius_mm: Option<f64>,
        /// Lays the sheet on the other side of the chain.
        #[serde(default)]
        flip: bool,
    },
    Flange {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        /// Straight edges of a sheet, on the side it bends to.
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::edges"))]
        edges: Vec<Selection>,
        #[cfg_attr(feature = "schema", schemars(range(min = 0.001, max = 1_000_000)))]
        length_mm: f64,
        /// Omit for 90.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 2, max = 170)))]
        angle_deg: Option<f64>,
        /// Inside the bend.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        bend_radius_mm: Option<f64>,
        #[serde(default, deserialize_with = "crate::string_enum")]
        position: FlangePosition,
        /// Leaves the start of each edge free.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0, max = 1_000_000)))]
        start_inset_mm: Option<f64>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0, max = 1_000_000)))]
        end_inset_mm: Option<f64>,
        /// Beside a bend with an inset. Omit for square.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "Relief", default))]
        relief: Option<Relief>,
        /// Between two flanges that meet at a corner.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        corner_gap_mm: Option<f64>,
    },
    ConvertToSheet {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        /// The flat face of the wall that stays in place.
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::face"))]
        face: Selection,
        /// The edges between two walls to bend, all others are ripped. Omit for those that bend best.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::edges", default))]
        bends: Option<Vec<Selection>>,
        /// Inside the bends.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        bend_radius_mm: Option<f64>,
        /// Between ripped walls.
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        corner_gap_mm: Option<f64>,
        #[serde(default, deserialize_with = "given")]
        #[cfg_attr(feature = "schema", schemars(with = "f64", default, range(min = 0.001, max = 1_000_000)))]
        relief_mm: Option<f64>,
    },
}
}

impl Action {
    /// Every command states here whether an assistant may call it.
    #[must_use]
    pub const fn exposure(self) -> Exposure {
        match self {
            Self::Extrude
            | Self::Revolve
            | Self::LinearPattern
            | Self::CircularPattern
            | Self::Mirror
            | Self::Loft
            | Self::Sweep
            | Self::Combine
            | Self::Move
            | Self::Scale
            | Self::ThroughHole
            | Self::Fillet
            | Self::Chamfer
            | Self::Shell
            | Self::Datum
            | Self::EditDatum
            | Self::EditReferenceImage
            | Self::Number
            | Self::Expression
            | Self::Rename
            | Self::Suppress
            | Self::Remove
            | Self::Reorder
            | Self::Group
            | Self::Ungroup
            | Self::RenameFolder
            | Self::JoinFolder
            | Self::LeaveFolder
            | Self::MoveFolder
            | Self::AddParameter
            | Self::EditParameter
            | Self::RenameParameter
            | Self::RemoveParameter
            | Self::SetUnits
            | Self::SetFlatPattern
            | Self::RenameBody
            | Self::SetMaterial
            | Self::RemoveMaterial
            | Self::AddMaterial
            | Self::UseMaterial
            | Self::EditMaterial
            | Self::DeleteMaterial
            | Self::Hole
            | Self::DeleteFace
            | Self::OffsetFace
            | Self::MoveFace
            | Self::Draft
            | Self::Thicken
            | Self::Split
            | Self::Rib
            | Self::Coil
            | Self::Thread
            | Self::Gear
            | Self::Lid
            | Self::ContourFlange
            | Self::Flange
            | Self::ConvertToSheet => Exposure::Open,
        }
    }
}

impl Edit {
    /// Copies including the original. Verify the immediate build before
    /// another edit can consume or transform the new geometry.
    #[must_use]
    pub const fn pattern_count(&self) -> Option<u32> {
        match self {
            Self::LinearPattern { count, .. } | Self::CircularPattern { count, .. } => Some(*count),
            Self::Mirror { .. } => Some(2),
            _ => None,
        }
    }

    /// Every pick of the command, whatever input it is for.
    #[must_use]
    pub fn selections(&self) -> Vec<&Selection> {
        match self {
            Self::Extrude { regions, end, .. } => {
                let end = end.as_ref().and_then(ExtrudeEnd::selection);
                regions.iter().flatten().chain(end).collect()
            }
            Self::Revolve {
                regions, around, ..
            } => {
                let axis = around.as_ref().and_then(AxisPick::selection);
                regions.iter().flatten().chain(axis).collect()
            }
            Self::Fillet {
                edges, more_sets, ..
            } => {
                let more = more_sets.iter().flat_map(|set| &set.edges);
                edges.iter().chain(more).collect()
            }
            Self::Chamfer { edges, .. } | Self::Flange { edges, .. } => edges.iter().collect(),
            Self::Shell { faces, .. }
            | Self::DeleteFace { faces, .. }
            | Self::OffsetFace { faces, .. }
            | Self::Thicken { faces, .. }
            | Self::Thread { faces, .. } => faces.iter().collect(),
            Self::MoveFace {
                faces, movement, ..
            } => {
                let axis = movement.axis().and_then(AxisPick::selection);
                faces.iter().chain(axis).collect()
            }
            Self::Draft { faces, neutral, .. } => faces.iter().chain(neutral.selection()).collect(),
            Self::Datum { .. } | Self::EditDatum { .. } => {
                self.datum().map_or_default(Datum::selections)
            }
            Self::SetFlatPattern {
                base: Some(FlatBase::Face { face }),
                ..
            } => vec![face],
            Self::Hole { place, end, .. } => {
                let mut picks = place.selections();
                picks.extend(end.selection());
                picks
            }
            Self::CircularPattern {
                around: Some(axis), ..
            }
            | Self::Coil { axis, .. } => axis.selection().into_iter().collect(),
            Self::Mirror {
                across: Some(plane),
                ..
            }
            | Self::EditReferenceImage {
                plane: Some(plane), ..
            } => plane.selection().into_iter().collect(),
            Self::Split { by, .. } => by.selection().into_iter().collect(),
            Self::Gear { center, .. } => center.selection().into_iter().collect(),
            Self::Lid { rim, .. } => vec![rim],
            Self::ConvertToSheet { face, bends, .. } => std::iter::once(face)
                .chain(bends.iter().flatten())
                .collect(),
            Self::LinearPattern { .. }
            | Self::CircularPattern { .. }
            | Self::Mirror { .. }
            | Self::Loft { .. }
            | Self::Sweep { .. }
            | Self::Combine { .. }
            | Self::Move { .. }
            | Self::Scale { .. }
            | Self::ThroughHole { .. }
            | Self::EditReferenceImage { .. }
            | Self::Number { .. }
            | Self::Expression { .. }
            | Self::Rename { .. }
            | Self::Suppress { .. }
            | Self::Remove { .. }
            | Self::Reorder { .. }
            | Self::Group { .. }
            | Self::Ungroup { .. }
            | Self::RenameFolder { .. }
            | Self::AddParameter { .. }
            | Self::EditParameter { .. }
            | Self::RenameParameter { .. }
            | Self::RemoveParameter { .. }
            | Self::JoinFolder { .. }
            | Self::LeaveFolder { .. }
            | Self::MoveFolder { .. }
            | Self::SetUnits { .. }
            | Self::SetFlatPattern { .. }
            | Self::RenameBody { .. }
            | Self::SetMaterial { .. }
            | Self::RemoveMaterial { .. }
            | Self::AddMaterial { .. }
            | Self::UseMaterial { .. }
            | Self::EditMaterial { .. }
            | Self::DeleteMaterial { .. }
            | Self::Rib { .. }
            | Self::ContourFlange { .. } => Vec::new(),
        }
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        self.clone().check(|target| target.valid())
    }

    pub fn resolve(&mut self, mut resolve: impl FnMut(&str) -> Option<Uuid>) -> bool {
        self.check(|target| target.resolve(&mut resolve))
    }

    /// What a command on a datum says about it.
    #[must_use]
    pub fn datum(&self) -> Option<Datum<'_>> {
        match self {
            Self::Datum {
                kind,
                inputs,
                offset_mm,
                angle_deg,
                flip,
                ..
            }
            | Self::EditDatum {
                kind,
                inputs,
                offset_mm,
                angle_deg,
                flip,
                ..
            } => Some(Datum {
                kind: *kind,
                inputs,
                offset_mm: *offset_mm,
                angle_deg: *angle_deg,
                flip: *flip,
            }),
            _ => None,
        }
    }

    fn check_datum(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        // A new datum has no number to keep.
        let whole = |d: Datum<'_>| d.kind.number().is_none() || d.value().is_some();
        let new = matches!(self, Self::Datum { .. });
        if !self
            .datum()
            .is_some_and(|d| d.valid() && (!new || whole(d)))
        {
            return false;
        }
        match self {
            Self::Datum { name, inputs, .. } => text(name) && datum::visit(inputs, visit),
            Self::EditDatum { step, inputs, .. } => visit(step) && datum::visit(inputs, visit),
            _ => false,
        }
    }

    fn check_image(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::EditReferenceImage {
                step,
                x_mm,
                y_mm,
                rotation_deg,
                width_mm,
                opacity_percent,
                flipped,
                plane,
                calibrate,
                ..
            } => {
                let (at, sized) = ([*x_mm, *y_mm], calibrate.is_some());
                let placed = at.iter().chain([&*width_mm]).any(Option::is_some);
                (placed
                    || rotation_deg.is_some()
                    || opacity_percent.is_some()
                    || flipped.is_some()
                    || plane.is_some()
                    || sized)
                    // The two points say these.
                    && !(sized && placed)
                    && at.iter().all(|at| at.is_none_or(coordinate))
                    && rotation_deg.is_none_or(|turn| turn.abs() <= 360.)
                    && width_mm.is_none_or(length)
                    && opacity_percent.is_none_or(|share| (0. ..=100.).contains(&share))
                    && calibrate.as_ref().is_none_or(Calibration::valid)
                    && plane.as_mut().is_none_or(|plane| plane.check(&mut visit))
                    && visit(step)
            }
            _ => false,
        }
    }

    fn check_pattern(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::LinearPattern {
                name,
                step,
                count,
                spacing_mm,
                ..
            } => {
                text(name)
                    && visit(step)
                    && (2..=MAX_PATTERN_COUNT).contains(count)
                    && length(*spacing_mm)
                    && *spacing_mm * f64::from(*count - 1) <= 1_000_000.
            }
            Self::CircularPattern {
                name,
                step,
                axis,
                count,
                angle_deg,
                around,
                ..
            } => {
                text(name)
                    && visit(step)
                    && (2..=MAX_PATTERN_COUNT).contains(count)
                    && (0.001..=360.).contains(angle_deg)
                    && crate::one_of(axis.is_some(), around.is_some())
                    && around.as_mut().is_none_or(|axis| axis.check(visit))
            }
            Self::Mirror {
                name,
                step,
                plane,
                across,
                ..
            } => {
                text(name)
                    && visit(step)
                    && crate::one_of(plane.is_some(), across.is_some())
                    && across.as_mut().is_none_or(|plane| plane.check(visit))
            }
            _ => false,
        }
    }

    fn check_solid(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::LinearPattern { .. } | Self::CircularPattern { .. } | Self::Mirror { .. } => {
                self.check_pattern(visit)
            }
            Self::Loft { name, sections, .. } => text(name) && solid_inputs(sections, 2, visit),
            Self::Sweep {
                name,
                path_sketch,
                path,
                profile,
                ..
            } => {
                text(name)
                    && visit(path_sketch)
                    && solid_inputs(path, 1, &mut visit)
                    && !path.contains(path_sketch)
                    && match profile {
                        SweepProfile::Round {
                            diameter_mm,
                            wall_mm,
                        } => valid_round(*diameter_mm, *wall_mm),
                        SweepProfile::Sketch { sketch } => {
                            visit(sketch) && sketch != path_sketch && !path.contains(sketch)
                        }
                    }
            }
            Self::Combine {
                name,
                target_step,
                tool_steps,
                ..
            } => {
                text(name)
                    && visit(target_step)
                    && solid_inputs(tool_steps, 1, visit)
                    && !tool_steps.contains(target_step)
            }
            Self::Move {
                name,
                body_step,
                more_body_steps,
                translation_mm,
                rotation_deg,
                pivot,
            } => {
                text(name)
                    && visit(body_step)
                    && more_body_steps.len() < MAX_SOLID_INPUTS
                    && solid_inputs(more_body_steps, 0, visit)
                    && !more_body_steps.contains(body_step)
                    && moves(translation_mm, rotation_deg)
                    && match pivot {
                        Some(MovePivot::Point { at_mm }) => at_mm.iter().copied().all(coordinate),
                        Some(MovePivot::Origin {}) | None => true,
                    }
            }
            Self::Scale {
                name,
                body_steps,
                factor,
                ..
            } => {
                text(name)
                    && (0.001..=1000.).contains(factor)
                    && factor.to_bits() != 1_f64.to_bits()
                    && solid_inputs(body_steps, 1, visit)
            }
            _ => false,
        }
    }

    fn check_profile(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        let regions =
            |held: Option<&[Selection]>| held.is_none_or(|r| picks(r, &[SelectionKind::Region]));
        inputs::one_snapshot(&self.selections())
            && match self {
                Self::Extrude {
                    name,
                    sketch,
                    regions: held,
                    depth_mm,
                    symmetric,
                    taper_deg,
                    end,
                    ..
                } => {
                    text(name)
                        && visit(sketch)
                        && regions(held.as_deref())
                        && match (depth_mm, end) {
                            (Some(depth), None) => {
                                length(depth.abs())
                                    && (!*symmetric || *depth > 0.)
                                    && taper_deg.abs() < 90.
                                    && (!*symmetric || *taper_deg == 0.)
                            }
                            // An end with either is refused with its reason later.
                            (None, Some(end)) => taper_deg.abs() < 90. && end.check(&mut visit),
                            _ => false,
                        }
                }
                Self::Revolve {
                    name,
                    sketch,
                    regions: held,
                    axis,
                    angle_deg,
                    symmetric,
                    around,
                    second_angle_deg,
                    ..
                } => {
                    let turn = |angle: f64| (0.001..=360.).contains(&angle.abs());
                    text(name)
                        && visit(sketch)
                        && regions(held.as_deref())
                        && turn(*angle_deg)
                        && second_angle_deg.is_none_or(|angle| !*symmetric && turn(angle))
                        && match (axis, around) {
                            (Some(_), None) => true,
                            (None, Some(around)) => around.check(&mut visit),
                            _ => false,
                        }
                }
                _ => false,
            }
    }

    fn check_edges(&self) -> bool {
        match self {
            Self::Fillet {
                name,
                edges,
                radius_mm,
                more_sets,
            } => {
                text(name)
                    && length(*radius_mm)
                    && picks(edges, &[SelectionKind::Edge])
                    && more_sets.len() <= MAX_FILLET_SETS
                    && more_sets.iter().all(FilletSet::valid)
                    && inputs::one_snapshot(&self.selections())
                    && inputs::different(&self.selections())
            }
            Self::Chamfer {
                name,
                edges,
                distance_mm,
                second,
                flip,
            } => {
                text(name)
                    && length(*distance_mm)
                    && picks(edges, &[SelectionKind::Edge])
                    && second.as_ref().is_none_or(ChamferSecond::valid)
                    && (second.is_some() || !*flip)
            }
            _ => false,
        }
    }

    fn check(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Extrude { .. } | Self::Revolve { .. } => self.check_profile(visit),
            Self::Mirror { .. }
            | Self::LinearPattern { .. }
            | Self::CircularPattern { .. }
            | Self::Loft { .. }
            | Self::Sweep { .. }
            | Self::Combine { .. }
            | Self::Move { .. }
            | Self::Scale { .. } => self.check_solid(visit),
            Self::ThroughHole {
                name,
                centers_mm,
                diameter_mm,
                ..
            } => {
                text(name)
                    && (1..=MAX_HOLES).contains(&centers_mm.len())
                    && centers_mm.iter().flatten().copied().all(coordinate)
                    && length(*diameter_mm)
            }
            Self::Fillet { .. } | Self::Chamfer { .. } => self.check_edges(),
            Self::Shell {
                name,
                faces,
                thickness_mm,
            } => text(name) && length(*thickness_mm) && picks(faces, &[SelectionKind::Face]),
            Self::Datum { .. } | Self::EditDatum { .. } => self.check_datum(visit),
            Self::EditReferenceImage { .. } => self.check_image(visit),
            Self::Number { .. }
            | Self::Expression { .. }
            | Self::EditParameter { .. }
            | Self::Rename { .. }
            | Self::RenameFolder { .. }
            | Self::RenameParameter { .. }
            | Self::RenameBody { .. }
            | Self::Suppress { .. }
            | Self::Remove { .. }
            | Self::Ungroup { .. }
            | Self::LeaveFolder { .. }
            | Self::RemoveParameter { .. }
            | Self::Reorder { .. }
            | Self::MoveFolder { .. }
            | Self::JoinFolder { .. }
            | Self::Group { .. }
            | Self::AddParameter { .. }
            | Self::SetFlatPattern { .. } => self.check_tree(visit),
            Self::Hole { .. }
            | Self::DeleteFace { .. }
            | Self::OffsetFace { .. }
            | Self::MoveFace { .. }
            | Self::Draft { .. }
            | Self::Thicken { .. }
            | Self::Split { .. }
            | Self::Rib { .. }
            | Self::Coil { .. }
            | Self::Thread { .. }
            | Self::Gear { .. }
            | Self::Lid { .. }
            | Self::ContourFlange { .. }
            | Self::Flange { .. }
            | Self::ConvertToSheet { .. } => self.check_step(visit),
            Self::SetUnits { .. } => true,
            Self::SetMaterial {
                body_steps,
                material,
            } => solid_inputs(body_steps, 1, &mut visit) && visit(material),
            Self::RemoveMaterial { body_steps } => solid_inputs(body_steps, 1, visit),
            Self::AddMaterial { .. }
            | Self::UseMaterial { .. }
            | Self::EditMaterial { .. }
            | Self::DeleteMaterial { .. } => self.check_material(visit),
        }
    }

    fn check_material(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        let values = self.material_values();
        if !values.is_none_or(|values| values.valid() && values.any()) {
            return false;
        }
        match self {
            Self::AddMaterial { .. } => true,
            Self::UseMaterial { material } => !material.is_nil(),
            Self::EditMaterial { material, .. } | Self::DeleteMaterial { material } => {
                visit(material)
            }
            _ => false,
        }
    }

    /// Checks an edit of what the part holds already, or of its parameters.
    fn check_tree(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Number { step, value, .. } => visit(step) && coordinate(*value),
            Self::Expression {
                step, expression, ..
            }
            | Self::EditParameter {
                parameter: step,
                expression,
            } => visit(step) && text(expression),
            Self::Rename { step, name }
            | Self::RenameFolder { folder: step, name }
            | Self::RenameParameter {
                parameter: step,
                name,
            }
            | Self::RenameBody {
                body_step: step,
                name,
            } => visit(step) && text(name),
            Self::Suppress { step, .. }
            | Self::Remove { step }
            | Self::Ungroup { folder: step }
            | Self::LeaveFolder { step }
            | Self::RemoveParameter { parameter: step } => visit(step),
            Self::Reorder { step, before }
            | Self::MoveFolder {
                folder: step,
                before,
            } => visit(step) && before.as_mut().is_none_or(visit),
            Self::JoinFolder { step, folder } => visit(step) && visit(folder),
            Self::Group { steps, name } => {
                text(name) && (1..=256).contains(&steps.len()) && steps.iter_mut().all(visit)
            }
            Self::AddParameter { name, expression } => text(name) && text(expression),
            Self::SetFlatPattern {
                body_step,
                k_factor,
                base,
            } => {
                visit(body_step)
                    && (k_factor.is_some() || base.is_some())
                    && k_factor.is_none_or(|share| (0. ..=1.).contains(&share))
                    && match base {
                        Some(FlatBase::Face { face }) => {
                            picks(std::slice::from_ref(face), &[SelectionKind::Face])
                        }
                        Some(FlatBase::Largest {}) | None => true,
                    }
            }
            _ => false,
        }
    }

    /// The sketch whose points or curves a new step names besides other steps.
    #[must_use]
    pub const fn drawn_in(&self) -> Option<&Target> {
        match self {
            Self::Hole { place, .. } => place.drawn_in(),
            Self::MoveFace { movement, .. } => match movement.axis() {
                Some(axis) => axis.drawn_in(),
                None => None,
            },
            Self::Rib { sketch, .. } | Self::ContourFlange { sketch, .. } => Some(sketch),
            Self::Revolve {
                around: Some(axis), ..
            }
            | Self::CircularPattern {
                around: Some(axis), ..
            }
            | Self::Coil { axis, .. } => axis.drawn_in(),
            Self::Gear { center, .. } => center.drawn_in(),
            _ => None,
        }
    }

    /// The steps a dialog fills from picks of several kinds. A size of zero or less passes, since
    /// the tool refuses it in the words of its dialog.
    fn check_step(&mut self, visit: impl FnMut(&mut Target) -> bool) -> bool {
        inputs::one_snapshot(&self.selections())
            && match self {
                Self::ContourFlange { .. } | Self::Flange { .. } | Self::ConvertToSheet { .. } => {
                    self.check_sheet(visit)
                }
                Self::Split { .. }
                | Self::Rib { .. }
                | Self::Coil { .. }
                | Self::Thread { .. }
                | Self::Gear { .. }
                | Self::Lid { .. } => self.check_form(visit),
                _ => self.check_faces(visit),
            }
    }

    fn check_faces(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Hole {
                name,
                place,
                shape,
                head,
                end,
                ..
            } => {
                text(name)
                    && place.check(&mut visit)
                    && shape.valid()
                    && head.as_ref().is_none_or(HoleHead::valid)
                    && end.check(&mut visit)
            }
            Self::DeleteFace { name, faces, .. } => {
                text(name) && picks(faces, &[SelectionKind::Face])
            }
            Self::OffsetFace {
                name,
                faces,
                offset_mm: value,
            } => text(name) && picks(faces, &[SelectionKind::Face]) && inputs::size(*value),
            Self::MoveFace {
                name,
                faces,
                movement,
                ..
            } => text(name) && picks(faces, &[SelectionKind::Face]) && movement.check(&mut visit),
            Self::Draft {
                name,
                faces,
                neutral,
                angle_deg,
                ..
            } => {
                text(name)
                    && picks(faces, &[SelectionKind::Face])
                    && neutral.check(&mut visit)
                    && inputs::size(*angle_deg)
            }
            Self::Thicken {
                name,
                faces,
                thickness_mm,
                ..
            } => text(name) && picks(faces, &[SelectionKind::Face]) && inputs::size(*thickness_mm),
            _ => false,
        }
    }

    fn check_form(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::Split {
                name,
                body_steps,
                by,
            } => text(name) && solid_inputs(body_steps, 1, &mut visit) && by.check(&mut visit),
            Self::Rib {
                name,
                sketch,
                curve,
                thickness_mm,
                ..
            } => {
                text(name)
                    && visit(sketch)
                    && visit(curve)
                    && sketch != curve
                    && inputs::sizes([*thickness_mm])
            }
            Self::Coil {
                name,
                axis,
                section,
                revolutions,
                rise,
                ..
            } => {
                text(name)
                    && axis.check(&mut visit)
                    && section.check(&mut visit)
                    && inputs::size(*revolutions)
                    && rise.valid()
            }
            Self::Thread {
                name,
                faces,
                form,
                run,
                play_mm,
                ..
            } => {
                text(name)
                    && picks(faces, &[SelectionKind::Face])
                    && form.as_ref().is_none_or(ThreadForm::valid)
                    && run.as_ref().is_none_or(ThreadRun::valid)
                    && inputs::sizes([*play_mm])
            }
            Self::Gear {
                name,
                center,
                form,
                module_mm,
                width_mm,
                play_mm,
                turn_deg,
                ..
            } => {
                text(name)
                    && center.check(&mut visit)
                    && form.valid()
                    && inputs::size(*module_mm)
                    && inputs::size(*width_mm)
                    && inputs::sizes([*play_mm])
                    && coordinate(*turn_deg)
            }
            Self::Lid {
                name,
                rim,
                thickness_mm,
                lip_height_mm,
                lip_thickness_mm,
                gap_mm,
                snap_mm,
            } => {
                let sizes = [
                    thickness_mm,
                    lip_height_mm,
                    lip_thickness_mm,
                    gap_mm,
                    snap_mm,
                ];
                text(name)
                    && inputs::pick(rim, &[SelectionKind::Face, SelectionKind::Edge])
                    && inputs::sizes(sizes.map(|size| *size))
            }
            _ => false,
        }
    }

    fn check_sheet(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::ContourFlange {
                name,
                sketch,
                curve,
                width_mm,
                thickness_mm,
                bend_radius_mm,
                ..
            } => {
                text(name)
                    && visit(sketch)
                    && visit(curve)
                    && sketch != curve
                    && inputs::size(*width_mm)
                    && inputs::sizes([*thickness_mm, *bend_radius_mm])
            }
            Self::Flange {
                name,
                edges,
                length_mm,
                angle_deg,
                bend_radius_mm,
                start_inset_mm,
                end_inset_mm,
                relief,
                corner_gap_mm,
                ..
            } => {
                let sizes = [
                    *angle_deg,
                    *bend_radius_mm,
                    *start_inset_mm,
                    *end_inset_mm,
                    *corner_gap_mm,
                ];
                text(name)
                    && picks(edges, &[SelectionKind::Edge])
                    && inputs::size(*length_mm)
                    && inputs::sizes(sizes)
                    && relief.as_ref().is_none_or(Relief::valid)
            }
            Self::ConvertToSheet {
                name,
                face,
                bends,
                bend_radius_mm,
                corner_gap_mm,
                relief_mm,
            } => {
                text(name)
                    && inputs::pick(face, &[SelectionKind::Face])
                    && bends
                        .as_deref()
                        .is_none_or(|bends| picks(bends, &[SelectionKind::Edge]))
                    && inputs::sizes([*bend_radius_mm, *corner_gap_mm, *relief_mm])
            }
            _ => false,
        }
    }
}

macro_rules! fields {
    ($($name:ident),*)=>{
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        #[derive(Clone,Copy,Debug,PartialEq,Eq,Deserialize,Serialize)]
        #[serde(rename_all="snake_case")]
        pub enum Field { $($name),* }
        impl Field {
            pub const ALL:&'static [Self] = &[$(Self::$name),*];
        }
    };
}

fields!(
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
    Width,
    Rotation,
    Opacity,
    HoleDepth,
    CounterboreDiameter,
    CounterboreDepth,
    CountersinkDiameter,
    CountersinkAngle,
    TipAngle,
    FromEdge1,
    FromEdge2,
    SecondAngle,
    Taper,
    Twist,
    DatumAngle,
    Revolutions,
    Pitch,
    Height,
    SectionSize,
    Share,
    AcrossFlats,
    AcrossFlat,
    Turn,
    Travel,
    DraftAngle,
    EndRadius,
    SecondDistance,
    ChamferAngle,
    LipHeight,
    LipThickness,
    Gap,
    SnapSize,
    BendRadius,
    Length,
    BendAngle,
    StartInset,
    EndInset,
    ReliefWidth,
    ReliefDepth,
    CornerGap,
    Relief,
    StartWeight,
    EndWeight,
    Factor,
    FromEnd,
    Around,
    Teeth,
    Module,
    Back,
    Play,
    ThreadLength,
    SecondCount,
    SecondSpacing
);

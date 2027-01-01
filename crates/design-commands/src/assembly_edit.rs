//! Commands on one Assembly document. Targets always name direct items of that
//! assembly, except for the source document of an insertion.
use super::{sketch_edit::text, Exposure, Selection, SelectionKind};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use super::sketch_edit::Target;

/// Direct placements that can move together in one exploded view step.
pub const MAX_STEP_INSTANCES: usize = 32;
/// Each edit of the steps stores the whole list.
pub const MAX_EXPLOSION_STEPS: usize = 64;
/// Total placement references across all steps, including repeated parts.
pub const MAX_EXPLOSION_REFERENCES: usize = 256;

/// Placements and patterns one pattern copies.
pub const MAX_PATTERN_ITEMS: usize = 32;
/// The places of a pattern, the one of the copied parts included.
pub const MAX_PATTERN_COUNT: u32 = 100;
/// Copies one command leaves out.
pub const MAX_COPIES: usize = 64;
/// Flexible placements one inside the other down to a joint.
pub const MAX_POSITION_PATH: usize = 8;

/// Parts modeled in one Assembly beyond which no command adds another.
pub const MAX_INLINE_PARTS: usize = 256;

/// A command that makes a part inside an Assembly returns the ID of the part. The one placement it
/// comes with needs a second stable ID.
#[must_use]
pub fn first_placement(part: Uuid) -> Uuid {
    Uuid::new_v5(&part, b"first_placement")
}

/// Creating a view returns its ID. Its initial step needs a second stable ID.
#[must_use]
pub fn first_explosion_step(explosion: Uuid) -> Uuid {
    Uuid::new_v5(&explosion, b"first_step")
}

/// The IDs of the steps of the exploded view `explosion` that a command makes with all its steps,
/// in order.
pub fn explosion_steps(explosion: Uuid) -> impl Iterator<Item = Uuid> {
    let next = |previous: &Uuid| Some(Uuid::new_v5(previous, b"next_step"));
    std::iter::successors(Some(explosion), next).skip(1)
}

/// Convert an XYZ displacement in millimeters to an assembly direction and
/// distance. The model's length limits apply to the whole move.
#[must_use]
pub fn explosion_motion(translation_mm: [f64; 3]) -> Option<([f64; 3], f64)> {
    let distance = translation_mm.iter().map(|x| x * x).sum::<f64>().sqrt();
    super::valid_distance_mm(distance).then(|| (translation_mm.map(|x| x / distance), distance))
}

#[cfg(feature = "schema")]
fn explosion_translation(schema: &mut schemars::Schema) {
    crate::schema::coordinates(schema);
    schema.insert("not".into(), serde_json::json!({"const":[0,0,0]}));
    schema.insert(
        "description".into(),
        serde_json::json!(texts::untranslated(
            "XYZ displacement in Assembly axes. Its length (Euclidean norm) must be from 0.001 to 1,000,000 mm inclusive.",
        )),
    );
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Rigid,
    Revolute,
    Slider,
    Cylindrical,
    Planar,
    Ball,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    Z,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    AngleDeg,
    OffsetMm,
    FirstAcrossMm,
    SecondAcrossMm,
    TiltDeg,
    DirectionDeg,
}

/// How a pattern lays out its copies.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PatternKind {
    Linear,
    Circular,
    Holes,
}

/// A number a formula can give: of a placement, a joint or a pattern.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NumberField {
    XMm,
    YMm,
    ZMm,
    RotateXDeg,
    RotateYDeg,
    RotateZDeg,
    AngleDeg,
    OffsetMm,
    FirstAcrossMm,
    SecondAcrossMm,
    TiltDeg,
    DirectionDeg,
    Count,
    SpacingMm,
}

impl NumberField {
    pub const ALL: [Self; 14] = [
        Self::XMm,
        Self::YMm,
        Self::ZMm,
        Self::RotateXDeg,
        Self::RotateYDeg,
        Self::RotateZDeg,
        Self::AngleDeg,
        Self::OffsetMm,
        Self::FirstAcrossMm,
        Self::SecondAcrossMm,
        Self::TiltDeg,
        Self::DirectionDeg,
        Self::Count,
        Self::SpacingMm,
    ];
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Bound {
    Min,
    Max,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Side {
    pub joint: Target,
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::schema::linked_field")
    )]
    pub field: Field,
    #[cfg_attr(feature = "schema", schemars(range(min = 0.000_001, max = 1_000_000)))]
    pub per: f64,
}

impl Side {
    fn valid(&self) -> bool {
        matches!(self.field, Field::AngleDeg | Field::OffsetMm)
            && (0.000_001..=1_000_000.).contains(&self.per)
    }
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SnapSide {
    First,
    Second,
}

crate::named::commands! {
/// One Assembly command without its fields.
Action, "action",
pub enum Edit {
    Insert {
        source_document: Target,
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        translation_mm: [f64; 3],
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        rotation_deg: [f64; 3],
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::movement))]
    Move {
        instance: Target,
        #[cfg_attr(feature = "schema", schemars(with = "[f64; 3]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        translation_mm: Option<[f64; 3]>,
        #[cfg_attr(feature = "schema", schemars(with = "[f64; 3]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        rotation_deg: Option<[f64; 3]>,
    },
    Ground {
        instance: Target,
        grounded: bool,
    },
    RenameInstance {
        instance: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
    },
    SetOverride {
        instance: Target,
        parameter: Uuid,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        expression: String,
    },
    ResetOverride {
        instance: Target,
        parameter: Uuid,
    },
    RemoveInstance {
        instance: Target,
    },
    CreateJoint {
        first: Target,
        second: Target,
        kind: Kind,
        axis: Axis,
        flip: bool,
        #[serde(default)]
        #[cfg_attr(
            feature = "schema",
            schemars(schema_with = "crate::schema::joint_picks")
        )]
        picks: Vec<Selection>,
    },
    RepickSnap {
        joint: Target,
        side: SnapSide,
        instance: Target,
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::snap"))]
        picks: Vec<Selection>,
    },
    RenameJoint {
        joint: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
    },
    ChangeJointKind {
        joint: Target,
        kind: Kind,
    },
    SetAxis {
        joint: Target,
        axis: Axis,
    },
    FlipJoint {
        joint: Target,
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::limit))]
    SetLimit {
        joint: Target,
        #[cfg_attr(
            feature = "schema",
            schemars(schema_with = "crate::schema::limit_field")
        )]
        field: Field,
        bound: Bound,
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))]
        value: f64,
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::limit))]
    ClearLimit {
        joint: Target,
        #[cfg_attr(
            feature = "schema",
            schemars(schema_with = "crate::schema::limit_field")
        )]
        field: Field,
        bound: Bound,
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::drive))]
    DriveJoint {
        joint: Target,
        field: Field,
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))]
        value: f64,
        #[cfg_attr(feature = "schema", schemars(with = "[Target; 2]", default))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        check_pair: Option<[Target; 2]>,
    },
    RemoveJoint {
        joint: Target,
    },
    SolveTogether {
        joint: Target,
    },
    CreateLink {
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        sides: [Side; 2],
        reversed: bool,
    },
    RenameLink {
        link: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
    },
    ReverseLink {
        link: Target,
    },
    RemoveLink {
        link: Target,
    },
    // Changes which motion one side of a link takes, or how far it goes.
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::linked_side))]
    EditLink {
        link: Target,
        side: SnapSide,
        #[cfg_attr(feature = "schema", schemars(schema_with = "crate::schema::linked_field", default))]
        field: Option<Field>,
        #[cfg_attr(feature = "schema", schemars(with = "f64", default))]
        #[cfg_attr(feature = "schema", schemars(range(min = 0.000_001, max = 1_000_000)))]
        per: Option<f64>,
    },
    // Takes the numbers of a link from the teeth of the gears its joints turn.
    UseTeeth {
        link: Target,
    },
    // Turns the second gear of a link until the teeth mesh.
    InterlockTeeth {
        link: Target,
    },
    // Puts the snap of an edge on the other face along it.
    OtherFace {
        joint: Target,
        side: SnapSide,
    },
    SetFlexible {
        instance: Target,
        flexible: bool,
    },
    // Moves a joint inside a flexible placement, for that placement alone.
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::drive))]
    SetPosition {
        instance: Target,
        #[serde(default)]
        #[cfg_attr(feature = "schema", schemars(length(max = MAX_POSITION_PATH)))]
        path: Vec<Uuid>,
        joint: Uuid,
        field: Field,
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))]
        value: f64,
    },
    // Lets a joint inside a flexible placement follow its document again.
    ResetPosition {
        instance: Target,
        #[serde(default)]
        #[cfg_attr(feature = "schema", schemars(length(max = MAX_POSITION_PATH)))]
        path: Vec<Uuid>,
        joint: Uuid,
        field: Field,
    },
    DuplicateExplosion {
        explosion: Target,
    },
    ReorderStep {
        explosion: Target,
        step: Target,
        #[cfg_attr(feature = "schema", schemars(with = "Target", default))]
        before: Option<Target>,
    },
    // A new view whose steps take the assembly apart.
    SuggestExplosion {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
    },
    CreateExplosion {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = MAX_STEP_INSTANCES)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        instances: Vec<Target>,
        #[cfg_attr(feature = "schema", schemars(transform = explosion_translation))]
        translation_mm: [f64; 3],
    },
    AddStep {
        explosion: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = MAX_STEP_INSTANCES)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        instances: Vec<Target>,
        #[cfg_attr(feature = "schema", schemars(transform = explosion_translation))]
        translation_mm: [f64; 3],
    },
    EditStep {
        explosion: Target,
        step: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = MAX_STEP_INSTANCES)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        instances: Vec<Target>,
        #[cfg_attr(feature = "schema", schemars(transform = explosion_translation))]
        translation_mm: [f64; 3],
    },
    RemoveStep {
        explosion: Target,
        step: Target,
    },
    RenameExplosion {
        explosion: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
    },
    SetTrails {
        explosion: Target,
        trails: bool,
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
    SetExpression {
        item: Target,
        field: NumberField,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        expression: String,
    },
    ClearExpression {
        item: Target,
        field: NumberField,
    },
    CreateLinearPattern {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = MAX_PATTERN_ITEMS)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        items: Vec<Target>,
        axis: Axis,
        #[cfg_attr(feature = "schema", schemars(range(min = 2, max = MAX_PATTERN_COUNT)))]
        count: u32,
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))]
        spacing_mm: f64,
    },
    CreateCircularPattern {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = MAX_PATTERN_ITEMS)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        items: Vec<Target>,
        axis: Axis,
        #[cfg_attr(feature = "schema", schemars(range(min = 2, max = MAX_PATTERN_COUNT)))]
        count: u32,
        #[cfg_attr(feature = "schema", schemars(range(min = -360, max = 360)))]
        angle_deg: f64,
    },
    FillHoles {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = MAX_PATTERN_ITEMS)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        items: Vec<Target>,
    },
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pattern))]
    EditPattern {
        pattern: Target,
        #[cfg_attr(feature = "schema", schemars(with = "Vec<Target>", default))]
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = MAX_PATTERN_ITEMS)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        items: Option<Vec<Target>>,
        #[cfg_attr(feature = "schema", schemars(with = "Axis", default))]
        axis: Option<Axis>,
        #[cfg_attr(feature = "schema", schemars(with = "u32", default))]
        #[cfg_attr(feature = "schema", schemars(range(min = 2, max = MAX_PATTERN_COUNT)))]
        count: Option<u32>,
        #[cfg_attr(feature = "schema", schemars(with = "f64", default))]
        #[cfg_attr(feature = "schema", schemars(range(min = -1_000_000, max = 1_000_000)))]
        spacing_mm: Option<f64>,
        #[cfg_attr(feature = "schema", schemars(with = "f64", default))]
        #[cfg_attr(feature = "schema", schemars(range(min = -360, max = 360)))]
        angle_deg: Option<f64>,
    },
    ChangePatternKind {
        pattern: Target,
        kind: PatternKind,
    },
    FlipPattern {
        pattern: Target,
    },
    RenamePattern {
        pattern: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
    },
    RemovePattern {
        pattern: Target,
    },
    LeaveOutCopies {
        pattern: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = MAX_COPIES)))]
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
        copies: Vec<Uuid>,
    },
    RestoreCopies {
        pattern: Target,
    },
    TakeOutCopy {
        pattern: Target,
        copy: Uuid,
    },
    BreakUpPattern {
        pattern: Target,
    },
    // Places a part modeled in this Assembly once more.
    PlaceInline {
        inline_part: Target,
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        translation_mm: [f64; 3],
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        rotation_deg: [f64; 3],
    },
    RenameInline {
        inline_part: Target,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
    },
    // Adds an empty part modeled in this Assembly and places it once.
    CreateInline {
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1024)))]
        name: String,
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        translation_mm: [f64; 3],
        #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
        rotation_deg: [f64; 3],
    },
}
}

impl Action {
    /// Every command states here whether an assistant may call it.
    #[must_use]
    pub const fn exposure(self) -> Exposure {
        match self {
            Self::Insert
            | Self::Move
            | Self::Ground
            | Self::RenameInstance
            | Self::SetOverride
            | Self::ResetOverride
            | Self::RemoveInstance
            | Self::CreateJoint
            | Self::RepickSnap
            | Self::RenameJoint
            | Self::ChangeJointKind
            | Self::SetAxis
            | Self::FlipJoint
            | Self::SetLimit
            | Self::ClearLimit
            | Self::DriveJoint
            | Self::RemoveJoint
            | Self::SolveTogether
            | Self::CreateLink
            | Self::RenameLink
            | Self::ReverseLink
            | Self::RemoveLink
            | Self::CreateExplosion
            | Self::AddStep
            | Self::EditStep
            | Self::RemoveStep
            | Self::RenameExplosion
            | Self::SetTrails
            | Self::AddParameter
            | Self::EditParameter
            | Self::RenameParameter
            | Self::RemoveParameter
            | Self::SetExpression
            | Self::ClearExpression
            | Self::CreateLinearPattern
            | Self::CreateCircularPattern
            | Self::FillHoles
            | Self::EditPattern
            | Self::ChangePatternKind
            | Self::FlipPattern
            | Self::RenamePattern
            | Self::RemovePattern
            | Self::LeaveOutCopies
            | Self::RestoreCopies
            | Self::TakeOutCopy
            | Self::BreakUpPattern
            | Self::EditLink
            | Self::UseTeeth
            | Self::InterlockTeeth
            | Self::OtherFace
            | Self::SetFlexible
            | Self::SetPosition
            | Self::ResetPosition
            | Self::DuplicateExplosion
            | Self::ReorderStep
            | Self::SuggestExplosion
            | Self::PlaceInline
            | Self::RenameInline
            | Self::CreateInline => Exposure::Open,
        }
    }
}

const fn size(value: f64) -> bool {
    value.abs() <= 1_000_000.
}

fn different<T: PartialEq>(items: &[T]) -> bool {
    let mut numbered = items.iter().enumerate();
    numbered.all(|(index, item)| !items[..index].contains(item))
}

// Two different aliases can resolve to the same placement.
fn step_instances(instances: &mut [Target], visit: impl FnMut(&mut Target) -> bool) -> bool {
    (1..=MAX_STEP_INSTANCES).contains(&instances.len())
        && instances.iter_mut().all(visit)
        && different(instances)
}

fn pattern_items(items: &mut [Target], visit: impl FnMut(&mut Target) -> bool) -> bool {
    (1..=MAX_PATTERN_ITEMS).contains(&items.len())
        && items.iter_mut().all(visit)
        && different(items)
}

fn spacing(value: f64) -> bool {
    super::valid_distance_mm(value.abs())
}

fn sweep(value: f64) -> bool {
    (0.001..=360.).contains(&value.abs())
}

fn places(count: u32) -> bool {
    (2..=MAX_PATTERN_COUNT).contains(&count)
}

impl Edit {
    #[must_use]
    pub fn selections(&self) -> &[Selection] {
        match self {
            Self::CreateJoint { picks, .. } | Self::RepickSnap { picks, .. } => picks,
            _ => &[],
        }
    }

    fn targets(&mut self, mut visit: impl FnMut(&mut Target) -> bool) -> bool {
        match self {
            Self::CreateExplosion { instances, .. } => step_instances(instances, visit),
            Self::AddStep {
                explosion,
                instances,
                ..
            } => visit(explosion) && step_instances(instances, visit),
            Self::EditStep {
                explosion,
                step,
                instances,
                ..
            } => visit(explosion) && visit(step) && step_instances(instances, visit),
            Self::RemoveStep { explosion, step } => visit(explosion) && visit(step),
            Self::RenameExplosion { explosion, .. }
            | Self::SetTrails { explosion, .. }
            | Self::DuplicateExplosion { explosion } => visit(explosion),
            Self::ReorderStep {
                explosion,
                step,
                before,
            } => {
                visit(explosion)
                    && visit(step)
                    && before.as_mut().is_none_or(&mut visit)
                    && before.as_ref() != Some(step)
            }
            Self::AddParameter { .. }
            | Self::SuggestExplosion { .. }
            | Self::CreateInline { .. } => true,
            Self::PlaceInline { inline_part, .. } | Self::RenameInline { inline_part, .. } => {
                visit(inline_part)
            }
            Self::EditParameter { parameter, .. }
            | Self::RenameParameter { parameter, .. }
            | Self::RemoveParameter { parameter } => visit(parameter),
            Self::SetExpression { item, .. } | Self::ClearExpression { item, .. } => visit(item),
            Self::CreateLinearPattern { items, .. }
            | Self::CreateCircularPattern { items, .. }
            | Self::FillHoles { items } => pattern_items(items, visit),
            Self::EditPattern { pattern, items, .. } => {
                visit(pattern)
                    && items
                        .as_mut()
                        .is_none_or(|items| pattern_items(items, visit))
            }
            Self::ChangePatternKind { pattern, .. }
            | Self::FlipPattern { pattern }
            | Self::RenamePattern { pattern, .. }
            | Self::RemovePattern { pattern }
            | Self::LeaveOutCopies { pattern, .. }
            | Self::RestoreCopies { pattern }
            | Self::TakeOutCopy { pattern, .. }
            | Self::BreakUpPattern { pattern } => visit(pattern),
            Self::CreateLink { sides, .. } => sides.iter_mut().all(|side| visit(&mut side.joint)),
            Self::RenameLink { link, .. }
            | Self::ReverseLink { link }
            | Self::EditLink { link, .. }
            | Self::UseTeeth { link }
            | Self::InterlockTeeth { link }
            | Self::RemoveLink { link } => visit(link),
            Self::Insert {
                source_document, ..
            } => visit(source_document),
            Self::Move { instance, .. }
            | Self::RenameInstance { instance, .. }
            | Self::SetOverride { instance, .. }
            | Self::ResetOverride { instance, .. }
            | Self::Ground { instance, .. }
            | Self::SetFlexible { instance, .. }
            | Self::SetPosition { instance, .. }
            | Self::ResetPosition { instance, .. }
            | Self::RemoveInstance { instance } => visit(instance),
            Self::CreateJoint { first, second, .. } => visit(first) && visit(second),
            Self::DriveJoint {
                joint, check_pair, ..
            } => visit(joint) && check_pair.iter_mut().flatten().all(visit),
            Self::RepickSnap {
                joint, instance, ..
            } => visit(joint) && visit(instance),
            Self::RenameJoint { joint, .. }
            | Self::ChangeJointKind { joint, .. }
            | Self::SetAxis { joint, .. }
            | Self::FlipJoint { joint }
            | Self::OtherFace { joint, .. }
            | Self::SetLimit { joint, .. }
            | Self::ClearLimit { joint, .. }
            | Self::RemoveJoint { joint }
            | Self::SolveTogether { joint } => visit(joint),
        }
    }

    #[must_use]
    pub fn resolve(&mut self, mut resolve: impl FnMut(&str) -> Option<Uuid>) -> bool {
        self.targets(|target| target.resolve(&mut resolve))
    }

    #[must_use]
    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    pub fn valid(&self) -> bool {
        // Check the list bound before copying targets for validation.
        if matches!(self,
            Self::CreateExplosion { instances, .. }
            | Self::AddStep { instances, .. }
            | Self::EditStep { instances, .. } if instances.len() > MAX_STEP_INSTANCES
        ) || matches!(self,
            Self::CreateLinearPattern { items, .. }
            | Self::CreateCircularPattern { items, .. }
            | Self::FillHoles { items }
            | Self::EditPattern { items: Some(items), .. } if items.len() > MAX_PATTERN_ITEMS
        ) {
            return false;
        }
        if !self.clone().targets(|t| t.valid()) {
            return false;
        }
        match self {
            Self::CreateExplosion {
                name,
                translation_mm,
                ..
            } => text(name) && explosion_motion(*translation_mm).is_some(),
            Self::AddStep { translation_mm, .. } | Self::EditStep { translation_mm, .. } => {
                explosion_motion(*translation_mm).is_some()
            }
            Self::Insert {
                translation_mm,
                rotation_deg,
                ..
            }
            | Self::PlaceInline {
                translation_mm,
                rotation_deg,
                ..
            } => translation_mm.iter().chain(rotation_deg).copied().all(size),
            Self::CreateInline {
                name,
                translation_mm,
                rotation_deg,
            } => text(name) && translation_mm.iter().chain(rotation_deg).copied().all(size),
            Self::Move {
                translation_mm,
                rotation_deg,
                ..
            } => {
                (translation_mm.is_some() || rotation_deg.is_some())
                    && translation_mm
                        .iter()
                        .chain(rotation_deg)
                        .flatten()
                        .copied()
                        .all(size)
            }
            Self::RenameInstance { name, .. }
            | Self::RenameJoint { name, .. }
            | Self::RenameExplosion { name, .. }
            | Self::RenameParameter { name, .. }
            | Self::RenamePattern { name, .. }
            | Self::RenameInline { name, .. }
            | Self::SuggestExplosion { name }
            | Self::RenameLink { name, .. } => text(name),
            Self::CreateLinearPattern {
                count, spacing_mm, ..
            } => places(*count) && spacing(*spacing_mm),
            Self::CreateCircularPattern {
                count, angle_deg, ..
            } => places(*count) && sweep(*angle_deg),
            Self::EditPattern {
                items,
                axis,
                count,
                spacing_mm,
                angle_deg,
                ..
            } => {
                (items.is_some()
                    || axis.is_some()
                    || count.is_some()
                    || spacing_mm.is_some()
                    || angle_deg.is_some())
                    && count.is_none_or(places)
                    && spacing_mm.is_none_or(spacing)
                    && angle_deg.is_none_or(sweep)
            }
            Self::LeaveOutCopies { copies, .. } => {
                (1..=MAX_COPIES).contains(&copies.len())
                    && copies.iter().all(|id| !id.is_nil())
                    && different(copies)
            }
            Self::TakeOutCopy { copy, .. } => !copy.is_nil(),
            Self::AddParameter { name, expression } => text(name) && text(expression),
            Self::EditParameter { expression, .. } | Self::SetExpression { expression, .. } => {
                text(expression)
            }
            Self::SetOverride {
                parameter,
                expression,
                ..
            } => !parameter.is_nil() && text(expression),
            Self::ResetOverride { parameter, .. } => !parameter.is_nil(),
            Self::CreateJoint {
                first,
                second,
                picks,
                ..
            } => first != second && valid_picks(picks, &[first, second]),
            Self::RepickSnap {
                instance, picks, ..
            } => valid_picks(picks, &[instance]),
            Self::CreateLink { sides, .. } => {
                sides.iter().all(Side::valid)
                    && (sides[0].joint != sides[1].joint || sides[0].field != sides[1].field)
            }
            Self::EditLink { field, per, .. } => {
                (field.is_some() || per.is_some())
                    && field.is_none_or(|f| matches!(f, Field::AngleDeg | Field::OffsetMm))
                    && per.is_none_or(|per| (0.000_001..=1_000_000.).contains(&per))
            }
            Self::SetPosition { path, joint, .. } | Self::ResetPosition { path, joint, .. }
                if joint.is_nil()
                    || path.len() > MAX_POSITION_PATH
                    || path.iter().any(Uuid::is_nil) =>
            {
                false
            }
            Self::SetLimit { field, value, .. }
            | Self::SetPosition { field, value, .. }
            | Self::DriveJoint { field, value, .. } => {
                size(*value)
                    && (*field != Field::TiltDeg || (0.0..=180.0).contains(value))
                    && !matches!(
                        self,
                        Self::SetLimit {
                            field: Field::DirectionDeg,
                            ..
                        } | Self::SetLimit {
                            field: Field::TiltDeg,
                            bound: Bound::Min,
                            ..
                        }
                    )
            }
            Self::ClearLimit { field, bound, .. } => {
                *field != Field::DirectionDeg && !(*field == Field::TiltDeg && *bound == Bound::Min)
            }
            _ => true,
        }
    }
}

// A pick is for one side only. Never fall back to an origin for a mismatched path.
fn valid_picks(picks: &[Selection], instances: &[&Target]) -> bool {
    picks.len() <= instances.len()
        && picks.iter().all(|pick| {
            !pick.snapshot.is_nil()
                && !pick.document.is_nil()
                && !pick.id.is_nil()
                && matches!(pick.kind, SelectionKind::Face | SelectionKind::Edge)
                && matches!(pick.path.as_slice(), [id] if !id.is_nil()
                    && instances.iter().any(|t| t.id().is_none_or(|instance| instance == *id)))
        })
        && picks.windows(2).all(|pair| {
            pair[0].snapshot == pair[1].snapshot
                && pair[0].document == pair[1].document
                && pair[0].id != pair[1].id
                && pair[0].path != pair[1].path
        })
}

pub const MAX_SAMPLES: usize = 16;

/// Read-only poses always start at the same committed model. No aliases or
/// newly created items can be referenced by this query.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(transform = crate::schema::samples))]
pub struct Sample {
    pub joint: Uuid,
    pub field: Field,
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 16)))]
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::coordinates))]
    pub values: Vec<f64>,
    #[cfg_attr(feature = "schema", schemars(transform = crate::schema::pair))]
    #[cfg_attr(feature = "schema", schemars(with = "[Uuid; 2]", default))]
    pub check_pair: Option<[Uuid; 2]>,
}

impl Sample {
    #[must_use]
    pub fn valid(&self) -> bool {
        !self.joint.is_nil()
            && (1..=MAX_SAMPLES).contains(&self.values.len())
            && self
                .values
                .iter()
                .all(|v| size(*v) && (self.field != Field::TiltDeg || (0.0..=180.0).contains(v)))
            && self
                .check_pair
                .is_none_or(|[a, b]| !a.is_nil() && !b.is_nil() && a != b)
    }
}

//! Live mirror, linear and circular patterns of sketch curves, with copies the pattern owns.

use super::sketch::{
    oval_start_id, projection_points, ById, Point2D, Sketch, SketchEntity, SketchPoint, ORIGIN,
};
use super::sketch_offset::{
    free_ends, offset_plan, offset_sides, turned_source, FreeEnds, OffsetPlan,
};
use super::sketch_polygon::{polygon_part, PolygonPart};
use super::sketch_spline::SplinePoint;
use crate::free_curve::{Cubic, FixedCurve};
use crate::number::Number;
use crate::operation::sketch_text::SketchText;
use crate::oval::{Oval, OvalPart};
use crate::profile::{same_circle, same_oval, Profile, RegionRef};
use crate::topo::name::{CurveFragmentKey, FragmentStart, RegionKey};
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// The most instances one pattern makes, all directions together.
pub const MAX_INSTANCES: u32 = 500;

/// The most points and curves the patterns of one sketch make together.
pub const MAX_COPIES: usize = 100_000;

/// The warning of a sketch whose patterns would make more than [`MAX_COPIES`].
pub const TOO_MANY_COPIES: &str =
    "The patterns of this sketch make too many copies, so the last ones make none.";

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SketchPattern {
    /// Lines, circles, arcs and projected edges to copy.
    pub sources: Vec<Uuid>,
    pub kind: PatternKind,
    /// The ids of the copies are made with [`mixed_copy_id`]. Absent in patterns made before it, whose
    /// copies of copies can share an id, since picks hold the ids of theirs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mixed_ids: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PatternKind {
    Mirror {
        axis: Uuid,
    },
    Linear {
        first: PatternRow,
        second: Option<PatternRow>,
    },
    Circular {
        center: Uuid,
        count: u32,
        /// Radians, negative turns clockwise.
        angle: f64,
        spread: AngleSpread,
    },
    /// Copies each source `distance` to its left, or to its right when listed in `right`.
    Offset {
        distance: f64,
        right: Vec<Uuid>,
    },
}

impl Eq for PatternKind {}

impl Hash for PatternKind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Mirror { axis } => {
                0u8.hash(state);
                axis.hash(state);
            }
            Self::Linear { first, second } => {
                1u8.hash(state);
                first.hash(state);
                second.hash(state);
            }
            Self::Circular {
                center,
                count,
                angle,
                spread,
            } => {
                2u8.hash(state);
                center.hash(state);
                count.hash(state);
                angle.to_bits().hash(state);
                spread.hash(state);
            }
            Self::Offset { distance, right } => {
                3u8.hash(state);
                distance.to_bits().hash(state);
                right.hash(state);
            }
        }
    }
}

/// Copies along a line from its start toward its end, the source counted as the first of `count`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PatternRow {
    pub direction: Uuid,
    pub count: u32,
    /// Negative runs backward along the line.
    pub spacing: f64,
}

impl Eq for PatternRow {}

impl Hash for PatternRow {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.direction.hash(state);
        self.count.hash(state);
        self.spacing.to_bits().hash(state);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AngleSpread {
    /// `count` instances spread evenly over the angle. A full turn stops one step short of the source.
    Total,
    /// The angle between neighboring instances.
    Step,
}

/// A number of a sketch pattern that can be typed as an expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PatternValue {
    Count,
    Spacing,
    SecondCount,
    SecondSpacing,
    Angle,
    Distance,
}

impl PatternValue {
    /// The step input with the same range and unit.
    #[must_use]
    pub const fn number(self) -> Number {
        match self {
            Self::Count | Self::SecondCount => Number::Count,
            Self::Spacing | Self::SecondSpacing | Self::Distance => Number::Spacing,
            Self::Angle => Number::Angle,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Count => "Count",
            Self::Spacing => "Spacing",
            Self::SecondCount => "Count 2",
            Self::SecondSpacing => "Spacing 2",
            Self::Angle => "Angle",
            Self::Distance => "Distance",
        }
    }

    /// Whether the value is in range, in the unit of its [`Number`].
    #[must_use]
    pub fn accepts(self, value: f64) -> bool {
        self.number().accepts(value)
            && (self.number() != Number::Count || value <= f64::from(MAX_INSTANCES))
    }

    /// One line telling what the field accepts.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Count | Self::SecondCount => {
                "Enter a whole number from 2 up, at most 500 instances in all."
            }
            Self::Spacing | Self::SecondSpacing | Self::Angle | Self::Distance => {
                self.number().hint()
            }
        }
    }

    /// The values a pattern of this kind has.
    #[must_use]
    pub const fn of(kind: &PatternKind) -> &'static [Self] {
        match kind {
            PatternKind::Mirror { .. } => &[],
            PatternKind::Linear { second: None, .. } => &[Self::Count, Self::Spacing],
            PatternKind::Linear {
                second: Some(_), ..
            } => &[
                Self::Count,
                Self::Spacing,
                Self::SecondCount,
                Self::SecondSpacing,
            ],
            PatternKind::Circular { .. } => &[Self::Count, Self::Angle],
            PatternKind::Offset { .. } => &[Self::Distance],
        }
    }

    /// The value as its field shows it, degrees for angles.
    #[must_use]
    pub fn get(self, kind: &PatternKind) -> Option<f64> {
        match (self, kind) {
            (Self::Count, PatternKind::Linear { first, .. }) => Some(f64::from(first.count)),
            (Self::Spacing, PatternKind::Linear { first, .. }) => Some(first.spacing),
            (
                Self::SecondCount,
                PatternKind::Linear {
                    second: Some(row), ..
                },
            ) => Some(f64::from(row.count)),
            (
                Self::SecondSpacing,
                PatternKind::Linear {
                    second: Some(row), ..
                },
            ) => Some(row.spacing),
            (Self::Count, PatternKind::Circular { count, .. }) => Some(f64::from(*count)),
            (Self::Angle, PatternKind::Circular { angle, .. }) => Some(angle.to_degrees()),
            (Self::Distance, PatternKind::Offset { distance, .. }) => Some(*distance),
            _ => None,
        }
    }

    /// Writes a value as its field shows it.
    // Parsing only accepts whole counts from 2 up to `MAX_INSTANCES`.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub const fn set(self, kind: &mut PatternKind, value: f64) {
        match (self, kind) {
            (Self::Count, PatternKind::Linear { first, .. }) => first.count = value as u32,
            (Self::Spacing, PatternKind::Linear { first, .. }) => first.spacing = value,
            (
                Self::SecondCount,
                PatternKind::Linear {
                    second: Some(row), ..
                },
            ) => {
                row.count = value as u32;
            }
            (
                Self::SecondSpacing,
                PatternKind::Linear {
                    second: Some(row), ..
                },
            ) => {
                row.spacing = value;
            }
            (Self::Count, PatternKind::Circular { count, .. }) => *count = value as u32,
            (Self::Angle, PatternKind::Circular { angle, .. }) => *angle = value.to_radians(),
            (Self::Distance, PatternKind::Offset { distance, .. }) => *distance = value,
            _ => {}
        }
    }
}

/// Which pattern instance a copy belongs to and what it copies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatternCopy {
    pub pattern: Uuid,
    pub source: Uuid,
    /// The instance: [`linear_instance`] for linear patterns, the turn count for circular ones, 1 for a mirror or an offset.
    pub index: u32,
}

/// How a picked region relates to a sketch pattern, recorded at pick time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PatternRegion {
    pub pattern: Uuid,
    /// Picked in every instance, so it follows the count.
    pub follows: bool,
}

/// What the pattern mark of a pick decides about it.
pub(crate) enum CopyPick {
    /// It picks the regions with the boundaries `all`, one per instance, `own` in its own.
    Family {
        own: Vec<CurveFragmentKey>,
        all: Vec<Vec<CurveFragmentKey>>,
    },
    /// A copy a followed pattern no longer makes: the rest of its family covers it.
    Dropped,
    Gone,
}

const COPY_SALT: u128 = 0x3c6e_f372_fe94_f82b_a54f_f53a_5f1d_36f1;

pub(crate) const fn copy_base(pattern: Uuid, source: Uuid) -> u128 {
    pattern.as_u128() ^ source.as_u128().rotate_left(64) ^ COPY_SALT
}

/// Id of what `pattern` makes of point or entity `source` in instance `index`, in patterns without
/// [`SketchPattern::mixed_ids`] and for what the Move dialog copies.
///
/// Two copies of copies of a polygon's corners can share an id, since turning a source twice puts
/// the number of its corner back where the instance goes.
#[must_use]
pub fn copy_id(pattern: Uuid, source: Uuid, index: u32) -> Uuid {
    Uuid::from_u128(copy_base(pattern, source) ^ u128::from(index))
}

const MIXED_COPY_SALT: u128 = 0x9b05_688c_2b3e_6c1f_1f83_d9ab_fb41_bd6b;

/// `n` scrambled so that a change of its low bits reaches the others, no two alike.
const fn mix(n: u128) -> u128 {
    // An odd factor and a shift onto itself can both be undone.
    let n = n.wrapping_mul(0x2360_ed05_1fc6_5da4_4385_df64_9fcc_f645);
    let n = (n ^ (n >> 64)).wrapping_mul(0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835);
    n ^ (n >> 64)
}

const fn mixed_copy_base(pattern: Uuid, source: Uuid) -> u128 {
    pattern.as_u128() ^ mix(source.as_u128()) ^ MIXED_COPY_SALT
}

/// Id of the copy of point or entity `source` in instance `index` of `pattern`, which copies of
/// copies share with nothing else.
#[must_use]
pub fn mixed_copy_id(pattern: Uuid, source: Uuid, index: u32) -> Uuid {
    Uuid::from_u128(mixed_copy_base(pattern, source) ^ u128::from(index))
}

/// Instance index of the copy `column` steps along the first direction and `row` along the second of a linear pattern.
#[must_use]
pub const fn linear_instance(column: u32, row: u32) -> u32 {
    column | row << 16
}

/// Columns and rows of a linear pattern, rows cut so the instances stay within [`MAX_INSTANCES`].
pub(crate) fn row_counts(first: &PatternRow, second: Option<&PatternRow>) -> (u32, u32) {
    let columns = first.count.clamp(1, MAX_INSTANCES);
    let rows = second.map_or(1, |row| row.count.clamp(1, MAX_INSTANCES / columns));
    (columns, rows)
}

impl PatternKind {
    /// Instance indices of the copies, the source's instance 0 left out.
    #[must_use]
    pub fn instances(&self) -> Vec<u32> {
        match self {
            Self::Mirror { .. } | Self::Offset { .. } => vec![1],
            Self::Linear { first, second } => {
                let (columns, rows) = row_counts(first, second.as_ref());
                (0..rows)
                    .flat_map(|j| (0..columns).map(move |i| linear_instance(i, j)))
                    .filter(|index| *index != 0)
                    .collect()
            }
            Self::Circular { count, .. } => (1..(*count).clamp(1, MAX_INSTANCES)).collect(),
        }
    }

    /// Whether the pattern makes instance `index`.
    #[must_use]
    pub fn has_instance(&self, index: u32) -> bool {
        match self {
            Self::Mirror { .. } | Self::Offset { .. } => index == 1,
            Self::Linear { first, second } => {
                let (columns, rows) = row_counts(first, second.as_ref());
                index != 0 && index & 0xffff < columns && index >> 16 < rows
            }
            Self::Circular { count, .. } => index != 0 && index < (*count).clamp(1, MAX_INSTANCES),
        }
    }

    /// Whether the counts make at most [`MAX_INSTANCES`] instances together.
    #[must_use]
    pub fn fits(&self) -> bool {
        match self {
            Self::Mirror { .. } | Self::Offset { .. } => true,
            Self::Linear { first, second } => {
                u64::from(first.count) * second.map_or(1, |row| u64::from(row.count))
                    <= u64::from(MAX_INSTANCES)
            }
            Self::Circular { count, .. } => *count <= MAX_INSTANCES,
        }
    }

    /// `shown` held to the most instances the pattern fits when `value` is a count, with the other direction's count.
    #[must_use]
    pub fn capped(&self, value: PatternValue, shown: f64) -> f64 {
        let others = match (self, value) {
            (
                Self::Linear {
                    second: Some(row), ..
                },
                PatternValue::Count,
            ) => row.count,
            (Self::Linear { first, .. }, PatternValue::SecondCount) => first.count,
            (_, PatternValue::Count | PatternValue::SecondCount) => 1,
            _ => return shown,
        };
        shown.min(f64::from(MAX_INSTANCES / others.max(1)))
    }

    /// The turn between neighboring instances of a circular pattern.
    #[must_use]
    pub fn circular_step(count: u32, angle: f64, spread: AngleSpread) -> f64 {
        match spread {
            AngleSpread::Step => angle,
            AngleSpread::Total if angle.abs() >= std::f64::consts::TAU - 1e-9 => {
                angle / f64::from(count.max(1))
            }
            AngleSpread::Total => angle / f64::from(count.max(2) - 1),
        }
    }

    /// The lines or center point referenced besides the sources.
    #[must_use]
    pub fn references(&self) -> Vec<Uuid> {
        match self {
            Self::Mirror { axis } => vec![*axis],
            Self::Linear { first, second } => std::iter::once(first.direction)
                .chain(second.map(|r| r.direction))
                .collect(),
            Self::Circular { center, .. } => vec![*center],
            Self::Offset { .. } => vec![],
        }
    }

    /// Whether the axis, directions or center of the pattern still exist.
    #[must_use]
    pub fn has_references(&self, sketch: &Sketch) -> bool {
        match self {
            Self::Circular { center, .. } => sketch.has_point(*center),
            kind => kind
                .references()
                .iter()
                .all(|line| sketch.entity(*line).is_some()),
        }
    }
}

/// The warning of a sketch holding an offset whose distance turned a copy around.
pub const OFFSET_TOO_LARGE: &str =
    "An offset turns a curve around or shrinks it to nothing, check its distance.";

impl SketchPattern {
    /// A new pattern, as opposed to one read from a project.
    #[must_use]
    pub const fn new(sources: Vec<Uuid>, kind: PatternKind) -> Self {
        Self {
            sources,
            kind,
            mixed_ids: true,
        }
    }

    /// Id of the copy of point or entity `source` in instance `index` of this pattern, whose id is `id`.
    #[must_use]
    pub fn copy_id(&self, id: Uuid, source: Uuid, index: u32) -> Uuid {
        Uuid::from_u128(self.copy_base(id, source) ^ u128::from(index))
    }

    /// The ids of the copies of `source` in this pattern, `id`, without the instance in their low 32 bits.
    pub(crate) const fn copy_base(&self, id: Uuid, source: Uuid) -> u128 {
        if self.mixed_ids {
            mixed_copy_base(id, source)
        } else {
            copy_base(id, source)
        }
    }

    /// The ids of the copies of `sources` in every instance of this pattern, `id`.
    pub(crate) fn copies_of(&self, id: Uuid, sources: &[Uuid]) -> Vec<Uuid> {
        let instances = self.kind.instances().into_iter();
        let copies = |index| {
            sources
                .iter()
                .map(move |source| self.copy_id(id, *source, index))
        };
        instances.flat_map(copies).collect()
    }

    /// The instance `copy` is of `source` in this pattern, `id`, whether or not it still exists.
    pub(crate) fn copy_index(&self, id: Uuid, source: Uuid, copy: Uuid) -> Option<u32> {
        u32::try_from(copy.as_u128() ^ self.copy_base(id, source))
            .ok()
            .filter(|index| *index != 0)
    }

    /// How an offset places its copies, `None` for other patterns.
    pub(crate) fn offset_plan(&self, sketch: &Sketch) -> Option<OffsetPlan> {
        match &self.kind {
            PatternKind::Offset { distance, right } => {
                Some(offset_plan(sketch, &self.sources, *distance, right))
            }
            _ => None,
        }
    }

    /// Sets the side of each source of an offset from how its chain runs in `sketch`, keeping the side of the sources `kept` holds.
    pub fn resolve_offset_sides(&mut self, sketch: &Sketch, kept: Option<&Self>) {
        let PatternKind::Offset { right, .. } = &mut self.kind else {
            return;
        };
        let resolved = offset_sides(sketch, &self.sources);
        let had = |id: &Uuid| match kept.map(|k| (&k.sources, &k.kind)) {
            Some((sources, PatternKind::Offset { right, .. })) if sources.contains(id) => {
                Some(right.contains(id))
            }
            _ => None,
        };
        *right = self
            .sources
            .iter()
            .copied()
            .filter(|id| had(id).unwrap_or_else(|| resolved.contains(id)))
            .collect();
    }

    /// Whether the pattern may copy `id`: a curve, drawn or resolved from a projected edge, that is no copy and none of its references. An offset takes no text.
    #[must_use]
    pub fn can_copy(&self, sketch: &Sketch, id: Uuid) -> bool {
        let entity = sketch.entities.iter().find(|(i, _)| *i == id);
        entity.is_some_and(|(_, entity)| self.copies(entity))
            && sketch.pattern_copy(id).is_none()
            && !self.kind.references().contains(&id)
    }

    /// Whether the pattern copies curves like `entity`. An offset takes no text.
    const fn copies(&self, entity: &SketchEntity) -> bool {
        is_curve(entity)
            && !(matches!(entity, SketchEntity::Text(_))
                && matches!(self.kind, PatternKind::Offset { .. }))
    }

    /// Every curve of `sketch` the pattern [may copy](Self::can_copy), found at once.
    #[must_use]
    pub fn copyable(&self, sketch: &Sketch) -> Vec<Uuid> {
        let copies: HashSet<Uuid> = sketch
            .patterns
            .iter()
            .flat_map(|(id, pattern)| {
                pattern.kind.instances().into_iter().flat_map(move |index| {
                    let sources = pattern.sources.iter();
                    sources.map(move |source| pattern.copy_id(*id, *source, index))
                })
            })
            .collect();
        let references = self.kind.references();
        sketch
            .entities
            .iter()
            .filter(|(id, entity)| {
                self.copies(entity) && !copies.contains(id) && !references.contains(id)
            })
            .map(|(id, _)| *id)
            .collect()
    }

    /// The curves a pick of `id` adds or removes: a side or the circle of a polygon stands for its sides and circle, except in an offset, which copies chains.
    #[must_use]
    pub fn copy_set(&self, sketch: &Sketch, id: Uuid) -> Vec<Uuid> {
        let polygon = sketch
            .polygon_of(id)
            .filter(|(_, part)| matches!(part, PolygonPart::Side(_) | PolygonPart::Circle))
            .filter(|_| !matches!(self.kind, PatternKind::Offset { .. }));
        match polygon {
            Some((polygon, _)) => sketch
                .polygon_curves(polygon)
                .into_iter()
                .filter(|c| self.can_copy(sketch, *c))
                .collect(),
            None => vec![id],
        }
    }

    /// After its references changed from those of `before`, lets the pattern copy each polygon it copied whole as a whole again, leaving out a side that is now one of its references and taking back a side that no longer is.
    pub fn keep_polygons_whole(&mut self, sketch: &Sketch, before: &PatternKind) {
        let earlier = before.references();
        if matches!(self.kind, PatternKind::Offset { .. }) || self.kind.references() == earlier {
            return;
        }
        for (polygon, _) in &sketch.polygons {
            let curves = sketch.polygon_curves(*polygon);
            let held = |c: &Uuid| self.sources.contains(c);
            if !curves.iter().any(held) || !curves.iter().filter(|c| !earlier.contains(c)).all(held)
            {
                continue;
            }
            let whole: Vec<Uuid> = curves
                .iter()
                .copied()
                .filter(|c| self.can_copy(sketch, *c))
                .collect();
            let at = self
                .sources
                .iter()
                .position(|s| curves.contains(s))
                .unwrap_or(self.sources.len());
            self.sources.retain(|s| !curves.contains(s));
            self.sources.splice(at..at, whole);
        }
    }

    /// The curves bounding a region with `boundary` that the pattern may copy, each once, a drawn curve on a projected one standing for it.
    #[must_use]
    pub fn region_curves(
        &self,
        sketch: &Sketch,
        profile: &Profile,
        boundary: &[CurveFragmentKey],
    ) -> Vec<Uuid> {
        let mut curves: Vec<Uuid> = Vec::new();
        let coverings = sketch.coverings();
        for key in boundary {
            let own = Some(key.entity).filter(|c| self.can_copy(sketch, *c));
            let drawn = own.filter(|c| !coverings.is_projection(*c)).or_else(|| {
                profile
                    .tracing(sketch, key)
                    .into_iter()
                    .find(|c| self.can_copy(sketch, *c) && !coverings.is_projection(*c))
            });
            let curve = drawn.or_else(|| own.map(|c| coverings.of(c).unwrap_or(c)));
            for curve in curve.map_or_default(|c| self.copy_set(sketch, c)) {
                if !curves.contains(&curve) {
                    curves.push(curve);
                }
            }
        }
        curves
    }

    /// Adds the curves bounding a region of `profile` it may copy, or removes them once it copies each, keeping those of the other regions it copies whole. Which regions it copies whole is judged without the copies of every pattern, so the strip between a curve and its copy keeps nothing and another pattern's copy crossing a picked region drops it whole. `false` when the pick changes nothing.
    pub fn toggle_region(
        &mut self,
        sketch: &Sketch,
        profile: &Profile,
        boundary: &[CurveFragmentKey],
    ) -> bool {
        let mut curves = self.region_curves(sketch, profile, boundary);
        let before = self.sources.clone();
        if curves.iter().all(|c| self.sources.contains(c)) {
            let mut bare = sketch.clone();
            bare.entities
                .retain(|(id, _)| sketch.pattern_copy(*id).is_none());
            let bare_profile = crate::profile::build_profile(Uuid::nil(), &bare);
            let others_copy = boundary.iter().any(|key| {
                sketch
                    .pattern_copy(key.entity)
                    .is_some_and(|copy| !self.sources.contains(&copy.source))
            });
            let clicked = profile
                .regions
                .iter()
                .find(|region| region.key.boundary == boundary)
                .and_then(|region| bare_profile.area_containing(region.probe))
                .filter(|_| !curves.is_empty() || others_copy);
            if let Some(clicked) = clicked {
                for curve in self.region_curves(&bare, &bare_profile, &clicked.key.boundary) {
                    if !curves.contains(&curve) {
                        curves.push(curve);
                    }
                }
            }
            let same = |other: &[Uuid]| {
                other.len() == curves.len() && other.iter().all(|c| curves.contains(c))
            };
            let kept: HashSet<Uuid> = bare_profile
                .regions
                .iter()
                .filter(|region| clicked.is_none_or(|c| region.key.boundary != c.key.boundary))
                .map(|region| self.region_curves(&bare, &bare_profile, &region.key.boundary))
                .filter(|other| {
                    !other.is_empty()
                        && !same(other)
                        && other.iter().all(|c| self.sources.contains(c))
                })
                .flatten()
                .collect();
            self.sources
                .retain(|s| !curves.contains(s) || kept.contains(s));
        } else {
            curves.retain(|c| !self.sources.contains(c));
            self.sources.extend(curves);
        }
        self.sources != before
    }

    /// Points of the sources, each once. An offset copies only the ends of its sources.
    #[must_use]
    pub fn source_points(&self, sketch: &Sketch) -> Vec<Uuid> {
        let mut points: Vec<Uuid> = Vec::new();
        let mut seen = HashSet::new();
        for (_, point) in self.copied_points(sketch) {
            if seen.insert(point) {
                points.push(point);
            }
        }
        points
    }

    /// The points of the sources, each with the id its copies derive from (`ProjectedPoints::copy_points`). A projected edge without its curve lists every point one can have.
    pub(crate) fn copied_points(&self, sketch: &Sketch) -> Vec<(Uuid, Uuid)> {
        let offset = matches!(self.kind, PatternKind::Offset { .. });
        let points = |entity: &SketchEntity| match entity {
            SketchEntity::Line { start, end } | SketchEntity::Arc { start, end, .. } if offset => {
                vec![*start, *end]
            }
            entity if offset => free_ends(entity)
                .and_then(FreeEnds::points)
                .into_iter()
                .flatten()
                .collect(),
            entity => entity.points(),
        };
        let projected = sketch.projected_points();
        let mut copied: Vec<(Uuid, Uuid)> = Vec::new();
        let mut keys = HashSet::new();
        for source in &self.sources {
            let own = match sketch.entity(*source) {
                Some(SketchEntity::Projected { .. }) => projection_points(*source)
                    .into_iter()
                    .take(if offset { 2 } else { 5 })
                    .map(|p| (p, p))
                    .collect(),
                Some(entity) => {
                    let at = points(&entity);
                    let start = entity.oval().map(|oval| oval_start_id(oval.major));
                    let start = start.filter(|id| !offset && sketch.point_position(*id).is_some());
                    points(&projected.copy_points(*source, entity))
                        .into_iter()
                        .zip(at)
                        .chain(start.map(|id| (id, id)))
                        .collect()
                }
                None => vec![],
            };
            for (key, point) in own {
                if keys.insert(key) {
                    copied.push((key, point));
                }
            }
        }
        copied
    }

    /// The point a center pick on `picked` takes for this pattern, `pattern`: `picked` unless it is a source point, a copy or follows the pattern's copies, else another point on its spot that is and does not.
    #[must_use]
    pub fn center_pick(&self, sketch: &Sketch, pattern: Uuid, picked: Uuid) -> Option<Uuid> {
        let owned = self.source_points(sketch);
        let free = |id: &Uuid| {
            !owned.contains(id)
                && sketch.pattern_copy(*id).is_none()
                && !sketch.follows_copies_of(*id, pattern)
        };
        if free(&picked) {
            return Some(picked);
        }
        let at = sketch.point_position(picked)?;
        sketch
            .points
            .iter()
            .map(|(id, _)| *id)
            .chain([ORIGIN])
            .filter(|id| {
                sketch
                    .point_position(*id)
                    .is_some_and(|p| p.distance(at) <= SAME_SPOT)
            })
            .find(free)
    }
}

/// Whether `entity` is a curve whose geometry is known, which a pattern can copy.
const fn is_curve(entity: &SketchEntity) -> bool {
    matches!(
        entity,
        SketchEntity::Line { .. }
            | SketchEntity::Circle { .. }
            | SketchEntity::Arc { .. }
            | SketchEntity::Spline { .. }
            | SketchEntity::Curve(_)
            | SketchEntity::Text(_)
            | SketchEntity::Ellipse { .. }
            | SketchEntity::EllipticalArc { .. }
    )
}

/// Points closer than this share a spot, as coincident points do after a solve.
const SAME_SPOT: f64 = 1e-6;

impl Sketch {
    /// Keeps the copy of circle `id`, which became an arc, on the side of the circle it had.
    pub(crate) fn offset_circle_to_arc(&mut self, id: Uuid) {
        // An arc runs counterclockwise, so its outside is on its right, where a circle's copy moves.
        for (_, pattern) in &mut self.patterns {
            if let PatternKind::Offset { right, .. } = &mut pattern.kind {
                if pattern.sources.contains(&id) && !right.contains(&id) {
                    right.push(id);
                }
            }
        }
    }

    /// Lets each pattern holding every side of polygon `id` with `before` sides, besides a side it mirrors about or runs along, hold all `after` of them, an offset on the side its first side has.
    pub(crate) fn follow_polygon_sides(&mut self, id: Uuid, before: u32, after: u32) {
        let side = |k| polygon_part(id, PolygonPart::Side(k));
        for (_, pattern) in &mut self.patterns {
            // A side the pattern mirrors about or runs along is no curve it copies.
            let references = pattern.kind.references();
            let old: Vec<Uuid> = (0..before)
                .map(side)
                .filter(|s| !references.contains(s))
                .collect();
            let new: Vec<Uuid> = (0..after)
                .map(side)
                .filter(|s| !references.contains(s))
                .collect();
            if old.is_empty() || !old.iter().all(|s| pattern.sources.contains(s)) {
                continue;
            }
            let at = pattern
                .sources
                .iter()
                .position(|s| old.contains(s))
                .unwrap_or(pattern.sources.len());
            pattern.sources.retain(|s| !old.contains(s));
            pattern.sources.splice(at..at, new.iter().copied());
            if let PatternKind::Offset { right, .. } = &mut pattern.kind {
                let flipped = right.contains(&old[0]);
                right.retain(|s| !old.contains(s));
                if flipped {
                    right.extend(new.iter().copied());
                }
            }
        }
    }

    /// The patterns that make copies: the first ones that keep within [`MAX_COPIES`] together.
    pub(crate) fn copying_patterns(&self) -> &[(Uuid, SketchPattern)] {
        let mut left = MAX_COPIES;
        let mut take = |instances: usize, items: usize| {
            let rest = instances
                .checked_mul(items)
                .and_then(|copies| left.checked_sub(copies));
            left = rest.unwrap_or(left);
            rest.is_some()
        };
        let past = self.patterns.iter().position(|(_, pattern)| {
            let instances = pattern.kind.instances().len();
            !(take(instances, pattern.sources.len())
                && take(instances, pattern.copied_points(self).len()))
        });
        &self.patterns[..past.unwrap_or(self.patterns.len())]
    }

    /// Whether the patterns would make more than [`MAX_COPIES`], so that the last ones make none.
    #[must_use]
    pub fn too_many_copies(&self) -> bool {
        self.copying_patterns().len() < self.patterns.len()
    }

    /// The id that names the cuts by each arc of [`Sketch::from_circles`] and by each pattern copy
    /// of one: that of the circle it was trimmed from, for a copy of the one the pattern makes of
    /// that circle. Arcs that no longer lie on it have a name of their own
    /// ([`Sketch::named_by_circle`]).
    pub(crate) fn circles_of_arcs(&self) -> HashMap<Uuid, Uuid> {
        let mut circles = HashMap::new();
        if self.from_circles.is_empty() {
            return circles;
        }
        let copies = self.pattern_copies();
        let mut arcs = self.from_circles.clone();
        while !arcs.is_empty() {
            circles.extend(self.named_by_circle(arcs));
            // Copies of copies follow in the next round.
            arcs = (copies.iter())
                .filter(|(id, _)| !circles.contains_key(id))
                .filter_map(|(id, copy)| {
                    let circle = circles.get(&copy.source)?;
                    let pattern = self.pattern(copy.pattern)?;
                    Some((*id, pattern.copy_id(copy.pattern, *circle, copy.index)))
                })
                .collect();
        }
        circles
    }

    /// The circle or ellipse arc `id` lies on.
    fn circle_under(&self, id: Uuid) -> Option<Round> {
        match self.entity(id)? {
            SketchEntity::Arc { center, start, .. } => {
                let center = self.point_position(center)?;
                let radius = center.distance(self.point_position(start)?);
                Some(Round::Circle(center, radius))
            }
            entity @ SketchEntity::EllipticalArc { .. } => {
                Some(Round::Oval(OvalPart::of(self, &entity)?.oval))
            }
            _ => None,
        }
    }

    /// `arcs`, each with the circle it was trimmed from, with the name of its cuts instead. Arcs
    /// of one circle can come apart when their radii change, so only those on one circle now share
    /// a name. The circle's own goes with the arc that has its id, or with the first one when that
    /// arc is gone. The others go by the first of those on their circle. The first is the one
    /// recorded first, as the arc a later trim adds can have any id and must not rename the rest.
    fn named_by_circle(&self, mut arcs: Vec<(Uuid, Uuid)>) -> Vec<(Uuid, Uuid)> {
        arcs.sort_by_key(|(id, circle)| id != circle);
        let mut found: Vec<(Uuid, Uuid, Round)> = Vec::new();
        let mut named = Vec::new();
        for (id, circle) in arcs {
            // A pattern can fail to make a copy, which cuts nothing then.
            let Some(lies_on) = self.circle_under(id) else {
                named.push((id, id));
                continue;
            };
            let mut known = found.iter().filter(|(of, ..)| *of == circle).peekable();
            let first = known.peek().is_none();
            let there = known.find(|(.., other)| other.is(&lies_on));
            let name = there.map_or(if first { circle } else { id }, |(_, name, _)| *name);
            if there.is_none() {
                found.push((circle, name, lies_on));
            }
            named.push((id, name));
        }
        named
    }

    /// Keeps the names of the cuts by each arc as they were in `before`, after a change that
    /// deleted an arc. Without its arc the name of a circle would go to one that had left it, so
    /// such an arc is recorded with the name it had.
    pub(super) fn keep_circles(&mut self, before: &HashMap<Uuid, Uuid>) {
        // The name an arc gives back can go to the next one, so this ends when none changes.
        loop {
            let now = self.circles_of_arcs();
            let mut kept = true;
            for (id, circle) in &mut self.from_circles {
                let name = before.get(id).filter(|name| now.get(id) != Some(name));
                if let Some(name) = name.filter(|name| *name != circle) {
                    *circle = *name;
                    kept = false;
                }
            }
            if kept {
                return;
            }
        }
    }

    /// Every point and entity the patterns generate, in generation order.
    #[must_use]
    pub fn pattern_copies(&self) -> Vec<(Uuid, PatternCopy)> {
        let mut out = Vec::new();
        for (pattern_id, pattern) in self.copying_patterns() {
            let points: Vec<Uuid> = pattern
                .copied_points(self)
                .into_iter()
                .map(|(key, _)| key)
                .collect();
            for index in pattern.kind.instances() {
                for source in points.iter().chain(&pattern.sources) {
                    out.push((
                        pattern.copy_id(*pattern_id, *source, index),
                        PatternCopy {
                            pattern: *pattern_id,
                            source: *source,
                            index,
                        },
                    ));
                }
            }
        }
        out
    }

    /// The pattern copy `id` was derived as, whether or not its instance still exists.
    fn decode_copy(&self, id: Uuid) -> Option<PatternCopy> {
        self.patterns.iter().find_map(|(pattern_id, pattern)| {
            let decode = |source: Uuid| {
                let index = pattern.copy_index(*pattern_id, source, id)?;
                Some(PatternCopy {
                    pattern: *pattern_id,
                    source,
                    index,
                })
            };
            if let Some(copy) = pattern.sources.iter().copied().find_map(decode) {
                return Some(copy);
            }
            // Telling projected sources apart reads the whole sketch, so only for an id that fits one of their points.
            let fits = |source: &Uuid| {
                let drawn = self.entity(*source).map_or_default(|e| e.points());
                projection_points(*source)
                    .into_iter()
                    .chain(drawn)
                    .any(|point| decode(point).is_some())
            };
            if !pattern.sources.iter().any(fits) {
                return None;
            }
            pattern
                .copied_points(self)
                .into_iter()
                .find_map(|(key, _)| decode(key))
        })
    }

    /// What the copy `id` copies, `None` for other ids.
    #[must_use]
    pub fn pattern_copy(&self, id: Uuid) -> Option<PatternCopy> {
        self.decode_copy(id).filter(|copy| {
            self.pattern(copy.pattern)
                .is_some_and(|p| p.kind.has_instance(copy.index))
        })
    }

    /// The pattern a missing entity was a copy of, recognized from its derived id.
    #[must_use]
    pub fn removed_copy_of(&self, id: Uuid) -> Option<Uuid> {
        if self.entities.iter().any(|(i, _)| *i == id) {
            return None;
        }
        self.decode_copy(id).map(|copy| copy.pattern)
    }

    /// Whether `id` is a point of the sketch, of one of its projected edges or of a copy of one.
    pub(crate) fn has_point(&self, id: Uuid) -> bool {
        self.point_position(id).is_some()
            || self.entities.iter().any(|(e, entity)| {
                matches!(entity, SketchEntity::Projected { .. })
                    && projection_points(*e).contains(&id)
            })
            || self
                .pattern_copy(id)
                .is_some_and(|copy| self.awaits_projection(copy.source))
    }

    /// The end points of line `id`, `None` while it has no position.
    fn line_ends(&self, id: Uuid) -> Option<((f64, f64), (f64, f64))> {
        let SketchEntity::Line { start, end } = self.entity(id)? else {
            return None;
        };
        let (a, b) = (self.point_position(start)?, self.point_position(end)?);
        Some(((a.x, a.y), (b.x, b.y)))
    }

    /// Where instance `index` of a pattern of `kind` puts point `p`, `None` while a reference has no position and for an offset, which places whole chains.
    #[must_use]
    pub fn pattern_place(&self, kind: &PatternKind, index: u32, p: Point2D) -> Option<Point2D> {
        use sketch_solver::transform::{mirrored, rotated, translated};
        let p = (p.x, p.y);
        let placed = match kind {
            PatternKind::Linear { first, second } => {
                let mut out = p;
                for (row, step) in [
                    (Some(first), index & 0xffff),
                    (second.as_ref(), index >> 16),
                ] {
                    if let Some(row) = row.filter(|_| step > 0) {
                        out = translated(
                            out,
                            self.line_ends(row.direction)?,
                            f64::from(step) * row.spacing,
                        );
                    }
                }
                out
            }
            PatternKind::Circular {
                center,
                count,
                angle,
                spread,
            } => {
                let c = self.point_position(*center)?;
                let turn = f64::from(index) * PatternKind::circular_step(*count, *angle, *spread);
                rotated(p, (c.x, c.y), turn)
            }
            PatternKind::Mirror { axis } => mirrored(p, self.line_ends(*axis)?),
            PatternKind::Offset { .. } => return None,
        };
        Some(Point2D::new(placed.0, placed.1))
    }

    /// Brings the stored copies in line with the patterns, given the copies stored before the last
    /// change and, in one that settles, the whole sketch.
    pub(crate) fn reconcile_patterns(&mut self, before: &HashSet<Uuid>, sketch: Option<&Self>) {
        if before.is_empty() && self.patterns.is_empty() {
            if let Some(sketch) = sketch {
                self.place_changed(sketch);
            }
            return;
        }
        let mut gone: HashSet<Uuid> = HashSet::new();
        loop {
            self.prune_patterns(before);
            let generated: HashSet<Uuid> = self
                .pattern_copies()
                .into_iter()
                .map(|(id, _)| id)
                .collect();
            let mut removed: HashSet<Uuid> = before
                .iter()
                .filter(|id| !generated.contains(id) && !gone.contains(id))
                .copied()
                .collect();
            // Drawn curves snapped onto a removed copy point go with it, as with `DeletePoint`.
            let snapped: Vec<Uuid> = self
                .entities
                .iter()
                .filter(|(id, e)| {
                    !removed.contains(id) && e.points().iter().any(|p| removed.contains(p))
                })
                .map(|(i, _)| *i)
                .collect();
            removed.extend(snapped.iter().copied());
            let ends: HashSet<Uuid> = self
                .entities
                .iter()
                .filter(|(id, _)| snapped.contains(id))
                .flat_map(|(_, e)| e.points())
                .collect();
            let kept: HashSet<Uuid> = self
                .entities
                .iter()
                .filter(|(id, _)| !removed.contains(id))
                .flat_map(|(_, e)| e.points())
                .collect();
            removed.extend(ends.difference(&kept).copied());
            if !removed.is_empty() {
                self.constraints
                    .retain(|(_, c)| !c.refs().iter().any(|r| removed.contains(r)));
                self.entities.retain(|(i, _)| !removed.contains(i));
                self.points.retain(|(i, _)| !removed.contains(i));
                self.construction.retain(|i| !removed.contains(i));
            }
            gone.extend(removed);
            // A snapped curve another pattern copies takes that pattern's copies along too.
            let feeds_pattern = snapped
                .iter()
                .any(|s| self.patterns.iter().any(|(_, p)| p.sources.contains(s)));
            if !feeds_pattern {
                break;
            }
        }
        if let Some(sketch) = sketch {
            self.place_changed(sketch);
        } else {
            let ids: Vec<Uuid> = self.patterns.iter().map(|(id, _)| *id).collect();
            self.place_copies(&ids);
        }
        let copies = self.pattern_copies();
        let construction: Vec<Uuid> = copies
            .iter()
            .filter(|(_, copy)| self.construction.contains(&copy.source))
            .map(|(id, _)| *id)
            .collect();
        let generated: HashSet<Uuid> = copies.into_iter().map(|(id, _)| id).collect();
        self.construction
            .retain(|id| !before.contains(id) && !generated.contains(id));
        self.construction.extend(construction);
    }

    /// Adds the missing copies of `patterns` and places every copy from its source.
    pub(crate) fn place_copies(&mut self, patterns: &[Uuid]) {
        let mut entity_at: HashMap<Uuid, usize> = self
            .entities
            .iter()
            .enumerate()
            .map(|(at, (id, _))| (*id, at))
            .collect();
        let mut point_at: HashMap<Uuid, usize> = self
            .points
            .iter()
            .enumerate()
            .map(|(at, (id, _))| (*id, at))
            .collect();
        let projected = self.projected_points();
        let copying: HashMap<Uuid, SketchPattern> =
            self.copying_patterns().iter().cloned().collect();
        for (pattern_id, pattern) in patterns.iter().filter_map(|id| copying.get_key_value(id)) {
            let points = pattern.copied_points(self);
            let offset = pattern.offset_plan(self).map(|plan| {
                let placed = plan.positions(self);
                (plan, placed)
            });
            for index in pattern.kind.instances() {
                let copy = |source: Uuid| PatternCopy {
                    pattern: *pattern_id,
                    source,
                    index,
                };
                for (source, point) in &points {
                    let id = pattern.copy_id(*pattern_id, *source, index);
                    let from = point_at
                        .get(point)
                        .map(|&at| self.points[at].1.pos)
                        .or_else(|| self.point_position(*point));
                    let placed = match &offset {
                        Some((_, placed)) => placed.get(source).copied(),
                        None => from.and_then(|p| self.pattern_place(&pattern.kind, index, p)),
                    };
                    if let Some(&at) = point_at.get(&id) {
                        let stored = &mut self.points[at].1;
                        if let Some(pos) = placed {
                            stored.pos = pos;
                        }
                        stored.fixed = false;
                    } else if let Some(pos) = placed.or(from) {
                        // Projected sources have no position and no copies until the walk resolves them.
                        point_at.insert(id, self.points.len());
                        self.points.push((id, SketchPoint { pos, fixed: false }));
                    }
                }
                for source in &pattern.sources {
                    let Some(entity) = entity_at
                        .get(source)
                        .map(|&at| self.entities[at].1.clone())
                        .filter(|e| !matches!(e, SketchEntity::Projected { .. }))
                    else {
                        continue;
                    };
                    let entity = projected.copy_points(*source, entity);
                    let id = pattern.copy_id(*pattern_id, *source, index);
                    let copy = copy(*source);
                    let copied = match &offset {
                        Some((plan, placed)) if free_ends(&entity).is_some() => {
                            offset_curve(self, &entity, pattern, plan, placed, &copy)
                        }
                        Some((plan, _)) => Some(offset_entity(&entity, pattern, plan, &copy)),
                        None => copied_entity(&entity, pattern, &copy, |p| {
                            self.pattern_place(&pattern.kind, index, p)
                        }),
                    };
                    let Some(entity) = copied else {
                        continue;
                    };
                    if let Some(&at) = entity_at.get(&id) {
                        self.entities[at].1 = entity;
                    } else {
                        entity_at.insert(id, self.entities.len());
                        self.entities.push((id, entity));
                    }
                }
            }
        }
    }

    /// Places the copies of the patterns that copy point or circle `id`, a polygon it moves or measure from it.
    pub(crate) fn place_copies_from(&mut self, id: Uuid) {
        let polygon = self.polygon_of(id).map(|(polygon, _)| polygon);
        let affected: Vec<Uuid> = self
            .patterns
            .iter()
            .filter(|(_, pattern)| {
                pattern.sources.contains(&id)
                    || polygon.is_some_and(|polygon| {
                        pattern
                            .sources
                            .iter()
                            .any(|s| self.polygon_of(*s).is_some_and(|(p, _)| p == polygon))
                    })
                    || pattern
                        .sources
                        .iter()
                        .any(|s| self.entity(*s).is_some_and(|e| e.points().contains(&id)))
                    || pattern.kind.references().iter().any(|r| {
                        *r == id || self.entity(*r).is_some_and(|e| e.points().contains(&id))
                    })
            })
            .map(|(pattern_id, _)| *pattern_id)
            .collect();
        if !affected.is_empty() {
            self.place_copies(&affected);
        }
    }

    /// Drops missing or copied sources, then patterns without sources or with a missing reference.
    fn prune_patterns(&mut self, before: &HashSet<Uuid>) {
        let curves: HashSet<Uuid> = self
            .entities
            .iter()
            .filter(|(id, e)| !before.contains(id) && e.projected_vertex(*id).is_none())
            .map(|(id, _)| *id)
            .collect();
        let mut patterns = std::mem::take(&mut self.patterns);
        for (_, pattern) in &mut patterns {
            pattern.sources.retain(|s| curves.contains(s));
            // The copy of a text stands on the copy of its line.
            for line in lines_of_texts(self, &pattern.sources) {
                if curves.contains(&line) && !pattern.sources.contains(&line) {
                    pattern.sources.push(line);
                }
            }
        }
        patterns.retain(|(_, pattern)| {
            !pattern.sources.is_empty() && pattern.kind.has_references(self)
        });
        self.patterns = patterns;
    }

    /// Sets a value of pattern `id` as its field shows it, adding or removing copies.
    pub fn set_pattern_value(&mut self, id: Uuid, value: PatternValue, shown: f64) {
        let Some(mut pattern) = self.pattern(id).cloned() else {
            return;
        };
        value.set(&mut pattern.kind, shown);
        crate::operation::Operation::apply_change(
            self,
            super::sketch::SketchChange::SetPattern { id, pattern },
        );
    }

    /// The first source of offset `id` that its distance turns around or shrinks to nothing, from the placed copies.
    #[must_use]
    pub fn offset_too_large(&self, id: Uuid) -> Option<Uuid> {
        let pattern = self.pattern(id)?;
        let plan = pattern.offset_plan(self)?;
        let by_id = self.by_id();
        let copies: HashMap<Uuid, Point2D> = plan
            .points
            .iter()
            .filter_map(|(source, _)| {
                Some((
                    *source,
                    by_id.point_position(pattern.copy_id(id, *source, 1))?,
                ))
            })
            .collect();
        turned_source(self, &plan, &copies, &pattern.sources)
    }

    /// The middle of the source of offset `id` that lies highest in the sketch, the leftmost of those level with it, and the matching point on its copy.
    #[must_use]
    pub fn offset_span(&self, id: Uuid) -> Option<(Point2D, Point2D)> {
        let pattern = self.pattern(id)?;
        let plan = pattern.offset_plan(self)?;
        let by_id = self.by_id();
        pattern
            .sources
            .iter()
            .filter_map(|source| match plan.free_copy(self, *source) {
                Some((moved, [from, to])) => Some(moved.across(f64::midpoint(from, to))),
                None => by_id.offset_span_of(id, pattern, *source),
            })
            .reduce(|best, span| {
                let (a, b) = (best.0, span.0);
                let higher = b.y - a.y > SAME_SPOT || ((b.y - a.y).abs() <= SAME_SPOT && b.x < a.x);
                if higher {
                    span
                } else {
                    best
                }
            })
    }

    /// The source and how far to its left it is moved when curve `id` is the offset copy of a spline, ellipse or projected curve.
    pub(super) fn offset_of(&self, id: Uuid) -> Option<(Uuid, f64)> {
        let copy = self.pattern_copy(id)?;
        let plan = self.pattern(copy.pattern)?.offset_plan(self)?;
        let moved = plan.free.iter().find(|(source, _)| *source == copy.source);
        moved.copied()
    }

    #[must_use]
    pub fn pattern(&self, id: Uuid) -> Option<&SketchPattern> {
        self.patterns.iter().find(|(i, _)| *i == id).map(|(_, p)| p)
    }

    /// The pattern copy `id` belongs to, else the one pattern copying the curve `id`, `None` when several do.
    #[must_use]
    pub fn pattern_owning(&self, id: Uuid) -> Option<Uuid> {
        if let Some(copy) = self.pattern_copy(id) {
            return Some(copy.pattern);
        }
        let mut copying = self
            .patterns
            .iter()
            .filter(|(_, p)| p.sources.contains(&id))
            .map(|(pattern, _)| *pattern);
        copying.next().filter(|_| copying.next().is_none())
    }

    /// What the pattern mark of `r` decides about it in a sketch with the regions `keys`, `None` when its curves decide.
    pub(crate) fn copy_pick<'a>(
        &self,
        r: &RegionRef,
        keys: impl Iterator<Item = &'a RegionKey>,
    ) -> Option<CopyPick> {
        let PatternRegion { pattern, follows } = r.pattern?;
        let keys: Vec<&RegionKey> = keys.collect();
        if let Some(family) = follows
            .then(|| Instances::of(self, pattern)?.family(r, &keys))
            .flatten()
        {
            return Some(family);
        }
        // A removed copy is gone, never repaired onto the region that now covers its probe, unless it was a side of a copied polygon.
        let boundary = &r.key.boundary;
        let gone = boundary
            .iter()
            .any(|k| self.entities.iter().all(|(id, _)| *id != k.entity))
            && self
                .following_polygon(&r.key, keys.iter().copied())
                .is_none();
        let dropped = || {
            follows
                && boundary
                    .iter()
                    .any(|k| self.removed_copy_of(k.entity) == Some(pattern))
        };
        gone.then(|| {
            if dropped() {
                CopyPick::Dropped
            } else {
                CopyPick::Gone
            }
        })
    }

    /// The references a step stores for `picks`, clicked or made by a tool itself, each marked with the pattern it is an instance of and whether it follows its count.
    #[must_use]
    pub fn region_picks(&self, sketch_id: Uuid, mut picks: Vec<RegionRef>) -> Vec<RegionRef> {
        let mut marks: Vec<Option<PatternRegion>> = vec![None; picks.len()];
        for (pattern, _) in &self.patterns {
            let Some(instances) = Instances::of(self, *pattern) else {
                continue;
            };
            let count = instances.indices().count();
            for whole in [false, true] {
                let regions: Vec<Option<(u32, Vec<CurveFragmentKey>)>> = picks
                    .iter()
                    .map(|r| {
                        (r.key.sketch == sketch_id)
                            .then(|| instances.region(&r.key.boundary, whole))
                            .flatten()
                    })
                    .collect();
                let mut held: HashMap<&[CurveFragmentKey], HashSet<u32>> = HashMap::new();
                for (r, region) in picks.iter().zip(&regions) {
                    if let Some((index, sources)) = region {
                        if whole || instances.boundary(sources, *index) == r.key.boundary {
                            held.entry(sources).or_default().insert(*index);
                        }
                    }
                }
                for ((mark, r), region) in marks.iter_mut().zip(&picks).zip(&regions) {
                    let Some((index, sources)) = region
                        .as_ref()
                        .filter(|_| mark.is_none() && r.must_keep_half == whole)
                    else {
                        continue;
                    };
                    let follows = held
                        .get(sources.as_slice())
                        .is_some_and(|instances| instances.len() == count);
                    *mark = (follows || *index != 0).then_some(PatternRegion {
                        pattern: *pattern,
                        follows,
                    });
                }
            }
        }
        for (r, mark) in picks.iter_mut().zip(marks) {
            if r.key.sketch == sketch_id {
                r.pattern = mark;
            }
        }
        picks
    }
}

/// What an arc is a part of.
enum Round {
    /// Its center and radius.
    Circle(Point2D, f64),
    Oval(Oval),
}

impl Round {
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Circle(c, r), Self::Circle(center, radius)) => {
                same_circle((*c, *r), (*center, *radius))
            }
            (Self::Oval(own), Self::Oval(other)) => same_oval(own, other),
            _ => false,
        }
    }
}

/// The instances of one pattern of a sketch, to tell its regions apart.
struct Instances<'a> {
    id: Uuid,
    pattern: &'a SketchPattern,
    copies: HashMap<Uuid, PatternCopy>,
    /// The instance and the source of each name the arcs trimmed from a circle cut by
    /// ([`Sketch::circles_of_arcs`]).
    circles: HashMap<Uuid, (u32, Uuid)>,
}

impl<'a> Instances<'a> {
    fn of(sketch: &'a Sketch, id: Uuid) -> Option<Self> {
        let pattern = sketch.pattern(id)?;
        let copies: HashMap<Uuid, PatternCopy> = sketch
            .pattern_copies()
            .into_iter()
            .filter(|(_, copy)| copy.pattern == id)
            .collect();
        let named = sketch.circles_of_arcs();
        let circles = (pattern.sources.iter().map(|source| (source, 0, source)))
            .chain((copies.iter()).map(|(id, copy)| (id, copy.index, &copy.source)))
            .filter_map(|(id, index, source)| Some((*named.get(id)?, (index, *named.get(source)?))))
            .collect();
        Some(Self {
            id,
            pattern,
            copies,
            circles,
        })
    }

    /// Every instance, the sources as 0 first.
    fn indices(&self) -> impl Iterator<Item = u32> {
        std::iter::once(0).chain(self.pattern.kind.instances())
    }

    /// The instance the curve `entity` belongs to and the source it copies.
    fn curve(&self, entity: Uuid) -> Option<(u32, Uuid)> {
        if self.pattern.sources.contains(&entity) {
            return Some((0, entity));
        }
        let copy = self.copies.get(&entity)?;
        Some((copy.index, copy.source))
    }

    /// The instance a cut by `by` belongs to and what cuts in the sources there.
    fn cutter(&self, by: Uuid) -> Option<(u32, Uuid)> {
        let circle = self.circles.get(&by).copied();
        circle.or_else(|| self.curve(by))
    }

    /// The instance a region boundary belongs to, with the boundary of its instance 0, `whole` leaving out cuts by curves outside the instance, which may miss other copies.
    fn region(
        &self,
        boundary: &[CurveFragmentKey],
        whole: bool,
    ) -> Option<(u32, Vec<CurveFragmentKey>)> {
        let (instance, _) = self.curve(boundary.first()?.entity)?;
        let mut sources = Vec::with_capacity(boundary.len());
        let mut cut_from_outside = Vec::new();
        for key in boundary {
            let (index, entity) = self.curve(key.entity)?;
            if index != instance {
                return None;
            }
            let start = match key.start {
                FragmentStart::Own => FragmentStart::Own,
                FragmentStart::Cut { by, nth } => match self.cutter(by) {
                    Some((index, by)) if !whole || index == instance => {
                        FragmentStart::Cut { by, nth }
                    }
                    None if !whole => key.start,
                    _ => {
                        cut_from_outside.push(entity);
                        continue;
                    }
                },
            };
            sources.push(CurveFragmentKey { entity, start });
        }
        // Such a piece continues the one before it, a circle cut nowhere else has only such pieces.
        for entity in cut_from_outside {
            if sources.iter().all(|k| k.entity != entity) {
                sources.push(CurveFragmentKey {
                    entity,
                    start: FragmentStart::Own,
                });
            }
        }
        sources.sort_unstable();
        Some((instance, sources))
    }

    /// The boundary in instance `index` of the region bounded by `sources` in instance 0.
    fn boundary(&self, sources: &[CurveFragmentKey], index: u32) -> Vec<CurveFragmentKey> {
        if index == 0 {
            return sources.to_vec();
        }
        let mut keys: Vec<CurveFragmentKey> = sources
            .iter()
            .map(|k| CurveFragmentKey {
                entity: self.pattern.copy_id(self.id, k.entity, index),
                start: match k.start {
                    FragmentStart::Cut { by, nth } => FragmentStart::Cut {
                        by: if self.cutter(by).is_some_and(|(index, _)| index == 0) {
                            self.pattern.copy_id(self.id, by, index)
                        } else {
                            by
                        },
                        nth,
                    },
                    FragmentStart::Own => FragmentStart::Own,
                },
            })
            .collect();
        keys.sort_unstable();
        keys
    }

    /// The region of `r` in every instance among the regions `keys`, `None` when it is no instance region.
    fn family(&self, r: &RegionRef, keys: &[&RegionKey]) -> Option<CopyPick> {
        // Picks saved before `must_keep_half` build as they did, also where a cut loses a copy.
        let whole = r.must_keep_half;
        let (own, sources) = self.region(&r.key.boundary, whole)?;
        let mut all: Vec<Vec<CurveFragmentKey>> = self
            .indices()
            .map(|index| self.boundary(&sources, index))
            .collect();
        let at = self.indices().position(|index| index == own)?;
        if whole {
            let made: HashSet<&[CurveFragmentKey]> =
                keys.iter().map(|key| key.boundary.as_slice()).collect();
            if all.iter().any(|b| !made.contains(b.as_slice())) {
                let cut: HashMap<u32, &RegionKey> = keys
                    .iter()
                    .filter_map(|key| {
                        let (index, bounds) = self.region(&key.boundary, whole)?;
                        (bounds == sources).then_some((index, *key))
                    })
                    .collect();
                for (index, boundary) in self.indices().zip(&mut all) {
                    if let Some(key) = cut
                        .get(&index)
                        .filter(|_| !made.contains(boundary.as_slice()))
                    {
                        boundary.clone_from(&key.boundary);
                    }
                }
            }
        }
        let own = all[at].clone();
        Some(CopyPick::Family { own, all })
    }
}

/// The offset copy of `source` on its source's center, a copy circle with its radius changed as `plan` says.
fn offset_entity(
    source: &SketchEntity,
    pattern: &SketchPattern,
    plan: &OffsetPlan,
    copy: &PatternCopy,
) -> SketchEntity {
    let point = |id: &Uuid| pattern.copy_id(copy.pattern, *id, copy.index);
    let delta = plan
        .radii
        .iter()
        .find(|(id, _)| *id == copy.source)
        .map_or(0.0, |(_, d)| *d);
    match source {
        SketchEntity::Line { start, end } => SketchEntity::Line {
            start: point(start),
            end: point(end),
        },
        SketchEntity::Circle { center, radius } => SketchEntity::Circle {
            center: *center,
            radius: (radius + delta).max(0.0),
        },
        SketchEntity::Arc { center, start, end } => SketchEntity::Arc {
            center: *center,
            start: point(start),
            end: point(end),
        },
        SketchEntity::Spline { .. }
        | SketchEntity::Curve(_)
        | SketchEntity::Text(_)
        | SketchEntity::Ellipse { .. }
        | SketchEntity::EllipticalArc { .. }
        | SketchEntity::Projected { .. } => source.clone(),
    }
}

/// The offset copy of the spline, ellipse or projected curve `source`, a curve of cubic pieces between the ends `placed` holds. `None` for a source without a shape.
fn offset_curve(
    sketch: &Sketch,
    source: &SketchEntity,
    pattern: &SketchPattern,
    plan: &OffsetPlan,
    placed: &HashMap<Uuid, Point2D>,
    copy: &PatternCopy,
) -> Option<SketchEntity> {
    let (moved, [from, to]) = plan.free_copy(sketch, copy.source)?;
    let mut pieces = moved.pieces(from, to);
    let ends = free_ends(source)?.points();
    if let Some([start, end]) = ends {
        pieces.first_mut()?.control[0] = *placed.get(&start)?;
        pieces.last_mut()?.control[3] = *placed.get(&end)?;
    }
    Some(SketchEntity::Curve(Box::new(FixedCurve {
        ends: ends.map(|ends| ends.map(|id| pattern.copy_id(copy.pattern, id, copy.index))),
        pieces,
        projected: false,
    })))
}

/// The lines the texts among `ids` stand on.
fn lines_of_texts(sketch: &Sketch, ids: &[Uuid]) -> Vec<Uuid> {
    ids.iter()
        .filter_map(|id| Some(sketch.text(*id)?.on))
        .collect()
}

/// The copy of `source` in instance `copy.index`, a mirrored arc running the other way. `None` while `place`, which says where the instance puts a point, can't tell for a curve that holds more than its points.
fn copied_entity(
    source: &SketchEntity,
    pattern: &SketchPattern,
    copy: &PatternCopy,
    place: impl Fn(Point2D) -> Option<Point2D>,
) -> Option<SketchEntity> {
    let point = |id: &Uuid| pattern.copy_id(copy.pattern, *id, copy.index);
    let ends = |start: &Uuid, end: &Uuid| {
        if matches!(pattern.kind, PatternKind::Mirror { .. }) {
            (point(end), point(start))
        } else {
            (point(start), point(end))
        }
    };
    Some(match source {
        SketchEntity::Line { start, end } => SketchEntity::Line {
            start: point(start),
            end: point(end),
        },
        SketchEntity::Circle { center, radius } => SketchEntity::Circle {
            center: point(center),
            radius: *radius,
        },
        SketchEntity::Arc { center, start, end } => {
            let (start, end) = ends(start, end);
            SketchEntity::Arc {
                center: point(center),
                start,
                end,
            }
        }
        SketchEntity::Ellipse {
            center,
            major,
            minor,
        } => SketchEntity::Ellipse {
            center: point(center),
            major: point(major),
            minor: *minor,
        },
        SketchEntity::EllipticalArc {
            center,
            major,
            minor,
            start,
            end,
        } => {
            let (start, end) = ends(start, end);
            SketchEntity::EllipticalArc {
                center: point(center),
                major: point(major),
                minor: *minor,
                start,
                end,
            }
        }
        SketchEntity::Spline { through, closed } => SketchEntity::Spline {
            through: through
                .iter()
                .map(|p| SplinePoint {
                    point: point(&p.point),
                    handle: p.handle.as_ref().map(point),
                    back: p.back,
                })
                .collect(),
            closed: *closed,
        },
        SketchEntity::Curve(curve) => {
            let piece = |piece: &Cubic| {
                let [a, b, c, d] = piece.control;
                Some(Cubic {
                    control: [place(a)?, place(b)?, place(c)?, place(d)?],
                    ..*piece
                })
            };
            SketchEntity::Curve(Box::new(FixedCurve {
                ends: curve.ends.as_ref().map(|ends| ends.each_ref().map(point)),
                pieces: curve.pieces.iter().map(piece).collect::<Option<_>>()?,
                projected: false,
            }))
        }
        SketchEntity::Text(text) => SketchEntity::Text(Box::new(SketchText {
            on: point(&text.on),
            mirrored: text.mirrored != matches!(pattern.kind, PatternKind::Mirror { .. }),
            ..(**text).clone()
        })),
        SketchEntity::Projected { .. } => source.clone(),
    })
}

impl ById<'_> {
    /// The span [`Sketch::offset_span`] picks from, of one source.
    fn offset_span_of(
        &self,
        id: Uuid,
        pattern: &SketchPattern,
        source: Uuid,
    ) -> Option<(Point2D, Point2D)> {
        let copy = self.entity(pattern.copy_id(id, source, 1))?;
        let pos = |id: Uuid| self.point_position(id);
        match (self.entity(source)?, copy) {
            (
                SketchEntity::Line { start, end },
                SketchEntity::Line {
                    start: copy_start,
                    end: copy_end,
                },
            ) => {
                let (a, b) = (pos(start)?, pos(end)?);
                let middle = Point2D::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y));
                let (ca, cb) = (pos(copy_start)?, pos(copy_end)?);
                let (dx, dy) = (cb.x - ca.x, cb.y - ca.y);
                let along = math::mul_add(middle.x - ca.x, dx, (middle.y - ca.y) * dy)
                    / math::mul_add(dx, dx, dy * dy).max(1e-24);
                Some((
                    middle,
                    Point2D::new(
                        math::mul_add(along, dx, ca.x),
                        math::mul_add(along, dy, ca.y),
                    ),
                ))
            }
            (SketchEntity::Arc { center, start, end }, SketchEntity::Arc { start: cs, .. }) => {
                let (c, s, e) = (pos(center)?, pos(start)?, pos(end)?);
                let from = math::atan2(s.y - c.y, s.x - c.x);
                let sweep =
                    (math::atan2(e.y - c.y, e.x - c.x) - from).rem_euclid(std::f64::consts::TAU);
                let angle = math::mul_add(sweep, 0.5, from);
                let on = |r: f64| {
                    Point2D::new(
                        math::mul_add(r, math::cos(angle), c.x),
                        math::mul_add(r, math::sin(angle), c.y),
                    )
                };
                Some((on(s.distance(c)), on(pos(cs)?.distance(c))))
            }
            (
                SketchEntity::Circle { center, radius },
                SketchEntity::Circle { radius: copied, .. },
            ) => {
                let c = pos(center)?;
                let at = |r: f64| {
                    Point2D::new(
                        math::mul_add(r, std::f64::consts::FRAC_1_SQRT_2, c.x),
                        math::mul_add(r, std::f64::consts::FRAC_1_SQRT_2, c.y),
                    )
                };
                Some((at(radius), at(copied)))
            }
            _ => None,
        }
    }
}

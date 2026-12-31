//! What the Mirror, Linear, Circular and Offset tools of a sketch decide: which curves, lines and
//! points they take, what is missing, what they write and why the sketch can't take it.

use super::sketch_names::{element_name, polygon_name, unsolved, words, SketchPick};
use crate::operation::sketch::{Point2D, Sketch, SketchChange, SketchEntity, ORIGIN, X_AXIS};
use crate::operation::sketch_pattern::{AngleSpread, PatternKind, PatternRow, SketchPattern};
use crate::operation::sketch_solve::solve_sketch;
use crate::profile::Profile;
use crate::tool::sizes::Rounding;
use crate::topo::name::CurveFragmentKey;
use uuid::Uuid;

/// A pick input of the pattern dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternField {
    Curves,
    Direction,
    SecondDirection,
    Center,
    MirrorLine,
}

impl PatternField {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Curves => words::sketch_field_curves(),
            Self::Direction => words::sketch_field_direction(),
            Self::SecondDirection => words::sketch_field_second_direction(),
            Self::Center => words::sketch_field_center(),
            Self::MirrorLine => words::sketch_field_mirror_line(),
        }
    }
}

/// The kind of sketch pattern a dialog makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternType {
    Mirror,
    Linear,
    Circular,
    Offset,
}

#[must_use]
pub const fn type_of(kind: &PatternKind) -> PatternType {
    match kind {
        PatternKind::Mirror { .. } => PatternType::Mirror,
        PatternKind::Linear { .. } => PatternType::Linear,
        PatternKind::Circular { .. } => PatternType::Circular,
        PatternKind::Offset { .. } => PatternType::Offset,
    }
}

impl PatternType {
    /// Whether a pattern of this type can become one of type `to`. A `stored` one keeps its type,
    /// and an offset is never another one.
    #[must_use]
    pub fn becomes(self, to: Self, stored: bool) -> bool {
        self == to || !stored && self != Self::Offset && to != Self::Offset
    }
}

/// Where the layout of a type the dialog switches between is kept, `None` for an offset.
#[must_use]
pub const fn slot(kind: PatternType) -> Option<usize> {
    match kind {
        PatternType::Mirror => Some(0),
        PatternType::Linear => Some(1),
        PatternType::Circular => Some(2),
        PatternType::Offset => None,
    }
}

#[must_use]
pub const fn default_layouts(rounding: Rounding) -> [PatternKind; 3] {
    [
        PatternKind::Mirror { axis: Uuid::nil() },
        PatternKind::Linear {
            first: PatternRow {
                direction: X_AXIS,
                count: 3,
                spacing: rounding.size(10.0, 0.5),
            },
            second: None,
        },
        PatternKind::Circular {
            center: ORIGIN,
            count: 6,
            angle: std::f64::consts::TAU,
            spread: AngleSpread::Total,
        },
    ]
}

/// Whether every reference of the pattern is picked and it has curves to copy.
#[must_use]
pub fn complete(pattern: &SketchPattern) -> bool {
    !pattern.sources.is_empty() && pattern.kind.references().iter().all(|r| !r.is_nil())
}

#[must_use]
pub fn filled(pattern: &SketchPattern, field: PatternField) -> bool {
    match field {
        PatternField::Curves => !pattern.sources.is_empty(),
        _ => reference(&pattern.kind, field).is_some_and(|id| !id.is_nil()),
    }
}

/// The picked line or point of a reference field.
#[must_use]
pub fn reference(kind: &PatternKind, field: PatternField) -> Option<Uuid> {
    match (kind, field) {
        (PatternKind::Linear { first, .. }, PatternField::Direction) => Some(first.direction),
        (PatternKind::Linear { second, .. }, PatternField::SecondDirection) => {
            second.map(|r| r.direction)
        }
        (PatternKind::Circular { center, .. }, PatternField::Center) => Some(*center),
        (PatternKind::Mirror { axis }, PatternField::MirrorLine) => Some(*axis),
        _ => None,
    }
}

pub const fn set_reference(kind: &mut PatternKind, field: PatternField, id: Uuid) {
    match (kind, field) {
        (PatternKind::Linear { first, .. }, PatternField::Direction) => first.direction = id,
        (
            PatternKind::Linear {
                second: Some(row), ..
            },
            PatternField::SecondDirection,
        ) => {
            row.direction = id;
        }
        (PatternKind::Circular { center, .. }, PatternField::Center) => *center = id,
        (PatternKind::Mirror { axis }, PatternField::MirrorLine) => *axis = id,
        _ => {}
    }
}

/// A pattern as its dialog opens on what was selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub pattern: SketchPattern,
    /// Each type's layout, see [`default_layouts`].
    pub layouts: [PatternKind; 3],
    /// The input that picks first, `None` when the pattern needs no more.
    pub field: Option<PatternField>,
    /// Why the pattern left out a selected curve.
    pub refused: Option<String>,
}

/// A new pattern of `kind` over the curves of `selected`, in sizes of `rounding`.
#[must_use]
pub fn opened(
    sketch: &Sketch,
    kind: PatternType,
    rounding: Rounding,
    selected: Vec<SketchPick>,
) -> Opened {
    let layouts = default_layouts(rounding);
    let layout = slot(kind).map_or_else(
        || PatternKind::Offset {
            distance: rounding.size(5.0, 0.25),
            right: Vec::new(),
        },
        |at| layouts[at].clone(),
    );
    let mut pattern = SketchPattern::new(Vec::new(), layout);
    let mut picks: Vec<Uuid> = super::sketch_names::curves(selected).collect();
    // A selected construction line is the mirror line, as construction lines rarely get copied.
    let axis = (kind == PatternType::Mirror)
        .then(|| {
            picks.iter().rev().copied().find(|id| {
                sketch.construction.contains(id)
                    && matches!(sketch.entity(*id), Some(SketchEntity::Line { .. }))
            })
        })
        .flatten();
    if let Some(axis) = axis {
        picks.retain(|id| *id != axis);
        pattern.kind = PatternKind::Mirror { axis };
    }
    let refused = picks
        .iter()
        .find_map(|id| curve_refusal(sketch, &pattern, *id));
    add_curves(sketch, &mut pattern, picks);
    let field = if pattern.sources.is_empty() {
        Some(PatternField::Curves)
    } else {
        match kind {
            PatternType::Offset => None,
            _ if axis.is_some() => Some(PatternField::Curves),
            PatternType::Mirror => Some(PatternField::MirrorLine),
            PatternType::Linear => Some(PatternField::Direction),
            PatternType::Circular => Some(PatternField::Center),
        }
    };
    Opened {
        pattern,
        layouts,
        field,
        refused,
    }
}

/// What to pick for `field` of a pattern of `kind`.
#[must_use]
pub fn pick_prompt(kind: &PatternKind, field: PatternField) -> &'static str {
    match field {
        PatternField::Curves if matches!(kind, PatternKind::Offset { .. }) => {
            words::sketch_pick_offset_curves()
        }
        PatternField::Curves => words::sketch_pick_pattern_curves(),
        PatternField::Direction | PatternField::SecondDirection => words::sketch_pick_direction(),
        PatternField::Center => words::sketch_pick_center(),
        PatternField::MirrorLine => words::sketch_pick_mirror_line(),
    }
}

/// What `pattern` still lacks, `None` once it is complete.
#[must_use]
pub fn missing(pattern: &SketchPattern) -> Option<&'static str> {
    if pattern.sources.is_empty() {
        return Some(pick_prompt(&pattern.kind, PatternField::Curves));
    }
    (!complete(pattern)).then(|| match pattern.kind {
        PatternKind::Mirror { .. } => words::sketch_needs_mirror_line(),
        PatternKind::Linear { .. } => words::sketch_pick_direction(),
        PatternKind::Circular { .. } => words::sketch_pick_center(),
        PatternKind::Offset { .. } => words::sketch_pick_offset_curves(),
    })
}

/// What stores `pattern` as `id` of `sketch`, which deletes it while it lacks something. `None`
/// when the sketch holds it already. An offset gets its sides here.
pub fn change(sketch: &Sketch, id: Uuid, pattern: &mut SketchPattern) -> Option<SketchChange> {
    let stored = sketch.pattern(id);
    if stored.is_none_or(|p| p.sources != pattern.sources) {
        pattern.resolve_offset_sides(sketch, stored);
    }
    if complete(pattern) {
        (stored != Some(&*pattern)).then(|| SketchChange::SetPattern {
            id,
            pattern: pattern.clone(),
        })
    } else {
        stored.map(|_| SketchChange::DeletePattern { id })
    }
}

/// How a sketch takes one of its patterns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Judged {
    /// Why the pattern can't be accepted, `None` when the sketch solves with it.
    pub unsolved: Option<&'static str>,
    /// The source the offset's distance is too large for.
    pub too_large: Option<Uuid>,
}

impl Judged {
    /// Why the pattern can't be accepted.
    #[must_use]
    pub fn refusal(&self) -> Option<&'static str> {
        self.unsolved
            .or_else(|| self.too_large.map(|_| words::sketch_offset_too_large()))
    }

    /// The curve of `sketch` an offset's distance is too large for, in a sentence.
    #[must_use]
    pub fn too_large_for(&self, sketch: &Sketch) -> Option<String> {
        let curve = element_name(sketch, SketchPick::Entity(self.too_large?));
        Some(words::sketch_offset_too_large_for(&curve))
    }
}

/// How `sketch` takes its pattern `id`.
#[must_use]
pub fn judge(sketch: &Sketch, id: Uuid) -> Judged {
    let unsolved = if sketch.too_many_copies() {
        Some(words::sketch_too_many_copies())
    } else {
        unsolved(solve_sketch(sketch, None).status)
    };
    Judged {
        unsolved,
        too_large: sketch.offset_too_large(id),
    }
}

/// Whether `pattern` of id `id` is an offset and `curve`, not yet one of its curves, moves with its copies. The
/// copy of a corner lies on the offsets of both curves there, so it would be placed from itself.
fn offsets_itself(sketch: &Sketch, id: Uuid, pattern: &SketchPattern, curve: Uuid) -> bool {
    matches!(pattern.kind, PatternKind::Offset { .. })
        && !pattern.sources.contains(&curve)
        && sketch.follows_copies_of(curve, id)
}

/// Why `field` takes no pick that moves with the pattern's own copies.
fn follows_refusal(field: PatternField) -> String {
    words::sketch_follows_copies(field.label())
}

/// Adds the chain of `curve` to an offset, without curves that move with its copies, or drops it once the offset holds all of it. `false` when the pick changes nothing.
fn toggle_chain(sketch: &Sketch, id: Uuid, pattern: &mut SketchPattern, curve: Uuid) -> bool {
    let coverings = sketch.coverings();
    let curve = coverings.of(curve).unwrap_or(curve);
    let closed = matches!(
        sketch.entity(curve),
        Some(SketchEntity::Circle { .. } | SketchEntity::Ellipse { .. })
    );
    let mut chain = if closed {
        vec![curve]
    } else {
        // A projected edge under another curve would branch the chain of that one.
        let mut uncovered = sketch.clone();
        uncovered
            .entities
            .retain(|(id, _)| coverings.of(*id).is_none());
        uncovered.connected_chain(curve)
    };
    let copyable = pattern.copyable(sketch);
    chain.retain(|c| copyable.contains(c) && !offsets_itself(sketch, id, pattern, *c));
    let before = pattern.sources.clone();
    if pattern.sources.contains(&curve) {
        pattern.sources.retain(|s| !chain.contains(s));
    } else {
        pattern
            .sources
            .extend(chain.into_iter().filter(|c| !before.contains(c)));
        if branches(sketch, pattern) {
            pattern.sources = before;
            return false;
        }
    }
    pattern.sources != before
}

/// Fills `field` of `pattern`, whose id is or will be `id`, with one picked curve or point: curves
/// toggle, a line or a point replaces the one held.
///
/// # Errors
///
/// Why it takes no such pick, `None` when there is no reason to give.
pub fn take(
    sketch: &Sketch,
    id: Uuid,
    pattern: &mut SketchPattern,
    field: PatternField,
    pick: SketchPick,
) -> Result<(), Option<String>> {
    let follows = |target| {
        let follows = sketch.follows_copies_of(target, id);
        follows.then(|| follows_refusal(field))
    };
    let target = match (field, pick) {
        (PatternField::Curves, SketchPick::Entity(target)) => {
            return take_curve(sketch, id, pattern, target)
        }
        (PatternField::Center, SketchPick::Point(target)) => {
            pattern.center_pick(sketch, id, target).ok_or_else(|| {
                let copy = sketch.pattern_copy(target).is_some();
                follows(target).filter(|_| !copy)
            })?
        }
        (
            PatternField::Direction | PatternField::SecondDirection | PatternField::MirrorLine,
            SketchPick::Entity(target),
        ) if matches!(sketch.entity(target), Some(SketchEntity::Line { .. })) => {
            // A polygon's side leaves the copy, since the polygon goes into Curves whole.
            if pattern.sources.contains(&target) && pattern.copy_set(sketch, target).len() < 2 {
                return Err(Some(words::sketch_also_in_curves(field.label())));
            }
            if sketch.pattern_copy(target).is_some() {
                return Err(Some(words::sketch_no_pattern_copy(field.label())));
            }
            if let Some(reason) = follows(target) {
                return Err(Some(reason));
            }
            target
        }
        _ => return Err(None),
    };
    let before = pattern.kind.clone();
    set_reference(&mut pattern.kind, field, target);
    pattern.keep_polygons_whole(sketch, &before);
    Ok(())
}

/// Picks every line or the center of `pattern`, which had the layout `before` and copies the same
/// curves. A side of a polygon that no longer lays it out is copied with the others again.
///
/// # Errors
///
/// Why it takes one of `picks` no such way, `None` when there is no reason to give.
pub fn lay_out(
    sketch: &Sketch,
    id: Uuid,
    pattern: &mut SketchPattern,
    before: &PatternKind,
    picks: impl IntoIterator<Item = (PatternField, SketchPick)>,
) -> Result<(), Option<String>> {
    for (field, pick) in picks {
        take(sketch, id, pattern, field, pick)?;
    }
    pattern.keep_polygons_whole(sketch, before);
    Ok(())
}

fn take_curve(
    sketch: &Sketch,
    id: Uuid,
    pattern: &mut SketchPattern,
    curve: Uuid,
) -> Result<(), Option<String>> {
    refuse_curve(sketch, id, pattern, curve)?;
    if matches!(pattern.kind, PatternKind::Offset { .. }) {
        return toggle_chain(sketch, id, pattern, curve)
            .then_some(())
            .ok_or(None);
    }
    let set = pattern.copy_set(sketch, curve);
    if set.iter().all(|c| pattern.sources.contains(c)) {
        pattern.sources.retain(|s| !set.contains(s));
    } else {
        for curve in set {
            if !pattern.sources.contains(&curve) {
                pattern.sources.push(curve);
            }
        }
    }
    Ok(())
}

/// Refuses `curve` as one `pattern` copies.
///
/// # Errors
///
/// Why, `None` when there is no reason to give.
pub fn refuse_curve(
    sketch: &Sketch,
    id: Uuid,
    pattern: &SketchPattern,
    curve: Uuid,
) -> Result<(), Option<String>> {
    if let Some(reason) = curve_refusal(sketch, pattern, curve) {
        return Err(Some(reason));
    }
    if offsets_itself(sketch, id, pattern, curve) {
        return Err(Some(follows_refusal(PatternField::Curves)));
    }
    if pattern.can_copy(sketch, curve) {
        Ok(())
    } else {
        Err(None)
    }
}

/// Toggles the curves around the region inside `boundary` as those `pattern` copies, and names a
/// text the offset left out of them.
///
/// # Errors
///
/// Why it takes no such region, `None` when there is no reason to give.
pub fn take_region(
    sketch: &Sketch,
    id: Uuid,
    pattern: &mut SketchPattern,
    profile: &Profile,
    boundary: &[CurveFragmentKey],
) -> Result<Option<String>, Option<String>> {
    let mut taken = pattern.clone();
    let toggled = taken.toggle_region(sketch, profile, boundary) && !branches(sketch, &taken);
    if taken
        .sources
        .iter()
        .any(|c| offsets_itself(sketch, id, pattern, *c))
    {
        return Err(Some(follows_refusal(PatternField::Curves)));
    }
    let mut curves = boundary.iter().map(|key| key.entity);
    if !toggled {
        return Err(pattern
            .region_curves(sketch, profile, boundary)
            .is_empty()
            .then(|| curves.find_map(|curve| curve_refusal(sketch, pattern, curve)))
            .flatten());
    }
    let grew = matches!(pattern.kind, PatternKind::Offset { .. })
        && taken.sources.len() > pattern.sources.len();
    *pattern = taken;
    Ok(curves
        .find(|curve| never_offset(sketch, *curve))
        .filter(|_| grew)
        .map(|text| text_left_out(sketch, text)))
}

/// Adds the curves of a box to those `pattern` copies, which passes over what it can't take. The
/// refusal of the curves that move with its copies, since they look like any other.
pub fn take_box(
    sketch: &Sketch,
    id: Uuid,
    pattern: &mut SketchPattern,
    picks: Vec<SketchPick>,
) -> Option<String> {
    let (left, taken): (Vec<Uuid>, Vec<Uuid>) = super::sketch_names::curves(picks)
        .partition(|curve| offsets_itself(sketch, id, pattern, *curve));
    add_curves(sketch, pattern, taken);
    (!left.is_empty()).then(|| follows_refusal(PatternField::Curves))
}

/// Why the pattern takes no curve `id` as a curve to copy, `None` when it takes it or has no reason to give.
fn curve_refusal(sketch: &Sketch, pattern: &SketchPattern, id: Uuid) -> Option<String> {
    if sketch.pattern_copy(id).is_some() {
        return Some(words::sketch_copies_no_copies().into());
    }
    (never_offset(sketch, id) && matches!(pattern.kind, PatternKind::Offset { .. }))
        .then(|| text_left_out(sketch, id))
}

/// Adds each of `picks` the pattern may copy to its curves, but no projected edge another curve covers and none that would branch an offset.
pub fn add_curves(
    sketch: &Sketch,
    pattern: &mut SketchPattern,
    picks: impl IntoIterator<Item = Uuid>,
) {
    if branches(sketch, pattern) {
        return;
    }
    let offset = matches!(pattern.kind, PatternKind::Offset { .. });
    let coverings = sketch.coverings();
    let mut ends = curve_ends(sketch, &pattern.sources);
    for pick in picks {
        if !pattern.can_copy(sketch, pick) || coverings.of(pick).is_some() {
            continue;
        }
        for curve in pattern.copy_set(sketch, pick) {
            if pattern.sources.contains(&curve) {
                continue;
            }
            let held = ends.len();
            ends.extend(curve_ends(sketch, &[curve]));
            // Only ends beside those of the new curve can have become too many.
            let (_, new) = ends.split_at(held);
            let beside = |at: &&Point2D| new.iter().any(|n| n.distance(**at) <= 1e-6);
            if offset && ends.iter().filter(beside).any(|at| crowded(&ends, *at)) {
                ends.truncate(held);
                continue;
            }
            pattern.sources.push(curve);
        }
    }
}

/// Where the open ones among `curves` end.
fn curve_ends(sketch: &Sketch, curves: &[Uuid]) -> Vec<Point2D> {
    curves
        .iter()
        .filter_map(|id| sketch.end_points(*id))
        .flatten()
        .filter_map(|end| sketch.point_position(end))
        .collect()
}

/// Whether three or more of `ends` lie at `at`.
fn crowded(ends: &[Point2D], at: Point2D) -> bool {
    ends.iter().filter(|b| at.distance(**b) <= 1e-6).count() > 2
}

/// Whether `id` is a text, whose letters Offset can't follow.
fn never_offset(sketch: &Sketch, id: Uuid) -> bool {
    sketch.text(id).is_some()
}

/// That an offset passed over text `id`.
fn text_left_out(sketch: &Sketch, id: Uuid) -> String {
    words::sketch_text_left_out(element_name(sketch, SketchPick::Entity(id)))
}

/// Whether three or more of an offset's curves share one end, which it cannot join.
fn branches(sketch: &Sketch, pattern: &SketchPattern) -> bool {
    if !matches!(pattern.kind, PatternKind::Offset { .. }) {
        return false;
    }
    let ends = curve_ends(sketch, &pattern.sources);
    ends.iter().any(|at| crowded(&ends, *at))
}

/// The names of a pattern's curves, a polygon it copies whole named once as the polygon.
#[must_use]
pub fn source_names(sketch: &Sketch, pattern: &SketchPattern) -> Vec<String> {
    let mut names = Vec::new();
    let mut polygons: Vec<Uuid> = Vec::new();
    for source in &pattern.sources {
        let whole = sketch.polygon_of(*source).map(|(p, _)| p).filter(|_| {
            let set = pattern.copy_set(sketch, *source);
            set.len() > 1 && set.iter().all(|c| pattern.sources.contains(c))
        });
        match whole {
            Some(polygon) if polygons.contains(&polygon) => {}
            Some(polygon) => {
                polygons.push(polygon);
                names.push(polygon_name(sketch, polygon));
            }
            None => names.push(element_name(sketch, SketchPick::Entity(*source))),
        }
    }
    names
}

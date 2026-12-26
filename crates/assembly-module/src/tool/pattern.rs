//! The Pattern dialog without UI: the parts and the axis it takes, its type, defaults and name,
//! the picks it refuses and what blocks its Accept.

use crate::assembly::{Assembly, AssemblyTransaction};
use crate::build::BuiltAssembly;
use crate::joint::Joint;
use crate::number::{Number, Numbered};
use crate::pattern::{
    held_in, holes_of, CopyKey, InstancePattern, InstancePatternChange, InstancePatternKind,
    PatternAxis, PatternError, PlacedCopy, MAX_COPIES,
};
use crate::session::{AssemblyDraft, DraftItem, DraftOrigin, ItemDraft};
use crate::tool::ItemTool;
use modeling_module::expression::{Expression, Units};
use modeling_module::holes::Hole;
use modeling_module::occurrence::Occurrence;
use modeling_module::operation::pattern::WorldAxis;
use nalgebra::{Point3, Unit, Vector3};
use std::collections::HashSet;
use uuid::Uuid;

/// What the Pattern dialog keeps beside its draft between actions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PatternDialog {
    /// The spacing the user typed, which no longer follows the parts and the direction and comes
    /// back with the Linear type.
    pub typed_spacing: Option<Expression>,
}

/// How a pattern lays out its copies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternType {
    Linear,
    Circular,
    Holes,
}

impl PatternType {
    pub const ALL: [Self; 3] = [Self::Linear, Self::Circular, Self::Holes];

    #[must_use]
    pub const fn of(kind: &InstancePatternKind) -> Self {
        match kind {
            InstancePatternKind::Linear { .. } => Self::Linear,
            InstancePatternKind::Circular { .. } => Self::Circular,
            InstancePatternKind::Holes { .. } => Self::Holes,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Circular => "Circular",
            Self::Holes => "Holes",
        }
    }

    /// The label of the field holding the axis, `None` for a type without one.
    #[must_use]
    pub const fn axis_label(self) -> Option<&'static str> {
        match self {
            Self::Linear => Some("Direction"),
            Self::Circular => Some("Axis"),
            Self::Holes => None,
        }
    }

    /// What the pattern's row and dialog say when the build found the axis by its position.
    #[must_use]
    pub fn found_by_position(self) -> String {
        let axis = self.axis_label().unwrap_or("Axis");
        format!("{axis} was found by its position, check it.")
    }

    const fn default_axis(self) -> PatternAxis {
        PatternAxis::world(match self {
            Self::Linear => WorldAxis::X,
            Self::Circular | Self::Holes => WorldAxis::Z,
        })
    }

    const fn default_count(self) -> u32 {
        match self {
            Self::Linear => 3,
            Self::Circular | Self::Holes => 6,
        }
    }
}

/// A pick input of the Pattern dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternField {
    Parts,
    Axis,
}

/// Why the Pattern dialog refuses a pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternRefusal {
    /// A copy the drafted pattern itself places.
    OwnCopy,
    /// A copy of a pattern added after the drafted one.
    LaterPattern,
    /// An axis on a copy.
    AxisOnCopy,
}

impl PatternRefusal {
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::OwnCopy => "That is a copy of this pattern. Click another part.",
            Self::LaterPattern => {
                "That pattern was added after this one. Only earlier patterns can be copied."
            }
            Self::AxisOnCopy => "Copies can't hold the axis. Pick it on another part.",
        }
    }
}

/// What blocks Accept of a pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternBlocker {
    NoParts,
    /// No joint holds a copied part in a hole.
    NoJoint,
    /// The part has no other hole like the one of the joint.
    NoOtherHole,
    /// The build could not place the copies, which the dialog's status names.
    Failed,
}

impl PatternBlocker {
    /// The line under the dialog naming the pick it needs, empty when the status names the error.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::NoParts => "Click a part to copy.",
            Self::NoOtherHole => "No other hole like this one. Use Circular.",
            Self::NoJoint | Self::Failed => "",
        }
    }
}

#[must_use]
pub const fn edit_pattern(
    pattern: &InstancePattern,
    change: InstancePatternChange,
) -> AssemblyTransaction {
    AssemblyTransaction::EditPattern {
        id: pattern.id,
        change,
    }
}

/// The edits making `changes` to `pattern`, in order.
fn edits(
    pattern: &InstancePattern,
    changes: impl IntoIterator<Item = InstancePatternChange>,
) -> Vec<AssemblyTransaction> {
    changes
        .into_iter()
        .map(|c| edit_pattern(pattern, c))
        .collect()
}

/// `Pattern N`, numbered past every pattern of `assembly` already named so.
#[must_use]
pub fn next_pattern_name(assembly: &Assembly) -> String {
    let last = assembly
        .patterns()
        .iter()
        .filter_map(|p| p.name.strip_prefix("Pattern ")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("Pattern {}", last + 1)
}

/// The pattern whose copies `selected` holds, all of them and nothing else.
#[must_use]
pub fn selected_pattern(selected: &[Uuid], built: &BuiltAssembly) -> Option<Uuid> {
    let first = selected.first()?;
    let pattern = built.copies.iter().find(|c| c.id == *first)?.pattern;
    let copies = || built.copies.iter().filter(|c| c.pattern == pattern);
    let selected: HashSet<&Uuid> = selected.iter().collect();
    (copies().count() == selected.len() && copies().all(|c| selected.contains(&c.id)))
        .then_some(pattern)
}

/// What a pattern of `parts` copies to each of its places: those of them `built` places and the
/// copies of the patterns among them.
fn copied<'b>(parts: &'b [Uuid], built: &'b BuiltAssembly) -> impl Iterator<Item = &'b Occurrence> {
    let copies = built.copies.iter().filter(|c| parts.contains(&c.pattern));
    let copies: HashSet<Uuid> = copies.map(|c| c.id).collect();
    let occurrences = built.model.occurrences.iter();
    occurrences.filter(move |o| parts.contains(&o.id) || copies.contains(&o.id))
}

/// The corners of the boxes around what a pattern of `parts` copies, as `built` places it.
#[must_use]
pub fn copied_corners(parts: &[Uuid], built: &BuiltAssembly) -> Vec<Point3<f64>> {
    copied(parts, built)
        .filter_map(|o| Some((o.placement, o.source.bounding_box()?)))
        .flat_map(|(placement, (min, max))| {
            (0..8).map(move |corner| {
                placement
                    * Point3::from(std::array::from_fn(|axis| {
                        if corner >> axis & 1 == 0 {
                            min[axis]
                        } else {
                            max[axis]
                        }
                    }))
            })
        })
        .collect()
}

/// The pattern of `copies`, when it would place nothing with their places left out. `None` while it
/// keeps another place and unless `copies` are all its own.
#[must_use]
pub fn emptied_pattern(copies: &[Uuid], built: &BuiltAssembly) -> Option<Uuid> {
    let left_out = built.copies.iter().filter(|c| copies.contains(&c.id));
    let left_out: Vec<&PlacedCopy> = left_out.collect();
    let pattern = left_out.first()?.pattern;
    let own = left_out.len() == copies.len() && left_out.iter().all(|c| c.pattern == pattern);
    let mut placed = built.copies.iter().filter(|c| c.pattern == pattern);
    let emptied = placed.all(|c| left_out.iter().any(|out| out.key == c.key));
    (own && emptied).then_some(pattern)
}

/// One and a half times the size of `parts` along `direction`, in whole millimeters from 1 up,
/// so copies never start inside each other. `None` when `built` places none of them.
#[must_use]
pub fn spacing_along(
    parts: &[Uuid],
    direction: Unit<Vector3<f64>>,
    built: &BuiltAssembly,
) -> Option<f64> {
    let (low, high) = copied_corners(parts, built)
        .iter()
        .map(|corner| corner.coords.dot(&direction))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), along| {
            (low.min(along), high.max(along))
        });
    let spacing = (high - low) * 1.5;
    (spacing.is_finite() && spacing > 1e-3).then(|| {
        if spacing >= 1.0 {
            spacing.round()
        } else {
            spacing
        }
    })
}

/// A joint a pattern can fill holes by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoleJoint {
    pub joint: Uuid,
    /// The part with the holes.
    pub holder: Uuid,
    /// The hole the joint holds a part in.
    own: CopyKey,
    /// The other holes like the one of the joint.
    pub others: Vec<CopyKey>,
    /// Those of `others` that another placement of the joined part, a copy some other pattern
    /// places or one of the copied parts lies in.
    pub taken: Vec<CopyKey>,
    /// Those of `taken` with one of the copied parts, which stays there alone.
    pub held: Vec<CopyKey>,
    /// How many copies it takes to fill all `others`.
    copies: usize,
}

impl HoleJoint {
    /// How many holes a new pattern by this joint fills, none when there are more than one pattern
    /// holds.
    #[must_use]
    pub const fn free(&self) -> usize {
        if self.fits() {
            self.others.len() - self.taken.len()
        } else {
            0
        }
    }

    /// Whether `other` fills the same holes, from another of them or for another part.
    fn fills_with(&self, other: &Self) -> bool {
        self.holder == other.holder && (self.own == other.own || self.others.contains(&other.own))
    }

    /// Whether one pattern holds the copies for all `others`.
    #[must_use]
    pub const fn fits(&self) -> bool {
        self.copies <= MAX_COPIES as usize
    }

    const fn kind(&self) -> InstancePatternKind {
        InstancePatternKind::Holes {
            joint: Some(self.joint),
        }
    }

    /// The changes putting a pattern that fills holes on this joint.
    fn changes(&self) -> Vec<InstancePatternChange> {
        let mut changes = vec![InstancePatternChange::SetJoint(Some(self.joint))];
        let taken = self.taken.iter().cloned();
        changes.extend(taken.map(|key| InstancePatternChange::SetSkipped(key, true)));
        changes
    }
}

/// The joint a pattern fills holes by until the user picks another one.
fn likeliest(joints: &[HoleJoint]) -> Option<&HoleJoint> {
    joints
        .iter()
        .find(|j| j.free() > 0)
        .or_else(|| joints.first())
}

/// The holes `joints` offer to fill, each set once: by the joint `on` where it holds a part in one
/// of them, else by the first with free ones.
#[must_use]
pub fn hole_sets(joints: &[HoleJoint], on: Option<Uuid>) -> Vec<&HoleJoint> {
    let mut sets: Vec<&HoleJoint> = Vec::new();
    for joint in joints {
        let Some(set) = sets.iter_mut().find(|set| set.fills_with(joint)) else {
            sets.push(joint);
            continue;
        };
        let better = set.free() == 0 && joint.free() > 0;
        if Some(joint.joint) == on || (better && Some(set.joint) != on) {
            *set = joint;
        }
    }
    sets
}

/// How far, in millimeters, a copy lies off a hole it still fills.
const IN_HOLE: f64 = 1e-6;

/// The spacing a pattern gets while its parts have no size yet.
const DEFAULT_SPACING: f64 = 20.0;

impl ItemTool<'_> {
    /// The pattern of the open Pattern dialog.
    #[must_use]
    pub const fn pattern(&self) -> Option<&InstancePattern> {
        match self.draft() {
            Some(AssemblyDraft {
                draft:
                    ItemDraft {
                        item: DraftItem::Pattern(pattern),
                        ..
                    },
                ..
            }) => Some(pattern),
            _ => None,
        }
    }

    /// Whether a pattern can be added: no dialog is open and there is a part to copy.
    #[must_use]
    pub fn can_add_pattern(&self) -> bool {
        self.draft().is_none() && !self.assembly.instances().is_empty()
    }

    /// The joints holding one of `parts`, instances or patterns of them, in a hole of another
    /// part, in the order of the assembly.
    #[must_use]
    pub fn hole_joints(&self, parts: &[Uuid], built: &BuiltAssembly) -> Vec<HoleJoint> {
        let (parts, patterns) = &self.copied_instances(parts);
        let placed = |c: &&PlacedCopy| patterns.contains(&c.pattern);
        let copied_copies = built.copies.iter().filter(placed).count();
        let follow = self.following_draft();
        let occurrences = &built.model.occurrences;
        let joints = self.assembly.joints();
        let works = |joint: &Joint| built.joint_errors.iter().all(|(id, _)| *id != joint.id);
        let mut found = Vec::new();
        for joint in joints.iter().filter(|j| works(j)) {
            let Ok((holder, holes)) = holes_of(occurrences, joint, parts) else {
                continue;
            };
            let keys = holes.others.iter().map(|h| CopyKey::Hole(h.key.clone()));
            let others: Vec<CopyKey> = keys.collect();
            let source = |id| self.assembly.instance(id).map(|i| (i.source, &i.target));
            let part = held_in(joint, holder).map(|(part, _)| part);
            let own = part.and_then(source);
            // The point of the part in the middle of its hole, where a copy in another one has it too.
            let middle = part
                .and_then(|part| occurrences.iter().find(|o| o.id == part))
                .map(|o| o.placement.inverse() * holder.placement * holes.own.center);
            let copies = built.copies.iter();
            let elsewhere = copies.filter(|c| !follow.contains(&c.pattern) && source(c.of) == own);
            let points: Vec<Point3<f64>> = elsewhere
                .filter_map(|copy| occurrences.iter().find(|o| o.id == copy.id))
                .filter_map(|o| Some(holder.placement.inverse() * o.placement * middle?))
                .collect();
            let filled = |hole: &&Hole| points.iter().any(|p| (p - hole.center).norm() < IN_HOLE);
            let mut taken: Vec<CopyKey> = (holes.others.iter().filter(filled))
                .map(|hole| CopyKey::Hole(hole.key.clone()))
                .collect();
            let mut held = Vec::new();
            let mut stay = HashSet::new();
            for other in joints.iter().filter(|j| j.id != joint.id && works(j)) {
                let Some((with, hole)) = held_in(other, holder) else {
                    continue;
                };
                let ours = parts.contains(&with);
                let hole = CopyKey::Hole(hole.clone());
                if Some(with) == part || !(ours || source(with) == own) || !others.contains(&hole) {
                    continue;
                }
                if ours {
                    stay.insert(with);
                    held.push(hole.clone());
                }
                if !taken.contains(&hole) {
                    taken.push(hole);
                }
            }
            let going = parts.iter().filter(|p| !stay.contains(p)).count() + copied_copies;
            found.push(HoleJoint {
                joint: joint.id,
                holder: holder.id,
                own: CopyKey::Hole(holes.own.key.clone()),
                copies: others.len() * going,
                others,
                taken,
                held,
            });
        }
        found
    }

    /// The drafted pattern and those copying it, whose copies go where it puts them.
    fn following_draft(&self) -> Vec<Uuid> {
        let Some(own) = self.pattern().map(|p| p.id) else {
            return Vec::new();
        };
        let mut follow = vec![own];
        // A pattern copies only earlier ones.
        for pattern in self.assembly.patterns() {
            if pattern.parts.iter().any(|part| follow.contains(part)) {
                follow.push(pattern.id);
            }
        }
        follow
    }

    /// The instances `parts`, instances and patterns, copy themselves, and the patterns among
    /// them.
    fn copied_instances(&self, parts: &[Uuid]) -> (Vec<Uuid>, Vec<Uuid>) {
        let (mut instances, mut patterns) = (Vec::new(), Vec::new());
        let mut left = parts.to_vec();
        while let Some(part) = left.pop() {
            if let Some(pattern) = self.assembly.pattern(part) {
                patterns.push(part);
                left.extend(&pattern.parts);
            } else {
                instances.push(part);
            }
        }
        (instances, patterns)
    }

    /// A new pattern filling the free holes like the one a joint holds one of `parts` in, `None`
    /// while there are none.
    #[must_use]
    pub fn fill_pattern(&self, parts: &[Uuid], built: &BuiltAssembly) -> Option<InstancePattern> {
        let by = self
            .hole_joints(parts, built)
            .into_iter()
            .find(|j| j.free() > 0)?;
        Some(InstancePattern {
            id: Uuid::new_v4(),
            name: next_pattern_name(self.assembly),
            parts: parts.to_vec(),
            kind: by.kind(),
            skipped: by.taken,
            expressions: crate::number::Expressions::default(),
        })
    }

    /// The changes putting the drafted pattern on a joint of `parts`. While the one it is on still
    /// holds one of them, only holes filled since are left out.
    fn joint_for(&self, parts: &[Uuid], built: &BuiltAssembly) -> Vec<InstancePatternChange> {
        let Some(pattern) = self.pattern() else {
            return Vec::new();
        };
        let InstancePatternKind::Holes { joint } = pattern.kind else {
            return Vec::new();
        };
        let joints = self.hole_joints(parts, built);
        if let Some(by) = joints.iter().find(|j| Some(j.joint) == joint) {
            let filled = by.taken.iter().filter(|k| !pattern.skipped.contains(k));
            return filled
                .map(|key| InstancePatternChange::SetSkipped(key.clone(), true))
                .collect();
        }
        likeliest(&joints).map_or_else(
            || vec![InstancePatternChange::SetJoint(None)],
            HoleJoint::changes,
        )
    }

    /// The edits filling the holes by `joint`, leaving out those already filled.
    #[must_use]
    pub fn with_pattern_joint(&self, joint: &HoleJoint) -> Vec<AssemblyTransaction> {
        self.pattern()
            .filter(|p| matches!(p.kind, InstancePatternKind::Holes { .. }))
            .filter(|p| p.kind != joint.kind())
            .map_or_else(Vec::new, |pattern| edits(pattern, joint.changes()))
    }

    /// A new pattern copying the `selected` parts, a copy standing for the whole pattern placing
    /// it: one filling holes when a joint holds a part in one with others free, else a Linear one.
    /// `None` unless [`Self::can_add_pattern`].
    #[must_use]
    pub fn new_pattern(&self, selected: &[Uuid], built: &BuiltAssembly) -> Option<InstancePattern> {
        if !self.can_add_pattern() {
            return None;
        }
        let mut parts = Vec::new();
        for part in selected {
            let Ok(part) = self.copied_for(*part, built) else {
                continue;
            };
            let placed =
                self.assembly.instance(part).is_some() || self.assembly.pattern(part).is_some();
            if placed && !parts.contains(&part) {
                parts.push(part);
            }
        }
        if let Some(filling) = self.fill_pattern(&parts, built) {
            return Some(filling);
        }
        let ty = PatternType::Linear;
        let mut pattern = InstancePattern {
            id: Uuid::new_v4(),
            name: next_pattern_name(self.assembly),
            parts,
            kind: InstancePatternKind::Linear {
                direction: ty.default_axis(),
                count: ty.default_count(),
                spacing: DEFAULT_SPACING,
            },
            skipped: Vec::new(),
            expressions: crate::number::Expressions::default(),
        };
        if let Some(spacing) = suggested_spacing(&pattern, built) {
            pattern.set_value(Number::Spacing, spacing);
        }
        Some(pattern)
    }

    /// The committed pattern `id` to open in the dialog, `None` while a dialog is open.
    #[must_use]
    pub fn pattern_to_edit(&self, id: Uuid) -> Option<InstancePattern> {
        if self.draft().is_some() {
            return None;
        }
        self.assembly.pattern(id).cloned()
    }

    fn new_draft(&self) -> bool {
        self.draft()
            .is_some_and(|d| matches!(d.draft.origin, DraftOrigin::New(())))
    }

    /// What the dialog of the open draft kept, read off a draft that came back without it: a
    /// spacing the parts don't suggest was typed.
    #[must_use]
    pub fn kept_pattern_dialog(&self, built: &BuiltAssembly) -> PatternDialog {
        let typed_spacing = self.pattern().filter(|_| self.new_draft()).and_then(|p| {
            let spacing = p.value(Number::Spacing)?;
            let suggested = suggested_spacing(p, built).unwrap_or(DEFAULT_SPACING);
            let typed = p.expressions.get(Number::Spacing).cloned();
            typed.or_else(|| {
                (Some(spacing) != Some(suggested))
                    .then(|| Expression::new(spacing.to_string(), Units::default()))
            })
        });
        PatternDialog { typed_spacing }
    }

    /// `changes` to the drafted pattern, then the spacing its parts and direction suggest after
    /// them unless the pattern was committed or the user typed one.
    fn with_spacing(
        &self,
        dialog: &PatternDialog,
        changes: Vec<InstancePatternChange>,
        built: &BuiltAssembly,
    ) -> Vec<AssemblyTransaction> {
        let Some(pattern) = self.pattern() else {
            return Vec::new();
        };
        let mut after = pattern.clone();
        for change in &changes {
            after.apply_change(change.clone());
        }
        let follows = self.new_draft() && dialog.typed_spacing.is_none();
        let spacing = suggested_spacing(&after, built)
            .filter(|s| follows && after.value(Number::Spacing) != Some(*s))
            .map(InstancePatternChange::SetSpacing);
        edits(pattern, changes.into_iter().chain(spacing))
    }

    /// What a pattern copies for the picked `part`: the whole pattern placing a copy, else `part`.
    fn copied_for(&self, part: Uuid, built: &BuiltAssembly) -> Result<Uuid, PatternRefusal> {
        let Some(copy) = built.copies.iter().find(|c| c.id == part) else {
            return Ok(part);
        };
        let place = |id| self.assembly.patterns().iter().position(|p| p.id == id);
        match self.pattern().map(|p| p.id) {
            Some(own) if own == copy.pattern => Err(PatternRefusal::OwnCopy),
            Some(own) if place(own).is_some_and(|own| place(copy.pattern) > Some(own)) => {
                Err(PatternRefusal::LaterPattern)
            }
            _ => Ok(copy.pattern),
        }
    }

    /// The edits adding each of the clicked `parts` to the copied ones, or taking it out. A copy
    /// stands for the whole pattern placing it.
    ///
    /// # Errors
    ///
    /// Refuses `parts` holding only copies of the drafted pattern and of patterns after it.
    pub fn toggle_parts(
        &self,
        dialog: &PatternDialog,
        parts: &[Uuid],
        built: &BuiltAssembly,
    ) -> Result<Vec<AssemblyTransaction>, PatternRefusal> {
        let Some(pattern) = self.pattern() else {
            return Ok(Vec::new());
        };
        let mut toggled = Vec::new();
        let mut refusal = None;
        for part in parts {
            match self.copied_for(*part, built) {
                Ok(part) if !toggled.contains(&part) => toggled.push(part),
                Ok(_) => {}
                Err(refused) => refusal = Some(refused),
            }
        }
        if toggled.is_empty() {
            return refusal.map_or(Ok(Vec::new()), Err);
        }
        let mut parts = pattern.parts.clone();
        parts.retain(|p| !toggled.contains(p));
        toggled.retain(|p| !pattern.parts.contains(p));
        parts.extend(toggled);
        let mut changes = self.joint_for(&parts, built);
        changes.insert(0, InstancePatternChange::SetParts(parts));
        Ok(self.with_spacing(dialog, changes, built))
    }

    /// The edits emptying the copied parts.
    #[must_use]
    pub fn clear_parts(&self) -> Vec<AssemblyTransaction> {
        match self.pattern() {
            Some(pattern) if !pattern.parts.is_empty() => {
                edits(pattern, [InstancePatternChange::SetParts(Vec::new())])
            }
            _ => Vec::new(),
        }
    }

    /// The edits running the drafted pattern along or about `axis`.
    ///
    /// # Errors
    ///
    /// Refuses an axis on a copy.
    pub fn with_pattern_axis(
        &self,
        dialog: &PatternDialog,
        axis: PatternAxis,
        built: &BuiltAssembly,
    ) -> Result<Vec<AssemblyTransaction>, PatternRefusal> {
        if axis
            .on
            .is_some_and(|on| built.copies.iter().any(|c| c.id == on))
        {
            return Err(PatternRefusal::AxisOnCopy);
        }
        if self
            .pattern()
            .is_none_or(|p| p.kind.axis().is_none_or(|own| *own == axis))
        {
            return Ok(Vec::new());
        }
        Ok(self.with_spacing(dialog, vec![InstancePatternChange::SetAxis(axis)], built))
    }

    /// The edit putting the axis back to the one a new pattern of the drafted type has.
    #[must_use]
    pub fn clear_pattern_axis(
        &self,
        dialog: &PatternDialog,
        built: &BuiltAssembly,
    ) -> Vec<AssemblyTransaction> {
        let Some(pattern) = self.pattern() else {
            return Vec::new();
        };
        let axis = PatternType::of(&pattern.kind).default_axis();
        self.with_pattern_axis(dialog, axis, built)
            .unwrap_or_default()
    }

    /// The edit running the drafted pattern the other way.
    #[must_use]
    pub fn flipped_pattern(&self) -> Vec<AssemblyTransaction> {
        let axis = |pattern: &InstancePattern| pattern.kind.axis().cloned();
        let Some((pattern, mut axis)) = self.pattern().and_then(|p| Some((p, axis(p)?))) else {
            return Vec::new();
        };
        axis.flip = !axis.flip;
        edits(pattern, [InstancePatternChange::SetAxis(axis)])
    }

    /// The edits giving the drafted pattern the type `ty`, keeping a picked axis, a changed count
    /// and the typed spacing.
    #[must_use]
    pub fn with_pattern_type(
        &self,
        dialog: &PatternDialog,
        ty: PatternType,
        built: &BuiltAssembly,
    ) -> Vec<AssemblyTransaction> {
        let Some(pattern) = self.pattern() else {
            return Vec::new();
        };
        let old = PatternType::of(&pattern.kind);
        if old == ty {
            return Vec::new();
        }
        let axis = pattern.kind.axis();
        let picked = axis.filter(|axis| axis.reference != old.default_axis().reference);
        let axis = picked.cloned().unwrap_or_else(|| ty.default_axis());
        let typed_count = pattern.expressions.get(Number::Count).is_some();
        let kept = pattern.kind.count();
        let kept = kept.filter(|count| typed_count || *count != old.default_count());
        let count = kept.unwrap_or_else(|| ty.default_count());
        let mut by_joint = Vec::new();
        let kind = match ty {
            PatternType::Linear => {
                let mut linear = pattern.clone();
                linear.kind = InstancePatternKind::Linear {
                    direction: axis.clone(),
                    count,
                    spacing: DEFAULT_SPACING,
                };
                if let Some(spacing) = suggested_spacing(&linear, built) {
                    linear.set_value(Number::Spacing, spacing);
                }
                linear.kind
            }
            PatternType::Circular => InstancePatternKind::Circular {
                axis: axis.clone(),
                count,
                angle_deg: 360.0,
            },
            PatternType::Holes => {
                let joints = self.hole_joints(&pattern.parts, built);
                by_joint.extend(likeliest(&joints).into_iter().flat_map(HoleJoint::changes));
                InstancePatternKind::Holes { joint: None }
            }
        };
        // The switch leaves the axis and the count as they are, so what the new type wants follows.
        let has = (kind.axis().is_some(), kind.count().is_some());
        let mut changes = vec![InstancePatternChange::SetKind(kind)];
        if has.0 && picked.is_none() {
            changes.push(InstancePatternChange::SetAxis(axis));
        }
        if has.1 && kept.is_none() {
            // Holes dropped the expression in the draft, which the edited pattern still has.
            if pattern.kind.count().is_none() {
                changes.push(InstancePatternChange::SetExpression(Number::Count, None));
            }
            changes.push(InstancePatternChange::SetCount(count));
        }
        changes.extend(by_joint);
        if let (PatternType::Linear, Some(typed)) = (ty, &dialog.typed_spacing) {
            let typed = Some(typed.clone());
            changes.push(InstancePatternChange::SetExpression(Number::Spacing, typed));
        }
        self.with_spacing(dialog, changes, built)
    }

    /// The edit typing `number` of the drafted pattern, a spacing from now on staying the user's.
    #[must_use]
    pub fn with_pattern_number(
        &self,
        dialog: &mut Option<PatternDialog>,
        number: Number,
        expression: Expression,
    ) -> Vec<AssemblyTransaction> {
        if number == Number::Spacing {
            *dialog = Some(PatternDialog {
                typed_spacing: Some(expression.clone()),
            });
        }
        self.pattern().map_or_else(Vec::new, |pattern| {
            edits(
                pattern,
                [InstancePatternChange::SetExpression(
                    number,
                    Some(expression),
                )],
            )
        })
    }

    /// The highest count the drafted pattern takes, by what it copies in `built` to each place.
    #[must_use]
    pub fn most_places(&self, built: &BuiltAssembly) -> u32 {
        let each = self.pattern().map_or(1, |pattern| {
            let mut filled = built.each_place.iter();
            filled
                .find(|(id, _)| *id == pattern.id)
                .map_or_else(|| copied(&pattern.parts, built).count(), |(_, each)| *each)
        });
        let each = u32::try_from(each).unwrap_or(MAX_COPIES).max(1);
        (MAX_COPIES / each + 1).min(MAX_COPIES)
    }

    /// What blocks Accept of the drafted pattern, reading the errors of `built`, a build with the
    /// draft. `None` when nothing does or no Pattern dialog is open.
    #[must_use]
    pub fn pattern_blocker(&self, built: Option<&BuiltAssembly>) -> Option<PatternBlocker> {
        let pattern = self.pattern()?;
        if pattern.parts.is_empty() {
            return Some(PatternBlocker::NoParts);
        }
        let built = built?;
        let error = built.pattern_errors.iter().find(|(p, _)| *p == pattern.id);
        match error {
            Some((_, PatternError::NoJoint)) => Some(PatternBlocker::NoJoint),
            Some(_) => Some(PatternBlocker::Failed),
            None => (matches!(pattern.kind, InstancePatternKind::Holes { .. })
                && pattern.skipped.is_empty()
                && built.copies.iter().all(|c| c.pattern != pattern.id))
            .then_some(PatternBlocker::NoOtherHole),
        }
    }
}

/// The spacing the parts and direction of `pattern` suggest, `None` when it is not Linear, has no
/// parts in `built` or its direction is gone.
fn suggested_spacing(pattern: &InstancePattern, built: &BuiltAssembly) -> Option<f64> {
    let InstancePatternKind::Linear { direction, .. } = &pattern.kind else {
        return None;
    };
    let (_, direction) = direction.line(&built.model.occurrences).ok()?;
    spacing_along(&pattern.parts, direction, built)
}

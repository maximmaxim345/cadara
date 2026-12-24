//! The Pattern dialog without UI: the parts and the axis it takes, its type, defaults and name,
//! the picks it refuses and what blocks its Accept.

use crate::assembly::{Assembly, AssemblyTransaction};
use crate::build::BuiltAssembly;
use crate::number::{Number, Numbered};
use crate::pattern::{InstancePattern, InstancePatternChange, InstancePatternKind, PatternAxis};
use crate::session::{AssemblyDraft, DraftItem, DraftOrigin, ItemDraft};
use crate::tool::ItemTool;
use modeling_module::expression::{Expression, Units};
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
}

impl PatternType {
    pub const ALL: [Self; 2] = [Self::Linear, Self::Circular];

    #[must_use]
    pub const fn of(kind: &InstancePatternKind) -> Self {
        match kind {
            InstancePatternKind::Linear { .. } => Self::Linear,
            InstancePatternKind::Circular { .. } => Self::Circular,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Circular => "Circular",
        }
    }

    /// The label of the field holding the axis.
    #[must_use]
    pub const fn axis_label(self) -> &'static str {
        match self {
            Self::Linear => "Direction",
            Self::Circular => "Axis",
        }
    }

    /// What the pattern's row and dialog say when the build found the axis by its position.
    #[must_use]
    pub fn found_by_position(self) -> String {
        format!("{} was found by its position, check it.", self.axis_label())
    }

    const fn default_axis(self) -> PatternAxis {
        PatternAxis::world(match self {
            Self::Linear => WorldAxis::X,
            Self::Circular => WorldAxis::Z,
        })
    }

    const fn default_count(self) -> u32 {
        match self {
            Self::Linear => 3,
            Self::Circular => 6,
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
    /// The build could not place the copies, which the dialog's status names.
    Failed,
}

impl PatternBlocker {
    /// The line under the dialog naming the pick it needs, empty when the status names the error.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::NoParts => "Click a part to copy.",
            Self::Failed => "",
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

/// One and a half times the size of `parts` along `direction`, in whole millimeters from 1 up,
/// so copies never start inside each other. `None` when `built` places none of them.
#[must_use]
pub fn spacing_along(
    parts: &[Uuid],
    direction: Unit<Vector3<f64>>,
    built: &BuiltAssembly,
) -> Option<f64> {
    let copied = |id: Uuid| {
        parts.contains(&id)
            || built
                .copies
                .iter()
                .any(|c| c.id == id && parts.contains(&c.pattern))
    };
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for occurrence in built.model.occurrences.iter().filter(|o| copied(o.id)) {
        let Some((min, max)) = occurrence.source.shape.bounding_box() else {
            continue;
        };
        for corner in 0..8 {
            let corner = Point3::from(std::array::from_fn(|axis| {
                if corner >> axis & 1 == 0 {
                    min[axis]
                } else {
                    max[axis]
                }
            }));
            let along = (occurrence.placement * corner).coords.dot(&direction);
            (low, high) = (low.min(along), high.max(along));
        }
    }
    let spacing = (high - low) * 1.5;
    (spacing.is_finite() && spacing > 1e-3).then(|| {
        if spacing >= 1.0 {
            spacing.round()
        } else {
            spacing
        }
    })
}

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

    /// A new Linear pattern copying the `selected` parts, a copy standing for the whole pattern
    /// placing it. `None` unless [`Self::can_add_pattern`].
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
        Ok(self.with_spacing(dialog, vec![InstancePatternChange::SetParts(parts)], built))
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
        if self.pattern().is_none_or(|p| *p.kind.axis() == axis) {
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
        self.pattern().map_or_else(Vec::new, |pattern| {
            let mut axis = pattern.kind.axis().clone();
            axis.flip = !axis.flip;
            edits(pattern, [InstancePatternChange::SetAxis(axis)])
        })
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
        let (axis, moved) = if axis.reference == old.default_axis().reference {
            (ty.default_axis(), true)
        } else {
            (axis.clone(), false)
        };
        let recount = pattern.kind.count() == old.default_count()
            && pattern.expressions.get(Number::Count).is_none();
        let count = if recount {
            ty.default_count()
        } else {
            pattern.kind.count()
        };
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
        };
        // The switch leaves the axis and the count as they are, so what the new type wants follows.
        let mut changes = vec![InstancePatternChange::SetKind(kind)];
        changes.extend(moved.then_some(InstancePatternChange::SetAxis(axis)));
        changes.extend(recount.then_some(InstancePatternChange::SetCount(count)));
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

    /// What blocks Accept of the drafted pattern, reading the errors of `built`, a build with the
    /// draft. `None` when nothing does or no Pattern dialog is open.
    #[must_use]
    pub fn pattern_blocker(&self, built: Option<&BuiltAssembly>) -> Option<PatternBlocker> {
        let pattern = self.pattern()?;
        if pattern.parts.is_empty() {
            return Some(PatternBlocker::NoParts);
        }
        built
            .is_some_and(|b| b.pattern_errors.iter().any(|(p, _)| *p == pattern.id))
            .then_some(PatternBlocker::Failed)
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

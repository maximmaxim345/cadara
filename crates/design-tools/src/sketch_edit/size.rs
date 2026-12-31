//! How large an edit may make a sketch, judged from counts before any copy is made.
use super::{id, wire::Layout, Edit, Editor, Entity, Error, PersistentData, Sketch, Step, Target};
use modeling_module::{
    expression::Parameter,
    number::Input,
    operation::{sketch_pattern::PatternValue, ModelingOperation},
};
use std::collections::{BTreeSet, HashSet};
use texts::untranslated;
use uuid::Uuid;

/// The most curves a sketch may have after an assistant copied some, those of its patterns included.
///
/// Measured on an Apple laptop with 4000 lines or circles in one sketch: a release build plans one
/// more edit in up to 0.07 s and builds the sketch in 0.2 to 0.3 s, a test build takes 0.6 s and
/// 1.2 to 2.1 s. The time grows faster than the number of curves.
pub const MOST_CURVES: usize = 4000;

/// How many curves a letter of a text counts as. It takes as long to build as two circles of a full
/// sketch, on the same laptop 0.26 s for 2000 letters in a release build and 1.2 s in a test build.
const LETTER: usize = 2;

fn letters(content: &str) -> usize {
    let drawn = content.chars().filter(|letter| !letter.is_whitespace());
    drawn.count().saturating_mul(LETTER)
}

/// How many curves a curve counts as, a text with its letters.
fn weight(entity: &Entity) -> usize {
    match entity {
        Entity::Text(text) => letters(&text.content).saturating_add(1),
        _ => 1,
    }
}

/// [`weight`] of curve `id` of `sketch`, which can be a side of a polygon.
fn weight_of(sketch: &Sketch, id: Uuid) -> usize {
    let text = sketch.text(id);
    text.map_or(0, |text| letters(&text.content))
        .saturating_add(1)
}

/// How many curves the copies of all patterns of a stored sketch count as.
fn copied(stored: &Sketch) -> usize {
    let patterns = stored.patterns.iter().map(|(_, pattern)| {
        let sources = pattern.sources.iter().map(|id| weight_of(stored, *id));
        let instances = pattern.kind.instances().len();
        sources.sum::<usize>().saturating_mul(instances)
    });
    patterns.fold(0, usize::saturating_add)
}

/// The curves the patterns of a stored sketch made, which it holds beside their sources.
fn made(stored: &Sketch) -> HashSet<Uuid> {
    let patterns = stored.patterns.iter().flat_map(|(id, pattern)| {
        let instances = pattern.kind.instances().into_iter();
        instances.flat_map(move |index| {
            let sources = pattern.sources.iter();
            sources.map(move |source| pattern.copy_id(*id, *source, index))
        })
    });
    patterns.collect()
}

/// How many curves a stored sketch has once its polygons and patterns are built, each letter
/// counted as several.
#[must_use]
pub fn curve_count(stored: &Sketch) -> usize {
    let made = made(stored);
    let own = |id: &Uuid| !made.contains(id) && stored.polygon_of(*id).is_none();
    let drawn = stored.entities.iter().filter(|(id, _)| own(id));
    let drawn = drawn.map(|(_, entity)| weight(entity));
    let polygons = stored.polygons.iter().map(|(_, p)| p.sides as usize + 1);
    drawn
        .chain(polygons)
        .fold(copied(stored), usize::saturating_add)
}

/// A stored sketch without the curves its patterns made, to count with other patterns.
#[must_use]
pub fn without_copies(stored: &Sketch) -> Sketch {
    let made = made(stored);
    let mut sources = stored.clone();
    sources.entities.retain(|(id, _)| !made.contains(id));
    sources
}

/// Whether a parameter can change how many copies a pattern of the sketch `step` makes.
#[must_use]
pub fn counts_by_formula(step: &Step) -> bool {
    matches!(step.operation, ModelingOperation::Sketch(_))
        && step.live_expressions().any(|(input, _)| {
            matches!(
                input,
                Input::SketchPattern {
                    value: PatternValue::Count | PatternValue::SecondCount,
                    ..
                }
            )
        })
}

/// Refuses `after` when the numbers it reads now make more copies in a sketch than in `before`
/// and leave the sketch too large.
pub fn check_counts(
    before: &PersistentData,
    after: &PersistentData,
    host: &[Parameter],
) -> Result<(), Error> {
    for step in after.steps() {
        if step.suppressed || !counts_by_formula(step) {
            continue;
        }
        let resolved = after.resolved(step, host).0;
        let ModelingOperation::Sketch(now) = &resolved.operation else {
            continue;
        };
        if curve_count(now) <= MOST_CURVES {
            continue;
        }
        let mut steps = before.steps().iter();
        let had = steps
            .find(|s| s.id == step.id && !s.suppressed)
            .map_or(0, |step| {
                let resolved = before.resolved(step, host).0;
                match &resolved.operation {
                    ModelingOperation::Sketch(then) => copied(then),
                    _ => 0,
                }
            });
        if copied(now) > had {
            return Err(too_large(untranslated("Make fewer copies.")));
        }
    }
    Ok(())
}

/// How many copies of each curve `layout` makes.
const fn copies(layout: &Layout) -> usize {
    match layout {
        Layout::Offset { .. } | Layout::Mirror { .. } => 1,
        Layout::Linear {
            count,
            second: Some(row),
            ..
        } => (count.saturating_mul(row.count) as usize).saturating_sub(1),
        Layout::Linear { count, .. } | Layout::Circular { count, .. } => {
            (*count as usize).saturating_sub(1)
        }
    }
}

impl Editor<'_> {
    /// How many curves `geometry` stands for. A polygon comes with its sides and circle, a text
    /// with its line.
    fn curves_of(&self, geometry: &[Target]) -> usize {
        let mut polygons = BTreeSet::new();
        let mut curves = 0_usize;
        for id in geometry.iter().filter_map(Target::id) {
            let owner = self.shown.polygon_of(id).map_or(id, |(polygon, _)| polygon);
            if let Some(polygon) = self.shown.polygon(owner) {
                if polygons.insert(owner) {
                    curves = curves.saturating_add(polygon.sides as usize + 1);
                }
            } else {
                let text = usize::from(self.shown.text(id).is_some());
                curves = curves.saturating_add(weight_of(self.shown, id) + text);
            }
        }
        curves
    }

    /// Refuses `edit` before any work when its copies would make the sketch too large.
    pub(super) fn check_size(&self, edit: &Edit) -> Result<(), Error> {
        let held = self.held();
        let (gone, added) = match edit {
            Edit::Pattern { curves, layout, .. } => {
                (0, self.curves_of(curves).saturating_mul(copies(layout)))
            }
            Edit::EditPattern {
                pattern,
                curves,
                layout,
                ..
            } => {
                let stored = self.stored.pattern(id(pattern)?).ok_or(Error::Stale)?;
                let sources = stored.sources.iter();
                let sources = sources.map(|id| weight_of(self.shown, *id)).sum::<usize>();
                let instances = stored.kind.instances().len();
                let new = curves
                    .as_ref()
                    .map_or(sources, |curves| self.curves_of(curves));
                let times = layout.as_ref().map_or(instances, copies);
                (sources.saturating_mul(instances), new.saturating_mul(times))
            }
            Edit::Transform {
                geometry,
                copy: true,
                ..
            } => (0, self.curves_of(geometry)),
            Edit::Corner { corners, .. } => (0, corners.len()),
            Edit::EditCorner {
                fillet,
                corners: Some(corners),
                ..
            } => {
                let stored = self.stored.fillet(id(fillet)?).ok_or(Error::Stale)?;
                (stored.corners.len(), corners.len())
            }
            Edit::Text { content, .. } => (0, letters(content) + 1),
            Edit::EditText {
                text,
                content: Some(content),
                ..
            } => {
                let text = id(text)?;
                let stored = self.stored.text(text).ok_or(Error::Stale)?;
                let patterns = self.stored.patterns.iter();
                let copies = patterns
                    .filter(|(_, pattern)| pattern.sources.contains(&text))
                    .map(|(_, pattern)| pattern.kind.instances().len())
                    .fold(1, usize::saturating_add);
                let size = |text| letters(text).saturating_mul(copies);
                (size(&stored.content), size(content))
            }
            _ => return Ok(()),
        };
        let after = held.saturating_sub(gone).saturating_add(added);
        if after <= MOST_CURVES || after <= held {
            return Ok(());
        }
        Err(too_large(match edit {
            Edit::Text { .. } | Edit::EditText { .. } => untranslated("Write fewer letters."),
            _ => untranslated("Copy fewer, or copy the step of the Part instead."),
        }))
    }

    /// How many curves the sketch has now, its copies and letters included.
    fn held(&self) -> usize {
        let curves = self.shown.entities.iter();
        let curves = curves.map(|(_, entity)| weight(entity));
        curves.fold(0, usize::saturating_add)
    }

    /// Refuses `added` more curves when the sketch would be too large with them.
    pub(super) fn room_for(&self, added: usize) -> Result<(), Error> {
        if self.held().saturating_add(added) <= MOST_CURVES {
            return Ok(());
        }
        Err(too_large(untranslated("Project fewer edges.")))
    }
}

fn too_large(instead: &str) -> Error {
    Error::Design(format!(
        "{} {MOST_CURVES} {} {LETTER}. {instead}",
        untranslated("This sketch would have more than"),
        untranslated("curves, the most an assistant can make. A letter counts as"),
    ))
}

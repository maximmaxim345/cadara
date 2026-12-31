//! Bound the coils an assistant winds from the regions of a sketch. Each region is swept over every
//! turn and joined with all others, so the build takes far longer with each one.
use super::{
    pattern_changes::{active, selected},
    problem,
    sweep::Inputs,
    Error, ModelingOperation, PersistentData, Step,
};
use modeling_module::{
    expression::Parameter,
    operation::{
        coil::{CoilProfile, CoilSection},
        sketch::{Sketch, SketchEntity},
    },
    profile::{build_profile, too_busy_for_regions, ProfileLoop},
};
use texts::untranslated;

const MAX_REGIONS: usize = 16;
/// The most sides times turns of a coil of one region. A cut with it takes about ten seconds.
const MAX_ALONE: f64 = 400.0;
/// The most regions times sides times turns of a coil of several, since each is joined with all
/// others over every turn.
const MAX_JOINED: f64 = 120.0;
/// What an outline counts for at least. A circle takes as long as four sides.
const FEWEST_SIDES: usize = 4;

/// What a coil builds from a sketch.
#[derive(Clone, Copy)]
struct Demand {
    outline: Outline,
    turns: f64,
}

/// The regions of a coil with the sides of all of them.
#[derive(Clone, Copy, Default)]
struct Outline {
    regions: usize,
    sides: usize,
}

impl Demand {
    /// How much of what a coil may take this one takes.
    fn share(self) -> f64 {
        let count = |n: usize| u32::try_from(n).map_or(f64::INFINITY, f64::from);
        let Outline { regions, sides } = self.outline;
        let swept = count(sides) * self.turns;
        if regions > 1 {
            count(regions) * swept / MAX_JOINED
        } else {
            swept / MAX_ALONE
        }
    }

    fn fits(self) -> bool {
        self.outline.regions <= MAX_REGIONS && self.share() <= 1.0
    }

    fn refusal(self) -> Error {
        let Outline { regions, sides } = self.outline;
        Error::Design(format!(
            "{} {regions}, {} {sides}, {} {}. {} {MAX_ALONE}. {} {MAX_REGIONS} {} {MAX_JOINED}. {} {FEWEST_SIDES} {}",
            untranslated("This coil takes too long to build. Regions:"),
            untranslated("sides:"),
            untranslated("turns:"),
            self.turns,
            untranslated("With one region, sides times turns can be at most"),
            untranslated("With 2 to"),
            untranslated("regions, regions times sides times turns can be at most"),
            untranslated("Each outline counts as at least"),
            untranslated("sides, a circle too."),
        ))
    }
}

pub(super) fn profile(operation: &ModelingOperation) -> Option<&CoilProfile> {
    let ModelingOperation::Coil(coil) = operation else {
        return None;
    };
    let profile = coil.profile.as_ref();
    profile.filter(|_| coil.section == CoilSection::Sketch)
}

fn turns(part: &PersistentData, step: &Step, host: &[Parameter]) -> f64 {
    match &part.resolved(step, host).0.operation {
        ModelingOperation::Coil(coil) => coil.revolutions,
        _ => 0.0,
    }
}

fn outline(inputs: &mut Inputs, profile: &CoilProfile) -> Result<Outline, Error> {
    let sketch = match inputs.sketch(profile.sketch_id) {
        // Its regions show only in the finished model, after the work.
        Err(Error::Invalid) => {
            return Err(problem(untranslated(
                "The size of a coil of this sketch can't be checked before it is built. Use a sketch that solves, without projected edges, text or formulas on sketch patterns.",
            )))
        }
        sketch => sketch?,
    };
    if too_busy_for_regions(sketch) {
        return Err(Error::TooLarge);
    }
    let drawn = build_profile(profile.sketch_id, sketch);
    if drawn.too_large {
        return Err(Error::TooLarge);
    }
    let wound = selected(&drawn, sketch, &profile.regions, None, |_, _| {});
    let loops = wound
        .iter()
        .flat_map(|region| std::iter::once(&region.outer).chain(&region.holes));
    Ok(Outline {
        regions: wound.len(),
        sides: loops.map(|edges| sides(sketch, edges)).sum(),
    })
}

/// The sides of one closed outline. A spline counts as many as it has points.
fn sides(sketch: &Sketch, outline: &ProfileLoop) -> usize {
    let curves = outline.fragments.iter();
    let sides = curves.map(|(curve, _)| {
        let entity = sketch.entities.iter().find(|(id, _)| *id == curve.entity);
        match entity.map(|(_, entity)| entity) {
            Some(SketchEntity::Spline { through, .. }) => through.len(),
            _ => 1,
        }
    });
    sides.sum::<usize>().max(FEWEST_SIDES)
}

/// Refuse a coil that is new or grows past the limits. One a user made larger stays as it is.
pub(super) fn check_budget(
    before: &PersistentData,
    after: &PersistentData,
    host: &[Parameter],
) -> Result<(), Error> {
    if !active(after).any(|step| profile(&step.operation).is_some()) {
        return Ok(());
    }
    let mut old = Inputs::new(before, host)?;
    let mut next = Inputs::new(after, host)?;
    for step in active(after) {
        let Some(wound) = profile(&step.operation) else {
            continue;
        };
        let prior = active(before)
            .find(|prior| prior.id == step.id && profile(&prior.operation) == Some(wound));
        let changed = next.changed(&old, wound.sketch_id);
        let turns_now = turns(after, step, host);
        let turns_before = prior.map(|prior| turns(before, prior, host));
        if !changed && turns_before.is_some_and(|before| turns_now <= before) {
            continue;
        }
        let outline_now = match outline(&mut next, wound) {
            // A missing or suppressed sketch gives the coil nothing to wind.
            Err(Error::Stale) if prior.is_some() => continue,
            count => count?,
        };
        let demand = Demand {
            outline: outline_now,
            turns: turns_now,
        };
        if demand.fits() {
            continue;
        }
        let shrinks = turns_before.is_some_and(|turns| {
            outline(&mut old, wound).is_ok_and(|outline| {
                let before = Demand { outline, turns };
                demand.outline.regions <= before.outline.regions && demand.share() <= before.share()
            })
        });
        if !shrinks {
            return Err(demand.refusal());
        }
    }
    Ok(())
}

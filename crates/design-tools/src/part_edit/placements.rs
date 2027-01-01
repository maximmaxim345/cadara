//! A placement can need more pattern copies or sketch regions than its source Part.
use super::{
    coils, patterns, profile_cuts, sweep, BuiltModel, Error, ModelingOperation, PersistentData,
    Step,
};
use crate::inspection::build;
use assembly_module::{names::instance_name, AssemblyModule};
use design_commands::quoted;
use model_cache::ModelCache;
use modeling_module::expression::{names, Parameter};
use modeling_module::inputs::ProjectInputs;
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;

/// Check resolved pattern counts, extents, coil turns and profile inputs before rebuilding a changed Part.
///
/// An unrelated edit may leave an existing large desktop pattern in place. `files` has those the
/// Part imports.
///
/// # Errors
/// Rejects ambiguous steps, unsafe copy counts, extents and topology growth,
/// or an incomplete source when a pattern grows.
pub fn check_budget(
    before: &PersistentData,
    after: &PersistentData,
    files: &dyn ProjectInputs,
) -> Result<(), Error> {
    check_budget_with_host(before, after, &[], files)
}

/// Like [`check_budget`], resolving an inline Part's expressions in its host's scope.
///
/// # Errors
/// Rejects unsafe copy counts, extents and topology growth, or an incomplete source.
pub fn check_budget_with_host(
    before: &PersistentData,
    after: &PersistentData,
    host: &[Parameter],
    files: &dyn ProjectInputs,
) -> Result<(), Error> {
    check(before, after, (host, files), None)
}

pub(super) fn check(
    before: &PersistentData,
    after: &PersistentData,
    (host, files): (&[Parameter], &dyn ProjectInputs),
    model: Option<&BuiltModel>,
) -> Result<(), Error> {
    crate::sketch_edit::check_counts(before, after, host)?;
    crate::sketch_edit::image::check_spline_parameters(before, after, host, model)?;
    profile_cuts::check_budget(before, after, host)?;
    sweep::check_budget(before, after, host, model)?;
    coils::check_budget(before, after, host)?;
    patterns::check_budget(before, after, (host, files), model)
}

/// Whether an edit to the Part of `step` can affect the checks of its geometry or its copies.
#[must_use]
pub fn needs_check(step: &Step) -> bool {
    needs_placement_check(&step.operation) || crate::sketch_edit::counts_by_formula(step)
}

/// Whether an edit to this Part can affect a placement's geometry checks.
#[must_use]
pub fn needs_placement_check(operation: &ModelingOperation) -> bool {
    match operation {
        ModelingOperation::Pattern(_) | ModelingOperation::Sweep(_) => true,
        ModelingOperation::Sketch(sketch) => crate::sketch_edit::has_spline(sketch),
        ModelingOperation::Extrude(_)
        | ModelingOperation::Fillet(_)
        | ModelingOperation::Chamfer(_)
        | ModelingOperation::Datum(_)
        | ModelingOperation::Hole(_)
        | ModelingOperation::Shell(_)
        | ModelingOperation::Revolve(_)
        | ModelingOperation::Loft(_)
        | ModelingOperation::Move(_)
        | ModelingOperation::ReferenceImage(_)
        | ModelingOperation::Import(_)
        | ModelingOperation::Combine(_)
        | ModelingOperation::Coil(_)
        | ModelingOperation::Split(_)
        | ModelingOperation::Gear(_)
        | ModelingOperation::Rib(_)
        | ModelingOperation::Draft(_)
        | ModelingOperation::DeleteFace(_)
        | ModelingOperation::OffsetFace(_)
        | ModelingOperation::MoveFace(_)
        | ModelingOperation::Thicken(_)
        | ModelingOperation::Lid(_)
        | ModelingOperation::ContourFlange(_)
        | ModelingOperation::Flange(_)
        | ModelingOperation::ConvertToSheet(_)
        | ModelingOperation::Scale(_)
        | ModelingOperation::Thread(_) => {
            profile_cuts::Section::picked(operation).is_some()
                || coils::profile(operation).is_some()
        }
    }
}

/// Check the changed Part and the effective parameters of each placement
/// before rebuilding any of its users. Use the view just before the edit.
///
/// # Errors
/// Returns the first pattern or profile budget failure in the source or a placed copy.
pub fn check_placed_budget(
    view: &ProjectView,
    source: DataId,
    before: &PersistentData,
    after: &PersistentData,
) -> Result<(), Error> {
    if !after
        .steps()
        .iter()
        .any(|s| !s.suppressed && needs_check(s))
    {
        return Ok(());
    }
    let host = model_cache::outer_parameters(view, source);
    check_budget_with_host(before, after, &host, view)?;
    for user in view.users(source) {
        let Some(assembly) = view.open_data_by_id::<AssemblyModule>(user) else {
            continue;
        };
        for item in assembly.persistent.instances() {
            if item.source == source && !item.overrides.is_empty() {
                check_budget_with_host(
                    &before.overridden(&item.overrides),
                    &after.overridden(&item.overrides),
                    &host,
                    view,
                )?;
            }
        }
    }
    Ok(())
}

/// Refuses `next` for the `part` that `data` holds when a name leaves it that a value reads which a
/// placement sets.
///
/// This does not ask whether the value would find another parameter of that name, in the part or in
/// the Assembly around it, as a later command of the batch can still give it one.
///
/// # Errors
/// Names the placement and the parameter.
pub(super) fn check_names_read(
    view: &ProjectView,
    data: DataId,
    part: &PersistentData,
    next: &PersistentData,
) -> Result<(), Error> {
    let has = |part: &PersistentData, name: &str| part.parameters().iter().any(|p| p.name == name);
    let stays = |id: &Uuid| next.parameters().iter().any(|p| p.id == *id);
    for user in view.users(data) {
        let Some(assembly) = view.open_data_by_id::<AssemblyModule>(user) else {
            continue;
        };
        let placed = assembly.persistent.instances();
        for item in placed.iter().filter(|i| i.source == data) {
            let values = item.overrides.iter().filter(|(id, _)| stays(id));
            let mut read = values.flat_map(|(_, value)| names(&value.text));
            if let Some(name) = read.find(|name| has(part, name) && !has(next, name)) {
                let owner = view.owner_of(user).and_then(|id| view.open_document(id));
                let owner = owner.ok_or(Error::Stale)?;
                return Err(Error::Design(format!(
                    "{} {} {} {} {} {}. {}",
                    untranslated("The placement"),
                    quoted(&instance_name(view, placed, item.id)),
                    untranslated("in"),
                    quoted(&owner.name()),
                    untranslated("sets a value for this part that reads its parameter"),
                    quoted(&name),
                    untranslated("Without that name the value would fail or read another parameter. First give the placement a value that does not read it with set_override, then send this edit again."),
                )));
            }
        }
    }
    Ok(())
}

fn with_sections(view: &ProjectView, source: DataId) -> Option<&PersistentData> {
    let part = view.open_data_by_id::<ModelingModule>(source)?.persistent;
    part.steps()
        .iter()
        .any(|s| {
            !s.suppressed
                && matches!(&s.operation, ModelingOperation::Sweep(x) if x.round.is_none())
        })
        .then_some(part)
}

/// Check the final Sweep sections of an affected Part or Assembly. Inspect
/// the walked sketches so projections and placement overrides participate.
///
/// # Errors
/// Rejects newly open profiles, excessive growth and missing source models.
pub fn check_sweep_profiles_for(
    cache: &ModelCache,
    before: &Arc<ProjectView>,
    after: &Arc<ProjectView>,
    data: DataId,
) -> Result<(), Error> {
    let prior = |source| {
        before
            .open_data_by_id::<ModelingModule>(source)
            .map(|part| part.persistent)
            .ok_or(Error::Stale)
    };
    let Some(assembly) = after.open_data_by_id::<AssemblyModule>(data) else {
        let Some(next) = with_sections(after, data) else {
            return Ok(());
        };
        let original = build(cache, before, data)?;
        let model = build(cache, after, data)?;
        return sweep::check_profiles(prior(data)?, next, &original, &model);
    };
    if !assembly
        .persistent
        .instances()
        .iter()
        .any(|i| with_sections(after, i.source).is_some())
    {
        return Ok(());
    }
    let previous = before.open_data_by_id::<AssemblyModule>(data);
    let original = build(cache, before, data)?;
    let old_sources: BTreeMap<_, _> = original
        .occurrences
        .iter()
        .filter(|o| o.copy.is_none())
        .map(|o| ((o.id, o.data), &o.source))
        .collect();
    let model = build(cache, after, data)?;
    let mut checked = BTreeSet::new();
    for placed in model.occurrences.iter().filter(|o| o.copy.is_none()) {
        let Some(item) = assembly.persistent.instance(placed.id) else {
            continue;
        };
        let source = item.source;
        let Some(next) = with_sections(after, source) else {
            continue;
        };
        let old = previous
            .as_ref()
            .and_then(|a| a.persistent.instance(item.id))
            .filter(|i| i.source == source);
        // A plain instance uses the source's check. Include both sides of
        // an override reset, even when the new value is the default.
        if item.overrides.is_empty()
            && old.is_none_or(|i| i.overrides.is_empty())
            && assembly_module::host_of(after, source).is_none()
        {
            continue;
        }
        let key = (
            source,
            old.and_then(|i| model_cache::override_id(before, source, &i.overrides)),
            model_cache::override_id(after, source, &item.overrides),
        );
        if !checked.insert(key) {
            continue;
        }
        // For a new placement, compare the override with its unplaced Part.
        let baseline = if let Some(model) = old_sources.get(&(item.id, source)) {
            Arc::clone(model)
        } else {
            build(cache, before, source)?
        };
        sweep::check_profiles(prior(source)?, next, &baseline, &placed.source)?;
    }
    Ok(())
}

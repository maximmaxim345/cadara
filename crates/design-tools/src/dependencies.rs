//! Compare the builds before and after a proposed edit, including every reader
//! of the changed data. Use [`dependents`] to reject regressions and [`report`]
//! to inspect them on a trial view.
mod profiles;

#[cfg(not(target_arch = "wasm32"))]
use crate::drawing_edit::LayoutWarnings;
use crate::{
    assembly_edit::{self, Failures},
    inspection::build,
    layout::lines::{frame_of, Subject},
    BranchLibrary, PlanError,
};
use assembly_module::{
    build::{BuiltAssembly, SourceError},
    AssemblyModule,
};
use design_commands::Limit;
use drawing_module::{Drawing, DrawingModule};
use model_cache::ModelCache;
use model_io::dimension::{Looking, Trust};
use modeling_module::{
    expression::ExpressionError,
    persistent_data::{BuiltModel, ModelingTransaction, SetBodyMaterial},
    ModelingModule,
};
use module::DataSection;
use project::{DataId, DocumentId, ProjectView};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;

const MAX_DIAGNOSTICS: usize = 256;
/// The most bytes the messages of all rows take, so they never make a reply too long. Rows after
/// that come without one.
const MAX_WORDS: usize = 16 * 1024;

fn exact_bounds(model: &BuiltModel) -> Option<Value> {
    if model.shape.is_null() {
        return None;
    }
    let (min, max) = model.bounds()?;
    let size: [f64; 3] = std::array::from_fn(|i| max[i] - min[i]);
    if size.iter().any(|d| !d.is_finite() || *d < 0.) {
        return None;
    }
    Some(json!({"min_mm":min,"max_mm":max,"size_mm":size}))
}

/// Geometry in millimeters, square millimeters and cubic millimeters.
/// The bounds follow the model surfaces, independent of display triangulation.
#[must_use]
pub fn geometry(model: &BuiltModel) -> Value {
    let bounds = exact_bounds(model);
    let measures = bounds.as_ref().and_then(|_| model.shape.measures());
    json!({"bounds":bounds,"bodies":model.body_count(),"volume_mm3":measures.as_ref().map(|m|m.volume),
        "area_mm2":measures.as_ref().map(|m|m.area),"centroid_mm":measures.map(|m|m.center),
        "step_errors":model.errors.len(),"step_warnings":model.warnings.len()})
}

// Keep evidence separate from the public summary. A different failure on the
// same item must still block the edit, even when both summaries are identical.
struct Issue {
    summary: Value,
    evidence: Value,
    /// What the model says about it, only for a step of the Part the edit itself changes.
    message: Option<String>,
}

impl Issue {
    const fn visible(summary: Value) -> Self {
        Self {
            summary,
            evidence: Value::Null,
            message: None,
        }
    }

    fn saying(self, message: Option<String>) -> Self {
        Self { message, ..self }
    }

    fn item(kind: &'static str, id: Uuid, evidence: Value) -> Self {
        Self {
            summary: json!({"severity":"error","kind":kind,"id":id}),
            evidence,
            message: None,
        }
    }

    fn allows(&self, current: &Self) -> bool {
        // A repaired dimension still exports with a warning. Losing it
        // omits it entirely. Allow the improvement in the other direction.
        (&self.summary, &self.evidence) == (&current.summary, &current.evidence)
            || (self.summary["trust"] == "lost"
                && current.summary["trust"] == "repaired"
                && self.summary["dimension"] == current.summary["dimension"])
    }
}

/// Public issues of the assembly and its nested placements, without source
/// identifiers, private paths or messages from the model.
pub fn assembly_issues<'a>(
    result: &'a BuiltAssembly,
    failures: &'a Failures,
) -> impl Iterator<Item = Value> + 'a {
    assembly_errors(result, failures, |_| false).map(|issue| issue.summary)
}

fn assembly_errors<'a>(
    result: &'a BuiltAssembly,
    failures: &'a Failures,
    new: impl Fn(Uuid) -> bool + 'a,
) -> impl Iterator<Item = Issue> + 'a {
    // Failures compares the two snaps and each nested position separately.
    let placements = result.instance_errors.iter().map(move |(id, reason)| {
        if *reason == SourceError::Empty && new(*id) {
            // A new part starts without a body, which breaks nothing.
            return Issue::visible(json!({"severity":"note","kind":"empty_part","id":id}));
        }
        Issue::item("placement", *id, json!(reason))
    });
    let joints = result
        .joint_errors
        .iter()
        .map(|(id, _)| Issue::item("joint", *id, Value::Null));
    let links = result
        .link_errors
        .iter()
        .map(|(id, reason)| Issue::item("link", *id, json!(reason)));
    let patterns = result
        .pattern_errors
        .iter()
        .map(|(id, reason)| Issue::item("pattern", *id, json!(reason)));
    let inputs = result
        .input_errors
        .iter()
        .map(|(id, reason)| Issue::item("input", *id, json!(reason)));
    let positions = failures
        .placements()
        .map(|id| Issue::item("position", id, Value::Null));
    let omitted = failures
        .omitted_placements()
        .map(|id| Issue::item("placement", id, Value::Null));
    placements
        .chain(joints)
        .chain(links)
        .chain(patterns)
        .chain(inputs)
        .chain(positions)
        .chain(omitted)
}

fn drawing_issues(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    drawing: &Drawing,
    other: Option<&Drawing>,
    #[cfg(not(target_arch = "wasm32"))] mut layout: Option<(&mut LayoutWarnings<'_>, DocumentId)>,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut checked = BTreeSet::new();
    for (index, sheet) in drawing.sheets().iter().enumerate() {
        // start_sheet can show a partial model. Additional sheets promise a
        // complete source even if a later edit restores a pre-existing fault.
        let added = index != 0 && other.is_none_or(|old| old.sheet(sheet.id).is_none());
        #[cfg(not(target_arch = "wasm32"))]
        let mut page = layout
            .as_mut()
            .map(|(checks, owner)| checks.sheet(*owner, drawing, sheet));
        for item in sheet.views() {
            let Some(subject) = Subject::of(drawing, item) else {
                issues.push(Issue::visible(
                    json!({"severity":"error","kind":"missing_view","view":item.id}),
                ));
                continue;
            };
            let (source, seen) = (subject.source, subject.seen);
            let Ok(model) = build(cache, view, source) else {
                issues.push(Issue::visible(
                    json!({"severity":"error","kind":"missing_source","view":item.id}),
                ));
                continue;
            };
            if model.body_count() == 0 {
                issues.push(Issue::visible(
                    json!({"severity":"error","kind":"empty_source","view":item.id}),
                ));
            } else if added
                && checked.insert(source)
                && crate::inspection::complete(cache, view, source).is_err()
            {
                issues.push(Issue::visible(
                    json!({"severity":"error","kind":"incomplete_source","view":item.id}),
                ));
            }
            let mut looking = Looking {
                frame: frame_of(seen),
                seen,
                factor: drawing.scale_of(item.id).unwrap_or(sheet.scale).factor(),
                middle: [0.; 2],
                apart: BTreeMap::new(),
                left_out: subject.left_out.clone(),
                whole: subject.whole(),
            };
            let exploded = subject.explosion;
            let saved = exploded.and_then(|id| {
                view.open_data_by_id::<AssemblyModule>(source)?
                    .persistent
                    .explosion(id)
            });
            if let Some(explosion) = saved {
                let places = model
                    .occurrences
                    .iter()
                    .map(|p| (p.id, p.placement))
                    .collect();
                looking.apart = explosion.shifts(
                    &places,
                    assembly_module::explosion::Extent::APART,
                    &|part| assembly_module::tool::explode::middle_in(&model, part),
                );
            } else if exploded.is_some() {
                issues.push(Issue::visible(
                    json!({"severity":"error","kind":"missing_explosion","view":item.id}),
                ));
            }
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(page) = page
                .as_mut()
                .filter(|_| exploded.is_none() || saved.is_some())
            {
                page.project(item, &subject, looking.factor);
            }
            for dimension in sheet.dimensions().iter().filter(|d| d.view == item.id) {
                let measured = looking.read(&model, dimension, drawing.length());
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(page) = &mut page {
                    page.dimension(dimension, &measured);
                }
                let trust = match measured.trust {
                    Trust::Sure => continue,
                    Trust::Repaired | Trust::PartTurned => "repaired",
                    Trust::Lost(_) => "lost",
                };
                issues.push(Issue::visible(json!({
                    "severity":"error","kind":"uncertain_dimension",
                    "dimension":dimension.id,"trust":trust
                })));
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(page) = page {
            page.finish();
        }
    }
    issues
}

fn issues(
    cache: &ModelCache,
    view: &Arc<ProjectView>,
    other: &ProjectView,
    data: DataId,
    baseline: bool,
    #[cfg(not(target_arch = "wasm32"))] layout: Option<(&mut LayoutWarnings<'_>, DocumentId)>,
) -> Result<(Vec<Issue>, Failures), PlanError> {
    let mut failures = Failures::default();
    if let Some(drawing) = view.open_data_by_id::<DrawingModule>(data) {
        return Ok((
            drawing_issues(
                cache,
                view,
                drawing.persistent,
                other
                    .open_data_by_id::<DrawingModule>(data)
                    .map(|d| d.persistent),
                #[cfg(not(target_arch = "wasm32"))]
                layout,
            ),
            failures,
        ));
    }
    let built = build(cache, view, data)?;
    let edited = edits_part(view, other, data);
    let mut issues = Vec::new();
    for error in &built.errors {
        issues.push(Issue {
            summary: json!({"severity":"error","step":error.step}),
            evidence: json!(error),
            message: edited.then(|| error.to_string()),
        });
    }
    profiles::collect(cache, view, other, data, baseline, &built, &mut issues)?;
    if edited {
        notes(view, other, data, &built, &mut issues)?;
        let mut names = None;
        for message in issues.iter_mut().filter_map(|issue| issue.message.as_mut()) {
            let names = names.get_or_insert_with(|| crate::part_edit::Names::of(view, data));
            *message = names.says(message);
        }
    } else {
        for issue in &mut issues {
            issue.message = None;
        }
    }
    for copy in crate::part_edit::missing_copies(cache, view, other, data, &built) {
        let evidence = json!([copy.source, copy.step, copy.index]);
        issues.push(match copy.instance {
            Some(id) => Issue::item("pattern_copy", id, evidence),
            None => Issue {
                summary: json!({"severity":"error","kind":"pattern_copy","step":copy.step}),
                evidence,
                message: None,
            },
        });
    }
    for cut in crate::part_edit::missing_cutters(cache, view, other, data, &built) {
        let evidence = json!([cut.source, cut.step, cut.tool]);
        issues.push(match cut.instance {
            Some(id) => Issue::item("combine_cutter", id, evidence),
            None => Issue {
                summary: json!({"severity":"error","kind":"combine_cutter","step":cut.step}),
                evidence,
                message: None,
            },
        });
    }
    if let Some(owner) = view.open_data_by_id::<AssemblyModule>(data) {
        let assembly = assembly_edit::build(cache, view, data)?;
        failures = Failures::collect(cache, view, owner.persistent, &assembly)?;
        failures = failures.without_new_parts(view, other);
        let new = |id| {
            let item = owner.persistent.instance(id);
            item.is_some_and(|item| assembly_edit::is_new_part(view, other, item.source))
        };
        issues.extend(assembly_errors(&assembly, &failures, new));
        for failure in &assembly.failures {
            issues.push(Issue::item("source", failure.instance, json!(failure)));
        }
        for (instance, step) in &assembly.override_failures {
            issues.push(Issue::item("override", *instance, json!(step)));
        }
        for (id, snap) in &assembly.joint_warnings {
            issues.push(Issue::visible(
                json!({"severity":"warning","kind":"joint_snap","id":id,"snap":snap}),
            ));
        }
        for id in &assembly.pattern_warnings {
            issues.push(Issue::visible(
                json!({"severity":"warning","kind":"pattern_axis","id":id}),
            ));
        }
    }
    Ok((issues, failures))
}

/// Whether the edit from `other` to `view`, or back, changes the Part `data` itself, not only what
/// it reads of others. Only then the caller names its steps, so the model may speak about them.
fn edits_part(view: &ProjectView, other: &ProjectView, data: DataId) -> bool {
    let part = view.open_data_by_id::<ModelingModule>(data);
    let old = other.open_data_by_id::<ModelingModule>(data);
    part.zip(old)
        .is_some_and(|(part, old)| part.persistent != old.persistent)
}

/// What the model notes about the steps `other` lacks.
fn notes(
    view: &ProjectView,
    other: &ProjectView,
    data: DataId,
    built: &BuiltModel,
    issues: &mut Vec<Issue>,
) -> Result<(), PlanError> {
    let steps = |view: &ProjectView| {
        let part = view.open_data_by_id::<ModelingModule>(data);
        let steps = part.into_iter().flat_map(|part| part.persistent.steps());
        steps.map(|step| step.id).collect::<BTreeSet<_>>()
    };
    let (new, old) = (steps(view), steps(other));
    for note in &built.notes {
        if !new.contains(&note.step) || old.contains(&note.step) {
            continue;
        }
        if issues.len() >= MAX_DIAGNOSTICS {
            return Err(PlanError::TooLarge);
        }
        let summary = json!({"severity":"note","step":note.step});
        issues.push(Issue::visible(summary).saying(Some(note.message.clone())));
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
enum OverrideFailure {
    Expression(ExpressionError),
    Units,
    TooLarge,
}

// A source edit can invalidate a placement formula even if no modeling step
// reads it. Compare each effective override with its own prior failure, keeping
// parameter names and source identifiers out of the response.
fn invalid_overrides(
    view: &ProjectView,
    data: DataId,
) -> BTreeMap<(Uuid, DataId, Uuid), OverrideFailure> {
    let mut failures = BTreeMap::new();
    let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) else {
        return failures;
    };
    for item in assembly.persistent.instances() {
        if item.overrides.is_empty() {
            continue;
        }
        let Some(source) = view.open_data_by_id::<ModelingModule>(item.source) else {
            continue;
        };
        let part = source.persistent;
        let effective = part.effective_overrides(&item.overrides);
        if effective.is_empty() {
            continue;
        }
        let outer = model_cache::outer_parameters(view, item.source);
        let placed = part.overridden(&effective);
        let reads = placed.parameter_reads(&outer, None);
        for set in placed
            .parameters()
            .iter()
            .filter(|p| effective.contains_key(&p.id))
        {
            let key = (item.id, item.source, set.id);
            if let Err(error) = part.check_override(set.id, &set.expression, &effective, &outer) {
                failures.insert(key, OverrideFailure::Expression(error));
            } else if crate::assembly_edit::override_unit_conflict(&placed, set, &outer) {
                failures.insert(key, OverrideFailure::Units);
            } else if let Some(unit) = reads.unit_in_place(Some(&set.name), set, reads.scope()) {
                match set.expression.evaluate(unit, reads.scope()) {
                    Err(error) => {
                        failures.insert(key, OverrideFailure::Expression(error));
                    }
                    Ok(value) if unit.size_refusal(value).is_some() => {
                        failures.insert(key, OverrideFailure::TooLarge);
                    }
                    Ok(_) => {}
                }
            }
        }
    }
    failures
}

/// Why a dependency comparison could not be completed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DependencyError {
    /// An edit to data without a document cannot be authorized by a document grant.
    #[error("{}", untranslated("The changed data has no owning document."))]
    MissingOwner,
    /// A step of an edited Part fails now, with what the model says about it.
    #[error("{message}")]
    Step {
        data: DataId,
        step: Uuid,
        message: String,
    },
    #[error(transparent)]
    Plan(#[from] PlanError),
}

/// Results of a trial rebuild. Private comparison evidence and what the model
/// says about anything but the steps of an edited Part stay inside the checker.
#[derive(Debug)]
pub struct Report {
    /// Documents that may build differently, including those directly edited.
    pub affected: BTreeSet<DocumentId>,
    /// Current errors and warnings, including problems already present.
    pub diagnostics: Vec<Value>,
    /// Blocking regressions only, named by document, kind and step if applicable.
    pub introduced: Vec<Value>,
}

enum Regression<'a> {
    Assembly,
    Override,
    Issue(&'a Issue),
}

impl Regression<'_> {
    /// The refusal of an edit, naming the document with the problem, which need not be the edited
    /// one, and its step.
    fn rejection(self, (owner, data): (DocumentId, DataId)) -> DependencyError {
        let step = match &self {
            Self::Issue(issue) => issue.summary["step"].as_str().map(str::to_owned),
            Self::Assembly | Self::Override => None,
        };
        if let Self::Issue(Issue {
            summary,
            message: Some(message),
            ..
        }) = self
        {
            let step = summary["step"].as_str().and_then(|id| id.parse().ok());
            return step.map_or_else(
                || PlanError::Design(message.clone()).into(),
                |step| DependencyError::Step {
                    data,
                    step,
                    message: message.clone(),
                },
            );
        }
        let kind = match self {
            Self::Issue(issue) => issue.summary["kind"].as_str(),
            Self::Assembly | Self::Override => None,
        };
        let message = match self {
            Self::Override => untranslated(
                "A placement override became invalid. Check its source parameters, units and circular references.",
            ),
            _ if kind == Some("spline") => untranslated(
                "Two spline fit points now coincide. Check the dimensions that position them.",
            ),
            _ if kind == Some("profile") => untranslated(
                "An Extrude or Revolve lost a selected profile or made no change. Check the sketch and affected body.",
            ),
            _ if kind == Some("sweep") => untranslated(
                "A Sweep no longer builds as requested. Check its path, profile and affected body.",
            ),
            _ if kind == Some("combine_cutter") => untranslated(
                "A cutting body no longer removes material. Check its position and size.",
            ),
            _ if kind == Some("empty_source") => untranslated(
                "A drawing view has no bodies to show. Check its source model.",
            ),
            _ if kind == Some("incomplete_source") => untranslated(
                "A new sheet needs a complete source model. Check its steps and placements.",
            ),
            _ if kind == Some("pattern_copy") => untranslated(
                "A pattern copy made no change. Check the pattern source and positions.",
            ),
            _ => untranslated(
                "A dependent model failed to rebuild. Inspect its inputs.",
            ),
        };
        let place = untranslated("Document:");
        let mut message = format!("{message} {place} {}.", owner.uuid());
        if let Some(step) = step {
            let place = untranslated("Step:");
            message = format!("{message} {place} {step}.");
        }
        PlanError::Design(message).into()
    }

    fn summary(self, owner: DocumentId) -> Value {
        let kind = match self {
            Self::Assembly => "assembly",
            Self::Override => "override",
            Self::Issue(Issue { summary, .. }) => {
                if let Some(step) = summary.get("step") {
                    // A missing pattern copy has its own public kind even on a step.
                    let kind = summary["kind"].as_str().unwrap_or("step");
                    return json!({"document":owner,"kind":kind,"step":step});
                }
                summary["kind"]
                    .as_str()
                    .expect("every non-step error has a kind")
            }
        };
        json!({"document":owner,"kind":kind})
    }
}

fn too_many_diagnostics() -> PlanError {
    let what = untranslated("Problems in the documents this edit changes");
    Limit::over(what, MAX_DIAGNOSTICS as u64).into()
}

fn append(rows: &mut Vec<Value>, row: Value) -> Result<(), PlanError> {
    if rows.len() >= MAX_DIAGNOSTICS {
        return Err(too_many_diagnostics());
    }
    rows.push(row);
    Ok(())
}

enum Check<'a> {
    Strict,
    Trial { introduced: &'a mut Vec<Value> },
}

impl Check<'_> {
    fn regression(
        &mut self,
        (owner, data): (DocumentId, DataId),
        issue: Regression<'_>,
    ) -> Result<(), DependencyError> {
        match self {
            Self::Strict => Err(issue.rejection((owner, data))),
            Self::Trial { introduced } => {
                // Distinct causes can map to the same public diagnosis. Keep
                // comparing each cause, but spend the response budget only once.
                let summary = issue.summary(owner);
                if introduced.contains(&summary) {
                    return Ok(());
                }
                Ok(append(introduced, summary)?)
            }
        }
    }
}

/// Check the changed documents and their readers, stopping at the first new error.
///
/// # Errors
/// Rejects a missing owner, an unavailable build, a new failure, or too many diagnostics.
pub fn dependents(
    cache: &ModelCache,
    before: &Arc<ProjectView>,
    after: &Arc<ProjectView>,
) -> Result<(BTreeSet<DocumentId>, Vec<Value>), DependencyError> {
    compare(cache, before, after, None, Check::Strict)
}

/// Check `reverted`, which takes a change back from `current`, like [`dependents`], but against
/// `start`, the project right before that change. What failed there already may fail again.
///
/// This looks only at the data that builds differently than in `current`. All else builds as it
/// does now, also what is newer than `start` and has nothing there to compare with.
///
/// # Errors
/// Rejects a missing owner, an unavailable build, a new failure, or too many diagnostics.
pub fn reverted(
    cache: &ModelCache,
    start: &Arc<ProjectView>,
    current: &ProjectView,
    reverted: &Arc<ProjectView>,
) -> Result<(), DependencyError> {
    let touched = reverted.outdated_since(current);
    compare(cache, start, reverted, Some(&touched), Check::Strict).map(|_| ())
}

/// Compare a trial view without changing either project. Unlike [`dependents`],
/// this collects new errors so a caller can explain a rejected proposal.
///
/// # Errors
/// Rejects a missing owner, an unavailable build, or too many diagnostics.
pub fn report(
    cache: &ModelCache,
    before: &Arc<ProjectView>,
    after: &Arc<ProjectView>,
) -> Result<Report, DependencyError> {
    let mut introduced = Vec::new();
    let (affected, diagnostics) = compare(
        cache,
        before,
        after,
        None,
        Check::Trial {
            introduced: &mut introduced,
        },
    )?;
    Ok(Report {
        affected,
        diagnostics,
        introduced,
    })
}

/// Whether the bodies of the part `data` have other materials, and nothing else of it changed.
fn only_materials_differ(before: &ProjectView, after: &ProjectView, data: DataId) -> bool {
    let part = |view: &ProjectView| {
        let part = view.open_data_by_id::<ModelingModule>(data)?;
        Some(part.persistent.clone())
    };
    let (Some(mut was), Some(now)) = (part(before), part(after)) else {
        return false;
    };
    if was.body_materials() == now.body_materials() {
        return false;
    }
    for (id, material) in now.body_materials().to_vec() {
        was.apply(ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
            id,
            material,
        }));
    }
    was == now
}

fn view_count(view: &ProjectView, data: DataId) -> usize {
    view.open_data_by_id::<DrawingModule>(data)
        .map_or(0, |drawing| {
            drawing
                .persistent
                .sheets()
                .iter()
                .map(|sheet| sheet.views().len())
                .sum()
        })
}

/// Compares the data that differs between the two views, or only what is `among` the given data.
fn compare(
    cache: &ModelCache,
    before: &Arc<ProjectView>,
    after: &Arc<ProjectView>,
    among: Option<&BTreeSet<DataId>>,
    mut check: Check<'_>,
) -> Result<(BTreeSet<DocumentId>, Vec<Value>), DependencyError> {
    let mut affected = BTreeSet::new();
    let mut diagnostics = Vec::new();
    let mut words = 0;
    #[cfg(not(target_arch = "wasm32"))]
    let mut layout = LayoutWarnings::new(cache, after);
    // A failure in an edited Part explains those of its readers, so it is the one to report.
    let mut outdated: Vec<_> = after.outdated_since(before).into_iter().collect();
    outdated.retain(|data| among.is_none_or(|among| among.contains(data)));
    outdated.sort_by_key(|&data| !edits_part(after, before, data));
    for data in outdated {
        if let Some(library) = BranchLibrary::at(after, data) {
            // A material changes no shape, so who has it builds as before.
            let users = library.users(before, after).into_iter();
            affected.extend(users.filter_map(|user| after.owner_of(user)));
            continue;
        }
        let Some(owner) = after.owner_of(data) else {
            // A deleted material also comes off a part whose document is gone, which shows nowhere.
            if before.owner_of(data).is_none() && only_materials_differ(before, after, data) {
                continue;
            }
            return Err(DependencyError::MissingOwner);
        };
        affected.insert(owner);
        // An intermediate operation can leave a profile open. Check the
        // completed edit, including standalone changes and resize trials.
        if let Err(error) = crate::part_edit::check_sweep_profiles_for(cache, before, after, data) {
            if matches!(check, Check::Strict) || !matches!(error, PlanError::Design(_)) {
                return Err(error.into());
            }
            check.regression(
                (owner, data),
                Regression::Issue(&Issue::visible(json!({"kind":"sweep"}))),
            )?;
        }
        let views = view_count(after, data);
        if views > design_commands::drawing_edit::MAX_VIEWS && views > view_count(before, data) {
            let what = untranslated("Views in one drawing");
            let most = design_commands::drawing_edit::MAX_VIEWS as u64;
            return Err(PlanError::from(Limit::new(what, most, views as u64)).into());
        }
        let (mut baseline, previous) = issues(
            cache,
            before,
            after,
            data,
            true,
            #[cfg(not(target_arch = "wasm32"))]
            None,
        )?;
        let (current, failures) = issues(
            cache,
            after,
            before,
            data,
            false,
            #[cfg(not(target_arch = "wasm32"))]
            Some((&mut layout, owner)),
        )?;
        if failures.check(&previous).is_err() {
            check.regression((owner, data), Regression::Assembly)?;
        }
        let invalid = invalid_overrides(after, data);
        if !invalid.is_empty() {
            let old = invalid_overrides(before, data);
            if invalid
                .iter()
                .any(|(key, error)| old.get(key) != Some(error))
            {
                check.regression((owner, data), Regression::Override)?;
            }
        }
        for issue in current {
            if let Some(index) = baseline.iter().position(|old| old.allows(&issue)) {
                baseline.swap_remove(index);
            } else if issue.summary["severity"] == "error" {
                check.regression((owner, data), Regression::Issue(&issue))?;
            }
            let mut summary = issue.summary;
            let row = summary.as_object_mut().ok_or(PlanError::Failed)?;
            row.insert("document".to_owned(), json!(owner));
            let fits = |message: &String| words + message.len() <= MAX_WORDS;
            if let Some(message) = issue.message.filter(fits) {
                words += message.len();
                row.insert("message".to_owned(), json!(message));
            }
            append(&mut diagnostics, summary)?;
        }
        // A trial also explains invalid formulas that no step reads. A batch
        // keeps its original build diagnostics. Never name a source parameter.
        if matches!(check, Check::Trial { .. }) {
            for (instance, _, _) in invalid.keys() {
                let row =
                    json!({"document":owner,"severity":"error","kind":"override","id":instance});
                // Several formulas or a failed step can flag the same placement.
                if !diagnostics.contains(&row) {
                    append(&mut diagnostics, row)?;
                }
            }
        }
    }
    // Advice on the final layout must never crowd out errors or prevent a repair.
    #[cfg(not(target_arch = "wasm32"))]
    layout.append(&mut diagnostics, MAX_DIAGNOSTICS);
    Ok((affected, diagnostics))
}

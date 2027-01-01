//! Inspect an existing Part and try two independent resizes without editing it.

use crate::{
    commands::{part_edit::Edit, sketch_edit::Target, valid_distance_mm},
    dependencies::{geometry, report, DependencyError},
    health, inspection, part_edit, PlanError,
};
use design_commands::Limit;
use model_cache::ModelCache;
use modeling_module::{
    expression::{is_literal, names_unit, LengthUnit, Values},
    number::Unit,
    persistent_data::{BuiltModel, PersistentData},
    ModelingModule,
};
use project::{Change, ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project, ProjectView};
use serde_json::{json, Value};
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;

const MAX_USERS: usize = 32;

fn length(part: &PersistentData, id: Uuid) -> Result<f64, PlanError> {
    let params = part.parameters();
    let mut matching = params.iter().filter(|p| p.id == id);
    let input = matching.next().ok_or(PlanError::Stale)?;
    let expression = &input.expression;
    if id.is_nil() || matching.next().is_some() {
        return Err(PlanError::Invalid);
    }
    let invalid = || {
        PlanError::Design(texts::untranslated(
        "Choose a nonzero length with a unit, such as 20 mm. Follow formulas back to a literal input.",
    ).to_owned())
    };
    if !is_literal(&expression.text) || !names_unit(&expression.text) {
        return Err(invalid());
    }
    let value = expression
        .evaluate_with(Unit::Millimeter, &Values::new(params))
        .map_err(|_| invalid())?;
    if !valid_distance_mm(value.abs()) {
        return Err(invalid());
    }
    Ok(value)
}

struct Trial<'a> {
    project: &'a Project,
    registry: &'a ModuleRegistry,
    cache: &'a ModelCache,
    view: &'a Arc<ProjectView>,
    data: DataId,
    part: &'a PersistentData,
    model: &'a BuiltModel,
    before: &'a Value,
    parameter: Uuid,
}

impl Trial<'_> {
    fn sample(&self, value: f64, percent: i32) -> Result<Value, PlanError> {
        let value = value * f64::from(100 + percent) / 100.;
        let mut result = json!({"value_mm":value,"percent":percent});
        let status = match self.rebuild(value, &mut result) {
            Ok(status) => status,
            Err(
                PlanError::Invalid
                | PlanError::Input(_)
                | PlanError::Unchanged(_)
                | PlanError::Design(_),
            ) => "invalid_input",
            Err(PlanError::Failed) => "unavailable",
            Err(PlanError::TooLarge) => "too_large",
            Err(PlanError::Limit(limit)) => {
                result["reason"] = json!(limit.to_string());
                "too_large"
            }
            Err(error) => return Err(error),
        };
        result["status"] = json!(status);
        Ok(result)
    }

    fn rebuild(&self, value: f64, result: &mut Value) -> Result<&'static str, PlanError> {
        if !valid_distance_mm(value.abs()) {
            return Ok("invalid_input");
        }
        let edit = Edit::EditParameter {
            parameter: Target::Id(self.parameter),
            expression: format!("{value} {}", LengthUnit::Millimeter.suffix()),
        };
        let (writes, _, _) = part_edit::plan(self.part, self.model, &edit, self.parameter)?;
        let mut changes = ChangeBuilder::from(self.view.as_ref());
        for write in writes {
            changes.push(Change::new_transaction::<ModelingModule>(self.data, write));
        }
        let mut scratch = self.project.fork_going_on(self.project.user());
        scratch
            .apply_changes_in(changes, self.data, self.registry)
            .map_err(|_| PlanError::Failed)?;
        let after = Arc::new(
            scratch
                .create_view(self.registry)
                .map_err(|_| PlanError::Failed)?,
        );
        let next = after
            .open_data_by_id::<ModelingModule>(self.data)
            .ok_or(PlanError::Failed)?;
        self.cache.trying(self.data, || {
            part_edit::check_placed_budget(self.view, self.data, self.part, next.persistent)
        })?;
        let built =
            inspection::build(self.cache, &after, self.data).map_err(|_| PlanError::Failed)?;
        let shape = geometry(&built);
        let mut warnings = Vec::new();
        if self.before["bodies"] != shape["bodies"] {
            warnings.push("body_count_changed");
        }
        if self.before["bounds"] == shape["bounds"]
            && self.before["volume_mm3"] == shape["volume_mm3"]
            && self.before["area_mm2"] == shape["area_mm2"]
            && self.before["centroid_mm"] == shape["centroid_mm"]
        {
            warnings.push("measurements_unchanged");
        }
        result["geometry"] = shape;
        result["warnings"] = json!(warnings);
        let comparison = report(self.cache, self.view, &after).map_err(|error| match error {
            DependencyError::Plan(error) if error.is_too_large() => error,
            _ => PlanError::Failed,
        })?;
        result["affected_documents"] = json!(comparison.affected);
        result["diagnostics"] = json!(comparison.diagnostics);
        result["introduced"] = json!(comparison.introduced);
        Ok(if !built.errors.is_empty() {
            "rebuild_failed"
        } else if !comparison.introduced.is_empty() {
            "dependency_failed"
        } else if !warnings.is_empty()
            || !built.warnings.is_empty()
            || !comparison.diagnostics.is_empty()
        {
            "warning"
        } else {
            "ok"
        })
    }
}

/// Check the current sketch constraints and geometry. If given a parameter,
/// also rebuild at 90% and 110% of its value, each from the original project.
///
/// These two samples cannot establish that every intermediate size will work.
///
/// # Errors
/// Rejects missing or ambiguous inputs, non-Parts, nonliteral lengths and
/// dependency graphs with more than 32 downstream data sections.
pub fn check(
    project: &Project,
    registry: &ModuleRegistry,
    cache: &ModelCache,
    document: Uuid,
    parameter: Option<Uuid>,
) -> Result<Value, PlanError> {
    let view = Arc::new(
        project
            .create_view(registry)
            .map_err(|_| PlanError::Failed)?,
    );
    let data = view
        .open_document(DocumentId::from_uuid(document))
        .ok_or(PlanError::Stale)?
        .primary();
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .ok_or_else(|| crate::input(crate::commands::NO_PART))?
        .persistent;
    let input = parameter
        .map(|id| length(part, id).map(|value| (id, value)))
        .transpose()?;
    if input.is_some() && view.users(data).len() > MAX_USERS {
        let what = untranslated("Data that use the checked document");
        let users = view.users(data).len() as u64;
        return Err(Limit::new(what, MAX_USERS as u64, users).into());
    }
    let model = inspection::build(cache, &view, data)?;
    let before = geometry(&model);
    let sketches = health::sketches(part, &model)?;
    let mut result =
        json!({"document": document, "geometry":before, "sketches":sketches,"trials":[]});
    if let Some((parameter, value)) = input {
        let trial = Trial {
            project,
            registry,
            cache,
            view: &view,
            data,
            part,
            model: &model,
            before: &before,
            parameter,
        };
        result["parameter"] = json!(parameter);
        result["value_mm"] = json!(value);
        result["trials"] = json!([trial.sample(value, -10)?, trial.sample(value, 10)?]);
    }
    Ok(result)
}

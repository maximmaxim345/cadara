//! Quantities of whole parts placed in an assembly, including its nested assemblies.

use crate::{Build, ModelCache, Soon};
use assembly_module::assembly::InstanceTarget;
use assembly_module::build::BuiltAssembly;
use assembly_module::names::source_name;
use assembly_module::AssemblyModule;
use modeling_module::expression::ParameterOverrides;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

texts::area!(words, "parts");

/// Count every visit, even where an assembly or a pattern places the same model many times.
const MAX_PLACEMENTS: usize = 10_000;
const MAX_DEPTH: usize = 64;
const MAX_ROWS: usize = 256;

/// One part as built with a particular set of parameter overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartQuantity {
    pub source: DataId,
    /// Only the overrides that change the part, as used for its build.
    pub overrides: ParameterOverrides,
    pub quantity: usize,
}

impl PartQuantity {
    /// Limit on parameter text read for one variant and on labels retained for the list.
    pub const MAX_LABEL_BYTES: usize = 1_000_000;
    /// Limit on parameters read for one variant and on all displayed settings.
    pub const MAX_SETTINGS: usize = 4_096;
}

/// Why there are no reliable quantities to show.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PartsListError {
    #[error("{}", words::parts_building())]
    Building,
    #[error("{}", words::parts_unavailable())]
    Unavailable,
    #[error("{}", words::parts_incomplete(.0))]
    Incomplete(String),
    #[error("{}", words::parts_missing_files(.0))]
    MissingFiles(String),
    #[error("{}", words::parts_import_warning(.0))]
    ImportWarning(String),
    #[error("{}", words::parts_body(.0))]
    Body(String),
    #[error("{}", words::parts_limit(MAX_PLACEMENTS, MAX_DEPTH, MAX_ROWS))]
    Limit,
    #[error(
        "{}",
        words::parts_labels(PartQuantity::MAX_LABEL_BYTES, PartQuantity::MAX_SETTINGS)
    )]
    ParameterLimit,
}

impl PartsListError {
    /// The name of the part or assembly the message repeats.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Incomplete(name)
            | Self::MissingFiles(name)
            | Self::ImportWarning(name)
            | Self::Body(name) => Some(name),
            Self::Building | Self::Unavailable | Self::Limit | Self::ParameterLimit => None,
        }
    }
}

impl ModelCache {
    /// Counts the accepted placements of each part variant in first placement order. Hidden
    /// parts still count. A multi-body part counts once per placement.
    ///
    /// # Errors
    /// Returns [`PartsListError::Building`] while the committed build runs, never counting a
    /// stand-in. An incomplete or unsupported assembly returns an error instead of partial rows.
    pub fn parts_list(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Result<Vec<PartQuantity>, PartsListError> {
        let built = match self.soon(view, (data, Build::Built), Duration::ZERO) {
            Soon::Built(Ok(shown)) => shown.output::<BuiltAssembly>(),
            Soon::Building => return Err(PartsListError::Building),
            Soon::Built(Err(_)) | Soon::Failed => None,
        }
        .ok_or(PartsListError::Unavailable)?;
        self.count_parts(view, data, &built)
    }

    /// As [`Self::parts_list`], of `built`, the committed build of `data`.
    ///
    /// # Errors
    /// Those of [`Self::parts_list`] but [`PartsListError::Building`].
    pub fn count_parts(
        &self,
        view: &ProjectView,
        data: DataId,
        built: &BuiltAssembly,
    ) -> Result<Vec<PartQuantity>, PartsListError> {
        // A shared subtree can expand exponentially. Bound it before allocating any rows or
        // indices, without making the paths and placements of BuiltModel::leaves.
        check_size(&built.model, MAX_PLACEMENTS, MAX_DEPTH)?;
        let mut count = Count {
            cache: self,
            view,
            rows_by_instance: HashMap::new(),
            indices: HashMap::new(),
            rows: Vec::new(),
        };
        count.assembly(data, built)?;
        Ok(count.rows)
    }

    /// Rigid assemblies keep their diagnostics in the cache, not on the occurrence. Only the
    /// entry that made this very source can answer, including when browsing an older revision.
    fn assembly_of(&self, data: DataId, model: &Arc<BuiltModel>) -> Option<Arc<BuiltAssembly>> {
        self.lock()
            .get(&(data, Build::Built))?
            .iter()
            .find_map(|entry| {
                let shown = entry.value.as_ref().ok()?;
                Arc::ptr_eq(shown.model(), model).then(|| shown.output())?
            })
    }
}

fn check_size(model: &BuiltModel, room: usize, depth: usize) -> Result<usize, PartsListError> {
    let mut left = room
        .checked_sub(model.occurrences.len())
        .ok_or(PartsListError::Limit)?;
    for placed in &model.occurrences {
        if !placed.source.occurrences.is_empty() {
            let depth = depth.checked_sub(1).ok_or(PartsListError::Limit)?;
            left = check_size(&placed.source, left, depth)?;
        }
    }
    Ok(left)
}

struct Count<'a> {
    cache: &'a ModelCache,
    view: &'a ProjectView,
    // Instance ids are local to the containing assembly. All visits to an original, including
    // its copies in repeated subassemblies, share one row in this project view.
    rows_by_instance: HashMap<(DataId, uuid::Uuid), usize>,
    indices: HashMap<(DataId, ParameterOverrides), usize>,
    rows: Vec<PartQuantity>,
}

impl Count<'_> {
    fn assembly(&mut self, data: DataId, built: &BuiltAssembly) -> Result<(), PartsListError> {
        let assembly = self
            .view
            .open_data_by_id::<AssemblyModule>(data)
            .ok_or(PartsListError::Unavailable)?
            .persistent;
        if assembly
            .files()
            .iter()
            .any(|file| !file.missing_files.is_empty())
        {
            return Err(PartsListError::MissingFiles(source_name(self.view, data)));
        }
        if !built.instance_errors.is_empty()
            || !built.failures.is_empty()
            || !built.pattern_errors.is_empty()
            || !built.input_errors.is_empty()
            || !built.joint_errors.is_empty()
            || !built.link_errors.is_empty()
            || !built.override_failures.is_empty()
            || !built.position_failures.is_empty()
            || assembly.instances().len() + built.copies.len() != built.model.occurrences.len()
        {
            return Err(PartsListError::Incomplete(source_name(self.view, data)));
        }
        let originals: HashMap<_, _> = assembly.instances().iter().map(|i| (i.id, i)).collect();
        // A pattern can still build copies of its other inputs when one input is gone.
        let mut earlier = HashSet::new();
        for pattern in assembly.patterns() {
            if pattern.parts.is_empty()
                || pattern
                    .parts
                    .iter()
                    .any(|id| !originals.contains_key(id) && !earlier.contains(id))
            {
                return Err(PartsListError::Incomplete(source_name(self.view, data)));
            }
            earlier.insert(pattern.id);
        }
        for placed in &built.model.occurrences {
            let id = placed.copy.map_or(placed.id, |copy| copy.instance);
            let instance = originals
                .get(&id)
                .filter(|i| i.source == placed.data)
                .ok_or(PartsListError::Unavailable)?;
            if !matches!(instance.target, InstanceTarget::Whole) {
                return Err(PartsListError::Body(source_name(self.view, placed.data)));
            }
            if let Some(&row) = self.rows_by_instance.get(&(data, id)) {
                self.rows[row].quantity += 1;
            } else if let Some(part) = self.view.open_data_by_id::<ModelingModule>(placed.data) {
                if !instance.overrides.is_empty() {
                    check_scope(self.view, placed.data, part.persistent, &instance.overrides)?;
                }
                let overrides = part.persistent.effective_overrides(&instance.overrides);
                let row = self.add(placed.data, part.persistent, &placed.source, overrides)?;
                self.rows_by_instance.insert((data, id), row);
            } else {
                let inner = built
                    .inside(id)
                    .cloned()
                    .or_else(|| self.cache.assembly_of(placed.data, &placed.source))
                    .filter(|built| Arc::ptr_eq(&built.model, &placed.source))
                    .ok_or(PartsListError::Unavailable)?;
                self.assembly(placed.data, &inner)?;
            }
        }
        Ok(())
    }

    fn add(
        &mut self,
        source: DataId,
        part: &PersistentData,
        built: &BuiltModel,
        overrides: ParameterOverrides,
    ) -> Result<usize, PartsListError> {
        let key = (source, overrides);
        if let Some(&index) = self.indices.get(&key) {
            self.rows[index].quantity += 1;
            Ok(index)
        } else {
            if self.rows.len() == MAX_ROWS {
                return Err(PartsListError::Limit);
            }
            // Whole-file imports can leave parts out with only a warning. A warning carries
            // the step it came from but no machine-readable reason, including on the web.
            if built.warnings.iter().any(|warning| {
                part.steps().iter().any(|step| {
                    step.id == warning.step
                        && matches!(&step.operation, ModelingOperation::Import(file) if file.part.is_none())
                })
            }) {
                return Err(PartsListError::ImportWarning(source_name(self.view, source)));
            }
            // An unused parameter can fail to evaluate without failing a modeling step.
            if !key.1.is_empty() {
                let outer = crate::outer_parameters(self.view, source);
                for (&id, expression) in &key.1 {
                    part.check_override(id, expression, &key.1, &outer)
                        .map_err(|_| PartsListError::Incomplete(source_name(self.view, source)))?;
                }
            }
            self.rows.push(PartQuantity {
                source,
                overrides: key.1.clone(),
                quantity: 1,
            });
            let index = self.rows.len() - 1;
            self.indices.insert(key, index);
            Ok(index)
        }
    }
}

/// Check borrowed inputs before `effective_overrides`, validation or formatting copies them.
/// A large default still matters when the instance replaces it with a short expression.
fn check_scope(
    view: &ProjectView,
    source: DataId,
    part: &PersistentData,
    overrides: &ParameterOverrides,
) -> Result<(), PartsListError> {
    let host = assembly_module::host_of(view, source).map(|(_, owner)| owner);
    let mut bytes = PartQuantity::MAX_LABEL_BYTES;
    let mut count = PartQuantity::MAX_SETTINGS;
    if overrides.len() > count {
        return Err(PartsListError::ParameterLimit);
    }
    for parameter in part
        .parameters()
        .iter()
        .chain(host.into_iter().flat_map(|h| h.parameters().iter()))
    {
        count = count.checked_sub(1).ok_or(PartsListError::ParameterLimit)?;
        bytes = bytes
            .checked_sub(parameter.name.len() + parameter.expression.text.len())
            .ok_or(PartsListError::ParameterLimit)?;
    }
    for expression in overrides.values() {
        bytes = bytes
            .checked_sub(expression.text.len())
            .ok_or(PartsListError::ParameterLimit)?;
    }
    Ok(())
}

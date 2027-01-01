//! Saving and loading a [`Project`] in the saved [format](mod@crate::format).

use crate::deep::{self, TooDeep};
use crate::format::{self, DecodeError};
use crate::given::Given;
use crate::migration;
use crate::module_data::{ModuleId, ModuleVersions, VersionError, MODULE_REGISTRY};
use crate::oplog::{Change, LogEntry, LogPayload};
use crate::replay::names_ahead;
use crate::{LoadReport, LogKey, ModuleRegistry, Project};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Serialize)]
struct BodyRef<'a> {
    modules: ModuleVersions,
    uuid: uuid::Uuid,
    log: &'a [LogEntry],
}

#[derive(Deserialize)]
struct Header {
    modules: ModuleVersions,
}

#[derive(Deserialize)]
struct Body {
    uuid: uuid::Uuid,
    log: Vec<LogEntry>,
}

/// Error of [`Project::to_bytes`].
#[derive(thiserror::Error, Debug)]
pub enum ToBytesError {
    #[error("The project uses a module that is not registered.")]
    UnknownModule(ModuleId),
    #[error("The project could not be serialized: {0}.")]
    Json(#[from] serde_json::Error),
}

/// Error of [`Project::from_bytes`].
#[derive(thiserror::Error, Debug)]
pub enum FromBytesError {
    #[error(transparent)]
    Decode(#[from] DecodeError),
    #[error(transparent)]
    Version(#[from] VersionError),
    #[error("The file is not a valid Hinagata project: {0}.")]
    Json(#[source] serde_json::Error),
    /// Its data nests deeper than any project this app saves.
    #[error("This project can't be opened, since its data is nested too deeply.")]
    TooDeep,
    /// The entry at this key names one with no lower key, which no build writes and no replay
    /// can follow.
    #[error("The project file is damaged: an entry of its history names a later one.")]
    NamesAhead(LogKey),
}

impl From<serde_json::Error> for FromBytesError {
    fn from(error: serde_json::Error) -> Self {
        if nests_too_deep(&error) {
            Self::TooDeep
        } else {
            Self::Json(error)
        }
    }
}

impl From<TooDeep> for FromBytesError {
    fn from(_: TooDeep) -> Self {
        Self::TooDeep
    }
}

/// Whether the reader stopped at data nested deeper than its limit, which only its message says.
pub fn nests_too_deep(error: &serde_json::Error) -> bool {
    error.is_syntax() && error.to_string().starts_with("recursion limit exceeded")
}

impl Project {
    /// The project's log in the saved format, without session, shared or attachment data.
    ///
    /// # Errors
    /// Returns [`ToBytesError`] when the log uses an unregistered module or fails to serialize.
    pub fn to_bytes(&self, reg: &ModuleRegistry) -> Result<Vec<u8>, ToBytesError> {
        let mut modules = ModuleVersions::new();
        for module in self.log.iter().flat_map(entry_modules) {
            let version = reg
                .version(module)
                .ok_or(ToBytesError::UnknownModule(module))?;
            modules.insert(module, version);
        }
        let json = deep::to_vec(&BodyRef {
            modules,
            uuid: self.uuid,
            log: &self.log,
        })?;
        Ok(format::encode(&json))
    }

    /// Loads a project saved by [`Project::to_bytes`], for the local user, on Main and without a
    /// session. What breaks another rule of the stored form than that an entry names only lower
    /// keys is in [`Project::load_reports`], and the project still loads.
    ///
    /// # Errors
    /// Returns [`FromBytesError`] for files of a newer format or module version, unknown modules
    /// and damaged files.
    pub fn from_bytes(bytes: &[u8], reg: &ModuleRegistry) -> Result<Self, FromBytesError> {
        Self::load(bytes, reg).map(|loaded| loaded.project)
    }

    /// Loads a project like [`Project::from_bytes`], telling whether it was upgraded from an
    /// older format or module version, which builds before that version step can no longer
    /// read once it is saved again.
    ///
    /// # Errors
    /// Returns [`FromBytesError`] for files of a newer format or module version, unknown modules
    /// and damaged files.
    pub fn load(bytes: &[u8], reg: &ModuleRegistry) -> Result<Loaded, FromBytesError> {
        let (body, upgraded): (Body, bool) = read_body(bytes, reg)?;
        if let Some(entry) = body.log.iter().find(|entry| names_ahead(entry)) {
            return Err(FromBytesError::NamesAhead(entry.key()));
        }
        let (log, repeated) = without_repeats(body.log);
        let mut project = Self {
            log,
            uuid: body.uuid,
            given: Given::unread(),
            ..Self::default()
        };
        project.rebuild_heads();
        project.rebuild_clock();
        project.load_reports =
            crate::receive::load_reports(&project.log, project.unrecorded_root(), reg);
        project
            .load_reports
            .extend(repeated.into_iter().map(LoadReport::Repeated));
        for report in &project.load_reports {
            log::warn!(
                "The project {} breaks a rule of its stored form: {report:?}",
                project.uuid
            );
        }
        Ok(Loaded { project, upgraded })
    }
}

/// `log` with only the last entry of each key, and the keys of those left out.
fn without_repeats(mut log: Vec<LogEntry>) -> (Vec<LogEntry>, Vec<LogKey>) {
    let (mut keys, mut repeated) = (HashSet::new(), Vec::new());
    log.reverse();
    log.retain(|entry| {
        let first = keys.insert(entry.key());
        if !first {
            repeated.push(entry.key());
        }
        first
    });
    log.reverse();
    (log, repeated)
}

/// A project read by [`Project::load`].
#[derive(Debug)]
pub struct Loaded {
    pub project: Project,
    /// The file was saved at an older format or module version and upgraded while loading.
    pub upgraded: bool,
}

/// The body of `bytes`, whose `log` holds module data, and whether it was upgraded from an older
/// format or module version.
pub fn read_body<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    reg: &ModuleRegistry,
) -> Result<(T, bool), FromBytesError> {
    let (version, json) = format::decode_with_version(bytes)?;
    let json = deep::fold(&json)?;
    let current = version == format::FORMAT_VERSION && {
        let modules = saved_modules(&json)?;
        reg.check_versions(&modules)?;
        reg.is_current(&modules)
    };
    if current {
        return Ok((with_registry(reg, || serde_json::from_slice(&json))?, false));
    }
    let mut body = serde_json::from_slice(&json)?;
    migration::upgrade_format(version, &mut body);
    let header = Header::deserialize(&body)?;
    reg.check_versions(&header.modules)?;
    migration::upgrade_args(&mut body, &header.modules, reg);
    Ok((with_registry(reg, || serde_json::from_value(body))?, true))
}

/// The module versions of a saved body, read without its log when they come first, where every
/// build of format version 2 writes them.
fn saved_modules(json: &[u8]) -> Result<ModuleVersions, serde_json::Error> {
    let first = json.strip_prefix(b"{\"modules\":").and_then(|rest| {
        serde_json::Deserializer::from_slice(rest)
            .into_iter()
            .next()?
            .ok()
    });
    match first {
        Some(modules) => Ok(modules),
        None => Ok(serde_json::from_slice::<Header>(json)?.modules),
    }
}

/// Runs `f` with `reg` reachable by the deserializers of type-erased module data.
pub fn with_registry<T>(reg: &ModuleRegistry, f: impl FnOnce() -> T) -> T {
    MODULE_REGISTRY.with(|r| *r.borrow_mut() = Some(reg));
    let out = f();
    // Clear the pointer so it never outlives `reg`.
    MODULE_REGISTRY.with(|r| *r.borrow_mut() = None);
    out
}

/// The modules replaying and saving `entry` needs registered.
pub fn entry_modules(entry: &LogEntry) -> impl Iterator<Item = ModuleId> + '_ {
    payload_modules(&entry.payload)
}

/// The modules whose data `payload` creates or changes.
pub fn payload_modules(payload: &LogPayload) -> impl Iterator<Item = ModuleId> + '_ {
    let changes = match payload {
        LogPayload::Changes(changes) | LogPayload::UserState(changes) => changes.as_slice(),
        _ => &[],
    };
    changes.iter().filter_map(Change::module)
}

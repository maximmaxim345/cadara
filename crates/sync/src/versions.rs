//! The versions two peers agree on before the first entry.

use project::{ModuleRegistry, ModuleVersions};
use serde::{Deserialize, Serialize};

/// Version of the messages of this crate, and of what every entry in them may hold where the
/// project file did not change with it.
///
/// Version 2 brought names of faces nested up to [`project::deep::MAX_NESTED`] levels, which builds
/// before it end the connection over.
pub const PROTOCOL_VERSION: u32 = 2;

/// Version of what the unsaved channel carries.
pub const UNSAVED_VERSION: u32 = 1;

/// What a build reads and writes, sent as the first message of a connection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    pub protocol: u32,
    /// The format version of a project file, whose entries the peers send.
    pub format: u16,
    /// Every module the build can write.
    pub modules: ModuleVersions,
    pub unsaved: u32,
}

/// Two builds that can't share a project, since the older one can't read what the newer writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum VersionMismatch {
    #[error("Update Hinagata to join this session.")]
    OursIsOlder,
    #[error("The other Hinagata is older than this one and needs an update first.")]
    TheirsIsOlder,
    /// Each side has something newer than the other, as two builds between releases can.
    #[error("The two versions of Hinagata differ. Update both to share a project.")]
    BothDiffer,
}

impl Versions {
    /// The versions of this build with the modules of `reg`.
    #[must_use]
    pub fn of(reg: &ModuleRegistry) -> Self {
        Self {
            protocol: PROTOCOL_VERSION,
            format: project::format::FORMAT_VERSION,
            modules: reg.versions(),
            unsaved: UNSAVED_VERSION,
        }
    }

    /// Checks that a peer of the versions `theirs` can share a project with one of these. A
    /// module only one side has counts as newer there.
    ///
    /// # Errors
    /// Returns [`VersionMismatch`] unless every version is equal.
    pub fn agree(&self, theirs: &Self) -> Result<(), VersionMismatch> {
        let older = |a: &Self, b: &Self| {
            a.protocol < b.protocol
                || a.format < b.format
                || a.unsaved < b.unsaved
                || b.modules
                    .iter()
                    .any(|(module, version)| a.modules.get(module) < Some(version))
        };
        match (older(self, theirs), older(theirs, self)) {
            (false, false) => Ok(()),
            (true, false) => Err(VersionMismatch::OursIsOlder),
            (false, true) => Err(VersionMismatch::TheirsIsOlder),
            (true, true) => Err(VersionMismatch::BothDiffer),
        }
    }
}

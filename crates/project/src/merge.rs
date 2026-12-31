use crate::module_data::ModuleId;
use crate::{ModuleRegistry, Project, ProjectSource};

#[derive(thiserror::Error, Debug)]
pub enum MergeError {
    #[error("Cannot merge: replicas belong to different projects.")]
    DifferentProject,
    #[error("The module {0} is used in the remote log, but not registered in the registry")]
    UnknownModule(ModuleId),
}

impl Project {
    /// Merge another replica's log into this one. The two `Project`s must
    /// have the same `uuid`. Idempotent: merging an already-merged log is a
    /// no-op. The next change starts a new session, since the merge may raise
    /// the clock past the current session's last entry. Entries [`Project::receive`] refuses or
    /// holds aside stay out of the log.
    ///
    /// # Errors
    /// Returns `MergeError::DifferentProject` if the replicas have different uuids.
    /// Returns `MergeError::UnknownModule` if the remote log references a module
    /// not present in `reg`.
    pub fn merge_remote(&mut self, other: &Self, reg: &ModuleRegistry) -> Result<(), MergeError> {
        if !self.is_same_source_as(other) {
            return Err(MergeError::DifferentProject);
        }

        // Validate that the registry knows every module referenced in the
        // remote log.
        let mut modules = other.log.iter().flat_map(crate::saved::entry_modules);
        if let Some(unknown) = modules.find(|module| !reg.0.contains_key(module)) {
            return Err(MergeError::UnknownModule(unknown));
        }

        let missing = other.missing_in(self);
        self.receive_log(&missing, &other.log, reg);

        self.given.join(&other.given);
        for (id, attachment) in other.attachments() {
            if !self.attachments.contains_key(&id) {
                std::sync::Arc::make_mut(&mut self.attachments).insert(id, attachment.clone());
            }
        }

        self.reset_session();
        Ok(())
    }
}

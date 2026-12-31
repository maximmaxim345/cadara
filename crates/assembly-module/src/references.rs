//! What an assembly reads from its project, and which data it may place.

use crate::build::SourceError;
use crate::AssemblyModule;
use modeling_module::ModelingModule;
use project::{DataId, DocumentId, ModuleId, ProjectView, TrackedProjectView};
use std::collections::HashMap;

impl project::DataReferences for AssemblyModule {
    fn references(data: &Self::PersistentData) -> Vec<DataId> {
        let mut sources: Vec<DataId> = Vec::new();
        for instance in data.instances() {
            if !sources.contains(&instance.source) {
                sources.push(instance.source);
            }
        }
        sources
    }
}

impl project::RemapReferences for AssemblyModule {
    fn remap(data: &mut Self::PersistentData, map: &HashMap<DataId, DataId>) {
        data.remap(map);
    }
}

impl project::WritesState for AssemblyModule {
    /// Drops the files no placement is from any more, and the inline parts its document doesn't
    /// hold, which only a damaged project lists.
    fn settle(data: &mut Self::PersistentData, own: &[DataId]) -> Result<(), String> {
        data.settle(own);
        Ok(())
    }

    fn files(data: &Self::PersistentData) -> Vec<project::AttachmentId> {
        data.files().iter().map(|file| file.attachment).collect()
    }

    fn writes(data: &Self::PersistentData) -> Vec<crate::assembly::AssemblyTransaction> {
        data.writes()
    }
}

/// The reads [`insertable`] makes, from a plain or a tracked view.
pub trait ProjectQueries {
    fn module_of(&self, data: DataId) -> Option<ModuleId>;
    fn owner_of(&self, data: DataId) -> Option<DocumentId>;
    fn primary_of(&self, document: DocumentId) -> Option<DataId>;
    /// Whether `to` is `from` or read by it, directly or through others.
    fn reaches(&self, from: DataId, to: DataId) -> bool;
}

impl ProjectQueries for ProjectView {
    fn module_of(&self, data: DataId) -> Option<ModuleId> {
        self.module_of(data)
    }

    fn owner_of(&self, data: DataId) -> Option<DocumentId> {
        self.owner_of(data)
    }

    fn primary_of(&self, document: DocumentId) -> Option<DataId> {
        Some(self.open_document(document)?.primary())
    }

    fn reaches(&self, from: DataId, to: DataId) -> bool {
        self.reaches(from, to)
    }
}

impl ProjectQueries for TrackedProjectView {
    fn module_of(&self, data: DataId) -> Option<ModuleId> {
        self.module_of(data)
    }

    fn owner_of(&self, data: DataId) -> Option<DocumentId> {
        self.owner_of(data)
    }

    fn primary_of(&self, document: DocumentId) -> Option<DataId> {
        Some(self.open_document(document)?.primary())
    }

    fn reaches(&self, from: DataId, to: DataId) -> bool {
        self.reaches(from, to)
    }
}

/// Whether the assembly `host` may place `source`: the primary data of a
/// Part or Assembly document, or a part of the host's own document, that
/// does not use the host.
///
/// # Errors
/// Returns [`SourceError::Missing`], [`SourceError::NotInsertable`] or [`SourceError::Loop`].
pub fn insertable(
    view: &impl ProjectQueries,
    host: DataId,
    source: DataId,
) -> Result<(), SourceError> {
    let module = view.module_of(source).ok_or(SourceError::Missing)?;
    let (part, assembly) = (
        ModuleId::from_module::<ModelingModule>(),
        ModuleId::from_module::<AssemblyModule>(),
    );
    let owner = view.owner_of(source);
    let placeable = if owner.and_then(|d| view.primary_of(d)) == Some(source) {
        module == part || module == assembly
    } else {
        module == part && owner.is_some() && owner == view.owner_of(host)
    };
    if !placeable {
        return Err(SourceError::NotInsertable);
    }
    if view.reaches(source, host) {
        return Err(SourceError::Loop);
    }
    Ok(())
}

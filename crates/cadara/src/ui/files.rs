//! Project persistence: JSON serialization to `.cadara` files.

use serde::de::DeserializeSeed;

/// Error loading a project file.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("The file could not be read.")]
    Io(#[from] std::io::Error),
    #[error("The file is not a valid CADara project.")]
    Format(#[from] serde_json::Error),
}

/// Serializes a project to JSON bytes.
///
/// # Errors
/// Returns a [`serde_json::Error`] when serialization fails.
pub fn serialize_project(project: &project::Project) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(project)
}

/// Deserializes a project from JSON bytes using the module registry.
///
/// # Errors
/// Returns [`LoadError`] on unreadable or malformed input.
pub fn deserialize_project(
    bytes: &[u8],
    registry: &project::ModuleRegistry,
) -> Result<project::Project, LoadError> {
    let seed = project::ProjectDeserializer { registry };
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    Ok(seed.deserialize(&mut deserializer)?)
}

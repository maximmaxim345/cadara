//! Insert steps: another document of the project placed as a component.
//!
//! An insert adds the source document's built model, moved by its
//! placement, next to the own body. Later features act on the own body
//! only. Inserted topology is tagged [`NameTag::Inserted`] with the source
//! subshape's name as parent.
//!
//! [`NameTag::Inserted`]: crate::topo::name::NameTag::Inserted

use crate::persistent_data::BuiltModel;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Where an inserted document sits: rotations about the X, Y and Z axes
/// through the origin, then a translation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub translation: [f64; 3],
    pub rotation_deg: [f64; 3],
}

impl Eq for Placement {}

impl Hash for Placement {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for c in self.translation.iter().chain(&self.rotation_deg) {
            c.to_bits().hash(state);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Insert {
    pub source: project::DocumentId,
    pub placement: Placement,
    /// Joints never move a grounded insert.
    pub grounded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InsertChange {
    SetSource(project::DocumentId),
    SetPlacement(Placement),
    SetGrounded(bool),
}

impl crate::operation::Operation for Insert {
    type Change = InsertChange;

    fn apply_change(&mut self, change: InsertChange) {
        match change {
            InsertChange::SetSource(source) => self.source = source,
            InsertChange::SetPlacement(placement) => self.placement = placement,
            InsertChange::SetGrounded(grounded) => self.grounded = grounded,
        }
    }
}

/// Why an insert's source could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InsertError {
    #[error("The inserted document no longer exists.")]
    Missing,
    #[error("The inserted document inserts this document, directly or through others.")]
    Cycle,
    #[error("The inserted document has no design.")]
    Empty,
}

/// Builds the documents insert steps bring in.
pub trait InsertSource {
    /// The model of `document` built to its end.
    ///
    /// # Errors
    /// Returns [`InsertError`] when `document` can't be built for an insert.
    fn built(&self, document: project::DocumentId) -> Result<Arc<BuiltModel>, InsertError>;
}

/// An [`InsertSource`] without documents, for building a model alone.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoInserts;

impl InsertSource for NoInserts {
    fn built(&self, _document: project::DocumentId) -> Result<Arc<BuiltModel>, InsertError> {
        Err(InsertError::Missing)
    }
}

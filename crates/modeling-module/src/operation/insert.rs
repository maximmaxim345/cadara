//! Insert steps: another document of the project placed as a component.
//!
//! An insert adds the source document's built model, moved by its
//! placement, next to the own body. Later features act on the own body
//! only. Inserted topology is tagged [`NameTag::Inserted`] with the source
//! subshape's name as parent.
//!
//! [`NameTag::Inserted`]: crate::topo::name::NameTag::Inserted

use crate::body::BodyId;
use crate::persistent_data::BuiltModel;
use crate::topo::registry::NameRegistry;
use occara::shape::Shape;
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
    pub target: InsertTarget,
}

/// What of the source document an insert brings in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InsertTarget {
    /// The whole document, its inserts included.
    #[default]
    Whole,
    /// One body of the document's own.
    Body(BodyId),
}

impl InsertTarget {
    /// The part of `built` this target brings in.
    ///
    /// # Errors
    /// Returns [`InsertError::MissingBody`] when the body is gone from `built`.
    pub fn select(&self, built: Arc<BuiltModel>) -> Result<Arc<BuiltModel>, InsertError> {
        let Self::Body(id) = self else {
            return Ok(built);
        };
        let body = built
            .bodies
            .iter()
            .find(|b| b.id == *id)
            .ok_or(InsertError::MissingBody)?
            .clone();
        let mut names = NameRegistry::default();
        let subshapes = body
            .shape
            .faces()
            .map(|face| Shape::from_face(&face))
            .chain(body.shape.edges().map(|edge| Shape::from_edge(&edge)))
            .chain(body.shape.vertices().map(|v| Shape::from_vertex(&v)));
        for sub in subshapes {
            if let Some(name) = built.names.name_of(&sub) {
                names.insert(name.clone(), sub);
            }
        }
        Ok(Arc::new(BuiltModel {
            shape: body.shape.clone(),
            occurrences: Vec::new(),
            names,
            bodies: vec![body],
            ..(*built).clone()
        }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InsertChange {
    SetSource(project::DocumentId),
    SetPlacement(Placement),
    SetGrounded(bool),
    SetTarget(InsertTarget),
}

impl crate::operation::Operation for Insert {
    type Change = InsertChange;

    fn apply_change(&mut self, change: InsertChange) {
        match change {
            InsertChange::SetSource(source) => self.source = source,
            InsertChange::SetPlacement(placement) => self.placement = placement,
            InsertChange::SetGrounded(grounded) => self.grounded = grounded,
            InsertChange::SetTarget(target) => self.target = target,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<InsertChange> {
        let mut changes = vec![];
        if self.source != target.source {
            changes.push(InsertChange::SetSource(target.source));
        }
        if self.placement != target.placement {
            changes.push(InsertChange::SetPlacement(target.placement));
        }
        if self.grounded != target.grounded {
            changes.push(InsertChange::SetGrounded(target.grounded));
        }
        if self.target != target.target {
            changes.push(InsertChange::SetTarget(target.target.clone()));
        }
        changes
    }
}

impl InsertChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetSource(_) => "Set inserted document",
            Self::SetPlacement(_) => "Move insert",
            Self::SetGrounded(_) => "Set grounded",
            Self::SetTarget(_) => "Set inserted body",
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
    #[error("The inserted body no longer exists in its document.")]
    MissingBody,
    #[error("Placing the inserted document failed in the kernel.")]
    Placement,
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

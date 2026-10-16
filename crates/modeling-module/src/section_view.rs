//! Section views: planes a user cuts the view of a model with, kept per user and never in the model.

use crate::operation::sketch::Plane;
use crate::topo::name::TopoName;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// A plane hiding the model on one side in the view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SectionView {
    pub id: Uuid,
    pub name: String,
    pub plane: SectionPlane,
    /// In millimeters, along the plane normal or into the body for a face.
    pub offset: f64,
    /// The camera position when the plane was set, whose side is hidden.
    pub eye: [f32; 3],
    /// Hides the side away from `eye` instead.
    pub flip: bool,
    /// The section's eye is open, so it cuts the view.
    pub shown: bool,
}

/// What a section cuts along.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SectionPlane {
    World(Plane),
    Datum(Uuid),
    /// A planar face of the model, found by its name in every build.
    Face(TopoName),
}

impl Hash for SectionView {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.name.hash(state);
        self.plane.hash(state);
        self.offset.to_bits().hash(state);
        for value in self.eye {
            value.to_bits().hash(state);
        }
        self.flip.hash(state);
        self.shown.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Hash, Serialize, Deserialize)]
pub enum SectionChange {
    /// Replaces the section with its id, or adds it after the others.
    Set(SectionView),
    Remove(Uuid),
}

impl SectionChange {
    pub fn apply(self, sections: &mut Vec<SectionView>) {
        match self {
            Self::Set(section) => match sections.iter_mut().find(|s| s.id == section.id) {
                Some(stored) => *stored = section,
                None => sections.push(section),
            },
            Self::Remove(id) => sections.retain(|s| s.id != id),
        }
    }

    #[must_use]
    pub const fn history_name(&self) -> &'static str {
        match self {
            Self::Set(_) => "Save section",
            Self::Remove(_) => "Remove section",
        }
    }
}

/// The name of a new section after `sections`: "Section N", one past the highest number in use.
#[must_use]
pub fn next_section_name(sections: &[SectionView]) -> String {
    let highest = sections
        .iter()
        .filter_map(|s| s.name.strip_prefix("Section ")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("Section {}", highest + 1)
}

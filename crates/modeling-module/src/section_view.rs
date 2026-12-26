//! Section views: planes a user cuts the view of a model with, kept per user and never in the model.

use crate::built_model::BuiltModel;
use crate::number::words;
use crate::operation::sketch::{Plane, ResolvedFrame};
use crate::topo::name::TopoName;
use nalgebra::{Point3, Vector3};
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

impl SectionPlane {
    /// The offset that puts the plane through the center of the box around `model`,
    /// `None` when the model is empty or lacks the datum or face.
    #[must_use]
    pub fn center_offset(&self, model: &BuiltModel) -> Option<f64> {
        let (min, max) = model.bounds()?;
        let center = (Point3::from(min) + Vector3::from(max)) / 2.0;
        let (origin, direction) = match self {
            Self::World(plane) => {
                let frame = ResolvedFrame::world(*plane);
                (frame.origin, frame.normal)
            }
            Self::Datum(id) => model
                .datum_frames
                .iter()
                .find(|(datum, _)| datum == id)
                .map(|(_, frame)| (frame.origin, frame.normal))?,
            Self::Face(name) => {
                let face = model
                    .names
                    .beside(name)
                    .resolve_or_twins(name)
                    .first()?
                    .shape
                    .as_face()?;
                let location = face.surface().as_plane()?.location();
                let origin = Point3::new(location.x(), location.y(), location.z());
                (origin, -crate::snap::FaceNormal::Outward.of(&face)?)
            }
        };
        Some(direction.dot(&(center - origin)))
    }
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
    pub fn history_name(&self) -> &'static str {
        match self {
            Self::Set(_) => words::fields_change_save_section(),
            Self::Remove(_) => words::fields_change_remove_section(),
        }
    }
}

/// What the saved name of a section starts with.
const SECTION: &str = texts::untranslated("Section ");

/// The name of a new section after `sections`: "Section N", one past the highest number in use.
#[must_use]
pub fn next_section_name(sections: &[SectionView]) -> String {
    let highest = sections
        .iter()
        .filter_map(|s| s.name.strip_prefix(SECTION)?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("{SECTION}{}", highest + 1)
}

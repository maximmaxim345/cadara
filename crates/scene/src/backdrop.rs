//! The surface of a host drawn around the scene's own model.

use std::sync::Arc;

use glam::DAffine3;

use crate::Geometry;

/// The surface of the assembly around a part edited in place.
///
/// It draws around the scene's own geometry, which shows also where the backdrop lies in front, and
/// is clipped by the same planes, never picked and never in the scene's materials.
#[derive(Debug, Clone)]
pub struct Backdrop {
    pub geometry: Arc<Geometry>,
    /// From the backdrop's world to the scene's, as the scene's own model sits in it.
    pub transform: DAffine3,
}

impl PartialEq for Backdrop {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.geometry, &other.geometry) && self.transform == other.transform
    }
}

//! Where and how a workspace's viewport plugins draw when another workspace hosts them.

use nalgebra::Isometry3;

/// Placement and look of a workspace's model inside its host, identity and
/// [`DrawMode::Normal`] for a workspace shown on its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Embedding {
    pub placement: Isometry3<f64>,
    pub mode: DrawMode,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DrawMode {
    #[default]
    Normal,
    /// Behind the workspace edited in place.
    Dimmed,
}

impl Default for Embedding {
    fn default() -> Self {
        Self {
            placement: Isometry3::identity(),
            mode: DrawMode::Normal,
        }
    }
}

//! Where and how a workspace's viewport plugins draw when another workspace hosts them.

use nalgebra::Isometry3;

/// Placement and look of a workspace's model inside its host, identity and
/// [`DrawMode::Normal`] for a workspace shown on its own.
///
/// While a part is edited in place, the host's plugins draw with [`DrawMode::Dimmed`] and
/// [`Embedding::hosting`] naming the edited instance, and the part's plugins draw in the part's
/// own frame with [`Embedding::in_place`] naming it too, the host's model placed around it by the
/// inverse of [`Embedding::placement`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Embedding {
    /// Where the model sits in its host's frame.
    pub placement: Isometry3<f64>,
    pub mode: DrawMode,
    /// The instance of this workspace's data edited in place in front of it, which a host
    /// leaves out, placing every other instance of its source with the source's open draft.
    pub hosting: Option<Hosting>,
    /// The instance of a host this workspace's data is edited at, whose overrides it builds with.
    pub in_place: Option<InPlace>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DrawMode {
    #[default]
    Normal,
    /// Behind the workspace edited in place.
    Dimmed,
}

/// An instance of a host's data edited in place, and the data it places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hosting {
    pub instance: uuid::Uuid,
    pub source: project::DataId,
}

/// The instance of an assembly a part is edited at in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InPlace {
    pub host: project::DataId,
    pub instance: uuid::Uuid,
}

impl Default for Embedding {
    fn default() -> Self {
        Self {
            placement: Isometry3::identity(),
            mode: DrawMode::Normal,
            hosting: None,
            in_place: None,
        }
    }
}

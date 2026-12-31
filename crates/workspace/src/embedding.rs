//! Where and how a workspace's viewport plugins draw when another workspace hosts them.

use nalgebra::Isometry3;
use std::sync::Arc;

/// Placement and look of a workspace's model inside its host, identity and
/// [`DrawMode::Normal`] for a workspace shown on its own.
///
/// While a part is edited in place, the host's plugins draw with [`DrawMode::Dimmed`] and
/// [`Embedding::hosting`] leading to the edited instance, and the part's plugins draw in the part's
/// own frame with [`Embedding::in_place`] naming it too, the host's model placed around it by the
/// inverse of [`Embedding::placement`].
#[derive(Debug, Clone, PartialEq)]
pub struct Embedding {
    /// Where the model sits in its host's frame.
    pub placement: Isometry3<f64>,
    pub mode: DrawMode,
    /// The instance edited in place in front of this workspace's data, which a host leaves out,
    /// placing every other instance of its source with the source's open draft.
    pub hosting: Option<Hosting>,
    /// The instance this workspace's data is edited at, whose overrides it builds with.
    pub in_place: Option<InPlace>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DrawMode {
    #[default]
    Normal,
    /// Behind the workspace edited in place.
    Dimmed,
}

/// An instance edited in place inside a host's data, and the data it places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hosting {
    /// The instances from the host's data down to the edited one.
    pub way: Arc<[uuid::Uuid]>,
    pub source: project::DataId,
}

/// The instance a part is edited at in place.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InPlace {
    /// The assembly on screen around the part.
    pub around: project::DataId,
    /// The instances from `around` down to `instance`, which is the last.
    pub way: Arc<[uuid::Uuid]>,
    /// The assembly that holds `instance`, which is `around` for a part it places itself.
    pub host: project::DataId,
    pub instance: uuid::Uuid,
}

impl InPlace {
    /// Editing at the last instance of `way`, which `host` holds and the others lead to from the
    /// assembly on screen `around`.
    ///
    /// # Panics
    /// Panics when `way` is empty.
    #[must_use]
    pub fn at(around: project::DataId, way: &[uuid::Uuid], host: project::DataId) -> Self {
        Self {
            around,
            way: Arc::from(way),
            host,
            instance: *way.last().expect("a way leads to an instance"),
        }
    }

    /// What the assembly on screen draws behind the part `source` edited here.
    #[must_use]
    pub fn hosting(&self, source: project::DataId) -> Hosting {
        Hosting {
            way: Arc::clone(&self.way),
            source,
        }
    }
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

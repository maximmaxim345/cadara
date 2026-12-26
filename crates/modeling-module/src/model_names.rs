//! The names of a built model, those of placed instances made when first read.

use crate::occurrence::Occurrence;
use crate::topo::name::{NameTag, TopoName};
use crate::topo::registry::{LiveSubshape, NameRegistry};
use occara::shape::Shape;
use std::ops::Deref;
use std::sync::OnceLock;

/// The names of a model. One placing others makes them from theirs when first read, since a
/// drag shows many models nothing picks from.
#[derive(Debug, Clone, Default)]
pub struct ModelNames {
    all: OnceLock<NameRegistry>,
    placed: Vec<Placed>,
}

/// An instance, its [`Occurrence::placed_shape`] and the names of that.
#[derive(Debug, Clone)]
struct Placed {
    occurrence: Occurrence,
    shape: Shape,
    names: OnceLock<NameRegistry>,
}

impl From<NameRegistry> for ModelNames {
    fn from(names: NameRegistry) -> Self {
        Self {
            all: OnceLock::from(names),
            placed: Vec::new(),
        }
    }
}

impl Deref for ModelNames {
    type Target = NameRegistry;

    fn deref(&self) -> &NameRegistry {
        self.all.get_or_init(|| {
            let mut names = NameRegistry::default();
            for placed in &self.placed {
                placed.name_into(&mut names);
            }
            names
        })
    }
}

impl ModelNames {
    /// The names of every named face and edge of the placed instances, each under its
    /// instance with its fingerprint moved along.
    #[must_use]
    pub fn placed(shown: impl IntoIterator<Item = (Occurrence, Shape)>) -> Self {
        let placed = |(occurrence, shape)| Placed {
            occurrence,
            shape,
            names: OnceLock::new(),
        };
        Self {
            all: OnceLock::new(),
            placed: shown.into_iter().map(placed).collect(),
        }
    }

    /// How many names it holds at most, counted without making those of placed instances.
    #[must_use]
    pub fn count(&self) -> usize {
        let placed = || {
            self.placed
                .iter()
                .map(|p| p.occurrence.source.names.count())
        };
        self.all
            .get()
            .map_or_else(|| placed().sum(), NameRegistry::count)
    }

    /// Whether something read the names of the whole model, which makes them.
    #[must_use]
    pub fn are_made(&self) -> bool {
        self.all.get().is_some()
    }

    /// Names holding all those of the instance `name` lies on, made without the names of the others.
    #[must_use]
    pub fn beside(&self, name: &TopoName) -> &NameRegistry {
        let instance = |placed: &&Placed| placed.occurrence.id == name.step;
        self.placed.iter().find(instance).map_or(self, |placed| {
            placed.names.get_or_init(|| {
                let mut names = NameRegistry::default();
                placed.name_into(&mut names);
                names
            })
        })
    }
}

impl Placed {
    fn name_into(&self, names: &mut NameRegistry) {
        let subshapes = |shape: &Shape| {
            let faces = shape.faces().map(|f| Shape::from_face(&f));
            let edges = shape.edges().map(|e| Shape::from_edge(&e));
            faces.chain(edges).collect::<Vec<_>>()
        };
        let source = self.occurrence.shown_source();
        names.note_lofts_of(&source.names);
        // Moving a shape keeps the order of its subshapes.
        for (own, shape) in subshapes(&source.shape).iter().zip(subshapes(&self.shape)) {
            let Some((name, fingerprint)) = source.names.live_of(own) else {
                continue;
            };
            names.insert_live(
                TopoName {
                    step: self.occurrence.id,
                    kind: name.kind,
                    tag: NameTag::Inserted,
                    parents: vec![name.clone()],
                },
                LiveSubshape {
                    shape,
                    fingerprint: fingerprint.transformed(&self.occurrence.placement),
                },
            );
        }
    }
}

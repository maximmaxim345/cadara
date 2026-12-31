//! The names an import gives its faces, edges and vertices once its file was replaced.

use occara::shape::Shape;
use project::Attachment;
use serde::{Deserialize, Serialize};
use std::ops::Range;
use std::sync::Arc;

/// The numbers in [`NameTag::Imported`](crate::topo::name::NameTag::Imported).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FileName {
    pub body: u32,
    pub index: u32,
}

/// The names of every subshape an import brings in, by body and position in it.
///
/// It is saved when a file is replaced, as an attachment of its own, since what it was made by
/// may find more matches in a later version, which must not rename anything.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportNames {
    pub(super) bodies: Vec<BodyNames>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyNames {
    /// The name the body is known by when it lost the face of that name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<FileName>,
    pub faces: Names,
    pub edges: Names,
    pub vertices: Names,
}

/// Names in the order of what they name, as runs of a body, a first index and a length.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Names(Vec<(u32, u32, u32)>);

impl Names {
    pub fn iter(&self) -> impl Iterator<Item = FileName> + '_ {
        self.0.iter().flat_map(|&(body, first, count)| {
            (0..count).map(move |n| FileName {
                body,
                index: first.saturating_add(n),
            })
        })
    }

    /// Whether one of `numbers` is in them.
    fn meet(&self, numbers: &Range<u32>) -> bool {
        self.0.iter().any(|&(body, first, count)| {
            let last = first.saturating_add(count);
            numbers.contains(&body) || (first < numbers.end && numbers.start < last)
        })
    }

    fn count(&self) -> usize {
        self.0.iter().map(|&(_, _, count)| count as usize).sum()
    }
}

impl FromIterator<FileName> for Names {
    fn from_iter<T: IntoIterator<Item = FileName>>(names: T) -> Self {
        let mut runs: Vec<(u32, u32, u32)> = Vec::new();
        for FileName { body, index } in names {
            match runs.last_mut() {
                Some((b, first, count))
                    if *b == body && first.checked_add(*count) == Some(index) =>
                {
                    *count += 1;
                }
                _ => runs.push((body, index, 1)),
            }
        }
        Self(runs)
    }
}

impl BodyNames {
    /// The name the body is known by, the smallest one of its faces unless it lost that face.
    pub(crate) fn identity(&self) -> Option<FileName> {
        self.seed.or_else(|| self.faces.iter().min())
    }
}

fn len(count: usize) -> u32 {
    u32::try_from(count).expect("a solid has fewer subshapes")
}

impl ImportNames {
    /// The names of `solids` by their positions, which an import gives until its file is replaced.
    pub(crate) fn by_position<'a>(solids: impl Iterator<Item = &'a Shape>) -> Self {
        let bodies = (0..).zip(solids).map(|(body, solid)| {
            let all = |count: usize| Names(vec![(body, 0, len(count))]);
            let faces = solid.faces().count();
            BodyNames {
                // A damaged one is still known by the first face it had.
                seed: (faces == 0).then_some(FileName { body, index: 0 }),
                faces: all(faces),
                edges: all(solid.edges().count()),
                vertices: all(solid.vertices().count()),
            }
        });
        Self {
            bodies: bodies.collect(),
        }
    }

    /// Whether one of `numbers` is in the names.
    #[must_use]
    pub fn meet(&self, numbers: &Range<u32>) -> bool {
        self.bodies.iter().any(|names| {
            let seed = names.seed.into_iter();
            seed.flat_map(|name| [name.body, name.index])
                .any(|number| numbers.contains(&number))
                || [&names.faces, &names.edges, &names.vertices]
                    .iter()
                    .any(|names| names.meet(numbers))
        })
    }

    /// Whether an import gives these names by itself, so none need saving.
    pub(super) fn is_by_position(&self) -> bool {
        (0..).zip(&self.bodies).all(|(body, names)| {
            let counted = |names: &Names| match names.0.as_slice() {
                [] => true,
                [(b, 0, _)] => *b == body,
                _ => false,
            };
            names.seed.is_none()
                && [&names.faces, &names.edges, &names.vertices]
                    .into_iter()
                    .all(counted)
        })
    }

    /// The names saved in `file`, read once, `None` when it holds none.
    pub(crate) fn saved_in(file: &Attachment) -> Arc<Option<Self>> {
        file.memo(|bytes| serde_json::from_slice(bytes).ok())
    }

    /// What to save, as [`Import::names`](super::Import::names) refers to it.
    ///
    /// # Panics
    /// Never, numbers always serialize.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("numbers serialize to JSON")
    }

    /// The names of each of `solids`, `None` when they are of other solids. One without faces is
    /// damaged and may have had any.
    pub(crate) fn of<'a>(
        &self,
        solids: impl ExactSizeIterator<Item = &'a Shape>,
    ) -> Option<&[BodyNames]> {
        let fits = |(names, solid): (&BodyNames, &Shape)| {
            let faces = solid.faces().count();
            faces == 0
                || names.faces.count() == faces
                    && names.edges.count() == solid.edges().count()
                    && names.vertices.count() == solid.vertices().count()
        };
        (self.bodies.len() == solids.len() && self.bodies.iter().zip(solids).all(fits))
            .then_some(&self.bodies)
    }
}

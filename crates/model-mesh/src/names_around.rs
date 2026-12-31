//! The names around a face or an edge.

use modeling_module::topo::name::{NameTag, TopoName};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Cow;
use std::sync::Arc;
use uuid::Uuid;

/// `name` as the instances `path` leads through name what they show, the outermost first.
pub(crate) fn placed(name: &TopoName, path: &[Uuid]) -> TopoName {
    path.iter()
        .rev()
        .fold(name.clone(), |name, instance| TopoName {
            step: *instance,
            kind: name.kind,
            tag: NameTag::Inserted,
            parents: vec![name],
        })
}

/// The names of the faces or edges around a face or an edge, in a fixed order.
///
/// Where a part is placed they are made of the ones in its own mesh when read, as a copy for
/// each placement would take up most of the mesh of an assembly.
#[derive(Debug, Clone, Default)]
pub struct NamesAround {
    names: Arc<[TopoName]>,
    /// The instances leading to the part, the outermost first.
    path: Arc<[Uuid]>,
}

impl NamesAround {
    #[must_use]
    pub fn len(&self) -> usize {
        self.names.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    #[must_use]
    pub fn contains(&self, name: &TopoName) -> bool {
        let mut own = name;
        for instance in &*self.path {
            match &own.parents[..] {
                [shown] if own.tag == NameTag::Inserted && own.step == *instance => own = shown,
                _ => return false,
            }
        }
        self.names.contains(own)
    }

    pub fn iter(&self) -> impl Iterator<Item = Cow<'_, TopoName>> {
        self.names.iter().map(|name| {
            if self.path.is_empty() {
                Cow::Borrowed(name)
            } else {
                Cow::Owned(placed(name, &self.path))
            }
        })
    }

    #[must_use]
    pub fn to_vec(&self) -> Vec<TopoName> {
        self.iter().map(Cow::into_owned).collect()
    }

    /// The same around the face or edge where the instances of `path` place it, which are none
    /// for the names this has.
    pub(crate) fn placed_by(&self, path: &Arc<[Uuid]>) -> Self {
        debug_assert!(self.path.is_empty(), "the mesh of a part places nothing");
        Self {
            names: Arc::clone(&self.names),
            path: Arc::clone(path),
        }
    }

    /// The bytes of the names but for those of a placed part, which its own mesh holds.
    pub(crate) fn size(&self) -> usize {
        if self.path.is_empty() {
            size_of_val(&*self.names) + self.names.iter().map(TopoName::heap_size).sum::<usize>()
        } else {
            0
        }
    }
}

impl From<Vec<TopoName>> for NamesAround {
    fn from(names: Vec<TopoName>) -> Self {
        Self {
            names: names.into(),
            path: Arc::default(),
        }
    }
}

impl PartialEq for NamesAround {
    fn eq(&self, other: &Self) -> bool {
        if self.path == other.path {
            return self.names == other.names;
        }
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl Eq for NamesAround {}

impl PartialEq<NamesAround> for Vec<TopoName> {
    fn eq(&self, other: &NamesAround) -> bool {
        self.len() == other.len() && self.iter().zip(other.iter()).all(|(a, b)| *a == *b)
    }
}

/// A plain list of the names.
impl Serialize for NamesAround {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<'de> Deserialize<'de> for NamesAround {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Those read from JSON hold room to grow in their own lists, which copies don't.
        let names = Vec::<TopoName>::deserialize(deserializer)?;
        Ok(Self {
            names: names.as_slice().into(),
            path: Arc::default(),
        })
    }
}

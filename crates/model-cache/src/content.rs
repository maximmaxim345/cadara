//! What the model of a data depends on, named by a hash that lasts between sessions.

use project::{DataId, ProjectView};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Hash of everything saved that the model of a data is built from.
///
/// It covers its own steps or instances, every data it places, the parameters of the
/// assemblies around them and the colors its bodies draw in. Names of documents, cameras and what a user hides leave it as it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Content(String);

/// The contents of the data of one view, hashing each data once.
#[derive(Debug)]
pub struct Contents<'a> {
    view: &'a ProjectView,
    own: HashMap<DataId, Option<[u8; 32]>>,
}

impl<'a> Contents<'a> {
    #[must_use]
    pub fn new(view: &'a ProjectView) -> Self {
        Self {
            view,
            own: HashMap::new(),
        }
    }

    /// The content of `data`, `None` when no document of the view holds it.
    pub fn of(&mut self, data: DataId) -> Option<Content> {
        self.own(data)?;
        let mut read = BTreeMap::new();
        let mut pending = vec![data];
        while let Some(next) = pending.pop() {
            if read.contains_key(&next) {
                continue;
            }
            let own = self.own(next);
            if own.is_some() {
                pending.extend(self.view.references(next));
            }
            read.insert(next, own);
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(data.uuid().as_bytes());
        for (id, own) in read {
            hasher.update(id.uuid().as_bytes());
            // A placed data that is gone hashes as zeros.
            hasher.update(&own.unwrap_or_default());
        }
        Some(Content(hasher.finalize().to_hex().to_string()))
    }

    /// The hash of what `data` holds itself, the parameters of the assembly it sits inline in and
    /// the colors of its materials.
    fn own(&mut self, data: DataId) -> Option<[u8; 32]> {
        let view = self.view;
        *self.own.entry(data).or_insert_with(|| {
            view.owner_of(data)?;
            let persistent = view.persistent_hash(data)?;
            let outer = assembly_module::host_parameters(view, data).map(|(_, outer)| outer);
            let colors = materials::colors_named(view, data);
            if outer.is_none() && colors.is_empty() {
                return Some(persistent);
            }
            let mut hasher = blake3::Hasher::new();
            hasher.update(&persistent);
            serde_json::to_writer(&mut hasher, &(outer, colors))
                .expect("both are saved as JSON, and a hasher takes every write");
            Some(*hasher.finalize().as_bytes())
        })
    }
}

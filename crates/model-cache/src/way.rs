//! The way from an assembly down to a part inside it, as a key of the cache names it.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};
use uuid::Uuid;

/// The instances from an assembly down to one placed inside it.
///
/// Each way is kept once for as long as the app runs, which makes it as small and as easy to copy
/// as an id. There are only as many as places a part was edited at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "Vec<Uuid>", into = "Vec<Uuid>")]
pub struct Way(&'static [Uuid]);

impl Way {
    pub fn of(instances: &[Uuid]) -> Self {
        static KEPT: Mutex<BTreeSet<&'static [Uuid]>> = Mutex::new(BTreeSet::new());
        let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(way) = kept.get(instances) {
            return Self(way);
        }
        let way: &'static [Uuid] = Box::leak(instances.into());
        kept.insert(way);
        drop(kept);
        Self(way)
    }

    pub const fn instances(self) -> &'static [Uuid] {
        self.0
    }
}

impl From<Vec<Uuid>> for Way {
    fn from(instances: Vec<Uuid>) -> Self {
        Self::of(&instances)
    }
}

impl From<Way> for Vec<Uuid> {
    fn from(way: Way) -> Self {
        way.0.to_vec()
    }
}

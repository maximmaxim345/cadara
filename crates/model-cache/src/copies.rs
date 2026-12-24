//! Bounds the builds History keeps so a point visited before shows at once.

use crate::{drop_oldest, in_use, older_since, own_last, Build, Built, Entries, Entry};
use modeling_module::occurrence::Occurrence;
use modeling_module::persistent_data::BuiltModel;
use occara::shape::Shape;
use project::DataId;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, Weak};

/// How many builds only read only copies hold are kept.
const COUNT: usize = 96;

/// How many bytes those take beyond what other builds hold too, less in a page, whose memory ends
/// at 4 GB.
const BYTES: usize = if cfg!(target_arch = "wasm32") {
    128 << 20
} else {
    384 << 20
};

/// What a face takes in the kernel with its share of the edges and vertices around it, a triangle
/// of it with its share of the nodes, a name with the subshape it names, and a build without any.
const FACE: usize = 3 << 10;
const TRIANGLE: usize = 48;
const NAME: usize = 1600;
const BUILD: usize = 64 << 10;

/// Bounds the builds that only read only copies of a project hold, over every cache sharing it,
/// whenever one of them keeps another: those used longest ago go first.
#[derive(Debug)]
pub struct Copies {
    count: usize,
    bytes: usize,
    caches: Mutex<Vec<Weak<Mutex<Entries>>>>,
}

/// The builds [`Copies`] keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    pub count: usize,
    /// About how much they take beyond what other builds hold too.
    pub bytes: usize,
}

/// About how much memory a build takes.
#[derive(Debug, Default)]
pub struct Size {
    /// What it shares with no other build.
    own: usize,
    /// Each face by its identity, which a part shares with the assemblies placing it.
    faces: Vec<(u64, usize)>,
    /// How many builds deep it places others, none for a part.
    depth: usize,
}

/// A build only read only copies hold, by its key and when one used it last.
struct Candidate {
    cache: usize,
    key: (DataId, Build),
    used: u64,
    depth: usize,
    size: Arc<Size>,
}

impl Copies {
    #[must_use]
    pub const fn new(count: usize, bytes: usize) -> Self {
        Self {
            count,
            bytes,
            caches: Mutex::new(Vec::new()),
        }
    }

    /// The bound the caches of all projects share.
    pub(crate) fn of_all_projects() -> Arc<Self> {
        static ALL: LazyLock<Arc<Copies>> = LazyLock::new(|| Arc::new(Copies::new(COUNT, BYTES)));
        Arc::clone(&ALL)
    }

    /// The builds of a new cache, which this bounds from now on.
    pub(crate) fn join(&self) -> Arc<Mutex<Entries>> {
        let entries = Arc::default();
        self.caches().push(Arc::downgrade(&entries));
        entries
    }

    /// What it keeps now.
    #[must_use]
    pub fn held(&self) -> Held {
        let (mut others, candidates) = candidates(&self.live());
        candidates.iter().fold(Held::default(), |held, candidate| {
            let bytes = candidate.size.beyond(&others);
            others.extend(candidate.size.faces.iter().map(|(face, _)| face));
            Held {
                count: held.count + 1,
                bytes: held.bytes + bytes,
            }
        })
    }

    /// Takes out the builds beyond the bound.
    pub(crate) fn trim(&self) -> Vec<Entry> {
        let caches = self.live();
        let (mut others, candidates) = candidates(&caches);
        let whole: usize = candidates.iter().map(|c| c.size.whole()).sum();
        if candidates.len() <= self.count && whole <= self.bytes {
            return Vec::new();
        }
        let mut left = Held {
            count: self.count,
            bytes: self.bytes,
        };
        // What comes after the first one that does not fit is older or places it.
        let fit = candidates.iter().take_while(|candidate| {
            let bytes = candidate.size.beyond(&others);
            if left.count == 0 || bytes > left.bytes {
                return false;
            }
            left.count -= 1;
            left.bytes -= bytes;
            others.extend(candidate.size.faces.iter().map(|(face, _)| face));
            true
        });
        let beyond = &candidates[fit.count()..];
        let mut dropped = Vec::new();
        for (index, cache) in caches.iter().enumerate() {
            let beyond: Vec<&Candidate> = beyond.iter().filter(|c| c.cache == index).collect();
            if beyond.is_empty() {
                continue;
            }
            dropped.extend(take_out(&mut lock(cache), &beyond));
        }
        dropped
    }

    fn live(&self) -> Vec<Arc<Mutex<Entries>>> {
        let mut caches = self.caches();
        caches.retain(|cache| cache.strong_count() > 0);
        caches.iter().filter_map(Weak::upgrade).collect()
    }

    fn caches(&self) -> std::sync::MutexGuard<'_, Vec<Weak<Mutex<Entries>>>> {
        self.caches
            .lock()
            .expect("no code panics while holding the lock")
    }
}

fn lock(entries: &Mutex<Entries>) -> std::sync::MutexGuard<'_, Entries> {
    entries
        .lock()
        .expect("no build panics while holding the lock")
}

/// Takes those of `beyond` out of `entries` that no copy used meanwhile.
fn take_out(entries: &mut Entries, beyond: &[&Candidate]) -> Vec<Entry> {
    for candidate in beyond {
        let kept = entries.get_mut(&candidate.key).into_iter().flatten();
        for entry in kept.filter(|entry| entry.copy_used == Some(candidate.used)) {
            entry.copy_used = None;
        }
    }
    drop_oldest(entries)
}

/// The faces of the builds of `caches` kept without a read only copy, and the builds only those
/// keep, the one used last first and sources before what places them.
fn candidates(caches: &[Arc<Mutex<Entries>>]) -> (HashSet<u64>, Vec<Candidate>) {
    let mut others = Vec::new();
    let mut candidates = Vec::new();
    for (cache, entries) in caches.iter().enumerate() {
        let entries = lock(entries);
        let since = older_since(&entries);
        for (key, kept) in &*entries {
            let last = own_last(kept);
            for (index, entry) in kept.iter().enumerate() {
                let stays =
                    in_use(entry, index, last) || entry.own_used.is_some_and(|used| used >= since);
                match entry.copy_used.filter(|_| !stays) {
                    Some(used) => candidates.push(Candidate {
                        cache,
                        key: *key,
                        used,
                        // A source that failed is in no occurrence.
                        depth: entry.size.depth + usize::from(!entry.sources.is_empty()),
                        size: Arc::clone(&entry.size),
                    }),
                    None => others.push(Arc::clone(&entry.size)),
                }
            }
        }
    }
    candidates.sort_unstable_by_key(|c| (Reverse(c.used), c.depth));
    let faces = others.iter().flat_map(|size| size.faces.iter());
    (faces.map(|(face, _)| *face).collect(), candidates)
}

impl Size {
    /// Estimates the size of `built` from its faces, their triangles, its names and the bytes its
    /// mesh arrived as.
    pub(crate) fn of(built: &Built) -> Self {
        let Ok(shown) = built else {
            return Self::default();
        };
        let model = shown.model();
        let mesh = model.derived.bytes().map_or(0, |bytes| bytes.len());
        let mut size = Self {
            own: BUILD + model.names.count() * NAME + mesh,
            ..Self::default()
        };
        size.depth = size.add_faces(model, &mut HashMap::new());
        size
    }

    /// Adds the faces of `model` and gives how deep it places others, `placed` holding that of
    /// each model met.
    fn add_faces(
        &mut self,
        model: &BuiltModel,
        placed: &mut HashMap<*const BuiltModel, usize>,
    ) -> usize {
        if model.occurrences.is_empty() {
            self.faces.extend(model.shape.faces().map(|face| {
                let bytes = FACE + face.triangle_count() * TRIANGLE;
                (Shape::from_face(&face).identity_hash(), bytes)
            }));
        }
        let mut deepest = 0;
        for Occurrence { source, .. } in &model.occurrences {
            let depth = placed.get(&Arc::as_ptr(source)).copied();
            let depth = depth.unwrap_or_else(|| self.add_faces(source, placed));
            placed.insert(Arc::as_ptr(source), depth);
            deepest = deepest.max(depth + 1);
        }
        deepest
    }

    fn whole(&self) -> usize {
        self.own + self.faces.iter().map(|(_, bytes)| bytes).sum::<usize>()
    }

    /// What it takes beyond the faces `others` hold.
    fn beyond(&self, others: &HashSet<u64>) -> usize {
        let faces = self.faces.iter().filter(|(face, _)| !others.contains(face));
        self.own + faces.map(|(_, bytes)| bytes).sum::<usize>()
    }
}

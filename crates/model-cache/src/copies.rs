//! Bounds the builds History keeps so a point visited before shows at once.

use crate::{drop_oldest, in_use, older_since, own_last, Build, Built, Entries, Entry};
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
/// What they take in the source mesh a page makes of a placed model.
const SOURCE_FACE: usize = 7 << 10;
const SOURCE_TRIANGLE: usize = 32;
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
    shared: Vec<(Shared, usize)>,
    /// How many builds deep it places others, none for a part.
    depth: usize,
}

/// What several builds hold together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Shared {
    /// A face by its identity, which a part shares with the assemblies placing it.
    Face(u64),
    /// The source mesh of the placed model at this address.
    SourceMesh(usize),
}

/// A model met below a build.
#[derive(Clone, Copy)]
struct Placed {
    /// How many builds deep it places others, none for a part.
    depth: usize,
    /// About what its source mesh takes.
    mesh: usize,
    shown: bool,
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
            others.extend(candidate.size.shared.iter().map(|(shared, _)| shared));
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
            others.extend(candidate.size.shared.iter().map(|(shared, _)| shared));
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

/// What the builds of `caches` share that are kept without a read only copy, and the builds only those
/// keep, the one used last first and sources before what places them.
fn candidates(caches: &[Arc<Mutex<Entries>>]) -> (HashSet<Shared>, Vec<Candidate>) {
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
    let shared = others.iter().flat_map(|size| size.shared.iter());
    (shared.map(|(shared, _)| *shared).collect(), candidates)
}

impl Size {
    /// Estimates the size of `built` from its faces, their triangles, its names and the bytes the
    /// mesh of a part asked for itself arrived as. A `page` also makes a source mesh of each model
    /// it places.
    pub(crate) fn of(built: &Built, page: bool) -> Self {
        let Ok(shown) = built else {
            return Self::default();
        };
        let model = shown.model();
        let mesh = model.derived.bytes().map_or(0, |bytes| bytes.len());
        let mut size = Self {
            own: BUILD + model.names.count() * NAME + mesh,
            ..Self::default()
        };
        let mut placed = HashMap::new();
        size.depth = size.add(model, &mut placed).depth;
        if page {
            let shown = placed.into_iter().filter(|(_, model)| model.shown);
            size.shared
                .extend(shown.map(|(at, model)| (Shared::SourceMesh(at.addr()), model.mesh)));
        }
        size
    }

    /// Adds the faces of `model` and gives what it is, `placed` holding each model met below it.
    fn add(
        &mut self,
        model: &BuiltModel,
        placed: &mut HashMap<*const BuiltModel, Placed>,
    ) -> Placed {
        let mut whole = Placed {
            depth: 0,
            mesh: 0,
            shown: false,
        };
        if model.occurrences.is_empty() {
            for face in model.shape.faces() {
                let triangles = face.triangle_count();
                let id = Shape::from_face(&face).identity_hash();
                self.shared
                    .push((Shared::Face(id), FACE + triangles * TRIANGLE));
                whole.mesh += SOURCE_FACE + triangles * SOURCE_TRIANGLE;
            }
        }
        for occurrence in &model.occurrences {
            let at = Arc::as_ptr(&occurrence.source);
            let met = placed.get(&at).copied();
            let mut source = met.unwrap_or_else(|| self.add(&occurrence.source, placed));
            source.shown |= occurrence.shown;
            placed.insert(at, source);
            whole.depth = whole.depth.max(source.depth + 1);
            if occurrence.shown {
                whole.mesh += source.mesh;
            }
        }
        whole
    }

    fn whole(&self) -> usize {
        self.own + self.shared.iter().map(|(_, bytes)| bytes).sum::<usize>()
    }

    /// What it takes beyond what `others` hold.
    fn beyond(&self, others: &HashSet<Shared>) -> usize {
        let shared = self.shared.iter();
        let shared = shared.filter(|(shared, _)| !others.contains(shared));
        self.own + shared.map(|(_, bytes)| bytes).sum::<usize>()
    }
}

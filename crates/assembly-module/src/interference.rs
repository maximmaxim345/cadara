//! Which placed parts of an assembly overlap, and how much they share
//! (`docs/specs/interference.md`).

use modeling_module::occurrence::Occurrence;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::VIEW_DEFLECTION;
use nalgebra::{Isometry3, Point3};
use occara::shape::Shape;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use uuid::Uuid;

/// Parts sharing a solid thinner than this, or closer than it, touch, in millimeters.
pub const CONTACT_TOLERANCE: f64 = 0.001;

/// What two placed parts share.
#[derive(Debug, Clone)]
pub enum Overlap {
    /// Farther apart than [`CONTACT_TOLERANCE`].
    Clear,
    /// Touching, or sharing a solid thinner than [`CONTACT_TOLERANCE`].
    Contact,
    /// Sharing `solid`, placed and triangulated for the view, of `volume` cubic millimeters.
    Interference { volume: f64, solid: Shape },
    /// The kernel can't compare them.
    Failed,
}

/// What `a` and `b` share where they are placed.
#[must_use]
pub fn compare(a: &Occurrence, b: &Occurrence) -> Overlap {
    // The kernel writes into the shapes it compares and meshes, and other threads read the built models.
    let copy = |part: &Occurrence| part.placed_shape()?.deep_copy().ok();
    let (Some(a), Some(b)) = (copy(a), copy(b)) else {
        return Overlap::Failed;
    };
    if !a.solids().is_empty() && !b.solids().is_empty() {
        let Ok(solid) = a.common(&b) else {
            return Overlap::Failed;
        };
        let (Some((_, volume)), Some(area)) = (solid.centroid_and_volume(), solid.area()) else {
            return Overlap::Failed;
        };
        let volume = volume.abs();
        // Twice the volume over the surface area is the thickness of a thin slab.
        if area > 0.0 && 2.0 * volume / area > CONTACT_TOLERANCE {
            let _ = solid.triangulate(VIEW_DEFLECTION);
            return Overlap::Interference { volume, solid };
        }
    }
    match a.distance(&b) {
        Some(distance) if distance.value <= CONTACT_TOLERANCE => Overlap::Contact,
        Some(_) => Overlap::Clear,
        None => Overlap::Failed,
    }
}

/// Minimum and maximum corner of a box.
pub type Bounds = ([f64; 3], [f64; 3]);

/// The box around a box of a part's own frame where `placement` puts it.
fn placed_bounds((min, max): Bounds, placement: &Isometry3<f64>) -> Bounds {
    let mut placed = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for corner in 0..8 {
        let pick = |axis: usize| {
            if corner >> axis & 1 == 0 {
                min[axis]
            } else {
                max[axis]
            }
        };
        let world = placement * Point3::new(pick(0), pick(1), pick(2));
        for axis in 0..3 {
            placed.0[axis] = placed.0[axis].min(world[axis]);
            placed.1[axis] = placed.1[axis].max(world[axis]);
        }
    }
    placed
}

/// The pairs of `boxes` that come within [`CONTACT_TOLERANCE`] of each other, each as
/// indices with the smaller first, in order. A part without a box is in no pair.
#[must_use]
pub fn near_pairs(boxes: &[Option<Bounds>]) -> Vec<(usize, usize)> {
    let mut order: Vec<(usize, Bounds)> = boxes
        .iter()
        .enumerate()
        .filter_map(|(i, b)| Some((i, (*b)?)))
        .collect();
    order.sort_by(|a, b| a.1 .0[0].total_cmp(&b.1 .0[0]));
    let mut pairs = Vec::new();
    for (n, (i, (min, max))) in order.iter().enumerate() {
        for (j, (other_min, other_max)) in &order[n + 1..] {
            if other_min[0] > max[0] + CONTACT_TOLERANCE {
                break;
            }
            let near = (1..3).all(|axis| {
                other_min[axis] <= max[axis] + CONTACT_TOLERANCE
                    && min[axis] <= other_max[axis] + CONTACT_TOLERANCE
            });
            if near {
                pairs.push((*i.min(j), *i.max(j)));
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

/// How many compared pairs [`Kept`] holds at most, the latest first.
const KEPT_PAIRS: usize = 1000;

/// How many models' boxes [`Kept`] holds at most.
const KEPT_BOXES: usize = 1000;

/// Whether `kept` points at the model `source` points at. A `Weak` keeps the address from being reused.
fn same_model(kept: &Weak<BuiltModel>, source: &Arc<BuiltModel>) -> bool {
    std::ptr::eq(kept.as_ptr(), Arc::as_ptr(source))
}

/// A pair as its parts are placed.
#[derive(Debug, Clone)]
struct PairKey {
    sources: [Weak<BuiltModel>; 2],
    placements: [Isometry3<f64>; 2],
}

impl PairKey {
    fn of(a: &Occurrence, b: &Occurrence) -> Self {
        Self {
            sources: [a, b].map(|part| Arc::downgrade(part.shown_source())),
            placements: [a.placement, b.placement],
        }
    }

    fn side(&self, side: usize, part: &Occurrence) -> bool {
        same_model(&self.sources[side], part.shown_source())
            && self.placements[side] == part.placement
    }

    fn holds(&self, a: &Occurrence, b: &Occurrence) -> bool {
        (self.side(0, a) && self.side(1, b)) || (self.side(0, b) && self.side(1, a))
    }

    fn same(&self, other: &Self) -> bool {
        let side = |i: usize, j: usize| {
            Weak::ptr_eq(&self.sources[i], &other.sources[j])
                && self.placements[i] == other.placements[j]
        };
        (side(0, 0) && side(1, 1)) || (side(0, 1) && side(1, 0))
    }

    fn alive(&self) -> bool {
        self.sources.iter().all(|source| source.strong_count() > 0)
    }
}

/// A pair as its parts were when compared.
#[derive(Debug, Clone)]
struct Compared {
    key: PairKey,
    overlap: Overlap,
}

/// A pair a thread compares now, whose overlap a check of the same pair waits for.
#[derive(Debug)]
struct Comparing {
    key: PairKey,
    overlap: Mutex<Option<Overlap>>,
    landed: Condvar,
}

impl Comparing {
    fn land(&self, overlap: Overlap) {
        *self
            .overlap
            .lock()
            .expect("no comparison panics while holding the lock") = Some(overlap);
        self.landed.notify_all();
    }

    fn wait(&self) -> Overlap {
        let overlap = self
            .overlap
            .lock()
            .expect("no comparison panics while holding the lock");
        self.landed
            .wait_while(overlap, |overlap| overlap.is_none())
            .expect("no comparison panics while holding the lock")
            .clone()
            .expect("the wait ends once the overlap landed")
    }
}

/// The pairs threads compare now, shared by every check of a tab.
type Comparisons = Arc<Mutex<Vec<Arc<Comparing>>>>;

/// The overlaps and boxes earlier checks found, which a later check reuses while the parts stay the same.
#[derive(Debug, Clone, Default)]
pub struct Kept {
    compared: Vec<Compared>,
    boxes: Vec<(Weak<BuiltModel>, Option<Bounds>)>,
    comparing: Comparisons,
}

impl Kept {
    /// The box of `source` in its own frame, found once per model.
    fn local_box(&mut self, source: &Arc<BuiltModel>) -> Option<Bounds> {
        if let Some((_, local)) = self.boxes.iter().find(|(s, _)| same_model(s, source)) {
            return *local;
        }
        let local = source.shape.enclosing_box();
        self.boxes.retain(|(s, _)| s.strong_count() > 0);
        self.boxes.truncate(KEPT_BOXES - 1);
        self.boxes.insert(0, (Arc::downgrade(source), local));
        local
    }
}

/// One pair of a check.
#[derive(Debug, Clone)]
pub struct Pair {
    pub parts: [Uuid; 2],
    /// `None` until compared.
    pub overlap: Option<Overlap>,
}

/// A check of placed parts against each other, whose pairs a thread compares one at a time.
#[derive(Debug)]
pub struct Check {
    parts: Vec<Occurrence>,
    pairs: Vec<(usize, usize)>,
    overlaps: Mutex<Vec<Option<Overlap>>>,
    /// The pairs no earlier check compared, in turn.
    pending: Vec<usize>,
    /// How many of `pending` were taken to compare.
    taken: AtomicUsize,
    /// How many of `pending` are compared.
    compared: AtomicUsize,
    stopped: AtomicBool,
    comparing: Comparisons,
}

impl Check {
    /// Checks `parts` against each other, or only the pairs with the part `against`. Pairs
    /// whose boxes stay apart are clear without a comparison, and pairs `kept` holds keep
    /// their overlap.
    #[must_use]
    pub fn new(parts: Vec<Occurrence>, against: Option<Uuid>, kept: &mut Kept) -> Self {
        let boxes: Vec<Option<Bounds>> = parts
            .iter()
            .map(|part| {
                Some(placed_bounds(
                    kept.local_box(part.shown_source())?,
                    &part.placement,
                ))
            })
            .collect();
        let pairs: Vec<(usize, usize)> = near_pairs(&boxes)
            .into_iter()
            .filter(|&(a, b)| against.is_none_or(|id| parts[a].id == id || parts[b].id == id))
            .collect();
        let overlaps: Vec<Option<Overlap>> = pairs
            .iter()
            .map(|&(a, b)| {
                kept.compared
                    .iter()
                    .find(|c| c.key.holds(&parts[a], &parts[b]))
                    .map(|c| c.overlap.clone())
            })
            .collect();
        let pending = (0..pairs.len())
            .filter(|i| overlaps[*i].is_none())
            .collect();
        Self {
            parts,
            pairs,
            overlaps: Mutex::new(overlaps),
            pending,
            taken: AtomicUsize::new(0),
            compared: AtomicUsize::new(0),
            stopped: AtomicBool::new(false),
            comparing: Arc::clone(&kept.comparing),
        }
    }

    /// Compares the next pair not compared yet, `false` once none is left or the check stopped.
    pub fn step(&self) -> bool {
        if self.stopped() {
            return false;
        }
        let Some(&pair) = self.pending.get(self.taken.fetch_add(1, Ordering::SeqCst)) else {
            return false;
        };
        let (a, b) = self.pairs[pair];
        let overlap = self.compare_once(&self.parts[a], &self.parts[b]);
        self.overlaps()[pair] = Some(overlap);
        self.compared.fetch_add(1, Ordering::SeqCst);
        true
    }

    /// Compares `a` and `b`, or waits for the comparison of them another check already runs.
    fn compare_once(&self, a: &Occurrence, b: &Occurrence) -> Overlap {
        let key = PairKey::of(a, b);
        let mut comparing = self.comparing();
        if let Some(other) = comparing.iter().find(|c| c.key.same(&key)).cloned() {
            drop(comparing);
            return other.wait();
        }
        let own = Arc::new(Comparing {
            key,
            overlap: Mutex::new(None),
            landed: Condvar::new(),
        });
        comparing.push(Arc::clone(&own));
        drop(comparing);
        let overlap = compare(a, b);
        own.land(overlap.clone());
        self.comparing().retain(|c| !Arc::ptr_eq(c, &own));
        overlap
    }

    fn comparing(&self) -> std::sync::MutexGuard<'_, Vec<Arc<Comparing>>> {
        self.comparing
            .lock()
            .expect("no comparison panics while holding the lock")
    }

    /// Compares pairs until every pair is compared or the check stops.
    pub fn run(&self) {
        while self.step() {}
    }

    /// Lets the pair being compared finish, then compares no more.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    /// Whether every pair is compared.
    #[must_use]
    pub fn done(&self) -> bool {
        self.compared() == self.pending.len()
    }

    /// The pairs the kernel compared for this check, leaving out those an earlier check compared.
    #[must_use]
    pub fn compared(&self) -> usize {
        self.compared.load(Ordering::SeqCst)
    }

    /// How many pairs have their overlap, and how many pairs the check holds.
    #[must_use]
    pub fn progress(&self) -> (usize, usize) {
        (
            self.pairs.len() - self.pending.len() + self.compared(),
            self.pairs.len(),
        )
    }

    /// The parts checked.
    #[must_use]
    pub fn parts(&self) -> &[Occurrence] {
        &self.parts
    }

    /// The pairs whose boxes come near each other, with their overlap once compared.
    #[must_use]
    pub fn pairs(&self) -> Vec<Pair> {
        let overlaps = self.overlaps().clone();
        self.pairs
            .iter()
            .zip(overlaps)
            .map(|(&(a, b), overlap)| Pair {
                parts: [self.parts[a].id, self.parts[b].id],
                overlap,
            })
            .collect()
    }

    fn overlaps(&self) -> std::sync::MutexGuard<'_, Vec<Option<Overlap>>> {
        self.overlaps
            .lock()
            .expect("no comparison panics while holding the lock")
    }

    /// Keeps the overlaps of this check in `kept` for the next one, ahead of those it held.
    pub fn keep(&self, kept: &mut Kept) {
        let overlaps = self.overlaps().clone();
        let mut compared: Vec<Compared> = self
            .pairs
            .iter()
            .zip(overlaps)
            .filter_map(|(&(a, b), overlap)| {
                Some(Compared {
                    key: PairKey::of(&self.parts[a], &self.parts[b]),
                    overlap: overlap?,
                })
            })
            .collect();
        let older: Vec<Compared> = std::mem::take(&mut kept.compared)
            .into_iter()
            .filter(|old| old.key.alive() && !compared.iter().any(|new| new.key.same(&old.key)))
            .collect();
        compared.extend(older);
        compared.truncate(KEPT_PAIRS);
        kept.compared = compared;
    }
}

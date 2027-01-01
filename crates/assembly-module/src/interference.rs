//! Which parts of an assembly or bodies of a part overlap, touch or nearly do, and where
//! (`docs/specs/interference.md`).

mod remote;

pub use remote::{serve, ServeError};

use modeling_module::body::{BodyId, PartId};
use modeling_module::occurrence::{placed_shape, Occurrence};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::VIEW_DEFLECTION;
use nalgebra::{Isometry3, Point3};
use occara::shape::{Closest, Measures, PointState, Shape};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use uuid::Uuid;

/// Parts sharing a solid thinner than this, or closer than it, touch, in millimeters.
pub const CONTACT_TOLERANCE: f64 = 0.001;

/// Names what a check compares.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PieceId {
    Instance(Uuid),
    Body(BodyId),
}

/// What a check compares: an instance of an assembly or a body of a part.
#[derive(Debug, Clone)]
pub struct Piece {
    pub id: PieceId,
    /// In its own frame.
    shape: Shape,
    placement: Isometry3<f64>,
    /// The model the shape is of, whose results are kept while it lives.
    source: Arc<BuiltModel>,
}

impl From<&Occurrence> for Piece {
    fn from(part: &Occurrence) -> Self {
        Self {
            id: PieceId::Instance(part.id),
            shape: part.shown_source().shape.clone(),
            placement: part.placement,
            source: Arc::clone(part.shown_source()),
        }
    }
}

impl Piece {
    /// The instances `model` shows, or its bodies without the `hidden` ones.
    #[must_use]
    pub fn shown(model: &Arc<BuiltModel>, hidden: &BTreeSet<PartId>) -> Vec<Self> {
        // An assembly with all its parts hidden shows nothing.
        let visible = |o: &&Occurrence| o.leaves().iter().any(|leaf| leaf.shown);
        let instances = model.occurrences.iter().filter(visible).map(Self::from);
        let bodies = model
            .bodies
            .iter()
            .filter(|body| model.parts_of(hidden, &body.id).next().is_none())
            .map(|body| Self {
                id: PieceId::Body(body.id.clone()),
                shape: body.shape.clone(),
                placement: Isometry3::identity(),
                source: Arc::clone(model),
            });
        instances.chain(bodies).collect()
    }

    /// The corners of the box around it where it is placed, none for an empty shape.
    #[must_use]
    pub fn corners(&self) -> Vec<[f64; 3]> {
        self.shape
            .bounding_box()
            .map_or_default(|bounds| corners(bounds, &self.placement).to_vec())
    }
}

/// Where two parts that don't touch are closest, in the frame they are placed in.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Gap {
    pub distance: f64,
    /// The parts are nowhere closer than this. Below `distance` only when the search gave up
    /// before it was sure of it, so they can lie closer than `distance`.
    pub least: f64,
    /// On the first and on the second part.
    pub ends: [[f64; 3]; 2],
}

/// What two placed parts share.
#[derive(Debug, Clone)]
pub enum Overlap {
    /// Farther apart than [`CONTACT_TOLERANCE`].
    Clear(Gap),
    /// Touching at this point among others, or sharing a solid thinner than [`CONTACT_TOLERANCE`].
    Contact([f64; 3]),
    /// Sharing `solid`, placed and triangulated for the view, of `volume` cubic millimeters.
    Interference { volume: f64, solid: Shape },
    /// The kernel can't compare them, or loses the solid they share.
    Failed,
    /// What compared them broke down, so the next check compares them again.
    BrokeDown,
}

/// What `a` and `b` share where they are placed.
#[must_use]
pub fn compare(a: &Piece, b: &Piece) -> Overlap {
    compare_placed(&a.shape, &a.placement, &b.shape, &b.placement)
}

fn compare_placed(a: &Shape, a_at: &Isometry3<f64>, b: &Shape, b_at: &Isometry3<f64>) -> Overlap {
    // The kernel writes into the shapes it compares and meshes, and other threads read the built models.
    let copy = |shape, placement| placed_shape(shape, placement)?.deep_copy().ok();
    let (Some(a), Some(b)) = (copy(a, a_at), copy(b, b_at)) else {
        return Overlap::Failed;
    };
    // The boolean of freeform faces takes seconds and their distance a fraction of one, so it runs
    // only for those that meet.
    let apart = (a.has_freeform_face() || b.has_freeform_face())
        .then(|| closest(&a, &b))
        .flatten()
        .filter(|found| matches!(found, Overlap::Clear(_)));
    if let Some(clear) = apart {
        return clear;
    }
    if a.solids().is_empty() || b.solids().is_empty() {
        return closest(&a, &b).unwrap_or(Overlap::Failed);
    }
    let Ok(solid) = a.common(&b) else {
        return Overlap::Failed;
    };
    let Some(Measures { area, volume, .. }) = solid.measures() else {
        return Overlap::Failed;
    };
    let volume = volume.abs();
    // Twice the volume over the surface area is the thickness of a thin slab.
    if area > 0.0 && 2.0 * volume / area > CONTACT_TOLERANCE {
        let _ = solid.triangulate_bounded(VIEW_DEFLECTION);
        return Overlap::Interference { volume, solid };
    }
    match closest(&a, &b) {
        // The boolean loses what two threads share at some angles, and a contact would be a wrong answer.
        Some(Overlap::Contact(_))
            if area <= 0.0
                && [(&a, &b), (&b, &a)].map(|(a, b)| cuts_into(a, b)) != [Some(false); 2] =>
        {
            Overlap::Failed
        }
        found => found.unwrap_or(Overlap::Failed),
    }
}

/// Whether a point of the surface of `a` lies clearly deeper in `b` than a contact reaches, `None`
/// when that can't be checked.
fn cuts_into(a: &Shape, b: &Shape) -> Option<bool> {
    /// How far around the point `b` has to reach, in millimeters.
    const DEPTH: f64 = 0.01;
    /// Points looked at, spread over the surface.
    const POINTS: usize = 1000;
    /// Points inside looked at again with what lies around them.
    const INSIDE: usize = 50;
    let mesh = a.mesh_mapped(VIEW_DEFLECTION).ok()?;
    let (min, max) = b.bounding_box()?;
    let near = |p: &[f64; 3]| (0..3).all(|axis| min[axis] <= p[axis] && p[axis] <= max[axis]);
    let near: Vec<[f64; 3]> = mesh.vertices().iter().copied().filter(near).collect();
    let spread = |points: Vec<[f64; 3]>, most: usize| {
        let step = points.len().div_ceil(most).max(1);
        points.into_iter().step_by(step).collect::<Vec<_>>()
    };
    let inside = |points: &[[f64; 3]]| {
        let states = b.classify_points(points, CONTACT_TOLERANCE)?;
        let inside = states.into_iter().map(|state| state == PointState::Inside);
        Some(inside.collect::<Vec<_>>())
    };
    let near = spread(near, POINTS);
    let deep = near
        .iter()
        .zip(inside(&near)?)
        .filter(|(_, inside)| *inside);
    let deep = spread(deep.map(|(point, _)| *point).collect(), INSIDE);
    let around: Vec<[f64; 3]> = deep
        .iter()
        .flat_map(|point| {
            (0..6).map(|side| {
                let mut beside = *point;
                beside[side / 2] += if side % 2 == 0 { DEPTH } else { -DEPTH };
                beside
            })
        })
        .collect();
    let around = inside(&around)?;
    let mut around = around.chunks(6);
    Some(around.any(|sides| sides.iter().all(|inside| *inside)))
}

/// Whether two placed shapes that share no solid touch, and how far apart they are if not.
fn closest(a: &Shape, b: &Shape) -> Option<Overlap> {
    let Closest {
        distance: closest,
        least,
    } = a.closest(b)?;
    Some(if closest.value <= CONTACT_TOLERANCE {
        Overlap::Contact(closest.on_self)
    } else {
        Overlap::Clear(Gap {
            distance: closest.value,
            least,
            ends: [closest.on_self, closest.on_other],
        })
    })
}

/// Minimum and maximum corner of a box.
pub type Bounds = ([f64; 3], [f64; 3]);

/// The corners of a box of a part's own frame where `placement` puts them.
fn corners((min, max): Bounds, placement: &Isometry3<f64>) -> [[f64; 3]; 8] {
    std::array::from_fn(|corner| {
        let pick = |axis: usize| {
            if corner >> axis & 1 == 0 {
                min[axis]
            } else {
                max[axis]
            }
        };
        (placement * Point3::new(pick(0), pick(1), pick(2))).into()
    })
}

/// The box around a box of a part's own frame where `placement` puts it.
fn placed_bounds(bounds: Bounds, placement: &Isometry3<f64>) -> Bounds {
    let mut placed = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for world in corners(bounds, placement) {
        for axis in 0..3 {
            placed.0[axis] = placed.0[axis].min(world[axis]);
            placed.1[axis] = placed.1[axis].max(world[axis]);
        }
    }
    placed
}

/// The pairs of `boxes` that come within `reach` of each other, each as
/// indices with the smaller first, in order. A part without a box is in no pair.
#[must_use]
pub fn near_pairs(boxes: &[Option<Bounds>], reach: f64) -> Vec<(usize, usize)> {
    let mut order: Vec<(usize, Bounds)> = boxes
        .iter()
        .enumerate()
        .filter_map(|(i, b)| Some((i, (*b)?)))
        .collect();
    order.sort_by(|a, b| a.1 .0[0].total_cmp(&b.1 .0[0]));
    let mut pairs = Vec::new();
    for (n, (i, (min, max))) in order.iter().enumerate() {
        for (j, (other_min, other_max)) in &order[n + 1..] {
            if other_min[0] > max[0] + reach {
                break;
            }
            let near = (1..3).all(|axis| {
                other_min[axis] <= max[axis] + reach && min[axis] <= other_max[axis] + reach
            });
            if near {
                pairs.push((*i.min(j), *i.max(j)));
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

/// How many compared pairs [`Kept`] holds at most, the latest first, unless the last check had more.
const KEPT_PAIRS: usize = 1000;

/// How many bodies' boxes [`Kept`] holds at most.
const KEPT_BOXES: usize = 1000;

/// A shape in its own frame, known again while the model it is of lives.
#[derive(Debug, Clone)]
struct Origin {
    source: Weak<BuiltModel>,
    /// The body of `source` it is, `None` for all of it.
    body: Option<BodyId>,
    /// The shape, which knows a body again in a new build that left it alone. Dropped with the panel.
    shape: Option<Shape>,
}

impl Origin {
    fn of(part: &Piece) -> Self {
        Self {
            source: Arc::downgrade(&part.source),
            body: match &part.id {
                PieceId::Instance(_) => None,
                PieceId::Body(body) => Some(body.clone()),
            },
            shape: Some(part.shape.clone()),
        }
    }

    fn same(&self, other: &Self) -> bool {
        (self.source.ptr_eq(&other.source) && self.body == other.body)
            || matches!((&self.shape, &other.shape), (Some(a), Some(b)) if a.is_same(b))
    }

    fn alive(&self) -> bool {
        self.source.strong_count() > 0
    }
}

/// A pair as its parts are placed.
#[derive(Debug, Clone)]
struct PairKey {
    origins: [Origin; 2],
    placements: [Isometry3<f64>; 2],
}

impl PairKey {
    fn of(a: &Piece, b: &Piece) -> Self {
        Self {
            origins: [Origin::of(a), Origin::of(b)],
            placements: [a.placement, b.placement],
        }
    }

    /// Whether `other` holds the same parts, either one first.
    fn same(&self, other: &Self) -> bool {
        let side = |i: usize, j: usize| {
            self.placements[i] == other.placements[j] && self.origins[i].same(&other.origins[j])
        };
        (side(0, 0) && side(1, 1)) || (side(0, 1) && side(1, 0))
    }

    fn alive(&self) -> bool {
        self.origins.iter().all(Origin::alive)
    }

    /// The same for keys that are [`Self::same`], to look them up by.
    fn hash(&self) -> [[u64; 3]; 2] {
        let mut places = self
            .placements
            .map(|p| <[f64; 3]>::from(p.translation.vector).map(f64::to_bits));
        places.sort_unstable();
        places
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

/// The overlaps earlier checks found, which a later check reuses while the parts stay the same.
#[derive(Debug, Clone, Default)]
pub struct Kept {
    compared: Vec<Compared>,
    /// Those of bodies, since a model keeps its own.
    boxes: Vec<(Origin, Option<Bounds>)>,
    comparing: Comparisons,
}

impl Kept {
    /// Lets go of the shapes, so a model that goes takes them along. What was found stays known while it lives.
    pub fn release(&mut self) {
        self.compared.retain(|c| c.key.alive());
        self.boxes.retain(|(origin, _)| origin.alive());
        let boxes = self.boxes.iter_mut().map(|(origin, _)| origin);
        let compared = self.compared.iter_mut().flat_map(|c| &mut c.key.origins);
        for origin in boxes.chain(compared) {
            origin.shape = None;
        }
    }

    /// The box of `part` in its own frame, found once per shape.
    fn local_box(&mut self, part: &Piece) -> Option<Bounds> {
        if let PieceId::Instance(_) = part.id {
            return part.source.enclosing_box();
        }
        let own = Origin::of(part);
        if let Some((_, local)) = self.boxes.iter().find(|(origin, _)| origin.same(&own)) {
            return *local;
        }
        let local = part.shape.enclosing_box();
        self.boxes.retain(|(origin, _)| origin.alive());
        self.boxes.truncate(KEPT_BOXES - 1);
        self.boxes.insert(0, (own, local));
        local
    }
}

/// `compared` by [`PairKey::hash`].
fn by_place(compared: &[Compared]) -> HashMap<[[u64; 3]; 2], Vec<&Compared>> {
    let mut known: HashMap<_, Vec<&Compared>> = HashMap::new();
    for one in compared {
        known.entry(one.key.hash()).or_default().push(one);
    }
    known
}

/// One pair of a check.
#[derive(Debug, Clone)]
pub struct Pair {
    pub parts: [PieceId; 2],
    /// `None` until compared.
    pub overlap: Option<Overlap>,
}

/// A check of parts against each other, whose pairs a thread compares one at a time.
#[derive(Debug)]
pub struct Check {
    parts: Vec<Piece>,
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
    /// whose boxes stay `reach` millimeters apart are left out without a comparison, and
    /// pairs `kept` holds keep their overlap.
    #[must_use]
    pub fn new(parts: Vec<Piece>, against: Option<&PieceId>, reach: f64, kept: &mut Kept) -> Self {
        let boxes: Vec<Option<Bounds>> = parts
            .iter()
            .map(|part| Some(placed_bounds(kept.local_box(part)?, &part.placement)))
            .collect();
        let pairs: Vec<(usize, usize)> = near_pairs(&boxes, reach.max(CONTACT_TOLERANCE))
            .into_iter()
            .filter(|&(a, b)| against.is_none_or(|id| parts[a].id == *id || parts[b].id == *id))
            .collect();
        let known = by_place(&kept.compared);
        let overlaps: Vec<Option<Overlap>> = pairs
            .iter()
            .map(|&(a, b)| {
                let key = PairKey::of(&parts[a], &parts[b]);
                known
                    .get(&key.hash())?
                    .iter()
                    .find(|c| c.key.same(&key))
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
    fn compare_once(&self, a: &Piece, b: &Piece) -> Overlap {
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

    /// Whether what compared a pair broke down, so another check can still find what it shares.
    #[must_use]
    pub fn broke_down(&self) -> bool {
        self.overlaps()
            .iter()
            .any(|overlap| matches!(overlap, Some(Overlap::BrokeDown)))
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
    pub fn parts(&self) -> &[Piece] {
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
                parts: [self.parts[a].id.clone(), self.parts[b].id.clone()],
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
                    overlap: overlap.filter(|o| !matches!(o, Overlap::BrokeDown))?,
                })
            })
            .collect();
        let mut older = std::mem::take(&mut kept.compared);
        let known = by_place(&compared);
        older.retain(|old| {
            let again = known.get(&old.key.hash());
            old.key.alive() && !again.is_some_and(|new| new.iter().any(|n| n.key.same(&old.key)))
        });
        older.truncate(KEPT_PAIRS.saturating_sub(compared.len()));
        compared.extend(older);
        kept.compared = compared;
    }
}

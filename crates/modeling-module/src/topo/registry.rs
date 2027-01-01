//! Bookkeeping that maps semantic names to live subshapes during a walk.

use super::name::{
    sort_by_fingerprint, sort_parents, untwined_parents, Fingerprint, GeometryKey, NameTag,
    RefSelector, SubshapeKind, TopoName, TopoRef, NOISE,
};
use super::place::{cylinder_side, edge_sides, lie_on_one, Place, Side};
use super::split_pieces::{SplitPiece, SplitPieces};
use nalgebra::Point3;
use occara::shape::{CurveType, Edge, Face, Shape, ShapeCopy, ShapeHistory, SurfaceType};
use sketch_solver::math;
use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use uuid::Uuid;

/// Maps semantic [`TopoName`]s to live subshapes of the model being built.
///
/// Clones share their tables until one of them changes, and their names after that, since the
/// walk cache keeps a clone for each step of a part.
#[derive(Debug, Clone, Default)]
pub struct NameRegistry {
    entries: Arc<Vec<Entry>>,
    /// Position in `entries` of each name.
    by_name: Arc<HashMap<Arc<TopoName>, usize>>,
    /// Positions in `entries` of the names holding a live subshape, by its identity hash.
    by_shape: Arc<HashMap<u64, Vec<usize>>>,
    counted: Arc<Counted>,
    /// The steps whose lost names may be repaired, `None` for every step.
    repairable: Option<HashSet<Uuid>>,
    /// Gathered from `entries` when first asked for.
    gathered: OnceLock<Box<Gathered>>,
    /// The loft steps, whose sides carry numbers that a changed section can hand to another side.
    lofts: BTreeSet<Uuid>,
    /// The Import steps that lack bodies of their file, as it is damaged, each with the numbers of
    /// the bodies it brings in.
    damaged: BTreeMap<Uuid, BTreeSet<u32>>,
    /// The pieces of the Splits so far.
    split_pieces: SplitPieces,
    repairs: Repairs,
}

#[derive(Debug, Clone, Default)]
struct Gathered {
    /// Positions in the entries by [`TopoName::without_order`].
    alike: HashMap<TopoName, Vec<usize>>,
    /// See [`NameRegistry::holes`].
    holes: HashMap<Uuid, BTreeMap<u32, [f64; 3]>>,
}

/// What the repairs since the names last changed found, as a build asks for each several times.
/// Boxed on first use, as registries are cloned and moved often.
#[derive(Default)]
struct Repairs(OnceLock<Box<RepairCache>>);

#[derive(Default)]
struct RepairCache {
    edge_faces: OnceLock<EdgeFaces>,
    /// Where the subshapes of each [`SubshapeKind`] lie in `entries`, each once.
    kinds: [OnceLock<Vec<[usize; 2]>>; 3],
    /// The vertices of each neighbor a lost reference stored, as many share a large face.
    vertices: Mutex<HashMap<TopoName, Arc<Indexed>>>,
    found: Mutex<HashMap<TopoRef, Found>>,
}

/// Where in `entries` a lost reference was found again, as the positions of each name and of its subshape.
type Found = (Vec<[usize; 2]>, FoundBy);

impl Repairs {
    fn cache(&self) -> &RepairCache {
        self.0.get_or_init(Box::default)
    }
}

impl Clone for Repairs {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for Repairs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Repairs").finish_non_exhaustive()
    }
}

/// The circle that took the place of a rounded or chamfered one, see [`NameRegistry::rounded_rim`].
#[derive(Debug, Clone, Copy)]
pub struct RoundedRim<'a> {
    /// Around the center of the old circle, in its plane.
    pub circle: &'a Shape,
    /// The rounded or chamfered face, between `circle` and the wall the old circle bounded.
    pub face: &'a Shape,
}

/// A name with the live subshapes it resolves to. The registry after a step shares both with the
/// one before it where the step left them alone.
pub(crate) type Entry = (Arc<TopoName>, Arc<[LiveSubshape]>);

/// What the names in `entries` say about their order, shared by its clones like the tables.
#[derive(Debug, Clone, Default)]
struct Counted {
    /// Positions in `entries` of the names holding a later twin, see [`super::name::LATER_TWIN`],
    /// by the name each had before.
    later: HashMap<TopoName, Vec<usize>>,
    /// See [`NameRegistry::positions`], empty until asked for since the entries changed.
    positions: OnceLock<Vec<usize>>,
}

impl Counted {
    fn add_later(&mut self, name: &TopoName, index: usize) {
        let before = name.before_later_twins();
        self.later.entry(before).or_default().push(index);
    }
}

/// The names after a step without their lookups, which take more room than what two steps don't
/// share and are quickly made again.
#[derive(Debug, Clone)]
pub(crate) struct StoredNames(NameRegistry);

impl StoredNames {
    pub(crate) fn of(names: &NameRegistry) -> Self {
        Self(NameRegistry {
            entries: Arc::clone(&names.entries),
            repairable: names.repairable.clone(),
            lofts: names.lofts.clone(),
            damaged: names.damaged.clone(),
            split_pieces: names.split_pieces.clone(),
            by_name: Arc::default(),
            by_shape: Arc::default(),
            counted: Arc::default(),
            gathered: OnceLock::default(),
            repairs: Repairs::default(),
        })
    }

    pub(crate) fn names(&self) -> NameRegistry {
        let mut names = self.0.clone();
        names.reindex();
        names
    }

    /// The names without their lookups, for [`NameRegistry::apply_history`], which makes them. No
    /// name resolves before that.
    pub(crate) fn names_to_apply(&self) -> NameRegistry {
        self.0.clone()
    }
}

/// One live B-Rep subshape a semantic name currently resolves to.
#[derive(Debug, Clone)]
pub struct LiveSubshape {
    pub shape: Shape,
    pub fingerprint: Fingerprint,
}

impl NameRegistry {
    #[must_use]
    pub fn resolve(&self, name: &TopoName) -> &[LiveSubshape] {
        self.by_name
            .get(name)
            .map_or(&[], |&index| &*self.entries[index].1)
    }

    /// The first name, in registration order, holding `sub`.
    #[must_use]
    pub fn name_of(&self, sub: &Shape) -> Option<&TopoName> {
        self.live_of(sub).map(|(name, _)| name)
    }

    /// Where [`Self::name_of`] stands in registration order.
    pub(crate) fn place_of(&self, sub: &Shape) -> Option<usize> {
        self.by_name.get(self.name_of(sub)?).copied()
    }

    /// The name [`Self::name_of`] gives `sub`, with the fingerprint registered for `sub`.
    #[must_use]
    pub fn live_of(&self, sub: &Shape) -> Option<(&TopoName, Fingerprint)> {
        self.by_shape
            .get(&sub.identity_hash())?
            .iter()
            .filter_map(|&index| {
                let (name, live) = &self.entries[index];
                let held = live.iter().find(|s| s.shape.is_same(sub))?;
                Some((index, name, held.fingerprint))
            })
            .min_by_key(|(index, ..)| *index)
            .map(|(_, name, fingerprint)| (name.as_ref(), fingerprint))
    }

    /// Every name holding `sub`, in registration order.
    #[must_use]
    pub fn names_of(&self, sub: &Shape) -> Vec<&TopoName> {
        let holders = self.by_shape.get(&sub.identity_hash());
        let mut holders = holders.cloned().unwrap_or_default();
        holders.sort_unstable();
        holders
            .into_iter()
            .map(|index| &self.entries[index])
            .filter(|(_, live)| live.iter().any(|s| s.shape.is_same(sub)))
            .map(|(name, _)| name.as_ref())
            .collect()
    }

    /// The faces whose common axis `r` reads: the strips a thread left of the piece of the wall `r` means,
    /// else the face `r` resolves to.
    #[must_use]
    pub fn faces_around_axis(&self, r: &TopoRef) -> Vec<Face> {
        let runs = self.wall_runs(&r.name);
        if runs.iter().all(|run| run.thread.is_empty()) {
            let nearest = self.resolve_nearest(r).and_then(Shape::as_face);
            return nearest.into_iter().collect();
        }
        let [x, y, z] = r.fingerprint.centroid;
        let picked = Point3::new(x, y, z);
        let ranked = runs.into_iter().map(|run| {
            let faces = run.strips.iter().chain(&run.thread);
            let faces: Vec<Shape> = faces.map(Shape::from_face).collect();
            let beside = r.adjacency.iter().filter(|name| {
                let live = self.resolve_or_twins(name);
                live.iter()
                    .any(|l| faces.iter().any(|face| touches(face, &l.shape)))
            });
            let middle = crate::snap::axis_around(&run.strips);
            let off = middle.map_or(f64::INFINITY, |(at, _)| (at - picked).norm());
            (beside.count(), off, run.strips)
        });
        let nearest = ranked.min_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1)));
        nearest.map_or_else(Vec::new, |(_, _, strips)| strips)
    }

    /// The faces of the wall `name`, those one thread runs between together, whatever later steps cut the wall into.
    #[must_use]
    pub fn wall_runs(&self, name: &TopoName) -> Vec<WallRun> {
        let live = self.resolve_or_twins(name);
        let strips: Vec<Face> = live.iter().filter_map(|l| l.shape.as_face()).collect();
        let walls: HashSet<&TopoName> = strips
            .iter()
            .flat_map(|face| self.names_of(&Shape::from_face(face)))
            .collect();
        let cut = self
            .entries
            .iter()
            .filter(|(name, _)| walls.iter().any(|wall| name.is_cut_into(wall)))
            .flat_map(|(_, live)| live.iter().filter_map(|l| l.shape.as_face()));
        let mut runs: Vec<WallRun> = strips
            .into_iter()
            .map(|strip| WallRun {
                edges: edges_of(&strip),
                strips: vec![strip],
                thread: Vec::new(),
            })
            .collect();
        for face in cut {
            let mut joined = WallRun {
                edges: edges_of(&face),
                strips: Vec::new(),
                thread: vec![face],
            };
            let (touching, others): (Vec<_>, Vec<_>) = runs
                .into_iter()
                .partition(|run| !run.edges.is_disjoint(&joined.edges));
            for run in touching {
                joined.edges.extend(run.edges);
                joined.strips.extend(run.strips);
                joined.thread.extend(run.thread);
            }
            runs = others;
            runs.push(joined);
        }
        runs.retain(|run| !run.strips.is_empty());
        runs
    }

    /// Registers a subshape created by the current step. Ignores duplicates under
    /// the same semantic name so callers can over-report safely.
    pub fn insert(&mut self, name: TopoName, sub: Shape) {
        let live = LiveSubshape {
            fingerprint: Self::fingerprint(&sub),
            shape: sub,
        };
        self.insert_live(name, live);
    }

    pub(crate) fn insert_live(&mut self, name: TopoName, live: LiveSubshape) {
        self.gathered.take();
        self.repairs = Repairs::default();
        let hash = live.shape.identity_hash();
        let index = if let Some(&index) = self.by_name.get(&name) {
            if self
                .resolve(&name)
                .iter()
                .any(|s| s.shape.is_same(&live.shape))
            {
                return;
            }
            let held = &mut Arc::make_mut(&mut self.entries)[index].1;
            *held = held.iter().cloned().chain([live]).collect();
            index
        } else {
            let index = self.entries.len();
            let counted = Arc::make_mut(&mut self.counted);
            if name.holds_later_twin() {
                counted.add_later(&name, index);
            }
            counted.positions.take();
            let name = Arc::new(name);
            Arc::make_mut(&mut self.by_name).insert(Arc::clone(&name), index);
            Arc::make_mut(&mut self.entries).push((name, Arc::new([live])));
            index
        };
        let holders = Arc::make_mut(&mut self.by_shape).entry(hash).or_default();
        if !holders.contains(&index) {
            holders.push(index);
        }
    }

    /// Every name with its live subshapes, in registration order.
    pub fn named(&self) -> impl Iterator<Item = (&TopoName, &[LiveSubshape])> {
        self.entries
            .iter()
            .map(|(name, live)| (name.as_ref(), &**live))
    }

    /// How many names it holds.
    #[must_use]
    pub fn count(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// An empty registry that knows the same lofts, damaged files and pieces of Splits, for names copied over from this one.
    #[must_use]
    pub fn emptied(&self) -> Self {
        Self {
            lofts: self.lofts.clone(),
            damaged: self.damaged.clone(),
            split_pieces: self.split_pieces.clone(),
            ..Self::default()
        }
    }

    /// The loft steps among those that made the named subshapes.
    pub(crate) const fn lofts(&self) -> &BTreeSet<Uuid> {
        &self.lofts
    }

    /// Notes that `step` is a loft, whose numbered sides [`Self::found_by_fingerprint`] looks at closer.
    pub(crate) fn note_loft(&mut self, step: Uuid) {
        self.lofts.insert(step);
    }

    /// The damaged files of this model, see [`Self::note_damaged`].
    pub(crate) const fn damaged(&self) -> &BTreeMap<Uuid, BTreeSet<u32>> {
        &self.damaged
    }

    /// Notes that `step` imports a damaged file and brings in only the bodies of these numbers. A
    /// pick on another one is lost, as nothing says that what lies there now is the same.
    pub(crate) fn note_damaged(&mut self, step: Uuid, bodies: BTreeSet<u32>) {
        self.damaged.insert(step, bodies);
    }

    /// Knows the damaged files `damaged` of another registry.
    #[must_use]
    pub(crate) fn with_damaged(mut self, damaged: BTreeMap<Uuid, BTreeSet<u32>>) -> Self {
        self.damaged = damaged;
        self
    }

    /// Whether `name` is of a body a damaged file left out, or comes from one.
    fn is_left_out(&self, name: &TopoName) -> bool {
        name.names().any(|name| match name.tag {
            NameTag::Imported { body, .. } => {
                (self.damaged.get(&name.step)).is_some_and(|brought_in| !brought_in.contains(&body))
            }
            _ => false,
        })
    }

    /// Notes the lofts and damaged files `other` knows, whose names are copied into this one.
    pub(crate) fn note_steps_of(&mut self, other: &Self) {
        self.lofts.extend(&other.lofts);
        self.damaged.extend(other.damaged.clone());
    }

    /// A registry of `entries`, `lofts` being the loft steps among those that made them.
    pub(crate) fn from_entries(entries: Vec<Entry>, lofts: BTreeSet<Uuid>) -> Self {
        let mut registry = Self {
            entries: Arc::new(entries),
            lofts,
            ..Self::default()
        };
        registry.reindex();
        registry
    }

    /// Rebuilds the lookups after `entries` changed as a whole.
    fn reindex(&mut self) {
        self.gathered.take();
        self.repairs = Repairs::default();
        let mut by_name = HashMap::with_capacity(self.entries.len());
        let mut by_shape: HashMap<u64, Vec<usize>> = HashMap::new();
        let mut counted = Counted::default();
        for (index, (name, live)) in self.entries.iter().enumerate() {
            by_name.entry(Arc::clone(name)).or_insert(index);
            if name.holds_later_twin() {
                counted.add_later(name, index);
            }
            for sub in live.iter() {
                let holders = by_shape.entry(sub.shape.identity_hash()).or_default();
                if !holders.contains(&index) {
                    holders.push(index);
                }
            }
        }
        self.by_name = Arc::new(by_name);
        self.by_shape = Arc::new(by_shape);
        self.counted = Arc::new(counted);
    }

    /// Registration position of each entry, the twins of one shared name at
    /// the first one's, so positions count as before twins had names of their
    /// own. A later twin had an entry of its own then too.
    fn positions(&self) -> &[usize] {
        self.counted
            .positions
            .get_or_init(|| self.count_positions())
    }

    fn count_positions(&self) -> Vec<usize> {
        let mut positions = Vec::with_capacity(self.entries.len());
        let mut shared: HashMap<TopoName, (usize, TopoName)> = HashMap::new();
        let mut entered: HashMap<TopoName, usize> = HashMap::new();
        let mut next = 0;
        for (name, _) in self.entries.iter() {
            let name = name.as_ref();
            let before = if self.counted.later.is_empty() {
                Cow::Borrowed(name)
            } else {
                Cow::Owned(name.before_later_twins())
            };
            if let Some(&position) = entered.get(&*before).filter(|_| !name.is_later_twin()) {
                positions.push(position);
                continue;
            }
            let mut twin_of = None;
            if before.holds_twin() {
                let untwined = before.untwined();
                twin_of = shared
                    .get(&untwined)
                    .filter(|(_, other)| *other != *before)
                    .map(|(position, _)| *position);
                if twin_of.is_none() {
                    shared.insert(untwined, (next, before.clone().into_owned()));
                }
            }
            let position = twin_of.unwrap_or(next);
            if twin_of.is_none() {
                next += 1;
            }
            if !self.counted.later.is_empty() {
                entered.entry(before.into_owned()).or_insert(position);
            }
            positions.push(position);
        }
        positions
    }

    /// Geometric snapshot of a subshape: centroid, area/length/0.0 and the
    /// geometry it lies on. The bounding box center, 0.0 and
    /// [`GeometryKey::Unknown`] when the kernel can't measure it.
    #[must_use]
    pub fn fingerprint(sub: &Shape) -> Fingerprint {
        let measured = match (sub.as_face(), sub.as_edge()) {
            (Some(face), _) => face
                .centroid_and_area()
                .zip(face.surface_type().map(surface_key)),
            (_, Some(edge)) => edge
                .centroid_and_length()
                .zip(edge.curve_type().map(curve_key)),
            _ => sub.as_vertex().map(|vertex| {
                let p = vertex.point();
                (([p.x(), p.y(), p.z()], 0.0), GeometryKey::Point)
            }),
        };
        measured.map_or_else(
            || Fingerprint {
                centroid: sub.bounding_box().map_or([0.0; 3], |(min, max)| {
                    std::array::from_fn(|i| f64::midpoint(min[i], max[i]))
                }),
                size: 0.0,
                geometry: GeometryKey::Unknown,
            },
            |((centroid, size), geometry)| Fingerprint {
                centroid,
                size,
                geometry,
            },
        )
    }

    /// Remaps every tracked name through one kernel operation without naming
    /// new topology, callers claim generated subshapes after.
    pub fn apply_history(&mut self, history: &(impl ShapeHistory + ?Sized), result: &Shape) {
        let in_result = ShapeMap::of([((), result.clone())]);
        let mut next: Vec<Entry> = Vec::with_capacity(self.entries.len());
        // A face holding several names is modified once per name, so each fragment is measured once.
        let mut measured = Measured::default();

        for (name, live_shapes) in self.entries.iter() {
            // Holds what is left once it is no longer all of `live_shapes`.
            let mut remapped: Option<Vec<LiveSubshape>> = None;
            let push = |remapped: &mut Vec<LiveSubshape>, live: LiveSubshape| {
                if remapped.iter().all(|x| !x.shape.is_same(&live.shape)) {
                    remapped.push(live);
                }
            };
            for (index, live) in live_shapes.iter().enumerate() {
                let modified = history.modified(&live.shape);
                // Fillet and chamfer builders call untouched edges and vertices deleted.
                if modified.is_empty() && in_result.get(&live.shape).is_some() {
                    if let Some(remapped) = &mut remapped {
                        push(remapped, live.clone());
                    }
                    continue;
                }
                let remapped = remapped.get_or_insert_with(|| live_shapes[..index].to_vec());
                if !modified.is_empty() && !history.is_deleted(&live.shape) {
                    // `RefSelector::Fragment` indexes into the deterministic order.
                    for frag in measured.sorted(modified) {
                        push(remapped, frag);
                    }
                }
            }
            let left = remapped.map_or_else(|| Arc::clone(live_shapes), Arc::from);
            if !left.is_empty() {
                next.push((Arc::clone(name), left));
            }
            // Generated topology (for example fillet faces) is claimed by the
            // caller via `generated`, not here, because the correct tag depends
            // on the operation.
        }

        self.entries = Arc::new(next);
        self.reindex();
    }

    /// Drops the subshapes that are not part of `model`.
    pub(crate) fn retain_in(&mut self, model: &Shape) {
        let in_model = ShapeMap::of([((), model.clone())]);
        let entries = Arc::make_mut(&mut self.entries);
        for (_, live) in &mut *entries {
            let held = |sub: &&LiveSubshape| in_model.get(&sub.shape).is_some();
            if !live.iter().all(|sub| held(&sub)) {
                *live = live.iter().filter(held).cloned().collect();
            }
        }
        entries.retain(|(_, live)| !live.is_empty());
        self.reindex();
    }

    /// Every live subshape a name resolves to.
    pub(crate) fn shapes(&self) -> impl Iterator<Item = &Shape> {
        self.entries
            .iter()
            .flat_map(|(_, live)| live.iter().map(|live| &live.shape))
    }

    /// Adds all entries of `other`, used when a feature merges freshly named
    /// topology into the model registry before a boolean remap.
    pub fn merge(&mut self, mut other: Self) {
        // Copies of a later twin and of the subshape that kept the shared name were named alike too.
        if !(self.counted.later.is_empty() && other.counted.later.is_empty()) {
            let steps: HashSet<Uuid> = other.entries.iter().map(|(name, _)| name.step).collect();
            let held = self
                .entries
                .iter()
                .filter(|(name, _)| steps.contains(&name.step))
                .map(|(name, _)| (name.before_later_twins(), 1))
                .collect();
            other.tell_apart_from(&held);
        }
        self.lofts.extend(other.lofts);
        self.damaged.extend(other.damaged);
        Arc::make_mut(&mut self.entries).extend(Arc::unwrap_or_clone(other.entries));
        self.reindex();
    }

    /// The names of the entries as they were before later twins had names of their own.
    pub(crate) fn shared_names(&self) -> impl Iterator<Item = TopoName> + '_ {
        self.entries
            .iter()
            .map(|(name, _)| name.before_later_twins())
    }

    /// Makes each name that is one of `used` a later twin, numbered by how often it was used.
    pub(crate) fn tell_apart_from(&mut self, used: &HashMap<TopoName, u32>) {
        for (name, _) in Arc::make_mut(&mut self.entries) {
            if name.is_later_twin() {
                continue;
            }
            if let Some(times) = used.get(&name.before_later_twins()) {
                *name = Arc::new(TopoName::clone(name).later_twin(*times));
            }
        }
        self.reindex();
    }

    /// Registers the image `copy` gives of every subshape of `solid` that `of` names, under what
    /// `rename` makes of each of its names.
    pub(crate) fn insert_images(
        &mut self,
        of: &Self,
        solid: &Shape,
        copy: &ShapeCopy,
        rename: impl Fn(&TopoName) -> TopoName,
    ) {
        let in_solid = ShapeMap::of([((), solid.clone())]);
        for (name, live) in of.entries.iter() {
            for sub in live.iter().filter(|sub| in_solid.get(&sub.shape).is_some()) {
                if let Some(shape) = copy.image(&sub.shape) {
                    let fingerprint = sub.fingerprint;
                    self.insert_live(rename(name), LiveSubshape { shape, fingerprint });
                }
            }
        }
    }

    /// Adds the subshapes of `other`, to those of the same name where there are any.
    pub(crate) fn absorb(&mut self, other: Self) {
        for (name, live) in Arc::unwrap_or_clone(other.entries) {
            for live in live.iter().cloned() {
                self.insert_live(TopoName::clone(&name), live);
            }
        }
    }

    /// Registration positions of the names on the faces of `solid`, sorted.
    /// Names register in timeline order, so comparing these orders solids by
    /// their oldest names, which later features on one solid leave alone.
    pub(crate) fn rank(&self, solid: &Shape) -> Vec<usize> {
        let positions = self.positions();
        let mut rank: Vec<usize> = self
            .held_by(solid)
            .into_iter()
            .map(|index| positions[index])
            .collect();
        rank.sort_unstable();
        rank.dedup();
        rank
    }

    /// The names of [`Self::rank`] with their positions, as `solid` held them before
    /// [`Self::separate_solids`] ran for `step`.
    pub(crate) fn ranked_before(&self, step: Uuid, solid: &Shape) -> Vec<(usize, &TopoName)> {
        let positions = self.positions();
        let mut ranked: Vec<(usize, &TopoName)> = self
            .held_by(solid)
            .into_iter()
            .map(|index| {
                let (name, _) = &self.entries[index];
                let shared = name
                    .parents
                    .first()
                    .filter(|_| name.step == step && matches!(name.tag, NameTag::SplitPiece { .. }))
                    .and_then(|shared| self.by_name.get(shared));
                let index = shared.copied().unwrap_or(index);
                (positions[index], self.entries[index].0.as_ref())
            })
            .collect();
        ranked.sort_unstable_by_key(|(position, _)| *position);
        ranked.dedup_by_key(|(position, _)| *position);
        ranked
    }

    /// Positions in `entries` of the names on the faces of `solid`.
    fn held_by(&self, solid: &Shape) -> Vec<usize> {
        solid
            .faces()
            .flat_map(|f| {
                let face = Shape::from_face(&f);
                self.by_shape
                    .get(&face.identity_hash())
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(move |&index| {
                        self.entries[index].1.iter().any(|s| s.shape.is_same(&face))
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Renames the subshapes of every name that lie on other solids of
    /// `model` than its first one by [`Self::rank`], so no name spans two solids.
    pub(crate) fn separate_solids(&mut self, step: Uuid, model: &Shape) {
        let mut solids: Vec<(Vec<usize>, Shape)> = model
            .solids()
            .into_iter()
            .map(|solid| (self.rank(&solid), solid))
            .collect();
        if solids.len() < 2 {
            return;
        }
        solids.sort_by(|(a, _), (b, _)| a.cmp(b));
        let contents = ShapeMap::of(solids.iter().map(|(_, solid)| solid.clone()).enumerate());
        let solid_of = |sub: &LiveSubshape| contents.get(&sub.shape);
        let positions = self.positions().to_vec();
        let mut on_solids: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut placed: Vec<Vec<(Option<usize>, LiveSubshape)>> = Vec::new();
        let entries = Arc::make_mut(&mut self.entries);
        for ((_, live), position) in entries.iter().zip(&positions) {
            let on: Vec<(Option<usize>, LiveSubshape)> =
                live.iter().map(|l| (solid_of(l), l.clone())).collect();
            let solids = on_solids.entry(*position).or_default();
            solids.extend(on.iter().filter_map(|(s, _)| *s));
            solids.sort_unstable();
            solids.dedup();
            placed.push(on);
        }
        let mut pieces = Vec::new();
        for (((name, live), position), mut on) in entries.iter_mut().zip(&positions).zip(placed) {
            // Twins of one shared name number their pieces by the solids of all of them.
            for (index, solid) in (1..).zip(on_solids[position].iter().skip(1)) {
                let (split, rest) = on.into_iter().partition(|(s, _)| *s == Some(*solid));
                on = rest;
                if split.is_empty() {
                    continue;
                }
                pieces.push((
                    Arc::new(TopoName {
                        step,
                        kind: name.kind,
                        tag: NameTag::SplitPiece { index },
                        parents: vec![name.as_ref().clone()],
                    }),
                    split.into_iter().map(|(_, l)| l).collect::<Arc<[_]>>(),
                ));
            }
            if on.len() < live.len() {
                *live = on.into_iter().map(|(_, l)| l).collect();
            }
        }
        entries.extend(pieces);
        self.reindex();
    }

    /// The named faces around each subshape of `model`.
    #[must_use]
    pub fn neighbors(&self, model: &Shape) -> Neighbors<'_> {
        self.around(Arc::new(Surroundings::of(model)))
    }

    /// The named faces around each subshape of the model `surroundings` was made of.
    pub(crate) const fn around(&self, surroundings: Arc<Surroundings>) -> Neighbors<'_> {
        Neighbors {
            names: self,
            surroundings,
        }
    }

    /// A reference to `sub` of `model` with its name, fingerprint and neighbors, if it has a name.
    #[must_use]
    pub fn reference(&self, sub: &Shape, model: &Shape) -> Option<TopoRef> {
        self.neighbors(model).reference(sub)
    }

    /// Gives every named face the orientation it has in `model`, so plane
    /// normals point out of the solid as they do for faces picked in the viewport.
    pub(crate) fn orient_faces(&mut self, model: &Shape) {
        self.repairs = Repairs::default();
        let faces = Indexed::of(model, SubshapeKind::Face);
        let reversed = |s: &Shape| s.as_face().is_some_and(|f| f.is_reversed());
        for (_, held) in Arc::make_mut(&mut self.entries) {
            for at in 0..held.len() {
                let Some(index) = faces.find(&held[at].shape) else {
                    continue;
                };
                let in_model = &faces.shapes[index];
                if reversed(in_model) != reversed(&held[at].shape) {
                    let live = &mut Arc::make_mut(held)[at];
                    live.shape = in_model.clone();
                    if let GeometryKey::Plane { normal } = &mut live.fingerprint.geometry {
                        *normal = normal.map(|c| -c);
                    }
                }
            }
        }
    }

    /// Names every face, then edge, then vertex of `model` no step named, after their neighbors.
    pub fn name_unnamed(&mut self, step: Uuid, model: &Shape) {
        let faces = Indexed::of(model, SubshapeKind::Face);
        let edges = Indexed::of(model, SubshapeKind::Edge);
        let mut edge_faces: Vec<Vec<usize>> = vec![Vec::new(); edges.shapes.len()];
        let mut face_edges: Vec<Vec<usize>> = vec![Vec::new(); faces.shapes.len()];
        for (face, shape) in faces.shapes.iter().enumerate() {
            for edge in shape.edges() {
                if let Some(e) = edges.find(&Shape::from_edge(&edge)) {
                    edge_faces[e].push(face);
                    face_edges[face].push(e);
                }
            }
        }
        let face_names: Vec<Option<TopoName>> = faces
            .shapes
            .iter()
            .map(|f| self.name_of(f).cloned())
            .collect();
        let mut unnamed_faces = Vec::new();
        for (face, shape) in faces.shapes.iter().enumerate() {
            if face_names[face].is_some() {
                continue;
            }
            let mut parents: Vec<TopoName> = face_edges[face]
                .iter()
                .flat_map(|&e| &edge_faces[e])
                .filter(|&&other| other != face)
                .filter_map(|&other| face_names[other].clone())
                .collect();
            sort_parents(&mut parents);
            unnamed_faces.push((shape.clone(), parents));
        }
        self.insert_fallbacks(step, SubshapeKind::Face, unnamed_faces, |index| {
            NameTag::FaceAmong { index }
        });

        let mut unnamed_edges = Vec::new();
        for (edge, shape) in edges.shapes.iter().enumerate() {
            if self.name_of(shape).is_some() {
                continue;
            }
            let mut around = edge_faces[edge].clone();
            around.dedup();
            if let [face] = around.as_slice() {
                around.push(*face);
            }
            let mut parents: Vec<TopoName> = around
                .iter()
                .filter_map(|&face| self.name_of(&faces.shapes[face]).cloned())
                .collect();
            parents.sort_unstable();
            unnamed_edges.push((shape.clone(), parents));
        }
        self.insert_fallbacks(step, SubshapeKind::Edge, unnamed_edges, |index| {
            NameTag::EdgeBetween { index }
        });

        let vertices = Indexed::of(model, SubshapeKind::Vertex);
        let mut vertex_edges: Vec<Vec<TopoName>> = vec![Vec::new(); vertices.shapes.len()];
        for edge in &edges.shapes {
            let Some(name) = self.name_of(edge).cloned() else {
                continue;
            };
            for vertex in edge.vertices() {
                if let Some(v) = vertices.find(&Shape::from_vertex(&vertex)) {
                    vertex_edges[v].push(name.clone());
                }
            }
        }
        let mut unnamed_vertices = Vec::new();
        for (shape, mut parents) in vertices.shapes.into_iter().zip(vertex_edges) {
            if self.name_of(&shape).is_some() {
                continue;
            }
            sort_parents(&mut parents);
            unnamed_vertices.push((shape, parents));
        }
        self.insert_fallbacks(step, SubshapeKind::Vertex, unnamed_vertices, |index| {
            NameTag::VertexOf { index }
        });
    }

    /// Names each subshape after its parents, numbering those whose parents untwine alike in fingerprint order.
    fn insert_fallbacks(
        &mut self,
        step: Uuid,
        kind: SubshapeKind,
        unnamed: Vec<(Shape, Vec<TopoName>)>,
        tag: impl Fn(u32) -> NameTag,
    ) {
        let unnamed: Vec<(LiveSubshape, Vec<TopoName>)> = unnamed
            .into_iter()
            .map(|(shape, parents)| {
                let live = LiveSubshape {
                    fingerprint: Self::fingerprint(&shape),
                    shape,
                };
                (live, parents)
            })
            .collect();
        let unnamed = sort_by_fingerprint(unnamed, |(live, _)| live.fingerprint);
        let mut seen: HashMap<Vec<TopoName>, u32> = HashMap::new();
        for (live, parents) in unnamed {
            let index = seen.entry(untwined_parents(&parents)).or_default();
            self.insert_live(
                TopoName {
                    step,
                    kind,
                    tag: tag(*index),
                    parents,
                },
                live,
            );
            *index += 1;
        }
    }

    /// Resolves a user reference: exact semantic name first, then selector/adjacency,
    /// then nearest fingerprint repair of the same kind.
    ///
    /// Returns an empty vector on ambiguity or no acceptable candidate, callers
    /// turn that into a step error rather than picking arbitrarily.
    #[must_use]
    pub fn resolve_all(&self, r: &TopoRef) -> Vec<&Shape> {
        self.resolution(r).0
    }

    /// Whether `r` resolves by its fingerprint to another subshape than its name, index or neighbors pick, or with its name gone,
    /// or by a number on a loft that may have gone to another side since, or only by a number a Split gave, without its fingerprint.
    #[must_use]
    pub fn found_by_fingerprint(&self, r: &TopoRef) -> bool {
        self.found_by(r) == FoundBy::Fingerprint
    }

    /// A hole's center number can pass to the next hole when a point is removed. Only
    /// warn when one other wall of the same section still matches the pick exactly.
    pub(crate) fn changed_hole_wall(&self, pick: &TopoRef) -> bool {
        let wall = pick.name.whole();
        let NameTag::HoleWall { center, section } = wall.tag else {
            return false;
        };
        let [named] = self.resolve(&pick.name) else {
            return false;
        };
        if named.fingerprint.matches(&pick.fingerprint) {
            return false;
        }
        let another = |name: &TopoName| {
            let other = name.whole();
            other.step == wall.step
                && matches!(other.tag, NameTag::HoleWall { center: n, section: s }
                    if n != center && s == section)
        };
        self.entries
            .iter()
            .filter(|(name, _)| another(name))
            .flat_map(|(_, live)| live.iter())
            .filter(|live| live.fingerprint.matches(&pick.fingerprint))
            .take(2)
            .count()
            == 1
    }

    /// What picks the subshape `r` resolves to.
    pub(crate) fn found_by(&self, r: &TopoRef) -> FoundBy {
        self.resolution(r).1
    }

    /// What `r` resolves to, and what found it.
    fn resolution(&self, r: &TopoRef) -> (Vec<&Shape>, FoundBy) {
        let live = self.resolve_or_twins(&r.name);
        if live.is_empty() {
            let (repaired, by) = self.repair(r);
            let by = if repaired.is_empty() {
                FoundBy::Name
            } else {
                by
            };
            return (repaired, by);
        }
        let chosen = match r.selector {
            RefSelector::All => {
                let all = live.iter().map(|l| &l.shape).collect();
                return (all, FoundBy::Name);
            }
            RefSelector::Fragment { index } => sort_by_fingerprint(live.clone(), |l| l.fingerprint)
                .get(index as usize)
                .map(|l| &l.shape),
            RefSelector::Single | RefSelector::Near(_) => {
                if let [only] = live.as_slice() {
                    Some(&only.shape)
                } else {
                    let scores: Vec<usize> = live
                        .iter()
                        .map(|c| self.adjacency_score(&c.shape, &r.adjacency))
                        .collect();
                    let max = scores.iter().copied().max().unwrap_or(0);
                    let best: Vec<&LiveSubshape> = live
                        .iter()
                        .zip(&scores)
                        .filter(|(_, s)| **s == max)
                        .map(|(l, _)| *l)
                        .collect();
                    if let [only] = best.as_slice() {
                        Some(&only.shape)
                    } else {
                        pick_by_fingerprint(&best, &r.fingerprint).map(|l| &l.shape)
                    }
                }
            }
        };
        let chosen_matches = live.iter().any(|l| {
            l.fingerprint.matches(&r.fingerprint) && chosen.is_some_and(|c| c.is_same(&l.shape))
        });
        let by_split = r.name.numbered_by_split();
        let renumbered = (r.name.holds_order_index()
            || by_split
            || matches!(r.selector, RefSelector::Fragment { .. }))
            && !chosen_matches;
        let matching = renumbered
            .then(|| self.matching_alike(&r.name, &r.fingerprint))
            .flatten();
        if let Some(found) = matching {
            let moved = chosen.is_none_or(|c| !c.is_same(&found.shape));
            let by = if moved {
                FoundBy::Fingerprint
            } else {
                FoundBy::Name
            };
            return (vec![&found.shape], by);
        }
        chosen
            .filter(|_| !chosen_matches)
            .and_then(|chosen| self.other_piece(r, chosen))
            .map_or_else(
                || {
                    // The piece may have moved on with the number, which nothing but the user can tell.
                    let doubted = chosen.is_some_and(|c| by_split || self.numbered_anew(c, r))
                        && !chosen_matches;
                    let by = if doubted {
                        FoundBy::Fingerprint
                    } else {
                        FoundBy::Name
                    };
                    (chosen.into_iter().collect(), by)
                },
                |(found, by)| (vec![found], by),
            )
    }

    /// What `r` resolves to when its name is still there but on another piece or twin than the one picked.
    #[must_use]
    pub fn found_beside_name(&self, r: &TopoRef) -> Option<&Shape> {
        if self.resolve_or_twins(&r.name).is_empty() {
            return None;
        }
        let (found, by) = self.resolution(r);
        found.into_iter().next().filter(|_| by != FoundBy::Name)
    }

    /// What `r` was picked as when `chosen`, which has its name but not its fingerprint, is another
    /// piece of the same cut subshape or another twin: those trade names when the order they are
    /// numbered in changes, like after a curve was drawn again.
    ///
    /// The one with the fingerprint, unless `chosen` touches every stored neighbor and that one
    /// doesn't. Else the one touching every stored neighbor that `chosen` touches and the most
    /// others, or `chosen` when several do. Also `chosen` when a neighbor is gone that may have told
    /// them apart, unless `chosen` is clearly the nearest to the fingerprint.
    fn other_piece<'a>(&'a self, r: &TopoRef, chosen: &'a Shape) -> Option<(&'a Shape, FoundBy)> {
        let mut others: Vec<&LiveSubshape> = Vec::new();
        for live in self
            .entries
            .iter()
            .filter(|(name, _)| name.alike_but_pieces(&r.name))
            .flat_map(|(_, live)| live.iter())
        {
            if !live.shape.is_same(chosen) && others.iter().all(|o| !o.shape.is_same(&live.shape)) {
                others.push(live);
            }
        }
        if others.is_empty() {
            return None;
        }
        let (touched, by_chosen, gone) = self.touched_neighbors(r, &others, chosen);
        let every = |touched: &[bool]| touched.iter().all(|touched| *touched);
        let mut matching = others
            .iter()
            .zip(&touched)
            .filter(|(o, _)| o.fingerprint.matches(&r.fingerprint));
        if let (Some((only, touched)), None) = (matching.next(), matching.next()) {
            // Another piece moved to where the picked one was.
            return Some(if every(&by_chosen) && !every(touched) {
                (chosen, FoundBy::Neighbors)
            } else {
                (&only.shape, FoundBy::Fingerprint)
            });
        }
        let count = |touched: &[bool]| touched.iter().filter(|touched| **touched).count();
        let better: Vec<(usize, &LiveSubshape)> = touched
            .iter()
            .zip(others.iter().copied())
            .filter(|(touched, _)| touched.iter().zip(&by_chosen).all(|(o, c)| *o || !*c))
            .map(|(touched, other)| (count(touched), other))
            .filter(|(count_of_other, _)| *count_of_other > count(&by_chosen))
            .collect();
        let Some(top) = better.iter().map(|(count, _)| *count).max() else {
            let as_many = others
                .iter()
                .zip(&touched)
                .filter(|(_, touched)| count(touched) >= count(&by_chosen))
                .map(|(other, _)| *other);
            let named = self
                .resolve_or_twins(&r.name)
                .into_iter()
                .find(|live| live.shape.is_same(chosen));
            let candidates: Vec<&LiveSubshape> = as_many.chain(named).collect();
            let unsure = gone
                && candidates.len() > 1
                && pick_by_fingerprint(&candidates, &r.fingerprint)
                    .is_none_or(|nearest| !nearest.shape.is_same(chosen));
            return unsure.then_some((chosen, FoundBy::Neighbors));
        };
        let mut best = better.iter().filter(|(count, _)| *count == top);
        let found = match (best.next(), best.next()) {
            (Some((_, only)), None) => &only.shape,
            _ => chosen,
        };
        Some((found, FoundBy::Neighbors))
    }

    /// Which stored neighbors of `r` each of `others` touches, which `chosen` touches, and whether
    /// one of them is gone. Leaves out a neighbor that lies behind a face between it and `chosen`.
    fn touched_neighbors(
        &self,
        r: &TopoRef,
        others: &[&LiveSubshape],
        chosen: &Shape,
    ) -> (Vec<Vec<bool>>, Vec<bool>, bool) {
        let around = OnceCell::new();
        let faces_around = || {
            around.get_or_init(|| {
                self.entries
                    .iter()
                    .filter(|(name, _)| name.kind == SubshapeKind::Face)
                    .flat_map(|(_, live)| live.iter().map(|l| &l.shape))
                    .filter(|face| touches(chosen, face))
                    .collect::<Vec<&Shape>>()
            })
        };
        let mut touched: Vec<Vec<bool>> = vec![Vec::new(); others.len()];
        let mut by_chosen = Vec::new();
        let mut gone = false;
        for neighbor in &r.adjacency {
            let pieces: Vec<&Shape> = self
                .entries
                .iter()
                .filter(|(name, _)| name.alike_but_pieces(neighbor))
                .flat_map(|(_, live)| live.iter().map(|l| &l.shape))
                .collect();
            let on = |candidate: &Shape| pieces.iter().any(|piece| touches(candidate, piece));
            let on_chosen = on(chosen);
            // A fillet between `chosen` and a neighbor of it touches both.
            let hidden = || {
                let mut around = faces_around().iter();
                around.any(|between| on(between))
            };
            gone |= pieces.is_empty();
            if on_chosen || pieces.is_empty() || !hidden() {
                by_chosen.push(on_chosen);
                for (touched, other) in touched.iter_mut().zip(others) {
                    touched.push(on(&other.shape));
                }
            }
        }
        (touched, by_chosen, gone)
    }

    /// Whether the name of `r` holds a number on a loft and `chosen` is not clearly the nearest to `r` of the loft's sides.
    fn numbered_anew(&self, chosen: &Shape, r: &TopoRef) -> bool {
        if !r.name.holds_step_of(&self.lofts) || !self.told_apart_by_number(&r.name) {
            return false;
        }
        let sides = self
            .entries
            .iter()
            .filter(|(name, _)| name.kind == r.name.kind && name.holds_step_of(&self.lofts));
        let (mut own, mut next) = (f64::INFINITY, f64::INFINITY);
        for side in sides.flat_map(|(_, live)| live.iter()) {
            let off = distance(&side.fingerprint.centroid, &r.fingerprint.centroid);
            if !side.shape.is_same(chosen) {
                next = next.min(off);
            } else if facing_alike(&side.fingerprint.geometry, &r.fingerprint.geometry) {
                own = off;
            }
        }
        next.is_finite() && own > NEAREST_RATIO * next
    }

    /// Whether only a number tells the subshape of `name` from another one, or tells the sides next to it apart.
    fn told_apart_by_number(&self, name: &TopoName) -> bool {
        let alike = self
            .entries
            .iter()
            .filter(|(other, _)| other.alike_but_order(name));
        name.holds_side_number() || alike.map(|(_, live)| live.len()).sum::<usize>() > 1
    }

    /// The one live subshape of `name`, its twins or the names numbered alike whose fingerprint matches `fingerprint`.
    #[must_use]
    pub fn matching_alike(
        &self,
        name: &TopoName,
        fingerprint: &Fingerprint,
    ) -> Option<&LiveSubshape> {
        let ordered = name.holds_order_index() || name.numbered_by_split();
        let alike = self
            .entries
            .iter()
            .filter(|(other, _)| ordered && other.alike_but_order(name))
            .flat_map(|(_, live)| live.iter());
        let mut found: Vec<&LiveSubshape> = Vec::new();
        for l in self
            .resolve_or_twins(name)
            .into_iter()
            .chain(alike)
            .filter(|l| l.fingerprint.matches(fingerprint))
        {
            if found.iter().all(|f| !f.shape.is_same(&l.shape)) {
                found.push(l);
            }
        }
        match found.as_slice() {
            [only] => Some(only),
            _ => None,
        }
    }

    /// The live subshapes whose name is `name` but for the numbers given by position.
    #[must_use]
    pub fn alike_but_order(&self, name: &TopoName) -> Vec<&Shape> {
        self.entries
            .iter()
            .filter(|(other, _)| other.alike_but_order(name))
            .flat_map(|(_, live)| live.iter().map(|l| &l.shape))
            .collect()
    }

    /// The one subshape a reference resolves to, `None` when it resolves to none or several.
    #[must_use]
    pub fn resolve_single(&self, r: &TopoRef) -> Option<&Shape> {
        match self.resolve_all(r).as_slice() {
            [single] => Some(single),
            _ => None,
        }
    }

    /// The one subshape a reference resolves to, or the nearest piece of one that was cut, for
    /// callers that only read the plane or line all of its pieces lie on.
    #[must_use]
    pub fn resolve_nearest(&self, r: &TopoRef) -> Option<&Shape> {
        self.resolve_pieces(r).first().copied()
    }

    /// The pieces a reference resolves to, nearest first, none of several that lie anywhere.
    pub(crate) fn resolve_pieces(&self, r: &TopoRef) -> Vec<&Shape> {
        let found = self.resolve_all(r);
        if found.len() > 1 && !matches!(r.selector, RefSelector::Near(_)) {
            return Vec::new();
        }
        found
    }

    /// The pieces of the edge `r` was picked on: the one it resolves to, every piece when an
    /// earlier step split the edge since, none when it is gone. `around` gives the sorted names of
    /// the faces around a subshape.
    pub(crate) fn edge_pieces(
        &self,
        r: &TopoRef,
        around: impl FnOnce(&Shape) -> Vec<TopoName>,
    ) -> Vec<&Shape> {
        let live = self.resolve_or_twins(&r.name);
        if live.is_empty() {
            return self.resolve_all(r);
        }
        let chosen = self.resolve_single(r);
        // A piece picked after the split still has the size or the neighbors it was picked with.
        let whole = |sub: &Shape| {
            live.iter()
                .any(|l| l.shape.is_same(sub) && l.fingerprint.matches(&r.fingerprint))
                || around(sub) == r.adjacency
        };
        if live.len() < 2 || chosen.is_some_and(whole) {
            return chosen.into_iter().collect();
        }
        live.into_iter().map(|l| &l.shape).collect()
    }

    /// The subshapes of every reference as `T`, and whether some reference
    /// resolved to nothing or to other kinds.
    pub(crate) fn resolve_each<T>(
        &self,
        refs: &[TopoRef],
        cast: impl Fn(&Shape) -> Option<T>,
    ) -> (Vec<T>, bool) {
        let mut unresolved = false;
        let mut live = Vec::new();
        for r in refs {
            let resolved = self.resolve_all(r);
            let cast: Vec<T> = resolved.iter().filter_map(|s| cast(s)).collect();
            if cast.is_empty() || cast.len() != resolved.len() {
                unresolved = true;
                continue;
            }
            live.extend(cast);
        }
        (live, unresolved)
    }

    /// The live subshapes named like `name` but for an order, see [`TopoName::without_order`], each
    /// once.
    #[must_use]
    pub fn alike(&self, name: &TopoName) -> Vec<&LiveSubshape> {
        let by_name = &self.gathered().alike;
        let mut alike: Vec<&LiveSubshape> = Vec::new();
        let mut seen: HashMap<u64, Vec<&Shape>> = HashMap::new();
        let named = by_name.get(&name.without_order()).into_iter().flatten();
        for live in named.flat_map(|&index| self.entries[index].1.iter()) {
            let known = seen.entry(live.shape.identity_hash()).or_default();
            if known.iter().all(|other| !other.is_same(&live.shape)) {
                known.push(&live.shape);
                alike.push(live);
            }
        }
        alike
    }

    /// The live subshapes named before and after `name` among those [`Self::alike`] to it.
    #[must_use]
    pub fn beside(&self, name: &TopoName) -> [Option<&LiveSubshape>; 2] {
        let by_name = &self.gathered().alike;
        let named = by_name.get(&name.without_order()).into_iter().flatten();
        let named = named.map(|&index| &self.entries[index]);
        let named: Vec<_> = named.filter(|(_, live)| !live.is_empty()).collect();
        let before = named.iter().filter(|(other, _)| **other < *name);
        let after = named.iter().filter(|(other, _)| **other > *name);
        [
            before.max_by(|(a, _), (b, _)| a.cmp(b)),
            after.min_by(|(a, _), (b, _)| a.cmp(b)),
        ]
        .map(|found| found?.1.first())
    }

    /// Where the axes of the holes `step` drilled lie, by their position among its centers: the
    /// point of each closest to the origin, which no change of its depth or width moves. Holes
    /// without a wall left are missing.
    #[must_use]
    pub fn holes(&self, step: Uuid) -> Option<&BTreeMap<u32, [f64; 3]>> {
        self.gathered().holes.get(&step)
    }

    fn gathered(&self) -> &Gathered {
        self.gathered.get_or_init(|| {
            let mut gathered = Box::<Gathered>::default();
            for (index, (name, live)) in self.entries.iter().enumerate() {
                let alike = gathered.alike.entry(name.without_order()).or_default();
                alike.push(index);
                let whole = name.whole();
                let NameTag::HoleWall { center, .. } = whole.tag else {
                    continue;
                };
                if let Some(at) = live.iter().find_map(axis_of) {
                    let holes = gathered.holes.entry(whole.step).or_default();
                    holes.entry(center).or_insert(at);
                }
            }
            gathered
        })
    }

    /// The live subshapes of `name`, else of the names standing for it, see [`TopoName::untwins_to`],
    /// else of [`Self::current_name`].
    #[must_use]
    pub fn resolve_or_twins(&self, name: &TopoName) -> Vec<&LiveSubshape> {
        let find = |name: &TopoName| -> Vec<&LiveSubshape> {
            let live = self.resolve_as_before(name);
            if live.is_empty() {
                self.twins_of(name)
            } else {
                live
            }
        };
        let live = find(name);
        if live.is_empty() {
            self.current_name(name).map_or_default(|name| find(&name))
        } else {
            live
        }
    }

    /// The live subshapes `name` resolved to before later twins had names of their own: the first
    /// of the later twins and the one that keeps the name, and every subshape named after them.
    fn resolve_as_before(&self, name: &TopoName) -> Vec<&LiveSubshape> {
        if self.counted.later.is_empty() || name.holds_later_twin() {
            return self.resolve(name).iter().collect();
        }
        let later = self.counted.later.get(&name.before_later_twins());
        let mut indices: Vec<usize> = later
            .into_iter()
            .flatten()
            .chain(self.by_name.get(name))
            .copied()
            .collect();
        indices.sort_unstable();
        let mut found = Vec::new();
        for (nth, &index) in indices.iter().enumerate() {
            let (name, live) = &self.entries[index];
            if nth == 0 || !name.is_later_twin() {
                add_unseen(&mut found, live);
            }
        }
        found
    }

    /// `name` after the pieces of Splits it is on are known by something else than when it was
    /// stored, `None` when nothing in it changed.
    #[must_use]
    pub fn current_name(&self, name: &TopoName) -> Option<TopoName> {
        self.split_pieces.current_name(name)
    }

    /// These names with the pieces of the Splits that made them, which the names alone do not tell.
    #[must_use]
    pub fn with_split_pieces(self, pieces: SplitPieces) -> Self {
        Self {
            split_pieces: pieces,
            ..self
        }
    }

    pub(crate) fn add_split_pieces(&mut self, pieces: impl IntoIterator<Item = SplitPiece>) {
        self.split_pieces.extend(pieces);
    }

    #[must_use]
    pub const fn split_pieces(&self) -> &SplitPieces {
        &self.split_pieces
    }

    /// The live subshapes of the twins `shared` named alike before they had names of their own, and
    /// of the pieces a Split took off it.
    fn twins_of(&self, shared: &TopoName) -> Vec<&LiveSubshape> {
        let mut twins = Vec::new();
        for (_, live) in self
            .entries
            .iter()
            .filter(|(name, _)| name.as_ref() != shared && name.untwins_to(shared))
        {
            add_unseen(&mut twins, live);
        }
        twins
    }

    /// The live subshapes of `name` with the pieces of them a split left on other solids, each once.
    #[must_use]
    pub fn pieces_of(&self, name: &TopoName) -> Vec<&LiveSubshape> {
        let mut pieces = self.resolve_or_twins(name);
        let split = self.entries.iter().filter(|(piece, _)| {
            piece.before_split().is_some() && piece.as_ref() != name && piece.is_piece_of(name)
        });
        for piece in split.flat_map(|(_, live)| live.iter()) {
            if pieces.iter().all(|p| !p.shape.is_same(&piece.shape)) {
                pieces.push(piece);
            }
        }
        pieces
    }

    /// How many of the names in `adjacency` hold a subshape touching each of `candidates`, the
    /// pieces of [`Self::pieces_of`] included, so the piece of a split that kept the names counts
    /// no more.
    #[must_use]
    pub fn touched(&self, candidates: &[&LiveSubshape], adjacency: &[TopoName]) -> Vec<usize> {
        let around: Vec<Vec<&LiveSubshape>> =
            adjacency.iter().map(|name| self.pieces_of(name)).collect();
        let near = |shape: &Shape, pieces: &[&LiveSubshape]| {
            pieces.iter().any(|piece| touches(shape, &piece.shape))
        };
        candidates
            .iter()
            .map(|candidate| {
                let touching = around
                    .iter()
                    .filter(|pieces| near(&candidate.shape, pieces));
                touching.count()
            })
            .collect()
    }

    /// Every live piece of the subshape `name` stands for, each once with its own name: the ones
    /// sharing the name and the ones a split left on other solids.
    #[must_use]
    pub(crate) fn pieces(&self, name: &TopoName) -> Vec<(&TopoName, &LiveSubshape)> {
        let whole = name.uncut();
        let mut pieces: Vec<(&TopoName, &LiveSubshape)> = Vec::new();
        for (name, live) in self.entries.iter().filter(|(n, _)| n.uncut() == whole) {
            for live in live.iter() {
                if pieces.iter().all(|(_, p)| !p.shape.is_same(&live.shape)) {
                    pieces.push((name.as_ref(), live));
                }
            }
        }
        pieces
    }

    pub(super) fn adjacency_score(&self, candidate: &Shape, adjacency: &[TopoName]) -> usize {
        adjacency
            .iter()
            .filter(|n| {
                self.resolve_or_twins(n)
                    .iter()
                    .any(|l| touches(candidate, &l.shape))
            })
            .count()
    }

    /// Whether `r`'s neighbors pick the subshape it resolves to, with its name gone or on another piece.
    #[must_use]
    pub fn repaired_by_neighbors(&self, r: &TopoRef) -> bool {
        self.found_by(r) == FoundBy::Neighbors
    }

    /// Whether `r`'s name is gone, so only a repair can find it.
    pub(crate) fn is_gone(&self, r: &TopoRef) -> bool {
        self.resolve_or_twins(&r.name).is_empty()
    }

    /// The named faces at the live edge `edge`.
    pub(crate) fn faces_at(&self, edge: &Shape) -> impl Iterator<Item = &Face> {
        let cache = self.repairs.cache();
        (cache.edge_faces.get_or_init(|| EdgeFaces::of(self))).at(edge)
    }

    /// How the named faces at the live edge `edge` leave it, see [`edge_sides`].
    pub(crate) fn sides_at(&self, edge: &Shape) -> Vec<Side> {
        (edge.as_edge().zip(self.live_of(edge))).map_or_else(Vec::new, |(curve, (_, live))| {
            edge_sides(&curve, &live.geometry, self.faces_at(edge))
        })
    }

    /// The live subshape that is `sub`.
    pub(crate) fn held(&self, sub: &Shape) -> Option<&Shape> {
        let [name, live] = self.position_of(sub)?;
        Some(&self.entries[name].1[live].shape)
    }

    /// The circle a fillet or chamfer left of the picked circle `r` on the flat face beside it.
    /// `None` while `r` itself is there, and for a pick saved without its place.
    #[must_use]
    pub fn rounded_rim(&self, r: &TopoRef) -> Option<RoundedRim<'_>> {
        let is_circle = matches!(r.fingerprint.geometry, GeometryKey::Circle { .. });
        if !is_circle || !matches!(r.selector, RefSelector::Near(_)) || !self.is_gone(r) {
            return None;
        }
        let beside: Vec<&LiveSubshape> = (r.adjacency.iter())
            .flat_map(|n| self.resolve_or_twins(n))
            .filter(|l| matches!(l.fingerprint.geometry, GeometryKey::Plane { .. }))
            .collect();
        let close =
            |a: &[f64; 3], b: &[f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < NOISE);
        let bounds_flat = |edge: &Shape| beside.iter().any(|flat| is_bounded_by(&flat.shape, edge));
        let mut found: Option<(RoundedRim<'_>, [f64; 3])> = None;
        let rounding = self.entries.iter().filter(|(name, _)| name.rounds(&r.name));
        for live in rounding.flat_map(|(_, live)| live.iter()) {
            for edge in live.shape.edges() {
                let Some(center) = circle_around(&live.fingerprint.geometry, &edge) else {
                    continue;
                };
                let held = self.held(&Shape::from_edge(&edge));
                let Some(circle) = held.filter(|edge| bounds_flat(edge)) else {
                    continue;
                };
                match &found {
                    // A rim cut in pieces has one circle on each, all around one center.
                    Some((_, other)) if !close(other, &center) => return None,
                    Some(_) => {}
                    None => {
                        let face = &live.shape;
                        found = Some((RoundedRim { circle, face }, center));
                    }
                }
            }
        }
        found.map(|(rim, _)| rim)
    }

    /// The edge an axis on `r` runs through, which for a rounded circle is the one left of it.
    pub(crate) fn resolve_axis_edge(&self, r: &TopoRef) -> Option<&Shape> {
        let rounded = self.rounded_rim(r).map(|rim| rim.circle);
        rounded.or_else(|| self.resolve_nearest(r))
    }

    /// Repairs only the names of `steps` from now on, every name with `None`.
    pub(crate) fn repair_only(&mut self, steps: Option<HashSet<Uuid>>) {
        self.repairable = steps;
        self.repairs = Repairs::default();
    }

    /// The nearest subshape a reference whose name is gone is repaired to, and whether its
    /// neighbors did not tell which.
    #[must_use]
    pub fn repaired(&self, r: &TopoRef) -> Option<(&Shape, bool)> {
        let (found, by) = self.repair(r);
        Some((found.first()?, by == FoundBy::Fingerprint))
    }

    /// Repairs a reference whose name is gone, see [`Self::repair_near`] and [`Self::repair_anywhere`].
    fn repair(&self, r: &TopoRef) -> (Vec<&Shape>, FoundBy) {
        let found = || {
            self.repairs
                .cache()
                .found
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        let known = found().get(r).cloned();
        let (at, by) = known.unwrap_or_else(|| {
            let (live, by) = match &r.selector {
                RefSelector::Near(place) => self.repair_near(r, place),
                _ => self.repair_anywhere(r),
            };
            let at = live.iter().filter_map(|l| self.position_of(&l.shape));
            let repaired = (at.collect::<Vec<_>>(), by);
            found().insert(r.clone(), repaired.clone());
            repaired
        });
        let shape = |&[name, live]: &[usize; 2]| &self.entries[name].1[live].shape;
        (at.iter().map(shape).collect(), by)
    }

    /// Where in `entries` the first name holding `sub` and `sub` itself lie.
    fn position_of(&self, sub: &Shape) -> Option<[usize; 2]> {
        let holders = self.by_shape.get(&sub.identity_hash())?;
        let at = |&name: &usize| {
            let live = &self.entries[name].1;
            Some([name, live.iter().position(|l| l.shape.is_same(sub))?])
        };
        holders.iter().filter_map(at).min()
    }

    /// Repairs a pick by its neighbors first, then by its fingerprint, however far away.
    fn repair_anywhere(&self, r: &TopoRef) -> (Vec<&LiveSubshape>, FoundBy) {
        let candidates = self.repair_candidates(r, |_| true);
        let near = self.by_neighbors(&candidates, r);
        if near.len() != 1 && r.name.holds_later_twin() {
            if let Some(found) = self.renumbered_twin(&candidates, r) {
                return (vec![found], FoundBy::Fingerprint);
            }
        }
        let (found, by) = match near.as_slice() {
            [only] => (Some(*only), FoundBy::Neighbors),
            [] => (
                pick_by_fingerprint(&candidates, &r.fingerprint),
                FoundBy::Fingerprint,
            ),
            several => (
                pick_by_fingerprint(several, &r.fingerprint),
                FoundBy::Fingerprint,
            ),
        };
        (found.into_iter().collect(), by)
    }

    /// Repairs a pick that knows its `place` by the pieces lying there, unless others near it
    /// touch more of its stored neighbors, as after a resize. Those have to lie on one line or
    /// surface and to touch every stored neighbor left together, more than half of all or half of
    /// those of a whole circle, else the pick is lost.
    fn repair_near(&self, r: &TopoRef, place: &Place) -> (Vec<&LiveSubshape>, FoundBy) {
        let kind = r.name.kind;
        let there = |c: &LiveSubshape| place.lies_on(&r.fingerprint, &c.shape, &c.fingerprint);
        let near = |c: &LiveSubshape| place.is_near(kind, &r.fingerprint, &c.shape, &c.fingerprint);
        // Only the few near ones are told apart, which asks the kernel.
        let mut candidates = self.repair_candidates(r, |c| {
            facing_alike(&c.fingerprint.geometry, &r.fingerprint.geometry) && (near(c) || there(c))
        });
        candidates.retain(|c| {
            self.is_named(&c.shape, |n| n.on_same_instance(&r.name))
                && self.is_faced_alike(c, r, place)
                && (there(c) || place.bulges_alike(&c.shape, &c.fingerprint))
        });
        if candidates.is_empty() {
            return (Vec::new(), FoundBy::Fingerprint);
        }
        let neighbors = self.neighbor_vertices(r);
        let left: Vec<_> = neighbors.iter().filter(|n| !n.shapes.is_empty()).collect();
        let touched = |group: &[&LiveSubshape]| {
            let corners: Vec<Shape> = group
                .iter()
                .flat_map(|c| subshapes_of_kind(&c.shape, SubshapeKind::Vertex))
                .collect();
            (left.iter())
                .filter(|vertices| corners.iter().any(|v| vertices.find(v).is_some()))
                .count()
        };

        let (mut pieces, around): (Vec<&LiveSubshape>, Vec<&LiveSubshape>) =
            candidates.into_iter().partition(|c| there(c));
        // A face inside the gap of a picked ring lies in its box too, but beside none of its neighbors.
        if kind == SubshapeKind::Face && pieces.iter().any(|c| touched(&[c]) > 0) {
            pieces.retain(|c| touched(&[c]) > 0);
        }
        let mut lines: Vec<Vec<&LiveSubshape>> = Vec::new();
        for c in around {
            // A side cut back at its ends leaves its middle in place, before the cuts.
            let cut_back = !pieces.is_empty() && place.is_behind(&r.fingerprint, &c.fingerprint);
            // One beside no neighbor adds nothing to its line, and there can be hundreds.
            if cut_back
                || !near(c)
                || !self.is_named(&c.shape, |n| n.made_alike(&r.name))
                || touched(&[c]) == 0
            {
                continue;
            }
            match lines.iter_mut().find(|line| lie_on_one(line[0], c)) {
                Some(line) => line.push(c),
                None => lines.push(vec![c]),
            }
        }
        let standing = touched(&pieces);
        lines.retain(|line| touched(line) > standing);
        if lines.is_empty() {
            return (nearest_first(pieces, &r.fingerprint), FoundBy::Fingerprint);
        }
        // The face redrawn beside a picked edge or corner is gone itself.
        let may_miss = usize::from(kind != SubshapeKind::Face);
        let known =
            left.len() + may_miss >= r.adjacency.len() && 2 * left.len() > r.adjacency.len();
        // A whole circle has two neighbors, so losing one leaves half of them.
        let half = 2 * left.len() == r.adjacency.len();
        let rings =
            |line: &[&LiveSubshape]| (line.iter()).all(|c| place.rings(&r.fingerprint, &c.shape));
        lines.retain(|line| (known || half && rings(line)) && touched(line) == left.len());
        let found = match <[_; 1]>::try_from(lines) {
            Ok([line]) => nearest_first(line, &r.fingerprint),
            Err(_) => Vec::new(),
        };
        (found, FoundBy::Neighbors)
    }

    /// The one of `candidates` with `r`'s fingerprint whose name differs from `r`'s in its twins only.
    /// The later twins are numbered anew when an earlier face is unpicked, so the neighbors may
    /// speak for another one.
    fn renumbered_twin<'a>(
        &'a self,
        candidates: &[&'a LiveSubshape],
        r: &TopoRef,
    ) -> Option<&'a LiveSubshape> {
        let mut matching = candidates.iter().filter(|c| {
            c.fingerprint.matches(&r.fingerprint)
                && self
                    .name_of(&c.shape)
                    .is_some_and(|name| name.alike_but_pieces(&r.name))
        });
        match (matching.next(), matching.next()) {
            (Some(only), None) => Some(only),
            _ => None,
        }
    }

    /// Whether some name of `sub` passes `test`.
    fn is_named(&self, sub: &Shape, test: impl Fn(&TopoName) -> bool) -> bool {
        let holders = self.by_shape.get(&sub.identity_hash());
        holders.into_iter().flatten().any(|&index| {
            let (name, live) = &self.entries[index];
            test(name) && live.iter().any(|l| l.shape.is_same(sub))
        })
    }

    /// Whether the faces at `c` face like the ones at the place `r` was picked.
    fn is_faced_alike(&self, c: &LiveSubshape, r: &TopoRef, place: &Place) -> bool {
        if place.sides.is_empty() {
            return true;
        }
        let geometry = &c.fingerprint.geometry;
        let sides = match (c.shape.as_edge(), c.shape.as_face()) {
            (Some(edge), _) => edge_sides(&edge, geometry, self.faces_at(&c.shape)),
            (_, Some(face)) => cylinder_side(&face).into_iter().collect(),
            _ => return true,
        };
        place.faced_alike(&r.fingerprint.geometry, &sides, geometry)
    }

    /// The live subshapes of `r`'s kind passing `test`, each once, none when `r`'s step may not be
    /// repaired or a damaged file left its body out.
    fn repair_candidates(
        &self,
        r: &TopoRef,
        test: impl Fn(&LiveSubshape) -> bool,
    ) -> Vec<&LiveSubshape> {
        // A pick on a suppressed or deleted step fails rather than moving onto another step's subshape.
        if self
            .repairable
            .as_ref()
            .is_some_and(|steps| !steps.contains(&r.name.step))
            || (!self.damaged.is_empty() && self.is_left_out(&r.name))
        {
            return Vec::new();
        }
        let kind = r.name.kind;
        self.repairs.cache().kinds[kind as usize]
            .get_or_init(|| self.each_once(kind))
            .iter()
            .map(|&[name, live]| &self.entries[name].1[live])
            .filter(|l| test(l))
            .collect()
    }

    /// Where the subshapes of `kind` lie in `entries`, each once.
    fn each_once(&self, kind: SubshapeKind) -> Vec<[usize; 2]> {
        // A face merged from two named faces holds both names but is one candidate.
        let mut seen: HashMap<u64, Vec<&Shape>> = HashMap::new();
        let mut places = Vec::new();
        for (at, (name, live)) in self.entries.iter().enumerate() {
            if name.kind != kind {
                continue;
            }
            for (piece, live) in live.iter().enumerate() {
                let same = seen.entry(live.shape.identity_hash()).or_default();
                if same.iter().all(|s| !s.is_same(&live.shape)) {
                    same.push(&live.shape);
                    places.push([at, piece]);
                }
            }
        }
        places
    }

    /// The vertices of each stored neighbor of `r`, none of one no longer in the model.
    fn neighbor_vertices(&self, r: &TopoRef) -> Vec<Arc<Indexed>> {
        let mut known =
            (self.repairs.cache().vertices.lock()).unwrap_or_else(PoisonError::into_inner);
        let mut vertices = |n: &TopoName| {
            if let Some(vertices) = known.get(n) {
                return Arc::clone(vertices);
            }
            let mut vertices = Indexed::default();
            for live in self.resolve_or_twins(n) {
                vertices.extend(subshapes_of_kind(&live.shape, SubshapeKind::Vertex));
            }
            let vertices = Arc::new(vertices);
            known.insert(n.clone(), Arc::clone(&vertices));
            vertices
        };
        r.adjacency.iter().map(&mut vertices).collect()
    }

    /// The same-facing candidates touching the most of `r`'s stored neighbors, if more than half.
    fn by_neighbors<'a>(
        &self,
        candidates: &[&'a LiveSubshape],
        r: &TopoRef,
    ) -> Vec<&'a LiveSubshape> {
        if r.adjacency.is_empty() || r.fingerprint.geometry == GeometryKey::Unknown {
            return Vec::new();
        }
        let neighbor_vertices = self.neighbor_vertices(r);
        let scored: Vec<(usize, &'a LiveSubshape)> = candidates
            .iter()
            .filter(|c| facing_alike(&c.fingerprint.geometry, &r.fingerprint.geometry))
            .map(|c| {
                let corners: Vec<Shape> = subshapes_of_kind(&c.shape, SubshapeKind::Vertex);
                let touching = neighbor_vertices
                    .iter()
                    .filter(|vertices| corners.iter().any(|v| vertices.find(v).is_some()))
                    .count();
                (touching, *c)
            })
            .collect();
        let needed = r.adjacency.len() / 2 + 1;
        let top = scored.iter().map(|(score, _)| *score).max().unwrap_or(0);
        if top < needed {
            return Vec::new();
        }
        scored
            .into_iter()
            .filter(|(score, _)| *score == top)
            .map(|(_, c)| c)
            .collect()
    }
}

/// The named faces at each edge.
struct EdgeFaces {
    edges: Indexed,
    faces: Vec<Face>,
    /// The faces of `faces` at each edge of `edges`.
    at: Vec<Vec<usize>>,
}

impl EdgeFaces {
    fn of(names: &NameRegistry) -> Self {
        let mut faces = Indexed::default();
        let live = (names.entries.iter()).filter(|(n, _)| n.kind == SubshapeKind::Face);
        faces.extend(
            live.flat_map(|(_, live)| live.iter())
                .map(|l| l.shape.clone()),
        );
        let faces: Vec<Face> = faces.shapes.iter().filter_map(Shape::as_face).collect();
        let mut edges = Indexed::default();
        let mut at: Vec<Vec<usize>> = Vec::new();
        for (face, shape) in faces.iter().enumerate() {
            for edge in shape.edges() {
                let edge = edges.add(Shape::from_edge(&edge));
                if edge == at.len() {
                    at.push(Vec::new());
                }
                if at[edge].last() != Some(&face) {
                    at[edge].push(face);
                }
            }
        }
        Self { edges, faces, at }
    }

    fn at(&self, edge: &Shape) -> impl Iterator<Item = &Face> {
        let at = self.edges.find(edge).map_or(&[][..], |edge| &self.at[edge]);
        at.iter().map(|&face| &self.faces[face])
    }
}

/// `pieces` in the order of [`sort_by_fingerprint`], but the one nearest `target` first.
fn nearest_first<'a>(pieces: Vec<&'a LiveSubshape>, target: &Fingerprint) -> Vec<&'a LiveSubshape> {
    let mut pieces = sort_by_fingerprint(pieces, |l| l.fingerprint);
    let apart = |l: &LiveSubshape| l.fingerprint.distance(target);
    let least = pieces
        .iter()
        .map(|l| apart(l))
        .fold(f64::INFINITY, f64::min);
    if let Some(nearest) = pieces.iter().position(|l| apart(l) < least + NOISE) {
        pieces[..=nearest].rotate_right(1);
    }
    pieces
}

/// What picked the subshape a reference resolves to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FoundBy {
    /// Its name, with its index or neighbors among several subshapes of that name.
    Name,
    Neighbors,
    Fingerprint,
}

/// The point closest to the origin on the axis of a round face.
fn axis_of(wall: &LiveSubshape) -> Option<[f64; 3]> {
    let (GeometryKey::Cylinder { axis, .. } | GeometryKey::Cone { axis, .. }) =
        wall.fingerprint.geometry
    else {
        return None;
    };
    // The middle of a wall lies on its axis only while nothing cuts it.
    let span = wall.shape.as_face().and_then(|face| face.cylinder_span());
    let on = span.map_or(wall.fingerprint.centroid, |span| span.start);
    let along: f64 = on.iter().zip(axis).map(|(on, axis)| on * axis).sum();
    Some(std::array::from_fn(|i| {
        math::mul_add(-along, axis[i], on[i])
    }))
}

/// Score under which fingerprint repair accepts a candidate.
const REPAIR_SCORE: f64 = 0.25;

/// How much better than the second best candidate the best must score.
const REPAIR_MARGIN: f64 = 0.1;

/// How far from its old place a numbered side of a loft may lie, over the way to the next side.
const NEAREST_RATIO: f64 = 1.0 / 3.0;

/// Largest angle, as its cosine, between a target's and a candidate's direction.
pub(super) const REPAIR_COS_ANGLE: f64 = 0.984_807_753_012_208; // cos(10 degrees)

/// Largest relative change of a radius or angle.
const REPAIR_RATIO: f64 = 0.1;

/// The best candidate on the same kind of geometry, accepted when its score is
/// under [`REPAIR_SCORE`] and beats the second best by [`REPAIR_MARGIN`].
fn pick_by_fingerprint<'a>(
    candidates: &[&'a LiveSubshape],
    target: &Fingerprint,
) -> Option<&'a LiveSubshape> {
    let mut scored: Vec<(f64, &LiveSubshape)> = candidates
        .iter()
        .filter(|c| same_geometry(&c.fingerprint.geometry, &target.geometry))
        .map(|c| (repair_score(&c.fingerprint, target), *c))
        .collect();
    scored.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    match scored.as_slice() {
        [(best, winner), rest @ ..]
            if *best < REPAIR_SCORE
                && rest
                    .first()
                    .is_none_or(|(next, _)| next - best >= REPAIR_MARGIN) =>
        {
            Some(winner)
        }
        _ => None,
    }
}

/// Centroid distance over the target's own scale plus the relative size change.
fn repair_score(candidate: &Fingerprint, target: &Fingerprint) -> f64 {
    let scale = match target.geometry {
        GeometryKey::Point => 1.0,
        GeometryKey::Line { .. } | GeometryKey::Circle { .. } | GeometryKey::OtherCurve => {
            target.size
        }
        _ => target.size.sqrt(),
    }
    .max(1e-9);
    let off = distance(&candidate.centroid, &target.centroid);
    let resized = (candidate.size - target.size).abs() / target.size.max(1e-9);
    off / scale + if target.size > 0.0 { resized } else { 0.0 }
}

fn distance(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    let squares = a.iter().zip(b).map(|(x, y)| (x - y).powi(2));
    squares.sum::<f64>().sqrt()
}

/// Whether a candidate lies on the same kind of geometry, oriented and sized alike.
fn same_geometry(candidate: &GeometryKey, target: &GeometryKey) -> bool {
    let dot = |a: &[f64; 3], b: &[f64; 3]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    let parallel = |a: &[f64; 3], b: &[f64; 3]| dot(a, b).abs() >= REPAIR_COS_ANGLE;
    let close = |a: f64, b: f64| (a - b).abs() <= REPAIR_RATIO * b.abs().max(1e-9);
    match (candidate, target) {
        (GeometryKey::Plane { normal: a }, GeometryKey::Plane { normal: b }) => {
            dot(a, b) >= REPAIR_COS_ANGLE
        }
        (
            GeometryKey::Cylinder {
                axis: a,
                radius: ra,
            },
            GeometryKey::Cylinder {
                axis: b,
                radius: rb,
            },
        )
        | (
            GeometryKey::Circle {
                axis: a,
                radius: ra,
            },
            GeometryKey::Circle {
                axis: b,
                radius: rb,
            },
        ) => parallel(a, b) && close(*ra, *rb),
        (
            GeometryKey::Cone {
                axis: a,
                half_angle: ha,
            },
            GeometryKey::Cone {
                axis: b,
                half_angle: hb,
            },
        ) => parallel(a, b) && close(*ha, *hb),
        (GeometryKey::Sphere { radius: a }, GeometryKey::Sphere { radius: b }) => close(*a, *b),
        (
            GeometryKey::Torus {
                axis: a,
                major: ma,
                minor: na,
            },
            GeometryKey::Torus {
                axis: b,
                major: mb,
                minor: nb,
            },
        ) => parallel(a, b) && close(*ma, *mb) && close(*na, *nb),
        (GeometryKey::Line { direction: a }, GeometryKey::Line { direction: b }) => parallel(a, b),
        (GeometryKey::Unknown, _) | (_, GeometryKey::Unknown) => false,
        (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

/// Whether a candidate lies on the same kind of geometry facing the same way, whatever its size.
fn facing_alike(candidate: &GeometryKey, target: &GeometryKey) -> bool {
    let dot = |a: &[f64; 3], b: &[f64; 3]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    match (candidate, target) {
        (GeometryKey::Plane { normal: a }, GeometryKey::Plane { normal: b }) => {
            dot(a, b) >= REPAIR_COS_ANGLE
        }
        (GeometryKey::Cylinder { axis: a, .. }, GeometryKey::Cylinder { axis: b, .. })
        | (GeometryKey::Cone { axis: a, .. }, GeometryKey::Cone { axis: b, .. })
        | (GeometryKey::Torus { axis: a, .. }, GeometryKey::Torus { axis: b, .. })
        | (GeometryKey::Circle { axis: a, .. }, GeometryKey::Circle { axis: b, .. })
        | (GeometryKey::Line { direction: a }, GeometryKey::Line { direction: b }) => {
            dot(a, b).abs() >= REPAIR_COS_ANGLE
        }
        (GeometryKey::Unknown, _) | (_, GeometryKey::Unknown) => false,
        (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

const fn surface_key(surface: SurfaceType) -> GeometryKey {
    match surface {
        SurfaceType::Plane { normal } => GeometryKey::Plane { normal },
        SurfaceType::Cylinder { axis, radius } => GeometryKey::Cylinder { axis, radius },
        SurfaceType::Cone { axis, half_angle } => GeometryKey::Cone { axis, half_angle },
        SurfaceType::Sphere { radius } => GeometryKey::Sphere { radius },
        SurfaceType::Torus { axis, major, minor } => GeometryKey::Torus { axis, major, minor },
        SurfaceType::Other => GeometryKey::OtherSurface,
    }
}

const fn curve_key(curve: CurveType) -> GeometryKey {
    match curve {
        CurveType::Line { direction } => GeometryKey::Line { direction },
        CurveType::Circle { axis, radius } => GeometryKey::Circle { axis, radius },
        CurveType::Other => GeometryKey::OtherCurve,
    }
}

/// Adds those of `live` whose shape `found` doesn't hold yet.
fn add_unseen<'a>(found: &mut Vec<&'a LiveSubshape>, live: &'a [LiveSubshape]) {
    for l in live {
        if found.iter().all(|f| !f.shape.is_same(&l.shape)) {
            found.push(l);
        }
    }
}

/// The center of `edge` when it is a circle around the axis of the cone or torus `around`.
fn circle_around(around: &GeometryKey, edge: &Edge) -> Option<[f64; 3]> {
    let (GeometryKey::Cone { axis, .. } | GeometryKey::Torus { axis, .. }) = around else {
        return None;
    };
    let circle = edge.circle_axis()?;
    let direction = <[f64; 3]>::from(circle.direction().get_components());
    // The end of a rounding is an arc too, across the axis.
    let along: f64 = axis.iter().zip(direction).map(|(a, b)| a * b).sum();
    let center = circle.location();
    (along.abs() > 1.0 - 1e-9).then(|| [center.x(), center.y(), center.z()])
}

/// Whether `edge` is one of the edges of `face`.
pub(crate) fn is_bounded_by(face: &Shape, edge: &Shape) -> bool {
    face.edges().any(|e| Shape::from_edge(&e).is_same(edge))
}

/// Whether two subshapes share at least one vertex.
fn touches(a: &Shape, b: &Shape) -> bool {
    a.vertices().any(|va| {
        let va = Shape::from_vertex(&va);
        b.vertices().any(|vb| va.is_same(&Shape::from_vertex(&vb)))
    })
}

/// The faces at each vertex of one model.
pub(crate) struct Surroundings {
    faces: Indexed,
    vertices: Indexed,
    /// The faces of `faces` at each vertex of `vertices`.
    vertex_faces: Vec<Vec<usize>>,
}

impl Surroundings {
    pub fn of(model: &Shape) -> Self {
        let faces = Indexed::of(model, SubshapeKind::Face);
        let vertices = Indexed::of(model, SubshapeKind::Vertex);
        let mut vertex_faces: Vec<Vec<usize>> = vec![Vec::new(); vertices.shapes.len()];
        for (face, shape) in faces.shapes.iter().enumerate() {
            for vertex in shape.vertices() {
                if let Some(v) = vertices.find(&Shape::from_vertex(&vertex)) {
                    vertex_faces[v].push(face);
                }
            }
        }
        Self {
            faces,
            vertices,
            vertex_faces,
        }
    }
}

/// The named faces around the subshapes of one model, see [`NameRegistry::neighbors`].
pub struct Neighbors<'a> {
    names: &'a NameRegistry,
    surroundings: Arc<Surroundings>,
}

impl Neighbors<'_> {
    /// The sorted names of the faces sharing a vertex with `sub`, `sub` itself left out.
    #[must_use]
    pub fn of(&self, sub: &Shape) -> Vec<TopoName> {
        self.faces_of(sub).into_keys().cloned().collect()
    }

    /// The named faces sharing a vertex with `sub`, `sub` itself left out.
    pub(crate) fn faces_of(&self, sub: &Shape) -> BTreeMap<&TopoName, &Shape> {
        let Surroundings {
            faces,
            vertices,
            vertex_faces,
        } = &*self.surroundings;
        sub.vertices()
            .filter_map(|v| vertices.find(&Shape::from_vertex(&v)))
            .flat_map(|v| &vertex_faces[v])
            .map(|&f| &faces.shapes[f])
            .filter(|face| !face.is_same(sub))
            .filter_map(|face| Some((self.names.name_of(face)?, face)))
            .collect()
    }

    /// A reference to `sub`, see [`NameRegistry::reference`].
    #[must_use]
    pub fn reference(&self, sub: &Shape) -> Option<TopoRef> {
        let (name, fingerprint) = self.names.live_of(sub)?;
        Some(TopoRef {
            name: name.clone(),
            selector: RefSelector::Single,
            fingerprint,
            adjacency: self.of(sub),
        })
    }

    /// A reference to `sub` for a step to store, holding its later repair to where `sub` lies.
    pub(crate) fn placed_reference(&self, sub: &Shape) -> Option<TopoRef> {
        Some(self.placed(self.reference(sub)?, sub))
    }

    /// `reference` to `sub`, holding a later repair to the place of `sub`, see [`RefSelector::Near`].
    #[must_use]
    pub fn placed(&self, reference: TopoRef, sub: &Shape) -> TopoRef {
        let Surroundings {
            faces,
            vertices,
            vertex_faces,
        } = &*self.surroundings;
        let mut beside: Vec<usize> = sub
            .vertices()
            .filter_map(|v| vertices.find(&Shape::from_vertex(&v)))
            .flat_map(|v| vertex_faces[v].iter().copied())
            .collect();
        beside.sort_unstable();
        beside.dedup();
        let faces: Vec<Face> = beside
            .into_iter()
            .filter_map(|f| faces.shapes[f].as_face())
            .collect();
        let place = Place::of(sub, &reference.fingerprint, &faces);
        TopoRef {
            selector: place.map_or(RefSelector::Single, |p| RefSelector::Near(Box::new(p))),
            ..reference
        }
    }
}

impl std::fmt::Debug for Neighbors<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Neighbors").finish_non_exhaustive()
    }
}

/// The subshapes of one kind of a shape, found by identity.
#[derive(Default)]
struct Indexed {
    shapes: Vec<Shape>,
    by_hash: HashMap<u64, Vec<usize>>,
}

impl Indexed {
    fn of(shape: &Shape, kind: SubshapeKind) -> Self {
        let mut indexed = Self::default();
        indexed.extend(subshapes_of_kind(shape, kind));
        indexed
    }

    fn extend(&mut self, subs: impl IntoIterator<Item = Shape>) {
        for sub in subs {
            self.add(sub);
        }
    }

    /// Where `sub` lies in `shapes`, added when it is new.
    fn add(&mut self, sub: Shape) -> usize {
        let slots = self.by_hash.entry(sub.identity_hash()).or_default();
        if let Some(&known) = slots.iter().find(|&&i| self.shapes[i].is_same(&sub)) {
            return known;
        }
        slots.push(self.shapes.len());
        self.shapes.push(sub);
        self.shapes.len() - 1
    }

    fn find(&self, sub: &Shape) -> Option<usize> {
        self.by_hash
            .get(&sub.identity_hash())?
            .iter()
            .copied()
            .find(|&i| self.shapes[i].is_same(sub))
    }
}

/// Faces, edges and vertices looked up by identity, each with a value.
pub(crate) struct ShapeMap<T>(HashMap<u64, Vec<(Shape, T)>>);

impl<T: Copy> ShapeMap<T> {
    /// The faces, edges and vertices of every shape, valued by its own value.
    pub(crate) fn of(shapes: impl IntoIterator<Item = (T, Shape)>) -> Self {
        let mut map: HashMap<u64, Vec<(Shape, T)>> = HashMap::new();
        for (value, shape) in shapes {
            for kind in [SubshapeKind::Face, SubshapeKind::Edge, SubshapeKind::Vertex] {
                for sub in subshapes_of_kind(&shape, kind) {
                    map.entry(sub.identity_hash())
                        .or_default()
                        .push((sub, value));
                }
            }
        }
        Self(map)
    }

    pub(crate) fn get(&self, sub: &Shape) -> Option<T> {
        self.0
            .get(&sub.identity_hash())?
            .iter()
            .find(|(s, _)| s.is_same(sub))
            .map(|(_, value)| *value)
    }

    /// Whether a face, edge or vertex of `shape` is one of these.
    pub(crate) fn shares_with(&self, shape: &Shape) -> bool {
        [SubshapeKind::Face, SubshapeKind::Edge, SubshapeKind::Vertex]
            .into_iter()
            .flat_map(|kind| subshapes_of_kind(shape, kind))
            .any(|sub| self.get(&sub).is_some())
    }
}

pub(crate) fn subshapes_of_kind(shape: &Shape, kind: SubshapeKind) -> Vec<Shape> {
    match kind {
        SubshapeKind::Face => shape.faces().map(|f| Shape::from_face(&f)).collect(),
        SubshapeKind::Edge => shape.edges().map(|e| Shape::from_edge(&e)).collect(),
        SubshapeKind::Vertex => shape.vertices().map(|v| Shape::from_vertex(&v)).collect(),
    }
}

/// Fingerprints already measured, by [`Shape::is_equal`] since a plane's normal follows the orientation.
#[derive(Default)]
struct Measured(HashMap<u64, Vec<LiveSubshape>>);

impl Measured {
    /// Shapes with their fingerprints, ordered by centroid then size.
    fn sorted(&mut self, shapes: Vec<Shape>) -> Vec<LiveSubshape> {
        let live: Vec<LiveSubshape> = shapes
            .into_iter()
            .map(|shape| {
                let slot = self.0.entry(shape.identity_hash()).or_default();
                if let Some(known) = slot.iter().find(|l| l.shape.is_equal(&shape)) {
                    return known.clone();
                }
                let live = LiveSubshape {
                    fingerprint: NameRegistry::fingerprint(&shape),
                    shape,
                };
                slot.push(live.clone());
                live
            })
            .collect();
        sort_by_fingerprint(live, |l| l.fingerprint)
    }
}

/// A piece of a wall with the thread around it.
#[derive(Debug, Clone)]
pub struct WallRun {
    /// What is left of the wall, one face without a thread.
    pub strips: Vec<Face>,
    /// The faces the thread cut into it.
    pub thread: Vec<Face>,
    /// The edges of all of them, by identity.
    edges: HashSet<u64>,
}

fn edges_of(face: &Face) -> HashSet<u64> {
    let edges = face.edges();
    edges
        .map(|edge| Shape::from_edge(&edge).identity_hash())
        .collect()
}

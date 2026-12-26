//! Bookkeeping that maps semantic names to live subshapes during a walk.

use super::name::{
    sort_by_fingerprint, sort_parents, untwined_parents, Fingerprint, GeometryKey, NameTag,
    RefSelector, SubshapeKind, TopoName, TopoRef,
};
use super::split_pieces::{SplitPiece, SplitPieces};
use nalgebra::Point3;
use occara::shape::{CurveType, Face, Shape, ShapeCopy, ShapeHistory, SurfaceType};
use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};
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
    /// The loft steps, whose sides carry numbers that a changed section can hand to another side.
    lofts: BTreeSet<Uuid>,
    /// The pieces of the Splits so far.
    split_pieces: SplitPieces,
}

/// A name with the live subshapes it resolves to.
pub(crate) type Entry = (Arc<TopoName>, Vec<LiveSubshape>);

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
            .map_or(&[], |&index| self.entries[index].1.as_slice())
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
            let single = self.resolve_single(r).and_then(Shape::as_face);
            return single.into_iter().collect();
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
        let hash = live.shape.identity_hash();
        let index = if let Some(&index) = self.by_name.get(&name) {
            if self
                .resolve(&name)
                .iter()
                .any(|s| s.shape.is_same(&live.shape))
            {
                return;
            }
            Arc::make_mut(&mut self.entries)[index].1.push(live);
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
            Arc::make_mut(&mut self.entries).push((name, vec![live]));
            index
        };
        let holders = Arc::make_mut(&mut self.by_shape).entry(hash).or_default();
        if !holders.contains(&index) {
            holders.push(index);
        }
    }

    /// How many names it holds.
    #[must_use]
    pub fn count(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// An empty registry that knows the same lofts and pieces of Splits, for names copied over from this one.
    #[must_use]
    pub fn emptied(&self) -> Self {
        Self {
            lofts: self.lofts.clone(),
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

    /// Notes the lofts `other` knows, whose names are copied into this one.
    pub(crate) fn note_lofts_of(&mut self, other: &Self) {
        self.lofts.extend(&other.lofts);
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
        let mut by_name = HashMap::with_capacity(self.entries.len());
        let mut by_shape: HashMap<u64, Vec<usize>> = HashMap::new();
        let mut counted = Counted::default();
        for (index, (name, live)) in self.entries.iter().enumerate() {
            by_name.entry(Arc::clone(name)).or_insert(index);
            if name.holds_later_twin() {
                counted.add_later(name, index);
            }
            for sub in live {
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
        let mut next: Vec<Entry> = Vec::new();
        // A face holding several names is modified once per name, so each fragment is measured once.
        let mut measured = Measured::default();

        for (name, live_shapes) in Arc::unwrap_or_clone(std::mem::take(&mut self.entries)) {
            let mut remapped: Vec<LiveSubshape> = Vec::new();
            let push = |remapped: &mut Vec<LiveSubshape>, live: LiveSubshape| {
                if remapped.iter().all(|x| !x.shape.is_same(&live.shape)) {
                    remapped.push(live);
                }
            };
            for live in live_shapes {
                let modified = history.modified(&live.shape);
                if modified.is_empty() {
                    // Fillet and chamfer builders call untouched edges and vertices deleted.
                    if in_result.get(&live.shape).is_some() {
                        push(&mut remapped, live);
                    }
                } else if !history.is_deleted(&live.shape) {
                    // `RefSelector::Fragment` indexes into the deterministic order.
                    for frag in measured.sorted(modified) {
                        push(&mut remapped, frag);
                    }
                }
            }
            if !remapped.is_empty() {
                next.push((name, remapped));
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
            live.retain(|sub| in_model.get(&sub.shape).is_some());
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
            for live in live {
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
        for ((_, live), position) in entries.iter_mut().zip(&positions) {
            let on: Vec<(Option<usize>, LiveSubshape)> =
                live.drain(..).map(|l| (solid_of(&l), l)).collect();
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
                    split.into_iter().map(|(_, l)| l).collect::<Vec<_>>(),
                ));
            }
            *live = on.into_iter().map(|(_, l)| l).collect();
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
        let faces = Indexed::of(model, SubshapeKind::Face);
        let reversed = |s: &Shape| s.as_face().is_some_and(|f| f.is_reversed());
        for live in Arc::make_mut(&mut self.entries)
            .iter_mut()
            .flat_map(|(_, live)| live)
        {
            let Some(index) = faces.find(&live.shape) else {
                continue;
            };
            let in_model = &faces.shapes[index];
            if reversed(in_model) != reversed(&live.shape) {
                live.shape = in_model.clone();
                if let GeometryKey::Plane { normal } = &mut live.fingerprint.geometry {
                    *normal = normal.map(|c| -c);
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

    /// What picks the subshape `r` resolves to.
    pub(crate) fn found_by(&self, r: &TopoRef) -> FoundBy {
        self.resolution(r).1
    }

    /// What `r` resolves to, and what found it.
    fn resolution(&self, r: &TopoRef) -> (Vec<&Shape>, FoundBy) {
        let live = self.resolve_or_twins(&r.name);
        if live.is_empty() {
            return match self.by_neighbors(&self.repair_candidates(r), r).as_slice() {
                [only] => (vec![&only.shape], FoundBy::Neighbors),
                _ => self.repair(r).map_or_else(
                    || (Vec::new(), FoundBy::Name),
                    |found| (vec![found], FoundBy::Fingerprint),
                ),
            };
        }
        let chosen = match r.selector {
            RefSelector::All => {
                let all = live.iter().map(|l| &l.shape).collect();
                return (all, FoundBy::Name);
            }
            RefSelector::Fragment { index } => sort_by_fingerprint(live.clone(), |l| l.fingerprint)
                .get(index as usize)
                .map(|l| &l.shape),
            RefSelector::Single => {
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
                        pick_by_fingerprint(&best, &r.fingerprint)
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
            .flat_map(|(_, live)| live)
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
                    .is_none_or(|nearest| !nearest.is_same(chosen));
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
        for side in sides.flat_map(|(_, live)| live) {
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
            .flat_map(|(_, live)| live);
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

    /// The pieces of the edge `r` was picked on: the one it resolves to, every piece when an
    /// earlier step split the edge since, none when it is gone. `around` gives the sorted names of
    /// the faces around a subshape.
    pub(crate) fn edge_pieces(
        &self,
        r: &TopoRef,
        around: impl FnOnce(&Shape) -> Vec<TopoName>,
    ) -> Vec<&Shape> {
        let chosen = self.resolve_single(r);
        let live = self.resolve_or_twins(&r.name);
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

    /// Every live piece of the subshape `name` stands for, each once with its own name: the ones
    /// sharing the name and the ones a split left on other solids.
    #[must_use]
    pub(crate) fn pieces(&self, name: &TopoName) -> Vec<(&TopoName, &LiveSubshape)> {
        let whole = name.uncut();
        let mut pieces: Vec<(&TopoName, &LiveSubshape)> = Vec::new();
        for (name, live) in self.entries.iter().filter(|(n, _)| n.uncut() == whole) {
            for live in live {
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

    /// Repairs only the names of `steps` from now on, every name with `None`.
    pub(crate) fn repair_only(&mut self, steps: Option<HashSet<Uuid>>) {
        self.repairable = steps;
    }

    /// Repairs a reference whose name is gone, by its neighbors first, then by its fingerprint.
    fn repair(&self, r: &TopoRef) -> Option<&Shape> {
        let candidates = self.repair_candidates(r);
        let near = self.by_neighbors(&candidates, r);
        if near.len() != 1 && r.name.holds_later_twin() {
            if let Some(found) = self.renumbered_twin(&candidates, r) {
                return Some(found);
            }
        }
        match near.as_slice() {
            [only] => Some(&only.shape),
            [] => pick_by_fingerprint(&candidates, &r.fingerprint),
            several => pick_by_fingerprint(several, &r.fingerprint),
        }
    }

    /// The one of `candidates` with `r`'s fingerprint whose name differs from `r`'s in its twins only.
    /// The later twins are numbered anew when an earlier face is unpicked, so the neighbors may
    /// speak for another one.
    fn renumbered_twin<'a>(
        &'a self,
        candidates: &[&'a LiveSubshape],
        r: &TopoRef,
    ) -> Option<&'a Shape> {
        let mut matching = candidates.iter().filter(|c| {
            c.fingerprint.matches(&r.fingerprint)
                && self
                    .name_of(&c.shape)
                    .is_some_and(|name| name.alike_but_pieces(&r.name))
        });
        match (matching.next(), matching.next()) {
            (Some(only), None) => Some(&only.shape),
            _ => None,
        }
    }

    /// The live subshapes of `r`'s kind, each once, none when `r`'s step may not be repaired.
    fn repair_candidates(&self, r: &TopoRef) -> Vec<&LiveSubshape> {
        // A pick on a suppressed or deleted step fails rather than moving onto another step's subshape.
        if self
            .repairable
            .as_ref()
            .is_some_and(|steps| !steps.contains(&r.name.step))
        {
            return Vec::new();
        }
        // A face merged from two named faces holds both names but is one candidate.
        let mut seen: HashMap<u64, Vec<&Shape>> = HashMap::new();
        self.entries
            .iter()
            .filter(|(n, _)| n.kind == r.name.kind)
            .flat_map(|(_, live)| live)
            .filter(|l| {
                let same = seen.entry(l.shape.identity_hash()).or_default();
                let fresh = same.iter().all(|s| !s.is_same(&l.shape));
                if fresh {
                    same.push(&l.shape);
                }
                fresh
            })
            .collect()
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
        let neighbor_vertices: Vec<Indexed> = r
            .adjacency
            .iter()
            .map(|n| {
                let mut vertices = Indexed::default();
                for live in self.resolve_or_twins(n) {
                    vertices.extend(subshapes_of_kind(&live.shape, SubshapeKind::Vertex));
                }
                vertices
            })
            .collect();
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

/// What picked the subshape a reference resolves to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FoundBy {
    /// Its name, with its index or neighbors among several subshapes of that name.
    Name,
    Neighbors,
    Fingerprint,
}

/// Score under which fingerprint repair accepts a candidate.
const REPAIR_SCORE: f64 = 0.25;

/// How much better than the second best candidate the best must score.
const REPAIR_MARGIN: f64 = 0.1;

/// How far from its old place a numbered side of a loft may lie, over the way to the next side.
const NEAREST_RATIO: f64 = 1.0 / 3.0;

/// Largest angle, as its cosine, between a target's and a candidate's direction.
const REPAIR_COS_ANGLE: f64 = 0.984_807_753_012_208; // cos(10 degrees)

/// Largest relative change of a radius or angle.
const REPAIR_RATIO: f64 = 0.1;

/// The best candidate on the same kind of geometry, accepted when its score is
/// under [`REPAIR_SCORE`] and beats the second best by [`REPAIR_MARGIN`].
fn pick_by_fingerprint<'a>(
    candidates: &[&'a LiveSubshape],
    target: &Fingerprint,
) -> Option<&'a Shape> {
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
            Some(&winner.shape)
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
            let slots = self.by_hash.entry(sub.identity_hash()).or_default();
            if slots.iter().all(|&i| !self.shapes[i].is_same(&sub)) {
                slots.push(self.shapes.len());
                self.shapes.push(sub);
            }
        }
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

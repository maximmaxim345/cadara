//! Bookkeeping that maps semantic names to live subshapes during a walk.

use super::name::{
    sort_by_fingerprint, sort_parents, untwined_parents, Fingerprint, GeometryKey, NameTag,
    RefSelector, SubshapeKind, TopoName, TopoRef,
};
use occara::shape::{CurveType, Shape, ShapeHistory, SurfaceType};
use sketch_solver::math;
use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use uuid::Uuid;

/// Maps semantic [`TopoName`]s to live subshapes of the model being built.
#[derive(Debug, Clone, Default)]
pub struct NameRegistry {
    entries: Vec<(TopoName, Vec<LiveSubshape>)>,
    /// Position in `entries` of each name.
    by_name: HashMap<TopoName, usize>,
    /// Positions in `entries` of the names holding a live subshape, by its identity hash.
    by_shape: HashMap<u64, Vec<usize>>,
    counted: Box<Counted>,
    /// The steps whose lost names may be repaired, `None` for every step.
    repairable: Option<HashSet<Uuid>>,
    /// Gathered from `entries` when first asked for.
    gathered: OnceLock<Box<Gathered>>,
}

#[derive(Debug, Clone, Default)]
struct Gathered {
    /// Positions in the entries by [`TopoName::without_order`].
    alike: HashMap<TopoName, Vec<usize>>,
    /// See [`NameRegistry::holes`].
    holes: HashMap<Uuid, BTreeMap<u32, [f64; 3]>>,
}

/// What the names in `entries` say about their order, boxed to keep the registry small.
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
            .map(|(_, name, fingerprint)| (name, fingerprint))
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
        let hash = live.shape.identity_hash();
        let index = if let Some(&index) = self.by_name.get(&name) {
            let existing = &mut self.entries[index].1;
            if existing.iter().any(|s| s.shape.is_same(&live.shape)) {
                return;
            }
            existing.push(live);
            index
        } else {
            self.by_name.insert(name.clone(), self.entries.len());
            if name.holds_later_twin() {
                let index = self.entries.len();
                self.counted.add_later(&name, index);
            }
            self.entries.push((name, vec![live]));
            self.counted.positions.take();
            self.entries.len() - 1
        };
        let holders = self.by_shape.entry(hash).or_default();
        if !holders.contains(&index) {
            holders.push(index);
        }
    }

    /// How many names it holds.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn entries(&self) -> &[(TopoName, Vec<LiveSubshape>)] {
        &self.entries
    }

    pub(crate) fn from_entries(entries: Vec<(TopoName, Vec<LiveSubshape>)>) -> Self {
        let mut registry = Self {
            entries,
            ..Self::default()
        };
        registry.reindex();
        registry
    }

    /// Rebuilds the lookups after `entries` changed as a whole.
    fn reindex(&mut self) {
        self.gathered.take();
        self.by_name.clear();
        self.by_shape.clear();
        self.counted.later.clear();
        self.counted.positions.take();
        for (index, (name, live)) in self.entries.iter().enumerate() {
            self.by_name.entry(name.clone()).or_insert(index);
            if name.holds_later_twin() {
                self.counted.add_later(name, index);
            }
            for sub in live {
                let holders = self.by_shape.entry(sub.shape.identity_hash()).or_default();
                if !holders.contains(&index) {
                    holders.push(index);
                }
            }
        }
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
        for (name, _) in &self.entries {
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
        let mut next: Vec<(TopoName, Vec<LiveSubshape>)> = Vec::new();
        // A face holding several names is modified once per name, so each fragment is measured once.
        let mut measured = Measured::default();

        for (name, live_shapes) in std::mem::take(&mut self.entries) {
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

        self.entries = next;
        self.reindex();
    }

    /// Drops the subshapes that are not part of `model`.
    pub(crate) fn retain_in(&mut self, model: &Shape) {
        let in_model = ShapeMap::of([((), model.clone())]);
        for (_, live) in &mut self.entries {
            live.retain(|sub| in_model.get(&sub.shape).is_some());
        }
        self.entries.retain(|(_, live)| !live.is_empty());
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
        self.entries.extend(other.entries);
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
        for (name, _) in &mut self.entries {
            if name.is_later_twin() {
                continue;
            }
            if let Some(times) = used.get(&name.before_later_twins()) {
                *name = name.clone().later_twin(*times);
            }
        }
        self.reindex();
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
                (positions[index], &self.entries[index].0)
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
        for ((_, live), position) in self.entries.iter_mut().zip(&positions) {
            let on: Vec<(Option<usize>, LiveSubshape)> =
                live.drain(..).map(|l| (solid_of(&l), l)).collect();
            let solids = on_solids.entry(*position).or_default();
            solids.extend(on.iter().filter_map(|(s, _)| *s));
            solids.sort_unstable();
            solids.dedup();
            placed.push(on);
        }
        let mut pieces = Vec::new();
        for (((name, live), position), mut on) in
            self.entries.iter_mut().zip(&positions).zip(placed)
        {
            // Twins of one shared name number their pieces by the solids of all of them.
            for (index, solid) in (1..).zip(on_solids[position].iter().skip(1)) {
                let (split, rest) = on.into_iter().partition(|(s, _)| *s == Some(*solid));
                on = rest;
                if split.is_empty() {
                    continue;
                }
                pieces.push((
                    TopoName {
                        step,
                        kind: name.kind,
                        tag: NameTag::SplitPiece { index },
                        parents: vec![name.clone()],
                    },
                    split.into_iter().map(|(_, l)| l).collect::<Vec<_>>(),
                ));
            }
            *live = on.into_iter().map(|(_, l)| l).collect();
        }
        self.entries.extend(pieces);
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
        for live in self.entries.iter_mut().flat_map(|(_, live)| live) {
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

    /// Whether `r` resolves by its fingerprint to another subshape than its name, index or neighbors pick, or with its name gone.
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
            return match self.repairs().repair(r) {
                None => (Vec::new(), FoundBy::Name),
                Some((found, false)) => (vec![found], FoundBy::Neighbors),
                Some((found, true)) => (vec![found], FoundBy::Fingerprint),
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
        let renumbered = (r.name.holds_order_index()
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
                || (chosen.into_iter().collect(), FoundBy::Name),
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

    /// The one live subshape of `name`, its twins or the names numbered alike whose fingerprint matches `fingerprint`.
    #[must_use]
    pub fn matching_alike(
        &self,
        name: &TopoName,
        fingerprint: &Fingerprint,
    ) -> Option<&LiveSubshape> {
        let ordered = name.holds_order_index();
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

    /// The live subshapes named like `name` but for an order, see [`TopoName::without_order`], each
    /// once.
    #[must_use]
    pub fn alike(&self, name: &TopoName) -> Vec<&LiveSubshape> {
        let by_name = &self.gathered().alike;
        let mut alike: Vec<&LiveSubshape> = Vec::new();
        let named = by_name.get(&name.without_order()).into_iter().flatten();
        for live in named.flat_map(|&index| &self.entries[index].1) {
            if alike.iter().all(|other| !other.shape.is_same(&live.shape)) {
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
        let before = named.iter().filter(|(other, _)| other < name);
        let after = named.iter().filter(|(other, _)| other > name);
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

    /// The live subshapes of `name`, else of the twins it once named alike, see [`TopoName::untwins_to`].
    #[must_use]
    pub fn resolve_or_twins(&self, name: &TopoName) -> Vec<&LiveSubshape> {
        let live = self.resolve_as_before(name);
        if live.is_empty() {
            self.twins_of(name)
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

    /// The live subshapes of the twins `shared` named alike before they had names of their own.
    fn twins_of(&self, shared: &TopoName) -> Vec<&LiveSubshape> {
        let mut twins = Vec::new();
        for (_, live) in self
            .entries
            .iter()
            .filter(|(name, _)| name != shared && name.untwins_to(shared))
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
                    pieces.push((name, live));
                }
            }
        }
        pieces
    }

    /// The live subshapes of `name` with the pieces of them a split left on other solids, each once.
    #[must_use]
    pub fn pieces_of(&self, name: &TopoName) -> Vec<&LiveSubshape> {
        let mut pieces = self.resolve_or_twins(name);
        let split = self.entries.iter().filter(|(piece, _)| {
            piece.before_split().is_some() && piece != name && piece.is_piece_of(name)
        });
        for piece in split.flat_map(|(_, live)| live) {
            if pieces.iter().all(|p| !p.shape.is_same(&piece.shape)) {
                pieces.push(piece);
            }
        }
        pieces
    }

    /// How many of the names in `adjacency` hold a subshape touching `candidate`, the pieces of
    /// [`Self::pieces_of`] included, so the piece of a split that kept the names counts no more.
    #[must_use]
    pub fn touched(&self, candidate: &Shape, adjacency: &[TopoName]) -> usize {
        adjacency
            .iter()
            .filter(|name| {
                self.pieces_of(name)
                    .iter()
                    .any(|piece| touches(candidate, &piece.shape))
            })
            .count()
    }

    fn adjacency_score(&self, candidate: &Shape, adjacency: &[TopoName]) -> usize {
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

    /// What references whose names are gone may be repaired to, gathered once for all of them.
    #[must_use]
    pub fn repairs(&self) -> Repairs<'_> {
        Repairs {
            names: self,
            kinds: Default::default(),
        }
    }
}

/// Repairs references whose names are gone, see [`NameRegistry::repairs`].
pub struct Repairs<'a> {
    names: &'a NameRegistry,
    /// The candidates of each [`SubshapeKind`], gathered when first asked for.
    kinds: [OnceLock<Candidates<'a>>; 3],
}

impl<'a> Repairs<'a> {
    /// The subshape a reference whose name is gone is repaired to, by its neighbors first, then
    /// by its fingerprint, and whether the fingerprint chose it.
    #[must_use]
    pub fn repair(&self, r: &TopoRef) -> Option<(&'a Shape, bool)> {
        // A pick on a suppressed or deleted step fails rather than moving onto another step's subshape.
        if self
            .names
            .repairable
            .as_ref()
            .is_some_and(|steps| !steps.contains(&r.name.step))
        {
            return None;
        }
        let candidates = self.kinds[r.name.kind as usize]
            .get_or_init(|| Candidates::of(self.names, r.name.kind));
        let near = candidates.by_neighbors(self.names, r);
        if near.len() != 1 && r.name.holds_later_twin() {
            if let Some(found) = candidates.renumbered_twin(self.names, r) {
                return Some((found, true));
            }
        }
        match near.as_slice() {
            [only] => Some((&only.shape, false)),
            [] => pick_by_fingerprint(&candidates.live, &r.fingerprint).map(|s| (s, true)),
            several => pick_by_fingerprint(several, &r.fingerprint).map(|s| (s, true)),
        }
    }
}

impl std::fmt::Debug for Repairs<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Repairs").finish_non_exhaustive()
    }
}

/// The named subshapes of one kind.
struct Candidates<'a> {
    live: Vec<&'a LiveSubshape>,
    corners: Mutex<Corners>,
}

/// The corners of the candidates looked at so far.
#[derive(Default)]
struct Corners {
    vertices: Indexed,
    /// The corners of a candidate as positions in `vertices`, by its place in the list.
    of: HashMap<usize, Vec<usize>>,
}

impl Corners {
    fn positions(vertices: &mut Indexed, shape: &Shape) -> Vec<usize> {
        subshapes_of_kind(shape, SubshapeKind::Vertex)
            .into_iter()
            .map(|vertex| vertices.insert(vertex))
            .collect()
    }

    /// The corners of candidate `index`, which is `shape`.
    fn of(&mut self, index: usize, shape: &Shape) -> &[usize] {
        let vertices = &mut self.vertices;
        self.of
            .entry(index)
            .or_insert_with(|| Self::positions(vertices, shape))
    }
}

impl<'a> Candidates<'a> {
    /// The live subshapes of `kind`, each once.
    fn of(names: &'a NameRegistry, kind: SubshapeKind) -> Self {
        // A face merged from two named faces holds both names but is one candidate.
        let mut seen: HashMap<u64, Vec<&Shape>> = HashMap::new();
        let live: Vec<&LiveSubshape> = names
            .entries
            .iter()
            .filter(|(n, _)| n.kind == kind)
            .flat_map(|(_, live)| live)
            .filter(|l| {
                let same = seen.entry(l.shape.identity_hash()).or_default();
                let fresh = same.iter().all(|s| !s.is_same(&l.shape));
                if fresh {
                    same.push(&l.shape);
                }
                fresh
            })
            .collect();
        Self {
            live,
            corners: Mutex::default(),
        }
    }

    /// The one with `r`'s fingerprint whose name differs from `r`'s in its twins only.
    /// The later twins are numbered anew when an earlier face is unpicked, so the neighbors may
    /// speak for another one.
    fn renumbered_twin(&self, names: &NameRegistry, r: &TopoRef) -> Option<&'a Shape> {
        let mut matching = self.live.iter().filter(|c| {
            c.fingerprint.matches(&r.fingerprint)
                && names
                    .name_of(&c.shape)
                    .is_some_and(|name| name.alike_but_pieces(&r.name))
        });
        match (matching.next(), matching.next()) {
            (Some(only), None) => Some(&only.shape),
            _ => None,
        }
    }

    /// The same-facing candidates touching the most of `r`'s stored neighbors, if more than half.
    fn by_neighbors(&self, names: &NameRegistry, r: &TopoRef) -> Vec<&'a LiveSubshape> {
        if r.adjacency.is_empty() || r.fingerprint.geometry == GeometryKey::Unknown {
            return Vec::new();
        }
        let mut corners = self.corners.lock().expect("reading corners never panics");
        let neighbor_vertices: Vec<HashSet<usize>> = r
            .adjacency
            .iter()
            .map(|n| {
                names
                    .resolve_or_twins(n)
                    .into_iter()
                    .flat_map(|live| Corners::positions(&mut corners.vertices, &live.shape))
                    .collect()
            })
            .collect();
        let scored: Vec<(usize, &'a LiveSubshape)> = self
            .live
            .iter()
            .enumerate()
            .filter(|(_, c)| facing_alike(&c.fingerprint.geometry, &r.fingerprint.geometry))
            .map(|(index, c)| {
                let corners = corners.of(index, &c.shape);
                let touching = neighbor_vertices
                    .iter()
                    .filter(|vertices| corners.iter().any(|v| vertices.contains(v)))
                    .count();
                (touching, *c)
            })
            .collect();
        drop(corners);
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
    let distance = candidate
        .centroid
        .iter()
        .zip(&target.centroid)
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f64>()
        .sqrt();
    let resized = (candidate.size - target.size).abs() / target.size.max(1e-9);
    distance / scale + if target.size > 0.0 { resized } else { 0.0 }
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
        let Surroundings {
            faces,
            vertices,
            vertex_faces,
        } = &*self.surroundings;
        let mut names: Vec<TopoName> = sub
            .vertices()
            .filter_map(|v| vertices.find(&Shape::from_vertex(&v)))
            .flat_map(|v| &vertex_faces[v])
            .map(|&f| &faces.shapes[f])
            .filter(|face| !face.is_same(sub))
            .filter_map(|face| self.names.name_of(face).cloned())
            .collect();
        names.sort_unstable();
        names.dedup();
        names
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
            self.insert(sub);
        }
    }

    /// The position of `sub`, which is added when it is new.
    fn insert(&mut self, sub: Shape) -> usize {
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

fn subshapes_of_kind(shape: &Shape, kind: SubshapeKind) -> Vec<Shape> {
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

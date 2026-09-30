//! Bookkeeping that maps semantic names to live subshapes during a walk.

use super::name::{Fingerprint, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef};
use occara::shape::{Shape, ShapeHistory, ShapeOperation, ShapeType};
use uuid::Uuid;

/// Maps semantic [`TopoName`]s to live subshapes of the model being built.
///
/// Backed by a plain vector, model sizes stay small at this stage.
// ponytail: linear scans, switch to an id-keyed map if walks get slow
#[derive(Debug, Clone, Default)]
pub struct NameRegistry {
    entries: Vec<(TopoName, Vec<LiveSubshape>)>,
}

/// One live B-Rep subshape a semantic name currently resolves to.
#[derive(Debug, Clone)]
pub struct LiveSubshape {
    pub shape: Shape,
    pub fingerprint: Fingerprint,
}

impl NameRegistry {
    /// Returns the live subshapes this name currently resolves to.
    #[must_use]
    pub fn resolve(&self, name: &TopoName) -> &[LiveSubshape] {
        self.entries
            .iter()
            .find(|(n, _)| n == name)
            .map_or(&[], |(_, live)| live.as_slice())
    }

    /// Returns the semantic name pointing at this subshape, if any.
    #[must_use]
    pub fn name_of(&self, sub: &Shape) -> Option<&TopoName> {
        self.entries
            .iter()
            .find(|(_, live)| live.iter().any(|s| s.shape.is_same(sub)))
            .map(|(n, _)| n)
    }

    /// Registers a subshape created by the current step. Ignores duplicates under
    /// the same semantic name so callers can over-report safely.
    pub fn insert(&mut self, name: TopoName, sub: Shape) {
        let live = LiveSubshape {
            fingerprint: Self::fingerprint(&sub),
            shape: sub,
        };
        if let Some((_, existing)) = self.entries.iter_mut().find(|(n, _)| *n == name) {
            if existing.iter().all(|s| !s.shape.is_same(&live.shape)) {
                existing.push(live);
            }
        } else {
            self.entries.push((name, vec![live]));
        }
    }

    /// Geometric snapshot of a subshape: centroid plus area/length/0.0.
    ///
    /// # Panics
    /// Panics if the kernel misreports a shape's type, which indicates a bug
    /// in the occara bindings.
    #[must_use]
    pub fn fingerprint(sub: &Shape) -> Fingerprint {
        match sub.shape_type() {
            ShapeType::Face => {
                let face = sub.as_face().expect("shape type checked above");
                let c = face.centroid();
                Fingerprint {
                    centroid: [c.x(), c.y(), c.z()],
                    size: face.area(),
                }
            }
            ShapeType::Edge => {
                let edge = sub.as_edge().expect("shape type checked above");
                let c = edge.centroid();
                Fingerprint {
                    centroid: [c.x(), c.y(), c.z()],
                    size: edge.length(),
                }
            }
            ShapeType::Vertex => {
                let p = sub.as_vertex().expect("shape type checked above").point();
                Fingerprint {
                    centroid: [p.x(), p.y(), p.z()],
                    size: 0.0,
                }
            }
            _ => Fingerprint {
                centroid: [0.0; 3],
                size: 0.0,
            },
        }
    }

    /// Remaps every tracked name through one kernel operation and assigns
    /// diagnostic-only names to unattributed new subshapes owned by `step`.
    pub fn apply_operation(&mut self, op: &ShapeOperation, step: Uuid, result: &Shape) {
        self.apply_history(op, result);
        self.name_unclaimed_diagnostics(step, result);
    }

    /// Remaps every tracked name through one kernel operation without naming
    /// new topology, callers claim generated subshapes and diagnostics after.
    pub fn apply_history(&mut self, history: &(impl ShapeHistory + ?Sized), result: &Shape) {
        let mut next: Vec<(TopoName, Vec<LiveSubshape>)> = Vec::new();

        for (name, live_shapes) in std::mem::take(&mut self.entries) {
            let mut remapped: Vec<LiveSubshape> = Vec::new();
            let push = |remapped: &mut Vec<LiveSubshape>, shape: Shape| {
                if remapped.iter().all(|x| !x.shape.is_same(&shape)) {
                    remapped.push(LiveSubshape {
                        fingerprint: Self::fingerprint(&shape),
                        shape,
                    });
                }
            };
            for live in live_shapes {
                let sub = live.shape;
                if history.is_deleted(&sub) {
                    continue;
                }
                let modified = history.modified(&sub);
                if modified.is_empty() {
                    // Untouched: keep it if it still exists in the result.
                    if contains_same(result, &sub) {
                        push(&mut remapped, sub);
                    }
                } else {
                    // A split maps the semantic name to several live fragments,
                    // kept in deterministic order (RefSelector::Fragment
                    // indexes into it).
                    for frag in sorted_deterministic(modified) {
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
    }

    /// Adds all entries of `other`, used when a feature merges freshly named
    /// topology into the model registry before a boolean remap.
    pub(crate) fn merge(&mut self, other: Self) {
        self.entries.extend(other.entries);
    }

    /// Renames the subshapes of every name that lie on other solids of
    /// `model` than its largest one, so no name spans two solids.
    pub(crate) fn separate_solids(&mut self, step: Uuid, model: &Shape) {
        let mut solids: Vec<(f64, Shape)> =
            model.solids().into_iter().map(|s| (s.mass(), s)).collect();
        if solids.len() < 2 {
            return;
        }
        solids.sort_by(|(a, _), (b, _)| b.total_cmp(a));
        let contents: Vec<Vec<Shape>> = solids
            .iter()
            .map(|(_, solid)| {
                [SubshapeKind::Face, SubshapeKind::Edge, SubshapeKind::Vertex]
                    .into_iter()
                    .flat_map(|kind| subshapes_of_kind(solid, kind))
                    .collect()
            })
            .collect();
        let solid_of = |sub: &LiveSubshape| {
            contents
                .iter()
                .position(|c| c.iter().any(|s| s.is_same(&sub.shape)))
        };
        let mut pieces = Vec::new();
        for (name, live) in &mut self.entries {
            if matches!(name.tag, NameTag::UnnamedDiagnostic { .. }) {
                continue;
            }
            let mut on: Vec<(Option<usize>, LiveSubshape)> =
                live.drain(..).map(|l| (solid_of(&l), l)).collect();
            let mut on_solids: Vec<usize> = on.iter().filter_map(|(s, _)| *s).collect();
            on_solids.sort_unstable();
            on_solids.dedup();
            for (index, solid) in (1..).zip(on_solids.iter().skip(1)) {
                let (split, rest) = on.into_iter().partition(|(s, _)| *s == Some(*solid));
                on = rest;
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
    }

    /// Assigns diagnostic-only names to result subshapes no semantic entry points at.
    /// Deterministic: candidates sorted by centroid before indexing.
    pub fn name_unclaimed_diagnostics(&mut self, step: Uuid, result: &Shape) {
        for kind in [SubshapeKind::Face, SubshapeKind::Edge, SubshapeKind::Vertex] {
            let unclaimed: Vec<Shape> = subshapes_of_kind(result, kind)
                .into_iter()
                .filter(|s| self.name_of(s).is_none())
                .collect();
            let first = self.diagnostic_count(step, kind);
            for (index, sub) in (first..).zip(sorted_deterministic(unclaimed)) {
                self.insert(
                    TopoName {
                        step,
                        kind,
                        tag: NameTag::UnnamedDiagnostic { index },
                        parents: vec![],
                    },
                    sub,
                );
            }
        }
    }

    /// Resolves a user reference: exact semantic name first, then selector/adjacency,
    /// then nearest fingerprint repair of the same kind.
    ///
    /// Returns an empty vector on ambiguity or no acceptable candidate, callers
    /// turn that into a step error rather than picking arbitrarily.
    #[must_use]
    pub fn resolve_all(&self, r: &TopoRef) -> Vec<&Shape> {
        let live = self.resolve(&r.name);
        if live.is_empty() {
            return self.fingerprint_repair(r).into_iter().collect();
        }
        match r.selector {
            RefSelector::All => live.iter().map(|l| &l.shape).collect(),
            RefSelector::Fragment { index } => {
                let mut sorted: Vec<&LiveSubshape> = live.iter().collect();
                sorted.sort_by_key(|a| a.fingerprint);
                sorted
                    .get(index as usize)
                    .map(|l| vec![&l.shape])
                    .unwrap_or_default()
            }
            RefSelector::Single => {
                if let [only] = live {
                    return vec![&only.shape];
                }
                let scores: Vec<usize> = live
                    .iter()
                    .map(|c| self.adjacency_score(&c.shape, &r.adjacency))
                    .collect();
                let max = scores.iter().copied().max().unwrap_or(0);
                let best: Vec<&LiveSubshape> = live
                    .iter()
                    .zip(&scores)
                    .filter(|(_, s)| **s == max)
                    .map(|(l, _)| l)
                    .collect();
                if let [only] = best.as_slice() {
                    return vec![&only.shape];
                }
                pick_by_fingerprint(&best, &r.fingerprint)
                    .into_iter()
                    .collect()
            }
        }
    }

    /// The one subshape a reference resolves to, `None` when it resolves to none or several.
    #[must_use]
    pub fn resolve_single(&self, r: &TopoRef) -> Option<&Shape> {
        match self.resolve_all(r).as_slice() {
            [single] => Some(single),
            _ => None,
        }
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

    fn diagnostic_count(&self, step: Uuid, kind: SubshapeKind) -> u32 {
        u32::try_from(
            self.entries
                .iter()
                .filter(|(n, _)| {
                    n.step == step
                        && n.kind == kind
                        && matches!(n.tag, NameTag::UnnamedDiagnostic { .. })
                })
                .count(),
        )
        .expect("diagnostic name count fits u32")
    }

    fn adjacency_score(&self, candidate: &Shape, adjacency: &[TopoName]) -> usize {
        adjacency
            .iter()
            .filter(|n| self.resolve(n).iter().any(|l| touches(candidate, &l.shape)))
            .count()
    }

    fn fingerprint_repair(&self, r: &TopoRef) -> Option<&Shape> {
        let candidates: Vec<&LiveSubshape> = self
            .entries
            .iter()
            .filter(|(n, _)| n.kind == r.name.kind)
            .flat_map(|(_, live)| live)
            .collect();
        pick_by_fingerprint(&candidates, &r.fingerprint)
    }
}

/// Centroid distance within which fingerprint repair accepts a candidate.
const REPAIR_TOLERANCE: f64 = 0.1;

/// Nearest candidate by centroid, accepted only within [`REPAIR_TOLERANCE`] and 10% size.
fn pick_by_fingerprint<'a>(
    candidates: &[&'a LiveSubshape],
    target: &Fingerprint,
) -> Option<&'a Shape> {
    let winner = candidates.iter().min_by(|a, b| {
        centroid_distance(&a.fingerprint, target)
            .total_cmp(&centroid_distance(&b.fingerprint, target))
    })?;
    let distance = centroid_distance(&winner.fingerprint, target);
    let size_ok = (winner.fingerprint.size - target.size).abs() <= 0.1 * target.size.max(1e-9);
    (distance < REPAIR_TOLERANCE && size_ok).then_some(&winner.shape)
}

fn centroid_distance(a: &Fingerprint, b: &Fingerprint) -> f64 {
    a.centroid
        .iter()
        .zip(&b.centroid)
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f64>()
        .sqrt()
}

/// Whether two subshapes share at least one vertex.
fn touches(a: &Shape, b: &Shape) -> bool {
    a.vertices().any(|va| {
        let va = Shape::from_vertex(&va);
        b.vertices().any(|vb| va.is_same(&Shape::from_vertex(&vb)))
    })
}

fn contains_same(shape: &Shape, sub: &Shape) -> bool {
    kind_of(sub).is_some_and(|kind| {
        subshapes_of_kind(shape, kind)
            .into_iter()
            .any(|s| s.is_same(sub))
    })
}

fn kind_of(sub: &Shape) -> Option<SubshapeKind> {
    match sub.shape_type() {
        ShapeType::Face => Some(SubshapeKind::Face),
        ShapeType::Edge => Some(SubshapeKind::Edge),
        ShapeType::Vertex => Some(SubshapeKind::Vertex),
        _ => None,
    }
}

fn subshapes_of_kind(shape: &Shape, kind: SubshapeKind) -> Vec<Shape> {
    match kind {
        SubshapeKind::Face => shape.faces().map(|f| Shape::from_face(&f)).collect(),
        SubshapeKind::Edge => shape.edges().map(|e| Shape::from_edge(&e)).collect(),
        SubshapeKind::Vertex => shape.vertices().map(|v| Shape::from_vertex(&v)).collect(),
    }
}

/// Total order on shapes by centroid then size, `f64::total_cmp` per component.
/// Used everywhere a set of subshapes needs a reproducible order.
fn sorted_deterministic(shapes: Vec<Shape>) -> Vec<Shape> {
    let mut keyed: Vec<(Fingerprint, Shape)> = shapes
        .into_iter()
        .map(|s| (NameRegistry::fingerprint(&s), s))
        .collect();
    keyed.sort_by_key(|(a, _)| *a);
    keyed.into_iter().map(|(_, s)| s).collect()
}

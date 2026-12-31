//! Fillets of several sets of edges, each with its own radius.

use super::chain_ends::OpenChain;
use super::edge_feature::{
    builder, builds, edge_feature_error, failed_corner, normal_angle, size_that_builds,
    EdgeBuilder, EdgeFeature, Part, DIAGNOSED_CHAINS,
};
use super::WalkState;
use crate::built_model::BuiltModel;
use crate::number::Number;
use crate::operation::fillet::{ChainEnd, EndRadius, Fillet, FilletChange, FilletTarget};
use crate::operation::ModelingChange;
use crate::persistent_data::ModelingTransaction;
use crate::step_error::{
    lowercased, Corner, FilletError, Length, PickedEdge, StepWarning, WalkError,
};
use crate::topo::name::TopoRef;
use crate::topo::registry::Neighbors;
use occara::shape::{Edge, Face, Shape};
use uuid::Uuid;

/// Edges of a step taking a feature of one size.
pub(super) struct EdgeSet<'a> {
    /// The place among the sets of a step that has several.
    pub place: Option<usize>,
    /// The number holding the size.
    pub number: Number,
    pub feature: EdgeFeature<'a>,
    pub edges: Vec<Edge>,
    /// The place in the pick list of each edge.
    pub picks: Vec<Option<usize>>,
    /// The ends of a chain whose radius changes, the one with the set's own radius first.
    pub ends: Option<[RadiusEnd; 2]>,
}

/// The radius at one end of a chain.
pub(super) struct RadiusEnd {
    pub number: Number,
    pub radius: f64,
    pub vertex: Shape,
}

/// What a set of a fillet rounds before its edges are found in the body.
pub(super) struct SetTarget<'a> {
    /// The place among the sets of a fillet that has several.
    pub place: Option<usize>,
    /// The id of a further set.
    pub id: Option<Uuid>,
    pub target: &'a FilletTarget,
    pub radius: f64,
}

impl EdgeSet<'_> {
    pub(super) fn part(&self) -> Part<'_> {
        (self.feature, self.edges.iter().collect())
    }

    /// `message` naming this set in a step that has several.
    pub(super) fn message(&self, message: String) -> String {
        match self.place {
            Some(set) => format!("In set {}, {message}", set + 1),
            None => message,
        }
    }

    /// The pick `edge` belongs to, itself or on the chain of tangent edges of `contours` it lies on.
    fn pick_of(&self, edge: &Shape, contours: &[Vec<Shape>]) -> Option<PickedEdge> {
        let chain = contours.iter().find(|c| holds(c, edge));
        self.edges
            .iter()
            .zip(&self.picks)
            .find(|(picked, _)| {
                let picked = Shape::from_edge(picked);
                picked.is_same(edge) || chain.is_some_and(|c| holds(c, &picked))
            })
            .map(|(_, pick)| PickedEdge(*pick))
    }
}

/// `error` naming the set at `place`, when the step has several.
pub(super) fn in_set(place: Option<usize>, error: WalkError) -> WalkError {
    match (place, error) {
        (Some(set), WalkError::Fillet(error)) => WalkError::FilletSet { set, error },
        (_, error) => error,
    }
}

/// The failure of `sets` without a cause.
pub(super) fn plain_error(sets: &[EdgeSet<'_>]) -> WalkError {
    match sets {
        [set] => in_set(set.place, set.feature.kernel_error(&set.picks)),
        _ => FilletError::Kernel.into(),
    }
}

pub(super) fn holds(shapes: &[Shape], shape: &Shape) -> bool {
    shapes.iter().any(|s| s.is_same(shape))
}

impl WalkState<'_> {
    /// Rounds every set of `fillet` with its radius in one build, so corners where sets meet blend.
    pub(super) fn apply_fillet_sets(&mut self, step: Uuid, fillet: &Fillet) {
        let failed = self.errors.len();
        let mut sets = Vec::new();
        let first = SetTarget {
            place: Some(0),
            id: None,
            target: &fillet.target,
            radius: fillet.radius,
        };
        sets.extend(self.fillet_set(step, fillet, &first));
        for (further, set) in fillet.more_sets.iter().enumerate() {
            let further = SetTarget {
                place: Some(further + 1),
                id: Some(set.id),
                target: &FilletTarget::Edges(set.edges.clone()),
                radius: set.radius,
            };
            sets.extend(self.fillet_set(step, fillet, &further));
        }
        if self.errors.len() > failed {
            return;
        }
        self.drop_covered_edges(step, &mut sets);
        if !sets.is_empty() {
            self.apply_edge_feature(step, &sets);
        }
    }

    /// The set of `fillet` at `at` with its edges in the body, `None` with none left to round or when it fails.
    pub(super) fn fillet_set(
        &mut self,
        step: Uuid,
        fillet: &Fillet,
        at: &SetTarget<'_>,
    ) -> Option<EdgeSet<'static>> {
        let feature = EdgeFeature::fillet(at.radius);
        let mut elsewhere = self.later_picks.clone();
        elsewhere.extend(fillet.picks_beside(at.place.unwrap_or(0)).cloned());
        let (edges, picks) = self.fillet_target(step, at.target, at.place, feature, &elsewhere)?;
        let number = at.id.map_or(Number::Radius, Number::RadiusOf);
        let mut set = EdgeSet {
            place: at.place,
            number,
            feature,
            edges,
            picks,
            ends: None,
        };
        let Some(end) = fillet.end_of(at.id) else {
            return Some(set);
        };
        // Edges the kernel gives no chain fail in the build, which words why.
        let chain = match OpenChain::of(&self.body, &set.edges.iter().collect::<Vec<_>>()) {
            Ok(Some(chain)) => chain,
            Ok(None) => return Some(set),
            Err(error) => {
                self.fail(step, in_set(at.place, error.into()));
                return None;
            }
        };
        let Some(start) = chain.find(&self.names, &self.body, &end.start) else {
            self.fail(step, in_set(at.place, FilletError::UnclearStart.into()));
            return None;
        };
        if start.sure {
            self.keep_corner_of_repair(step, &end.start, &chain, start.at);
        } else {
            let edge = Shape::from_edge(&set.edges[0]);
            let refer = Neighbors::placed_reference;
            let mut kept = chain.end(&self.names, &self.body, &edge, start.at, refer);
            // A later repair of the pick finds the end by the same reference.
            let same = |end: &ChainEnd, pick: &TopoRef| {
                pick.name == end.edge.name && pick.fingerprint == end.edge.fingerprint
            };
            if let Some(end) = &mut kept {
                if let Some(pick) = fillet.edges().find(|pick| same(end, pick)) {
                    end.edge = pick.clone();
                }
            }
            self.warn_of_start(step, at, end.radius, kept);
        }
        let [first, last] = chain.ends;
        let (start, far, feature) = if start.at == 0 {
            let feature = EdgeFeature::Fillet {
                radius: at.radius,
                last: end.radius,
            };
            (first, last, feature)
        } else {
            let feature = EdgeFeature::Fillet {
                radius: end.radius,
                last: at.radius,
            };
            (last, first, feature)
        };
        set.feature = feature;
        set.ends = Some([
            RadiusEnd {
                number,
                radius: at.radius,
                vertex: start,
            },
            RadiusEnd {
                number: at.id.map_or(Number::EndRadius, Number::EndRadiusOf),
                radius: end.radius,
                vertex: far,
            },
        ]);
        Some(set)
    }

    /// Stores the corner at the end `at` of `chain` along with a repair of the edge of `start`. The direction from the
    /// repaired edge to the old corner would mean nothing.
    fn keep_corner_of_repair(
        &mut self,
        step: Uuid,
        start: &ChainEnd,
        chain: &OpenChain,
        at: usize,
    ) {
        let repair = self
            .warnings
            .iter_mut()
            .filter(|warning| warning.step == step)
            .flat_map(|warning| &mut warning.accept)
            .find_map(|accept| match accept {
                ModelingTransaction::ReplaceReferences { replacements, .. }
                    if replacements.iter().any(|(from, _)| *from == start.edge) =>
                {
                    Some(replacements)
                }
                _ => None,
            });
        let Some(replacements) = repair else {
            return;
        };
        let found = self.names.resolve_single(&start.edge).and_then(|edge| {
            let refer = Neighbors::placed_reference;
            chain.end(&self.names, &self.body, edge, at, refer)
        });
        // A corner stored as told by its name needs a name that tells it now too.
        if let Some(found) = found.filter(|found| found.named || !start.named) {
            replacements.push((start.corner.clone(), found.corner));
        }
    }

    /// Warns that the start radius of the set at `at` may hold at the wrong end, with Looks right storing the end it holds at as `kept`.
    fn warn_of_start(
        &mut self,
        step: Uuid,
        at: &SetTarget<'_>,
        radius: f64,
        kept: Option<ChainEnd>,
    ) {
        let message = "The start and end radius may hold at the wrong ends after an earlier step changed, check them.";
        self.warnings.push(StepWarning {
            step,
            message: at.place.map_or_else(
                || message.into(),
                |set| format!("In set {}, {}", set + 1, lowercased(message)),
            ),
            accept: kept
                .map(|start| ModelingTransaction::Edit {
                    step_id: step,
                    change: ModelingChange::Fillet(FilletChange::SetEnd {
                        set: at.id,
                        end: Some(Box::new(EndRadius { radius, start })),
                    }),
                })
                .into_iter()
                .collect(),
            pick_again: Some(in_set(at.place, FilletError::UnclearStart.into())),
            only_here: false,
        });
    }

    /// Takes the edges out of later sets whose chain of tangent edges an earlier set rounds, with a warning.
    /// The kernel would vary the radius along such a chain, depending on the order of the picks.
    fn drop_covered_edges(&mut self, step: Uuid, sets: &mut Vec<EdgeSet<'_>>) {
        // The chains so far, each with the place of the set rounding it.
        let mut covered: Vec<(usize, Vec<Shape>)> = Vec::new();
        for set in &mut *sets {
            let place = set.place.unwrap_or(0);
            let mut by: Option<usize> = None;
            let mut dropped = 0;
            let kept: Vec<(Edge, Option<usize>)> = std::mem::take(&mut set.edges)
                .into_iter()
                .zip(std::mem::take(&mut set.picks))
                .filter(|(edge, _)| {
                    let edge = Shape::from_edge(edge);
                    let owner = covered.iter().find(|(_, chain)| holds(chain, &edge));
                    if let Some((owner, _)) = owner {
                        by.get_or_insert(*owner);
                        dropped += 1;
                    }
                    owner.is_none()
                })
                .collect();
            (set.edges, set.picks) = kept.into_iter().unzip();
            if let Some(owner) = by.map(|owner| owner + 1) {
                let message = if dropped == 1 {
                    format!("1 picked edge lies on a chain of edges set {owner} rounds, so it takes the radius of set {owner}.")
                } else {
                    format!("{dropped} picked edges lie on chains of edges set {owner} rounds, so they take the radius of set {owner}.")
                };
                self.warnings.push(StepWarning {
                    step,
                    message: set.message(message),
                    accept: vec![],
                    pick_again: Some(in_set(set.place, FilletError::MissingTarget.into())),
                    only_here: false,
                });
            }
            let chains = builder(&self.body, &[set.part()]).map_or_else(Vec::new, |b| b.contours());
            covered.extend(chains.into_iter().map(|chain| (place, chain)));
        }
        sets.retain(|set| !set.edges.is_empty());
    }
}

impl BuiltModel {
    /// The edges of `among` a fillet of `picked` rounds along with them, each picked or on a chain of tangent edges.
    #[must_use]
    pub fn edges_rounded_with(&self, picked: &[TopoRef], among: &[TopoRef]) -> Vec<TopoRef> {
        let shapes = |r: &TopoRef| -> Vec<Edge> {
            self.names
                .resolve_each(std::slice::from_ref(r), Shape::as_edge)
                .0
        };
        let picked: Vec<Edge> = picked.iter().flat_map(shapes).collect();
        let part = (EdgeFeature::fillet(1.0), picked.iter().collect());
        let Some(rounding) = builder(&self.shape, &[part]) else {
            return Vec::new();
        };
        let chains = rounding.contours();
        among
            .iter()
            .filter(|r| {
                shapes(r).iter().any(|edge| {
                    let edge = Shape::from_edge(edge);
                    chains.iter().any(|chain| holds(chain, &edge))
                })
            })
            .cloned()
            .collect()
    }
}

/// Why `sets` do not build together, naming the set to change where building the advice confirms it.
pub(super) fn sets_error(
    body: &Shape,
    sets: &[EdgeSet<'_>],
    contours: &[Vec<Shape>],
    failed: &EdgeBuilder,
    time_left: &dyn Fn() -> bool,
) -> WalkError {
    let parts: Vec<Part<'_>> = sets.iter().map(EdgeSet::part).collect();
    if contours.len() <= DIAGNOSED_CHAINS * sets.len() {
        if let Some(corner) = failed_corner(body, &parts, contours, failed, time_left) {
            let owner = sets
                .iter()
                .find_map(|s| Some((s.place, s.pick_of(&corner.edge, contours)?)));
            if let Some((place, edge)) = owner {
                let corner = Corner {
                    edge,
                    on_chain: corner.on_chain,
                    radius: corner.radius,
                };
                return in_set(place, FilletError::Corner(corner).into());
            }
        }
        if let Some(error) = sets
            .iter()
            .enumerate()
            .find_map(|(index, set)| error_alone(body, set, &parts, index, time_left))
        {
            return error;
        }
        if let Some(error) = error_together(body, sets, &parts, contours, time_left) {
            return error;
        }
    }
    FilletError::Kernel.into()
}

/// Why `set`, whose part is at `index` of `parts`, does not build without the others,
/// `None` when it does or when the cause may lie with the others.
fn error_alone(
    body: &Shape,
    set: &EdgeSet<'_>,
    parts: &[Part<'_>],
    index: usize,
    time_left: &dyn Fn() -> bool,
) -> Option<WalkError> {
    if !time_left() {
        return None;
    }
    let untouched = body.state();
    let mut alone = builder(body, std::slice::from_ref(&parts[index]))?;
    let builds = alone.build(body).is_ok();
    untouched.restore();
    if builds {
        return None;
    }
    let contours = alone.contours();
    let mut others = parts.to_vec();
    others.remove(index);
    // Another set can fail too, and then no radius builds beside it.
    let mut error = None;
    for beside in [others.as_slice(), &[]] {
        let found = edge_feature_error(
            body,
            &parts[index].1,
            beside,
            &set.picks,
            &contours,
            &alone,
            set.feature,
            time_left,
        );
        match found {
            // The edges missing at the corner may be those of another set.
            WalkError::Fillet(
                FilletError::Corner(_) | FilletError::Kernel | FilletError::KernelOnEdge,
            ) => {}
            found => {
                error = Some(in_set(set.place, found));
                break;
            }
        }
    }
    error
}

/// Why sets that build alone don't build together: the largest radius is the one to lower.
fn error_together(
    body: &Shape,
    sets: &[EdgeSet<'_>],
    parts: &[Part<'_>],
    contours: &[Vec<Shape>],
    time_left: &dyn Fn() -> bool,
) -> Option<WalkError> {
    let (largest, set) = sets
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.feature.size().total_cmp(&b.feature.size()))?;
    let meeting = narrowest_between(body, sets, largest, contours, time_left);
    let size = size_that_builds(
        set.feature.size(),
        meeting.as_ref().map(|m| m.limit),
        &|size| {
            let mut resized = parts.to_vec();
            resized[largest].0 = set.feature.resized(size);
            builds(body, &resized)
        },
        time_left,
    )
    .map(Length::mm)?;
    let error = meeting.map_or(FilletError::Smaller { builds: size }, |m| {
        FilletError::MeetsSet {
            edge: m.edge,
            other: m.other,
            set: m.set,
            builds: size,
        }
    });
    Some(in_set(set.place, error.into()))
}

/// Two fillets of different sets that overlap on the face between them.
struct Meeting {
    edge: PickedEdge,
    other: PickedEdge,
    /// The place of the set holding `other`.
    set: usize,
    /// The radius the face leaves the first beside the other.
    limit: f64,
}

/// The tightest place where the fillets of `sets[of]` overlap those of another set on the face between them, as far as the time reaches.
fn narrowest_between(
    body: &Shape,
    sets: &[EdgeSet<'_>],
    of: usize,
    contours: &[Vec<Shape>],
    time_left: &dyn Fn() -> bool,
) -> Option<Meeting> {
    let faces: Vec<(Face, Vec<Shape>)> = body
        .faces()
        .map(|face| {
            let edges = face.edges().map(|e| Shape::from_edge(&e)).collect();
            (face, edges)
        })
        .collect();
    // The edges of the chains with how far apart the normals of the faces beside them are.
    let rounded: Vec<(&Shape, f64)> = contours
        .iter()
        .flatten()
        .filter_map(|edge| {
            let mut beside = faces.iter().filter(|(_, edges)| holds(edges, edge));
            let ((first, _), (second, _)) = (beside.next()?, beside.next()?);
            Some((edge, normal_angle(edge, first, second)?))
        })
        .collect();
    let reach = |set: &EdgeSet<'_>, angle: f64| set.feature.reach(angle).max(1e-3);
    let mut tightest: Option<Meeting> = None;
    for (_, edges) in &faces {
        let around = || rounded.iter().filter(|(edge, _)| holds(edges, edge));
        for (edge, angle) in around() {
            let Some(picked) = sets[of].pick_of(edge, contours) else {
                continue;
            };
            let own = reach(&sets[of], *angle);
            for (across, angle) in around() {
                if !time_left() {
                    return tightest;
                }
                let Some((place, set, other)) = sets
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| *index != of)
                    .find_map(|(index, set)| {
                        let other = set.pick_of(across, contours)?;
                        Some((set.place.unwrap_or(index), set, other))
                    })
                else {
                    continue;
                };
                let Some(room) = edge.distance(across).map(|d| d.value) else {
                    continue;
                };
                let left = reach(set, *angle).mul_add(-set.feature.size(), room);
                // Edges sharing a corner have no face between them to run out of.
                if room <= 0.0 || left <= 0.0 || own * sets[of].feature.size() <= left {
                    continue;
                }
                let limit = left / own;
                if tightest.as_ref().is_none_or(|t| limit < t.limit) {
                    tightest = Some(Meeting {
                        edge: picked,
                        other,
                        set: place,
                        limit,
                    });
                }
            }
        }
    }
    tightest
}

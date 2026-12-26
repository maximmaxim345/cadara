//! The curves a sweep runs along: curves of one sketch or of several, and edges of the body.

use super::sketch::ArcSpan;
use super::{point3, WalkState};
use crate::operation::sketch::{Point2D, ResolvedFrame};
use crate::operation::sketch_chain::{join, JoinError};
use crate::operation::sweep::{PathCurve, PathEnd, Sweep};
use crate::step_error::{ListPick, PathError, ProfileError};
use crate::topo::name::{CurveFragmentKey, FragmentStart, TopoName};
use nalgebra::{Point3, Vector3};
use occara::shape::{Edge, EdgeEnd, Shape};
use std::cell::LazyCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};
use std::f64::consts::TAU;
use uuid::Uuid;

/// Farthest apart two curve ends may lie and still join, whatever the tolerances of their
/// vertices. An import whose numbers have three places instead of four holds its vertices to
/// 0.02 mm, and the kernel leaves the sweep open where such edges meet.
pub(super) const LOOSEST_JOIN: f64 = 0.01;
/// Farthest apart the ends of two exact curves may lie and still join.
pub(super) const JOIN_DISTANCE: f64 = 1e-6;
/// Largest angle in radians between two curves that join without a corner, a tenth of a degree.
/// The edges of a rounded rim turn by a twentieth of that in such an import.
pub(super) const TANGENT_ANGLE: f64 = 0.1_f64.to_radians();

/// The curves of a sweep path in the order they join.
#[derive(Clone)]
pub(super) struct SweepPath {
    pub edges: Vec<Edge>,
    /// What names the faces swept along each edge.
    pub keys: Vec<CurveFragmentKey>,
    /// The only curve of the path when it is an arc, with the frame it is drawn in.
    pub arc: Option<(ArcSpan, ResolvedFrame)>,
    /// Whether the path closes, `false` for one in a sketch, which lies in a plane.
    pub closed_in_space: bool,
    /// Where a round sweep starts. For a drawn profile only its plane decides that, unless both
    /// ends of the path lie equally far from it and the sweep runs along a part.
    pub start: Option<Point3<f64>>,
    /// The ends `start` was chosen from, the free ones or on a closed path all of them.
    pub ends: PathEnds,
    /// The normal of the sketch that holds the whole path.
    pub normal: Option<Vector3<f64>>,
}

/// Ends of a path with where they lie.
type PathEnds = Vec<(PathEnd, Point3<f64>)>;

impl SweepPath {
    /// `None` when the kernel can't measure a curve.
    pub fn length(&self) -> Option<f64> {
        self.edges.iter().map(Edge::length).sum()
    }

    /// The end of the path that lies at `at`, `kept` if it is one of them.
    pub fn end_at(&self, at: &Point3<f64>, kept: Option<PathEnd>) -> Option<PathEnd> {
        let here = || {
            let ends = self.ends.iter();
            ends.filter(|(_, p)| (p - at).norm() <= LOOSEST_JOIN)
                .map(|(end, _)| *end)
        };
        here()
            .find(|end| Some(*end) == kept)
            .or_else(|| here().min())
    }
}

/// Why a path gives no curves, with the sketch it misses.
pub(super) type PathFailure = (ProfileError, Option<Uuid>);

impl WalkState<'_> {
    /// The curves `sweep` runs along.
    pub(super) fn sweep_path(&self, sweep: &Sweep) -> Result<SweepPath, PathFailure> {
        if sweep.along.is_empty() {
            self.path_in_sketch(sweep)
        } else {
            self.path_in_space(sweep)
        }
    }

    /// Whether something reads where the path of `sweep` starts.
    const fn needs_start(&self, sweep: &Sweep) -> bool {
        sweep.round.is_some() || sweep.part.is_some() || self.preview_step.is_some()
    }

    /// Notes the curves and edges of the path of `sweep` that are gone.
    pub(super) fn lose_path(&mut self, step: Uuid, sweep: &Sweep) {
        if sweep.along.is_empty() {
            self.lose_curves(step, sweep.path_sketch, &sweep.path);
            return;
        }
        for curve in &sweep.along {
            match curve {
                PathCurve::Sketch { sketch, curve } => self.lose_curves(step, *sketch, &[*curve]),
                PathCurve::Edge { reference, .. } => {
                    if self.names.edge_pieces(reference, |_| Vec::new()).is_empty() {
                        self.lose(step, ListPick::Subshape(reference.clone()));
                    }
                }
            }
        }
    }

    fn path_in_sketch(&self, sweep: &Sweep) -> Result<SweepPath, PathFailure> {
        let path = self
            .sketch_outputs
            .get(&sweep.path_sketch)
            .ok_or((ProfileError::MissingPathSketch, Some(sweep.path_sketch)))?;
        if sweep
            .path
            .iter()
            .any(|entity| !path.entity_edges.contains_key(entity))
        {
            return Err((ProfileError::MissingPath, None));
        }
        let order = path
            .sketch
            .cornered_path(&sweep.path)
            .map_err(|error| (error.into(), None))?;
        let arc = match sweep.path[..] {
            [entity] => path
                .sketch
                .entity(entity)
                .and_then(|entity| ArcSpan::of(&entity, &path.sketch))
                .map(|arc| (arc, path.frame.clone())),
            _ => None,
        };
        let edges: Vec<Edge> = order
            .iter()
            .filter_map(|entity| path.entity_edges.get(entity).cloned())
            .collect();
        let ranked = self.needs_start(sweep).then(|| {
            let ends: Vec<[CurveEnd; 2]> = edges
                .iter()
                .map(|edge| edge.curve_ends().map(CurveEnd::of))
                .collect::<Option<_>>()?;
            Some(start_of(&ends, &order, sweep, |i, side| {
                EndRank::Sketch(order[i], side)
            }))
        });
        let (start, ends) = ranked.flatten().unwrap_or_default();
        Ok(SweepPath {
            edges,
            start,
            ends,
            normal: Some(path.frame.normal),
            keys: order.into_iter().map(key).collect(),
            arc,
            closed_in_space: false,
        })
    }

    /// The curves of `sweep.along`, ordered by where their ends lie in space.
    fn path_in_space(&self, sweep: &Sweep) -> Result<SweepPath, PathFailure> {
        let along = &sweep.along;
        let pieces = self.edge_pieces(along)?;
        let mut curves: Vec<(Uuid, Edge)> = Vec::with_capacity(along.len());
        // The picked curve each entry of `curves` comes from.
        let mut picked: Vec<&PathCurve> = Vec::with_capacity(along.len());
        for (curve, pieces) in along.iter().zip(&pieces) {
            match curve {
                PathCurve::Sketch { sketch, curve } => {
                    let output = self
                        .sketch_outputs
                        .get(sketch)
                        .ok_or((ProfileError::MissingPathSketch, Some(*sketch)))?;
                    let edge = output.entity_edges.get(curve).cloned();
                    curves.push((*curve, edge.ok_or((ProfileError::MissingPath, None))?));
                }
                PathCurve::Edge { id, .. } => {
                    for piece in pieces {
                        // A copy, so the swept solid shares no edge with the body.
                        let edge = piece.copy_op().shape().ok().and_then(|e| e.as_edge());
                        curves.push((*id, edge.ok_or((ProfileError::PathWire, None))?));
                    }
                }
            }
            picked.resize(curves.len(), curve);
        }
        let ends: Vec<[CurveEnd; 2]> = curves
            .iter()
            .map(|(_, edge)| edge.curve_ends().map(CurveEnd::of))
            .collect::<Option<_>>()
            .ok_or((ProfileError::Path(PathError::Gap), None))?;
        // Corners get a mitre.
        let order = join(&ends, CurveEnd::meets, |_, _| true).map_err(|_| {
            let split = pieces.iter().any(|pieces| pieces.len() > 1);
            let error = if split {
                PathError::EdgeSplit
            } else {
                PathError::Gap
            };
            (error.into(), None)
        })?;
        let open = |end: &CurveEnd| ends.iter().flatten().filter(|e| end.meets(e)).count() == 1;
        if curves.len() > 1
            && ends
                .iter()
                .flatten()
                .any(|end| end.tolerance > LOOSEST_JOIN && !open(end))
        {
            return Err((PathError::Loose.into(), None));
        }
        let ranked = self.needs_start(sweep).then(|| {
            let around = LazyCell::new(|| self.names.neighbors(&self.body));
            let ids: Vec<Uuid> = curves.iter().map(|(id, _)| *id).collect();
            start_of(&ends, &ids, sweep, |i, side| match picked[i] {
                PathCurve::Sketch { curve, .. } => EndRank::Sketch(*curve, side),
                PathCurve::Edge { reference, .. } => {
                    let at = ends[i][side].at;
                    let corner = pieces.iter().flatten().find_map(|piece| {
                        piece.vertices().find(|vertex| {
                            let p = vertex.point();
                            (Point3::new(p.x(), p.y(), p.z()) - at).norm() <= JOIN_DISTANCE
                        })
                    });
                    let faces = corner.map(|vertex| around.of(&Shape::from_vertex(&vertex)));
                    EndRank::Edge(&reference.name, faces.unwrap_or_default())
                }
            })
        });
        let (start, from) = ranked.unwrap_or_default();
        Ok(SweepPath {
            arc: match &curves[..] {
                [(_, edge)] => edge_arc(edge),
                _ => None,
            },
            closed_in_space: !ends.iter().flatten().any(open),
            start,
            ends: from,
            normal: None,
            keys: order.iter().map(|&i| key(curves[i].0)).collect(),
            edges: order.iter().map(|&i| curves[i].1.clone()).collect(),
        })
    }

    /// The live edges each curve of `along` picks on the body, none for one in a sketch. An edge
    /// split since it was picked gives all its pieces, which must still join.
    fn edge_pieces(&self, along: &[PathCurve]) -> Result<Vec<Vec<&Shape>>, PathFailure> {
        let around = LazyCell::new(|| self.names.neighbors(&self.body));
        let mut taken: Vec<&Shape> = Vec::new();
        let mut lost = 0;
        let mut pieces = Vec::with_capacity(along.len());
        for curve in along {
            let mut live = Vec::new();
            if let PathCurve::Edge { reference, .. } = curve {
                live = self.names.edge_pieces(reference, |sub| around.of(sub));
                lost += usize::from(live.is_empty());
                if live.len() > 1 && !joined(&live) {
                    return Err((PathError::EdgeSplit.into(), None));
                }
                // Two picks of one split edge give the same pieces.
                live.retain(|piece| taken.iter().all(|t| !t.is_same(piece)));
                taken.extend(&live);
            }
            pieces.push(live);
        }
        if lost > 0 {
            let of = along.len();
            return Err((ProfileError::MissingPathEdges { lost, of }, None));
        }
        Ok(pieces)
    }
}

/// Whether `pieces` of one edge leave no gap between them.
fn joined(pieces: &[&Shape]) -> bool {
    pieces
        .iter()
        .map(|piece| piece.as_edge()?.curve_ends().map(CurveEnd::of))
        .collect::<Option<Vec<_>>>()
        .is_some_and(|ends| {
            !matches!(
                join(&ends, CurveEnd::meets, CurveEnd::continues),
                Err(JoinError::Gap)
            )
        })
}

/// The key naming the faces swept along the curve `entity`.
pub(super) const fn key(entity: Uuid) -> CurveFragmentKey {
    CurveFragmentKey {
        entity,
        start: FragmentStart::Own,
    }
}

/// Where a curve ends in space and the unit direction pointing out of it there.
struct CurveEnd {
    at: Point3<f64>,
    out: Vector3<f64>,
    tolerance: f64,
}

impl CurveEnd {
    fn of([first, last]: [EdgeEnd; 2]) -> [Self; 2] {
        let end = |end: EdgeEnd, sign: f64| Self {
            at: end.point.into(),
            out: Vector3::from(end.direction) * sign,
            tolerance: end.tolerance,
        };
        [end(first, -1.0), end(last, 1.0)]
    }

    fn meets(&self, other: &Self) -> bool {
        let reach = (self.tolerance + other.tolerance).clamp(JOIN_DISTANCE, LOOSEST_JOIN);
        (self.at - other.at).norm() <= reach
    }

    /// Whether a curve starting at `next` carries on from here without a corner.
    fn continues(&self, next: &Self) -> bool {
        self.meets(next) && self.out.angle(&-next.out) <= TANGENT_ANGLE
    }
}

/// What tells the ends of a path apart, whatever order and direction it was picked in. The start
/// is the least of them, and names the ends of a round sweep. Part of the saved format.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum EndRank<'a> {
    /// A sketch curve and its end as drawn.
    Sketch(Uuid, usize),
    /// An edge of the body and the faces around its corner there. Its id comes from the click.
    Edge(&'a TopoName, Vec<TopoName>),
}

/// Where the path of `sweep` starts and the ends it could start at: the free ones, or on a closed
/// path all of them. The end kept with the sweep's part goes first, then the least `rank`, given by
/// the place of a curve in `ids` and the side of its end, then where the ends lie.
fn start_of<'a>(
    ends: &[[CurveEnd; 2]],
    ids: &[Uuid],
    sweep: &Sweep,
    rank: impl Fn(usize, usize) -> EndRank<'a>,
) -> (Option<Point3<f64>>, PathEnds) {
    let all: Vec<(usize, usize, &CurveEnd)> = (ends.iter().enumerate())
        .flat_map(|(i, [first, last])| [(i, 0, first), (i, 1, last)])
        .collect();
    let mut from: Vec<_> = (all.iter().copied())
        .filter(|(.., end)| all.iter().filter(|(.., e)| end.meets(e)).count() == 1)
        .collect();
    if from.is_empty() {
        from = all;
    }
    let place = |a: &CurveEnd, b: &CurveEnd| {
        (0..3)
            .find(|&i| (a.at[i] - b.at[i]).abs() > JOIN_DISTANCE)
            .map_or(Ordering::Equal, |i| a.at[i].total_cmp(&b.at[i]))
    };
    let named = |&(i, side, _): &(usize, usize, &CurveEnd)| PathEnd {
        curve: ids[i],
        last: side == 1,
    };
    let free = from.iter().map(|end| (named(end), end.2.at)).collect();
    let kept = sweep.part.and_then(|part| part.start);
    if from.iter().any(|end| Some(named(end)) == kept) {
        from.retain(|end| Some(named(end)) == kept);
    }
    let start = from
        .into_iter()
        .map(|(i, side, end)| (rank(i, side), end))
        .min_by(|(a, p), (b, q)| a.cmp(b).then_with(|| place(p, q)))
        .map(|(_, end)| end.at);
    (start, free)
}

/// The edges of a model with where their ends lie, to follow smooth chains through it.
pub struct ChainEdges {
    /// Each edge with the identity hashes of its two corners.
    edges: Vec<(Shape, [u64; 2], [CurveEnd; 2])>,
    /// The edges at each corner by their place in `edges`, with the end that lies there.
    at_corner: HashMap<u64, Vec<(usize, usize)>>,
}

impl ChainEdges {
    /// The edges in `skipped`, by identity hash, take no part.
    pub fn of(model: &Shape, skipped: &HashSet<u64>) -> Self {
        let mut seen = HashSet::new();
        let edges: Vec<(Shape, [u64; 2], [CurveEnd; 2])> = model
            .edges()
            .filter_map(|edge| {
                let sub = Shape::from_edge(&edge);
                let hash = sub.identity_hash();
                if skipped.contains(&hash) || !seen.insert(hash) {
                    return None;
                }
                let (first, last) = edge.endpoints()?;
                let corner = |v| Shape::from_vertex(v).identity_hash();
                let corners = [corner(&first), corner(&last)];
                Some((sub, corners, CurveEnd::of(edge.curve_ends()?)))
            })
            .collect();
        let mut at_corner: HashMap<u64, Vec<(usize, usize)>> = HashMap::new();
        for (i, (_, corners, _)) in edges.iter().enumerate() {
            // An edge closed on itself joins no other.
            if corners[0] != corners[1] {
                for (side, corner) in corners.iter().enumerate() {
                    at_corner.entry(*corner).or_default().push((i, side));
                }
            }
        }
        Self { edges, at_corner }
    }

    /// `edge` and the edges carrying on from it smoothly at both ends, in order along the
    /// chain. It stops at a corner, at a vertex where more than one other edge carries on, and
    /// where it closes.
    pub fn smooth_chain(&self, edge: &Shape) -> Vec<Shape> {
        let Some(start) = self.edges.iter().position(|(sub, ..)| sub.is_same(edge)) else {
            return vec![edge.clone()];
        };
        let mut chain = VecDeque::from([start]);
        for forward in [true, false] {
            let mut at = (start, usize::from(forward));
            loop {
                let (_, corners, ends) = &self.edges[at.0];
                let onward: Vec<(usize, usize)> = self
                    .at_corner
                    .get(&corners[at.1])
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|&(i, side)| i != at.0 && ends[at.1].continues(&self.edges[i].2[side]))
                    .collect();
                let [(next, side)] = onward[..] else {
                    break;
                };
                if chain.contains(&next) {
                    break;
                }
                if forward {
                    chain.push_back(next);
                } else {
                    chain.push_front(next);
                }
                at = (next, 1 - side);
            }
        }
        chain.into_iter().map(|i| self.edges[i].0.clone()).collect()
    }
}

/// The span of an edge that is an arc, in a frame around its center, `None` for other edges.
fn edge_arc(edge: &Edge) -> Option<(ArcSpan, ResolvedFrame)> {
    let origin = point3(&edge.circle_axis()?.location());
    let radius = edge.circle_radius()?;
    let [start, _] = edge.curve_ends()?;
    let (_, length) = edge.centroid_and_length()?;
    let sweep = length / radius;
    let x_axis = (Point3::from(start.point) - origin).normalize();
    let y_axis = Vector3::from(start.direction);
    (sweep < TAU - 1e-9).then(|| {
        (
            ArcSpan {
                center: Point2D::new(0.0, 0.0),
                radius,
                start_angle: 0.0,
                sweep,
            },
            ResolvedFrame {
                origin,
                x_axis,
                y_axis,
                normal: x_axis.cross(&y_axis),
            },
        )
    })
}

//! The curves a sweep runs along: curves of one sketch or of several, and edges of the body.

use super::sketch::ArcSpan;
use super::{point3, WalkState};
use crate::operation::sketch::{Point2D, ResolvedFrame};
use crate::operation::sketch_chain::{join, JoinError};
use crate::operation::sweep::{PathCurve, Sweep};
use crate::step_error::{PathError, ProfileError};
use crate::topo::name::{CurveFragmentKey, FragmentStart};
use nalgebra::{Point3, Vector3};
use occara::shape::{Edge, EdgeEnd, Shape};
use std::cell::LazyCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::f64::consts::TAU;
use uuid::Uuid;

/// Farthest apart two curve ends may lie and still join, whatever the tolerances of their
/// vertices. An import whose numbers have three places instead of four holds its vertices to
/// 0.02 mm, and the kernel leaves the sweep open where such edges meet.
const LOOSEST_JOIN: f64 = 0.01;
/// Farthest apart the ends of two exact curves may lie and still join.
const JOIN_DISTANCE: f64 = 1e-6;
/// Largest angle in radians between two curves that join without a corner, a tenth of a degree.
/// The edges of a rounded rim turn by a twentieth of that in such an import.
const TANGENT_ANGLE: f64 = 0.1_f64.to_radians();

/// The curves of a sweep path in the order they join.
pub(super) struct SweepPath {
    pub edges: Vec<Edge>,
    /// What names the faces swept along each edge.
    pub keys: Vec<CurveFragmentKey>,
    /// The only curve of the path when it is an arc, with the frame it is drawn in.
    pub arc: Option<(ArcSpan, ResolvedFrame)>,
    /// Whether the path closes, `false` for one in a sketch, which lies in a plane.
    pub closed_in_space: bool,
}

/// Why a path gives no curves, with the sketch it misses.
pub(super) type PathFailure = (ProfileError, Option<Uuid>);

impl WalkState<'_> {
    /// The curves `sweep` runs along.
    pub(super) fn sweep_path(&self, sweep: &Sweep) -> Result<SweepPath, PathFailure> {
        if sweep.along.is_empty() {
            self.path_in_sketch(sweep)
        } else {
            self.path_in_space(&sweep.along)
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
            .joined_path(&sweep.path)
            .map_err(|error| (error.into(), None))?;
        let arc = match sweep.path[..] {
            [entity] => path
                .sketch
                .entity(entity)
                .and_then(|entity| ArcSpan::of(&entity, &path.sketch))
                .map(|arc| (arc, path.frame.clone())),
            _ => None,
        };
        Ok(SweepPath {
            edges: order
                .iter()
                .filter_map(|entity| path.entity_edges.get(entity).cloned())
                .collect(),
            keys: order.into_iter().map(key).collect(),
            arc,
            closed_in_space: false,
        })
    }

    /// The curves of `along`, ordered by where their ends lie in space.
    fn path_in_space(&self, along: &[PathCurve]) -> Result<SweepPath, PathFailure> {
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
            .map(|(_, edge)| edge.ends().map(CurveEnd::of))
            .collect::<Option<_>>()
            .ok_or((ProfileError::Path(PathError::Gap), None))?;
        let order = join(&ends, CurveEnd::meets, CurveEnd::continues).map_err(|error| {
            let on_body = |i: usize| matches!(picked[i], PathCurve::Edge { .. });
            let error = match error {
                JoinError::Gap if pieces.iter().any(|pieces| pieces.len() > 1) => {
                    PathError::EdgeSplit
                }
                JoinError::Gap => PathError::Gap,
                JoinError::Corner(a, b) if on_body(a) || on_body(b) => PathError::EdgeCorner,
                JoinError::Corner(..) => PathError::Corner,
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
        Ok(SweepPath {
            arc: match &curves[..] {
                [(_, edge)] => edge_arc(edge),
                _ => None,
            },
            closed_in_space: !ends.iter().flatten().any(open),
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
                live = self.names.pieces(reference, |sub| around.of(sub));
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
        .map(|piece| piece.as_edge()?.ends().map(CurveEnd::of))
        .collect::<Option<Vec<_>>>()
        .is_some_and(|ends| {
            !matches!(
                join(&ends, CurveEnd::meets, CurveEnd::continues),
                Err(JoinError::Gap)
            )
        })
}

/// The key naming the faces swept along the curve `entity`.
const fn key(entity: Uuid) -> CurveFragmentKey {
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
                Some((sub, corners, CurveEnd::of(edge.ends()?)))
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
    let [start, _] = edge.ends()?;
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

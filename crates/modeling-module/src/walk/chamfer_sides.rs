//! Which face the distance of a chamfer with a second size lies on.

use super::chain_ends::face_named;
use super::edge_feature::{builder, normal_angle, EdgeFeature};
use super::WalkState;
use crate::built_model::BuiltModel;
use crate::operation::chamfer::{ChamferChange, ChamferSide, SecondSize, Uneven};
use crate::operation::ModelingChange;
use crate::persistent_data::ModelingTransaction;
use crate::step_error::{ChamferError, PickedEdge, StepWarning};
use crate::topo::name::TopoRef;
use crate::topo::registry::NameRegistry;
use nalgebra::Vector3;
use occara::shape::{Edge, Face, Shape};
use std::collections::HashMap;
use std::f64::consts::FRAC_PI_2;
use uuid::Uuid;

/// An edge with the face the distance lies on and the other one beside it.
#[derive(Debug, Clone)]
pub(super) struct Side {
    pub edge: Edge,
    pub face: Face,
    pub other: Face,
}

/// The second size of a chamfer with the sides of its edges and of those tangent to them.
#[derive(Debug, Clone, Copy)]
pub(super) struct Second<'a> {
    pub size: SecondSize,
    pub sides: &'a [Side],
}

impl Second<'_> {
    pub(super) fn side(&self, edge: &Edge) -> Option<&Side> {
        find(self.sides, edge)
    }
}

fn find<'a>(sides: &'a [Side], edge: &Edge) -> Option<&'a Side> {
    let edge = Shape::from_edge(edge);
    sides
        .iter()
        .find(|side| Shape::from_edge(&side.edge).is_same(&edge))
}

fn same_face(a: &Face, b: &Face) -> bool {
    Shape::from_face(a).is_same(&Shape::from_face(b))
}

/// The two faces beside each edge of a body.
struct Faces {
    faces: Vec<Face>,
    /// The places in `faces` of the faces around an edge, by its identity.
    around: HashMap<u64, Vec<usize>>,
}

impl Faces {
    fn of(body: &Shape) -> Self {
        let faces: Vec<Face> = body.faces().collect();
        let mut around: HashMap<u64, Vec<usize>> = HashMap::new();
        for (index, face) in faces.iter().enumerate() {
            for edge in face.edges() {
                let places = around
                    .entry(Shape::from_edge(&edge).identity_hash())
                    .or_default();
                if places.last() != Some(&index) {
                    places.push(index);
                }
            }
        }
        Self { faces, around }
    }

    /// `None` for an edge without exactly two faces beside it, like a seam.
    fn beside(&self, edge: &Edge) -> Option<[&Face; 2]> {
        let places = self.around.get(&Shape::from_edge(edge).identity_hash())?;
        match places.as_slice() {
            [a, b] => Some([&self.faces[*a], &self.faces[*b]]),
            _ => None,
        }
    }

    /// The side of `edge` with the distance on the face `stored` names, `None` also when it could name both.
    /// A name that is gone stands for the face the walk warns its pick was repaired to.
    fn stored(&self, names: &NameRegistry, edge: &Edge, stored: &TopoRef) -> Option<Side> {
        let beside = self.beside(edge)?.map(Clone::clone);
        let taken = face_named(names, &beside, stored).or_else(|| {
            let gone = names.resolve_or_twins(&stored.name).is_empty();
            let repaired = names.resolve_single(stored).filter(|_| gone);
            repaired.and_then(Shape::as_face)
        })?;
        self.side(edge, |face| same_face(face, &taken))
    }

    /// The side of `edge` with the distance on whichever of its faces `lies` holds for.
    fn side(&self, edge: &Edge, lies: impl Fn(&Face) -> bool) -> Option<Side> {
        let [a, b] = self.beside(edge)?;
        let (face, other) = if lies(a) {
            (a, b)
        } else if lies(b) {
            (b, a)
        } else {
            return None;
        };
        Some(Side {
            edge: edge.clone(),
            face: face.clone(),
            other: other.clone(),
        })
    }

    /// `first` with the sides of the other edges of `chain`, a chain of tangent edges `first` lies on.
    fn along(&self, chain: &[Shape], first: Side) -> Vec<Side> {
        let mut found = vec![first];
        let mut next = 0;
        while let Some(at) = found.get(next) {
            next += 1;
            let Some((start, end)) = at.face.edge_ends(&at.edge) else {
                continue;
            };
            // The boundary of the faces on one side of the chain runs through it in one direction.
            let runs_on = |edge: &Edge, face: &Face| {
                face.edge_ends(edge)
                    .is_some_and(|(s, e)| near(&s, &end) || near(&e, &start))
            };
            for edge in chain.iter().filter_map(Shape::as_edge) {
                if find(&found, &edge).is_none() {
                    found.extend(self.side(&edge, |face| runs_on(&edge, face)));
                }
            }
        }
        found
    }

    /// The side of `edge` that leaves the distance on or off a face it shares with the first of `cut` it shares one with.
    fn beside_cut(&self, cut: &[Side], edge: &Edge) -> Option<Side> {
        let [a, b] = self.beside(edge)?;
        cut.iter().find_map(|cut| {
            let on = |face| same_face(face, &cut.face);
            let off = |face| same_face(face, &cut.other);
            let taken = if on(a) || off(b) {
                a
            } else if on(b) || off(a) {
                b
            } else {
                return None;
            };
            self.side(edge, |face| same_face(face, taken))
        })
    }

    /// The side the distance takes on an edge nothing tells one for: the face pointing most up or down,
    /// then front or back, then left or right.
    fn chosen(&self, edge: &Edge) -> Option<Side> {
        let [a, b] = self.beside(edge)?;
        let first = match (rank(edge, a), rank(edge, b)) {
            (Some(a), Some(b)) => a
                .iter()
                .zip(&b)
                .map(|(a, b)| a - b)
                .find(|difference| difference.abs() > 1e-6)
                .is_none_or(|difference| difference > 0.0),
            (a, _) => a.is_some(),
        };
        let taken = if first { a } else { b };
        self.side(edge, |face| same_face(face, taken))
    }
}

/// The sides of the edges of a chamfer and of those tangent to them, given one after the other.
struct Sides<'a> {
    faces: &'a Faces,
    chains: Vec<Vec<Shape>>,
    given: Vec<Side>,
}

impl<'a> Sides<'a> {
    fn new(faces: &'a Faces, body: &Shape, edges: &[Edge]) -> Self {
        Self {
            faces,
            chains: chains(body, edges),
            given: Vec::new(),
        }
    }

    fn of(&self, edge: &Edge) -> Option<&Side> {
        find(&self.given, edge)
    }

    /// Gives an edge `side` and the edges tangent to it the same.
    fn give(&mut self, side: Side) {
        let edge = Shape::from_edge(&side.edge);
        let chain = self
            .chains
            .iter()
            .find(|chain| chain.iter().any(|e| e.is_same(&edge)));
        self.given
            .extend(self.faces.along(chain.map_or(&[], Vec::as_slice), side));
    }

    /// Gives `edge` a side nobody chose, unless it lies on a chain that has one.
    fn give_any(&mut self, edge: &Edge) {
        if self.of(edge).is_none() {
            let side = self
                .faces
                .beside_cut(&self.given, edge)
                .or_else(|| self.faces.chosen(edge));
            if let Some(side) = side {
                self.give(side);
            }
        }
    }
}

/// How much a face beside `edge` points along the axes, first Z, Y and X either way and then upward, back and right.
fn rank(edge: &Edge, face: &Face) -> Option<[f64; 6]> {
    let middle = edge.sample(3)?.swap_remove(1);
    let (x, y, z) = face.normal_at(&middle)?.get_components();
    Some([z.abs(), y.abs(), x.abs(), z, y, x])
}

fn near(a: &[f64; 3], b: &[f64; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-5)
}

/// The chains of tangent edges a chamfer of `edges` cuts.
fn chains(body: &Shape, edges: &[Edge]) -> Vec<Vec<Shape>> {
    let part = (EdgeFeature::chamfer(1.0), edges.iter().collect());
    builder(body, &[part]).map_or_else(Vec::new, |b| b.contours())
}

/// The sides a chamfer builds with, and the picks whose own side was not stored or not taken.
pub(super) struct Found {
    /// With the flip.
    pub sides: Vec<Side>,
    /// The picks on a chain another pick gave a side their own does not confirm, each with the side it takes before the flip.
    moved: Vec<(usize, Side)>,
    /// The picks without a stored side, each with the one it takes before the flip.
    unsided: Vec<(usize, Side)>,
}

/// The sides of `edges` in `body`, and of the edges tangent to them, as `uneven` stores them for the picks `refs`.
/// `picks` holds the place in `refs` of each edge. Of two picks on one chain the first decides, since the kernel cuts
/// a chain with one side.
pub(super) fn sides_of(
    body: &Shape,
    names: &NameRegistry,
    uneven: &Uneven,
    refs: &[TopoRef],
    edges: &[Edge],
    picks: &[Option<usize>],
) -> Result<Found, ChamferError> {
    let faces = Faces::of(body);
    let mut sides = Sides::new(&faces, body, edges);
    let check = |given: &[Side], pick: usize| match uneven.size {
        SecondSize::Angle(angle) => check_angle(body, given, angle, PickedEdge(Some(pick))),
        SecondSize::Distance(_) => Ok(()),
    };
    let mut moved = Vec::new();
    let mut without = Vec::new();
    let picked = edges
        .iter()
        .zip(picks)
        .filter(|(edge, _)| faces.beside(edge).is_some())
        .filter_map(|(edge, pick)| Some((edge, (*pick)?)));
    for (edge, pick) in picked {
        let stored = refs
            .get(pick)
            .and_then(|picked| uneven.sides.iter().find(|side| side.edge == *picked));
        let Some(stored) = stored else {
            without.push((edge, pick));
            continue;
        };
        let own = faces.stored(names, edge, &stored.face);
        if let Some(given) = sides.of(edge) {
            if own.is_none_or(|own| !same_face(&own.face, &given.face)) {
                moved.push((pick, given.clone()));
            }
        } else if let Some(own) = own {
            let before = sides.given.len();
            sides.give(own);
            check(&sides.given[before..], pick)?;
        } else {
            return Err(ChamferError::MissingSide {
                edge: PickedEdge(Some(pick)),
            });
        }
    }
    let mut unsided = Vec::new();
    for (edge, pick) in without {
        let before = sides.given.len();
        sides.give_any(edge);
        check(&sides.given[before..], pick)?;
        unsided.extend(sides.of(edge).map(|side| (pick, side.clone())));
    }
    let mut sides = sides.given;
    if uneven.flip {
        for side in &mut sides {
            std::mem::swap(&mut side.face, &mut side.other);
        }
    }
    Ok(Found {
        sides,
        moved,
        unsided,
    })
}

/// `cut` with the sides that picking `edges` too would give them.
pub(super) fn with_picked(body: &Shape, cut: &[Side], edges: &[Edge]) -> Vec<Side> {
    let faces = Faces::of(body);
    let mut sides = Sides::new(&faces, body, edges);
    sides.given = cut.to_vec();
    for edge in edges {
        sides.give_any(edge);
    }
    sides.given
}

impl WalkState<'_> {
    /// Warns of the picks among `refs` whose distance lies where nobody put it, with Looks right storing where it lies.
    pub(super) fn warn_of_sides(
        &mut self,
        step: Uuid,
        stored: &Uneven,
        refs: &[TopoRef],
        found: &Found,
    ) {
        let moved = count_picks(&found.moved);
        let unsided = count_picks(&found.unsided);
        let on_chains = if moved == 1 {
            "1 picked edge runs smoothly into one picked before it, so its Distance lies on the same side as there, check it.".into()
        } else {
            format!("{moved} picked edges run smoothly into ones picked before them, so their Distance lies on the same side as there, check them.")
        };
        let not_stored = if unsided == 1 {
            "1 picked edge had no face stored for the Distance, so the app chose one, check it."
                .into()
        } else {
            format!("{unsided} picked edges had no face stored for the Distance, so the app chose them, check them.")
        };
        for (picks, message) in [(&found.moved, on_chains), (&found.unsided, not_stored)] {
            let Some((first, _)) = picks.first() else {
                continue;
            };
            let neighbors = self.names.neighbors(&self.body);
            let mut sides = stored.sides.clone();
            for (pick, side) in picks {
                let Some(face) = neighbors.placed_reference(&Shape::from_face(&side.face)) else {
                    continue;
                };
                let edge = &refs[*pick];
                match sides.iter_mut().find(|side| side.edge == *edge) {
                    Some(side) => side.face = face,
                    None => sides.push(ChamferSide {
                        edge: edge.clone(),
                        face,
                    }),
                }
            }
            self.warnings.push(StepWarning {
                step,
                message,
                accept: (sides != stored.sides)
                    .then_some(ModelingTransaction::Edit {
                        step_id: step,
                        change: ModelingChange::Chamfer(ChamferChange::SetSides(sides)),
                    })
                    .into_iter()
                    .collect(),
                pick_again: Some(
                    ChamferError::MissingSide {
                        edge: PickedEdge(Some(*first)),
                    }
                    .into(),
                ),
                only_here: false,
            });
        }
    }
}

/// How many picks `edges` lie on. One pick can stand for several edges.
fn count_picks(edges: &[(usize, Side)]) -> usize {
    let mut picks: Vec<usize> = edges.iter().map(|(pick, _)| *pick).collect();
    picks.sort_unstable();
    picks.dedup();
    picks.len()
}

/// Refuses an angle at which the cut runs along the other face of one of `sides` or away from it.
fn check_angle(
    body: &Shape,
    sides: &[Side],
    angle: f64,
    edge: PickedEdge,
) -> Result<(), ChamferError> {
    let widest = sides
        .iter()
        .filter(|side| !body.is_smooth_edge(&side.edge))
        .filter_map(|side| normal_angle(&Shape::from_edge(&side.edge), &side.face, &side.other))
        .reduce(f64::min);
    match widest {
        Some(widest) if angle > widest - 1e-3 => {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "an angle between normals is at most 180 degrees"
            )]
            let below = (widest.to_degrees() + 1e-3).floor().max(1.0) as u32;
            Err(ChamferError::AngleTooWide { edge, below })
        }
        _ => Ok(()),
    }
}

/// `size` changed by a billionth when a cut with `distance` is square to a face of one of `sides`.
/// The kernel finds which way the cut faces from the sign of a value that is zero then, so rounding would decide
/// whether the chamfer builds.
pub(super) fn off_square(distance: f64, size: SecondSize, sides: &[Side]) -> SecondSize {
    const SQUARE: f64 = 1e-9;
    const NUDGE: f64 = 2.0 * SQUARE;
    let square = sides
        .iter()
        .filter_map(|side| normal_angle(&Shape::from_edge(&side.edge), &side.face, &side.other))
        .any(|between| match size {
            // The angles of the cut with the two faces add up to the one between the normals.
            SecondSize::Angle(angle) => [angle, between - angle]
                .iter()
                .any(|cut| (cut - FRAC_PI_2).abs() < SQUARE),
            SecondSize::Distance(other) => {
                let corner = -between.cos();
                other.mul_add(-corner, distance).abs() < SQUARE * other
                    || distance.mul_add(-corner, other).abs() < SQUARE * distance
            }
        });
    match size {
        size if !square => size,
        SecondSize::Angle(angle) => SecondSize::Angle(angle + NUDGE),
        SecondSize::Distance(other) => SecondSize::Distance(other.mul_add(NUDGE, other)),
    }
}

/// The unit direction from the middle of `edge` into `face`, square to the edge.
pub(super) fn into_face(edge: &Edge, face: &Face) -> Option<Vector3<f64>> {
    let points = edge.sample(21)?;
    let at = |i: usize| Vector3::new(points[i].x(), points[i].y(), points[i].z());
    let start = [at(0).x, at(0).y, at(0).z];
    let vertex = <[_; 2]>::from(edge.endpoints()?).into_iter().find(|v| {
        let p = v.point();
        near(&[p.x(), p.y(), p.z()], &start)
    })?;
    let runs: Vector3<f64> = face.edge_tangent(edge, &vertex)?.into();
    let along = (at(11) - at(9)) * runs.dot(&(at(1) - at(0))).signum();
    let (x, y, z) = face.normal_at(&points[10])?.get_components();
    // Seen from outside, the inside of a face lies to the left of its boundary.
    Vector3::new(x, y, z).cross(&along).try_normalize(1e-9)
}

impl BuiltModel {
    /// The face the distance of a chamfer lies on for each of `edges`. Those in `known` keep theirs while it lies beside them, the first
    /// in `known` on a chain of tangent edges for all of it. Any other edge puts the distance on or off a face as the first edge sharing
    /// that face with it does, and without one on the face pointing most up or down, then front or back, then left or right.
    #[must_use]
    pub fn chamfer_sides(&self, edges: &[TopoRef], known: &[ChamferSide]) -> Vec<ChamferSide> {
        let live: Vec<Option<Edge>> = edges.iter().map(|picked| self.live_edge(picked)).collect();
        let shapes: Vec<Edge> = live.iter().flatten().cloned().collect();
        let faces = Faces::of(&self.shape);
        let mut sides = Sides::new(&faces, &self.shape, &shapes);
        for stored in known {
            let edge = edges.iter().position(|picked| *picked == stored.edge);
            let Some(edge) = edge.and_then(|at| live[at].as_ref()) else {
                continue;
            };
            if sides.of(edge).is_none() {
                if let Some(side) = faces.stored(&self.names, edge, &stored.face) {
                    sides.give(side);
                }
            }
        }
        for edge in &shapes {
            sides.give_any(edge);
        }
        let neighbors = self.names.neighbors(&self.shape);
        edges
            .iter()
            .zip(&live)
            .filter_map(|(picked, edge)| {
                let Some(edge) = edge else {
                    return known.iter().find(|side| side.edge == *picked).cloned();
                };
                Some(ChamferSide {
                    edge: picked.clone(),
                    face: neighbors.reference(&Shape::from_face(&sides.of(edge)?.face))?,
                })
            })
            .collect()
    }

    /// `sides` with the distance on the other face of each edge, without those whose face is no longer beside their edge.
    #[must_use]
    pub fn chamfer_sides_across(&self, sides: &[ChamferSide]) -> Vec<ChamferSide> {
        let faces = Faces::of(&self.shape);
        let neighbors = self.names.neighbors(&self.shape);
        let across = |side: &ChamferSide| {
            let live = faces.stored(&self.names, &self.live_edge(&side.edge)?, &side.face)?;
            Some(ChamferSide {
                edge: side.edge.clone(),
                face: neighbors.reference(&Shape::from_face(&live.other))?,
            })
        };
        sides.iter().filter_map(across).collect()
    }

    fn live_edge(&self, picked: &TopoRef) -> Option<Edge> {
        let picked = std::slice::from_ref(picked);
        let (live, _) = self.names.resolve_each(picked, Shape::as_edge);
        live.into_iter().next()
    }
}

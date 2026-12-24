//! What a fillet or chamfer takes of a picked edge an earlier step cut into pieces.

use super::name::{Fingerprint, GeometryKey, NameTag, SubshapeKind, TopoName, TopoRef, NOISE};
use super::registry::{LiveSubshape, NameRegistry};
use nalgebra::Vector3;
use occara::shape::Shape;
use sketch_solver::math;
use std::f64::consts::{PI, TAU};

/// How far off one line or circle pieces of one edge may lie, for each mm of the longer one.
const ON_CURVE: f64 = 1e-4;

/// The pieces of a picked edge, see [`NameRegistry::edge_pieces`].
#[derive(Debug, Clone, Default)]
pub struct EdgePieces<'a> {
    /// What the pick stands for.
    pub taken: Vec<&'a Shape>,
    /// The other pieces the pick may have stood for, without those its stored neighbors rule out.
    pub left: Vec<&'a Shape>,
    /// Whether the pick finds its edge by itself, without standing for all pieces of it.
    pub found: bool,
}

impl NameRegistry {
    /// What a fillet or chamfer takes of the edge `r`.
    ///
    /// The subshape `r` resolves to, and when it can't choose among the pieces of an edge that was
    /// cut, every piece lying where the picked edge lay. A piece one of the `later` picks of other
    /// steps stands for stays with that step.
    #[must_use]
    pub fn edge_pieces(&self, r: &TopoRef, later: &[TopoRef]) -> EdgePieces<'_> {
        let found = self.resolve_all(r);
        let as_found = |found| EdgePieces {
            taken: found,
            left: Vec::new(),
            found: true,
        };
        if found.len() > 1 || r.name.kind != SubshapeKind::Edge || self.resolve(&r.name).is_empty()
        {
            return as_found(found);
        }
        let mut pieces = self.pieces_named(&r.name);
        let old = &r.fingerprint;
        let held: Vec<Vec<&Shape>> = later
            .iter()
            .filter(|pick| pick.name.is_piece_of_same(&r.name))
            .map(|pick| match self.resolve(&pick.name) {
                [] => Vec::new(),
                _ => self.resolve_all(pick),
            })
            .collect();
        // A later pick that finds no piece here may stand for any of them.
        let held_later = |p: &&LiveSubshape| {
            (held.iter()).any(|held| held.is_empty() || held.iter().any(|h| h.is_same(&p.shape)))
        };
        let Some(only) = found.first() else {
            if !pieces.iter().all(|p| on_one_curve(p, pieces[0])) {
                pieces.retain(|p| lies_along(p, old));
            }
            let (taken, mut left): (Vec<_>, Vec<_>) = self
                .between_ends(&pieces, r)
                .unwrap_or(pieces)
                .into_iter()
                .partition(|p| shares_middle(p, old));
            if taken.is_empty() || taken.iter().any(held_later) {
                return as_found(found);
            }
            left.retain(|p| !held_later(p));
            return EdgePieces {
                taken: shapes(taken),
                left: shapes(left),
                found: false,
            };
        };
        let Some(chosen) = pieces.iter().copied().find(|p| p.shape.is_same(only)) else {
            return as_found(found);
        };
        if chosen.fingerprint.matches(old) {
            return as_found(found);
        }
        pieces.retain(|p| on_one_curve(p, chosen));
        let mut left = self.between_ends(&pieces, r).unwrap_or_else(|| {
            let reached = |piece: &LiveSubshape| {
                r.adjacency.iter().any(|name| {
                    let beside = |p: &LiveSubshape| {
                        self.adjacency_score(&p.shape, std::slice::from_ref(name)) > 0
                    };
                    beside(piece) && !beside(chosen)
                })
            };
            pieces.retain(|p| shares_middle(p, old) || reached(p));
            pieces
        });
        left.retain(|p| !p.shape.is_same(only) && !held_later(p));
        EdgePieces {
            taken: found,
            left: shapes(left),
            found: true,
        }
    }

    /// The `pieces` of one curve from the end of the pick `r` to its other end, `None` when its
    /// stored neighbors don't tell where both ends are.
    fn between_ends<'a>(
        &self,
        pieces: &[&'a LiveSubshape],
        r: &TopoRef,
    ) -> Option<Vec<&'a LiveSubshape>> {
        let curve = pieces.first()?;
        let faces: Vec<Shape> = r
            .adjacency
            .iter()
            .flat_map(|name| self.resolve_or_twins(name))
            .map(|live| live.shape.clone())
            .collect();
        // Whether a neighbor lies at the end of `piece` on this side, not all along it.
        let ends_pick = |piece: &LiveSubshape, side: f64| {
            piece.shape.vertices().any(|vertex| {
                let at = vertex.point();
                let at = [at.x(), at.y(), at.z()];
                let vertex = Shape::from_vertex(&vertex);
                offset(curve, piece.fingerprint.centroid, at) * side > 0.0
                    && faces.iter().any(|face| {
                        (face.vertices()).any(|v| Shape::from_vertex(&v).is_same(&vertex))
                            && !(face.edges()).any(|e| Shape::from_edge(&e).is_same(&piece.shape))
                    })
            })
        };
        let ahead = |from: &LiveSubshape, to: &LiveSubshape| {
            let offset = offset(curve, from.fingerprint.centroid, to.fingerprint.centroid);
            match curve.fingerprint.geometry {
                GeometryKey::Circle { .. } => offset.rem_euclid(TAU),
                _ => offset,
            }
        };
        let stops: Vec<_> = pieces.iter().filter(|p| ends_pick(p, 1.0)).collect();
        let mut spans = pieces
            .iter()
            .filter(|p| ends_pick(p, -1.0))
            .flat_map(|start| stops.iter().map(move |stop| (start, ahead(start, stop))))
            .filter(|(_, length)| *length >= 0.0);
        let (start, length) = spans.next()?;
        if spans.next().is_some() {
            return None;
        }
        let within = |p: &&LiveSubshape| (0.0..=length).contains(&ahead(start, p));
        Some(pieces.iter().copied().filter(within).collect())
    }

    /// Every piece of the edge `name` is or is a piece of, on all bodies.
    fn pieces_named(&self, name: &TopoName) -> Vec<&LiveSubshape> {
        let whole = name.whole();
        let mut pieces: Vec<&LiveSubshape> = Vec::new();
        let split = self.entries().iter().filter(|(other, _)| {
            matches!(other.tag, NameTag::SplitPiece { .. }) && other.whole() == whole
        });
        for live in self
            .resolve(whole)
            .iter()
            .chain(split.flat_map(|(_, live)| live))
        {
            if pieces.iter().all(|p| !p.shape.is_same(&live.shape)) {
                pieces.push(live);
            }
        }
        pieces
    }
}

fn shapes(pieces: Vec<&LiveSubshape>) -> Vec<&Shape> {
    pieces.into_iter().map(|p| &p.shape).collect()
}

impl TopoName {
    /// Whether this names the same subshape as `other` once did, before a cut put its pieces on several bodies.
    #[must_use]
    pub fn is_piece_of_same(&self, other: &Self) -> bool {
        self.whole() == other.whole()
    }

    /// The name of the subshape before a cut put its pieces on several bodies.
    pub(crate) fn whole(&self) -> &Self {
        match (&self.tag, self.parents.first()) {
            (NameTag::SplitPiece { .. }, Some(parent)) => parent.whole(),
            _ => self,
        }
    }
}

/// How far `point` lies beside the line through `on` along `direction`.
fn beside_line(point: [f64; 3], on: [f64; 3], direction: [f64; 3]) -> f64 {
    let apart = Vector3::from(point) - Vector3::from(on);
    apart.cross(&Vector3::from(direction)).norm()
}

/// The center of the circle `piece` is an arc of.
fn center(piece: &LiveSubshape) -> Option<Vector3<f64>> {
    let at = piece.shape.as_edge()?.circle_axis()?.location();
    Some(Vector3::new(at.x(), at.y(), at.z()))
}

/// How far `to` lies ahead of `from` along the line `curve` lies on, or the angle around its circle.
fn offset(curve: &LiveSubshape, from: [f64; 3], to: [f64; 3]) -> f64 {
    let (from, to) = (Vector3::from(from), Vector3::from(to));
    match (curve.fingerprint.geometry, center(curve)) {
        (GeometryKey::Line { direction }, _) => (to - from).dot(&Vector3::from(direction)),
        (GeometryKey::Circle { axis, .. }, Some(center)) => {
            let (from, to) = (from - center, to - center);
            math::atan2(from.cross(&to).dot(&Vector3::from(axis)), from.dot(&to))
        }
        _ => 0.0,
    }
}

/// Whether two straight pieces lie on one line, or two arcs on one circle.
fn on_one_curve(a: &LiveSubshape, b: &LiveSubshape) -> bool {
    let slack = ON_CURVE * a.fingerprint.size.max(b.fingerprint.size);
    match (a.fingerprint.geometry, b.fingerprint.geometry) {
        (GeometryKey::Line { direction }, GeometryKey::Line { direction: other }) => {
            let turned = Vector3::from(direction).cross(&Vector3::from(other)).norm();
            turned <= ON_CURVE
                && beside_line(a.fingerprint.centroid, b.fingerprint.centroid, other) <= slack
        }
        (
            GeometryKey::Circle { axis, radius },
            GeometryKey::Circle {
                axis: other_axis,
                radius: other,
            },
        ) => {
            let turned = Vector3::from(axis).cross(&Vector3::from(other_axis)).norm();
            let apart = center(a).zip(center(b)).map(|(a, b)| (a - b).norm());
            turned <= ON_CURVE
                && (radius - other).abs() <= slack
                && apart.is_some_and(|apart| apart <= slack)
        }
        _ => false,
    }
}

/// Whether the straight `piece` lies on the line `old` lay on.
fn lies_along(piece: &LiveSubshape, old: &Fingerprint) -> bool {
    let GeometryKey::Line { direction } = old.geometry else {
        return false;
    };
    let slack = ON_CURVE * old.size.max(piece.fingerprint.size);
    beside_line(piece.fingerprint.centroid, old.centroid, direction) <= slack
}

/// Whether the middle of `piece` lies within the length of `old` or the other way around, seen
/// along the line or around the circle.
fn shares_middle(piece: &LiveSubshape, old: &Fingerprint) -> bool {
    let now = &piece.fingerprint;
    match (old.geometry, now.geometry) {
        (GeometryKey::Line { direction }, GeometryKey::Line { .. }) => {
            let apart = Vector3::from(now.centroid) - Vector3::from(old.centroid);
            apart.dot(&Vector3::from(direction)).abs() <= old.size.max(now.size) / 2.0 + NOISE
        }
        (GeometryKey::Circle { axis, radius }, GeometryKey::Circle { radius: other, .. }) => {
            let (half, other_half) = (old.size / radius / 2.0, now.size / other / 2.0);
            if half >= PI - ON_CURVE {
                return true;
            }
            let Some(center) = center(piece) else {
                return false;
            };
            // The middle of an arc's mass lies nearer to the center than the arc.
            let to_old = Vector3::from(old.centroid) - center;
            let to_now = Vector3::from(now.centroid) - center;
            let slack = ON_CURVE * radius;
            let moved = to_old.dot(&Vector3::from(axis)).abs() > slack
                || (to_old.norm() - radius * math::sin(half) / half).abs() > slack;
            let around = to_old.norm() * to_now.norm();
            !moved
                && around > 0.0
                && math::acos((to_old.dot(&to_now) / around).clamp(-1.0, 1.0))
                    <= half.max(other_half) + NOISE
        }
        _ => false,
    }
}

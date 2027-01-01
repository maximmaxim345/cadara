use super::chamfer_sides::{off_square, sides_of, with_picked, Second, Side};
use super::edge_sets::{in_set, plain_error, sets_error, EdgeSet, SetTarget};
use super::naming::edge_touches_vertex;
use super::WalkState;
use crate::built_model::BuiltModel;
use crate::number::Number;
use crate::operation::chamfer::{Chamfer, ChamferTarget, SecondSize};
use crate::operation::fillet::{Fillet, FilletTarget};
use crate::persistent_data::ModelingTransaction;
use crate::step_error::{
    lowercased, ChamferError, Corner, Distances, FilletError, Length, ListPick, PickedEdge,
    StepWarning, WalkError,
};
use crate::topo::name::{NameTag, SubshapeKind, ThreadFace, TopoName, TopoRef};
use crate::topo::pieces::EdgePieces;
use crate::topo::registry::NameRegistry;
use nalgebra::Vector3;
use occara::shape::{
    ChamferBuilder, Compound, Edge, Face, FilletBuilder, Shape, ShapeHistory, ShapeState,
};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;
use web_time::Duration;

/// A fillet or chamfer with its size.
#[derive(Debug, Clone, Copy)]
pub(super) enum EdgeFeature<'a> {
    /// The radius at the first and at the last vertex of a chain of tangent edges.
    Fillet { radius: f64, last: f64 },
    Chamfer {
        distance: f64,
        second: Option<Second<'a>>,
    },
}

impl EdgeFeature<'_> {
    const fn face_tag(self) -> NameTag {
        match self {
            Self::Fillet { .. } => NameTag::FilletFace,
            Self::Chamfer { .. } => NameTag::ChamferFace,
        }
    }

    const fn missing_error(self) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::MissingTarget),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::MissingTarget),
        }
    }

    /// A fillet with one radius.
    pub(super) const fn fillet(radius: f64) -> Self {
        Self::Fillet {
            radius,
            last: radius,
        }
    }

    /// A chamfer with one distance.
    pub(super) const fn chamfer(distance: f64) -> Self {
        Self::Chamfer {
            distance,
            second: None,
        }
    }

    /// Whether a fillet's radius changes along its edges.
    pub(super) const fn changes(self) -> bool {
        match self {
            Self::Fillet { radius, last } => radius.to_bits() != last.to_bits(),
            Self::Chamfer { .. } => false,
        }
    }

    /// A fillet with its radii changed by `by` mm, `None` for a chamfer and for a radius no larger than that.
    fn nudged(self, by: f64) -> Option<Self> {
        match self {
            Self::Fillet { radius, last } if radius.min(last) > by.abs() => Some(Self::Fillet {
                radius: radius + by,
                last: last + by,
            }),
            Self::Fillet { .. } | Self::Chamfer { .. } => None,
        }
    }

    /// The largest size along the edges, a radius or a distance.
    pub(super) const fn size(self) -> f64 {
        match self {
            Self::Fillet { radius, last } => radius.max(last),
            Self::Chamfer { distance, second } => match second {
                Some(Second {
                    size: SecondSize::Distance(other),
                    ..
                }) => distance.max(other),
                _ => distance,
            },
        }
    }

    /// The feature with `size` at most, which is below the size it has.
    pub(super) fn resized(self, size: f64) -> Self {
        self.lowered(Distances::Both, size)
    }

    /// The feature with `size` at most for a fillet's radii or for the distances of a chamfer `lower` names.
    fn lowered(self, lower: Distances, size: f64) -> Self {
        match self {
            Self::Fillet { radius, last } => Self::Fillet {
                radius: radius.min(size),
                last: last.min(size),
            },
            Self::Chamfer { distance, second } => {
                let distance = match lower {
                    Distances::Second => distance,
                    _ => distance.min(size),
                };
                let second = second.map(|second| Second {
                    size: match second.size {
                        SecondSize::Distance(other) if lower != Distances::First => off_square(
                            distance,
                            SecondSize::Distance(other.min(size)),
                            second.sides,
                        ),
                        kept => kept,
                    },
                    sides: second.sides,
                });
                Self::Chamfer { distance, second }
            }
        }
    }

    /// The distances to lower to `size`, at which the feature `builds` with every one of them lowered.
    /// One alone where that builds too, the larger before the other.
    fn to_lower(self, size: f64, builds: &dyn Fn(Self) -> bool) -> Distances {
        let Self::Chamfer {
            distance,
            second:
                Some(Second {
                    size: SecondSize::Distance(other),
                    ..
                }),
        } = self
        else {
            return Distances::Only;
        };
        if other <= size {
            return Distances::First;
        }
        if distance <= size {
            return Distances::Second;
        }
        let alone = if distance > other {
            [Distances::First, Distances::Second]
        } else {
            [Distances::Second, Distances::First]
        };
        alone
            .into_iter()
            .find(|lower| builds(self.lowered(*lower, size)))
            .unwrap_or(Distances::Both)
    }

    /// The plain failure, worded for one edge when `picks` hold the pieces of one pick.
    pub(super) fn kernel_error(self, picks: &[Option<usize>]) -> WalkError {
        let split = picks
            .windows(2)
            .filter(|w| w[0].is_some() && w[0] == w[1])
            .count();
        match (self, picks.len() - split) {
            (Self::Fillet { .. }, 1) => WalkError::Fillet(FilletError::KernelOnEdge),
            (Self::Fillet { .. }, _) => WalkError::Fillet(FilletError::Kernel),
            (Self::Chamfer { .. }, 1) => WalkError::Chamfer(ChamferError::KernelOnEdge),
            (Self::Chamfer { .. }, _) => WalkError::Chamfer(ChamferError::Kernel),
        }
    }

    const fn loose_corner_error(self, edge: PickedEdge) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::LooseCorner { edge }),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::LooseCorner { edge }),
        }
    }

    const fn smooth_edge_error(self) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::SmoothEdge),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::SmoothEdge),
        }
    }

    const fn thread_error(self) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::OnThread),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::OnThread),
        }
    }

    const fn too_large_error(
        self,
        edge: PickedEdge,
        lower: Distances,
        builds: Length,
    ) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::TooLarge { edge, builds }),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::TooLarge {
                edge,
                lower,
                builds,
            }),
        }
    }

    const fn meets_error(
        self,
        edge: PickedEdge,
        other: PickedEdge,
        lower: Distances,
        builds: Length,
    ) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::Meets {
                edge,
                other,
                builds,
            }),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::Meets {
                edge,
                other,
                lower,
                builds,
            }),
        }
    }

    const fn smaller_error(self, lower: Distances, builds: Length) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::Smaller { builds }),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::Smaller { lower, builds }),
        }
    }

    const fn narrow_face_error(self, edge: PickedEdge, width: Length) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::NarrowFace { edge, width }),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::NarrowFace { edge, width }),
        }
    }

    const fn corner_error(self, corner: Corner) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::Corner(corner)),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::Corner(corner)),
        }
    }

    const fn touched_error(self, corner: Corner) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::Touched(corner)),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::Touched(corner)),
        }
    }

    /// How far the feature reaches into each face beside an edge whose outward face normals are `angle` apart, per unit of size.
    pub(super) fn reach(self, angle: f64) -> f64 {
        match self {
            Self::Fillet { .. } => (angle / 2.0).tan(),
            Self::Chamfer { .. } => 1.0,
        }
    }

    /// The largest size that stays within `width` of `face` across from `edge`, whose outward face normals are `angle` apart.
    fn fits(self, edge: &Edge, face: &Face, width: f64, angle: f64) -> f64 {
        let Self::Chamfer {
            distance,
            second: Some(second),
        } = self
        else {
            return width / self.reach(angle).max(1e-3);
        };
        let on_side = second
            .side(edge)
            .is_some_and(|side| Shape::from_face(&side.face).is_same(&Shape::from_face(face)));
        match second.size {
            SecondSize::Distance(other) => {
                let own = if on_side { distance } else { other };
                if own <= width {
                    f64::INFINITY
                } else {
                    width
                }
            }
            SecondSize::Angle(_) if on_side => width,
            // The cut, the two distances and the edge form a triangle.
            SecondSize::Angle(cut) => width * (angle - cut).sin() / cut.sin(),
        }
    }

    /// The warning of a feature that cut through a face behind its edges.
    const fn crossing_warning(self) -> &'static str {
        match self {
            Self::Fillet { .. } => {
                "The fillet cuts through a face behind its edges, so the body crosses itself. Try a smaller radius."
            }
            Self::Chamfer { .. } => {
                "The chamfer cuts through a face behind its edges, so the body crosses itself. Try a smaller distance."
            }
        }
    }

    /// The warning of a feature whose solid fails the kernel's checks.
    const fn broken_warning(self) -> &'static str {
        match self {
            Self::Fillet { .. } => {
                "The fillet left faces that don't fit together, so later steps and exports can go wrong. Try a smaller radius, or fewer edges at once."
            }
            Self::Chamfer { .. } => {
                "The chamfer left faces that don't fit together, so later steps and exports can go wrong. Try a smaller distance, or fewer edges at once."
            }
        }
    }

    /// Whether the feature builds on `edges`, leaving `body` as it was.
    fn builds(self, body: &Shape, edges: &[&Edge]) -> bool {
        builds(body, &[(self, edges.to_vec())])
    }
}

/// Edges with the feature they take.
pub(super) type Part<'a> = (EdgeFeature<'a>, Vec<&'a Edge>);

/// The builder holding the edges of `parts`, `None` when the kernel refuses the body or an edge.
pub(super) fn builder(body: &Shape, parts: &[Part<'_>]) -> Option<EdgeBuilder> {
    let mut builder = match parts.first()?.0 {
        EdgeFeature::Fillet { .. } => EdgeBuilder::Fillet {
            builder: body.fillet().ok()?,
            changing: parts.iter().any(|(feature, _)| feature.changes()),
        },
        EdgeFeature::Chamfer { .. } => EdgeBuilder::Chamfer(body.chamfer().ok()?),
    };
    for (feature, edges) in parts {
        for edge in edges {
            builder.add(*feature, edge)?;
        }
    }
    Some(builder)
}

/// Whether `parts` build together, leaving `body` as it was.
pub(super) fn builds(body: &Shape, parts: &[Part<'_>]) -> bool {
    let untouched = body.state();
    let builds = builder(body, parts).is_some_and(|mut builder| {
        let edges: Vec<&Edge> = parts.iter().flat_map(|(_, e)| e.iter().copied()).collect();
        let touched = touched_edge(body, &edges, &[], &builder.contours());
        (touched.is_none() || !body.is_valid()) && builder.build(body).is_ok()
    });
    untouched.restore();
    builds
}

/// Whether every face of `result` that is not a face of `body` meshes as the view meshes it.
/// Faces the kernel's checks pass skip the mesh, and a copy takes the triangles, since triangles kept in a shape widen its bounding box.
fn made_faces_mesh(body: &Shape, result: &Shape) -> bool {
    let made = made_faces(body, result);
    made.is_valid()
        || made
            .deep_copy()
            .ok()
            .and_then(|copy| copy.mesh_mapped(crate::VIEW_DEFLECTION).ok())
            .is_some_and(|mesh| mesh.face_spans().iter().all(|span| span.count > 0))
}

/// The faces of `result` that are not faces of `body`.
fn made_faces(body: &Shape, result: &Shape) -> Shape {
    let kept: Vec<Shape> = body.faces().map(|f| Shape::from_face(&f)).collect();
    let mut made = Compound::builder();
    for face in result.faces().map(|f| Shape::from_face(&f)) {
        if !kept.iter().any(|k| k.is_same(&face)) {
            made.add(&face);
        }
    }
    made.build()
}

/// Whether a face the feature made from `chosen` or their corners crosses another in `result`.
/// The faces the feature only trimmed are left out: they shrink, so they cross nothing they did not before.
fn made_faces_cross(chosen: &[Edge], history: &dyn ShapeHistory, result: &Shape) -> bool {
    faces_cross(&made_from(chosen, history), result)
}

/// Whether one of the faces `made` meets a face of its solid in `result` it shares no corner with.
/// A sound solid's faces meet only where they share an edge or corner, so such a meeting means the solid crosses itself.
pub(super) fn faces_cross(made: &[Shape], result: &Shape) -> bool {
    result.solids().iter().any(|solid| {
        let faces: Vec<Shape> = solid.faces().map(|f| Shape::from_face(&f)).collect();
        let made: Vec<&Shape> = made
            .iter()
            .filter(|m| faces.iter().any(|f| f.is_same(m)))
            .collect();
        let corners: HashSet<u64> = made
            .iter()
            .flat_map(|face| {
                face.vertices()
                    .map(|v| Shape::from_vertex(&v).identity_hash())
            })
            .collect();
        let apart: Vec<(&Shape, BoundingBox)> = faces
            .iter()
            .filter(|face| {
                face.vertices()
                    .all(|v| !corners.contains(&Shape::from_vertex(&v).identity_hash()))
            })
            .filter_map(|face| face.enclosing_box().map(|b| (face, b)))
            .collect();
        // The section is costly, so only faces whose boxes come close are cut.
        made.iter()
            .filter_map(|face| face.enclosing_box().map(|b| (*face, b)))
            .any(|(face, around)| {
                apart
                    .iter()
                    .any(|(other, other_box)| boxes_touch(&around, other_box) && face.meets(other))
            })
    })
}

/// The faces the feature made from `chosen` and their corners.
fn made_from(chosen: &[Edge], history: &dyn ShapeHistory) -> Vec<Shape> {
    let mut sources: Vec<Shape> = chosen.iter().map(Shape::from_edge).collect();
    for edge in chosen {
        sources.extend(
            Shape::from_edge(edge)
                .vertices()
                .map(|v| Shape::from_vertex(&v)),
        );
    }
    sources
        .iter()
        .flat_map(|sub| history.generated(sub))
        .filter(|made| made.as_face().is_some())
        .collect()
}

/// Whether a face the feature made from `chosen` or their corners meets any face of its solid in `result` that it shares no
/// corner with. Unlike [`made_faces_cross`] it also finds a wall that another made face ends at.
fn made_face_crosses(chosen: &[Edge], history: &dyn ShapeHistory, result: &Shape) -> bool {
    let made = made_from(chosen, history);
    result.solids().iter().any(|solid| {
        let faces: Vec<Shape> = solid.faces().map(|f| Shape::from_face(&f)).collect();
        crossing_pair(&made, &faces).is_some()
    })
}

/// The first of `changed` with a face of `faces`, those of their solid, that it meets without sharing a corner.
/// Unlike [`made_faces_cross`] it also finds two changed faces crossing each other.
pub(super) fn crossing_pair(changed: &[Shape], faces: &[Shape]) -> Option<(Shape, Shape)> {
    let around: Vec<(&Shape, HashSet<u64>, BoundingBox)> = faces
        .iter()
        .filter_map(|face| Some((face, corners(face), face.enclosing_box()?)))
        .collect();
    changed.iter().find_map(|face| {
        let (_, own, own_box) = around.iter().find(|(other, ..)| other.is_same(face))?;
        around
            .iter()
            .find(|(other, corners, other_box)| {
                corners.is_disjoint(own) && boxes_touch(own_box, other_box) && face.meets(other)
            })
            .map(|(other, ..)| (face.clone(), (*other).clone()))
    })
}

fn corners(face: &Shape) -> HashSet<u64> {
    face.vertices()
        .map(|v| Shape::from_vertex(&v).identity_hash())
        .collect()
}

/// Minimum and maximum corner of a box around a shape.
pub(super) type BoundingBox = ([f64; 3], [f64; 3]);

/// Whether two boxes overlap or touch, with room for the kernel's tolerance.
pub(super) fn boxes_touch(a: &BoundingBox, b: &BoundingBox) -> bool {
    const ROOM: f64 = 1e-6;
    (0..3).all(|i| a.0[i] <= b.1[i] + ROOM && b.0[i] <= a.1[i] + ROOM)
}

pub(super) struct Built {
    pub(super) shape: Shape,
    /// Whether the kernel's checks pass the shape.
    valid: bool,
}

/// Why a builder gives no shape to go on with.
pub(super) enum Unbuilt {
    /// The kernel gave up.
    Kernel,
    /// The kernel gave this shape, which is no solid or doesn't draw.
    Broken(Shape),
}

pub(super) enum EdgeBuilder {
    Fillet {
        builder: FilletBuilder,
        /// Whether the radius of one of its fillets changes along the edges.
        changing: bool,
    },
    Chamfer(ChamferBuilder),
}

impl EdgeBuilder {
    fn add(&mut self, feature: EdgeFeature<'_>, edge: &Edge) -> Option<()> {
        match (self, feature) {
            (Self::Fillet { builder, .. }, EdgeFeature::Fillet { radius, last })
                if feature.changes() =>
            {
                builder.add_changing(radius, last, edge).ok()
            }
            (Self::Fillet { builder, .. }, _) => builder.add(feature.size(), edge).ok(),
            (
                Self::Chamfer(builder),
                EdgeFeature::Chamfer {
                    distance,
                    second: Some(second),
                },
            ) => {
                // An edge without two faces beside it has no corner to cut, and the kernel would skip it too.
                let Some(side) = second.side(edge) else {
                    return Some(());
                };
                match second.size {
                    SecondSize::Distance(other) => {
                        builder.add_two_distances(distance, other, edge, &side.face)
                    }
                    SecondSize::Angle(angle) => {
                        builder.add_angle(distance, angle, edge, &side.face)
                    }
                }
                .ok()
            }
            (Self::Chamfer(builder), _) => builder.add(feature.size(), edge).ok(),
        }
    }

    /// The shape built on `body`. It counts as broken also when its shells don't close, since every later boolean takes such
    /// a solid as empty, and when a face it made doesn't mesh, since the view and exports would leave that face out.
    pub(super) fn build(&mut self, body: &Shape) -> Result<Built, Unbuilt> {
        let shape = match self {
            Self::Fillet { builder, .. } => builder.build().ok(),
            Self::Chamfer(builder) => builder.build().ok(),
        }
        .ok_or(Unbuilt::Kernel)?;
        // The kernel's checks can crash on a solid without volume, so they run only on one with volume.
        let sized = shape.solids().iter().all(|s| s.volume() > 0.0);
        if !sized || !shape.shells_are_closed() {
            return Err(Unbuilt::Broken(shape));
        }
        // The check of the whole result is cheap and nearly always passes. The faces the step made decide otherwise.
        let valid = shape.is_valid();
        let draws = match self {
            // A changing radius now and then gives a shape that draws but crosses itself, so it has to pass the kernel's checks.
            Self::Fillet { changing: true, .. } => {
                valid || (!body.is_valid() && made_faces(body, &shape).is_valid())
            }
            _ => valid || made_faces_mesh(body, &shape),
        };
        if draws {
            Ok(Built { shape, valid })
        } else {
            Err(Unbuilt::Broken(shape))
        }
    }

    pub(super) fn contours(&self) -> Vec<Vec<Shape>> {
        match self {
            Self::Fillet { builder, .. } => builder.contours(),
            Self::Chamfer(builder) => builder.contours(),
        }
    }

    fn history(&self) -> &dyn ShapeHistory {
        match self {
            Self::Fillet { builder, .. } => builder,
            Self::Chamfer(builder) => builder,
        }
    }

    fn into_history(self) -> Box<dyn ShapeHistory> {
        match self {
            Self::Fillet { builder, .. } => Box::new(builder),
            Self::Chamfer(builder) => Box::new(builder),
        }
    }
}

impl WalkState<'_> {
    pub(super) fn apply_fillet(&mut self, step: Uuid, f: &Fillet) {
        if !f.more_sets.is_empty() {
            self.apply_fillet_sets(step, f);
            return;
        }
        let target = SetTarget {
            place: None,
            id: None,
            target: &f.target,
            radius: f.radius,
        };
        if let Some(set) = self.fillet_set(step, f, &target) {
            self.apply_edge_feature(step, &[set]);
        }
    }

    /// The edges `target` picks for `feature` with their places in the pick list, `None` with none left to round.
    /// `place` is the set they belong to in a fillet of several, and a piece of a cut edge one of the `elsewhere` picks
    /// stands for stays with it.
    pub(super) fn fillet_target(
        &mut self,
        step: Uuid,
        target: &FilletTarget,
        place: Option<usize>,
        feature: EdgeFeature<'_>,
        elsewhere: &[TopoRef],
    ) -> Option<(Vec<Edge>, Vec<Option<usize>>)> {
        let (refs, resolved): (&[TopoRef], _) = match target {
            FilletTarget::WholeBody => (&[], ResolvedPicks::unpicked(self.body.edges())),
            FilletTarget::Face(r) => {
                let (faces, unresolved) =
                    (self.names).resolve_each(std::slice::from_ref(r), Shape::as_face);
                let resolved = ResolvedPicks {
                    unresolved,
                    ..ResolvedPicks::unpicked(faces.iter().flat_map(Face::edges))
                };
                (&[], resolved)
            }
            FilletTarget::Edges(refs) => (refs, resolve_picks(&self.names, refs, elsewhere)),
        };
        self.edges_of_picks(step, refs, resolved, place, feature)
    }

    pub(super) fn apply_chamfer(&mut self, step: Uuid, c: &Chamfer) {
        let ChamferTarget::Edges(refs) = &c.target;
        let resolved = resolve_picks(&self.names, refs, &self.later_picks);
        let even = EdgeFeature::chamfer(c.distance);
        let Some((chosen, picks)) = self.edges_of_picks(step, refs, resolved, None, even) else {
            return;
        };
        let mut sides: Vec<Side> = Vec::new();
        if let Some(uneven) = c.uneven.as_deref() {
            match sides_of(&self.body, &self.names, uneven, refs, &chosen, &picks) {
                Ok(found) => {
                    self.warn_of_sides(step, uneven, refs, &found);
                    sides = found.sides;
                }
                Err(error) => {
                    self.fail(step, error);
                    return;
                }
            }
        }
        self.apply_edge_feature(
            step,
            &[EdgeSet {
                place: None,
                number: Number::Distance,
                feature: EdgeFeature::Chamfer {
                    distance: c.distance,
                    second: c.uneven.as_ref().map(|uneven| Second {
                        size: off_square(c.distance, uneven.size, &sides),
                        sides: &sides,
                    }),
                },
                edges: chosen,
                picks,
                ends: None,
            }],
        );
    }

    /// The edges `feature` takes of what the picks `refs` resolved to with their places in the pick list, reporting what it
    /// leaves out, `None` with none left.
    fn edges_of_picks(
        &mut self,
        step: Uuid,
        refs: &[TopoRef],
        mut resolved: ResolvedPicks,
        place: Option<usize>,
        feature: EdgeFeature<'_>,
    ) -> Option<(Vec<Edge>, Vec<Option<usize>>)> {
        // Pieces the kernel refuses don't take the other picked edges down with them.
        if let Some(fewer) = resolved.without_pieces() {
            let builds = |picks: &ResolvedPicks| {
                feature.builds(&self.body, &picks.edges.iter().collect::<Vec<_>>())
            };
            if !builds(&resolved) && builds(&fewer) {
                resolved = fewer;
            }
        }
        let ResolvedPicks {
            edges,
            picks,
            unresolved,
            cut,
            ..
        } = resolved;
        if unresolved {
            self.report_lost_edges(step, refs, &picks, place, feature.missing_error());
        }
        // An empty pick list is a feature still being set up, not an error.
        if edges.is_empty() {
            return None;
        }
        self.warn_of_left_pieces(step, &edges, cut, place, feature);
        Some((edges, picks))
    }

    /// Fails `step` with `error` when no picked edge is left, else warns how many of the `picked` were lost,
    /// naming a suppressed step they lie on.
    pub(super) fn report_lost_edges(
        &mut self,
        step: Uuid,
        picked: &[TopoRef],
        picks: &[Option<usize>],
        place: Option<usize>,
        error: WalkError,
    ) {
        let error = in_set(place, error);
        let lost: Vec<&TopoRef> = picked
            .iter()
            .enumerate()
            .filter(|(index, _)| !picks.contains(&Some(*index)))
            .map(|(_, r)| r)
            .collect();
        for reference in &lost {
            self.lose(step, ListPick::Subshape(Box::new((*reference).clone())));
        }
        if picks.is_empty() {
            self.fail(step, error);
            return;
        }
        let mut on_steps = lost.iter().map(|r| r.name.step);
        let suppressed = on_steps.find(|step| self.suppressed.contains(step));
        let total = picked.len();
        let message = suppressed.map_or_else(
            || {
                let was = if lost.len() == 1 { "was" } else { "were" };
                format!(
                    "{} of {total} picked edges {was} lost after an earlier step changed.",
                    lost.len()
                )
            },
            |step| {
                let name = self.called.step(step);
                let on = lost
                    .iter()
                    .filter(|r| self.suppressed.contains(&r.name.step))
                    .count();
                if on < lost.len() {
                    return format!(
                        "{} of {total} picked edges were lost, {on} of them on {name}, which is suppressed.",
                        lost.len()
                    );
                }
                let is = if on == 1 { "is" } else { "are" };
                format!("{on} of {total} picked edges {is} on {name}, which is suppressed.")
            },
        );
        self.warnings.push(StepWarning {
            step,
            message: place.map_or_else(
                || message.clone(),
                |set| format!("In set {}, {message}", set + 1),
            ),
            accept: vec![],
            pick_again: Some(error),
            only_here: false,
        });
    }

    /// Warns that `feature` leaves out pieces of `cut` edges that are not in `chosen`, with Looks
    /// right storing the piece each of them takes.
    fn warn_of_left_pieces(
        &mut self,
        step: Uuid,
        chosen: &[Edge],
        mut cut: Vec<CutPick>,
        place: Option<usize>,
        feature: EdgeFeature<'_>,
    ) {
        let is_chosen = |piece: &Shape| {
            let mut chosen = chosen.iter();
            chosen.any(|edge| Shape::from_edge(edge).is_same(piece))
        };
        cut.retain(|c| !c.left.iter().all(is_chosen));
        if cut.is_empty() {
            return;
        }
        let done = match feature {
            EdgeFeature::Fillet { .. } => "rounded",
            EdgeFeature::Chamfer { .. } => "chamfered",
        };
        let message = if cut.len() == 1 {
            format!("A picked edge was cut into pieces and not all of them are {done}, check it.")
        } else {
            format!(
                "{} picked edges were cut into pieces and not all of them are {done}, check them.",
                cut.len()
            )
        };
        let one_each: Option<Vec<(TopoRef, TopoRef)>> = cut
            .into_iter()
            .map(|c| match c.taken.as_slice() {
                [only] => Some((c.pick, self.names.reference(only, &self.body)?)),
                _ => None,
            })
            .collect();
        self.warnings.push(StepWarning {
            step,
            message: place.map_or_else(
                || message.clone(),
                |set| format!("In set {}, {}", set + 1, lowercased(&message)),
            ),
            accept: one_each
                .map(|replacements| ModelingTransaction::ReplaceReferences {
                    step_id: step,
                    replacements,
                })
                .into_iter()
                .collect(),
            pick_again: Some(in_set(place, feature.missing_error())),
            only_here: false,
        });
    }

    /// Warns of picked edges the feature left as they are, and of a result that crosses itself or is `broken`.
    fn warn_of_result(
        &mut self,
        step: Uuid,
        sets: &[EdgeSet<'_>],
        chosen: &[Edge],
        history: &dyn ShapeHistory,
        result: &Shape,
        broken: bool,
    ) {
        for set in sets {
            let smooth = set
                .edges
                .iter()
                .filter(|e| self.body.is_smooth_edge(e))
                .count();
            if smooth == 0 {
                continue;
            }
            let message = if smooth == 1 {
                "1 picked edge joins its faces smoothly and stays as it is.".into()
            } else {
                format!("{smooth} picked edges join their faces smoothly and stay as they are.")
            };
            self.warnings.push(StepWarning {
                step,
                message: set.message(message),
                accept: vec![],
                pick_again: Some(in_set(set.place, set.feature.smooth_edge_error())),
                only_here: true,
            });
        }
        // A handle drag rebuilds every frame, so the checks wait for its release.
        if self.dragged == Some(step) {
            return;
        }
        let message = if made_faces_cross(chosen, history, result) {
            sets[0].feature.crossing_warning()
        } else if broken {
            sets[0].feature.broken_warning()
        } else {
            return;
        };
        self.warnings.push(StepWarning {
            step,
            message: message.into(),
            accept: vec![],
            pick_again: None,
            only_here: false,
        });
    }

    /// Whether one of `edges` bounds the groove of a thread.
    fn on_thread(&self, edges: &[Edge]) -> bool {
        let edges: Vec<Shape> = edges.iter().map(Shape::from_edge).collect();
        self.body.faces().any(|face| {
            let grooved = |name: &TopoName| name.thread_face().is_some_and(ThreadFace::in_groove);
            self.names
                .name_of(&Shape::from_face(&face))
                .is_some_and(grooved)
                && face
                    .edges()
                    .any(|edge| edges.iter().any(|e| e.is_same(&Shape::from_edge(&edge))))
        })
    }

    /// Builds the feature on the edges of `sets`, at least one, and names the faces and boundary edges it creates.
    #[allow(clippy::too_many_lines)]
    pub(super) fn apply_edge_feature(&mut self, step: Uuid, sets: &[EdgeSet<'_>]) {
        if let Some(set) = sets.iter().find(|set| self.on_thread(&set.edges)) {
            self.fail(step, in_set(set.place, set.feature.thread_error()));
            return;
        }
        let feature = sets[0].feature;
        let chosen: Vec<Edge> = sets.iter().flat_map(|s| s.edges.clone()).collect();
        let edges: Vec<&Edge> = chosen.iter().collect();
        // The kernel writes tolerances and curves into the body also when it fails.
        let untouched = self.body.state();
        let parts: Vec<Part<'_>> = sets.iter().map(EdgeSet::part).collect();
        let kernel_error = plain_error(sets);
        let Some(mut builder) = builder(&self.body, &parts) else {
            untouched.restore();
            self.fail(step, kernel_error);
            return;
        };
        // The kernel never builds such an edge and crashes on some of them. A body its checks refuse
        // already can have such edges from its merged faces, and those build.
        let touched = touched_set(&self.body, sets, &builder.contours());
        if let Some(corner) = touched.filter(|_| self.body.is_valid()) {
            self.fail(step, corner);
            return;
        }
        let mut built = builder.build(&self.body);
        // A handle drag rebuilds every frame, so it gets the plain text and the release the retries and the diagnosis.
        let released = self.dragged != Some(step);
        let failed = built.is_err().then(|| {
            let smooth = chosen.iter().all(|e| self.body.is_smooth_edge(e));
            (smooth, builder.contours())
        });
        if let Some((false, contours)) = failed.as_ref().filter(|_| released) {
            (builder, built) = retried(&self.body, &parts, contours, builder, built);
        }
        let mut broken = released && is_broken(&self.body, &untouched, &built);
        if broken && chains_meet(&builder.contours()) {
            let sound = with_nudged_radii(&self.body, &untouched, &parts, &builder, &built);
            if let Some((nudged, result)) = sound {
                builder = nudged;
                built = Ok(result);
                broken = false;
            }
        }
        let Ok(result) = built else {
            untouched.restore();
            let (smooth, contours) = failed.expect("no retry unmakes a shape");
            // The retries don't use up the time for the diagnosis.
            let started = self.sources.now();
            let error = if smooth {
                feature.smooth_edge_error()
            } else if released {
                self.explain(started, |body, time_left| match sets {
                    [set] => in_set(
                        set.place,
                        edge_feature_error(
                            body,
                            &edges,
                            &[],
                            &set.picks,
                            &contours,
                            &builder,
                            feature,
                            time_left,
                        ),
                    ),
                    _ => sets_error(body, sets, &contours, &builder, time_left),
                })
            } else {
                kernel_error
            };
            self.fail(step, error);
            return;
        };
        let history = builder.into_history();
        let result = result.shape;
        self.warn_of_result(step, sets, &chosen, &*history, &result, broken);
        // Capture target names and body vertices before the remap.
        let targets: Vec<(Edge, Option<TopoName>)> = chosen
            .iter()
            .map(|e| (e.clone(), self.names.name_of(&Shape::from_edge(e)).cloned()))
            .collect();
        let old_vertices: Vec<Shape> = self
            .body
            .vertices()
            .map(|v| Shape::from_vertex(&v))
            .collect();
        self.names.apply_history(&*history, &result);

        // Created faces: rolled/flattened faces from each target edge, plus
        // corner patches generated from vertices where target edges meet.
        let mut created_faces: Vec<(Shape, Vec<TopoName>)> = Vec::new();
        let mut named = targets.iter();
        for set in sets {
            let mut edge_faces: Vec<(Face, Edge)> = Vec::new();
            for (edge, target_name) in named.by_ref().take(set.edges.len()) {
                let parents: Vec<TopoName> = target_name.clone().into_iter().collect();
                for generated in history.generated(&Shape::from_edge(edge)) {
                    if let Some(face) = generated.as_face() {
                        edge_faces.push((face, edge.clone()));
                        created_faces.push((generated, parents.clone()));
                    }
                }
            }
            self.preview_edge_feature(step, set, &edge_faces);
        }
        for vertex in &old_vertices {
            let mut parents: Vec<TopoName> = targets
                .iter()
                .filter(|(e, _)| edge_touches_vertex(e, vertex))
                .filter_map(|(_, n)| n.clone())
                .collect();
            parents.sort_unstable();
            for generated in history.generated(vertex) {
                if generated.as_face().is_some() {
                    created_faces.push((generated, parents.clone()));
                }
            }
        }
        for (face, parents) in &created_faces {
            self.names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag: feature.face_tag(),
                    parents: parents.clone(),
                },
                face.clone(),
            );
        }
        self.body = result;
    }

    /// Why the feature does not build, explained within the walk's diagnosis time left since `started`.
    fn explain(
        &mut self,
        started: web_time::Instant,
        diagnose: impl FnOnce(&Shape, &dyn Fn() -> bool) -> WalkError,
    ) -> WalkError {
        let sources = self.sources;
        let budget = self.diagnosis_left;
        let time_left = || sources.now().duration_since(started) < budget;
        let error = diagnose(&self.body, &time_left);
        self.diagnosis_left = budget.saturating_sub(sources.now().duration_since(started));
        error
    }
}

/// The edges each picked reference resolves to, with the reference's place in the pick list.
pub(super) fn resolve_edges(
    names: &NameRegistry,
    refs: &[TopoRef],
) -> (Vec<Edge>, Vec<Option<usize>>, bool) {
    let mut edges = Vec::new();
    let mut picks = Vec::new();
    let mut unresolved = false;
    for (index, r) in refs.iter().enumerate() {
        let (resolved, missing) = names.resolve_each(std::slice::from_ref(r), Shape::as_edge);
        unresolved |= missing;
        picks.extend(std::iter::repeat_n(Some(index), resolved.len()));
        edges.extend(resolved);
    }
    (edges, picks, unresolved)
}

/// The edges a fillet or chamfer works on.
#[derive(Default)]
struct ResolvedPicks {
    edges: Vec<Edge>,
    /// The place in the pick list of the pick each edge is for.
    picks: Vec<Option<usize>>,
    /// Whether some pick resolved to nothing or to other kinds.
    unresolved: bool,
    cut: Vec<CutPick>,
    /// The places of the picks that find no edge but stand for all pieces of one.
    by_pieces: Vec<usize>,
}

/// A pick of an edge that was cut into pieces, not all of which the pick takes.
#[derive(Clone)]
struct CutPick {
    /// The place of `pick` in the pick list.
    index: usize,
    pick: TopoRef,
    taken: Vec<Shape>,
    left: Vec<Shape>,
}

impl ResolvedPicks {
    /// `edges` nobody picked one by one.
    fn unpicked(edges: impl Iterator<Item = Edge>) -> Self {
        let edges: Vec<Edge> = edges.collect();
        Self {
            picks: vec![None; edges.len()],
            edges,
            ..Self::default()
        }
    }

    /// These with the picks that only stand for pieces counted as lost, `None` when there are none
    /// or nothing else is picked.
    fn without_pieces(&self) -> Option<Self> {
        let kept = |pick: &Option<usize>| pick.is_none_or(|index| !self.by_pieces.contains(&index));
        if self.by_pieces.is_empty() || !self.picks.iter().any(kept) {
            return None;
        }
        let (picks, edges) = (self.picks.iter().zip(&self.edges))
            .filter(|(pick, _)| kept(pick))
            .map(|(pick, edge)| (*pick, edge.clone()))
            .unzip();
        let cut = self.cut.iter().filter(|cut| kept(&Some(cut.index)));
        Some(Self {
            edges,
            picks,
            unresolved: true,
            cut: cut.cloned().collect(),
            by_pieces: Vec::new(),
        })
    }
}

fn resolve_picks(names: &NameRegistry, refs: &[TopoRef], later: &[TopoRef]) -> ResolvedPicks {
    let mut resolved = ResolvedPicks::default();
    for (index, r) in refs.iter().enumerate() {
        let EdgePieces { taken, left, found } = names.pick_pieces(r, later);
        let edges: Vec<Edge> = taken.iter().filter_map(|s| s.as_edge()).collect();
        if edges.is_empty() || edges.len() != taken.len() {
            resolved.unresolved = true;
            continue;
        }
        if !found {
            resolved.by_pieces.push(index);
        }
        let picks = std::iter::repeat_n(Some(index), edges.len());
        resolved.picks.extend(picks);
        resolved.edges.extend(edges);
        if !left.is_empty() {
            resolved.cut.push(CutPick {
                index,
                pick: r.clone(),
                taken: taken.into_iter().cloned().collect(),
                left: left.into_iter().cloned().collect(),
            });
        }
    }
    resolved
}

/// Another builder of `parts` with what it builds, after `failed` only gave `built`. It is the one to explain when none builds.
fn retried(
    body: &Shape,
    parts: &[Part<'_>],
    contours: &[Vec<Shape>],
    failed: EdgeBuilder,
    built: Result<Built, Unbuilt>,
) -> (EdgeBuilder, Result<Built, Unbuilt>) {
    let mut last = (failed, built);
    if let Some(mut retry) = from_other_starts(body, parts, contours) {
        let built = retry.build(body);
        last = (retry, built);
        if last.1.is_ok() {
            return last;
        }
    }
    smallest_first(body, parts).map_or(last, |(retry, built)| (retry, Ok(built)))
}

/// The builder of `parts` with their chains started from other edges, `None` when no chain has one.
fn from_other_starts(
    body: &Shape,
    parts: &[Part<'_>],
    contours: &[Vec<Shape>],
) -> Option<EdgeBuilder> {
    let starts: Vec<Option<Vec<Edge>>> = parts
        .iter()
        .map(|(feature, edges)| {
            // The start edge sets which end of the chain comes first, so a changing radius keeps its own.
            (!feature.changes())
                .then(|| other_starts(edges, contours))
                .flatten()
        })
        .collect();
    if starts.iter().all(Option::is_none) {
        return None;
    }
    let restarted: Vec<Part<'_>> = parts
        .iter()
        .zip(&starts)
        .map(|((feature, edges), starts)| {
            let edges = starts
                .as_ref()
                .map_or_else(|| edges.clone(), |starts| starts.iter().collect());
            (*feature, edges)
        })
        .collect();
    builder(body, &restarted)
}

/// The builder of `parts` with the smallest size added first and what it builds, `None` when they come in that order already.
/// The kernel can fail on a large radius beside a smaller one added after it, though their fillets lie apart.
fn smallest_first(body: &Shape, parts: &[Part<'_>]) -> Option<(EdgeBuilder, Built)> {
    if parts.is_sorted_by(|(a, _), (b, _)| a.size() <= b.size()) {
        return None;
    }
    let mut sorted = parts.to_vec();
    sorted.sort_by(|(a, _), (b, _)| a.size().total_cmp(&b.size()));
    let mut builder = builder(body, &sorted)?;
    let result = builder.build(body).ok()?;
    Some((builder, result))
}

/// Whether the kernel gave a shape that is no use, or that its checks refuse though they pass `body` as it was `untouched`.
fn is_broken(body: &Shape, untouched: &ShapeState, built: &Result<Built, Unbuilt>) -> bool {
    match built {
        Ok(built) if built.valid => false,
        // What the kernel wrote into the body while it built the shape can make the checks refuse the body too.
        Ok(built) => {
            let written = built.shape.state();
            untouched.restore();
            let sound = body.is_valid();
            written.restore();
            sound
        }
        Err(Unbuilt::Broken(_)) => true,
        Err(Unbuilt::Kernel) => false,
    }
}

/// Whether two of the chains of tangent edges in `contours` end in one corner.
fn chains_meet(contours: &[Vec<Shape>]) -> bool {
    let mut seen = HashSet::new();
    contours.iter().any(|chain| {
        let corners: HashSet<u64> = chain.iter().flat_map(corner_hashes).collect();
        let meets = !seen.is_disjoint(&corners);
        seen.extend(corners);
        meets
    })
}

/// How many mm [`with_nudged_radii`] changes a radius by, in the order it tries them, none more than the kernel's tolerance.
/// Of 1,496 corners that rounding broke, these made 1,305, 138, 40, 12 and 1 sound. The list decides how a saved step builds.
const NUDGES: [f64; 5] = [1e-9, -1e-9, 1e-8, -1e-8, 1e-7];

/// The fillets of `parts` with their radii changed by next to nothing, when that makes a sound shape of the `untouched` body
/// where `built`, made by `first`, is broken.
/// Where two fillets meet in a corner, rounding decides whether the kernel closes it, and the next radius comes out right.
/// A shape that crosses itself is broken for another reason: at a radius as large as the wall behind its edge allows, a
/// slightly different one passes the kernel's checks but still cuts through the wall.
fn with_nudged_radii(
    body: &Shape,
    untouched: &ShapeState,
    parts: &[Part<'_>],
    first: &EdgeBuilder,
    built: &Result<Built, Unbuilt>,
) -> Option<(EdgeBuilder, Built)> {
    let (Ok(Built { shape, .. }) | Err(Unbuilt::Broken(shape))) = built else {
        return None;
    };
    let edges: Vec<Edge> = parts
        .iter()
        .flat_map(|(_, edges)| edges.iter().copied().cloned())
        .collect();
    if made_face_crosses(&edges, first.history(), shape) {
        return None;
    }
    // The broken shape shares faces with the body, and is kept when no try is sound.
    let written = shape.state();
    let sound = NUDGES.iter().find_map(|&by| {
        // A try starts from the body as it was, not from what the ones before wrote into it.
        untouched.restore();
        let nudged: Option<Vec<Part<'_>>> = parts
            .iter()
            .map(|(feature, edges)| Some((feature.nudged(by)?, edges.clone())))
            .collect();
        let mut builder = builder(body, &nudged?)?;
        let built = builder.build(body).ok().filter(|built| built.valid)?;
        (!made_face_crosses(&edges, builder.history(), &built.shape)).then_some((builder, built))
    });
    if sound.is_none() {
        untouched.restore();
        written.restore();
    }
    sound
}

/// The picked edges with each chain of tangent edges started from another of its edges, `None` when no chain has one.
/// The kernel can fail on a chain from one start edge and build it from another.
fn other_starts(picked: &[&Edge], contours: &[Vec<Shape>]) -> Option<Vec<Edge>> {
    let mut starts: Vec<Edge> = Vec::new();
    let mut seen: Vec<usize> = Vec::new();
    let mut changed = false;
    for edge in picked {
        let sub = Shape::from_edge(edge);
        let Some(index) = contours
            .iter()
            .position(|contour| contour.iter().any(|e| e.is_same(&sub)))
        else {
            starts.push((*edge).clone());
            continue;
        };
        if seen.contains(&index) {
            continue;
        }
        seen.push(index);
        match contours[index]
            .iter()
            .find(|e| !e.is_same(&sub))
            .and_then(Shape::as_edge)
        {
            Some(other) => {
                starts.push(other);
                changed = true;
            }
            None => starts.push((*edge).clone()),
        }
    }
    changed.then_some(starts)
}

/// The pick whose chain of tangent edges holds `contour_edge`.
fn pick_of(
    contour_edge: &Shape,
    edges: &[&Edge],
    picks: &[Option<usize>],
    contours: &[Vec<Shape>],
) -> PickedEdge {
    let contour = contours
        .iter()
        .find(|c| c.iter().any(|e| e.is_same(contour_edge)));
    let picked = edges.iter().zip(picks).find(|(edge, _)| {
        let sub = Shape::from_edge(edge);
        sub.is_same(contour_edge) || contour.is_some_and(|c| c.iter().any(|e| e.is_same(&sub)))
    });
    PickedEdge(picked.and_then(|(_, pick)| *pick))
}

/// The first of the picked `edges`, or of the `contours` they run on into, that another edge of
/// a face beside it touches in a point where only three faces meet, like the rim of a plate a
/// round boss touches. Where more faces meet, some of these edges build.
fn touched_edge(
    body: &Shape,
    edges: &[&Edge],
    picks: &[Option<usize>],
    contours: &[Vec<Shape>],
) -> Option<Corner> {
    let picked: Vec<Shape> = edges.iter().map(|e| Shape::from_edge(e)).collect();
    let ends: HashSet<u64> = picked
        .iter()
        .chain(contours.iter().flatten())
        .flat_map(corner_hashes)
        .collect();
    // Most faces of a large body lie apart from the edges, so their edges are not read.
    let boundaries: Vec<Boundary> = body
        .faces()
        .filter(|face| !ends.is_disjoint(&corner_hashes(&Shape::from_face(face))))
        .map(|face| Boundary::of(&face))
        .collect();
    let mut faces_at: HashMap<u64, Vec<&Boundary>> = HashMap::new();
    for boundary in &boundaries {
        for corner in boundary.passes.keys() {
            faces_at.entry(*corner).or_default().push(boundary);
        }
    }
    let touched = |edge: &Shape| {
        let hash = edge.identity_hash();
        corner_hashes(edge).iter().any(|corner| {
            let faces = faces_at.get(corner).map_or(&[][..], Vec::as_slice);
            faces.len() == 3
                && faces
                    .iter()
                    .any(|face| face.edges.contains(&hash) && face.passes[corner] > 2)
        })
    };
    let smooth = |edge: &Shape| edge.as_edge().is_some_and(|e| body.is_smooth_edge(&e));
    let refused = |edge: &&Shape| touched(edge) && !smooth(edge);
    let (edge, on_chain) = picked
        .iter()
        .find(refused)
        .map(|edge| (edge, false))
        .or_else(|| Some((contours.iter().flatten().find(refused)?, true)))?;
    Some(Corner {
        edge: pick_of(edge, edges, picks, contours),
        on_chain,
        radius: None,
    })
}

/// The failure of the first of `sets` holding an edge [`touched_edge`] refuses.
fn touched_set(body: &Shape, sets: &[EdgeSet], contours: &[Vec<Shape>]) -> Option<WalkError> {
    sets.iter().find_map(|set| {
        let edges: Vec<&Edge> = set.edges.iter().collect();
        let holds = |chain: &&Vec<Shape>| {
            chain.iter().any(|on| {
                set.edges
                    .iter()
                    .any(|edge| Shape::from_edge(edge).is_same(on))
            })
        };
        let chains: Vec<Vec<Shape>> = contours.iter().filter(holds).cloned().collect();
        let corner = touched_edge(body, &edges, &set.picks, &chains)?;
        Some(in_set(set.place, set.feature.touched_error(corner)))
    })
}

/// The identity hashes of the vertices of `shape`.
fn corner_hashes(shape: &Shape) -> HashSet<u64> {
    shape
        .vertices()
        .map(|v| Shape::from_vertex(&v).identity_hash())
        .collect()
}

/// The identity hashes of the edges and vertices around a face.
struct Boundary {
    /// The edges the face ends at, without its seams.
    edges: HashSet<u64>,
    /// How many of these edges start or end at each vertex, two where the boundary passes once.
    passes: HashMap<u64, usize>,
}

impl Boundary {
    fn of(face: &Face) -> Self {
        let mut boundary = Self {
            edges: HashSet::new(),
            passes: HashMap::new(),
        };
        for edge in face.edges() {
            let sub = Shape::from_edge(&edge);
            let corners = corner_hashes(&sub);
            let seam = face.is_seam(&edge);
            if !seam && !boundary.edges.insert(sub.identity_hash()) {
                continue;
            }
            // A closed edge starts and ends at its only vertex.
            let ends = if corners.len() == 1 { 2 } else { 1 };
            for corner in corners {
                *boundary.passes.entry(corner).or_default() += if seam { 0 } else { ends };
            }
        }
        boundary
    }
}

/// Why the feature does not build on `edges`, naming only what building its advice confirms, with the parts `beside` it.
#[allow(clippy::too_many_arguments)]
pub(super) fn edge_feature_error(
    body: &Shape,
    edges: &[&Edge],
    beside: &[Part<'_>],
    picks: &[Option<usize>],
    contours: &[Vec<Shape>],
    failed: &EdgeBuilder,
    feature: EdgeFeature<'_>,
    time_left: &dyn Fn() -> bool,
) -> WalkError {
    let kernel_error = feature.kernel_error(picks);
    if contours.len() > DIAGNOSED_CHAINS {
        return kernel_error;
    }
    let pick_of = |contour_edge: &Shape| pick_of(contour_edge, edges, picks, contours);
    let parts = [(feature, edges.to_vec())];
    if let Some(corner) = failed_corner(body, &parts, contours, failed, time_left) {
        return feature.corner_error(Corner {
            edge: pick_of(&corner.edge),
            on_chain: corner.on_chain,
            radius: corner.radius,
        });
    }
    let narrowest = narrowest_reach(body, contours, feature, room);
    let builds_as = |feature: EdgeFeature<'_>| {
        let mut parts = vec![(feature, edges.to_vec())];
        parts.extend_from_slice(beside);
        builds(body, &parts)
    };
    let Some(builds) = size_that_builds(
        feature.size(),
        narrowest.as_ref().map(|n| n.limit),
        &|size| builds_as(feature.resized(size)),
        time_left,
    ) else {
        // Without the time to try smaller sizes nothing says that they fail too.
        let loose = contours.iter().flatten().find(|edge| {
            edge.as_edge()
                .and_then(|edge| edge.looseness())
                .is_some_and(|by| by > LOOSE)
        });
        return match loose {
            Some(edge) if time_left() => feature.loose_corner_error(pick_of(edge)),
            _ => kernel_error,
        };
    };
    let lower = feature.to_lower(builds, &|lowered| time_left() && builds_as(lowered));
    let Some(n) =
        narrowest.filter(|n| builds <= n.limit * EXPLAINS && builds >= n.limit / EXPLAINS)
    else {
        return feature.smaller_error(lower, Length::mm(builds));
    };
    let alone = contours.len() == 1
        || n.edge
            .as_edge()
            .is_some_and(|edge| time_left() && !feature.builds(body, &[&edge]));
    let edge = pick_of(&n.edge);
    match n.across.as_ref().map(pick_of) {
        _ if alone && n.width < SLIVER => {
            feature.narrow_face_error(edge, Length::mm(round_down(n.width)))
        }
        _ if alone => feature.too_large_error(edge, lower, Length::mm(builds)),
        Some(other) if other != edge => feature.meets_error(edge, other, lower, Length::mm(builds)),
        _ => feature.smaller_error(lower, Length::mm(builds)),
    }
}

/// How far in mm a corner may lie off its faces before a failure is blamed on it.
const LOOSE: f64 = 0.01;

/// The most chains of tangent edges whose failure is diagnosed, since every try builds them all and some sizes keep the kernel busy for long.
pub(super) const DIAGNOSED_CHAINS: usize = 4;

/// How far the size that builds may lie from the room the faces leave, as a factor, for that room to explain the failure.
const EXPLAINS: f64 = 1.5;

/// Builds the feature tries at smaller sizes before it gives no size.
const SIZE_TRIALS: usize = 3;

/// How long a walk may keep starting builds to explain its failed builds, since the UI waits for the walk.
pub(super) const DIAGNOSIS_TIME: Duration = Duration::from_secs(1);

/// The largest size, of a few tried below the requested one and rounded down to two digits, that `builds`.
/// The first try is `fits`, the size the faces beside the edges leave room for, when it is the smaller.
pub(super) fn size_that_builds(
    requested: f64,
    fits: Option<f64>,
    builds: &dyn Fn(f64) -> bool,
    time_left: &dyn Fn() -> bool,
) -> Option<f64> {
    let mut trial = round_down(fits.filter(|f| *f < requested).unwrap_or(requested / 2.0));
    // Room a hair under the requested size rounds up to it, so the search starts one step below.
    if trial >= requested {
        trial = round_down(requested * 0.99);
    }
    let mut built: Option<f64> = None;
    let mut failed = requested;
    for _ in 0..SIZE_TRIALS {
        if trial <= 0.0 || trial >= failed || built.is_some_and(|b| trial <= b) || !time_left() {
            break;
        }
        if builds(trial) {
            built = Some(trial);
            trial = round_down(f64::midpoint(trial, failed));
        } else {
            failed = trial;
            trial = round_down(built.map_or(trial * 0.8, |b| f64::midpoint(b, trial)));
        }
    }
    built
}

/// How far a face reaches across from an edge, with the contour edge across it whose feature takes the other half.
type Room = (f64, Option<Shape>);

/// The narrowest place beside the contours: the contour edge, the width of the face there and the largest size that fits.
struct Narrowest {
    edge: Shape,
    width: f64,
    limit: f64,
    /// The contour edge across the face whose feature meets this one's in the middle, when that sets the width.
    across: Option<Shape>,
}

fn narrowest_reach(
    body: &Shape,
    contours: &[Vec<Shape>],
    feature: EdgeFeature<'_>,
    room: fn(&Shape, &Face, &[Vec<Shape>]) -> Room,
) -> Option<Narrowest> {
    let faces: Vec<Face> = body.faces().collect();
    let mut narrowest: Option<Narrowest> = None;
    for edge in contours.iter().flatten() {
        let beside: Vec<&Face> = faces
            .iter()
            .filter(|f| f.edges().any(|e| Shape::from_edge(&e).is_same(edge)))
            .collect();
        let [first, second] = beside.as_slice() else {
            continue;
        };
        let Some(angle) = normal_angle(edge, first, second) else {
            continue;
        };
        let Some(sub) = edge.as_edge() else {
            continue;
        };
        for face in [first, second] {
            let (width, across) = room(edge, face, contours);
            let limit = feature.fits(&sub, face, width, angle);
            if narrowest.as_ref().is_none_or(|n| limit < n.limit) {
                narrowest = Some(Narrowest {
                    edge: edge.clone(),
                    width,
                    limit,
                    across,
                });
            }
        }
    }
    narrowest
}

/// The most edges whose room is measured when a tool opens on them, since each one looks at every face.
const MEASURED_EDGES: usize = 12;

impl BuiltModel {
    /// The largest radius of a fillet on `edges` that the faces beside them leave room for, `None` for many edges or none found.
    #[must_use]
    pub fn fillet_room(&self, edges: &[TopoRef]) -> Option<f64> {
        self.room_beside(edges, EdgeFeature::fillet(1.0))
    }

    /// The largest distance of a chamfer on `edges`, like [`Self::fillet_room`].
    #[must_use]
    pub fn chamfer_room(&self, edges: &[TopoRef]) -> Option<f64> {
        self.room_beside(edges, EdgeFeature::chamfer(1.0))
    }

    fn room_beside(&self, edges: &[TopoRef], feature: EdgeFeature<'_>) -> Option<f64> {
        if edges.len() > MEASURED_EDGES {
            return None;
        }
        let (live, _) = self.names.resolve_each(edges, Shape::as_edge);
        // The feature follows the edges tangent to the picked ones, which can come back along the same face.
        let chains = builder(&self.shape, &[(feature, live.iter().collect())])
            .map(|builder| builder.contours())
            .filter(|chains| (1..=MEASURED_EDGES).contains(&chains.iter().flatten().count()))
            .unwrap_or_else(|| live.iter().map(|e| vec![Shape::from_edge(e)]).collect());
        let narrowest = narrowest_reach(&self.shape, &chains, feature, whole_room)?;
        // A sliver is no size to fit, the failing step says what to do about it.
        (narrowest.width >= SLIVER).then_some(narrowest.limit)
    }
}

/// The angle between the outward normals of the two faces beside `edge`, at one of its ends.
pub(super) fn normal_angle(edge: &Shape, first: &Face, second: &Face) -> Option<f64> {
    let (start, _) = edge.as_edge()?.endpoints()?;
    let point = start.point();
    let (ax, ay, az) = first.normal_at(&point)?.get_components();
    let (bx, by, bz) = second.normal_at(&point)?.get_components();
    let dot = Vector3::new(ax, ay, az).dot(&Vector3::new(bx, by, bz));
    Some(dot.clamp(-1.0, 1.0).acos())
}

/// How far `face` reaches across from `edge`: its mean width along the edge, or less where another of its edges comes closer,
/// half as far when that edge is in `contours` too, which is then returned with it.
fn room(edge: &Shape, face: &Face, contours: &[Vec<Shape>]) -> Room {
    let length = length(edge);
    let mean = if length > 0.0 {
        face.area().unwrap_or(0.0) / length
    } else {
        f64::INFINITY
    };
    nearest_across(edge, face, contours)
        .filter(|(reach, _)| *reach < mean)
        .unwrap_or((mean, None))
}

/// Like [`room`], without taking the mean width of a disc or triangle for all it has: with no edge across, the features
/// beside it end in the middle of a disc and at the tip of a triangle, twice as far. A face that bulges to an unpicked
/// curve, like half a disc from its straight edge, reaches less than that.
fn whole_room(edge: &Shape, face: &Face, contours: &[Vec<Shape>]) -> Room {
    nearest_across(edge, face, contours).unwrap_or_else(|| {
        let picked = |e: &Shape| contours.iter().flatten().any(|c| c.is_same(e));
        let around: Vec<Shape> = face.edges().map(|e| Shape::from_edge(&e)).collect();
        let along: f64 = around.iter().filter(|e| picked(e)).map(length).sum();
        let straight = |e: &Shape| e.as_edge().is_some_and(|e| e.is_line());
        let narrows = around.iter().all(|e| picked(e) || straight(e));
        let room = if along > 0.0 {
            let mean = face.area().unwrap_or(0.0) / along;
            mean * if narrows { 2.0 } else { 1.0 }
        } else {
            f64::INFINITY
        };
        (room, None)
    })
}

fn length(edge: &Shape) -> f64 {
    edge.as_edge().and_then(|e| e.length()).unwrap_or(0.0)
}

/// The distance from `edge` to the nearest edge of `face` that does not touch it, `None` without one,
/// half as far when that edge is in `contours` too, which is then returned with it.
fn nearest_across(edge: &Shape, face: &Face, contours: &[Vec<Shape>]) -> Option<Room> {
    let mut nearest: Option<Room> = None;
    let ends: Vec<Shape> = edge.vertices().map(|v| Shape::from_vertex(&v)).collect();
    for other in face.edges() {
        let other = Shape::from_edge(&other);
        if other.is_same(edge)
            || other
                .vertices()
                .any(|v| ends.iter().any(|end| end.is_same(&Shape::from_vertex(&v))))
        {
            continue;
        }
        if let Some(distance) = edge.distance(&other) {
            let shared = contours.iter().flatten().any(|e| e.is_same(&other));
            let reach = if shared {
                distance.value / 2.0
            } else {
                distance.value
            };
            if nearest.as_ref().is_none_or(|(least, _)| reach < *least) {
                nearest = Some((reach, shared.then_some(other)));
            }
        }
    }
    nearest
}

/// A face narrower than this beside the feature is a sliver left by geometry that almost lines up, not a size to fit.
const SLIVER: f64 = 0.1;

/// `value` rounded down to two significant digits.
pub(super) fn round_down(value: f64) -> f64 {
    if !value.is_finite() || value <= 0.0 {
        return 0.0;
    }
    let unit = 10f64.powf(value.log10().floor() - 1.0);
    // The nudge keeps a value already on two digits, like 0.3, from dropping a step through float division.
    (value / unit + 1e-9).floor() * unit
}

/// A corner a failed build could not end a feature at, which building the feature on the sharp edges meeting there too gets past.
pub(super) struct FailedCorner {
    /// The contour edge ending at the corner.
    pub edge: Shape,
    /// Whether that edge only follows the picked one.
    pub on_chain: bool,
    /// The one radius those edges built with beside a radius that changes along its chain.
    pub radius: Option<Length>,
}

/// Whether `parts` build with the edges `meeting` theirs in the part at `owner`, each with the side picking it would give it.
fn builds_with(body: &Shape, parts: &[Part<'_>], owner: usize, meeting: &[Edge]) -> bool {
    let sides = match parts[owner].0 {
        EdgeFeature::Chamfer {
            second: Some(second),
            ..
        } => with_picked(body, second.sides, meeting),
        _ => Vec::new(),
    };
    let mut all = parts.to_vec();
    let (feature, edges) = &mut all[owner];
    if let EdgeFeature::Chamfer {
        second: Some(second),
        ..
    } = feature
    {
        second.sides = &sides;
    }
    edges.extend(meeting);
    builds(body, &all)
}

/// The first corner the `failed` build of `parts` could not end a feature at, `None` when the edges meeting there don't help.
pub(super) fn failed_corner(
    body: &Shape,
    parts: &[Part<'_>],
    contours: &[Vec<Shape>],
    failed: &EdgeBuilder,
    time_left: &dyn Fn() -> bool,
) -> Option<FailedCorner> {
    let edges = || parts.iter().flat_map(|(_, edges)| edges.iter().copied());
    let corners = match failed {
        EdgeBuilder::Fillet { builder, .. } => builder.faulty_vertices(),
        EdgeBuilder::Chamfer(_) if !time_left() => return None,
        EdgeBuilder::Chamfer(_) => {
            // The chamfer reports no corners, so a fillet of its size looks for them.
            let mut probe = body.fillet().ok()?;
            for (feature, edges) in parts {
                for edge in edges {
                    probe.add(feature.size(), edge).ok()?;
                }
            }
            let untouched = body.state();
            let builds = probe.build().is_ok();
            untouched.restore();
            if builds {
                return None;
            }
            probe.faulty_vertices()
        }
    };
    if corners.is_empty() {
        return None;
    }
    let at_corner = |shape: &Shape| {
        shape
            .vertices()
            .any(|v| corners.iter().any(|c| c.is_same(&Shape::from_vertex(&v))))
    };
    let in_contour = |shape: &Shape| contours.iter().flatten().any(|e| e.is_same(shape));
    let (edge, on_chain) = edges()
        .map(Shape::from_edge)
        .find(|e| at_corner(e))
        .map(|e| (e, false))
        .or_else(|| {
            contours
                .iter()
                .flatten()
                .find(|e| at_corner(e))
                .map(|e| (e.clone(), true))
        })?;
    let meeting: Vec<Edge> = body
        .edges()
        .filter(|e| {
            let sub = Shape::from_edge(e);
            at_corner(&sub) && !in_contour(&sub) && !body.is_smooth_edge(e)
        })
        .collect();
    if meeting.is_empty() {
        return None;
    }
    // The edges meeting there take the size of the picked edge whose chain ends there.
    let place = contours
        .iter()
        .position(|chain| chain.iter().any(|e| e.is_same(&edge)))?;
    let owner = parts.iter().position(|(_, edges)| {
        edges.iter().any(|edge| {
            let edge = Shape::from_edge(edge);
            contours[place].iter().any(|e| e.is_same(&edge))
        })
    })?;
    let corner = |radius| FailedCorner {
        edge,
        on_chain,
        radius,
    };
    let feature = parts[owner].0;
    let mut radii = match feature {
        EdgeFeature::Fillet { radius, last } if feature.changes() => [radius, last],
        _ => {
            let builds = || builds_with(body, parts, owner, &meeting);
            return (time_left() && builds()).then(|| corner(None));
        }
    };
    // A radius changes along one chain only, so the edges meeting there need one of their own.
    if let EdgeBuilder::Fillet { builder, .. } = failed {
        let ends = builder.contour_ends();
        let ends_there = |end: &Shape| corners.iter().any(|c| c.is_same(end));
        if let Some(Some([first, end])) = ends.get(place) {
            if ends_there(end) && !ends_there(first) {
                radii.reverse();
            }
        }
    }
    radii
        .into_iter()
        .map(round_down)
        .find_map(|radius| {
            let mut all = parts.to_vec();
            all.push((EdgeFeature::fillet(radius), meeting.iter().collect()));
            (radius > 0.0 && time_left() && builds(body, &all)).then(|| Length::mm(radius))
        })
        .map(|radius| corner(Some(radius)))
}

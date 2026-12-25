//! The faces that make up one side of a sheet, and where each of them lies once the sheet is flat.

use super::{Refused, UnfoldError};
use crate::flat::sheet::{edge_curve, one_circle, sampled, Lies, Ring};
use crate::path2::{chained, Curve2, JOIN};
use modeling_module::operation::sketch::ResolvedFrame;
use nalgebra::{Point3, Vector2, Vector3};
use occara::geom::Point;
use occara::shape::{Edge, Face, PointState, Shape, SurfaceType};
use std::collections::{HashMap, HashSet, VecDeque};
use std::f64::consts::{FRAC_PI_4, PI, TAU};

type P3 = Point3<f64>;
type V3 = Vector3<f64>;
type V2 = Vector2<f64>;

/// Two directions closer than this in radians count as one, 0.1 degrees, as bent parts from other
/// programs are less exact than the 0.026 degrees the export of one flat face takes.
pub(super) const PARALLEL: f64 = 0.1_f64.to_radians();

/// How far axes, thicknesses and two ways to one face may differ in millimeters.
pub(super) const CLOSE: f64 = 0.01;

/// The surface of a face with its normal out of the material.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Surface {
    Flat {
        at: P3,
        normal: V3,
    },
    Round {
        at: P3,
        axis: V3,
        radius: f64,
        /// The material lies inside, as on the outer face of a bend.
        convex: bool,
    },
    Other(SurfaceType),
}

pub(super) struct Side {
    pub(super) face: Face,
    pub(super) surface: Surface,
    /// Into [`Solid::edges`], a seam left out.
    pub(super) edges: Vec<usize>,
}

pub(super) struct Rim {
    pub(super) edge: Edge,
    /// The faces at it, into [`Solid::faces`].
    pub(super) faces: Vec<usize>,
    pub(super) points: Vec<P3>,
    straight: bool,
}

/// A solid with the faces at each edge.
pub(super) struct Solid {
    pub(super) shape: Shape,
    pub(super) faces: Vec<Side>,
    pub(super) edges: Vec<Rim>,
    pub(super) edge_of: HashMap<u64, usize>,
}

/// Where the points of a face lie in the flat sheet.
#[derive(Debug, Clone)]
pub(super) enum Map {
    /// A flat part, moved as it is.
    Flat(ResolvedFrame),
    Bend(Roll),
}

/// A bend rolled out from the straight edge it was reached over.
#[derive(Debug, Clone)]
pub(super) struct Roll {
    at: P3,
    axis: V3,
    /// From the axis to that edge, and across it into the bend.
    out: V3,
    ahead: V3,
    /// A point of the edge, in space and flat.
    from: P3,
    flat: V2,
    along: V2,
    pub(super) across: V2,
    /// Millimeters of flat sheet for each radian.
    pub(super) scale: f64,
}

/// A face of one side of the sheet with its place in the flat sheet.
pub(super) struct Piece {
    pub(super) face: usize,
    pub(super) map: Map,
}

/// One side of the sheet.
pub(super) struct Walked {
    pub(super) pieces: Vec<Piece>,
    /// The piece of each face.
    pub(super) piece_of: HashMap<usize, usize>,
    /// The edges its pieces hang together at.
    pub(super) joined: HashSet<usize>,
    /// Edges the solid rises above the side at, with why it can't go on there.
    pub(super) rises: HashMap<usize, UnfoldError>,
}

fn point(p: &Point) -> P3 {
    let (x, y, z) = p.get_coordinates();
    P3::new(x, y, z)
}

fn kernel(p: P3) -> Point {
    Point::new(p.x, p.y, p.z)
}

/// The angle between `a` and `b`.
fn turned(a: &V3, b: &V3) -> f64 {
    a.cross(b).norm().atan2(a.dot(b))
}

fn parallel(a: &V3, b: &V3) -> bool {
    let angle = turned(a, b);
    angle.min(PI - angle) < PARALLEL
}

/// The part of `v` square to the unit vector `axis`.
fn square_to(axis: &V3, v: &V3) -> V3 {
    v - axis * v.dot(axis)
}

impl Surface {
    fn read(face: &Face, on: P3) -> Option<Self> {
        let normal = face.normal_at(&kernel(on)).map(|n| {
            let (x, y, z) = n.get_components();
            V3::new(x, y, z)
        });
        Some(match face.surface_type()? {
            SurfaceType::Plane { .. } => Self::Flat {
                at: on,
                normal: normal?,
            },
            SurfaceType::Cylinder { axis, radius } => {
                let at = point(&face.revolution_axis()?.location());
                let axis = V3::from(axis).normalize();
                Self::Round {
                    at,
                    axis,
                    radius,
                    convex: square_to(&axis, &(on - at)).dot(&normal?) > 0.0,
                }
            }
            other => Self::Other(other),
        })
    }

    /// Whether both are bent around one axis.
    pub(super) fn coaxial(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Round { at, axis, .. }, Self::Round { at: p, axis: a, .. }) => {
                parallel(axis, a) && square_to(axis, &(p - at)).norm() < CLOSE
            }
            _ => false,
        }
    }
}

impl Map {
    /// Where `p` lies in the flat sheet.
    pub(super) fn at(&self, p: P3) -> [f64; 2] {
        match self {
            Self::Flat(frame) => {
                let p = frame.project(p);
                [p.x, p.y]
            }
            Self::Bend(roll) => (roll.flat
                + roll.along * (p - roll.from).dot(&roll.axis)
                + roll.across * (roll.angle(p) * roll.scale))
                .into(),
        }
    }

    /// The direction in the flat sheet of `v`, which lies in the face at `p`.
    fn direction(&self, p: P3, v: &V3) -> V2 {
        let flat = match self {
            Self::Flat(frame) => V2::new(v.dot(&frame.x_axis), v.dot(&frame.y_axis)),
            Self::Bend(roll) => {
                let (sin, cos) = roll.angle(p).sin_cos();
                let onward = roll.ahead * cos - roll.out * sin;
                roll.along * v.dot(&roll.axis) + roll.across * v.dot(&onward)
            }
        };
        flat.normalize()
    }

    /// `rim` in the flat sheet, which is `edge` as the face has it.
    pub(super) fn curve(&self, edge: &Edge, rim: &Rim) -> Option<Curve2> {
        let roll = match self {
            Self::Flat(frame) => return edge_curve(edge, frame),
            Self::Bend(roll) => roll,
        };
        let sample = |count| -> Option<Vec<[f64; 2]>> {
            let points = rim.edge.sample(count)?;
            Some(points.iter().map(|p| self.at(point(p))).collect())
        };
        let ends = sample(2)?;
        // Along the bend or straight around it, a line in the flat sheet as well.
        let around = || {
            let axis = rim.edge.circle_axis()?.direction();
            let (x, y, z) = axis.get_components();
            parallel(&V3::new(x, y, z), &roll.axis).then_some(())
        };
        if rim.straight || around().is_some() {
            return Some(Curve2::Line([ends[0], ends[1]]));
        }
        sampled(sample, ends[0], ends[1])
    }
}

impl Roll {
    /// How far around the bend `p` lies from the edge it starts at.
    fn angle(&self, p: P3) -> f64 {
        let r = p - self.at;
        let angle = r.dot(&self.ahead).atan2(r.dot(&self.out));
        // A bend goes on forward for more than half a turn, as in a hem.
        if angle < -FRAC_PI_4 {
            angle + TAU
        } else {
            angle
        }
    }
}

impl Walked {
    /// The first piece of the group of each one, `one` telling which pieces that hang together
    /// belong to one group.
    pub(super) fn groups(&self, solid: &Solid, one: impl Fn(usize, usize) -> bool) -> Vec<usize> {
        let mut first: Vec<usize> = (0..self.pieces.len()).collect();
        for edge in &self.joined {
            let faces = solid.edges[*edge].faces.iter();
            let pieces: Vec<usize> = faces
                .filter_map(|face| self.piece_of.get(face).copied())
                .collect();
            let [a, b] = pieces[..] else {
                continue;
            };
            if one(a, b) && first[a] != first[b] {
                let (low, high) = (first[a].min(first[b]), first[a].max(first[b]));
                for group in &mut first {
                    if *group == high {
                        *group = low;
                    }
                }
            }
        }
        first
    }

    /// The groups of the bent pieces around one axis.
    pub(super) fn bent(&self, solid: &Solid) -> Vec<usize> {
        let bent = |at: usize| matches!(self.pieces[at].map, Map::Bend(_));
        let surface = |at: usize| &solid.faces[self.pieces[at].face].surface;
        self.groups(solid, |a, b| {
            bent(a) && bent(b) && surface(a).coaxial(surface(b))
        })
    }
}

impl Solid {
    pub(super) fn read(shape: Shape) -> Result<Self, UnfoldError> {
        let mut solid = Self {
            faces: Vec::new(),
            edges: Vec::new(),
            edge_of: HashMap::new(),
            shape,
        };
        for face in solid.shape.faces() {
            let unread = || UnfoldError::at(Refused::Unread, [Shape::from_face(&face)]);
            let at = solid.faces.len();
            let mut edges = Vec::new();
            for edge in face.edges() {
                let hash = Shape::from_edge(&edge).identity_hash();
                if let Some(&known) = solid.edge_of.get(&hash) {
                    if !solid.edges[known].faces.contains(&at) {
                        solid.edges[known].faces.push(at);
                        edges.push(known);
                    }
                    continue;
                }
                if face.is_seam(&edge) {
                    continue;
                }
                // Nothing to sample at the pole of a ball.
                let Some(points) = edge.sample(if edge.is_line() { 3 } else { 33 }) else {
                    continue;
                };
                let points: Vec<P3> = points.iter().map(point).collect();
                solid.edge_of.insert(hash, solid.edges.len());
                edges.push(solid.edges.len());
                solid.edges.push(Rim {
                    straight: straight(&points),
                    edge,
                    faces: vec![at],
                    points,
                });
            }
            let on = edges.first().map(|edge| solid.edges[*edge].points[0]);
            let surface = match on {
                Some(on) => Surface::read(&face, on).ok_or_else(unread)?,
                // A whole ball or ring.
                None => Surface::Other(SurfaceType::Other),
            };
            solid.faces.push(Side {
                face,
                surface,
                edges,
            });
        }
        Ok(solid)
    }

    pub(super) fn face(&self, face: usize) -> Shape {
        Shape::from_face(&self.faces[face].face)
    }

    pub(super) fn edge(&self, edge: usize) -> Shape {
        Shape::from_edge(&self.edges[edge].edge)
    }

    /// The face at the other side of `edge` than `face`.
    fn beyond(&self, face: usize, edge: usize) -> Option<usize> {
        let mut faces = self.edges[edge].faces.iter().copied();
        faces.find(|other| *other != face)
    }

    pub(super) fn normal(&self, face: usize, p: P3) -> Option<V3> {
        match &self.faces[face].surface {
            Surface::Flat { normal, .. } => Some(*normal),
            Surface::Round {
                at, axis, convex, ..
            } => {
                let out = square_to(axis, &(p - at)).normalize();
                Some(if *convex { out } else { -out })
            }
            Surface::Other(_) => {
                let (x, y, z) = (self.faces[face].face)
                    .normal_at(&kernel(p))?
                    .get_components();
                Some(V3::new(x, y, z))
            }
        }
    }

    /// A point on `edge` and the direction from there into `face`, along it.
    pub(super) fn inward(&self, face: usize, edge: usize) -> Option<(P3, V3)> {
        let rim = &self.edges[edge];
        let side = &self.faces[face].face;
        let (first, last) = (rim.points[0], rim.points[rim.points.len() - 1]);
        let (at, run) = if (first - last).norm() < CLOSE {
            let vertex = Shape::from_edge(&rim.edge).vertices().next()?;
            (first, V3::from(side.edge_tangent(&rim.edge, &vertex)?))
        } else {
            let middle = rim.points.len() / 2;
            let run = rim.points[middle + 1] - rim.points[middle - 1];
            let from = P3::from(side.edge_ends(&rim.edge)?.0);
            let turned = (first - from).norm() > (last - from).norm();
            (rim.points[middle], if turned { -run } else { run })
        };
        let inside = self.normal(face, at)?.cross(&run);
        (inside.norm() > 1e-12).then(|| (at, inside.normalize()))
    }

    /// The largest flat face, the first one of several alike.
    pub(super) fn largest_flat(&self) -> Option<usize> {
        let flat = |side: &Side| matches!(side.surface, Surface::Flat { .. });
        let mut areas = (self.faces.iter().enumerate())
            .filter(|(_, side)| flat(side))
            .map(|(at, side)| (at, side.face.area().unwrap_or(0.0)));
        let first = areas.next()?;
        let largest = areas.fold(first, |most, side| {
            if side.1 > most.1 * (1.0 + 1e-6) {
                side
            } else {
                most
            }
        });
        Some(largest.0)
    }

    /// The outline of a flat face seen in `frame`.
    fn outline(&self, face: usize, frame: &ResolvedFrame) -> Option<Ring> {
        let face = &self.faces[face].face;
        let edges = Shape::from_wire(&face.outer_wire()?).edges();
        let curves = edges
            .filter(|edge| !face.is_seam(edge))
            .map(|edge| Some((edge_curve(&edge, frame)?, ())))
            .collect::<Option<Vec<_>>>()?;
        let (path, _) = chained(curves, JOIN).into_iter().next()?;
        Some(Ring::new(one_circle(path), Vec::new()))
    }

    /// The flat faces that lie under the flat `face` and look away from it, those `fitting` that
    /// far behind it, each with that depth and the area both share at most.
    fn behind(&self, face: usize, fitting: impl Fn(f64) -> bool) -> Vec<(usize, f64, f64)> {
        let Surface::Flat { at, normal } = self.faces[face].surface else {
            return Vec::new();
        };
        let frame = plane_frame(at, normal);
        let mut own = None;
        let sides = self.faces.iter().enumerate();
        sides
            .filter_map(|(other, side)| {
                let Surface::Flat { at: p, normal: n } = side.surface else {
                    return None;
                };
                let depth = (at - p).dot(&normal);
                if turned(&normal, &-n) >= PARALLEL || depth <= CLOSE || !fitting(depth) {
                    return None;
                }
                let own = (own.get_or_insert_with(|| self.outline(face, &frame))).as_ref()?;
                let ring = self.outline(other, &frame)?;
                (ring.against(own) != Lies::Beside)
                    .then(|| (other, depth, ring.area().min(own.area())))
            })
            .collect()
    }

    /// The other side of the sheet under the flat `base` and how thick it is.
    pub(super) fn back(&self, base: usize) -> Option<(usize, f64)> {
        let mut found = self.behind(base, |_| true);
        let most = found.iter().map(|(_, _, area)| *area).fold(0.0, f64::max);
        // The nearest that is no mere pocket.
        found.retain(|(_, _, area)| *area >= most / 2.0);
        found
            .into_iter()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(face, depth, _)| (face, depth))
    }

    /// The face at `thickness` behind `face`, which makes both the two sides of a sheet.
    fn partner(&self, face: usize, thickness: f64) -> Option<usize> {
        match self.faces[face].surface {
            Surface::Flat { .. } => {
                let fits = |depth: f64| (depth - thickness).abs() < CLOSE;
                self.behind(face, fits).first().map(|(other, ..)| *other)
            }
            Surface::Round { radius, convex, .. } => {
                let inner = if convex { radius - thickness } else { radius };
                self.round(face, !convex, |r| {
                    let other = if convex { r } else { r - thickness };
                    inner > 0.0 && (other - inner).abs() < CLOSE
                })
            }
            Surface::Other(own) => self.faces.iter().enumerate().find_map(|(at, side)| {
                let Surface::Other(other) = side.surface else {
                    return None;
                };
                let apart = |a: f64, b: f64| ((a - b).abs() - thickness).abs() < CLOSE;
                let same = |a: [f64; 3], b: [f64; 3]| parallel(&V3::from(a), &V3::from(b));
                let alike = match (own, other) {
                    (SurfaceType::Sphere { radius: a }, SurfaceType::Sphere { radius: b }) => {
                        apart(a, b)
                    }
                    (
                        SurfaceType::Torus { axis, major, minor },
                        SurfaceType::Torus {
                            axis: a,
                            major: m,
                            minor: r,
                        },
                    ) => same(axis, a) && (major - m).abs() < CLOSE && apart(minor, r),
                    (
                        SurfaceType::Cone { axis, half_angle },
                        SurfaceType::Cone {
                            axis: a,
                            half_angle: h,
                        },
                    ) => {
                        at != face && same(axis, a) && (half_angle.abs() - h.abs()).abs() < PARALLEL
                    }
                    _ => false,
                };
                alike.then_some(at)
            }),
        }
    }

    /// A round face around the axis of `face` that is `convex` and of a fitting radius.
    fn round(&self, face: usize, convex: bool, fits: impl Fn(f64) -> bool) -> Option<usize> {
        let own = &self.faces[face].surface;
        self.faces.iter().position(|side| match &side.surface {
            Surface::Round {
                radius, convex: c, ..
            } => *c == convex && fits(*radius) && own.coaxial(&side.surface),
            _ => false,
        })
    }

    /// How thick the sheet is in the bend one side of which is the round `face`, `None` when no
    /// other side turns with it.
    fn bend_thickness(&self, face: usize) -> Option<f64> {
        let own = self.faces[face].surface;
        let Surface::Round {
            axis,
            radius,
            convex,
            ..
        } = own
        else {
            return None;
        };
        let reach = |face: usize| {
            let edges = self.faces[face].edges.iter();
            let along = edges.flat_map(|edge| &self.edges[*edge].points);
            along.fold([f64::MAX, f64::MIN], |[low, high], p| {
                let at = p.coords.dot(&axis);
                [low.min(at), high.max(at)]
            })
        };
        let [low, high] = reach(face);
        let depths = self.faces.iter().enumerate().filter_map(|(at, side)| {
            let Surface::Round {
                radius: r,
                convex: c,
                ..
            } = side.surface
            else {
                return None;
            };
            let depth = if convex { radius - r } else { r - radius };
            let turns = c != convex && depth > CLOSE && own.coaxial(&side.surface);
            let [from, to] = if turns { reach(at) } else { return None };
            (to.min(high) - from.max(low) > CLOSE).then_some(depth)
        });
        depths.min_by(f64::total_cmp)
    }

    /// How thick the sheet is in the bend with the round `face`, when that is not `thickness`.
    pub(super) fn other_bend(&self, face: usize, thickness: f64) -> Option<f64> {
        let here = self.bend_thickness(face)?;
        ((here - thickness).abs() > CLOSE).then_some(here)
    }

    /// The face that the `wall` standing on the sheet at `at` leads up to and how thick the part is
    /// there, when that is a thicker sheet and no rib or boss.
    fn thicker(&self, wall: usize, (at, normal): (P3, V3), thickness: f64) -> Option<(usize, f64)> {
        self.faces[wall].edges.iter().find_map(|edge| {
            let top = self.beyond(wall, *edge)?;
            let depth = match self.faces[top].surface {
                Surface::Flat { at: p, normal: n }
                    if turned(&normal, &n) < PARALLEL && (p - at).dot(&normal) > CLOSE =>
                {
                    let depths = self.behind(top, |_| true).into_iter();
                    let depth = depths.map(|(_, depth, _)| depth).min_by(f64::total_cmp)?;
                    self.is_sheet(top, depth).then_some(depth)
                }
                Surface::Round { .. } => self.bend_thickness(top),
                _ => None,
            };
            let depth = depth.filter(|depth| *depth > thickness + CLOSE)?;
            Some((top, depth))
        })
    }

    /// Whether the material `depth` deep under the flat `face` is a sheet: a bend of that thickness
    /// goes on from it, or it is at least twice as wide.
    fn is_sheet(&self, face: usize, depth: f64) -> bool {
        let bends = self.faces[face].edges.iter().any(|edge| {
            let next = self.beyond(face, *edge);
            let bend = next.and_then(|next| self.bend_thickness(next));
            bend.is_some_and(|bend| (bend - depth).abs() < CLOSE)
        });
        let wide = || {
            let Surface::Flat { at, normal } = self.faces[face].surface else {
                return false;
            };
            let ring = self.outline(face, &plane_frame(at, normal));
            ring.is_some_and(|ring| ring.width() + CLOSE > 2.0 * depth)
        };
        bends || wide()
    }

    /// Whether `wall` meets the plane of the flat `face`, as both sides of a rib standing on it do.
    fn stands_on(&self, wall: usize, face: usize) -> bool {
        let Surface::Flat { at, normal } = self.faces[face].surface else {
            return false;
        };
        self.faces[wall].edges.iter().any(|edge| {
            let next = self.beyond(wall, *edge);
            next.is_some_and(|next| match self.faces[next].surface {
                Surface::Flat { at: p, normal: n } => {
                    turned(&normal, &n) < PARALLEL && (at - p).dot(&normal).abs() < CLOSE
                }
                _ => false,
            })
        })
    }

    /// The side of the sheet that `base` belongs to, laid flat with `base` in `frame`.
    pub(super) fn walk(
        &self,
        base: usize,
        frame: ResolvedFrame,
        thickness: f64,
        k_factor: f64,
    ) -> Result<Walked, UnfoldError> {
        let mut walked = Walked {
            pieces: vec![Piece {
                face: base,
                map: Map::Flat(frame),
            }],
            piece_of: HashMap::from([(base, 0)]),
            joined: HashSet::new(),
            rises: HashMap::new(),
        };
        let mut next = VecDeque::from([0]);
        while let Some(at) = next.pop_front() {
            let face = walked.pieces[at].face;
            for &edge in &self.faces[face].edges {
                let Some(other) = self.beyond(face, edge) else {
                    continue;
                };
                match self.over(face, edge, other, thickness)? {
                    Over::Down => {}
                    Over::Rises(why) => {
                        walked.rises.insert(edge, why);
                    }
                    Over::On => {
                        walked.joined.insert(edge);
                        let map = &walked.pieces[at].map;
                        if let Some(known) = walked.piece_of.get(&other) {
                            let known = &walked.pieces[*known].map;
                            let mut points = self.edges[edge].points.iter();
                            if points.any(|p| {
                                let ([a, b], [c, d]) = (known.at(*p), map.at(*p));
                                (a - c).hypot(b - d) > CLOSE
                            }) {
                                return Err(UnfoldError::at(
                                    Refused::Closed,
                                    [self.edge(edge), self.face(face), self.face(other)],
                                ));
                            }
                            continue;
                        }
                        let map = self
                            .onto(map, face, edge, other, thickness, k_factor)
                            .ok_or_else(|| UnfoldError::at(Refused::Unread, [self.edge(edge)]))?;
                        next.push_back(walked.pieces.len());
                        walked.piece_of.insert(other, walked.pieces.len());
                        walked.pieces.push(Piece { face: other, map });
                    }
                }
            }
        }
        self.rolls_out(&walked)?;
        Ok(walked)
    }

    /// Refuses bends that go around nearly the whole way, and those a flat part ends midway.
    fn rolls_out(&self, walked: &Walked) -> Result<(), UnfoldError> {
        let group = walked.bent(self);
        for (first, piece) in walked.pieces.iter().enumerate() {
            let roll = match &piece.map {
                Map::Bend(roll) if group[first] == first => roll,
                _ => continue,
            };
            let own = group.iter().zip(&walked.pieces);
            let own = own.filter(|(group, _)| **group == first);
            let faces: Vec<usize> = own.map(|(_, piece)| piece.face).collect();
            let refuse = |why| UnfoldError::at(why, faces.iter().map(|face| self.face(*face)));

            let mut edges: Vec<usize> = (faces.iter())
                .flat_map(|face| self.faces[*face].edges.iter().copied())
                .collect();
            let points = edges.iter().flat_map(|edge| &self.edges[*edge].points);
            let mut angles: Vec<f64> = points.map(|p| roll.angle(*p)).collect();
            angles.sort_by(f64::total_cmp);
            angles.extend(angles.first().map(|first| first + TAU));
            let gaps = angles.windows(2).map(|pair| (pair[1] - pair[0], pair[0]));
            let (gap, from) = gaps.fold((0.0, 0.0), |a, b| if b.0 > a.0 { b } else { a });
            if gap < FRAC_PI_4 {
                return Err(refuse(Refused::Rolled));
            }
            // How far around from the middle of the open part.
            let turned = |p: P3| (roll.angle(p) - gap.mul_add(0.5, from)).rem_euclid(TAU);
            // The edges to the rest of the sheet.
            edges.retain(|edge| {
                let outside = |face| {
                    walked
                        .piece_of
                        .get(face)
                        .is_some_and(|at| group[*at] != first)
                };
                walked.joined.contains(edge) && self.edges[*edge].faces.iter().any(outside)
            });
            if edges.iter().any(|edge| {
                let turned = turned(self.edges[*edge].points[0]);
                (turned.min(TAU - turned) - gap / 2.0) * roll.scale > CLOSE
            }) {
                return Err(refuse(Refused::TwoAngles));
            }
        }
        Ok(())
    }

    /// What the solid does over `edge` from `face`, which the sheet covers, to `other`.
    fn over(
        &self,
        face: usize,
        edge: usize,
        other: usize,
        thickness: f64,
    ) -> Result<Over, UnfoldError> {
        if self.drops(face, other) {
            return Ok(Over::Down);
        }
        let unread = || UnfoldError::at(Refused::Unread, [self.edge(edge)]);
        let (at, inside) = self.inward(face, edge).ok_or_else(unread)?;
        let normal = self.normal(face, at).ok_or_else(unread)?;
        let beyond = self.normal(other, at).ok_or_else(unread)?;
        if turned(&normal, &beyond) >= PARALLEL {
            if beyond.dot(&inside) <= PARALLEL {
                return Ok(Over::Down);
            }
            let why = self.why_sharp(face, edge, other, thickness);
            if let Some((top, here)) =
                (self.thicker(other, (at, normal), thickness)).filter(|_| why == Refused::Raised)
            {
                let why = Refused::Thickness {
                    thickness,
                    here: Some(here),
                };
                return Ok(Over::Rises(UnfoldError::at(why, [self.face(top)])));
            }
            let shown = match why {
                Refused::Sharp { .. } => self.edge(edge),
                _ => self.face(other),
            };
            return Ok(Over::Rises(UnfoldError::at(why, [shown])));
        }

        let straight = self.edges[edge].straight;
        let refuse = |why| UnfoldError::at(why, [self.face(other)]);
        let partner = self.partner(other, thickness);
        match self.faces[other].surface {
            Surface::Flat { .. } if partner.is_some() => Ok(Over::On),
            Surface::Round { .. } if partner.is_some() && (straight || self.one(face, other)) => {
                Ok(Over::On)
            }
            Surface::Flat { .. } => {
                let here = self.behind(other, |_| true).into_iter();
                let here = here.map(|(_, depth, _)| depth).min_by(f64::total_cmp);
                Err(refuse(Refused::Thickness { thickness, here }))
            }
            Surface::Round { .. } if self.one(face, other) => Err(refuse(Refused::Thickness {
                thickness,
                here: None,
            })),
            Surface::Round { convex: true, .. } => Ok(Over::Down),
            Surface::Round { radius, .. } => {
                // The foot of a rib is rounded alike, but no sheet follows it.
                let why = if self.bends_on(face, other, thickness) {
                    Refused::Uneven {
                        inside: radius,
                        outside: radius + thickness,
                    }
                } else if let Some(here) = self.other_bend(other, thickness) {
                    Refused::Thickness {
                        thickness,
                        here: Some(here),
                    }
                } else {
                    Refused::Raised
                };
                Ok(Over::Rises(refuse(why)))
            }
            // Both faces of a bend that is no plain one.
            Surface::Other(kind) if partner.is_some() => {
                let flat = matches!(self.faces[face].surface, Surface::Flat { .. });
                Err(refuse(match kind {
                    SurfaceType::Cone { .. } => Refused::Cone,
                    SurfaceType::Torus { .. } if flat && !straight => Refused::Curved,
                    _ => Refused::Stretched,
                }))
            }
            Surface::Other(_) => {
                let mut points =
                    (self.faces[other].edges.iter()).flat_map(|edge| &self.edges[*edge].points);
                Ok(if points.any(|p| self.above(face, *p) > CLOSE) {
                    Over::Rises(refuse(Refused::Raised))
                } else {
                    Over::Down
                })
            }
        }
    }

    /// How far `p` lies out of the material over the flat or round `face`.
    fn above(&self, face: usize, p: P3) -> f64 {
        match self.faces[face].surface {
            Surface::Flat { at, normal } => (p - at).dot(&normal),
            Surface::Round {
                at,
                axis,
                radius,
                convex,
            } => {
                let out = square_to(&axis, &(p - at)).norm() - radius;
                if convex {
                    out
                } else {
                    -out
                }
            }
            Surface::Other(_) => 0.0,
        }
    }

    /// Whether `other`, which meets the flat `face`, lies below it as a whole, like the walls of
    /// plain holes. It tells most edges apart without asking the kernel for their direction.
    fn drops(&self, face: usize, other: usize) -> bool {
        let Surface::Flat { at, normal } = self.faces[face].surface else {
            return false;
        };
        // Any other face may bulge out between its edges.
        let bounded = match self.faces[other].surface {
            Surface::Flat { normal: n, .. } => turned(&normal, &n) >= PARALLEL,
            Surface::Round { axis, .. } => parallel(&axis, &normal),
            Surface::Other(_) => false,
        };
        let mut points =
            (self.faces[other].edges.iter()).flat_map(|edge| &self.edges[*edge].points);
        bounded && points.all(|p| (p - at).dot(&normal) < 1e-6)
    }

    /// Whether two faces that meet smoothly lie on one surface.
    fn one(&self, a: usize, b: usize) -> bool {
        let (a, b) = (&self.faces[a].surface, &self.faces[b].surface);
        matches!((a, b), (Surface::Flat { .. }, Surface::Flat { .. })) || a.coaxial(b)
    }

    /// Whether the round face `bend` leads from `face` to another flat part of the sheet.
    fn bends_on(&self, face: usize, bend: usize, thickness: f64) -> bool {
        self.faces[bend].edges.iter().any(|edge| {
            self.beyond(bend, *edge).is_some_and(|next| {
                next != face
                    && matches!(self.faces[next].surface, Surface::Flat { .. })
                    && (self.partner(next, thickness))
                        .is_some_and(|partner| !self.stands_on(partner, face))
            })
        })
    }

    /// Why the sheet can't go on over the sharp `edge` to `other`, which rises above `face`.
    fn why_sharp(&self, face: usize, edge: usize, other: usize, thickness: f64) -> Refused {
        let partner = self.partner(other, thickness);
        match self.faces[other].surface {
            Surface::Round { .. } if partner.is_some() => Refused::Stretched,
            Surface::Flat { .. } if self.edges[edge].straight => match partner {
                // Both sides of a rib stand on the sheet.
                Some(partner) if !self.stands_on(partner, face) => {
                    let outside = self.rounded_outside(face, edge, other, thickness);
                    Refused::Sharp {
                        inside: outside.map_or(thickness, |outside| outside - thickness),
                        outside: outside.is_none().then_some(2.0 * thickness),
                    }
                }
                _ => Refused::Raised,
            },
            _ => Refused::Raised,
        }
    }

    /// The radius of the round face behind the sharp `edge` between two flat faces.
    fn rounded_outside(
        &self,
        face: usize,
        edge: usize,
        other: usize,
        thickness: f64,
    ) -> Option<f64> {
        let points = &self.edges[edge].points;
        let run = points[points.len() - 1] - points[0];
        let planes = [face, other].map(|face| self.faces[face].surface);
        self.faces.iter().find_map(|side| {
            let Surface::Round {
                at,
                axis,
                radius,
                convex: true,
            } = side.surface
            else {
                return None;
            };
            let touches = |plane: &Surface| match plane {
                Surface::Flat { at: p, normal } => {
                    ((at - p).dot(normal) - (radius - thickness)).abs() < CLOSE
                }
                _ => false,
            };
            (radius > thickness + CLOSE && parallel(&axis, &run) && planes.iter().all(touches))
                .then_some(radius)
        })
    }

    /// The map of `other`, reached over `edge` from `face` lying flat by `map`.
    fn onto(
        &self,
        map: &Map,
        face: usize,
        edge: usize,
        other: usize,
        thickness: f64,
        k_factor: f64,
    ) -> Option<Map> {
        if self.one(face, other) {
            return Some(match (map, self.faces[other].surface) {
                (Map::Flat(frame), Surface::Flat { normal, .. }) => Map::Flat(ResolvedFrame {
                    normal,
                    ..frame.clone()
                }),
                _ => map.clone(),
            });
        }
        let (from, inside) = self.inward(face, edge)?;
        let flat = V2::from(map.at(from));
        let out = -inside;
        let across = map.direction(from, &out);
        Some(match self.faces[other].surface {
            Surface::Flat { normal, .. } => {
                let ahead = square_to(&normal, &out).normalize();
                let side = normal.cross(&ahead);
                let along = map.direction(from, &side);
                let x_axis = side * along.x + ahead * across.x;
                let y_axis = side * along.y + ahead * across.y;
                Map::Flat(ResolvedFrame {
                    origin: from - x_axis * flat.x - y_axis * flat.y,
                    x_axis,
                    y_axis,
                    normal,
                })
            }
            Surface::Round {
                at,
                axis,
                radius,
                convex,
            } => {
                let up = square_to(&axis, &(from - at)).normalize();
                let ahead = square_to(&up, &square_to(&axis, &out)).normalize();
                let inside = if convex { radius - thickness } else { radius };
                Map::Bend(Roll {
                    at,
                    axis,
                    out: up,
                    ahead,
                    from,
                    flat,
                    along: map.direction(from, &axis),
                    across,
                    scale: k_factor.mul_add(thickness, inside),
                })
            }
            Surface::Other(_) => return None,
        })
    }

    /// The faces that hang together with `edges` without crossing a face of the two `sides`,
    /// and the edges those end at.
    pub(super) fn walls(&self, edges: &[usize], sides: [&Walked; 2]) -> (Vec<usize>, Vec<usize>) {
        let sheet = |face: &usize| sides.iter().any(|side| side.piece_of.contains_key(face));
        let (mut walls, mut ends) = (Vec::new(), Vec::new());
        let mut next: Vec<usize> = edges.to_vec();
        let mut seen: HashSet<usize> = next.iter().copied().collect();
        let mut stood = HashSet::new();
        while let Some(edge) = next.pop() {
            for &face in &self.edges[edge].faces {
                if sheet(&face) {
                    ends.push(edge);
                } else if stood.insert(face) {
                    walls.push(face);
                    let more = self.faces[face].edges.iter().copied();
                    next.extend(more.filter(|edge| seen.insert(*edge)));
                }
            }
        }
        (walls, ends)
    }

    /// A point `out` past the middle of the rim `edge` of `face`, halfway through the sheet.
    pub(super) fn past(&self, edge: usize, face: usize, thickness: f64, out: f64) -> Option<P3> {
        let (at, inside) = self.inward(face, edge)?;
        let normal = self.normal(face, at)?;
        Some(at - normal * (thickness / 2.0) - inside * out)
    }

    /// Which of `points` lie in the solid, `None` when the kernel can't tell.
    pub(super) fn holds(&self, points: &[P3]) -> Option<Vec<bool>> {
        let points: Vec<[f64; 3]> = points.iter().map(|p| (*p).into()).collect();
        let states = self.shape.classify_points(&points, 1e-7)?;
        let inside = states.iter().map(|state| *state == PointState::Inside);
        Some(inside.collect())
    }

    /// Both ends of the straight edges between the bend `face` and flat faces of `side`.
    pub(super) fn bend_ends(&self, face: usize, side: &Walked) -> Vec<(usize, P3)> {
        let edges = self.faces[face].edges.iter().copied();
        let starts = edges.filter(|edge| {
            self.edges[*edge].straight
                && self.beyond(face, *edge).is_some_and(|next| {
                    side.piece_of.contains_key(&next)
                        && matches!(self.faces[next].surface, Surface::Flat { .. })
                })
        });
        starts
            .flat_map(|edge| {
                let points = &self.edges[edge].points;
                [(edge, points[0]), (edge, points[points.len() - 1])]
            })
            .collect()
    }
}

/// Where the solid goes over an edge of the sheet.
enum Over {
    /// Into the next face of the sheet.
    On,
    /// Down the rim of the sheet or into an opening.
    Down,
    Rises(UnfoldError),
}

fn straight(points: &[P3]) -> bool {
    let run = points[points.len() - 1] - points[0];
    let length = run.norm();
    length > 1e-6 && (points.iter()).all(|p| (p - points[0]).cross(&run).norm() / length < 1e-3)
}

/// Any frame on the plane through `at`.
fn plane_frame(at: P3, normal: V3) -> ResolvedFrame {
    let seed = if normal.x.abs() < 0.9 {
        V3::x()
    } else {
        V3::y()
    };
    let x_axis = normal.cross(&seed).normalize();
    ResolvedFrame {
        origin: at,
        x_axis,
        y_axis: normal.cross(&x_axis),
        normal,
    }
}

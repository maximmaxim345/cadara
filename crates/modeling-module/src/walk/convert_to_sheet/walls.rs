//! The walls of a hollow body and the edges where they meet.

use super::super::{kernel_point, point3};
use super::layout::{Laid, Layout};
use super::SAME;
use crate::snap::FaceNormal;
use crate::step_error::{ConvertError, Length};
use crate::topo::name::TopoName;
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::shape::{Edge, Face, Shape};
use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};

/// Directions up to this much apart count as equal, as the length between their unit vectors.
const ALONG: f64 = 1e-6;
/// How many times its thickness the picked wall is wide at least, or it is a block.
const SLENDER: f64 = 3.0;
/// How far beside the outline of a wall it is probed, in mm.
const BESIDE: f64 = 0.1;
/// How far something reaches past a wall at least to count as more than rounding, in mm.
const PAST: f64 = 1e-2;
/// Lengths of edges up to this much apart count as equal, so rounding never picks one of them, in mm.
const TIE: f64 = 1e-3;

/// A flat wall with one face on each side.
pub struct Wall {
    /// The side walked from: that of the picked face, and of the faces it meets.
    pub front: Face,
    pub back: Face,
    /// Out of the front.
    pub out: Vector3<f64>,
    /// How many walls lie between it and the picked one.
    depth: usize,
}

/// The straight line where two walls meet.
///
/// The names of what is made there tell its ends apart, so its direction doesn't follow the wall it was found from.
pub struct WallEdge {
    /// The places of its walls, first the one whose face outside has the smaller name.
    pub walls: [usize; 2],
    /// A point where their insides meet.
    pub inside: Point3<f64>,
    /// As the face outside of its first wall has it on its left.
    pub axis: Vector3<f64>,
    /// How far the edge runs along the axis from that point.
    pub span: [f64; 2],
    /// Away from the edge along each wall.
    pub into: [Vector3<f64>; 2],
    /// Out of the outside of each wall.
    pub out: [Vector3<f64>; 2],
    /// The tangent of half the angle the walls turn.
    pub tan: f64,
    /// The faces of both walls outside.
    pub faces: [Face; 2],
    /// The edges of the body along it on both sides. The first one stands for it, that with the smallest name and
    /// of its pieces the first along the axis.
    pub sharp: Vec<Edge>,
    pub rims: Vec<Rim>,
    length: f64,
}

/// The outline of one face of a wall from one end of an edge on, up to its next corner.
pub struct Rim {
    /// Which wall of the edge it bounds.
    pub side: usize,
    /// Whether it starts where the edge starts or ends.
    pub end: usize,
    face: Face,
    /// Points along it from the edge on.
    way: Vec<Point3<f64>>,
}

impl WallEdge {
    /// How far from where the insides meet a bend with the inside radius `radius` starts.
    pub fn bent_back(&self, radius: f64) -> f64 {
        radius * self.tan
    }

    /// How far from there both walls end when it is ripped, with their insides `gap` apart.
    pub fn ripped_back(&self, gap: f64) -> f64 {
        // Half the gap over the cosine of half the angle.
        gap / 2.0 * self.tan.mul_add(self.tan, 1.0).sqrt()
    }

    fn along(&self, point: &Point3<f64>) -> f64 {
        (point - self.inside).dot(&self.axis)
    }

    fn deep(&self, side: usize, point: &Point3<f64>) -> f64 {
        (point - self.inside).dot(&self.into[side])
    }

    /// How far a wall gets longer past the end `end` of the edge up to `setback` from it.
    pub fn flare(&self, side: usize, end: usize, setback: f64) -> f64 {
        let own = self.rims.iter();
        let own = own.filter(|rim| (rim.side, rim.end) == (side, end));
        let past = own.filter_map(|rim| {
            let [from, to] = rim.way.as_slice() else {
                return None;
            };
            let past = self.along(to) - self.along(from);
            let past = if end == 0 { -past } else { past };
            let wide = self.deep(side, to) - self.deep(side, from);
            (past > SAME && wide > SAME).then(|| (setback * past / wide).min(past))
        });
        past.fold(0.0, f64::max)
    }

    /// Whether the wall at the start of `rim` is there `deep` into it, right beside where the rim is as deep. Where
    /// it isn't, only a strip of it lies along the edge, or a hole is there.
    pub fn holds(&self, rim: &Rim, deep: f64) -> bool {
        self.is_wall(rim, self.outline(rim, deep), deep)
    }

    /// Whether the place `along` the edge lies on the side of the wall of where `rim` is `deep`.
    pub fn is_before(&self, rim: &Rim, along: f64, deep: f64) -> bool {
        let outline = self.outline(rim, deep);
        if rim.end == 0 {
            along > outline
        } else {
            along < outline
        }
    }

    /// Where along the edge the wall starts `deep` into it by `rim`, moved into it a little.
    fn outline(&self, rim: &Rim, deep: f64) -> f64 {
        let start = self.along(&rim.way[0]);
        let mut last = [start, self.deep(rim.side, &rim.way[0])];
        for point in &rim.way[1..] {
            let next = [self.along(point), self.deep(rim.side, point)];
            if next[1] >= deep {
                let part = (deep - last[1]) / (next[1] - last[1]);
                last[0] = (next[0] - last[0]).mul_add(part.max(0.0), last[0]);
                break;
            }
            last = next;
        }
        if rim.end == 0 {
            last[0].max(start) + BESIDE
        } else {
            last[0].min(start) - BESIDE
        }
    }

    /// Whether the face of `rim` is there at the place `along` the edge and `deep` into the wall.
    pub fn is_wall(&self, rim: &Rim, along: f64, deep: f64) -> bool {
        let start = &rim.way[0];
        let at = start
            + self.axis * (along - self.along(start))
            + self.into[rim.side] * (deep - self.deep(rim.side, start));
        rim.face.contains_point(&kernel_point(&at))
    }
}

/// The walls of a hollow body, the picked one first.
pub struct Walls {
    pub thickness: f64,
    pub all: Vec<Wall>,
    pub edges: Vec<WallEdge>,
    inward: Vec<InwardCorner>,
}

/// A corner that reaches into a wall, where two others meet that both hang on it.
struct InwardCorner {
    wall: usize,
    /// The edges to both other walls.
    edges: [usize; 2],
    /// Whether each of them starts or ends at the corner.
    ends: [usize; 2],
    /// Where along each of them the insides of all three walls meet.
    along: [f64; 2],
}

/// The faces and edges of a body by number, with which of them meet.
struct Body {
    faces: Vec<Face>,
    /// The outward normal and a point of every flat face.
    flat: Vec<Option<(Vector3<f64>, Point3<f64>)>>,
    edges: Vec<Edge>,
    of_face: Vec<Vec<usize>>,
    of_edge: Vec<Vec<usize>>,
}

/// The straight edges along the line two flat faces meet in.
struct Joint {
    edges: Vec<usize>,
    /// The roundings between the faces, which touch both along these edges. More than one where a slot splits it.
    rounds: Vec<usize>,
}

/// The point on the plane of a flat `face` inside of it.
pub fn inner_point(face: &Face) -> Option<Point3<f64>> {
    let center = point3(&face.outer_centroid()?);
    if face.contains_point(&kernel_point(&center)) {
        return Some(center);
    }
    let normal = FaceNormal::Outward.of(face)?;
    face.edges().find_map(|edge| {
        let (from, to) = face.edge_ends(&edge).filter(|_| edge.is_line())?;
        let (from, to) = (Point3::from(from), Point3::from(to));
        let beside = nalgebra::center(&from, &to) + normal.cross(&(to - from).normalize()) * 1e-2;
        face.contains_point(&kernel_point(&beside))
            .then_some(beside)
    })
}

impl Body {
    fn of(shape: &Shape) -> Self {
        let faces: Vec<Face> = shape.faces().collect();
        // Only looked up, never walked, so its order decides nothing.
        let mut known: HashMap<u64, Vec<usize>> = HashMap::new();
        let (mut edges, mut of_edge) = (Vec::new(), Vec::<Vec<usize>>::new());
        let mut of_face = Vec::new();
        for (index, face) in faces.iter().enumerate() {
            let mut own = Vec::new();
            for edge in face.edges() {
                let shape = Shape::from_edge(&edge);
                let alike = known.entry(shape.identity_hash()).or_default();
                let same = |at: &&usize| Shape::from_edge(&edges[**at]).is_same(&shape);
                let at = alike.iter().find(same).copied().unwrap_or_else(|| {
                    alike.push(edges.len());
                    edges.push(edge);
                    of_edge.push(Vec::new());
                    edges.len() - 1
                });
                if !own.contains(&at) {
                    own.push(at);
                    of_edge[at].push(index);
                }
            }
            of_face.push(own);
        }
        let flat = faces
            .iter()
            .map(|face| {
                let (from, _) = face.edges().next()?.ends()?;
                Some((FaceNormal::Outward.of(face)?, Point3::from(from)))
            })
            .collect();
        Self {
            faces,
            flat,
            edges,
            of_face,
            of_edge,
        }
    }

    fn shared(&self, a: usize, b: usize) -> Vec<usize> {
        let own = self.of_face[a].iter().copied();
        own.filter(|edge| self.of_edge[*edge].contains(&b))
            .collect()
    }

    fn straight(&self, a: usize, b: usize) -> Vec<usize> {
        let mut shared = self.shared(a, b);
        shared.retain(|edge| self.edges[*edge].is_line());
        shared
    }

    /// The faces that share an edge with `a`, each once.
    fn beside(&self, a: usize) -> Vec<usize> {
        let mut found = Vec::new();
        for edge in &self.of_face[a] {
            for face in &self.of_edge[*edge] {
                if *face != a && !found.contains(face) {
                    found.push(*face);
                }
            }
        }
        found
    }

    /// Where two flat faces meet, at a sharp edge or at the curved faces between them.
    fn joint(&self, a: usize, b: usize) -> Option<Joint> {
        let edges = self.straight(a, b);
        if !edges.is_empty() {
            let rounds = Vec::new();
            return Some(Joint { edges, rounds });
        }
        let mut joint = Joint {
            edges,
            rounds: Vec::new(),
        };
        for round in self.beside(a) {
            let (own, other) = (self.straight(a, round), self.straight(b, round));
            if self.flat[round].is_none() && !own.is_empty() && !other.is_empty() {
                joint.edges.extend([own, other].concat());
                joint.rounds.push(round);
            }
        }
        (!joint.rounds.is_empty()).then_some(joint)
    }

    /// How deep the flat face `b` lies behind the flat face `a` facing away from it, `None` when it doesn't.
    fn behind(&self, a: usize, b: usize) -> Option<f64> {
        let ((out, at), (back, behind)) = (self.flat[a]?, self.flat[b]?);
        let deep = (at - behind).dot(&out);
        ((out + back).norm() < ALONG && deep > SAME).then_some(deep)
    }

    /// Whether some of the flat face `b` lies right over or under some of `a`.
    fn over(&self, a: usize, b: usize) -> bool {
        let on = |a: usize, b: usize| {
            let (Some((n, p)), Some(at)) = (self.flat[a], inner_point(&self.faces[b])) else {
                return false;
            };
            let at = at - n * (at - p).dot(&n);
            self.faces[a].contains_point(&kernel_point(&at))
        };
        on(a, b) || on(b, a)
    }

    /// The face on the other side of the wall that `front` bounds, with the thickness there: the nearest one
    /// behind it that is not just the bottom of a pocket.
    fn back(&self, front: usize) -> Option<(usize, f64)> {
        let mut behind: Vec<(usize, f64)> = (0..self.faces.len())
            .filter_map(|b| Some((b, self.behind(front, b)?)))
            .collect();
        behind.sort_by(|a, b| a.1.total_cmp(&b.1));
        behind.retain(|(b, _)| self.over(front, *b));
        let area = |face: usize| self.faces[face].area().unwrap_or(0.0);
        let least = area(front) / 2.0;
        let level = |deep: f64| {
            let at = behind.iter().filter(move |(_, d)| (d - deep).abs() < SAME);
            at.map(|(b, _)| area(*b)).sum::<f64>()
        };
        let found = behind.iter().find(|(_, deep)| level(*deep) >= least);
        let &(_, deep) = found.or_else(|| behind.first())?;
        behind
            .iter()
            .filter(|(_, d)| (d - deep).abs() < SAME)
            .max_by(|a, b| area(a.0).total_cmp(&area(b.0)))
            .copied()
    }

    /// Refuses a wall whose one side is split into several faces, as by a divider or a groove.
    fn check_whole(&self, front: usize, back: usize, thickness: f64) -> Result<(), ConvertError> {
        let level = |a: usize, b: usize, with: usize| {
            let deep = self.behind(a, b);
            b != with && deep.is_some_and(|deep| (deep - thickness).abs() < SAME) && self.over(a, b)
        };
        let split =
            (0..self.faces.len()).any(|face| level(front, face, back) || level(back, face, front));
        if !split {
            return Ok(());
        }
        let left = (0..self.faces.len())
            .filter(|face| self.over(front, *face) || self.over(back, *face))
            .flat_map(|face| [self.behind(front, face), self.behind(back, face)])
            .flatten()
            .filter(|deep| *deep < thickness - SAME)
            .min_by(f64::total_cmp);
        Err(
            left.map_or(ConvertError::Branches, |left| ConvertError::Thinner {
                left: Length::mm(left),
                sheet: Length::mm(thickness),
            }),
        )
    }

    /// What joins a wall of `thickness` to something its search didn't reach, `plate` being the wall cut off at all
    /// edges it was found to have. What stands free on one side of the wall may stay.
    fn unread(&self, wall: &Wall, thickness: f64) -> Option<ConvertError> {
        let (_, at) = wall.level()?;
        let deep = |point: &Point3<f64>| (at - point).dot(&wall.out);
        let side = |face: usize| {
            let (normal, on) = self.flat[face]?;
            let front = (normal - wall.out).norm() < ALONG && deep(&on).abs() < SAME;
            let back = (normal + wall.out).norm() < ALONG && (deep(&on) - thickness).abs() < SAME;
            (front || back).then(|| usize::from(back))
        };
        let sides: Vec<Option<usize>> = (0..self.faces.len()).map(side).collect();
        let mut seen: Vec<bool> = sides.iter().map(Option::is_some).collect();
        for first in 0..self.faces.len() {
            if std::mem::replace(&mut seen[first], true) {
                continue;
            }
            // The faces that hang together without the two sides of the wall, as around a hole or along its rim.
            let (mut group, mut next, mut meets) = (vec![first], 0, [false; 2]);
            while let Some(&face) = group.get(next) {
                next += 1;
                for near in self.beside(face) {
                    if let Some(side) = sides[near] {
                        meets[side] = true;
                    } else if !std::mem::replace(&mut seen[near], true) {
                        group.push(near);
                    }
                }
            }
            let is_past = |face: &usize| {
                let mut edges = self.of_face[*face].iter();
                edges.any(|edge| {
                    let points = self.edges[*edge].sample(5).unwrap_or_default();
                    let mut deep = points.iter().map(|point| deep(&point3(point)));
                    deep.any(|deep| deep < -PAST || deep > thickness + PAST)
                })
            };
            if meets != [true; 2] || !group.iter().any(is_past) {
                continue;
            }
            let left = group.iter().filter_map(|face| {
                let (normal, on) = self.flat[*face]?;
                let left = if (normal - wall.out).norm() < ALONG {
                    thickness - deep(&on)
                } else if (normal + wall.out).norm() < ALONG {
                    deep(&on)
                } else {
                    return None;
                };
                (left > SAME && left < thickness - SAME).then_some(left)
            });
            return Some(
                left.min_by(f64::total_cmp)
                    .map_or(ConvertError::NoSharpEdge, |left| ConvertError::Thinner {
                        left: Length::mm(left),
                        sheet: Length::mm(thickness),
                    }),
            );
        }
        None
    }

    /// How wide `face` is: the side of a square, twice the width of a long strip.
    fn width(&self, face: usize) -> f64 {
        let face = &self.faces[face];
        let around: f64 = face.outer_wire().map_or(0.0, |wire| {
            let edges = Shape::from_wire(&wire);
            edges.edges().filter_map(|edge| edge.length()).sum()
        });
        4.0 * face.area().unwrap_or(0.0) / around.max(f64::MIN_POSITIVE)
    }

    /// Reads the edge between two walls given by their faces in front and behind, whose places are `walls`.
    fn wall_edge(
        &self,
        walls: [usize; 2],
        fronts: [usize; 2],
        backs: [usize; 2],
        joints: [&Joint; 2],
        thickness: f64,
        names: &NameRegistry,
    ) -> Option<WallEdge> {
        let (n, _) = self.flat[fronts[0]]?;
        let (m, _) = self.flat[fronts[1]]?;
        // From the line where the backs meet to that of the fronts.
        let across = (n + m) * (thickness / (1.0 + n.dot(&m)));
        // The sharp one of both joints tells the line and on which side the walls turn.
        let sharp = usize::from(!joints[0].rounds.is_empty());
        let face = [fronts[0], backs[0]][sharp];
        let edge = &self.edges[joints[sharp].edges[0]];
        let (from, to) = self.faces[face].edge_ends(edge)?;
        let (from, to) = (Point3::from(from), Point3::from(to));
        // As the front walks along it, which is against the way of the back.
        let axis = (to - from).normalize() * if sharp == 0 { 1.0 } else { -1.0 };
        let front = if sharp == 0 { from } else { from + across };
        let is_front_outside = axis.cross(&n).dot(&m) > 0.0;
        let (inside, mut out, mut faces) = if is_front_outside {
            (front - across, [n, m], fronts)
        } else {
            (front, [-n, -m], backs)
        };
        // From here on nothing tells which wall the other was found from.
        let name = |face: usize| names.name_of(&Shape::from_face(&self.faces[face]));
        let turned = name(faces[1]).cmp(&name(faces[0])).then_with(|| {
            out[1]
                .as_slice()
                .partial_cmp(out[0].as_slice())
                .unwrap_or(Ordering::Equal)
        });
        let (mut walls, mut sides) = (walls, [0, 1].map(|side| [fronts[side], backs[side]]));
        if turned.is_lt() {
            out.swap(0, 1);
            faces.swap(0, 1);
            walls.swap(0, 1);
            sides.swap(0, 1);
        }
        // From where the outsides meet to where the insides do.
        let inwards = -(out[0] + out[1]);
        let into = out.map(|out| {
            let along = axis.cross(&out).normalize();
            along * along.dot(&inwards).signum()
        });
        let axis = into[0].cross(&out[0]).normalize();
        let tan = into[0].dot(&inwards) / (1.0 + out[0].dot(&out[1]));
        for round in joints.iter().flat_map(|joint| &joint.rounds) {
            // As Shell rounds an inward corner, around the sharp line on the other side.
            for edge in &self.of_face[*round] {
                for at in self.edges[*edge].sample(3)? {
                    let off = (point3(&at) - from).cross(&axis).norm();
                    if (off - thickness).abs() > SAME {
                        return None;
                    }
                }
            }
        }
        let mut span = [f64::MAX, f64::MIN];
        let along: Vec<usize> = joints
            .iter()
            .flat_map(|joint| &joint.edges)
            .copied()
            .collect();
        for edge in &along {
            let (from, to) = self.edges[*edge].ends()?;
            for end in <[_; 2]>::from((from, to)) {
                let at = (Point3::from(end) - inside).dot(&axis);
                span = [span[0].min(at), span[1].max(at)];
            }
        }
        let mut rims = Vec::new();
        for (side, own) in sides.iter().enumerate() {
            for (face, joint) in own.iter().zip(joints) {
                for end in 0..2 {
                    let away = if end == 0 { -axis } else { axis };
                    let ways = self.ways(*face, joint, &away);
                    rims.extend(ways.into_iter().map(|way| Rim {
                        side,
                        end,
                        face: self.faces[*face].clone(),
                        way,
                    }));
                }
            }
        }
        let length = joints[0].edges.iter();
        let length: f64 = length.filter_map(|edge| self.edges[*edge].length()).sum();
        let mut own: Vec<Edge> = along.iter().map(|edge| self.edges[*edge].clone()).collect();
        let start = |edge: &Edge| {
            let at = |p: [f64; 3]| (Point3::from(p) - inside).dot(&axis);
            edge.ends().map_or(0.0, |(a, b)| at(a).min(at(b)))
        };
        own.sort_by(|a, b| {
            let name = |edge: &Edge| names.name_of(&Shape::from_edge(edge));
            let place = || start(a).total_cmp(&start(b));
            name(a).cmp(&name(b)).then_with(place)
        });
        Some(WallEdge {
            walls,
            inside,
            axis,
            span,
            into,
            out,
            tan,
            faces: faces.map(|face| self.faces[face].clone()),
            sharp: own,
            rims,
            // A rounding has two edges along it.
            length: if sharp == 0 { length } else { length / 2.0 },
        })
    }
}

impl Body {
    /// The outline of `face` from the last end of `joint` towards `away` on: points along the edges that start there.
    fn ways(&self, face: usize, joint: &Joint, away: &Vector3<f64>) -> Vec<Vec<Point3<f64>>> {
        const CURVED: usize = 33;
        let points = |edge: usize| {
            let count = if self.edges[edge].is_line() {
                2
            } else {
                CURVED
            };
            let points = self.edges[edge].sample(count).unwrap_or_default();
            points.iter().map(point3).collect::<Vec<_>>()
        };
        let (own, others): (Vec<usize>, Vec<usize>) = self.of_face[face]
            .iter()
            .partition(|edge| joint.edges.contains(edge));
        let last = own.into_iter().flat_map(points);
        let Some(last) = last.max_by(|a, b| a.coords.dot(away).total_cmp(&b.coords.dot(away)))
        else {
            return Vec::new();
        };
        let is_last = |point: Option<&Point3<f64>>| point.is_some_and(|p| (p - last).norm() < SAME);
        let ways = others.into_iter().map(points).filter_map(|mut way| {
            if is_last(way.last()) {
                way.reverse();
            }
            is_last(way.first()).then_some(way)
        });
        ways.collect()
    }
}

impl Wall {
    /// Its front as a plane.
    fn level(&self) -> Option<(Vector3<f64>, Point3<f64>)> {
        let (at, _) = self.front.edges().next()?.ends()?;
        Some((self.out, at.into()))
    }
}

impl Walls {
    /// Refuses a wall that still holds something else than itself at its rim or in a hole, as another wall behind
    /// an edge that isn't sharp. `plate` is what is left of it cut off at its edges.
    pub fn check_alone(&self, wall: usize, plate: &Shape) -> Result<(), ConvertError> {
        let unread = Body::of(plate).unread(&self.all[wall], self.thickness);
        unread.map_or(Ok(()), Err)
    }

    /// Walks from the flat face `picked` of `body` over every wall of its thickness it leads to. `names` are those of
    /// the body.
    #[expect(clippy::too_many_lines, reason = "one walk over the walls")]
    pub fn of(body: &Shape, picked: &Face, names: &NameRegistry) -> Result<Self, ConvertError> {
        let body = Body::of(body);
        let picked = Shape::from_face(picked);
        let start = body.faces.iter();
        let start = start
            .map(Shape::from_face)
            .position(|face| face.is_same(&picked))
            .ok_or(ConvertError::MissingFace)?;
        if body.flat[start].is_none() {
            return Err(ConvertError::CurvedFace);
        }
        // A cone or a ball has nothing flat behind it.
        let (back, thickness) = body.back(start).ok_or(ConvertError::OneWall)?;
        if body.width(start) < SLENDER * thickness {
            return Err(ConvertError::TooThick(Length::mm(thickness)));
        }
        let mut found = vec![[start, back]];
        let mut depths = vec![0];
        let mut edges: Vec<WallEdge> = Vec::new();
        let mut rounded = false;
        let mut left = VecDeque::from([0]);
        while let Some(at) = left.pop_front() {
            let [front, back] = found[at];
            body.check_whole(front, back, thickness)?;
            for near in body.beside(front) {
                // The rim of the wall, or the side of a hole.
                if near == back || !body.shared(near, back).is_empty() {
                    continue;
                }
                let mut others = if body.flat[near].is_none() {
                    body.beside(near)
                } else {
                    vec![near]
                };
                others.retain(|other| {
                    *other != front
                        && body.flat[*other].is_some()
                        && body.shared(*other, back).is_empty()
                });
                for other in others {
                    let Some((behind, joints)) =
                        body.wall_beside([front, back], other, thickness)?
                    else {
                        continue;
                    };
                    let known = found.iter().position(|wall| *wall == [other, behind]);
                    let to = known.unwrap_or(found.len());
                    let is_known =
                        |edge: &WallEdge| edge.walls == [at, to] || edge.walls == [to, at];
                    if edges.iter().any(is_known) {
                        continue;
                    }
                    let edge = body.wall_edge(
                        [at, to],
                        [front, other],
                        [back, behind],
                        [&joints[0], &joints[1]],
                        thickness,
                        names,
                    );
                    let Some(edge) = edge else {
                        continue;
                    };
                    edges.push(edge);
                    if known.is_none() {
                        found.push([other, behind]);
                        depths.push(depths[at] + 1);
                        left.push_back(to);
                    }
                }
            }
            let is_read = |round: usize| {
                body.of_face[round].iter().any(|own| {
                    let own = Shape::from_edge(&body.edges[*own]);
                    let mut sharp = edges.iter().flat_map(|edge| &edge.sharp);
                    sharp.any(|sharp| Shape::from_edge(sharp).is_same(&own))
                })
            };
            rounded |= [front, back].into_iter().any(|side| {
                let mut near = body.beside(side).into_iter();
                near.any(|round| {
                    let across = if side == front { back } else { front };
                    body.rounds_to_wall([side, across], round, thickness) && !is_read(round)
                })
            });
        }
        let walls = found
            .iter()
            .zip(&depths)
            .filter_map(|([front, back], depth)| {
                Some(Wall {
                    front: body.faces[*front].clone(),
                    back: body.faces[*back].clone(),
                    out: body.flat[*front]?.0,
                    depth: *depth,
                })
            });
        let inward = inward_corners(&edges);
        let walls = Self {
            thickness,
            all: walls.collect(),
            edges,
            inward,
        };
        if rounded {
            return Err(ConvertError::Rounded);
        }
        if walls.edges.is_empty() {
            return Err(ConvertError::OneWall);
        }
        Ok(walls)
    }

    /// The bends that hold all walls together with the picked one staying: outwards from it, the edges of the
    /// nearest walls first, then the longest, and those of one length by their names in `names` and their place.
    /// Where one lays a wall over another in `layout`, as at an inward corner, the next best is taken.
    pub fn proposed(&self, names: &NameRegistry, layout: &Layout<'_>) -> Vec<usize> {
        let order = self.order(names);
        let everything = vec![true; self.all.len()];
        // Walls that hang together over the picked one alone are tried by themselves first, as those of a hole that
        // never lie free would only be found out after every choice for the others.
        let groups = self.groups();
        let is_free = groups.len() < 2
            || groups
                .iter()
                .all(|group| Hung::new(self, Some(layout), &order, group).finish());
        if is_free {
            let mut hung = Hung::new(self, Some(layout), &order, &everything);
            if hung.finish() {
                return hung.bends;
            }
        }
        // Nothing found lies free, and the step says so.
        let mut hung = Hung::new(self, None, &order, &everything);
        hung.finish();
        hung.bends
    }

    /// The walls that hang together without the picked one, each group by which walls are in it.
    fn groups(&self) -> Vec<Vec<bool>> {
        let mut groups: Vec<Vec<bool>> = Vec::new();
        for wall in 1..self.all.len() {
            if groups.iter().any(|group| group[wall]) {
                continue;
            }
            let mut group = vec![false; self.all.len()];
            let mut left = vec![wall];
            while let Some(at) = left.pop() {
                if !std::mem::replace(&mut group[at], true) {
                    let own = self.edges.iter().filter(|edge| edge.walls.contains(&at));
                    left.extend(own.flat_map(|edge| edge.walls).filter(|wall| *wall != 0));
                }
            }
            groups.push(group);
        }
        groups
    }

    /// All edges, the best to hang a wall on first.
    fn order(&self, names: &NameRegistry) -> Vec<usize> {
        let mut left: Vec<usize> = (0..self.edges.len()).collect();
        let mut order = Vec::with_capacity(left.len());
        while let Some(edge) = self.best(left.clone(), names) {
            left.retain(|other| *other != edge);
            order.push(edge);
        }
        order
    }

    /// The one of `edges` nearest to the picked wall, then the longest, then by its name and place.
    fn best(&self, edges: Vec<usize>, names: &NameRegistry) -> Option<usize> {
        let depth = |edge: &usize| {
            let [a, b] = self.edges[*edge].walls;
            self.all[a].depth.min(self.all[b].depth)
        };
        let nearest = edges.iter().map(depth).min()?;
        let next = edges.into_iter().filter(|edge| depth(edge) == nearest);
        let next: Vec<usize> = next.collect();
        let longest = next.iter().map(|edge| self.edges[*edge].length);
        let longest = longest.fold(0.0, f64::max);
        let name = |edge: &usize| -> Option<&TopoName> {
            names.name_of(&Shape::from_edge(self.edges[*edge].sharp.first()?))
        };
        let start = |edge: &usize| {
            let edge = &self.edges[*edge];
            let from = edge.inside + edge.axis * edge.span[0];
            from.coords.dot(&edge.axis)
        };
        next.into_iter()
            .filter(|edge| self.edges[*edge].length > longest - TIE)
            .min_by(|a, b| {
                let place = || start(a).total_cmp(&start(b));
                name(a).cmp(&name(b)).then_with(place)
            })
    }

    /// The edge that the wall `wall` goes on along at an inward corner where `edge` starts or ends, as `end` tells, and
    /// where along `edge` that corner lies.
    pub fn next_inward(&self, wall: usize, edge: usize, end: usize) -> Option<(usize, f64)> {
        self.inward.iter().find_map(|corner| {
            let is_own = |own: &usize| (corner.edges[*own], corner.ends[*own]) == (edge, end);
            let own = (0..2).find(is_own)?;
            (corner.wall == wall).then(|| (corner.edges[1 - own], corner.along[own]))
        })
    }

    /// The place of the edge that `sharp` of the body runs along.
    pub fn edge_at(&self, sharp: &Edge) -> Option<usize> {
        let sharp = Shape::from_edge(sharp);
        self.edges.iter().position(|edge| {
            let mut own = edge.sharp.iter();
            own.any(|own| Shape::from_edge(own).is_same(&sharp))
        })
    }

    /// The bends of `bends` that lead from one wall to another, in the order they are passed. Empty when none do.
    pub fn way(&self, bends: &[usize], from: usize, to: usize) -> Vec<usize> {
        let mut ways: Vec<Option<Vec<usize>>> = vec![None; self.all.len()];
        ways[from] = Some(Vec::new());
        let mut left = VecDeque::from([from]);
        while let Some(at) = left.pop_front() {
            for bend in bends {
                let [a, b] = self.edges[*bend].walls;
                let next = match at {
                    at if at == a => b,
                    at if at == b => a,
                    _ => continue,
                };
                if ways[next].is_none() {
                    let mut way = ways[at].clone().unwrap_or_default();
                    way.push(*bend);
                    ways[next] = Some(way);
                    left.push_back(next);
                }
            }
        }
        ways.swap_remove(to).unwrap_or_default()
    }
}

/// Walls hung one on another, outwards from the picked one.
struct Hung<'a> {
    walls: &'a Walls,
    layout: Option<&'a Layout<'a>>,
    order: &'a [usize],
    /// The walls to hang.
    wanted: &'a [bool],
    bends: Vec<usize>,
    /// The place of each wall reached in the order they were.
    place: Vec<Option<usize>>,
    laid: Vec<Laid>,
    /// The edges that can't be bent beside the others.
    barred: Vec<bool>,
    /// How many more edges are tried before giving up.
    tries: usize,
}

impl<'a> Hung<'a> {
    fn new(
        walls: &'a Walls,
        layout: Option<&'a Layout<'a>>,
        order: &'a [usize],
        wanted: &'a [bool],
    ) -> Self {
        const TRIES: usize = 10_000;
        let mut place = vec![None; walls.all.len()];
        place[0] = Some(0);
        Self {
            walls,
            layout,
            order,
            wanted,
            bends: Vec::new(),
            place,
            laid: layout.iter().map(|layout| layout.first()).collect(),
            barred: vec![false; walls.edges.len()],
            tries: TRIES,
        }
    }

    /// Hangs the walls left on the best edges that lay each of them free, going back on the last ones where none
    /// does. Whether it found some for all.
    fn finish(&mut self) -> bool {
        let mut barred = Vec::new();
        while !self.is_whole() {
            let mut next = self.order.iter().copied().filter(|edge| {
                let [a, b] = self.walls.edges[*edge].walls;
                self.place[a].is_some() != self.place[b].is_some()
                    && !self.barred[*edge]
                    && [a, b].iter().all(|wall| *wall == 0 || self.wanted[*wall])
            });
            let edge = next.next().filter(|_| self.tries > 0);
            let Some(edge) = edge.filter(|_| self.holds_together()) else {
                break;
            };
            self.tries -= 1;
            if self.hang(edge) {
                if self.finish() {
                    return true;
                }
                self.unhang(edge);
            }
            self.barred[edge] = true;
            barred.push(edge);
        }
        let is_whole = self.is_whole();
        if !is_whole {
            for edge in barred {
                self.barred[edge] = false;
            }
        }
        is_whole
    }

    fn is_whole(&self) -> bool {
        let mut walls = self.wanted.iter().zip(&self.place).skip(1);
        walls.all(|(wanted, place)| !wanted || place.is_some())
    }

    /// Hangs the next wall on `edge`, unless it would lie on another one.
    fn hang(&mut self, edge: usize) -> bool {
        let [a, b] = self.walls.edges[edge].walls;
        let (from, to) = if self.place[a].is_some() {
            (a, b)
        } else {
            (b, a)
        };
        if let (Some(layout), Some(at)) = (self.layout, self.place[from]) {
            let next = layout.next(&self.laid[at], edge);
            if layout.is_taken(&self.laid, &next) {
                return false;
            }
            self.laid.push(next);
        }
        self.bends.push(edge);
        self.place[to] = Some(self.bends.len());
        true
    }

    /// Takes off the wall that was hung last, on `edge`.
    fn unhang(&mut self, edge: usize) {
        let last = Some(self.bends.len());
        self.bends.pop();
        self.laid.pop();
        for wall in self.walls.edges[edge].walls {
            if self.place[wall] == last {
                self.place[wall] = None;
            }
        }
    }

    /// Whether the edges that aren't barred still lead to every wall to hang.
    fn holds_together(&self) -> bool {
        let mut reached = vec![false; self.place.len()];
        reached[0] = true;
        let mut left = vec![0];
        while let Some(at) = left.pop() {
            for (edge, barred) in self.walls.edges.iter().zip(&self.barred) {
                if *barred || !edge.walls.contains(&at) {
                    continue;
                }
                for wall in edge.walls {
                    if !std::mem::replace(&mut reached[wall], true) {
                        left.push(wall);
                    }
                }
            }
        }
        let mut walls = reached.iter().zip(self.wanted);
        walls.all(|(reached, wanted)| *reached || !wanted)
    }
}

impl Body {
    /// The face behind the flat face `other` when both make a wall of `thickness` that meets the wall `[front,
    /// back]`, with the joints of their fronts and their backs.
    fn wall_beside(
        &self,
        [front, back]: [usize; 2],
        other: usize,
        thickness: f64,
    ) -> Result<Option<(usize, [Joint; 2])>, ConvertError> {
        let Some(near) = self.joint(front, other) else {
            return Ok(None);
        };
        let far = (0..self.faces.len()).find_map(|behind| {
            let deep = self.behind(other, behind)?;
            let far = self.joint(back, behind)?;
            // Rounded on both sides it is a bend already.
            let is_sharp = far.rounds.is_empty() || near.rounds.is_empty();
            // One further along can lie as deep, as at both arms of a T.
            (is_sharp && (deep - thickness).abs() < SAME && self.over(other, behind))
                .then_some((behind, far))
        });
        if let Some((behind, far)) = far {
            return Ok(Some((behind, [near, far])));
        }
        // The other side of what only stands on the wall doesn't meet the back, and what is deeper than wide is no
        // wall.
        let thicker = self.back(other).filter(|(behind, deep)| {
            !self.straight(back, *behind).is_empty() && *deep < self.width(other)
        });
        let Some((_, wall)) = thicker else {
            return Ok(None);
        };
        Err(ConvertError::OtherThickness {
            wall: Length::mm(wall),
            sheet: Length::mm(thickness),
        })
    }

    /// Whether the curved face `round` leads from the face `side` of a wall to that of another one, which hangs on
    /// the face `across` of the first wall too and doesn't only stand on it.
    fn rounds_to_wall(&self, [side, across]: [usize; 2], round: usize, thickness: f64) -> bool {
        self.flat[round].is_none()
            && !self.straight(side, round).is_empty()
            && self.beside(round).into_iter().any(|other| {
                let is_wall = |behind: usize| {
                    let deep = self.behind(other, behind);
                    deep.is_some_and(|deep| (deep - thickness).abs() < SAME)
                        && self.over(other, behind)
                        && self.joint(across, behind).is_some()
                };
                other != side
                    && !self.straight(round, other).is_empty()
                    && (0..self.faces.len()).any(is_wall)
            })
    }
}

fn inward_corners(edges: &[WallEdge]) -> Vec<InwardCorner> {
    let mut found = Vec::new();
    for (at, a) in edges.iter().enumerate() {
        for (other, b) in edges.iter().enumerate().skip(at + 1) {
            let Some(side) = (0..2).find(|side| b.walls.contains(&a.walls[*side])) else {
                continue;
            };
            let wall = a.walls[side];
            let far = usize::from(b.walls[0] == wall);
            let meet = |edge: &&WallEdge| {
                edge.walls.contains(&a.walls[1 - side]) && edge.walls.contains(&b.walls[far])
            };
            for corner in edges.iter().filter(meet) {
                let end = |edge: &WallEdge| {
                    let off = edge.span.map(|at| {
                        let end = edge.inside + edge.axis * at;
                        (end - corner.inside).cross(&corner.axis).norm()
                    });
                    usize::from(off[1] < off[0])
                };
                let ends = [end(a), end(b)];
                let away = if ends[0] == 0 { a.axis } else { -a.axis };
                if away.dot(&b.into[1 - far]) < -ALONG {
                    let along = |edge: &WallEdge, next: &WallEdge, into: &Vector3<f64>| {
                        (next.inside - edge.inside).dot(into) / edge.axis.dot(into)
                    };
                    found.push(InwardCorner {
                        wall,
                        edges: [at, other],
                        ends,
                        along: [along(a, b, &b.into[1 - far]), along(b, a, &a.into[side])],
                    });
                }
            }
        }
    }
    found
}

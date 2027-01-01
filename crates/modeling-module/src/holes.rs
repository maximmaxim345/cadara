//! The holes of a part like one of its holes: made by the same step, of one size and opening the
//! same way.

use crate::number::words;
use crate::persistent_data::BuiltModel;
use crate::snap::{frame_at, FaceNormal, SnapError, SnapGeometry};
use crate::topo::name::{
    hole_section, CurveFragmentKey, FragmentStart, NameTag, TopoName, TopoRef,
};
use nalgebra::{Point3, Vector3};
use occara::shape::{Edge, Face, Shape, SurfaceType};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::sync::OnceLock;
use uuid::Uuid;

/// How far two sizes in millimeters or directions of like holes may differ.
const LIKE: f64 = 1e-6;

/// Tells a hole apart from the others of its part, also once the part changed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HoleKey {
    /// The name of its wall, the same for the bore and the counterbore or countersink. A hole on
    /// a `point` has the center 0 in it, as its place among the centers changes with the others.
    pub wall: TopoName,
    /// The sketch point the hole is drilled at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<Uuid>,
}

impl HoleKey {
    fn of(wall: &TopoName, model: &BuiltModel) -> Self {
        let mut key = Self {
            wall: wall.clone(),
            point: None,
        };
        strip(&mut key.wall, model, &mut key.point);
        key
    }
}

/// Takes from `name` and its parents, those of a subshape of `model`, what may change while a hole
/// stays the same: which of its walls it is and its place among the centers. The first sketch
/// point goes to `point`, and only the walls on it lose their place.
fn strip(name: &mut TopoName, model: &BuiltModel, point: &mut Option<Uuid>) {
    // The names still to come with the model each is of, the parents of the last one at the end.
    let mut left = vec![(std::slice::from_mut(name).iter_mut(), model)];
    while let Some((names, model)) = left.last_mut() {
        let model = *model;
        let Some(name) = names.next() else {
            left.pop();
            continue;
        };
        let placed = (name.tag == NameTag::Inserted)
            .then(|| model.occurrences.iter().find(|o| o.id == name.step))
            .flatten();
        let model = placed.map_or(model, |o| &o.source);
        if let NameTag::HoleWall { center, section } = &mut name.tag {
            *section = hole_section::BORE;
            let points = model.holes.points.get(&name.step);
            if let Some(own) = points.and_then(|p| p.get(*center as usize)) {
                if point.get_or_insert(*own) == own {
                    *center = 0;
                }
            }
        }
        left.push((name.parents.iter_mut(), model));
    }
}

/// A hole of a part.
#[derive(Debug, Clone, PartialEq)]
pub struct Hole {
    pub key: HoleKey,
    /// The point lying in it as the snap lies in the hole it is on.
    pub center: Point3<f64>,
    /// A face of its wall among [`Walls::parts`].
    face: usize,
}

/// The hole a snap lies in and the others like it.
#[derive(Debug, Clone, PartialEq)]
pub struct LikeHoles {
    pub own: Hole,
    /// In the order of the pattern copies and centers they come from, then by position.
    pub others: Vec<Hole>,
}

/// Why a snap leads to no holes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum HoleError {
    #[error("{}", words::fields_not_in_hole())]
    NotInHole,
    #[error("{}", words::fields_hole_gone())]
    Snap(#[from] SnapError),
}

/// The sketch points a Hole step drills at, by the step and in the order of its centers.
pub type HolePoints = HashMap<Uuid, Vec<Uuid>>;

/// The holes of a model, searched once and kept with it.
///
/// A clone searches anew, since a model copied to change it may lose some.
#[derive(Debug, Default)]
pub struct ModelHoles {
    pub points: HolePoints,
    /// By the normal the flat faces around them are read with.
    walls: [OnceLock<Walls>; 2],
}

impl Clone for ModelHoles {
    fn clone(&self) -> Self {
        Self::on(self.points.clone())
    }
}

impl ModelHoles {
    #[must_use]
    pub(crate) fn on(points: HolePoints) -> Self {
        Self {
            points,
            walls: Default::default(),
        }
    }

    /// What was searched so far, by the normal as in the model.
    pub(crate) fn found(&self) -> [Option<&Walls>; 2] {
        self.walls.each_ref().map(OnceLock::get)
    }

    pub(crate) fn with_found(points: HolePoints, found: [Option<Walls>; 2]) -> Self {
        Self {
            points,
            walls: found.map(|walls| walls.map_or_default(OnceLock::from)),
        }
    }
}

/// The holes of a model by their faces and edges.
#[derive(Debug, Clone)]
pub(crate) struct Walls {
    pub all: Vec<Wall>,
    /// Every face and edge of a wall with the index of that wall.
    pub parts: Vec<(Shape, usize)>,
    /// The indices in `parts` by the identity of the shape.
    near: HashMap<u64, Vec<usize>>,
}

/// The faces around one hole between two flat ends, an imported one in halves or a drilled one
/// whole.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Wall {
    key: HoleKey,
    /// The place of its hole among those of its step, see [`order`].
    order: Vec<u32>,
    /// Shared by the walls of one [`family`].
    family: usize,
    /// The middle of its axis.
    middle: Point3<f64>,
    axis: Vector3<f64>,
    bore: Bore,
    /// The ends that are whole circles.
    rims: Vec<Rim>,
    /// It goes all the way around, unlike a rounded corner.
    closed: bool,
    /// One of its faces among [`Walls::parts`].
    face: usize,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
enum Bore {
    Cylinder { radius: f64 },
    Cone { half_angle: f64 },
}

/// A round end of a wall.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Rim {
    /// Its arcs among [`Walls::parts`].
    edges: Vec<usize>,
    center: Point3<f64>,
    /// The outward normal of the flat face across the rim, else away from the wall.
    out: Vector3<f64>,
    /// `out` points away from the wall, so no face closes the hole there.
    open: bool,
    radius: f64,
    /// The center of the hole in the flat face it opens in, past a chamfer or a fillet.
    mouth: Point3<f64>,
}

/// The faces of a model by the edges around them.
struct Faces {
    all: Vec<Face>,
    edges: Vec<Vec<Edge>>,
    /// The outward normals of the flat ones.
    normals: Vec<Option<Vector3<f64>>>,
    sides: HashMap<u64, Vec<(Shape, Vec<usize>)>>,
}

impl Faces {
    fn of(shape: &Shape, normal: FaceNormal) -> Self {
        let faces: Vec<Face> = shape.faces().collect();
        let edges: Vec<Vec<Edge>> = faces.iter().map(|f| f.edges().collect()).collect();
        let mut sides: HashMap<u64, Vec<(Shape, Vec<usize>)>> = HashMap::new();
        for (face, edges) in edges.iter().enumerate() {
            for edge in edges {
                let edge = Shape::from_edge(edge);
                let known = sides.entry(edge.identity_hash()).or_default();
                match known.iter_mut().find(|(other, _)| other.is_same(&edge)) {
                    Some((_, sides)) => sides.push(face),
                    None => known.push((edge, vec![face])),
                }
            }
        }
        Self {
            normals: faces.iter().map(|face| normal.of(face)).collect(),
            all: faces,
            edges,
            sides,
        }
    }

    /// The faces touching at `edge`.
    fn beside(&self, edge: &Shape) -> &[usize] {
        let near = self.sides.get(&edge.identity_hash());
        near.and_then(|near| near.iter().find(|(other, _)| other.is_same(edge)))
            .map_or(&[], |(_, faces)| faces)
    }

    /// The flat face at `edge` and its outward normal.
    fn flat_beside(&self, edge: &Shape) -> Option<(&Face, Vector3<f64>)> {
        let mut near = self.beside(edge).iter();
        near.find_map(|f| Some((&self.all[*f], self.normals[*f]?)))
    }

    /// The outward normal of the flat face at `edge`.
    fn flat_at(&self, edge: &Shape) -> Option<Vector3<f64>> {
        self.flat_beside(edge).map(|(_, normal)| normal)
    }

    /// The center of the hole in the flat face it opens in along `out`, past the chamfer or
    /// fillet that `edge` of the wall around `faces` leads to.
    fn mouth(&self, edge: &Shape, wall: &[usize], out: &Vector3<f64>) -> Option<Point3<f64>> {
        let across = self.beside(edge).iter().filter(|f| !wall.contains(f));
        across.flat_map(|f| &self.edges[*f]).find_map(|end| {
            let center = kernel(&end.circle_axis()?.location());
            let flat = self.flat_at(&Shape::from_edge(end))?;
            (flat.dot(out) > 1.0 - LIKE).then_some(center)
        })
    }
}

fn kernel(p: &occara::geom::Point) -> Point3<f64> {
    Point3::new(p.x(), p.y(), p.z())
}

fn direction(d: &occara::geom::Direction) -> Vector3<f64> {
    let (x, y, z) = d.get_components();
    Vector3::new(x, y, z)
}

/// Whether `face` goes around air, a cylinder or cone with the material outside.
fn goes_around_air(face: &Face) -> bool {
    let inward = || {
        let axis = face.revolution_axis()?;
        let at = face.edges().find_map(|e| e.endpoints())?.0.point();
        let along = direction(&axis.direction());
        let from_axis = kernel(&at) - kernel(&axis.location());
        let across = from_axis - along * from_axis.dot(&along);
        Some(direction(&face.normal_at(&at)?).dot(&across) < 0.0)
    };
    inward().unwrap_or(false)
}

impl Wall {
    /// The wall that `face` named `name` is, `None` for a face around no hole.
    fn of(face: &Face, name: &TopoName, model: &BuiltModel) -> Option<Self> {
        let (axis, bore) = match face.surface_type()? {
            SurfaceType::Cylinder { axis, radius } => (axis, Bore::Cylinder { radius }),
            SurfaceType::Cone { axis, half_angle } => (axis, Bore::Cone { half_angle }),
            _ => return None,
        };
        if !goes_around_air(face) {
            return None;
        }
        Some(Self {
            key: HoleKey::of(name, model),
            order: order(name),
            family: 0,
            middle: kernel(&face.revolution_axis()?.location()),
            axis: axis.into(),
            bore,
            rims: Vec::new(),
            closed: false,
            face: 0,
        })
    }

    /// Whether the walls come from one step and have one size and direction.
    fn like(&self, other: &Self) -> bool {
        let sizes = match (self.bore, other.bore) {
            (Bore::Cylinder { radius: a }, Bore::Cylinder { radius: b })
            | (Bore::Cone { half_angle: a }, Bore::Cone { half_angle: b }) => (a, b),
            _ => return false,
        };
        self.family == other.family
            && (sizes.0 - sizes.1).abs() < LIKE
            && self.axis.cross(&other.axis).norm() < LIKE
    }

    /// Whether parallel walls lie on one line, like the walls of a hole through two flanges.
    fn in_line(&self, other: &Self) -> bool {
        (self.middle - other.middle).cross(&self.axis).norm() < LIKE
    }

    /// Reads the ends off the `edges` of its `faces` in `part`, the first of them at `first` among
    /// the parts.
    fn find_ends(&mut self, part: &Faces, faces: &[usize], edges: &[(Shape, &Edge)], first: usize) {
        let seam = |own: &Shape, edge: &Edge| {
            let sides = part.beside(own).iter().filter(|f| faces.contains(f));
            sides.count() > 1 || faces.iter().any(|f| part.all[*f].is_seam(edge))
        };
        let mut straight = edges.iter().filter(|(_, edge)| edge.is_line());
        self.closed = straight.all(|(own, edge)| seam(own, edge));
        let circles: Vec<_> = (first..)
            .zip(edges)
            .filter_map(|(part, (own, edge))| {
                let center = kernel(&edge.circle_axis()?.location());
                Some((part, own, edge, center, edge.circle_radius()?))
            })
            .collect();
        for (_, own, _, center, radius) in &circles {
            if self.rims.iter().any(|r| (r.center - center).norm() < LIKE) {
                continue;
            }
            let around: Vec<_> = circles
                .iter()
                .filter(|(.., c, r)| (c - center).norm() < LIKE && (r - radius).abs() < LIKE)
                .collect();
            let lengths = around.iter().filter_map(|(_, _, edge, ..)| edge.length());
            if lengths.sum::<f64>() < (TAU - LIKE) * radius {
                continue;
            }
            let away = center - self.middle;
            let flat = part.flat_at(own);
            let Some(out) = flat.or_else(|| away.try_normalize(1e-9)) else {
                continue;
            };
            let mouth = match flat {
                Some(_) => None,
                None => part.mouth(own, faces, &out),
            };
            self.rims.push(Rim {
                edges: around.iter().map(|(part, ..)| *part).collect(),
                center: *center,
                out,
                open: out.dot(&away) > 0.0,
                radius: *radius,
                mouth: mouth.unwrap_or(*center),
            });
        }
    }

    /// The end like `end` of another wall.
    fn end_like(&self, end: &Rim) -> Option<&Rim> {
        self.rims.iter().find(|rim| {
            rim.open == end.open
                && (rim.radius - end.radius).abs() < LIKE
                && rim.out.dot(&end.out) > 1.0 - LIKE
        })
    }

    /// Where the hole has what lies in the `own` one at `end`, or at its middle without one.
    fn center_like(&self, own: &Self, end: Option<&Rim>) -> Option<Point3<f64>> {
        if let Some(end) = end {
            return Some(end.center + (self.end_like(end)?.mouth - end.mouth));
        }
        if !self.closed {
            return None;
        }
        let (mut shift, mut ends) = (Vector3::zeros(), 0.0);
        for rim in &own.rims {
            shift += self.end_like(rim)?.mouth - rim.mouth;
            ends += 1.0;
        }
        Some(if own.rims.is_empty() {
            self.middle
        } else {
            own.middle + shift / ends
        })
    }
}

/// `name` without what tells the holes of one step apart: which copy of a pattern, which center
/// of a Hole, which circle of an extruded sketch, which face of an imported body or of several
/// between the same faces.
fn family(name: &TopoName) -> TopoName {
    let unlike = |name: &TopoName, parents: Vec<TopoName>| {
        let tag = match &name.tag {
            NameTag::HoleWall { section, .. } => NameTag::HoleWall {
                center: 0,
                section: *section,
            },
            NameTag::ExtrudeSide { .. } => NameTag::ExtrudeSide {
                boundary: CurveFragmentKey {
                    entity: Uuid::nil(),
                    start: FragmentStart::Own,
                },
            },
            NameTag::Imported { body, .. } => NameTag::Imported {
                body: *body,
                index: 0,
            },
            NameTag::FaceAmong { .. } => NameTag::FaceAmong { index: 0 },
            tag => tag.clone(),
        };
        name.with(tag, parents)
    };
    name.rebuilt(copied, unlike)
}

/// The name `name` is a copy of in a pattern, `name` itself for any other.
fn copied(mut name: &TopoName) -> &TopoName {
    while let (NameTag::PatternInstance { .. }, Some(source)) = (&name.tag, name.parents.first()) {
        name = source;
    }
    name
}

/// Which copy of each pattern `name` lies in, the last pattern first, then which center of its
/// Hole.
fn order(name: &TopoName) -> Vec<u32> {
    let mut order = Vec::new();
    let mut name = Some(name);
    while let Some(at) = name {
        match at.tag {
            NameTag::PatternInstance { index } => order.push(index),
            NameTag::HoleWall { center, .. } => order.push(center),
            _ => {}
        }
        name = at.parents.first();
    }
    order
}

/// Gives the walls no step names the key and order of the wall the same step drilled on their
/// line.
///
/// A Hole step saved before [`Drill`] names only one wall of a counterbore or countersink.
///
/// [`Drill`]: crate::operation::hole::Drill
fn name_like_drilled(found: &mut [(Wall, Vec<usize>)]) {
    let unnamed = |name: &TopoName| matches!(name.tag, NameTag::FaceAmong { .. });
    let drilled = |name: &TopoName| matches!(name.tag, NameTag::HoleWall { .. });
    let (mut without, with): (Vec<&mut Wall>, Vec<&mut Wall>) = found
        .iter_mut()
        .map(|(wall, _)| wall)
        .partition(|wall| any_name(&wall.key.wall, &unnamed));
    for wall in &mut without {
        let step = wall.key.wall.step;
        let on_line = with.iter().filter(|other| {
            other.key.wall.step == step
                && any_name(&other.key.wall, &drilled)
                && wall.axis.cross(&other.axis).norm() < LIKE
                && wall.in_line(other)
        });
        if let Some(other) = on_line.min_by(|a, b| a.key.wall.cmp(&b.key.wall)) {
            wall.key = other.key.clone();
            wall.order.clone_from(&other.order);
        }
    }
}

/// Whether `is` holds for `name` or one of the names it is made from.
fn any_name(name: &TopoName, is: &impl Fn(&TopoName) -> bool) -> bool {
    name.names().any(is)
}

impl Walls {
    fn of(model: &BuiltModel, normal: FaceNormal) -> Self {
        let part = Faces::of(&model.shape, normal);
        let mut families: HashMap<TopoName, usize> = HashMap::new();
        let mut found: Vec<(Wall, Vec<usize>)> = Vec::new();
        for (index, face) in part.all.iter().enumerate() {
            let name = model.names.name_of(&Shape::from_face(face));
            let wall = name.and_then(|n| Some((n, Wall::of(face, n, model)?)));
            let Some((name, mut wall)) = wall else {
                continue;
            };
            let next = families.len();
            wall.family = *families.entry(family(name)).or_insert(next);
            let half = found
                .iter_mut()
                .find(|(w, _)| (w.middle - wall.middle).norm() < LIKE && w.like(&wall));
            match half {
                Some((half, faces)) => {
                    faces.push(index);
                    if wall.key.wall < half.key.wall {
                        half.key = wall.key;
                    }
                }
                None => found.push((wall, vec![index])),
            }
        }
        name_like_drilled(&mut found);
        let mut walls = Vec::with_capacity(found.len());
        let mut parts: Vec<(Shape, usize)> = Vec::new();
        for (index, (mut wall, faces)) in found.into_iter().enumerate() {
            wall.face = parts.len();
            let own = faces.iter().map(|f| Shape::from_face(&part.all[*f]));
            parts.extend(own.map(|face| (face, index)));
            let mut edges: Vec<(Shape, &Edge)> = Vec::new();
            for edge in faces.iter().flat_map(|f| &part.edges[*f]) {
                let own = Shape::from_edge(edge);
                if edges.iter().all(|(other, _)| !other.is_same(&own)) {
                    edges.push((own, edge));
                }
            }
            wall.find_ends(&part, &faces, &edges, parts.len());
            parts.extend(edges.into_iter().map(|(edge, _)| (edge, index)));
            walls.push(wall);
        }
        Self::with_parts(walls, parts)
    }

    pub(crate) fn with_parts(walls: Vec<Wall>, parts: Vec<(Shape, usize)>) -> Self {
        let mut near: HashMap<u64, Vec<usize>> = HashMap::new();
        for (index, (part, _)) in parts.iter().enumerate() {
            near.entry(part.identity_hash()).or_default().push(index);
        }
        Self {
            all: walls,
            parts,
            near,
        }
    }

    /// The walls that `part`, a face or an edge, belongs to, each with its index among the parts.
    fn with<'a, 'p>(
        &'a self,
        part: &'p Shape,
    ) -> impl Iterator<Item = (usize, &'a Wall)> + use<'a, 'p> {
        let near = self.near.get(&part.identity_hash());
        near.into_iter().flatten().filter_map(|index| {
            let (own, wall) = &self.parts[*index];
            own.is_same(part).then(|| (*index, &self.all[*wall]))
        })
    }

    /// The wall whose end is one of `edges`, the likeliest one, with that end.
    fn ending_at(&self, edges: &[Shape]) -> Option<(&Wall, Option<&Rim>)> {
        let ends = edges.iter().flat_map(|edge| {
            self.with(edge).filter_map(|(part, wall)| {
                let rim = wall.rims.iter().find(|r| r.edges.contains(&part))?;
                Some((wall, Some(rim)))
            })
        });
        // Around a countersink or a chamfer the bore is the hole.
        ends.min_by_key(|(wall, _)| !matches!(wall.bore, Bore::Cylinder { .. }))
    }

    /// The wall the snap `at` lies in and its end the snap is on, none for its axis.
    fn at(
        &self,
        model: &BuiltModel,
        at: &SnapGeometry,
    ) -> Result<(&Wall, Option<&Rim>), HoleError> {
        let face_of = |reference: &TopoRef| {
            let face = model.names.resolve_single(reference);
            face.ok_or(SnapError::FaceGone)
        };
        let edge_of = |reference: &TopoRef| {
            let edge = model.names.resolve_single(reference);
            edge.cloned().ok_or(SnapError::EdgeGone)
        };
        let found = match at {
            SnapGeometry::CylinderAxis(face) => {
                let mut walls = self.with(face_of(face)?).map(|(_, wall)| wall);
                walls.find(|w| w.closed).map(|wall| (wall, None))
            }
            SnapGeometry::CylinderEnd { rim, .. } | SnapGeometry::CircleCenter(rim) => {
                self.ending_at(&[edge_of(rim)?])
            }
            // The floor of a hole or of its counterbore, by the wall around it.
            SnapGeometry::FaceCenter(face) => {
                let face = face_of(face)?.as_face().ok_or(SnapError::FaceGone)?;
                let outer = face.outer_wire().map(|wire| Shape::from_wire(&wire));
                let edges = outer.iter().flat_map(Shape::edges);
                self.ending_at(&edges.map(|e| Shape::from_edge(&e)).collect::<Vec<_>>())
            }
            SnapGeometry::SphereCenter(_)
            | SnapGeometry::EdgeMidpoint(_)
            | SnapGeometry::Vertex { .. }
            | SnapGeometry::Origin { .. } => None,
        };
        found.ok_or(HoleError::NotInHole)
    }
}

impl BuiltModel {
    fn hole_walls(&self, normal: FaceNormal) -> &Walls {
        let kept = match normal {
            FaceNormal::Axis => &self.holes.walls[0],
            FaceNormal::Outward => &self.holes.walls[1],
        };
        kept.get_or_init(|| Walls::of(self, normal))
    }

    /// Searches the holes of the model now, so that no later question about them takes long.
    pub fn find_holes(&self, normal: FaceNormal) {
        self.hole_walls(normal);
    }

    /// The hole the snap `at` lies in, reading flat faces with `normal`.
    ///
    /// # Errors
    /// Returns [`HoleError`] when the snap is gone or lies in no round hole.
    pub fn hole_at(&self, at: &SnapGeometry, normal: FaceNormal) -> Result<&HoleKey, HoleError> {
        Ok(&self.hole_walls(normal).at(self, at)?.0.key)
    }
}

/// The hole of `model` the snap `at` lies in and the others like it, reading flat faces with
/// `normal`.
///
/// Where a hole goes through several walls, each other hole counts with the piece that
/// lies as the one at the snap does.
///
/// # Errors
/// Returns [`HoleError`] when the snap is gone or lies in no round hole.
pub fn like_holes(
    model: &BuiltModel,
    at: &SnapGeometry,
    normal: FaceNormal,
) -> Result<LikeHoles, HoleError> {
    let found = model.hole_walls(normal);
    let (own, end) = found.at(model, at)?;
    let axis = own.axis;
    let origin = end.map_or(own.middle, |end| end.center);
    let along = |center: &Point3<f64>| (center - origin).dot(&axis);

    // The pieces of each hole, the own one first, along the axis.
    let mut holes: Vec<Vec<(&Wall, Point3<f64>)>> = vec![vec![(own, origin)]];
    for wall in found.all.iter().filter(|w| w.like(own)) {
        if std::ptr::eq(wall, own) {
            continue;
        }
        let Some(center) = wall.center_like(own, end) else {
            continue;
        };
        match holes.iter_mut().find(|hole| hole[0].0.in_line(wall)) {
            Some(hole) => hole.push((wall, center)),
            None => holes.push(vec![(wall, center)]),
        }
    }
    for hole in &mut holes {
        hole.sort_by(|(_, a), (_, b)| along(a).total_cmp(&along(b)));
    }
    let own_hole = holes.remove(0);
    let place = own_hole.iter().position(|(w, _)| std::ptr::eq(*w, own));
    let mut others: Vec<(&Wall, Point3<f64>)> = holes
        .into_iter()
        .filter_map(|pieces| {
            let nearest = || {
                let pieces = pieces.iter();
                pieces.min_by(|(_, a), (_, b)| along(a).abs().total_cmp(&along(b).abs()))
            };
            let same = place.filter(|_| pieces.len() == own_hole.len());
            same.map_or_else(nearest, |i| pieces.get(i)).copied()
        })
        .collect();
    // Rounded, so a difference in the last digits never swaps two holes in a row.
    let position = |p: Point3<f64>| p.coords.map(|c| (c / LIKE).round());
    others.sort_by(|(a, at), (b, bt)| {
        let (at, bt) = (position(*at), position(*bt));
        (a.order.cmp(&b.order))
            .then_with(|| at.x.total_cmp(&bt.x))
            .then_with(|| at.y.total_cmp(&bt.y))
            .then_with(|| at.z.total_cmp(&bt.z))
    });
    let hole = |(wall, center): (&Wall, Point3<f64>)| Hole {
        key: wall.key.clone(),
        center,
        face: wall.face,
    };
    Ok(LikeHoles {
        own: hole((own, origin)),
        others: others.into_iter().map(hole).collect(),
    })
}

/// The snap `at` of `model` moved into each of `holes`, which [`like_holes`] found for it.
///
/// `on` is the face it reads its normal from. `None` where a hole has no place like it.
#[must_use]
pub fn snaps_in(
    model: &BuiltModel,
    (at, on): (&SnapGeometry, Option<&TopoRef>),
    normal: FaceNormal,
    holes: &[Hole],
) -> Vec<Option<(SnapGeometry, Option<TopoRef>)>> {
    let BuiltModel { shape, names, .. } = model;
    let found = model.hole_walls(normal);
    let own = found.at(model, at).ok();
    let own = own.zip(frame_at(names, shape, at, on, normal).ok());
    let Some(((_, end), frame)) = own else {
        return vec![None; holes.len()];
    };
    let up = frame.rotation * Vector3::z();
    let faces = Faces::of(shape, normal);
    let neighbors = names.neighbors(shape);
    let reference = |part: &Shape| neighbors.reference(part);
    let upright = |normal: &Vector3<f64>| normal.dot(&up) > 1.0 - LIKE;
    let moved = |hole: &Hole| {
        let (face, wall) = &found.parts[hole.face];
        let wall = &found.all[*wall];
        let near = |p: Point3<f64>| (p - hole.center).norm() < LIKE;
        let Some(end) = end else {
            let face = near(wall.middle).then(|| reference(face))??;
            return Some((SnapGeometry::CylinderAxis(face), None));
        };
        let end = wall.end_like(end).filter(|end| near(end.center))?;
        let (edge, _) = &found.parts[*end.edges.first()?];
        let flat = faces.flat_beside(edge);
        let flat_like = || {
            let (flat, _) = flat.filter(|(_, normal)| upright(normal))?;
            reference(&Shape::from_face(flat))
        };
        Some(match at {
            SnapGeometry::CylinderEnd { .. } => {
                let (face, rim) = (Box::new(reference(face)?), reference(edge)?);
                (SnapGeometry::CylinderEnd { face, rim }, None)
            }
            SnapGeometry::FaceCenter(_) => (SnapGeometry::FaceCenter(flat_like()?), None),
            _ if on.is_some() => {
                let on = flat_like()?;
                (SnapGeometry::CircleCenter(reference(edge)?), Some(on))
            }
            _ => {
                let axis = || Some(direction(&edge.as_edge()?.circle_axis()?.direction()));
                let normal = flat.map_or_else(axis, |(_, normal)| Some(normal));
                normal.filter(upright)?;
                (SnapGeometry::CircleCenter(reference(edge)?), None)
            }
        })
    };
    holes.iter().map(moved).collect()
}

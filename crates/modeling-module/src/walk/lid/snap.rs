//! The snap of a lid: short ridges on its lip and the grooves in the body they lock into.

use super::{vector, Claims, Lip, Rim, ON};
use crate::operation::lid::Lid;
use crate::step_error::LidError;
use crate::topo::name::{LidPart, NameTag, OneOf, SnapFace, SnapPart, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use crate::walk::edge_feature::{faces_cross, BoundingBox};
use crate::walk::naming::apart;
use crate::walk::{kernel_point, point3};
use nalgebra::{Point3, Vector3};
use occara::geom::Point;
use occara::shape::{
    Distance, Edge, Face, OperationError, PointState, Ridge, Shape, ShapeHistory, ShapeOperation,
    Vertex,
};
use uuid::Uuid;

/// How wide the crest of a ridge is in mm, one line of a common nozzle.
const CREST: f64 = 0.4;
/// Sides of an opening shorter than this in mm get no ridge.
const SHORTEST: f64 = 12.0;
/// The share of a side its ridge takes.
const SHARE: f64 = 0.5;
/// How long a ridge is at most, in mm.
const LONGEST: f64 = 30.0;
/// What a groove has to leave of its wall in mm, one line of a common nozzle.
const WALL: f64 = 0.4;
/// How much further a groove reaches than its ridge along the wall for each mm of the gap, which
/// keeps the gap between their slopes too: the tangent of 22.5 degrees.
const SLOPE: f64 = std::f64::consts::SQRT_2 - 1.0;
/// How far a side may curve into the opening in mm and still count as straight.
const BEND: f64 = 0.01;
/// How much a face of a wall may lean away from the opening, as the cosine of the angle.
const FACING: f64 = 0.8;

/// The faces of a ridge or groove, in the order the kernel lists them, the ends either way
/// around. The piece of the wall comes after them.
const PARTS: [SnapPart; 5] = [
    SnapPart::Top,
    SnapPart::Crest,
    SnapPart::Bottom,
    SnapPart::Start,
    SnapPart::End,
];

/// Where a ridge stands on a lip, at the height of the rim.
struct Place<'a> {
    lip: &'a Lip,
    edge: Edge,
    /// The face of the body beside it.
    beside: &'a TopoName,
    /// Which of the edges beside that face this is on, and which place along it.
    side: OneOf,
    nth: OneOf,
    /// Points spread evenly from its start to its end, with the way out of the lip at each.
    along: Vec<(Point3<f64>, Vector3<f64>)>,
}

/// The sizes of a snap across the wall.
struct Profile {
    size: f64,
    gap: f64,
    /// How far below the rim its middle is.
    middle: f64,
}

/// The body the grooves go into.
struct Walls<'a> {
    solid: &'a Shape,
    down: Vector3<f64>,
    /// The edges around the openings.
    edges: Vec<Shape>,
    /// Every face but the rim, which the height of the lip keeps clear.
    faces: Vec<(Face, Boxed)>,
}

/// A shape with the box around it.
struct Boxed(Shape, BoundingBox);

/// A body with the grooves of a snap.
pub(super) struct Grooved {
    pub(super) history: ShapeOperation,
    pub(super) solid: Shape,
    pub(super) claims: Claims,
    /// Solids that hold what the grooves took out.
    pub(super) tools: Vec<Shape>,
    /// Whether `tools` hold nothing else.
    pub(super) exact: bool,
}

/// A lid with a snap.
pub(super) struct Snapped {
    pub(super) lid: Shape,
    pub(super) claims: Claims,
    pub(super) body: Grooved,
    /// How many sides are long enough for a ridge and have no room for one.
    pub(super) left_out: usize,
}

/// `made`, the lid on `rim` of `solid` with `lips`, with ridges on its lips, and `solid` with
/// the grooves for them.
pub(super) fn snapped(
    step: Uuid,
    solid: &Shape,
    rim: &Rim,
    lips: &[Lip],
    (made, claims): (&Shape, Claims),
    lid: &Lid,
) -> Result<Snapped, LidError> {
    let profile = Profile {
        size: lid.snap_size,
        gap: lid.gap,
        middle: lid.lip_height / 2.0,
    };
    if profile.size < profile.gap + ON {
        return Err(LidError::SnapTooSmall);
    }
    if profile.middle + ON < Profile::reach(profile.gap, profile.size) + WALL {
        return Err(LidError::SnapTooTall);
    }
    let walls = Walls::of(solid, rim);
    let found = places(lips, rim);
    let sides = found.len();
    let (mut kept, mut grooves) = (Vec::new(), Vec::new());
    let mut reason = LidError::SnapNoSide;
    for place in found {
        match profile.groove(&place, &walls, &grooves) {
            Ok(groove) => {
                kept.push(place);
                grooves.push(groove);
            }
            Err(error) => reason = error,
        }
    }
    if kept.is_empty() {
        return Err(reason);
    }
    let name = |part: LidPart, beside: &TopoName| TopoName {
        step,
        kind: SubshapeKind::Face,
        tag: NameTag::Lid { part },
        parents: vec![rim.name.clone(), beside.clone()],
    };

    let ridges: Vec<Ridge> = kept.iter().map(|place| profile.ridge(place)).collect();
    let op = made.ridges_op(&vector(&walls.down), &ridges);
    let with_ridges = valid(&op).map_err(|_| LidError::SnapKernel)?;
    let mut all: Claims = claims
        .into_iter()
        .map(|(name, (), face)| {
            let now = op.modified(&face).into_iter().next();
            (name, (), now.unwrap_or(face))
        })
        .collect();
    for (faces, place) in faces_of(&op, &ridges).iter().zip(&kept) {
        let named = place.told(faces).into_iter();
        all.extend(named.map(|(at, face)| (name(LidPart::Ridge(at), place.beside), (), face)));
    }

    let body = in_straight_walls(&walls, &kept, &profile, &name)
        .or_else(|_| with_tools(&walls, &kept, &profile, &name))
        .map_err(|_| LidError::SnapKernel)?;
    Ok(Snapped {
        lid: with_ridges,
        claims: all,
        body,
        left_out: sides - kept.len(),
    })
}

impl Place<'_> {
    /// The `faces` of the ridge or groove here, in the kernel's order, with what each is.
    fn told(&self, faces: &[Shape]) -> Vec<(SnapFace, Shape)> {
        let start = self.along[0].0;
        let far = |face: &Shape| {
            let center = NameRegistry::fingerprint(face).centroid;
            (Point3::from(center) - start).norm()
        };
        let turned = faces.len() > 4 && far(&faces[3]) > far(&faces[4]);
        let mut parts = PARTS;
        if turned {
            parts.swap(3, 4);
        }
        let told = faces.iter().zip(parts);
        told.map(|(face, part)| {
            let at = SnapFace {
                side: self.side,
                place: self.nth,
                part,
            };
            (at, face.clone())
        })
        .collect()
    }
}

impl<'a> Walls<'a> {
    fn of(solid: &'a Shape, rim: &Rim) -> Self {
        let edges = rim
            .openings
            .iter()
            .flat_map(|wire| Shape::from_wire(wire).edges().collect::<Vec<_>>())
            .map(|edge| Shape::from_edge(&edge))
            .collect();
        let itself = Shape::from_face(&rim.face);
        let faces = solid
            .faces()
            .map(|face| (Shape::from_face(&face), face))
            .filter(|(shape, _)| !shape.is_same(&itself))
            .filter_map(|(shape, face)| Some((face, Boxed::of(shape)?)))
            .collect();
        Self {
            solid,
            down: -rim.normal,
            edges,
            faces,
        }
    }

    /// Whether `groove`, cut at `place`, leaves the body [`WALL`] everywhere behind it.
    fn leave_room(&self, groove: &Boxed, place: &Place<'_>, profile: &Profile) -> bool {
        // A wall is found in less time than it takes to measure one.
        self.faces.iter().all(|(face, shape)| {
            !groove.is_near(shape)
                || self.is_wall(face, &shape.0, place, profile)
                || groove.is_clear(shape)
        })
    }

    /// Whether `face` is a part of the wall the groove at `place` starts from: it faces the
    /// opening, and so close to the lip that the ridge reaches past it.
    fn is_wall(&self, face: &Face, shape: &Shape, place: &Place<'_>, profile: &Profile) -> bool {
        let reach = Profile::reach(profile.gap, profile.size + profile.gap);
        [0.0, -reach, reach].into_iter().any(|below| {
            place.along.iter().step_by(2).any(|(point, out)| {
                let point = point + self.down * (profile.middle + below);
                let vertex = Shape::from_vertex(&Vertex::from_point(&kernel_point(&point)));
                shape.distance(&vertex).is_some_and(|found| {
                    let [x, y, z] = found.on_self;
                    found.value < profile.size
                        && face.normal_at(&Point::new(x, y, z)).is_some_and(|normal| {
                            let (x, y, z) = normal.get_components();
                            Vector3::new(x, y, z).dot(out) < -FACING
                        })
                })
            })
        })
    }

    /// The edge around an opening at `place`, a gap beside it.
    fn edge_at(&self, place: &Place<'_>, gap: f64) -> Option<Edge> {
        let (middle, out) = &place.along[place.along.len() / 2];
        let on_wall = kernel_point(&(middle + out * gap));
        let on_wall = Shape::from_vertex(&Vertex::from_point(&on_wall));
        let near = |edge: &&Shape| edge.distance(&on_wall).is_some_and(|d| d.value < BEND);
        self.edges.iter().find(near)?.as_edge()
    }
}

impl Boxed {
    fn of(shape: Shape) -> Option<Self> {
        let around = shape.enclosing_box()?;
        Some(Self(shape, around))
    }

    /// Whether the boxes come closer than [`WALL`], which is quick to tell.
    fn is_near(&self, other: &Self) -> bool {
        let (a, b) = (&self.1, &other.1);
        (0..3).all(|i| a.0[i] < b.1[i] + WALL && b.0[i] < a.1[i] + WALL)
    }

    /// Whether the shapes keep [`WALL`] from each other.
    fn is_clear(&self, other: &Self) -> bool {
        let clear = |found: Distance| found.value > WALL - ON;
        !self.is_near(other) || self.0.distance(&other.0).is_some_and(clear)
    }
}

impl Profile {
    /// How far a ridge of `height`, or a groove `gap` around one, reaches from its middle.
    fn reach(gap: f64, height: f64) -> f64 {
        SLOPE.mul_add(gap, CREST / 2.0) + height
    }

    fn at(&self, place: &Place<'_>, edge: Edge, gap: f64, height: f64) -> Ridge {
        let reach = Self::reach(gap, height.abs());
        let last = place.along.len() - 1;
        Ridge {
            edge,
            along: [0, last / 2, last].map(|i| kernel_point(&place.along[i].0)),
            margin: gap,
            from: self.middle - reach,
            to: self.middle + reach,
            height,
        }
    }

    /// The ridge on the lip.
    fn ridge(&self, place: &Place<'_>) -> Ridge {
        self.at(place, place.edge.clone(), 0.0, self.size)
    }

    /// The groove straight into the wall under `edge` of the rim.
    fn sunk(&self, place: &Place<'_>, edge: Edge) -> Ridge {
        self.at(place, edge, self.gap, -self.size)
    }

    /// What the groove at `place` takes out of `walls` when the ridge there holds in it and
    /// enough of it is left, also beside the `other` grooves.
    fn groove(
        &self,
        place: &Place<'_>,
        walls: &Walls<'_>,
        other: &[Boxed],
    ) -> Result<Boxed, LidError> {
        let inside = |far: f64| {
            let points: Vec<[f64; 3]> = place
                .along
                .iter()
                .flat_map(|(point, out)| {
                    [-0.5, 0.0, 0.5].map(|side| {
                        let depth = CREST.mul_add(side, self.middle);
                        let p = point + out * far + walls.down * depth;
                        [p.x, p.y, p.z]
                    })
                })
                .collect();
            walls
                .solid
                .classify_points(&points, 1e-6)
                .is_some_and(|states| states.iter().all(|state| *state == PointState::Inside))
        };
        if !inside(self.size) {
            return Err(LidError::SnapNoHold);
        }
        // Points are quick and tell most walls, only the groove itself tells what lies between.
        if !inside(self.size + self.gap + WALL - ON) {
            return Err(LidError::SnapThinWall);
        }
        let straight = walls.edge_at(place, self.gap).and_then(|edge| {
            let ridge = [self.sunk(place, edge)];
            let op = walls.solid.ridges_op(&vector(&walls.down), &ridge);
            op.shape().ok()?;
            Shape::solid_of_faces(faces_of(&op, &ridge).first()?).ok()
        });
        let groove = match straight {
            Some(groove) => groove,
            None => self.tool(place, walls).map_err(|_| LidError::SnapKernel)?.0,
        };
        let groove = Boxed::of(groove).ok_or(LidError::SnapKernel)?;
        // Grooves from both sides of a wall between two openings share what it has.
        let room = walls.leave_room(&groove, place, self)
            && other.iter().all(|other| groove.is_clear(other));
        room.then_some(groove).ok_or(LidError::SnapThinWall)
    }

    /// The ridge at `place`, a gap larger, as a solid from the lip on, and its faces.
    fn tool(
        &self,
        place: &Place<'_>,
        walls: &Walls<'_>,
    ) -> Result<(Shape, Vec<Shape>), OperationError> {
        let depth = walls.down * (2.0 * self.middle);
        let block = place.lip.outside.face.extrude_op(&vector(&depth));
        let height = self.size + self.gap;
        let ridge = [self.at(place, place.edge.clone(), self.gap, height)];
        let op = block.shape()?.ridges_op(&vector(&walls.down), &ridge);
        op.shape()?;
        let faces = faces_of(&op, &ridge).swap_remove(0);
        Ok((Shape::solid_of_faces(&faces)?, faces))
    }
}

/// Where the sides of `lips` take a ridge: in their middle, four on a closed curve. Sides that are
/// short or curve into the opening get none.
fn places<'a>(lips: &'a [Lip], rim: &Rim) -> Vec<Place<'a>> {
    let sides: Vec<(&Lip, &Shape, &TopoName, [f64; 3])> = lips
        .iter()
        .flat_map(|lip| {
            let beside = lip.outside.beside.iter();
            beside.map(move |(edge, name)| {
                (lip, edge, name, NameRegistry::fingerprint(edge).centroid)
            })
        })
        .collect();
    let mut places = Vec::new();
    for &(lip, edge, beside, center) in &sides {
        let face = &lip.outside.face;
        let Some((edge, points)) = edge.as_edge().and_then(|edge| {
            let points = edge.sample(401)?;
            Some((edge, points))
        }) else {
            continue;
        };
        let mut points: Vec<Point3<f64>> = points.iter().map(point3).collect();
        // Every edge is followed with the lip to its right, however the kernel runs along it.
        let half = points.len() / 2;
        let out = (rim.normal.cross(&(points[half + 1] - points[half]))).normalize();
        if face.contains_point(&kernel_point(&(points[half] + out * BEND))) {
            points.reverse();
        }
        let mut length = 0.0;
        let mut reached = vec![0.0];
        for pair in points.windows(2) {
            length += (pair[1] - pair[0]).norm();
            reached.push(length);
        }
        // The point `far` along the edge, and the way out of the lip there.
        let at = |far: f64| {
            let next = reached.partition_point(|&r| r < far);
            let next = next.clamp(1, points.len() - 1);
            let step = points[next] - points[next - 1];
            let share = (far - reached[next - 1]) / (reached[next] - reached[next - 1]);
            let out = rim.normal.cross(&step).normalize();
            (points[next - 1] + step * share, out)
        };
        let closed = (points[0] - points[points.len() - 1]).norm() < ON;
        let count = (1..=if closed { 4 } else { 1 })
            .rev()
            .find(|&count| length + ON > SHORTEST * f64::from(count));
        let Some(count) = count else {
            continue;
        };
        let part = length / f64::from(count);
        let half = (part * SHARE).min(LONGEST) / 2.0;
        // Counted with the ones that get no ridge, which would rename the others otherwise.
        let alike = || sides.iter().filter(|(_, _, other, _)| *other == beside);
        let before = alike().filter(|(.., middle)| apart(*middle, center).is_lt());
        let number = |count| u32::try_from(count).expect("a rim has fewer than u32::MAX edges");
        let side = OneOf {
            nth: number(before.count()),
            of: number(alike().count()),
        };
        for nth in 0..count {
            let middle = part * (f64::from(nth) + 0.5);
            let along: Vec<_> = (-4..=4)
                .map(|k| at(half.mul_add(f64::from(k) / 4.0, middle)))
                .collect();
            let chord = nalgebra::center(&along[0].0, &along[8].0);
            let curves_in =
                (chord - along[4].0).norm() > BEND && !face.contains_point(&kernel_point(&chord));
            if !curves_in {
                places.push(Place {
                    lip,
                    edge: edge.clone(),
                    beside,
                    side,
                    nth: OneOf { nth, of: count },
                    along,
                });
            }
        }
    }
    places
}

/// The grooves cut straight into the walls under the edges of the rim.
fn in_straight_walls(
    walls: &Walls<'_>,
    kept: &[Place<'_>],
    profile: &Profile,
    name: &impl Fn(LidPart, &TopoName) -> TopoName,
) -> Result<Grooved, OperationError> {
    let grooves: Vec<Ridge> = kept
        .iter()
        .map(|place| Some(profile.sunk(place, walls.edge_at(place, profile.gap)?)))
        .collect::<Option<_>>()
        .ok_or(OperationError::Invalid)?;
    let history = walls.solid.ridges_op(&vector(&walls.down), &grooves);
    let made = valid(&history)?;
    let faces = faces_of(&history, &grooves);
    let tools = faces.iter().map(|faces| Shape::solid_of_faces(faces));
    let tools = tools.collect::<Result<_, _>>()?;
    let named = faces.iter().zip(kept).flat_map(|(faces, place)| {
        let named = place.told(faces).into_iter();
        named.map(|(at, face)| (name(LidPart::Groove(at), place.beside), (), face))
    });
    let claims: Claims = named.collect();
    uncrossed(&claims, &made)?;
    Ok(Grooved {
        claims,
        history,
        solid: made,
        tools,
        exact: true,
    })
}

/// The grooves cut with the ridges, a gap larger, as tools. Slow on spline walls.
fn with_tools(
    walls: &Walls<'_>,
    kept: &[Place<'_>],
    profile: &Profile,
    name: &impl Fn(LidPart, &TopoName) -> TopoName,
) -> Result<Grooved, OperationError> {
    let mut tools = Vec::new();
    let mut cutting = Vec::new();
    for place in kept {
        let (tool, faces) = profile.tool(place, walls)?;
        tools.push(tool);
        let named = place.told(&faces).into_iter();
        cutting.extend(named.map(|(at, face)| (name(LidPart::Groove(at), place.beside), face)));
    }
    let history = walls.solid.subtract_all_op(&tools);
    let made = valid(&history)?;
    let [made] = <[Shape; 1]>::try_from(made.solids()).map_err(|_| OperationError::Invalid)?;
    let left: Vec<Shape> = made.faces().map(|face| Shape::from_face(&face)).collect();
    let mut claims = Claims::new();
    for (name, face) in cutting {
        let mut now = history.modified(&face);
        if now.is_empty() {
            now.push(face);
        }
        now.retain(|face| left.iter().any(|kept| kept.is_same(face)));
        claims.extend(now.into_iter().map(|face| (name.clone(), (), face)));
    }
    uncrossed(&claims, &made)?;
    Ok(Grooved {
        history,
        solid: made,
        claims,
        tools,
        exact: false,
    })
}

/// Fails when a face of the grooves in `made` crosses another, which no check of the kernel sees.
fn uncrossed(claims: &Claims, made: &Shape) -> Result<(), OperationError> {
    let faces: Vec<Shape> = claims.iter().map(|(_, (), face)| face.clone()).collect();
    if faces_cross(&faces, made) {
        return Err(OperationError::Invalid);
    }
    Ok(())
}

/// What `op` made, when the kernel finds nothing wrong with it.
fn valid(op: &ShapeOperation) -> Result<Shape, OperationError> {
    let made = op.shape()?;
    if made.is_valid() {
        Ok(made)
    } else {
        Err(OperationError::Invalid)
    }
}

/// The faces of each of `ridges`, which `op` made, and the piece of the wall it stands on.
fn faces_of(op: &ShapeOperation, ridges: &[Ridge]) -> Vec<Vec<Shape>> {
    let edges: Vec<Shape> = ridges.iter().map(|r| Shape::from_edge(&r.edge)).collect();
    edges
        .iter()
        .enumerate()
        .map(|(i, edge)| {
            // The kernel lists the faces of one edge ridge after ridge.
            let before = edges[..i].iter().filter(|other| other.is_same(edge));
            let faces = op.generated(edge).into_iter();
            let each = PARTS.len() + 1;
            faces.skip(before.count() * each).take(each).collect()
        })
        .collect()
}

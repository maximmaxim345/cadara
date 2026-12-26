use super::naming::{face_has_edge, insert_told_apart};
use super::{body_is_empty, kernel_direction, kernel_point, point3, WalkState};
use crate::operation::extrude::ExtrudeExtent;
use crate::operation::lid::Lid;
use crate::snap::FaceNormal;
use crate::step_error::{LidError, StepNote};
use crate::topo::name::{LidPart, NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::geom::{Point, Transformation, Vector};
use occara::shape::{
    Compound, Face, OperationError, PointState, Shape, ShapeHistory, ShapeOperation, Vertex, Wire,
};
use uuid::Uuid;

mod snap;

/// Openings below this share of the largest one get no lip, like screw holes in the rim.
const SMALL: f64 = 0.1;
/// How wide in mm a piece of an opening is that is worth a word. The pocket behind a screw post
/// in a corner is not.
const SLIVER: f64 = 1.0;
/// How far beside the edges of a rim the body is probed, in mm.
const REACHES: [f64; 4] = [0.02, 0.1, 0.5, 2.0];
/// How far above or below the rim a probe lies, as a share of its reach. Low enough to tell a
/// rounded edge, which falls off slowly, from a flat face.
const SLOPE: f64 = 0.1;
/// The area of the body's faces in mm² that a lip may take in, which is only rounding.
const TOUCH: f64 = 1e-3;
/// How close to a face or height in mm a point counts as on it.
const ON: f64 = 1e-4;
/// The share of the gap a lip has to keep. The rest is what moving an outline is off by.
const WHOLE: f64 = 0.98;
/// The same where the opening was measured at the tip of the lip. Straight to a leaning wall
/// that is less than along the rim.
const LEANING: f64 = 0.5;

/// The cosine of 22.5 degrees, half the angle between two neighbors of eight directions.
const ALONG: f64 = 0.923_879_532_511_286_7;

/// The flat face a lid lies on.
struct Rim {
    face: Face,
    name: TopoName,
    /// Out of the body.
    normal: Vector3<f64>,
    outer: Wire,
    /// The holes in the face that go down into the body.
    openings: Vec<Wire>,
}

/// A flat face without holes, with the name of the body face each of its edges runs along.
struct Outline {
    face: Face,
    beside: Vec<(Shape, TopoName)>,
}

/// An outline a lip can follow.
struct Region {
    outline: Outline,
    /// How far below the rim its edges lie on the faces beside them.
    depth: f64,
}

/// What a lid leaves out.
#[derive(Default)]
struct LeftOut {
    /// Small openings that are only covered.
    covered: usize,
    /// Whether a part of an opening gets no lip.
    part: bool,
    /// Sides without room for the snap.
    sides: usize,
}

/// The part of a lid that reaches into an opening.
struct Lip {
    outside: Outline,
    inside: Vec<Outline>,
    prism: ShapeOperation,
}

/// The faces of a lid with their names.
type Claims = Vec<(TopoName, (), Shape)>;

/// What a Lid step makes.
struct Made {
    lid: Shape,
    claims: Claims,
    /// The body with the grooves of the snap.
    grooved: Option<snap::Grooved>,
    left_out: LeftOut,
}

impl WalkState<'_> {
    pub(super) fn apply_lid(&mut self, step: Uuid, lid: &Lid) {
        let Some(reference) = &lid.rim else {
            return;
        };
        if body_is_empty(&self.body) {
            self.fail(step, LidError::NoBody);
            return;
        }
        let Some(picked) = self.names.resolve_nearest(reference).cloned() else {
            self.fail(step, LidError::MissingRim);
            return;
        };
        let (solid, rim) = match self.rim(&picked) {
            Ok(found) => found,
            Err(error) => {
                self.fail(step, error);
                return;
            }
        };
        if let (Some(center), Ok(up)) = (rim.face.outer_centroid(), kernel_direction(&rim.normal)) {
            let extent = ExtrudeExtent::Blind {
                depth: lid.thickness,
            };
            self.preview_depth(step, &extent, &center, &up);
        }
        let left_out = match self.lid_on(step, &solid, &rim, lid) {
            Ok(made) => {
                if let Some(grooved) = &made.grooved {
                    self.cut_grooves(step, &solid, grooved);
                }
                let mut names = NameRegistry::default();
                insert_told_apart(&mut names, &made.claims);
                if self.add_bodies(step, made.lid, names).is_err() {
                    self.fail(step, LidError::Kernel);
                }
                made.left_out
            }
            Err(error) => {
                self.fail(step, error);
                return;
            }
        };
        let covered = match left_out.covered {
            0 => None,
            1 => Some("A small opening is covered without a lip.".into()),
            n => Some(format!("{n} small openings are covered without a lip.")),
        };
        let part = left_out
            .part
            .then(|| "A part of the opening gets no lip.".into());
        let sides = match left_out.sides {
            0 => None,
            1 => Some("One side has no room for the snap.".into()),
            n => Some(format!("{n} sides have no room for the snap.")),
        };
        for message in covered.into_iter().chain(part).chain(sides) {
            self.notes.push(StepNote::new(step, message));
        }
    }

    /// Puts `solid` of the body back with the grooves of a snap.
    fn cut_grooves(&mut self, step: Uuid, solid: &Shape, grooved: &snap::Grooved) {
        if !grooved.exact {
            self.preview_cuts(step, solid, &grooved.tools);
        } else if self.preview_step == Some(step) {
            self.preview.removed.extend(grooved.tools.iter().cloned());
        }
        let mut body = Compound::builder();
        for other in self.body.solids() {
            body.add(if other.is_same(solid) {
                &grooved.solid
            } else {
                &other
            });
        }
        self.body = body.build();
        self.names.apply_history(&grooved.history, &self.body);
        insert_told_apart(&mut self.names, &grooved.claims);
    }

    /// The rim that `picked` is or bounds, with the solid it belongs to.
    fn rim(&self, picked: &Shape) -> Result<(Shape, Rim), LidError> {
        let holds =
            |face: &Face| Shape::from_face(face).is_same(picked) || face_has_edge(face, picked);
        let solid = self
            .body
            .solids()
            .into_iter()
            .find(|solid| solid.faces().any(|face| holds(&face)))
            .ok_or(LidError::MissingRim)?;
        let mut error = LidError::NotRim;
        for face in solid.faces().filter(|face| holds(face)) {
            match self.rim_on(&solid, face) {
                Ok(rim) => return Ok((solid, rim)),
                Err(LidError::NotRim) => {}
                Err(other) => error = other,
            }
        }
        Err(error)
    }

    fn rim_on(&self, solid: &Shape, face: Face) -> Result<Rim, LidError> {
        let normal = FaceNormal::Outward.of(&face).ok_or(LidError::NotRim)?;
        let outer = face.outer_wire().ok_or(LidError::NotRim)?;
        let itself = Shape::from_wire(&outer);
        let holes: Vec<Wire> = Shape::from_face(&face)
            .children()
            .iter()
            .filter(|wire| !wire.is_same(&itself))
            .filter_map(Shape::as_wire)
            .collect();
        if holes.is_empty() {
            return Err(if surrounds_its_center(&face, &normal) {
                LidError::Broken
            } else {
                LidError::NotRim
            });
        }
        let finds = |wire: &Wire, reaches: &[f64], up: Vector3<f64>, wanted: PointState| {
            let points = beside(&face, &normal, wire, reaches, &(up * SLOPE));
            solid
                .classify_points(&points, 1e-6)
                .is_some_and(|states| states.contains(&wanted))
        };
        let blocked = holes
            .iter()
            .any(|hole| finds(hole, &REACHES, normal, PointState::Inside))
            || finds(&outer, &REACHES[..2], normal, PointState::Inside);
        let openings: Vec<Wire> = holes
            .into_iter()
            .filter(|hole| finds(hole, &REACHES, -normal, PointState::Outside))
            .collect();
        if openings.is_empty() {
            return Err(LidError::NotRim);
        }
        let cover = flat(&outer).map_err(|_| LidError::Kernel)?;
        let ground = face
            .centroid()
            .map(|p| point3(&p))
            .ok_or(LidError::Kernel)?;
        let over = |p: &Point3<f64>| {
            let height = (p - ground).dot(&normal);
            height > ON && cover.contains_point(&kernel_point(&(p - normal * height)))
        };
        if blocked || edge_points(solid, 1.0).iter().any(over) {
            return Err(LidError::Blocked);
        }
        let name = self
            .names
            .name_of(&Shape::from_face(&face))
            .cloned()
            .ok_or(LidError::MissingRim)?;
        Ok(Rim {
            face,
            name,
            normal,
            outer,
            openings,
        })
    }

    /// The lid on `rim` with its names, what it leaves out, and the body with the grooves of its snap.
    fn lid_on(&self, step: Uuid, solid: &Shape, rim: &Rim, lid: &Lid) -> Result<Made, LidError> {
        let faces: Vec<Face> = solid.faces().collect();
        let plate = self.outline(&faces, rim, &rim.outer)?;
        let openings: Vec<(Outline, f64)> = rim
            .openings
            .iter()
            .map(|wire| {
                let outline = self.outline(&faces, rim, wire)?;
                let area = outline.face.area().ok_or(LidError::Kernel)?;
                Ok((outline, area))
            })
            .collect::<Result<_, LidError>>()?;
        let least = openings.iter().map(|(_, area)| *area).fold(0.0, f64::max) * SMALL;
        let mut lips = Vec::new();
        let mut left_out = LeftOut::default();
        for (outline, area) in openings {
            if area < least {
                left_out.covered += 1;
                continue;
            }
            let opening = Region {
                outline,
                depth: 0.0,
            };
            let (made, part) = self.lips(solid, &faces, rim, &opening, lid, least)?;
            lips.extend(made);
            left_out.part |= part;
        }
        let (made, claims) =
            assembled(step, rim, &plate, &lips, lid).map_err(|_| LidError::Kernel)?;
        // The snap takes too long for every frame of a drag, so it waits for the release.
        if !lid.snap || (self.handle_drag && self.preview_step == Some(step)) {
            return Ok(Made {
                lid: made,
                claims,
                grooved: None,
                left_out,
            });
        }
        let snapped = snap::snapped(step, solid, rim, &lips, (&made, claims), lid)?;
        left_out.sides = snapped.left_out;
        Ok(Made {
            lid: snapped.lid,
            claims: snapped.claims,
            grooved: Some(snapped.body),
            left_out,
        })
    }

    /// The face inside `wire`, a loop of `rim`, sharing nothing with the body.
    fn outline(&self, faces: &[Face], rim: &Rim, wire: &Wire) -> Result<Outline, LidError> {
        let wire = Shape::from_wire(wire);
        let itself = Shape::from_face(&rim.face);
        let copy = wire.copy_op();
        let copied = copy.shape().ok().and_then(|copied| copied.as_wire());
        let face = copied
            .and_then(|wire| Face::from_wires(&wire, &[]).ok())
            .ok_or(LidError::Kernel)?;
        let beside = wire
            .edges()
            .filter_map(|edge| {
                let edge = Shape::from_edge(&edge);
                let name = self.name_beside(faces, &itself, &edge);
                Some((copy.image(&edge)?, name.unwrap_or_else(|| rim.name.clone())))
            })
            .collect();
        Ok(Outline { face, beside })
    }

    /// The lips in `opening`: one, or where something in the body reaches into the lip's height,
    /// one in each part of it that is free down there. Also says whether a part gets none.
    fn lips(
        &self,
        solid: &Shape,
        faces: &[Face],
        rim: &Rim,
        opening: &Region,
        lid: &Lid,
        least: f64,
    ) -> Result<(Vec<Lip>, bool), LidError> {
        let free = |region: &Region, lips: &[Lip], keeps: f64| {
            let near = faces_near(faces, rim, region, lips);
            lips.iter()
                .all(|lip| lip.is_free(solid, &near, rim, lid, keeps).unwrap_or(false))
        };
        // Finding the free part takes a boolean, which most openings can do without.
        let (lips, left_out) = lips_in(rim, &opening.outline, lid, least)?;
        if !lips.is_empty() && free(opening, &lips, WHOLE) {
            return Ok((lips, left_out));
        }
        let (parts, mut left_out) = self
            .free_parts(solid, faces, rim, &opening.outline, lid.lip_height, least)
            .map_err(|_| LidError::Kernel)?;
        let mut all = Vec::new();
        for part in &parts {
            let (lips, without) = lips_in(rim, &part.outline, lid, least)?;
            left_out |= without;
            if !free(part, &lips, LEANING) {
                return Err(LidError::InTheWay);
            }
            all.extend(lips);
        }
        if all.is_empty() {
            return Err(LidError::InTheWay);
        }
        Ok((all, left_out))
    }

    /// The parts of `opening` larger than `least` that are free of the body `depth` below the rim, at the rim's height,
    /// and whether they leave out more of it than what a post or a leaning wall takes.
    fn free_parts(
        &self,
        solid: &Shape,
        faces: &[Face],
        rim: &Rim,
        opening: &Outline,
        depth: f64,
        least: f64,
    ) -> Result<(Vec<Region>, bool), OperationError> {
        let by = |distance: f64| Transformation::translation(&vector(&(rim.normal * distance)));
        let lowered = Shape::from_face(&opening.face).transform_op(&by(-depth));
        let cut = lowered.shape()?.subtract_op(solid);
        let along = |edge: &Shape| {
            let middle = edge.as_edge()?.sample(3)?;
            let middle = Shape::from_vertex(&Vertex::from_point(&middle[1]));
            faces
                .iter()
                .map(Shape::from_face)
                .find(|face| face.distance(&middle).is_some_and(|d| d.value < ON))
                .and_then(|face| self.names.name_of(&face))
        };
        // An edge clear of the body keeps the face beside it at the rim.
        let kept = |edge: &Shape| {
            opening.beside.iter().find_map(|(own, name)| {
                let images = lowered.modified(own);
                images
                    .iter()
                    .any(|image| {
                        image.is_same(edge) || cut.modified(image).iter().any(|e| e.is_same(edge))
                    })
                    .then_some(name)
            })
        };
        let mut parts = Vec::new();
        let mut left = opening.face.area().ok_or(OperationError::Invalid)?;
        let much = left * SMALL;
        let mut left_out = false;
        for piece in cut.shape()?.faces() {
            let area = piece.area().ok_or(OperationError::Invalid)?;
            left -= area;
            if area < least {
                left_out |= is_wide(&piece);
                continue;
            }
            let wire = Shape::from_wire(&piece.outer_wire().ok_or(OperationError::Invalid)?);
            let raised = wire.transform_op(&by(depth));
            let face = raised.shape()?.as_wire().ok_or(OperationError::Invalid)?;
            let face = Face::from_wires(&face, &[]).map_err(|_| OperationError::Invalid)?;
            let beside = wire
                .edges()
                .flat_map(|edge| {
                    let edge = Shape::from_edge(&edge);
                    let name = along(&edge).or_else(|| kept(&edge)).unwrap_or(&rim.name);
                    let images = raised.modified(&edge);
                    images.into_iter().map(|image| (image, name.clone()))
                })
                .collect();
            parts.push(Region {
                outline: Outline { face, beside },
                depth,
            });
        }
        Ok((parts, left_out || left > much))
    }
}

impl Lip {
    /// Whether the lip stays clear of the body, `None` when the kernel can't tell. `near` are the
    /// faces it could run into, which are measured exactly, and points along it keep the share
    /// `keeps` of the gap.
    ///
    /// The walls beside the lip are left to the points, since the kernel can take forever to
    /// measure or intersect two curved walls that run side by side.
    fn is_free(
        &self,
        solid: &Shape,
        near: &[Shape],
        rim: &Rim,
        lid: &Lid,
        keeps: f64,
    ) -> Option<bool> {
        let loops: Vec<Shape> = std::iter::once(&self.outside)
            .chain(&self.inside)
            .map(|outline| Shape::from_face(&outline.face))
            .collect();
        let length: f64 = loops
            .iter()
            .flat_map(Shape::edges)
            .filter_map(|edge| edge.length())
            .sum();
        let points: Vec<Point3<f64>> = loops
            .iter()
            .flat_map(|outline| edge_points(outline, (length / 60.0).max(1.0)))
            .flat_map(|p| [0.0, 0.5, 1.0].map(|share| p - rim.normal * (lid.lip_height * share)))
            .collect();
        let clear = if lid.gap > ON {
            let mut cloud = Compound::builder();
            for p in &points {
                cloud.add(&Shape::from_vertex(&Vertex::from_point(&kernel_point(p))));
            }
            solid.distance(&cloud.build())?.value >= lid.gap * keeps
        } else {
            outside(solid, &points)?
        };
        if !clear || near.is_empty() {
            return Some(clear);
        }
        let mut faces = Compound::builder();
        for face in near {
            faces.add(face);
        }
        let common = self.prism.shape().ok()?.intersect_op(&faces.build());
        let within: f64 = common.shape().ok()?.faces().filter_map(|f| f.area()).sum();
        Some(within < TOUCH)
    }
}

/// The faces of the body that reach into the space of `lips`, without the rim and the walls
/// the edges of their `region` lie on.
fn faces_near(faces: &[Face], rim: &Rim, region: &Region, lips: &[Lip]) -> Vec<Shape> {
    let boxes: Vec<_> = lips
        .iter()
        .filter_map(|lip| lip.prism.shape().ok()?.enclosing_box())
        .collect();
    let meets = |face: &Shape| {
        face.enclosing_box().is_none_or(|(low, high)| {
            boxes
                .iter()
                .any(|(l, h)| (0..3).all(|i| low[i] <= h[i] && l[i] <= high[i]))
        })
    };
    let itself = Shape::from_face(&rim.face);
    let edges: Vec<Vec<Shape>> = region
        .outline
        .beside
        .iter()
        .filter_map(|(edge, _)| edge.as_edge()?.sample(3))
        .map(|points| {
            let lowered = |p| point3(p) - rim.normal * region.depth;
            let vertex = |p| Shape::from_vertex(&Vertex::from_point(&kernel_point(&lowered(p))));
            points.iter().map(vertex).collect()
        })
        .collect();
    let is_wall = |face: &Shape| {
        edges
            .iter()
            .any(|points| points.iter().all(|point| !off(face, point)))
    };
    faces
        .iter()
        .map(Shape::from_face)
        .filter(|face| !face.is_same(&itself) && meets(face) && !is_wall(face))
        .collect()
}

/// Whether none of `points` lies in `solid`, `None` when the kernel can't tell.
fn outside(solid: &Shape, points: &[Point3<f64>]) -> Option<bool> {
    let at: Vec<[f64; 3]> = points.iter().map(|p| [p.x, p.y, p.z]).collect();
    let states = solid.classify_points(&at, ON)?;
    let mut skin = Compound::builder();
    for face in solid.faces() {
        skin.add(&Shape::from_face(&face));
    }
    let skin = skin.build();
    // The kernel can take a point on a face for one inside.
    let mut inside = points
        .iter()
        .zip(states)
        .filter(|(_, state)| *state == PointState::Inside);
    Some(!inside.any(|(p, _)| {
        let point = Shape::from_vertex(&Vertex::from_point(&kernel_point(p)));
        off(&skin, &point)
    }))
}

/// Whether `point` keeps clear of the faces and edges of `shape`.
fn off(shape: &Shape, point: &Shape) -> bool {
    shape.distance(point).is_none_or(|d| d.value > ON)
}

/// The lips along the edge of `region`, a gap away from it, and whether a pocket smaller than
/// `least`, which the gap cuts off, gets none.
fn lips_in(
    rim: &Rim,
    region: &Outline,
    lid: &Lid,
    least: f64,
) -> Result<(Vec<Lip>, bool), LidError> {
    let mut regions = moved_in(rim, region, lid.gap)?;
    let mut left_out = false;
    if regions.len() > 1 {
        regions.retain(|region| {
            let small = region.face.area().is_none_or(|area| area < least);
            left_out |= small && is_wide(&region.face);
            !small
        });
    }
    let lips = regions
        .into_iter()
        .map(|outside| {
            let inside = moved_in(rim, &outside, lid.lip_thickness)?;
            let ring = ring(&outside, inside.iter()).map_err(|_| LidError::Kernel)?;
            let prism = ring.extrude_op(&vector(&(rim.normal * -lid.lip_height)));
            Ok(Lip {
                outside,
                inside,
                prism,
            })
        })
        .collect::<Result<_, LidError>>()?;
    Ok((lips, left_out))
}

/// Whether `face` is more than a sliver, which rounding or a post in a corner leaves.
fn is_wide(face: &Face) -> bool {
    let around: f64 = face.edges().filter_map(|edge| edge.length()).sum();
    face.area().is_some_and(|area| 2.0 * area > SLIVER * around)
}

/// What is left of `outline`, which lies on `rim`, with its edge moved inward by `distance`.
fn moved_in(rim: &Rim, outline: &Outline, distance: f64) -> Result<Vec<Outline>, LidError> {
    if distance < ON {
        return Ok(vec![Outline {
            face: outline.face.clone(),
            beside: outline.beside.clone(),
        }]);
    }
    // Moving a corner by exactly its radius fails beside a spline, so the second try leaves it an arc.
    let tries = [distance, distance * 0.999];
    let moved = tries.iter().find_map(|by| {
        let op = outline.face.offset_outline_op(-by);
        op.shape().ok().map(|moved| (op, moved))
    });
    let border = Shape::from_face(&outline.face).children();
    let nothing_left = || {
        if has_room(rim, outline, distance) {
            LidError::Kernel
        } else {
            LidError::TooNarrow
        }
    };
    let Some((op, moved)) = moved else {
        return Err(nothing_left());
    };
    // The kernel turns an outline moved past its middle inside out.
    let keeps_away = |face: &Face| {
        let mut cloud = Compound::builder();
        for p in edge_points(&Shape::from_face(face), 2.0) {
            cloud.add(&Shape::from_vertex(&Vertex::from_point(&kernel_point(&p))));
        }
        let cloud = cloud.build();
        border.iter().all(|wire| {
            cloud
                .distance(wire)
                .is_some_and(|d| d.value >= distance * WHOLE)
        })
    };
    let left: Vec<Outline> = moved
        .faces()
        .filter(keeps_away)
        .map(|face| {
            let beside = outline
                .beside
                .iter()
                .flat_map(|(edge, name)| {
                    let moved = op.generated(edge).into_iter();
                    moved.map(move |edge| (edge, name.clone()))
                })
                .filter(|(edge, _)| face_has_edge(&face, edge))
                .collect();
            Outline { face, beside }
        })
        .collect();
    if left.is_empty() {
        return Err(nothing_left());
    }
    Ok(left)
}

/// Whether some point `distance` inside the edge of `outline` is that far from all of it.
fn has_room(rim: &Rim, outline: &Outline, distance: f64) -> bool {
    let Some(wire) = outline.face.outer_wire() else {
        return false;
    };
    let border = Shape::from_wire(&wire);
    beside(
        &outline.face,
        &rim.normal,
        &wire,
        &[-distance],
        &Vector3::zeros(),
    )
    .into_iter()
    .map(|[x, y, z]| Point::new(x, y, z))
    .filter(|p| outline.face.contains_point(p))
    .any(|p| {
        border
            .distance(&Shape::from_vertex(&Vertex::from_point(&p)))
            .is_some_and(|d| d.value >= distance * WHOLE)
    })
}

/// The flat face between `outer` and `holes`.
fn ring<'a>(
    outer: &Outline,
    holes: impl Iterator<Item = &'a Outline>,
) -> Result<Face, OperationError> {
    let wire = |outline: &Outline| outline.face.outer_wire().ok_or(OperationError::Invalid);
    let holes: Vec<Wire> = holes.map(wire).collect::<Result<_, _>>()?;
    let holes: Vec<&Wire> = holes.iter().collect();
    Face::from_wires(&wire(outer)?, &holes).map_err(|_| OperationError::Invalid)
}

/// The solid of the plate over `plate` and `lips`, put together from its faces, and their names.
/// Joining them with a boolean takes seconds where an outline is a spline.
fn assembled(
    step: Uuid,
    rim: &Rim,
    plate: &Outline,
    lips: &[Lip],
    lid: &Lid,
) -> Result<(Shape, Claims), OperationError> {
    let mut claims: Claims = Vec::new();
    let mut claim = |part: LidPart, beside: Option<&TopoName>, face: Shape| {
        let name = TopoName {
            step,
            kind: SubshapeKind::Face,
            tag: NameTag::Lid { part },
            parents: std::iter::once(&rim.name).chain(beside).cloned().collect(),
        };
        claims.push((name, (), face));
    };
    let mut raised = |op: &ShapeOperation, part: LidPart, outline: &Outline| {
        for (edge, name) in &outline.beside {
            for side in op.generated(edge) {
                claim(part, Some(name), side);
            }
        }
    };
    let prism = plate
        .face
        .extrude_op(&vector(&(rim.normal * lid.thickness)));
    raised(&prism, LidPart::Side, plate);
    for lip in lips {
        raised(&lip.prism, LidPart::LipOutside, &lip.outside);
        for inside in &lip.inside {
            raised(&lip.prism, LidPart::LipInside, inside);
        }
    }
    let end = |op: &ShapeOperation| op.last_shape().ok_or(OperationError::Invalid);
    claim(LidPart::Top, None, end(&prism)?);
    let under = ring(plate, lips.iter().map(|lip| &lip.outside))?;
    claim(LidPart::Underside, None, Shape::from_face(&under));
    for lip in lips {
        claim(LidPart::LipEnd, None, end(&lip.prism)?);
        for inside in &lip.inside {
            claim(LidPart::Ceiling, None, Shape::from_face(&inside.face));
        }
    }
    let faces: Vec<Shape> = claims.iter().map(|(_, (), face)| face.clone()).collect();
    let made = Shape::solid_of_faces(&faces)?;
    if !made.is_valid() {
        return Err(OperationError::Invalid);
    }
    Ok((made, claims))
}

/// A copy of the area inside `wire`.
fn flat(wire: &Wire) -> Result<Face, OperationError> {
    let copy = Shape::from_wire(wire).deep_copy()?;
    let wire = copy.as_wire().ok_or(OperationError::Invalid)?;
    Face::from_wires(&wire, &[]).map_err(|_| OperationError::Invalid)
}

/// Points along `wire`, a loop of the flat `face`, moved off the face by each of `reaches` and by `up` times that.
fn beside(
    face: &Face,
    normal: &Vector3<f64>,
    wire: &Wire,
    reaches: &[f64],
    up: &Vector3<f64>,
) -> Vec<[f64; 3]> {
    let mut points = Vec::new();
    for edge in Shape::from_wire(wire).edges() {
        let Some(along) = edge.sample(7) else {
            continue;
        };
        let along: Vec<Point3<f64>> = along.iter().map(point3).collect();
        for i in [1, 3, 5] {
            let away = normal.cross(&(along[i + 1] - along[i - 1]));
            let Some(away) = away.try_normalize(1e-9) else {
                continue;
            };
            let on_face = face.contains_point(&kernel_point(&(along[i] + away * REACHES[0])));
            let away = if on_face { -away } else { away };
            for &reach in reaches {
                let p = along[i] + (away + up) * reach;
                points.push([p.x, p.y, p.z]);
            }
        }
    }
    points
}

/// Points along the edges of `shape`, about `spacing` apart.
fn edge_points(shape: &Shape, spacing: f64) -> Vec<Point3<f64>> {
    shape
        .edges()
        .filter_map(|edge| {
            let steps = (edge.length()? / spacing).ceil().clamp(4.0, 256.0);
            // Clamped above, so it fits.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            edge.sample(steps as usize + 1)
        })
        .flatten()
        .map(|p| point3(&p))
        .collect()
}

/// Whether the flat `face` lies on every side of its center but not in it, like a rim with a notch.
fn surrounds_its_center(face: &Face, normal: &Vector3<f64>) -> bool {
    let Some(center) = face
        .centroid()
        .filter(|center| !face.contains_point(center))
    else {
        return false;
    };
    let center = point3(&center);
    let around: Vec<Vector3<f64>> = edge_points(&Shape::from_face(face), 1.0)
        .iter()
        .filter_map(|p| (p - center).try_normalize(1e-9))
        .collect();
    let Some(&x) = around.first() else {
        return false;
    };
    let y = normal.cross(&x);
    // Eight directions, each with something close by, which an L leaves out between the ends of its arms.
    [x, x + y, y, y - x, -x, -x - y, -y, x - y]
        .iter()
        .all(|side| around.iter().any(|p| p.dot(&side.normalize()) > ALONG))
}

fn vector(v: &Vector3<f64>) -> Vector {
    Vector::new(v.x, v.y, v.z)
}

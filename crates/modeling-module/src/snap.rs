//! Frames of joint snaps, resolved against a part's names in the part's frame.

use crate::operation::pattern::WorldAxis;
use crate::topo::name::{GeometryKey, RefSelector, SubshapeKind, TopoRef};
use crate::topo::place::Side;
use crate::topo::registry::{is_bounded_by, NameRegistry};
use nalgebra::{Isometry3, Point3, Rotation3, Translation3, UnitQuaternion, Vector3};
use occara::shape::{Edge, Face, Shape};
use serde::{Deserialize, Serialize};

/// A point with a full frame on a part. References on an instance use its
/// source's names and frame.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SnapGeometry {
    /// Centroid of a planar face's outer loop, holes ignored, Z along its outward normal.
    FaceCenter(TopoRef),
    /// Center of a circular edge.
    CircleCenter(TopoRef),
    /// Middle of a cylindrical or conical face's axis, Z along the axis.
    CylinderAxis(TopoRef),
    /// The end of a cylindrical face at its closed circular edge `rim`, Z along the normal of
    /// the flat face across the rim, else along the axis away from the face.
    CylinderEnd { face: Box<TopoRef>, rim: TopoRef },
    /// Center of a spherical face, Z and X along the axes of its surface, Z reversed in a hollow
    /// one, so a ball faces its socket as both were drawn while their axes run the same way.
    SphereCenter(TopoRef),
    /// Middle of a straight edge, X into `on` across the edge.
    EdgeMidpoint(TopoRef),
    /// A vertex of `edge`, straight or curved, X into `on` across the edge.
    Vertex { vertex: Box<TopoRef>, edge: TopoRef },
    /// The part's origin, Z along one of its axes.
    Origin { axis: WorldAxis },
}

impl SnapGeometry {
    /// The snap with `f` applied to each subshape it names.
    #[must_use]
    pub fn map(&self, f: impl Fn(&TopoRef) -> TopoRef) -> Self {
        match self {
            Self::FaceCenter(r) => Self::FaceCenter(f(r)),
            Self::SphereCenter(r) => Self::SphereCenter(f(r)),
            Self::CircleCenter(r) => Self::CircleCenter(f(r)),
            Self::CylinderAxis(r) => Self::CylinderAxis(f(r)),
            Self::EdgeMidpoint(r) => Self::EdgeMidpoint(f(r)),
            Self::CylinderEnd { face, rim } => Self::CylinderEnd {
                face: Box::new(f(face)),
                rim: f(rim),
            },
            Self::Vertex { vertex, edge } => Self::Vertex {
                vertex: Box::new(f(vertex)),
                edge: f(edge),
            },
            Self::Origin { axis } => Self::Origin { axis: *axis },
        }
    }

    /// Where on its part the snap sits, as pick fields name it.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::FaceCenter(_) => "face center",
            Self::SphereCenter(_) => "sphere center",
            Self::CircleCenter(_) => "circle center",
            Self::EdgeMidpoint(_) => "edge midpoint",
            Self::CylinderAxis(_) => "cylinder axis",
            Self::CylinderEnd { .. } => "cylinder end",
            Self::Vertex { .. } => "corner",
            Self::Origin { .. } => "origin",
        }
    }

    /// The subshapes the snap names on its part.
    #[must_use]
    pub fn references(&self) -> Vec<&TopoRef> {
        match self {
            Self::FaceCenter(r)
            | Self::CircleCenter(r)
            | Self::CylinderAxis(r)
            | Self::SphereCenter(r)
            | Self::EdgeMidpoint(r) => {
                vec![r]
            }
            Self::CylinderEnd { face, rim } => vec![&**face, rim],
            Self::Vertex { vertex, edge } => vec![&**vertex, edge],
            Self::Origin { .. } => vec![],
        }
    }

    /// The same references as [`SnapGeometry::references`], mutable.
    pub(crate) fn references_mut(&mut self) -> Vec<&mut TopoRef> {
        match self {
            Self::FaceCenter(r)
            | Self::SphereCenter(r)
            | Self::CircleCenter(r)
            | Self::CylinderAxis(r)
            | Self::EdgeMidpoint(r) => vec![r],
            Self::CylinderEnd { face, rim } => vec![&mut **face, rim],
            Self::Vertex { vertex, edge } => vec![&mut **vertex, edge],
            Self::Origin { .. } => vec![],
        }
    }

    /// `own`, the snap's frame in the frame of the part it lies on, with what [`frame_at`] reads from
    /// the axes of the assembly placing that part read from the part's own.
    pub(crate) fn frame_on_part(&self, own: Isometry3<f64>) -> Isometry3<f64> {
        let origin = Point3::from(own.translation.vector);
        let z = own.rotation * Vector3::z();
        match self {
            Self::FaceCenter(_) | Self::CircleCenter(_) | Self::CylinderEnd { .. } => {
                frame(origin, z)
            }
            Self::CylinderAxis(_) => frame(origin, upward(z)),
            Self::SphereCenter(_)
            | Self::EdgeMidpoint(_)
            | Self::Vertex { .. }
            | Self::Origin { .. } => own,
        }
    }
}

/// The subshapes a snap uses. Two it names that were found in several pieces are the first ones
/// that touch, each in the order of [`NameRegistry::resolve_pieces`], the nearest one first.
#[derive(Clone, Copy, Default)]
struct Used<'a> {
    face: Option<&'a Shape>,
    edge: Option<&'a Shape>,
    vertex: Option<&'a Shape>,
    /// The face between `edge` and `face` when a rounding took the edge the snap names.
    rounding: Option<&'a Shape>,
}

impl<'a> Used<'a> {
    /// What the snap `at`, picked from the face `on`, uses of the part `names` names.
    fn of(names: &'a NameRegistry, at: &SnapGeometry, on: Option<&TopoRef>) -> Self {
        let pieces = |r: &TopoRef| names.resolve_pieces(r);
        let meeting = |part: &TopoRef, whole: Option<&TopoRef>| {
            let placed = |r: &TopoRef| matches!(r.selector, RefSelector::Near(_));
            // One saved without its place keeps what it was repaired to, also when that is apart.
            let apart = !placed(part) && !whole.is_some_and(placed);
            meeting(&pieces(part), &whole.map_or_default(pieces), apart)
        };
        let along = |edge: &TopoRef, face: Option<&TopoRef>| {
            let Some(rim) = names.rounded_rim(edge) else {
                let (edge, face) = meeting(edge, face);
                return Self {
                    face,
                    edge,
                    ..Self::default()
                };
            };
            let faces = face.map_or_default(pieces);
            let beside = |face: &&&Shape| {
                let mut edges = rim.face.edges().map(|e| Shape::from_edge(&e));
                is_bounded_by(face, rim.circle) || edges.any(|e| is_bounded_by(face, &e))
            };
            let met = faces.iter().find(beside);
            Self {
                face: met.or_else(|| faces.first()).copied(),
                edge: (met.is_some() || faces.is_empty()).then_some(rim.circle),
                vertex: None,
                rounding: Some(rim.face),
            }
        };
        match at {
            SnapGeometry::FaceCenter(r)
            | SnapGeometry::SphereCenter(r)
            | SnapGeometry::CylinderAxis(r) => Self {
                face: pieces(r).first().copied(),
                ..Self::default()
            },
            SnapGeometry::CircleCenter(r) | SnapGeometry::EdgeMidpoint(r) => along(r, on),
            SnapGeometry::CylinderEnd { face, rim } => moved_end(names, face, rim).map_or_else(
                || along(rim, Some(face)),
                |(rim, wall)| Self {
                    face: Some(wall),
                    edge: Some(rim),
                    ..Self::default()
                },
            ),
            SnapGeometry::Vertex { vertex, edge } => {
                let (vertex, edge) = meeting(vertex, Some(edge));
                let on = on.map_or_default(pieces);
                let (_, face) = self::meeting(edge.as_slice(), &on, true);
                Self {
                    face,
                    edge,
                    vertex,
                    rounding: None,
                }
            }
            SnapGeometry::Origin { .. } => Self::default(),
        }
    }

    const fn of_kind(&self, kind: SubshapeKind) -> Option<&'a Shape> {
        match kind {
            SubshapeKind::Face => self.face,
            // The name of the rounded one follows it, that of the new circle would lose the wall.
            SubshapeKind::Edge if self.rounding.is_some() => None,
            SubshapeKind::Edge => self.edge,
            SubshapeKind::Vertex => self.vertex,
        }
    }
}

/// The first of `parts` that bounds one of `wholes` and that one. When none does, only the first
/// whole, and the first part too when they may lie `apart` or one of the two is gone.
fn meeting<'a>(
    parts: &[&'a Shape],
    wholes: &[&'a Shape],
    apart: bool,
) -> (Option<&'a Shape>, Option<&'a Shape>) {
    let bounds = |part: &Shape, whole: &Shape| {
        if part.as_vertex().is_some() {
            whole
                .vertices()
                .any(|v| Shape::from_vertex(&v).is_same(part))
        } else {
            is_bounded_by(whole, part)
        }
    };
    let pairs = parts
        .iter()
        .flat_map(|p| wholes.iter().map(move |w| (*p, *w)));
    let mut touching = pairs.filter(|(part, whole)| bounds(part, whole));
    touching.next().map_or_else(
        || {
            let part = parts.first().filter(|_| apart || wholes.is_empty());
            (part.copied(), wholes.first().copied())
        },
        |(part, whole)| (Some(part), Some(whole)),
    )
}

/// How far apart two axes may be to count as one, in mm and as the sine of their angle.
const ON_AXIS: f64 = 1e-6;

/// A whole circle ending a cylinder, and the wall it ends.
type WallEnd<'a> = (&'a Shape, &'a Shape);

/// The line a cylinder runs along, toward the end a snap sits on.
struct Along {
    through: Point3<f64>,
    out: Vector3<f64>,
}

impl Along {
    fn holds(&self, axis: &occara::geom::Axis) -> bool {
        let apart = point(&axis.location()) - self.through;
        vector(&axis.direction()).cross(&self.out).norm() < ON_AXIS
            && apart.cross(&self.out).norm() < ON_AXIS
    }

    /// The whole circles of its radius ending the cylinder `wall` on this line past `from`.
    fn ends(&self, wall: &Face, from: Point3<f64>) -> Vec<Edge> {
        if !wall.revolution_axis().is_some_and(|axis| self.holds(&axis)) {
            return Vec::new();
        }
        let past = |axis: occara::geom::Axis| {
            self.holds(&axis) && (point(&axis.location()) - from).dot(&self.out) > ON_AXIS
        };
        wall.edges()
            .filter(|edge| is_rim(edge, wall) && edge.circle_axis().is_some_and(past))
            .collect()
    }
}

/// Where the wall of the cylinder `face` ends now on the side its picked `rim` lay on, `None`
/// while that is still at `rim` or a rounding left a circle in its place.
///
/// Drawing the faces around a hole out or in or cutting its rim away makes the same wall end at a rim
/// of another name. Where the kernel left the longer wall in pieces, `rim` lies between two of
/// them, which only a pick knowing its place tells from one that lay there before.
fn moved_end<'a>(names: &'a NameRegistry, face: &TopoRef, rim: &TopoRef) -> Option<WallEnd<'a>> {
    if names.is_gone(face) || names.rounded_rim(rim).is_some() {
        return None;
    }
    let GeometryKey::Cylinder { axis, .. } = face.fingerprint.geometry else {
        return None;
    };
    let away = Vector3::from(rim.fingerprint.centroid) - Vector3::from(face.fingerprint.centroid);
    let side = Vector3::from(axis).dot(&away);
    if side.abs() < ON_AXIS {
        return None;
    }
    let (rims, walls) = (names.resolve_pieces(rim), names.resolve_pieces(face));
    let along = Along {
        through: point(&walls.first()?.as_face()?.revolution_axis()?.location()),
        out: Vector3::from(axis) * side.signum(),
    };
    let picked_sides = match &rim.selector {
        RefSelector::Near(place) => place.sides.as_slice(),
        _ => &[],
    };
    let (start, is_moved) = match meeting(&rims, &walls, false) {
        (Some(rim), Some(wall)) => {
            // Something else than a wall lay across it.
            let ended = picked_sides.iter().filter(|s| is_wall(s)).count() == 1;
            (ended.then_some((rim, wall))?, false)
        }
        _ if names.is_gone(rim) => (only_end(names, face, &along)?, true),
        _ => return None,
    };
    let end = last_end(names, start, &along)?;
    let was_open = is_open(picked_sides, &rim.fingerprint.geometry, &along.out);
    let (_, found) = names.live_of(end.0)?;
    let is_alike = is_open(&names.sides_at(end.0), &found.geometry, &along.out) == was_open;
    ((is_moved || !end.0.is_same(start.0)) && is_alike).then_some(end)
}

/// The only end `along` its axis the pieces of the cylinder `face` have.
fn only_end<'a>(names: &'a NameRegistry, face: &TopoRef, along: &Along) -> Option<WallEnd<'a>> {
    let pieces = names.resolve_or_twins(&face.name).into_iter();
    let ends: Vec<(Edge, &Shape)> = pieces
        .filter_map(|piece| Some((piece.shape.as_face()?, piece)))
        .flat_map(|(wall, piece)| {
            let ends = along.ends(&wall, piece.fingerprint.centroid.into());
            ends.into_iter().map(|end| (end, &piece.shape))
        })
        .collect();
    let [(end, wall)] = ends.as_slice() else {
        return None;
    };
    Some((names.held(&Shape::from_edge(end))?, *wall))
}

/// `end` or, where walls of the same radius go on past it, the end of the last one. `None` when
/// that one has no whole end.
fn last_end<'a>(
    names: &'a NameRegistry,
    mut end: WallEnd<'a>,
    along: &Along,
) -> Option<WallEnd<'a>> {
    loop {
        let (rim, wall) = (end.0.as_edge()?, end.1.as_face()?);
        let at = point(&rim.circle_axis()?.location());
        let boss = wall.cylinder_span()?.boss;
        let goes_on = |next: &&Face| {
            !Shape::from_face(next).is_same(end.1)
                && next
                    .revolution_axis()
                    .is_some_and(|axis| along.holds(&axis))
                && is_rim(&rim, next)
                && next.cylinder_span().is_some_and(|span| span.boss == boss)
        };
        let Some(next) = names.faces_at(end.0).find(goes_on) else {
            return Some(end);
        };
        let [further] = <[Edge; 1]>::try_from(along.ends(next, at)).ok()?;
        end = (
            names.held(&Shape::from_edge(&further))?,
            names.held(&Shape::from_face(next))?,
        );
    }
}

/// Whether the face on `side` of a rim is a wall along the axis.
fn is_wall(side: &Side) -> bool {
    side.normal[1].abs() > 1.0 - 1e-9
}

/// Whether `edge` closes the cylinder `wall` with a full circle of its radius.
fn is_rim(edge: &Edge, wall: &Face) -> bool {
    let closed = (edge.endpoints())
        .is_some_and(|(a, b)| Shape::from_vertex(&a).is_same(&Shape::from_vertex(&b)));
    let radii = edge.circle_radius().zip(wall.cylinder_radius());
    closed && radii.is_some_and(|(a, b)| (a - b).abs() < ON_AXIS)
}

/// Whether no flat face among the `sides` of a rim measured as `geometry` closes its cylinder,
/// which the rim ends toward `out`.
fn is_open(sides: &[Side], geometry: &GeometryKey, out: &Vector3<f64>) -> bool {
    let GeometryKey::Circle { axis, .. } = geometry else {
        return true;
    };
    let turn = Vector3::from(*axis).dot(out);
    !sides.iter().any(|side| side.normal[0] * turn < -1.0 + 1e-9)
}

/// Whether the snap `at` lies on a cylinder that ends elsewhere than at the picked rim now.
#[must_use]
pub fn found_on_wall(names: &NameRegistry, at: &SnapGeometry) -> bool {
    match at {
        SnapGeometry::CylinderEnd { face, rim } => moved_end(names, face, rim).is_some(),
        _ => false,
    }
}

/// The snap `at`, picked from the face `on`, with a new name for each subshape the part `shape`
/// repaired, so it names what it uses.
#[must_use]
pub fn settled(
    names: &NameRegistry,
    shape: &Shape,
    at: &SnapGeometry,
    on: Option<&TopoRef>,
) -> (SnapGeometry, Option<TopoRef>) {
    let used = Used::of(names, at, on);
    let settle = |r: &TopoRef| {
        let found = used.of_kind(r.name.kind).filter(|sub| {
            let resolved = names.resolve_pieces(r);
            names.is_gone(r) || resolved.iter().all(|other| !other.is_same(sub))
        });
        let renamed = found.and_then(|sub| names.reference(sub, shape));
        renamed.unwrap_or_else(|| r.clone())
    };
    (at.map(settle), on.map(settle))
}

/// The snap `at`, picked from the face `on`, with what it uses named and placed as the part
/// `shape` has it now, so a later repair holds to where it lies.
#[must_use]
pub fn picked_in(
    names: &NameRegistry,
    shape: &Shape,
    at: &SnapGeometry,
    on: Option<&TopoRef>,
) -> (SnapGeometry, Option<TopoRef>) {
    let used = Used::of(names, at, on);
    let around = names.neighbors(shape);
    let pick = |r: &TopoRef| {
        used.of_kind(r.name.kind)
            .and_then(|sub| Some(around.placed(around.reference(sub)?, sub)))
            .unwrap_or_else(|| r.clone())
    };
    (at.map(pick), on.map(pick))
}

/// Why a snap has no frame.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, thiserror::Error,
)]
pub enum SnapError {
    #[error("The face this joint used is no longer in the part. Pick the snap again.")]
    FaceGone,
    #[error("The edge this joint used is no longer in the part. Pick the snap again.")]
    EdgeGone,
    #[error("The vertex this joint used is no longer in the part. Pick the snap again.")]
    VertexGone,
    #[error("A face snap needs a flat face. Pick another snap.")]
    NotPlanar,
    #[error("A circle snap needs a circular edge. Pick another snap.")]
    NotCircular,
    #[error("An axis snap needs a cylindrical or conical face. Pick another snap.")]
    NotCylindrical,
    #[error("A cylinder end needs a cylindrical face. Pick another snap.")]
    NotCylinder,
    #[error("A sphere center needs a spherical face. Pick another snap.")]
    NotSpherical,
    #[error("An edge snap needs a straight edge. Pick another snap.")]
    NotStraight,
    #[error("An edge snap needs the face it was picked on. Pick the snap again.")]
    NoFace,
    #[error("The edge this joint used no longer touches its face. Pick the snap again.")]
    NotTouching,
    #[error("The face this joint used has no direction at the snap. Pick another snap.")]
    NoNormal,
}

/// A frame at `origin` with Z along `z` and X along `x`, which must be across `z`.
fn frame_from(origin: Point3<f64>, z: Vector3<f64>, x: Vector3<f64>) -> Isometry3<f64> {
    let (z, x) = (z.normalize(), x.normalize());
    let rotation = Rotation3::from_basis_unchecked(&[x, z.cross(&x), z]);
    Isometry3::from_parts(
        Translation3::from(origin.coords),
        UnitQuaternion::from_rotation_matrix(&rotation),
    )
}

/// A frame at `origin` with Z along `z` and X along the part's X axis laid across it.
fn frame(origin: Point3<f64>, z: Vector3<f64>) -> Isometry3<f64> {
    let z = z.normalize();
    frame_from(origin, z, across(z))
}

/// The part's X axis laid across the unit vector `z`, its Y axis where `z` runs close to X.
pub(crate) fn across(z: Vector3<f64>) -> Vector3<f64> {
    let reference = if z.x.abs() > 0.9 {
        Vector3::y()
    } else {
        Vector3::x()
    };
    reference - z * reference.dot(&z)
}

fn point(p: &occara::geom::Point) -> Point3<f64> {
    Point3::new(p.x(), p.y(), p.z())
}

fn vector(d: &occara::geom::Direction) -> Vector3<f64> {
    let (x, y, z) = d.get_components();
    Vector3::new(x, y, z)
}

/// `direction` turned to the part's +Z side, else +Y, else +X, so how the kernel built a curve or surface never flips it.
pub(crate) fn upward(direction: Vector3<f64>) -> Vector3<f64> {
    let leading = [direction.z, direction.y, direction.x]
        .into_iter()
        .find(|c| c.abs() > 1e-9)
        .unwrap_or(1.0);
    direction * leading.signum()
}

/// Which normal of a planar face a reference to it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceNormal {
    /// The plane's axis turned by the face's orientation, into the material on a left-handed
    /// plane, which references saved before [`FaceNormal::Outward`] read.
    Axis,
    /// Out of the material.
    Outward,
}

impl FaceNormal {
    /// [`FaceNormal::Outward`] for a reference marked `oriented`, else [`FaceNormal::Axis`].
    #[must_use]
    pub const fn new(oriented: bool) -> Self {
        if oriented {
            Self::Outward
        } else {
            Self::Axis
        }
    }

    /// The normal of the planar `face`, `None` for curved faces.
    #[must_use]
    pub fn of(self, face: &Face) -> Option<Vector3<f64>> {
        let plane = face.surface().as_plane()?;
        let normal = match self {
            Self::Axis => plane.axis(),
            Self::Outward => plane.surface_normal(),
        };
        Some(vector(&normal) * if face.is_reversed() { -1.0 } else { 1.0 })
    }
}

/// The centroid of the area inside a planar face's outer loop, so holes never move it.
#[must_use]
pub fn face_center(face: &Face) -> Option<Point3<f64>> {
    Some(point(&face.outer_centroid()?))
}

/// Where a cylinder ends at one of its rims.
struct RimEnd {
    at: Point3<f64>,
    /// Out of the material.
    out: Vector3<f64>,
    /// `out` is the normal of a flat face across the rim.
    flat: bool,
    /// `out` points away from the cylinder, so no face closes it there.
    open: bool,
    boss: bool,
}

/// The end of the cylindrical `face` at its circular edge `rim`.
fn rim_end(
    shape: &Shape,
    face: &Face,
    rim: &Edge,
    is_rounded: bool,
    normal: FaceNormal,
) -> Result<RimEnd, SnapError> {
    let span = face.cylinder_span().ok_or(SnapError::NotCylinder)?;
    let at = point(&rim.circle_axis().ok_or(SnapError::NotCircular)?.location());
    let own = Shape::from_edge(rim);
    let bounds = |f: &Face| f.edges().any(|e| Shape::from_edge(&e).is_same(&own));
    if !is_rounded && !bounds(face) {
        return Err(SnapError::NotTouching);
    }
    let (start, end) = (Point3::from(span.start), Point3::from(span.end));
    let away = at - (start + (end - start) / 2.0);
    let itself = Shape::from_face(face);
    let flat = shape
        .faces()
        .filter(|f| !Shape::from_face(f).is_same(&itself) && bounds(f))
        .find_map(|f| normal.of(&f))
        .filter(|normal| normal.dot(&away.normalize()).abs() > 1.0 - 1e-9);
    let out = flat.unwrap_or(away);
    Ok(RimEnd {
        at,
        out,
        flat: flat.is_some(),
        open: out.dot(&away) > 0.0,
        boss: span.boss,
    })
}

/// How much wider than its hole, relative to the hole's radius, a boss may be and still seat.
pub const FIT_TOLERANCE: f64 = 1e-6;

/// An open end of a cylinder a cylinder end snap sits on, see [`open_cylinder_end`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpenEnd {
    /// The material lies inside the cylinder, a pin rather than a hole.
    pub boss: bool,
    pub radius: f64,
}

impl OpenEnd {
    /// Whether one of the two ends is a boss and the other a hole at least as wide, so the boss
    /// seats in the hole. Saved joints and saved Aligns both land by this rule.
    #[must_use]
    pub fn seats(self, other: Self) -> bool {
        let (boss, hole) = match (self.boss, other.boss) {
            (true, false) => (self, other),
            (false, true) => (other, self),
            _ => return false,
        };
        boss.radius <= hole.radius * (1.0 + FIT_TOLERANCE)
    }
}

/// What a dialog says beside Flip about two picks with a cylinder end among them.
#[must_use]
pub const fn seat_note(seated: bool) -> &'static str {
    if seated {
        "Seated in the hole"
    } else {
        "Not seated in a hole"
    }
}

/// The open end a cylinder end snap `at` sits on, `None` for other snaps, a closed end or one
/// that doesn't resolve.
#[must_use]
pub fn open_cylinder_end(
    names: &NameRegistry,
    shape: &Shape,
    at: &SnapGeometry,
    normal: FaceNormal,
) -> Option<OpenEnd> {
    if !matches!(at, SnapGeometry::CylinderEnd { .. }) {
        return None;
    }
    let used = Used::of(names, at, None);
    let face = face_in(shape, used.face).ok()?;
    let rim = used.edge.and_then(Shape::as_edge)?;
    let end = rim_end(shape, &face, &rim, used.rounding.is_some(), normal).ok()?;
    end.open.then_some(OpenEnd {
        boss: end.boss,
        radius: face.cylinder_radius()?,
    })
}

/// The middle of the axis `faces` share, and its direction, `None` without faces or for ones that have no axis.
#[must_use]
pub fn axis_around(faces: &[Face]) -> Option<(Point3<f64>, Vector3<f64>)> {
    let first = faces.first()?;
    let axis = first.revolution_axis()?;
    let (at, along) = (point(&axis.location()), vector(&axis.direction()));
    if faces.len() == 1 {
        return Some((at, along));
    }
    let spans = faces.iter().filter_map(Face::cylinder_span);
    let ends = spans.flat_map(|span| [span.start, span.end].map(Point3::from));
    let (low, high) = ends
        .map(|end| (end - at).dot(&along))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), end| {
            (low.min(end), high.max(end))
        });
    Some((at + along * f64::midpoint(low, high), along))
}

/// Whether the sphere center snap `at` sits in a ball rather than a socket, with Z of its frame in
/// the part. `None` for other snaps or one that doesn't resolve.
#[must_use]
pub fn snapped_sphere(
    names: &NameRegistry,
    shape: &Shape,
    at: &SnapGeometry,
) -> Option<(bool, Vector3<f64>)> {
    let SnapGeometry::SphereCenter(_) = at else {
        return None;
    };
    let face = face_in(shape, Used::of(names, at, None).face).ok()?;
    let boss = face.sphere_axes()?.boss;
    let frame = frame_at(names, shape, at, None, FaceNormal::Outward).ok()?;
    Some((boss, frame * Vector3::z()))
}

/// The face `found` of `shape`, oriented as the part uses it.
fn face_in(shape: &Shape, found: Option<&Shape>) -> Result<Face, SnapError> {
    let found = found.ok_or(SnapError::FaceGone)?;
    shape
        .faces()
        .find(|f| Shape::from_face(f).is_same(found))
        .ok_or(SnapError::FaceGone)
}

/// A cylindrical or conical face with the line through its middle.
struct RoundWall {
    face: Face,
    middle: Point3<f64>,
    along: Vector3<f64>,
}

impl RoundWall {
    fn of(names: &NameRegistry, shape: &Shape, reference: &TopoRef) -> Result<Self, SnapError> {
        let found = names.resolve_pieces(reference).first().copied();
        Self::around(face_in(shape, found)?)
    }

    fn around(face: Face) -> Result<Self, SnapError> {
        let axis = face.revolution_axis().ok_or(SnapError::NotCylindrical)?;
        Ok(Self {
            middle: point(&axis.location()),
            along: vector(&axis.direction()),
            face,
        })
    }

    /// The edges running around the wall, without its seam and other lines along it.
    fn rims(&self) -> impl Iterator<Item = Shape> + '_ {
        self.face
            .edges()
            .filter(|edge| !edge.is_line() && !self.face.is_seam(edge))
            .map(|edge| Shape::from_edge(&edge))
    }

    /// The side of the middle `other` lies on, 1.0 along the kernel's axis and -1.0 against it: a
    /// rim, or a face by the rims it shares with the wall, else by where its plane meets the axis.
    /// `None` when that is no single side.
    fn side_of(&self, other: &Shape) -> Option<f64> {
        let side = |t: f64| (t.abs() > 1e-6).then(|| t.signum());
        let rim_side = |rim: &Shape| {
            let center = point(&rim.as_edge()?.centroid()?);
            side((center - self.middle).dot(&self.along))
        };
        let Some(face) = other.as_face() else {
            return rim_side(other);
        };
        let shared = |rim: &Shape| face.edges().any(|e| Shape::from_edge(&e).is_same(rim));
        let mut sides = self.rims().filter(shared).filter_map(|rim| rim_side(&rim));
        if let Some(first) = sides.next() {
            return sides.all(|s| s * first > 0.0).then_some(first);
        }
        let normal = FaceNormal::Outward.of(&face)?;
        let slope = normal.dot(&self.along);
        let ahead = (face_center(&face)? - self.middle).dot(&normal);
        (slope.abs() > 0.1).then(|| side(ahead / slope)).flatten()
    }
}

/// What the axis of the round face `reference` points to in an Align: the face across one of its
/// rims, or the rim where one face lies across both. An older face goes first, since how a wall is
/// made changes the faces and edges of its own step, then an open end, then the kernel's direction.
pub(crate) fn axis_end(
    names: &NameRegistry,
    shape: &Shape,
    reference: &TopoRef,
) -> Option<TopoRef> {
    let wall = RoundWall::of(names, shape, reference).ok()?;
    let itself = Shape::from_face(&wall.face);
    let age = |r: &TopoRef| {
        names
            .entries()
            .iter()
            .position(|(name, _)| **name == r.name)
    };
    let own_age = age(reference);
    wall.rims()
        .filter_map(|rim| {
            let across = shape.faces().find(|f| {
                !Shape::from_face(f).is_same(&itself)
                    && f.edges().any(|e| Shape::from_edge(&e).is_same(&rim))
            })?;
            let face = Shape::from_face(&across);
            let (end, side) = match wall.side_of(&face) {
                Some(side) => (face, side),
                None => (rim.clone(), wall.side_of(&rim)?),
            };
            let end = names.reference(&end, shape)?;
            let older = end.name.step != reference.name.step && age(&end) < own_age;
            let closed = FaceNormal::Outward
                .of(&across)
                .is_some_and(|out| out.dot(&wall.along) * side < 0.0);
            Some(((!older, closed, side < 0.0), end))
        })
        .min_by(|(a, x), (b, y)| a.cmp(b).then_with(|| x.name.cmp(&y.name)))
        .map(|(_, end)| end)
}

/// The frame of a [`SnapGeometry::CylinderAxis`] in an Align, Z toward `end` from [`axis_end`],
/// and whether `end` is gone. Without it Z runs as the kernel's axis, which turns with the body
/// but also when its wall is made another way.
///
/// # Errors
/// Returns [`SnapError`] when the face is gone or not round.
pub(crate) fn body_axis_frame(
    names: &NameRegistry,
    shape: &Shape,
    reference: &TopoRef,
    end: Option<&TopoRef>,
) -> Result<(Isometry3<f64>, bool), SnapError> {
    let wall = RoundWall::of(names, shape, reference)?;
    let side = end.map(|end| wall.side_of(names.resolve_single(end)?));
    let z = wall.along * side.flatten().unwrap_or(1.0);
    Ok((frame(wall.middle, z), side == Some(None)))
}

/// The frame of a snap on the straight edge `edge` at `origin`, Z out of
/// `face` there and X across the edge into `face`.
fn across_edge(
    edge: &Edge,
    face: impl FnOnce() -> Result<Face, SnapError>,
    origin: impl FnOnce([Point3<f64>; 2]) -> Result<Point3<f64>, SnapError>,
) -> Result<Isometry3<f64>, SnapError> {
    if !edge.is_line() {
        return Err(SnapError::NotStraight);
    }
    let face = face()?;
    let (start, end) = face.edge_ends(edge).ok_or(SnapError::NotTouching)?;
    let ends = [Point3::from(start), Point3::from(end)];
    let origin = origin(ends)?;
    let at = occara::geom::Point::new(origin.x, origin.y, origin.z);
    let z = vector(&face.normal_at(&at).ok_or(SnapError::NoNormal)?);
    let into = z.cross(&(ends[1] - ends[0]));
    Ok(frame_from(origin, z, into))
}

/// The flat face normal at the circle `edge`: of the face it was `picked` from when it is flat,
/// else of the first flat face the edge bounds.
fn circle_normal(
    shape: &Shape,
    edge: &Edge,
    picked: Option<&Face>,
    normal: FaceNormal,
) -> Option<Vector3<f64>> {
    let own = Shape::from_edge(edge);
    picked.and_then(|face| normal.of(face)).or_else(|| {
        shape
            .faces()
            .filter(|f| f.edges().any(|e| Shape::from_edge(&e).is_same(&own)))
            .find_map(|f| normal.of(&f))
    })
}

/// The way out of the material at the flat face a face, circle or cylinder end snap sits on.
///
/// It is in the part's frame, whatever normal the [`frame_at`] of the snap reads. `None` for
/// other snaps, and where no flat face is or `at` doesn't resolve.
#[must_use]
pub fn way_out(
    names: &NameRegistry,
    shape: &Shape,
    at: &SnapGeometry,
    on: Option<&TopoRef>,
) -> Option<Vector3<f64>> {
    let normal = FaceNormal::Outward;
    let used = Used::of(names, at, on);
    let face = || face_in(shape, used.face).ok();
    let edge = || used.edge.and_then(Shape::as_edge);
    match at {
        SnapGeometry::FaceCenter(_) => normal.of(&face()?),
        SnapGeometry::CircleCenter(_) => {
            let picked = match on {
                Some(_) => Some(face()?),
                None => None,
            };
            circle_normal(shape, &edge()?, picked.as_ref(), normal)
        }
        SnapGeometry::CylinderEnd { .. } => {
            let is_rounded = used.rounding.is_some();
            let end = rim_end(shape, &face()?, &edge()?, is_rounded, normal).ok()?;
            end.flat.then_some(end.out)
        }
        SnapGeometry::CylinderAxis(_)
        | SnapGeometry::SphereCenter(_)
        | SnapGeometry::EdgeMidpoint(_)
        | SnapGeometry::Vertex { .. }
        | SnapGeometry::Origin { .. } => None,
    }
}

/// The frame at `at` on the part `shape`, named by `names`, in the part's
/// frame. `on` is the face an edge, vertex or circle snap was picked from, and `face_normal`
/// the normal its planar faces read.
///
/// # Errors
/// Returns [`SnapError`] when the geometry is gone or has the wrong shape.
pub fn frame_at(
    names: &NameRegistry,
    shape: &Shape,
    at: &SnapGeometry,
    on: Option<&TopoRef>,
    face_normal: FaceNormal,
) -> Result<Isometry3<f64>, SnapError> {
    let used = Used::of(names, at, on);
    let face = || face_in(shape, used.face);
    let edge = || {
        used.edge
            .and_then(Shape::as_edge)
            .ok_or(SnapError::EdgeGone)
    };
    let picked_from = || on.ok_or(SnapError::NoFace).and_then(|_| face());
    match at {
        SnapGeometry::FaceCenter(_) => {
            let face = face()?;
            let normal = face_normal.of(&face).ok_or(SnapError::NotPlanar)?;
            Ok(frame(
                face_center(&face).ok_or(SnapError::FaceGone)?,
                normal,
            ))
        }
        SnapGeometry::CircleCenter(_) => {
            let edge = edge()?;
            let axis = edge.circle_axis().ok_or(SnapError::NotCircular)?;
            let picked = on.map(|_| face()).transpose()?;
            let normal = circle_normal(shape, &edge, picked.as_ref(), face_normal)
                .unwrap_or_else(|| vector(&axis.direction()));
            Ok(frame(point(&axis.location()), normal))
        }
        SnapGeometry::CylinderAxis(reference) => {
            let faces = names.faces_around_axis(reference);
            let gone = |face: &Face| {
                let face = Shape::from_face(face);
                shape.faces().all(|f| !Shape::from_face(&f).is_same(&face))
            };
            if faces.first().is_none_or(gone) {
                return Err(SnapError::FaceGone);
            }
            let (at, along) = axis_around(&faces).ok_or(SnapError::NotCylindrical)?;
            Ok(frame(at, upward(along)))
        }
        SnapGeometry::CylinderEnd { .. } => {
            let is_rounded = used.rounding.is_some();
            let end = rim_end(shape, &face()?, &edge()?, is_rounded, face_normal)?;
            Ok(frame(end.at, end.out))
        }
        SnapGeometry::SphereCenter(_) => {
            let axes = face()?.sphere_axes().ok_or(SnapError::NotSpherical)?;
            let z = Vector3::from(axes.z) * if axes.boss { 1.0 } else { -1.0 };
            Ok(frame_from(axes.center.into(), z, axes.x.into()))
        }
        SnapGeometry::EdgeMidpoint(_) => {
            across_edge(&edge()?, picked_from, |[a, b]| Ok(a + (b - a) / 2.0))
        }
        SnapGeometry::Vertex { .. } => {
            let vertex = || {
                used.vertex
                    .and_then(Shape::as_vertex)
                    .ok_or(SnapError::VertexGone)
            };
            let curve = edge()?;
            if curve.is_line() {
                return across_edge(&curve, picked_from, |_| Ok(point(&vertex()?.point())));
            }
            let vertex = vertex()?;
            let face = picked_from()?;
            let along = face
                .edge_tangent(&curve, &vertex)
                .ok_or(SnapError::NotTouching)?;
            let z = vector(&face.normal_at(&vertex.point()).ok_or(SnapError::NoNormal)?);
            Ok(frame_from(
                point(&vertex.point()),
                z,
                z.cross(&Vector3::from(along)),
            ))
        }
        SnapGeometry::Origin { axis } => Ok(frame(Point3::origin(), axis.direction())),
    }
}

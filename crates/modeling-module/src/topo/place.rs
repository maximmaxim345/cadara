//! Where a picked subshape lay, which a repair of a lost pick holds to.

use super::name::{Fingerprint, GeometryKey, SubshapeKind};
use super::registry::{LiveSubshape, REPAIR_COS_ANGLE};
use nalgebra::{Isometry3, Point3, Vector3};
use occara::shape::{Edge, Face, Shape, Vertex};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};

/// The box around a picked subshape and how the faces at it lay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// The faces an edge lay between, or which side of a cylinder a face was. Empty for other
    /// subshapes and where the kernel could not tell.
    pub sides: Vec<Side>,
    /// From the axis to the centroid of an arc or a cylinder that does not close, or out of the
    /// material at the middle of another curved face. In space, none for all else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bulge: Option<[f64; 3]>,
    /// Whether it was a whole circle, which is then found around its axis by one of its two
    /// neighbors. False for picks saved before it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole_circle: bool,
}

/// How a face lies at a picked edge, along and across the axis of a circle and in space for other curves.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Side {
    /// Out of the material.
    pub normal: [f64; 3],
    /// From the edge into the face, zero for the face itself.
    pub inward: [f64; 3],
}

/// How far off the old line, circle or surface a subshape lying on it may be, for each mm of the old one's box.
const ON_PLACE: f64 = 1e-4;

/// Whether two unit vectors are apart by at most the angle a repair allows, or both are zero.
fn alike(a: &[f64; 3], b: &[f64; 3]) -> bool {
    let (a, b) = (Vector3::from(*a), Vector3::from(*b));
    a == b || a.dot(&b) >= REPAIR_COS_ANGLE
}

/// Like [`alike`] for vectors of any length.
fn point_alike(a: &[f64; 3], b: &[f64; 3]) -> bool {
    let unit = |v: &[f64; 3]| Vector3::from(*v).try_normalize(0.0);
    unit(a)
        .zip(unit(b))
        .is_some_and(|(a, b)| alike(&a.into(), &b.into()))
}

impl Place {
    /// The place of `sub`, whose `fingerprint` measures it, among the `faces` around it.
    pub(crate) fn of<'a>(
        sub: &Shape,
        fingerprint: &Fingerprint,
        faces: impl IntoIterator<Item = &'a Face>,
    ) -> Option<Self> {
        let (mut min, mut max) = sub.enclosing_box()?;
        let sides = if let Some(edge) = sub.as_edge() {
            edge_sides(&edge, &fingerprint.geometry, faces)
        } else if let Some(face) = sub.as_face() {
            cylinder_side(&face).into_iter().collect()
        } else {
            // A corner has no size, so it reaches as far as half its shortest edge.
            let reach = faces
                .into_iter()
                .flat_map(Face::edges)
                .filter(|e| {
                    let is_sub = |v: &Vertex| Shape::from_vertex(v).is_same(sub);
                    e.endpoints()
                        .is_some_and(|(start, end)| is_sub(&start) || is_sub(&end))
                })
                .filter_map(|e| e.centroid_and_length())
                .map(|(_, length)| length / 2.0)
                .reduce(f64::min)?;
            min = min.map(|c| c - reach);
            max = max.map(|c| c + reach);
            Vec::new()
        };
        // Adding zero makes a negative zero positive, which hashes unlike it.
        let plain = |v: [f64; 3]| v.map(|x| x + 0.0);
        let sides = sides.into_iter().map(|s| Side {
            normal: plain(s.normal),
            inward: plain(s.inward),
        });
        Some(Self {
            min: plain(min),
            max: plain(max),
            sides: sides.collect(),
            bulge: bulge(sub, fingerprint).map(plain),
            whole_circle: matches!(fingerprint.geometry, GeometryKey::Circle { .. })
                && is_closed(sub),
        })
    }

    /// This place of a subshape on `geometry` moved with it `by`. The box grows to hold a turned one.
    pub(crate) fn transformed(&self, geometry: &GeometryKey, by: &Isometry3<f64>) -> Self {
        let turned = |v: [f64; 3]| -> [f64; 3] { by.transform_vector(&Vector3::from(v)).into() };
        let corners = (0..8).map(|corner| {
            let of = |axis: usize| [self.min, self.max][corner >> axis & 1][axis];
            by * Point3::new(of(0), of(1), of(2))
        });
        let (min, max) = corners.fold(
            ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]),
            |(min, max), corner| {
                (
                    std::array::from_fn(|i| min[i].min(corner[i])),
                    std::array::from_fn(|i| max[i].max(corner[i])),
                )
            },
        );
        let around_axis = matches!(
            geometry,
            GeometryKey::Circle { .. } | GeometryKey::Cylinder { .. }
        );
        let side = |side: &Side| Side {
            normal: turned(side.normal),
            inward: turned(side.inward),
        };
        Self {
            min,
            max,
            sides: if around_axis {
                self.sides.clone()
            } else {
                self.sides.iter().map(side).collect()
            },
            bulge: self.bulge.map(turned),
            whole_circle: self.whole_circle,
        }
    }

    /// Whether `shape`, measured by `sub`, bulges the way the subshape that lay here did, unlike
    /// the opposite side of a slot.
    pub(crate) fn bulges_alike(&self, shape: &Shape, sub: &Fingerprint) -> bool {
        self.bulge
            .is_none_or(|was| bulge(shape, sub).is_some_and(|is| point_alike(&was, &is)))
    }

    fn size(&self) -> f64 {
        (Vector3::from(self.max) - Vector3::from(self.min)).norm()
    }

    fn holds(&self, point: &[f64; 3], slack: f64) -> bool {
        (0..3).all(|i| point[i] >= self.min[i] - slack && point[i] <= self.max[i] + slack)
    }

    /// Whether `sides`, turned like `geometry`, face as the sides at this place of `old` do.
    pub(crate) fn faced_alike(
        &self,
        old: &GeometryKey,
        sides: &[Side],
        geometry: &GeometryKey,
    ) -> bool {
        if self.sides.is_empty() {
            return true;
        }
        let turned = matches!((old, geometry),
            (GeometryKey::Circle { axis: a, .. }, GeometryKey::Circle { axis: b, .. })
                if Vector3::from(*a).dot(&Vector3::from(*b)) < 0.0);
        let sides: Vec<Side> = sides
            .iter()
            .map(|s| if turned { s.upside_down() } else { *s })
            .collect();
        let found = |s: &Side, among: &[Side]| {
            (among.iter()).any(|o| alike(&s.normal, &o.normal) && alike(&s.inward, &o.inward))
        };
        self.sides.len() == sides.len()
            && self.sides.iter().all(|s| found(s, &sides))
            && sides.iter().all(|s| found(s, &self.sides))
    }

    /// Whether `shape`, measured by `sub`, is near enough to stand in for the subshape of `old`
    /// that lay here: across from it, or around its middle for a closed one, unlike the next hole.
    pub(crate) fn is_near(
        &self,
        kind: SubshapeKind,
        old: &Fingerprint,
        shape: &Shape,
        sub: &Fingerprint,
    ) -> bool {
        if kind == SubshapeKind::Vertex {
            return self.holds(&sub.centroid, 0.0);
        }
        let apart = Vector3::from(sub.centroid) - Vector3::from(old.centroid);
        if apart.norm() > self.size() {
            return false;
        }
        match &old.geometry {
            GeometryKey::Line { direction } => {
                apart.dot(&Vector3::from(*direction)).abs() <= old.size.max(sub.size) / 2.0
            }
            GeometryKey::Plane { normal } => {
                let off = Vector3::from(*normal) * apart.dot(&Vector3::from(*normal));
                self.shares_middle(old, off, shape, sub, ON_PLACE * self.size())
            }
            _ => !is_closed(shape) || self.holds(&sub.centroid, 0.0),
        }
    }

    /// Whether `shape` is part of a circle around the axis of the whole circle of `old` that lay
    /// here, unlike a corner rounded somewhere else on the same face.
    pub(crate) fn rings(&self, old: &Fingerprint, shape: &Shape) -> bool {
        let (true, GeometryKey::Circle { axis, .. }) = (self.whole_circle, &old.geometry) else {
            return false;
        };
        let around = shape.as_edge().and_then(|e| e.circle_axis());
        around.is_some_and(|around| {
            let at = around.location();
            let apart = Vector3::new(at.x(), at.y(), at.z()) - Vector3::from(old.centroid);
            across(&apart, axis).norm() <= ON_PLACE * self.size()
        })
    }

    /// Whether `sub` lies deeper in the material than the line or plane of `old` that lay here.
    pub(crate) fn is_behind(&self, old: &Fingerprint, sub: &Fingerprint) -> bool {
        let normals: Vec<[f64; 3]> = match old.geometry {
            GeometryKey::Plane { normal } => vec![normal],
            GeometryKey::Line { .. } => self.sides.iter().map(|s| s.normal).collect(),
            _ => Vec::new(),
        };
        let apart = Vector3::from(sub.centroid) - Vector3::from(old.centroid);
        let slack = ON_PLACE * self.size();
        (normals.iter()).any(|normal| apart.dot(&Vector3::from(*normal)) < -slack)
    }

    /// Whether `shape` lies on the same line, circle or surface as the subshape of `old` that lay
    /// here, the middle of one within the other, or is the same corner.
    pub(crate) fn lies_on(&self, old: &Fingerprint, shape: &Shape, sub: &Fingerprint) -> bool {
        let slack = ON_PLACE * self.size();
        let (was, is) = (Point3::from(old.centroid), Point3::from(sub.centroid));
        let apart = is - was;
        let close = |a: f64, b: f64| (a - b).abs() <= slack;
        // How far the ends of a piece `long` leave the direction of the old one.
        let straight = |a: &[f64; 3], b: &[f64; 3], long: f64| {
            Vector3::from(*a).cross(&Vector3::from(*b)).norm() * long <= slack
        };
        match (&old.geometry, &sub.geometry) {
            (GeometryKey::Point, GeometryKey::Point) => apart.norm() <= slack,
            (GeometryKey::Line { direction: a }, GeometryKey::Line { direction: b }) => {
                let along = apart.dot(&Vector3::from(*a));
                straight(a, b, sub.size)
                    && (apart - Vector3::from(*a) * along).norm() <= slack
                    && along.abs() <= old.size.max(sub.size) / 2.0
            }
            (
                GeometryKey::Circle { axis: a, radius },
                GeometryKey::Circle {
                    axis: b,
                    radius: other,
                },
            ) => {
                let center = (shape.as_edge())
                    .and_then(|e| e.circle_axis())
                    .map(|axis| axis.location());
                let Some(center) = center.map(|c| Point3::new(c.x(), c.y(), c.z())) else {
                    return false;
                };
                let (half, other_half) = (old.size / radius / 2.0, sub.size / other / 2.0);
                let (to_old, to_sub) = (was - center, is - center);
                let around = to_old.norm() * to_sub.norm();
                // The middle of a whole circle is its center, so any arc of it lies on it.
                let turned = if around <= slack * slack {
                    0.0
                } else {
                    sketch_solver::math::acos((to_old.dot(&to_sub) / around).clamp(-1.0, 1.0))
                };
                straight(a, b, 2.0 * radius)
                    && close(*radius, *other)
                    && to_old.dot(&Vector3::from(*a)).abs() <= slack
                    && close(
                        to_old.norm(),
                        (radius * sketch_solver::math::sin(half) / half).abs(),
                    )
                    && turned <= half.max(other_half)
            }
            (GeometryKey::Plane { normal: a }, GeometryKey::Plane { normal: b }) => {
                straight(a, b, self.size())
                    && apart.dot(&Vector3::from(*a)).abs() <= slack
                    && self.shares_middle(old, Vector3::zeros(), shape, sub, slack)
            }
            (
                GeometryKey::Cylinder { axis: a, radius },
                GeometryKey::Cylinder {
                    axis: b,
                    radius: other,
                },
            ) => {
                straight(a, b, self.size())
                    && close(*radius, *other)
                    && self.lies_around(old, shape, sub, (b, *other), slack)
            }
            _ => false,
        }
    }

    /// Whether the cylinder of `old` that lay here can have run around the axis of the cylinder
    /// `shape`, given by `axis` and radius, and shares its middle with it, unlike the next pin
    /// beside it or the other end of a slot.
    fn lies_around(
        &self,
        old: &Fingerprint,
        shape: &Shape,
        sub: &Fingerprint,
        (axis, radius): (&[f64; 3], f64),
        slack: f64,
    ) -> bool {
        let Some(at) = shape.as_face().and_then(|f| f.revolution_axis()) else {
            return false;
        };
        let at = at.location();
        let center = [at.x(), at.y(), at.z()];
        let was = Vector3::from(old.centroid);
        let apart = across(&(was - Vector3::from(center)), axis);
        if let Some(bulge) = self.bulge.map(Vector3::from) {
            let middle = was - apart + bulge.normalize() * radius;
            return (apart - bulge).norm() <= slack
                && (self.holds(&sub.centroid, slack) || is_at(shape, &middle, slack));
        }
        // The box of a triangulated face reaches a little past it.
        let reach = radius * 1.1;
        apart.norm() <= reach
            && (0..3)
                .filter(|&i| axis[i].abs() <= ON_PLACE)
                .all(|i| self.min[i] >= center[i] - reach && self.max[i] <= center[i] + reach)
            && self.shares_middle(old, Vector3::zeros(), shape, sub, slack)
    }

    /// Whether `shape`, moved back by `off`, has its middle within the old subshape or the old middle in it.
    fn shares_middle(
        &self,
        old: &Fingerprint,
        off: Vector3<f64>,
        shape: &Shape,
        sub: &Fingerprint,
        slack: f64,
    ) -> bool {
        let middle = Point3::from(old.centroid) + off;
        self.holds(&(Point3::from(sub.centroid) - off).into(), slack)
            || shape.as_face().is_some_and(|f| {
                f.contains_point(&occara::geom::Point::new(middle.x, middle.y, middle.z))
            })
    }
}

/// Whether a curve ends where it starts, or a face has too few corners to lie between sides.
fn is_closed(shape: &Shape) -> bool {
    if let Some(edge) = shape.as_edge() {
        return (edge.endpoints())
            .is_some_and(|(a, b)| Shape::from_vertex(&a).is_same(&Shape::from_vertex(&b)));
    }
    let mut corners: Vec<Shape> = Vec::new();
    for vertex in shape.vertices().map(|v| Shape::from_vertex(&v)) {
        if corners.iter().all(|c| !c.is_same(&vertex)) {
            corners.push(vertex);
        }
        if corners.len() > 2 {
            return false;
        }
    }
    shape.as_face().is_some()
}

/// Whether `shape` reaches within `slack` of `point`.
fn is_at(shape: &Shape, point: &Vector3<f64>, slack: f64) -> bool {
    let point = occara::geom::Point::new(point.x, point.y, point.z);
    let point = Shape::from_vertex(&Vertex::from_point(&point));
    shape.distance(&point).is_some_and(|d| d.value <= slack)
}

/// The part of `v` across `axis`.
fn across(v: &Vector3<f64>, axis: &[f64; 3]) -> Vector3<f64> {
    let axis = Vector3::from(*axis);
    v - axis * v.dot(&axis)
}

/// Which way `shape`, measured by `sub`, bulges, see [`Place::bulge`].
fn bulge(shape: &Shape, sub: &Fingerprint) -> Option<[f64; 3]> {
    if is_closed(shape) {
        return None;
    }
    // Nearly all the way around the centroid lies on the axis and points nowhere.
    let from = |axis: &occara::geom::Axis, radius: f64| {
        let (at, along) = (axis.location(), axis.direction().get_components());
        let apart = Vector3::from(sub.centroid) - Vector3::new(at.x(), at.y(), at.z());
        let out = across(&apart, &along.into());
        (out.norm() > radius / 100.0).then(|| out.into())
    };
    if let Some(edge) = shape.as_edge() {
        return from(&edge.circle_axis()?, edge.circle_radius()?);
    }
    let face = shape.as_face()?;
    // A face all the way around its axis bulges to every side, also with a hole in it.
    if matches!(sub.geometry, GeometryKey::Plane { .. }) || face.edges().any(|e| face.is_seam(&e)) {
        return None;
    }
    if let GeometryKey::Cylinder { radius, .. } = sub.geometry {
        return from(&face.revolution_axis()?, radius);
    }
    let [x, y, z] = sub.centroid;
    let normal = face.normal_at(&occara::geom::Point::new(x, y, z))?;
    Some(normal.get_components().into())
}

/// Whether two subshapes lie on one line, circle, plane or cylinder.
pub(super) fn lie_on_one(a: &LiveSubshape, b: &LiveSubshape) -> bool {
    let apart = Vector3::from(b.fingerprint.centroid) - Vector3::from(a.fingerprint.centroid);
    let long = |l: &LiveSubshape| {
        if l.shape.as_face().is_some() {
            l.fingerprint.size.sqrt()
        } else {
            l.fingerprint.size
        }
    };
    let slack = ON_PLACE * (apart.norm() + long(a).max(long(b)));
    let parallel =
        |a: &[f64; 3], b: &[f64; 3]| Vector3::from(*a).cross(&Vector3::from(*b)).norm() <= ON_PLACE;
    let axis = |l: &LiveSubshape| {
        let axis = match (l.shape.as_edge(), l.shape.as_face()) {
            (Some(edge), _) => edge.circle_axis(),
            (_, Some(face)) => face.revolution_axis(),
            _ => None,
        };
        axis.map(|axis| axis.location())
            .map(|p| Vector3::new(p.x(), p.y(), p.z()))
    };
    let around = |along: &[f64; 3], radius: f64, other: f64, sliding: bool| {
        let Some((a, b)) = axis(a).zip(axis(b)) else {
            return false;
        };
        let apart = b - a;
        let off = if sliding {
            apart - Vector3::from(*along) * apart.dot(&Vector3::from(*along))
        } else {
            apart
        };
        off.norm() <= slack && (radius - other).abs() <= slack
    };
    match (&a.fingerprint.geometry, &b.fingerprint.geometry) {
        (GeometryKey::Line { direction }, GeometryKey::Line { direction: other }) => {
            let along = Vector3::from(*direction);
            parallel(direction, other) && (apart - along * apart.dot(&along)).norm() <= slack
        }
        (GeometryKey::Plane { normal }, GeometryKey::Plane { normal: other }) => {
            parallel(normal, other) && apart.dot(&Vector3::from(*normal)).abs() <= slack
        }
        (
            GeometryKey::Circle { axis, radius },
            GeometryKey::Circle {
                axis: other,
                radius: other_radius,
            },
        ) => parallel(axis, other) && around(axis, *radius, *other_radius, false),
        (
            GeometryKey::Cylinder { axis, radius },
            GeometryKey::Cylinder {
                axis: other,
                radius: other_radius,
            },
        ) => parallel(axis, other) && around(axis, *radius, *other_radius, true),
        _ => false,
    }
}

/// How the `faces` that `edge` lies between leave it, the edge measured as `geometry`.
pub(super) fn edge_sides<'a>(
    edge: &Edge,
    geometry: &GeometryKey,
    faces: impl IntoIterator<Item = &'a Face>,
) -> Vec<Side> {
    let Some((vertex, _)) = edge.endpoints() else {
        return Vec::new();
    };
    let at = vertex.point();
    let from_center = edge.circle_axis().map(|axis| {
        let center = axis.location();
        Vector3::new(
            at.x() - center.x(),
            at.y() - center.y(),
            at.z() - center.z(),
        )
    });
    let local = |v: Vector3<f64>| match (geometry, from_center) {
        (GeometryKey::Circle { axis, radius }, Some(out)) => {
            let (axis, out) = (Vector3::from(*axis), out / *radius);
            [v.dot(&axis), v.dot(&out), v.dot(&axis.cross(&out))]
        }
        _ => v.into(),
    };
    faces
        .into_iter()
        .filter_map(|face| {
            let along = Vector3::from(face.edge_tangent(edge, &vertex)?);
            let (x, y, z) = face.normal_at(&at)?.get_components();
            let normal = Vector3::new(x, y, z);
            Some(Side {
                normal: local(normal),
                inward: local(normal.cross(&along)),
            })
        })
        .collect()
}

/// Whether a cylindrical face is a boss or the wall of a hole, as its side toward the axis.
pub(super) fn cylinder_side(face: &Face) -> Option<Side> {
    let out = if face.cylinder_span()?.boss {
        1.0
    } else {
        -1.0
    };
    Some(Side {
        normal: [0.0, out, 0.0],
        inward: [0.0; 3],
    })
}

impl Side {
    /// The side seen from the other end of the circle's axis.
    fn upside_down(self) -> Self {
        let turn = |[along, out, around]: [f64; 3]| [-along, out, -around];
        Self {
            normal: turn(self.normal),
            inward: turn(self.inward),
        }
    }
}

impl Place {
    /// Its numbers, in the order [`Self::cmp`] compares them.
    fn numbers(&self) -> impl Iterator<Item = f64> + '_ {
        let sides = self.sides.iter().flat_map(|s| [s.normal, s.inward]);
        let ends = [self.min, self.max].into_iter();
        ends.chain(sides).chain(self.bulge).flatten()
    }
}

impl Eq for Place {}

impl Hash for Place {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.numbers().for_each(|x| x.to_bits().hash(state));
        self.whole_circle.hash(state);
    }
}

impl Ord for Place {
    fn cmp(&self, other: &Self) -> Ordering {
        let shape = |place: &Self| (place.sides.len(), place.bulge.is_some(), place.whole_circle);
        shape(self).cmp(&shape(other)).then_with(|| {
            (self.numbers().zip(other.numbers()))
                .map(|(a, b)| a.total_cmp(&b))
                .find(|o| o.is_ne())
                .unwrap_or(Ordering::Equal)
        })
    }
}

impl PartialOrd for Place {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

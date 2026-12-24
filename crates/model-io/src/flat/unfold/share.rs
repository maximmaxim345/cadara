//! Whether the flat sheet holds as much material as the solid, and whether the notes and doubts
//! account for the rest.

use super::rim::{At, Rim};
use super::walk::{Map, Surface, CLOSE};
use super::{Doubt, DoubtKind, Judge, Refused};
use nalgebra::{Point3, Vector3};
use occara::geom::{Axis, Direction, Point, Transformation};
use occara::shape::{Compound, Shape, SurfaceType};
use std::collections::{BTreeMap, HashSet};
use std::f64::consts::PI;

/// The share of the solid that the flat sheet may differ by before it is doubted.
const SHARE: f64 = 0.005;

/// With a larger share left out, the solid is no sheet.
const NO_SHEET: f64 = 0.5;

/// How far the triangles of a curved wall lie from it at most.
const DEFLECTION: f64 = 0.002;

/// What hangs together with some openings of the sheet.
pub(super) struct Feature {
    /// The edges of one of them.
    opening: Vec<usize>,
    /// The edges where it meets the sheet.
    ends: Vec<usize>,
    /// The area of its openings on both sides.
    open: f64,
    /// The area cut out for it in the file.
    cut: f64,
    /// A note or a doubt tells of it.
    told: bool,
}

impl Judge<'_> {
    /// The feature the opening along the edges `opening` belongs to, into [`Judge::features`].
    /// Its walls end at `ends`.
    pub(super) fn feature(&mut self, opening: &[usize], ends: Vec<usize>) -> usize {
        if let Some(at) = ends.iter().find_map(|end| self.feature_at.get(end)) {
            return *at;
        }
        let at = self.features.len();
        self.feature_at.extend(ends.iter().map(|end| (*end, at)));
        let touched = ends.iter().filter_map(|end| self.loop_at.get(end));
        let touched: BTreeMap<usize, f64> = touched
            .map(|opening| (opening.edges[0], opening.ring.area()))
            .collect();
        self.features.push(Feature {
            opening: opening.to_vec(),
            ends,
            open: touched.into_values().sum(),
            cut: 0.0,
            told: false,
        });
        at
    }

    /// Adds to a feature what was cut for it after the first `cuts`, and whether it was `told` of.
    pub(super) fn written(&mut self, feature: usize, cuts: usize, told: bool) {
        let cut = self.found.cut[cuts..].iter().map(|cut| cut.ring.area());
        self.features[feature].cut += cut.sum::<f64>();
        self.features[feature].told |= told;
    }

    /// A doubt when the solid differs from the sheet in the file.
    ///
    /// # Errors
    /// Returns [`Refused::NoSheet`] when the file leaves out most of the solid.
    pub(super) fn volume(&self, rim: &Rim) -> Result<Option<Doubt>, Refused> {
        let half = self.thickness / 2.0;
        let sheet = self.sheet();
        let rims = [self.own, self.other].map(|side| &side.outline.edges);
        let rims: HashSet<usize> = rims.into_iter().flatten().copied().collect();
        // What a feature takes off the sheet or adds to it, beside what the file cuts out.
        let mut told = 0.0;
        for feature in self.features.iter().filter(|feature| feature.told) {
            told += self.thickness.mul_add(feature.cut, -half * feature.open);
            let mut ends = feature.ends.iter();
            // The walls of one that reaches the rim belong to the outline.
            if !ends.any(|end| rims.contains(end)) {
                let walls = self.beside(&feature.opening);
                told += self.upright(&walls, feature.open).unwrap_or_else(|| {
                    let walls = walls.iter();
                    walls.map(|(wall, near)| self.reach(*wall, near)).sum()
                });
            }
        }
        let walls = rim.told.iter();
        told += walls
            .map(|(wall, near)| self.reach(*wall, near))
            .sum::<f64>();
        if rim.uneven {
            let outline = self.outline.area().abs();
            for side in [self.own, self.other] {
                told = half.mul_add(side.outline.ring.area() - outline, told);
            }
        }
        let solid = self.solid.shape.volume().abs();
        let missing = solid - sheet;
        let left_out = missing / solid;
        if left_out > NO_SHEET {
            return Err(Refused::NoSheet { left_out });
        }
        let accounted = (missing - told).abs() <= SHARE * solid;
        let doubted = !accounted || left_out.abs() > SHARE;
        Ok(doubted.then(|| Doubt {
            kind: DoubtKind::Volume {
                left_out,
                told: accounted,
            },
            at: Vec::new(),
        }))
    }

    /// The volume of the sheet in the file once it is bent.
    fn sheet(&self) -> f64 {
        let openings = self.found.cut.iter().map(|cut| cut.ring.area());
        let flat = self.outline.area().abs() - openings.sum::<f64>();
        // A bend is as long as its middle, which the K factor lays out shorter or longer.
        let pieces = self.own.walked.pieces.iter().zip(&self.own.pieces);
        let bends = pieces.map(|(piece, rings)| {
            let (Map::Bend(roll), Some((outline, openings))) = (&piece.map, rings.split_first())
            else {
                return 0.0;
            };
            let openings = openings.iter().map(super::Ring::area).sum::<f64>();
            (self.middle(piece.face) / roll.scale - 1.0) * (outline.area() - openings)
        });
        self.thickness * (flat + bends.sum::<f64>())
    }

    /// The radius in the middle of the sheet at the round `face`.
    fn middle(&self, face: usize) -> f64 {
        match self.solid.faces[face].surface {
            Surface::Round { radius, convex, .. } if convex => radius - self.thickness / 2.0,
            Surface::Round { radius, .. } => radius + self.thickness / 2.0,
            _ => 0.0,
        }
    }

    /// The share of all `walls` of a feature in one flat part, whose openings on both sides have
    /// the area `open`, `None` for one that touches other parts too.
    ///
    /// The kernel measures what the walls span from the middle of the sheet. Without
    /// the openings between them that is a third of a slab of `open` less than their share.
    fn upright(&self, walls: &[(usize, Vec<At>)], open: f64) -> Option<f64> {
        let surface = |at: &At| self.solid.faces[self.face_at(*at)].surface;
        let mut near = walls.iter().flat_map(|(_, near)| near);
        let Surface::Flat { at, normal } = surface(near.next()?) else {
            return None;
        };
        let middle = at - normal * (self.thickness / 2.0);
        let one = |at: &At| match surface(at) {
            Surface::Flat { at: p, normal: n } => {
                let off = (p - middle).dot(&normal).abs() - self.thickness / 2.0;
                normal.cross(&n).norm() < 1e-6 && off.abs() < CLOSE
            }
            _ => false,
        };
        if !near.all(one) {
            return None;
        }
        let mut faces = Compound::default();
        for (wall, _) in walls {
            faces.add(&self.solid.face(*wall));
        }
        // The kernel measures from the mean of all corners. Those of a copy turned upside down
        // bring it into the middle of the sheet.
        let side = [Vector3::x(), Vector3::y()]
            .map(|side| normal.cross(&side))
            .into_iter()
            .max_by(|a, b| a.norm().total_cmp(&b.norm()))?;
        let along = Direction::new(side.x, side.y, side.z).ok()?;
        let axis = Axis::new(&Point::new(middle.x, middle.y, middle.z), &along);
        let own = faces.build();
        let turned = own.moved_op(&Transformation::rotation(&axis, PI));
        let mut both = Compound::default();
        both.add(&own).add(&turned.shape().ok()?);
        let both = both.build();
        Some(both.volume() / 2.0 + self.thickness * open / 3.0)
    }

    /// The share of `wall` in the volume, with the pieces `near` it.
    ///
    /// By the divergence theorem a volume is the sum over its faces of a field with divergence 1
    /// through them. This one points away from the middle of the sheet, where it is 0, so walls
    /// at right angles to the sheet have no share and both sides have half the thickness each.
    fn reach(&self, wall: usize, near: &[At]) -> f64 {
        let [first, others @ ..] = near else {
            return 0.0;
        };
        let face = &self.solid.faces[wall];
        if let Surface::Flat { normal, .. } = self.solid.faces[self.face_at(*first)].surface {
            let one = |at: &At| match self.solid.faces[self.face_at(*at)].surface {
                Surface::Flat { normal: n, .. } => normal.cross(&n).norm() < 1e-3,
                _ => false,
            };
            // The slope of these is the same everywhere, and the field is linear.
            let slope = match (face.surface, face.face.surface_type()) {
                (Surface::Flat { normal: n, .. }, _) => Some(n.dot(&normal)),
                (Surface::Round { axis, .. }, _) if axis.cross(&normal).norm() < 1e-6 => Some(0.0),
                (_, Some(SurfaceType::Cone { axis, .. }))
                    if Vector3::from(axis).cross(&normal).norm() < 1e-6 =>
                {
                    let on = face
                        .edges
                        .first()
                        .map(|edge| self.solid.edges[*edge].points[0]);
                    on.and_then(|on| Some(self.solid.normal(wall, on)?.dot(&normal)))
                }
                _ => None,
            };
            if let (Some(slope), true) = (slope, others.iter().all(one)) {
                if slope.abs() < 1e-9 {
                    return 0.0;
                }
                if let Some((center, area)) = face.face.centroid_and_area() {
                    let field = self.field(Point3::from(center), *first);
                    return slope * area * field.dot(&normal);
                }
            }
        }
        // A copy, since other threads may read the triangles of the shape itself.
        let copy = Shape::from_face(&face.face).deep_copy().ok();
        let Some(mesh) = copy.and_then(|copy| copy.mesh_mapped(DEFLECTION).ok()) else {
            return 0.0;
        };
        let points = mesh.vertices();
        let corners = mesh.indices().as_chunks::<3>().0.iter();
        corners
            .map(|corners| self.through(corners.map(|at| Point3::from(points[at])), near, 3))
            .sum()
    }

    /// The field through a triangle, in smaller ones when it is large.
    fn through(&self, corners: [Point3<f64>; 3], near: &[At], more: u8) -> f64 {
        let [a, b, c] = corners;
        let sides = [(a, b), (b, c), (c, a)];
        let longest = (sides.iter())
            .map(|(a, b)| (a - b).norm())
            .fold(0.0, f64::max);
        if more > 0 && near.len() > 1 && longest > self.thickness / 2.0 {
            let middles = sides.map(|(a, b)| nalgebra::center(&a, &b));
            let [ab, bc, ca] = middles;
            let smaller = [[a, ab, ca], [ab, b, bc], [ca, bc, c], middles];
            return (smaller.into_iter())
                .map(|corners| self.through(corners, near, more - 1))
                .sum();
        }
        let center = a + ((b - a) + (c - a)) / 3.0;
        let Some(at) = self.nearest(center, near) else {
            return 0.0;
        };
        self.field(center, at).dot(&(b - a).cross(&(c - a))) / 2.0
    }

    fn face_at(&self, (side, piece): At) -> usize {
        [self.own, self.other][side].walked.pieces[piece].face
    }

    /// The field of [`Self::reach`] at `p` over the piece `at`.
    fn field(&self, p: Point3<f64>, at: At) -> Vector3<f64> {
        let half = self.thickness / 2.0;
        let face = self.face_at(at);
        match self.solid.faces[face].surface {
            Surface::Flat { at, normal } => normal * ((p - at).dot(&normal) + half),
            Surface::Round { at, axis, .. } => {
                let out = (p - at) - axis * (p - at).dot(&axis);
                // Where it is 0 both sides of a bend get half of its volume.
                let zero = self.middle(face).mul_add(self.middle(face), half * half);
                out * ((1.0 - zero / out.norm_squared().max(1e-12)) / 2.0)
            }
            Surface::Other(_) => Vector3::zeros(),
        }
    }
}

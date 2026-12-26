//! Holes on cylindrical faces, which point straight at the cylinder's axis.

use super::{kernel_direction, kernel_point, overlaps, point3, WalkState};
use crate::operation::extrude::ExtrudeExtent;
use crate::operation::hole::{Hole, HoleTip};
use crate::operation::on_cylinder::{AxisEnd, OnCylinder};
use crate::operation::sketch::ResolvedFrame;
use crate::snap::across;
use crate::step_error::HoleError;
use crate::topo::name::TopoRef;
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::geom;
use occara::shape::{Face, Line, OperationError, PointState, Shape};
use sketch_solver::math;

/// How far a tool starts off a round face, as a share of its radius, so that its flat end
/// never touches that face.
const CLEARANCE: f64 = 1e-3;

/// How close to each other, as a share, two widths of a hollow are the same.
const SAME: f64 = 1e-5;

/// The two places on the way to the end of a cylinder where a hollow has to be as wide.
const NEAR_END: [f64; 2] = [0.9, 0.97];

/// A place on a cylindrical face as the model has it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CylinderSeat {
    /// The point of the axis level with the hole.
    pub center: Point3<f64>,
    /// The point of the axis level with the end the distance counts from.
    pub end: Point3<f64>,
    /// Which way the axis runs, for the sense of the angle.
    pub axis: Vector3<f64>,
    /// From the end into the cylinder.
    pub into: Vector3<f64>,
    /// The direction of angle 0.
    pub zero: Vector3<f64>,
    /// From the axis to the hole.
    pub out: Vector3<f64>,
    pub radius: f64,
    /// How long the cylinder is.
    pub length: f64,
    /// Whether the material lies inside the cylinder.
    pub boss: bool,
}

/// The live faces of a pick, which lie on one cylinder, and their extent along its axis.
struct Barrel {
    faces: Vec<Shape>,
    start: Point3<f64>,
    end: Point3<f64>,
    axis: Vector3<f64>,
    radius: f64,
    boss: bool,
}

impl Barrel {
    /// The cylinder of `face` with every piece that later cuts, like a groove, made of it.
    ///
    /// # Errors
    ///
    /// The face is gone or no cylinder.
    fn of(names: &NameRegistry, face: &TopoRef) -> Result<Self, HoleError> {
        let single = names.resolve_single(face);
        let shared = single
            .and_then(|single| names.name_of(single))
            .unwrap_or(&face.name);
        let mut pieces = names.resolve_or_twins(shared).into_iter().map(|l| &l.shape);
        let first = single
            .or_else(|| pieces.clone().next())
            .ok_or(HoleError::MissingCylinder)?;
        let mut barrel = Self::from_face(first).ok_or(HoleError::NotCylinder)?;
        if single.is_none() && !pieces.clone().all(|piece| barrel.holds(piece)) {
            return Err(HoleError::MissingCylinder);
        }
        let (from, mut low, mut high) = (barrel.start, 0.0_f64, (barrel.end - barrel.start).norm());
        for piece in pieces.by_ref() {
            if piece.is_same(first) || !barrel.holds(piece) {
                continue;
            }
            let Some(other) = Self::from_face(piece) else {
                continue;
            };
            for end in [other.start, other.end] {
                let along = (end - from).dot(&barrel.axis);
                low = low.min(along);
                high = high.max(along);
            }
            barrel.faces.push(piece.clone());
        }
        if barrel.faces.len() > 1 {
            barrel.start = from + barrel.axis * low;
            barrel.end = from + barrel.axis * high;
        }
        Ok(barrel)
    }

    fn from_face(shape: &Shape) -> Option<Self> {
        let face = shape.as_face()?;
        let span = face.cylinder_span()?;
        let (start, end) = (Point3::from(span.start), Point3::from(span.end));
        Some(Self {
            faces: vec![shape.clone()],
            start,
            end,
            axis: (end - start).try_normalize(1e-9)?,
            radius: face.cylinder_radius()?,
            boss: span.boss,
        })
    }

    /// Whether `piece` lies on this cylinder, with the material on the same side.
    fn holds(&self, piece: &Shape) -> bool {
        let near = 1e-6 * self.radius.max(1.0);
        Self::from_face(piece).is_some_and(|other| {
            self.boss == other.boss
                && (self.radius - other.radius).abs() <= near
                && [other.start, other.end].iter().all(|p| {
                    let off = p - self.start;
                    (off - self.axis * off.dot(&self.axis)).norm() <= near
                })
        })
    }

    /// How far along the axis from the start `p` lies.
    fn along(&self, p: Point3<f64>) -> f64 {
        (p - self.start).dot(&self.axis)
    }

    fn length(&self) -> f64 {
        (self.end - self.start).norm()
    }

    fn turned(self) -> Self {
        Self {
            start: self.end,
            end: self.start,
            axis: -self.axis,
            ..self
        }
    }

    /// The barrel with its axis running the way it did when `placed` was picked: from or to the
    /// end its rim is at, else to the side it ran to, else, square to that, up like that of a
    /// new pick.
    fn laid(self, names: &NameRegistry, placed: &OnCylinder) -> Self {
        let at_start = placed
            .rim
            .as_ref()
            .and_then(|rim| self.starts_at(names, rim));
        let along = at_start.map_or_else(
            || {
                let side = self.axis.dot(&Vector3::from(placed.axis));
                if side.abs() > SQUARE {
                    side > 0.0
                } else {
                    runs_up(self.axis)
                }
            },
            |at_start| at_start == (placed.end == AxisEnd::Start),
        );
        if along {
            self
        } else {
            self.turned()
        }
    }

    /// Whether `rim` lies at the start instead of the end, `None` when it is gone or doesn't lie at
    /// one end only.
    fn starts_at(&self, names: &NameRegistry, rim: &TopoRef) -> Option<bool> {
        let faces: Vec<Face> = names
            .resolve_or_twins(&rim.name)
            .into_iter()
            .filter_map(|live| live.shape.as_face())
            .collect();
        // Where they meet, else where the rim lies, which a fillet between them leaves.
        let shared = self.shared_with(&faces);
        if shared.is_empty() {
            let places: Vec<Point3<f64>> = faces
                .iter()
                .filter_map(|face| Some(point3(&face.centroid()?)))
                .collect();
            self.one_end(&places)
        } else {
            self.one_end(&shared)
        }
    }

    /// The middles of the edges the barrel shares with `faces`.
    fn shared_with(&self, faces: &[Face]) -> Vec<Point3<f64>> {
        let own: Vec<Shape> = self
            .faces
            .iter()
            .filter_map(Shape::as_face)
            .flat_map(|face| face.edges().collect::<Vec<_>>())
            .map(|edge| Shape::from_edge(&edge))
            .collect();
        faces
            .iter()
            .flat_map(Face::edges)
            .filter(|edge| {
                let edge = Shape::from_edge(edge);
                own.iter().any(|o| o.is_same(&edge))
            })
            .filter_map(|edge| Some(edge.centroid_and_length()?.0.into()))
            .collect()
    }

    /// Whether all of `places` lie in the half at the start instead of the other, `None` when they
    /// don't lie in one half.
    fn one_end(&self, places: &[Point3<f64>]) -> Option<bool> {
        let length = self.length();
        let halves: Vec<Option<bool>> = places
            .iter()
            .map(|at| {
                let off = self.along(*at) - length / 2.0;
                (off.abs() > 1e-6 * length).then_some(off < 0.0)
            })
            .collect();
        let first = *halves.first()?;
        halves.iter().all(|half| *half == first).then_some(first)?
    }

    /// The face of `body` beside the barrel at its start or end, the one along the longest edge
    /// of those lying furthest out, `None` when it lies beside the other half too.
    fn rim(&self, names: &NameRegistry, body: &Shape, at_start: bool) -> Option<TopoRef> {
        let length = self.length();
        let edges = self
            .faces
            .iter()
            .filter_map(Shape::as_face)
            .flat_map(|face| {
                face.edges()
                    .filter(|edge| !face.is_seam(edge))
                    .collect::<Vec<_>>()
            });
        let mut best: Option<(f64, f64, Shape)> = None;
        for edge in edges {
            let Some((at, size)) = edge.centroid_and_length() else {
                continue;
            };
            let along = self.along(Point3::from(at));
            let inside = if at_start { along } else { length - along };
            let further = best.as_ref().is_none_or(|(least, longest, _)| {
                let same = (inside - least).abs() <= 1e-6 * length;
                inside < *least && !same || same && size > *longest
            });
            if inside < length / 2.0 && further {
                best = Some((inside, size, Shape::from_edge(&edge)));
            }
        }
        let (_, _, edge) = best?;
        body.faces()
            .find_map(|face| {
                let holds = face.edges().any(|e| Shape::from_edge(&e).is_same(&edge));
                let shape = Shape::from_face(&face);
                (holds && !self.faces.iter().any(|own| own.is_same(&shape)))
                    .then_some((face, shape))
            })
            .filter(|(face, _)| {
                self.one_end(&self.shared_with(std::slice::from_ref(face))) == Some(at_start)
            })
            .and_then(|(_, shape)| names.reference(&shape, body))
    }
}

/// Below this cosine an axis stands square to the one it was picked with, so no side is the same.
const SQUARE: f64 = 1e-6;

/// Whether `axis` runs up, or to +Y or +X when it lies level or along X, not told by rounding.
fn runs_up(axis: Vector3<f64>) -> bool {
    [axis.z, axis.y, axis.x]
        .into_iter()
        .find(|c| c.abs() > SQUARE)
        .is_none_or(|c| c > 0.0)
}

impl CylinderSeat {
    /// Where `placed` lies on its face.
    ///
    /// # Errors
    ///
    /// The face is gone or no cylinder.
    pub fn resolve(names: &NameRegistry, placed: &OnCylinder) -> Result<Self, HoleError> {
        let barrel = Barrel::of(names, &placed.face)?.laid(names, placed);
        let length = barrel.length();
        let Barrel {
            start,
            end,
            axis,
            radius,
            boss,
            ..
        } = barrel;
        let hint = Vector3::from(placed.zero);
        let zero = (hint - axis * axis.dot(&hint))
            .try_normalize(1e-6)
            .unwrap_or_else(|| across(axis).normalize());
        let (sin, cos) = math::sin_cos(placed.angle);
        let (end, into) = match placed.end {
            AxisEnd::Start => (start, axis),
            AxisEnd::End => (end, -axis),
        };
        Ok(Self {
            center: end + into * placed.distance,
            end,
            axis,
            into,
            zero,
            out: zero * cos + axis.cross(&zero) * sin,
            radius,
            length,
            boss,
        })
    }

    /// The point of the round face the hole is placed on.
    #[must_use]
    pub fn point(&self) -> Point3<f64> {
        self.center + self.out * self.radius
    }

    /// The point of the end's rim in line with the hole.
    #[must_use]
    pub fn end_point(&self) -> Point3<f64> {
        self.end + self.out * self.radius
    }

    /// The plane touching the round face at the hole, its normal out of the material and X along the axis.
    #[must_use]
    pub fn frame(&self) -> ResolvedFrame {
        let normal = if self.boss { self.out } else { -self.out };
        ResolvedFrame {
            origin: self.point(),
            x_axis: self.axis,
            y_axis: normal.cross(&self.axis),
            normal,
        }
    }

    /// Where a line along the drilling direction `aside` of the middle of the hole, across the
    /// cylinder, comes past the round face, from the point the hole is placed on.
    pub(super) fn past_from(&self, aside: f64, inward: bool) -> f64 {
        let drop = drop_at(self.radius, aside.abs().min(self.radius));
        if inward {
            drop
        } else {
            -drop
        }
    }

    /// The solid to cut off a tool that starts in front of the round face, nowhere wider than the
    /// radius `widest`, so that only what lies past the face is left of it. `seam` is where the walls of
    /// that tool have theirs.
    ///
    /// # Errors
    ///
    /// The kernel can't make it.
    pub(super) fn before_face(
        &self,
        widest: f64,
        inward: bool,
        seam: Vector3<f64>,
    ) -> Result<Shape, OperationError> {
        let along = kernel_direction(&self.axis).expect("the axis of a cylinder is a unit vector");
        let half = widest * 2.0;
        let base = self.center - self.axis * half;
        let on = |at: Point3<f64>, way: &geom::Direction, seam: Vector3<f64>| {
            let seam = kernel_direction(&seam).expect("a seam is no zero vector");
            geom::PlaneAxis::with_x(&kernel_point(&at), way, &seam)
                .expect("the seam runs across the axis")
        };
        // Behind the hole, where its seam comes near no edge of the solid.
        let round = |radius: f64| Shape::cylinder(&on(base, &along, -self.out), radius, half * 2.0);
        if !inward {
            return round(self.radius);
        }
        let out = kernel_direction(&self.out).expect("the way to the hole is a unit vector");
        Shape::cylinder(
            &on(self.center, &out, -seam),
            widest * 1.5,
            self.radius * 2.0,
        )?
        .subtract_op(&round(self.radius)?)
        .shape()
    }

    /// Where around the hole the walls of its tool can have their seam, in the order to try them.
    /// Along the cylinder that seam could lie on the cylinder's own or touch its end, straight across
    /// it the wall runs along the cylinder.
    pub(super) fn seams(&self) -> [Vector3<f64>; 3] {
        let side = self.axis.cross(&self.out);
        [1.0, 0.4, 2.5].map(|share| self.axis + side * share)
    }
}

/// The place on the cylinder `face` of `body` at `at`, held from the end nearer to it, `None` when
/// the face is gone or no cylinder.
pub fn place_on_cylinder(
    names: &NameRegistry,
    body: &Shape,
    face: &TopoRef,
    at: Point3<f64>,
) -> Option<OnCylinder> {
    let barrel = Barrel::of(names, face).ok()?;
    let barrel = if runs_up(barrel.axis) {
        barrel
    } else {
        barrel.turned()
    };
    let axis = barrel.axis;
    let zero = across(axis).normalize();
    let (along, length) = (barrel.along(at), barrel.length());
    let (end, distance) = if along <= length / 2.0 {
        (AxisEnd::Start, along)
    } else {
        (AxisEnd::End, length - along)
    };
    let out = at - barrel.start;
    Some(OnCylinder {
        face: face.clone(),
        rim: barrel.rim(names, body, end == AxisEnd::Start),
        end,
        distance,
        angle: math::atan2(out.dot(&axis.cross(&zero)), out.dot(&zero)),
        axis: axis.into(),
        zero: zero.into(),
    })
}

/// Where the tool of a hole starts, along its drilling direction from the point it is placed on.
/// A flat face has everything at 0.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Reach {
    /// Where the bore and what widens it begin, off the face.
    pub start: f64,
    /// The lowest place of the face under the hole, which the recess counts from.
    pub top: f64,
    /// Whether a countersink goes on widening above `top`, else its walls run straight there.
    pub flares: bool,
    /// Where the hole ends in a hollow at the latest.
    pub stop: Option<f64>,
}

/// How the hole at a [`CylinderSeat`] reaches the solids it drills.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct SeatReach {
    /// For the solids the round face bounds.
    pub own: Reach,
    /// Where the hole starts for the others, which it cuts only past the face.
    pub beside: f64,
    /// Whether it drills toward the axis.
    pub inward: bool,
}

/// The line through `at` along the unit vector `way`.
pub(super) fn line_at(at: Point3<f64>, way: Vector3<f64>) -> Line {
    Line {
        point: at.into(),
        direction: way.into(),
    }
}

/// How much closer to the axis than the point of a hole a round face of `radius` lies `aside` of it.
fn drop_at(radius: f64, aside: f64) -> f64 {
    radius - ((radius - aside) * (radius + aside)).max(0.0).sqrt()
}

impl WalkState<'_> {
    /// Where `hole` starts when it drills along `direction` and which hollow ends it, on the cylinder `seat`.
    ///
    /// # Errors
    ///
    /// The hole is a pocket, material covers the place, or the hole is as wide as the hollow it
    /// starts in.
    pub(super) fn reach_of(
        &self,
        hole: &Hole,
        seat: &CylinderSeat,
        direction: Vector3<f64>,
    ) -> Result<SeatReach, HoleError> {
        if hole.is_pocket() {
            return Err(HoleError::PocketOnRound);
        }
        if self.buried(hole, seat) {
            return Err(HoleError::Buried);
        }
        let inward = direction.dot(&seat.out) < 0.0;
        let widest = hole.widest() / 2.0;
        if !seat.boss && widest >= seat.radius * (1.0 - 1e-6) {
            return Err(HoleError::WiderThanInside);
        }
        // The face falls away from the axis beside the hole, so toward the axis its lowest place lies
        // where the widest section meets it and outward at the hole's middle.
        let drop = drop_at(seat.radius, widest);
        let clearance = widest * CLEARANCE;
        // Never past the axis, where the other side of a hollow begins.
        let short = clearance.min((seat.radius - drop) / 2.0);
        let clear = if inward { -clearance } else { -(drop + short) };
        let start = match (inward, seat.boss) {
            (true, true) | (false, false) => clear,
            // Away from the material the tool starts clear of the face.
            (true, false) => drop + short,
            (false, true) => clearance,
        };
        let stops = inward
            && hole.extent != ExtrudeExtent::ThroughAll
            && self.hollow_at(seat, hole.diameter() / 4.0);
        Ok(SeatReach {
            own: Reach {
                start,
                top: if inward { drop } else { 0.0 },
                // In a hollow a wider cone could cut its wall.
                flares: inward,
                stop: stops.then_some(seat.radius),
            },
            beside: clear,
            inward,
        })
    }

    /// Whether the hole at `seat` comes into a hollow around the axis at least `least` wide to each side.
    /// Along the axis a hollow goes on for the radius of the cylinder on one side, or up to its end
    /// without narrowing there, which tells it from holes crossing at the seat.
    fn hollow_at(&self, seat: &CylinderSeat, least: f64) -> bool {
        let least = least * (1.0 - SAME);
        let axis = self.free_around(seat.center, &[seat.axis]);
        let Some(Some([back, on])) = axis.first().copied() else {
            return false;
        };
        let narrowest = |reaches: Vec<f64>| reaches.into_iter().fold(f64::INFINITY, f64::min);
        if narrowest(self.reaches_around(seat, 0.0)) < least {
            return false;
        }
        let to_end = (seat.center - seat.end).dot(&seat.into);
        let sign = seat.into.dot(&seat.axis);
        [(sign, seat.length - to_end), (-sign, to_end)]
            .into_iter()
            .any(|(sign, to_end)| {
                let free = if sign > 0.0 { on } else { -back };
                let wide = |by: f64| {
                    // Cut open, a hollow can miss walls, but not half of them.
                    let reaches = self.reaches_around(seat, sign * by);
                    (free >= by && reaches.len() >= 4)
                        .then(|| narrowest(reaches))
                        .filter(|wide| *wide >= least)
                };
                if to_end > seat.radius {
                    return wide(seat.radius).is_some();
                }
                let [before, close] = NEAR_END.map(|share| wide(to_end * share));
                before
                    .zip(close)
                    .is_some_and(|(before, close)| close >= before * (1.0 - SAME))
            })
    }

    /// How far off the axis of `seat`, `along` it from the hole, the body begins in each of eight
    /// directions where it does within the cylinder.
    fn reaches_around(&self, seat: &CylinderSeat, along: f64) -> Vec<f64> {
        let center = seat.center + seat.axis * along;
        let side = seat.axis.cross(&seat.out);
        let ways = [0.0, 0.25, 0.5, 0.75].map(|turn| {
            let (sin, cos) = math::sin_cos(turn * std::f64::consts::PI);
            seat.out * cos + side * sin
        });
        self.free_around(center, &ways)
            .into_iter()
            .flatten()
            .flatten()
            .map(f64::abs)
            .filter(|reach| *reach < seat.radius)
            .collect()
    }

    /// Where the body begins on the lines through `at` along `ways` to both sides of it, infinite where
    /// it doesn't, `None` when `at` lies in the body.
    fn free_around(&self, at: Point3<f64>, ways: &[Vector3<f64>]) -> Vec<Option<[f64; 2]>> {
        let lines: Vec<Line> = ways.iter().map(|way| line_at(at, *way)).collect();
        let spans = self.body.spans_along(&lines, 1e-7).unwrap_or_default();
        spans
            .into_iter()
            .map(|spans| {
                let mut free = [f64::NEG_INFINITY, f64::INFINITY];
                for [from, to] in spans {
                    if to <= 0.0 {
                        free[0] = free[0].max(to);
                    } else if from >= 0.0 {
                        free[1] = free[1].min(from);
                    } else {
                        return None;
                    }
                }
                Some(free)
            })
            .collect()
    }

    /// The solids of the body the round face of `hole` bounds and the others.
    pub(super) fn bounded_and_others(&self, hole: &Hole) -> (Vec<Shape>, Vec<Shape>) {
        let faces = hole
            .on_cylinder()
            .and_then(|placed| Barrel::of(&self.names, &placed.face).ok())
            .map_or_default(|barrel| barrel.faces);
        self.body.solids().into_iter().partition(|solid| {
            solid.faces().any(|face| {
                faces
                    .iter()
                    .any(|own| own.is_same(&Shape::from_face(&face)))
            })
        })
    }

    /// Whether the body the round face of `hole` bounds covers the hole at `seat`.
    fn buried(&self, hole: &Hole, seat: &CylinderSeat) -> bool {
        let frame = seat.frame();
        let above = frame.origin + frame.normal * (seat.radius * CLEARANCE);
        self.bounded_and_others(hole).0.iter().any(|solid| {
            solid
                .classify_points(&[above.into()], 1e-7)
                .is_some_and(|states| states == [PointState::Inside])
        })
    }

    /// Whether the hole at `seat`, `length` deep along `direction`, would drill into the body past its hollow.
    pub(super) fn reaches_past(
        &self,
        hole: &Hole,
        tip: HoleTip,
        seat: &CylinderSeat,
        direction: Vector3<f64>,
        length: f64,
    ) -> bool {
        let end = length + tip_height(hole, tip);
        if end <= seat.radius {
            return false;
        }
        let Ok(axis) = kernel_direction(&direction) else {
            return false;
        };
        let from = geom::PlaneAxis::new(&kernel_point(&seat.center), &axis);
        Shape::cylinder(&from, hole.diameter() / 2.0, end - seat.radius).is_ok_and(|rest| {
            self.body
                .solids()
                .iter()
                .any(|solid| overlaps(solid, &rest))
        })
    }
}

/// How far the drill tip of `hole` reaches past its depth, 0 for a flat end.
pub(super) fn tip_height(hole: &Hole, tip: HoleTip) -> f64 {
    match (&hole.extent, tip) {
        (ExtrudeExtent::Blind { .. }, HoleTip::Angle { angle }) => {
            hole.diameter() / 2.0 / (angle / 2.0).tan()
        }
        _ => 0.0,
    }
}

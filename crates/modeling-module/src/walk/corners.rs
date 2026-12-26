//! Sweeps along a path with sharp corners, where the straight or smooth stretches meet in a mitre.

use super::naming::cap_name;
use super::path_part::runs_backward;
use super::sweep::{sweep_region, StartCap};
use super::sweep_path::{key, JOIN_DISTANCE, LOOSEST_JOIN, TANGENT_ANGLE};
use super::{kernel_direction, kernel_point, point3};
use crate::operation::sketch::SketchRegion;
use crate::step_error::{ProfileError, ProfileFeature};
use crate::topo::name::{CapSide, CurveFragmentKey};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::geom::{Axis, Transformation, Vector};
use occara::shape::{Edge, Face, Shape, ShapeHistory, Wire};
use sketch_solver::math;
use std::f64::consts::PI;
use uuid::Uuid;

const KERNEL: ProfileError = ProfileError::Kernel(ProfileFeature::Sweep);
/// Sharpest turn that still gets a mitre, in radians. Past it the mitre runs out into a needle.
const SHARPEST_TURN: f64 = 170.0_f64.to_radians();
/// Pieces a curve that is no line and no arc is cut into to carry a frame along it.
const PIECES: u32 = 64;

/// The place of a swept profile on the path: where it is and two directions it keeps to.
#[derive(Debug, Clone, Copy)]
struct Frame {
    at: Point3<f64>,
    along: Vector3<f64>,
    /// Across the path.
    across: Vector3<f64>,
}

/// A curve of the path in the direction the sweep runs.
#[derive(Clone)]
struct Leg {
    edge: Edge,
    key: CurveFragmentKey,
    backward: bool,
    start: (Point3<f64>, Vector3<f64>),
    end: (Point3<f64>, Vector3<f64>),
}

/// A corner of the path with the directions into it and out of it.
#[derive(Clone, Copy)]
struct Corner {
    at: Point3<f64>,
    into: Vector3<f64>,
    out: Vector3<f64>,
    /// The line the path turns about.
    axis: Vector3<f64>,
    /// How far the profile reaches from the path along `axis`, then in the plane of the turn
    /// toward its outside, the least and the most of each.
    profile: [[f64; 2]; 2],
}

/// Curves of the path between two corners, `None` at an end of the path.
struct Stretch<'a> {
    legs: &'a [Leg],
    start: Option<Corner>,
    end: Option<Corner>,
}

/// What a region is swept along.
pub(super) struct Along<'a> {
    pub edges: &'a [Edge],
    pub keys: &'a [CurveFragmentKey],
    /// A point of the profile's plane and its normal.
    pub plane: (Point3<f64>, Vector3<f64>),
    /// The profile is a circle, which may come back turned around a closed path.
    pub round: bool,
    pub closed_in_space: bool,
}

/// Whether the path along `edges`, in the order they join, turns at a corner between two of them.
pub(super) fn turns_at_corner(edges: &[Edge], closed_in_space: bool) -> bool {
    // A curve that closes on itself in a corner sweeps as it always did.
    if edges.len() < 2 {
        return false;
    }
    let key = key(Uuid::nil());
    legs(edges, &vec![key; edges.len()]).is_some_and(|legs| {
        let closed = is_closed(&legs, closed_in_space);
        (0..legs.len()).any(|i| is_corner(&legs, i, closed))
    })
}

/// Ends of a path in one sketch join only where they lie on each other.
fn is_closed(legs: &[Leg], in_space: bool) -> bool {
    let farthest = if in_space {
        LOOSEST_JOIN
    } else {
        JOIN_DISTANCE
    };
    legs.first()
        .zip(legs.last())
        .is_some_and(|(first, last)| (first.start.0 - last.end.0).norm() <= farthest)
}

/// Sweeps `region` along a path with corners, a mitre at each.
pub(super) fn mitred_sweep(
    region: &SketchRegion,
    step: Uuid,
    along: &Along<'_>,
    start: StartCap<'_>,
) -> Result<(Shape, NameRegistry), ProfileError> {
    let mut legs = legs(along.edges, along.keys).ok_or(KERNEL)?;
    let closed = is_closed(&legs, along.closed_in_space);
    let count = legs.len();
    let mut cuts: Vec<usize> = (0..count)
        .filter(|&i| is_corner(&legs, i, closed))
        .collect();
    let Some(&first) = cuts.first() else {
        return Err(KERNEL);
    };
    if closed {
        // The path starts at a corner.
        legs.rotate_left(first);
        for cut in &mut cuts {
            *cut -= first;
        }
        if let [_] = cuts[..] {
            // Its two ends meet at that corner, so it takes a second joint to close on itself.
            cuts.push(legs.len() / 2);
        }
    } else {
        if start.is_last(legs[0].start.0, legs[count - 1].end.0) {
            legs.reverse();
            legs.iter_mut().for_each(Leg::reverse);
            cuts = cuts.iter().rev().map(|cut| count - cut).collect();
        }
        cuts.insert(0, 0);
    }
    cuts.push(legs.len());

    let frames = frames(&legs).ok_or(KERNEL)?;
    if closed && !along.round {
        let last = frames[legs.len()];
        if (last.across - frames[0].across).norm() > 1e-4 {
            return Err(ProfileError::TurningPath);
        }
    }
    let profile = profile_frame(region, &legs, &frames, along.plane)?;
    let corner = |i: usize| {
        let before = if i == 0 { legs.len() } else { i } - 1;
        if !closed && (i == 0 || i == legs.len()) {
            return Ok(None);
        }
        let (at, out) = legs[i % legs.len()].start;
        let placed = (&profile, &frames[i]);
        Corner::new(at, legs[before].end.1, out, region, placed).map(Some)
    };
    let pieces = cuts
        .windows(2)
        .map(|cut| {
            let stretch = Stretch {
                legs: &legs[cut[0]..cut[1]],
                start: corner(cut[0])?,
                end: corner(cut[1])?,
            };
            let at = |leg: usize| moved(region, &profile, &frames[cut[0] + leg]);
            stretch.sweep(at, step)
        })
        .collect::<Result<Vec<_>, _>>()?;
    join(pieces.into_iter().flatten().collect(), region)
}

/// Whether the path turns at a corner before the leg at `i`.
fn is_corner(legs: &[Leg], i: usize, closed: bool) -> bool {
    let before = match i {
        0 if closed => &legs[legs.len() - 1],
        0 => return false,
        _ => &legs[i - 1],
    };
    before.end.1.angle(&legs[i].start.1) > TANGENT_ANGLE
}

fn legs(edges: &[Edge], keys: &[CurveFragmentKey]) -> Option<Vec<Leg>> {
    let ends = edges
        .iter()
        .map(Edge::curve_ends)
        .collect::<Option<Vec<_>>>()?;
    let points: Vec<[Point3<f64>; 2]> = ends
        .iter()
        .map(|ends| ends.map(|end| end.point.into()))
        .collect();
    let legs = edges.iter().zip(keys).zip(ends).zip(runs_backward(&points));
    Some(
        legs.map(|(((edge, key), ends), backward)| {
            let [start, end] = ends.map(|end| (end.point.into(), Vector3::from(end.direction)));
            let mut leg = Leg {
                edge: edge.clone(),
                key: *key,
                backward: false,
                start,
                end,
            };
            if backward {
                leg.reverse();
            }
            leg
        })
        .collect(),
    )
}

impl Leg {
    fn reverse(&mut self) {
        self.backward = !self.backward;
        std::mem::swap(&mut self.start, &mut self.end);
        self.start.1 = -self.start.1;
        self.end.1 = -self.end.1;
    }

    /// The stretch between two lengths from the leg's start.
    fn part(&self, from: f64, to: f64) -> Option<Self> {
        let length = self.edge.length()?;
        let edge = if self.backward {
            self.edge.part(length - to, length - from)?
        } else {
            self.edge.part(from, to)?
        };
        let [start, end] = edge
            .curve_ends()?
            .map(|end| (end.point.into(), Vector3::from(end.direction)));
        let mut leg = Self {
            edge,
            key: self.key,
            backward: false,
            start,
            end,
        };
        if self.backward {
            leg.reverse();
        }
        Some(leg)
    }

    /// `frame` carried from the leg's start to its end without turning about the path.
    fn carry(&self, frame: &Frame) -> Option<Frame> {
        let (at, along) = self.end;
        let across = if self.edge.is_line() {
            frame.across
        } else if let Some(axis) = self.edge.circle_axis() {
            let (x, y, z) = axis.direction().get_components();
            around(Vector3::new(x, y, z), frame.along, along, frame.across)
        } else {
            let length = self.edge.length()?;
            let step = length / f64::from(PIECES);
            let mut across = frame.across;
            for i in 0..PIECES {
                let to = if i + 1 == PIECES {
                    length
                } else {
                    step * f64::from(i + 1)
                };
                let piece = self.part(step * f64::from(i), to)?;
                // Double reflection carries the direction without turning it about the path.
                let chord = piece.end.0 - piece.start.0;
                across = reflected(across, chord);
                across = reflected(across, piece.end.1 - reflected(piece.start.1, chord));
            }
            across
        };
        // Rounding must not tilt the frame along a long path.
        let across = (across - along * across.dot(&along)).normalize();
        Some(Frame { at, along, across })
    }
}

fn reflected(v: Vector3<f64>, normal: Vector3<f64>) -> Vector3<f64> {
    let square = normal.norm_squared();
    if square <= f64::EPSILON * f64::EPSILON {
        return v;
    }
    v - normal * (2.0 * normal.dot(&v) / square)
}

/// `v` turned about the unit `axis` as `from` turns to `to`, both across the axis.
fn around(
    axis: Vector3<f64>,
    from: Vector3<f64>,
    to: Vector3<f64>,
    v: Vector3<f64>,
) -> Vector3<f64> {
    axis * v.dot(&axis) + to * v.dot(&from) + axis.cross(&to) * v.dot(&axis.cross(&from))
}

/// The frame at the start of each leg and, last, where the path ends, past the corner there on a
/// closed one.
fn frames(legs: &[Leg]) -> Option<Vec<Frame>> {
    let (at, along) = legs.first()?.start;
    let least = if along.x.abs() < 0.6 {
        Vector3::x()
    } else {
        Vector3::y()
    };
    let mut frames = vec![Frame {
        at,
        along,
        across: along.cross(&least).normalize(),
    }];
    for (i, leg) in legs.iter().enumerate() {
        let mut frame = leg.carry(&frames[i])?;
        let (at, along) = legs[(i + 1) % legs.len()].start;
        let axis = frame.along.cross(&along);
        if (at - frame.at).norm() <= LOOSEST_JOIN {
            if axis.norm() > 1e-12 {
                frame.across = around(axis.normalize(), frame.along, along, frame.across);
            }
            frame.at = at;
            frame.along = along;
        }
        frames.push(frame);
    }
    Some(frames)
}

/// The frame where the path crosses the profile's plane nearest the profile, most squarely where
/// two curves meet there.
fn profile_frame(
    region: &SketchRegion,
    legs: &[Leg],
    frames: &[Frame],
    (origin, normal): (Point3<f64>, Vector3<f64>),
) -> Result<Frame, ProfileError> {
    let centroid = point3(&region.face.centroid().ok_or(KERNEL)?);
    let plane = (
        kernel_point(&origin),
        kernel_direction(&normal).map_err(|_| KERNEL)?,
    );
    let mut best: Option<(f64, f64, Frame)> = None;
    for (leg, frame) in legs.iter().zip(frames) {
        let length = leg.edge.length().ok_or(KERNEL)?;
        let on_plane = |at: Point3<f64>| (at - origin).dot(&normal).abs() <= 1e-6;
        let mut crossings: Vec<f64> = leg.edge.crossings(&plane.0, &plane.1);
        if leg.backward {
            for at in &mut crossings {
                *at = length - *at;
            }
        }
        crossings.extend(on_plane(leg.start.0).then_some(0.0));
        crossings.extend(on_plane(leg.end.0).then_some(length));
        for at in crossings {
            let frame = if at <= 1e-6 {
                *frame
            } else {
                let to = if at >= length - 1e-6 { length } else { at };
                let part = leg.part(0.0, to).ok_or(KERNEL)?;
                part.carry(frame).ok_or(KERNEL)?
            };
            let away = (frame.at - centroid).norm();
            let square = frame.along.dot(&normal).abs();
            let nearer = best.is_none_or(|(least, most, _)| {
                away < least - 1e-6 || away < least + 1e-6 && square > most + 1e-9
            });
            if square > 1e-6 && nearer {
                best = Some((away, square, frame));
            }
        }
    }
    best.map(|(.., frame)| frame).ok_or(ProfileError::SweepFlat)
}

/// `region` carried from one frame to another.
fn moved(region: &SketchRegion, from: &Frame, to: &Frame) -> Result<SketchRegion, ProfileError> {
    let mut region = region.clone();
    let mut turn = |axis: Vector3<f64>, angle: f64| {
        if angle.abs() > 1e-12 {
            let axis = kernel_direction(&axis).map_err(|_| KERNEL)?;
            let turn = Transformation::rotation(&Axis::new(&kernel_point(&from.at), &axis), angle);
            region = region.transformed(&turn).map_err(|_| KERNEL)?;
        }
        Ok::<_, ProfileError>(())
    };
    let axis = from.along.cross(&to.along);
    let (sin, cos) = (axis.norm(), from.along.dot(&to.along));
    let across = if sin > 1e-12 {
        turn(axis, math::atan2(sin, cos))?;
        around(axis / sin, from.along, to.along, from.across)
    } else {
        if cos < 0.0 {
            turn(from.across, PI)?;
        }
        from.across
    };
    let sin = across.cross(&to.across).dot(&to.along);
    turn(to.along, math::atan2(sin, across.dot(&to.across)))?;
    shifted(&region, to.at - from.at)
}

fn shifted(region: &SketchRegion, by: Vector3<f64>) -> Result<SketchRegion, ProfileError> {
    if by.norm() <= 1e-12 {
        return Ok(region.clone());
    }
    let shift = Transformation::translation(&kernel_vector(by));
    region.transformed(&shift).map_err(|_| KERNEL)
}

impl Corner {
    /// `placed` holds the frame of `region` and the one it is carried to past the corner.
    fn new(
        at: Point3<f64>,
        into: Vector3<f64>,
        out: Vector3<f64>,
        region: &SketchRegion,
        (from, to): (&Frame, &Frame),
    ) -> Result<Self, ProfileError> {
        let turn = into.cross(&out);
        if math::atan2(turn.norm(), into.dot(&out)) > SHARPEST_TURN {
            return Err(ProfileError::CornerTooTight);
        }
        // The second joint of a path with one corner may lie where two curves run on straight.
        let axis = turn.try_normalize(1e-9).unwrap_or(to.across);
        let outside = out.cross(&axis);
        // Upright on the ground with the axis along X, where the box around it measures both ways.
        let measured = Frame {
            at: Point3::origin(),
            along: Vector3::z(),
            across: Vector3::new(to.across.dot(&axis), to.across.dot(&outside), 0.0),
        };
        let region = moved(region, from, &measured)?;
        let bounds = Shape::from_face(&region.face).bounding_box();
        let (min, max) = bounds.ok_or(KERNEL)?;
        Ok(Self {
            at,
            into,
            out,
            axis,
            profile: [[min[0], max[0]], [min[1], max[1]]],
        })
    }

    /// How much farther along the path the mitre lies for each millimeter toward the outside.
    fn slope(&self) -> f64 {
        self.into.cross(&self.out).norm() / (1.0 + self.into.dot(&self.out))
    }

    /// How far the profile reaches from the path.
    fn reach(&self) -> f64 {
        let [a, b] = self.profile.map(|[least, most]| most.max(-least));
        math::hypot(a, b)
    }

    /// How far past the corner the profile has to run to fill the mitre.
    fn overrun(&self) -> f64 {
        let filled = self.profile[1][1].max(0.0) * self.slope();
        filled + self.spare()
    }

    /// Room around the profile, so no face of what a mitre cuts off lies on one of the sweep.
    fn spare(&self) -> f64 {
        0.1 * self.reach()
    }

    /// How far before the corner the mitre begins, on the inside of the turn.
    fn lean(&self) -> f64 {
        (-self.profile[1][0]).max(0.0) * self.slope()
    }

    /// The solid past the mitre along `beyond` that a stretch loses, with its face on the mitre.
    /// `curved` where the mitre reaches into a curve, which bends away from the direction it cuts in.
    fn beyond(&self, beyond: Vector3<f64>, curved: bool) -> Result<(Shape, Face), ProfileError> {
        let reach = self.reach();
        let [along_axis, outward] = if curved {
            [[-1.2 * reach, 1.2 * reach]; 2]
        } else {
            self.profile
                .map(|[least, most]| [least - self.spare(), most + self.spare()])
        };
        // The mitre cuts the profile slanted, so it reaches farther there than across the path.
        let slanted = self.into.cross(&self.axis) + self.into * self.slope();
        let corners = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(a, b)| {
            kernel_point(&(self.at + self.axis * along_axis[a] + slanted * outward[b]))
        });
        let sides = (0..4)
            .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| KERNEL)?;
        let wire = Wire::new(&[&sides[0], &sides[1], &sides[2], &sides[3]]).map_err(|_| KERNEL)?;
        let face = wire.face().map_err(|_| KERNEL)?;
        let behind = -outward[0] * self.slope();
        let depth = self.overrun() + behind.max(0.0) + self.spare();
        let solid = (face.extrude(&kernel_vector(beyond * depth))).map_err(|_| KERNEL)?;
        Ok((solid, face))
    }
}

/// A swept solid with the names of its faces.
type Piece = (Shape, NameRegistry);

impl Stretch<'_> {
    /// Sweeps the profile, placed by `at` at the start of a leg, and cuts both ends at their
    /// mitres. In several pieces where one would lose material beside its corners.
    fn sweep(
        &self,
        at: impl Fn(usize) -> Result<SketchRegion, ProfileError>,
        step: Uuid,
    ) -> Result<Vec<Piece>, ProfileError> {
        let count = self.legs.len();
        let tight = |error: ProfileError| {
            matches!(
                error,
                ProfileError::CornerTooTight | ProfileError::SweepSelfIntersects
            )
        };
        match self.piece(&at(0)?, step) {
            Err(error) if tight(error) => {}
            whole => return Ok(vec![whole?]),
        }
        // Only the curves the mitres reach into are cut, so a run passing beside a corner stays.
        let mut head = usize::from(self.start.is_some());
        let mut tail = usize::from(self.end.is_some());
        let part = |from: usize, to: usize, start, end| {
            let legs = &self.legs[from..to];
            Stretch { legs, start, end }.piece(&at(from)?, step)
        };
        let grown = |piece: Result<Piece, ProfileError>, legs: &mut usize| match piece {
            Err(error) if tight(error) => {
                *legs += 1;
                Ok(None)
            }
            piece => piece.map(Some),
        };
        let mut ends = [None, None];
        while head + tail < count || head + tail == count && head > 0 && tail > 0 {
            if head > 0 && ends[0].is_none() {
                ends[0] = grown(part(0, head, self.start, None), &mut head)?;
                continue;
            }
            if tail > 0 && ends[1].is_none() {
                ends[1] = grown(part(count - tail, count, None, self.end), &mut tail)?;
                continue;
            }
            let mut pieces: Vec<Piece> = ends.into_iter().flatten().collect();
            if head + tail < count {
                pieces.push(part(head, count - tail, None, None)?);
            }
            return Ok(pieces);
        }
        // Without the mitres only a bend too tight for the profile is left to refuse.
        part(0, count, None, None)?;
        Err(if self.has_room() {
            ProfileError::CornerNearPath
        } else {
            ProfileError::CornerTooTight
        })
    }

    /// Whether the curves are long enough for the mitres at both ends.
    fn has_room(&self) -> bool {
        let corners = || self.start.iter().chain(&self.end);
        let reach = corners().map(Corner::reach).fold(0.0, f64::max);
        let inside = |leg: &Leg| {
            let bend = leg.edge.circle_radius();
            let shorter = bend.map_or(1.0, |radius| (1.0 - reach / radius).max(0.0));
            leg.edge.length().unwrap_or(0.0) * shorter
        };
        self.legs.iter().map(inside).sum::<f64>() > corners().map(Corner::lean).sum()
    }

    /// The legs swept in one go from `region` at their start.
    fn piece(&self, region: &SketchRegion, step: Uuid) -> Result<Piece, ProfileError> {
        let (Some(first), Some(last)) = (self.legs.first(), self.legs.last()) else {
            return Err(KERNEL);
        };
        let (start, along) = first.start;
        let (end, out) = last.end;
        let overrun = |corner: Option<Corner>| corner.map_or(0.0, |c| c.overrun());
        let (before, after) = (overrun(self.start), overrun(self.end));
        let (from, to) = (start - along * before, end + out * after);
        let line = |a: &Point3<f64>, b: &Point3<f64>| {
            Edge::line(&kernel_point(a), &kernel_point(b)).map_err(|_| KERNEL)
        };
        let mut edges = Vec::with_capacity(self.legs.len() + 2);
        for (i, leg) in self.legs.iter().enumerate() {
            let a = if i == 0 { from } else { leg.start.0 };
            let last = i + 1 == self.legs.len();
            let b = if last { to } else { leg.end.0 };
            if leg.edge.is_line() {
                edges.push((line(&a, &b)?, leg.key));
                continue;
            }
            if i == 0 && before > 0.0 {
                edges.push((line(&a, &leg.start.0)?, leg.key));
            }
            edges.push((leg.edge.clone(), leg.key));
            if last && after > 0.0 {
                edges.push((line(&leg.end.0, &b)?, leg.key));
            }
        }
        let straight = matches!(self.legs, [leg] if leg.edge.is_line());
        let (edges, keys): (Vec<Edge>, Vec<CurveFragmentKey>) = edges.into_iter().unzip();
        let spine: Vec<_> = edges.iter().map(|edge| edge as _).collect();
        let spine = Wire::new(&spine).map_err(|_| ProfileError::PathWire)?;
        let region = shifted(region, from - start)?;
        let (mut solid, mut names) =
            sweep_region(&region, step, (&spine, &edges, &keys), StartCap::At(from))
                .map_err(|_| KERNEL)?;
        if !straight && solid.self_intersects() {
            return Err(ProfileError::SweepSelfIntersects);
        }
        // The faces at the ends must come out whole, or the mitres run into each other.
        let area = region.face.area().ok_or(KERNEL)?;
        let caps = [(self.start, CapSide::Start), (self.end, CapSide::End)];
        let mut whole: Vec<(Shape, f64)> = caps
            .iter()
            .filter(|(corner, _)| corner.is_none())
            .flat_map(|(_, side)| names.resolve(&cap_name(step, &region, *side)))
            .map(|cap| (cap.shape.clone(), area))
            .collect();
        let corners = [(self.start, first, -1.0), (self.end, last, 1.0)];
        for (corner, leg, sign) in corners {
            let Some(corner) = corner else {
                continue;
            };
            let beyond = if sign > 0.0 { corner.into } else { -corner.out };
            let straight = leg.edge.is_line() && leg.edge.length() > Some(corner.lean());
            let (tool, mitre) = corner.beyond(beyond, !straight)?;
            let op = solid.subtract_op(&tool);
            let cut = op.shape().map_err(|_| KERNEL)?;
            let mitre = Shape::from_face(&mitre);
            let past = |face: &Shape| !face.is_same(&mitre) && !op.modified(face).is_empty();
            if cut.solids().len() != 1 || tool.faces().any(|f| past(&Shape::from_face(&f))) {
                return Err(ProfileError::CornerTooTight);
            }
            for (face, area) in &mut whole {
                let left = op.modified(face);
                if let [left] = &left[..] {
                    *face = left.clone();
                } else if !left.is_empty() || op.is_deleted(face) {
                    return Err(ProfileError::CornerTooTight);
                }
                let left = face.as_face().and_then(|face| face.area()).unwrap_or(0.0);
                if (left - *area).abs() > *area * 1e-6 {
                    return Err(ProfileError::CornerTooTight);
                }
            }
            let [section] = &op.modified(&mitre)[..] else {
                return Err(ProfileError::CornerTooTight);
            };
            let area = section.as_face().and_then(|face| face.area());
            whole.push((section.clone(), area.ok_or(KERNEL)?));
            names.apply_history(&op, &cut);
            solid = cut;
        }
        Ok((solid, names))
    }
}

fn kernel_vector(v: Vector3<f64>) -> Vector {
    Vector::new(v.x, v.y, v.z)
}

/// The pieces as one solid, refused where they run into each other.
fn join(pieces: Vec<Piece>, region: &SketchRegion) -> Result<Piece, ProfileError> {
    let mut names = NameRegistry::default();
    let mut solids = Vec::with_capacity(pieces.len());
    for (solid, own) in pieces {
        names.merge(own);
        solids.push(solid);
    }
    let volume: f64 = solids.iter().map(Shape::volume).sum();
    let (first, rest) = solids.split_first().ok_or(KERNEL)?;
    let op = first.fuse_all_op(rest);
    let whole = op.shape().map_err(|_| KERNEL)?;
    let area = region.face.area().ok_or(KERNEL)?;
    // Against the profile's size, since a crossing is little beside a long sweep.
    if (whole.volume() - volume).abs() > area * area.sqrt() * 1e-2 {
        return Err(ProfileError::SweepSelfIntersects);
    }
    if whole.solids().len() != 1 || !whole.shells_are_closed() {
        return Err(KERNEL);
    }
    names.apply_history(&op, &whole);
    Ok((whole, names))
}

//! Where a sheet ends at a picked edge.

use super::super::point3;
use crate::snap::FaceNormal;
use crate::step_error::{EdgeRefusal, Length};
use nalgebra::{Point3, Vector3};
use occara::shape::{Edge, Face, Shape, Vertex};
use std::f64::consts::FRAC_PI_2;

/// Lengths up to this much apart count as equal, in mm.
const SAME: f64 = 1e-5;
/// Directions up to this many radians apart count as equal.
const ALONG: f64 = 1e-4;
/// How many times its thickness a sheet reaches behind its rim at least.
const SLENDER: f64 = 3.0;
/// Points measured along a curve. The furthest one misses the end of a half circle by less than 0.04 %.
const ALONG_CURVE: usize = 65;
/// Edges of a sheet's outline looked at from an end of its rim.
const OUTLINE: usize = 32;

/// How the sheet goes on at an end of a rim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    /// A square corner with nothing past it as far as the next edge runs straight.
    Square,
    /// A corner of another angle or a rounded one, with nothing past it.
    Slanted,
    /// A square corner past which the sheet gets narrower before the bend starts.
    Narrows,
    /// A bend, a wall or more of the sheet.
    RunsOn,
}

/// The rim of a sheet at a picked edge, seen from the side of the edge with the sheet to its left.
pub(super) struct Rim {
    pub start: Point3<f64>,
    /// Along the edge.
    pub along: Vector3<f64>,
    /// Out of the sheet, across the edge.
    pub out: Vector3<f64>,
    /// Out of the face the edge bounds.
    pub up: Vector3<f64>,
    pub length: f64,
    pub thickness: f64,
    /// How far the sheet reaches back from the edge.
    pub width: f64,
    /// At the start and the end of the edge.
    ends: [End; 2],
    /// How far the side of the sheet runs straight back from each square end.
    straight: [f64; 2],
    /// Whether the sheet leaves its plane at the edge after each end, as where an earlier flange bends.
    pub leaves: [bool; 2],
    /// The outline of the sheet from each end as far as it runs back, as points `[in from the end, back
    /// from the edge]`.
    next: [Vec<[f64; 2]>; 2],
    pub corners: [Vertex; 2],
    /// The narrow face between the two sides of the sheet.
    pub face: Shape,
    /// Where along the edge the sheet has its thickness.
    even: Vec<[f64; 2]>,
}

impl Rim {
    pub(super) fn of(body: &Shape, edge: &Edge) -> Result<Self, EdgeRefusal> {
        if !edge.is_line() {
            return Err(EdgeRefusal::Curved);
        }
        let bounded = beside(body, edge);
        let [a, b] = bounded.as_slice() else {
            return Err(EdgeRefusal::NoRim);
        };
        let (Some(up), Some(out)) = (FaceNormal::Outward.of(a), FaceNormal::Outward.of(b)) else {
            return Err(EdgeRefusal::Rounded);
        };
        let concave = |ends: ([f64; 3], [f64; 3])| {
            (Point3::from(ends.1) - Point3::from(ends.0))
                .cross(&up)
                .dot(&out)
                <= 0.0
        };
        if a.edge_ends(edge).is_none_or(concave) {
            return Err(EdgeRefusal::NoRim);
        }
        if up.dot(&out).abs() > ALONG {
            return Err(EdgeRefusal::SlantedRim);
        }
        // Either face may be the rim. The sheet is the one that reaches further back for its thickness.
        let sheets = [(a, up, b, out), (b, out, a, up)]
            .into_iter()
            .filter_map(|(side, up, rim, out)| Back::of(body, edge, (side, up), (rim, out)))
            .max_by(|a, b| a.slenderness().total_cmp(&b.slenderness()));
        sheets.ok_or(EdgeRefusal::Uneven)?.rim()
    }

    /// Whether the sheet has its thickness all the way between `from` and `to` along the edge.
    pub(super) fn is_even(&self, from: f64, to: f64) -> bool {
        self.even
            .iter()
            .any(|[start, end]| *start <= from + SAME && *end >= to - SAME)
    }

    /// How the sheet goes on at an end for a bend that starts `setback` behind the edge.
    pub(super) fn end(&self, end: usize, setback: f64) -> End {
        match self.ends[end] {
            End::Square if setback <= self.straight[end] + SAME => End::Square,
            End::Square if self.reaches_back(end, setback) > SAME => End::Narrows,
            End::Square => End::RunsOn,
            kind => kind,
        }
    }

    /// How far in from an end the sheet, or the flat part beside a bend, reaches `back` from the edge.
    /// Not above 0 where it does so at the end itself.
    pub(super) fn reaches_back(&self, end: usize, back: f64) -> f64 {
        let next = &self.next[end];
        let crossing = next.windows(2).find(|pair| pair[1][1] >= back);
        match (crossing, next.last()) {
            (Some(&[from, to]), _) => {
                let share = (back - from[1]) / (to[1] - from[1]).max(f64::MIN_POSITIVE);
                share.clamp(0.0, 1.0).mul_add(to[0] - from[0], from[0])
            }
            (_, Some(last)) => last[0],
            _ => 0.0,
        }
    }

    /// The point `along` the edge from its start, `out` of the sheet and `up` from the face the edge bounds.
    pub(super) fn at(&self, along: f64, out: f64, up: f64) -> Point3<f64> {
        self.start + self.along * along + self.out * out + self.up * up
    }
}

/// The faces of `body` that `edge` bounds.
fn beside(body: &Shape, edge: &Edge) -> Vec<Face> {
    let edge = Shape::from_edge(edge);
    body.faces()
        .filter(|face| face.edges().any(|e| Shape::from_edge(&e).is_same(&edge)))
        .collect()
}

/// One reading of the two faces at an edge: a sheet's side, its rim and what lies across the rim.
struct Back<'a> {
    body: &'a Shape,
    edge: &'a Edge,
    side: &'a Face,
    rim: &'a Face,
    at: Rim,
    /// Whether a flat face as wide as the rim is thick lies across it.
    broken: bool,
}

impl<'a> Back<'a> {
    /// `None` when no edge of the `rim` runs along `edge` across from it.
    fn of(
        body: &'a Shape,
        edge: &'a Edge,
        (side, up): (&'a Face, Vector3<f64>),
        (rim, out): (&'a Face, Vector3<f64>),
    ) -> Option<Self> {
        let (start, end) = side.edge_ends(edge)?;
        let (start, end) = (Point3::from(start), Point3::from(end));
        let length = (end - start).norm();
        let along = (end - start) / length;
        let across: Vec<(f64, [f64; 2], Edge)> = rim
            .edges()
            .filter(Edge::is_line)
            .filter_map(|other| {
                let (a, b) = rim.edge_ends(&other)?;
                let (a, b) = (Point3::from(a) - start, Point3::from(b) - start);
                let deep = -a.dot(&up);
                let level = (deep + b.dot(&up)).abs() <= SAME;
                let mut span = [a.dot(&along), b.dot(&along)];
                span.sort_by(f64::total_cmp);
                let covers = span[1].min(length) - span[0].max(0.0) > SAME;
                (level && covers && deep > SAME).then_some((deep, span, other))
            })
            .collect();
        let thickness = across
            .iter()
            .map(|(deep, ..)| *deep)
            .min_by(f64::total_cmp)?;
        let across: Vec<_> = across
            .into_iter()
            .filter(|(deep, ..)| deep - thickness <= SAME)
            .collect();
        let broken = across.iter().any(|(_, _, other)| {
            beside(body, other).iter().any(|face| {
                !Shape::from_face(face).is_same(&Shape::from_face(rim))
                    && FaceNormal::Outward
                        .of(face)
                        .is_none_or(|normal| normal.dot(&up) > ALONG - 1.0)
            })
        });
        let width = side
            .edges()
            .flat_map(|edge| along_curve(&edge))
            .map(|p| -(p - start).dot(&out))
            .fold(0.0, f64::max);
        let (first, last) = edge.endpoints()?;
        let near = |v: &Vertex, p: &Point3<f64>| (point3(&v.point()) - p).norm();
        let corners = if near(&first, &start) <= near(&last, &start) {
            [first, last]
        } else {
            [last, first]
        };
        Some(Self {
            body,
            edge,
            side,
            rim,
            at: Rim {
                start,
                along,
                out,
                up,
                length,
                thickness,
                width,
                ends: [End::Square; 2],
                straight: [0.0; 2],
                leaves: [false; 2],
                next: [Vec::new(), Vec::new()],
                corners,
                face: Shape::from_face(rim),
                even: joined(across.into_iter().map(|(_, span, _)| span).collect()),
            },
            broken,
        })
    }

    fn slenderness(&self) -> f64 {
        self.at.width / self.at.thickness
    }

    fn rim(self) -> Result<Rim, EdgeRefusal> {
        let mut at = self.at;
        if at.length < at.thickness * (1.0 - SAME) {
            return Err(EdgeRefusal::Across);
        }
        if at.width < at.thickness * SLENDER {
            return Err(EdgeRefusal::TooThick(Length::mm(at.thickness)));
        }
        if self.broken {
            return Err(EdgeRefusal::BrokenRim);
        }
        for i in 0..2 {
            let (corner, at_end) = (&at.corners[i], i == 1);
            let turn = turn(self.side, self.edge, corner, &at.up, at_end);
            // The rim's own boundary runs the other way.
            let down = self::turn(self.rim, self.edge, corner, &at.out, !at_end);
            let free = down.is_some_and(|(turn, _)| (turn - FRAC_PI_2).abs() <= ALONG);
            let Some((turn, next)) = turn else {
                at.ends[i] = End::RunsOn;
                continue;
            };
            // The wall of a round corner stands square on the sheet, a bend goes on from it.
            let middle = next.sample(3).and_then(|points| points.into_iter().nth(1));
            at.leaves[i] = beside(self.body, &next).iter().any(|face| {
                let normal = middle.as_ref().and_then(|point| face.normal_at(point));
                !Shape::from_face(face).is_same(&Shape::from_face(self.side))
                    && normal.is_none_or(|normal| {
                        Vector3::from(<[f64; 3]>::from(normal.get_components()))
                            .dot(&at.up)
                            .abs()
                            > ALONG
                    })
            });
            let (origin, inward) = if at_end {
                (at.at(at.length, 0.0, 0.0), -at.along)
            } else {
                (at.start, at.along)
            };
            let seen = |p: &Point3<f64>| [(p - origin).dot(&inward), -(p - origin).dot(&at.out)];
            let line = next.is_line();
            let run = outline(self.side, next, corner, &at.up, at_end, seen);
            let middle = run[0].middle();
            at.ends[i] = if !free {
                End::RunsOn
            } else if (turn - FRAC_PI_2).abs() <= ALONG {
                if line {
                    let on =
                        |(i, s): &(usize, &Stretch)| s.line && (*i == 0 || s.turn.abs() <= ALONG);
                    let straight = run.iter().enumerate().take_while(on).last();
                    at.straight[i] = straight.map_or(0.0, |(_, s)| s.back());
                    End::Square
                } else if middle[0] >= -SAME {
                    End::Slanted
                } else {
                    End::RunsOn
                }
            } else if turn > ALONG || (turn >= -ALONG && middle[1] > SAME) {
                // A rounded corner starts straight on and turns to the sheet.
                End::Slanted
            } else {
                End::RunsOn
            };
            at.next[i] = run.into_iter().flat_map(|stretch| stretch.points).collect();
        }
        Ok(at)
    }
}

/// How far the boundary of `face` turns at `corner`, where `edge` ends or else starts, to the left
/// seen against `normal`, with the edge it meets there.
fn turn(
    face: &Face,
    edge: &Edge,
    corner: &Vertex,
    normal: &Vector3<f64>,
    at_end: bool,
) -> Option<(f64, Edge)> {
    let (own, vertex) = (Shape::from_edge(edge), Shape::from_vertex(corner));
    let next = face.edges().find(|other| {
        let other = Shape::from_edge(other);
        !other.is_same(&own)
            && other
                .vertices()
                .any(|v| Shape::from_vertex(&v).is_same(&vertex))
    })?;
    let tangent = |edge: &Edge| face.edge_tangent(edge, corner).map(Vector3::from);
    let (here, there) = (tangent(edge)?, tangent(&next)?);
    let (from, to) = if at_end { (here, there) } else { (there, here) };
    Some((from.cross(&to).dot(normal).atan2(from.dot(&to)), next))
}

/// One edge of the outline of a sheet.
struct Stretch {
    /// How far the outline turns to it from the edge before.
    turn: f64,
    line: bool,
    /// In the order they are passed.
    points: Vec<[f64; 2]>,
}

impl Stretch {
    fn middle(&self) -> [f64; 2] {
        let middle = self.points.get(self.points.len() / 2);
        middle.copied().unwrap_or_default()
    }

    fn back(&self) -> f64 {
        self.points.last().map_or(0.0, |p| p[1])
    }
}

/// The boundary of `face` from `edge` on, away from `corner`, as long as it runs further back, and `edge`
/// itself in any case. `seen` gives points as `[in from the end, back from the edge]`.
fn outline(
    face: &Face,
    edge: Edge,
    corner: &Vertex,
    normal: &Vector3<f64>,
    at_end: bool,
    seen: impl Fn(&Point3<f64>) -> [f64; 2],
) -> Vec<Stretch> {
    let mut run: Vec<Stretch> = Vec::new();
    let mut corner = corner.clone();
    let mut next = Some((0.0, edge));
    while let Some((turn, edge)) = next.filter(|_| run.len() < OUTLINE) {
        let mut points: Vec<[f64; 2]> = along_curve(&edge).iter().map(&seen).collect();
        let from = seen(&point3(&corner.point()));
        let far = |p: Option<&[f64; 2]>| p.map(|p| (p[0] - from[0]).hypot(p[1] - from[1]));
        if far(points.first()) > far(points.last()) {
            points.reverse();
        }
        let line = edge.is_line();
        let stretch = Stretch { turn, line, points };
        if run
            .last()
            .is_some_and(|last| stretch.back() <= last.back() + SAME)
        {
            break;
        }
        run.push(stretch);
        let Some((first, last)) = edge.endpoints() else {
            break;
        };
        corner = if Shape::from_vertex(&first).is_same(&Shape::from_vertex(&corner)) {
            last
        } else {
            first
        };
        next = self::turn(face, &edge, &corner, normal, at_end);
    }
    run
}

/// Points along `edge` from one end to the other, only its ends when it is straight.
fn along_curve(edge: &Edge) -> Vec<Point3<f64>> {
    let count = if edge.is_line() { 2 } else { ALONG_CURVE };
    let points = edge.sample(count).unwrap_or_default();
    points.iter().map(point3).collect()
}

/// The stretches `spans` cover together.
fn joined(mut spans: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut covered: Vec<[f64; 2]> = Vec::new();
    for [from, to] in spans {
        match covered.last_mut() {
            Some(last) if from <= last[1] + SAME => last[1] = last[1].max(to),
            _ => covered.push([from, to]),
        }
    }
    covered
}

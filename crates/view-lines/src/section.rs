//! Cuts solids open along a plane square to the viewer: the outline of the cut, what fills it and
//! its hatching.

use crate::candidates::{Candidate, Exact, FLAT};
use crate::frame::Sheet;
use crate::outlines::{rounded, Outline, Place};
use crate::solid::{EdgeCurve, ModelFace, Solid, Surface};
use crate::vector::{add, cross, cross2, dot2, length2, lerp, scale, sub2, V2, V3};
use crate::{Item, LineKind, Source};
use std::collections::HashMap;
use std::f64::consts::TAU;

/// How close to the plane, in millimeters, something still counts as before it, so a face that
/// lies in the plane goes and what stands on it is cut there.
pub const NEAR: f64 = FLAT;
/// Heights closer than this are one, in millimeters.
const SAME: f64 = 1e-6;
/// How far a point of a straight cut may lie from it.
const STRAIGHT: f64 = 1e-5;
/// The most hatch lines of one solid, those of a larger one lie farther apart.
const MOST: f64 = 4000.0;

/// How a cut face is filled with parallel lines.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hatch {
    /// The way of its lines, counterclockwise from the right, in radians.
    pub turn: f64,
    /// Millimeters of the model between two of them.
    pub spacing: f64,
}

/// A plane square to the viewer that cuts what lies before it away.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    /// How near to the viewer it lies, as [`crate::Frame::project`] gives it.
    pub depth: f64,
    /// How the cut of each solid is hatched, in the order they come. One with none stands whole,
    /// unless all of it lies before the plane.
    pub hatches: Vec<Option<Hatch>>,
}

/// Where the plane cuts the round edges of a solid: on the sides of the triangles, and on the edge
/// itself. The outlines of the faces on both sides end there.
#[derive(Debug, Default)]
pub struct Corners(Vec<[V2; 2]>);

impl Corners {
    pub fn of(solid: &Solid, sheet: &Sheet, depth: f64) -> Self {
        let mut corners = Vec::new();
        for edge in &solid.edges {
            let EdgeCurve::Circle {
                center,
                axis,
                radius,
            } = edge.curve
            else {
                continue;
            };
            let (middle, axis) = (sheet.project(center), sheet.turned(axis));
            // The way across the circle to where it is nearest to the viewer.
            let tilt = length2([axis[0], axis[1]]);
            if tilt < FLAT {
                continue;
            }
            let near = [-axis[2] * axis[0] / tilt, -axis[2] * axis[1] / tilt, tilt];
            let side = cross(axis, near);
            let far = ((depth - middle[2]) / tilt).clamp(-radius, radius);
            let away = (radius * radius - far * far).max(0.0).sqrt();
            for ends in edge.points.windows(2) {
                let ends = [ends[0], ends[1]].map(|end| sheet.project(end));
                let [a, b] = ends.map(|end| end[2] - depth);
                if (a < -FLAT) == (b < -FLAT) {
                    continue;
                }
                let on_side = lerp(ends[0], ends[1], (a / (a - b)).clamp(0.0, 1.0));
                let on_side = [on_side[0], on_side[1]];
                let [one, other] = [away, -away].map(|away| {
                    let [x, y, _] = add(add(middle, scale(near, far)), scale(side, away));
                    [x, y]
                });
                let off = |at: V2| length2(sub2(at, on_side));
                let exact = if off(one) <= off(other) { one } else { other };
                corners.push([on_side, exact]);
            }
        }
        corners.sort_by(|a, b| a[0][0].total_cmp(&b[0][0]));
        Self(corners)
    }

    /// The place on the edge for the end `on_side` of an outline.
    fn exact(&self, on_side: V2) -> Option<V2> {
        let first = (self.0).partition_point(|corner| corner[0][0] < on_side[0] - SAME);
        (self.0[first..].iter())
            .take_while(|corner| corner[0][0] <= on_side[0] + SAME)
            .find(|corner| length2(sub2(corner[0], on_side)) <= SAME)
            .map(|corner| corner[1])
    }
}

/// What the cut through one face adds to `out`, set onto the exact surface where the face has one.
/// The sides of the cut as the triangles have them go to `sides`.
pub fn contour(
    outline: &Outline,
    face: &ModelFace,
    from: Source,
    (sheet, depth): (&Sheet, f64),
    corners: &Corners,
    sides: &mut Vec<[V2; 2]>,
    out: &mut Vec<Candidate>,
) {
    let flat = |[x, y, _]: V3| [x, y];
    for chain in outline.chains() {
        let on_sides: Vec<V2> = (chain.iter())
            .map(|&i| flat(sheet.project(outline.crossings[i].on_side)))
            .collect();
        sides.extend(on_sides.windows(2).map(|ends| [ends[0], ends[1]]));
        let mut places: Vec<Place> = (chain.iter())
            .map(|&i| {
                let crossing = &outline.crossings[i];
                let [x, y, _] = sheet.project(crossing.point);
                let [right, up, _] = sheet.turned(crossing.normal);
                let l = length2([right, up]);
                Place {
                    at: [x, y, depth],
                    out: if l > 1e-9 {
                        [right / l, up / l]
                    } else {
                        [0.0; 2]
                    },
                }
            })
            .collect();
        let last = places.len() - 1;
        if last == 0 {
            continue;
        }
        if chain[0] != chain[last] {
            for end in [0, last] {
                if let Some([x, y]) = corners.exact(on_sides[end]) {
                    places[end].at = [x, y, depth];
                }
            }
        }
        let candidate = Candidate {
            off: face.off,
            own: 0.0,
            ..curve(&places, face.surface, sheet, depth, from)
        };
        if candidate.drawn() {
            out.push(candidate);
        }
    }
}

const fn candidate(points: Vec<V3>, exact: Exact, from: Source) -> Candidate {
    Candidate {
        points,
        on_mesh: Vec::new(),
        outward: Vec::new(),
        own: 0.0,
        exact,
        kind: LineKind::Edge,
        from,
        off: 0.0,
    }
}

/// The curve the plane cuts out of `surface`, along `places`.
fn curve(places: &[Place], surface: Surface, sheet: &Sheet, depth: f64, from: Source) -> Candidate {
    let line = |ends: [V2; 2]| {
        let points = ends.map(|[x, y]| [x, y, depth]).to_vec();
        candidate(points, Exact::Line, from)
    };
    let flat = |place: &Place| [place.at[0], place.at[1]];
    let ends = [flat(&places[0]), flat(&places[places.len() - 1])];
    match conic(surface, sheet, depth) {
        Some(Conic::Round {
            center,
            major,
            ratio,
        }) => {
            let points: Vec<V3> = places.iter().map(|place| place.at).collect();
            let turns = turns(places.iter().map(flat), center, major, ratio);
            let exact = Exact::Round {
                center,
                major,
                ratio,
                turns,
            };
            return candidate(points, exact, from);
        }
        Some(Conic::Lines { at, along, apart }) => {
            let across = [-along[1], along[0]];
            return line(ends.map(|end| {
                let away = sub2(end, at);
                let (far, side) = (dot2(away, along), apart.copysign(dot2(away, across)));
                [0, 1].map(|axis| at[axis] + along[axis] * far + across[axis] * side)
            }));
        }
        None => {}
    }
    let along = sub2(ends[1], ends[0]);
    let length = length2(along);
    let is_straight = length > STRAIGHT
        && (places.iter())
            .all(|place| (cross2(along, sub2(flat(place), ends[0])) / length).abs() < STRAIGHT);
    if surface == Surface::Plane || is_straight {
        return line(ends);
    }
    Candidate {
        kind: LineKind::Edge,
        outward: Vec::new(),
        ..rounded(places, from)
    }
}

/// What the plane cuts out of a surface with a formula.
enum Conic {
    /// As in [`Exact::Round`].
    Round { center: V2, major: V2, ratio: f64 },
    /// Two lines on either side of one through `at`.
    Lines { at: V2, along: V2, apart: f64 },
}

fn conic(surface: Surface, sheet: &Sheet, depth: f64) -> Option<Conic> {
    let circle = |center: V2, radius: f64| Conic::Round {
        center,
        major: [radius, 0.0],
        ratio: 1.0,
    };
    match surface {
        Surface::Cylinder { at, axis, radius } => {
            let (at, axis) = (sheet.project(at), sheet.turned(axis));
            let away = depth - at[2];
            let flat = [axis[0], axis[1]];
            let tilt = length2(flat);
            if axis[2].abs() < FLAT {
                return Some(Conic::Lines {
                    at: [at[0], at[1]],
                    along: flat.map(|side| side / tilt),
                    apart: (radius * radius - away * away).max(0.0).sqrt(),
                });
            }
            let center = [0, 1].map(|i| at[i] + axis[i] * away / axis[2]);
            if tilt < FLAT {
                return Some(circle(center, radius));
            }
            let ratio = axis[2].abs();
            Some(Conic::Round {
                center,
                major: flat.map(|side| side / tilt * radius / ratio),
                ratio,
            })
        }
        Surface::Cone {
            at,
            axis,
            slope,
            apex,
        } => {
            let (at, axis) = (sheet.project(at), sheet.turned(axis));
            let height = (depth - at[2]) * axis[2].signum();
            let radius = (slope * (height - apex)).abs();
            (length2([axis[0], axis[1]]) < FLAT).then(|| circle([at[0], at[1]], radius))
        }
        Surface::Sphere { center, radius } => {
            let [x, y, near] = sheet.project(center);
            let away = depth - near;
            let square = radius * radius - away * away;
            (square > 0.0).then(|| circle([x, y], square.sqrt()))
        }
        Surface::Plane | Surface::Free => None,
    }
}

/// How far around a circle or an ellipse each of `points` lies, going on without jumps.
fn turns(points: impl Iterator<Item = V2>, center: V2, major: V2, ratio: f64) -> Vec<f64> {
    let square = dot2(major, major);
    let minor = [-major[1], major[0]];
    let mut turns: Vec<f64> = Vec::new();
    for point in points {
        let from = sub2(point, center);
        let turn = crate::math::atan2(
            dot2(from, minor) / (square * ratio),
            dot2(from, major) / square,
        );
        let turn = turns.last().map_or(turn, |last: &f64| {
            let step = turn - last;
            last + step - (step / TAU).round() * TAU
        });
        turns.push(turn);
    }
    turns
}

/// One side of the cut through a solid, leading up.
#[derive(Debug, Clone, Copy)]
struct Side {
    /// The numbers of the rows it leads from and to.
    rows: [usize; 2],
    ends: [V2; 2],
}

impl Side {
    fn at(&self, y: f64) -> f64 {
        let [a, b] = self.ends;
        a[0] + (b[0] - a[0]) * ((y - a[1]) / (b[1] - a[1])).clamp(0.0, 1.0)
    }
}

/// Fills the cut through one solid with trapezoids, going up over the ends of its sides. A place is
/// within the cut when an odd number of sides lies to its left.
#[derive(Debug, Default)]
pub struct Sweep {
    /// The heights at which sides end.
    rows: Vec<f64>,
    /// By the row they start at.
    sides: Vec<Side>,
    row: usize,
    next: usize,
    active: Vec<usize>,
    /// Each pair of sides with something between them, and the row it started at.
    open: HashMap<[usize; 2], usize>,
    /// The corners of each trapezoid, around it.
    pub pieces: Vec<[V2; 4]>,
}

impl Sweep {
    pub fn over(sides: &[[V2; 2]]) -> Self {
        let mut heights: Vec<f64> = sides.iter().flatten().map(|end| end[1]).collect();
        heights.sort_by(f64::total_cmp);
        let mut rows: Vec<f64> = Vec::new();
        for height in heights {
            if rows.last().is_none_or(|last| height - last > SAME) {
                rows.push(height);
            }
        }
        let row = |y: f64| rows.partition_point(|row| *row <= y).saturating_sub(1);
        let mut sides: Vec<Side> = (sides.iter())
            .filter_map(|&[a, b]| {
                let ends = if a[1] <= b[1] { [a, b] } else { [b, a] };
                let rows = ends.map(|end| row(end[1]));
                (rows[0] < rows[1]).then_some(Side { rows, ends })
            })
            .collect();
        sides.sort_by_key(|side| side.rows[0]);
        Self {
            rows,
            sides,
            ..Self::default()
        }
    }

    /// Goes one row up and says how many sides it looked at, `None` at the top.
    pub fn advance(&mut self) -> Option<usize> {
        let row = self.row;
        let from = *self.rows.get(row)?;
        let sides = &self.sides;
        self.active.retain(|&side| sides[side].rows[1] > row);
        while sides.get(self.next).is_some_and(|side| side.rows[0] == row) {
            self.active.push(self.next);
            self.next += 1;
        }
        let middle = self.rows.get(row + 1).map_or(from, |to| from.midpoint(*to));
        self.active
            .sort_by(|&a, &b| sides[a].at(middle).total_cmp(&sides[b].at(middle)));
        let pairs = self.active.as_chunks().0;
        let mut open = HashMap::with_capacity(pairs.len());
        for pair in pairs {
            open.insert(*pair, self.open.remove(pair).unwrap_or(row));
        }
        // What does not go on ends here.
        for (pair, start) in std::mem::replace(&mut self.open, open) {
            let [left, right] = pair.map(|side| sides[side]);
            let low = self.rows[start];
            let corner = |side: Side, y: f64| [side.at(y), y];
            self.pieces.push([
                corner(left, low),
                corner(right, low),
                corner(right, from),
                corner(left, from),
            ]);
        }
        self.row += 1;
        Some(self.active.len() + 1)
    }
}

/// The hatch lines within `sides`, those of one height lined up through all solids.
pub fn hatching(sides: &[[V2; 2]], hatch: Hatch, depth: f64, solid: u32) -> Vec<Candidate> {
    let (sin, cos) = crate::math::sin_cos(hatch.turn);
    let (along, up) = ([cos, sin], [-sin, cos]);
    let turned: Vec<[V2; 2]> = (sides.iter())
        .map(|ends| ends.map(|end| [dot2(end, along), dot2(end, up)]))
        .collect();
    let heights = || turned.iter().flatten().map(|end| end[1]);
    let low = heights().fold(f64::INFINITY, f64::min);
    let high = heights().fold(f64::NEG_INFINITY, f64::max);
    if low >= high || hatch.spacing <= 0.0 {
        return Vec::new();
    }
    let spacing = hatch.spacing.max((high - low) / MOST);
    // Off the lines a model likes to have, so none runs through a corner.
    let shift = spacing * 0.381_966;
    let mut crossings: Vec<(i64, f64)> = Vec::new();
    for [a, b] in turned {
        let (a, b) = if a[1] <= b[1] { (a, b) } else { (b, a) };
        let first = ((a[1] - shift) / spacing).ceil() as i64;
        let last = ((b[1] - shift) / spacing).ceil() as i64;
        crossings.extend((first..last).map(|row| {
            let t = (row as f64 * spacing + shift - a[1]) / (b[1] - a[1]);
            (row, a[0] + (b[0] - a[0]) * t)
        }));
    }
    crossings.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let from = Source {
        solid,
        item: Item::Hatch,
    };
    let mut lines = Vec::new();
    for row in crossings.chunk_by(|a, b| a.0 == b.0) {
        // A gap in the sides would hatch what is not cut.
        if row.len() % 2 == 1 {
            continue;
        }
        for pair in row.as_chunks::<2>().0 {
            let ends = pair.map(|(row, far)| {
                let height = row as f64 * spacing + shift;
                [
                    along[0] * far + up[0] * height,
                    along[1] * far + up[1] * height,
                    depth,
                ]
            });
            let line = Candidate {
                kind: LineKind::Hatch,
                ..candidate(ends.to_vec(), Exact::Line, from)
            };
            if line.drawn() {
                lines.push(line);
            }
        }
    }
    lines
}

/// The stretches of `candidate` behind the plane at `depth`.
pub fn behind(candidate: &Candidate, depth: f64) -> Vec<(f64, f64)> {
    let limit = depth - NEAR;
    let mut kept: Vec<(f64, f64)> = Vec::new();
    for (i, ends) in candidate.points.windows(2).enumerate() {
        let [a, b] = [ends[0][2] - limit, ends[1][2] - limit];
        let at = |t: f64| i as f64 + t;
        let (from, to) = match (a < 0.0, b < 0.0) {
            (true, true) => (0.0, 1.0),
            (true, false) => (0.0, a / (a - b)),
            (false, true) => (a / (a - b), 1.0),
            (false, false) => continue,
        };
        match kept.last_mut() {
            Some(last) if from == 0.0 && last.1 >= at(0.0) => last.1 = at(to),
            _ => kept.push((at(from), at(to))),
        }
    }
    kept
}

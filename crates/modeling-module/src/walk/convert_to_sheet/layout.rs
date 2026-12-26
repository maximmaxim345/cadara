//! Where the walls of a hollow body lie once the sheet is flat, to see which of them would share a spot.

use super::super::point3;
use super::walls::{Wall, Walls};
use super::SAME;
use nalgebra::{Matrix3, Point3, Vector3};
use occara::shape::Shape;
use sketch_solver::math;
use std::collections::VecDeque;

/// How far two walls reach into each other at least to share a spot, in mm.
const DEEP: f64 = 1e-2;
/// The least square of the sine between two sides that still have one corner.
const BENT: f64 = 1e-6;

/// A corner of a wall's outline, with the edge that starts there when another wall hangs on it.
struct Corner {
    at: Point3<f64>,
    edge: Option<usize>,
}

/// The K factor Flat pattern starts with.
const K_FACTOR: f64 = 0.44;

/// How far a side of an outline moves into its wall.
#[derive(Clone, Copy)]
enum Trim {
    Rim(f64),
    /// Beside another wall to the line where the insides of both meet, and from there by the setback.
    Edge {
        line: f64,
        setback: f64,
    },
}

impl Trim {
    fn whole(self) -> f64 {
        match self {
            Self::Rim(deep) => deep,
            Self::Edge { line, setback } => line + setback,
        }
    }
}

/// The outlines of all walls, laid flat one after another.
pub struct Layout<'a> {
    walls: &'a Walls,
    bend_radius: f64,
    gap: f64,
    /// The closed lines around the front of each wall, the wall on their left.
    outlines: Vec<Vec<Vec<Corner>>>,
}

/// A wall in the plane of the first one, up to where the bend it hangs on starts.
pub struct Laid {
    wall: usize,
    /// The edge it hangs on.
    on: Option<usize>,
    turn: Matrix3<f64>,
    shift: Vector3<f64>,
    sides: Vec<[[f64; 2]; 2]>,
    /// The same a little smaller.
    within: Vec<[[f64; 2]; 2]>,
    bounds: [[f64; 2]; 2],
}

impl Laid {
    fn meets(&self, other: &Self) -> bool {
        let [low, high] = &self.bounds;
        let [other_low, other_high] = &other.bounds;
        if (0..2).any(|axis| low[axis] > other_high[axis] || other_low[axis] > high[axis]) {
            return false;
        }
        let crosses = || {
            let mut own = self.within.iter();
            own.any(|a| other.sides.iter().any(|b| cross(a, b)))
        };
        self.within.iter().any(|[at, _]| holds(&other.sides, at))
            || other.sides.iter().any(|[at, _]| holds(&self.within, at))
            || crosses()
    }
}

impl<'a> Layout<'a> {
    pub fn new(walls: &'a Walls, bend_radius: f64, gap: f64) -> Self {
        let outlines = (0..walls.all.len()).map(|wall| outline(walls, wall));
        Self {
            walls,
            bend_radius,
            gap,
            outlines: outlines.collect(),
        }
    }

    /// The picked wall, which stays where it is.
    pub fn first(&self) -> Laid {
        self.placed(0, None, &[], Matrix3::identity(), Vector3::zeros())
    }

    /// The wall that hangs on `laid` over `edge`.
    pub fn next(&self, laid: &Laid, edge: usize) -> Laid {
        let on = &self.walls.edges[edge];
        let from = usize::from(on.walls[1] == laid.wall);
        let to = 1 - from;
        // Turned around the line where the insides meet until both lie in one plane, then moved by what the bend
        // takes more or less than the two setbacks.
        let turn = on.axis * on.axis.transpose() - on.into[from] * on.into[to].transpose()
            + on.out[from] * on.out[to].transpose();
        let turned = 2.0 * math::atan2(on.tan, 1.0);
        let length = K_FACTOR.mul_add(self.walls.thickness, self.bend_radius) * turned;
        let longer = 2.0f64.mul_add(-on.bent_back(self.bend_radius), length);
        let inside = on.inside.coords;
        let shift = inside - turn * inside - on.into[from] * longer;
        self.placed(
            on.walls[to],
            Some(edge),
            &[edge],
            laid.turn * turn,
            laid.turn * shift + laid.shift,
        )
    }

    fn placed(
        &self,
        wall: usize,
        on: Option<usize>,
        bent: &[usize],
        turn: Matrix3<f64>,
        shift: Vector3<f64>,
    ) -> Laid {
        let out = self.walls.all[0].out;
        let steep = if out.x.abs() < 0.5 {
            Vector3::x()
        } else {
            Vector3::y()
        };
        let u = out.cross(&steep).normalize();
        let v = out.cross(&u);
        let flat = |at: &Point3<f64>| {
            let at = turn * at.coords + shift;
            [at.dot(&u), at.dot(&v)]
        };
        let sides = |inset: f64| -> Vec<[[f64; 2]; 2]> {
            let lines = self.outlines[wall].iter().map(|line| {
                let trim = |corner: &Corner, next: &Corner| {
                    let trim = self.trim(wall, bent, corner, next);
                    trim.map_or(Trim::Rim(inset), |[line, setback]| Trim::Edge {
                        line,
                        setback: setback + inset,
                    })
                };
                let points = moved(&self.walls.all[wall], line, trim);
                let points: Vec<[f64; 2]> = points.iter().map(flat).collect();
                let next = points.iter().cycle().skip(1);
                let sides = points.iter().zip(next).map(|(from, to)| [*from, *to]);
                sides.collect::<Vec<_>>()
            });
            lines.flatten().collect()
        };
        let own = sides(0.0);
        let mut bounds = [[f64::MAX; 2], [f64::MIN; 2]];
        for [at, _] in &own {
            for axis in 0..2 {
                bounds[0][axis] = bounds[0][axis].min(at[axis]);
                bounds[1][axis] = bounds[1][axis].max(at[axis]);
            }
        }
        Laid {
            wall,
            on,
            turn,
            shift,
            sides: own,
            within: sides(DEEP),
            bounds,
        }
    }

    /// How far the side of a wall from `corner` to `next` moves into it to where the insides meet, and from there to its
    /// end, `None` at a rim. Beside the edges `bent` it ends where the bend starts, elsewhere as if it was ripped, as a
    /// bend takes that room.
    fn trim(
        &self,
        wall: usize,
        bent: &[usize],
        corner: &Corner,
        next: &Corner,
    ) -> Option<[f64; 2]> {
        let at = corner.edge?;
        let edge = &self.walls.edges[at];
        let side = usize::from(edge.walls[1] == wall);
        let deep = |point: &Point3<f64>| (point - edge.inside).dot(&edge.into[side]);
        let setback = if bent.contains(&at) {
            edge.bent_back(self.bend_radius)
        } else {
            edge.ripped_back(self.gap)
        };
        Some([-deep(&corner.at).max(deep(&next.at)), setback])
    }

    /// The edge a wall hangs on by `bends` that would share a spot with another wall once the sheet is flat, `None`
    /// when all lie free. Of two such walls it is the one further from the picked one.
    pub fn sharing(&self, bends: &[usize]) -> Option<usize> {
        let mut laid = vec![self.first()];
        let mut left = VecDeque::from([0]);
        while let Some(at) = left.pop_front() {
            for bend in bends {
                let edge = &self.walls.edges[*bend];
                if laid[at].on == Some(*bend) || !edge.walls.contains(&laid[at].wall) {
                    continue;
                }
                let next = self.next(&laid[at], *bend);
                if self.is_taken(&laid, &next) {
                    return Some(*bend);
                }
                left.push_back(laid.len());
                laid.push(next);
            }
        }
        None
    }

    /// Whether `next` lies on one of the walls `laid`.
    pub fn is_taken(&self, laid: &[Laid], next: &Laid) -> bool {
        laid.iter().any(|other| {
            let edge = next.on.filter(|edge| {
                let walls = self.walls.edges[*edge].walls;
                walls.contains(&other.wall)
            });
            if edge.is_none() {
                return next.meets(other);
            }
            // The wall it hangs on ends where their bend starts, and can still lie beyond a notch.
            let bent: Vec<usize> = edge.into_iter().chain(other.on).collect();
            next.meets(&self.placed(other.wall, other.on, &bent, other.turn, other.shift))
        })
    }
}

/// The closed lines around the front of a wall.
fn outline(walls: &Walls, wall: usize) -> Vec<Vec<Corner>> {
    const CURVED: usize = 9;
    let front = &walls.all[wall].front;
    let mut left: Vec<(Vec<Point3<f64>>, Option<usize>)> = Vec::new();
    for edge in front.edges() {
        let Some((from, _)) = front.edge_ends(&edge) else {
            continue;
        };
        let count = if edge.is_line() { 2 } else { CURVED };
        let points = edge.sample(count).unwrap_or_default();
        let mut points: Vec<Point3<f64>> = points.iter().map(point3).collect();
        let away = |point: Option<&Point3<f64>>| {
            point.map_or(f64::MAX, |point| (point - Point3::from(from)).norm())
        };
        if away(points.last()) < away(points.first()) {
            points.reverse();
        }
        let shape = Shape::from_edge(&edge);
        let on = walls.edges.iter().position(|edge| {
            let mut sharp = edge.sharp.iter();
            edge.walls.contains(&wall) && sharp.any(|own| Shape::from_edge(own).is_same(&shape))
        });
        left.push((points, on));
    }
    let mut lines = Vec::new();
    while let Some((points, on)) = left.pop() {
        let mut line = Vec::new();
        let mut add = |points: &[Point3<f64>], edge: Option<usize>| {
            let kept = &points[..points.len().saturating_sub(1)];
            line.extend(kept.iter().map(|at| Corner { at: *at, edge }));
            points.last().copied()
        };
        let mut end = add(&points, on);
        while let Some(at) = end {
            let next = left.iter().position(|(points, _)| {
                let start = points.first();
                start.is_some_and(|start| (start - at).norm() < SAME)
            });
            end = next.and_then(|next| {
                let (points, on) = left.swap_remove(next);
                add(&points, on)
            });
        }
        lines.push(line);
    }
    lines
}

/// The corners of `line` around `wall` after each side moved into the wall by what `trim` gives for it.
fn moved(
    wall: &Wall,
    line: &[Corner],
    trim: impl Fn(&Corner, &Corner) -> Trim,
) -> Vec<Point3<f64>> {
    let count = line.len();
    let sides: Vec<Option<(Vector3<f64>, Trim)>> = (0..count)
        .map(|at| {
            let (from, to) = (&line[at], &line[(at + 1) % count]);
            let along = (to.at - from.at).try_normalize(SAME)?;
            Some((wall.out.cross(&along), trim(from, to)))
        })
        .collect();
    let mut points = Vec::with_capacity(count);
    for (at, corner) in line.iter().enumerate() {
        let (Some((a, before)), Some((b, after))) = (sides[(at + count - 1) % count], sides[at])
        else {
            points.push(corner.at);
            continue;
        };
        let cos = a.dot(&b);
        let square = cos.mul_add(-cos, 1.0);
        if square < BENT {
            points.push(corner.at + a * before.whole());
            points.push(corner.at + b * after.whole());
            continue;
        }
        // Where both sides meet, the first moved by `x` and the second by `y`.
        let met =
            |x: f64, y: f64| corner.at + (a * cos.mul_add(-y, x) + b * cos.mul_add(-x, y)) / square;
        if let (
            Trim::Edge {
                line: x,
                setback: s,
            },
            Trim::Edge {
                line: y,
                setback: t,
            },
        ) = (before, after)
        {
            // At a blunt inward corner the side cut back further goes on to the corner, as its bend does.
            let is_inward = a.cross(&b).dot(&wall.out) < 0.0;
            if is_inward && t < s * cos {
                points.extend([met(x, y) + a * s, met(x, y) + a * (t / cos)]);
                continue;
            }
            if is_inward && s < t * cos {
                points.extend([met(x, y) + b * (s / cos), met(x, y) + b * t]);
                continue;
            }
        }
        points.push(met(before.whole(), after.whole()));
    }
    points
}

/// Which side of the line through `side` a point lies on.
fn beside([from, to]: &[[f64; 2]; 2], at: &[f64; 2]) -> f64 {
    let along = [to[0] - from[0], to[1] - from[1]];
    let off = [at[0] - from[0], at[1] - from[1]];
    along[0].mul_add(off[1], -(along[1] * off[0]))
}

fn cross(a: &[[f64; 2]; 2], b: &[[f64; 2]; 2]) -> bool {
    beside(a, &b[0]) * beside(a, &b[1]) < 0.0 && beside(b, &a[0]) * beside(b, &a[1]) < 0.0
}

/// Whether `at` lies within the closed lines `sides`, and not in an opening.
fn holds(sides: &[[[f64; 2]; 2]], at: &[f64; 2]) -> bool {
    let above = |point: &[f64; 2]| point[1] > at[1];
    let passed = sides.iter().filter(|side| {
        let [from, to] = side;
        above(from) != above(to) && (beside(side, at) > 0.0) == above(to)
    });
    passed.count() % 2 == 1
}

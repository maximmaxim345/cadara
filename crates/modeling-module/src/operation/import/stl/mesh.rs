//! The closed surfaces of an STL file and which of them are bodies and which cavities.

use super::Corner;
use crate::step_error::ImportError;
use nalgebra::Vector3;
use occara::step::ReadWatch;
use std::collections::{HashMap, HashSet};

/// How far apart corners may lie that are one, as a part of the size of the mesh.
const APART: f64 = 1e-5;

/// Triangles that share their corners, each side joined to the side of one other triangle.
pub(super) struct Mesh {
    pub(super) corners: Vec<Corner>,
    pub(super) triangles: Vec<[u32; 3]>,
    /// The side each side joins, where `3 * t + i` is the side of the triangle `t` from its
    /// corner `i` to the next one.
    across: Vec<usize>,
    /// How far the numbers of the file round.
    pub(super) rounding: f64,
}

/// The side after `side` around its triangle.
pub(super) const fn after(side: usize) -> usize {
    side - side % 3 + (side + 1) % 3
}

const fn before(side: usize) -> usize {
    after(after(side))
}

/// The surfaces of a mesh.
pub(super) struct Shells {
    /// The surface each triangle belongs to.
    pub(super) of: Vec<usize>,
    /// The surfaces of each solid, its outer one first and then those of its cavities.
    pub(super) solids: Vec<Vec<usize>>,
    /// How many surfaces were too thin for a body.
    pub(super) left_out: usize,
}

/// How a surface lies in another one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lies {
    Apart,
    Inside {
        /// Whether a point of it lies on the other one.
        touches: bool,
        /// Whether a face of it lies on the other one, so no wall is left between them.
        flush: bool,
    },
    /// All of it lies on the other one.
    Same,
}

/// A connected surface.
struct Surface {
    triangles: Vec<usize>,
    /// 6 times what it encloses, below 0 when it faces inward.
    volume: f64,
    low: Vector3<f64>,
    high: Vector3<f64>,
}

impl Mesh {
    /// The mesh of triangles between each three of `points`, whose numbers round by the part
    /// `rounding` of the largest one.
    pub(super) fn closed(points: &[Corner], rounding: f64) -> Result<Self, ImportError> {
        let reach = points.iter().map(|at| at.coords.amax()).fold(0.0, f64::max);
        let rounding = reach * rounding;
        let mut same = HashMap::new();
        let mut corners = Vec::new();
        let index = points.iter().map(|at| {
            // Adding 0 makes -0 the same as 0.
            let key: [u64; 3] = at.coords.map(|x| (x + 0.0).to_bits()).into();
            *same.entry(key).or_insert_with(|| added(&mut corners, *at))
        });
        let index: Vec<u32> = index.collect();
        let triangles = index.as_chunks::<3>().0;
        Self::joined(corners.clone(), triangles.to_vec(), rounding).or_else(|_| {
            let bound = |pick: fn(&Vector3<f64>, &Vector3<f64>) -> Vector3<f64>| {
                corners
                    .iter()
                    .map(|at| at.coords)
                    .reduce(|a, b| pick(&a, &b))
            };
            let size =
                bound(Vector3::sup).unwrap_or_default() - bound(Vector3::inf).unwrap_or_default();
            let apart = rounding.max(size.max() * APART);
            let (joined, of, farthest) = near(&corners, apart);
            let triangles = triangles
                .iter()
                .map(|t| t.map(|corner| of[corner as usize]));
            Self::joined(joined, triangles.collect(), rounding.max(2.0 * farthest))
        })
    }

    fn joined(
        corners: Vec<Corner>,
        mut triangles: Vec<[u32; 3]>,
        rounding: f64,
    ) -> Result<Self, ImportError> {
        triangles.retain(|[a, b, c]| a != b && b != c && c != a);
        if triangles.is_empty() {
            return Err(ImportError::Unreadable);
        }
        let mut mesh = Self {
            across: vec![usize::MAX; 3 * triangles.len()],
            corners,
            triangles,
            rounding,
        };
        // Which triangles of touching bodies belong together depends on the side they face.
        if (0..mesh.triangles.len())
            .map(|t| mesh.volume(t))
            .sum::<f64>()
            < 0.0
        {
            for triangle in &mut mesh.triangles {
                triangle.swap(1, 2);
            }
        }
        let mut edges: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
        for side in 0..mesh.across.len() {
            let (a, b) = mesh.ends(side);
            edges.entry((a.min(b), a.max(b))).or_default().push(side);
        }
        let open = edges.values().filter(|sides| sides.len() % 2 == 1).count();
        if open > 0 {
            return Err(ImportError::OpenMesh(open));
        }
        let rises = |side: &&usize| mesh.rises(**side);
        let turned = |sides: &&Vec<usize>| 2 * sides.iter().filter(rises).count() != sides.len();
        let turned = edges.values().filter(turned).count();
        if turned > 0 {
            return Err(ImportError::TurnedTriangles(turned));
        }
        mesh.join_edges(edges);
        mesh.split_corners();
        Ok(mesh)
    }

    /// Joins the sides along each of `edges`. Where bodies meet at one, what is joined of each
    /// body so far tells which triangles are its own, and the angles between them only the rest.
    fn join_edges(&mut self, edges: HashMap<(u32, u32), Vec<usize>>) {
        let (alone, mut shared): (Vec<_>, Vec<_>) =
            edges.into_iter().partition(|(_, sides)| sides.len() == 2);
        for (_, sides) in alone {
            self.join(sides[0], sides[1]);
        }
        shared.sort_by_key(|(edge, sides)| (sides.len(), *edge));
        let (of, pieces) = self.pieces();
        let mut pieces = Pieces {
            of,
            part_of: (0..pieces.len()).collect(),
        };
        for (edge, mut sides) in shared {
            for side in sides.clone() {
                let piece = pieces.of(side / 3);
                let own = sides.iter().copied();
                let own: Vec<usize> = own.filter(|side| pieces.of(side / 3) == piece).collect();
                if let [a, b] = own[..] {
                    if self.rises(a) != self.rises(b) {
                        self.join(a, b);
                        sides.retain(|side| *side != a && *side != b);
                    }
                }
            }
            for (a, b) in self.pairs(edge, &sides, &pieces) {
                self.join(a, b);
                pieces.unite(a / 3, b / 3);
            }
        }
    }

    fn join(&mut self, a: usize, b: usize) {
        self.across[a] = b;
        self.across[b] = a;
    }

    /// The corners a side runs from and to.
    pub(super) fn ends(&self, side: usize) -> (u32, u32) {
        let triangle = self.triangles[side / 3];
        (triangle[side % 3], triangle[(side + 1) % 3])
    }

    /// Whether `side` runs from the lower corner to the higher one.
    fn rises(&self, side: usize) -> bool {
        let (a, b) = self.ends(side);
        a < b
    }

    pub(super) fn across(&self, side: usize) -> usize {
        self.across[side]
    }

    pub(super) fn at(&self, triangle: usize) -> [Corner; 3] {
        self.triangles[triangle].map(|corner| self.corners[corner as usize])
    }

    /// The normal of `triangle`, twice as long as its area.
    pub(super) fn normal(&self, triangle: usize) -> Vector3<f64> {
        let [a, b, c] = self.at(triangle);
        (b - a).cross(&(c - a))
    }

    pub(super) fn neighbors(&self, triangle: usize) -> [usize; 3] {
        [0, 1, 2].map(|side| self.across[3 * triangle + side] / 3)
    }

    /// 6 times the volume between `triangle` and the first corner.
    fn volume(&self, triangle: usize) -> f64 {
        let [a, b, c] = self.at(triangle).map(|at| at - self.corners[0]);
        a.dot(&b.cross(&c))
    }

    /// Which of `sides`, all along `edge`, join by the angles between their triangles, each in one
    /// of the `pieces`. Those around the same body do.
    fn pairs(&self, edge: (u32, u32), sides: &[usize], pieces: &Pieces) -> Vec<(usize, usize)> {
        if sides.is_empty() {
            return Vec::new();
        }
        let from = self.corners[edge.0 as usize];
        let along = self.corners[edge.1 as usize] - from;
        let along = along.try_normalize(0.0).unwrap_or_default();
        let out = |side: usize| {
            let third = self.at(side / 3)[(side + 2) % 3] - from;
            third - along * third.dot(&along)
        };
        let ahead = sides.iter().find_map(|side| out(*side).try_normalize(0.0));
        let ahead = ahead.unwrap_or_default();
        let aside = along.cross(&ahead);
        let mut turns: Vec<(f64, usize)> = sides
            .iter()
            .map(|side| (turn(out(*side).dot(&ahead), out(*side).dot(&aside)), *side))
            .collect();
        turns.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        // Starting behind the widest gap keeps triangles that lie on each other together.
        let count = turns.len();
        let gap = |i: usize| match i {
            0 => turns[0].0 + 4.0 - turns[count - 1].0,
            _ => turns[i].0 - turns[i - 1].0,
        };
        let start = (0..count).max_by(|a, b| gap(*a).total_cmp(&gap(*b)).then(b.cmp(a)));
        let start = start.unwrap_or_default();
        let mut layer = 0;
        let turns: Vec<(usize, usize)> = (0..count)
            .map(|i| {
                let at = (start + i) % count;
                let side = turns[at].1;
                let last = turns[(at + count - 1) % count].1;
                layer += usize::from(i > 0 && gap(at) > self.doubt(side) + self.doubt(last));
                (layer, side)
            })
            .collect();
        // Going around, a body that faces outward starts at a falling side and ends at a rising
        // one. Two that face inward are told by the sheet that would be left between them.
        let outward = self.nested(&turns, pieces, false);
        if outward.1 == 0 {
            return outward.0;
        }
        let inward = self.nested(&turns, pieces, true);
        if inward.1 < outward.1 {
            inward.0
        } else {
            outward.0
        }
    }

    /// Pairs the sides of `turns`, each with the layer it lies in, like brackets that the rising
    /// or the falling ones open. Also returns how many pairs lie in one layer.
    fn nested(
        &self,
        turns: &[(usize, usize)],
        pieces: &Pieces,
        rising_opens: bool,
    ) -> (Vec<(usize, usize)>, usize) {
        let mut order: Vec<_> = turns
            .iter()
            .map(|(layer, side)| {
                // Bodies that lie on each other end before they start.
                let opens = self.rises(*side) == rising_opens;
                let piece = pieces.of(side / 3);
                let nested = if opens {
                    (piece, *side)
                } else {
                    (usize::MAX - piece, usize::MAX - side)
                };
                (*layer, opens, nested, *side)
            })
            .collect();
        order.sort_unstable();
        let mut open = Vec::new();
        let mut paired = HashSet::new();
        let mut pairs = Vec::new();
        let mut flat = 0;
        for round in 0..2 {
            for (layer, opens, _, side) in &order {
                if *opens && round == 0 {
                    open.push((*layer, *side));
                } else if !opens && !paired.contains(side) {
                    if let Some((from, start)) = open.pop() {
                        paired.insert(*side);
                        pairs.push((start, *side));
                        flat += usize::from(from == *layer);
                    }
                }
            }
        }
        (pairs, flat)
    }

    /// How far off the [`turn`] of the triangle of `side` may be, since its corners are rounded.
    fn doubt(&self, side: usize) -> f64 {
        let [a, b, c] = self.at(side / 3);
        let longest = (b - a).norm().max((c - b).norm()).max((a - c).norm());
        let height = self.normal(side / 3).norm() / longest;
        (2.0 * self.rounding / height).min(0.1)
    }

    /// Gives each surface corners of its own where several touch.
    fn split_corners(&mut self) {
        let mut taken = vec![false; self.corners.len()];
        let mut seen = vec![false; self.across.len()];
        for start in 0..self.across.len() {
            if seen[start] {
                continue;
            }
            let mut corner = self.triangles[start / 3][start % 3];
            if std::mem::replace(&mut taken[corner as usize], true) {
                let at = self.corners[corner as usize];
                corner = added(&mut self.corners, at);
            }
            let mut side = start;
            while !std::mem::replace(&mut seen[side], true) {
                self.triangles[side / 3][side % 3] = corner;
                side = self.across[before(side)];
            }
        }
    }

    /// The surfaces and how they form solids. Turns them so that bodies face outward and cavities
    /// into their body. Cut short when `watch` stops it.
    pub(super) fn shells(&mut self, watch: &ReadWatch) -> Shells {
        let left_out = self.leave_out_thin();
        let (of, surfaces) = self.surfaces();
        let count = surfaces.len();
        let lies: Vec<Vec<Lies>> = (0..count)
            .map(|inner| {
                let lies = |outer: usize| {
                    if outer == inner || watch.stopped() {
                        Lies::Apart
                    } else {
                        self.lies(&surfaces[outer], &surfaces[inner])
                    }
                };
                (0..count).map(lies).collect()
            })
            .collect();
        let outward = |surface: usize| surfaces[surface].volume > 0.0;
        // One on the other: a body that fills a cavity lies in it.
        let around = |inner: usize, outer: usize| match lies[inner][outer] {
            Lies::Apart => false,
            Lies::Inside { .. } => true,
            Lies::Same => outward(inner) && !outward(outer),
        };
        let depth = |surface: usize| (0..count).filter(|outer| around(surface, *outer)).count();
        let depth: Vec<usize> = (0..count).map(depth).collect();
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by_key(|surface| depth[*surface]);
        let mut body_of: Vec<Option<usize>> = vec![None; count];
        let mut twice = vec![false; count];
        for surface in order {
            let volume = |surface: usize| surfaces[surface].volume.abs();
            let innermost = (0..count)
                .filter(|outer| around(surface, *outer) && !twice[*outer])
                .max_by(|a, b| {
                    let deeper = depth[*a].cmp(&depth[*b]);
                    deeper.then(volume(*b).total_cmp(&volume(*a)))
                });
            // A cavity lies in a body and has a wall around it.
            body_of[surface] = innermost.filter(|outer| {
                let has_wall = match lies[surface][*outer] {
                    Lies::Inside { touches, flush } => {
                        !flush && (!touches || outward(surface) != outward(*outer))
                    }
                    Lies::Apart | Lies::Same => false,
                };
                body_of[*outer].is_none() && has_wall
            });
            // A file may hold each triangle once per side.
            let same = |other: usize| lies[surface][other] == Lies::Same && outward(other);
            twice[surface] =
                body_of[surface].is_none() && !outward(surface) && (0..count).any(same);
        }
        let mut solids = Vec::new();
        let bodies = |surface: &usize| body_of[*surface].is_none() && !twice[*surface];
        for body in (0..count).filter(bodies) {
            let cavities = (0..count).filter(|cavity| body_of[*cavity] == Some(body));
            solids.push(std::iter::once(body).chain(cavities).collect());
        }
        for (surface, body) in surfaces.iter().zip(&body_of) {
            if (surface.volume > 0.0) != body.is_none() {
                self.turn(&surface.triangles);
            }
        }
        Shells {
            of,
            solids,
            left_out,
        }
    }

    /// The connected piece each triangle belongs to, counted in the order of the file, and the
    /// triangles of each. Sides that join none yet end a piece.
    fn pieces(&self) -> (Vec<usize>, Vec<Vec<usize>>) {
        let mut of = vec![usize::MAX; self.triangles.len()];
        let mut pieces = Vec::new();
        for start in 0..of.len() {
            if of[start] != usize::MAX {
                continue;
            }
            of[start] = pieces.len();
            let mut triangles = vec![start];
            let mut done = 0;
            while let Some(triangle) = triangles.get(done).copied() {
                done += 1;
                for next in self.neighbors(triangle) {
                    if of.get(next) == Some(&usize::MAX) {
                        of[next] = pieces.len();
                        triangles.push(next);
                    }
                }
            }
            triangles.sort_unstable();
            pieces.push(triangles);
        }
        (of, pieces)
    }

    /// The surface of each triangle, and the surfaces.
    fn surfaces(&self) -> (Vec<usize>, Vec<Surface>) {
        let (of, pieces) = self.pieces();
        let surface = |triangles: Vec<usize>| {
            let corners = || triangles.iter().flat_map(|t| self.at(*t));
            let first = self.at(triangles[0])[0].coords;
            Surface {
                volume: triangles.iter().map(|t| self.volume(*t)).sum(),
                low: corners().fold(first, |low, at| low.inf(&at.coords)),
                high: corners().fold(first, |high, at| high.sup(&at.coords)),
                triangles,
            }
        };
        (of, pieces.into_iter().map(surface).collect())
    }

    /// Leaves out surfaces that are on average thinner than the numbers of the file round, which
    /// hold no body, and returns how many.
    fn leave_out_thin(&mut self) -> usize {
        let (of, surfaces) = self.surfaces();
        let thin = surfaces.iter().map(|surface| {
            let area = surface.triangles.iter().map(|t| self.normal(*t).norm());
            surface.volume.abs() / 6.0 <= area.sum::<f64>() / 2.0 * self.rounding
        });
        let thin: Vec<bool> = thin.collect();
        let kept: Vec<usize> = (0..of.len()).filter(|t| !thin[of[*t]]).collect();
        let mut index = vec![usize::MAX; of.len()];
        for (new, old) in kept.iter().enumerate() {
            index[*old] = new;
        }
        let sides = kept.iter().flat_map(|old| [0, 1, 2].map(|i| 3 * old + i));
        let across = sides.map(|side| self.across[side]);
        self.across = across.map(|side| 3 * index[side / 3] + side % 3).collect();
        self.triangles = kept.iter().map(|old| self.triangles[*old]).collect();
        thin.iter().filter(|thin| **thin).count()
    }

    /// How `inner` lies in `outer`.
    fn lies(&self, outer: &Surface, inner: &Surface) -> Lies {
        let within = |a: &Vector3<f64>, b: &Vector3<f64>| (b - a).min() >= -self.rounding;
        if !within(&outer.low, &inner.low) || !within(&inner.high, &outer.high) {
            return Lies::Apart;
        }
        // One point tells where surfaces don't cross. The others keep bodies that overlap apart.
        let (count, against) = (inner.triangles.len(), outer.triangles.len());
        let step = (count / 256).min(count * against / 1_000_000) + 1;
        let some = || inner.triangles.iter().step_by(step);
        let (mut inside, mut touches, mut flush) = (false, false, false);
        for triangle in some() {
            let places = self.at(*triangle).map(|at| self.is_inside(outer, at));
            if places.contains(&Some(false)) {
                return Lies::Apart;
            }
            inside |= places.contains(&Some(true));
            touches |= places.contains(&None);
            flush |= places == [None; 3] && self.is_inside(outer, self.middle(*triangle)).is_none();
        }
        if !inside {
            for triangle in some() {
                match self.is_inside(outer, self.middle(*triangle)) {
                    Some(false) => return Lies::Apart,
                    at => inside |= at.is_some(),
                }
            }
        }
        if inside {
            Lies::Inside { touches, flush }
        } else {
            Lies::Same
        }
    }

    fn middle(&self, triangle: usize) -> Corner {
        let [a, b, c] = self.at(triangle);
        a + ((b - a) + (c - a)) / 3.0
    }

    /// Whether `at` lies inside `surface`, by how often a ray from it meets the surface. `None` on
    /// the surface.
    fn is_inside(&self, surface: &Surface, at: Corner) -> Option<bool> {
        // Askew, so it runs along no edge of a usual part.
        let ray = Vector3::new(0.577_310_293, 0.211_973_517, 0.788_530_171);
        let mut inside = false;
        for triangle in &surface.triangles {
            let [a, b, c] = self.at(*triangle);
            let (ab, ac, from) = (b - a, c - a, at - a);
            let normal = ab.cross(&ac);
            let area = normal.norm();
            if from.dot(&normal).abs() <= self.rounding * area {
                let beside = |p: Corner, q: Corner| {
                    (q - p).cross(&(at - p)).dot(&normal) >= -self.rounding * (q - p).norm() * area
                };
                if area > 0.0 && beside(a, b) && beside(b, c) && beside(c, a) {
                    return None;
                }
            }
            let across = ray.cross(&ac);
            let scale = ab.dot(&across);
            let share_b = from.dot(&across) / scale;
            let turned = from.cross(&ab);
            let portion_c = ray.dot(&turned) / scale;
            inside ^= scale != 0.0
                && share_b >= 0.0
                && portion_c >= 0.0
                && share_b + portion_c <= 1.0
                && ac.dot(&turned) / scale > 0.0;
        }
        Some(inside)
    }

    /// Turns a whole surface around.
    fn turn(&mut self, triangles: &[usize]) {
        // Swapping two corners runs through the sides the other way.
        let turned = |side: usize| side - side % 3 + 2 - side % 3;
        for triangle in triangles {
            self.triangles[*triangle].swap(1, 2);
            let sides = [0, 1, 2].map(|i| 3 * triangle + i);
            let across = sides.map(|side| self.across[side]);
            for (side, across) in sides.into_iter().zip(across) {
                self.across[turned(side)] = turned(across);
            }
        }
    }
}

/// The pieces the triangles form while they are joined, each named by a number of its own that
/// leads on to that of the piece it became a part of.
struct Pieces {
    of: Vec<usize>,
    part_of: Vec<usize>,
}

impl Pieces {
    fn of(&self, triangle: usize) -> usize {
        let mut piece = self.of[triangle];
        while self.part_of[piece] != piece {
            piece = self.part_of[piece];
        }
        piece
    }

    fn unite(&mut self, a: usize, b: usize) {
        let (a, b) = (self.of(a), self.of(b));
        self.part_of[a.max(b)] = a.min(b);
    }
}

/// Adds the corner `at` and returns its index.
pub(super) fn added<T>(corners: &mut Vec<T>, at: T) -> u32 {
    corners.push(at);
    u32::try_from(corners.len() - 1).expect("the triangles are limited")
}

/// How far `(x, y)` is turned from the X axis, from 0 to 4 for a full turn. It grows with the
/// angle and is the same on every platform.
fn turn(x: f64, y: f64) -> f64 {
    let part = y / (x.abs() + y.abs());
    if part.is_nan() {
        0.0
    } else if x < 0.0 {
        2.0 - part
    } else if part < 0.0 {
        4.0 + part
    } else {
        part
    }
}

/// Joins each of `corners` to the nearest one before it that is no farther than `apart` along any
/// axis. Returns those left, which of them each corner is, and how far the farthest one moved.
fn near(corners: &[Corner], apart: f64) -> (Vec<Corner>, Vec<u32>, f64) {
    let mut left: Vec<Corner> = Vec::new();
    let mut cells: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
    let mut farthest: f64 = 0.0;
    let of = corners.iter().map(|at| {
        #[expect(clippy::cast_possible_truncation, reason = "a cell number stays small")]
        let cell: [i64; 3] = at.coords.map(|x| (x / apart).floor() as i64).into();
        let around = (0..27).filter_map(|i| {
            cells.get(&[
                cell[0] + i % 3 - 1,
                cell[1] + i / 3 % 3 - 1,
                cell[2] + i / 9 - 1,
            ])
        });
        let distance = |index: u32| (left[index as usize] - at).amax();
        let nearest = around
            .flatten()
            .map(|index| (distance(*index), *index))
            .filter(|(distance, _)| *distance <= apart)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        if let Some((distance, index)) = nearest {
            farthest = farthest.max(distance);
            return index;
        }
        let index = added(&mut left, *at);
        cells.entry(cell).or_default().push(index);
        index
    });
    let of = of.collect();
    (left, of, farthest)
}

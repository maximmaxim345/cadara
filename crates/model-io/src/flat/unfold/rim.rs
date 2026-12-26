//! The outline of the flat sheet: put together from both sides, with what it doesn't show.

use super::walk::{Map, Solid, Surface, CLOSE};
use super::{DoubtKind, Judge, Laid, Loop, Refused, UnfoldError};
use crate::flat::sheet::{Lies, Ring, SAME};
use crate::flat::FlatNote;
use crate::path2::{apart, to_segment, Curve2, Path2};
use nalgebra::{Point3, Vector2};
use occara::shape::Shape;
use std::collections::{HashMap, HashSet, VecDeque};

/// A wall at right angles to the sheet leans out of it by less than this.
const UPRIGHT: f64 = 0.01;

/// What the outline leaves of the solid at the rim.
pub(super) struct Rim {
    /// The walls the notes and doubts tell of, each with the pieces of the sheet beside it.
    pub(super) told: Vec<(usize, Vec<At>)>,
    /// They also tell that the outlines of both sides differ.
    pub(super) uneven: bool,
}

/// One of the two sides and one of its pieces.
pub(super) type At = (usize, usize);

impl Loop {
    /// Each run of its curves on bends, from one flat part to the next, `None` when it has no
    /// edge for each curve or never leaves the bends.
    fn runs(&self, side: &Laid, solid: &Solid) -> Option<Vec<Vec<usize>>> {
        let count = self.edges.len();
        if self.ring.path.curves.len() != count {
            return None;
        }
        let bent: Vec<bool> = (self.edges.iter())
            .map(|edge| {
                let mut faces = solid.edges[*edge].faces.iter();
                faces.any(|face| side.is_bend(*face))
            })
            .collect();
        let first = bent.iter().position(|bent| !bent)?;
        let around: Vec<usize> = (0..count).map(|at| (first + at) % count).collect();
        let runs = around.chunk_by(|a, b| bent[*a] == bent[*b]);
        Some(runs.filter(|run| bent[run[0]]).map(<[_]>::to_vec).collect())
    }

    fn ends(&self, run: &[usize]) -> [[f64; 2]; 2] {
        let curves = &self.ring.path.curves;
        [curves[run[0]].start(), curves[run[run.len() - 1]].end()]
    }

    fn edges_of(&self, run: &[usize]) -> Vec<usize> {
        run.iter().map(|at| self.edges[*at]).collect()
    }

    /// The outline with the curves of its `run` taken from `by` of `other`.
    fn with(&self, run: &[usize], other: &Self, by: &[usize]) -> Self {
        let [start, end] = self.ends(run);
        let mut taken: Vec<(Curve2, usize)> = (by.iter())
            .map(|at| (other.ring.path.curves[*at].clone(), other.edges[*at]))
            .collect();
        let last = taken.len() - 1;
        // Lines and short lines only, as nothing else lies on a bend.
        taken[0].0.start_at(start);
        taken[last].0.end_at(end);
        let after = run[run.len() - 1] + 1;
        let kept = (0..self.edges.len() - run.len()).map(|at| {
            let at = (after + at) % self.edges.len();
            (self.ring.path.curves[at].clone(), self.edges[at])
        });
        let (curves, edges): (Vec<Curve2>, Vec<usize>) = taken.into_iter().chain(kept).unzip();
        Self {
            ring: Ring::new(Path2 { curves }, Vec::new()),
            edges,
            ..*self
        }
    }

    /// The edges of its curves that leave `other`.
    fn off(&self, other: &Ring) -> Vec<usize> {
        (self.ring.path.curves.iter().zip(&self.edges))
            .filter(|(curve, _)| {
                let mut points = curve.points(SAME / 10.0);
                points.push(curve.end());
                points.iter().any(|p| !other.touches(*p))
            })
            .map(|(_, edge)| *edge)
            .collect()
    }
}

/// How far `p` lies outside of `ring`.
fn outside(ring: &Ring, p: [f64; 2]) -> f64 {
    if ring.holds(p) {
        0.0
    } else {
        beside(ring, p)
    }
}

/// How far `p` lies from the line of `ring`.
pub(super) fn beside(ring: &Ring, p: [f64; 2]) -> f64 {
    let sides = ring.sides().map(|(a, b)| to_segment(p, a, b));
    sides.fold(f64::MAX, f64::min)
}

impl Judge<'_> {
    /// The outline of the larger side, so a chamfered rim keeps its full size, but with the larger
    /// one of both sides of each notch that ends in a bend.
    pub(super) fn outline(&mut self) -> Result<Rim, UnfoldError> {
        let (own, other) = (&self.own.outline, &self.other.outline);
        let doubted = self.doubts.len();
        let (level, slanted) = self.notches();
        let outline = match level[0].ring.against(&level[1].ring) {
            Lies::Inside if !slanted => {
                self.notes.push(FlatNote::OtherSide);
                &level[1]
            }
            Lies::Alike | Lies::Around | Lies::Inside => &level[0],
            Lies::Beside | Lies::Across => {
                let off = level[0].off(&level[1].ring);
                self.doubt(DoubtKind::SlantedRim, &off);
                &level[0]
            }
        };
        self.outline = outline.ring.path.clone();
        let mut uneven = !self.notes.is_empty() || self.doubts.len() > doubted;

        let edges = [own.edges.as_slice(), &other.edges].concat();
        let walls = self.beside(&edges);
        let mut past = self.past(&walls);
        let sticks = |wall: &usize| self.leans(*wall, &edges);
        // Material goes on past every point of a rim that leans outwards from both sides.
        let mut rounded: Vec<usize> = past.iter().copied().filter(sticks).collect();
        for (edge, wall) in self.bulging(&outline.edges)? {
            if self.leans(wall, &[edge]) {
                rounded.push(wall);
            } else {
                past.insert(wall);
            }
        }
        if !rounded.is_empty() {
            rounded.sort_unstable();
            rounded.dedup();
            // A bend of another thickness leaves the sheet like a rim rounded to it.
            if let Some((wall, here)) = (rounded.iter())
                .find_map(|wall| Some((*wall, self.solid.other_bend(*wall, self.thickness)?)))
            {
                let why = Refused::Thickness {
                    thickness: self.thickness,
                    here: Some(here),
                };
                return Err(UnfoldError::at(why, [self.solid.face(wall)]));
            }
            let rim = rounded.into_iter().map(|wall| self.solid.face(wall));
            return Err(UnfoldError::at(Refused::RoundedRim, rim));
        }

        let step = |wall: &usize| !past.contains(wall) && self.is_step(*wall);
        let steps: HashSet<usize> = walls.iter().map(|(wall, _)| *wall).filter(step).collect();
        uneven |= !steps.is_empty();
        let told: Vec<(usize, Vec<At>)> = (walls.into_iter())
            .filter(|(wall, near)| {
                let between = || uneven && !self.within_both(*wall, near);
                past.contains(wall) || steps.contains(wall) || between()
            })
            .collect();
        for (kind, walls) in [(DoubtKind::PastRim, past), (DoubtKind::Thinner, steps)] {
            if !walls.is_empty() {
                let mut walls: Vec<usize> = walls.into_iter().collect();
                walls.sort_unstable();
                self.doubt_faces(kind, &walls);
            }
        }
        Ok(Rim { told, uneven })
    }

    /// The outlines of both sides, each notch that ends in a bend at its larger size in both, with
    /// a doubt for each, and whether one of them had to stay as on the own side.
    ///
    /// What a cut leaves of a bend differs between the sides, as the sheet turns away from it. A
    /// rim that is chamfered or rounded along its whole length differs in the flat parts as well.
    fn notches(&mut self) -> ([Loop; 2], bool) {
        let mut sides = [&self.own.outline, &self.other.outline].map(Clone::clone);
        let runs = [
            sides[0].runs(self.own, self.solid),
            sides[1].runs(self.other, self.solid),
        ];
        let [Some(own), Some(other)] = runs else {
            return (sides, false);
        };
        let originals = sides.clone();
        let mut found: Vec<(DoubtKind, Vec<usize>)> = Vec::new();
        let mut paired = HashSet::new();
        for run in &own {
            let [start, end] = originals[0].ends(run);
            let fits = |by: &&Vec<usize>| {
                let [a, b] = originals[1].ends(by);
                apart(start, a) < SAME && apart(end, b) < SAME
            };
            let Some(by) = other.iter().find(fits) else {
                if !straight(&originals[0], run) {
                    found.push((DoubtKind::SlantedRim, originals[0].edges_of(run)));
                }
                continue;
            };
            paired.insert(by[0]);
            let swapped = originals[0].with(run, &originals[1], by);
            let swapped_larger = match originals[0].ring.against(&swapped.ring) {
                Lies::Alike => continue,
                Lies::Around if !self.ends_there(&originals[0], run) => true,
                Lies::Inside if !self.ends_there(&originals[0], run) => false,
                _ => {
                    found.push((DoubtKind::SlantedRim, originals[0].edges_of(run)));
                    self.take(&mut sides, 1, &originals[0], run);
                    continue;
                }
            };
            let (larger, smaller) = if swapped_larger {
                (&swapped, &originals[0])
            } else {
                (&originals[0], &swapped)
            };
            let points = larger.ring.points.iter();
            let by_most = (points.map(|p| beside(&smaller.ring, *p))).fold(0.0, f64::max);
            found.push((DoubtKind::Wider(by_most), larger.off(&smaller.ring)));
            if swapped_larger {
                self.take(&mut sides, 0, &originals[1], by);
            } else {
                self.take(&mut sides, 1, &originals[0], run);
            }
        }
        for run in other.iter().filter(|run| !paired.contains(&run[0])) {
            if !straight(&originals[1], run) {
                found.push((DoubtKind::SlantedRim, originals[1].edges_of(run)));
            }
        }
        let slanted = |(kind, _): &(DoubtKind, _)| *kind == DoubtKind::SlantedRim;
        let slanted = found.iter().any(slanted);
        for (kind, edges) in found {
            self.doubt(kind, &edges);
        }
        (sides, slanted)
    }

    /// Puts `run` of `from` where the outline `at` of `sides` runs between the same ends.
    fn take(&self, sides: &mut [Loop; 2], at: usize, from: &Loop, run: &[usize]) {
        let [start, end] = from.ends(run);
        let side = [self.own, self.other][at];
        let runs = sides[at].runs(side, self.solid).unwrap_or_default();
        let fits = |by: &&Vec<usize>| {
            let [a, b] = sides[at].ends(by);
            apart(start, a) < SAME && apart(end, b) < SAME
        };
        if let Some(by) = runs.iter().find(fits) {
            sides[at] = sides[at].with(by, from, run);
        }
    }

    /// Whether the sheet ends at `run` of the own outline `rim`: it comes back to the edge of the
    /// bend it left, with material in between.
    fn ends_there(&self, rim: &Loop, run: &[usize]) -> bool {
        let [start, end] = rim.ends(run).map(Vector2::from);
        let faces = self.solid.edges[rim.edges[run[0]]].faces.iter();
        let mut pieces = faces.filter_map(|face| self.own.walked.piece_of.get(face));
        let Some(Map::Bend(roll)) = pieces
            .next()
            .map(|piece| &self.own.walked.pieces[*piece].map)
        else {
            return false;
        };
        let mut curves: Vec<Curve2> = (run.iter())
            .map(|at| rim.ring.path.curves[*at].clone())
            .collect();
        curves.push(Curve2::Line([end.into(), start.into()]));
        (end - start).dot(&roll.across).abs() < SAME && Path2 { curves }.area() > 0.0
    }

    /// The walls at `edges`, each with the pieces of both sides it touches, or else with those of
    /// the walls between it and the sheet.
    pub(super) fn beside(&self, edges: &[usize]) -> Vec<(usize, Vec<At>)> {
        let walls = self.walls(edges).0;
        let sides = [self.own, self.other];
        let mut near: HashMap<usize, Vec<At>> = HashMap::new();
        for wall in &walls {
            let faces = (self.solid.faces[*wall].edges.iter())
                .flat_map(|edge| &self.solid.edges[*edge].faces);
            let mut touched: Vec<At> = faces
                .flat_map(|face| {
                    let piece = |side: usize| sides[side].walked.piece_of.get(face);
                    (0..2).filter_map(move |side| Some((side, *piece(side)?)))
                })
                .collect();
            touched.sort_unstable();
            touched.dedup();
            if !touched.is_empty() {
                near.insert(*wall, touched);
            }
        }
        let mut next: VecDeque<usize> = (walls.iter().copied())
            .filter(|wall| near.contains_key(wall))
            .collect();
        let all: HashSet<usize> = walls.iter().copied().collect();
        while let Some(wall) = next.pop_front() {
            for edge in &self.solid.faces[wall].edges {
                for face in &self.solid.edges[*edge].faces {
                    if all.contains(face) && !near.contains_key(face) {
                        near.insert(*face, near[&wall].clone());
                        next.push_back(*face);
                    }
                }
            }
        }
        (walls.into_iter())
            .map(|wall| (wall, near.remove(&wall).unwrap_or_default()))
            .collect()
    }

    /// Where `p` lies in the flat sheet, going by the nearest of the pieces `near` it.
    pub(super) fn flat(&self, p: Point3<f64>, near: &[At]) -> Option<[f64; 2]> {
        let found = self.nearest(p, near)?;
        let side = [self.own, self.other][found.0];
        Some(side.walked.pieces[found.1].map.at(p))
    }

    pub(super) fn nearest(&self, p: Point3<f64>, near: &[At]) -> Option<At> {
        if let [only] = near {
            return Some(*only);
        }
        let off = |(side, piece): &At| {
            let side = [self.own, self.other][*side];
            let ring = side.pieces[*piece].first();
            ring.map_or(f64::MAX, |ring| {
                outside(ring, side.walked.pieces[*piece].map.at(p))
            })
        };
        let near = near.iter().map(|at| (off(at), *at));
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, at)| at)
    }

    /// Those of the `walls` of the rim that reach out past the outlines of both sides.
    fn past(&self, walls: &[(usize, Vec<At>)]) -> HashSet<usize> {
        let outlines = [self.own, self.other].map(|side| &side.outline.ring);
        let out = |(wall, near): &&(usize, Vec<At>)| {
            let edges = self.solid.faces[*wall].edges.iter();
            let mut points = edges.flat_map(|edge| &self.solid.edges[*edge].points);
            points.any(|p| {
                let flat = self.flat(*p, near);
                flat.is_some_and(|p| outlines.iter().all(|ring| outside(ring, p) > SAME))
            })
        };
        walls.iter().filter(out).map(|(wall, _)| *wall).collect()
    }

    /// Whether `wall` of the rim reaches in from the outlines of both sides, like a groove.
    fn within_both(&self, wall: usize, near: &[At]) -> bool {
        let outlines = [self.own, self.other].map(|side| &side.outline.ring);
        let edges = self.solid.faces[wall].edges.iter();
        let mut points = edges.flat_map(|edge| &self.solid.edges[*edge].points);
        points.any(|p| {
            let flat = self.flat(*p, near);
            let deep = |ring: &&Ring, p| ring.holds(p) && beside(ring, p) > SAME;
            flat.is_some_and(|p| outlines.iter().all(|ring| deep(ring, p)))
        })
    }

    /// The rims, each an edge and its wall, that the solid goes on past halfway through the sheet
    /// and past the outlines of both sides.
    fn bulging(&self, rims: &[usize]) -> Result<Vec<(usize, usize)>, UnfoldError> {
        let sides = [self.own, self.other];
        let (rims, probes): (Vec<(usize, usize)>, Vec<Point3<f64>>) = (rims.iter())
            .filter_map(|edge| {
                let faces = &self.solid.edges[*edge].faces;
                let piece = |face: &usize| {
                    let piece = |side: usize| sides[side].walked.piece_of.get(face);
                    (0..2).find_map(|side| Some((side, *piece(side)?)))
                };
                let (face, at) = faces.iter().find_map(|face| Some((*face, piece(face)?)))?;
                let wall = faces.iter().copied().find(|face| piece(face).is_none())?;
                if self.is_upright(wall, face, *edge) {
                    return None;
                }
                let probe = self.solid.past(*edge, face, self.thickness, SAME)?;
                let flat = self.flat(probe, &[at])?;
                let mut outlines = sides.iter().map(|side| &side.outline.ring);
                (outlines.all(|ring| outside(ring, flat) > SAME / 2.0))
                    .then_some(((*edge, wall), probe))
            })
            .unzip();
        let held = self.solid.holds(&probes).ok_or_else(|| {
            let edges = rims.iter().map(|(edge, _)| self.solid.edge(*edge));
            UnfoldError::at(Refused::Unread, edges)
        })?;
        let held = rims.into_iter().zip(held).filter(|(_, held)| *held);
        Ok(held.map(|(rim, _)| rim).collect())
    }

    /// Whether `wall` runs straight from the `edge` of `face` to the other side of the sheet, as
    /// most do. The kernel takes longer to look beside one the more faces the solid has.
    fn is_upright(&self, wall: usize, face: usize, edge: usize) -> bool {
        let out = self.solid.normal(face, self.solid.edges[edge].points[0]);
        let straight = out.is_some_and(|out| match self.solid.faces[wall].surface {
            Surface::Flat { normal, .. } => normal.dot(&out).abs() < 1e-6,
            Surface::Round { axis, .. } => axis.cross(&out).norm() < 1e-6,
            Surface::Other(_) => false,
        });
        let edges = self.solid.faces[wall].edges.iter();
        let beside = edges.flat_map(|edge| &self.solid.edges[*edge].faces);
        let sides = [self.own, self.other].map(|side| &side.walked.piece_of);
        straight
            && sides
                .iter()
                .all(|side| beside.clone().any(|face| side.contains_key(face)))
    }

    /// Whether `wall` leaves the sheet at one of `edges` leaning outwards, like a chamfer.
    fn leans(&self, wall: usize, edges: &[usize]) -> bool {
        let sides = [&self.own.walked, &self.other.walked];
        let own = self.solid.faces[wall].edges.iter();
        own.filter(|edge| edges.contains(edge)).any(|edge| {
            let mut faces = self.solid.edges[*edge].faces.iter();
            let face = faces.find(|face| sides.iter().any(|side| side.piece_of.contains_key(face)));
            let lean = face.and_then(|face| {
                let (at, _) = self.solid.inward(*face, *edge)?;
                let sheet = self.solid.normal(*face, at)?;
                Some(self.solid.normal(wall, at)?.dot(&sheet))
            });
            lean.is_some_and(|lean| lean > UPRIGHT)
        })
    }

    /// Whether `wall` is a step of the rim: parallel to the sheet and between its sides.
    fn is_step(&self, wall: usize) -> bool {
        let Surface::Flat { at, normal } = self.solid.faces[wall].surface else {
            return false;
        };
        let sides = [self.own, self.other].into_iter();
        sides.flat_map(|side| &side.walked.pieces).any(|piece| {
            match self.solid.faces[piece.face].surface {
                Surface::Flat { at: p, normal: n } => {
                    let depth = (p - at).dot(&n);
                    n.dot(&normal) > 1.0 - 1e-6 && depth > CLOSE && depth < self.thickness - CLOSE
                }
                _ => false,
            }
        })
    }

    fn doubt_faces(&mut self, kind: DoubtKind, faces: &[usize]) {
        let at: Vec<Shape> = faces.iter().map(|face| self.solid.face(*face)).collect();
        self.doubts.push(super::Doubt { kind, at });
    }
}

/// Whether `run` of `rim` goes straight on, as beside a bend without a notch.
fn straight(rim: &Loop, run: &[usize]) -> bool {
    let [start, end] = rim.ends(run);
    let mut points = (run.iter()).flat_map(|at| rim.ring.path.curves[*at].points(SAME / 10.0));
    points.all(|p| to_segment(p, start, end) < SAME)
}

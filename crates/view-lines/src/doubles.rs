//! Drops what lies on top of a line that counts more.

use crate::candidates::Candidate;
use crate::cut::{runs, union, Piece, Span};
use crate::grid::Cells;
use crate::vector::{cross2, dot2, length2, sub2, V2};
use crate::LineKind;

#[derive(Debug, Clone, Copy)]
struct Kept {
    ends: [V2; 2],
    candidate: u32,
    off: f64,
    /// Takes the place of nothing but other trails.
    trail: bool,
}

/// The segments kept so far, in a grid of chained lists.
#[derive(Debug)]
pub struct Doubles {
    cells: Cells,
    /// Per cell the first of its `links`, each a kept segment and the link after it.
    first: Vec<u32>,
    links: Vec<(u32, u32)>,
    kept: Vec<Kept>,
    /// Per kept segment the round that looked at it last.
    seen: Vec<u32>,
    round: u32,
    /// How far from a kept segment another one can still lie on it, for its own part.
    reach: f64,
    /// How many segments, cells and kept segments were looked at in all.
    pub looks: usize,
}

const NONE: u32 = u32::MAX;
/// Two lines closer than this are one, in millimeters. No pen and no laser tells them apart.
const SAME: f64 = 5e-3;
/// What is left of a line shorter than this, where two part or cross at a sharp angle, is none of its own.
const REST: f64 = 0.05;

impl Doubles {
    pub fn new(cells: Cells) -> Self {
        Self {
            cells,
            first: vec![NONE; cells.len()],
            links: Vec::new(),
            kept: Vec::new(),
            seen: Vec::new(),
            round: 0,
            reach: SAME,
            looks: 0,
        }
    }

    /// Adds to `out` what of `piece` no kept piece covers, and keeps it.
    pub fn add(&mut self, piece: Piece, candidates: &[Candidate], out: &mut Vec<Piece>) {
        let candidate = &candidates[piece.candidate as usize];
        // Hatching lies on nothing, and nothing lies on it.
        if candidate.kind == LineKind::Hatch {
            out.push(piece);
            return;
        }
        let full = candidate.length(piece.from, piece.to);
        for rest in self.uncovered(piece, candidate) {
            let left = candidate.length(rest.from, rest.to);
            if left < REST && left < 0.5 * full {
                continue;
            }
            for (from, to) in candidate.stretch(rest.from, rest.to) {
                self.keep(Kept {
                    ends: [candidate.place(from), candidate.place(to)],
                    candidate: piece.candidate,
                    off: candidate.off,
                    trail: candidate.kind == LineKind::Trail,
                });
            }
            out.push(rest);
        }
    }

    fn uncovered(&mut self, piece: Piece, candidate: &Candidate) -> Vec<Piece> {
        let mut covered: Vec<(f64, f64)> = Vec::new();
        let trail = candidate.kind == LineKind::Trail;
        for (from, to) in candidate.stretch(piece.from, piece.to) {
            let ends = [candidate.place(from), candidate.place(to)];
            self.round += 1;
            self.looks += 1;
            let near = self.reach + 1.25 * candidate.off;
            self.cells.touched(&ends, near, |cell| {
                self.looks += 1;
                let mut link = self.first[cell];
                while link != NONE {
                    let (item, next) = self.links[link as usize];
                    link = next;
                    self.looks += 1;
                    let looked = std::mem::replace(&mut self.seen[item as usize], self.round);
                    let over = self.kept[item as usize];
                    let passes = over.candidate == piece.candidate || over.trail && !trail;
                    if looked == self.round || passes {
                        continue;
                    }
                    let near = 1.25 * (over.off + candidate.off) + SAME;
                    if let Some((a, b)) = covers(over.ends, ends, near) {
                        covered.push((from + (to - from) * a, from + (to - from) * b));
                    }
                }
            });
        }
        union(&mut covered);
        // Lines that meet end to end lie on each other for a hair, and cutting it off would leave a gap.
        covered.retain(|&(from, to)| {
            let whole = from <= piece.from && to >= piece.to;
            whole || candidate.length(from, to) >= REST
        });
        if covered.is_empty() {
            return vec![piece];
        }
        // `runs` speaks of the whole candidate, so what lies outside the piece counts as covered.
        let end = candidate.segments() as f64;
        covered.extend(
            [(0.0, piece.from), (piece.to, end)]
                .iter()
                .filter(|s| s.0 < s.1),
        );
        union(&mut covered);
        runs(candidate, &covered, 0.0)
            .into_iter()
            .filter(|run| !run.2)
            .map(|(from, to, _)| Piece { from, to, ..piece })
            .collect()
    }

    fn keep(&mut self, kept: Kept) {
        self.reach = self.reach.max(1.25 * kept.off + SAME);
        let item = self.kept.len() as u32;
        self.kept.push(kept);
        self.seen.push(0);
        self.cells.touched(&kept.ends, 0.0, |cell| {
            self.links.push((item, self.first[cell]));
            self.first[cell] = (self.links.len() - 1) as u32;
        });
    }
}

/// The part of `ends` that lies along `over`, no farther than `near` from it.
fn covers(over: [V2; 2], ends: [V2; 2], near: f64) -> Option<(f64, f64)> {
    let (d, e) = (sub2(over[1], over[0]), sub2(ends[1], ends[0]));
    let (l, m) = (length2(d), length2(e));
    if l < 1e-9 || m < 1e-9 {
        return None;
    }
    let d = [d[0] / l, d[1] / l];
    let from = sub2(ends[0], over[0]);
    let (side, side_step) = (cross2(d, from), cross2(d, e));
    if side_step.abs() > 0.4 * m {
        return None;
    }
    let (along, along_step) = (dot2(d, from), dot2(d, e));
    let mut span = Span::WHOLE;
    [
        (near - side, -side_step),
        (near + side, side_step),
        (near + along, along_step),
        (near + l - along, -along_step),
    ]
    .iter()
    .all(|&(at, step)| span.keep(at, step))
    .then_some((span.from, span.to))
}

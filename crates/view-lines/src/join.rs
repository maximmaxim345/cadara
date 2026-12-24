//! Writes what is left of the candidates as curves and joins those that go on.

use crate::candidates::{Candidate, Exact};
use crate::cut::Piece;
use crate::math::{atan2, sin_cos};
use crate::vector::{dot2, length2, lerp2, sub2, V2};
use crate::{Curve2, Item, LineKind, Source, ViewLine};
use std::collections::HashMap;
use std::f64::consts::TAU;

/// How far a polyline may leave out a point.
const STRAIGHT: f64 = 1e-3;
/// How far apart the ends of two polylines may lie that go on as one.
const CLOSE: f64 = 0.02;

fn curve(piece: Piece, candidate: &Candidate) -> Curve2 {
    let ends = [candidate.place(piece.from), candidate.place(piece.to)];
    match &candidate.exact {
        Exact::Line => Curve2::Line(ends),
        Exact::Round {
            center,
            major,
            ratio,
            turns,
        } => {
            let turn = |at: f64| {
                let i = (at as usize).min(turns.len() - 2);
                let (t, step) = (at - i as f64, turns[i + 1] - turns[i]);
                // Even steps on the chord are not even turns.
                let (sin, cos) = sin_cos(step);
                atan2(t * sin, 1.0 + t * (cos - 1.0)) + turns[i]
            };
            let (a, b) = (turn(piece.from), turn(piece.to));
            let whole =
                candidate.closed() && piece.from <= 0.0 && piece.to >= candidate.segments() as f64;
            let span = if whole {
                [0.0, TAU]
            } else {
                [a.min(b), (b - a).abs()]
            };
            round(*center, *major, *ratio, span)
        }
        Exact::Free => {
            let (first, last) = (piece.from.floor() as usize + 1, piece.to.ceil() as usize);
            let mut points = vec![ends[0]];
            points.extend((first..last).map(|i| candidate.flat(i)));
            points.push(ends[1]);
            Curve2::Polyline(simplified(&points))
        }
    }
}

fn round(center: V2, major: V2, ratio: f64, [start, sweep]: [f64; 2]) -> Curve2 {
    if ratio < 1.0 {
        return Curve2::Ellipse {
            center,
            major,
            ratio,
            start: start.rem_euclid(TAU),
            sweep,
        };
    }
    Curve2::Arc {
        center,
        radius: length2(major),
        start: (start + atan2(major[1], major[0])).rem_euclid(TAU),
        sweep,
    }
}

/// `points` without those closer than [`STRAIGHT`] to the line between their neighbors.
fn simplified(points: &[V2]) -> Vec<V2> {
    let mut keep = vec![false; points.len()];
    let last = points.len() - 1;
    (keep[0], keep[last]) = (true, true);
    let mut open = vec![(0, last)];
    while let Some((from, to)) = open.pop() {
        let along = sub2(points[to], points[from]);
        let square = dot2(along, along).max(1e-18);
        let off = |i: usize| {
            let t = (dot2(sub2(points[i], points[from]), along) / square).clamp(0.0, 1.0);
            length2(sub2(points[i], lerp2(points[from], points[to], t)))
        };
        let farthest = (from + 1..to).max_by(|&a, &b| off(a).total_cmp(&off(b)));
        if let Some(i) = farthest.filter(|&i| off(i) > STRAIGHT) {
            keep[i] = true;
            open.extend([(from, i), (i, to)]);
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(p, keep)| keep.then_some(*p))
        .collect()
}

/// What two lines must share to become one: whether hidden, the kind and the edge or face.
type Look = (bool, LineKind, Source);

const fn look(line: &ViewLine) -> Look {
    (line.hidden, line.kind, line.from)
}

/// The lines of a view, joining what one edge or face draws as arcs of one circle or ellipse or
/// as polylines that meet end to end.
#[derive(Debug, Default)]
pub struct Lines {
    /// `None` where a line went into a later one.
    written: Vec<Option<ViewLine>>,
    /// The arcs of each circle and ellipse, known by its rounded numbers.
    rounds: HashMap<(Look, [i64; 6]), Vec<usize>>,
    /// The polylines by the cells of their ends, [`CLOSE`] wide.
    ends: HashMap<(Look, [i64; 2]), Vec<usize>>,
}

impl Lines {
    pub fn add(&mut self, piece: Piece, candidate: &Candidate) {
        let line = ViewLine {
            curve: curve(piece, candidate),
            kind: candidate.kind,
            hidden: piece.hidden,
            from: candidate.from,
        };
        match &line.curve {
            Curve2::Line(_) => self.written.push(Some(line)),
            Curve2::Arc { .. } | Curve2::Ellipse { .. } => self.add_round(line),
            Curve2::Polyline(_) => self.add_polyline(line),
        }
    }

    pub fn finish(self) -> Vec<ViewLine> {
        self.written.into_iter().flatten().collect()
    }

    fn add_round(&mut self, mut line: ViewLine) {
        let key = (look(&line), rounded(&line.curve));
        let group = self.rounds.entry(key).or_default();
        // Joining two arcs can close the gap to a third.
        loop {
            let mate = group.iter().enumerate().find_map(|(at, &index)| {
                let span = together(
                    span(&self.written[index].as_ref()?.curve)?,
                    span(&line.curve)?,
                )?;
                Some((at, span))
            });
            let Some((at, joined)) = mate else { break };
            self.written[group.swap_remove(at)] = None;
            if let Curve2::Arc { start, sweep, .. } | Curve2::Ellipse { start, sweep, .. } =
                &mut line.curve
            {
                [*start, *sweep] = joined;
            }
        }
        group.push(self.written.len());
        self.written.push(Some(line));
    }

    fn add_polyline(&mut self, line: ViewLine) {
        let look = look(&line);
        let cell = |p: V2| p.map(|v| (v / CLOSE).floor() as i64);
        let Curve2::Polyline(mut points) = line.curve else {
            unreachable!("only polylines are added here");
        };
        for _ in 0..2 {
            let end = points[points.len() - 1];
            let [x, y] = cell(end);
            let mate = (-1..=1)
                .flat_map(|dx| (-1..=1).map(move |dy| [x + dx, y + dy]))
                .filter_map(|cell| self.ends.get(&(look, cell)))
                .flatten()
                .find_map(|&index| {
                    let rest = going_on(&points, self.written[index].as_ref()?)?;
                    Some((index, rest))
                });
            if let Some((index, rest)) = mate {
                points.extend(rest);
                self.written[index] = None;
            }
            points.reverse();
        }
        for end in [points[0], points[points.len() - 1]] {
            let key = (look, cell(end));
            self.ends.entry(key).or_default().push(self.written.len());
        }
        self.written.push(Some(ViewLine {
            curve: Curve2::Polyline(points),
            ..line
        }));
    }
}

/// The numbers of a circle or ellipse in thousandths, the same for all its arcs.
fn rounded(curve: &Curve2) -> [i64; 6] {
    let numbers = match curve {
        Curve2::Arc { center, radius, .. } => [center[0], center[1], *radius, 0.0, 0.0, 0.0],
        Curve2::Ellipse {
            center,
            major,
            ratio,
            ..
        } => [center[0], center[1], major[0], major[1], *ratio, 1.0],
        Curve2::Line(_) | Curve2::Polyline(_) => [0.0; 6],
    };
    numbers.map(|v| (v * 1e3).round() as i64)
}

const fn span(curve: &Curve2) -> Option<[f64; 2]> {
    match curve {
        Curve2::Arc { start, sweep, .. } | Curve2::Ellipse { start, sweep, .. } => {
            Some([*start, *sweep])
        }
        Curve2::Line(_) | Curve2::Polyline(_) => None,
    }
}

/// The start and sweep of two arcs of one circle as one, `None` when they don't meet.
fn together([a, wide]: [f64; 2], [b, broad]: [f64; 2]) -> Option<[f64; 2]> {
    const NEAR: f64 = 1e-4;
    let meets =
        |from: f64, sweep: f64, to: f64| (to - from - sweep + NEAR).rem_euclid(TAU) < 2.0 * NEAR;
    let start = if meets(a, wide, b) {
        a
    } else if meets(b, broad, a) {
        b
    } else {
        return None;
    };
    let sweep = wide + broad;
    Some([start, if sweep > TAU - 2.0 * NEAR { TAU } else { sweep }])
}

/// The points of the polyline `other` that go on after the last of `points`, when one of its ends lies
/// next to it and it leaves from there without a corner. The two can overlap a little, so its
/// points next to the last of `points` but before it are left out, since the line would go back to them.
fn going_on(points: &[V2], other: &ViewLine) -> Option<Vec<V2>> {
    let Curve2::Polyline(other) = &other.curve else {
        return None;
    };
    let end = points[points.len() - 1];
    let into = sub2(end, points[points.len() - 2]);
    let goes_on = |at: V2, next: V2| {
        let away = sub2(next, at);
        length2(sub2(at, end)) < CLOSE && dot2(into, away) > 0.8 * length2(into) * length2(away)
    };
    // Farther away the line has turned, and its points show where.
    let behind = |p: &V2| {
        let from = sub2(*p, end);
        length2(from) < 2.0 * CLOSE && dot2(into, from) <= 0.0
    };
    let last = other.len() - 1;
    let rest: Vec<V2> = if goes_on(other[0], other[1]) {
        other[1..].iter().copied().skip_while(behind).collect()
    } else if goes_on(other[last], other[last - 1]) {
        let back = other[..last].iter().rev().copied();
        back.skip_while(behind).collect()
    } else {
        return None;
    };
    (!rest.is_empty()).then_some(rest)
}

/// The polylines that `parts` of one line make when they are added in turn, for tests of how they join.
#[must_use]
pub fn joined(parts: Vec<Vec<V2>>) -> Vec<Vec<V2>> {
    let mut lines = Lines::default();
    for part in parts {
        lines.add_polyline(ViewLine {
            curve: Curve2::Polyline(part),
            kind: LineKind::Outline,
            hidden: false,
            from: Source {
                solid: 0,
                item: Item::Face(0),
            },
        });
    }
    lines
        .finish()
        .into_iter()
        .filter_map(|line| match line.curve {
            Curve2::Polyline(points) => Some(points),
            _ => None,
        })
        .collect()
}

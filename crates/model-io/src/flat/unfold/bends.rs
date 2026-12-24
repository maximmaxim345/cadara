//! The bends of one side of the sheet, put together from its round faces.

use super::walk::{Map, Solid, Surface, CLOSE};
use super::Laid;
use crate::flat::sheet::Ring;
use nalgebra::Vector2;

/// Faces bent around one axis at one place of the flat sheet and by one angle.
pub(super) struct Bent {
    pub(super) faces: Vec<usize>,
    pub(super) surface: Surface,
    pub(super) across: Vector2<f64>,
    along: Vector2<f64>,
    /// Its extent across the bend.
    pub(super) range: [f64; 2],
    /// The extents along the bend of what it is made of.
    spans: Vec<[f64; 2]>,
    pub(super) scale: f64,
}

impl Laid {
    /// The bends of this side. Faces that hang together count as one, and so do those that start
    /// and end at one place, as beside a slot across the bend.
    pub(super) fn bends(&self, solid: &Solid) -> Vec<Bent> {
        let pieces = &self.walked.pieces;
        let group = self.walked.bent(solid);
        let mut bends: Vec<(usize, Bent)> = Vec::new();
        for (at, piece) in pieces.iter().enumerate() {
            let (Map::Bend(roll), Some(ring)) = (&piece.map, self.pieces[at].first()) else {
                continue;
            };
            let along = Vector2::new(-roll.across.y, roll.across.x);
            let extent = |v: Vector2<f64>| {
                let points = ring.points.iter().map(|p| Vector2::from(*p).dot(&v));
                points.fold([f64::MAX, f64::MIN], |[low, high], at| {
                    [low.min(at), high.max(at)]
                })
            };
            let bend = Bent {
                faces: vec![piece.face],
                surface: solid.faces[piece.face].surface,
                across: roll.across,
                along,
                range: extent(roll.across),
                spans: vec![extent(along)],
                scale: roll.scale,
            };
            match bends.iter_mut().find(|(first, _)| *first == group[at]) {
                Some((_, first)) => first.add(bend),
                None => bends.push((group[at], bend)),
            }
        }
        let mut found: Vec<Bent> = Vec::new();
        for (_, bend) in bends {
            let alike = |other: &&mut Bent| bend.meets(other) && bend.off(other) < CLOSE;
            match found.iter_mut().find(alike) {
                Some(first) => first.add(bend),
                None => found.push(bend),
            }
        }
        found
    }
}

impl Bent {
    /// Whether both are around one axis and at one place of the flat sheet.
    fn meets(&self, other: &Self) -> bool {
        let [low, high] = other.range_like(self);
        self.surface.coaxial(&other.surface)
            && self.across.perp(&other.across).abs() < 1e-3
            && low < self.range[1] + CLOSE
            && high > self.range[0] - CLOSE
    }

    /// How much further one of both goes around than the other.
    fn off(&self, other: &Self) -> f64 {
        let [low, high] = other.range_like(self);
        (low - self.range[0])
            .abs()
            .max((high - self.range[1]).abs())
    }

    /// The one of `bends`, of either side, that is this bend. A cut straight down reaches further
    /// into one side of a bend than into the other, so it is the one that fits best.
    pub(super) fn among(&self, bends: &[Self]) -> Option<usize> {
        let beside = |other: &Self| {
            let spans = other.spans_like(self);
            self.spans.iter().any(|[low, high]| {
                let shared = |[a, b]: &[f64; 2]| high.min(*b) - low.max(*a) > CLOSE;
                spans.iter().any(shared)
            })
        };
        (bends.iter().enumerate())
            .filter(|(_, other)| self.meets(other) && beside(other))
            .min_by(|(_, a), (_, b)| self.off(a).total_cmp(&self.off(b)))
            .map(|(at, _)| at)
    }

    /// Its extent across, counted in the direction of `like`.
    fn range_like(&self, like: &Self) -> [f64; 2] {
        turned(self.range, self.across.dot(&like.across) < 0.0)
    }

    fn spans_like(&self, like: &Self) -> Vec<[f64; 2]> {
        let turn = self.along.dot(&like.along) < 0.0;
        self.spans.iter().map(|span| turned(*span, turn)).collect()
    }

    fn add(&mut self, other: Self) {
        let [low, high] = other.range_like(self);
        self.range = [self.range[0].min(low), self.range[1].max(high)];
        self.spans.extend(other.spans_like(self));
        self.faces.extend(other.faces);
    }

    /// Its middle where it lies inside `cut`, an outline and its openings.
    pub(super) fn lines(&self, cut: &[Ring]) -> Vec<[[f64; 2]; 2]> {
        let middle = f64::midpoint(self.range[0], self.range[1]);
        let at = |along: f64| -> [f64; 2] { (self.across * middle + self.along * along).into() };
        // Another bend in line with this one has its own line.
        let own = |along: &f64| {
            let spans = self.spans.iter();
            let mut near = spans.map(|[low, high]| low - CLOSE..=high + CLOSE);
            near.any(|span| span.contains(along))
        };
        let mut stops: Vec<f64> = (cut.iter().flat_map(Ring::sides))
            .filter_map(|(a, b)| {
                let (a, b) = (Vector2::from(a), Vector2::from(b));
                let (from, to) = (a.dot(&self.across) - middle, b.dot(&self.across) - middle);
                ((from > 0.0) != (to > 0.0)).then(|| {
                    let crossing = a + (b - a) * (from / (from - to));
                    crossing.dot(&self.along)
                })
            })
            // An opening may be larger in the file than on this side.
            .chain(self.spans.iter().flatten().copied())
            .filter(own)
            .collect();
        stops.sort_by(f64::total_cmp);
        let inside = |p| cut[0].holds(p) && !cut[1..].iter().any(|opening| opening.holds(p));
        let mut lines: Vec<[f64; 2]> = Vec::new();
        for pair in stops.windows(2) {
            let middle = f64::midpoint(pair[0], pair[1]);
            if pair[1] - pair[0] < CLOSE || !own(&middle) || !inside(at(middle)) {
                continue;
            }
            match lines.last_mut() {
                // Two faces of it meet here.
                Some(last) if pair[0] - last[1] < CLOSE => last[1] = pair[1],
                _ => lines.push([pair[0], pair[1]]),
            }
        }
        lines.into_iter().map(|line| line.map(at)).collect()
    }
}

fn turned([low, high]: [f64; 2], turn: bool) -> [f64; 2] {
    if turn {
        [-high, -low]
    } else {
        [low, high]
    }
}

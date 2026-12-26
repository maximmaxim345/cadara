//! How the free points of a sketch can still move.

use super::sketch::Point2D;
use sketch_solver::math;
use std::collections::BTreeMap;
use uuid::Uuid;

/// Where a free point, or a group of points moving together, can slide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slide {
    /// Both ways along this unit direction only.
    Along(Point2D),
    /// In every direction of the sketch plane.
    Anywhere,
}

/// Free points whose distances to each other are fixed, so they only move together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeGroup {
    pub points: Vec<Uuid>,
    /// The middle of the points.
    pub center: Point2D,
    /// Where the group slides, `None` when it only turns about a point.
    pub slide: Option<Slide>,
    pub turns: bool,
}

/// How the points of a sketch that can still move do so.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SketchFreedom {
    /// Every point that can still move, and the end of every arm whose other side no dimension holds, with where it slides.
    pub slides: Vec<(Uuid, Slide)>,
    /// The free points that only move together.
    pub groups: Vec<FreeGroup>,
}

/// The velocity of a point along each direction that moves it, of an orthonormal basis of those the sketch can still move in.
pub(crate) type Motions = [(usize, (f64, f64))];

/// A free point at `at`, with its [`Motions`] and where it lands after each of the [`NUDGES`] that solves.
pub(crate) struct Moving {
    pub id: Uuid,
    pub at: Point2D,
    pub nudged: Vec<Point2D>,
    pub motions: Vec<(usize, (f64, f64))>,
}

/// Squared speeds up to this count as standing still, matching the solver's pinned points.
const STILL: f64 = 1e-12;
/// The smaller spread of the velocities below this share of the larger leaves one direction.
const ONE_DIRECTION: f64 = 1e-8;
/// A rate of change of a distance up to this, per unit of motion, counts as none.
const RIGID: f64 = 1e-6;
/// How far [`nudge`] moves the fastest free point, as a share of the sketch's extent.
const NUDGE: f64 = 1e-2;
/// Turns between the shares of one direction and the next, for each [`nudge`], two since one can leave a joint that folds almost straight.
pub(crate) const NUDGES: [f64; 2] = [0.618_033_988_749_895, 0.414_213_562_373_095];
/// A distance that changes after [`nudge`] by more than this share of the square of how far its ends moved apart, over the distance, is not fixed.
const BENDS: f64 = 1e-3;
/// Lengths up to this share of the sketch's size count as zero, above the solver's precision.
const NOISE: f64 = 1e-9;

/// The share of each direction for one step that mixes them all and moves the fastest of the points with `motions` by a hundredth of `extent`.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn nudge<'a>(
    motions: impl Iterator<Item = &'a Motions>,
    directions: usize,
    extent: f64,
    turn: f64,
) -> Vec<f64> {
    // Uneven shares, so no combination of the directions cancels out by the symmetry of the sketch.
    let mix: Vec<f64> = (1..=directions)
        .map(|k| 0.5 + (k as f64 * turn).fract())
        .collect();
    let fastest = motions
        .map(|velocities| {
            let (x, y) = velocities.iter().fold((0.0, 0.0), |(x, y), &(k, v)| {
                (math::mul_add(mix[k], v.0, x), math::mul_add(mix[k], v.1, y))
            });
            math::hypot(x, y)
        })
        .fold(0.0, f64::max);
    if fastest == 0.0 {
        return mix;
    }
    let scale = NUDGE * extent / fastest;
    mix.iter().map(|share| share * scale).collect()
}

/// Where the velocities `motions` let a point slide, `None` when they are all zero.
pub(crate) fn slide(motions: impl IntoIterator<Item = (f64, f64)>) -> Option<Slide> {
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for (x, y) in motions {
        xx = math::mul_add(x, x, xx);
        xy = math::mul_add(x, y, xy);
        yy = math::mul_add(y, y, yy);
    }
    let half = f64::midpoint(xx, yy);
    let spread = math::hypot((xx - yy) / 2.0, xy);
    let (large, small) = (half + spread, half - spread);
    if large < STILL {
        return None;
    }
    if small > ONE_DIRECTION * large {
        return Some(Slide::Anywhere);
    }
    let (x, y) = if xy.abs() > 1e-12 * large {
        (large - yy, xy)
    } else if xx >= yy {
        (1.0, 0.0)
    } else {
        (0.0, 1.0)
    };
    let length = math::hypot(x, y);
    let sign = if x < 0.0 || (x == 0.0 && y < 0.0) {
        -1.0
    } else {
        1.0
    };
    Some(Slide::Along(Point2D::new(
        sign * x / length,
        sign * y / length,
    )))
}

type Velocity = (f64, f64);

/// The velocities of `a` and `b` along each direction that moves either.
pub(crate) fn together(a: &Motions, b: &Motions) -> impl Iterator<Item = (Velocity, Velocity)> {
    let mut velocities: BTreeMap<usize, (Velocity, Velocity)> = BTreeMap::new();
    for &(k, velocity) in a {
        velocities.entry(k).or_default().0 = velocity;
    }
    for &(k, velocity) in b {
        velocities.entry(k).or_default().1 = velocity;
    }
    velocities.into_values()
}

/// The velocity of `a` as seen from `b` along each direction that moves either.
fn relative(a: &Motions, b: &Motions) -> impl Iterator<Item = (f64, f64)> {
    let mut velocities: BTreeMap<usize, (f64, f64)> = a.iter().copied().collect();
    for &(k, (x, y)) in b {
        let velocity = velocities.entry(k).or_default();
        velocity.0 -= x;
        velocity.1 -= y;
    }
    velocities.into_values()
}

/// The velocities of the end of an arm behind its point at `from`, `length` away and opposite the end at `to`, where both move by each of `motions` and that length changes on its own. `None` for an arm of no length.
pub(crate) fn behind_motions(
    from: Point2D,
    to: Point2D,
    length: f64,
    motions: impl Iterator<Item = ((f64, f64), (f64, f64))>,
) -> Option<Vec<(f64, f64)>> {
    let ahead = from.distance(to);
    if ahead <= NOISE {
        return None;
    }
    let (x, y) = ((to.x - from.x) / ahead, (to.y - from.y) / ahead);
    let turned = motions.map(|(point, end)| {
        let (dx, dy) = (end.0 - point.0, end.1 - point.1);
        // Only the part square to the arm turns it.
        let across = math::mul_add(dy, x, -(dx * y)) * length / ahead;
        (
            math::mul_add(across, y, point.0),
            math::mul_add(-across, x, point.1),
        )
    });
    Some(turned.chain(std::iter::once((x, y))).collect())
}

/// Whether no motion of the sketch changes the distance between `a` and `b`, in a sketch of `size`.
///
/// Every motion keeping it to first order is not enough, since points sliding square to the line between them do too, so the distance must also stay after every nudge.
fn fixed_distance(a: &Moving, b: &Moving, size: f64) -> bool {
    let (dx, dy) = (a.at.x - b.at.x, a.at.y - b.at.y);
    let distance = math::hypot(dx, dy);
    let apart = distance > NOISE * size;
    let stays = |(to_a, to_b): (&Point2D, &Point2D)| {
        let (x, y) = (to_a.x - to_b.x, to_a.y - to_b.y);
        let moved = (x - dx, y - dy);
        let bend = if apart {
            BENDS * math::mul_add(moved.0, moved.0, moved.1 * moved.1) / distance
        } else {
            0.0
        };
        (math::hypot(x, y) - distance).abs() <= math::mul_add(NOISE, size, bend)
    };
    // The nudges reject most pairs in one step, before the check of every direction.
    a.nudged.iter().zip(&b.nudged).all(stays)
        && relative(&a.motions, &b.motions).all(|(vx, vy)| {
            if apart {
                math::mul_add(vx, dx, vy * dy).abs() <= RIGID * distance
            } else {
                math::hypot(vx, vy) < RIGID
            }
        })
}

/// The groups of free points that keep their distances to each other in a sketch of `size`, each point in at most one, in the order of `moving`.
pub(crate) fn rigid_groups(moving: &[Moving], size: f64) -> Vec<FreeGroup> {
    let mut along: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (at, point) in moving.iter().enumerate() {
        for (k, _) in &point.motions {
            along.entry(*k).or_default().push(at);
        }
    }
    let mut taken = vec![false; moving.len()];
    let mut groups = Vec::new();
    for seed in 0..moving.len() {
        if taken[seed] {
            continue;
        }
        let mut members = vec![seed];
        let later = seed + 1..moving.len();
        let lists = || moving[seed].motions.iter().map(|(k, _)| &along[k]);
        // Points no direction moves both of never hold their distance, but in a dense net the lists name most points many times.
        let candidates: Vec<usize> = if lists().map(Vec::len).sum::<usize>() < later.len() {
            let mut shared: Vec<usize> = lists().flatten().copied().collect();
            shared.retain(|at| later.contains(at));
            shared.sort_unstable();
            shared.dedup();
            shared
        } else {
            later.collect()
        };
        for candidate in candidates {
            if !taken[candidate]
                && members
                    .iter()
                    .all(|&m| fixed_distance(&moving[m], &moving[candidate], size))
            {
                members.push(candidate);
            }
        }
        if let Some(group) = group_of(moving, &members, size) {
            for &m in &members {
                taken[m] = true;
            }
            groups.push(group);
        }
    }
    groups
}

/// How the points `members` of `moving` move as one rigid body, `None` for fewer than two points apart in a sketch of `size`.
#[allow(clippy::cast_precision_loss)]
fn group_of(moving: &[Moving], members: &[usize], size: f64) -> Option<FreeGroup> {
    let count = members.len() as f64;
    let center = members.iter().fold(Point2D::new(0.0, 0.0), |sum, &m| {
        Point2D::new(
            sum.x + moving[m].at.x / count,
            sum.y + moving[m].at.y / count,
        )
    });
    let offset = |m: usize| (moving[m].at.x - center.x, moving[m].at.y - center.y);
    let spread: f64 = members
        .iter()
        .map(|&m| {
            let (x, y) = offset(m);
            math::mul_add(x, x, y * y)
        })
        .sum();
    if members.len() < 2 || spread.sqrt() <= NOISE * size {
        return None;
    }
    let radius = (spread / count).sqrt();
    // Each direction moves the group by a velocity of its center and a turn about it.
    let mut motions: BTreeMap<usize, ((f64, f64), f64)> = BTreeMap::new();
    for &m in members {
        let (x, y) = offset(m);
        for &(k, (vx, vy)) in &moving[m].motions {
            let (velocity, turn) = motions.entry(k).or_default();
            velocity.0 += vx / count;
            velocity.1 += vy / count;
            *turn += math::mul_add(x, vy, -(y * vx)) / spread;
        }
    }
    let turning = motions
        .values()
        .copied()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .filter(|(_, turn)| turn.abs() * radius > RIGID);
    // Slides are the motions left once the turning one is taken out of each.
    let slides = motions.values().map(|&((x, y), turn)| match turning {
        Some(((tx, ty), pivot)) => {
            let share = turn / pivot;
            (math::mul_add(share, -tx, x), math::mul_add(share, -ty, y))
        }
        None => (x, y),
    });
    Some(FreeGroup {
        points: members.iter().map(|&m| moving[m].id).collect(),
        center,
        slide: slide(slides),
        turns: turning.is_some(),
    })
}

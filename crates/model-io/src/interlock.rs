//! Which bodies no straight pull takes apart, like a ball in its socket or a hinge around its pin.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "columns are few and clamped to their count"
)]
#![allow(
    clippy::suboptimal_flops,
    reason = "a fused step is a slow call on processors without one"
)]
#![allow(
    clippy::future_not_send,
    reason = "the thread that looks runs it to its end, and a page has only one"
)]

use crate::print::{Printable, Side};
use crate::slices::at_once;
use crate::together::{bounds, overlapping, Bounds};
use nalgebra::Vector3;
use std::collections::{HashMap, HashSet};

/// How far a body may reach over another and still slip past it, in millimetres. More than the
/// triangles lie off the faces, less than the play of a fit.
const PLAY: f64 = 0.05;
/// Columns across the longer side of the area two bodies share, first few, which mostly find what
/// holds, then many.
const COLUMNS: [usize; 2] = [32, 128];
/// Least columns across the shorter side.
const NARROW: usize = 8;
/// Most directions a pull is tried in, each both ways.
const DIRECTIONS: usize = 12;
/// What may be spent on the bodies of one part, in filled columns. About 0.2 s, but counted, so a
/// part prints the same on every machine.
pub const WORK: usize = 60_000_000;
/// How many faces are compared with another before a pause, about a millisecond.
const COMPARED: usize = 100_000;
/// What a triangle costs besides the columns it fills.
const TRIANGLE: usize = 16;

/// The bodies of a part that hold each other.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Held {
    /// The ones that stay together, by index, each group of them in order.
    pub pieces: Vec<Vec<usize>>,
    /// Some bodies in no group may hold each other, which would take too long to tell.
    pub unchecked: bool,
}

/// Two bodies that snap together and come apart by bending, like a box and its lid.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snap {
    /// The two, by index.
    pub bodies: [usize; 2],
    /// The faces of each that lock into the other, by the number [`Printable::faces`] gives them.
    pub faces: [Vec<usize>; 2],
}

/// All that may be spent is.
struct Spent;

/// The `bodies` of one part that stay together because no straight pull takes them apart, spending
/// at most `work`, which is [`WORK`] for a user who waits.
///
/// The faces that lock two of the `snapped` bodies into each other don't hold them, everything else
/// between the two still does.
///
/// In a direction each body is blocked by the ones over it. The bodies that block each other in a
/// circle move as one there, and every other split of them is a pull that works.
#[must_use]
pub fn held(bodies: &[&Printable], snapped: &[Snap], work: usize) -> Held {
    at_once(held_in_slices(bodies, snapped, work, async || {}))
}

/// Like [`held`], awaiting what `pause` returns before each piece of work. A piece looks at every
/// point and face of two bodies once at most, or compares about [`COMPARED`] faces.
pub async fn held_in_slices(
    bodies: &[&Printable],
    snapped: &[Snap],
    work: usize,
    pause: impl AsyncFnMut(),
) -> Held {
    let mut check = Check {
        bodies,
        boxes: bodies.iter().map(|body| body.bounds()).collect(),
        directions: Vec::new(),
        spans: HashMap::new(),
        meeting: HashMap::new(),
        over: HashMap::new(),
        turning: HashSet::new(),
        snapped,
        left: work,
        pause,
    };
    let mut held = Held::default();
    let mut open: Vec<Vec<usize>> = vec![(0..bodies.len()).collect()];
    while let Some(set) = open.pop() {
        if set.len() < 2 {
            continue;
        }
        match check.split(&set).await {
            Ok(Split::Apart(sets)) => open.extend(sets),
            Ok(Split::Holds) => held.pieces.push(set),
            Ok(Split::Unknown(pieces)) => {
                held.unchecked = true;
                held.pieces.extend(pieces);
            }
            Err(Spent) => {
                held.unchecked = true;
                break;
            }
        }
    }
    held.pieces.sort_unstable();
    held
}

enum Split {
    /// These come away from each other.
    Apart(Vec<Vec<usize>>),
    Holds,
    /// There are more directions than are tried, and only these surely hold each other.
    Unknown(Vec<Vec<usize>>),
}

/// What is known of a body over another in one direction, so that it is in the way up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Over {
    No,
    /// Only the boxes around the two are known to be.
    Maybe,
    Yes,
}

struct Check<'a, P> {
    bodies: &'a [&'a Printable],
    boxes: Vec<Option<Bounds>>,
    /// Every direction tried so far.
    directions: Vec<Vector3<f64>>,
    /// The box around a body as a direction sees it, whose axis comes last.
    spans: HashMap<(usize, usize), Option<Bounds>>,
    /// The faces where two bodies can meet.
    meeting: HashMap<(usize, usize), Vec<Side>>,
    /// Whether the second body is over the first in a direction, for the ones looked at closely.
    over: HashMap<(usize, usize, usize), bool>,
    /// Pairs that hold each other by a face that may turn out of the other one, like a thread.
    turning: HashSet<(usize, usize)>,
    snapped: &'a [Snap],
    /// What may still be spent.
    left: usize,
    pause: P,
}

impl<P: AsyncFnMut()> Check<'_, P> {
    async fn split(&mut self, set: &[usize]) -> Result<Split, Spent> {
        let boxes: Vec<_> = set.iter().map(|body| self.boxes[*body]).collect();
        let apart = |parts: Vec<Vec<usize>>| {
            let bodies = |part: Vec<usize>| part.into_iter().map(|at| set[at]).collect();
            Split::Apart(parts.into_iter().map(bodies).collect())
        };
        let groups = overlapping(&boxes);
        if groups.len() != 1 {
            return Ok(apart(groups));
        }
        self.spend(set.len() * set.len()).await?;
        let near: Vec<(usize, usize)> = pairs(set)
            .filter(|(a, b)| overlapping(&[self.boxes[*a], self.boxes[*b]]).len() == 1)
            .collect();
        let (directions, all) = self.directions(&near).await?;
        // The boxes alone tell most bodies apart that only stand beside each other.
        for direction in &directions {
            let parts = self.circles(*direction, set, Over::Maybe).await?;
            if parts.len() > 1 {
                return Ok(apart(parts));
            }
        }
        let mut pieces = Vec::new();
        if !all {
            // Every two of the bodies have fewer ways to try.
            let mut sure = HashSet::new();
            for (a, b) in &near {
                if self.surely_hold((*a, *b)).await? {
                    sure.extend([(*a, *b), (*b, *a)]);
                }
            }
            pieces = circles(set.len(), |a, b| sure.contains(&(set[a], set[b])));
            if pieces.len() == 1 {
                return Ok(Split::Holds);
            }
        }
        for direction in &directions {
            for (a, b) in &near {
                self.look(*direction, *a, *b).await?;
            }
            if self.circles(*direction, set, Over::Yes).await?.len() == 1 {
                continue;
            }
            for (a, b) in pairs(set) {
                self.look(*direction, a, b).await?;
            }
            let parts = self.circles(*direction, set, Over::Yes).await?;
            if parts.len() > 1 {
                return Ok(apart(parts));
            }
        }
        let turning: Vec<_> = (near.into_iter())
            .filter(|pair| self.hold(&directions, *pair) && self.turns(*pair))
            .collect();
        if !turning.is_empty() {
            self.turning.extend(turning);
            return Ok(Split::Apart(vec![set.to_vec()]));
        }
        if all {
            return Ok(Split::Holds);
        }
        pieces.retain(|piece| piece.len() > 1);
        for body in pieces.iter_mut().flatten() {
            *body = set[*body];
        }
        Ok(Split::Unknown(pieces))
    }

    /// Whether two bodies hold each other in every direction the faces where they meet give.
    async fn surely_hold(&mut self, pair: (usize, usize)) -> Result<bool, Spent> {
        let (directions, all) = self.directions(&[pair]).await?;
        if !all || self.turns(pair) {
            return Ok(false);
        }
        for direction in directions {
            self.span(direction, pair.0).await?;
            self.span(direction, pair.1).await?;
            self.look(direction, pair.0, pair.1).await?;
            if !self.hold(&[direction], pair) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether one of two bodies may turn out of the other where they meet, like a screw.
    fn turns(&self, pair: (usize, usize)) -> bool {
        self.meeting[&pair].iter().any(|side| side.free)
    }

    /// Whether each of two bodies is known to block the other along all of `directions`.
    fn hold(&self, directions: &[usize], (a, b): (usize, usize)) -> bool {
        directions.iter().all(|&direction| {
            self.over(direction, a, b) == Over::Yes && self.over(direction, b, a) == Over::Yes
        })
    }

    /// Pauses before the work too, see [`held_in_slices`].
    async fn spend(&mut self, work: usize) -> Result<(), Spent> {
        (self.pause)().await;
        let left = self.left.checked_sub(work);
        self.left = left.unwrap_or(0);
        left.map(|_| ()).ok_or(Spent)
    }

    /// The directions to pull the bodies of the pairs `near` in, the likeliest first, and whether
    /// these are all: the axes, those of the round faces where two meet and what the flat ones
    /// there look at.
    async fn directions(&mut self, near: &[(usize, usize)]) -> Result<(Vec<usize>, bool), Spent> {
        let mut round: Vec<(usize, usize)> = [Vector3::x(), Vector3::y(), Vector3::z()]
            .map(|axis| (self.direction(axis), 0))
            .to_vec();
        let mut flat = Vec::new();
        for pair in near {
            self.meet(*pair).await?;
            let sides = self.meeting[pair].clone();
            self.spend(sides.len() * TRIANGLE).await?;
            for axis in sides.iter().filter_map(|side| side.axis) {
                let axis = self.direction(axis);
                match round.iter_mut().find(|(known, _)| *known == axis) {
                    Some((_, count)) => *count += 1,
                    None => round.push((axis, 1)),
                }
            }
            flat.extend(sides.iter().filter_map(|side| side.flat));
        }
        let all = round.len() <= DIRECTIONS;
        // The part's own axes are always tried.
        round[3..].sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        round.truncate(DIRECTIONS);
        round.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let mut found: Vec<usize> = round.into_iter().map(|(axis, _)| axis).collect();
        flat.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (normal, _) in flat {
            if found.len() >= DIRECTIONS {
                break;
            }
            let normal = self.direction(normal);
            if !found.contains(&normal) {
                found.push(normal);
            }
        }
        Ok((found, all))
    }

    /// Which of the known directions `along` is, either way.
    fn known(&self, along: &Vector3<f64>) -> Option<usize> {
        let same = |known: &Vector3<f64>| known.cross(along).norm() < 1e-3;
        self.directions.iter().position(same)
    }

    fn direction(&mut self, along: Vector3<f64>) -> usize {
        self.known(&along).unwrap_or_else(|| {
            self.directions.push(along);
            self.directions.len() - 1
        })
    }

    /// Finds the faces where two bodies can meet.
    async fn meet(&mut self, (a, b): (usize, usize)) -> Result<(), Spent> {
        if self.meeting.contains_key(&(a, b)) {
            return Ok(());
        }
        let reaching = |one: usize, other: usize| -> Vec<Side> {
            let locking = self.locking(one, other);
            let sides = self.bodies[one].sides().enumerate();
            sides
                .filter(|(face, side)| {
                    near(side.bounds, self.boxes[other]) && !locking.contains(face)
                })
                .map(|(_, side)| side)
                .collect()
        };
        let sides = [reaching(a, b), reaching(b, a)];
        self.spend(sides[0].len() * sides[1].len()).await?;
        let mut meeting = Vec::new();
        let mut compared = 0;
        for (own, others) in [(&sides[0], &sides[1]), (&sides[1], &sides[0])] {
            for side in own {
                if compared >= COMPARED {
                    compared = 0;
                    (self.pause)().await;
                }
                let mut bounds = others.iter().map(|other| other.bounds);
                let meets = bounds.position(|other| near(side.bounds, other));
                compared += meets.map_or(others.len(), |at| at + 1);
                if meets.is_some() {
                    meeting.push(*side);
                }
            }
        }
        self.meeting.insert((a, b), meeting);
        Ok(())
    }

    /// The faces of a body that only lock it into the `other` one.
    fn locking(&self, body: usize, other: usize) -> HashSet<usize> {
        let snapped = self.snapped.iter();
        let faces = snapped.flat_map(|Snap { bodies, faces }| {
            let of = (0..2).filter(|&at| [bodies[at], bodies[1 - at]] == [body, other]);
            of.flat_map(|at| faces[at].iter().copied())
        });
        faces.collect()
    }

    /// The bodies of `set` in groups that block each other in a circle along a direction. What is
    /// over a body at least as surely as `least` blocks it.
    async fn circles(
        &mut self,
        direction: usize,
        set: &[usize],
        least: Over,
    ) -> Result<Vec<Vec<usize>>, Spent> {
        self.spend(set.len() * set.len()).await?;
        for body in set {
            self.span(direction, *body).await?;
        }
        Ok(circles(set.len(), |low, high| {
            let over = self.over(direction, set[low], set[high]);
            over == Over::Yes || over == least
        }))
    }

    fn over(&self, direction: usize, low: usize, high: usize) -> Over {
        if self.turning.contains(&(low.min(high), low.max(high))) {
            return Over::No;
        }
        if let Some(over) = self.over.get(&(direction, low, high)) {
            return if *over { Over::Yes } else { Over::No };
        }
        let spans = [low, high].map(|body| self.spans.get(&(direction, body)).copied().flatten());
        let [Some(low), Some(high)] = spans else {
            return Over::No;
        };
        let beside = (0..2).any(|axis| shared(&low, &high, axis) < PLAY);
        if beside || high[1][2] - low[0][2] < PLAY {
            Over::No
        } else {
            Over::Maybe
        }
    }

    /// The box around a body as `direction` sees it.
    async fn span(&mut self, direction: usize, body: usize) -> Result<Option<Bounds>, Spent> {
        if let Some(span) = self.spans.get(&(direction, body)) {
            return Ok(*span);
        }
        let vertices = &self.bodies[body].vertices;
        self.spend(vertices.len()).await?;
        let frame = frame(&self.directions[direction]);
        let span = bounds(vertices.iter().map(|vertex| seen(&frame, vertex)));
        self.spans.insert((direction, body), span);
        Ok(span)
    }

    /// Finds whether one of two bodies is over the other along `direction`.
    async fn look(&mut self, direction: usize, a: usize, b: usize) -> Result<(), Spent> {
        let maybe = |low, high| self.over(direction, low, high) == Over::Maybe;
        if !maybe(a, b) && !maybe(b, a) {
            return Ok(());
        }
        let spans = [
            self.span(direction, a).await?,
            self.span(direction, b).await?,
        ];
        let [Some(one), Some(other)] = spans else {
            return Ok(());
        };
        let from = [0, 1].map(|axis| one[0][axis].max(other[0][axis]));
        let to = [0, 1].map(|axis| one[1][axis].min(other[1][axis]));
        let frame = frame(&self.directions[direction]);
        let mut triangles = [Vec::new(), Vec::new()];
        for ([body, other], inside) in [[a, b], [b, a]].into_iter().zip(&mut triangles) {
            let locking = self.locking(body, other);
            let body = self.bodies[body];
            self.spend(body.vertices.len() + body.triangles.len())
                .await?;
            let corners: Vec<_> = (body.vertices.iter())
                .map(|vertex| seen(&frame, vertex))
                .collect();
            let all = body.triangles.iter().zip(&body.faces);
            inside.extend(
                all.filter(|(_, face)| !locking.contains(face))
                    .map(|(triangle, _)| triangle.map(|corner| corners[corner]))
                    .filter(|[p, q, r]| {
                        (0..2).all(|axis| {
                            let least = p[axis].min(q[axis]).min(r[axis]);
                            let most = p[axis].max(q[axis]).max(r[axis]);
                            least < to[axis] + PLAY && most > from[axis] - PLAY
                        })
                    }),
            );
        }
        let mut found = [false; 2];
        for columns in COLUMNS {
            // Neither pass sees all the other does.
            let seen = self
                .pass(&Columns::new(from, to, columns), &triangles)
                .await?;
            found = [found[0] || seen[0], found[1] || seen[1]];
            if found == [true; 2] {
                break;
            }
        }
        self.over.insert((direction, a, b), found[0]);
        self.over.insert((direction, b, a), found[1]);
        Ok(())
    }

    /// Whether the second body is over the first in one of `columns`, and the first over the
    /// second.
    async fn pass(
        &mut self,
        columns: &Columns,
        [one, other]: &[Vec<Corners>; 2],
    ) -> Result<[bool; 2], Spent> {
        let others = self.fill(columns, other, [0.0; 2]).await?;
        // The least of the first body in each column, wherever within the play it stands.
        let mut own = vec![[f64::NEG_INFINITY, f64::INFINITY]; others.len()];
        for shift in [
            [0.0, 0.0],
            [PLAY, 0.0],
            [-PLAY, 0.0],
            [0.0, PLAY],
            [0.0, -PLAY],
        ] {
            let spans = self.fill(columns, one, shift).await?;
            for (own, [low, high]) in own.iter_mut().zip(spans) {
                *own = [own[0].max(low), own[1].min(high)];
            }
        }
        let both = || own.iter().zip(&others);
        Ok([
            both().any(|([low, _], [_, high])| high - low > PLAY),
            both().any(|([_, high], [low, _])| high - low > PLAY),
        ])
    }

    async fn fill(
        &mut self,
        columns: &Columns,
        triangles: &[Corners],
        shift: [f64; 2],
    ) -> Result<Vec<[f64; 2]>, Spent> {
        self.spend(columns.count[0] * columns.count[1]).await?;
        let filled = columns.filled(triangles, shift, self.left);
        let (spans, spent) = filled.ok_or(Spent).inspect_err(|_| self.left = 0)?;
        self.left -= spent;
        Ok(spans)
    }
}

/// The corners of a triangle, their height last.
type Corners = [[f64; 3]; 3];

/// Every two of `set`, the lower one first.
fn pairs(set: &[usize]) -> impl Iterator<Item = (usize, usize)> + '_ {
    let others = |at: usize| set[at + 1..].iter();
    (0..set.len())
        .flat_map(move |at| others(at).map(move |other| (set[at].min(*other), set[at].max(*other))))
}

/// Groups `count` things such that `leads` goes around in a circle within each, or it is one
/// alone.
fn circles(count: usize, leads: impl Fn(usize, usize) -> bool) -> Vec<Vec<usize>> {
    let mut ended = Vec::new();
    let mut seen = vec![false; count];
    for start in 0..count {
        if std::mem::replace(&mut seen[start], true) {
            continue;
        }
        let mut open = vec![(start, 0)];
        while let Some((at, next)) = open.last_mut() {
            if let Some(to) = (*next..count).find(|to| !seen[*to] && leads(*at, *to)) {
                *next = to + 1;
                seen[to] = true;
                open.push((to, 0));
            } else {
                ended.push(*at);
                open.pop();
            }
        }
    }
    let mut groups = Vec::new();
    for start in ended.into_iter().rev() {
        if !std::mem::replace(&mut seen[start], false) {
            continue;
        }
        let mut group = vec![start];
        let mut done = 0;
        while let Some(&to) = group.get(done) {
            let into = (0..count).filter(|from| seen[*from] && leads(*from, to));
            let into: Vec<_> = into.collect();
            for from in into {
                seen[from] = false;
                group.push(from);
            }
            done += 1;
        }
        group.sort_unstable();
        groups.push(group);
    }
    groups.sort_unstable();
    groups
}

/// Two axes across `direction`, then itself.
fn frame(direction: &Vector3<f64>) -> [Vector3<f64>; 3] {
    let across = direction.cross(&if direction.x.abs() < 0.9 {
        Vector3::x()
    } else {
        Vector3::y()
    });
    let across = across.normalize();
    [across, direction.cross(&across), *direction]
}

fn seen(frame: &[Vector3<f64>; 3], point: &Vector3<f64>) -> [f64; 3] {
    frame.map(|axis| axis.dot(point))
}

/// How far two boxes reach into each other along an axis, less than nothing for a gap.
fn shared(a: &Bounds, b: &Bounds, axis: usize) -> f64 {
    a[1][axis].min(b[1][axis]) - a[0][axis].max(b[0][axis])
}

/// Whether two boxes come close enough to each other for what is in them to touch.
fn near(one: Option<Bounds>, other: Option<Bounds>) -> bool {
    one.zip(other)
        .is_some_and(|(a, b)| (0..3).all(|axis| shared(&a, &b, axis) > -PLAY))
}

/// Columns along a direction over a rectangle across it.
struct Columns {
    from: [f64; 2],
    size: [f64; 2],
    count: [usize; 2],
}

impl Columns {
    /// `most` columns across the longer side.
    fn new(from: [f64; 2], to: [f64; 2], most: usize) -> Self {
        let sides = [to[0] - from[0], to[1] - from[1]];
        let longer = sides[0].max(sides[1]);
        let count =
            sides.map(|side| ((side / longer * most as f64).ceil() as usize).clamp(NARROW, most));
        Self {
            from,
            size: [sides[0] / count[0] as f64, sides[1] / count[1] as f64],
            count,
        }
    }

    /// The lowest and the highest point of `triangles`, moved by `shift`, in the middle of each
    /// column, the wrong way around where there is none, and what that cost. `None` once it costs
    /// more than `left`.
    fn filled(
        &self,
        triangles: &[Corners],
        shift: [f64; 2],
        left: usize,
    ) -> Option<(Vec<[f64; 2]>, usize)> {
        let mut spans = vec![[f64::INFINITY, f64::NEG_INFINITY]; self.count[0] * self.count[1]];
        // The columns whose middle lies between two places along a side.
        let between = |from: f64, to: f64, count: usize| {
            let first = (from - 0.5).ceil().max(0.0) as usize;
            let end = ((to - 0.5).floor() + 1.0).clamp(0.0, count as f64) as usize;
            first..end
        };
        let mut spent = 0;
        for triangle in triangles {
            spent += TRIANGLE;
            if spent > left {
                return None;
            }
            let [a, b, c] = triangle.map(|[across, along, height]| {
                let across = (across + shift[0] - self.from[0]) / self.size[0];
                let along = (along + shift[1] - self.from[1]) / self.size[1];
                [across, along, height]
            });
            let (ab, ac) = (minus(b, a), minus(c, a));
            let area = ab[0] * ac[1] - ab[1] * ac[0];
            if area.abs() < 1e-12 {
                continue;
            }
            let along_x = (ab[2] * ac[1] - ac[2] * ab[1]) / area;
            let along_y = (ac[2] * ab[0] - ab[2] * ac[0]) / area;
            let [low, high] = [a[2].min(b[2]).min(c[2]), a[2].max(b[2]).max(c[2])];
            let [front, back] = [a[1].min(b[1]).min(c[1]), a[1].max(b[1]).max(c[1])];
            for row in between(front, back, self.count[1]) {
                let line = row as f64 + 0.5;
                let mut span = [f64::INFINITY, f64::NEG_INFINITY];
                for (p, q) in [(a, b), (b, c), (c, a)] {
                    if (p[1] <= line) != (q[1] <= line) {
                        let meets = p[0] + (q[0] - p[0]) * (line - p[1]) / (q[1] - p[1]);
                        span = [span[0].min(meets), span[1].max(meets)];
                    }
                }
                let columns = between(span[0], span[1], self.count[0]);
                spent += 2 + columns.len();
                for column in columns {
                    let middle = column as f64 + 0.5;
                    let height = a[2] + along_x * (middle - a[0]) + along_y * (line - a[1]);
                    let height = height.clamp(low, high);
                    let span = &mut spans[row * self.count[0] + column];
                    *span = [span[0].min(height), span[1].max(height)];
                }
            }
        }
        (spent <= left).then_some((spans, spent))
    }
}

fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| a[axis] - b[axis])
}

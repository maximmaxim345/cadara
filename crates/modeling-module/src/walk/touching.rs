//! Booleans that reach bodies touching each other.
//!
//! A boolean doesn't compare the solids of one argument with each other, so bodies that touch inside one
//! keep the faces and edges they share, which leaves some fuses unsound.

use super::overlaps::{boxes_apart, Arguments, BoundingBox};
use super::{changed_solids, compound_of, cut_solids, united, Checked, FLUSH, SHARED_TOLERANCE};
use occara::shape::{PointState, Shape, ShapeState};

/// How far apart two boxes may lie for their solids to count as touching.
const TOUCHING: f64 = 1e-6;

/// How far the volume of a curved body may be off, for its size.
pub(super) const ROUNDING: f64 = 1e-5;

/// How far apart faces may lie, one after the other, to be taken as one where a cut of freeform faces goes wrong.
pub(super) const FARTHER: [f64; 3] = [1e-6, 1e-4, 1e-3];

/// How much of a feature's volume the rounding of the bodies may hide.
const SMALL_SHARE: f64 = 0.1;

/// Whether two of the `reached` solids that go into the fuse as one argument may touch each other.
pub(super) fn share_argument(reached: &[Shape], arguments: Option<&Arguments>) -> bool {
    arguments.map_or_else(
        || may_touch(reached),
        |arguments| arguments.shapes.iter().any(|s| may_touch(&s.solids())),
    )
}

pub(super) fn may_touch(solids: &[Shape]) -> bool {
    if solids.len() < 2 {
        return false;
    }
    let boxes: Vec<BoundingBox> = solids.iter().map(Shape::bounding_box).collect();
    boxes
        .iter()
        .enumerate()
        .any(|(i, a)| boxes[i + 1..].iter().any(|b| boxes_touch(a, b)))
}

/// Every solid of `tools` on its own, `None` when no two of one tool may touch each other.
pub(super) fn pieces_apart(tools: &[Shape]) -> Option<Vec<Shape>> {
    let pieces: Vec<Vec<Shape>> = tools.iter().map(Shape::solids).collect();
    pieces
        .iter()
        .any(|pieces| may_touch(pieces))
        .then(|| pieces.concat())
}

/// Whether two boxes come within [`TOUCHING`] of each other, `true` when either is missing.
pub(super) fn boxes_touch(a: &BoundingBox, b: &BoundingBox) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return true;
    };
    (0..3).all(|i| a.0[i] <= b.1[i] + TOUCHING && b.0[i] <= a.1[i] + TOUCHING)
}

/// Whether a face of `solid` has it on both sides, as the wall between two touching bodies has.
pub(super) fn walled(solid: &Shape) -> bool {
    solid.has_two_sided_face(FLUSH)
}

/// Copies of `shapes`, since a boolean may write into its arguments.
pub(super) fn copies(shapes: &[Shape]) -> Option<Vec<Shape>> {
    shapes.iter().map(|shape| shape.deep_copy().ok()).collect()
}

/// The volume of each of `solids`, `None` when the kernel can't measure one.
pub(super) fn volumes(solids: &[Shape]) -> Option<Vec<f64>> {
    solids.iter().map(measured_volume).collect()
}

fn measured_volume(shape: &Shape) -> Option<f64> {
    shape.measures().map(|measures| measures.volume)
}

/// The volume a boolean should give.
pub(super) struct Expected {
    volume: f64,
    /// The volume of the bodies, which the rounding of the measured one grows with.
    whole: f64,
    /// The smallest volume that going wrong can lose or double.
    least: f64,
}

impl Expected {
    /// What the `reached` solids and the `pieces` of a tool fill together, `None` when a boolean telling it fails.
    /// `overlapping` when some of the reached solids overlap each other.
    pub(super) fn new(reached: &[Shape], overlapping: bool, pieces: &[Shape]) -> Option<Self> {
        let mut bodies = copies(reached)?;
        if overlapping {
            bodies = united(&bodies)?.solids();
        }
        let pieces = copies(pieces)?;
        let boxes: Vec<BoundingBox> = pieces.iter().map(Shape::bounding_box).collect();
        let sizes = [volumes(&bodies)?, volumes(&pieces)?].concat();
        let whole: f64 = sizes.iter().sum();
        let mut volume = whole;
        for body in &bodies {
            let bounds = body.bounding_box();
            for (piece, _) in pieces
                .iter()
                .zip(&boxes)
                .filter(|(_, piece)| !boxes_apart(&bounds, piece))
            {
                volume -= measured_volume(&body.intersect_op(piece).shape().ok()?)?;
            }
        }
        Some(Self {
            volume,
            whole,
            least: sizes.into_iter().fold(f64::INFINITY, f64::min),
        })
    }

    /// As much as the `made` solids have, which another boolean of the `reached` ones gave.
    pub(super) fn like(made: &[Shape], reached: &[Shape]) -> Option<Self> {
        let whole = volumes(reached)?;
        Some(Self {
            volume: volumes(made)?.iter().sum(),
            whole: whole.iter().sum(),
            least: whole.into_iter().fold(f64::INFINITY, f64::min),
        })
    }

    /// What is left of the `reached` solids, each counted on its own, with the `tools` cut out.
    pub(super) fn after_cut(reached: &[Shape], tools: &[Shape]) -> Option<Self> {
        let bodies = copies(reached)?;
        let pieces = copies(&tools.iter().flat_map(Shape::solids).collect::<Vec<_>>())?;
        let boxes: Vec<BoundingBox> = pieces.iter().map(Shape::bounding_box).collect();
        let (whole, tools) = (volumes(&bodies)?, volumes(&pieces)?);
        let least = whole
            .iter()
            .chain(&tools)
            .copied()
            .fold(f64::INFINITY, f64::min);
        let whole: f64 = whole.iter().sum();
        let mut volume = whole;
        for body in &bodies {
            let bounds = body.bounding_box();
            let near: Vec<Shape> = pieces
                .iter()
                .zip(&boxes)
                .filter(|(_, piece)| !boxes_apart(&bounds, piece))
                .map(|(piece, _)| piece.clone())
                .collect();
            if !near.is_empty() {
                volume -= measured_volume(&body.intersect_all_op(&near).shape().ok()?)?;
            }
        }
        Some(Self {
            volume,
            whole,
            least,
        })
    }

    /// Whether `solids` have the expected volume, `None` when the kernel can't measure them.
    fn met_by(&self, solids: &[Shape]) -> Option<bool> {
        let slack = (self.least * SHARED_TOLERANCE).max(self.whole * ROUNDING);
        Some(self.off_by(solids)? <= slack)
    }

    /// Whether `solids` can't have lost or doubled the smallest volume, though the rounding of the bodies hides it.
    fn shows_least(&self, solids: &[Shape]) -> bool {
        let told = self.least * SMALL_SHARE;
        self.whole * ROUNDING <= told || self.off_by(solids).is_some_and(|off| off <= told)
    }

    fn off_by(&self, solids: &[Shape]) -> Option<f64> {
        let volume: f64 = volumes(solids)?.iter().sum();
        Some((volume - self.volume).abs())
    }
}

/// What tells whether a boolean of the `reached` solids is sound.
pub(super) struct Judge<'a> {
    pub(super) reached: &'a [Shape],
    pub(super) untouched: &'a [Shape],
    pub(super) expected: Option<Expected>,
    /// Whether a wall inside a solid of the result speaks against it, when no reached one has any.
    pub(super) refuses_walls: bool,
}

impl Judge<'_> {
    /// `None` when only the volume speaks against `body` and the kernel can't measure it.
    pub(super) fn sound(&self, body: &Shape) -> Option<bool> {
        let solids = changed_solids(body, self.untouched);
        // The kernel's checks can crash on a solid without volume.
        let filled = |solids: &[Shape]| solids.iter().all(|solid| solid.volume() > 0.0);
        let valid = |solids: &[Shape]| filled(solids) && solids.iter().all(Shape::is_valid);
        if !filled(&solids) || (!valid(&solids) && valid(self.reached)) {
            return Some(false);
        }
        if self.refuses_walls && solids.iter().any(walled) && !self.reached.iter().any(walled) {
            return Some(false);
        }
        self.expected
            .as_ref()
            .map_or(Some(true), |expected| expected.met_by(&solids))
    }

    /// Whether the volume of `body` tells that not even a small piece is missing.
    pub(super) fn complete(&self, body: &Shape) -> bool {
        self.expected
            .as_ref()
            .is_none_or(|expected| expected.shows_least(&changed_solids(body, self.untouched)))
    }

    fn expects_nothing(&self) -> bool {
        self.expected
            .as_ref()
            .is_some_and(|expected| expected.met_by(&[]) == Some(true))
    }
}

/// The two ways to run a boolean of a tool on bodies which may touch each other.
pub(super) struct Ways<P, A> {
    /// With the bodies that touch in one argument, which can leave the wall between them in the result.
    pub(super) plain: P,
    /// With every body as an argument of its own.
    pub(super) alone: A,
    pub(super) alone_first: bool,
}

impl<P, A> Ways<P, A> {
    /// What the first way `judge` finds sound made, else the plain one and `false`.
    /// In doubt the plain one stays, since a saved step names its faces.
    /// A way runs on the edges the other one merged, so what goes first takes its merge back.
    pub(super) fn sound<H, E>(&self, judge: &Judge<'_>) -> Result<(Checked<H>, bool), E>
    where
        P: Fn() -> Result<Checked<H>, E>,
        A: Fn() -> Result<Checked<H>, E>,
    {
        if self.alone_first {
            if let Ok(made) = (self.alone)() {
                if judge.sound(&made.body) == Some(true) {
                    return Ok((made, true));
                }
                made.undo_merge();
            }
        }
        let plain = (self.plain)();
        let told = plain
            .as_ref()
            .is_ok_and(|made| judge.sound(&made.body) != Some(false));
        let complete = |made: &Checked<H>| judge.complete(&made.body);
        if self.alone_first || (told && plain.as_ref().is_ok_and(complete)) {
            return plain.map(|made| (made, told));
        }
        if let Ok(plain) = &plain {
            plain.undo_merge();
        }
        match (self.alone)() {
            Ok(made) if judge.sound(&made.body) == Some(true) && (!told || complete(&made)) => {
                return Ok((made, true));
            }
            Ok(made) => made.undo_merge(),
            // A cut that should leave nothing fails, whatever the plain one left standing.
            Err(error) if !told && judge.expects_nothing() => return Err(error),
            Err(_) => {}
        }
        let plain = plain?;
        plain.redo_merge();
        Ok((plain, told))
    }
}

/// How many points are tried in the box of a piece, and how many of those inside it tell where it lies.
const TRIED_POINTS: u32 = 256;
const PIECE_POINTS: usize = 16;

/// Points inside `piece`, spread over its box so that no two share a coordinate.
pub(super) fn points_inside(piece: &Shape) -> Option<Vec<[f64; 3]>> {
    // The steps of a sequence that fills a cube evenly.
    const STEPS: [f64; 3] = [
        0.819_172_513_396_164_5,
        0.671_043_606_703_789_3,
        0.549_700_477_901_970_3,
    ];
    let (low, high) = piece.bounding_box()?;
    let points: Vec<[f64; 3]> = (1..=TRIED_POINTS)
        .map(|k| {
            std::array::from_fn(|i| {
                let turns = f64::from(k) * STEPS[i];
                let across = (high[i] - low[i]) * (0.5 + turns).fract();
                low[i] + across
            })
        })
        .collect();
    let states = piece.classify_points(&points, FLUSH)?;
    let inside = points.into_iter().zip(states);
    Some(
        inside
            .filter(|(_, state)| *state == PointState::Inside)
            .map(|(point, _)| point)
            .take(PIECE_POINTS)
            .collect(),
    )
}

/// Whether `piece`, cut from the solids it belongs to, lies outside the `others` it was cut with.
/// `None` when only a part of it does. In doubt it does.
fn left_over(piece: &Shape, others: &[Shape]) -> Option<bool> {
    let points = points_inside(piece).unwrap_or_default();
    let mut covered = vec![false; points.len()];
    for other in others {
        let Some(states) = other.classify_points(&points, FLUSH) else {
            continue;
        };
        for (covered, state) in covered.iter_mut().zip(states) {
            *covered |= state == PointState::Inside;
        }
    }
    let count = covered.iter().filter(|covered| **covered).count();
    match count {
        0 => Some(true),
        _ if count == points.len() => Some(false),
        _ => None,
    }
}

/// Whether `solid` is as large as `tool` and lies in the same box.
fn in_place_of(solid: &Shape, tool: &Shape) -> bool {
    let (Some((low, high)), Some((from, to))) = (solid.bounding_box(), tool.bounding_box()) else {
        return false;
    };
    let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3);
    let (volume, wanted) = (solid.volume(), tool.volume());
    near(low, from) && near(high, to) && (volume - wanted).abs() <= wanted * SMALL_SHARE
}

/// `cut`, what the kernel left of the `targets`, without pieces that lie in the `tools` cut out of them.
/// The kernel can part a tool from a solid and keep both where they share a freeform face.
pub(super) fn without_tools(
    cut: Shape,
    targets: &[Shape],
    tools: &[Shape],
    tool_volume: f64,
) -> Shape {
    let solids = cut.solids();
    let had: usize = targets.iter().map(|target| target.solids().len()).sum();
    if solids.len() <= had {
        return cut;
    }
    let of_tool = |solid: &Shape| {
        // A sliver along an edge has no point far enough inside to tell from.
        let no_points = || points_inside(solid).is_none_or(|points| points.is_empty());
        solid.volume() <= tool_volume * (1.0 + SHARED_TOLERANCE)
            && (left_over(solid, tools) == Some(false)
                || no_points() && tools.iter().any(|tool| in_place_of(solid, tool)))
    };
    let kept: Vec<Shape> = solids.iter().filter(|s| !of_tool(s)).cloned().collect();
    if kept.len() == solids.len() {
        cut
    } else {
        compound_of(&kept)
    }
}

/// A side of what a feature changed.
struct Side {
    shape: Shape,
    volume: f64,
    walled: bool,
}

impl Side {
    /// `None` when `cut` isn't sound, though the bodies it comes from are when `valid`, or not clear of the `others`
    /// it was cut with. A body with a wall inside can come out of a cut whole, which isn't a part of the side.
    fn new(cut: Shape, others: &[Shape], valid: bool) -> Option<Self> {
        let solids = cut.solids();
        // The kernel's checks can crash on a solid without volume.
        if solids.iter().any(|solid| solid.volume() <= 0.0)
            || (valid && !solids.iter().all(Shape::is_valid))
        {
            return None;
        }
        let mut pieces = Vec::new();
        for solid in &solids {
            if left_over(solid, others)? {
                pieces.push(solid.clone());
            }
        }
        Some(Self {
            volume: volumes(&pieces)?.iter().sum(),
            walled: pieces.iter().any(walled),
            shape: if pieces.len() == solids.len() {
                cut
            } else {
                compound_of(&pieces)
            },
        })
    }

    fn nothing() -> Self {
        Self {
            shape: compound_of(&[]),
            volume: 0.0,
            walled: false,
        }
    }
}

/// What a feature added to the bodies and removed from them.
pub(super) struct Changes {
    pub(super) sides: (Shape, Shape),
    /// The sides as the plain cuts give them, when they aren't the `sides`.
    pub(super) plain: Option<(Shape, Shape)>,
}

/// What `after` has that `before` lacks, and the other way round, `None` when the kernel can't tell.
///
/// Bodies that touch can put the wall between them, or a whole one of them, into both sides. So the first sides
/// win that lie where they should and explain how the volume changed, without a wall if possible.
/// On freeform bodies the kernel can keep the whole body in both sides, or lose what changed, which only a `checked`
/// call looks for.
pub(super) fn changes(before: &Shape, after: &Shape, checked: bool) -> Option<Changes> {
    let cut = |shape: &Shape, other: &Shape| shape.subtract_op(other).shape().ok();
    let states = checked.then(|| [before.state(), after.state()]);
    let (added, removed) = (cut(after, before), cut(before, after));
    let (old, new) = (before.solids(), after.solids());
    let touching = may_touch(&old) || may_touch(&new);
    // The piece removed around a rounded rim can have the right volume and
    // a broken face. Cutting with copies of that piece repeats the defect.
    let broken_cut = |cut: &Shape| cut.faces().any(|face| face.is_spline()) && !sound_side(cut);
    let doubtful = checked
        && !touching
        && (!explained(before, after, (added.as_ref(), removed.as_ref()))
            || removed.as_ref().is_some_and(broken_cut));
    let better = if touching || doubtful {
        better_sides(&old, &new, (added.as_ref(), removed.as_ref()))
    } else {
        None
    };
    if doubtful && better.is_none() {
        // A cut that goes wrong leaves looser tolerances behind, which the next one goes wrong on too.
        let fresh = || states.iter().flatten().for_each(ShapeState::restore);
        let sides = FARTHER
            .iter()
            .find_map(|fuzzy| fuzzy_sides(before, after, *fuzzy, fresh));
        if sides.is_none() {
            fresh();
        }
        return sides.map(|sides| Changes { sides, plain: None });
    }
    let plain = added.zip(removed);
    let Some(sides) = better else {
        let sides = if checked {
            plain.map(without_specks)
        } else {
            plain
        };
        return sides.map(|sides| Changes { sides, plain: None });
    };
    let plain = plain
        .filter(|_| !doubtful)
        .filter(|(a, r)| !a.is_same(&sides.0) || !r.is_same(&sides.1));
    Some(Changes { sides, plain })
}

/// What `after` has that `before` lacks, and the other way round, with what lies up to `fuzzy` apart taken as
/// touching, `None` when that isn't sound or doesn't explain how the volume changed. `fresh` puts both back as
/// they were before an earlier cut.
fn fuzzy_sides(
    before: &Shape,
    after: &Shape,
    fuzzy: f64,
    fresh: impl Fn(),
) -> Option<(Shape, Shape)> {
    let cut = |shape: &Shape, other: &Shape| {
        let tools = std::slice::from_ref(other);
        fresh();
        shape.subtract_all_fuzzy_op(tools, fuzzy).shape().ok()
    };
    let (added, removed) = without_specks((cut(after, before)?, cut(before, after)?));
    (sound_side(&added)
        && sound_side(&removed)
        && explained(before, after, (Some(&added), Some(&removed))))
    .then_some((added, removed))
}

fn sound_side(side: &Shape) -> bool {
    // The kernel's checks can crash on a solid without volume.
    side.solids()
        .iter()
        .all(|solid| solid.volume() > 0.0 && solid.is_valid())
}

/// The sides without one that is only a speck beside the other, which the kernel leaves where a small fillet
/// runs out on a freeform face, and can't combine with a body.
fn without_specks((added, removed): (Shape, Shape)) -> (Shape, Shape) {
    const SPECK: f64 = 1e-8;
    let (a, r) = (added.volume(), removed.volume());
    if a < r * SPECK {
        (compound_of(&[]), removed)
    } else if r < a * SPECK {
        (added, compound_of(&[]))
    } else {
        (added, removed)
    }
}

/// The volumes `after` has more and less than `before`, `None` where they don't explain how the volume changed.
pub(super) fn changed_volumes(before: &Shape, after: &Shape) -> Option<(f64, f64)> {
    let added = after.subtract_op(before).shape().ok()?;
    let removed = before.subtract_op(after).shape().ok()?;
    explained(before, after, (Some(&added), Some(&removed)))
        .then(|| (added.volume(), removed.volume()))
}

/// Whether the sides explain how the volume changed from `before` to `after` without holding a whole body both have.
fn explained(before: &Shape, after: &Shape, sides: (Option<&Shape>, Option<&Shape>)) -> bool {
    let (Some(added), Some(removed)) = sides else {
        return false;
    };
    let (old, new) = (before.volume(), after.volume());
    let (added, removed) = (added.volume(), removed.volume());
    let (size, rounding) = (added.max(removed), (old + new) * ROUNDING);
    if size <= 0.0 {
        return (new - old).abs() <= rounding;
    }
    let slack = (size * SHARED_TOLERANCE).max(rounding.min(size * SMALL_SHARE));
    (added - removed - (new - old)).abs() <= slack && added.min(removed) <= old.min(new) / 2.0
}

/// What the `new` solids have that the `old` ones lack, and the other way round, `None` when neither the `plain`
/// cuts nor those of every solid on its own explain how the volume changed.
fn better_sides(
    old: &[Shape],
    new: &[Shape],
    plain: (Option<&Shape>, Option<&Shape>),
) -> Option<(Shape, Shape)> {
    let whole = |solids: &[Shape]| volumes(solids).map(|volumes| volumes.iter().sum::<f64>());
    let (old_volume, new_volume) = (whole(old)?, whole(new)?);
    let grown = new_volume - old_volume;
    let rounding = (old_volume + new_volume) * ROUNDING;
    let explains = |added: &Side, removed: &Side| {
        let size = added.volume.max(removed.volume);
        // A small feature must not get lost in the rounding of large bodies.
        let slack = (size * SHARED_TOLERANCE).max(rounding.min(size * SMALL_SHARE));
        size > 0.0 && (added.volume - removed.volume - grown).abs() <= slack
    };
    let valid = old.iter().chain(new).all(Shape::is_valid);
    let side = |cut: Option<&Shape>, others| cut.and_then(|c| Side::new(c.clone(), others, valid));
    let (added, removed) = (side(plain.0, old), side(plain.1, new));
    if let (Some(a), Some(r)) = (&added, &removed) {
        if explains(a, r) && !a.walled && !r.walled {
            return Some((a.shape.clone(), r.shape.clone()));
        }
    }
    let alone = |solids: &[Shape], tools: &[Shape]| {
        let (_, cut) = cut_solids(solids, tools, None).ok()?;
        Side::new(cut, tools, valid)
    };
    let sides = |plain: Option<Side>, alone: Option<Side>| {
        let told: Vec<Side> = plain.into_iter().chain(alone).collect();
        if told.is_empty() {
            vec![Side::nothing()]
        } else {
            told
        }
    };
    let added = sides(added, alone(new, old));
    let removed = sides(removed, alone(old, new));
    removed
        .iter()
        .flat_map(|r| added.iter().map(move |a| (a, r)))
        .filter(|(a, r)| explains(a, r))
        .min_by_key(|(a, r)| a.walled || r.walled)
        .map(|(a, r)| (a.shape.clone(), r.shape.clone()))
}

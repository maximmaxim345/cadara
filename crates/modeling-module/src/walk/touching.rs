//! Booleans that reach bodies touching each other.
//!
//! A boolean doesn't compare the solids of one argument with each other, so bodies that touch inside one
//! keep the faces and edges they share, which leaves some fuses unsound.

use super::overlaps::{boxes_apart, Arguments, BoundingBox};
use super::{changed_solids, cut_solids, united, Checked, SHARED_TOLERANCE};
use occara::shape::Shape;

/// How far apart two boxes may lie for their solids to count as touching.
const TOUCHING: f64 = 1e-6;

/// How far the volume of a curved body may be off, for its size.
const ROUNDING: f64 = 1e-5;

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

/// Whether two boxes come within [`TOUCHING`] of each other, `true` when either is missing.
fn boxes_touch(a: &BoundingBox, b: &BoundingBox) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return true;
    };
    (0..3).all(|i| a.0[i] <= b.1[i] + TOUCHING && b.0[i] <= a.1[i] + TOUCHING)
}

/// Copies of `shapes`, since a boolean may write into its arguments.
pub(super) fn copies(shapes: &[Shape]) -> Option<Vec<Shape>> {
    shapes.iter().map(|shape| shape.deep_copy().ok()).collect()
}

/// The volume of each of `solids`, `None` when the kernel can't measure one.
fn volumes(solids: &[Shape]) -> Option<Vec<f64>> {
    solids.iter().map(Shape::accurate_volume).collect()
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
                volume -= body.intersect_op(piece).shape().ok()?.accurate_volume()?;
            }
        }
        Some(Self {
            volume,
            whole,
            least: sizes.into_iter().fold(f64::INFINITY, f64::min),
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
                volume -= body
                    .intersect_all_op(&near)
                    .shape()
                    .ok()?
                    .accurate_volume()?;
            }
        }
        Some(Self {
            volume,
            whole,
            least,
        })
    }

    /// [`Expected::after_cut`] for bodies as they are on the two sides of a feature, which can be far smaller than
    /// they are and which a wrong cut leaves whole pieces of.
    fn of_feature(bodies: &[Shape], others: &[Shape]) -> Option<Self> {
        let expected = Self::after_cut(bodies, others)?;
        let others: f64 = volumes(others)?.iter().sum();
        Some(Self {
            least: (expected.whole - others).abs(),
            ..expected
        })
    }

    /// Whether `solids` have the expected volume, `None` when the kernel can't measure them.
    fn met_by(&self, solids: &[Shape]) -> Option<bool> {
        let slack = (self.least * SHARED_TOLERANCE).max(self.whole * ROUNDING);
        let volume: f64 = volumes(solids)?.iter().sum();
        Some((volume - self.volume).abs() <= slack)
    }
}

/// What tells whether a boolean of the `reached` solids is sound.
pub(super) struct Judge<'a> {
    pub(super) reached: &'a [Shape],
    pub(super) untouched: &'a [Shape],
    pub(super) expected: Option<Expected>,
}

impl Judge<'_> {
    /// `None` when only the volume speaks against `body` and the kernel can't measure it.
    fn sound(&self, body: &Shape) -> Option<bool> {
        let solids = changed_solids(body, self.untouched);
        // The kernel's checks can crash on a solid without volume.
        let filled = |solids: &[Shape]| solids.iter().all(|solid| solid.volume() > 0.0);
        let valid = |solids: &[Shape]| filled(solids) && solids.iter().all(Shape::is_valid);
        if !filled(&solids) || (!valid(&solids) && valid(self.reached)) {
            return Some(false);
        }
        self.expected
            .as_ref()
            .map_or(Some(true), |expected| expected.met_by(&solids))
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
        if self.alone_first || told {
            return plain.map(|made| (made, told));
        }
        if let Ok(plain) = &plain {
            plain.undo_merge();
        }
        match (self.alone)() {
            Ok(made) if judge.sound(&made.body) == Some(true) => return Ok((made, true)),
            Ok(made) => made.undo_merge(),
            // A cut that should leave nothing fails, whatever the plain one left standing.
            Err(error) if judge.expects_nothing() => return Err(error),
            Err(_) => {}
        }
        let plain = plain?;
        plain.redo_merge();
        Ok((plain, false))
    }
}

/// `shape` with `other` cut out, every solid of both on its own when the plain cut is unsound.
/// `None` when the cut fails.
pub(super) fn difference(shape: &Shape, other: &Shape) -> Option<Shape> {
    let plain = shape.subtract_op(other).shape().ok();
    let (solids, tools) = (shape.solids(), other.solids());
    if !may_touch(&solids) && !may_touch(&tools) {
        return plain;
    }
    let judge = Judge {
        reached: &solids,
        untouched: &[],
        expected: Expected::of_feature(&solids, &tools),
    };
    if plain
        .as_ref()
        .is_some_and(|left| judge.sound(left) != Some(false))
    {
        return plain;
    }
    cut_solids(&solids, &tools, None)
        .ok()
        .map(|(_, left)| left)
        .filter(|left| judge.sound(left) == Some(true))
        .or(plain)
}

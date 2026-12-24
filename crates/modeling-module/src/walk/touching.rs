//! Fuses that reach bodies touching each other.
//!
//! A boolean doesn't compare the solids of one argument with each other, so bodies that touch inside one
//! keep the faces and edges they share, which leaves some fuses unsound.

use super::overlaps::{boxes_apart, Arguments, BoundingBox};
use super::{changed_solids, united, Checked, SHARED_TOLERANCE};
use occara::shape::{OperationError, Shape};

type Fused<H> = Result<Checked<H>, OperationError>;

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

fn may_touch(solids: &[Shape]) -> bool {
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

/// The volume a fuse should have.
pub(super) struct Expected {
    volume: f64,
    slack: f64,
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
        let volumes = bodies
            .iter()
            .chain(&pieces)
            .map(Shape::accurate_volume)
            .collect::<Option<Vec<f64>>>()?;
        let whole: f64 = volumes.iter().sum();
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
        // A fuse that goes wrong loses or doubles whole pieces of a solid, so the smallest one counts.
        let smallest = volumes.into_iter().fold(f64::INFINITY, f64::min);
        Some(Self {
            volume,
            slack: (smallest * SHARED_TOLERANCE).max(whole * ROUNDING),
        })
    }

    /// Whether `solids` have the expected volume, `None` when the kernel can't measure them.
    fn met_by(&self, solids: &[Shape]) -> Option<bool> {
        let volume = solids
            .iter()
            .map(Shape::accurate_volume)
            .sum::<Option<f64>>()?;
        Some((volume - self.volume).abs() <= self.slack)
    }
}

/// What tells whether a fuse of the `reached` solids is sound.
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
}

/// The two ways to fuse a tool with bodies which may touch each other.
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
    pub(super) fn sound<H>(&self, judge: &Judge<'_>) -> Result<(Checked<H>, bool), OperationError>
    where
        P: Fn() -> Fused<H>,
        A: Fn() -> Fused<H>,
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
            Err(_) => {}
        }
        let plain = plain?;
        plain.redo_merge();
        Ok((plain, false))
    }
}

//! Tools that touch a body only along a line, as the flat end of a handle touches a round neck.
//!
//! Where such a tool also reaches past the rim of the neck, the kernel's fuse can turn the model inside out,
//! drop a piece of it or leave it crossing itself. A tiny step away from the line gives a sound result.

use super::overlaps::BoundingBox;
use super::touching::{boxes_touch, Judge};
use super::{changed_solids, compound_of, Checked, FuseError};
use nalgebra::Vector3;
use occara::geom::{Point, Transformation, Vector};
use occara::shape::{Face, OperationError, Shape, ShapeOperation, SurfaceType};

/// How close two faces have to come to touch.
const TOUCHING: f64 = 1e-6;

/// How far the tool steps aside. The kernel still mixes up both sides at 2e-7.
const STEP: f64 = 1e-6;

/// How far a flat contact may shift with the step, a tenth of the kernel's own precision.
const SHIFT: f64 = 1e-8;

/// How far the cosine between two normals may lie from 1 for the faces to count as parallel.
const PARALLEL: f64 = 1e-6;

/// What a fuse made, with the move of the tool and the moved tool when it stepped aside.
type Fused<H> = (Checked<H>, Option<(ShapeOperation, Shape)>);

/// Where a tool touches the body along lines on round faces.
pub(super) struct LineContact {
    /// The step that takes the tool off the lines, `None` when none does or it would open or shift a flat contact.
    step: Option<Vector3<f64>>,
}

/// Two faces that touch, with the outward normals of both there.
struct Touch {
    body: Vector3<f64>,
    tool: Vector3<f64>,
    round: bool,
    /// Whether they share more than a line or a point.
    flush: bool,
}

impl LineContact {
    /// `None` when `tool` touches none of the `reached` solids along a line of a round face.
    pub(super) fn find(reached: &[Shape], tool: &Shape) -> Option<Self> {
        let around = tool.enclosing_box();
        let near = |faces: &mut dyn Iterator<Item = Face>| -> Vec<(Face, BoundingBox)> {
            faces
                .filter_map(|face| {
                    let bounds = Shape::from_face(&face).enclosing_box();
                    boxes_touch(&around, &bounds).then_some((face, bounds))
                })
                .collect()
        };
        let body = near(&mut reached.iter().flat_map(Shape::faces));
        let tool = near(&mut tool.faces());
        let touches: Vec<Touch> = body
            .iter()
            .flat_map(|a| tool.iter().map(move |b| (a, b)))
            .filter(|((_, a), (_, b))| boxes_touch(a, b))
            .filter_map(|((a, _), (b, _))| Touch::of(a, b))
            .collect();
        let line = |touch: &&Touch| touch.round && !touch.flush && touch.opposed();
        let lines: Vec<&Touch> = touches.iter().filter(line).collect();
        if lines.is_empty() {
            return None;
        }
        let rest: Vec<&Touch> = touches.iter().filter(|touch| !line(touch)).collect();
        Some(Self {
            step: step_off(&lines).filter(|step| rest.iter().all(|touch| touch.outlasts(step))),
        })
    }

    /// What `fuse` makes of `tool`, or of the tool stepped aside when `judge` finds the first result unsound.
    /// Then the moved tool comes with the move that made it. A first result nothing speaks against stays.
    pub(super) fn fuse<H>(
        &self,
        judge: &Judge<'_>,
        tool: &Shape,
        fuse: impl Fn(&Shape) -> Result<Checked<H>, OperationError>,
    ) -> Result<Fused<H>, FuseError> {
        // The volume may hide a lost tool that is small against the rounding of the body.
        let complete = |made: &Checked<H>| judge.complete(&made.body);
        let first = match fuse(tool) {
            Ok(made)
                if judge.sound(&made.body) != Some(false) && !crosses(judge, &made.body, tool) =>
            {
                if complete(&made) {
                    return Ok((made, None));
                }
                // The moved tool goes on with the edges the merged body shares.
                made.undo_merge();
                Some(made)
            }
            Ok(made) => {
                made.undo_merge();
                None
            }
            Err(_) => None,
        };
        // Without the expected volume nothing would tell that the moved tool lost a piece.
        let step = self.step.filter(|_| judge.expected.is_some());
        let aside = step.and_then(|step| {
            let step = Transformation::translation(&Vector::new(step.x, step.y, step.z));
            let op = tool.transform_op(&step);
            let aside = op.shape().ok()?;
            let made = fuse(&aside).ok()?;
            let sound =
                judge.sound(&made.body) == Some(true) && !crosses(judge, &made.body, &aside);
            if !sound || (first.is_some() && !complete(&made)) {
                made.undo_merge();
                return None;
            }
            Some((made, (op, aside)))
        });
        match (first, aside) {
            (_, Some((made, aside))) => Ok((made, Some(aside))),
            (Some(made), None) => {
                made.redo_merge();
                Ok((made, None))
            }
            (None, None) => Err(FuseError::LineContact),
        }
    }
}

/// Whether a solid of `body` crosses itself near `tool`, where none of those `judge` knows did.
pub(super) fn crosses(judge: &Judge<'_>, body: &Shape, tool: &Shape) -> bool {
    // A body that crossed itself there before, as a fillet through a thin wall leaves it, can be added to.
    crosses_near(&changed_solids(body, judge.untouched), tool) && !crosses_near(judge.reached, tool)
}

/// The step at least [`STEP`] away from every line along the mean of their normals, up to twice as long.
/// `None` when a normal lies 60 degrees or more off that mean, as when the lines hold the tool between them.
/// A line on two faces of the body counts twice in the mean, which only turns the step.
fn step_off(lines: &[&Touch]) -> Option<Vector3<f64>> {
    let along: Vector3<f64> = lines.iter().map(|touch| touch.body).sum();
    let along = along.try_normalize(PARALLEL)?;
    let least = lines
        .iter()
        .map(|touch| touch.body.dot(&along))
        .fold(1.0, f64::min);
    (least > 0.5).then(|| along * (STEP / least))
}

impl Touch {
    /// `None` when the faces don't touch or cross each other there.
    fn of(body: &Face, tool: &Face) -> Option<Self> {
        let flat = |face: &Face| matches!(face.surface_type(), Some(SurfaceType::Plane { .. }));
        let (on_body, on_tool) = (Shape::from_face(body), Shape::from_face(tool));
        let closest = on_body
            .distance_within(&on_tool, TOUCHING)
            .filter(|closest| closest.value <= TOUCHING)?;
        let normal = |face: &Face, [x, y, z]: [f64; 3]| {
            let (x, y, z) = face.normal_at(&Point::new(x, y, z))?.get_components();
            Some(Vector3::new(x, y, z))
        };
        let touch = Self {
            body: normal(body, closest.on_self)?,
            tool: normal(tool, closest.on_other)?,
            round: !flat(body) || !flat(tool),
            flush: false,
        };
        if touch.body.dot(&touch.tool).abs() < 1.0 - PARALLEL {
            return None;
        }
        // A boolean may write into its arguments. In doubt the faces are flush, which only keeps the tool in place.
        let shared = || {
            on_body
                .deep_copy()
                .ok()?
                .intersect(&on_tool.deep_copy().ok()?)
                .ok()?
                .area()
        };
        let flush = !touch.opposed() || shared().is_none_or(|area| area > TOUCHING);
        Some(Self { flush, ..touch })
    }

    /// Whether the body and the tool lie on opposite sides of the contact.
    fn opposed(&self) -> bool {
        self.body.dot(&self.tool) < 0.0
    }

    /// Whether the contact is the same after `step`.
    fn outlasts(&self, step: &Vector3<f64>) -> bool {
        !self.flush || (!self.round && self.body.dot(step).abs() <= SHIFT)
    }
}

/// Whether a solid crosses itself within the box around `tool`. Checking all its faces takes far longer.
fn crosses_near(solids: &[Shape], tool: &Shape) -> bool {
    let around = tool.enclosing_box();
    solids.iter().any(|solid| {
        let near: Vec<Shape> = solid
            .faces()
            .map(|face| Shape::from_face(&face))
            .filter(|face| boxes_touch(&around, &face.enclosing_box()))
            .collect();
        compound_of(&near).self_intersects()
    })
}

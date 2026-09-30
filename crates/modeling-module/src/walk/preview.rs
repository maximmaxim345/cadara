use super::extrude::ExtentSpan;
use super::WalkState;
use crate::built_model::ToolExtent;
use crate::operation::extrude::ExtrudeExtent;
use occara::geom::{self, Direction, Point};
use occara::shape::Shape;
use uuid::Uuid;

fn coordinates(point: &Point) -> [f64; 3] {
    [point.x(), point.y(), point.z()]
}

impl WalkState<'_> {
    /// Keeps `tool` out of the body when `step` is the previewed draft, returning whether it did.
    pub(super) fn preview_adds(&mut self, step: Uuid, tool: &Shape) -> bool {
        if self.preview_step != Some(step) {
            return false;
        }
        self.preview.added.push(tool.clone());
        true
    }

    /// Records the material `tool` cuts out of the body when `step` is the previewed draft.
    pub(super) fn preview_cuts(&mut self, step: Uuid, tool: &Shape) {
        if self.preview_step != Some(step) {
            return;
        }
        if let Ok(cut) = self.body.intersect_op(tool).shape() {
            self.preview.removed.push(cut);
        }
    }

    /// Records where the previewed extrude's depth ends, for a profile at `origin`.
    pub(super) fn preview_depth(
        &mut self,
        step: Uuid,
        extent: &ExtrudeExtent,
        span: ExtentSpan,
        origin: &Point,
        normal: &Direction,
    ) {
        if self.preview_step != Some(step) || self.preview.extent.is_some() {
            return;
        }
        // A blind subtract may cut backward, so the reach can differ from the depth in sign.
        let per_depth = match (extent, span) {
            (ExtrudeExtent::Blind { depth }, ExtentSpan::OneSided(reach)) => reach / depth,
            (ExtrudeExtent::Symmetric { depth }, ExtentSpan::TwoSided { end, .. }) => end / depth,
            _ => return,
        };
        let (x, y, z) = normal.get_components();
        self.preview.extent = Some(ToolExtent::Depth {
            origin: coordinates(origin),
            direction: [x * per_depth, y * per_depth, z * per_depth],
        });
    }

    /// Records the axis the previewed revolve turns a profile at `from` about.
    pub(super) fn preview_angle(&mut self, step: Uuid, axis: &geom::Axis, from: &Point) {
        if self.preview_step != Some(step) {
            return;
        }
        self.preview.extent = Some(ToolExtent::Angle {
            origin: coordinates(&axis.location()),
            axis: axis.direction().get_components().into(),
            from: coordinates(from),
        });
    }
}

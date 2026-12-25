//! The drag handles of the open sketch pattern dialog: an arrow on each
//! spacing, a knob on the angle and a knob on each count.

use super::camera::Camera;
use super::manipulator::{ARROW_HEAD_PX, ARROW_PX};
use super::state::ModelingViewportState;
use super::value_handle::{HandleShape, HandleTarget, ValueHandle, KNOB_PX};
use glam::Vec3;
use modeling_module::operation::sketch::{Point2D, ResolvedFrame, Sketch};
use modeling_module::operation::sketch_pattern::{
    linear_instance, AngleSpread, PatternKind, PatternRow, PatternValue, SketchPattern,
};
use uuid::Uuid;

/// How far past the first copy a linear count knob sits at least: past the spacing arrow's head with a gap.
const COUNT_CLEAR_PX: f32 = ARROW_PX + ARROW_HEAD_PX + KNOB_PX + 6.0;

/// Where the handles of a pattern lie and how the view sees them.
struct Placing<'a> {
    pattern: &'a SketchPattern,
    sketch: &'a Sketch,
    frame: &'a ResolvedFrame,
    camera: &'a Camera,
    height: f32,
}

/// The handles of `pattern` in `sketch` on `frame`, seen by `camera` in a view `height` pixels tall, none while a reference has no position.
#[must_use]
pub fn pattern_handles(
    pattern: &SketchPattern,
    sketch: &Sketch,
    frame: &ResolvedFrame,
    camera: &Camera,
    height: f32,
) -> Vec<ValueHandle> {
    let placing = Placing {
        pattern,
        sketch,
        frame,
        camera,
        height,
    };
    let points: Vec<Point2D> = pattern
        .source_points(sketch)
        .into_iter()
        .filter_map(|id| sketch.point_position(id))
        .collect();
    let Some(anchor) = box_center(&points) else {
        return Vec::new();
    };
    match &pattern.kind {
        PatternKind::Linear { first, second } => [
            (Some(first), 1, PatternValue::Spacing, PatternValue::Count),
            (
                second.as_ref(),
                linear_instance(0, 1),
                PatternValue::SecondSpacing,
                PatternValue::SecondCount,
            ),
        ]
        .into_iter()
        .filter_map(|(row, index, spacing, count)| {
            placing.row_handles(row?, index, anchor, spacing, count)
        })
        .flatten()
        .collect(),
        PatternKind::Circular {
            center,
            count,
            angle,
            spread,
        } => placing
            .circular_handles(*center, *count, *angle, *spread, &points)
            .unwrap_or_default(),
        // An offset shows its own handle in the value handle slot.
        PatternKind::Mirror { .. } | PatternKind::Offset { .. } => Vec::new(),
    }
}

impl Placing<'_> {
    #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
    fn world(&self, p: Point2D) -> Vec3 {
        let w = self.frame.lift(p);
        Vec3::new(w.x() as f32, w.y() as f32, w.z() as f32)
    }

    fn handle(&self, value: PatternValue, shape: HandleShape) -> Option<ValueHandle> {
        Some(ValueHandle {
            target: HandleTarget::Pattern(value),
            number: value.number(),
            value: value.get(&self.pattern.kind)?,
            shape,
        })
    }

    /// The spacing arrow and the count knob of one direction of a linear pattern.
    fn row_handles(
        &self,
        row: &PatternRow,
        index: u32,
        anchor: Point2D,
        spacing: PatternValue,
        count: PatternValue,
    ) -> Option<[ValueHandle; 2]> {
        let copy = self
            .sketch
            .pattern_place(&self.pattern.kind, index, anchor)?;
        let zero = self.world(anchor);
        let per_count = self.world(copy) - zero;
        #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
        let per_mm = per_count / row.spacing as f32;
        // The knob sits half a spacing past the last copy, and on screen past the spacing arrow.
        let along = per_count.length();
        let clear =
            COUNT_CLEAR_PX.mul_add(self.camera.world_per_pixel_at(zero, self.height), along);
        #[allow(
            clippy::cast_precision_loss,
            reason = "counts stay far below f32 precision"
        )]
        let count_at = row.count as f32;
        let past = (along * (count_at - 0.5)).max(clear);
        Some([
            self.handle(
                spacing,
                HandleShape::Arrow {
                    zero,
                    direction: per_mm,
                },
            )?,
            self.handle(
                count,
                HandleShape::Knob {
                    zero: zero + per_count.normalize_or_zero() * along.mul_add(-count_at, past),
                    direction: per_count,
                },
            )?,
        ])
    }

    /// The angle knob and the count knob of a circular pattern about `center`.
    fn circular_handles(
        &self,
        center: Uuid,
        count: u32,
        angle: f64,
        spread: AngleSpread,
        points: &[Point2D],
    ) -> Option<Vec<ValueHandle>> {
        let c = self.sketch.point_position(center)?;
        let reach = |p: &Point2D| (p.x - c.x).hypot(p.y - c.y);
        // The farthest point turns visibly also for a source centered on the center.
        let anchor = *points.iter().max_by(|a, b| reach(a).total_cmp(&reach(b)))?;
        if reach(&anchor) < 1e-9 {
            return None;
        }
        let n = self.frame.normal;
        #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
        let axis = Vec3::new(n.x as f32, n.y as f32, n.z as f32);
        let (center, from) = (self.world(c), self.world(anchor));
        #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
        let step = PatternKind::circular_step(count, angle, spread).to_degrees() as f32;
        // Turned back half a step, so the count knob sits half a step past the last copy.
        let back = glam::Quat::from_axis_angle(axis.normalize(), (-step / 2.0).to_radians());
        Some(
            [
                self.handle(
                    PatternValue::Angle,
                    HandleShape::Arc {
                        center,
                        axis,
                        from,
                        both_ways: false,
                        range: [-360.0, 360.0],
                    },
                ),
                self.handle(
                    PatternValue::Count,
                    HandleShape::Steps {
                        center,
                        axis,
                        from: center + back * (from - center),
                        step,
                    },
                ),
            ]
            .into_iter()
            .flatten()
            .collect(),
        )
    }
}

/// The pattern handles at the dialog's values, a dragged one in the shape it was grabbed in so it follows the cursor.
#[must_use]
pub fn drawn(state: &ModelingViewportState) -> Vec<ValueHandle> {
    let grabbed = state.tools.value_drag.as_ref().map(|d| &d.handle);
    state
        .tools
        .pattern_handles
        .iter()
        .map(|handle| match grabbed {
            Some(grabbed) if grabbed.target == handle.target => ValueHandle {
                value: handle.value,
                ..grabbed.clone()
            },
            _ => handle.clone(),
        })
        .collect()
}

/// The center of the box around `points`.
fn box_center(points: &[Point2D]) -> Option<Point2D> {
    let (low, high) =
        points
            .iter()
            .skip(1)
            .fold((*points.first()?, *points.first()?), |(low, high), p| {
                (
                    Point2D::new(low.x.min(p.x), low.y.min(p.y)),
                    Point2D::new(high.x.max(p.x), high.y.max(p.y)),
                )
            });
    Some(Point2D::new(
        f64::midpoint(low.x, high.x),
        f64::midpoint(low.y, high.y),
    ))
}

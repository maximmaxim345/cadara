use iced::wgpu;

use crate::viewport::{
    camera::Camera,
    overlay_layer::strokes::{Segment, Stroke, StrokeBuffer},
    state::ModelingViewportState,
};

/// Length after which a trail's dash and dot repeat, in logical pixels.
const PERIOD_PX: f32 = 24.0;
/// How often they repeat at most along one trail, so a close look at a long one stays cheap.
const MOST_PERIODS: f32 = 400.0;

/// Chain lines from where the parts of an exploded view stand to where they show.
pub(super) fn trail_strokes(
    device: &wgpu::Device,
    state: &ModelingViewportState,
    camera: &Camera,
    bounds: iced::Rectangle,
) -> Option<StrokeBuffer> {
    let width = Stroke::Trail.width();
    let segments = state.inbox.trails.iter().flat_map(|trail| {
        let length: f32 = trail.windows(2).map(|p| p[0].distance(p[1])).sum();
        let ends = trail.first().zip(trail.last());
        let middle = ends.map_or(glam::Vec3::ZERO, |(from, to)| from.midpoint(*to));
        let pixel = camera.world_per_pixel_at(middle, bounds.height);
        let period = (PERIOD_PX * pixel).max(length / MOST_PERIODS);
        Segment::chained(trail, width, period)
    });
    StrokeBuffer::build(device, [(Stroke::Trail, segments.collect())])
}

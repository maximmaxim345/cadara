use iced::wgpu;

use crate::viewport::{
    camera::Camera,
    state::ModelingViewportState,
    strokes::{Segment, Stroke, StrokeBuffer},
};

/// Segments of a view-facing circle of `radius_px` around `at`.
fn screen_circle(
    camera: &Camera,
    bounds: iced::Rectangle,
    at: glam::Vec3,
    radius_px: f32,
    width: f32,
) -> impl Iterator<Item = Segment> {
    const SIDES: usize = 16;
    let radius = radius_px * camera.world_per_pixel_at(at, bounds.height);
    let (right, up) = (camera.right() * radius, camera.up() * radius);
    let corner = move |i: usize| {
        #[allow(clippy::cast_precision_loss, reason = "a handful of sides")]
        let (sin, cos) = (i as f32 * std::f32::consts::TAU / SIDES as f32).sin_cos();
        at + right * cos + up * sin
    };
    (0..SIDES).map(move |i| Segment {
        a: corner(i),
        b: corner(i + 1),
        width,
    })
}

/// Rings on a white halo for the picked snaps and the hovered one, filled once near.
pub(super) fn snap_markers(
    device: &wgpu::Device,
    state: &ModelingViewportState,
    camera: &Camera,
    bounds: iced::Rectangle,
) -> Option<StrokeBuffer> {
    if !matches!(
        state.pick_mode,
        crate::viewport::state::PickMode::Snaps | crate::viewport::state::PickMode::Measure
    ) {
        return None;
    }
    let markers: Vec<(glam::Vec3, bool)> = state
        .picked_snaps
        .iter()
        .map(|s| (s.point.at, true))
        .chain(state.hovered_snap.map(|(point, near)| (point.at, near)))
        .chain(
            state
                .snap_candidates
                .iter()
                .filter(|at| state.hovered_snap.is_none_or(|(p, _)| p.at != **at))
                .map(|at| (*at, false)),
        )
        .collect();
    let halos = markers
        .iter()
        .flat_map(|(at, _)| screen_circle(camera, bounds, *at, 6.0, Stroke::Halo.width()))
        .collect();
    let dots = markers
        .iter()
        .flat_map(|(at, filled)| {
            // A ring as wide as its radius covers its center.
            let (radius, width) = if *filled { (2.5, 5.0) } else { (5.0, 2.0) };
            screen_circle(camera, bounds, *at, radius, width)
        })
        .collect();
    StrokeBuffer::build(device, [(Stroke::Halo, halos), (Stroke::Snap, dots)])
}

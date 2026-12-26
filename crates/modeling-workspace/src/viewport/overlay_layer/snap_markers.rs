use iced::wgpu;

use crate::viewport::{
    camera::Camera,
    overlay_layer::strokes::{Segment, Stroke, StrokeBuffer},
    state::ModelingViewportState,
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

/// The calibration points of a reference image on a white halo, with the line between them.
pub(super) fn calibration_marks(
    device: &wgpu::Device,
    state: &ModelingViewportState,
    camera: &Camera,
    bounds: iced::Rectangle,
) -> Option<StrokeBuffer> {
    let calibration = state
        .tools
        .calibration
        .as_ref()
        .filter(|_| state.inbox.pick_mode == crate::viewport::state::PickMode::Calibrate)?;
    #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
    let world = |p| {
        let p = calibration.frame.lift(p);
        glam::Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32)
    };
    let points: Vec<glam::Vec3> = calibration.points.iter().map(|p| world(*p)).collect();
    let end = points
        .get(1)
        .copied()
        .or_else(|| calibration.cursor.map(world));
    let line = points
        .first()
        .zip(end)
        .map(|(a, b)| Segment {
            a: *a,
            b,
            width: Stroke::Selected.width(),
        })
        .into_iter()
        .collect();
    let halos = points
        .iter()
        .flat_map(|at| screen_circle(camera, bounds, *at, 6.0, Stroke::Halo.width()))
        .collect();
    let dots = points
        .iter()
        .flat_map(|at| screen_circle(camera, bounds, *at, 2.5, 5.0))
        .collect();
    StrokeBuffer::build(
        device,
        [
            (Stroke::Selected, line),
            (Stroke::Halo, halos),
            (Stroke::Snap, dots),
        ],
    )
}

/// Rings around the loose ends of the outline the application marks, none while a drag moves it.
pub(super) fn loose_end_rings(
    device: &wgpu::Device,
    state: &ModelingViewportState,
    camera: &Camera,
    bounds: iced::Rectangle,
) -> Option<StrokeBuffer> {
    if state.tools.point_drag.is_some() || state.tools.curve_drag.is_some() {
        return None;
    }
    let ringed = state.inbox.ringed_outline?;
    let outline = (state.outbox.outlines.open.iter()).find(|outline| outline.sketch == ringed)?;
    let rings = |width: f32| {
        (outline.ends.iter())
            .flat_map(|at| screen_circle(camera, bounds, *at, LOOSE_END_PX, width))
            .collect()
    };
    StrokeBuffer::build(
        device,
        [(Stroke::Halo, rings(5.0)), (Stroke::Selected, rings(2.0))],
    )
}

/// Radius of the ring around a loose end, clear of the point's own dot.
const LOOSE_END_PX: f32 = 9.0;

/// Rings on a white halo for the picked snaps and the hovered one, filled once near, and filled
/// dots for a hovered exact point, the held points and a grabbed orbit pivot.
pub(super) fn snap_markers(
    device: &wgpu::Device,
    state: &ModelingViewportState,
    camera: &Camera,
    bounds: iced::Rectangle,
) -> Option<StrokeBuffer> {
    use crate::viewport::state::PickMode;
    let snaps = matches!(
        state.inbox.pick_mode,
        PickMode::Snaps
            | PickMode::PartSnaps { .. }
            | PickMode::Measure
            | PickMode::ExactPoints
            | PickMode::Corners
    );
    let hovered_point = state.view.point_hover.as_ref().map(|point| point.at);
    let markers: Vec<(glam::Vec3, bool)> = state
        .view
        .picked_snaps
        .iter()
        .map(|s| (s.point.at, true))
        .chain(
            state
                .view
                .hovered_snap
                .map(|(point, near)| (point.at, near)),
        )
        .chain(hovered_point.map(|at| (at, true)))
        .chain(
            state
                .view
                .snap_candidates
                .iter()
                .filter(|at| state.view.hovered_snap.is_none_or(|(p, _)| p.at != **at))
                .filter(|at| hovered_point != Some(**at) && !state.inbox.held_points.contains(at))
                .map(|at| (*at, false)),
        )
        .filter(|_| snaps)
        .chain(state.inbox.held_points.iter().map(|at| (*at, true)))
        .chain(state.view.pivot_dot.map(|at| (at, true)))
        .collect();
    if markers.is_empty() {
        return None;
    }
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

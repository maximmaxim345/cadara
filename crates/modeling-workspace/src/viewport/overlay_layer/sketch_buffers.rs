use iced::wgpu;

use super::{
    idle_sketches::{
        idle_pick_strokes, idle_region_fills, idle_strokes, idle_through_strokes, RegionFills,
    },
    planes::datum_buffers,
    sketch_overlay::{build_overlay_buffers, OverlayBuffers},
    strokes::StrokeBuffer,
};
use crate::viewport::{sketch_overlay::SketchDrawData, state::ModelingViewportState};

/// The buffers of the sketch being edited, of the idle sketches and of the datum planes.
#[derive(Debug, Default)]
pub(super) struct SketchBuffers {
    pub(super) overlay: Option<OverlayBuffers>,
    pub(super) idle_lines: Option<StrokeBuffer>,
    /// Curves of idle sketches drawn through the model.
    pub(super) idle_through: Option<StrokeBuffer>,
    /// Hovered and picked regions of idle sketches, and those of the selected sketch.
    pub(super) idle_region_fills: Option<RegionFills>,
    /// Hovered and picked curves and points of idle sketches.
    pub(super) idle_picks: Option<StrokeBuffer>,
    /// Datum quads: triangle-list fill and line-list outline buffers.
    pub(super) datum_fill: Option<(wgpu::Buffer, u32)>,
    pub(super) datum_outline: Option<(wgpu::Buffer, u32)>,
}

pub(super) fn sketch_buffers(
    device: &wgpu::Device,
    sketch: &SketchDrawData,
    state: &ModelingViewportState,
    bounds: iced::Rectangle,
) -> SketchBuffers {
    let mut camera = state.view.camera.clone();
    camera.set_aspect(bounds.width, bounds.height);
    let overlay = sketch.sketch.as_ref().map(|active| {
        let active = active.with_model(&state.model_refs());
        let pulled = state
            .tools
            .point_drag
            .as_ref()
            .filter(|d| d.arm().is_some());
        let active = pulled.map_or_else(
            || active.clone(),
            |drag| std::borrow::Cow::Owned(active.with_arm(drag)),
        );
        build_overlay_buffers(device, &active, state, &camera, bounds)
    });
    let world_per_px = camera.world_per_pixel(bounds.height.max(1.0));
    let (datum_fill, datum_outline) = datum_buffers(device, &sketch.datum_planes);
    SketchBuffers {
        overlay,
        idle_lines: idle_strokes(device, sketch, world_per_px),
        idle_through: idle_through_strokes(device, sketch, state, world_per_px),
        idle_region_fills: idle_region_fills(device, sketch, state),
        idle_picks: idle_pick_strokes(device, sketch, state, world_per_px),
        datum_fill,
        datum_outline,
    }
}

use iced::wgpu::{self, util::DeviceExt};

use crate::viewport::overlay_layer::strokes::Stroke;
use crate::viewport::overlays::{BodyWash, HOVER_TINT, SELECTED_TINT};

const fn opaque([r, g, b]: [f32; 3]) -> [f32; 4] {
    [r, g, b, 1.0]
}

/// Highlight and edge colors.
const HOVER_COLOR: [f32; 4] = opaque(HOVER_TINT);
const SELECTED_COLOR: [f32; 4] = opaque(SELECTED_TINT);
/// The tints of faces nearly the color above, lighter than such a face is ever lit.
const PALE_HOVER_COLOR: [f32; 4] = [0.72, 0.85, 1.0, 1.0];
const PALE_SELECTED_COLOR: [f32; 4] = [1.0, 0.86, 0.62, 1.0];
/// The [`BodyWash`]es over whole bodies and kept faces in their order, lighter than the tints and thin enough
/// that the shading below still shows the shape.
const WASH_COLORS: [[f32; 4]; 5] = [
    [1.0, 0.70, 0.32, 0.50],
    [1.0, 0.92, 0.76, 0.60],
    [0.45, 0.68, 1.0, 0.35],
    [0.80, 0.90, 1.0, 0.50],
    [0.38, 0.62, 1.0, 0.65],
];
const EDGE_COLOR: [f32; 4] = [0.15, 0.15, 0.15, 1.0];
/// Ink around the hatched caps of a section.
const CUT_COLOR: [f32; 4] = [0.04, 0.04, 0.05, 1.0];
/// Around the slab a sketch plane slices, softer than model edges.
const SLICE_COLOR: [f32; 4] = [0.36, 0.37, 0.42, 1.0];
const SNAP_COLOR: [f32; 4] = [0.08, 0.08, 0.1, 1.0];
pub(super) const HALO_COLOR: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// Sketch overlay colors.
const REGION_FILL_COLOR: [f32; 4] = [0.4, 0.6, 0.9, 0.25];
/// Regions of the selected sketch that are neither hovered nor picked.
const SHOWN_REGION_COLOR: [f32; 4] = [0.4, 0.6, 0.9, 0.2];
/// The hovered region of the selected sketch, `ACCENT`.
const HOVERED_SHOWN_REGION_COLOR: [f32; 4] = [0.30, 0.55, 0.90, 0.6];
const SKETCH_LINE_COLOR: [f32; 4] = [0.10, 0.10, 0.12, 1.0];
/// Sketch curves that can still move, `ACCENT`.
const FREE_LINE_COLOR: [f32; 4] = [0.30, 0.55, 0.90, 1.0];
/// Projected model geometry, magenta as in Fusion 360.
const PROJECTED_LINE_COLOR: [f32; 4] = [0.66, 0.22, 0.72, 1.0];
/// Measurements not yet made dimensions, `DISABLED_INK`.
const RULER_LINE_COLOR: [f32; 4] = [0.58, 0.58, 0.56, 1.0];
/// Sketch curves of contradicting constraints, `DANGER`.
const CONFLICT_LINE_COLOR: [f32; 4] = [0.80, 0.20, 0.20, 1.0];
const DIM_COLOR: [f32; 4] = [0.08, 0.08, 0.1, 0.35];
const PICKED_REGION_COLOR: [f32; 4] = [0.95, 0.60, 0.15, 0.45];
/// Pending-step preview tints (mockups: green adds, red subtracts).
const PREVIEW_ADD_COLOR: [f32; 4] = [0.30, 0.70, 0.35, 0.55];
const PREVIEW_SUB_COLOR: [f32; 4] = [0.85, 0.30, 0.25, 0.55];
/// Material a previewed draft adds or removes, and its edges.
const GHOST_ADD_COLOR: [f32; 4] = [0.30, 0.70, 0.35, 0.30];
const GHOST_SUB_COLOR: [f32; 4] = [0.85, 0.30, 0.25, 0.30];
const GHOST_ADD_EDGE_COLOR: [f32; 4] = [0.162, 0.432, 0.198, 1.0];
const GHOST_SUB_EDGE_COLOR: [f32; 4] = [0.585, 0.162, 0.126, 1.0];
/// What overlapping parts share, stronger than removed material since parts always hide it.
const INTERFERENCE_COLOR: [f32; 4] = [0.85, 0.20, 0.15, 0.85];
const INTERFERENCE_EDGE_COLOR: [f32; 4] = [0.65, 0.10, 0.08, 1.0];
/// The drafts other people have open, violet since no tool of one's own is.
const OTHERS_COLOR: [f32; 4] = [0.49, 0.30, 0.80, 0.28];
pub const OTHERS_EDGE_COLOR: [f32; 4] = [0.36, 0.18, 0.66, 1.0];
/// Curves of sketches that are not being edited.
const IDLE_SKETCH_COLOR: [f32; 4] = [0.20, 0.28, 0.45, 1.0];
/// Datum plane fill, and its outline with the datum axes and points.
const DATUM_FILL_COLOR: [f32; 4] = [0.45, 0.55, 0.70, 0.12];
const DATUM_EDGE_COLOR: [f32; 4] = [0.315, 0.405, 0.54, 1.0];
/// Origin planes offered while choosing a sketch plane, `ACCENT` tints.
const PLANE_FILL_COLOR: [f32; 4] = [0.30, 0.55, 0.90, 0.15];
const PLANE_HOVER_COLOR: [f32; 4] = [0.30, 0.55, 0.90, 0.30];
const PLANE_EDGE_COLOR: [f32; 4] = [0.27, 0.495, 0.81, 1.0];
/// The plane a plane field holds, `SELECTED_COLOR` tint.
const PLANE_PICKED_COLOR: [f32; 4] = [0.95, 0.60, 0.15, 0.30];
/// The plane the open step keeps, `ACCENT` too, over an outline that sets it off from the offered ones.
const PLANE_KEPT_COLOR: [f32; 4] = [0.30, 0.55, 0.90, 0.35];
/// Ground grid lines and the colored world axes on it.
pub(super) const GRID_MINOR_COLOR: [f32; 4] = [0.30, 0.30, 0.33, 0.10];
pub(super) const GRID_MAJOR_COLOR: [f32; 4] = [0.25, 0.25, 0.28, 0.25];
pub(super) const X_AXIS_COLOR: [f32; 4] = [0.85, 0.25, 0.20, 0.9];
pub(super) const Y_AXIS_COLOR: [f32; 4] = [0.25, 0.62, 0.28, 0.9];
pub(super) const Z_AXIS_COLOR: [f32; 4] = [0.22, 0.42, 0.85, 0.9];
/// The X, Y and Z axis colors, as triads and axis labels show them.
pub const AXIS_COLORS: [[f32; 4]; 3] = [X_AXIS_COLOR, Y_AXIS_COLOR, Z_AXIS_COLOR];
pub(super) const MANIPULATOR_ACTIVE_COLOR: [f32; 4] = [0.98, 0.78, 0.15, 1.0];
/// Drag handles on a draft's numbers, `ACCENT`.
pub(super) const VALUE_HANDLE_COLOR: [f32; 4] = [0.30, 0.55, 0.90, 1.0];
pub(super) const MANIPULATOR_CENTER_COLOR: [f32; 4] = [0.30, 0.30, 0.33, 1.0];
/// View cube faces in the panel paper, the hovered region tinted with `ACCENT`.
pub(super) const VIEW_CUBE_FACE_COLOR: [f32; 4] = [0.937, 0.933, 0.922, 1.0];
pub(super) const VIEW_CUBE_HOVER_COLOR: [f32; 4] = [0.62, 0.74, 0.91, 1.0];
pub(super) const VIEW_CUBE_EDGE_COLOR: [f32; 4] = [0.35, 0.35, 0.36, 1.0];
pub(super) const VIEW_CUBE_LABEL_COLOR: [f32; 4] = [0.08, 0.08, 0.08, 1.0];

/// Every flat color the overlay pipelines draw with.
#[derive(Debug)]
pub(super) struct Colors {
    pub(super) hover: ColorBinding,
    pub(super) selected: ColorBinding,
    pub(super) pale_hover: ColorBinding,
    pub(super) pale_selected: ColorBinding,
    washes: [ColorBinding; 5],
    pub(super) edge: ColorBinding,
    cut: ColorBinding,
    slice: ColorBinding,
    pub(super) region: ColorBinding,
    pub(super) shown_region: ColorBinding,
    pub(super) hovered_shown_region: ColorBinding,
    pub(super) picked_region: ColorBinding,
    pub(super) sketch_line: ColorBinding,
    free_line: ColorBinding,
    projected_line: ColorBinding,
    conflict_line: ColorBinding,
    ruler_line: ColorBinding,
    pub(super) dim: ColorBinding,
    pub(super) preview_add: ColorBinding,
    pub(super) preview_sub: ColorBinding,
    pub(super) ghost_add: ColorBinding,
    pub(super) ghost_sub: ColorBinding,
    pub(super) ghost_add_edge: ColorBinding,
    pub(super) ghost_sub_edge: ColorBinding,
    pub(super) interference: ColorBinding,
    pub(super) interference_edge: ColorBinding,
    pub(super) others: ColorBinding,
    pub(super) others_edge: ColorBinding,
    idle_sketch: ColorBinding,
    pub(super) datum_fill: ColorBinding,
    pub(super) datum_edge: ColorBinding,
    pub(super) plane_fill: ColorBinding,
    pub(super) plane_hover: ColorBinding,
    pub(super) plane_edge: ColorBinding,
    pub(super) plane_picked: ColorBinding,
    pub(super) plane_kept: ColorBinding,
    snap: ColorBinding,
    halo: ColorBinding,
    x_axis: ColorBinding,
    y_axis: ColorBinding,
    z_axis: ColorBinding,
}

impl Colors {
    pub(super) const fn stroke(&self, stroke: Stroke) -> &wgpu::BindGroup {
        match stroke {
            Stroke::Sketch | Stroke::Dimension => &self.sketch_line.bind_group,
            Stroke::Free | Stroke::Outline => &self.free_line.bind_group,
            Stroke::Projected => &self.projected_line.bind_group,
            Stroke::Ruler | Stroke::Faded => &self.ruler_line.bind_group,
            Stroke::Conflict => &self.conflict_line.bind_group,
            Stroke::Idle => &self.idle_sketch.bind_group,
            Stroke::Datum => &self.datum_edge.bind_group,
            Stroke::Hovered => &self.hover.bind_group,
            Stroke::Edge => &self.edge.bind_group,
            Stroke::Cut => &self.cut.bind_group,
            Stroke::Slice | Stroke::Trail => &self.slice.bind_group,
            Stroke::Selected => &self.selected.bind_group,
            Stroke::Snap => &self.snap.bind_group,
            Stroke::Halo => &self.halo.bind_group,
            Stroke::AxisX => &self.x_axis.bind_group,
            Stroke::AxisY => &self.y_axis.bind_group,
            Stroke::AxisZ => &self.z_axis.bind_group,
        }
    }

    pub(super) const fn wash(&self, wash: BodyWash) -> &wgpu::BindGroup {
        &self.washes[wash as usize].bind_group
    }

    pub(super) fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let color = |c| ColorBinding::new(device, layout, c);
        Self {
            hover: color(HOVER_COLOR),
            selected: color(SELECTED_COLOR),
            pale_hover: color(PALE_HOVER_COLOR),
            pale_selected: color(PALE_SELECTED_COLOR),
            washes: WASH_COLORS.map(color),
            edge: color(EDGE_COLOR),
            cut: color(CUT_COLOR),
            slice: color(SLICE_COLOR),
            region: color(REGION_FILL_COLOR),
            shown_region: color(SHOWN_REGION_COLOR),
            hovered_shown_region: color(HOVERED_SHOWN_REGION_COLOR),
            picked_region: color(PICKED_REGION_COLOR),
            sketch_line: color(SKETCH_LINE_COLOR),
            free_line: color(FREE_LINE_COLOR),
            projected_line: color(PROJECTED_LINE_COLOR),
            ruler_line: color(RULER_LINE_COLOR),
            conflict_line: color(CONFLICT_LINE_COLOR),
            dim: color(DIM_COLOR),
            preview_add: color(PREVIEW_ADD_COLOR),
            preview_sub: color(PREVIEW_SUB_COLOR),
            ghost_add: color(GHOST_ADD_COLOR),
            ghost_sub: color(GHOST_SUB_COLOR),
            ghost_add_edge: color(GHOST_ADD_EDGE_COLOR),
            ghost_sub_edge: color(GHOST_SUB_EDGE_COLOR),
            interference: color(INTERFERENCE_COLOR),
            interference_edge: color(INTERFERENCE_EDGE_COLOR),
            others: color(OTHERS_COLOR),
            others_edge: color(OTHERS_EDGE_COLOR),
            idle_sketch: color(IDLE_SKETCH_COLOR),
            datum_fill: color(DATUM_FILL_COLOR),
            datum_edge: color(DATUM_EDGE_COLOR),
            plane_fill: color(PLANE_FILL_COLOR),
            plane_hover: color(PLANE_HOVER_COLOR),
            plane_edge: color(PLANE_EDGE_COLOR),
            plane_picked: color(PLANE_PICKED_COLOR),
            plane_kept: color(PLANE_KEPT_COLOR),
            snap: color(SNAP_COLOR),
            halo: color(HALO_COLOR),
            x_axis: color(X_AXIS_COLOR),
            y_axis: color(Y_AXIS_COLOR),
            z_axis: color(Z_AXIS_COLOR),
        }
    }
}

/// One flat-color uniform + bind group for the highlight/edge pipelines.
#[derive(Debug)]
pub(super) struct ColorBinding {
    pub(super) bind_group: wgpu::BindGroup,
}

impl ColorBinding {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, color: [f32; 4]) -> Self {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("flat color"),
            contents: bytemuck::cast_slice(&color),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        Self { bind_group }
    }
}

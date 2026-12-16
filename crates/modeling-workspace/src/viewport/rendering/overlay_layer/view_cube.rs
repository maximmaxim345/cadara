use glam::Vec3;
use iced::wgpu;

use super::colors::{
    VIEW_CUBE_EDGE_COLOR, VIEW_CUBE_FACE_COLOR, VIEW_CUBE_HOVER_COLOR, VIEW_CUBE_LABEL_COLOR,
    X_AXIS_COLOR, Y_AXIS_COLOR, Z_AXIS_COLOR,
};
use super::stroke_font::text_segments;
use super::{ColorVertex, OverlayLayer};
use crate::viewport::navigation::view_cube::{CubeRegion, EDGE_BAND};

/// Outward normal, label, and the up direction its label reads along.
const FACES: [(Vec3, &str, Vec3); 6] = [
    (Vec3::NEG_Y, "FRONT", Vec3::Z),
    (Vec3::Y, "BACK", Vec3::Z),
    (Vec3::X, "RIGHT", Vec3::Z),
    (Vec3::NEG_X, "LEFT", Vec3::Z),
    (Vec3::Z, "TOP", Vec3::Y),
    (Vec3::NEG_Z, "BOTTOM", Vec3::NEG_Y),
];
/// World-fixed light, so each face keeps its shade while the cube turns.
const LIGHT: Vec3 = Vec3::new(0.36, -0.58, 0.73);
const LABEL_HEIGHT: f32 = 0.3;
const OUTLINE_WIDTH: f32 = 0.04;
/// Where the axis stubs end, along each axis from the corner at the origin side.
const AXIS_END: f32 = 1.4;

/// Triangle list of the view cube in cube space: shaded faces split into
/// face, edge and corner cells with `hovered` tinted, face labels, outline,
/// and X/Y/Z stubs along the edges from the left front bottom corner.
pub(super) fn view_cube_triangles(
    front: Vec3,
    right: Vec3,
    up: Vec3,
    hovered: Option<CubeRegion>,
) -> Vec<ColorVertex> {
    let mut triangles = Vec::new();
    let inner = 1.0 - EDGE_BAND;
    let cuts = [-1.0, -inner, inner, 1.0];
    for (normal, label, label_up) in FACES {
        let label_right = label_up.cross(normal);
        let shade = 0.1f32.mul_add(normal.dot(LIGHT.normalize()), 0.9);
        for (i, j) in (0..3).flat_map(|i| (0..3).map(move |j| (i, j))) {
            let region = CubeRegion::at(
                normal
                    + label_right * (cuts[i] + cuts[i + 1]) / 2.0
                    + label_up * (cuts[j] + cuts[j + 1]) / 2.0,
            );
            let base = if hovered == Some(region) {
                VIEW_CUBE_HOVER_COLOR
            } else {
                VIEW_CUBE_FACE_COLOR
            };
            let color = [base[0] * shade, base[1] * shade, base[2] * shade, 1.0];
            let at = |u: f32, v: f32| normal + label_right * u + label_up * v;
            quad(
                &mut triangles,
                [
                    at(cuts[i], cuts[j]),
                    at(cuts[i + 1], cuts[j]),
                    at(cuts[i + 1], cuts[j + 1]),
                    at(cuts[i], cuts[j + 1]),
                ],
                color,
            );
        }
        let lift = normal * 1.004;
        for ((x0, y0), (x1, y1)) in text_segments(label, LABEL_HEIGHT) {
            bar(
                &mut triangles,
                lift + label_right * x0 + label_up * y0,
                lift + label_right * x1 + label_up * y1,
                0.045,
                normal,
                VIEW_CUBE_LABEL_COLOR,
            );
        }
        let edge = 1.0 - OUTLINE_WIDTH / 2.0;
        let corner = |u: f32, v: f32| lift + (label_right * u + label_up * v) * edge;
        for (a, b) in [
            ((-1.0, -1.0), (1.0, -1.0)),
            ((1.0, -1.0), (1.0, 1.0)),
            ((1.0, 1.0), (-1.0, 1.0)),
            ((-1.0, 1.0), (-1.0, -1.0)),
        ] {
            bar(
                &mut triangles,
                corner(a.0, a.1),
                corner(b.0, b.1),
                OUTLINE_WIDTH,
                normal,
                VIEW_CUBE_EDGE_COLOR,
            );
        }
    }
    let origin = Vec3::splat(-1.03);
    for (axis, color, letter) in [
        (Vec3::X, X_AXIS_COLOR, "X"),
        (Vec3::Y, Y_AXIS_COLOR, "Y"),
        (Vec3::Z, Z_AXIS_COLOR, "Z"),
    ] {
        let color = [color[0], color[1], color[2], 1.0];
        let tip = origin + axis * (AXIS_END + 1.03);
        bar(&mut triangles, origin, tip, 0.07, front, color);
        // The letter of an axis pointing away or along the view would sit on another axis.
        if axis.dot(front) > 0.3 || axis.cross(front).length() < 0.4 {
            continue;
        }
        let center = tip + axis * 0.22;
        for ((x0, y0), (x1, y1)) in text_segments(letter, 0.26) {
            bar(
                &mut triangles,
                center + right * x0 + up * y0,
                center + right * x1 + up * y1,
                0.05,
                front,
                color,
            );
        }
    }
    triangles
}

fn quad(triangles: &mut Vec<ColorVertex>, corners: [Vec3; 4], color: [f32; 4]) {
    for i in [0, 1, 2, 0, 2, 3] {
        triangles.push(ColorVertex {
            pos: corners[i],
            color,
            fade: [0.0; 3],
        });
    }
}

/// A stroke from `from` to `to` lying in the plane facing `normal`, with
/// square caps that close the joints of polylines.
fn bar(
    triangles: &mut Vec<ColorVertex>,
    from: Vec3,
    to: Vec3,
    width: f32,
    normal: Vec3,
    color: [f32; 4],
) {
    let Some(along) = (to - from).try_normalize() else {
        return;
    };
    let (from, to) = (from - along * width / 2.0, to + along * width / 2.0);
    let side = along.cross(normal).normalize() * width / 2.0;
    quad(
        triangles,
        [from - side, to - side, to + side, from + side],
        color,
    );
}

impl OverlayLayer {
    /// Draws the view cube into its square, in a pass of its own so the
    /// cleared depth sorts the cube against itself only.
    pub(in crate::viewport::rendering) fn draw_view_cube(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        viewport: iced::Rectangle<u32>,
    ) {
        let Some((buffer, count)) = &self.view_cube else {
            return;
        };
        #[allow(clippy::cast_precision_loss)]
        let (x, y) = (
            viewport.x as f32 + self.view_cube_rect.x,
            viewport.y as f32 + self.view_cube_rect.y,
        );
        #[allow(clippy::cast_precision_loss)]
        let fits = x >= viewport.x as f32
            && y >= viewport.y as f32
            && x + self.view_cube_rect.width <= (viewport.x + viewport.width) as f32
            && y + self.view_cube_rect.height <= (viewport.y + viewport.height) as f32;
        if !fits {
            return;
        }
        let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("view cube"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        render_pass.set_viewport(
            x,
            y,
            self.view_cube_rect.width,
            self.view_cube_rect.height,
            0.0,
            1.0,
        );
        render_pass.set_pipeline(&self.view_cube_pipeline);
        render_pass.set_bind_group(0, &self.view_cube_camera_bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..*count, 0..1);
    }
}

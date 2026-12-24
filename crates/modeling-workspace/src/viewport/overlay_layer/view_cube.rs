use glam::Vec3;
use iced::wgpu;

use super::colors::{
    VIEW_CUBE_EDGE_COLOR, VIEW_CUBE_FACE_COLOR, VIEW_CUBE_HOVER_COLOR, VIEW_CUBE_LABEL_COLOR,
    X_AXIS_COLOR, Y_AXIS_COLOR, Z_AXIS_COLOR,
};
use super::soft_shapes::SoftShapes;
use super::stroke_font::text_segments;
use super::{ColorVertex, OverlayLayer};
use crate::viewport::camera::{Camera, Projection};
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

/// Widths of the strokes of labels, axis stubs and their letters.
const LABEL_WIDTH: f32 = 0.045;
const AXIS_WIDTH: f32 = 0.07;
const LETTER_WIDTH: f32 = 0.05;

/// Triangle list of the view cube in cube space as `camera` sees it, `pixel` the size of a
/// logical pixel there: shaded faces with the `hovered` cells tinted, face labels, outline, and
/// X/Y/Z stubs along the edges from the left front bottom corner. It is sorted from back to
/// front, so it needs no depth.
pub(super) fn view_cube_triangles(
    camera: &Camera,
    pixel: f32,
    hovered: Option<CubeRegion>,
) -> Vec<ColorVertex> {
    let faces_camera = |normal: Vec3| {
        let view = match camera.projection {
            Projection::Perspective { .. } => normal - camera.pos,
            Projection::Orthographic { .. } => camera.front(),
        };
        // Faces seen edge-on, as in the straight views, do not count.
        normal.dot(view) < -1e-4
    };
    let mut shapes = SoftShapes::new(camera.front(), pixel);
    let mut axes = [
        (Vec3::X, X_AXIS_COLOR, "X"),
        (Vec3::Y, Y_AXIS_COLOR, "Y"),
        (Vec3::Z, Z_AXIS_COLOR, "Z"),
    ];
    axes.sort_by(|(a, ..), (b, ..)| b.dot(camera.front()).total_cmp(&a.dot(camera.front())));
    // A stub lies outside the two faces it runs along, so it covers the cube when one of them
    // shows and the cube covers it when none does.
    let (over, under): (Vec<_>, Vec<_>) = axes.into_iter().partition(|(axis, ..)| {
        [Vec3::NEG_X, Vec3::NEG_Y, Vec3::NEG_Z]
            .into_iter()
            .any(|face| face.dot(*axis) == 0.0 && faces_camera(face))
    });
    for (axis, color, letter) in under {
        axis_stub(&mut shapes, camera, axis, color, letter);
    }
    for (normal, label, label_up) in FACES {
        if faces_camera(normal) {
            face(&mut shapes, normal, label, label_up, hovered);
        }
    }
    for (axis, color, letter) in over {
        axis_stub(&mut shapes, camera, axis, color, letter);
    }
    shapes.triangles
}

/// The face toward `normal` with its label and outline.
fn face(
    shapes: &mut SoftShapes,
    normal: Vec3,
    label: &str,
    label_up: Vec3,
    hovered: Option<CubeRegion>,
) {
    let label_right = label_up.cross(normal);
    let shade = 0.1f32.mul_add(normal.dot(LIGHT.normalize()), 0.9);
    let shaded = |color: [f32; 4]| [color[0] * shade, color[1] * shade, color[2] * shade, 1.0];
    let at = |u: f32, v: f32| normal + label_right * u + label_up * v;
    // The outline fades over the edges of the face.
    shapes.rectangle(
        normal,
        label_right,
        label_up,
        [false; 2],
        shaded(VIEW_CUBE_FACE_COLOR),
    );
    let inner = 1.0 - EDGE_BAND;
    let cells = [
        (-1.0 + EDGE_BAND / 2.0, EDGE_BAND / 2.0),
        (0.0, inner),
        (1.0 - EDGE_BAND / 2.0, EDGE_BAND / 2.0),
    ];
    for ((u, half_u), (v, half_v)) in cells.into_iter().flat_map(|u| cells.map(|v| (u, v))) {
        if hovered == Some(CubeRegion::at(at(u, v))) {
            shapes.rectangle(
                at(u, v),
                label_right * half_u,
                label_up * half_v,
                [true; 2],
                shaded(VIEW_CUBE_HOVER_COLOR),
            );
        }
    }
    let mut stroke = |from: (f32, f32), to: (f32, f32), width: f32, color: [f32; 4]| {
        let [from, to] = [from, to].map(|(u, v)| at(u, v));
        bar(shapes, from, to, width, normal, color);
    };
    for (from, to) in text_segments(label, LABEL_HEIGHT) {
        stroke(from, to, LABEL_WIDTH, VIEW_CUBE_LABEL_COLOR);
    }
    let edge = 1.0 - OUTLINE_WIDTH / 2.0;
    let corners = [(-edge, -edge), (edge, -edge), (edge, edge), (-edge, edge)];
    for i in 0..4 {
        stroke(
            corners[i],
            corners[(i + 1) % 4],
            OUTLINE_WIDTH,
            VIEW_CUBE_EDGE_COLOR,
        );
    }
}

/// The stub along `axis` with its `letter` past the end.
fn axis_stub(shapes: &mut SoftShapes, camera: &Camera, axis: Vec3, color: [f32; 4], letter: &str) {
    let front = camera.front();
    let color = [color[0], color[1], color[2], 1.0];
    let origin = Vec3::splat(-1.03);
    let tip = origin + axis * (AXIS_END + 1.03);
    bar(shapes, origin, tip, AXIS_WIDTH, front, color);
    // The letter of an axis pointing away or along the view would sit on another axis.
    if axis.dot(front) > 0.3 || axis.cross(front).length() < 0.4 {
        return;
    }
    let center = tip + axis * 0.22;
    let at = |(u, v): (f32, f32)| center + camera.right() * u + camera.up() * v;
    for (from, to) in text_segments(letter, 0.26) {
        bar(shapes, at(from), at(to), LETTER_WIDTH, front, color);
    }
}

/// A stroke from `from` to `to` lying in the plane facing `normal`, with
/// square caps that close the joints of polylines.
fn bar(shapes: &mut SoftShapes, from: Vec3, to: Vec3, width: f32, normal: Vec3, color: [f32; 4]) {
    let Some(along) = (to - from).try_normalize() else {
        return;
    };
    let half = width / 2.0;
    shapes.rectangle(
        from.midpoint(to),
        along * from.distance(to).mul_add(0.5, half),
        along.cross(normal).normalize() * half,
        [true; 2],
        color,
    );
}

impl OverlayLayer {
    /// Draws the view cube into its square of the view, which `viewport` holds in physical
    /// pixels of the target. It leaves the viewport of the pass at that square.
    pub(in crate::viewport) fn draw_view_cube(
        &self,
        render_pass: &mut wgpu::RenderPass<'_>,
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
        render_pass.set_viewport(
            x,
            y,
            self.view_cube_rect.width,
            self.view_cube_rect.height,
            0.0,
            1.0,
        );
        render_pass.set_pipeline(&self.on_top_pipeline);
        render_pass.set_bind_group(0, &self.view_cube_camera_bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..*count, 0..1);
    }
}

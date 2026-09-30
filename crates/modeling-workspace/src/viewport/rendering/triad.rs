use iced::wgpu;

use super::colors::{X_AXIS_COLOR, Y_AXIS_COLOR, Z_AXIS_COLOR};
use super::{ColorVertex, RenderPipeline};
use crate::viewport::camera::Camera;

/// Side length and corner margin of the axis triad, in logical pixels.
pub(super) const TRIAD_SIZE: f32 = 84.0;
const TRIAD_MARGIN: f32 = 12.0;

/// Start and end of a letter stroke in a unit box around the letter center.
type LetterStroke = ((f32, f32), (f32, f32));

/// Triangle list of the axis triad: one flat bar per world axis plus its
/// letter at the tip, drawn in the view plane so they keep their width
/// while orbiting, pointing the way the world axes appear where it sits.
pub(super) fn triad_triangles(
    camera: &Camera,
    bounds: iced::Rectangle,
    left: f32,
) -> Vec<ColorVertex> {
    let (front, right, up) = (camera.front(), camera.right(), camera.up());
    let mut triangles = Vec::new();
    let mut bar = |from: glam::Vec3, to: glam::Vec3, width: f32, color: [f32; 4]| {
        let Some(side) = (to - from).cross(front).try_normalize() else {
            return;
        };
        let side = side * width / 2.0;
        for pos in [
            from - side,
            from + side,
            to + side,
            from - side,
            to + side,
            to - side,
        ] {
            triangles.push(ColorVertex {
                pos,
                color,
                fade: [0.0; 3],
            });
        }
    };
    let letters: [&[LetterStroke]; 3] = [
        &[((-1.0, -1.0), (1.0, 1.0)), ((-1.0, 1.0), (1.0, -1.0))],
        &[
            ((-1.0, 1.0), (0.0, 0.0)),
            ((1.0, 1.0), (0.0, 0.0)),
            ((0.0, 0.0), (0.0, -1.0)),
        ],
        &[
            ((-1.0, 1.0), (1.0, 1.0)),
            ((1.0, 1.0), (-1.0, -1.0)),
            ((-1.0, -1.0), (1.0, -1.0)),
        ],
    ];
    let center = iced::Point::new(
        bounds.width.mul_add(left, bounds.x) + TRIAD_MARGIN + TRIAD_SIZE / 2.0,
        bounds.y + bounds.height - TRIAD_MARGIN - TRIAD_SIZE / 2.0,
    );
    let directions = [glam::Vec3::X, glam::Vec3::Y, glam::Vec3::Z]
        .map(|axis| camera.apparent_direction(axis, center, bounds));
    // Rays far off center stretch the axes, keep the longest inside the box.
    let scale = 1.0 / directions.iter().map(|d| d.length()).fold(1.0, f32::max);
    for ((direction, color), letter) in directions
        .into_iter()
        .zip([X_AXIS_COLOR, Y_AXIS_COLOR, Z_AXIS_COLOR])
        .zip(letters)
    {
        // An axis pointing at the viewer would stack its letter on the origin.
        if direction.length() * scale < 0.25 {
            continue;
        }
        let axis = direction * scale;
        let color = [color[0], color[1], color[2], 1.0];
        bar(glam::Vec3::ZERO, axis, 0.1, color);
        let tip = axis * 1.25;
        let glyph = |(x, y): (f32, f32)| tip + (right * x + up * y) * 0.12;
        for (from, to) in letter {
            bar(glyph(*from), glyph(*to), 0.05, color);
        }
    }
    triangles
}

impl RenderPipeline {
    /// Draws the axis triad into the bottom-left corner of the free view.
    pub(super) fn draw_triad(
        &self,
        render_pass: &mut wgpu::RenderPass<'_>,
        viewport: iced::Rectangle<u32>,
    ) {
        if let Some((buffer, count)) = &self.triad {
            let margin = self.triad_size / TRIAD_SIZE * TRIAD_MARGIN;
            #[allow(clippy::cast_precision_loss)]
            render_pass.set_viewport(
                (viewport.width as f32).mul_add(self.triad_left, viewport.x as f32) + margin,
                (viewport.y + viewport.height) as f32 - margin - self.triad_size,
                self.triad_size,
                self.triad_size,
                0.0,
                1.0,
            );
            render_pass.set_pipeline(&self.triad_pipeline);
            render_pass.set_bind_group(0, &self.triad_camera_bind_group, &[]);
            render_pass.set_vertex_buffer(0, buffer.slice(..));
            render_pass.draw(0..*count, 0..1);
        }
    }
}

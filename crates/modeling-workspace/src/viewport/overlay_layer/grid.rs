use super::colors::{GRID_MAJOR_COLOR, GRID_MINOR_COLOR, X_AXIS_COLOR, Y_AXIS_COLOR};
use crate::viewport::camera::{Camera, GRID_REACH};
use iced::wgpu;
use modeling_module::tool::sizes::Rounding;

/// A line of the ground grid. It fades out toward radius `fade[2]` around `fade[0..2]` on the
/// XY plane.
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(super) struct GridLine {
    from: glam::Vec3,
    to: glam::Vec3,
    color: [f32; 4],
    fade: [f32; 3],
}

impl GridLine {
    pub(super) const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<Self>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![
            0 => Float32x3,
            1 => Float32x3,
            2 => Float32x4,
            3 => Float32x3,
        ],
    };
}

/// The lines of the ground grid on the XY plane around the camera target.
/// Spacing follows powers of ten of [`Camera::saved_distance`] in the unit of `rounding`, with a major
/// line every tenth minor line and the X and Y axes in color.
pub(super) fn grid_lines(camera: &Camera, rounding: Rounding) -> Vec<GridLine> {
    let distance = camera.saved_distance();
    #[allow(clippy::cast_possible_truncation)]
    let unit = rounding.unit() as f32;
    let major = 10.0_f32.powf((distance / unit).log10().floor()) * unit;
    let center = glam::Vec2::new(camera.target.x, camera.target.y);
    let mut lines = Vec::new();
    let mut add = |from: glam::Vec2, to: glam::Vec2, color: [f32; 4], radius: f32| {
        lines.push(GridLine {
            from: from.extend(0.0),
            to: to.extend(0.0),
            color,
            fade: [center.x, center.y, radius],
        });
    };
    for (minor, spacing, radius, color) in [
        (true, major / 10.0, distance * 1.5, GRID_MINOR_COLOR),
        (false, major, distance * GRID_REACH, GRID_MAJOR_COLOR),
    ] {
        #[allow(clippy::cast_possible_truncation)]
        let steps = |c: f32| {
            ((c - radius) / spacing).floor() as i32..=((c + radius) / spacing).ceil() as i32
        };
        for i in steps(center.x) {
            #[allow(clippy::cast_precision_loss)]
            let x = i as f32 * spacing;
            // Minor lines under major ones and the Y axis are drawn separately.
            if i == 0 || (minor && i % 10 == 0) {
                continue;
            }
            add(
                glam::Vec2::new(x, center.y - radius),
                glam::Vec2::new(x, center.y + radius),
                color,
                radius,
            );
        }
        for i in steps(center.y) {
            #[allow(clippy::cast_precision_loss)]
            let y = i as f32 * spacing;
            if i == 0 || (minor && i % 10 == 0) {
                continue;
            }
            add(
                glam::Vec2::new(center.x - radius, y),
                glam::Vec2::new(center.x + radius, y),
                color,
                radius,
            );
        }
    }
    let radius = distance * GRID_REACH;
    add(
        glam::Vec2::new(center.x - radius, 0.0),
        glam::Vec2::new(center.x + radius, 0.0),
        X_AXIS_COLOR,
        radius,
    );
    add(
        glam::Vec2::new(0.0, center.y - radius),
        glam::Vec2::new(0.0, center.y + radius),
        Y_AXIS_COLOR,
        radius,
    );
    lines
}

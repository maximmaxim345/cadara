use super::colors::{GRID_MAJOR_COLOR, GRID_MINOR_COLOR, X_AXIS_COLOR, Y_AXIS_COLOR};
use super::ColorVertex;
use crate::viewport::camera::{Camera, GRID_REACH};
use modeling_module::tool::sizes::Rounding;

/// Line list of the ground grid on the XY plane around the camera target.
/// Spacing follows powers of ten of [`Camera::saved_distance`] in the unit of `rounding`, with a major
/// line every tenth minor line and the X and Y axes in color.
pub(super) fn grid_lines(camera: &Camera, rounding: Rounding) -> Vec<ColorVertex> {
    let distance = camera.saved_distance();
    #[allow(clippy::cast_possible_truncation)]
    let unit = rounding.unit() as f32;
    let major = 10.0_f32.powf((distance / unit).log10().floor()) * unit;
    let center = glam::Vec2::new(camera.target.x, camera.target.y);
    let mut lines = Vec::new();
    let mut add = |from: glam::Vec2, to: glam::Vec2, color: [f32; 4], radius: f32| {
        let fade = [center.x, center.y, radius];
        lines.push(ColorVertex {
            pos: from.extend(0.0),
            color,
            fade,
        });
        lines.push(ColorVertex {
            pos: to.extend(0.0),
            color,
            fade,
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

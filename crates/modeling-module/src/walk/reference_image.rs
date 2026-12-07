use super::WalkState;
use crate::built_model::PlacedImage;
use crate::operation::reference_image::ReferenceImage;
use nalgebra::Point3;
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_reference_image(&mut self, step_id: Uuid, image: &ReferenceImage) {
        let frame = match self.resolve_sketch_plane(&image.plane) {
            Ok(frame) => frame,
            Err(e) => {
                self.fail(step_id, e);
                return;
            }
        };
        let (sin, cos) = image.rotation_deg.to_radians().sin_cos();
        let (x_axis, y_axis) = (
            frame.x_axis * cos + frame.y_axis * sin,
            frame.y_axis * cos - frame.x_axis * sin,
        );
        let center = frame.origin + frame.x_axis * image.center[0] + frame.y_axis * image.center[1];
        let (half_w, half_h) = (image.width / 2.0, image.height() / 2.0);
        let corner = |u: f64, v: f64| -> Point3<f64> {
            center + x_axis * (u * half_w) + y_axis * (v * half_h)
        };
        let left = if image.flipped { 1.0 } else { -1.0 };
        self.images.push((
            step_id,
            PlacedImage {
                image: image.image,
                frame,
                corners: [
                    corner(left, -1.0),
                    corner(-left, -1.0),
                    corner(-left, 1.0),
                    corner(left, 1.0),
                ],
                opacity: image.opacity / 100.0,
            },
        ));
    }
}

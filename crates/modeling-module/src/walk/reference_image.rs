use super::WalkState;
use crate::built_model::PlacedImage;
use crate::operation::reference_image::ReferenceImage;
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
        let [w, h] = image.pixels.map(f64::from);
        let corners = [[0.0, h], [w, h], [w, 0.0], [0.0, 0.0]].map(|px| {
            let [x, y] = image.at_pixel(px);
            frame.origin + frame.x_axis * x + frame.y_axis * y
        });
        self.images.push((
            step_id,
            PlacedImage {
                image: image.image,
                frame,
                corners,
                opacity: image.opacity / 100.0,
            },
        ));
    }
}

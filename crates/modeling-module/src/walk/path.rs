use super::WalkState;
use crate::operation::path::{BuiltPath, Path3d};
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_path(&mut self, step: Uuid, path: &Path3d) {
        let curves = path.curves().unwrap_or_else(|error| {
            self.fail(step, error);
            Vec::new()
        });
        let points = path.points.iter().map(|point| point.id);
        let points = points.zip(path.positions()).collect();
        self.paths.push((step, BuiltPath { points, curves }));
    }
}

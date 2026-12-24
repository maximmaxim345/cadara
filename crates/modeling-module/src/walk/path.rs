use super::WalkState;
use crate::operation::path::{BuiltPath, Path3d};
use crate::operation::point::PointRef;
use crate::step_error::{PointError, ProfileError, WalkError};
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_path(&mut self, step: Uuid, path: &Path3d) {
        let mut picked = Vec::new();
        let mut lost = None;
        for (index, point) in path.points.iter().enumerate() {
            let Some(base) = point.from.picked() else {
                continue;
            };
            match self.resolve_point(base) {
                Ok(at) => picked.push((base.clone(), at.into())),
                Err(error) => {
                    lost.get_or_insert((index + 1, base, error));
                }
            }
        }
        let at = path.positions(&|point| {
            let found = picked.iter().find(|(base, _)| base == point);
            found.map(|(_, at)| *at)
        });
        let curves = if let Some((point, base, error)) = lost {
            self.fail_path_point(step, point, base, error);
            Vec::new()
        } else {
            path.curves(&at).unwrap_or_else(|error| {
                self.fail(step, error);
                Vec::new()
            })
        };
        let points = path.points.iter().map(|point| point.id).zip(at).collect();
        let built = BuiltPath {
            points,
            picked,
            curves,
        };
        self.paths.push((step, built));
    }

    /// Fails `step` whose `point`, counting from 1, is measured from the lost `base`, naming the
    /// sketch holding it when that sketch failed.
    fn fail_path_point(&mut self, step: Uuid, point: usize, base: &PointRef, error: PointError) {
        match base {
            PointRef::SketchPoint { sketch, .. }
                if error == PointError::MissingSketch
                    && self.errors.iter().any(|e| e.step == *sketch) =>
            {
                self.fail_without(step, *sketch, ProfileError::Point(error));
            }
            _ => self.fail(step, WalkError::PathPoint { point, error }),
        }
    }
}

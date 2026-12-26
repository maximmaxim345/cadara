use super::{compound_of, WalkState};
use crate::body::Body;
use crate::number::Number;
use crate::operation::scale::{Scale, ScaleCenter};
use crate::step_error::ScaleError;
use occara::geom::{Point, Transformation};
use occara::shape::Shape;
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_scale(&mut self, step: Uuid, s: &Scale) {
        let Some(targets) = self.distinct_bodies(&s.bodies) else {
            self.lose_bodies(step, &s.bodies);
            self.fail(step, ScaleError::MissingBody);
            return;
        };
        let center = match self.scale_center(&s.center, &targets) {
            Ok(Some(center)) if !targets.is_empty() => center,
            Ok(_) => return,
            Err(error) => {
                self.fail(step, error);
                return;
            }
        };
        if !Number::Factor.accepts(s.factor) {
            self.fail(step, ScaleError::Factor);
            return;
        }
        let transformation = Transformation::scaling(&center, s.factor);
        let mut names = self.names.clone();
        let mut solids: Vec<Shape> = self.bodies.bodies().into_iter().map(|b| b.shape).collect();
        for body in &targets {
            let op = body.shape.transform_op(&transformation);
            let Ok(scaled) = op.shape() else {
                self.fail(step, ScaleError::Kernel);
                return;
            };
            // An imported body may be unsound already, which a new size can't mend.
            if !scaled.is_valid() && body.shape.is_valid() {
                self.fail(step, ScaleError::Kernel);
                return;
            }
            for solid in &mut solids {
                if solid.is_same(&body.shape) {
                    *solid = scaled.clone();
                }
            }
            names.apply_history(&op, &compound_of(&solids));
        }
        self.names = names;
        self.body = compound_of(&solids);
    }

    /// The point `center` stands for, `None` while its vertex isn't picked or there are no bodies.
    fn scale_center(
        &self,
        center: &ScaleCenter,
        targets: &[Body],
    ) -> Result<Option<Point>, ScaleError> {
        match center {
            ScaleCenter::Origin => Ok(Some(Point::new(0.0, 0.0, 0.0))),
            ScaleCenter::Vertex(None) => Ok(None),
            ScaleCenter::Vertex(Some(vertex)) => self
                .names
                .resolve_single(vertex)
                .and_then(Shape::as_vertex)
                .map(|vertex| Some(vertex.point()))
                .ok_or(ScaleError::MissingVertex),
            ScaleCenter::Bodies => {
                let shapes: Vec<Shape> = targets.iter().map(|body| body.shape.clone()).collect();
                Ok(
                    crate::operation::move_body::default_pivot(&compound_of(&shapes))
                        .map(|[x, y, z]| Point::new(x, y, z)),
                )
            }
        }
    }
}

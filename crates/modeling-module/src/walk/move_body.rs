use super::WalkState;
use crate::occurrence::{isometry, kernel_steps};
use crate::operation::move_body::MoveBody;
use crate::step_error::MoveError;
use nalgebra::{Point3, Translation3};
use occara::shape::Compound;
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_move(&mut self, step: Uuid, m: &MoveBody) {
        let Some(id) = &m.body else {
            return;
        };
        let Some(moved) = self.bodies.body(id).cloned() else {
            self.fail(step, MoveError::MissingBody);
            return;
        };
        let bodies = self.bodies.bodies();
        let pivot = Point3::from(m.pivot);
        let turn = isometry(&m.placement);
        let about_pivot = Translation3::from(turn.rotation * -pivot.coords + pivot.coords);
        let mut shape = moved.shape.clone();
        let placement = about_pivot * turn;
        for transformation in kernel_steps(&placement) {
            let op = shape.transform_op(&transformation);
            let Ok(next) = op.shape() else {
                self.fail(step, MoveError::Kernel);
                return;
            };
            let mut model = Compound::builder();
            for body in bodies.iter().filter(|b| b.id != moved.id) {
                model.add(&body.shape);
            }
            model.add(&next);
            let model = model.build();
            self.names.apply_history(&op, &model);
            shape = next;
            self.body = model;
        }
        for gear in self.gears.iter_mut().filter(|g| moved.has_gear(g.step)) {
            gear.frame = gear.frame.moved(&placement);
        }
    }
}

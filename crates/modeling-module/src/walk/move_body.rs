use super::{kernel_direction, kernel_point, WalkState};
use crate::occurrence::{isometry, kernel_steps};
use crate::operation::move_body::{Align, AlignPick, AlignTo, MoveBody};
use crate::snap::{open_cylinder_end, seat_note, FaceNormal, SnapGeometry};
use crate::step_error::{MoveError, StepNote, StepWarning};
use nalgebra::{Isometry3, Point3, Quaternion, Translation3, UnitQuaternion, Vector3};
use occara::geom;
use occara::shape::{Compound, Shape};
use uuid::Uuid;

/// How near a turn is to half a turn, in radians, when it has no shortest way.
const TURNS_OVER: f64 = 1e-3;

impl WalkState<'_> {
    pub(super) fn apply_move(&mut self, step: Uuid, m: &MoveBody) {
        let Some(id) = &m.body else {
            return;
        };
        let Some(moved) = self.bodies.body(id).cloned() else {
            self.fail(step, MoveError::MissingBody);
            return;
        };
        let (transformations, placement) = match &m.align {
            Some(align) => match self.align_steps(step, &moved.shape, align) {
                Ok(aligned) => aligned,
                Err(error) => {
                    self.fail(step, error);
                    return;
                }
            },
            None => placement_steps(m),
        };
        let bodies = self.bodies.bodies();
        let mut shape = moved.shape.clone();
        for transformation in &transformations {
            let op = shape.transform_op(transformation);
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

    /// The turn, then the shift, that lay `from` of `align` on its `to`, none until both are picked,
    /// and both as one placement.
    fn align_steps(
        &mut self,
        step: Uuid,
        moved: &Shape,
        align: &Align,
    ) -> Result<(Vec<geom::Transformation>, Isometry3<f64>), MoveError> {
        let Some(from) = &align.from else {
            return Ok((Vec::new(), Isometry3::identity()));
        };
        let from_frame = from
            .frame(&self.names, &self.body)
            .map_err(|_| MoveError::MissingFrom)?;
        if !from.lies_on(&self.names, moved) {
            return Err(MoveError::FromElsewhere);
        }
        let Some(to) = &align.to else {
            return Ok((Vec::new(), Isometry3::identity()));
        };
        let to_frame = match to {
            AlignTo::Snap(to) => {
                let frame = to
                    .frame(&self.names, &self.body)
                    .map_err(|_| MoveError::MissingTo)?;
                if to.lies_on(&self.names, moved) {
                    return Err(MoveError::ToOnBody);
                }
                frame
            }
            AlignTo::Plane(plane) => self
                .resolve_sketch_plane(plane)
                .map_err(|_| MoveError::MissingToPlane)?
                .isometry(),
        };
        self.warn_of_lost_ends(step, from, to);
        let looks = to_frame * Vector3::z();
        let seated = self.seats(from, to);
        if let Some(seated) = seated {
            self.notes.push(StepNote {
                step,
                message: seat_note(seated && !align.flip).into(),
            });
        }
        let from_looks = from_frame * Vector3::z();
        if self.preview_step == Some(step) {
            self.preview.align_from = Some(from_looks.into());
        }
        let same_way = align.flip != (seated == Some(true));
        let turn = shortest_turn(
            from_looks,
            if same_way { looks } else { -looks },
            to_frame * Vector3::x(),
        );
        let start = Point3::from(from_frame.translation.vector);
        let shift = to_frame.translation.vector + looks * align.offset - start.coords;
        let mut steps = Vec::new();
        let sin = turn.imag().norm();
        if sin > 1e-12 {
            let axis = kernel_direction(&turn.imag()).map_err(|_| MoveError::Kernel)?;
            steps.push(geom::Transformation::rotation(
                &geom::Axis::new(&kernel_point(&start), &axis),
                2.0 * sketch_solver::math::atan2(sin, turn.w),
            ));
        }
        if shift != Vector3::zeros() {
            steps.push(geom::Transformation::translation(&geom::Vector::new(
                shift.x, shift.y, shift.z,
            )));
        }
        let about_start = Translation3::from(start.coords - turn * start.coords);
        Ok((steps, Translation3::from(shift) * about_start * turn))
    }

    /// Warns about each pick of an axis whose end is gone, since the body may now lie turned over.
    fn warn_of_lost_ends(&mut self, step: Uuid, from: &AlignPick, to: &AlignTo) {
        let to = match to {
            AlignTo::Snap(to) => Some((&**to, MoveError::MissingTo)),
            AlignTo::Plane(_) => None,
        };
        for (pick, pick_again) in [Some((from, MoveError::MissingFrom)), to]
            .into_iter()
            .flatten()
        {
            if pick.lost_end(&self.names, &self.body) {
                self.warnings.push(StepWarning {
                    step,
                    message: "The end a picked axis points to is gone, check which way it looks."
                        .into(),
                    accept: vec![],
                    pick_again: Some(pick_again.into()),
                });
            }
        }
    }

    /// Whether one pick is a pin's end and the other a hole's end it fits, like
    /// [`OpenEnd::seats`](crate::snap::OpenEnd::seats) for joints. `None` when neither is the
    /// end of a cylinder or To is a plane.
    fn seats(&self, from: &AlignPick, to: &AlignTo) -> Option<bool> {
        let AlignTo::Snap(to) = to else {
            return None;
        };
        [from, to]
            .into_iter()
            .any(|pick| matches!(pick.at, SnapGeometry::CylinderEnd { .. }))
            .then_some(())?;
        let end = |pick: &AlignPick| {
            open_cylinder_end(&self.names, &self.body, &pick.at, FaceNormal::Outward)
        };
        Some(end(from).zip(end(to)).is_some_and(|(a, b)| a.seats(b)))
    }
}

/// The rotations about the pivot and the shift of a move by its numbers, and all as one placement.
fn placement_steps(m: &MoveBody) -> (Vec<geom::Transformation>, Isometry3<f64>) {
    let pivot = Point3::from(m.pivot);
    let turn = isometry(&m.placement);
    let about_pivot = Translation3::from(turn.rotation * -pivot.coords + pivot.coords);
    let placement = about_pivot * turn;
    (kernel_steps(&placement), placement)
}

/// The smallest turn taking the unit vector `from` onto `to`, by square roots only. Half a turn
/// has no shortest way, so it goes about `over`, which is across `to`.
fn shortest_turn(from: Vector3<f64>, to: Vector3<f64>, over: Vector3<f64>) -> UnitQuaternion<f64> {
    let between = |from: Vector3<f64>| {
        let half = (from + to).normalize();
        UnitQuaternion::new_normalize(Quaternion::from_parts(from.dot(&half), from.cross(&half)))
    };
    if (from + to).norm() > TURNS_OVER {
        return between(from);
    }
    let flipped = over * (2.0 * over.dot(&from)) - from;
    between(flipped) * UnitQuaternion::new_normalize(Quaternion::from_imag(over))
}

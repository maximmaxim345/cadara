use super::delete_face::picks_by_solid;
use super::moved_faces::{largest_sample, moved, Flaw, Sample, TRIAL};
use super::{body_is_empty, WalkState};
use crate::built_model::HandleAnchor;
use crate::connected_faces::with_fillets;
use crate::operation::move_face::{MoveFace, MoveFaceKind};
use crate::step_error::MoveFaceError;
use nalgebra::{Point3, Unit, UnitQuaternion, Vector3};
use occara::geom;
use occara::shape::{Face, FaceMotion, Shape, ShapeOperation};
use uuid::Uuid;

/// Closer to the axis than this many mm a face has no side to turn its knob on.
const ON_AXIS: f64 = 1e-6;

impl WalkState<'_> {
    pub(super) fn apply_move_face(&mut self, step: Uuid, m: &MoveFace) {
        if m.faces.is_empty() {
            return;
        }
        if body_is_empty(&self.body) {
            self.fail(step, MoveFaceError::NoBody);
            return;
        }
        let (picked, unresolved) = self.names.resolve_each(&m.faces, Shape::as_face);
        if unresolved {
            self.lose_faces(step, &m.faces);
            self.fail(step, MoveFaceError::MissingFace);
            return;
        }
        // Without an axis yet the faces stay.
        let Some(axis) = &m.axis else {
            return;
        };
        let line = match self.resolve_axis(axis) {
            Ok(line) => line,
            Err(error) => {
                self.fail_axis(step, axis, error, |e| MoveFaceError::Axis(e).into());
                return;
            }
        };
        self.preview_face_motion(step, &picked, &line, m.kind);
        let (amount, nothing) = match m.kind {
            MoveFaceKind::Along => (
                m.distance,
                "With a distance of 0 mm this step changes nothing.",
            ),
            MoveFaceKind::Turn => (m.angle, "With an angle of 0 deg this step changes nothing."),
        };
        if amount == 0.0 {
            self.warn(step, nothing, true);
            return;
        }
        let motion = |share: f64| motion(&line, m.kind, amount * share);
        let whole = motion(1.0);
        if picked.iter().all(|face| whole.slides(face)) {
            self.warn(
                step,
                "The picked faces only slide along themselves this way, so this step changes nothing. Pick another axis.",
                true,
            );
            return;
        }
        let mut moves = Vec::new();
        for (solid, picks) in picks_by_solid(&self.body, &picked) {
            match move_picks(&solid, &picks, motion, !self.handle_drag) {
                Ok(made) => moves.push((solid, made)),
                Err(error) => {
                    self.fail(step, error);
                    return;
                }
            }
        }
        self.replace_solids(step, moves);
    }

    /// Puts the handle on the largest of `picked`, where it stays also when the faces can't move that far.
    fn preview_face_motion(
        &mut self,
        step: Uuid,
        picked: &[Face],
        line: &geom::Axis,
        kind: MoveFaceKind,
    ) {
        if self.preview_step != Some(step) {
            return;
        }
        let (origin, axis) = parts(line);
        self.preview.handle = largest_sample(picked).and_then(|(from, _)| match kind {
            MoveFaceKind::Along => Some(HandleAnchor::Arrow {
                origin: from,
                direction: axis.into(),
            }),
            MoveFaceKind::Turn => {
                let to = Point3::from(from) - origin;
                ((to - axis * axis.dot(&to)).norm() > ON_AXIS).then_some(HandleAnchor::Arc {
                    origin: origin.into(),
                    axis: axis.into(),
                    from,
                    both_ways: false,
                    range: [-360.0, 360.0],
                })
            }
        });
    }
}

fn parts(line: &geom::Axis) -> (Point3<f64>, Vector3<f64>) {
    let at = line.location();
    let (x, y, z) = line.direction().get_components();
    (Point3::new(at.x(), at.y(), at.z()), Vector3::new(x, y, z))
}

fn motion(line: &geom::Axis, kind: MoveFaceKind, amount: f64) -> FaceMotion {
    let axis = line.clone();
    match kind {
        MoveFaceKind::Along => FaceMotion::Along {
            axis,
            distance: amount,
        },
        MoveFaceKind::Turn => FaceMotion::About {
            axis,
            angle: amount,
        },
    }
}

/// Where `motion` takes a point and a normal.
fn carried(motion: &FaceMotion, (at, n): Sample) -> Sample {
    match motion {
        FaceMotion::Along { axis, distance } => {
            let (_, direction) = parts(axis);
            ((Point3::from(at) + direction * *distance).into(), n)
        }
        FaceMotion::About { axis, angle } => {
            let (origin, direction) = parts(axis);
            let turn = UnitQuaternion::from_axis_angle(&Unit::new_normalize(direction), *angle);
            (
                (origin + turn * (Point3::from(at) - origin)).into(),
                (turn * Vector3::from(n)).into(),
            )
        }
    }
}

/// `solid` with `picks` moved by the whole of `motion`, or why they can't move that far.
fn move_picks(
    solid: &Shape,
    picks: &[Shape],
    motion: impl Fn(f64) -> FaceMotion,
    check_crossing: bool,
) -> Result<(ShapeOperation, Shape), MoveFaceError> {
    let error = match move_with_fillets(solid, picks, &motion, check_crossing) {
        Ok(made) => return Ok(made),
        Err(error) => error,
    };
    // A face that only slides along itself may stay as well, which some neighbors can follow better.
    let whole = motion(1.0);
    let moving: Vec<Shape> = picks
        .iter()
        .filter(|pick| pick.as_face().is_none_or(|face| !whole.slides(&face)))
        .cloned()
        .collect();
    if moving.is_empty() || moving.len() == picks.len() {
        return Err(error);
    }
    move_with_fillets(solid, &moving, motion, check_crossing).map_err(|_| error)
}

/// `solid` with `picks` and the fillets they run into moved by the whole of `motion`, or why they can't move that far.
fn move_with_fillets(
    solid: &Shape,
    picks: &[Shape],
    motion: impl Fn(f64) -> FaceMotion,
    check_crossing: bool,
) -> Result<(ShapeOperation, Shape), MoveFaceError> {
    let whole = motion(1.0);
    let picks = with_fillets(solid, picks, |edge, picked, other| {
        whole.keeps_edge(edge, picked, other)
    })
    .ok_or(MoveFaceError::Smooth)?;
    let by = |motion: &FaceMotion, check_crossing| {
        let operation = solid.move_faces_op(&picks, motion);
        moved(
            solid,
            &picks,
            operation,
            |at| carried(motion, at),
            check_crossing,
        )
    };
    by(&whole, check_crossing).map_err(|flaw| match flaw {
        Flaw::Crossing { face, other } => MoveFaceError::Crossing { face, other },
        Flaw::Unsound | Flaw::InsideOut if by(&motion(TRIAL), false).is_ok() => {
            MoveFaceError::TooFar
        }
        Flaw::Unsound | Flaw::InsideOut => MoveFaceError::Kernel,
    })
}

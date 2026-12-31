//! The steps that change picked faces: Delete face, Offset face, Move face, Draft and Thicken.
use super::super::wire::part_edit::{FaceMovement, MAX_STEP_FACES};
use super::{dialog::New, mode, problem, Edit, Error, ModelingOperation, Tx};
use modeling_module::{
    number::Number,
    operation::{
        delete_face::DeleteFace, draft::DraftFaces, move_face::MoveFace, move_face::MoveFaceKind,
        offset_face::OffsetFace, thicken::Thicken,
    },
    tool::{
        draft::{DraftInput, DraftSwitch},
        faces::{bring_faces, faces_of},
        inputs::{self, StepInput, StepSwitch},
        kind::Only,
        move_face::{self, MoveFaceInput},
        thicken::ThickenSwitch,
    },
};
use texts::untranslated;

/// Brings the faces that go with the picked ones, those of the whole feature when `connected`, which
/// the dialog offers for one pick only.
fn bring(new: New, connected: bool, operation: &mut ModelingOperation) -> Result<(), Error> {
    if connected && faces_of(operation).len() > 1 {
        return Err(problem(untranslated(
            "Pick one face with connected, or every face without it.",
        )));
    }
    bring_faces(new.model, !connected, None, operation);
    if faces_of(operation).len() > MAX_STEP_FACES {
        return Err(Error::TooLarge);
    }
    Ok(())
}

pub(super) fn create(new: New, edit: &Edit) -> Result<Vec<Tx>, Error> {
    match edit {
        Edit::DeleteFace {
            name,
            faces,
            connected,
        } => {
            let operation = ModelingOperation::DeleteFace(DeleteFace::default());
            let draft = new.open(name, operation, |operation| {
                new.take(operation, StepInput::DeleteFace(Only), faces)?;
                bring(new, *connected, operation)
            })?;
            draft.accept()
        }
        Edit::OffsetFace {
            name,
            faces,
            offset_mm,
        } => {
            let operation = ModelingOperation::OffsetFace(OffsetFace::default());
            let mut draft = new.open(name, operation, |operation| {
                new.take(operation, StepInput::OffsetFace(Only), faces)?;
                bring(new, false, operation)
            })?;
            draft.number(Number::Offset, *offset_mm)?;
            draft.accept()
        }
        Edit::MoveFace {
            name,
            faces,
            connected,
            movement,
        } => {
            let operation = ModelingOperation::MoveFace(MoveFace::default());
            let mut draft = new.open(name, operation, |operation| {
                new.take(operation, StepInput::MoveFace(MoveFaceInput::Faces), faces)?;
                if let ModelingOperation::MoveFace(moved) = operation {
                    move_face::start_direction(moved, new.model, None, &[]);
                }
                bring(new, *connected, operation)
            })?;
            if matches!(movement, FaceMovement::Turn { .. }) {
                draft.change(|operation| {
                    if let ModelingOperation::MoveFace(moved) = operation {
                        move_face::set_kind(moved, MoveFaceKind::Turn, new.model, None);
                    }
                })?;
            }
            let (axis, number, value) = match movement {
                FaceMovement::Along {
                    direction,
                    distance_mm,
                } => (direction.as_ref(), Number::Travel, *distance_mm),
                FaceMovement::Turn { axis, angle_deg } => {
                    (Some(axis), Number::DatumAngle, *angle_deg)
                }
            };
            if let Some(axis) = axis {
                draft.axis(new, StepInput::MoveFace(MoveFaceInput::Axis), axis)?;
            }
            draft.number(number, value)?;
            draft.accept()
        }
        Edit::Draft {
            name,
            faces,
            neutral,
            angle_deg,
            flip,
        } => {
            let operation = ModelingOperation::Draft(DraftFaces::default());
            let mut draft = new.open(name, operation, |operation| {
                new.take(operation, StepInput::Draft(DraftInput::Faces), faces)
            })?;
            draft.plane(new, StepInput::Draft(DraftInput::Neutral), neutral)?;
            draft.number(Number::DraftAngle, *angle_deg)?;
            if *flip {
                draft.switch(StepSwitch::Draft(DraftSwitch::Flipped(true)))?;
            }
            draft.accept()
        }
        Edit::Thicken {
            name,
            faces,
            thickness_mm,
            inside,
            mode: choice,
        } => {
            let operation = ModelingOperation::Thicken(Thicken::default());
            let mut draft = new.open(name, operation, |operation| {
                new.take(operation, StepInput::Thicken(Only), faces)?;
                inputs::set_mode(operation, mode(*choice), false);
                Ok(())
            })?;
            draft.number(Number::Thickness, *thickness_mm)?;
            draft.switch(StepSwitch::Thicken(ThickenSwitch::Inside(*inside)))?;
            draft.accept()
        }
        _ => Err(Error::Invalid),
    }
}

mod common;

use modeling_module::operation::extrude::Extrude;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{PersistentData, Step};
use modeling_module::session_data::{Draft, DraftOrigin, Rollback, SessionChange, SessionData};
use module::DataSection;
use uuid::Uuid;

const SKETCH: u128 = 1;
const OTHER_SKETCH: u128 = 2;
const EXTRUDE: u128 = 3;

fn extrude_of(sketch: u128) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        ..Extrude::default()
    })
}

/// Two sketches, the first one extruded.
fn steps() -> Vec<Step> {
    let mut pd = PersistentData::default();
    common::add(
        &mut pd,
        SKETCH,
        ModelingOperation::Sketch(common::square_sketch(0.0, 10)),
    );
    common::add(
        &mut pd,
        OTHER_SKETCH,
        ModelingOperation::Sketch(common::square_sketch(2.0, 30)),
    );
    common::add(&mut pd, EXTRUDE, extrude_of(SKETCH));
    pd.steps().to_vec()
}

fn toggled(session: &SessionData, steps: &[Step], id: u128) -> SessionData {
    let mut session = session.clone();
    let change = session.set_step_hidden(
        steps,
        Uuid::from_u128(id),
        !session.step_hidden(steps, Uuid::from_u128(id)),
    );
    session.apply(change);
    session
}

#[test]
fn a_sketch_a_step_builds_from_is_hidden() {
    let steps = steps();
    let session = SessionData::default();
    assert!(session.step_hidden(&steps, Uuid::from_u128(SKETCH)));
    assert!(!session.step_hidden(&steps, Uuid::from_u128(OTHER_SKETCH)));
}

#[test]
fn showing_a_used_sketch_sticks_when_another_step_uses_it() {
    let mut steps = steps();
    let session = toggled(&SessionData::default(), &steps, SKETCH);
    assert!(!session.step_hidden(&steps, Uuid::from_u128(SKETCH)));
    steps.push(Step {
        id: Uuid::from_u128(4),
        name: "Second extrude".into(),
        operation: extrude_of(SKETCH),
        part_number: None,
        expressions: vec![],
        suppressed: false,
        merged: false,
        joins_touching: true,
        piece_marks: vec![],
    });
    assert!(!session.step_hidden(&steps, Uuid::from_u128(SKETCH)));
}

#[test]
fn editing_the_step_shows_its_sketch_without_opening_its_eye() {
    let steps = steps();
    let session = SessionData {
        draft: Some(Draft {
            item: steps[2].clone(),
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    };
    let sketch = Uuid::from_u128(SKETCH);
    assert!(session.closed_eyes(&steps).contains(&sketch));
    assert!(!session.hidden_steps(&steps).contains(&sketch));
    assert!(session.step_hidden(&steps, sketch));
    assert_eq!(
        session.set_step_hidden(&steps, sketch, !session.step_hidden(&steps, sketch)),
        SessionChange::SetStepVisibility(sketch, Some(true)),
        "the dialog's show is not the user's choice"
    );
}

#[test]
fn rolling_back_above_the_step_shows_its_sketch() {
    let steps = steps();
    let session = SessionData {
        rollback: Rollback::After(Uuid::from_u128(OTHER_SKETCH)),
        ..SessionData::default()
    };
    assert!(!session.step_hidden(&steps, Uuid::from_u128(SKETCH)));
}

#[test]
fn closed_eyes_match_individual_queries_across_the_rollback_bar() {
    let mut steps = steps();
    for suppressed in [false, true] {
        steps[2].suppressed = suppressed;
        for rollback in [Rollback::Start, Rollback::After(steps[1].id), Rollback::End] {
            let session = SessionData {
                rollback,
                ..SessionData::default()
            };
            for session in [
                session.clone(),
                toggled(&session, &steps, SKETCH),
                toggled(&session, &steps, OTHER_SKETCH),
            ] {
                let expected = steps
                    .iter()
                    .map(|step| step.id)
                    .filter(|id| session.step_hidden(&steps, *id))
                    .collect::<std::collections::BTreeSet<_>>();
                assert_eq!(session.closed_eyes(&steps), expected);
                assert_eq!(session.hidden_steps(&steps), expected);
            }
        }
    }
}
